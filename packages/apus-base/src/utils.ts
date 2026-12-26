import { onCleanup, signal } from "@apus/runtime";
import type { ElementRef, KeyEvent, PointerEvent, RefProp, Signal } from "@apus/runtime";

export function assignRef(ref: RefProp | undefined, handle: ElementRef | null): void {
  if (!ref) return;
  if (typeof ref === "function") ref(handle);
  else ref.current = handle;
}

export function mergeRef(
  store: (handle: ElementRef | null) => void,
  userRef?: RefProp
): (handle: ElementRef | null) => void {
  return (handle) => {
    store(handle);
    assignRef(userRef, handle);
  };
}

export function useControlled<T>(
  read: () => T | undefined,
  fallback: T,
  notify?: (next: T) => void
): [() => T, (next: T) => void] {
  const inner = signal(fallback);
  const get = () => {
    const value = read();
    return value !== undefined ? value : inner();
  };
  const set = (next: T) => {
    if (next === get()) return;
    if (read() === undefined) inner.set(next);
    notify?.(next);
  };
  return [get, set];
}

export function disabledState(disabled: () => boolean) {
  return {
    get focusable() {
      return !disabled();
    },
    get disabled() {
      return disabled();
    },
    get "aria-disabled"() {
      return disabled() ? "true" : undefined;
    },
    get "data-disabled"() {
      return disabled() ? "" : undefined;
    },
  };
}

export function pressHandlers(
  disabled: () => boolean,
  activate: () => void,
  onClick?: (event: PointerEvent) => void,
  onKeyDown?: (event: KeyEvent) => void,
  onOtherKey?: (event: KeyEvent) => void
) {
  return {
    onClick: (event: PointerEvent) => {
      if (disabled()) {
        event.preventDefault();
        return;
      }
      activate();
      onClick?.(event);
    },
    onKeyDown: (event: KeyEvent) => {
      if (event.key === "enter" || event.key === "space" || event.key === " ") {
        event.preventDefault();
        if (!disabled()) activate();
      } else {
        onOtherKey?.(event);
      }
      onKeyDown?.(event);
    },
  };
}

export interface NavEntry {
  el: () => ElementRef | null;
  disabled: () => boolean;
}

export function registerEntry<T>(entries: T[], entry: T, onChange?: () => void): () => number {
  entries.push(entry);
  onChange?.();
  onCleanup(() => {
    const index = entries.indexOf(entry);
    if (index >= 0) entries.splice(index, 1);
    onChange?.();
  });
  return () => entries.indexOf(entry);
}

export function navDirection(event: KeyEvent, prevKey: string, nextKey: string): number {
  if (event.key === prevKey) return -1;
  if (event.key === nextKey) return 1;
  if (event.key === "home") return -2;
  if (event.key === "end") return 2;
  return 0;
}

export function nextListIndex(count: number, current: number, direction: number): number {
  if (direction === 2) return count - 1;
  if (direction === -2) return 0;
  if (current < 0) return direction > 0 ? 0 : count - 1;
  return (current + direction + count) % count;
}

export function moveListFocus(
  event: KeyEvent,
  entries: NavEntry[],
  activeIndex: Signal<number>,
  prevKey: string,
  nextKey: string
) {
  const enabled = entries.filter((entry) => !entry.disabled());
  if (enabled.length === 0) return;
  const direction = navDirection(event, prevKey, nextKey);
  if (direction === 0) return;
  event.preventDefault();
  const current = enabled.findIndex((entry) => entry === entries[activeIndex()]);
  const target = enabled[nextListIndex(enabled.length, current, direction)];
  const fullIndex = entries.indexOf(target);
  if (fullIndex >= 0) activeIndex.set(fullIndex);
  target.el()?.focus();
}

export function listKeyHandling(
  event: KeyEvent,
  close: () => void,
  move: (event: KeyEvent) => void,
  afterEscape?: () => void
) {
  if (event.key === "escape") {
    event.preventDefault();
    close();
    afterEscape?.();
  } else if (event.key === "tab") {
    close();
  } else {
    move(event);
  }
}
