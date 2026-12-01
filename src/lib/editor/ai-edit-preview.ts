/**
 * ProseMirror decorations for live AI note editing:
 * - Preview highlights (`ai-edit-del`, `ai-edit-replace`) + inline insert preview widgets
 *   while an edit plan is being reviewed before approval.
 * - Brief `.ai-edit-applied` highlight flash after ops are committed.
 */
import { Extension, type Editor } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';

export interface AiPreviewMarker {
  kind: 'delete' | 'replace' | 'insert_after' | 'insert_before' | 'append' | 'replace_range' | 'set_heading';
  from: number;
  to: number;
  anchorPos: number;
  previewText?: string;
}

interface PreviewMeta {
  type: 'set_preview' | 'clear_preview' | 'flash_applied' | 'fade_applied';
  markers?: AiPreviewMarker[];
  ranges?: { from: number; to: number }[];
}

export const aiEditPreviewKey = new PluginKey<DecorationSet>('aiEditPreview');

const APPLIED_GLOW_MS = 2200;

function makePreviewWidget(text: string): HTMLElement {
  const box = document.createElement('div');
  box.className = 'ai-edit-insert-widget';
  box.setAttribute('contenteditable', 'false');
  const tag = document.createElement('span');
  tag.className = 'ai-edit-insert-tag';
  tag.textContent = '+ AI insert';
  const body = document.createElement('span');
  body.className = 'ai-edit-insert-text';
  const trimmed = text.trim();
  body.textContent = trimmed.length > 180 ? `${trimmed.slice(0, 177)}…` : trimmed;
  box.appendChild(tag);
  box.appendChild(body);
  return box;
}

export function setAiEditPreview(editor: Editor | null | undefined, markers: AiPreviewMarker[]) {
  if (!editor || editor.isDestroyed) return;
  editor.view.dispatch(
    editor.state.tr.setMeta(aiEditPreviewKey, {
      type: 'set_preview',
      markers,
    } satisfies PreviewMeta),
  );
}

export function clearAiEditPreview(editor: Editor | null | undefined) {
  if (!editor || editor.isDestroyed) return;
  editor.view.dispatch(
    editor.state.tr.setMeta(aiEditPreviewKey, {
      type: 'clear_preview',
    } satisfies PreviewMeta),
  );
}

export function flashAiEditApplied(
  editor: Editor | null | undefined,
  ranges: { from: number; to: number }[],
) {
  if (!editor || editor.isDestroyed || ranges.length === 0) return;
  editor.view.dispatch(
    editor.state.tr.setMeta(aiEditPreviewKey, {
      type: 'flash_applied',
      ranges,
    } satisfies PreviewMeta),
  );
}

export const AiEditPreview = Extension.create({
  name: 'aiEditPreview',

  addProseMirrorPlugins() {
    return [
      new Plugin<DecorationSet>({
        key: aiEditPreviewKey,
        state: {
          init: () => DecorationSet.empty,
          apply(tr, set) {
            const meta = tr.getMeta(aiEditPreviewKey) as PreviewMeta | undefined;
            let next = tr.docChanged ? set.map(tr.mapping, tr.doc) : set;

            if (!meta) return next;

            if (meta.type === 'clear_preview') {
              const previewDecos = next.find(undefined, undefined, (s) => s.role === 'preview');
              return next.remove(previewDecos);
            }

            if (meta.type === 'fade_applied') {
              const now = Date.now();
              const expired = next.find(
                undefined,
                undefined,
                (s) => s.role === 'applied' && typeof s.until === 'number' && s.until <= now,
              );
              return next.remove(expired);
            }

            if (meta.type === 'set_preview') {
              const oldPreview = next.find(undefined, undefined, (s) => s.role === 'preview');
              next = next.remove(oldPreview);
              const decos: Decoration[] = [];
              const docSize = tr.doc.content.size;
              for (const m of meta.markers ?? []) {
                const from = Math.max(0, Math.min(docSize, m.from));
                const to = Math.max(from, Math.min(docSize, m.to));
                if ((m.kind === 'delete' || m.kind === 'replace' || m.kind === 'replace_range' || m.kind === 'set_heading') && to > from) {
                  decos.push(
                    Decoration.node(
                      from,
                      to,
                      { class: m.kind === 'delete' ? 'ai-edit-del' : 'ai-edit-replace' },
                      { role: 'preview' },
                    ),
                  );
                }
                if (m.previewText && m.kind !== 'delete') {
                  const anchor = Math.max(0, Math.min(docSize, m.anchorPos));
                  const snippet = m.previewText;
                  decos.push(
                    Decoration.widget(
                      anchor,
                      () => makePreviewWidget(snippet),
                      { side: 1, key: `pv:${anchor}:${snippet.slice(0, 24)}`, role: 'preview' },
                    ),
                  );
                }
              }
              return decos.length ? next.add(tr.doc, decos) : next;
            }

            if (meta.type === 'flash_applied') {
              const oldPreview = next.find(undefined, undefined, (s) => s.role === 'preview');
              next = next.remove(oldPreview);
              const until = Date.now() + APPLIED_GLOW_MS;
              const decos: Decoration[] = [];
              const docSize = tr.doc.content.size;
              for (const r of meta.ranges ?? []) {
                const from = Math.max(0, Math.min(docSize, r.from));
                const to = Math.max(from, Math.min(docSize, r.to));
                if (to > from) {
                  decos.push(
                    Decoration.inline(
                      from,
                      to,
                      { class: 'ai-edit-applied' },
                      { role: 'applied', until },
                    ),
                  );
                }
              }
              return decos.length ? next.add(tr.doc, decos) : next;
            }

            return next;
          },
        },
        props: {
          decorations: (state) => aiEditPreviewKey.getState(state),
        },
        view: (view) => {
          let timer: ReturnType<typeof setTimeout> | undefined;
          return {
            update(_view, prev) {
              const cur = aiEditPreviewKey.getState(view.state);
              if (!cur || cur === aiEditPreviewKey.getState(prev)) return;
              const appliedTimes = cur
                .find(undefined, undefined, (s) => s.role === 'applied' && typeof s.until === 'number')
                .map((d) => d.spec.until as number);
              clearTimeout(timer);
              if (appliedTimes.length > 0) {
                const earliest = Math.min(...appliedTimes);
                timer = setTimeout(() => {
                  if (!view.isDestroyed) {
                    view.dispatch(
                      view.state.tr.setMeta(aiEditPreviewKey, {
                        type: 'fade_applied',
                      } satisfies PreviewMeta),
                    );
                  }
                }, Math.max(40, earliest - Date.now()) + 40);
              }
            },
            destroy: () => clearTimeout(timer),
          };
        },
      }),
    ];
  },
});

