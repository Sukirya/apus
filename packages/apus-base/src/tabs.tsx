import { Show, View, createContext, signal, useContext } from "@apus/runtime";
import type { ElementRef, KeyEvent, PointerEvent, Signal, ViewProps } from "@apus/runtime";
import { mergeRef, registerEntry, useControlled } from "./utils";

interface TabsTriggerEntry {
  value: () => string;
  el: () => ElementRef | null;
  disabled: () => boolean;
}

interface TabsContextValue {
  value: () => string;
  setValue: (next: string) => void;
  orientation: () => "horizontal" | "vertical";
  triggers: TabsTriggerEntry[];
  activeIndex: Signal<number>;
}

const TabsContext = createContext<TabsContextValue | null>(null);

function useTabs(): TabsContextValue {
  const ctx = useContext(TabsContext);
  if (!ctx) throw new Error("Tabs components must be used inside <Tabs>");
  return ctx;
}

export interface TabsProps extends Omit<ViewProps, "role"> {
  value?: string;
  defaultValue?: string;
  onValueChange?: (value: string) => void;
  orientation?: "horizontal" | "vertical";
}

export function Tabs({
  value,
  defaultValue = "",
  onValueChange,
  orientation = "horizontal",
  ...rest
}: TabsProps) {
  const [current, setValue] = useControlled(() => value, defaultValue, onValueChange);
  const activeIndex = signal(0);
  const ctx: TabsContextValue = {
    value: current,
    setValue,
    orientation: () => orientation,
    triggers: [],
    activeIndex,
  };
  return (
    <TabsContext.Provider value={ctx}>
      <View {...rest} />
    </TabsContext.Provider>
  );
}

export interface TabsListProps extends Omit<ViewProps, "role"> {}

export function TabsList({ onKeyDown, ...rest }: TabsListProps) {
  const ctx = useTabs();
  const move = (event: KeyEvent) => {
    const enabled = ctx.triggers.filter((entry) => !entry.disabled());
    if (enabled.length === 0) return;
    const vertical = ctx.orientation() === "vertical";
    const previousKey = vertical ? "up" : "left";
    const nextKey = vertical ? "down" : "right";
    let direction = 0;
    if (event.key === previousKey) direction = -1;
    else if (event.key === nextKey) direction = 1;
    else if (event.key === "home" || event.key === "end") direction = event.key === "end" ? 2 : -2;
    else return;
    event.preventDefault();
    const currentIndex = enabled.findIndex((entry) => entry.value() === ctx.value());
    let nextIndex = 0;
    if (direction === 2) nextIndex = enabled.length - 1;
    else if (direction !== -2) {
      const base = currentIndex < 0 ? 0 : currentIndex;
      nextIndex = (base + direction + enabled.length) % enabled.length;
    }
    const target = enabled[nextIndex];
    ctx.setValue(target.value());
    ctx.activeIndex.set(ctx.triggers.indexOf(target));
    target.el()?.focus();
  };
  return (
    <View
      {...rest}
      role="tablist"
      aria-orientation={ctx.orientation()}
      onKeyDown={(event) => {
        move(event);
        onKeyDown?.(event);
      }}
    />
  );
}

export interface TabsTriggerProps extends Omit<ViewProps, "role" | "onClick" | "onFocus"> {
  value: string;
  onClick?: (event: PointerEvent) => void;
  onFocus?: () => void;
}

export function TabsTrigger({
  value,
  disabled = false,
  onClick,
  onFocus,
  ref,
  ...rest
}: TabsTriggerProps) {
  const ctx = useTabs();
  const el = signal<ElementRef | null>(null);
  const entry: TabsTriggerEntry = {
    value: () => value,
    el: () => el(),
    disabled: () => disabled,
  };
  registerEntry(ctx.triggers, entry);
  const selected = () => ctx.value() === value;
  const select = () => {
    if (disabled) return;
    ctx.setValue(value);
    el()?.focus();
  };
  return (
    <View
      {...rest}
      ref={mergeRef((handle) => el.set(handle), ref)}
      role="tab"
      focusable={selected() && !disabled}
      disabled={disabled}
      aria-selected={selected() ? "true" : "false"}
      aria-disabled={disabled ? "true" : undefined}
      data-state={selected() ? "active" : "inactive"}
      data-disabled={disabled ? "" : undefined}
      onClick={(event) => {
        select();
        onClick?.(event);
      }}
      onFocus={() => {
        const index = ctx.triggers.indexOf(entry);
        if (index >= 0) ctx.activeIndex.set(index);
        onFocus?.();
      }}
    />
  );
}

export interface TabsContentProps extends Omit<ViewProps, "role"> {
  value: string;
}

export function TabsContent({ value, ...rest }: TabsContentProps) {
  const ctx = useTabs();
  return (
    <Show when={ctx.value() === value}>
      <View {...rest} role="tabpanel" />
    </Show>
  );
}
