import { popupTrigger, type PopupState, type TriggerProps } from "./popup";
import { Portal, Text, View, createContext, effect, signal, useContext } from "@apus/runtime";
import type {
  AnchorPlacement,
  ElementRef,
  KeyEvent,
  PointerEvent,
  Signal,
  StyleInput,
  TextProps,
  ViewProps,
} from "@apus/runtime";
import {
  disabledState,
  listKeyHandling,
  mergeRef,
  moveListFocus,
  pressHandlers,
  registerEntry,
  useControlled,
} from "./utils";

interface SelectItemEntry {
  value: () => string;
  label: () => string;
  el: () => ElementRef | null;
  disabled: () => boolean;
}

interface SelectContextValue extends PopupState {
  value: () => string;
  setValue: (next: string) => void;
  items: SelectItemEntry[];
  activeIndex: Signal<number>;
  itemsVersion: Signal<number>;
}

const SelectContext = createContext<SelectContextValue | null>(null);

function useSelect(): SelectContextValue {
  const ctx = useContext(SelectContext);
  if (!ctx) throw new Error("Select components must be used inside <Select>");
  return ctx;
}

export interface SelectProps extends Omit<ViewProps, "role" | "onPointerDownOutside"> {
  value?: string;
  defaultValue?: string;
  onValueChange?: (value: string) => void;
  onPointerDownOutside?: (event: PointerEvent) => void;
}

export function Select({
  value,
  defaultValue = "",
  onValueChange,
  onPointerDownOutside,
  ...rest
}: SelectProps) {
  const [current, setValue] = useControlled(() => value, defaultValue, onValueChange);
  const open = signal(false);
  const setOpen = (next: boolean) => {
    if (next !== open()) open.set(next);
  };
  const triggerRef = signal<ElementRef | null>(null);
  const activeIndex = signal(0);
  const itemsVersion = signal(0);
  const ctx: SelectContextValue = {
    open,
    setOpen,
    value: current,
    setValue,
    triggerRef,
    items: [],
    activeIndex,
    itemsVersion,
  };
  return (
    <SelectContext.Provider value={ctx}>
      <View
        {...rest}
        onPointerDownOutside={(event) => {
          setOpen(false);
          onPointerDownOutside?.(event);
        }}
      />
    </SelectContext.Provider>
  );
}

export interface SelectTriggerProps extends TriggerProps {}

export function SelectTrigger(props: SelectTriggerProps) {
  const ctx = useSelect();
  return popupTrigger(props, ctx, "listbox", (event) => {
    if (["down", "arrowdown", "up", "arrowup"].includes(event.key)) {
      event.preventDefault();
      ctx.setOpen(true);
    } else if (event.key === "escape" && ctx.open()) {
      event.preventDefault();
      ctx.setOpen(false);
    }
  });
}

export interface SelectValueProps extends Omit<TextProps, "children"> {
  placeholder?: string;
}

export function SelectValue({ placeholder = "", ...rest }: SelectValueProps) {
  const ctx = useSelect();
  const selectedLabel = () => {
    ctx.itemsVersion();
    const selected = ctx.items.find((item) => item.value() === ctx.value());
    return selected ? selected.label() : placeholder;
  };
  return <Text {...rest}>{selectedLabel()}</Text>;
}

export interface SelectContentProps extends Omit<ViewProps, "role" | "onKeyDown" | "style"> {
  placement?: AnchorPlacement;
  offset?: number;
  flip?: boolean;
  style?: StyleInput;
  onKeyDown?: (event: KeyEvent) => void;
}

function hiddenStyle(style: StyleInput | undefined): StyleInput {
  if (!style) return { display: "none" };
  if (typeof style === "string") return `${style};display:none`;
  return { ...style, display: "none" };
}

export function SelectContent({
  placement = "bottom-start",
  offset = 6,
  flip = true,
  style,
  onKeyDown,
  ...rest
}: SelectContentProps) {
  const ctx = useSelect();
  const move = (event: KeyEvent) => moveListFocus(event, ctx.items, ctx.activeIndex, "up", "down");
  const node = (
    <Portal
      {...rest}
      anchor={ctx.triggerRef()}
      placement={placement}
      offset={offset}
      flip={flip}
      role="listbox"
      style={ctx.open() ? style : hiddenStyle(style)}
      onKeyDown={(event) => {
        listKeyHandling(event, () => ctx.setOpen(false), move, () => ctx.triggerRef()?.focus());
        onKeyDown?.(event);
      }}
    />
  );
  effect(() => {
    if (!ctx.open()) return;
    const selected = ctx.items.find((entry) => entry.value() === ctx.value() && !entry.disabled());
    const first = selected ?? ctx.items.find((entry) => !entry.disabled());
    first?.el()?.focus();
  });
  return node;
}

export interface SelectItemProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown" | "onFocus"> {
  value: string;
  label?: string;
  onSelect?: () => void;
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
  onFocus?: () => void;
}

export function SelectItem({
  value,
  label,
  disabled = false,
  onSelect,
  onClick,
  onKeyDown,
  onFocus,
  ref,
  ...rest
}: SelectItemProps) {
  const ctx = useSelect();
  const el = signal<ElementRef | null>(null);
  const entry: SelectItemEntry = {
    value: () => value,
    label: () => (label !== undefined ? label : value),
    el: () => el(),
    disabled: () => disabled,
  };
  registerEntry(ctx.items, entry, () => ctx.itemsVersion.update((n) => n + 1));
  const selected = () => ctx.value() === value;
  const select = () => {
    if (disabled) return;
    ctx.setValue(value);
    ctx.setOpen(false);
    ctx.triggerRef()?.focus();
    onSelect?.();
  };
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => el.set(handle), ref)}
      role="option"
      aria-selected={selected() ? "true" : "false"}
      data-state={selected() ? "selected" : "unselected"}
      data-highlighted={ctx.activeIndex() === ctx.items.indexOf(entry) ? "" : undefined}
      focusable={!disabled}
      disabled={disabled}
      data-disabled={disabled ? "" : undefined}
      {...pressHandlers(() => disabled, select, onClick, onKeyDown)}
      onFocus={() => {
        const index = ctx.items.indexOf(entry);
        if (index >= 0) ctx.activeIndex.set(index);
        onFocus?.();
      }}
    />
  );
}
