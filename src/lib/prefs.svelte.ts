/** UI preferences, persisted in localStorage (they are per-device anyway). */

import { ACCENTS, PALETTES, type Accent, type Palette } from './colors';
import type { ShortcutId } from './shortcuts.svelte';
import { oklchHex, parseHex, textOn } from './color-math';
import {
  MAX_BROWSER_TABS,
  isBrowserTabId,
  sanitizeStoredBrowserUrl,
} from './ai/browserTabs';
import {
  API_PROVIDER_DEFAULTS,
  DEFAULT_AI_SYSTEM_PROMPT,
  DEFAULT_INLINE_CONFIG,
  WEB_PROVIDER_DEFAULTS,
  type AiMode,
  type AiPanelSide,
  type ApiProviderConfig,
  type ApiProviderId,
  type BrowserTabRecord,
  type CachedProviderModels,
  type DefaultAiMode,
  type EffortLevel,
  type InlineConfig,
  type InsertDestination,
  type PinnedOrRecentModelRef,
  type WebProviderConfig,
  type WebProviderId,
} from './ai/types';

/** A colour theme made on the wheel: a hue and how strongly it tints. */
export interface CustomTheme {
  /** 0–360 (OKLCH hue). */
  hue: number;
  /** 0 (neutral gray) to 1 (strongly tinted). */
  tint: number;
}

/** An accent made on the wheel (OKLCH: lightness 0–1, chroma 0–0.37). */
export interface CustomAccent {
  hue: number;
  chroma: number;
  lightness: number;
}

export type Theme = 'system' | 'light' | 'dark';
export type Font = 'sans' | 'serif' | 'mono';
/** How big page text is drawn (app.css: --page-fs). */
export type TextSize = 'small' | 'default' | 'large' | 'xlarge';
/** 0 = Sunday, 1 = Monday. */
export type WeekStart = 0 | 1;
export type CalendarMode = 'month' | 'week';
export type FilesLayout = 'grid' | 'list';
export type AssignmentScope = 'upcoming' | 'all' | 'done';
/** When to be reminded of a due date: the evening before or that morning. */
export type RemindAssignments = 'off' | 'evening' | 'morning';
/** Minutes before a timed event (0 = off). */
export type RemindEvents = 0 | 5 | 10 | 15 | 30;

/** A tab as remembered between runs: where it is, and the live session it's in. */
export interface SavedTab {
  id: string;
  view: string;
  target: string | null;
  live: string | null;
}

interface Stored {
  theme: Theme;
  palette: Palette;
  accent: Accent;
  font: Font;
  textSize: TextSize;
  spellcheck: boolean;
  sidebarOpen: boolean;
  sidebarWidth: number;
  expanded: Record<string, boolean>;
  sections: Record<string, boolean>;
  /** Sidebar items turned off (see SIDEBAR_ITEMS): true = hidden. */
  sidebarHidden: Record<string, boolean>;
  lastPageId: string | null;
  /** Last place the user was ("page", "assignments", "calendar", "files"). */
  lastView: string;
  weekStart: WeekStart;
  calendarMode: CalendarMode;
  filesLayout: FilesLayout;
  assignmentScope: AssignmentScope;
  /** Study cards in a random order. */
  studyShuffle: boolean;
  /** Study answer first: show the back, recall the front. */
  studyReverse: boolean;
  /** System-wide Quick Capture shortcut (Ctrl+Shift+Space). */
  globalCapture: boolean;
  /** The page captured notes and to-dos go to. */
  inboxId: string | null;
  /** The "Get set up" card on Home was closed. */
  setupHidden: boolean;
  /** The Galaxy was turned on. It asks first: it's new, and it costs memory while open. */
  galaxyOn: boolean;
  /** What Home calls you ("Good morning, Sam"); empty for no name. */
  name: string;
  /** The welcome screen has been gone through (or this install predates it). */
  welcomed: boolean;
  /** Split view: whether the side pane is open, what it shows, and its share of the width. */
  splitOpen: boolean;
  splitPageId: string | null;
  splitRatio: number;
  remindAssignments: RemindAssignments;
  remindEvents: RemindEvents;
  /** The user's own shortcuts; null turns one off. Missing: the default. */
  shortcuts: Partial<Record<ShortcutId, string | null>>;
  customTheme: CustomTheme;
  customAccent: CustomAccent;
  /** The view last shown for each database. */
  dbViews: Record<string, string>;
  /** How big the whole app is drawn (1 = 100%), see zoom.svelte.ts. */
  zoom: number;
  /** Databases opened lately, newest first: their rows are read soon after start-up. */
  recentDbs: string[];
  /** Open tabs: each one's place (and live session), oldest first. */
  tabs: SavedTab[];
  activeTab: string | null;
  /** Your page for each live-session invite (or accepted request) until it goes live. */
  coworkPages: Record<string, string>;
  aiEnabled: boolean;
  aiPanelOpen: boolean;
  aiPanelWidth: number;
  aiPanelSide: AiPanelSide;
  aiAutoOpen: boolean;
  aiDefaultMode: AiMode;
  aiMode: AiMode;
  aiApiProvider: ApiProviderId;
  aiProviders: Record<ApiProviderId, ApiProviderConfig>;
  aiDefaultChatProvider: ApiProviderId;
  aiDefaultChatModel: string;
  aiDefaultEffort: EffortLevel;
  aiDefaultShowReasoning: boolean;
  aiPinnedModels: PinnedOrRecentModelRef[];
  aiRecentModels: PinnedOrRecentModelRef[];
  aiModelCache: Partial<Record<ApiProviderId, CachedProviderModels>>;
  aiSystemPrompt: string;
  aiIncludeCourse: boolean;
  aiIncludeNote: boolean;
  aiIncludeSelection: boolean;
  aiMaxContextChars: number;
  aiInsertDest: InsertDestination;
  aiSkipPreview: boolean;
  aiWebProviders: Record<WebProviderId, WebProviderConfig>;
  aiBrowserTabs: BrowserTabRecord[];
  aiWebExtraDomains: string[];
  aiKeepWebSessions: boolean;
  aiWebInlineConfig: InlineConfig;
  aiEditDefaultMode: 'review' | 'live';
  aiEditAllowWebFillComposer: boolean;
  aiEditShowInlinePreview: boolean;
}

/** Monday in most of the world, Sunday where the locale says so. */
function localeWeekStart(): WeekStart {
  type WeekInfo = { firstDay: number };
  try {
    const locale = new Intl.Locale(navigator.language) as Intl.Locale & { getWeekInfo?: () => WeekInfo; weekInfo?: WeekInfo };
    const firstDay = (locale.getWeekInfo?.() ?? locale.weekInfo)?.firstDay;
    if (firstDay) return firstDay === 7 ? 0 : 1;
  } catch {
    /* no week info in this engine: fall through */
  }
  return navigator.language === 'en-US' ? 0 : 1;
}

const KEY = 'thoughtdesk.prefs.v1';

const defaults: Stored = {
  theme: 'system',
  palette: 'default',
  accent: 'graphite',
  font: 'sans',
  textSize: 'default',
  spellcheck: true,
  sidebarOpen: true,
  sidebarWidth: 260,
  expanded: {},
  sidebarHidden: {},
  sections: {},
  lastPageId: null,
  lastView: 'home',
  weekStart: localeWeekStart(),
  calendarMode: 'month',
  filesLayout: 'grid',
  assignmentScope: 'upcoming',
  studyShuffle: false,
  studyReverse: false,
  globalCapture: true,
  inboxId: null,
  setupHidden: false,
  galaxyOn: false,
  name: '',
  welcomed: false,
  splitOpen: false,
  splitPageId: null,
  splitRatio: 0.5,
  remindAssignments: 'evening',
  remindEvents: 10,
  shortcuts: {},
  customTheme: { hue: 250, tint: 0.5 },
  customAccent: { hue: 265, chroma: 0.2, lightness: 0.58 },
  dbViews: {},
  recentDbs: [],
  tabs: [],
  activeTab: null,
  coworkPages: {},
  zoom: 1,
  aiEnabled: true,
  aiPanelOpen: false,
  aiPanelWidth: 400,
  aiPanelSide: 'right',
  aiAutoOpen: false,
  aiDefaultMode: 'api',
  aiMode: 'api',
  aiApiProvider: 'anthropic',
  aiProviders: structuredClone(API_PROVIDER_DEFAULTS),
  aiDefaultChatProvider: 'anthropic',
  aiDefaultChatModel: '',
  aiDefaultEffort: 'auto',
  aiDefaultShowReasoning: false,
  aiPinnedModels: [],
  aiRecentModels: [],
  aiModelCache: {},
  aiSystemPrompt: DEFAULT_AI_SYSTEM_PROMPT,
  aiIncludeCourse: true,
  aiIncludeNote: false,
  aiIncludeSelection: false,
  aiMaxContextChars: 12000,
  aiInsertDest: 'cursor',
  aiSkipPreview: false,
  aiWebProviders: structuredClone(WEB_PROVIDER_DEFAULTS),
  aiBrowserTabs: [],
  aiWebExtraDomains: [],
  aiKeepWebSessions: false,
  aiWebInlineConfig: structuredClone(DEFAULT_INLINE_CONFIG),
  aiEditDefaultMode: 'review',
  aiEditAllowWebFillComposer: false,
  aiEditShowInlinePreview: true,
};

function read(): Stored {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      const stored = { ...defaults, ...parsed } as Stored;
      // Someone who used the app before the welcome screen existed doesn't get it now.
      if (!('welcomed' in parsed)) stored.welcomed = true;
      if (!ACCENTS.some((a) => a.key === stored.accent) && stored.accent !== 'custom') stored.accent = 'graphite';
      if (!PALETTES.some((p) => p.key === stored.palette) && stored.palette !== 'custom') stored.palette = 'default';
      if (!Array.isArray(stored.recentDbs)) stored.recentDbs = [];
      if (!Array.isArray(stored.tabs)) stored.tabs = [];
      if (!stored.coworkPages || typeof stored.coworkPages !== 'object') stored.coworkPages = {};
      if (!stored.sidebarHidden || typeof stored.sidebarHidden !== 'object') stored.sidebarHidden = {};
      // "Small text" was a switch before there were sizes.
      if (!('textSize' in parsed)) stored.textSize = parsed.smallText ? 'small' : 'default';
      if (!['small', 'default', 'large', 'xlarge'].includes(stored.textSize)) stored.textSize = 'default';
      delete (stored as { smallText?: boolean }).smallText;
      if (typeof stored.zoom !== 'number' || !(stored.zoom >= 0.5 && stored.zoom <= 3)) stored.zoom = 1;
      if (typeof stored.aiPanelWidth !== 'number' || !(stored.aiPanelWidth >= 320 && stored.aiPanelWidth <= 960)) stored.aiPanelWidth = 400;
      if (stored.aiPanelSide !== 'left' && stored.aiPanelSide !== 'right') stored.aiPanelSide = 'right';
      const validDefaultModes: DefaultAiMode[] = ['api', 'chatgpt', 'claude', 'gemini'];
      if (!validDefaultModes.includes(stored.aiDefaultMode as DefaultAiMode)) stored.aiDefaultMode = 'api';
      const seenTabIds = new Set<string>();
      stored.aiBrowserTabs = Array.isArray(stored.aiBrowserTabs)
        ? stored.aiBrowserTabs
            .filter((item): item is BrowserTabRecord => {
              if (!item || typeof item !== 'object') return false;
              const id = (item as BrowserTabRecord).id;
              if (!isBrowserTabId(id) || seenTabIds.has(id)) return false;
              seenTabIds.add(id);
              return true;
            })
            .slice(0, MAX_BROWSER_TABS)
            .map((item) => ({
              id: item.id,
              title: typeof item.title === 'string' ? item.title.trim() : '',
              url: sanitizeStoredBrowserUrl(item.url),
              createdAt: typeof item.createdAt === 'number' && Number.isFinite(item.createdAt) ? item.createdAt : Date.now(),
            }))
        : [];
      const validBrowserMode =
        isBrowserTabId(stored.aiMode) && stored.aiBrowserTabs.some((tab) => tab.id === stored.aiMode);
      if (!validDefaultModes.includes(stored.aiMode as DefaultAiMode) && !validBrowserMode) {
        stored.aiMode = stored.aiDefaultMode;
      }
      if (!['anthropic', 'openai', 'gemini', 'custom'].includes(stored.aiApiProvider)) stored.aiApiProvider = 'anthropic';
      if (!['cursor', 'end', 'replace'].includes(stored.aiInsertDest)) stored.aiInsertDest = 'cursor';
      if (typeof stored.aiMaxContextChars !== 'number' || !(stored.aiMaxContextChars >= 500 && stored.aiMaxContextChars <= 100000)) {
        stored.aiMaxContextChars = 12000;
      }
      stored.aiProviders = {
        anthropic: { ...API_PROVIDER_DEFAULTS.anthropic, ...(stored.aiProviders?.anthropic ?? {}) },
        openai: { ...API_PROVIDER_DEFAULTS.openai, ...(stored.aiProviders?.openai ?? {}) },
        gemini: { ...API_PROVIDER_DEFAULTS.gemini, ...(stored.aiProviders?.gemini ?? {}) },
        custom: { ...API_PROVIDER_DEFAULTS.custom, ...(stored.aiProviders?.custom ?? {}) },
      };
      if (!['anthropic', 'openai', 'gemini', 'custom'].includes(stored.aiDefaultChatProvider)) {
        stored.aiDefaultChatProvider = stored.aiApiProvider;
      }
      if (typeof stored.aiDefaultChatModel !== 'string') stored.aiDefaultChatModel = '';
      // Preserve prior model choice if migrating from older Settings-only installs.
      if (!stored.aiDefaultChatModel.trim() && stored.aiProviders[stored.aiDefaultChatProvider]?.model?.trim()) {
        stored.aiDefaultChatModel = stored.aiProviders[stored.aiDefaultChatProvider].model.trim();
      }
      if (!['auto', 'low', 'medium', 'high', 'max'].includes(stored.aiDefaultEffort)) {
        stored.aiDefaultEffort = 'auto';
      }
      stored.aiDefaultShowReasoning = Boolean(stored.aiDefaultShowReasoning);
      const validRefs = (list: unknown): PinnedOrRecentModelRef[] =>
        Array.isArray(list)
          ? list
              .filter(
                (x): x is PinnedOrRecentModelRef =>
                  Boolean(x) &&
                  typeof x === 'object' &&
                  ['anthropic', 'openai', 'gemini', 'custom'].includes((x as PinnedOrRecentModelRef).provider) &&
                  typeof (x as PinnedOrRecentModelRef).model === 'string' &&
                  (x as PinnedOrRecentModelRef).model.trim().length > 0,
              )
              .map((x) => ({
                provider: x.provider,
                model: x.model.trim(),
                ...(typeof x.label === 'string' && x.label.trim() ? { label: x.label.trim() } : {}),
              }))
          : [];
      stored.aiPinnedModels = validRefs(stored.aiPinnedModels);
      stored.aiRecentModels = validRefs(stored.aiRecentModels).slice(0, 5);
      if (!stored.aiModelCache || typeof stored.aiModelCache !== 'object' || Array.isArray(stored.aiModelCache)) {
        stored.aiModelCache = {};
      }
      stored.aiWebProviders = {
        chatgpt: { ...WEB_PROVIDER_DEFAULTS.chatgpt, ...(stored.aiWebProviders?.chatgpt ?? {}) },
        claude: { ...WEB_PROVIDER_DEFAULTS.claude, ...(stored.aiWebProviders?.claude ?? {}) },
        gemini: { ...WEB_PROVIDER_DEFAULTS.gemini, ...(stored.aiWebProviders?.gemini ?? {}) },
      };
      if (!Array.isArray(stored.aiWebExtraDomains)) {
        stored.aiWebExtraDomains = [];
      } else {
        stored.aiWebExtraDomains = stored.aiWebExtraDomains
          .filter((d): d is string => typeof d === 'string' && d.trim().length > 0)
          .map((d) => d.trim().toLowerCase());
      }
      if (typeof stored.aiSystemPrompt !== 'string' || !stored.aiSystemPrompt.trim()) {
        stored.aiSystemPrompt = DEFAULT_AI_SYSTEM_PROMPT;
      }
      const rawInline = stored.aiWebInlineConfig as Partial<InlineConfig> | undefined;
      stored.aiWebInlineConfig = {
        enabled: typeof rawInline?.enabled === 'boolean' ? rawInline.enabled : DEFAULT_INLINE_CONFIG.enabled,
        providers: {
          chatgpt: rawInline?.providers?.chatgpt ?? DEFAULT_INLINE_CONFIG.providers.chatgpt,
          claude: rawInline?.providers?.claude ?? DEFAULT_INLINE_CONFIG.providers.claude,
          gemini: rawInline?.providers?.gemini ?? DEFAULT_INLINE_CONFIG.providers.gemini,
        },
        features: {
          message: rawInline?.features?.message ?? DEFAULT_INLINE_CONFIG.features.message,
          code: rawInline?.features?.code ?? DEFAULT_INLINE_CONFIG.features.code,
          image: rawInline?.features?.image ?? DEFAULT_INLINE_CONFIG.features.image,
          selection: rawInline?.features?.selection ?? DEFAULT_INLINE_CONFIG.features.selection,
        },
        style: rawInline?.style === 'icon-label' ? 'icon-label' : 'icon',
        adapters:
          rawInline?.adapters && typeof rawInline.adapters === 'object' && !Array.isArray(rawInline.adapters)
            ? rawInline.adapters
            : null,
      };
      if (stored.aiEditDefaultMode !== 'review' && stored.aiEditDefaultMode !== 'live') {
        stored.aiEditDefaultMode = 'review';
      }
      stored.aiEditAllowWebFillComposer = Boolean(stored.aiEditAllowWebFillComposer);
      stored.aiEditShowInlinePreview =
        typeof parsed?.aiEditShowInlinePreview === 'boolean' ? parsed.aiEditShowInlinePreview : true;
      return stored;
    }
  } catch {
    /* corrupt or unavailable storage: fall back to defaults */
  }
  return { ...defaults };
}

const darkQuery = window.matchMedia('(prefers-color-scheme: dark)');

class Prefs {
  #initial = read();
  theme = $state<Theme>(this.#initial.theme);
  palette = $state<Palette>(this.#initial.palette);
  accent = $state<Accent>(this.#initial.accent);
  font = $state<Font>(this.#initial.font);
  textSize = $state<TextSize>(this.#initial.textSize);
  spellcheck = $state(this.#initial.spellcheck);
  sidebarOpen = $state(this.#initial.sidebarOpen);
  sidebarWidth = $state(this.#initial.sidebarWidth);
  expanded = $state<Record<string, boolean>>(this.#initial.expanded);
  dbViews = $state<Record<string, string>>(this.#initial.dbViews);
  recentDbs = $state<string[]>(this.#initial.recentDbs);
  tabs = $state.raw<SavedTab[]>(this.#initial.tabs);
  activeTab = $state<string | null>(this.#initial.activeTab);
  coworkPages = $state.raw<Record<string, string>>(this.#initial.coworkPages);
  zoom = $state(this.#initial.zoom);
  sections = $state<Record<string, boolean>>(this.#initial.sections);
  sidebarHidden = $state<Record<string, boolean>>(this.#initial.sidebarHidden);
  lastPageId = $state<string | null>(this.#initial.lastPageId);
  lastView = $state(this.#initial.lastView);
  weekStart = $state<WeekStart>(this.#initial.weekStart);
  calendarMode = $state<CalendarMode>(this.#initial.calendarMode);
  filesLayout = $state<FilesLayout>(this.#initial.filesLayout);
  assignmentScope = $state<AssignmentScope>(this.#initial.assignmentScope);
  studyShuffle = $state(this.#initial.studyShuffle);
  studyReverse = $state(this.#initial.studyReverse);
  globalCapture = $state(this.#initial.globalCapture);
  inboxId = $state<string | null>(this.#initial.inboxId);
  setupHidden = $state(this.#initial.setupHidden);
  galaxyOn = $state(this.#initial.galaxyOn);
  name = $state(this.#initial.name);
  welcomed = $state(this.#initial.welcomed);
  splitOpen = $state(this.#initial.splitOpen);
  splitPageId = $state<string | null>(this.#initial.splitPageId);
  splitRatio = $state(this.#initial.splitRatio);
  remindAssignments = $state<RemindAssignments>(this.#initial.remindAssignments);
  remindEvents = $state<RemindEvents>(this.#initial.remindEvents);
  shortcuts = $state<Partial<Record<ShortcutId, string | null>>>(this.#initial.shortcuts);
  customTheme = $state<CustomTheme>(this.#initial.customTheme);
  customAccent = $state<CustomAccent>(this.#initial.customAccent);
  aiEnabled = $state(this.#initial.aiEnabled);
  aiPanelOpen = $state(this.#initial.aiPanelOpen);
  aiPanelWidth = $state(this.#initial.aiPanelWidth);
  aiPanelSide = $state<AiPanelSide>(this.#initial.aiPanelSide);
  aiAutoOpen = $state(this.#initial.aiAutoOpen);
  aiDefaultMode = $state<AiMode>(this.#initial.aiDefaultMode);
  aiMode = $state<AiMode>(this.#initial.aiMode);
  aiApiProvider = $state<ApiProviderId>(this.#initial.aiApiProvider);
  aiProviders = $state<Record<ApiProviderId, ApiProviderConfig>>(this.#initial.aiProviders);
  aiDefaultChatProvider = $state<ApiProviderId>(this.#initial.aiDefaultChatProvider);
  aiDefaultChatModel = $state(this.#initial.aiDefaultChatModel);
  aiDefaultEffort = $state<EffortLevel>(this.#initial.aiDefaultEffort);
  aiDefaultShowReasoning = $state(this.#initial.aiDefaultShowReasoning);
  aiPinnedModels = $state<PinnedOrRecentModelRef[]>(this.#initial.aiPinnedModels);
  aiRecentModels = $state<PinnedOrRecentModelRef[]>(this.#initial.aiRecentModels);
  aiModelCache = $state<Partial<Record<ApiProviderId, CachedProviderModels>>>(this.#initial.aiModelCache);
  aiSystemPrompt = $state(this.#initial.aiSystemPrompt);
  aiIncludeCourse = $state(this.#initial.aiIncludeCourse);
  aiIncludeNote = $state(this.#initial.aiIncludeNote);
  aiIncludeSelection = $state(this.#initial.aiIncludeSelection);
  aiMaxContextChars = $state(this.#initial.aiMaxContextChars);
  aiInsertDest = $state<InsertDestination>(this.#initial.aiInsertDest);
  aiSkipPreview = $state(this.#initial.aiSkipPreview);
  aiWebProviders = $state<Record<WebProviderId, WebProviderConfig>>(this.#initial.aiWebProviders);
  aiBrowserTabs = $state<BrowserTabRecord[]>(this.#initial.aiBrowserTabs);
  aiWebExtraDomains = $state<string[]>(this.#initial.aiWebExtraDomains);
  aiKeepWebSessions = $state(this.#initial.aiKeepWebSessions);
  aiWebInlineConfig = $state<InlineConfig>(this.#initial.aiWebInlineConfig);
  aiEditDefaultMode = $state<'review' | 'live'>(this.#initial.aiEditDefaultMode);
  aiEditAllowWebFillComposer = $state(this.#initial.aiEditAllowWebFillComposer);
  aiEditShowInlinePreview = $state(this.#initial.aiEditShowInlinePreview);

  systemDark = $state(darkQuery.matches);
  resolvedTheme = $derived<'light' | 'dark'>(
    this.theme === 'system' ? (this.systemDark ? 'dark' : 'light') : this.theme,
  );

  toggleTheme() {
    this.theme = this.resolvedTheme === 'dark' ? 'light' : 'dark';
  }

  snapshot(): Stored {
    return {
      theme: this.theme,
      palette: this.palette,
      accent: this.accent,
      font: this.font,
      textSize: this.textSize,
      spellcheck: this.spellcheck,
      sidebarOpen: this.sidebarOpen,
      sidebarWidth: this.sidebarWidth,
      expanded: $state.snapshot(this.expanded),
      sections: $state.snapshot(this.sections),
      sidebarHidden: $state.snapshot(this.sidebarHidden),
      lastPageId: this.lastPageId,
      lastView: this.lastView,
      weekStart: this.weekStart,
      calendarMode: this.calendarMode,
      filesLayout: this.filesLayout,
      assignmentScope: this.assignmentScope,
      studyShuffle: this.studyShuffle,
      studyReverse: this.studyReverse,
      globalCapture: this.globalCapture,
      inboxId: this.inboxId,
      setupHidden: this.setupHidden,
      galaxyOn: this.galaxyOn,
      name: this.name,
      welcomed: this.welcomed,
      splitOpen: this.splitOpen,
      splitPageId: this.splitPageId,
      splitRatio: this.splitRatio,
      remindAssignments: this.remindAssignments,
      remindEvents: this.remindEvents,
      shortcuts: $state.snapshot(this.shortcuts),
      customTheme: $state.snapshot(this.customTheme),
      customAccent: $state.snapshot(this.customAccent),
      dbViews: $state.snapshot(this.dbViews),
      recentDbs: $state.snapshot(this.recentDbs),
      tabs: this.tabs,
      activeTab: this.activeTab,
      coworkPages: this.coworkPages,
      zoom: this.zoom,
      aiEnabled: this.aiEnabled,
      aiPanelOpen: this.aiPanelOpen,
      aiPanelWidth: this.aiPanelWidth,
      aiPanelSide: this.aiPanelSide,
      aiAutoOpen: this.aiAutoOpen,
      aiDefaultMode: this.aiDefaultMode,
      aiMode: this.aiMode,
      aiApiProvider: this.aiApiProvider,
      aiProviders: $state.snapshot(this.aiProviders),
      aiDefaultChatProvider: this.aiDefaultChatProvider,
      aiDefaultChatModel: this.aiDefaultChatModel,
      aiDefaultEffort: this.aiDefaultEffort,
      aiDefaultShowReasoning: this.aiDefaultShowReasoning,
      aiPinnedModels: $state.snapshot(this.aiPinnedModels),
      aiRecentModels: $state.snapshot(this.aiRecentModels),
      aiModelCache: $state.snapshot(this.aiModelCache),
      aiSystemPrompt: this.aiSystemPrompt,
      aiIncludeCourse: this.aiIncludeCourse,
      aiIncludeNote: this.aiIncludeNote,
      aiIncludeSelection: this.aiIncludeSelection,
      aiMaxContextChars: this.aiMaxContextChars,
      aiInsertDest: this.aiInsertDest,
      aiSkipPreview: this.aiSkipPreview,
      aiWebProviders: $state.snapshot(this.aiWebProviders),
      aiBrowserTabs: $state.snapshot(this.aiBrowserTabs),
      aiWebExtraDomains: $state.snapshot(this.aiWebExtraDomains),
      aiKeepWebSessions: this.aiKeepWebSessions,
      aiWebInlineConfig: $state.snapshot(this.aiWebInlineConfig),
      aiEditDefaultMode: this.aiEditDefaultMode,
      aiEditAllowWebFillComposer: this.aiEditAllowWebFillComposer,
      aiEditShowInlinePreview: this.aiEditShowInlinePreview,
    };
  }
}

export const prefs = new Prefs();

darkQuery.addEventListener('change', (e) => (prefs.systemDark = e.matches));

let saveTimer: ReturnType<typeof setTimeout> | undefined;

$effect.root(() => {
  // Apply theme and typography to the document.
  $effect(() => {
    const root = document.documentElement;
    root.dataset.theme = prefs.resolvedTheme;
    root.dataset.accent = prefs.accent;
    root.dataset.palette = prefs.palette;
    root.dataset.font = prefs.font;
    root.dataset.textSize = prefs.textSize;
    root.style.colorScheme = prefs.resolvedTheme;
  });
  // A theme made on the colour wheel: its hue and tint feed app.css.
  $effect(() => {
    const style = document.documentElement.style;
    if (prefs.palette === 'custom') {
      style.setProperty('--th', prefs.customTheme.hue.toFixed(1));
      style.setProperty('--tc', prefs.customTheme.tint.toFixed(3));
    } else {
      style.removeProperty('--th');
      style.removeProperty('--tc');
    }
  });
  // An accent made on the colour wheel, with marks that stay legible on it.
  $effect(() => {
    const style = document.documentElement.style;
    if (prefs.accent === 'custom') {
      const { hue, chroma, lightness } = prefs.customAccent;
      const hex = oklchHex(lightness, chroma, hue);
      const light = textOn(parseHex(hex)!) === 'light';
      style.setProperty('--accent', hex);
      style.setProperty('--on-accent', light ? '#ffffff' : '#1d1d1f');
      style.setProperty('--check', light ? 'var(--check-white)' : 'var(--check-black)');
    } else {
      for (const p of ['--accent', '--on-accent', '--check']) style.removeProperty(p);
    }
  });
  // Persist (debounced) whenever anything changes.
  $effect(() => {
    const data = prefs.snapshot();
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => save(data), 250);
  });
});

function save(data: ReturnType<Prefs['snapshot']>) {
  clearTimeout(saveTimer);
  saveTimer = undefined;
  try {
    localStorage.setItem(KEY, JSON.stringify(data));
  } catch {
    /* storage full or unavailable: preferences just won't persist */
  }
}

/** Writes a change still waiting out the debounce, so closing, minimizing or
 *  reloading right after changing a setting doesn't lose it. */
function saveNow() {
  if (saveTimer !== undefined) save(prefs.snapshot());
}
window.addEventListener('td:flush', saveNow);
window.addEventListener('pagehide', saveNow);
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'hidden') saveNow();
});
