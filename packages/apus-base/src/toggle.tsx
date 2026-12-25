import { View, signal } from "@apus/runtime";
import type { KeyEvent, PointerEvent, ViewProps } from "@apus/runtime";

export interface ToggleProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown"> {
  checked?: boolean;
  defaultChecked?: boolean;
  onCheckedChange?: (checked: boolean) => void;
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

function createToggle(role: "checkbox" | "switch") {
  return function Toggle({
    checked,
    defaultChecked = false,
    onCheckedChange,
    disabled = false,
    onClick,
    onKeyDown,
    ...rest
  }: ToggleProps) {
    const inner = signal(defaultChecked);
    const isChecked = () => (checked !== undefined ? checked : inner());
    const toggle = () => {
      const next = !isChecked();
      if (checked === undefined) inner.set(next);
      onCheckedChange?.(next);
    };
    return (
      <View
        {...rest}
        role={role}
        focusable={!disabled}
        disabled={disabled}
        aria-checked={isChecked() ? "true" : "false"}
        aria-disabled={disabled ? "true" : undefined}
        data-state={isChecked() ? "checked" : "unchecked"}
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
            if (!disabled) toggle();
          }
          onKeyDown?.(event);
        }}
      />
    );
  };
}

export const Checkbox = createToggle("checkbox");
export const Switch = createToggle("switch");
