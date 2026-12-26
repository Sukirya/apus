import { View } from "@apus/runtime";
import type { KeyEvent, PointerEvent, ViewProps } from "@apus/runtime";
import { pressHandlers, useControlled } from "./utils";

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
    const [isChecked, setChecked] = useControlled(() => checked, defaultChecked, onCheckedChange);
    const toggle = () => setChecked(!isChecked());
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
        {...pressHandlers(() => disabled, toggle, onClick, onKeyDown)}
      />
    );
  };
}

export const Checkbox = createToggle("checkbox");
export const Switch = createToggle("switch");
