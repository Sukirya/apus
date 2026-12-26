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
  "padding-top"?: string | number | boolean;
  "padding-right"?: string | number | boolean;
  "padding-bottom"?: string | number | boolean;
  "padding-left"?: string | number | boolean;
  margin?: string | number | boolean;
  "margin-top"?: string | number | boolean;
  "margin-right"?: string | number | boolean;
  "margin-bottom"?: string | number | boolean;
  "margin-left"?: string | number | boolean;
  gap?: string | number | boolean;
  background?: string | number | boolean;
  "background-color"?: string | number | boolean;
  color?: string | number | boolean;
  "border-radius"?: string | number | boolean;
  "border-width"?: string | number | boolean;
  "border-top-width"?: string | number | boolean;
  "border-right-width"?: string | number | boolean;
  "border-bottom-width"?: string | number | boolean;
  "border-left-width"?: string | number | boolean;
  "border-color"?: string | number | boolean;
  "border-top-color"?: string | number | boolean;
  "border-right-color"?: string | number | boolean;
  "border-bottom-color"?: string | number | boolean;
  "border-left-color"?: string | number | boolean;
  border?: string | number | boolean;
  "border-top"?: string | number | boolean;
  "border-right"?: string | number | boolean;
  "border-bottom"?: string | number | boolean;
  "border-left"?: string | number | boolean;
  "box-shadow"?: string | number | boolean;
  cursor?: string | number | boolean;
  "user-select"?: string | number | boolean;
  opacity?: string | number | boolean;
  "line-height"?: string | number;
  "letter-spacing"?: string | number;
  "text-overflow"?: "clip" | "ellipsis";
  "font-size"?: string | number | boolean;
  "font-family"?: string | number | boolean;
  "font-style"?: string | number | boolean;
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
  "caret-color"?: string | number | boolean;
  "outline-color"?: string | number | boolean;
}

export type StyleInput = string | StyleObject;
export type ClassSpec = { b: Array<[string, string]>; v: Array<[string[], string, string]>; g?: number };
export type ClassValue = string | ClassSpec | false | null | undefined | ClassValue[];
export type ThemeTokens = Record<string, string>;
export type ApusChild = number | boolean | null | undefined | string | ApusChild[];
export type ApusTextChild = string | number | boolean | null | undefined | ApusTextChild[];

export interface BoundingRect {
  x: number;
  y: number;
  width: number;
  height: number;
  scrollY: number;
  scrollHeight: number;
}

export interface ElementRef {
  readonly id: number;
  focus(): void;
  blur(): void;
  getBoundingRect(): BoundingRect | null;
}

export type RefProp = ((el: ElementRef | null) => void) | { current: ElementRef | null };

export interface ApusEvent {
  readonly type: string;
  readonly target: number;
  readonly currentTarget: number;
  readonly defaultPrevented: boolean;
  stopPropagation(): void;
  preventDefault(): void;
}

export interface PointerEvent extends ApusEvent {
  readonly x: number;
  readonly y: number;
}

export interface KeyEvent extends ApusEvent {
  readonly key: string;
}

export interface ScrollEvent {
  readonly scrollY: number;
  readonly scrollHeight: number;
  readonly viewportHeight: number;
}

export interface ResizeEvent {
  readonly width: number;
  readonly height: number;
}

export type AnchorPlacement =
  | "top"
  | "top-start"
  | "top-end"
  | "bottom"
  | "bottom-start"
  | "bottom-end"
  | "left"
  | "left-start"
  | "left-end"
  | "right"
  | "right-start"
  | "right-end";

export interface DataAttributes {
  [key: `data-${string}`]: string | boolean | null | undefined;
}

export interface AriaAttributes {
  role?: string;
  [key: `aria-${string}`]: string | boolean | number | null | undefined;
}

export interface ViewProps extends DataAttributes, AriaAttributes {
  ref?: RefProp;
  class?: ClassValue;
  style?: StyleInput;
  tokens?: ThemeTokens;
  disabled?: boolean;
  focusable?: boolean;
  trapFocus?: boolean;
  restoreFocus?: boolean;
  autoScroll?: boolean;
  onClick?: (event: PointerEvent) => void;
  onPointerEnter?: (event: PointerEvent) => void;
  onPointerLeave?: (event: PointerEvent) => void;
  onPointerDown?: (event: PointerEvent) => void;
  onPointerDownOutside?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
  onFocus?: () => void;
  onBlur?: () => void;
  onScroll?: (event: ScrollEvent) => void;
  onResize?: (event: ResizeEvent) => void;
  children?: ApusChild;
}

export interface ScrollViewProps extends ViewProps {
  scrollStick?: "none" | "bottom";
}

export interface PortalProps extends ViewProps {
  anchor?: number | ElementRef | null;
  placement?: AnchorPlacement;
  offset?: number;
  flip?: boolean;
}

export interface ImageProps extends DataAttributes, AriaAttributes {
  ref?: RefProp;
  src: string;
  class?: ClassValue;
  style?: StyleInput;
  disabled?: boolean;
  onClick?: (event: PointerEvent) => void;
  onPointerEnter?: (event: PointerEvent) => void;
  onPointerLeave?: (event: PointerEvent) => void;
  onPointerDown?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
  onResize?: (event: ResizeEvent) => void;
}

export interface TextProps extends DataAttributes, AriaAttributes {
  ref?: RefProp;
  class?: ClassValue;
  style?: StyleInput;
  children?: ApusTextChild;
}

export interface InputProps extends DataAttributes, AriaAttributes {
  ref?: RefProp;
  value?: string;
  placeholder?: string;
  multiline?: boolean;
  class?: ClassValue;
  style?: StyleInput;
  disabled?: boolean;
  onInput?: (value: string) => void;
  onSubmit?: (value: string) => void;
  onPointerEnter?: (event: PointerEvent) => void;
  onPointerLeave?: (event: PointerEvent) => void;
  onPointerDown?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
  onFocus?: () => void;
  onBlur?: () => void;
  onResize?: (event: ResizeEvent) => void;
}

export interface ShowProps {
  when: unknown;
  fallback?: ApusChild;
  class?: ClassValue;
  style?: StyleInput;
  children?: ApusChild;
}

export interface ForProps<T> {
  deferMount?: boolean;
  each: readonly T[];
  key?: (item: T, index: number) => string | number;
  class?: ClassValue;
  style?: StyleInput;
  children: (item: Signal<T>, index: Signal<number>) => number;
}

export interface VirtualForProps<T> extends Omit<ForProps<T>, "children" | "deferMount"> {
  itemHeight: number;
  measureItems?: boolean;
  heightFor?: (item: T, index: number) => number;
  initialScrollY?: number;
  viewportHeight?: number;
  scrollStick?: "none" | "bottom";
  overscan?: number;
  onScroll?: (event: ScrollEvent) => void;
  onResize?: (event: ResizeEvent) => void;
  children: (item: Signal<T>, index: Signal<number>) => number;
}

export interface Resource<T> {
  loading(): boolean;
  data(): T | undefined;
  error(): Error | null;
  refetch(): Promise<T>;
}

export interface ResourceOptions {
  source?: () => unknown;
}

export interface ErrorBoundaryProps extends Omit<ViewProps, "children"> {
  fallback?: (error: Error) => ApusChild;
  children?: ApusChild;
}

export interface Context<T> {
  readonly id: symbol;
  readonly defaultValue: T;
  Provider(props: { value: T; children?: ApusChild }): number;
}

export declare function signal<T>(initial: T): Signal<T>;
export declare function memo<T>(fn: () => T): () => T;
export declare function effect(fn: () => void | (() => void)): () => void;
export declare function batch<T>(fn: () => T): T;
export declare function createRoot<T>(fn: (dispose: () => void) => T): T;
export declare function onCleanup(fn: () => void): void;
export declare function createContext<T>(defaultValue: T): Context<T>;
export declare function useContext<T>(ctx: Context<T>): T;
export declare function defineTheme<T extends ThemeTokens>(tokens: T): T;
export declare function splitProps<T extends object, K extends readonly (keyof T)[]>(
  props: T,
  keys: K
): [Pick<T, K[number]>, Omit<T, K[number]>];
export declare function mergeProps<T extends object>(...sources: Array<Partial<T> | undefined>): T;
export declare function flushOps(): void;
export declare function focus(target: number | ElementRef): void;
export declare function blur(): void;
export declare function measure(target: number | ElementRef): BoundingRect | null;
export declare function View(props?: ViewProps): number;
export declare function ScrollView(props?: ScrollViewProps): number;
export declare function Portal(props?: PortalProps): number;
export declare function Text(props?: TextProps): number;
export declare function Image(props: ImageProps): number;
export declare function Input(props?: InputProps): number;
export declare function Show(props: ShowProps): number;
export declare function For<T>(props: ForProps<T>): number;
export declare function VirtualFor<T>(props: VirtualForProps<T>): number;
export declare function ErrorBoundary(props: ErrorBoundaryProps): number;
export declare function createResource<T>(
  fetcher: (source: unknown) => Promise<T> | T,
  options?: ResourceOptions
): Resource<T>;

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

export interface DesktopOptions { signal?: AbortSignal }
export declare class DesktopError extends Error {
  constructor(method: string, code: string, message: string);
  readonly method: string;
  readonly code: "ABORTED" | "UNSUPPORTED" | "INVALID_ARGUMENT" | "PLATFORM_ERROR" | "COMMAND_ERROR";
}
export declare const desktop: {
  invoke(name: string, payload?: string, options?: DesktopOptions): Promise<string>;
  appDataDir(options?: DesktopOptions): Promise<string>;
  readText(path: string, options?: DesktopOptions): Promise<string>;
  writeText(path: string, value: string, options?: DesktopOptions): Promise<void>;
  readBytes(path: string, options?: DesktopOptions): Promise<Uint8Array>;
  writeBytes(path: string, bytes: Uint8Array, options?: DesktopOptions): Promise<void>;
  kvGet(key: string, options?: DesktopOptions): Promise<string | null>;
  kvSet(key: string, value: string, options?: DesktopOptions): Promise<void>;
  kvDelete(key: string, options?: DesktopOptions): Promise<void>;
  locale(options?: DesktopOptions): Promise<string>;
  reducedMotion(options?: DesktopOptions): Promise<boolean>;
  isFullscreen(options?: DesktopOptions): Promise<boolean>;
  openFile(options?: DesktopOptions & { title?: string; defaultName?: string }): Promise<string | null>;
  saveFile(options?: DesktopOptions & { title?: string; defaultName?: string }): Promise<string | null>;
  readClipboard(options?: DesktopOptions): Promise<string | null>;
  writeClipboard(text: string, options?: DesktopOptions): Promise<void>;
  theme(options?: DesktopOptions): Promise<"light" | "dark">;
  setTitle(title: string, options?: DesktopOptions): Promise<void>;
  minimize(options?: DesktopOptions): Promise<void>;
  maximize(options?: DesktopOptions): Promise<void>;
  restore(options?: DesktopOptions): Promise<void>;
  toggleMaximize(options?: DesktopOptions): Promise<void>;
  startDrag(options?: DesktopOptions): Promise<void>;
  isMaximized(options?: DesktopOptions): Promise<boolean>;
  clientSize(options?: DesktopOptions): Promise<{ width: number; height: number }>;
  openExternal(url: string, options?: DesktopOptions): Promise<void>;
  revealInFolder(path: string, options?: DesktopOptions): Promise<void>;
};
