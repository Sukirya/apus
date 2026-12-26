import { Button } from "@apus/base/button";
import { For, Image, Input, ScrollView, Text, View, copyText, defineTheme, memo, signal, streamSSE } from "@apus/runtime";

interface Message {
  id: number;
  role: "user" | "assistant";
  text: string;
  time: string;
  code?: string;
  lang?: string;
}

interface Session {
  id: number;
  title: string;
  time: string;
  messages: Message[];
}

const DARK = defineTheme({
  page: "#0f1115",
  sidebar: "#0b0d11",
  panel: "#0f1115",
  line: "#1e232b",
  fg: "#d9e0ea",
  muted: "#8b95a5",
  faint: "#667081",
  bubble: "#1a1f28",
  "bubble-line": "#262c37",
  "code-bg": "#0b0e13",
  "code-head": "#12161c",
  "code-fg": "#b9c6d8",
  hover: "#1a1f27",
  chip: "#171b22",
  "chip-hover": "#1e232c",
  accent: "#3b6fe0",
  "accent-hover": "#4a7cf0",
  "input-bg": "#171b22",
  "input-line": "#262c37",
  "send-idle": "#1b2029",
});

const LIGHT = defineTheme({
  page: "#f8f9fb",
  sidebar: "#f1f3f6",
  panel: "#ffffff",
  line: "#e2e6ec",
  fg: "#1c222b",
  muted: "#667085",
  faint: "#8b93a1",
  bubble: "#eef1f6",
  "bubble-line": "#e1e5ec",
  "code-bg": "#f7f8fa",
  "code-head": "#eef1f5",
  "code-fg": "#2b3442",
  hover: "#e8ecf2",
  chip: "#eceff4",
  "chip-hover": "#e2e7ee",
  accent: "#2f6fed",
  "accent-hover": "#1f5ddc",
  "input-bg": "#ffffff",
  "input-line": "#d7dce4",
  "send-idle": "#e8ecf2",
});

function svg(body: string): string {
  return `data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="%238b95a5" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
}

const ICON_PLUS = svg('<path d="M8 3V13M3 8H13"/>');
const ICON_SEND = svg('<path d="M8 13V3M4 7L8 3L12 7" stroke="%23ffffff"/>');
const ICON_STOP = svg('<rect x="5" y="5" width="6" height="6" rx="1.2" fill="%23d9e0ea" stroke="none"/>');
const ICON_COPY = svg('<rect x="5" y="5" width="8" height="8" rx="1.5"/><path d="M3 11V4.2C3 3.5 3.5 3 4.2 3H11"/>');
const ICON_CHECK = svg('<path d="M3 8.5L6.5 12L13 4.5" stroke="%236fae8f"/>');
const ICON_SUN = svg('<circle cx="8" cy="8" r="3"/><path d="M8 1.5V3M8 13V14.5M1.5 8H3M13 8H14.5M3.4 3.4L4.5 4.5M11.5 11.5L12.6 12.6M12.6 3.4L11.5 4.5M4.5 11.5L3.4 12.6"/>');
const ICON_MOON = svg('<path d="M8 1.5C4.4 1.5 1.5 4.4 1.5 8C1.5 11.6 4.4 14.5 8 14.5C5.5 12.4 5.5 3.6 8 1.5Z"/>');
const ICON_MARK = svg('<path d="M8 2.5L13.5 13H2.5Z" stroke="%23ffffff"/><path d="M5.5 9.5H10.5" stroke="%23ffffff"/>');

const SUGGESTIONS = ["解释脏矩形重绘", "写一个 TSX 组件", "总结这次改动"];

const CODE_DIRTY =
  'const dirty = diff_display_list(prev, next, viewport);\nif (dirty.kind !== "none") {\n  renderer.submit_clipped(surface, next, dirty.rect);\n  present_bgra_rect(surface, dirty.rect);\n}';

const CODE_COMPONENT =
  'import { For, Text, View, signal } from "@apus/runtime";\n\nexport default function List() {\n  const items = signal(["alpha", "beta"]);\n  return (\n    <View class="gap-2">\n      <For each={items()}>{(item) => <Text>{item()}</Text>}</For>\n    </View>\n  );\n}';

const LLM_CONFIG = (globalThis as Record<string, unknown>).__APUS_LLM__ as
  | { url: string; model: string; apiKey?: string }
  | undefined;

function clock(): string {
  const d = new Date();
  const h = String(d.getHours()).padStart(2, "0");
  const m = String(d.getMinutes()).padStart(2, "0");
  return `${h}:${m}`;
}

function shortTitle(text: string): string {
  const chars = Array.from(text.trim());
  return chars.length > 14 ? `${chars.slice(0, 14).join("")}…` : chars.join("");
}

function CopyButton({ active, label, onCopy }: { active: boolean; label: string; onCopy: () => void }) {
  return (
    <View
      data-active={active}
      class="group flex-row items-center gap-[5px] px-[7px] py-[3px] rounded-md cursor-pointer hover:bg-hover"
      onClick={onCopy}
    >
      <Image src={active ? ICON_CHECK : ICON_COPY} class="size-3" />
      <Text class="text-[11px] text-muted group-data-[active]:text-accent">
        {active ? "已复制" : label}
      </Text>
    </View>
  );
}

function MessageRow({
  msg,
  copiedKey,
  onCopy,
}: {
  msg: Message;
  copiedKey: string;
  onCopy: (key: string, text: string) => void;
}) {
  const isUser = () => msg.role === "user";
  const key = () => `msg-${msg.id}`;
  return (
    <View class="flex-col gap-[7px]">
      <View
        data-user={isUser()}
        class="flex-row items-center gap-2 justify-start data-[user]:justify-end"
      >
        {!isUser() && <Text class="text-xs font-bold text-fg">Apus</Text>}
        <Text class="text-[11px] text-faint">{msg.time}</Text>
        {isUser() && <Text class="text-xs font-bold text-fg">你</Text>}
        {!isUser() && (
          <CopyButton
            active={copiedKey === key()}
            label="复制"
            onCopy={() => onCopy(key(), msg.text)}
          />
        )}
      </View>

      {isUser() ? (
        <View class="flex-row justify-end">
          <View class="max-w-[78%] px-3.5 py-2.5 bg-bubble border border-bubble-line rounded-[10px]">
            <Text class="text-sm text-fg select-text">{msg.text}</Text>
          </View>
        </View>
      ) : (
        <View class="pr-2">
          <Text class="text-sm text-fg select-text">{msg.text}</Text>
          {Boolean(msg.code) && (
            <View class="mt-2.5 mb-0.5 bg-code-bg border border-line rounded-[10px] overflow-hidden">
              <View class="flex-row items-center justify-between px-3 py-[7px] bg-code-head">
                <Text class="text-[11px] text-muted">{msg.lang ?? "tsx"}</Text>
                <CopyButton
                  active={copiedKey === `code-${msg.id}`}
                  label="复制代码"
                  onCopy={() => onCopy(`code-${msg.id}`, msg.code ?? "")}
                />
              </View>
              <View class="p-3">
                <Text class="text-[12.5px] font-mono text-code-fg select-text">
                  {msg.code ?? ""}
                </Text>
              </View>
            </View>
          )}
        </View>
      )}
    </View>
  );
}

function SessionRow({
  session,
  active,
  onSelect,
}: {
  session: Session;
  active: boolean;
  onSelect: () => void;
}) {
  return (
    <View
      data-active={active}
      class="group flex-row items-center gap-2 px-2.5 py-2 rounded-md border-l-2 border-l-transparent cursor-pointer hover:bg-hover data-[active]:bg-hover data-[active]:border-l-accent"
      onClick={onSelect}
    >
      <Text class="flex-1 text-[13px] text-muted group-data-[active]:text-fg">
        {session.title}
      </Text>
      <Text class="text-[10px] text-faint">{session.time}</Text>
    </View>
  );
}

function SessionToggle(props: { label: string; onPress: () => void }) {
  return (
    <Button class="md:hidden p-2 rounded-lg bg-hover focus-visible:outline-2 focus-visible:outline-accent" onPress={props.onPress}>
      <Text class="text-xs text-fg">{props.label}</Text>
    </Button>
  );
}

export default function ChatApp() {
  let nextId = 100;
  let streamTimer: number | null = null;
  let activeSSE: { close(): void } | null = null;
  let activeReply: { sessionId: number; messageId: number } | null = null;
  let copyTimer: number | null = null;

  const dark = signal(true);
  const draft = signal("");
  const streaming = signal(false);
  const copiedKey = signal("");
  const sessions = signal<Session[]>([
    {
      id: 1,
      title: "脏矩形渲染",
      time: "14:32",
      messages: [
        {
          id: 1,
          role: "assistant",
          time: "14:30",
          text: "下午好。我可以帮你梳理 Apus 的渲染管线、排查布局问题，或直接写一段 TSX。",
        },
        {
          id: 2,
          role: "user",
          time: "14:31",
          text: "脏矩形是怎么判断的？",
        },
        {
          id: 3,
          role: "assistant",
          time: "14:32",
          text: "每帧先把新的展示列表和上一帧逐条比较，只保留变化的矩形。合并后的面积超过视口 65% 时退回全量重绘，避免一个大矩形反而更慢。",
          code: CODE_DIRTY,
          lang: "tsx",
        },
      ],
    },
    {
      id: 2,
      title: "界面层次原则",
      time: "11:07",
      messages: [
        { id: 4, role: "user", time: "11:05", text: "这套界面的层次原则是什么？" },
        {
          id: 5,
          role: "assistant",
          time: "11:07",
          text: "用三种中性底色区分层级：页面、侧栏、内容卡片。分隔只用 1px 细线，去掉描边和阴影的堆叠，让内容本身成为视觉重心。",
        },
      ],
    },
    {
      id: 3,
      title: "写一个虚拟列表",
      time: "昨天",
      messages: [
        { id: 6, role: "user", time: "昨天", text: "写一个虚拟列表的思路。" },
        {
          id: 7,
          role: "assistant",
          time: "昨天",
          text: "只渲染可视区内的条目，用滚动偏移映射到数据下标，再把占位高度撑住滚动条。关键是保持 key 稳定，避免重排时重建节点。",
        },
      ],
    },
  ]);
  const showSessions = signal(false);
  const activeId = signal(1);
  const activeSession = memo<Session>(() => {
    const list = sessions();
    return list.find((s) => s.id === activeId()) ?? list[0];
  });
  const canSend = memo(() => draft().trim().length > 0);

  const updateMessages = (sessionId: number, fn: (list: Message[]) => Message[]) => {
    sessions.update((list) =>
      list.map((s) => (s.id === sessionId ? { ...s, messages: fn(s.messages) } : s))
    );
  };

  const updateMessage = (sessionId: number, messageId: number, fn: (m: Message) => Message) => {
    updateMessages(sessionId, (list) => list.map((m) => (m.id === messageId ? fn(m) : m)));
  };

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
    const reply = activeReply;
    activeReply = null;
    if (reply) {
      updateMessage(reply.sessionId, reply.messageId, (m) => ({
        ...m,
        text: m.text.endsWith("▍") ? m.text.slice(0, -1) : m.text,
      }));
    }
  };

  const demoReply = (prompt: string): { text: string; code?: string; lang?: string } => {
    if (prompt.includes("脏矩形")) {
      return {
        text: "脏矩形的核心是只重绘变化区域。先对两帧的展示列表做逐条 diff，得到矩形后与视口求交，再交给栅格器只扫这些行。",
        code: CODE_DIRTY,
        lang: "tsx",
      };
    }
    if (prompt.includes("TSX") || prompt.includes("组件")) {
      return {
        text: "下面是一个最小的 TSX 组件：signal 持有列表，For 按 key 增量更新，只有变化的文本节点会重绘。",
        code: CODE_COMPONENT,
        lang: "tsx",
      };
    }
    if (prompt.includes("总结")) {
      return {
        text: "这一轮完成了前端语法重构：PascalCase 原语、编译期 Tailwind 子集、语义主题 token、原生交互态与编译期 props 响应式。",
      };
    }
    return {
      text: `收到「${prompt}」。这是本地示例回复；配置 __APUS_LLM__ 后会走真实的 fetch / SSE 流式输出。`,
    };
  };

  const streamReply = (sessionId: number, prompt: string) => {
    const replyId = nextId++;
    const replyTime = clock();
    updateMessages(sessionId, (list) => [
      ...list,
      { id: replyId, role: "assistant", text: "▍", time: replyTime },
    ]);
    streaming.set(true);
    activeReply = { sessionId, messageId: replyId };

    if (LLM_CONFIG?.url) {
      let acc = "";
      const history = activeSession()
        .messages.filter((m) => m.text && m.text !== "▍")
        .map((m) => ({ role: m.role, content: m.text }));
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
          messages: [...history, { role: "user", content: prompt }],
        }),
        onData: (data: string) => {
          if (data === "[DONE]") {
            stopStream();
            return;
          }
          try {
            const parsed = JSON.parse(data);
            const delta =
              parsed?.choices?.[0]?.delta?.content ?? parsed?.message?.content ?? "";
            if (delta) {
              acc += delta;
              updateMessage(sessionId, replyId, (m) => ({ ...m, text: acc + "▍" }));
            }
          } catch {
            acc += data;
            updateMessage(sessionId, replyId, (m) => ({ ...m, text: acc + "▍" }));
          }
        },
        onDone: () => {
          updateMessage(sessionId, replyId, (m) => ({ ...m, text: acc || "（空回复）" }));
          stopStream();
        },
        onError: (err: Error) => {
          updateMessage(sessionId, replyId, (m) => ({ ...m, text: `请求失败：${err.message}` }));
          stopStream();
        },
      });
      return;
    }

    const reply = demoReply(prompt);
    const chars = Array.from(reply.text);
    let idx = 0;
    streamTimer = setInterval(() => {
      idx = Math.min(idx + 3, chars.length);
      const done = idx >= chars.length;
      const chunk = chars.slice(0, idx).join("") + (done ? "" : "▍");
      updateMessage(sessionId, replyId, (m) => ({ ...m, text: chunk }));
      if (done) {
        if (reply.code) {
          updateMessage(sessionId, replyId, (m) => ({
            ...m,
            code: reply.code,
            lang: reply.lang ?? "tsx",
          }));
        }
        stopStream();
      }
    }, 26);
  };

  const sendText = (raw: string) => {
    const text = raw.trim();
    if (!text) return;
    stopStream();
    const sessionId = activeId();
    const userTime = clock();
    sessions.update((list) =>
      list.map((s) =>
        s.id === sessionId
          ? {
              ...s,
              title: s.messages.length <= 1 ? shortTitle(text) : s.title,
              time: userTime,
              messages: [
                ...s.messages,
                { id: nextId++, role: "user", text, time: userTime },
              ],
            }
          : s
      )
    );
    draft.set("");
    streamReply(sessionId, text);
  };

  const newSession = () => {
    showSessions.set(false);
    stopStream();
    const id = nextId++;
    sessions.update((list) => [{ id, title: "新对话", time: clock(), messages: [] }, ...list]);
    activeId.set(id);
    draft.set("");
  };

  const selectSession = (id: number) => {
    showSessions.set(false);
    if (id === activeId()) return;
    stopStream();
    activeId.set(id);
    draft.set("");
  };

  const copy = (key: string, text: string) => {
    copyText(text);
    copiedKey.set(key);
    if (copyTimer !== null) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => copiedKey.set(""), 1500);
  };

  return (
    <View tokens={dark() ? DARK : LIGHT} class="flex-row bg-page">
      <View data-open={showSessions()} class="hidden data-[open]:flex md:flex w-full md:w-[240px] shrink-0 px-2.5 py-3 gap-2.5 bg-sidebar border-r border-r-line">
        <View class="flex-row items-center gap-[9px] pt-1 px-1.5 pb-2.5">
          <View class="size-6 items-center justify-center bg-accent rounded-[7px]">
            <Image src={ICON_MARK} class="size-[15px]" />
          </View>
          <Text class="flex-1 text-sm font-bold text-fg">Apus</Text>
          <SessionToggle label="返回" onPress={() => showSessions.set(false)} />
        </View>

        <View
          class="flex-row items-center gap-[7px] px-2.5 py-2 rounded-[7px] cursor-pointer hover:bg-hover"
          onClick={newSession}
        >
          <Image src={ICON_PLUS} class="size-3.5" />
          <Text class="text-[13px] text-fg">新对话</Text>
        </View>

        <Text class="pt-2 px-2 pb-0.5 text-[11px] text-faint">最近</Text>
        <ScrollView class="flex-1 gap-0.5">
          <For each={sessions()} key={(s: Session) => s.id}>
            {(session) => (
              <SessionRow
                session={session()}
                active={session().id === activeId()}
                onSelect={() => selectSession(session().id)}
              />
            )}
          </For>
        </ScrollView>

        <Text class="p-2 text-[11px] text-faint">本地运行 · 无需联网</Text>
      </View>

      <View data-menu={showSessions()} class="flex-1 flex-col data-[menu]:hidden md:flex">
        <View class="shrink-0 flex-row items-center gap-3 justify-between px-5 py-3 bg-panel border-b border-b-line">
          <SessionToggle label="会话" onPress={() => showSessions.set(true)} />
          <View class="flex-1 flex-col gap-0.5">
            <Text class="text-sm font-bold truncate text-fg">{activeSession().title}</Text>
            <Text class="text-[11px] text-faint">
              {streaming() ? "正在生成回复…" : "本地模型已就绪"}
            </Text>
          </View>
          <View
            class="size-[30px] items-center justify-center rounded-[7px] cursor-pointer hover:bg-hover"
            onClick={() => dark.update((v) => !v)}
          >
            <Image src={dark() ? ICON_SUN : ICON_MOON} class="size-[15px]" />
          </View>
        </View>

        <ScrollView autoScroll class="flex-1 items-center bg-panel">
          <View class="w-full max-w-[760px] pt-[22px] px-6 pb-[26px] gap-[22px]">
            {activeSession().messages.length === 0 && (
              <View class="items-center gap-2 px-4 py-14">
                <Text class="text-lg font-bold text-fg">开始一段新的对话</Text>
                <Text class="text-[13px] text-muted text-center">
                  提问、写代码，或从下面的建议开始。
                </Text>
              </View>
            )}
            <For each={activeSession().messages} key={(m: Message) => m.id}>
              {(msg) => (
                <MessageRow msg={msg()} copiedKey={copiedKey()} onCopy={copy} />
              )}
            </For>
          </View>
        </ScrollView>

        <View class="shrink-0 flex-col items-center gap-[9px] pt-3 px-6 pb-3.5 bg-panel border-t border-t-line">
          <View class="w-full max-w-[760px] gap-[9px]">
            {activeSession().messages.length <= 1 && (
              <View class="flex-row flex-wrap gap-2">
                {SUGGESTIONS.map((p) => (
                  <View
                    class="px-[11px] py-1.5 bg-chip rounded-full cursor-pointer hover:bg-chip-hover transition duration-140 ease-out"
                    onClick={() => sendText(p)}
                  >
                    <Text class="text-xs text-muted">{p}</Text>
                  </View>
                ))}
              </View>
            )}

            <View class="flex-row items-end gap-2">
              <Input
                multiline
                value={draft()}
                placeholder="给 Apus 发送消息…"
                class="flex-1 px-3 py-2.5 bg-input-bg border border-input-line rounded-[10px] text-sm text-fg"
                onInput={(val: string) => draft.set(val)}
                onSubmit={() => sendText(draft())}
              />
              {streaming() ? (
                <View
                  class="size-[38px] items-center justify-center bg-chip rounded-[9px] cursor-pointer hover:bg-chip-hover"
                  onClick={stopStream}
                >
                  <Image src={ICON_STOP} class="size-4" />
                </View>
              ) : (
                <View
                  data-ready={canSend()}
                  class="group size-[38px] items-center justify-center rounded-[9px] cursor-pointer transition duration-140 ease-out bg-send-idle data-[ready]:bg-accent data-[ready]:hover:bg-accent-hover"
                  onClick={() => sendText(draft())}
                >
                  <Image
                    src={ICON_SEND}
                    class="size-4 opacity-50 group-data-[ready]:opacity-100"
                  />
                </View>
              )}
            </View>

            <View class="flex-row items-center justify-between">
              <Text class="text-[11px] text-faint">Enter 发送 · Shift+Enter 换行</Text>
              {draft().length > 0 && (
                <Text class="text-[11px] text-faint">{`${Array.from(draft()).length} 字`}</Text>
              )}
            </View>
          </View>
        </View>
      </View>
    </View>
  );
}
