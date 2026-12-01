/**
 * Pure Markdown (+ LaTeX math, tables, code, lists, flashcards) -> TipTap JSONContent[]
 * converter shared by `insert.ts` and `noteEdit.ts` with zero UI/Tauri imports.
 */
import type { JSONContent } from '@tiptap/core';
import { hasMath, inlineContent, textToBlocks } from '../math/paste';
import { parseMarkdownBlocks, type InlineRun, type RenderBlock } from './markdownRender';

type MarkObj = { type: string; attrs?: Record<string, unknown> };

export type ImageNodeResolver = (key: string) => JSONContent | null;

export function inlineRunsToTipTap(runs: InlineRun[], marks: MarkObj[] = []): JSONContent[] {
  const out: JSONContent[] = [];
  for (const r of runs) {
    switch (r.type) {
      case 'text':
        if (r.text) {
          out.push({ type: 'text', text: r.text, ...(marks.length ? { marks } : {}) });
        }
        break;
      case 'code':
        if (r.text) {
          out.push({ type: 'text', text: r.text, marks: [...marks, { type: 'code' }] });
        }
        break;
      case 'math':
        out.push({ type: 'inlineMath', attrs: { latex: r.latex } });
        break;
      case 'bold':
        out.push(...inlineRunsToTipTap(r.children, [...marks, { type: 'bold' }]));
        break;
      case 'italic':
        out.push(...inlineRunsToTipTap(r.children, [...marks, { type: 'italic' }]));
        break;
      case 'strike':
        out.push(...inlineRunsToTipTap(r.children, [...marks, { type: 'strike' }]));
        break;
      case 'highlight':
        out.push(
          ...inlineRunsToTipTap(r.children, [...marks, { type: 'highlight', attrs: { color: null } }]),
        );
        break;
      case 'link':
        out.push({
          type: 'text',
          text: r.label,
          marks: [...marks, { type: 'link', attrs: { href: r.href } }],
        });
        break;
      case 'image':
        if (r.alt) out.push({ type: 'text', text: r.alt, ...(marks.length ? { marks } : {}) });
        break;
    }
  }
  return out;
}

function hasMarkdownRichExtras(blocks: RenderBlock[]): boolean {
  for (const b of blocks) {
    if (
      b.type === 'table' ||
      b.type === 'image' ||
      b.type === 'flashcard' ||
      b.type === 'taskList'
    ) {
      return true;
    }
    if (b.type === 'heading' || b.type === 'paragraph') {
      if (
        b.runs.some(
          (r) =>
            r.type === 'image' ||
            r.type === 'link' ||
            r.type === 'strike' ||
            r.type === 'highlight',
        )
      ) {
        return true;
      }
    }
    if (b.type === 'blockquote' && hasMarkdownRichExtras(b.blocks)) return true;
    if (b.type === 'bulletList' || b.type === 'orderedList') {
      for (const it of b.items) {
        if (
          it.runs.some(
            (r) =>
              r.type === 'image' ||
              r.type === 'link' ||
              r.type === 'strike' ||
              r.type === 'highlight',
          ) ||
          hasMarkdownRichExtras(it.children)
        ) {
          return true;
        }
      }
    }
  }
  return false;
}

function paragraphWithImages(
  runs: InlineRun[],
  resolveImage?: ImageNodeResolver,
): JSONContent[] {
  const hasImg = runs.some((r) => r.type === 'image');
  if (!hasImg) {
    const content = inlineRunsToTipTap(runs);
    return content.length ? [{ type: 'paragraph', content }] : [];
  }
  const nodes: JSONContent[] = [];
  let textBuf: InlineRun[] = [];
  const flushPara = () => {
    const content = inlineRunsToTipTap(textBuf);
    if (content.length) nodes.push({ type: 'paragraph', content });
    textBuf = [];
  };
  for (const r of runs) {
    if (r.type === 'image') {
      const node = resolveImage?.(`url:${r.src}`);
      if (node) {
        flushPara();
        nodes.push(node);
      }
      continue;
    }
    textBuf.push(r);
  }
  flushPara();
  return nodes;
}

export function blocksToTipTapNodes(
  blocks: RenderBlock[],
  resolveImage?: ImageNodeResolver,
): JSONContent[] {
  const out: JSONContent[] = [];
  for (const b of blocks) {
    switch (b.type) {
      case 'heading': {
        const level = Math.min(3, Math.max(1, b.level)) as 1 | 2 | 3;
        const content = inlineRunsToTipTap(b.runs);
        out.push({ type: 'heading', attrs: { level }, content });
        break;
      }
      case 'paragraph':
        out.push(...paragraphWithImages(b.runs, resolveImage));
        break;
      case 'code':
        out.push({
          type: 'codeBlock',
          ...(b.language ? { attrs: { language: b.language } } : {}),
          ...(b.code ? { content: [{ type: 'text', text: b.code }] } : {}),
        });
        break;
      case 'math':
        out.push({ type: 'mathBlock', attrs: { latex: b.latex } });
        break;
      case 'hr':
        out.push({ type: 'horizontalRule' });
        break;
      case 'blockquote': {
        const inner = blocksToTipTapNodes(b.blocks, resolveImage);
        out.push({
          type: 'blockquote',
          content: inner.length ? inner : [{ type: 'paragraph' }],
        });
        break;
      }
      case 'bulletList':
        out.push({
          type: 'bulletList',
          content: b.items.map((it) => {
            const kids = blocksToTipTapNodes(it.children, resolveImage);
            return {
              type: 'listItem',
              content: [{ type: 'paragraph', content: inlineRunsToTipTap(it.runs) }, ...kids],
            };
          }),
        });
        break;
      case 'orderedList':
        out.push({
          type: 'orderedList',
          ...(b.start > 1 ? { attrs: { start: b.start } } : {}),
          content: b.items.map((it) => {
            const kids = blocksToTipTapNodes(it.children, resolveImage);
            return {
              type: 'listItem',
              content: [{ type: 'paragraph', content: inlineRunsToTipTap(it.runs) }, ...kids],
            };
          }),
        });
        break;
      case 'taskList':
        out.push({
          type: 'taskList',
          content: b.items.map((it) => {
            const kids = blocksToTipTapNodes(it.children, resolveImage);
            return {
              type: 'taskItem',
              attrs: { checked: it.checked },
              content: [{ type: 'paragraph', content: inlineRunsToTipTap(it.runs) }, ...kids],
            };
          }),
        });
        break;
      case 'table': {
        const makeRow = (cells: InlineRun[][], isHeader: boolean): JSONContent => ({
          type: 'tableRow',
          content: cells.map((cell) => {
            const inline = inlineRunsToTipTap(cell);
            return {
              type: isHeader ? 'tableHeader' : 'tableCell',
              content: [inline.length ? { type: 'paragraph', content: inline } : { type: 'paragraph' }],
            };
          }),
        });
        out.push({
          type: 'table',
          content: [makeRow(b.headers, true), ...b.rows.map((r) => makeRow(r, false))],
        });
        break;
      }
      case 'flashcard':
        out.push({
          type: 'flashcard',
          attrs: { id: '' },
          content: [
            { type: 'flashcardFront', content: inlineRunsToTipTap(b.front) },
            { type: 'flashcardBack', content: inlineRunsToTipTap(b.back) },
          ],
        });
        break;
      case 'image': {
        const node = resolveImage?.(`url:${b.src}`);
        if (node) out.push(node);
        break;
      }
    }
  }
  return out;
}

export function markdownToTipTapNodes(
  markdown: string,
  resolveImage?: ImageNodeResolver,
): JSONContent[] {
  if (!markdown.trim()) return [];
  const parsed = parseMarkdownBlocks(markdown);
  if (!hasMarkdownRichExtras(parsed)) {
    const nodes = hasMath(markdown) ? textToBlocks(markdown) : textToBlocks(markdown);
    if (nodes.length) return nodes;
    return [{ type: 'paragraph', content: inlineContent(markdown) }];
  }
  return blocksToTipTapNodes(parsed, resolveImage);
}

