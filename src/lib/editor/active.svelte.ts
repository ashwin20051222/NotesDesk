/**
 * Tracks live TipTap editor instances (main pane + Split View) so the AI panel
 * can read live note/selection context and insert approved blocks cleanly in a
 * single undoable ProseMirror transaction.
 */

import type { Editor } from '@tiptap/core';
import { library } from '../library.svelte';
import { toMarkdown, type JNode } from '../markdown';
import { store } from '../store.svelte';
import { t } from '../i18n';

export interface ActiveEditorEntry {
  pageId: string;
  editor: Editor;
}

class ActiveEditorState {
  #entries = new Map<Editor, string>();
  #lastFocused: Editor | null = null;
  /** Bumped on mount, focus, selection, or document updates for reactive context badges. */
  revision = $state(0);

  register(pageId: string, editor: Editor) {
    this.#entries.set(editor, pageId);
    this.#lastFocused = editor;
    this.revision += 1;
  }

  focus(pageId: string, editor: Editor) {
    this.#entries.set(editor, pageId);
    this.#lastFocused = editor;
    this.revision += 1;
  }

  bump() {
    this.revision += 1;
  }

  unregister(editor: Editor) {
    this.#entries.delete(editor);
    if (this.#lastFocused === editor) {
      this.#lastFocused = this.#entries.keys().next().value ?? null;
    }
    this.revision += 1;
  }

  forPage(pageId: string | null | undefined): Editor | null {
    if (!pageId) return null;
    if (
      this.#lastFocused &&
      !this.#lastFocused.isDestroyed &&
      this.#entries.get(this.#lastFocused) === pageId
    ) {
      return this.#lastFocused;
    }
    for (const [ed, pid] of this.#entries) {
      if (!ed.isDestroyed && pid === pageId) return ed;
    }
    return null;
  }

  target(preferredPageId?: string | null): ActiveEditorEntry | null {
    if (this.#lastFocused && !this.#lastFocused.isDestroyed) {
      const pid = this.#entries.get(this.#lastFocused);
      if (pid) return { pageId: pid, editor: this.#lastFocused };
    }
    const ed = this.forPage(preferredPageId ?? store.currentId);
    if (ed) {
      const pid = this.#entries.get(ed);
      if (pid) return { pageId: pid, editor: ed };
    }
    for (const [e, pid] of this.#entries) {
      if (!e.isDestroyed) return { pageId: pid, editor: e };
    }
    return null;
  }

  hasSelection(preferredPageId?: string | null): boolean {
    void this.revision;
    const entry = this.target(preferredPageId);
    if (!entry) return false;
    const { from, to, empty } = entry.editor.state.selection;
    return !empty && to > from;
  }

  selectionText(preferredPageId?: string | null): string {
    void this.revision;
    const entry = this.target(preferredPageId);
    if (!entry) return '';
    const { state } = entry.editor;
    const { from, to, empty } = state.selection;
    if (empty || to <= from) return '';
    return state.doc.textBetween(from, to, '\n').trim();
  }

  noteMarkdown(preferredPageId?: string | null): string {
    void this.revision;
    const pid = preferredPageId ?? store.currentId;
    if (!pid) return '';
    const ed = this.forPage(pid) ?? this.target(pid)?.editor ?? null;
    const title = store.byId.get(pid)?.title ?? '';
    const titleOf = (id: string, kind?: 'page' | 'assignment' | 'event' | 'file') => {
      if (kind === 'file') return library.files.find((f) => f.id === id)?.name ?? t('common.untitled');
      return store.byId.get(id)?.title || t('common.untitled');
    };
    if (ed && !ed.isDestroyed) {
      return toMarkdown(ed.getJSON() as JNode, title, titleOf).trim();
    }
    return title;
  }

  targetTitle(preferredPageId?: string | null): string {
    const entry = this.target(preferredPageId);
    const pid = entry?.pageId ?? preferredPageId ?? store.currentId;
    if (!pid) return t('common.untitled');
    return store.byId.get(pid)?.title.trim() || t('common.untitled');
  }
}

export const activeEditor = new ActiveEditorState();

