export type WebProviderId = 'chatgpt' | 'claude' | 'gemini';
export type BrowserTabId = `tab-${string}`;
export type WebTabKey = WebProviderId | BrowserTabId;
export type DefaultAiMode = 'api' | WebProviderId;
export type AiMode = DefaultAiMode | BrowserTabId;
export type ApiProviderId = 'anthropic' | 'openai' | 'gemini' | 'custom';
export type EffortLevel = 'auto' | 'low' | 'medium' | 'high' | 'max';
export type AiPanelSide = 'right' | 'left';
export type InsertDestination = 'cursor' | 'end' | 'replace';

export interface BrowserTabRecord {
  id: BrowserTabId;
  title: string;
  url: string;
  createdAt: number;
}

export interface ApiProviderConfig {
  enabled: boolean;
  model: string;
  baseUrl: string;
  maxTokens: number;
  temperature: number | null;
  acceptsReasoningEffort?: boolean;
}

export interface PinnedOrRecentModelRef {
  provider: ApiProviderId;
  model: string;
  label?: string;
}

export interface CachedProviderModels {
  models: AiModelOption[];
  fetchedAt: number;
  error: string | null;
}

export interface WebProviderConfig {
  enabled: boolean;
  url: string;
}

export interface WebBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SecretKeyStatus {
  configured: boolean;
  last4: string | null;
  backend: 'keyring' | 'file' | 'dpapi';
}

export interface SecretStatusReport {
  defaultBackend: 'keyring' | 'file' | 'dpapi';
  providers: Record<ApiProviderId, SecretKeyStatus>;
}

export interface WebDiag {
  strategy: string;
  sessionType: string;
  activeProvider: string | null;
  loadedProviders: string[];
  visible: boolean;
  containerOk: boolean;
  childAllocation: [number, number, number, number] | null;
  currentUrl: string | null;
}

export interface WebDiagEvent {
  id: number;
  timestampMs: number;
  provider: string;
  kind: string;
  url: string;
  host: string | null;
  frameType: string;
  userInitiated: boolean;
  redirect: boolean;
  detail: string;
}

export interface WebStateEvent {
  provider: WebTabKey;
  status: 'loading' | 'ready' | 'failed' | 'crashed';
  url: string | null;
  error: string | null;
  recreated: boolean;
}

export interface WebOpenedExternalEvent {
  provider: WebTabKey;
  host: string;
}

export interface WebNavEvent {
  provider: WebTabKey;
  url: string;
  title: string;
  canGoBack: boolean;
  canGoForward: boolean;
}

export interface WebPipState {
  active: boolean;
  provider: WebTabKey | null;
  url: string | null;
  title: string | null;
  alwaysOnTop: boolean;
}

export interface ClipboardSnapshot {
  text: string | null;
  html: string | null;
  imageBase64: string | null;
  imageMime: string | null;
  nativeSupported: boolean;
}

export interface AiProviderSettingsPayload {
  provider: ApiProviderId;
  model: string;
  baseUrl: string;
  maxTokens: number;
  temperature: number | null;
  acceptsReasoningEffort?: boolean;
}

export interface AiChatInputAttachment {
  mime: string;
  dataBase64: string;
  alt?: string;
}

export interface AiImageRecord {
  id: string;
  messageId: string;
  mime: string;
  alt: string;
  fileId: string | null;
  stored: string | null;
  dataUrl: string;
  source: 'attachment' | 'generated' | 'remote';
  createdAt: number;
}

export interface AiMessageRecord {
  id: string;
  chatId: string;
  role: 'user' | 'assistant';
  provider: string;
  model: string;
  effort?: string;
  content: string;
  reasoning?: string;
  addedToNote: boolean;
  error: string | null;
  createdAt: number;
  images: AiImageRecord[];
}

export interface AiChatHistory {
  chatId: string;
  pageId: string;
  provider?: string;
  model?: string;
  effort?: string;
  showReasoning?: boolean;
  createdAt: number;
  updatedAt: number;
  messages: AiMessageRecord[];
}

export interface AiModelOption {
  id: string;
  label: string;
  createdAt?: number | null;
}

export interface AiConnectionTestResult {
  ok: boolean;
  message: string;
  models: AiModelOption[];
}

export interface AiChatSendRequest {
  requestId: string;
  pageId: string;
  chatId: string | null;
  provider: AiProviderSettingsPayload;
  systemPrompt: string;
  contextBlock: string | null;
  userText: string;
  attachments: AiChatInputAttachment[];
  regenerateMessageId?: string | null;
  effort?: EffortLevel;
  showReasoning?: boolean;
}

export interface AiImageGenRequest {
  pageId: string;
  chatId: string | null;
  provider: AiProviderSettingsPayload;
  prompt: string;
}

export interface AiImageGenResult {
  chatId: string;
  userMessage: AiMessageRecord;
  assistantMessage: AiMessageRecord;
}

export type AiStreamEvent =
  | {
      event: 'started';
      data: {
        chatId: string;
        userMessage: AiMessageRecord | null;
        assistantMessage: AiMessageRecord;
      };
    }
  | { event: 'thinking'; data: { text: string } }
  | { event: 'delta'; data: { text: string } }
  | { event: 'image'; data: { image: AiImageRecord } }
  | {
      event: 'notice';
      data: {
        message: string;
        code?: string;
        provider?: string;
        model?: string;
      };
    }
  | { event: 'done'; data: { content: string; reasoning?: string; stopped: boolean } }
  | { event: 'error'; data: { message: string } };

export interface InsertImageCandidate {
  key: string;
  kind: 'remote' | 'record' | 'data' | 'tdfile';
  src: string;
  alt: string;
  record?: AiImageRecord;
}

export interface PendingInsertRequest {
  mode: 'markdown' | 'html' | 'image';
  markdown: string;
  html?: string;
  messageId?: string;
  /** Display name such as "ChatGPT" when originating from Web mode, shown in the approval popover. */
  sourceLabel?: string;
  /** Provider ID and injected button ID so insert confirmation can flip the in-page button to "Added". */
  sourceProvider?: WebTabKey;
  inlineButtonId?: string;
  images: InsertImageCandidate[];
}

export type InlineButtonStyle = 'icon' | 'icon-label';

export interface InlineProviderToggles {
  chatgpt: boolean;
  claude: boolean;
  gemini: boolean;
}

export interface InlineFeatureToggles {
  message: boolean;
  code: boolean;
  image: boolean;
  selection: boolean;
}

export interface InlineConfig {
  enabled: boolean;
  providers: InlineProviderToggles;
  features: InlineFeatureToggles;
  style: InlineButtonStyle;
  adapters?: Partial<Record<WebProviderId | 'browser', import('./webProviders').ProviderSelectorAdapter>> | null;
}

export const DEFAULT_INLINE_CONFIG: InlineConfig = {
  enabled: true,
  providers: { chatgpt: true, claude: true, gemini: true },
  features: { message: true, code: true, image: true, selection: true },
  style: 'icon',
  adapters: null,
};

export interface SelectorHealthCounts {
  messages: number;
  finishedMessages: number;
  actionRows: number;
  codeBlocks: number;
  images: number;
}

export interface SelectorHealthMatched {
  container: string | null;
  message: string | null;
  content: string | null;
  actionRow: string | null;
  codeBlock: string | null;
}

export interface SelectorHealthReport {
  ok: boolean;
  provider: string;
  matchedSelectors: SelectorHealthMatched;
  counts: SelectorHealthCounts;
}

export interface InlineImagePayload {
  src: string;
  alt: string;
  dataUrl: string | null;
  mime: string | null;
  rect: { x: number; y: number; width: number; height: number } | null;
}

export interface InlineInsertEvent {
  provider: WebTabKey;
  kind: 'add_text' | 'add_code' | 'add_image' | 'add_selection';
  buttonId: string | null;
  markdown: string;
  language: string | null;
  code: string | null;
  images: InlineImagePayload[];
}

export interface WebInlineErrorEvent {
  provider: string;
  message: string;
}

export interface WebReplyStatus {
  provider: string;
  hasFinishedReply: boolean;
  isStreaming: boolean;
  lastReplyImageCount: number;
  hasSelection: boolean;
}

export interface WebExtractResponse {
  provider: string;
  ok: boolean;
  errorCode: string | null;
  markdown: string;
  images: InlineImagePayload[];
  diagnostics?: Record<string, unknown> | null;
}

export interface WebFillComposerResponse {
  provider: string;
  ok: boolean;
  errorCode: string | null;
  selector: string | null;
}

export interface WebApplyEditEvent {
  provider: string;
  buttonId: string | null;
  raw: string;
}

export const DEFAULT_AI_SYSTEM_PROMPT =
  'You are a concise study assistant embedded beside the student’s notebook. ' +
  'Format answers in clean Markdown: use headings cleanly, fenced code blocks with language tags, ' +
  'pipe tables when comparing items, inline math inside $...$, and display formulas inside $$...$$ blocks. ' +
  'Do not wrap formulas in \\(...\\) or \\[...\\] when $...$ / $$...$$ works directly.';

export const WEB_PROVIDER_DEFAULTS: Record<WebProviderId, WebProviderConfig> = {
  chatgpt: { enabled: true, url: 'https://chatgpt.com' },
  claude: { enabled: true, url: 'https://claude.ai' },
  gemini: { enabled: true, url: 'https://gemini.google.com' },
};

export const API_PROVIDER_DEFAULTS: Record<ApiProviderId, ApiProviderConfig> = {
  anthropic: { enabled: true, model: '', baseUrl: '', maxTokens: 2048, temperature: 0.3 },
  openai: { enabled: true, model: '', baseUrl: '', maxTokens: 2048, temperature: 0.3 },
  gemini: { enabled: true, model: '', baseUrl: '', maxTokens: 2048, temperature: 0.3 },
  custom: {
    enabled: false,
    model: '',
    baseUrl: 'http://localhost:11434/v1',
    maxTokens: 2048,
    temperature: 0.3,
    acceptsReasoningEffort: false,
  },
};

