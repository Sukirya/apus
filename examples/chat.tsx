import { For, Show, signal, streamSSE } from "@apus/runtime";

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

const QUICK_PROMPTS = [
  "流式演示",
  "性能指标",
  "布局能力",
  "快捷键说明",
];

const LLM_CONFIG = (globalThis as Record<string, unknown>).__APUS_LLM__ as
  | { url: string; model: string; apiKey?: string }
  | undefined;

export default function ChatApp() {
  let nextId = 4;
  let streamTimer: number | null = null;
  let activeSSE: { close(): void } | null = null;
  const draft = signal("");
  const streaming = signal(false);
  const messages = signal<Message[]>([
    {
      id: 1,
      role: "assistant",
      text: "你好！这是基于 Apus CPU 优先软光栅 + QuickJS-NG 的原生聊天应用，支持零拷贝 BGRA、脏矩形局刷、异步 fetch/SSE 流式输出与多行输入。",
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
      text: "点击下方快捷词体验异步流式输出，或在输入框按 Shift+Enter 换行、Enter 发送！",
    },
  ]);

  const stopStream = () => {
    if (streamTimer !== null) {
      clearInterval(streamTimer);
      streamTimer = null;
    }
    if (activeSSE !== null) {
      activeSSE.close();
      activeSSE = null;
    }
    streaming.set(false);
  };

  const streamReply = (prompt: string) => {
    stopStream();
    const replyId = nextId++;

    if (LLM_CONFIG?.url) {
      let acc = "";
      messages.update((list) => [...list, { id: replyId, role: "assistant", text: "▍" }]);
      streaming.set(true);
      const headers: Record<string, string> = { "Content-Type": "application/json" };
      if (LLM_CONFIG.apiKey) {
        headers.Authorization = `Bearer ${LLM_CONFIG.apiKey}`;
      }
      activeSSE = streamSSE(LLM_CONFIG.url, {
        method: "POST",
        headers,
        body: JSON.stringify({
          model: LLM_CONFIG.model,
          stream: true,
          messages: [{ role: "user", content: prompt }],
        }),
        onData: (data: string) => {
          if (data === "[DONE]") {
            stopStream();
            return;
          }
          try {
            const parsed = JSON.parse(data);
            const delta = parsed?.choices?.[0]?.delta?.content ?? parsed?.message?.content ?? "";
            if (delta) {
              acc += delta;
              messages.update((list) =>
                list.map((m) => (m.id === replyId ? { ...m, text: acc + "▍" } : m))
              );
            }
          } catch {
            acc += data;
            messages.update((list) =>
              list.map((m) => (m.id === replyId ? { ...m, text: acc + "▍" } : m))
            );
          }
        },
        onDone: () => {
          messages.update((list) =>
            list.map((m) => (m.id === replyId ? { ...m, text: acc || "(空回复)" } : m))
          );
          stopStream();
        },
        onError: (err: Error) => {
          messages.update((list) =>
            list.map((m) => (m.id === replyId ? { ...m, text: `请求失败：${err.message}` } : m))
          );
          stopStream();
        },
      });
      return;
    }

    const full =
      prompt === "性能指标"
        ? "Apus 软光栅实测：零拷贝 BGRA 上屏 + 脏矩形局部重绘 + 布局缓存，默认 Release 约 2.36 MB，空转 0 帧。"
        : prompt === "布局能力"
          ? "已支持 flex-direction、flex-wrap、min/max 约束、百分比宽高、绝对定位覆盖层、scroll-stick 自动滚底与滚动条。"
          : `已收到「${prompt}」：支持原生 fetch / streamSSE（OpenAI/Ollama 兼容）与本地流式渲染，主线程零阻塞。`;
    const chars = Array.from(full);
    let idx = 0;

    messages.update((list) => [...list, { id: replyId, role: "assistant", text: "▍" }]);
    streaming.set(true);

    streamTimer = setInterval(() => {
      idx = Math.min(idx + 3, chars.length);
      const done = idx >= chars.length;
      const chunk = chars.slice(0, idx).join("") + (done ? "" : "▍");
      messages.update((list) =>
        list.map((m) => (m.id === replyId ? { ...m, text: chunk } : m))
      );
      if (done) {
        stopStream();
      }
    }, 28);
  };

  const sendText = (raw: string) => {
    const text = raw.trim();
    if (!text) return;
    const userMsg: Message = { id: nextId++, role: "user", text };
    messages.update((list) => [...list, userMsg]);
    draft.set("");
    streamReply(text);
  };

  return (
    <view style="padding: 16px; gap: 10px; background: #0f172a">
      <view style="flex-direction: row; align-items: center; justify-content: space-between; padding: 12px 16px; background: #1e293b; border: 1px solid #334155; border-radius: 12px; box-shadow: 0px 4px 14px #00000044">
        <view style="flex-direction: row; align-items: center; gap: 10px">
          <img src={BOT_AVATAR} style="width: 28px; height: 28px; border-radius: 14px" />
          <text style="font-size: 18px; font-weight: bold; color: #f8fafc">Apus Chat</text>
        </view>
        <view style="padding: 4px 10px; background: linear-gradient(90deg, #10b981, #06b6d4); border-radius: 8px">
          <text style="font-size: 12px; font-weight: bold; color: #052e16">
            {streaming() ? "Streaming..." : "CPU-First · Native"}
          </text>
        </view>
      </view>

      <view style="flex-grow: 1; overflow: scroll; scroll-stick: bottom; padding: 12px 16px 12px 12px; background: #1e293b; border: 1px solid #334155; border-radius: 12px">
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
                    ? "max-width: 82%; gap: 6px; padding: 10px 14px; background: linear-gradient(135deg, #2563eb, #7c3aed); border-radius: 12px; box-shadow: 0px 4px 12px #00000040"
                    : "flex-grow: 1; max-width: 88%; gap: 6px; padding: 10px 14px; background: #334155; border: 1px solid #475569; border-radius: 12px"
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

      <view style="flex-direction: row; flex-wrap: wrap; gap: 8px">
        {QUICK_PROMPTS.map((p) => (
          <view
            style="padding: 5px 12px; background: #1e293b; hover-background: #334155; border: 1px solid #334155; border-radius: 14px; cursor: pointer; transition: 140ms ease-out"
            onClick={() => sendText(p)}
          >
            <text style="font-size: 12px; color: #cbd5e1">{p}</text>
          </view>
        ))}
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
          onSubmit={() => sendText(draft())}
        />
        <Show when={streaming()}>
          <view
            style="padding: 8px 14px; background: #dc2626; hover-background: #ef4444; transition: 140ms ease-out; border-radius: 8px; cursor: pointer"
            onClick={() => stopStream()}
          >
            <text style="font-size: 14px; font-weight: bold; color: #ffffff">停止</text>
          </view>
        </Show>
        <view
          style="padding: 8px 18px; background: #2563eb; hover-background: #3b82f6; transition: 160ms ease-out; border-radius: 8px; cursor: pointer"
          onClick={() => sendText(draft())}
        >
          <text style="font-size: 14px; font-weight: bold; color: #ffffff">发送</text>
        </view>
      </view>
    </view>
  );
}
