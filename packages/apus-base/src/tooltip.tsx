import { Portal, Show, Text, View, signal } from "@apus/runtime";
import type {
  AnchorPlacement,
  ApusChild,
  ElementRef,
  KeyEvent,
  PointerEvent,
  ViewProps,
} from "@apus/runtime";
import { disabledState, mergeRef, pressHandlers } from "./utils";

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
  onPointerEnter,
  onPointerLeave,
  onFocus,
  onBlur,
  children,
  ref,
  ...rest
}: TooltipProps) {
  const open = signal(false);
  let focused = false;
  const anchor = signal<ElementRef | null>(null);
  const tooltipId = `apus-tooltip-${++nextTooltipId}`;
  const toggle = () => {
    if (!disabled) open.set(!open());
  };
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => anchor.set(handle), ref)}
      aria-describedby={open() ? tooltipId : undefined}
      data-state={open() ? "open" : "closed"}
      {...disabledState(() => disabled)}
      onPointerDownOutside={() => open.set(false)}
      onPointerEnter={(event) => {
        if (!disabled) open.set(true);
        onPointerEnter?.(event);
      }}
      onPointerLeave={(event) => {
        if (!focused) open.set(false);
        onPointerLeave?.(event);
      }}
      onFocus={() => {
        focused = true;
        if (!disabled) open.set(true);
        onFocus?.();
      }}
      onBlur={() => {
        focused = false;
        open.set(false);
        onBlur?.();
      }}
      {...pressHandlers(() => disabled, toggle, onClick, onKeyDown, (event) => {
        if (event.key === "escape") {
          event.preventDefault();
          open.set(false);
        }
      })}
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
