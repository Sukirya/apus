import { For, Show, signal } from "@apus/runtime";

interface Message {
  id: number;
  role: "user" | "assistant";
  text: string;
}

export default function ChatApp() {
  let nextId = 3;
  const draft = signal("");
  const messages = signal<Message[]>([
    {
      id: 1,
      role: "assistant",
      text: "你好！这是基于 Apus CPU 优先软光栅 + QuickJS-NG 的原生聊天原型，支持中文输入法与极低内存运行。",
    },
    {
      id: 2,
      role: "user",
      text: "点击下方输入框，试试输入中文或英文，按 Enter 或点击发送！",
    },
  ]);

  const send = () => {
    const text = draft().trim();
    if (!text) return;
    const userMsg: Message = { id: nextId++, role: "user", text };
    const replyMsg: Message = {
      id: nextId++,
      role: "assistant",
      text: `已收到（${text.length} 字）：${text}`,
    };
    messages.update((list) => [...list, userMsg, replyMsg]);
    draft.set("");
  };

  return (
    <view style="padding: 16px; gap: 12px; background: #0f172a">
      <view style="flex-direction: row; align-items: center; justify-content: space-between; padding: 12px 16px; background: #1e293b; border: 1px solid #334155; border-radius: 12px; box-shadow: 0px 4px 14px #00000044">
        <text style="font-size: 18px; color: #f8fafc">Apus Chat · Phase 1 原型</text>
        <view style="padding: 4px 10px; background: linear-gradient(90deg, #10b981, #06b6d4); border-radius: 8px">
          <text style="font-size: 12px; color: #052e16">CPU-First · 中文 IME</text>
        </view>
      </view>

      <view style="flex-grow: 1; overflow: scroll; padding: 12px; background: #1e293b; border: 1px solid #334155; border-radius: 12px">
        <For each={messages()} key={(m: Message) => m.id} style="gap: 10px">
          {(msg) => (
            <view
              style={
                msg().role === "user"
                  ? "padding: 10px 14px; background: linear-gradient(135deg, #2563eb, #7c3aed); border-radius: 12px; box-shadow: 0px 4px 12px #00000040"
                  : "padding: 10px 14px; background: #334155; border: 1px solid #475569; border-radius: 12px"
              }
            >
              <text style="font-size: 14px; color: #f8fafc; user-select: text">{msg().text}</text>
            </view>
          )}
        </For>
      </view>

      <Show when={draft().length > 0}>
        <text style="font-size: 12px; color: #94a3b8; opacity: 0.9">
          正在输入（{draft().length} 字）· 按 Enter 发送
        </text>
      </Show>

      <view style="flex-direction: row; align-items: center; gap: 10px; padding: 10px 12px; background: #1e293b; border: 1px solid #334155; border-radius: 12px; box-shadow: 0px 4px 14px #00000044">
        <input
          value={draft()}
          placeholder="输入中文或英文消息，按 Enter 发送..."
          style="flex-grow: 1; padding: 8px 12px; background: #0f172a; border: 1px solid #334155; border-radius: 8px; font-size: 14px; color: #f8fafc"
          onInput={(val: string) => draft.set(val)}
          onSubmit={() => send()}
        />
        <view
          style="padding: 8px 18px; background: linear-gradient(135deg, #2563eb, #4f46e5); hover-background: #3b82f6; border-radius: 8px; cursor: pointer"
          onClick={() => send()}
        >
          <text style="font-size: 14px; color: #ffffff">发送</text>
        </view>
      </view>
    </view>
  );
}
