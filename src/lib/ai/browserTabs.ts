import type { BrowserTabId } from './types';

export const MAX_BROWSER_TABS = 12;

const BROWSER_TAB_ID_RE = /^tab-[a-z0-9_-]{1,24}$/;

const BLOCKED_SCHEMES = [
  'javascript:',
  'file:',
  'tdfile:',
  'data:',
  'blob:',
  'about:',
  'vbscript:',
] as const;

export interface QuickLaunchSite {
  id: 'youtube' | 'duckduckgo' | 'wikipedia' | 'mdn';
  label: string;
  url: string;
  subtitle: string;
}

export const QUICK_LAUNCH_SITES: QuickLaunchSite[] = [
  {
    id: 'youtube',
    label: 'YouTube',
    url: 'https://www.youtube.com',
    subtitle: 'Lectures & videos',
  },
  {
    id: 'duckduckgo',
    label: 'DuckDuckGo',
    url: 'https://duckduckgo.com',
    subtitle: 'Private web search',
  },
  {
    id: 'wikipedia',
    label: 'Wikipedia',
    url: 'https://en.wikipedia.org',
    subtitle: 'Encyclopedia',
  },
  {
    id: 'mdn',
    label: 'MDN',
    url: 'https://developer.mozilla.org',
    subtitle: 'Web & CS docs',
  },
];

export function isBrowserTabId(value: unknown): value is BrowserTabId {
  return typeof value === 'string' && BROWSER_TAB_ID_RE.test(value);
}

export function createBrowserTabId(existingIds?: Iterable<string>): BrowserTabId {
  const used = new Set(existingIds ?? []);
  for (let attempt = 0; attempt < 16; attempt++) {
    const timePart = Date.now().toString(36).slice(-6);
    const randPart = Math.random().toString(36).slice(2, 8);
    const candidate = `tab-${timePart}${randPart}` as BrowserTabId;
    if (isBrowserTabId(candidate) && !used.has(candidate)) {
      return candidate;
    }
  }
  const fallback = `tab-${Math.random().toString(36).slice(2, 10)}` as BrowserTabId;
  return fallback;
}

export function isLoopbackHost(host: string): boolean {
  const lower = host.trim().toLowerCase();
  return lower === 'localhost' || lower === '127.0.0.1' || lower === '[::1]' || lower === '::1';
}

export type NormalizeBrowserResult =
  | { ok: true; url: string; kind: 'url' | 'search' }
  | { ok: false; error: 'empty' | 'blocked_scheme' };

const EXPLICIT_OTHER_SCHEME_RE = /^[a-z][a-z0-9+.-]*:\/\//i;
const SCHEMELESS_LOOPBACK_RE = /^(localhost|127\.0\.0\.1|\[::1\])(:\d{1,5})?([/?#].*)?$/i;
const SCHEMELESS_DOMAIN_RE = /^(?:[a-z0-9-]+\.)+[a-z]{2,}(?::\d{1,5})?(?:[/?#].*)?$/i;

export function normalizeBrowserInput(raw: string): NormalizeBrowserResult {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { ok: false, error: 'empty' };
  }

  const lower = trimmed.toLowerCase();
  for (const scheme of BLOCKED_SCHEMES) {
    if (lower.startsWith(scheme)) {
      return { ok: false, error: 'blocked_scheme' };
    }
  }

  if (lower.startsWith('https://')) {
    try {
      const parsed = new URL(trimmed);
      if (parsed.hostname) {
        return { ok: true, url: parsed.href, kind: 'url' };
      }
    } catch {
      /* fall through to search if malformed */
    }
  }

  if (lower.startsWith('http://')) {
    try {
      const parsed = new URL(trimmed);
      if (parsed.hostname) {
        if (!isLoopbackHost(parsed.hostname)) {
          parsed.protocol = 'https:';
        }
        return { ok: true, url: parsed.href, kind: 'url' };
      }
    } catch {
      /* fall through */
    }
  }

  if (EXPLICIT_OTHER_SCHEME_RE.test(trimmed)) {
    return { ok: false, error: 'blocked_scheme' };
  }

  if (!/\s/.test(trimmed)) {
    if (SCHEMELESS_LOOPBACK_RE.test(trimmed)) {
      try {
        const parsed = new URL(`http://${trimmed}`);
        if (parsed.hostname && isLoopbackHost(parsed.hostname)) {
          return { ok: true, url: parsed.href, kind: 'url' };
        }
      } catch {
        /* fall through */
      }
    }

    if (SCHEMELESS_DOMAIN_RE.test(trimmed)) {
      try {
        const parsed = new URL(`https://${trimmed}`);
        if (parsed.hostname) {
          return { ok: true, url: parsed.href, kind: 'url' };
        }
      } catch {
        /* fall through */
      }
    }
  }

  return {
    ok: true,
    url: `https://duckduckgo.com/?q=${encodeURIComponent(trimmed)}`,
    kind: 'search',
  };
}

export function sanitizeStoredBrowserUrl(raw: unknown): string {
  if (typeof raw !== 'string' || !raw.trim()) return '';
  try {
    const parsed = new URL(raw.trim());
    if (parsed.protocol === 'https:' && parsed.hostname) return parsed.href;
    if (parsed.protocol === 'http:' && parsed.hostname && isLoopbackHost(parsed.hostname)) {
      return parsed.href;
    }
  } catch {
    /* ignore invalid URL */
  }
  return '';
}

const YOUTUBE_VIDEO_ID_RE = /^[A-Za-z0-9_-]{11}$/;

export function parseYouTubeVideoId(rawUrl: string): string | null {
  if (!rawUrl || !rawUrl.trim()) return null;
  let parsed: URL;
  try {
    parsed = new URL(rawUrl.trim());
  } catch {
    return null;
  }
  if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return null;

  const host = parsed.hostname.toLowerCase().replace(/^(?:www|m|music)\./, '');
  if (host === 'youtu.be') {
    const seg = parsed.pathname.split('/').filter(Boolean)[0] ?? '';
    return YOUTUBE_VIDEO_ID_RE.test(seg) ? seg : null;
  }

  if (host === 'youtube.com' || host === 'youtube-nocookie.com') {
    const parts = parsed.pathname.split('/').filter(Boolean);
    if (parts[0] === 'watch' || parts.length === 0) {
      const v = parsed.searchParams.get('v') ?? '';
      return YOUTUBE_VIDEO_ID_RE.test(v) ? v : null;
    }
    if (['shorts', 'embed', 'live', 'v'].includes(parts[0]) && parts[1]) {
      return YOUTUBE_VIDEO_ID_RE.test(parts[1]) ? parts[1] : null;
    }
  }

  return null;
}

export function youTubeEmbedUrl(videoId: string): string {
  return `https://www.youtube-nocookie.com/embed/${encodeURIComponent(videoId)}`;
}

export function formatBrowserTabTitle(url: string, pageTitle?: string | null): string {
  const cleanTitle = (pageTitle ?? '').trim();
  if (cleanTitle) return cleanTitle;
  const cleanUrl = (url ?? '').trim();
  if (!cleanUrl) return 'New tab';
  try {
    const parsed = new URL(cleanUrl);
    const host = parsed.hostname.replace(/^www\./i, '');
    if (host) return host;
  } catch {
    /* ignore */
  }
  return 'New tab';
}

