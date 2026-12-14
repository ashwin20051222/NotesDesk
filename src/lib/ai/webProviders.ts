import { api } from '../api';
import { hasMath } from '../math/paste';
import { isBrowserTabId } from './browserTabs';
import { collectInsertImages } from './insert';
import { safeImageSrc } from './markdownRender';
import webSelectorsJson from './web_selectors.json';
import type { ClipboardSnapshot, PendingInsertRequest, WebProviderId, WebTabKey } from './types';

/**
 * Mirrored reference of Rust's Web-mode domain allow-list (`src-tauri/src/ai/web_policy.rs`).
 * Policy enforcement always runs in Rust (`decide_navigation_policy` / `decide_popup_policy`);
 * this table mirrors the built-in suffix sets so Settings / docs stay aligned.
 */
export const WEB_ALLOWLIST_MIRROR = {
  chatgpt: ['chatgpt.com', 'openai.com', 'oaistatic.com', 'oaiusercontent.com', 'auth.openai.com'],
  claude: ['claude.ai', 'claude.com', 'anthropic.com'],
  gemini: [
    'gemini.google.com',
    'google.com',
    'gstatic.com',
    'googleusercontent.com',
    'googleapis.com',
    'youtube.com',
    'recaptcha.net',
  ],
  googleSso: ['accounts.google.*', 'consent.google.*', 'myaccount.google.com', 'accounts.youtube.com'],
  appleSso: ['appleid.apple.com', 'idmsa.apple.com', 'apple.com', 'cdn-apple.com'],
  microsoftSso: [
    'login.microsoftonline.com',
    'login.live.com',
    'microsoft.com',
    'live.com',
    'microsoftonline.com',
    'msauth.net',
    'msftauth.net',
  ],
  antibot: [
    'hcaptcha.com',
    'challenges.cloudflare.com',
    'cloudflare.com',
    'arkoselabs.com',
    'funcaptcha.com',
    'turnstile.com',
  ],
} as const;

const BROAD_SUFFIXES = new Set([
  'com',
  'org',
  'net',
  'edu',
  'gov',
  'io',
  'ai',
  'co.uk',
  'co.in',
  'com.au',
  'co.jp',
  'org.uk',
]);

export function validateExtraDomain(
  raw: string,
): { ok: true; domain: string } | { ok: false; error: string } {
  const clean = raw.trim().replace(/\.+$/, '').toLowerCase();
  if (!clean) return { ok: false, error: 'empty' };
  if (/[:/?#@*\s]/.test(clean) || clean.includes('://')) {
    return { ok: false, error: `Invalid domain "${raw.trim()}"` };
  }
  const labels = clean.split('.');
  if (labels.length < 2 || BROAD_SUFFIXES.has(clean)) {
    return { ok: false, error: `Domain "${raw.trim()}" is too broad` };
  }
  for (const label of labels) {
    if (!label || label.length > 63 || !/^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(label)) {
      return { ok: false, error: `Invalid domain "${raw.trim()}"` };
    }
  }
  if (clean.length > 253) return { ok: false, error: `Domain "${raw.trim()}" is too long` };
  return { ok: true, domain: clean };
}

export function parseExtraDomainsText(text: string): { domains: string[]; errors: string[] } {
  const domains: string[] = [];
  const errors: string[] = [];
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue;
    const res = validateExtraDomain(line);
    if (res.ok) {
      if (!domains.includes(res.domain)) domains.push(res.domain);
    } else {
      errors.push(res.error);
    }
  }
  return { domains, errors };
}

export interface WebEvalPayload {
  ok: boolean;
  html?: string;
  text?: string;
  reason?: string;
}

const PROVIDER_REPLY_SELECTORS: Record<WebProviderId, string[]> = {
  chatgpt: [
    '[data-message-author-role="assistant"] .markdown',
    '[data-message-author-role="assistant"] .prose',
    '[data-message-author-role="assistant"]',
    'article[data-testid^="conversation-turn-"]:last-of-type .markdown',
  ],
  claude: [
    '.font-claude-response',
    '.font-claude-message',
    '[data-testid="assistant-message"]',
    '[data-is-streaming="false"] .prose',
  ],
  gemini: [
    'model-response message-content .markdown',
    'model-response .model-response-text',
    '.response-content .markdown',
    'message-content',
  ],
};

const BROWSER_PAGE_SELECTORS: string[] = [
  'article',
  'main',
  '#description-inner',
  '#mw-content-text',
  '.markdown-body',
  'body',
];

export interface ProviderSelectorAdapter {
  container: string[];
  message: string[];
  userExclude: string[];
  streaming: string[];
  stopStreamingGlobal: string[];
  content: string[];
  actionRow: string[];
  codeBlock: string[];
  adExclude: string[];
  composer?: string[];
}

export const WEB_PROVIDER_ADAPTER_DEFAULTS: Record<WebProviderId | 'browser', ProviderSelectorAdapter> =
  webSelectorsJson as unknown as Record<WebProviderId | 'browser', ProviderSelectorAdapter>;

/** Fallback HTML-to-Markdown converter preserving KaTeX annotations when isolated world is unavailable. */
export function htmlToMarkdownWithMath(html: string): string {
  if (!html.trim()) return '';
  if (typeof window === 'undefined' || typeof window.DOMParser !== 'function') {
    return html.trim();
  }
  const doc = new window.DOMParser().parseFromString(html, 'text/html');
  for (const noise of doc.body.querySelectorAll(
    'button, [role="button"], nav, svg, script, style, .sr-only, .visually-hidden, [data-td-ui="1"]',
  )) {
    noise.remove();
  }
  for (const k of doc.body.querySelectorAll('span.katex, math, mjx-container')) {
    const ann = k.querySelector('annotation[encoding="application/x-tex"]');
    const tex = (ann?.textContent || k.getAttribute('data-math') || '').trim();
    if (!tex) continue;
    const isDisp = !!k.closest('.katex-display') || k.getAttribute('display') === 'block';
    k.replaceWith(doc.createTextNode(isDisp ? `\n$$\n${tex}\n$$\n` : `$${tex}$`));
  }
  return (doc.body.innerText ?? doc.body.textContent ?? '').replace(/\n{3,}/g, '\n\n').trim();
}

function buildCloneCleanerJs(): string {
  return `
    const stripNoise = (root) => {
      for (const el of root.querySelectorAll('button, [role="button"], .sr-only, nav')) {
        el.remove();
      }
    };
    const extractReadableText = (root) => {
      const copy = root.cloneNode(true);
      stripNoise(copy);
      for (const k of copy.querySelectorAll('span.katex, math')) {
        const ann = k.querySelector('annotation[encoding="application/x-tex"]');
        const tex = (ann?.textContent || '').trim();
        if (!tex) continue;
        const isDisp = !!k.closest('.katex-display') || k.getAttribute('display') === 'block';
        k.replaceWith(document.createTextNode(isDisp ? '\\n$$\\n' + tex + '\\n$$\\n' : '$' + tex + '$'));
      }
      return (copy.innerText || copy.textContent || '').trim();
    };
  `;
}

export function extractSelectionScript(): string {
  return `(() => {
    try {
      const sel = window.getSelection();
      if (!sel || sel.isCollapsed || sel.rangeCount === 0) {
        return JSON.stringify({ ok: false, reason: 'empty' });
      }
      const wrap = document.createElement('div');
      for (let i = 0; i < sel.rangeCount; i++) {
        wrap.appendChild(sel.getRangeAt(i).cloneContents());
      }
      ${buildCloneCleanerJs()}
      stripNoise(wrap);
      const html = wrap.innerHTML.trim();
      const text = extractReadableText(wrap) || sel.toString().trim();
      if (!html && !text) return JSON.stringify({ ok: false, reason: 'empty' });
      return JSON.stringify({ ok: true, html, text });
    } catch (e) {
      return JSON.stringify({ ok: false, reason: String(e) });
    }
  })()`;
}

export function extractLastReplyScript(provider: WebTabKey): string {
  const selectors = JSON.stringify(
    isBrowserTabId(provider) ? BROWSER_PAGE_SELECTORS : PROVIDER_REPLY_SELECTORS[provider],
  );
  return `(() => {
    try {
      const selectors = ${selectors};
      let target = null;
      for (const sel of selectors) {
        const matches = Array.from(document.querySelectorAll(sel));
        for (let i = matches.length - 1; i >= 0; i--) {
          if ((matches[i].innerText || matches[i].textContent || '').trim().length > 0) {
            target = matches[i];
            break;
          }
        }
        if (target) break;
      }
      if (!target) return JSON.stringify({ ok: false, reason: 'missing' });
      const wrap = target.cloneNode(true);
      ${buildCloneCleanerJs()}
      stripNoise(wrap);
      const html = wrap.innerHTML.trim();
      const text = extractReadableText(target);
      if (!html && !text) return JSON.stringify({ ok: false, reason: 'missing' });
      return JSON.stringify({ ok: true, html, text });
    } catch (e) {
      return JSON.stringify({ ok: false, reason: String(e) });
    }
  })()`;
}

export function parseWebEvalResult(raw: string): WebEvalPayload {
  const trimmed = raw.trim();
  if (!trimmed || trimmed === 'undefined' || trimmed === 'null') {
    return { ok: false };
  }
  try {
    let parsed = JSON.parse(trimmed);
    if (typeof parsed === 'string') parsed = JSON.parse(parsed);
    if (parsed && typeof parsed === 'object') return parsed as WebEvalPayload;
  } catch {
    /* ignore */
  }
  return { ok: false };
}

function htmlPreviewText(html: string): string {
  const doc = new window.DOMParser().parseFromString(html, 'text/html');
  return (doc.body.textContent ?? '').replace(/\s+\n/g, '\n').trim();
}

export function buildWebInsertRequest(html: string, text: string): PendingInsertRequest | null {
  const cleanHtml = html.trim();
  const cleanText = text.trim();
  if (!cleanHtml && !cleanText) return null;

  const hasKatexOrMathML = /class=["'][^"']*\bkatex\b|<math[\s>]|data-math-/i.test(cleanHtml);
  const hasRichStructure = /<(table|h[1-6]|ul|ol|pre|blockquote|img)\b/i.test(cleanHtml);
  const preferMarkdown =
    cleanText.length > 0 && !hasKatexOrMathML && (hasMath(cleanText) || !hasRichStructure);

  if (preferMarkdown) {
    return {
      mode: 'markdown',
      markdown: cleanText,
      images: collectInsertImages(cleanText, []),
    };
  }

  return {
    mode: 'html',
    html: cleanHtml,
    markdown: cleanText || htmlPreviewText(cleanHtml),
    images: collectInsertImages(cleanText, [], cleanHtml),
  };
}

export async function readClipboardSnapshot(wantImage: boolean): Promise<ClipboardSnapshot> {
  const native = await api.aiReadClipboard(wantImage);
  if (native.nativeSupported) return native;

  // Browser / non-Linux fallback via Web Clipboard API
  const out: ClipboardSnapshot = {
    text: null,
    html: null,
    imageBase64: null,
    imageMime: null,
    nativeSupported: false,
  };
  try {
    if (navigator.clipboard?.read) {
      const items = await navigator.clipboard.read();
      for (const item of items) {
        if (wantImage && !out.imageBase64) {
          const imgType = item.types.find((t) =>
            ['image/png', 'image/jpeg', 'image/webp', 'image/gif'].includes(t),
          );
          if (imgType) {
            const blob = await item.getType(imgType);
            const dataUrl = await new Promise<string>((resolve) => {
              const r = new FileReader();
              r.onload = () => resolve(String(r.result ?? ''));
              r.readAsDataURL(blob);
            });
            out.imageBase64 = dataUrl.split(',')[1] ?? null;
            out.imageMime = imgType;
          }
        }
        if (!out.html && item.types.includes('text/html')) {
          out.html = await (await item.getType('text/html')).text();
        }
        if (!out.text && item.types.includes('text/plain')) {
          out.text = await (await item.getType('text/plain')).text();
        }
      }
    }
  } catch {
    /* ignore permission errors, try readText next */
  }
  if (!out.text && navigator.clipboard?.readText) {
    try {
      const txt = await navigator.clipboard.readText();
      if (txt.trim()) out.text = txt;
    } catch {
      /* ignore */
    }
  }
  return out;
}

export function buildClipboardImageRequest(snap: ClipboardSnapshot): PendingInsertRequest | null {
  if (snap.imageBase64 && snap.imageMime) {
    const mime = snap.imageMime;
    const src = `data:${mime};base64,${snap.imageBase64}`;
    return {
      mode: 'image',
      markdown: '',
      images: [{ key: 'clip:bitmap', kind: 'data', src, alt: 'Clipboard image' }],
    };
  }
  if (snap.html) {
    const imgs = collectInsertImages('', [], snap.html);
    if (imgs.length) {
      return { mode: 'image', markdown: '', images: imgs };
    }
  }
  if (snap.text) {
    const safe = safeImageSrc(snap.text.trim());
    if (safe) {
      return {
        mode: 'image',
        markdown: '',
        images: [
          {
            key: `url:${safe}`,
            kind: safe.startsWith('data:image/') ? 'data' : 'remote',
            src: safe,
            alt: 'Clipboard image',
          },
        ],
      };
    }
  }
  return null;
}

