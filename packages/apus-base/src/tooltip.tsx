import { Portal, Show, Text, View, signal } from "@apus/runtime";
import type {
  AnchorPlacement,
  ApusChild,
  ElementRef,
  KeyEvent,
  PointerEvent,
  ViewProps,
} from "@apus/runtime";
import { mergeRef } from "./utils";

let nextTooltipId = 0;

function renderContent(value: ApusChild): ApusChild {
  if (typeof value === "string") {
    return <Text>{value}</Text>;
  }
  return value;
}

export interface TooltipProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown" | "onFocus" | "onBlur"> {
  content: ApusChild;
  placement?: AnchorPlacement;
  offset?: number;
  flip?: boolean;
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
  onFocus?: () => void;
  onBlur?: () => void;
}

export function Tooltip({
  content,
  placement = "top",
  offset = 6,
  flip = true,
  disabled = false,
  onClick,
  onKeyDown,
  onFocus,
  onBlur,
  children,
  ref,
  ...rest
}: TooltipProps) {
  const open = signal(false);
  const anchor = signal<ElementRef | null>(null);
  const tooltipId = `apus-tooltip-${++nextTooltipId}`;
  const toggle = () => {
    if (!disabled) open.set(!open());
  };
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => anchor.set(handle), ref)}
      focusable={!disabled}
      disabled={disabled}
      aria-describedby={open() ? tooltipId : undefined}
      aria-disabled={disabled ? "true" : undefined}
      data-state={open() ? "open" : "closed"}
      data-disabled={disabled ? "" : undefined}
      onPointerDownOutside={() => open.set(false)}
      onFocus={() => {
        if (!disabled) open.set(true);
        onFocus?.();
      }}
      onBlur={() => {
        open.set(false);
        onBlur?.();
      }}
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
        } else if (event.key === "escape") {
          event.preventDefault();
          open.set(false);
        }
        onKeyDown?.(event);
      }}
    >
      {children}
      <Show when={open()}>
        <Portal
          anchor={anchor()}
          placement={placement}
          offset={offset}
          flip={flip}
          role="tooltip"
        >
          {renderContent(content)}
        </Portal>
      </Show>
    </View>
  );
}
