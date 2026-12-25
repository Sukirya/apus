import { Portal, Text, View, createContext, effect, onCleanup, signal, useContext } from "@apus/runtime";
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
import { mergeRef } from "./utils";

interface SelectItemEntry {
  value: () => string;
  label: () => string;
  el: () => ElementRef | null;
  disabled: () => boolean;
}

interface SelectContextValue {
  open: () => boolean;
  setOpen: (next: boolean) => void;
  value: () => string;
  setValue: (next: string) => void;
  triggerEl: () => ElementRef | null;
  triggerRef: Signal<ElementRef | null>;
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
  const inner = signal(defaultValue);
  const open = signal(false);
  const triggerRef = signal<ElementRef | null>(null);
  const activeIndex = signal(0);
  const itemsVersion = signal(0);
  const current = () => (value !== undefined ? value : inner());
  const setOpen = (next: boolean) => {
    if (next === open()) return;
    open.set(next);
  };
  const setValue = (next: string) => {
    if (next === current()) return;
    if (value === undefined) inner.set(next);
    onValueChange?.(next);
  };
  const ctx: SelectContextValue = {
    open: () => open(),
    setOpen,
    value: current,
    setValue,
    triggerEl: () => triggerRef(),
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

export interface SelectTriggerProps extends Omit<ViewProps, "role" | "onClick" | "onKeyDown"> {
  onClick?: (event: PointerEvent) => void;
  onKeyDown?: (event: KeyEvent) => void;
}

export function SelectTrigger({
  disabled = false,
  onClick,
  onKeyDown,
  ref,
  ...rest
}: SelectTriggerProps) {
  const ctx = useSelect();
  const toggle = () => {
    if (!disabled) ctx.setOpen(!ctx.open());
  };
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => ctx.triggerRef.set(handle), ref)}
      role="combobox"
      focusable={!disabled}
      disabled={disabled}
      aria-haspopup="listbox"
      aria-expanded={ctx.open() ? "true" : "false"}
      aria-disabled={disabled ? "true" : undefined}
      data-state={ctx.open() ? "open" : "closed"}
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
        if (disabled) return;
        if (event.key === "down" || event.key === "arrowdown") {
          event.preventDefault();
          if (!ctx.open()) ctx.setOpen(true);
        } else if (event.key === "up" || event.key === "arrowup") {
          event.preventDefault();
          if (!ctx.open()) ctx.setOpen(true);
        } else if (event.key === "escape" && ctx.open()) {
          event.preventDefault();
          ctx.setOpen(false);
        } else if ((event.key === "enter" || event.key === "space" || event.key === " ") && !ctx.open()) {
          event.preventDefault();
          ctx.setOpen(true);
        }
        onKeyDown?.(event);
      }}
    />
  );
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
  const move = (event: KeyEvent) => {
    const entries = ctx.items;
    const enabled = entries.filter((entry) => !entry.disabled());
    if (enabled.length === 0) return;
    let direction = 0;
    if (event.key === "down") direction = 1;
    else if (event.key === "up") direction = -1;
    else if (event.key === "home") direction = -2;
    else if (event.key === "end") direction = 2;
    else return;
    event.preventDefault();
    const currentIndex = enabled.findIndex((entry) => entry === entries[ctx.activeIndex()]);
    let next = 0;
    if (direction === 2) {
      next = enabled.length - 1;
    } else if (direction !== -2) {
      if (currentIndex < 0) next = direction > 0 ? 0 : enabled.length - 1;
      else next = (currentIndex + direction + enabled.length) % enabled.length;
    }
    const target = enabled[next];
    const fullIndex = entries.indexOf(target);
    if (fullIndex >= 0) ctx.activeIndex.set(fullIndex);
    target.el()?.focus();
  };
  const node = (
    <Portal
      {...rest}
      anchor={ctx.triggerEl()}
      placement={placement}
      offset={offset}
      flip={flip}
      role="listbox"
      style={ctx.open() ? style : hiddenStyle(style)}
      onKeyDown={(event) => {
        if (event.key === "escape") {
          event.preventDefault();
          ctx.setOpen(false);
          ctx.triggerEl()?.focus();
        } else if (event.key === "tab") {
          ctx.setOpen(false);
        } else {
          move(event);
        }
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
  ctx.items.push(entry);
  ctx.itemsVersion.update((n) => n + 1);
  onCleanup(() => {
    const index = ctx.items.indexOf(entry);
    if (index >= 0) ctx.items.splice(index, 1);
    ctx.itemsVersion.update((n) => n + 1);
  });
  const selected = () => ctx.value() === value;
  const select = () => {
    if (disabled) return;
    ctx.setValue(value);
    ctx.setOpen(false);
    ctx.triggerEl()?.focus();
    onSelect?.();
  };
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => el.set(handle), ref)}
      role="option"
      focusable={!disabled}
      disabled={disabled}
      aria-selected={selected() ? "true" : "false"}
      data-state={selected() ? "selected" : "unselected"}
      data-highlighted={ctx.activeIndex() === ctx.items.indexOf(entry) ? "" : undefined}
      data-disabled={disabled ? "" : undefined}
      onClick={(event) => {
        if (disabled) {
          event.preventDefault();
          return;
        }
        select();
        onClick?.(event);
      }}
      onFocus={() => {
        const index = ctx.items.indexOf(entry);
        if (index >= 0) ctx.activeIndex.set(index);
        onFocus?.();
      }}
      onKeyDown={(event) => {
        if (event.key === "enter" || event.key === "space" || event.key === " ") {
          event.preventDefault();
          select();
        }
        onKeyDown?.(event);
      }}
    />
  );
}
