import { popupTrigger, type PopupState, type TriggerProps } from "./popup";
import { Portal, Show, View, createContext, signal, useContext } from "@apus/runtime";
import type { AnchorPlacement, ElementRef, KeyEvent, PointerEvent, ViewProps } from "@apus/runtime";
import { useControlled } from "./utils";

const PopoverContext = createContext<PopupState | null>(null);

function usePopover(): PopupState {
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
  const [isOpen, setOpen] = useControlled(() => open, defaultOpen, onOpenChange);
  const triggerRef = signal<ElementRef | null>(null);
  const ctx: PopupState = { open: isOpen, setOpen, triggerRef };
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

export interface PopoverTriggerProps extends TriggerProps {}

export function PopoverTrigger(props: PopoverTriggerProps) {
  return popupTrigger(props, usePopover(), "dialog");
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
        anchor={ctx.triggerRef()}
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
