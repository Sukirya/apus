import { For, Show, memo, signal } from "@apus/runtime";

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
    <view style="padding: 16px; gap: 12px; background: #0f172a">
      <view style="flex-direction: row; align-items: center; gap: 12px; padding: 14px 16px; border-radius: 14px; background: linear-gradient(135deg, #2563eb, #7c3aed); box-shadow: 0px 8px 20px #00000055">
        <image src={STAR} style="width: 40px; height: 40px; border-radius: 8px; object-fit: cover" />
        <view style="flex-grow: 1; gap: 2px">
          <text style="font-size: 20px; font-weight: bold; color: #ffffff">Apus Primitives</text>
          <text style={{ "font-size": "12px", color: "#dbeafe" }}>
            Every intrinsic element, event, and style family
          </text>
        </view>
        <view style="position: relative">
          <view style="padding: 6px 12px; border-radius: 999px; background: #ffffff22; border: 1px solid #ffffff55; cursor: pointer; hover-background: #ffffff33; active-background: #1d4ed8">
            <text style="font-size: 12px; color: #ffffff">clicks: {count()}</text>
          </view>
          <view style="position: absolute; right: -6px; top: -6px; z-index: 10; width: 20px; height: 20px; border-radius: 10px; background: #f59e0b; align-items: center; justify-content: center">
            <text style="font-size: 11px; font-weight: bold; color: #1f2937">{count()}</text>
          </view>
        </view>
      </view>

      <view style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
        <view style="padding: 14px; gap: 10px; background: #1e293b; border: 1px solid #334155; border-radius: 12px; box-shadow: 0px 4px 12px #00000044">
          <view style="flex-direction: row; align-items: center; justify-content: space-between">
            <text style="font-size: 13px; font-weight: bold; color: #94a3b8">Tasks</text>
            <text style="font-size: 11px; color: #38bdf8">{openCount()} open</text>
          </view>
          <For each={tasks()} key={(task) => task.id}>
            {(task) => (
              <view
                style="flex-direction: row; align-items: center; gap: 8px; padding: 8px 10px; border-radius: 8px; background: #0f172a; border: 1px solid #334155; cursor: pointer; hover-background: #172033; active-background: #1d4ed8"
                onClick={() => toggle(task().id)}
                onPointerDown={(event) => {
                  pointerDown.set(event.x >= 0);
                }}
                onKeyDown={(key) => {
                  if (key === "Enter") toggle(task().id);
                }}
              >
                <text style="font-size: 12px; color: #38bdf8">{task().done ? "done" : "open"}</text>
                <text style="flex-grow: 1; font-size: 13px; color: #e2e8f0">{task().label}</text>
              </view>
            )}
          </For>
          <view style="flex-direction: row; gap: 8px; align-items: center; margin: 4px 0px 0px 0px">
            <view style="padding: 6px 10px; border-radius: 8px; background: #334155; outline: 2px solid #38bdf8; outline-width: 2px; outline-color: #38bdf8; cursor: pointer; hover-background: #475569; active-background: #2563eb" onClick={() => count.update((n) => n + 1)}>
              <text style="font-size: 12px; color: #f8fafc">Count +1</text>
            </view>
            <text style="font-size: 11px; color: #64748b">
              {pointerDown() ? "pointer down seen" : "no pointer yet"}
            </text>
          </view>
        </view>

        <view style="padding: 14px; gap: 10px; background: #1e293b; border: 1px solid #334155; border-radius: 12px">
          <text style="font-size: 13px; font-weight: bold; color: #94a3b8">Input and events</text>
          <input
            value={draft()}
            placeholder="Type and press Enter"
            onInput={(value) => draft.set(value)}
            onSubmit={(value) => submitted.set(value)}
            onPointerDown={() => pointerDown.set(true)}
            onKeyDown={(key) => {
              if (key === "Escape") draft.set("");
            }}
            style="padding: 8px 10px; border-radius: 8px; background: #0f172a; border: 1px solid #475569; color: #e2e8f0; outline: 1px solid #38bdf8; transition: 150ms ease-out"
          />
          <input
            value="Read only"
            placeholder="Disabled input"
            style="padding: 8px 10px; border-radius: 8px; background: #111827; border: 1px solid #334155; color: #64748b; disabled: true"
          />
          <Show
            when={submitted().length > 0}
            fallback={<text style="font-size: 12px; color: #64748b">Submit a value to echo it here.</text>}
          >
            <view style="padding: 8px 10px; border-radius: 8px; background: #052e16; border-left: 3px solid #10b981">
              <text style="font-size: 12px; color: #86efac">Submitted: {submitted()}</text>
            </view>
          </Show>
        </view>
      </view>
    </view>
  );
}
