/**
 * Thought Desk inline "Add to note" isolated-world script (`thoughtdesk-addbtn`).
 *
 * Security invariants:
 * - Runs exclusively inside WebKitGTK's named isolated world `"thoughtdesk-addbtn"`;
 *   page JS cannot see or call `window.webkit.messageHandlers.tdAdd`.
 * - Zero `innerHTML`: all UI nodes are built with `createElement` / `createElementNS` / `textContent`.
 * - Every outgoing message includes the per-webview random `TD_NONCE`.
 * - Reads ONLY the single item the user explicitly clicked (or selected) when clicked;
 *   makes zero outbound requests except optional `fetch(imgSrc)` on image extraction.
 * - Also supports running in test environments (`globalThis.__TD_TEST_EXPORTS__ = true`)
 *   to unit-test DOM-to-Markdown conversion and selector strategies cleanly.
 */
(function (root) {
  'use strict';

  const MAX_IMAGES_PER_MSG = 20;
  const MAX_TEXT_CHARS = 1800000;
  const MUTATION_THROTTLE_MS = 250;
  const DEFAULT_ADAPTERS = {
    chatgpt: {
      container: ['main', '[role="presentation"]'],
      message: [
        '[data-message-author-role="assistant"]',
        'article[data-testid^="conversation-turn-"] [data-message-author-role="assistant"]',
        'article[data-turn="assistant"]',
      ],
      userExclude: ['[data-message-author-role="user"]', 'article[data-turn="user"]'],
      streaming: [
        '.result-streaming',
        '[data-streaming="true"]',
        '[data-is-streaming="true"]',
      ],
      stopStreamingGlobal: [
        'button[data-testid="stop-button"]',
        'button[aria-label="Stop streaming"]',
      ],
      content: ['.markdown', '.prose', '[data-message-id]'],
      actionRow: [
        '[data-testid="copy-turn-action-button"]',
        'button[aria-label="Copy"]',
        'button[aria-label="Copy response"]',
        'div[aria-label="Response actions"]',
      ],
      codeBlock: ['pre'],
      adExclude: [
        '[data-testid*="sponsored" i]',
        '[data-testid*="promotion" i]',
        '[data-testid*="upsell" i]',
        '[data-testid*="sources" i]',
        '[data-testid*="suggested" i]',
        '[data-ad]',
        '[data-sponsored]',
        '[aria-label*="Sponsored" i]',
        '[aria-label*="Advertisement" i]',
        '[aria-label*="Sources" i]',
        'aside[aria-label*="Ad" i]',
      ],
      composer: [
        '#prompt-textarea',
        'textarea[name="prompt-textarea"]',
        'div#prompt-textarea[contenteditable="true"]',
        'form textarea',
      ],
    },
    claude: {
      container: ['main', '[data-testid="conversation-view"]'],
      message: [
        '[data-testid="assistant-message"]',
        'div.font-claude-response',
        'div.font-claude-message',
        '[data-is-streaming="false"]',
      ],
      userExclude: ['[data-testid="user-message"]', '.font-user-message'],
      streaming: [
        '[data-is-streaming="true"]',
        '[data-testid="stop-generating-button"]',
      ],
      stopStreamingGlobal: ['[data-testid="stop-generating-button"]', 'button[aria-label*="Stop" i]'],
      content: ['.standard-markdown', '.progressive-markdown', '.prose', '.font-claude-response-body'],
      actionRow: [
        'button[data-testid="action-bar-copy"]',
        'button[aria-label="Copy"]',
        '[aria-label="Message actions"]',
      ],
      codeBlock: ['pre'],
      adExclude: [
        '[data-testid*="upsell" i]',
        '[data-testid*="banner" i]',
        '[data-testid*="sources" i]',
        '[aria-label*="Claim offer" i]',
      ],
      composer: [
        'div[contenteditable="true"].ProseMirror',
        'fieldset div[contenteditable="true"]',
        'div[role="textbox"][contenteditable="true"]',
        'textarea',
      ],
    },
    gemini: {
      container: ['infinite-scroller', 'chat-window-content', 'main'],
      message: ['model-response', '.response-container', 'message-content'],
      userExclude: ['user-query', '.user-query-container'],
      streaming: [
        'model-response[aria-busy="true"]',
        '.response-container.loading',
        'mat-progress-spinner',
        '.avatar_spinner_animation',
      ],
      stopStreamingGlobal: ['button[aria-label*="Stop" i]', 'button[aria-label*="Cancel" i]'],
      content: ['message-content .markdown', 'message-content', '.model-response-text', '.markdown'],
      actionRow: [
        'message-actions .actions-container',
        'message-actions .buttons-container',
        'copy-button',
        'button[data-test-id="copy-button"]',
        'button[aria-label*="Copy" i]',
      ],
      codeBlock: ['code-block', 'pre'],
      adExclude: [
        'hallucination-disclaimer',
        '[data-ad]',
        '[aria-label*="Sponsored" i]',
        '[aria-label*="Sources" i]',
        'search-chip-bar',
      ],
      composer: [
        'rich-textarea div.ql-editor[contenteditable="true"]',
        'div.ql-editor[contenteditable="true"]',
        'div[role="textbox"][contenteditable="true"]',
        'textarea',
      ],
    },
    browser: {
      container: ['main', 'article', '#content', '#primary', 'body'],
      message: ['article', 'main', '#above-the-fold', '#description', '#watch7-content', 'body'],
      userExclude: ['nav', 'header', 'footer', 'aside'],
      streaming: [],
      stopStreamingGlobal: [],
      content: ['article', 'main', '#description-inner', '#attributed-snippet-text', '#mw-content-text', '.markdown-body', 'body'],
      actionRow: [],
      codeBlock: ['pre'],
      adExclude: [
        '[data-ad]',
        '[data-sponsored]',
        '[aria-label*="Sponsored" i]',
        '[aria-label*="Advertisement" i]',
        'aside[aria-label*="Ad" i]',
        'ytd-ad-slot-renderer',
        'ytd-promoted-sparkles-web-renderer',
        '.ad-showing',
      ],
      composer: ['textarea', 'input[type="search"]', 'input[type="text"]', 'div[contenteditable="true"]'],
    },
  };

  function resolveAdapterKey(provider, explicitKey) {
    if (typeof explicitKey === 'string' && explicitKey) return explicitKey;
    return DEFAULT_ADAPTERS[provider] ? provider : 'browser';
  }

  function getBaseAdapters() {
    const boot = root.__TD_BOOT__ || {};
    if (boot.defaultAdapters && typeof boot.defaultAdapters === 'object') {
      return Object.assign({}, DEFAULT_ADAPTERS, boot.defaultAdapters);
    }
    return DEFAULT_ADAPTERS;
  }

  function getConfig() {
    const boot = root.__TD_BOOT__ || {};
    const base = getBaseAdapters();
    const provider = typeof boot.provider === 'string' ? boot.provider : 'chatgpt';
    return {
      nonce: typeof boot.nonce === 'string' ? boot.nonce : '',
      provider: provider,
      adapterKey: resolveAdapterKey(provider, boot.adapterKey),
      enabled: boot.enabled !== false,
      providers: Object.assign({ chatgpt: true, claude: true, gemini: true }, boot.providers || {}),
      features: Object.assign(
        { message: true, code: true, image: true, selection: true },
        boot.features || {},
      ),
      style: boot.style === 'icon-label' ? 'icon-label' : 'icon',
      adapters: Object.assign({}, base, boot.adapters || {}),
    };
  }

  function isEffectiveEnabled() {
    if (!cfg.enabled) return false;
    if (cfg.adapterKey === 'browser') return true;
    if (cfg.providers && cfg.providers[cfg.provider] === false) return false;
    return true;
  }

  let cfg = getConfig();
  let buttonCounter = 0;
  let observer = null;
  let scanTimer = null;
  let rafScheduled = false;
  let lastScanAt = 0;
  let lastHref = typeof location !== 'undefined' ? location.href : '';
  let selectionPill = null;
  let routeTimer = null;
  let replyStatusTimer = null;
  let lastStatusJson = '';

  function adapterFor(adapterKey) {
    return (
      (cfg.adapters && cfg.adapters[adapterKey]) ||
      DEFAULT_ADAPTERS[adapterKey] ||
      DEFAULT_ADAPTERS.browser
    );
  }

  function safeMatches(el, selector) {
    if (!el || el.nodeType !== 1 || typeof el.matches !== 'function') return false;
    try {
      return el.matches(selector);
    } catch (_) {
      return false;
    }
  }

  function safeQueryAll(scope, selectors) {
    if (!scope || !selectors) return [];
    for (let i = 0; i < selectors.length; i++) {
      try {
        const list = scope.querySelectorAll(selectors[i]);
        if (list && list.length > 0) return Array.from(list);
      } catch (_) {
        /* ignore invalid selector */
      }
    }
    return [];
  }

  function safeQueryFirst(scope, selectors) {
    if (!scope || !selectors) return null;
    for (let i = 0; i < selectors.length; i++) {
      try {
        const hit = scope.querySelector(selectors[i]);
        if (hit) return hit;
      } catch (_) {
        /* ignore invalid selector */
      }
    }
    return null;
  }

  function firstMatchingSelector(scope, selectors) {
    if (!scope || !selectors) return null;
    for (let i = 0; i < selectors.length; i++) {
      try {
        if (scope.querySelector(selectors[i])) return selectors[i];
      } catch (_) {
        /* ignore */
      }
    }
    return null;
  }

  function isAdOrSponsoredNode(el, ad) {
    if (!el || el.nodeType !== 1) return false;
    if (el.hasAttribute('data-td-ui')) return true;
    const exclude = (ad && ad.adExclude) || [];
    for (let i = 0; i < exclude.length; i++) {
      if (safeMatches(el, exclude[i])) return true;
    }
    // Check explicit small "Sponsored" / "Ad" badge headers without discarding real prose discussing ads.
    const role = (el.getAttribute('role') || '').toLowerCase();
    const aria = (el.getAttribute('aria-label') || '').toLowerCase();
    if (aria && /\b(sponsored|advertisement|promoted)\b/i.test(aria)) return true;
    if (role === 'region' || role === 'complementary' || el.tagName === 'ASIDE') {
      const firstBadge = el.querySelector('span, div, p');
      const badgeTxt = firstBadge ? (firstBadge.textContent || '').trim() : '';
      if (badgeTxt === 'Ad' || badgeTxt === 'Sponsored' || badgeTxt === 'Promoted') return true;
    }
    // Direct card wrapper containing a standalone "Sponsored" or "Ad" pill sibling.
    if (el.children && el.children.length > 0 && el.children.length <= 4) {
      for (let i = 0; i < el.children.length; i++) {
        const t = (el.children[i].textContent || '').trim();
        if ((t === 'Ad' || t === 'Sponsored') && el.children[i].children.length === 0) {
          return true;
        }
      }
    }
    return false;
  }

  function isChromeElement(el, ad) {
    if (!el || el.nodeType !== 1) return false;
    if (isAdOrSponsoredNode(el, ad)) return true;
    const tag = el.tagName;
    if (
      tag === 'BUTTON' ||
      tag === 'NAV' ||
      tag === 'STYLE' ||
      tag === 'SCRIPT' ||
      tag === 'NOSCRIPT' ||
      tag === 'TEXTAREA' ||
      tag === 'INPUT' ||
      tag === 'SVG' ||
      tag === 'MESSAGE-ACTIONS' ||
      tag === 'HALLUCINATION-DISCLAIMER' ||
      tag === 'SEARCH-CHIP-BAR' ||
      tag === 'RELATED-QUERIES'
    ) {
      return true;
    }
    const role = (el.getAttribute('role') || '').toLowerCase();
    if (role === 'button' || role === 'navigation' || role === 'toolbar') return true;
    if (el.getAttribute('aria-hidden') === 'true' && !safeMatches(el, '.katex, .katex-display, math, mjx-container')) {
      if (el.classList && (el.classList.contains('sr-only') || el.classList.contains('visually-hidden'))) {
        return true;
      }
    }
    const cls = typeof el.className === 'string' ? el.className : '';
    if (/\b(sr-only|visually-hidden|sources-carousel|search-suggestions|follow-up-suggestions)\b/.test(cls)) return true;
    const testId = (el.getAttribute('data-testid') || '').toLowerCase();
    if (testId && /(source|citation|suggestion|follow-up|upsell|claim-offer|action-bar|turn-action)/.test(testId)) {
      return true;
    }
    const txt = (el.textContent || '').trim();
    if (el.tagName === 'DIV' || el.tagName === 'SPAN') {
      if (/^(Sources?|Citations?|Claim offer|Copy|Copy code|Read aloud|Good response|Bad response)$/i.test(txt) && txt.length < 24) {
        if (el.closest('button') || role === 'button' || /\b(source|chip|action|footer|citation)\b/i.test(cls)) {
          return true;
        }
      }
    }
    return false;
  }

  function extractMathLatex(el) {
    if (!el || el.nodeType !== 1) return null;
    const ann = el.querySelector('annotation[encoding="application/x-tex"]');
    if (ann && ann.textContent && ann.textContent.trim()) {
      return ann.textContent.trim();
    }
    const attrTex = el.getAttribute('data-math') || el.getAttribute('data-tex') || el.getAttribute('data-latex');
    if (attrTex && attrTex.trim()) return attrTex.trim();
    const texScript = el.querySelector('script[type*="math/tex"]');
    if (texScript && texScript.textContent && texScript.textContent.trim()) {
      return texScript.textContent.trim();
    }
    const aria = el.getAttribute('aria-label');
    if (aria && el.tagName.toLowerCase() === 'mjx-container' && aria.trim()) {
      return aria.trim();
    }
    return null;
  }

  function isMathElement(el) {
    if (!el || el.nodeType !== 1) return false;
    const tag = el.tagName.toLowerCase();
    if (tag === 'math' || tag === 'mjx-container') return true;
    if (el.classList && (el.classList.contains('katex') || el.classList.contains('katex-display'))) return true;
    if (el.hasAttribute('data-math') || el.hasAttribute('data-tex')) return true;
    return false;
  }

  function isDisplayMathElement(el) {
    if (!el || el.nodeType !== 1) return false;
    if (el.classList && el.classList.contains('katex-display')) return true;
    if (el.closest && el.closest('.katex-display')) return true;
    if (el.getAttribute('display') === 'block' || el.getAttribute('display') === 'true') return true;
    if (el.getAttribute('data-math-display') === 'block') return true;
    const cls = typeof el.className === 'string' ? el.className : '';
    if (/\bmath-block\b/.test(cls)) return true;
    return false;
  }

  function isQualifyingImage(img) {
    if (!img || img.nodeType !== 1 || img.tagName !== 'IMG') return false;
    if (img.hasAttribute('data-emoji') || img.getAttribute('aria-hidden') === 'true') return false;
    const alt = (img.getAttribute('alt') || '').trim();
    const cls = (typeof img.className === 'string' ? img.className : '').toLowerCase();
    if (/\b(emoji|avatar|icon|favicon|spinner|logo)\b/.test(cls)) return false;
    const src = (img.currentSrc || img.getAttribute('src') || '').trim();
    if (!src || src.startsWith('data:image/svg+xml')) return false;
    if (!/^(?:https?:\/\/|blob:|data:image\/)/i.test(src)) return false;

    const attrW = parseInt(img.getAttribute('width') || '0', 10) || 0;
    const attrH = parseInt(img.getAttribute('height') || '0', 10) || 0;
    if ((attrW > 0 && attrW < 32) || (attrH > 0 && attrH < 32)) return false;

    const natW = typeof img.naturalWidth === 'number' ? img.naturalWidth : 0;
    const natH = typeof img.naturalHeight === 'number' ? img.naturalHeight : 0;
    if ((natW > 0 && natW < 32) || (natH > 0 && natH < 32)) return false;

    if (typeof img.getBoundingClientRect === 'function') {
      const rect = img.getBoundingClientRect();
      if ((rect.width > 0 && rect.width < 32) || (rect.height > 0 && rect.height < 32)) {
        return false;
      }
    }
    // Single-emoji alt check only if un-sized decorative image inside text
    if (alt.length <= 2 && attrW === 0 && attrH === 0 && natW > 0 && natW < 36) return false;
    return true;
  }

  function extractLanguageFromHeaderText(raw) {
    const clean = String(raw || '')
      .replace(/\b(Copy code|Copy|Add to note|Add|Wrap|Download)\b/gi, ' ')
      .trim()
      .split(/\s+/)[0] || '';
    if (!clean || clean.length > 32) return '';
    return clean.toLowerCase().replace(/[^a-z0-9_+#.-]/g, '');
  }

  function extractCodeBlockData(blockEl) {
    if (!blockEl) return { language: '', code: '' };
    let codeEl = null;
    if (blockEl.tagName === 'CODE') {
      codeEl = blockEl;
    } else {
      codeEl = blockEl.querySelector('pre code') || blockEl.querySelector('code') || blockEl.querySelector('pre');
    }

    let language = '';
    const langNode = codeEl || blockEl;
    const cls = (typeof langNode.className === 'string' ? langNode.className : '') + ' ' + (blockEl.className || '');
    const m = /\b(?:language|lang)-([a-z0-9_+#.-]+)/i.exec(cls);
    if (m && m[1]) {
      language = m[1].toLowerCase();
    } else {
      const dataLang = blockEl.getAttribute('data-language') || (codeEl && codeEl.getAttribute('data-language'));
      if (dataLang) language = dataLang.trim().toLowerCase();
    }

    if (!language) {
      const header =
        blockEl.querySelector('.code-block-decoration') ||
        (blockEl.firstElementChild && codeEl && !blockEl.firstElementChild.contains(codeEl) ? blockEl.firstElementChild : null) ||
        (blockEl.parentElement && blockEl.parentElement.firstElementChild !== blockEl
          ? blockEl.parentElement.firstElementChild
          : null);
      if (header && !header.contains(codeEl)) {
        const clone = header.cloneNode(true);
        const uiBtns = clone.querySelectorAll('button, [role="button"], .td-inline-btn');
        for (let i = 0; i < uiBtns.length; i++) uiBtns[i].remove();
        language = extractLanguageFromHeaderText(clone.textContent || '');
      }
    }

    let code = '';
    const target = codeEl || blockEl;
    if (target) {
      const copy = target.cloneNode(true);
      const gutters = copy.querySelectorAll(
        '.linenumber, .hljs-ln-numbers, .line-numbers-rows, .cm-gutters, button, [role="button"], .td-inline-btn',
      );
      for (let i = 0; i < gutters.length; i++) gutters[i].remove();
      code = (copy.textContent || '').replace(/\r\n/g, '\n').replace(/\n+$/, '');
    }

    return { language: language, code: code };
  }

  function formatFencedCode(language, code) {
    let fence = '```';
    while (code.includes(fence)) fence += '`';
    const lang = language ? language : '';
    return fence + lang + '\n' + code + '\n' + fence;
  }

  function escapeTableCell(s) {
    return s.replace(/\s*\n+\s*/g, ' ').replace(/\|/g, '\\|').trim();
  }

  function tableToMarkdown(tableEl, ctx) {
    const allRows = Array.from(tableEl.querySelectorAll('tr'));
    if (allRows.length === 0) return '';
    const grid = [];
    const aligns = [];
    for (let r = 0; r < allRows.length; r++) {
      const cells = Array.from(allRows[r].children).filter((c) => c.tagName === 'TH' || c.tagName === 'TD');
      if (cells.length === 0) continue;
      const rowVals = [];
      for (let c = 0; c < cells.length; c++) {
        rowVals.push(escapeTableCell(renderInlineChildren(cells[c], ctx)));
        if (grid.length === 0) {
          const al = (cells[c].getAttribute('align') || cells[c].style.textAlign || '').toLowerCase();
          aligns.push(al === 'center' ? ':---:' : al === 'right' ? '---:' : al === 'left' ? ':---' : '---');
        }
      }
      grid.push(rowVals);
    }
    if (grid.length === 0) return '';
    const cols = Math.max.apply(null, grid.map((g) => g.length));
    const padRow = (arr) => {
      const out = arr.slice();
      while (out.length < cols) out.push('');
      return '| ' + out.join(' | ') + ' |';
    };
    while (aligns.length < cols) aligns.push('---');
    const lines = [padRow(grid[0]), '| ' + aligns.slice(0, cols).join(' | ') + ' |'];
    for (let i = 1; i < grid.length; i++) lines.push(padRow(grid[i]));
    return lines.join('\n');
  }

  function renderInlineChildren(node, ctx) {
    if (!node) return '';
    let out = '';
    const children = node.childNodes || [];
    for (let i = 0; i < children.length; i++) {
      out += renderInlineNode(children[i], ctx);
    }
    return out;
  }

  function renderInlineNode(node, ctx) {
    if (!node) return '';
    if (node.nodeType === 3) {
      return (node.nodeValue || '').replace(/[\r\n\t]+/g, ' ');
    }
    if (node.nodeType !== 1) return '';
    const el = node;
    if (isChromeElement(el, ctx.adapter)) return '';
    if (ctx.stripLayoutChrome && (el.tagName === 'NAV' || el.tagName === 'HEADER' || el.tagName === 'FOOTER' || el.tagName === 'ASIDE')) {
      return '';
    }
    const tag = el.tagName;

    if (tag === 'BR') return '\n';

    if (isMathElement(el)) {
      const tex = extractMathLatex(el);
      if (tex) {
        return isDisplayMathElement(el) ? '\n$$\n' + tex + '\n$$\n' : '$' + tex + '$';
      }
    }

    if (tag === 'IMG') {
      if (!isQualifyingImage(el)) return '';
      const src = (el.currentSrc || el.getAttribute('src') || '').trim();
      const alt = (el.getAttribute('alt') || 'image').replace(/[\[\]\r\n]/g, ' ').trim() || 'image';
      if (ctx.images.length < MAX_IMAGES_PER_MSG && !ctx.seenImages.has(src)) {
        ctx.seenImages.add(src);
        ctx.images.push({ el: el, src: src, alt: alt });
      }
      return '![' + alt + '](' + src + ')';
    }

    if (tag === 'CODE') {
      const txt = (el.textContent || '').replace(/\n+/g, ' ');
      if (!txt) return '';
      if (txt.includes('`')) return '`` ' + txt + ' ``';
      return '`' + txt + '`';
    }

    const inner = renderInlineChildren(el, ctx);
    if (tag === 'STRONG' || tag === 'B') {
      const t = inner.trim();
      return t ? '**' + t + '**' : '';
    }
    if (tag === 'EM' || tag === 'I') {
      const t = inner.trim();
      return t ? '*' + t + '*' : '';
    }
    if (tag === 'DEL' || tag === 'S') {
      const t = inner.trim();
      return t ? '~~' + t + '~~' : '';
    }
    if (tag === 'MARK') {
      const t = inner.trim();
      return t ? '==' + t + '==' : '';
    }
    if (tag === 'A') {
      const href = (el.getAttribute('href') || '').trim();
      const label = inner.trim() || href;
      if (/^(?:https?:|mailto:)/i.test(href)) {
        return '[' + label + '](' + href + ')';
      }
      return inner;
    }
    return inner;
  }

  function listToMarkdown(listEl, ctx, ordered, depth) {
    const lines = [];
    const indent = '  '.repeat(depth);
    let idx = parseInt(listEl.getAttribute('start') || '1', 10) || 1;
    const items = Array.from(listEl.children).filter((c) => c.tagName === 'LI');
    for (let i = 0; i < items.length; i++) {
      const li = items[i];
      if (isChromeElement(li, ctx.adapter)) continue;
      let prefix = ordered ? idx + '. ' : '- ';
      idx += 1;

      const checkbox = li.querySelector(':scope > input[type="checkbox"]');
      if (checkbox) {
        prefix = checkbox.checked ? '- [x] ' : '- [ ] ';
      }

      const inlineParts = [];
      const subBlocks = [];
      const childNodes = Array.from(li.childNodes);
      for (let j = 0; j < childNodes.length; j++) {
        const ch = childNodes[j];
        if (ch.nodeType === 1 && (ch.tagName === 'UL' || ch.tagName === 'OL')) {
          subBlocks.push(listToMarkdown(ch, ctx, ch.tagName === 'OL', depth + 1));
        } else if (ch.nodeType === 1 && ch.tagName === 'PRE') {
          const cb = extractCodeBlockData(ch);
          subBlocks.push(
            formatFencedCode(cb.language, cb.code)
              .split('\n')
              .map((l) => indent + '  ' + l)
              .join('\n'),
          );
        } else if (ch.nodeType === 1 && ch.tagName === 'P') {
          const pTxt = renderInlineChildren(ch, ctx).trim();
          if (pTxt) inlineParts.push(pTxt);
        } else {
          const t = renderInlineNode(ch, ctx);
          if (t) inlineParts.push(t);
        }
      }
      const lineBody = inlineParts.join('').replace(/[ \t]+/g, ' ').trim();
      lines.push(indent + prefix + lineBody);
      for (let k = 0; k < subBlocks.length; k++) {
        if (subBlocks[k]) lines.push(subBlocks[k]);
      }
    }
    return lines.join('\n');
  }

  function renderBlockList(parentNode, ctx) {
    const blocks = [];
    let inlineAcc = '';
    const flushInline = () => {
      const clean = inlineAcc.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
      if (clean) blocks.push(clean);
      inlineAcc = '';
    };

    const nodes = Array.from((parentNode && parentNode.childNodes) || []);
    for (let i = 0; i < nodes.length; i++) {
      const node = nodes[i];
      if (node.nodeType === 3) {
        inlineAcc += node.nodeValue || '';
        continue;
      }
      if (node.nodeType !== 1) continue;
      const el = node;
      if (isChromeElement(el, ctx.adapter)) continue;
      if (ctx.stripLayoutChrome && (el.tagName === 'NAV' || el.tagName === 'HEADER' || el.tagName === 'FOOTER' || el.tagName === 'ASIDE')) {
        continue;
      }

      const tag = el.tagName;
      if (isMathElement(el) && isDisplayMathElement(el)) {
        const tex = extractMathLatex(el);
        if (tex) {
          flushInline();
          blocks.push('$$\n' + tex + '\n$$');
          continue;
        }
      }

      if (tag === 'CODE-BLOCK' || tag === 'PRE') {
        flushInline();
        const cb = extractCodeBlockData(el);
        blocks.push(formatFencedCode(cb.language, cb.code));
        continue;
      }

      if (/^H[1-6]$/.test(tag)) {
        flushInline();
        const lvl = Math.min(6, Math.max(1, parseInt(tag.slice(1), 10) || 1));
        const txt = renderInlineChildren(el, ctx).replace(/\s+/g, ' ').trim();
        if (txt) blocks.push('#'.repeat(lvl) + ' ' + txt);
        continue;
      }

      if (tag === 'HR') {
        flushInline();
        blocks.push('---');
        continue;
      }

      if (tag === 'TABLE') {
        flushInline();
        const tbl = tableToMarkdown(el, ctx);
        if (tbl) blocks.push(tbl);
        continue;
      }

      if (tag === 'UL' || tag === 'OL') {
        flushInline();
        const mdList = listToMarkdown(el, ctx, tag === 'OL', 0);
        if (mdList) blocks.push(mdList);
        continue;
      }

      if (tag === 'BLOCKQUOTE') {
        flushInline();
        const inner = renderBlockList(el, ctx).join('\n\n');
        if (inner) {
          blocks.push(
            inner
              .split('\n')
              .map((l) => '> ' + l)
              .join('\n'),
          );
        }
        continue;
      }

      if (tag === 'P') {
        flushInline();
        const pTxt = renderInlineChildren(el, ctx).replace(/[ \t]+/g, ' ').trim();
        if (pTxt) blocks.push(pTxt);
        continue;
      }

      if (tag === 'IMG') {
        const imMd = renderInlineNode(el, ctx);
        if (imMd) {
          flushInline();
          blocks.push(imMd);
        }
        continue;
      }

      const isContainerTag =
        tag === 'DIV' ||
        tag === 'SECTION' ||
        tag === 'ARTICLE' ||
        tag === 'MAIN' ||
        tag === 'FIGURE' ||
        tag === 'DETAILS' ||
        tag === 'SUMMARY' ||
        tag.includes('-');

      if (isContainerTag) {
        // Avoid treating code-block wrapper chrome + <pre> sibling as inline text.
        if (el.querySelector && el.querySelector('pre, code-block, table, ul, ol, h1, h2, h3, h4, h5, h6, p, blockquote, .katex-display, img')) {
          flushInline();
          const nested = renderBlockList(el, ctx);
          for (let k = 0; k < nested.length; k++) blocks.push(nested[k]);
          continue;
        }
      }

      inlineAcc += renderInlineNode(el, ctx);
    }

    flushInline();
    return blocks;
  }

  function domToMarkdown(rootEl, adapterKey, opts) {
    const resolvedKey = resolveAdapterKey(cfg.provider, adapterKey || cfg.adapterKey);
    const ad = adapterFor(resolvedKey);
    const ctx = {
      adapter: ad,
      stripLayoutChrome: Boolean(opts && opts.stripLayoutChrome),
      images: [],
      seenImages: new Set(),
    };
    const blocks = renderBlockList(rootEl, ctx);
    const markdown = blocks.join('\n\n').replace(/\n{3,}/g, '\n\n').trim().slice(0, MAX_TEXT_CHARS);
    return {
      markdown: markdown,
      images: ctx.images,
    };
  }

  function getElementRect(el) {
    if (!el || typeof el.getBoundingClientRect !== 'function') return null;
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return null;
    return {
      x: Math.round(r.left),
      y: Math.round(r.top),
      width: Math.round(r.width),
      height: Math.round(r.height),
    };
  }

  async function resolveImagePayloads(imageRefs) {
    const out = [];
    for (let i = 0; i < imageRefs.length && i < MAX_IMAGES_PER_MSG; i++) {
      const ref = imageRefs[i];
      let dataUrl = null;
      let mime = null;
      if (ref.src.startsWith('data:image/')) {
        dataUrl = ref.src;
        const m = /^data:(image\/[a-z0-9.+-]+);base64,/i.exec(ref.src);
        mime = m ? m[1].toLowerCase() : 'image/png';
      } else if (typeof fetch === 'function' && (ref.src.startsWith('blob:') || ref.src.startsWith('https://'))) {
        try {
          const resp = await fetch(ref.src, { credentials: 'include' });
          if (resp.ok) {
            const blob = await resp.blob();
            if (blob.size > 0 && blob.size <= 25 * 1024 * 1024 && /^image\/(?:png|jpeg|jpg|webp|gif)$/i.test(blob.type)) {
              mime = blob.type.toLowerCase();
              dataUrl = await new Promise((resolve) => {
                const reader = new FileReader();
                reader.onload = () => resolve(typeof reader.result === 'string' ? reader.result : null);
                reader.onerror = () => resolve(null);
                reader.readAsDataURL(blob);
              });
            }
          }
        } catch (_) {
          /* CORS or transient network error: Rust will try ai_fetch_image / snapshot crop */
        }
      }
      out.push({
        src: ref.src,
        alt: ref.alt,
        dataUrl: dataUrl,
        mime: mime,
        rect: getElementRect(ref.el),
      });
    }
    return out;
  }

  function postToHost(payload) {
    try {
      const handler =
        root.webkit &&
        root.webkit.messageHandlers &&
        root.webkit.messageHandlers.tdAdd;
      if (!handler || typeof handler.postMessage !== 'function') return false;
      payload.nonce = cfg.nonce;
      payload.provider = cfg.provider;
      handler.postMessage(JSON.stringify(payload));
      return true;
    } catch (_) {
      return false;
    }
  }

  function createSvgIcon(kind) {
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '1.9');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    svg.setAttribute('aria-hidden', 'true');

    const paths =
      kind === 'check'
        ? ['M20 6 9 17l-5-5']
        : kind === 'image'
          ? ['M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5Z', 'M14 2v6h6', 'M9 15h6', 'M12 12v6']
          : [
              'M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5Z',
              'M14 2v6h6',
              'M9 15h6',
              'M12 12v6',
            ];

    for (let i = 0; i < paths.length; i++) {
      const p = document.createElementNS(ns, 'path');
      p.setAttribute('d', paths[i]);
      svg.appendChild(p);
    }
    return svg;
  }

  function nextBtnId(prefix) {
    buttonCounter += 1;
    return 'td_' + prefix + '_' + buttonCounter;
  }

  function makeButton(kind, labelText, showLabelText, tooltip) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'td-inline-btn' + (showLabelText ? ' td-has-label' : '');
    btn.setAttribute('data-td-ui', '1');
    btn.setAttribute('aria-label', tooltip);
    btn.setAttribute('title', tooltip);
    btn.appendChild(createSvgIcon(kind));
    if (showLabelText && labelText) {
      const span = document.createElement('span');
      span.textContent = labelText;
      btn.appendChild(span);
    }
    return btn;
  }

  function isAssistantMessageFinished(msgEl, ad) {
    if (!msgEl || isAdOrSponsoredNode(msgEl, ad)) return false;
    const exclude = ad.userExclude || [];
    for (let i = 0; i < exclude.length; i++) {
      if (safeMatches(msgEl, exclude[i]) || (msgEl.closest && msgEl.closest(exclude[i]))) return false;
    }
    const streaming = ad.streaming || [];
    for (let i = 0; i < streaming.length; i++) {
      if (safeMatches(msgEl, streaming[i])) return false;
      if (msgEl.querySelector && msgEl.querySelector(streaming[i])) return false;
      if (msgEl.closest && msgEl.closest(streaming[i])) return false;
    }
    // Check if an outer turn container has a Stop-streaming control while this is the latest turn.
    const turnRoot = findTurnWrapper(msgEl);
    if (turnRoot) {
      const stopGlobal = ad.stopStreamingGlobal || [];
      for (let i = 0; i < stopGlobal.length; i++) {
        if (turnRoot.querySelector && turnRoot.querySelector(stopGlobal[i])) return false;
      }
    }
    // If global stop button is active anywhere and this message lacks an action row, wait until streaming finishes.
    const actionRow = findActionRowForMessage(msgEl, ad);
    if (!actionRow && safeQueryFirst(document, ad.stopStreamingGlobal || [])) {
      const allMsgs = findAssistantMessages(ad);
      if (allMsgs.length > 0 && allMsgs[allMsgs.length - 1] === msgEl) return false;
    }
    return true;
  }

  function findTurnWrapper(msgEl) {
    if (!msgEl || !msgEl.closest) return msgEl;
    return (
      msgEl.closest('article[data-testid^="conversation-turn-"]') ||
      msgEl.closest('model-response') ||
      msgEl.closest('[data-testid="assistant-message"]') ||
      msgEl.closest('[data-test-render-count]') ||
      msgEl.parentElement ||
      msgEl
    );
  }

  function findContentRoot(msgEl, ad) {
    const content = safeQueryFirst(msgEl, ad.content || []);
    return content || msgEl;
  }

  function findActionRowForMessage(msgEl, ad) {
    const scope = findTurnWrapper(msgEl);
    const hit = safeQueryFirst(scope, ad.actionRow || []) || safeQueryFirst(msgEl, ad.actionRow || []);
    if (!hit) return null;
    if (hit.tagName === 'BUTTON' || hit.tagName === 'COPY-BUTTON') {
      return hit.parentElement;
    }
    return hit;
  }

  function findAssistantMessages(ad) {
    const scope = safeQueryFirst(document, ad.container || []) || document;
    const raw = safeQueryAll(scope, ad.message || []);
    // Deduplicate and reject plain typography headings/marketing elements with no reply content or actions.
    return raw.filter((el) => {
      if (isAdOrSponsoredNode(el, ad)) return false;
      if (/^(P|SPAN|H[1-6])$/.test(el.tagName)) return false;
      const hasContent = Boolean(safeQueryFirst(el, ad.content || []));
      const hasAction = Boolean(findActionRowForMessage(el, ad));
      if (
        !hasContent &&
        !hasAction &&
        !el.hasAttribute('data-message-author-role') &&
        el.tagName !== 'MODEL-RESPONSE'
      ) {
        return false;
      }
      return true;
    });
  }

  function injectMessageButton(msgEl, ad) {
    if (!cfg.features.message) return;
    if (msgEl.hasAttribute('data-td-msg-done')) return;
    if (!isAssistantMessageFinished(msgEl, ad)) return;

    const btnId = nextBtnId('msg');
    const showLabel = cfg.style === 'icon-label';
    const btn = makeButton('note', 'Add to note', showLabel, 'Add to NotesDesk note');
    btn.classList.add('td-msg-add-btn');
    btn.setAttribute('data-td-btn-id', btnId);

    btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      void (async () => {
        const contentRoot = findContentRoot(msgEl, ad);
        const res = domToMarkdown(contentRoot, cfg.adapterKey);
        if (!res.markdown && res.images.length === 0) return;
        const images = await resolveImagePayloads(res.images);
        postToHost({
          type: 'add_text',
          buttonId: btnId,
          markdown: res.markdown,
          images: images,
        });
      })();
    });

    const actionRow = findActionRowForMessage(msgEl, ad);
    if (actionRow && actionRow.isConnected) {
      actionRow.appendChild(btn);
    } else {
      const wrap = document.createElement('div');
      wrap.className = 'td-inline-fallback-wrap';
      wrap.setAttribute('data-td-ui', '1');
      wrap.appendChild(btn);
      msgEl.appendChild(wrap);
    }
    msgEl.setAttribute('data-td-msg-done', btnId);
  }

  function findCodeHeaderBar(blockEl) {
    const codeEl = blockEl.querySelector('code');
    if (blockEl.tagName === 'CODE-BLOCK') {
      const deco = blockEl.querySelector('.code-block-decoration');
      if (deco) return deco;
    }
    // Check inside blockEl before <code>
    if (blockEl.firstElementChild && codeEl && !blockEl.firstElementChild.contains(codeEl)) {
      if (blockEl.firstElementChild.querySelector('button, [role="button"], span')) {
        return blockEl.firstElementChild;
      }
    }
    // Check ChatGPT / Claude sticky header wrapper: <pre><div><div>...button...</div><div><code>
    const copyBtn = blockEl.querySelector('button[aria-label*="Copy" i], button');
    if (copyBtn && copyBtn.parentElement && (!codeEl || !copyBtn.parentElement.contains(codeEl))) {
      return copyBtn.parentElement;
    }
    return null;
  }

  function injectCodeButtons(msgEl, ad) {
    if (!cfg.features.code) return;
    const contentRoot = findContentRoot(msgEl, ad);
    const blocks = safeQueryAll(contentRoot, ad.codeBlock || ['pre']);
    for (let i = 0; i < blocks.length; i++) {
      const block = blocks[i];
      if (block.hasAttribute('data-td-code-done')) continue;
      if (isAdOrSponsoredNode(block, ad)) continue;
      // Avoid double-annotating a <pre> inside a <code-block> that already owns it
      if (block.tagName === 'PRE' && block.closest && block.closest('code-block[data-td-code-done]')) continue;

      const btnId = nextBtnId('code');
      const btn = makeButton('note', 'Add', true, 'Add code block to NotesDesk note');
      btn.classList.add('td-code-add-btn');
      btn.setAttribute('data-td-btn-id', btnId);

      btn.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        const { language, code } = extractCodeBlockData(block);
        if (!code.trim()) return;
        postToHost({
          type: 'add_code',
          buttonId: btnId,
          language: language,
          code: code,
          markdown: formatFencedCode(language, code),
        });
      });

      const header = findCodeHeaderBar(block);
      if (header) {
        header.appendChild(btn);
      } else {
        if (getComputedStyle(block).position === 'static') {
          block.style.position = 'relative';
        }
        btn.classList.add('td-code-overlay-btn');
        block.appendChild(btn);
      }

      // If this block is a td-edit (or JSON patch) fence, also add a Review "Apply edit" button.
      const initMeta = extractCodeBlockData(block);
      const trimmedCode = (initMeta.code || '').trim();
      if (initMeta.language === 'td-edit' || /^\s*\{\s*"(?:op|ops|summary)"\s*:/.test(trimmedCode)) {
        const applyBtnId = nextBtnId('edit');
        const applyBtn = makeButton('note', 'Apply edit', true, 'Review & apply edit to open note');
        applyBtn.classList.add('td-code-add-btn', 'td-apply-edit-btn');
        applyBtn.setAttribute('data-td-btn-id', applyBtnId);
        applyBtn.addEventListener('click', (e) => {
          e.preventDefault();
          e.stopPropagation();
          const { code } = extractCodeBlockData(block);
          if (!code.trim()) return;
          postToHost({
            type: 'apply_edit',
            buttonId: applyBtnId,
            raw: code,
          });
        });
        if (header) {
          header.appendChild(applyBtn);
        } else {
          applyBtn.classList.add('td-code-overlay-btn');
          applyBtn.style.right = '74px';
          block.appendChild(applyBtn);
        }
      }

      block.setAttribute('data-td-code-done', btnId);
    }
  }

  function attachImageButton(img, ad) {
    if (!img || img.hasAttribute('data-td-img-done')) return;
    if (!isQualifyingImage(img)) return;
    if (isChromeElement(img, ad)) return;
    const parent = img.parentElement;
    if (!parent || isChromeElement(parent, ad)) return;

    const btnId = nextBtnId('img');
    parent.classList.add('td-img-wrap');
    parent.setAttribute('data-td-img-wrap', '1');

    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'td-img-add-btn';
    btn.setAttribute('data-td-ui', '1');
    btn.setAttribute('data-td-btn-id', btnId);
    btn.setAttribute('aria-label', 'Add image to NotesDesk note');
    btn.setAttribute('title', 'Add image to NotesDesk note');
    btn.appendChild(createSvgIcon('image'));
    const lbl = document.createElement('span');
    lbl.textContent = 'Add image';
    btn.appendChild(lbl);

    btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      void (async () => {
        const src = (img.currentSrc || img.getAttribute('src') || '').trim();
        const alt = (img.getAttribute('alt') || 'AI image').trim();
        const [resolved] = await resolveImagePayloads([{ el: img, src: src, alt: alt }]);
        postToHost({
          type: 'add_image',
          buttonId: btnId,
          src: src,
          alt: alt,
          dataUrl: resolved ? resolved.dataUrl : null,
          mime: resolved ? resolved.mime : null,
          rect: getElementRect(img),
        });
      })();
    });

    parent.appendChild(btn);
    img.setAttribute('data-td-img-done', btnId);
  }

  function injectImageButtons(msgEl, ad) {
    if (!cfg.features.image) return;
    const contentRoot = findContentRoot(msgEl, ad);
    const imgs = Array.from(contentRoot.querySelectorAll('img'));
    for (let i = 0; i < imgs.length; i++) {
      attachImageButton(imgs[i], ad);
    }
  }

  function findBrowserContentRoot(ad) {
    if (typeof document === 'undefined') return null;
    return (
      safeQueryFirst(document, ['article', 'main', '#mw-content-text', '.markdown-body', '#content', '#primary']) ||
      safeQueryFirst(document, (ad && ad.content) || []) ||
      document.body ||
      document.documentElement
    );
  }

  function injectBrowserImageButtons(ad) {
    if (!cfg.features.image || typeof document === 'undefined') return;
    const rootScope = findBrowserContentRoot(ad) || document;
    const imgs = Array.from(rootScope.querySelectorAll('img'));
    for (let i = 0; i < imgs.length; i++) {
      const img = imgs[i];
      if (img.closest && img.closest('nav, header, footer, aside')) continue;
      attachImageButton(img, ad);
    }
  }

  function scanDomNow() {
    scheduleReplyStatus();
    if (!isEffectiveEnabled()) return;
    const ad = adapterFor(cfg.adapterKey);

    if (cfg.adapterKey === 'browser') {
      injectBrowserImageButtons(ad);
      return;
    }

    const messages = findAssistantMessages(ad);
    for (let i = 0; i < messages.length; i++) {
      const msg = messages[i];
      if (!isAssistantMessageFinished(msg, ad)) continue;
      injectMessageButton(msg, ad);
      injectCodeButtons(msg, ad);
      injectImageButtons(msg, ad);
    }
  }

  function scheduleScan() {
    if (!isEffectiveEnabled()) return;
    if (rafScheduled) return;
    rafScheduled = true;
    const invoke = () => {
      rafScheduled = false;
      const now = Date.now();
      const elapsed = now - lastScanAt;
      if (elapsed >= MUTATION_THROTTLE_MS) {
        lastScanAt = now;
        scanDomNow();
      } else if (!scanTimer) {
        scanTimer = setTimeout(() => {
          scanTimer = null;
          lastScanAt = Date.now();
          scanDomNow();
        }, MUTATION_THROTTLE_MS - elapsed);
      }
    };
    if (typeof requestAnimationFrame === 'function') {
      requestAnimationFrame(invoke);
    } else {
      invoke();
    }
  }

  function hideSelectionPill() {
    if (selectionPill) {
      selectionPill.remove();
      selectionPill = null;
    }
  }

  function isInsideAssistantMessage(node, ad) {
    let cur = node && node.nodeType === 3 ? node.parentElement : node;
    while (cur && cur.nodeType === 1) {
      if (cur.tagName === 'TEXTAREA' || cur.tagName === 'INPUT' || cur.isContentEditable) return false;
      if (isAdOrSponsoredNode(cur, ad)) return false;
      if (cfg.adapterKey === 'browser') {
        if (cur.tagName === 'NAV' || cur.tagName === 'BUTTON' || cur.tagName === 'FOOTER') return false;
        cur = cur.parentElement;
        continue;
      }
      const excl = ad.userExclude || [];
      for (let i = 0; i < excl.length; i++) {
        if (safeMatches(cur, excl[i])) return false;
      }
      const msgSels = ad.message || [];
      for (let i = 0; i < msgSels.length; i++) {
        if (safeMatches(cur, msgSels[i])) return true;
      }
      cur = cur.parentElement;
    }
    return cfg.adapterKey === 'browser';
  }

  function updateSelectionPill() {
    if (!isEffectiveEnabled() || !cfg.features.selection) {
      hideSelectionPill();
      return;
    }
    const sel = typeof window.getSelection === 'function' ? window.getSelection() : null;
    if (!sel || sel.isCollapsed || sel.rangeCount === 0 || !sel.toString().trim()) {
      hideSelectionPill();
      return;
    }
    const range = sel.getRangeAt(0);
    const ad = adapterFor(cfg.adapterKey);
    if (!isInsideAssistantMessage(range.commonAncestorContainer, ad)) {
      hideSelectionPill();
      return;
    }
    const rect = range.getBoundingClientRect();
    if (!rect || (rect.width === 0 && rect.height === 0)) {
      hideSelectionPill();
      return;
    }

    if (!selectionPill) {
      const pill = document.createElement('button');
      pill.type = 'button';
      pill.className = 'td-selection-pill';
      pill.setAttribute('data-td-ui', '1');
      pill.setAttribute('aria-label', 'Add selection to NotesDesk note');
      pill.appendChild(createSvgIcon('note'));
      const txt = document.createElement('span');
      txt.textContent = 'Add selection';
      pill.appendChild(txt);
      pill.addEventListener('mousedown', (e) => {
        // Keep the current page selection intact until click handler clones it.
        e.preventDefault();
      });
      pill.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        void (async () => {
          const curSel = window.getSelection();
          if (!curSel || curSel.isCollapsed || curSel.rangeCount === 0) return;
          const wrap = document.createElement('div');
          for (let i = 0; i < curSel.rangeCount; i++) {
            wrap.appendChild(curSel.getRangeAt(i).cloneContents());
          }
          const res = domToMarkdown(wrap, cfg.adapterKey);
          if (!res.markdown && res.images.length === 0) return;
          const images = await resolveImagePayloads(res.images);
          postToHost({
            type: 'add_selection',
            markdown: res.markdown,
            images: images,
          });
          hideSelectionPill();
        })();
      });
      document.body.appendChild(pill);
      selectionPill = pill;
    }

    const left = Math.min(Math.max(8, rect.right - 115), Math.max(8, window.innerWidth - 140));
    const top = rect.top > 42 ? rect.top - 36 : Math.min(window.innerHeight - 38, rect.bottom + 8);
    selectionPill.style.left = Math.round(left) + 'px';
    selectionPill.style.top = Math.round(top) + 'px';
  }

  function removeAllInjected() {
    hideSelectionPill();
    const uiNodes = document.querySelectorAll('[data-td-ui="1"]');
    for (let i = 0; i < uiNodes.length; i++) uiNodes[i].remove();
    const msgDone = document.querySelectorAll('[data-td-msg-done]');
    for (let i = 0; i < msgDone.length; i++) msgDone[i].removeAttribute('data-td-msg-done');
    const codeDone = document.querySelectorAll('[data-td-code-done]');
    for (let i = 0; i < codeDone.length; i++) codeDone[i].removeAttribute('data-td-code-done');
    const imgDone = document.querySelectorAll('[data-td-img-done]');
    for (let i = 0; i < imgDone.length; i++) imgDone[i].removeAttribute('data-td-img-done');
    const wraps = document.querySelectorAll('[data-td-img-wrap]');
    for (let i = 0; i < wraps.length; i++) {
      wraps[i].classList.remove('td-img-wrap');
      wraps[i].removeAttribute('data-td-img-wrap');
    }
  }

  function runPingHealth() {
    const ad = adapterFor(cfg.adapterKey);
    const containerEl = safeQueryFirst(document, ad.container || []);
    const messages = findAssistantMessages(ad);
    let finishedCount = 0;
    let actionRowsCount = 0;
    let codeBlocksCount = 0;
    let imagesCount = 0;
    for (let i = 0; i < messages.length; i++) {
      const m = messages[i];
      if (isAssistantMessageFinished(m, ad)) finishedCount += 1;
      if (findActionRowForMessage(m, ad)) actionRowsCount += 1;
      const content = findContentRoot(m, ad);
      codeBlocksCount += safeQueryAll(content, ad.codeBlock || ['pre']).length;
      const imgs = Array.from(content.querySelectorAll('img')).filter(isQualifyingImage);
      imagesCount += imgs.length;
    }

    const report = {
      ok: Boolean(containerEl) && (messages.length === 0 || actionRowsCount > 0),
      provider: cfg.provider,
      matchedSelectors: {
        container: firstMatchingSelector(document, ad.container || []),
        message: firstMatchingSelector(containerEl || document, ad.message || []),
        content: messages[0] ? firstMatchingSelector(messages[0], ad.content || []) : null,
        actionRow: messages[0] ? firstMatchingSelector(findTurnWrapper(messages[0]), ad.actionRow || []) : null,
        codeBlock: messages[0] ? firstMatchingSelector(findContentRoot(messages[0], ad), ad.codeBlock || []) : null,
      },
      counts: {
        messages: messages.length,
        finishedMessages: finishedCount,
        actionRows: actionRowsCount,
        codeBlocks: codeBlocksCount,
        images: imagesCount,
      },
    };
    postToHost({ type: 'ping', health: report });
    return report;
  }

  function markButtonAdded(buttonId) {
    if (!buttonId || typeof buttonId !== 'string') return false;
    const btns = document.querySelectorAll('[data-td-btn-id]');
    for (let i = 0; i < btns.length; i++) {
      if (btns[i].getAttribute('data-td-btn-id') === buttonId) {
        btns[i].classList.add('td-added');
        const svg = btns[i].querySelector('svg');
        if (svg) svg.replaceWith(createSvgIcon('check'));
        const span = btns[i].querySelector('span');
        if (span) span.textContent = 'Added';
        btns[i].setAttribute('aria-label', 'Added to NotesDesk note');
        btns[i].setAttribute('title', 'Added to NotesDesk note');
        return true;
      }
    }
    return false;
  }

  function buildDiagnosticsSummary(ad, messages, targetMsg, extra) {
    const containerEl = safeQueryFirst(document, ad.container || []);
    const stopVisible = Boolean(safeQueryFirst(document, ad.stopStreamingGlobal || []));
    const finishedCount = messages.filter((m) => isAssistantMessageFinished(m, ad)).length;
    return Object.assign(
      {
        provider: cfg.provider,
        matchedContainer: firstMatchingSelector(document, ad.container || []),
        matchedMessage: firstMatchingSelector(containerEl || document, ad.message || []),
        matchedContent: targetMsg ? firstMatchingSelector(targetMsg, ad.content || []) : null,
        messageCount: messages.length,
        finishedCount: finishedCount,
        stopVisible: stopVisible,
        targetTag: targetMsg ? targetMsg.tagName : null,
      },
      extra || {},
    );
  }

  function lastFinishedAssistantMessage(ad) {
    const messages = findAssistantMessages(ad);
    if (messages.length === 0) {
      const stopVisible = Boolean(safeQueryFirst(document, ad.stopStreamingGlobal || []));
      return {
        status: stopVisible ? 'streaming' : 'none',
        messages: messages,
        message: null,
        contentRoot: null,
      };
    }
    const latest = messages[messages.length - 1];
    if (!isAssistantMessageFinished(latest, ad)) {
      return {
        status: 'streaming',
        messages: messages,
        message: latest,
        contentRoot: null,
      };
    }
    return {
      status: 'ok',
      messages: messages,
      message: latest,
      contentRoot: findContentRoot(latest, ad),
    };
  }

  function collectReplyImages(contentRoot, ad) {
    if (!contentRoot) return [];
    const imgs = Array.from(contentRoot.querySelectorAll('img'));
    const refs = [];
    const seen = new Set();
    for (let i = 0; i < imgs.length && refs.length < MAX_IMAGES_PER_MSG; i++) {
      const img = imgs[i];
      if (isChromeElement(img, ad)) continue;
      if (img.closest && isAdOrSponsoredNode(img.closest('aside, section, div'), ad)) continue;
      if (!isQualifyingImage(img)) continue;
      const src = (img.currentSrc || img.getAttribute('src') || '').trim();
      if (!src || seen.has(src)) continue;
      seen.add(src);
      const alt = (img.getAttribute('alt') || 'AI image').replace(/[\[\]\r\n]/g, ' ').trim() || 'AI image';
      refs.push({ el: img, src: src, alt: alt });
    }
    return refs;
  }

  function isLoopbackHost(host) {
    return /^(?:localhost|127\.0\.0\.1|\[::1\]|::1)$/i.test(String(host || '').trim());
  }

  function extractYouTubeMarkdown() {
    if (typeof location === 'undefined' || !/(?:^|\.)youtube\.com$/i.test(location.hostname || '')) {
      return null;
    }
    const titleEl = safeQueryFirst(document, [
      '#above-the-fold #title h1',
      'ytd-watch-metadata #title h1',
      'h1.ytd-watch-metadata',
      'h1',
    ]);
    const channelEl = safeQueryFirst(document, [
      '#above-the-fold #channel-name a',
      'ytd-watch-metadata #channel-name a',
      'ytd-channel-name a',
    ]);
    const descEl = safeQueryFirst(document, [
      '#description-inner',
      '#attributed-snippet-text',
      'ytd-text-inline-expander #plain-snippet-text',
      '#description',
    ]);
    const title = titleEl ? (titleEl.textContent || '').replace(/\s+/g, ' ').trim() : '';
    const channel = channelEl ? (channelEl.textContent || '').replace(/\s+/g, ' ').trim() : '';
    const descRes = descEl ? domToMarkdown(descEl, 'browser', { stripLayoutChrome: true }) : { markdown: '', images: [] };
    if (!title && !descRes.markdown) return null;
    const parts = [];
    if (title) parts.push('# ' + title);
    if (channel) parts.push('**Channel:** ' + channel);
    parts.push('**URL:** ' + location.href);
    if (descRes.markdown) parts.push(descRes.markdown);
    return {
      markdown: parts.join('\n\n').slice(0, MAX_TEXT_CHARS),
      images: descRes.images,
    };
  }

  function computeReplyStatus() {
    const ad = adapterFor(cfg.adapterKey);
    const sel = typeof window.getSelection === 'function' ? window.getSelection() : null;
    const hasSelection = Boolean(sel && !sel.isCollapsed && sel.rangeCount > 0 && sel.toString().trim());
    if (cfg.adapterKey === 'browser') {
      const rootEl = findBrowserContentRoot(ad);
      const imageRefs = rootEl ? collectReplyImages(rootEl, ad) : [];
      const hasBody = Boolean(document.body && (document.body.textContent || '').trim().length > 0);
      return {
        provider: cfg.provider,
        hasFinishedReply: hasBody,
        isStreaming: false,
        lastReplyImageCount: imageRefs.length,
        hasSelection: hasSelection,
      };
    }
    const res = lastFinishedAssistantMessage(ad);
    const imageRefs = res.status === 'ok' && res.contentRoot ? collectReplyImages(res.contentRoot, ad) : [];
    return {
      provider: cfg.provider,
      hasFinishedReply: res.status === 'ok',
      isStreaming: res.status === 'streaming',
      lastReplyImageCount: imageRefs.length,
      hasSelection: hasSelection,
    };
  }

  function emitReplyStatusNow() {
    if (typeof document === 'undefined' || root.__TD_TEST_EXPORTS__) return;
    const isHttps = typeof location !== 'undefined' && location.protocol === 'https:';
    const isBrowserLoopback =
      cfg.adapterKey === 'browser' &&
      typeof location !== 'undefined' &&
      location.protocol === 'http:' &&
      isLoopbackHost(location.hostname);
    if (!isHttps && !isBrowserLoopback && !root.__TD_ENABLE_STATUS__) {
      return;
    }
    const st = computeReplyStatus();
    const key = JSON.stringify(st);
    if (key === lastStatusJson) return;
    lastStatusJson = key;
    postToHost({ type: 'reply_status', status: st });
  }

  function scheduleReplyStatus() {
    if (typeof document === 'undefined' || root.__TD_TEST_EXPORTS__) return;
    if (replyStatusTimer) clearTimeout(replyStatusTimer);
    replyStatusTimer = setTimeout(() => {
      replyStatusTimer = null;
      emitReplyStatusNow();
    }, 450);
  }

  async function extractLastReplyData() {
    const ad = adapterFor(cfg.adapterKey);
    if (cfg.adapterKey === 'browser') {
      const yt = extractYouTubeMarkdown();
      if (yt) {
        const ytImages = await resolveImagePayloads(yt.images);
        return {
          ok: true,
          errorCode: null,
          markdown: yt.markdown,
          images: ytImages,
          diagnostics: { provider: cfg.provider, adapterKey: 'browser', mode: 'youtube' },
        };
      }
      const rootEl = findBrowserContentRoot(ad);
      if (!rootEl) {
        return {
          ok: false,
          errorCode: 'empty_reply',
          markdown: '',
          images: [],
          diagnostics: { provider: cfg.provider, adapterKey: 'browser' },
        };
      }
      const res = domToMarkdown(rootEl, 'browser', { stripLayoutChrome: true });
      const imageRefs = res.images.length > 0 ? res.images : collectReplyImages(rootEl, ad);
      const images = await resolveImagePayloads(imageRefs);
      let markdown = res.markdown;
      if (!markdown && typeof document !== 'undefined' && document.title) {
        markdown = '# ' + document.title.trim() + (typeof location !== 'undefined' ? '\n\n' + location.href : '');
      }
      if (!markdown && images.length === 0) {
        return {
          ok: false,
          errorCode: 'empty_reply',
          markdown: '',
          images: [],
          diagnostics: { provider: cfg.provider, adapterKey: 'browser' },
        };
      }
      return {
        ok: true,
        errorCode: null,
        markdown: markdown,
        images: images,
        diagnostics: { provider: cfg.provider, adapterKey: 'browser', imageCount: images.length },
      };
    }

    const located = lastFinishedAssistantMessage(ad);
    if (located.status === 'streaming') {
      return {
        ok: false,
        errorCode: 'still_streaming',
        markdown: '',
        images: [],
        diagnostics: buildDiagnosticsSummary(ad, located.messages, located.message),
      };
    }
    if (located.status !== 'ok' || !located.contentRoot) {
      return {
        ok: false,
        errorCode: 'no_finished_reply',
        markdown: '',
        images: [],
        diagnostics: buildDiagnosticsSummary(ad, located.messages, located.message),
      };
    }
    const res = domToMarkdown(located.contentRoot, cfg.adapterKey);
    const imageRefs = res.images.length > 0 ? res.images : collectReplyImages(located.contentRoot, ad);
    const images = await resolveImagePayloads(imageRefs);
    if (!res.markdown && images.length === 0) {
      return {
        ok: false,
        errorCode: 'empty_reply',
        markdown: '',
        images: [],
        diagnostics: buildDiagnosticsSummary(ad, located.messages, located.message),
      };
    }
    return {
      ok: true,
      errorCode: null,
      markdown: res.markdown,
      images: images,
      diagnostics: buildDiagnosticsSummary(ad, located.messages, located.message, { imageCount: images.length }),
    };
  }

  async function extractSelectionData() {
    const ad = adapterFor(cfg.adapterKey);
    const sel = typeof window.getSelection === 'function' ? window.getSelection() : null;
    if (!sel || sel.isCollapsed || sel.rangeCount === 0 || !sel.toString().trim()) {
      return {
        ok: false,
        errorCode: 'no_selection',
        markdown: '',
        images: [],
        diagnostics: buildDiagnosticsSummary(ad, findAssistantMessages(ad), null),
      };
    }
    const wrap = document.createElement('div');
    for (let i = 0; i < sel.rangeCount; i++) {
      wrap.appendChild(sel.getRangeAt(i).cloneContents());
    }
    const res = domToMarkdown(wrap, cfg.adapterKey);
    const images = await resolveImagePayloads(res.images);
    if (!res.markdown && images.length === 0) {
      return {
        ok: false,
        errorCode: 'empty_reply',
        markdown: '',
        images: [],
        diagnostics: buildDiagnosticsSummary(ad, findAssistantMessages(ad), null),
      };
    }
    return {
      ok: true,
      errorCode: null,
      markdown: res.markdown,
      images: images,
      diagnostics: null,
    };
  }

  async function collectLastReplyImagesData() {
    const ad = adapterFor(cfg.adapterKey);
    if (cfg.adapterKey === 'browser') {
      const rootEl = findBrowserContentRoot(ad);
      const refs = rootEl ? collectReplyImages(rootEl, ad) : [];
      if (refs.length === 0) {
        return {
          ok: false,
          errorCode: 'no_images_in_reply',
          markdown: '',
          images: [],
          diagnostics: { provider: cfg.provider, adapterKey: 'browser' },
        };
      }
      const images = await resolveImagePayloads(refs);
      return {
        ok: true,
        errorCode: null,
        markdown: '',
        images: images,
        diagnostics: { provider: cfg.provider, adapterKey: 'browser', imageCount: images.length },
      };
    }
    const located = lastFinishedAssistantMessage(ad);
    if (located.status === 'streaming') {
      return {
        ok: false,
        errorCode: 'still_streaming',
        markdown: '',
        images: [],
        diagnostics: buildDiagnosticsSummary(ad, located.messages, located.message),
      };
    }
    if (located.status !== 'ok' || !located.contentRoot) {
      return {
        ok: false,
        errorCode: 'no_finished_reply',
        markdown: '',
        images: [],
        diagnostics: buildDiagnosticsSummary(ad, located.messages, located.message),
      };
    }
    const refs = collectReplyImages(located.contentRoot, ad);
    if (refs.length === 0) {
      return {
        ok: false,
        errorCode: 'no_images_in_reply',
        markdown: '',
        images: [],
        diagnostics: buildDiagnosticsSummary(ad, located.messages, located.message, { rawImgCount: located.contentRoot.querySelectorAll('img').length }),
      };
    }
    const images = await resolveImagePayloads(refs);
    return {
      ok: true,
      errorCode: null,
      markdown: '',
      images: images,
      diagnostics: buildDiagnosticsSummary(ad, located.messages, located.message, { imageCount: images.length }),
    };
  }

  function isElementVisible(el) {
    if (!el || el.nodeType !== 1) return false;
    if (typeof el.getBoundingClientRect === 'function') {
      const r = el.getBoundingClientRect();
      if (r.width === 0 && r.height === 0 && typeof getComputedStyle === 'function') {
        const st = getComputedStyle(el);
        if (st.display === 'none' || st.visibility === 'hidden') return false;
      }
    }
    return true;
  }

  function fillComposer(text) {
    const ad = adapterFor(cfg.adapterKey);
    const sels = ad.composer || ['textarea', 'div[contenteditable="true"]'];
    let target = null;
    let matchedSelector = null;
    for (let i = 0; i < sels.length; i++) {
      let candidates = [];
      try {
        candidates = Array.from(document.querySelectorAll(sels[i]));
      } catch (_) {
        candidates = [];
      }
      const visible = candidates.find((el) => isElementVisible(el));
      if (visible) {
        target = visible;
        matchedSelector = sels[i];
        break;
      }
    }
    if (!target) {
      return { ok: false, errorCode: 'composer_not_found', selector: null };
    }
    const val = String(text || '');
    try {
      if (typeof target.focus === 'function') target.focus();
      if (target.tagName === 'TEXTAREA' || target.tagName === 'INPUT') {
        const proto = target.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
        const setter = Object.getOwnPropertyDescriptor(proto, 'value');
        if (setter && setter.set) {
          setter.set.call(target, val);
        } else {
          target.value = val;
        }
        target.dispatchEvent(new Event('input', { bubbles: true }));
        target.dispatchEvent(new Event('change', { bubbles: true }));
      } else {
        target.textContent = val;
        target.dispatchEvent(new Event('input', { bubbles: true }));
      }
      // Strictly never submit or press Enter — the user reviews and sends manually.
      return { ok: true, errorCode: null, selector: matchedSelector };
    } catch (_) {
      return { ok: false, errorCode: 'composer_fill_failed', selector: matchedSelector };
    }
  }

  function startObserver() {
    if (observer || typeof MutationObserver !== 'function') return;
    const target = document.body || document.documentElement;
    if (!target) return;
    observer = new MutationObserver(() => scheduleScan());
    observer.observe(target, { childList: true, subtree: true });
  }

  function applyConfig(next) {
    if (!next || typeof next !== 'object') return;
    const prevFeatures = JSON.stringify(cfg.features);
    const prevStyle = cfg.style;
    const prevAdapters = JSON.stringify(cfg.adapters);
    cfg = Object.assign({}, cfg, next, {
      adapterKey: resolveAdapterKey(
        typeof next.provider === 'string' ? next.provider : cfg.provider,
        next.adapterKey || cfg.adapterKey,
      ),
      providers: Object.assign({}, cfg.providers, next.providers || {}),
      features: Object.assign({}, cfg.features, next.features || {}),
      adapters: Object.assign({}, getBaseAdapters(), next.adapters || cfg.adapters || {}),
    });

    if (!isEffectiveEnabled()) {
      removeAllInjected();
      return;
    }
    if (
      prevFeatures !== JSON.stringify(cfg.features) ||
      prevStyle !== cfg.style ||
      prevAdapters !== JSON.stringify(cfg.adapters)
    ) {
      removeAllInjected();
    }
    startObserver();
    scanDomNow();
  }

  // Expose fixed isolated-world functions for host -> world updates (never visible to page JS).
  root.__tdApplyConfig = applyConfig;
  root.__tdMarkAdded = markButtonAdded;
  root.__tdRunPing = runPingHealth;
  root.__tdExtractLastReply = function (requestId) {
    void (async () => {
      try {
        const res = await extractLastReplyData();
        postToHost(Object.assign({ type: 'extract_reply_result', requestId: requestId }, res));
      } catch (_) {
        postToHost({ type: 'extract_reply_result', requestId: requestId, ok: false, errorCode: 'extraction_failed', markdown: '', images: [] });
      }
    })();
  };
  root.__tdExtractSelection = function (requestId) {
    void (async () => {
      try {
        const res = await extractSelectionData();
        postToHost(Object.assign({ type: 'extract_selection_result', requestId: requestId }, res));
      } catch (_) {
        postToHost({ type: 'extract_selection_result', requestId: requestId, ok: false, errorCode: 'extraction_failed', markdown: '', images: [] });
      }
    })();
  };
  root.__tdCollectLastReplyImages = function (requestId) {
    void (async () => {
      try {
        const res = await collectLastReplyImagesData();
        postToHost(Object.assign({ type: 'reply_images_result', requestId: requestId }, res));
      } catch (_) {
        postToHost({ type: 'reply_images_result', requestId: requestId, ok: false, errorCode: 'extraction_failed', markdown: '', images: [] });
      }
    })();
  };
  root.__tdFillComposer = function (requestId, text) {
    const res = fillComposer(text);
    postToHost(Object.assign({ type: 'fill_composer_result', requestId: requestId }, res));
  };

  if (root.__TD_TEST_EXPORTS__) {
    root.__TD_WEB_INJECT__ = {
      DEFAULT_ADAPTERS: DEFAULT_ADAPTERS,
      domToMarkdown: domToMarkdown,
      extractCodeBlockData: extractCodeBlockData,
      isAdOrSponsoredNode: isAdOrSponsoredNode,
      isAssistantMessageFinished: isAssistantMessageFinished,
      isQualifyingImage: isQualifyingImage,
      lastFinishedAssistantMessage: lastFinishedAssistantMessage,
      collectReplyImages: collectReplyImages,
      extractLastReplyData: extractLastReplyData,
      extractSelectionData: extractSelectionData,
      collectLastReplyImagesData: collectLastReplyImagesData,
      fillComposer: fillComposer,
      scanDomNow: scanDomNow,
      removeAllInjected: removeAllInjected,
      runPingHealth: runPingHealth,
      markButtonAdded: markButtonAdded,
      applyConfig: applyConfig,
    };
    return;
  }

  if (typeof document !== 'undefined') {
    startObserver();
    if (isEffectiveEnabled()) scanDomNow();

    document.addEventListener('selectionchange', () => {
      setTimeout(updateSelectionPill, 20);
      scheduleReplyStatus();
    });
    document.addEventListener('mouseup', () => {
      setTimeout(updateSelectionPill, 15);
    });
    window.addEventListener('scroll', hideSelectionPill, true);
    window.addEventListener('popstate', () => {
      lastHref = location.href;
      hideSelectionPill();
      setTimeout(scanDomNow, 250);
    });
    routeTimer = setInterval(() => {
      if (location.href !== lastHref) {
        lastHref = location.href;
        hideSelectionPill();
        scanDomNow();
      }
    }, 600);
    window.addEventListener('beforeunload', () => {
      if (routeTimer) clearInterval(routeTimer);
      if (replyStatusTimer) clearTimeout(replyStatusTimer);
      if (observer) observer.disconnect();
    });
  }
})(typeof globalThis !== 'undefined' ? globalThis : window);
