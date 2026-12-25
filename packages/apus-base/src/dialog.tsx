import { Portal, Show, View, createContext, signal, useContext } from "@apus/runtime";
import type { KeyEvent, PointerEvent, ViewProps } from "@apus/runtime";

interface DialogContextValue {
  open: () => boolean;
  setOpen: (next: boolean) => void;
}

const DialogContext = createContext<DialogContextValue | null>(null);

function useDialog(): DialogContextValue {
  const ctx = useContext(DialogContext);
  if (!ctx) throw new Error("Dialog components must be used inside <Dialog>");
  return ctx;
}

export interface DialogProps extends Omit<ViewProps, "role" | "onPointerDownOutside"> {
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  onPointerDownOutside?: (event: PointerEvent) => void;
}

export function Dialog({
  open,
  defaultOpen = false,
  onOpenChange,
  onPointerDownOutside,
  ...rest
}: DialogProps) {
  const inner = signal(defaultOpen);
  const isOpen = () => (open !== undefined ? open : inner());
  const setOpen = (next: boolean) => {
    if (next === isOpen()) return;
    if (open === undefined) inner.set(next);
    onOpenChange?.(next);
  };
  const ctx: DialogContextValue = { open: isOpen, setOpen };
  return (
    <DialogContext.Provider value={ctx}>
      <View
        {...rest}
        onPointerDownOutside={(event) => {
          setOpen(false);
          onPointerDownOutside?.(event);
        }}
      />
    </DialogContext.Provider>
  );
}

export interface DialogTriggerProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown"> {
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

export function DialogTrigger({
  disabled = false,
  onClick,
  onKeyDown,
  ...rest
}: DialogTriggerProps) {
  const ctx = useDialog();
  const open = () => {
    if (!disabled) ctx.setOpen(true);
  };
  return (
    <View
      {...rest}
      role="button"
      focusable={!disabled}
      disabled={disabled}
      aria-haspopup="dialog"
      aria-expanded={ctx.open() ? "true" : "false"}
      aria-disabled={disabled ? "true" : undefined}
      data-disabled={disabled ? "" : undefined}
      onClick={(event) => {
        if (disabled) {
          event.preventDefault();
          return;
        }
        open();
        onClick?.(event);
      }}
      onKeyDown={(event) => {
        if (event.key === "enter" || event.key === "space" || event.key === " ") {
          event.preventDefault();
          open();
        }
        onKeyDown?.(event);
      }}
    />
  );
}

export interface DialogCloseProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown"> {
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

export function DialogClose({
  disabled = false,
  onClick,
  onKeyDown,
  ...rest
}: DialogCloseProps) {
  const ctx = useDialog();
  const close = () => {
    if (!disabled) ctx.setOpen(false);
  };
  return (
    <View
      {...rest}
      role="button"
      focusable={!disabled}
      disabled={disabled}
      aria-disabled={disabled ? "true" : undefined}
      data-disabled={disabled ? "" : undefined}
      onClick={(event) => {
        if (disabled) {
          event.preventDefault();
          return;
        }
        close();
        onClick?.(event);
      }}
      onKeyDown={(event) => {
        if (event.key === "enter" || event.key === "space" || event.key === " ") {
          event.preventDefault();
          close();
        }
        onKeyDown?.(event);
      }}
    />
  );
}

export interface DialogContentProps extends Omit<ViewProps, "role" | "onPointerDown" | "onKeyDown"> {
  trapFocus?: boolean;
  restoreFocus?: boolean;
  onPointerDown?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

export function DialogContent({
  trapFocus = true,
  restoreFocus = true,
  onPointerDown,
  onKeyDown,
  ...rest
}: DialogContentProps) {
  const ctx = useDialog();
  return (
    <Show when={ctx.open()}>
      <Portal
        {...rest}
        role="dialog"
        aria-modal="true"
        trapFocus={trapFocus}
        restoreFocus={restoreFocus}
        onPointerDown={(event) => {
          if (event.target === event.currentTarget) {
            event.preventDefault();
            ctx.setOpen(false);
          }
          onPointerDown?.(event);
        }}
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
