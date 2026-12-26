import { ElementRef, For, Image, Input, Portal, Show, Text, View, memo, signal } from "@apus/runtime";

interface Task {
  id: number;
  label: string;
  done: boolean;
}

const STAR =
  'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="8" fill="%232563eb"/><path d="M16 7l2.6 5.6 6.1.7-4.5 4.2 1.2 6-5.4-3-5.4 3 1.2-6-4.5-4.2 6.1-.7z" fill="%23ffffff"/></svg>';

export default function Primitives() {
  const count = signal(0);
  const draft = signal("");
  const submitted = signal("");
  const pointerDown = signal(false);
  const popoverOpen = signal(false);
  const anchorEl = signal<ElementRef | null>(null);
  const measured = signal("");
  const tasks = signal<Task[]>([
    { id: 1, label: "Style properties", done: true },
    { id: 2, label: "Events and inputs", done: false },
    { id: 3, label: "Reactive lists", done: false },
  ]);
  const openCount = memo(() => tasks().filter((task) => !task.done).length);
  const toggle = (id: number) => {
    tasks.update((list) =>
      list.map((task) => (task.id === id ? { ...task, done: !task.done } : task))
    );
  };

  return (
    <View class="p-4 gap-3 bg-[#0f172a]">
      <View class="flex-row items-center gap-3 px-4 py-3.5 rounded-[14px] bg-[linear-gradient(135deg,#2563eb,#7c3aed)] shadow-lg">
        <Image src={STAR} class="size-10 rounded-lg object-cover" />
        <View class="flex-1 gap-0.5">
          <Text class="text-xl font-bold text-white">Apus Primitives</Text>
          <Text style={{ "font-size": "12px", color: "#dbeafe" }}>
            Every primitive, variant, event, and style family
          </Text>
        </View>
        <View class="relative">
          <View class="px-3 py-1.5 rounded-full bg-[#ffffff22] border border-[#ffffff55] cursor-pointer hover:bg-[#ffffff33] active:bg-[#1d4ed8]">
            <Text class="text-xs text-white">clicks: {count()}</Text>
          </View>
          <View class="absolute -right-1.5 -top-1.5 z-10 size-5 rounded-[10px] bg-[#f59e0b] items-center justify-center">
            <Text class="text-[11px] font-bold text-[#1f2937]">{count()}</Text>
          </View>
        </View>
      </View>

      <View class="grid grid-cols-2 gap-3">
        <View class="p-3.5 gap-2.5 bg-[#1e293b] border border-[#334155] rounded-xl shadow-md">
          <View class="flex-row items-center justify-between">
            <Text class="text-[13px] font-bold text-[#94a3b8]">Tasks</Text>
            <Text class="text-[11px] text-[#38bdf8]">{openCount()} open</Text>
          </View>
          <For each={tasks()} key={(task) => task.id}>
            {(task) => (
              <View
                class="flex-row items-center gap-2 px-2.5 py-2 rounded-lg bg-[#0f172a] border border-[#334155] cursor-pointer hover:bg-[#172033] active:bg-[#1d4ed8]"
                onClick={() => toggle(task().id)}
                onPointerDown={(event) => {
                  pointerDown.set(event.x >= 0);
                }}
                onKeyDown={(e) => {
                  if (e.key === "enter") {
                    e.preventDefault();
                    toggle(task().id);
                  }
                }}
              >
                <Text class="text-xs text-[#38bdf8]">{task().done ? "done" : "open"}</Text>
                <Text class="flex-1 text-[13px] text-[#e2e8f0]">{task().label}</Text>
              </View>
            )}
          </For>
          <View class="flex-row gap-2 items-center mt-1">
            <View
              ref={(el) => anchorEl.set(el)}
              focusable
              role="button"
              aria-expanded={popoverOpen()}
              class="px-2.5 py-1.5 rounded-lg bg-[#334155] outline-2 outline-[#38bdf8] cursor-pointer hover:bg-[#475569] active:bg-[#2563eb]"
              onClick={() => {
                count.update((n) => n + 1);
                const r = anchorEl()?.getBoundingRect();
                if (r) measured.set(`${Math.round(r.width)}x${Math.round(r.height)}`);
                popoverOpen.update((v) => !v);
              }}
            >
              <Text class="text-xs text-[#f8fafc]">Count +1</Text>
            </View>
            <Text class="text-[11px] text-[#64748b]">
              {measured() ? `measured ${measured()}` : pointerDown() ? "pointer down seen" : "no pointer yet"}
            </Text>
          </View>
          {popoverOpen() && (
            <Portal
              anchor={anchorEl()}
              placement="bottom-start"
              offset={6}
              flip
              trapFocus
              restoreFocus
              role="dialog"
              aria-modal
              aria-label="Counter popover"
              class="w-[220px] p-3 gap-2 rounded-xl bg-[#1e293b] border border-[#38bdf8] shadow-lg"
              onPointerDownOutside={() => popoverOpen.set(false)}
              onKeyDown={(e) => {
                if (e.key === "escape") {
                  e.preventDefault();
                  popoverOpen.set(false);
                }
              }}
            >
              <Text class="text-xs font-bold text-[#f8fafc]">Anchored Portal</Text>
              <Text class="text-[11px] text-[#94a3b8]">
                Escapes parent clip, flips on viewport edge, traps focus.
              </Text>
              <View
                focusable
                role="button"
                class="px-2.5 py-1 rounded-md bg-[#2563eb] items-center cursor-pointer"
                onClick={() => popoverOpen.set(false)}
              >
                <Text class="text-xs text-white">Close</Text>
              </View>
            </Portal>
          )}
        </View>

        <View class="p-3.5 gap-2.5 bg-[#1e293b] border border-[#334155] rounded-xl">
          <Text class="text-[13px] font-bold text-[#94a3b8]">Input and events</Text>
          <Input
            value={draft()}
            placeholder="Type and press Enter"
            aria-label="Sample text input"
            data-testid="draft"
            onInput={(value) => draft.set(value)}
            onSubmit={(value) => submitted.set(value)}
            onPointerDown={() => pointerDown.set(true)}
            onKeyDown={(e) => {
              if (e.key === "escape") draft.set("");
            }}
            class="px-2.5 py-2 rounded-lg bg-[#0f172a] border border-[#475569] text-[#e2e8f0] outline-1 outline-[#38bdf8] transition duration-150 ease-out"
          />
          <Input
            disabled
            value="Read only"
            placeholder="Disabled input"
            class="px-2.5 py-2 rounded-lg bg-[#111827] border border-[#334155] text-[#64748b] disabled:opacity-60"
          />
          <Show
            when={submitted().length > 0}
            fallback={<Text class="text-xs text-[#64748b]">Submit a value to echo it here.</Text>}
          >
            <View class="px-2.5 py-2 rounded-lg bg-[#052e16] border-l-[3px] border-l-[#10b981]">
              <Text class="text-xs text-[#86efac]">Submitted: {submitted()}</Text>
            </View>
          </Show>
        </View>
      </View>
    </View>
  );
}
