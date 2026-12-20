import { For, Show, signal } from "@apus/runtime";

interface Message {
  id: number;
  role: "user" | "assistant";
  text: string;
  code?: string;
}

const BOT_AVATAR =
  'data:image/svg+xml,<svg viewBox="0 0 32 32"><rect width="32" height="32" rx="16" fill="#0ea5e9"/><circle cx="12" cy="14" r="2.5" fill="#f8fafc"/><circle cx="20" cy="14" r="2.5" fill="#f8fafc"/><path d="M10 21 L16 24 L22 21" fill="none" stroke="#f8fafc" stroke-width="2.2"/></svg>';

const USER_AVATAR =
  'data:image/svg+xml,<svg viewBox="0 0 32 32"><rect width="32" height="32" rx="16" fill="#6366f1"/><circle cx="16" cy="12" r="5" fill="#f8fafc"/><circle cx="16" cy="27" r="9" fill="#e0e7ff"/></svg>';

export default function ChatApp() {
  let nextId = 4;
  const draft = signal("");
  const messages = signal<Message[]>([
    {
      id: 1,
      role: "assistant",
      text: "你好！这是基于 Apus CPU 优先软光栅 + QuickJS-NG 的原生聊天应用，支持 SVG 头像、动画过渡、代码块、多行输入与自动滚底。",
    },
    {
      id: 2,
      role: "assistant",
      text: "下面是一段等宽字体代码示例（可点击选中复制）：",
      code: "const count = signal(0);\nmount(() => <text>{count()}</text>);",
    },
    {
      id: 3,
      role: "user",
      text: "点击下方输入框，Shift+Enter 换行，Enter 发送！",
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
        <view style="flex-direction: row; align-items: center; gap: 10px">
          <img src={BOT_AVATAR} style="width: 28px; height: 28px; border-radius: 14px" />
          <text style="font-size: 18px; font-weight: bold; color: #f8fafc">Apus Chat</text>
        </view>
        <view style="padding: 4px 10px; background: linear-gradient(90deg, #10b981, #06b6d4); border-radius: 8px">
          <text style="font-size: 12px; font-weight: bold; color: #052e16">CPU-First · Native</text>
        </view>
      </view>

      <view style="flex-grow: 1; overflow: scroll; scroll-stick: bottom; padding: 12px; background: #1e293b; border: 1px solid #334155; border-radius: 12px">
        <For each={messages()} key={(m: Message) => m.id} style="gap: 10px">
          {(msg) => (
            <view style="flex-direction: row; align-items: flex-start; gap: 10px">
              <img
                src={msg().role === "user" ? USER_AVATAR : BOT_AVATAR}
                style="width: 30px; height: 30px; border-radius: 15px; flex-shrink: 0"
              />
              <view
                style={
                  msg().role === "user"
                    ? "flex-grow: 1; gap: 6px; padding: 10px 14px; background: linear-gradient(135deg, #2563eb, #7c3aed); border-radius: 12px; box-shadow: 0px 4px 12px #00000040"
                    : "flex-grow: 1; gap: 6px; padding: 10px 14px; background: #334155; border: 1px solid #475569; border-radius: 12px"
                }
              >
                <text style="font-size: 14px; color: #f8fafc; user-select: text">{msg().text}</text>
                <Show when={Boolean(msg().code)}>
                  <view style="padding: 8px 10px; background: #0f172a; border: 1px solid #1e293b; border-radius: 8px">
                    <text style="font-size: 13px; font-family: monospace; color: #38bdf8; user-select: text">
                      {msg().code ?? ""}
                    </text>
                  </view>
                </Show>
              </view>
            </view>
          )}
        </For>
      </view>

      <Show when={draft().length > 0}>
        <text style="font-size: 12px; color: #94a3b8; opacity: 0.9">
          正在输入（{draft().length} 字）· Enter 发送 · Shift+Enter 换行
        </text>
      </Show>

      <view style="flex-direction: row; align-items: center; gap: 10px; padding: 10px 12px; background: #1e293b; border: 1px solid #334155; border-radius: 12px; box-shadow: 0px 4px 14px #00000044">
        <input
          multiline
          value={draft()}
          placeholder="输入消息，Shift+Enter 换行，Enter 发送..."
          style="flex-grow: 1; padding: 8px 12px; background: #0f172a; border: 1px solid #334155; border-radius: 8px; font-size: 14px; color: #f8fafc"
          onInput={(val: string) => draft.set(val)}
          onSubmit={() => send()}
        />
        <view
          style="padding: 8px 18px; background: #2563eb; hover-background: #3b82f6; transition: 160ms ease-out; border-radius: 8px; cursor: pointer"
          onClick={() => send()}
        >
          <text style="font-size: 14px; font-weight: bold; color: #ffffff">发送</text>
        </view>
      </view>
    </view>
  );
}
