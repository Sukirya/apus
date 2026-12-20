export interface Signal<T> {
  (): T;
  set(next: T): void;
  update(fn: (prev: T) => T): void;
}

export interface StyleObject {
  display?: string | number | boolean;
  "flex-direction"?: string | number | boolean;
  "flex-wrap"?: string | number | boolean;
  "align-items"?: string | number | boolean;
  "justify-content"?: string | number | boolean;
  width?: string | number | boolean;
  height?: string | number | boolean;
  "min-width"?: string | number | boolean;
  "min-height"?: string | number | boolean;
  "max-width"?: string | number | boolean;
  "max-height"?: string | number | boolean;
  padding?: string | number | boolean;
  margin?: string | number | boolean;
  gap?: string | number | boolean;
  background?: string | number | boolean;
  "background-color"?: string | number | boolean;
  color?: string | number | boolean;
  "border-radius"?: string | number | boolean;
  "border-width"?: string | number | boolean;
  "border-color"?: string | number | boolean;
  border?: string | number | boolean;
  "border-top"?: string | number | boolean;
  "border-right"?: string | number | boolean;
  "border-bottom"?: string | number | boolean;
  "border-left"?: string | number | boolean;
  "box-shadow"?: string | number | boolean;
  "hover-background"?: string | number | boolean;
  "active-background"?: string | number | boolean;
  cursor?: string | number | boolean;
  "user-select"?: string | number | boolean;
  opacity?: string | number | boolean;
  "font-size"?: string | number | boolean;
  "font-family"?: string | number | boolean;
  "font-weight"?: string | number | boolean;
  "object-fit"?: string | number | boolean;
  "scroll-stick"?: string | number | boolean;
  transition?: string | number | boolean;
  "text-align"?: string | number | boolean;
  "flex-grow"?: string | number | boolean;
  "flex-shrink"?: string | number | boolean;
  position?: string | number | boolean;
  top?: string | number | boolean;
  left?: string | number | boolean;
  right?: string | number | boolean;
  bottom?: string | number | boolean;
  overflow?: string | number | boolean;
  "grid-template-columns"?: string | number | boolean;
  "grid-template-rows"?: string | number | boolean;
  "grid-column"?: string | number | boolean;
  "grid-row"?: string | number | boolean;
  "z-index"?: string | number | boolean;
  outline?: string | number | boolean;
  "outline-width"?: string | number | boolean;
  "outline-color"?: string | number | boolean;
  disabled?: string | number | boolean;
}

export type StyleInput = string | StyleObject;

export interface PointerEvent {
  x: number;
  y: number;
}

export interface ViewProps {
  style?: StyleInput | (() => StyleInput);
  autoScroll?: boolean;
  onClick?: () => void;
  onPointerDown?: (event: PointerEvent) => void;
  onKeyDown?: (key: string) => void;
}

export interface ImageProps {
  src: string | (() => string);
  style?: StyleInput | (() => StyleInput);
  onClick?: () => void;
  onPointerDown?: (event: PointerEvent) => void;
  onKeyDown?: (key: string) => void;
}

export interface TextProps {
  style?: StyleInput;
}

export declare function signal<T>(initial: T): Signal<T>;
export declare function memo<T>(fn: () => T): () => T;
export declare function effect(fn: () => void | (() => void)): () => void;
export declare function batch<T>(fn: () => T): T;
export declare function createRoot<T>(fn: (dispose: () => void) => T): T;
export declare function onCleanup(fn: () => void): void;
export declare function flushOps(): void;
export declare function view(props?: ViewProps, ...children: Array<number | number[]>): number;
export declare function text(content: string | number | (() => string | number), props?: TextProps): number;
export interface ShowProps {
  when: unknown | (() => unknown);
  fallback?: number | (() => number);
  style?: StyleInput;
  children?: number | (() => number) | Array<number | (() => number)>;
}

export interface ForProps<T> {
  each: readonly T[] | (() => readonly T[]);
  key?: (item: T, index: number) => string | number;
  style?: StyleInput;
  children: (item: Signal<T>, index: Signal<number>) => number;
}

export interface InputProps {
  value?: string | (() => string);
  placeholder?: string;
  multiline?: boolean;
  style?: StyleInput | (() => StyleInput);
  onInput?: (value: string) => void;
  onSubmit?: (value: string) => void;
  onPointerDown?: (event: PointerEvent) => void;
  onKeyDown?: (key: string) => void;
}

export declare function image(props: ImageProps): number;
export declare function input(props?: InputProps): number;
export declare function Show(props: ShowProps): number;
export declare function For<T>(props: ForProps<T>): number;
export interface SSEEvent {
  event: string;
  data: string;
}

export interface StreamSSEOptions {
  method?: string;
  headers?: Record<string, string> | Array<[string, string]>;
  body?: string;
  signal?: AbortSignal;
  onOpen?: (info: { status: number; headers: Record<string, string> }) => void;
  onEvent?: (ev: SSEEvent) => void;
  onData?: (data: string) => void;
  onDone?: () => void;
  onError?: (err: Error) => void;
}

export interface StreamHandle {
  close(): void;
}

export declare class AbortSignal {
  readonly aborted: boolean;
  readonly reason: unknown;
  onabort: ((event: { type: "abort"; target: AbortSignal }) => void) | null;
  addEventListener(
    type: "abort",
    listener: (event: { type: "abort"; target: AbortSignal }) => void
  ): void;
  removeEventListener(
    type: "abort",
    listener: (event: { type: "abort"; target: AbortSignal }) => void
  ): void;
  throwIfAborted(): void;
}

export declare class AbortController {
  readonly signal: AbortSignal;
  abort(reason?: unknown): void;
}

export interface FetchInit {
  method?: string;
  headers?: Record<string, string> | Array<[string, string]>;
  body?: string;
  signal?: AbortSignal;
}

export interface ResponseHeaders {
  get(name: string): string | null;
  entries(): Array<[string, string]>;
}

export interface FetchResponse {
  status: number;
  ok: boolean;
  headers: ResponseHeaders;
  text(): Promise<string>;
  json<T = unknown>(): Promise<T>;
}

export declare function fetch(url: string, init?: FetchInit): Promise<FetchResponse>;

export interface WebSocketOpenEvent {
  type: "open";
}

export interface WebSocketMessageEvent {
  type: "message";
  data: string;
}

export interface WebSocketCloseEvent {
  type: "close";
  code: number;
  reason: string;
}

export interface WebSocketErrorEvent {
  type: "error";
  message: string;
}

export declare class WebSocket {
  static readonly CONNECTING: 0;
  static readonly OPEN: 1;
  static readonly CLOSING: 2;
  static readonly CLOSED: 3;
  readonly url: string;
  readyState: 0 | 1 | 2 | 3;
  onopen: ((event: WebSocketOpenEvent) => void) | null;
  onmessage: ((event: WebSocketMessageEvent) => void) | null;
  onclose: ((event: WebSocketCloseEvent) => void) | null;
  onerror: ((event: WebSocketErrorEvent) => void) | null;
  constructor(url: string);
  send(data: string): void;
  close(code?: number, reason?: string): void;
}

export declare function copyText(text: string): boolean;
export declare function streamSSE(url: string, opts?: StreamSSEOptions): StreamHandle;
export declare function mount(rootFn: () => number): () => void;
