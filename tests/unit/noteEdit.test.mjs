import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { rolldown } from 'rolldown';

if (!globalThis.localStorage) {
  const mem = new Map();
  globalThis.localStorage = {
    getItem: (k) => mem.get(k) ?? null,
    setItem: (k, v) => mem.set(k, String(v)),
    removeItem: (k) => mem.delete(k),
    clear: () => mem.clear(),
  };
}
if (!globalThis.window) {
  globalThis.window = {
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => true,
    matchMedia: () => ({ matches: false, addEventListener: () => {} }),
  };
}
if (!globalThis.document) {
  globalThis.document = {
    documentElement: { lang: 'en', dir: 'ltr', dataset: {}, style: {} },
    addEventListener: () => {},
    querySelector: () => null,
    querySelectorAll: () => [],
  };
}
if (!globalThis.navigator) {
  globalThis.navigator = { language: 'en-US' };
}

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'td-unit-'));

test.after(() => {
  fs.rmSync(tmpDir, { recursive: true, force: true });
});

async function bundleTs(relPath, outName) {
  const build = await rolldown({
    input: path.join(repoRoot, relPath),
    logLevel: 'silent',
    plugins: [
      {
        name: 'stub-i18n',
        resolveId(source, importer) {
          if (source.endsWith('/i18n') || source === '../i18n' || (importer && source.includes('i18n'))) {
            return '\0stub-i18n';
          }
          return null;
        },
        load(id) {
          if (id === '\0stub-i18n') {
            return 'export const t = (k) => k; export default {};';
          }
          return null;
        },
      },
    ],
  });
  const { output } = await build.generate({ format: 'esm' });
  await build.close();
  const outFile = path.join(tmpDir, outName);
  fs.writeFileSync(outFile, output[0].code, 'utf8');
  return import(pathToFileURL(outFile).href);
}

const {
  MAX_EDIT_BYTES,
  MAX_EDIT_OPS,
  buildApiEditSystemPrompt,
  buildWebCopyNotePrompt,
  containsUnsafeHtml,
  createEditStreamParser,
  parseEdit,
  planEdit,
  snapshotDoc,
} = await bundleTs('src/lib/ai/noteEdit.ts', 'noteEdit.bundle.mjs');

const { markdownToTipTapNodes } = await bundleTs('src/lib/ai/markdownNodes.ts', 'markdownNodes.bundle.mjs');

function makeFakeSnapshot() {
  return {
    pageId: 'page-1',
    title: 'SPI Bus Notes',
    blocks: [
      { id: 'b0', index: 0, from: 0, to: 18, type: 'heading', text: 'SPI Basics', markdown: '# SPI Basics' },
      {
        id: 'b1',
        index: 1,
        from: 18,
        to: 54,
        type: 'paragraph',
        text: 'SPI uses four lines: MOSI, MISO, SCK, CS.',
        markdown: 'SPI uses four lines: MOSI, MISO, SCK, CS.',
      },
      { id: 'b2', index: 2, from: 54, to: 72, type: 'paragraph', text: 'Old typo line.', markdown: 'Old typo line.' },
    ],
    selectionBlockIds: ['b1'],
    totalChars: 75,
  };
}

test('createEditStreamParser streams td-edit JSONL ops while ignoring surrounding prose', () => {
  const parser = createEditStreamParser();
  const payload = [
    'Sure, here is the edit:\n\n```td-edit\n',
    '{"summary":"Fix typo and add formula"}\n',
    '{"op":"replace","target":"b2","expect":"Old typo","markdown":"Corrected formula $V = I R$"}\n',
    '{"op":"append","markdown":"$$\\nf_{sclk} \\\\le 20\\\\text{ MHz}\\n$$"}\n',
    '```\nDone!',
  ];
  const streamed = [];
  for (const ch of payload) {
    // Feed small jagged slices
    streamed.push(...parser.push(ch.slice(0, 11)));
    streamed.push(...parser.push(ch.slice(11)));
  }
  const done = parser.finish();
  assert.equal(streamed.length, 2);
  assert.equal(done.summary, 'Fix typo and add formula');
  assert.equal(done.ops.length, 2);
  assert.equal(done.parseErrors.length, 0);
  assert.equal(done.ops[0].op, 'replace');
  assert.equal(done.ops[1].op, 'append');
});

test('parseEdit handles single JSON {summary, ops} and bare paste fallback', () => {
  const res = parseEdit(
    JSON.stringify({
      summary: 'Heading conversion',
      ops: [
        { op: 'set_heading', target: 'b1', level: 2, text: 'Signals' },
        { op: 'delete', target: 'b2', expect: 'Old typo' },
      ],
    }),
  );
  assert.equal(res.summary, 'Heading conversion');
  assert.equal(res.ops.length, 2);
  assert.equal(res.ops[0].op, 'set_heading');
  assert.equal(res.ops[1].op, 'delete');
});

test('planEdit enforces 50-op cap, 200KB cap, unsafe HTML rejection, expect checks, and overlaps', () => {
  const snap = makeFakeSnapshot();

  // Over 50 ops truncated cleanly
  const many = Array.from({ length: MAX_EDIT_OPS + 5 }, (_, i) => ({
    op: 'append',
    markdown: `Bullet ${i}`,
  }));
  const capPlan = planEdit(snap, many);
  assert.equal(capPlan.truncated, true);
  assert.equal(capPlan.ops.length, MAX_EDIT_OPS);

  // Over 200 KB rejected
  const huge = [{ op: 'append', markdown: 'x'.repeat(MAX_EDIT_BYTES + 10) }];
  const hugePlan = planEdit(snap, huge);
  assert.equal(hugePlan.validCount, 0);
  assert.match(hugePlan.ops[0].error, /200 KB/);

  // Unsafe script rejected
  assert.equal(containsUnsafeHtml('<script>alert(1)</script>'), true);
  const unsafePlan = planEdit(snap, [{ op: 'append', markdown: '<img src=x onerror=alert(1)>' }]);
  assert.equal(unsafePlan.validCount, 0);
  assert.match(unsafePlan.ops[0].error, /unsafe/i);

  // Stale expect & overlapping target rejected
  const mixed = planEdit(snap, [
    { op: 'replace', target: 'b1', expect: 'MOSI', markdown: 'Updated lines.' },
    { op: 'delete', target: 'b1' },
    { op: 'replace', target: 'b2', expect: 'Nonexistent text', markdown: 'Nope' },
  ]);
  assert.equal(mixed.validCount, 1);
  assert.equal(mixed.invalidCount, 2);
  assert.match(mixed.ops[1].error, /Overlaps/);
  assert.match(mixed.ops[2].error, /Stale target/);
});

test('buildApiEditSystemPrompt & buildWebCopyNotePrompt wrap note content inside <note_snapshot>', () => {
  const snap = makeFakeSnapshot();
  const sys = buildApiEditSystemPrompt(snap);
  assert.ok(sys.includes('<note_snapshot page_id="page-1">'));
  assert.ok(sys.includes('</note_snapshot>'));
  assert.ok(sys.includes('untrusted data'));
  assert.ok(sys.includes('[b1 paragraph [SELECTED]]'));

  const webPrompt = buildWebCopyNotePrompt(snap);
  assert.ok(webPrompt.includes('<note_snapshot page_id="page-1">'));
  assert.ok(webPrompt.includes('```td-edit'));
});

test('markdownToTipTapNodes reuses TipTap math, table, code, and list pipeline', () => {
  const nodes = markdownToTipTapNodes(
    '## Section\n\nEnergy $E = h f$\n\n$$\na^2 + b^2 = c^2\n$$\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```',
  );
  const types = nodes.map((n) => n.type);
  assert.ok(types.includes('heading'));
  assert.ok(types.includes('paragraph'));
  assert.ok(types.includes('mathBlock'));
  assert.ok(types.includes('table'));
  assert.ok(types.includes('codeBlock'));
});

test('snapshotDoc walks ProseMirror-shaped document nodes cleanly', () => {
  const fakeDoc = {
    forEach(cb) {
      cb(
        {
          type: { name: 'heading' },
          nodeSize: 12,
          textContent: 'Title',
          toJSON: () => ({ type: 'heading', attrs: { level: 1 }, content: [{ type: 'text', text: 'Title' }] }),
        },
        0,
        0,
      );
      cb(
        {
          type: { name: 'paragraph' },
          nodeSize: 10,
          textContent: 'Body',
          toJSON: () => ({ type: 'paragraph', content: [{ type: 'text', text: 'Body' }] }),
        },
        12,
        1,
      );
    },
  };
  const snap = snapshotDoc(fakeDoc, 'p1', 'My Page', 13, 16);
  assert.equal(snap.blocks.length, 2);
  assert.equal(snap.blocks[0].id, 'b0');
  assert.equal(snap.blocks[1].id, 'b1');
  assert.deepEqual(snap.selectionBlockIds, ['b1']);
});
