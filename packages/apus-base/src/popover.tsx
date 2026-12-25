import { Portal, Show, View, createContext, signal, useContext } from "@apus/runtime";
import type {
  AnchorPlacement,
  ElementRef,
  KeyEvent,
  PointerEvent,
  Signal,
  ViewProps,
} from "@apus/runtime";
import { mergeRef } from "./utils";

interface PopoverContextValue {
  open: () => boolean;
  setOpen: (next: boolean) => void;
  triggerEl: () => ElementRef | null;
  triggerRef: Signal<ElementRef | null>;
}

const PopoverContext = createContext<PopoverContextValue | null>(null);

function usePopover(): PopoverContextValue {
  const ctx = useContext(PopoverContext);
  if (!ctx) throw new Error("Popover components must be used inside <Popover>");
  return ctx;
}

export interface PopoverProps extends Omit<ViewProps, "role" | "onPointerDownOutside"> {
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  onPointerDownOutside?: (event: PointerEvent) => void;
}

export function Popover({
  open,
  defaultOpen = false,
  onOpenChange,
  onPointerDownOutside,
  ...rest
}: PopoverProps) {
  const inner = signal(defaultOpen);
  const triggerRef = signal<ElementRef | null>(null);
  const isOpen = () => (open !== undefined ? open : inner());
  const setOpen = (next: boolean) => {
    if (next === isOpen()) return;
    if (open === undefined) inner.set(next);
    onOpenChange?.(next);
  };
  const ctx: PopoverContextValue = {
    open: isOpen,
    setOpen,
    triggerEl: () => triggerRef(),
    triggerRef,
  };
  return (
    <PopoverContext.Provider value={ctx}>
      <View
        {...rest}
        onPointerDownOutside={(event) => {
          setOpen(false);
          onPointerDownOutside?.(event);
        }}
      />
    </PopoverContext.Provider>
  );
}

export interface PopoverTriggerProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown"> {
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

export function PopoverTrigger({
  disabled = false,
  onClick,
  onKeyDown,
  ref,
  ...rest
}: PopoverTriggerProps) {
  const ctx = usePopover();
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
      aria-haspopup="dialog"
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

export interface PopoverContentProps extends Omit<ViewProps, "role" | "onPointerDown" | "onKeyDown"> {
  placement?: AnchorPlacement;
  offset?: number;
  flip?: boolean;
  trapFocus?: boolean;
  restoreFocus?: boolean;
  onPointerDown?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

export function PopoverContent({
  placement = "bottom-start",
  offset = 6,
  flip = true,
  trapFocus = false,
  restoreFocus = true,
  onPointerDown,
  onKeyDown,
  ...rest
}: PopoverContentProps) {
  const ctx = usePopover();
  return (
    <Show when={ctx.open()}>
      <Portal
        {...rest}
        anchor={ctx.triggerEl()}
        placement={placement}
        offset={offset}
        flip={flip}
        role="dialog"
        trapFocus={trapFocus}
        restoreFocus={restoreFocus}
        onPointerDown={onPointerDown}
        onKeyDown={(event) => {
          if (event.key === "escape") {
            event.preventDefault();
            ctx.setOpen(false);
          }
          onKeyDown?.(event);
        }}
      />
    </Show>
  );
}
