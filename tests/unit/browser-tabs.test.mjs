import test from 'node:test';
import assert from 'node:assert/strict';
import {
  createBrowserTabId,
  formatBrowserTabTitle,
  isBrowserTabId,
  isLoopbackHost,
  normalizeBrowserInput,
  parseYouTubeVideoId,
  sanitizeStoredBrowserUrl,
  youTubeEmbedUrl,
} from '../../src/lib/ai/browserTabs.ts';

test('isBrowserTabId validates tab-<id> pattern strictly', () => {
  assert.equal(isBrowserTabId('tab-1'), true);
  assert.equal(isBrowserTabId('tab-m1abc_2-z'), true);
  assert.equal(isBrowserTabId('tab-' + 'a'.repeat(24)), true);

  assert.equal(isBrowserTabId('tab-' + 'a'.repeat(25)), false);
  assert.equal(isBrowserTabId('tab-'), false);
  assert.equal(isBrowserTabId('tab-UPPER'), false);
  assert.equal(isBrowserTabId('tab-has space'), false);
  assert.equal(isBrowserTabId('chatgpt'), false);
  assert.equal(isBrowserTabId(''), false);
  assert.equal(isBrowserTabId(null), false);
});

test('createBrowserTabId generates unique valid IDs', () => {
  const seen = new Set();
  for (let i = 0; i < 20; i++) {
    const id = createBrowserTabId(seen);
    assert.equal(isBrowserTabId(id), true);
    assert.equal(seen.has(id), false);
    seen.add(id);
  }
});

test('normalizeBrowserInput handles HTTPS, HTTP upgrades, loopback, schemeless domains, and searches', () => {
  assert.deepEqual(normalizeBrowserInput(''), { ok: false, error: 'empty' });
  assert.deepEqual(normalizeBrowserInput('   '), { ok: false, error: 'empty' });

  // Direct HTTPS URL
  assert.deepEqual(normalizeBrowserInput('https://www.youtube.com/watch?v=dQw4w9WgXcQ'), {
    ok: true,
    url: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
    kind: 'url',
  });

  // Remote HTTP upgrades to HTTPS
  assert.deepEqual(normalizeBrowserInput('http://example.com/docs?a=1'), {
    ok: true,
    url: 'https://example.com/docs?a=1',
    kind: 'url',
  });

  // Loopback HTTP stays HTTP
  assert.deepEqual(normalizeBrowserInput('http://localhost:5173/notes'), {
    ok: true,
    url: 'http://localhost:5173/notes',
    kind: 'url',
  });
  assert.deepEqual(normalizeBrowserInput('http://127.0.0.1:8080/'), {
    ok: true,
    url: 'http://127.0.0.1:8080/',
    kind: 'url',
  });
  assert.deepEqual(normalizeBrowserInput('http://[::1]:3000/test'), {
    ok: true,
    url: 'http://[::1]:3000/test',
    kind: 'url',
  });

  // Schemeless domain.tld -> https://
  assert.deepEqual(normalizeBrowserInput('en.wikipedia.org/wiki/POSIX'), {
    ok: true,
    url: 'https://en.wikipedia.org/wiki/POSIX',
    kind: 'url',
  });
  assert.deepEqual(normalizeBrowserInput('youtube.com'), {
    ok: true,
    url: 'https://youtube.com/',
    kind: 'url',
  });

  // Schemeless loopback -> http://
  assert.deepEqual(normalizeBrowserInput('localhost:1420'), {
    ok: true,
    url: 'http://localhost:1420/',
    kind: 'url',
  });
  assert.deepEqual(normalizeBrowserInput('127.0.0.1:8000/api'), {
    ok: true,
    url: 'http://127.0.0.1:8000/api',
    kind: 'url',
  });

  // Search queries -> DuckDuckGo
  assert.deepEqual(normalizeBrowserInput('rust traits and lifetimes'), {
    ok: true,
    url: 'https://duckduckgo.com/?q=rust%20traits%20and%20lifetimes',
    kind: 'search',
  });
  assert.deepEqual(normalizeBrowserInput('osdev'), {
    ok: true,
    url: 'https://duckduckgo.com/?q=osdev',
    kind: 'search',
  });
});

test('normalizeBrowserInput blocks dangerous schemes', () => {
  for (const bad of [
    'javascript:alert(1)',
    'JAVASCRIPT:void(0)',
    'file:///etc/passwd',
    'tdfile://localhost/secret.png',
    'data:text/html,<script>alert(1)</script>',
    'blob:https://example.com/123',
    'about:blank',
    'vbscript:msgbox(1)',
    'ftp://files.example.com/archive.zip',
  ]) {
    assert.deepEqual(normalizeBrowserInput(bad), { ok: false, error: 'blocked_scheme' });
  }
});

test('isLoopbackHost and sanitizeStoredBrowserUrl handle loopback and scheme rules', () => {
  assert.equal(isLoopbackHost('localhost'), true);
  assert.equal(isLoopbackHost('127.0.0.1'), true);
  assert.equal(isLoopbackHost('[::1]'), true);
  assert.equal(isLoopbackHost('::1'), true);
  assert.equal(isLoopbackHost('example.com'), false);

  assert.equal(sanitizeStoredBrowserUrl('https://developer.mozilla.org/en-US/'), 'https://developer.mozilla.org/en-US/');
  assert.equal(sanitizeStoredBrowserUrl('http://localhost:3000/'), 'http://localhost:3000/');
  assert.equal(sanitizeStoredBrowserUrl('http://example.com/'), '');
  assert.equal(sanitizeStoredBrowserUrl('javascript:alert(1)'), '');
  assert.equal(sanitizeStoredBrowserUrl('file:///etc/hosts'), '');
});

test('parseYouTubeVideoId and youTubeEmbedUrl extract IDs across URL formats', () => {
  assert.equal(parseYouTubeVideoId('https://www.youtube.com/watch?v=dQw4w9WgXcQ'), 'dQw4w9WgXcQ');
  assert.equal(parseYouTubeVideoId('https://m.youtube.com/watch?time_continue=5&v=dQw4w9WgXcQ'), 'dQw4w9WgXcQ');
  assert.equal(parseYouTubeVideoId('https://youtu.be/dQw4w9WgXcQ?t=42'), 'dQw4w9WgXcQ');
  assert.equal(parseYouTubeVideoId('https://www.youtube.com/shorts/abcdefghijk'), 'abcdefghijk');
  assert.equal(parseYouTubeVideoId('https://www.youtube.com/embed/12345678901'), '12345678901');
  assert.equal(parseYouTubeVideoId('https://www.youtube.com/live/AbCdEfGhIjK'), 'AbCdEfGhIjK');

  assert.equal(parseYouTubeVideoId('https://www.youtube.com/results?search_query=rust'), null);
  assert.equal(parseYouTubeVideoId('https://example.com/watch?v=dQw4w9WgXcQ'), null);
  assert.equal(parseYouTubeVideoId('not a url'), null);

  assert.equal(youTubeEmbedUrl('dQw4w9WgXcQ'), 'https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ');
});

test('formatBrowserTabTitle prefers pageTitle, then hostname without www., else New tab', () => {
  assert.equal(formatBrowserTabTitle('https://www.youtube.com/watch?v=dQw4w9WgXcQ', 'MIT Lecture 1 - YouTube'), 'MIT Lecture 1 - YouTube');
  assert.equal(formatBrowserTabTitle('https://www.youtube.com/watch?v=dQw4w9WgXcQ', ''), 'youtube.com');
  assert.equal(formatBrowserTabTitle('https://en.wikipedia.org/wiki/POSIX', null), 'en.wikipedia.org');
  assert.equal(formatBrowserTabTitle('', ''), 'New tab');
});

