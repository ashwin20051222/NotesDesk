/**
 * Safe Markdown + LaTeX AST parser used to render AI answers inside the
 * side panel and in the Add-to-note approval preview without using `{@html}`.
 */

export type InlineRun =
  | { type: 'text'; text: string }
  | { type: 'code'; text: string }
  | { type: 'math'; latex: string }
  | { type: 'bold'; children: InlineRun[] }
  | { type: 'italic'; children: InlineRun[] }
  | { type: 'strike'; children: InlineRun[] }
  | { type: 'highlight'; children: InlineRun[] }
  | { type: 'link'; href: string; label: string }
  | { type: 'image'; src: string; alt: string };

export interface ListItemNode {
  runs: InlineRun[];
  children: RenderBlock[];
}

export interface TaskItemNode {
  checked: boolean;
  runs: InlineRun[];
  children: RenderBlock[];
}

export type Align = 'left' | 'center' | 'right' | null;

export type RenderBlock =
  | { type: 'heading'; level: 1 | 2 | 3 | 4; runs: InlineRun[] }
  | { type: 'paragraph'; runs: InlineRun[] }
  | { type: 'code'; language: string; code: string }
  | { type: 'math'; latex: string }
  | { type: 'hr' }
  | { type: 'blockquote'; blocks: RenderBlock[] }
  | { type: 'bulletList'; items: ListItemNode[] }
  | { type: 'orderedList'; start: number; items: ListItemNode[] }
  | { type: 'taskList'; items: TaskItemNode[] }
  | { type: 'table'; headers: InlineRun[][]; aligns: Align[]; rows: InlineRun[][][] }
  | { type: 'image'; src: string; alt: string }
  | { type: 'flashcard'; front: InlineRun[]; back: InlineRun[] };

const SAFE_LINK_PROTO = /^(?:https?:|mailto:)/i;
const SAFE_DATA_IMAGE = /^data:image\/(?:png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$/i;
const SAFE_TDFILE = /^(?:https?:\/\/tdfile\.localhost\/|tdfile:\/\/localhost\/)[A-Za-z0-9.]+$/;

export function safeHref(raw: string): string | null {
  const s = raw.trim();
  if (!s) return null;
  if (SAFE_LINK_PROTO.test(s)) return s;
  return null;
}

export function safeImageSrc(raw: string): string | null {
  const s = raw.trim();
  if (!s) return null;
  if (/^https?:\/\//i.test(s)) return s;
  if (SAFE_TDFILE.test(s)) return s;
  if (SAFE_DATA_IMAGE.test(s)) return s;
  return null;
}

function closingParenMath(s: string, from: number): number {
  let depth = 0;
  for (let i = from; i < s.length; i++) {
    if (s[i] === '\\' && i + 1 < s.length) {
      if (s[i + 1] === ')') {
        if (depth === 0) return i;
        depth--;
      } else if (s[i + 1] === '(') depth++;
      i++;
      continue;
    }
    if (s[i] === '(') depth++;
    else if (s[i] === ')' && depth > 0) depth--;
  }
  return -1;
}

function closingDollar(s: string, from: number): number {
  for (let i = from; i < s.length; i++) {
    if (s[i] === '\\') {
      i++;
      continue;
    }
    if (s[i] === '$' && s[i + 1] !== '$') return i;
    if (s[i] === '\n') return -1;
  }
  return -1;
}

const isWordChar = (ch: string | undefined) => !!ch && /[\p{L}\p{N}]/u.test(ch);

export function parseInlineRuns(text: string): InlineRun[] {
  const runs: InlineRun[] = [];
  let buf = '';
  const flush = () => {
    if (buf) {
      runs.push({ type: 'text', text: buf });
      buf = '';
    }
  };

  let i = 0;
  while (i < text.length) {
    // Escaped `$` -> literal `$`
    if (text[i] === '\\' && text[i + 1] === '$') {
      buf += '$';
      i += 2;
      continue;
    }
    // `\( ... \)`
    if (text[i] === '\\' && text[i + 1] === '(') {
      const end = closingParenMath(text, i + 2);
      if (end !== -1) {
        const latex = text.slice(i + 2, end).trim();
        if (latex) {
          flush();
          runs.push({ type: 'math', latex });
          i = end + 2;
          continue;
        }
      }
    }
    // `$ ... $` (non-empty, not starting/ending with space so `$5 and $10` stays prose)
    if (text[i] === '$' && text[i + 1] !== '$' && text[i + 1] && text[i + 1] !== ' ') {
      const end = closingDollar(text, i + 1);
      if (end !== -1 && text[end - 1] !== ' ') {
        const latex = text.slice(i + 1, end).trim();
        if (latex) {
          flush();
          runs.push({ type: 'math', latex });
          i = end + 1;
          continue;
        }
      }
    }
    // Backtick code
    if (text[i] === '`') {
      let ticks = 1;
      while (text[i + ticks] === '`') ticks++;
      const fence = '`'.repeat(ticks);
      const end = text.indexOf(fence, i + ticks);
      if (end !== -1) {
        flush();
        let inner = text.slice(i + ticks, end);
        if (inner.length >= 2 && inner.startsWith(' ') && inner.endsWith(' ')) inner = inner.slice(1, -1);
        runs.push({ type: 'code', text: inner });
        i = end + ticks;
        continue;
      }
    }
    // Markdown image `![alt](url)`
    if (text[i] === '!' && text[i + 1] === '[') {
      const m = /^!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/.exec(text.slice(i));
      if (m) {
        const src = safeImageSrc(m[2]);
        if (src) {
          flush();
          runs.push({ type: 'image', alt: m[1].trim(), src });
          i += m[0].length;
          continue;
        }
      }
    }
    // Markdown link `[label](url)`
    if (text[i] === '[') {
      const m = /^\[([^\]]+)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/.exec(text.slice(i));
      if (m) {
        const href = safeHref(m[2]);
        if (href) {
          flush();
          runs.push({ type: 'link', label: m[1], href });
          i += m[0].length;
          continue;
        }
      }
    }
    // Bold `**...**` or `__...__`
    if (
      (text.startsWith('**', i) || text.startsWith('__', i)) &&
      text[i + 2] &&
      !/\s/.test(text[i + 2])
    ) {
      const mark = text.slice(i, i + 2);
      const end = text.indexOf(mark, i + 2);
      if (end > i + 2 && !/\s/.test(text[end - 1])) {
        flush();
        runs.push({ type: 'bold', children: parseInlineRuns(text.slice(i + 2, end)) });
        i = end + 2;
        continue;
      }
    }
    // Strikethrough `~~...~~`
    if (text.startsWith('~~', i) && text[i + 2] && !/\s/.test(text[i + 2])) {
      const end = text.indexOf('~~', i + 2);
      if (end > i + 2 && !/\s/.test(text[end - 1])) {
        flush();
        runs.push({ type: 'strike', children: parseInlineRuns(text.slice(i + 2, end)) });
        i = end + 2;
        continue;
      }
    }
    // Highlight `==...==`
    if (text.startsWith('==', i) && text[i + 2] && !/\s/.test(text[i + 2])) {
      const end = text.indexOf('==', i + 2);
      if (end > i + 2 && !/\s/.test(text[end - 1])) {
        flush();
        runs.push({ type: 'highlight', children: parseInlineRuns(text.slice(i + 2, end)) });
        i = end + 2;
        continue;
      }
    }
    // Italic `*...*` or `_..._` (respect intraword underscores like `task_struct_t`)
    if (
      (text[i] === '*' || (text[i] === '_' && !isWordChar(text[i - 1]))) &&
      text[i + 1] &&
      text[i + 1] !== text[i] &&
      !/\s/.test(text[i + 1])
    ) {
      const ch = text[i];
      let end = -1;
      for (let j = i + 1; j < text.length; j++) {
        if (text[j] === '\\') {
          j++;
          continue;
        }
        if (text[j] === '`') {
          const close = text.indexOf('`', j + 1);
          if (close !== -1) j = close;
          continue;
        }
        if (text[j] === ch && text[j + 1] !== ch && !/\s/.test(text[j - 1])) {
          if (ch === '_' && isWordChar(text[j + 1])) continue;
          end = j;
          break;
        }
      }
      if (end !== -1) {
        flush();
        runs.push({ type: 'italic', children: parseInlineRuns(text.slice(i + 1, end)) });
        i = end + 1;
        continue;
      }
    }

    buf += text[i];
    i++;
  }
  flush();
  return runs;
}

function splitTableRow(line: string): string[] {
  const trimmed = line.trim().replace(/^\|/, '').replace(/\|$/, '');
  const cells: string[] = [];
  let cur = '';
  let escaped = false;
  for (const ch of trimmed) {
    if (escaped) {
      cur += ch;
      escaped = false;
      continue;
    }
    if (ch === '\\') {
      cur += ch;
      escaped = true;
      continue;
    }
    if (ch === '|') {
      cells.push(cur.trim());
      cur = '';
    } else {
      cur += ch;
    }
  }
  cells.push(cur.trim());
  return cells;
}

function parseTableSeparator(line: string, expectedCols: number): Align[] | null {
  if (!line.includes('|')) return null;
  const cols = splitTableRow(line);
  if (cols.length === 0 || (expectedCols > 0 && cols.length !== expectedCols)) return null;
  const aligns: Align[] = [];
  for (const raw of cols) {
    const c = raw.trim();
    if (!/^:?-{2,}:?$/.test(c)) return null;
    if (c.startsWith(':') && c.endsWith(':')) aligns.push('center');
    else if (c.endsWith(':')) aligns.push('right');
    else if (c.startsWith(':')) aligns.push('left');
    else aligns.push(null);
  }
  return aligns;
}

function indentOf(line: string): number {
  let n = 0;
  for (const ch of line) {
    if (ch === ' ') n++;
    else if (ch === '\t') n += 2;
    else break;
  }
  return n;
}

export function parseMarkdownBlocks(text: string): RenderBlock[] {
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  const blocks: RenderBlock[] = [];
  let i = 0;

  while (i < lines.length) {
    const raw = lines[i];
    const trim = raw.trim();
    if (!trim) {
      i++;
      continue;
    }

    // Fenced code block (handles unclosed fences cleanly during live streaming)
    const fence = /^(`{3,}|~{3,})\s*([^\s`~]*)\s*$/.exec(trim);
    if (fence) {
      const marker = fence[1];
      const fenceChar = marker[0];
      const language = fence[2] ?? '';
      const codeLines: string[] = [];
      i++;
      while (i < lines.length) {
        const closeMatch = lines[i].trim();
        if (
          closeMatch.startsWith(fenceChar.repeat(marker.length)) &&
          [...closeMatch].every((c) => c === fenceChar)
        ) {
          i++;
          break;
        }
        codeLines.push(lines[i]);
        i++;
      }
      blocks.push({ type: 'code', language, code: codeLines.join('\n') });
      continue;
    }

    // Single-line `\[...\]` or `$$...$$` display math
    if (trim.startsWith('\\[') && trim.endsWith('\\]') && trim.length > 4) {
      blocks.push({ type: 'math', latex: trim.slice(2, -2).trim() });
      i++;
      continue;
    }
    if (trim.startsWith('$$') && trim.endsWith('$$') && trim.length > 4) {
      blocks.push({ type: 'math', latex: trim.slice(2, -2).trim() });
      i++;
      continue;
    }

    // Multi-line display math `$$`, `\[`, or `\begin{equation|align|gather|multline}`
    if (trim === '$$' || trim === '\\[') {
      const closeTok = trim === '$$' ? '$$' : '\\]';
      const inner: string[] = [];
      i++;
      while (i < lines.length && lines[i].trim() !== closeTok) {
        inner.push(lines[i]);
        i++;
      }
      if (i < lines.length && lines[i].trim() === closeTok) i++;
      blocks.push({ type: 'math', latex: inner.join('\n').trim() });
      continue;
    }

    const envBegin = /^\\begin\{(equation|align|gather|multline)(\*?)\}/.exec(trim);
    if (envBegin) {
      const endTag = `\\end{${envBegin[1]}${envBegin[2]}}`;
      if (trim.includes(endTag)) {
        blocks.push({ type: 'math', latex: trim });
        i++;
        continue;
      }
      const inner = [raw];
      i++;
      while (i < lines.length) {
        inner.push(lines[i]);
        if (lines[i].trim().includes(endTag)) {
          i++;
          break;
        }
        i++;
      }
      blocks.push({ type: 'math', latex: inner.join('\n').trim() });
      continue;
    }

    // Heading
    const hd = /^(#{1,4})\s+(.+?)\s*$/.exec(trim);
    if (hd) {
      blocks.push({
        type: 'heading',
        level: hd[1].length as 1 | 2 | 3 | 4,
        runs: parseInlineRuns(hd[2]),
      });
      i++;
      continue;
    }

    // Horizontal rule
    if (/^(?:-{3,}|\*{3,}|_{3,})$/.test(trim)) {
      blocks.push({ type: 'hr' });
      i++;
      continue;
    }

    // GFM Pipe table
    if (raw.includes('|') && i + 1 < lines.length) {
      const headersRaw = splitTableRow(raw);
      const aligns = parseTableSeparator(lines[i + 1], headersRaw.length);
      if (aligns) {
        i += 2;
        const rows: InlineRun[][][] = [];
        while (i < lines.length && lines[i].trim() && lines[i].includes('|')) {
          const cells = splitTableRow(lines[i]);
          while (cells.length < headersRaw.length) cells.push('');
          rows.push(cells.slice(0, headersRaw.length).map(parseInlineRuns));
          i++;
        }
        blocks.push({
          type: 'table',
          headers: headersRaw.map(parseInlineRuns),
          aligns,
          rows,
        });
        continue;
      }
    }

    // Standalone image line `![alt](url)`
    const imgLine = /^!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)$/.exec(trim);
    if (imgLine) {
      const src = safeImageSrc(imgLine[2]);
      if (src) {
        blocks.push({ type: 'image', alt: imgLine[1].trim(), src });
        i++;
        continue;
      }
    }

    // Blockquote
    if (trim.startsWith('>')) {
      const quoteLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ''));
        i++;
      }
      blocks.push({ type: 'blockquote', blocks: parseMarkdownBlocks(quoteLines.join('\n')) });
      continue;
    }

    // Task list
    if (/^[-*+]\s+\[[ xX]\]\s+/.test(trim)) {
      const items: TaskItemNode[] = [];
      const baseIndent = indentOf(raw);
      while (i < lines.length) {
        const tLine = lines[i].trim();
        const tm = /^[-*+]\s+\[([ xX])\]\s+(.*)$/.exec(tLine);
        if (!tm || indentOf(lines[i]) < baseIndent) break;
        const checked = tm[1].toLowerCase() === 'x';
        const firstText = tm[2];
        i++;
        const childLines: string[] = [];
        while (i < lines.length && lines[i].trim() && indentOf(lines[i]) > baseIndent) {
          childLines.push(lines[i].slice(baseIndent + 2));
          i++;
        }
        items.push({
          checked,
          runs: parseInlineRuns(firstText),
          children: childLines.length ? parseMarkdownBlocks(childLines.join('\n')) : [],
        });
      }
      blocks.push({ type: 'taskList', items });
      continue;
    }

    // Unordered list
    if (/^[-*+]\s+/.test(trim)) {
      const items: ListItemNode[] = [];
      const baseIndent = indentOf(raw);
      while (i < lines.length) {
        const line = lines[i];
        const tLine = line.trim();
        const um = /^[-*+]\s+(.*)$/.exec(tLine);
        if (!um || /^[-*+]\s+\[[ xX]\]\s+/.test(tLine) || indentOf(line) !== baseIndent) break;
        i++;
        const childLines: string[] = [];
        while (i < lines.length && lines[i].trim() && indentOf(lines[i]) > baseIndent) {
          childLines.push(lines[i].slice(Math.min(lines[i].length, baseIndent + 2)));
          i++;
        }
        items.push({
          runs: parseInlineRuns(um[1]),
          children: childLines.length ? parseMarkdownBlocks(childLines.join('\n')) : [],
        });
      }
      blocks.push({ type: 'bulletList', items });
      continue;
    }

    // Ordered list
    const omStart = /^(\d+)[.)]\s+(.*)$/.exec(trim);
    if (omStart) {
      const start = Number(omStart[1]) || 1;
      const items: ListItemNode[] = [];
      const baseIndent = indentOf(raw);
      while (i < lines.length) {
        const line = lines[i];
        const om = /^(\d+)[.)]\s+(.*)$/.exec(line.trim());
        if (!om || indentOf(line) !== baseIndent) break;
        i++;
        const childLines: string[] = [];
        while (i < lines.length && lines[i].trim() && indentOf(lines[i]) > baseIndent) {
          childLines.push(lines[i].slice(Math.min(lines[i].length, baseIndent + 2)));
          i++;
        }
        items.push({
          runs: parseInlineRuns(om[2]),
          children: childLines.length ? parseMarkdownBlocks(childLines.join('\n')) : [],
        });
      }
      blocks.push({ type: 'orderedList', start, items });
      continue;
    }

    // Flashcard shorthand `front :: back`
    const fcSep = trim.indexOf(' :: ');
    if (fcSep > 0 && fcSep < trim.length - 4) {
      blocks.push({
        type: 'flashcard',
        front: parseInlineRuns(trim.slice(0, fcSep).trim()),
        back: parseInlineRuns(trim.slice(fcSep + 4).trim()),
      });
      i++;
      continue;
    }

    // Paragraph (join wrapped continuation lines unless interrupted by block starter)
    const paraLines = [raw];
    i++;
    while (i < lines.length) {
      const next = lines[i];
      const nt = next.trim();
      if (
        !nt ||
        /^(`{3,}|~{3,})/.test(nt) ||
        nt === '$$' ||
        nt === '\\[' ||
        /^\\begin\{(equation|align|gather|multline)/.test(nt) ||
        /^#{1,4}\s+/.test(nt) ||
        /^(?:-{3,}|\*{3,}|_{3,})$/.test(nt) ||
        nt.startsWith('>') ||
        /^[-*+]\s+/.test(nt) ||
        /^\d+[.)]\s+/.test(nt) ||
        /^!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)$/.test(nt) ||
        nt.includes(' :: ') ||
        (next.includes('|') && i + 1 < lines.length && parseTableSeparator(lines[i + 1], splitTableRow(next).length) !== null)
      ) {
        break;
      }
      paraLines.push(next);
      i++;
    }
    blocks.push({ type: 'paragraph', runs: parseInlineRuns(paraLines.join('\n')) });
  }

  return blocks;
}

/** Collects deduplicated safe image URLs referenced anywhere inside Markdown text. */
export function extractMarkdownImages(text: string): { src: string; alt: string }[] {
  const seen = new Set<string>();
  const out: { src: string; alt: string }[] = [];
  const walkRuns = (runs: InlineRun[]) => {
    for (const r of runs) {
      if (r.type === 'image') {
        if (!seen.has(r.src)) {
          seen.add(r.src);
          out.push({ src: r.src, alt: r.alt });
        }
      } else if (r.type === 'bold' || r.type === 'italic' || r.type === 'strike' || r.type === 'highlight') {
        walkRuns(r.children);
      }
    }
  };
  const walkBlocks = (blocks: RenderBlock[]) => {
    for (const b of blocks) {
      if (b.type === 'image') {
        if (!seen.has(b.src)) {
          seen.add(b.src);
          out.push({ src: b.src, alt: b.alt });
        }
      } else if (b.type === 'heading' || b.type === 'paragraph') {
        walkRuns(b.runs);
      } else if (b.type === 'flashcard') {
        walkRuns(b.front);
        walkRuns(b.back);
      } else if (b.type === 'blockquote') {
        walkBlocks(b.blocks);
      } else if (b.type === 'bulletList' || b.type === 'orderedList' || b.type === 'taskList') {
        for (const it of b.items) {
          walkRuns(it.runs);
          walkBlocks(it.children);
        }
      } else if (b.type === 'table') {
        b.headers.forEach(walkRuns);
        b.rows.forEach((row) => row.forEach(walkRuns));
      }
    }
  };
  walkBlocks(parseMarkdownBlocks(text));
  return out;
}

