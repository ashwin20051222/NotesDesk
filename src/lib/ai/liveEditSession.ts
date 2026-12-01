/**
 * Coordinates Review & Live streaming AI edit sessions on the active open note:
 * - Review mode (default; always used for Web tabs): updates `AiEditPreview`
 *   highlights as ops parse and waits for explicit user Apply/Dismiss.
 * - Live mode (opt-in, API mode only): tracks initial block anchors via
 *   `editor.on('transaction')` mapping, applies each valid op as it finishes
 *   streaming, stops cleanly on page navigation or Abort, and offers 1-click Undo all.
 */
import type { Editor, JSONContent } from '@tiptap/core';
import type { Transaction } from '@tiptap/pm/state';
import {
  clearAiEditPreview,
  flashAiEditApplied,
  setAiEditPreview,
} from '../editor/ai-edit-preview';
import { markdownToTipTapNodes } from './markdownNodes';
import {
  applyPlan,
  containsUnsafeHtml,
  createEditStreamParser,
  MAX_EDIT_BYTES,
  MAX_EDIT_OPS,
  planEdit,
  planToPreviewMarkers,
  restoreDocSnapshot,
  type EditPlan,
  type NoteSnapshot,
  type RawEditOp,
} from './noteEdit';

export type LiveSessionMode = 'review' | 'live';

interface BlockAnchor {
  from: number;
  to: number;
  alive: boolean;
  index: number;
  text: string;
  markdown: string;
}

export interface LiveSessionState {
  mode: LiveSessionMode;
  pageId: string;
  undoDocJson: JSONContent | null;
  liveAppliedCount: number;
  aborted: boolean;
  errors: string[];
  summary: string;
}

export function createEditSession(
  editor: Editor,
  snapshot: NoteSnapshot,
  mode: LiveSessionMode,
  showInlinePreview = true,
) {
  const parser = createEditStreamParser();
  const anchors = new Map<string, BlockAnchor>();
  for (const b of snapshot.blocks) {
    anchors.set(b.id, {
      from: b.from,
      to: b.to,
      alive: true,
      index: b.index,
      text: b.text,
      markdown: b.markdown,
    });
  }

  let undoDocJson: JSONContent | null = mode === 'live' ? editor.getJSON() : null;
  let liveAppliedCount = 0;
  let totalLiveOpsSeen = 0;
  let totalLiveBytes = 0;
  let aborted = false;
  let fullRaw = '';
  const liveErrors: string[] = [];
  const accumulatedOps: RawEditOp[] = [];
  let onStateChange: (() => void) | null = null;

  const onTx = ({ transaction }: { transaction: Transaction }) => {
    if (!transaction.docChanged || mode !== 'live') return;
    for (const anchor of anchors.values()) {
      if (!anchor.alive) continue;
      const mappedFrom = transaction.mapping.mapResult(anchor.from, 1);
      const mappedTo = transaction.mapping.mapResult(anchor.to, -1);
      anchor.from = mappedFrom.pos;
      anchor.to = mappedTo.pos;
      if (mappedTo.pos <= mappedFrom.pos && mappedFrom.deleted) {
        anchor.alive = false;
      }
    }
  };

  if (mode === 'live' && !editor.isDestroyed) {
    editor.on('transaction', onTx);
  }

  function applyLiveOp(r: RawEditOp) {
    if (aborted || editor.isDestroyed || !editor.isEditable) return;
    totalLiveOpsSeen += 1;
    if (totalLiveOpsSeen > MAX_EDIT_OPS) {
      liveErrors.push('Stopped after reaching 50 edit ops limit.');
      return;
    }

    let md = r.markdown ?? r.text ?? '';
    if (r.op === 'set_heading') {
      const lvl = Math.min(3, Math.max(1, Math.round(r.level ?? 2)));
      const anchor = r.target ? anchors.get(r.target) : undefined;
      const bodyText = (md || anchor?.text || '').replace(/^#+\s*/, '').trim();
      md = `${'#'.repeat(lvl)} ${bodyText}`;
    }

    totalLiveBytes += md.length;
    if (totalLiveBytes > MAX_EDIT_BYTES) {
      liveErrors.push('Stopped after exceeding 200 KB payload limit.');
      return;
    }
    if (containsUnsafeHtml(md)) {
      liveErrors.push('Blocked unsafe HTML/script op.');
      return;
    }

    const { state, view } = editor;
    const schema = state.schema;
    const tr = state.tr;
    let flashRange: { from: number; to: number } | null = null;

    if (r.op === 'append') {
      const nodes = markdownToTipTapNodes(md);
      if (!nodes.length) return;
      const pmNodes = nodes.map((n) => schema.nodeFromJSON(n));
      const isOnlyEmpty =
        state.doc.childCount === 1 &&
        state.doc.firstChild?.type.name === 'paragraph' &&
        state.doc.firstChild.content.size === 0;
      if (isOnlyEmpty) {
        tr.replaceWith(0, state.doc.content.size, pmNodes);
        flashRange = { from: 0, to: tr.doc.content.size };
      } else {
        const pos = state.doc.content.size;
        tr.insert(pos, pmNodes);
        flashRange = { from: pos, to: tr.doc.content.size };
      }
    } else if (r.op === 'replace_range') {
      const aFrom = r.from ? anchors.get(r.from) : undefined;
      const aTo = r.to ? anchors.get(r.to) : undefined;
      if (!aFrom || !aTo || !aFrom.alive || !aTo.alive || aFrom.index > aTo.index) {
        liveErrors.push(`Skipped invalid range ${r.from ?? ''}..${r.to ?? ''}`);
        return;
      }
      if (r.expect && !aFrom.text.includes(r.expect) && !aFrom.markdown.includes(r.expect)) {
        liveErrors.push(`Skipped stale target ${r.from}`);
        return;
      }
      const nodes = markdownToTipTapNodes(md);
      if (!nodes.length) return;
      const pmNodes = nodes.map((n) => schema.nodeFromJSON(n));
      const from = Math.max(0, Math.min(state.doc.content.size, aFrom.from));
      const to = Math.max(from, Math.min(state.doc.content.size, aTo.to));
      const before = state.doc.content.size;
      tr.replaceWith(from, to, pmNodes);
      const after = to + (tr.doc.content.size - before);
      if (after > from) flashRange = { from, to: after };
      aFrom.alive = false;
      aTo.alive = false;
    } else {
      const anchor = r.target ? anchors.get(r.target) : undefined;
      if (!anchor || !anchor.alive) {
        liveErrors.push(`Skipped missing target ${r.target ?? ''}`);
        return;
      }
      if (r.expect && !anchor.text.includes(r.expect) && !anchor.markdown.includes(r.expect)) {
        liveErrors.push(`Skipped stale target ${r.target}`);
        return;
      }
      if (r.op === 'delete') {
        const from = Math.max(0, Math.min(state.doc.content.size, anchor.from));
        const to = Math.max(from, Math.min(state.doc.content.size, anchor.to));
        if (to > from) tr.delete(from, to);
        anchor.alive = false;
      } else {
        const nodes = markdownToTipTapNodes(md);
        if (!nodes.length) return;
        const pmNodes = nodes.map((n) => schema.nodeFromJSON(n));
        if (r.op === 'insert_after') {
          const pos = Math.max(0, Math.min(state.doc.content.size, anchor.to));
          const before = state.doc.content.size;
          tr.insert(pos, pmNodes);
          flashRange = { from: pos, to: pos + (tr.doc.content.size - before) };
        } else if (r.op === 'insert_before') {
          const pos = Math.max(0, Math.min(state.doc.content.size, anchor.from));
          const before = state.doc.content.size;
          tr.insert(pos, pmNodes);
          flashRange = { from: pos, to: pos + (tr.doc.content.size - before) };
        } else {
          // replace | set_heading
          const from = Math.max(0, Math.min(state.doc.content.size, anchor.from));
          const to = Math.max(from, Math.min(state.doc.content.size, anchor.to));
          const before = state.doc.content.size;
          tr.replaceWith(from, to, pmNodes);
          const after = to + (tr.doc.content.size - before);
          if (after > from) flashRange = { from, to: after };
          anchor.alive = false;
        }
      }
    }

    if (tr.doc.childCount === 0 && schema.nodes.paragraph) {
      tr.insert(0, schema.nodes.paragraph.create());
    }
    tr.scrollIntoView();
    view.dispatch(tr);
    if (flashRange) flashAiEditApplied(editor, [flashRange]);
    liveAppliedCount += 1;
    onStateChange?.();
  }

  return {
    pushChunk(chunk: string) {
      if (aborted) return;
      fullRaw += chunk;
      const newOps = parser.push(chunk);
      if (newOps.length > 0) {
        accumulatedOps.push(...newOps);
        if (mode === 'live') {
          for (const op of newOps) applyLiveOp(op);
        } else if (showInlinePreview && !editor.isDestroyed) {
          const draftPlan = planEdit(snapshot, accumulatedOps);
          setAiEditPreview(editor, planToPreviewMarkers(draftPlan));
        }
      }
    },
    finish(): { plan: EditPlan; liveAppliedCount: number; undoDocJson: JSONContent | null; errors: string[] } {
      if (mode === 'live' && !editor.isDestroyed) {
        editor.off('transaction', onTx);
      }
      parser._fullRaw = fullRaw;
      const parsed = parser.finish();
      const remaining = parsed.ops.slice(accumulatedOps.length);
      if (mode === 'live' && !aborted && remaining.length > 0) {
        for (const op of remaining) applyLiveOp(op);
      }
      if (mode === 'live' && liveAppliedCount > 0 && typeof window !== 'undefined') {
        window.dispatchEvent(new Event('td:flush'));
      }
      const plan = planEdit(snapshot, parsed.ops, parsed.summary, parsed.parseErrors);
      if (mode === 'review' && showInlinePreview && !aborted && !editor.isDestroyed) {
        setAiEditPreview(editor, planToPreviewMarkers(plan));
      }
      return {
        plan,
        liveAppliedCount,
        undoDocJson,
        errors: [...liveErrors],
      };
    },
    abort() {
      aborted = true;
      if (mode === 'live' && !editor.isDestroyed) {
        editor.off('transaction', onTx);
      }
      clearAiEditPreview(editor);
    },
    undoAll(): boolean {
      if (!undoDocJson) return false;
      return restoreDocSnapshot(editor, undoDocJson);
    },
    applyReviewPlan(plan: EditPlan) {
      const res = applyPlan(editor, plan);
      undoDocJson = res.undoDocJson;
      clearAiEditPreview(editor);
      return res;
    },
    onUpdate(fn: () => void) {
      onStateChange = fn;
    },
    get liveAppliedCount() {
      return liveAppliedCount;
    },
    get undoDocJson() {
      return undoDocJson;
    },
    get aborted() {
      return aborted;
    },
  };
}

