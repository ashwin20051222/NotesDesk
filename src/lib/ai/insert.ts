/**
 * Approval-gated note insertion pipeline.
 *
 * - Never hot-links remote `https://` images or inserts raw `data:` URIs:
 *   all approved images go through Rust (`ai_fetch_image` / `ai_save_image_bytes`)
 *   into `library.rs` and become local `tdfile://` library nodes (`fileNode`).
 * - Reuses `textToBlocks` / `inlineContent` (`math/paste.ts`) and ProseMirror's
 *   schema `DOMParser` (for pasted HTML with KaTeX/MathML) and dispatches a
 *   SINGLE atomic TipTap transaction so Ctrl+Z undoes the whole insert in one step.
 */

import type { Editor, JSONContent } from '@tiptap/core';
import { DOMParser as PMDOMParser, Fragment, Slice, type Node as PMNode } from '@tiptap/pm/model';
import { TextSelection } from '@tiptap/pm/state';
import { api, fileUrl, storedName } from '../api';
import { activeEditor } from '../editor/active.svelte';
import { fileNode } from '../editor/images';
import { t } from '../i18n';
import { library } from '../library.svelte';
import { inlineContent } from '../math/paste';
import type { FileMeta } from '../types';
import { ui } from '../ui.svelte';
import { inlineRunsToTipTap, markdownToTipTapNodes } from './markdownNodes';
import { extractMarkdownImages, safeImageSrc } from './markdownRender';
import type { AiImageRecord, InsertDestination, InsertImageCandidate, PendingInsertRequest } from './types';

export { markdownToTipTapNodes };

function pushLibraryFile(meta: FileMeta) {
  if (!library.files.some((f) => f.id === meta.id)) {
    library.files.push(meta);
  }
}

export function extractHtmlImages(html: string): { src: string; alt: string }[] {
  const seen = new Set<string>();
  const out: { src: string; alt: string }[] = [];
  if (!html.trim()) return out;
  const doc = new window.DOMParser().parseFromString(html, 'text/html');
  for (const img of Array.from(doc.querySelectorAll('img[src]'))) {
    const raw = img.getAttribute('src') ?? '';
    const src = safeImageSrc(raw);
    if (src && !seen.has(src)) {
      seen.add(src);
      out.push({ src, alt: (img.getAttribute('alt') ?? '').trim() });
    }
  }
  return out;
}

export function collectInsertImages(
  markdown: string,
  messageImages: AiImageRecord[] = [],
  html?: string,
): InsertImageCandidate[] {
  const out: InsertImageCandidate[] = [];
  const seen = new Set<string>();

  for (const img of messageImages) {
    if (img.source === 'attachment' && !img.dataUrl && !img.stored) continue;
    const key = `rec:${img.id}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({
      key,
      kind: 'record',
      src: img.stored ? fileUrl(img.stored) : img.dataUrl,
      alt: img.alt || 'AI image',
      record: img,
    });
  }

  const fromText = html ? extractHtmlImages(html) : extractMarkdownImages(markdown);
  for (const img of fromText) {
    const key = `url:${img.src}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const kind = storedName(img.src)
      ? 'tdfile'
      : img.src.startsWith('data:image/')
        ? 'data'
        : 'remote';
    out.push({
      key,
      kind,
      src: img.src,
      alt: img.alt || 'image',
    });
  }

  return out;
}

interface ImportedImages {
  byKey: Map<string, FileMeta>;
}

async function importApprovedImages(
  candidates: InsertImageCandidate[],
  checkedKeys: Set<string>,
): Promise<ImportedImages> {
  const byKey = new Map<string, FileMeta>();

  for (const cand of candidates) {
    if (!checkedKeys.has(cand.key)) continue;

    if (cand.kind === 'tdfile') {
      const stored = storedName(cand.src);
      if (stored) {
        const existing = library.files.find((f) => f.stored === stored);
        const ts = Date.now();
        byKey.set(
          cand.key,
          existing ?? {
            id: '',
            name: cand.alt || stored,
            stored,
            mime: 'image/png',
            size: 0,
            createdAt: ts,
            updatedAt: ts,
            deletedAt: null,
            missing: false,
            tags: [],
          },
        );
      }
      continue;
    }

    if (cand.kind === 'record' && cand.record) {
      const rec = cand.record;
      if (rec.stored) {
        const existing = library.files.find((f) => f.stored === rec.stored || f.id === rec.fileId);
        if (existing) {
          byKey.set(cand.key, existing);
          continue;
        }
      }
      const meta = await api.aiSaveImageBytes(rec.dataUrl, rec.mime, cand.alt, rec.id);
      rec.fileId = meta.id;
      rec.stored = meta.stored;
      pushLibraryFile(meta);
      byKey.set(cand.key, meta);
      continue;
    }

    if (cand.kind === 'data') {
      const m = /^data:(image\/[a-z0-9.+-]+);base64,/i.exec(cand.src);
      const mime = m?.[1]?.toLowerCase() ?? 'image/png';
      const meta = await api.aiSaveImageBytes(cand.src, mime, cand.alt);
      pushLibraryFile(meta);
      byKey.set(cand.key, meta);
      continue;
    }

    if (cand.kind === 'remote') {
      const meta = await api.aiFetchImage(cand.src, cand.alt);
      pushLibraryFile(meta);
      byKey.set(cand.key, meta);
    }
  }

  return { byKey };
}

function markdownToNodes(
  markdown: string,
  checkedKeys: Set<string>,
  imported: ImportedImages,
  extraImages: InsertImageCandidate[],
): JSONContent[] {
  const nodes = markdownToTipTapNodes(markdown, (key) => {
    if (!checkedKeys.has(key)) return null;
    const meta = imported.byKey.get(key);
    return meta ? fileNode(meta) : null;
  });

  for (const img of extraImages) {
    if (!checkedKeys.has(img.key)) continue;
    const meta = imported.byKey.get(img.key);
    if (meta) nodes.push(fileNode(meta));
  }

  return nodes;
}

function htmlToSlice(
  html: string,
  fallbackText: string,
  checkedKeys: Set<string>,
  imported: ImportedImages,
  editor: Editor,
): Slice | null {
  const doc = new window.DOMParser().parseFromString(html, 'text/html');
  for (const bad of Array.from(
    doc.querySelectorAll('script, style, iframe, object, embed, noscript, form'),
  )) {
    bad.remove();
  }
  for (const el of Array.from(doc.body.querySelectorAll('*'))) {
    for (const attr of Array.from(el.attributes)) {
      if (attr.name.toLowerCase().startsWith('on')) el.removeAttribute(attr.name);
      if (
        (attr.name === 'href' || attr.name === 'xlink:href') &&
        /^\s*(?:javascript|vbscript|data):/i.test(attr.value)
      ) {
        el.removeAttribute(attr.name);
      }
    }
  }
  for (const img of Array.from(doc.body.querySelectorAll('img'))) {
    const src = safeImageSrc(img.getAttribute('src') ?? '');
    if (!src) {
      img.remove();
      continue;
    }
    const key = `url:${src}`;
    if (!checkedKeys.has(key)) {
      img.remove();
      continue;
    }
    const meta = imported.byKey.get(key);
    if (!meta) {
      img.remove();
      continue;
    }
    img.setAttribute('src', fileUrl(meta.stored));
    img.setAttribute('alt', meta.name.replace(/\.[^.]+$/, ''));
  }

  const slice = PMDOMParser.fromSchema(editor.schema).parseSlice(doc.body);
  if (slice.size > 0) return slice;
  if (!fallbackText.trim()) return null;
  const fallbackNodes = markdownToNodes(fallbackText, checkedKeys, imported, []);
  if (!fallbackNodes.length) return null;
  const pmNodes = fallbackNodes.map((n) => editor.schema.nodeFromJSON(n));
  return new Slice(Fragment.fromArray(pmNodes), 0, 0);
}

function applySingleTransaction(
  editor: Editor,
  dest: InsertDestination,
  nodes: JSONContent[] | null,
  htmlSlice: Slice | null,
) {
  const { state, view } = editor;
  const tr = state.tr;

  if (htmlSlice) {
    if (dest === 'end') {
      const endPos = state.doc.content.size;
      const isOnlyEmpty =
        state.doc.childCount === 1 &&
        state.doc.firstChild?.type.name === 'paragraph' &&
        state.doc.firstChild.content.size === 0;
      if (isOnlyEmpty) tr.replaceRange(0, endPos, htmlSlice);
      else tr.replace(endPos, endPos, htmlSlice);
      tr.setSelection(TextSelection.near(tr.doc.resolve(tr.doc.content.size), -1));
    } else if (dest === 'replace' && !state.selection.empty) {
      tr.replaceSelection(htmlSlice);
    } else {
      const pos = state.selection.empty ? state.selection.from : state.selection.to;
      tr.replace(pos, pos, htmlSlice);
      tr.setSelection(TextSelection.near(tr.doc.resolve(tr.mapping.map(pos)), -1));
    }
    tr.scrollIntoView();
    view.dispatch(tr);
    view.focus();
    return;
  }

  if (!nodes || !nodes.length) return;
  const pmNodes: PMNode[] = [];
  for (const jsonNode of nodes) {
    pmNodes.push(state.schema.nodeFromJSON(jsonNode));
  }
  const frag = Fragment.fromArray(pmNodes);
  const slice = new Slice(frag, 0, 0);
  const singleInlinePara =
    pmNodes.length === 1 && pmNodes[0].type.name === 'paragraph' && pmNodes[0].content.size > 0;

  if (dest === 'replace' && !state.selection.empty) {
    if (singleInlinePara && state.selection.$from.sameParent(state.selection.$to)) {
      tr.replaceSelection(new Slice(pmNodes[0].content, 0, 0));
    } else {
      tr.replaceSelection(slice);
    }
  } else if (dest === 'end') {
    const endPos = state.doc.content.size;
    const isOnlyEmpty =
      state.doc.childCount === 1 &&
      state.doc.firstChild?.type.name === 'paragraph' &&
      state.doc.firstChild.content.size === 0;
    if (isOnlyEmpty) {
      tr.replaceWith(0, endPos, frag);
    } else {
      tr.insert(endPos, frag);
    }
    tr.setSelection(TextSelection.near(tr.doc.resolve(tr.doc.content.size), -1));
  } else {
    // At cursor
    const $from = state.selection.$from;
    const emptyTopPara =
      state.selection.empty &&
      $from.depth === 1 &&
      $from.parent.type.name === 'paragraph' &&
      $from.parent.content.size === 0;
    if (emptyTopPara) {
      tr.replaceWith($from.before(), $from.after(), frag);
      const mapped = Math.min(tr.doc.content.size, $from.before() + frag.size);
      tr.setSelection(TextSelection.near(tr.doc.resolve(mapped), -1));
    } else if (singleInlinePara && $from.parent.isTextblock) {
      const pos = state.selection.empty ? state.selection.from : state.selection.to;
      tr.replace(pos, pos, new Slice(pmNodes[0].content, 0, 0));
      const mapped = Math.min(tr.doc.content.size, pos + pmNodes[0].content.size);
      tr.setSelection(TextSelection.near(tr.doc.resolve(mapped), -1));
    } else if ($from.depth >= 1) {
      const after = $from.after(1);
      tr.insert(after, frag);
      const mapped = Math.min(tr.doc.content.size, after + frag.size);
      tr.setSelection(TextSelection.near(tr.doc.resolve(mapped), -1));
    } else {
      tr.insert(state.selection.to, frag);
    }
  }

  tr.scrollIntoView();
  view.dispatch(tr);
  view.focus();
}

export async function executeInsert(
  req: PendingInsertRequest,
  dest: InsertDestination,
  checkedKeys: Set<string>,
): Promise<boolean> {
  const entry = activeEditor.target();
  if (!entry || entry.editor.isDestroyed) {
    throw new Error(t('ai.insert.noEditorError'));
  }

  const imported = await importApprovedImages(req.images, checkedKeys);
  const extraRecordImgs = req.images.filter((c) => c.kind === 'record');

  let nodes: JSONContent[] | null = null;
  let htmlSlice: Slice | null = null;

  if (req.mode === 'image') {
    nodes = [];
    for (const cand of req.images) {
      if (!checkedKeys.has(cand.key)) continue;
      const meta = imported.byKey.get(cand.key);
      if (meta) nodes.push(fileNode(meta));
    }
    if (!nodes.length) throw new Error(t('ai.insert.nothingSelected'));
  } else if (req.mode === 'html' && req.html) {
    htmlSlice = htmlToSlice(req.html, req.markdown, checkedKeys, imported, entry.editor);
    if (!htmlSlice) throw new Error(t('ai.insert.nothingSelected'));
  } else {
    nodes = markdownToNodes(req.markdown, checkedKeys, imported, extraRecordImgs);
    if (!nodes.length) throw new Error(t('ai.insert.nothingSelected'));
  }

  applySingleTransaction(entry.editor, dest, nodes, htmlSlice);

  // Immediately flush editor JSON/text to SQLite so search, todos, flashcards,
  // backlinks, and Files usage reflect the inserted blocks at once.
  window.dispatchEvent(new Event('td:flush'));
  void library.refreshUsage();

  if (req.messageId) {
    await api.aiMarkAdded(req.messageId, true).catch(() => {});
  }
  ui.toast(t('ai.insert.toastAdded'));
  return true;
}
