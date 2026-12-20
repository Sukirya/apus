export interface Signal<T> {
  (): T;
  set(next: T): void;
  update(fn: (prev: T) => T): void;
}

export type StyleInput = string | Record<string, string | number>;

export interface ViewProps {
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
export declare function mount(rootFn: () => number): () => void;
