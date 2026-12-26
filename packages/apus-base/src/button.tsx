import { View } from "@apus/runtime";
import type { KeyEvent, PointerEvent, ViewProps } from "@apus/runtime";
import { pressHandlers } from "./utils";

export interface ButtonProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown"> {
  onPress?: () => void;
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

export function Button({
  disabled = false,
  onPress,
  onClick,
  onKeyDown,
  ...rest
}: ButtonProps) {
  return (
    <View
      {...rest}
      role="button"
      focusable={!disabled}
      disabled={disabled}
      aria-disabled={disabled ? "true" : undefined}
      data-disabled={disabled ? "" : undefined}
      {...pressHandlers(() => disabled, () => onPress?.(), onClick, onKeyDown)}
    />
  );
}
