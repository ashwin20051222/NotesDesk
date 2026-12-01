// Web-mode isolated-world inline "Add to note" tests:
// 1. Real DOM fixtures for ChatGPT, Claude, and Gemini running `src-tauri/src/ai/web_inject.js`
//    & `web_inject.css`: action-row placement, streaming/user/ad exclusion, KaTeX/code/table/image
//    conversion, `<32px` icon skip, selection pill, live toggle removal, mark-added, & ping.
// 2. End-to-end UI flow inside Thought Desk: `td:mock-web-inline-insert` -> `"From ChatGPT"`
//    approval popover -> offline image import & code language preservation -> single `Ctrl+Z` undo
//    -> Settings inline toggles, style segmented control, selector health check, and reset.
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { test, expect, open, MOD } from './fixtures';
import type { Page } from '@playwright/test';

const INJECT_JS_PATH = path.resolve('src-tauri/src/ai/web_inject.js');
const INJECT_CSS_PATH = path.resolve('src-tauri/src/ai/web_inject.css');
const INJECT_JS = fs.readFileSync(INJECT_JS_PATH, 'utf8');
const INJECT_CSS = fs.readFileSync(INJECT_CSS_PATH, 'utf8');

function makeSolidPngDataUrl(width: number, height: number, r = 56, g = 132, b = 244): string {
  const crcTable = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    crcTable[n] = c >>> 0;
  }
  const crc32 = (buf: Uint8Array) => {
    let c = 0xffffffff;
    for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Uint8Array) => {
    const out = Buffer.alloc(12 + data.length);
    out.writeUInt32BE(data.length, 0);
    out.write(type, 4, 4, 'ascii');
    Buffer.from(data).copy(out, 8);
    out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
    return out;
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB
  const rowBytes = 1 + width * 3;
  const raw = Buffer.alloc(rowBytes * height);
  for (let y = 0; y < height; y++) {
    const off = y * rowBytes;
    raw[off] = 0;
    for (let x = 0; x < width; x++) {
      raw[off + 1 + x * 3] = r;
      raw[off + 1 + x * 3 + 1] = g;
      raw[off + 1 + x * 3 + 2] = b;
    }
  }
  const idat = zlib.deflateSync(raw);
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const png = Buffer.concat([sig, chunk('IHDR', ihdr), chunk('IDAT', idat), chunk('IEND', new Uint8Array(0))]);
  return `data:image/png;base64,${png.toString('base64')}`;
}

const PNG_1X1_BASE64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X2ZkAAAAASUVORK5CYII=';
const DATA_PNG = `data:image/png;base64,${PNG_1X1_BASE64}`;
const DATA_PNG_48 = makeSolidPngDataUrl(48, 48);

const tree = (page: Page, title: string) =>
  page.locator('[role=tree][aria-label=Pages] .row', { hasText: title }).first();

interface PostedPayload {
  nonce: string;
  type: string;
  buttonId?: string | null;
  markdown?: string;
  language?: string | null;
  code?: string | null;
  src?: string;
  alt?: string;
  dataUrl?: string;
  health?: {
    ok: boolean;
    provider: string;
    matchedSelectors: Record<string, string | null>;
    counts: {
      messages: number;
      finishedMessages: number;
      actionRows: number;
      codeBlocks: number;
      images: number;
    };
  };
}

async function mountInjectorFixture(
  page: Page,
  provider: 'chatgpt' | 'claude' | 'gemini',
  bodyHtml: string,
  style: 'icon' | 'icon-label' = 'icon-label',
) {
  await page.setContent(`<!doctype html><html><head><style>${INJECT_CSS}</style></head><body>${bodyHtml}</body></html>`);
  await page.evaluate(
    ({ p, st }) => {
      (window as unknown as Record<string, unknown>).__posted = [];
      (window as unknown as Record<string, unknown>).__TD_BOOT__ = {
        nonce: 'fixture-nonce-123',
        provider: p,
        enabled: true,
        style: st,
      };
      (window as unknown as Record<string, unknown>).webkit = {
        messageHandlers: {
          tdAdd: {
            postMessage(raw: string) {
              const list = (window as unknown as { __posted: PostedPayload[] }).__posted;
              list.push(JSON.parse(raw));
            },
          },
        },
      };
    },
    { p: provider, st: style },
  );
  await page.addScriptTag({ content: INJECT_JS });
  await page.waitForTimeout(80);
}

test.use({
  viewport: { width: 1360, height: 840 },
  permissions: ['clipboard-read', 'clipboard-write'],
});

test('ChatGPT DOM fixture: placement, exclusions, math/code/table/image extraction, live toggle, markAdded, ping', async ({
  page,
}) => {
  const html = `
    <main>
      <aside aria-label="Sponsored Promotion" data-testid="sponsored-card">
        <div class="markdown"><p>Try ACME Cloud today!</p><pre><code>npm i acme</code></pre></div>
        <div><button aria-label="Copy">Copy</button></div>
      </aside>

      <article data-turn="user">
        <div data-message-author-role="user">
          <div class="markdown"><p>User question here</p></div>
        </div>
      </article>

      <article data-testid="conversation-turn-2" data-turn="assistant">
        <div data-message-author-role="assistant" data-message-id="asst-1">
          <div class="markdown prose">
            <h2>Paging Overview</h2>
            <p>Use <strong>multi-level</strong> tables with complexity <span class="katex"><math><semantics><annotation encoding="application/x-tex">O(1)</annotation></semantics></math></span>.</p>
            <ul>
              <li>Outer item
                <ol><li>Nested step</li></ol>
              </li>
            </ul>
            <table>
              <thead><tr><th>Term</th><th>Size</th></tr></thead>
              <tbody><tr><td>Page</td><td>4 KB</td></tr></tbody>
            </table>
            <pre>
              <div class="code-head"><span>c</span><button>Copy code</button></div>
              <div class="line-numbers" aria-hidden="true"><span>1</span><span>2</span></div>
              <code>int x = 0;
return x;</code>
            </pre>
            <img class="avatar" src="${DATA_PNG}" width="18" height="18" alt="assistant icon" style="width:18px;height:18px" />
            <img class="diagram" src="${DATA_PNG_48}" width="64" height="64" alt="Page table diagram" style="width:64px;height:64px" />
          </div>
          <div aria-label="Response actions" class="action-bar">
            <button data-testid="copy-turn-action-button" aria-label="Copy" type="button">Copy</button>
          </div>
        </div>
      </article>

      <article data-testid="conversation-turn-3" data-turn="assistant">
        <div data-message-author-role="assistant" data-message-id="asst-streaming">
          <div class="markdown result-streaming"><p>Still typing response...</p></div>
        </div>
      </article>
    </main>
  `;

  await mountInjectorFixture(page, 'chatgpt', html, 'icon-label');

  // Excludes user turn, streaming turn, ad/sponsored card, and <32px avatar image.
  await expect(page.locator('.td-msg-add-btn')).toHaveCount(1);
  await expect(page.locator('.td-code-add-btn, .td-code-overlay-btn')).toHaveCount(1);
  await expect(page.locator('.td-img-add-btn')).toHaveCount(1);
  await expect(page.locator('[data-testid="sponsored-card"] [data-td-ui="1"]')).toHaveCount(0);
  await expect(page.locator('[data-message-author-role="user"] [data-td-ui="1"]')).toHaveCount(0);
  await expect(page.locator('[data-message-id="asst-streaming"] [data-td-ui="1"]')).toHaveCount(0);

  // Clicking per-reply button extracts heading, bold, KaTeX TeX, nested list, GFM table, fenced code (without Copy/gutters), and diagram image only.
  await page.locator('.td-msg-add-btn').click();
  await page.waitForTimeout(80);
  const postedAfterMsg = await page.evaluate(() => (window as unknown as { __posted: PostedPayload[] }).__posted);
  expect(postedAfterMsg.length).toBe(1);
  const msgEv = postedAfterMsg[0];
  expect(msgEv.nonce).toBe('fixture-nonce-123');
  expect(msgEv.type).toBe('add_text');
  expect(msgEv.markdown).toContain('## Paging Overview');
  expect(msgEv.markdown).toContain('**multi-level**');
  expect(msgEv.markdown).toContain('$O(1)$');
  expect(msgEv.markdown).toContain('1. Nested step');
  expect(msgEv.markdown).toContain('| Term | Size |');
  expect(msgEv.markdown).toContain('```c\nint x = 0;\nreturn x;\n```');
  expect(msgEv.markdown).not.toContain('Copy code');
  expect(msgEv.markdown).toContain('![Page table diagram]');
  expect(msgEv.markdown).not.toContain('assistant icon');

  // Marking button added updates visual badge immediately.
  const marked = await page.evaluate((id) => {
    const fn = (window as unknown as { __tdMarkAdded: (id: string) => boolean }).__tdMarkAdded;
    return fn(id!);
  }, msgEv.buttonId);
  expect(marked).toBe(true);
  await expect(page.locator('.td-msg-add-btn')).toHaveClass(/td-added/);
  await expect(page.locator('.td-msg-add-btn')).toContainText('Added');

  // Code block button posts clean language + code.
  await page.locator('.td-code-add-btn').click();
  await page.waitForTimeout(50);
  const codeEv = await page.evaluate(() => (window as unknown as { __posted: PostedPayload[] }).__posted.at(-1)!);
  expect(codeEv.type).toBe('add_code');
  expect(codeEv.language).toBe('c');
  expect(codeEv.code).toBe('int x = 0;\nreturn x;');
  expect(codeEv.markdown).toBe('```c\nint x = 0;\nreturn x;\n```');

  // Image hover button posts dataUrl and alt.
  await page.locator('.td-img-wrap').hover();
  await page.locator('.td-img-add-btn').click({ force: true });
  await page.waitForTimeout(50);
  const imgEv = await page.evaluate(() => (window as unknown as { __posted: PostedPayload[] }).__posted.at(-1)!);
  expect(imgEv.type).toBe('add_image');
  expect(imgEv.dataUrl).toMatch(/^data:image\/png;base64,/);
  expect(imgEv.alt).toBe('Page table diagram');

  // Selecting text inside assistant message shows floating Add selection pill; selecting inside user turn hides it.
  await page.evaluate(() => {
    const target = document.querySelector('[data-message-id="asst-1"] h2')!;
    const range = document.createRange();
    range.selectNodeContents(target);
    const sel = window.getSelection()!;
    sel.removeAllRanges();
    sel.addRange(range);
    document.dispatchEvent(new Event('mouseup'));
  });
  await page.waitForTimeout(60);
  await expect(page.locator('.td-selection-pill')).toBeVisible();
  await page.locator('.td-selection-pill').click();
  await page.waitForTimeout(50);
  const selEv = await page.evaluate(() => (window as unknown as { __posted: PostedPayload[] }).__posted.at(-1)!);
  expect(selEv.type).toBe('add_selection');
  expect(selEv.markdown).toContain('Paging Overview');

  // Selector health check reports counts cleanly.
  const ping = await page.evaluate(() => {
    return (window as unknown as { __tdRunPing: () => PostedPayload['health'] }).__tdRunPing();
  });
  expect(ping?.ok).toBe(true);
  expect(ping?.provider).toBe('chatgpt');
  expect(ping?.counts.messages).toBe(2);
  expect(ping?.counts.finishedMessages).toBe(1);
  expect(ping?.counts.codeBlocks).toBe(1);
  expect(ping?.counts.images).toBe(1);

  // When streaming finishes (MutationObserver), second turn automatically gets an Add button.
  await page.evaluate(() => {
    const m = document.querySelector('[data-message-id="asst-streaming"] .markdown')!;
    m.classList.remove('result-streaming');
  });
  await page.waitForTimeout(350);
  await expect(page.locator('.td-msg-add-btn')).toHaveCount(2);

  // Toggling config off removes all injected DOM without page reload; toggling back restores icon-only buttons.
  await page.evaluate(() => {
    (window as unknown as { __tdApplyConfig: (c: Record<string, unknown>) => void }).__tdApplyConfig({
      enabled: false,
    });
  });
  await expect(page.locator('[data-td-ui="1"]')).toHaveCount(0);

  await page.evaluate(() => {
    (window as unknown as { __tdApplyConfig: (c: Record<string, unknown>) => void }).__tdApplyConfig({
      enabled: true,
      style: 'icon',
    });
  });
  await expect(page.locator('.td-msg-add-btn')).toHaveCount(2);
  await expect(page.locator('.td-msg-add-btn span')).toHaveCount(0);
});

test('Claude and Gemini DOM fixtures: accurate injection and streaming/disclaimer exclusions', async ({ page }) => {
  // 1. Claude fixture
  const claudeHtml = `
    <main data-testid="conversation-view">
      <div data-testid="user-message"><p>Ask Claude</p></div>
      <div data-testid="assistant-message" data-is-streaming="false">
        <div class="standard-markdown prose">
          <p>Syscall entry preserves <span class="katex"><annotation encoding="application/x-tex">R_0</annotation></span>.</p>
          <pre><div class="head"><span>rust</span><button>Copy</button></div><code>fn trap() {}</code></pre>
        </div>
        <div aria-label="Message actions">
          <button data-testid="action-bar-copy" aria-label="Copy" type="button">Copy</button>
        </div>
      </div>
      <div data-testid="assistant-message" data-is-streaming="true">
        <div class="standard-markdown prose"><p>Streaming partial...</p></div>
      </div>
    </main>
  `;
  await mountInjectorFixture(page, 'claude', claudeHtml, 'icon-label');
  await expect(page.locator('.td-msg-add-btn')).toHaveCount(1);
  await expect(page.locator('.td-code-add-btn, .td-code-overlay-btn')).toHaveCount(1);

  await page.locator('.td-msg-add-btn').click();
  await page.waitForTimeout(50);
  const claudeMsg = await page.evaluate(() => (window as unknown as { __posted: PostedPayload[] }).__posted.at(-1)!);
  expect(claudeMsg.markdown).toContain('$R_0$');
  expect(claudeMsg.markdown).toContain('```rust\nfn trap() {}\n```');

  // 2. Gemini fixture
  const geminiHtml = `
    <chat-window>
      <chat-window-content>
        <user-query><p>Gemini question</p></user-query>
        <model-response>
          <message-content>
            <div class="markdown">
              <p>Interrupt vector table layout</p>
              <code-block>
                <div class="code-block-decoration"><span>python</span><button aria-label="Copy code">Copy</button></div>
                <pre><code>vec = [0] * 16</code></pre>
              </code-block>
              <hallucination-disclaimer>Verify output carefully</hallucination-disclaimer>
            </div>
          </message-content>
          <message-actions>
            <button aria-label="Copy" type="button">Copy</button>
          </message-actions>
        </model-response>
      </chat-window-content>
    </chat-window>
  `;
  await mountInjectorFixture(page, 'gemini', geminiHtml, 'icon-label');
  await expect(page.locator('.td-msg-add-btn')).toHaveCount(1);
  await expect(page.locator('.td-code-add-btn, .td-code-overlay-btn')).toHaveCount(1);

  await page.locator('.td-code-add-btn').click();
  await page.waitForTimeout(50);
  const geminiCode = await page.evaluate(() => (window as unknown as { __posted: PostedPayload[] }).__posted.at(-1)!);
  expect(geminiCode.type).toBe('add_code');
  expect(geminiCode.language).toBe('python');
  expect(geminiCode.code).toBe('vec = [0] * 16');

  await page.locator('.td-msg-add-btn').click();
  await page.waitForTimeout(50);
  const geminiMsg = await page.evaluate(() => (window as unknown as { __posted: PostedPayload[] }).__posted.at(-1)!);
  expect(geminiMsg.markdown).toContain('Interrupt vector table layout');
  expect(geminiMsg.markdown).not.toContain('Verify output carefully');
});

test('Thought Desk UI flow: inline Web insert popover shows source, imports image/code, single Ctrl+Z undo, Settings controls', async ({
  page,
}) => {
  await open(page, '?mockWeb=1&mockWebState=ready');
  await tree(page, 'Getting started').click();
  await page.getByRole('button', { name: 'AI assistant' }).click();
  await expect(page.locator('.ai-panel')).toHaveCount(1);

  await test.step('Web inline reply event opens Add to note popover with "From ChatGPT", imports image + math, and undoes in one Ctrl+Z', async () => {
    await page.locator('.head-switcher').getByRole('radio', { name: 'ChatGPT' }).click();
    await expect(page.locator('.web-slot')).toBeVisible();

    await page.evaluate((imgDataUrl) => {
      window.dispatchEvent(
        new CustomEvent('td:mock-web-inline-insert', {
          detail: {
            provider: 'chatgpt',
            kind: 'add_text',
            buttonId: 'td-btn-1',
            markdown: `### Interrupts\n\nVector math $N = 256$\n\n![IRQ](${imgDataUrl})`,
            language: null,
            code: null,
            images: [
              {
                src: imgDataUrl,
                alt: 'IRQ',
                dataUrl: imgDataUrl,
                mime: 'image/png',
                rect: null,
              },
            ],
          },
        }),
      );
    }, DATA_PNG);

    const dlg = page.getByRole('dialog', { name: 'Add to note' });
    await expect(dlg).toBeVisible();
    await expect(dlg).toContainText('From ChatGPT');
    await expect(dlg.locator('input[type="checkbox"]')).toHaveCount(1);
    await dlg.getByRole('radio', { name: 'End of note' }).click();
    await dlg.getByRole('button', { name: 'Insert' }).click();
    await expect(dlg).toHaveCount(0);

    const editor = page.locator('.scroller .ProseMirror');
    await expect(editor).toContainText('Interrupts');
    await expect(editor.locator('.math-inline')).not.toHaveCount(0);
    await expect(editor.locator('img')).toHaveCount(1);

    // One Ctrl+Z removes the entire inserted chunk.
    await editor.click();
    await page.keyboard.press(`${MOD}+KeyZ`);
    await page.waitForTimeout(200);
    await expect(editor).not.toContainText('Interrupts');
    await expect(editor.locator('img')).toHaveCount(0);
  });

  await test.step('Web inline code block insertion preserves code language tag', async () => {
    await page.evaluate(() => {
      window.dispatchEvent(
        new CustomEvent('td:mock-web-inline-insert', {
          detail: {
            provider: 'chatgpt',
            kind: 'add_code',
            buttonId: 'td-btn-2',
            markdown: '```rust\npub fn irq_mask() -> u32 { 0xFF }\n```',
            language: 'rust',
            code: 'pub fn irq_mask() -> u32 { 0xFF }',
            images: [],
          },
        }),
      );
    });

    const dlg = page.getByRole('dialog', { name: 'Add to note' });
    await expect(dlg).toContainText('From ChatGPT');
    await dlg.getByRole('button', { name: 'Insert' }).click();
    await expect(dlg).toHaveCount(0);

    const editor = page.locator('.scroller .ProseMirror');
    await expect(editor.locator('pre code')).toContainText('irq_mask');
  });

  await test.step('Settings inline controls, button style, health check, copy report, and reset work cleanly', async () => {
    await page.getByRole('button', { name: 'AI settings', exact: true }).click();
    const modal = page.locator('.modal');
    await expect(modal).toBeVisible();

    await expect(modal.getByRole('switch', { name: 'Show Add buttons inside web pages' })).toBeVisible();
    await expect(modal).toContainText('Only the content you click is read; nothing is read in the background.');

    // Toggle button style and one feature toggle.
    await modal.getByRole('radio', { name: 'Icon + Add to note' }).click();
    await modal.getByRole('switch', { name: 'Per-code-block Add button' }).click();

    // Run Selector health check (uses dev-mock report) + copy report + reset.
    await modal.getByRole('button', { name: 'Check ChatGPT' }).click();
    await expect(modal).toContainText('ChatGPT: selectors healthy (2 finished replies, 1 code blocks, 0 images)');
    await modal.getByRole('button', { name: 'Copy report' }).first().click();

    await modal.getByRole('button', { name: 'Reset selectors to defaults' }).click();
    await expect(modal.getByRole('switch', { name: 'Per-code-block Add button' })).toHaveAttribute('aria-checked', 'true');
    await expect(modal.getByRole('radio', { name: 'Icon only' })).toHaveAttribute('aria-checked', 'true');
  });
});
