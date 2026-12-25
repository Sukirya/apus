import { View } from "@apus/runtime";
import type { KeyEvent, PointerEvent, ViewProps } from "@apus/runtime";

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
      onClick={(event) => {
        if (disabled) {
          event.preventDefault();
          return;
        }
        onPress?.();
        onClick?.(event);
      }}
      onKeyDown={(event) => {
        if (event.key === "enter" || event.key === "space" || event.key === " ") {
          event.preventDefault();
          if (!disabled) onPress?.();
        }
        onKeyDown?.(event);
      }}
    />
  );
}
