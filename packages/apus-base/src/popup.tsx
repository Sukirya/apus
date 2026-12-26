import { View } from "@apus/runtime";
import type { ElementRef, KeyEvent, Signal, ViewProps } from "@apus/runtime";
import { disabledState, mergeRef, pressHandlers } from "./utils";

export interface PopupState {
  open: () => boolean;
  setOpen: (next: boolean) => void;
  triggerRef: Signal<ElementRef | null>;
}

export type TriggerProps = Omit<ViewProps, "role">;

export function popupTrigger(
  { disabled = false, onClick, onKeyDown, ref, ...rest }: TriggerProps,
  ctx: PopupState,
  kind: "menu" | "dialog" | "listbox",
  onOtherKey?: (event: KeyEvent) => void
) {
  const isDisabled = () => disabled;
  const toggle = () => ctx.setOpen(!ctx.open());
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => ctx.triggerRef.set(handle), ref)}
      role={kind === "listbox" ? "combobox" : "button"}
      aria-haspopup={kind}
      aria-expanded={ctx.open() ? "true" : "false"}
      data-state={ctx.open() ? "open" : "closed"}
      {...disabledState(isDisabled)}
      {...pressHandlers(isDisabled, toggle, onClick, onKeyDown, onOtherKey)}
    />
  );
}
