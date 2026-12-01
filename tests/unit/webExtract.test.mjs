import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { formatWebExtractError } from '../../src/lib/ai/webErrors.ts';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');
const injectCode = fs.readFileSync(path.join(repoRoot, 'src-tauri/src/ai/web_inject.js'), 'utf8');
const selectorsJson = JSON.parse(
  fs.readFileSync(path.join(repoRoot, 'src/lib/ai/web_selectors.json'), 'utf8'),
);

/** Minimal DOM implementation supporting selectors used by web_inject.js + web_selectors.json. */
class MockText {
  constructor(value) {
    this.nodeType = 3;
    this.nodeValue = String(value ?? '');
    this.parentElement = null;
  }
  get textContent() {
    return this.nodeValue;
  }
  cloneNode() {
    return new MockText(this.nodeValue);
  }
}

class MockElement {
  constructor(tagName, attrs = {}, children = []) {
    this.nodeType = 1;
    this.tagName = tagName.toUpperCase();
    this.attrs = new Map();
    for (const [k, v] of Object.entries(attrs)) {
      if (v !== undefined && v !== null) this.attrs.set(k.toLowerCase(), String(v));
    }
    this.childNodes = [];
    this.parentElement = null;
    this.style = {};
    this.listeners = new Map();
    this.value = attrs.value ?? '';
    this.checked = Boolean(attrs.checked);
    this.isContentEditable = attrs.contenteditable === 'true';
    this.naturalWidth = typeof attrs.naturalWidth === 'number' ? attrs.naturalWidth : 0;
    this.naturalHeight = typeof attrs.naturalHeight === 'number' ? attrs.naturalHeight : 0;
    this._rect = attrs.rect ?? { left: 10, top: 20, width: 320, height: 180 };
    for (const ch of children) this.appendChild(ch);
  }

  get className() {
    return this.attrs.get('class') || '';
  }
  set className(val) {
    this.attrs.set('class', String(val));
  }
  get classList() {
    const self = this;
    const list = () => (self.attrs.get('class') || '').trim().split(/\s+/).filter(Boolean);
    return {
      contains: (c) => list().includes(c),
      add: (c) => {
        const s = new Set(list());
        s.add(c);
        self.attrs.set('class', Array.from(s).join(' '));
      },
      remove: (c) => {
        self.attrs.set('class', list().filter((x) => x !== c).join(' '));
      },
    };
  }
  get children() {
    return this.childNodes.filter((n) => n.nodeType === 1);
  }
  get firstElementChild() {
    return this.children[0] || null;
  }
  get textContent() {
    return this.childNodes.map((c) => c.textContent).join('');
  }
  set textContent(v) {
    this.childNodes = v ? [new MockText(v)] : [];
    for (const c of this.childNodes) c.parentElement = this;
  }
  get currentSrc() {
    return this.attrs.get('src') || '';
  }

  appendChild(ch) {
    if (typeof ch === 'string') ch = new MockText(ch);
    ch.parentElement = this;
    this.childNodes.push(ch);
    return ch;
  }
  remove() {
    if (!this.parentElement) return;
    this.parentElement.childNodes = this.parentElement.childNodes.filter((n) => n !== this);
    this.parentElement = null;
  }
  getAttribute(name) {
    return this.attrs.get(name.toLowerCase()) ?? null;
  }
  setAttribute(name, val) {
    const k = name.toLowerCase();
    this.attrs.set(k, String(val));
    if (k === 'contenteditable') this.isContentEditable = val === 'true';
  }
  removeAttribute(name) {
    this.attrs.delete(name.toLowerCase());
  }
  hasAttribute(name) {
    return this.attrs.has(name.toLowerCase());
  }
  getBoundingClientRect() {
    return this._rect;
  }
  focus() {
    this.focused = true;
  }
  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(fn);
  }
  dispatchEvent(ev) {
    this.dispatchedEvents = this.dispatchedEvents || [];
    this.dispatchedEvents.push(ev.type);
  }
  cloneNode(deep = true) {
    const attrs = Object.fromEntries(this.attrs.entries());
    const copy = new MockElement(this.tagName, {
      ...attrs,
      naturalWidth: this.naturalWidth,
      naturalHeight: this.naturalHeight,
      rect: this._rect,
    });
    if (deep) {
      for (const ch of this.childNodes) {
        copy.appendChild(ch.cloneNode(true));
      }
    }
    return copy;
  }
  matches(selectorList) {
    return selectorList.split(',').some((raw) => matchCompoundChain(this, raw.trim()));
  }
  closest(selectorList) {
    let cur = this;
    while (cur && cur.nodeType === 1) {
      if (cur.matches(selectorList)) return cur;
      cur = cur.parentElement;
    }
    return null;
  }
  querySelectorAll(selectorList) {
    const out = [];
    const walk = (node) => {
      for (const ch of node.children) {
        if (ch.matches(selectorList)) out.push(ch);
        walk(ch);
      }
    };
    walk(this);
    return out;
  }
  querySelector(selectorList) {
    return this.querySelectorAll(selectorList)[0] || null;
  }
}

function matchSimple(el, sel) {
  if (!sel || !el || el.nodeType !== 1) return false;
  let rem = sel;
  const tagMatch = /^([a-zA-Z][a-zA-Z0-9-]*)/.exec(rem);
  if (tagMatch) {
    if (el.tagName !== tagMatch[1].toUpperCase()) return false;
    rem = rem.slice(tagMatch[0].length);
  }
  while (rem.length > 0) {
    if (rem[0] === '#') {
      const m = /^#([a-zA-Z0-9_-]+)/.exec(rem);
      if (!m || el.getAttribute('id') !== m[1]) return false;
      rem = rem.slice(m[0].length);
    } else if (rem[0] === '.') {
      const m = /^\.([a-zA-Z0-9_-]+)/.exec(rem);
      if (!m || !el.classList.contains(m[1])) return false;
      rem = rem.slice(m[0].length);
    } else if (rem[0] === '[') {
      const end = rem.indexOf(']');
      if (end < 0) return false;
      const inside = rem.slice(1, end).trim();
      rem = rem.slice(end + 1);
      const m = /^([a-zA-Z0-9_-]+)(?:([*^$]?=)"([^"]*)")?(?:\s+i)?$/.exec(inside);
      if (!m) return false;
      const [, attr, op, expected] = m;
      const actual = el.getAttribute(attr);
      if (!op) {
        if (actual === null) return false;
      } else {
        if (actual === null) return false;
        const ci = /\si$/i.test(inside);
        const a = ci ? actual.toLowerCase() : actual;
        const b = ci ? expected.toLowerCase() : expected;
        if (op === '=' && a !== b) return false;
        if (op === '*=' && !a.includes(b)) return false;
        if (op === '^=' && !a.startsWith(b)) return false;
        if (op === '$=' && !a.endsWith(b)) return false;
      }
    } else {
      return false;
    }
  }
  return true;
}

function matchCompoundChain(el, chain) {
  if (chain.startsWith(':scope > ')) {
    const part = chain.slice(':scope > '.length).trim();
    return matchSimple(el, part);
  }
  const parts = chain.trim().split(/\s+/);
  if (parts.length === 1) return matchSimple(el, parts[0]);
  if (!matchSimple(el, parts[parts.length - 1])) return false;
  let cur = el.parentElement;
  for (let i = parts.length - 2; i >= 0; i--) {
    while (cur && !matchSimple(cur, parts[i])) {
      cur = cur.parentElement;
    }
    if (!cur) return false;
    cur = cur.parentElement;
  }
  return true;
}

function loadInjectFor(provider, doc) {
  class MockTextArea {}
  class MockInput {}
  const ctx = {
    __TD_TEST_EXPORTS__: true,
    __TD_BOOT__: {
      nonce: '0123456789abcdef0123456789abcdef',
      provider,
      enabled: true,
      providers: { chatgpt: true, claude: true, gemini: true },
      features: { message: true, code: true, image: true, selection: true },
      style: 'icon',
      defaultAdapters: selectorsJson,
    },
    document: doc,
    window: { getSelection: () => null },
    getComputedStyle: () => ({ position: 'static', display: 'block', visibility: 'visible' }),
    Event: class {
      constructor(type, opts) {
        this.type = type;
        this.bubbles = Boolean(opts?.bubbles);
      }
    },
    HTMLTextAreaElement: MockTextArea,
    HTMLInputElement: MockInput,
    setTimeout,
    clearTimeout,
    fetch: undefined,
  };
  vm.createContext(ctx);
  vm.runInContext(injectCode, ctx);
  return ctx.__TD_WEB_INJECT__;
}

const el = (tag, attrs = {}, ...children) => new MockElement(tag, attrs, children.flat());

function makeDoc(mainChildren, extras = []) {
  const main = el('main', {}, mainChildren);
  const body = el('body', {}, [main, ...extras]);
  return {
    body,
    documentElement: body,
    createElement: (t) => el(t),
    querySelector: (s) => body.querySelector(s),
    querySelectorAll: (s) => body.querySelectorAll(s),
  };
}

test('ChatGPT fixture extracts headings, KaTeX math, table, code, images and strips ads/Sources/suggestions', async () => {
  const pngDataUrl = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAoMBgQmS7r0AAAAASUVORK5CYII=';
  const doc = makeDoc([
    el(
      'article',
      { 'data-testid': 'conversation-turn-2' },
      el(
        'div',
        { 'data-message-author-role': 'assistant' },
        el(
          'div',
          { class: 'markdown' },
          el('h2', {}, 'SPI Overview'),
          el(
            'p',
            {},
            'Clock frequency satisfies ',
            el('span', { class: 'katex' }, el('annotation', { encoding: 'application/x-tex' }, 'f_{sclk} \\le 20\\text{ MHz}')),
            '.',
          ),
          el('span', { class: 'katex-display' }, el('annotation', { encoding: 'application/x-tex' }, 'V = I R')),
          el(
            'table',
            {},
            el('tr', {}, el('th', {}, 'Mode'), el('th', {}, 'CPOL')),
            el('tr', {}, el('td', {}, '0'), el('td', {}, '0')),
          ),
          el('pre', {}, el('code', { class: 'language-c' }, 'spi_init();')),
          el('img', { src: pngDataUrl, alt: 'SPI timing', width: '400', height: '240' }),
          el('aside', { 'aria-label': 'Sponsored' }, el('p', {}, 'Buy Acme Hardware Now!')),
          el('div', { 'data-testid': 'sources-footer' }, 'Sources'),
        ),
        el('button', { 'data-testid': 'copy-turn-action-button', 'aria-label': 'Copy' }, 'Copy'),
      ),
    ),
  ]);

  const api = loadInjectFor('chatgpt', doc);
  const res = await api.extractLastReplyData();
  assert.equal(res.ok, true);
  assert.match(res.markdown, /^## SPI Overview/m);
  assert.ok(res.markdown.includes('$f_{sclk} \\le 20\\text{ MHz}$'));
  assert.ok(res.markdown.includes('$$\nV = I R\n$$'));
  assert.ok(res.markdown.includes('| Mode | CPOL |'));
  assert.ok(res.markdown.includes('```c\nspi_init();\n```'));
  assert.equal(res.markdown.includes('Acme Hardware'), false);
  assert.equal(res.markdown.includes('Sources'), false);
  assert.equal(res.images.length, 1);
  assert.equal(res.images[0].dataUrl, pngDataUrl);

  const imgRes = await api.collectLastReplyImagesData();
  assert.equal(imgRes.ok, true);
  assert.equal(imgRes.images.length, 1);
  assert.equal(imgRes.images[0].alt, 'SPI timing');
});

test('Claude & Gemini fixtures detect streaming vs finished and strip disclaimers/search chips', async () => {
  const streamingGeminiDoc = makeDoc([
    el(
      'model-response',
      { 'aria-busy': 'true' },
      el('message-content', { class: 'markdown' }, el('p', {}, 'Partial...')),
    ),
  ]);
  const gemStream = loadInjectFor('gemini', streamingGeminiDoc);
  const resStream = await gemStream.extractLastReplyData();
  assert.equal(resStream.ok, false);
  assert.equal(resStream.errorCode, 'still_streaming');

  const doneGeminiDoc = makeDoc([
    el(
      'model-response',
      {},
      el(
        'message-content',
        { class: 'markdown' },
        el('p', {}, 'Ready answer.'),
        el('search-chip-bar', {}, 'Related search'),
        el('hallucination-disclaimer', {}, 'Gemini may make mistakes.'),
      ),
    ),
  ]);
  const gemDone = loadInjectFor('gemini', doneGeminiDoc);
  const resDone = await gemDone.extractLastReplyData();
  assert.equal(resDone.ok, true);
  assert.equal(resDone.markdown, 'Ready answer.');
});

test('fillComposer populates composer and strictly never submits or clicks Send', () => {
  const composer = el('textarea', { id: 'prompt-textarea' });
  let sendClicked = false;
  const sendBtn = el('button', { 'data-testid': 'send-button' });
  sendBtn.addEventListener('click', () => {
    sendClicked = true;
  });
  const doc = makeDoc([el('form', {}, composer, sendBtn)]);
  const api = loadInjectFor('chatgpt', doc);

  const filled = api.fillComposer('Note snapshot prompt');
  assert.equal(filled.ok, true);
  assert.equal(filled.selector, '#prompt-textarea');
  assert.equal(composer.value, 'Note snapshot prompt');
  assert.deepEqual(composer.dispatchedEvents, ['input', 'change']);
  assert.equal(sendClicked, false);
});

test('formatWebExtractError formats user-friendly actionable messages', () => {
  const s = formatWebExtractError('still_streaming');
  assert.match(s.message, /still generating/i);
  assert.equal(s.showDiagnostics, false);

  const u = formatWebExtractError('unknown_err', 'Custom detail');
  assert.equal(u.message, 'Custom detail');
  assert.equal(u.showDiagnostics, true);
});

