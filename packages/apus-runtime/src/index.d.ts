export interface Signal<T> {
  (): T;
  set(next: T): void;
  update(fn: (prev: T) => T): void;
}

export type StyleInput = string | Record<string, string | number>;

export interface ViewProps {
  style?: StyleInput | (() => StyleInput);
  autoScroll?: boolean;
  onClick?: () => void;
}

export interface ImageProps {
  src: string | (() => string);
  style?: StyleInput | (() => StyleInput);
  onClick?: () => void;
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
  onOpen?: (info: { status: number; headers: Record<string, string> }) => void;
  onEvent?: (ev: SSEEvent) => void;
  onData?: (data: string) => void;
  onDone?: () => void;
  onError?: (err: Error) => void;
}

export interface StreamHandle {
  close(): void;
}

export declare function copyText(text: string): boolean;
export declare function streamSSE(url: string, opts?: StreamSSEOptions): StreamHandle;
export declare function mount(rootFn: () => number): () => void;
