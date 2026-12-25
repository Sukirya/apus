import { Portal, Show, View, createContext, effect, onCleanup, signal, useContext } from "@apus/runtime";
import type {
  AnchorPlacement,
  ElementRef,
  KeyEvent,
  PointerEvent,
  Signal,
  ViewProps,
} from "@apus/runtime";
import { mergeRef } from "./utils";

interface MenuItemEntry {
  el: () => ElementRef | null;
  disabled: () => boolean;
}

interface DropdownMenuContextValue {
  open: () => boolean;
  setOpen: (next: boolean) => void;
  triggerEl: () => ElementRef | null;
  triggerRef: Signal<ElementRef | null>;
  items: MenuItemEntry[];
  activeIndex: Signal<number>;
}

const DropdownMenuContext = createContext<DropdownMenuContextValue | null>(null);

function useDropdownMenu(): DropdownMenuContextValue {
  const ctx = useContext(DropdownMenuContext);
  if (!ctx) throw new Error("DropdownMenu components must be used inside <DropdownMenu>");
  return ctx;
}

export interface DropdownMenuProps extends Omit<ViewProps, "role" | "onPointerDownOutside"> {
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  onPointerDownOutside?: (event: PointerEvent) => void;
}

export function DropdownMenu({
  open,
  defaultOpen = false,
  onOpenChange,
  onPointerDownOutside,
  ...rest
}: DropdownMenuProps) {
  const inner = signal(defaultOpen);
  const triggerRef = signal<ElementRef | null>(null);
  const activeIndex = signal(0);
  const isOpen = () => (open !== undefined ? open : inner());
  const setOpen = (next: boolean) => {
    if (next === isOpen()) return;
    if (open === undefined) inner.set(next);
    onOpenChange?.(next);
  };
  const ctx: DropdownMenuContextValue = {
    open: isOpen,
    setOpen,
    triggerEl: () => triggerRef(),
    triggerRef,
    items: [],
    activeIndex,
  };
  return (
    <DropdownMenuContext.Provider value={ctx}>
      <View
        {...rest}
        onPointerDownOutside={(event) => {
          setOpen(false);
          onPointerDownOutside?.(event);
        }}
      />
    </DropdownMenuContext.Provider>
  );
}

export interface DropdownMenuTriggerProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown"> {
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

export function DropdownMenuTrigger({
  disabled = false,
  onClick,
  onKeyDown,
  ref,
  ...rest
}: DropdownMenuTriggerProps) {
  const ctx = useDropdownMenu();
  const toggle = () => {
    if (!disabled) ctx.setOpen(!ctx.open());
  };
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => ctx.triggerRef.set(handle), ref)}
      role="button"
      focusable={!disabled}
      disabled={disabled}
      aria-haspopup="menu"
      aria-expanded={ctx.open() ? "true" : "false"}
      aria-disabled={disabled ? "true" : undefined}
      data-state={ctx.open() ? "open" : "closed"}
      data-disabled={disabled ? "" : undefined}
      onClick={(event) => {
        if (disabled) {
          event.preventDefault();
          return;
        }
        toggle();
        onClick?.(event);
      }}
      onKeyDown={(event) => {
        if (event.key === "enter" || event.key === "space" || event.key === " ") {
          event.preventDefault();
          toggle();
        }
        onKeyDown?.(event);
      }}
    />
  );
}

export interface DropdownMenuContentProps extends Omit<ViewProps, "role" | "onKeyDown"> {
  placement?: AnchorPlacement;
  offset?: number;
  flip?: boolean;
  onKeyDown?: (event: KeyEvent) => void;
}

export function DropdownMenuContent({
  placement = "bottom-start",
  offset = 6,
  flip = true,
  onKeyDown,
  ...rest
}: DropdownMenuContentProps) {
  const ctx = useDropdownMenu();
  const move = (event: KeyEvent) => {
    const entries = ctx.items;
    const enabled = entries.filter((entry) => !entry.disabled());
    if (enabled.length === 0) return;
    let direction = 0;
    if (event.key === "down") direction = 1;
    else if (event.key === "up") direction = -1;
    else if (event.key === "home") direction = -2;
    else if (event.key === "end") direction = 2;
    else return;
    event.preventDefault();
    const current = enabled.findIndex((entry) => entry === entries[ctx.activeIndex()]);
    let next = 0;
    if (direction === 2) {
      next = enabled.length - 1;
    } else if (direction !== -2) {
      if (current < 0) next = direction > 0 ? 0 : enabled.length - 1;
      else next = (current + direction + enabled.length) % enabled.length;
    }
    const target = enabled[next];
    const fullIndex = entries.indexOf(target);
    if (fullIndex >= 0) ctx.activeIndex.set(fullIndex);
    target.el()?.focus();
  };
  const node = (
    <Show when={ctx.open()}>
      <Portal
        {...rest}
        anchor={ctx.triggerEl()}
        placement={placement}
        offset={offset}
        flip={flip}
        role="menu"
        trapFocus
        restoreFocus
        onKeyDown={(event) => {
          if (event.key === "escape") {
            event.preventDefault();
            ctx.setOpen(false);
          } else if (event.key === "tab") {
            ctx.setOpen(false);
          } else {
            move(event);
          }
          onKeyDown?.(event);
        }}
      />
    </Show>
  );
  effect(() => {
    if (!ctx.open()) return;
    const first = ctx.items.find((entry) => !entry.disabled());
    first?.el()?.focus();
  });
  return node;
}

export interface DropdownMenuItemProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown"> {
  onSelect?: () => void;
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
  onFocus?: () => void;
}

export function DropdownMenuItem({
  disabled = false,
  onSelect,
  onClick,
  onKeyDown,
  onFocus,
  ref,
  ...rest
}: DropdownMenuItemProps) {
  const ctx = useDropdownMenu();
  const el = signal<ElementRef | null>(null);
  const entry: MenuItemEntry = {
    el: () => el(),
    disabled: () => disabled,
  };
  ctx.items.push(entry);
  onCleanup(() => {
    const index = ctx.items.indexOf(entry);
    if (index >= 0) ctx.items.splice(index, 1);
  });
  const activate = () => {
    if (disabled) return;
    onSelect?.();
    ctx.setOpen(false);
  };
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => el.set(handle), ref)}
      role="menuitem"
      focusable={!disabled}
      disabled={disabled}
      aria-disabled={disabled ? "true" : undefined}
      data-highlighted={ctx.activeIndex() === ctx.items.indexOf(entry) ? "" : undefined}
      data-disabled={disabled ? "" : undefined}
      onClick={(event) => {
        if (disabled) {
          event.preventDefault();
          return;
        }
        activate();
        onClick?.(event);
      }}
      onFocus={() => {
        const index = ctx.items.indexOf(entry);
        if (index >= 0) ctx.activeIndex.set(index);
        onFocus?.();
      }}
      onKeyDown={(event) => {
        if (event.key === "enter" || event.key === "space" || event.key === " ") {
          event.preventDefault();
          activate();
        }
        onKeyDown?.(event);
      }}
    />
  );
}
