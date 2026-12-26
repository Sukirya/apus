import { popupTrigger, type PopupState, type TriggerProps } from "./popup";
import { Portal, Show, View, createContext, effect, signal, useContext } from "@apus/runtime";
import type { AnchorPlacement, ElementRef, KeyEvent, PointerEvent, Signal, ViewProps } from "@apus/runtime";
import {
  disabledState,
  listKeyHandling,
  mergeRef,
  moveListFocus,
  pressHandlers,
  registerEntry,
  useControlled,
} from "./utils";

interface MenuItemEntry {
  el: () => ElementRef | null;
  disabled: () => boolean;
}

interface DropdownMenuContextValue extends PopupState {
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
  const [isOpen, setOpen] = useControlled(() => open, defaultOpen, onOpenChange);
  const triggerRef = signal<ElementRef | null>(null);
  const activeIndex = signal(0);
  const ctx: DropdownMenuContextValue = {
    open: isOpen,
    setOpen,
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

export interface DropdownMenuTriggerProps extends TriggerProps {}

export function DropdownMenuTrigger(props: DropdownMenuTriggerProps) {
  return popupTrigger(props, useDropdownMenu(), "menu");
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
  const move = (event: KeyEvent) =>
    moveListFocus(event, ctx.items, ctx.activeIndex, "up", "down");
  const node = (
    <Show when={ctx.open()}>
      <Portal
        {...rest}
        anchor={ctx.triggerRef()}
        placement={placement}
        offset={offset}
        flip={flip}
        role="menu"
        trapFocus
        restoreFocus
        onKeyDown={(event) => {
          listKeyHandling(event, () => ctx.setOpen(false), move);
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
  const entry: MenuItemEntry = { el: () => el(), disabled: () => disabled };
  registerEntry(ctx.items, entry);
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
      data-highlighted={ctx.activeIndex() === ctx.items.indexOf(entry) ? "" : undefined}
      {...disabledState(() => disabled)}
      {...pressHandlers(() => disabled, activate, onClick, onKeyDown)}
      onFocus={() => {
        const index = ctx.items.indexOf(entry);
        if (index >= 0) ctx.activeIndex.set(index);
        onFocus?.();
      }}
    />
  );
}
