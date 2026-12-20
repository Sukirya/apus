import { For, Show, copyText, memo, signal, streamSSE } from "@apus/runtime";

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

interface Palette {
  page: string;
  sidebar: string;
  panel: string;
  line: string;
  text: string;
  muted: string;
  faint: string;
  bubble: string;
  bubbleLine: string;
  codeBg: string;
  codeHead: string;
  codeText: string;
  hover: string;
  chip: string;
  chipHover: string;
  accent: string;
  accentHover: string;
  inputBg: string;
  inputLine: string;
  sendIdle: string;
  sendIdleIcon: string;
}

const DARK: Palette = {
  page: "#0f1115",
  sidebar: "#0b0d11",
  panel: "#0f1115",
  line: "#1e232b",
  text: "#d9e0ea",
  muted: "#8b95a5",
  faint: "#667081",
  bubble: "#1a1f28",
  bubbleLine: "#262c37",
  codeBg: "#0b0e13",
  codeHead: "#12161c",
  codeText: "#b9c6d8",
  hover: "#1a1f27",
  chip: "#171b22",
  chipHover: "#1e232c",
  accent: "#3b6fe0",
  accentHover: "#4a7cf0",
  inputBg: "#171b22",
  inputLine: "#262c37",
  sendIdle: "#1b2029",
  sendIdleIcon: "#5b6472",
};

const LIGHT: Palette = {
  page: "#f8f9fb",
  sidebar: "#f1f3f6",
  panel: "#ffffff",
  line: "#e2e6ec",
  text: "#1c222b",
  muted: "#667085",
  faint: "#8b93a1",
  bubble: "#eef1f6",
  bubbleLine: "#e1e5ec",
  codeBg: "#f7f8fa",
  codeHead: "#eef1f5",
  codeText: "#2b3442",
  hover: "#e8ecf2",
  chip: "#eceff4",
  chipHover: "#e2e7ee",
  accent: "#2f6fed",
  accentHover: "#1f5ddc",
  inputBg: "#ffffff",
  inputLine: "#d7dce4",
  sendIdle: "#e8ecf2",
  sendIdleIcon: "#8b93a1",
};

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
  'import { For, Show, signal } from "@apus/runtime";\n\nexport default function List() {\n  const items = signal(["alpha", "beta"]);\n  return (\n    <view style="gap: 8px">\n      <For each={items()}>{(item) => <text>{item()}</text>}</For>\n    </view>\n  );\n}';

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

function CopyButton(props: {
  active: () => boolean;
  label: string;
  theme: () => Palette;
  onCopy: () => void;
}) {
  return (
    <view
      style={`flex-direction: row; align-items: center; gap: 5px; padding: 3px 7px; border-radius: 6px; cursor: pointer; hover-background: ${props.theme().hover}`}
      onClick={props.onCopy}
    >
      <img
        src={props.active() ? ICON_CHECK : ICON_COPY}
        style="width: 12px; height: 12px"
      />
      <text style={`font-size: 11px; color: ${props.active() ? props.theme().accent : props.theme().muted}`}>
        {props.active() ? "已复制" : props.label}
      </text>
    </view>
  );
}

function MessageRow(props: {
  msg: () => Message;
  theme: () => Palette;
  copiedKey: () => string;
  onCopy: (key: string, text: string) => void;
}) {
  const isUser = () => props.msg().role === "user";
  const key = () => `msg-${props.msg().id}`;
  return (
    <view style="flex-direction: column; gap: 7px">
      <view
        style={`flex-direction: row; align-items: center; gap: 8px; justify-content: ${isUser() ? "flex-end" : "flex-start"}`}
      >
        <Show when={!isUser()}>
          <text style={`font-size: 12px; font-weight: bold; color: ${props.theme().text}`}>Apus</text>
        </Show>
        <text style={`font-size: 11px; color: ${props.theme().faint}`}>{props.msg().time}</text>
        <Show when={isUser()}>
          <text style={`font-size: 12px; font-weight: bold; color: ${props.theme().text}`}>你</text>
        </Show>
        <Show when={!isUser()}>
          <CopyButton
            active={() => props.copiedKey() === key()}
            label="复制"
            theme={props.theme}
            onCopy={() => props.onCopy(key(), props.msg().text)}
          />
        </Show>
      </view>

      <Show when={isUser()}>
        <view style="flex-direction: row; justify-content: flex-end">
          <view
            style={`max-width: 78%; padding: 10px 14px; background: ${props.theme().bubble}; border: 1px solid ${props.theme().bubbleLine}; border-radius: 10px`}
          >
            <text style={`font-size: 14px; color: ${props.theme().text}; user-select: text`}>
              {props.msg().text}
            </text>
          </view>
        </view>
      </Show>

      <Show when={!isUser()}>
        <view
          style={`padding: 0px 8px 0px 0px; font-size: 14px; color: ${props.theme().text}; user-select: text`}
        >
          <text style={`font-size: 14px; color: ${props.theme().text}; user-select: text`}>
            {props.msg().text}
          </text>
          <Show when={Boolean(props.msg().code)}>
            <view
              style={`margin: 10px 0px 2px 0px; background: ${props.theme().codeBg}; border: 1px solid ${props.theme().line}; border-radius: 10px; overflow: hidden`}
            >
              <view
                style={`flex-direction: row; align-items: center; justify-content: space-between; padding: 7px 12px; background: ${props.theme().codeHead}`}
              >
                <text style={`font-size: 11px; color: ${props.theme().muted}`}>
                  {props.msg().lang ?? "tsx"}
                </text>
                <CopyButton
                  active={() => props.copiedKey() === `code-${props.msg().id}`}
                  label="复制代码"
                  theme={props.theme}
                  onCopy={() => props.onCopy(`code-${props.msg().id}`, props.msg().code ?? "")}
                />
              </view>
              <view style="padding: 12px">
                <text
                  style={`font-size: 12.5px; font-family: monospace; color: ${props.theme().codeText}; user-select: text`}
                >
                  {props.msg().code ?? ""}
                </text>
              </view>
            </view>
          </Show>
        </view>
      </Show>
    </view>
  );
}

function SessionRow(props: {
  session: () => Session;
  activeId: () => number;
  theme: () => Palette;
  onSelect: (id: number) => void;
}) {
  const active = () => props.session().id === props.activeId();
  return (
    <view
      style={`flex-direction: row; align-items: center; gap: 8px; padding: 8px 10px; background: ${active() ? props.theme().hover : "#00000000"}; border-left: 2px solid ${active() ? props.theme().accent : "#00000000"}; border-radius: 6px; cursor: pointer`}
      onClick={() => props.onSelect(props.session().id)}
    >
      <text
        style={`flex-grow: 1; font-size: 13px; color: ${active() ? props.theme().text : props.theme().muted}`}
      >
        {props.session().title}
      </text>
      <text style={`font-size: 10px; color: ${props.theme().faint}`}>{props.session().time}</text>
    </view>
  );
}

export default function ChatApp() {
  let nextId = 100;
  let streamTimer: number | null = null;
  let activeSSE: { close(): void } | null = null;
  let activeReply: { sessionId: number; messageId: number } | null = null;
  let copyTimer: number | null = null;

  const dark = signal(true);
  const theme = memo<Palette>(() => (dark() ? DARK : LIGHT));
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
  const activeId = signal(1);
  const activeSession = memo<Session>(() => {
    const list = sessions();
    return list.find((s) => s.id === activeId()) ?? list[0];
  });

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
        text: "这一轮补齐了输入框定位光标、上下行切换、内部滚动、可拖拽滚动条、拖拽选择文字，以及单边边框。示例也按桌面客户端重做了。",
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
    stopStream();
    const id = nextId++;
    sessions.update((list) => [{ id, title: "新对话", time: clock(), messages: [] }, ...list]);
    activeId.set(id);
    draft.set("");
  };

  const selectSession = (id: number) => {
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
    <view style={`flex-direction: row; background: ${theme().page}`}>
      <view
        style={`width: 240px; flex-shrink: 0; padding: 12px 10px; gap: 10px; background: ${theme().sidebar}; border-right: 1px solid ${theme().line}`}
      >
        <view style="flex-direction: row; align-items: center; gap: 9px; padding: 4px 6px 10px 6px">
          <view
            style={`width: 24px; height: 24px; align-items: center; justify-content: center; background: ${theme().accent}; border-radius: 7px`}
          >
            <img src={ICON_MARK} style="width: 15px; height: 15px" />
          </view>
          <text style={`font-size: 14px; font-weight: bold; color: ${theme().text}`}>Apus</text>
        </view>

        <view
          style={`flex-direction: row; align-items: center; gap: 7px; padding: 8px 10px; border-radius: 7px; cursor: pointer; hover-background: ${theme().hover}`}
          onClick={newSession}
        >
          <img src={ICON_PLUS} style="width: 14px; height: 14px" />
          <text style={`font-size: 13px; color: ${theme().text}`}>新对话</text>
        </view>

        <text style={`padding: 8px 8px 2px 8px; font-size: 11px; color: ${theme().faint}`}>
          最近
        </text>
        <view style="flex-grow: 1; overflow: scroll; gap: 2px">
          <For each={sessions()} key={(s: Session) => s.id}>
            {(session) => (
              <SessionRow
                session={session}
                activeId={activeId}
                theme={theme}
                onSelect={selectSession}
              />
            )}
          </For>
        </view>

        <text style={`padding: 8px; font-size: 11px; color: ${theme().faint}`}>
          本地运行 · 无需联网
        </text>
      </view>

      <view style="flex-grow: 1; flex-direction: column">
        <view
          style={`flex-shrink: 0; flex-direction: row; align-items: center; justify-content: space-between; padding: 12px 20px; background: ${theme().panel}; border-bottom: 1px solid ${theme().line}`}
        >
          <view style="flex-direction: column; gap: 2px">
            <text style={`font-size: 14px; font-weight: bold; color: ${theme().text}`}>
              {activeSession().title}
            </text>
            <text style={`font-size: 11px; color: ${theme().faint}`}>
              {streaming() ? "正在生成回复…" : "本地模型已就绪"}
            </text>
          </view>
          <view
            style={`width: 30px; height: 30px; align-items: center; justify-content: center; border-radius: 7px; cursor: pointer; hover-background: ${theme().hover}`}
            onClick={() => dark.update((v) => !v)}
          >
            <img src={dark() ? ICON_SUN : ICON_MOON} style="width: 15px; height: 15px" />
          </view>
        </view>

        <view
          autoScroll
          style={`flex-grow: 1; overflow: scroll; align-items: center; background: ${theme().panel}`}
        >
          <view style="width: 100%; max-width: 760px; padding: 22px 24px 26px 24px; gap: 22px">
            <Show when={activeSession().messages.length === 0}>
              <view style="align-items: center; gap: 8px; padding: 56px 16px">
                <text style={`font-size: 18px; font-weight: bold; color: ${theme().text}`}>
                  开始一段新的对话
                </text>
                <text style={`font-size: 13px; color: ${theme().muted}; text-align: center`}>
                  提问、写代码，或从下面的建议开始。
                </text>
              </view>
            </Show>
            <For each={activeSession().messages} key={(m: Message) => m.id}>
              {(msg) => (
                <MessageRow msg={msg} theme={theme} copiedKey={copiedKey} onCopy={copy} />
              )}
            </For>
          </view>
        </view>

        <view
          style={`flex-shrink: 0; flex-direction: column; align-items: center; gap: 9px; padding: 12px 24px 14px 24px; background: ${theme().panel}; border-top: 1px solid ${theme().line}`}
        >
          <view style="width: 100%; max-width: 760px; gap: 9px">
            <Show when={activeSession().messages.length <= 1}>
              <view style="flex-direction: row; flex-wrap: wrap; gap: 8px">
                {SUGGESTIONS.map((p) => (
                  <view
                    style={`padding: 6px 11px; background: ${theme().chip}; border-radius: 999px; cursor: pointer; hover-background: ${theme().chipHover}; transition: 140ms ease-out`}
                    onClick={() => sendText(p)}
                  >
                    <text style={`font-size: 12px; color: ${theme().muted}`}>{p}</text>
                  </view>
                ))}
              </view>
            </Show>

            <view style="flex-direction: row; align-items: flex-end; gap: 8px">
              <input
                multiline
                value={draft()}
                placeholder="给 Apus 发送消息…"
                style={`flex-grow: 1; padding: 10px 12px; background: ${theme().inputBg}; border: 1px solid ${theme().inputLine}; border-radius: 10px; font-size: 14px; color: ${theme().text}`}
                onInput={(val: string) => draft.set(val)}
                onSubmit={() => sendText(draft())}
              />
              <Show when={streaming()}>
                <view
                  style={`width: 38px; height: 38px; align-items: center; justify-content: center; background: ${theme().chip}; border-radius: 9px; cursor: pointer; hover-background: ${theme().chipHover}`}
                  onClick={stopStream}
                >
                  <img src={ICON_STOP} style="width: 16px; height: 16px" />
                </view>
              </Show>
              <Show when={!streaming()}>
                <view
                  style={`width: 38px; height: 38px; align-items: center; justify-content: center; border-radius: 9px; cursor: pointer; transition: 140ms ease-out; background: ${draft().trim().length > 0 ? theme().accent : theme().sendIdle}; hover-background: ${draft().trim().length > 0 ? theme().accentHover : theme().sendIdle}`}
                  onClick={() => sendText(draft())}
                >
                  <img
                    src={ICON_SEND}
                    style={`width: 16px; height: 16px; opacity: ${draft().trim().length > 0 ? "1" : "0.5"}`}
                  />
                </view>
              </Show>
            </view>

            <view style="flex-direction: row; align-items: center; justify-content: space-between">
              <text style={`font-size: 11px; color: ${theme().faint}`}>
                Enter 发送 · Shift+Enter 换行
              </text>
              <Show when={draft().length > 0}>
                <text style={`font-size: 11px; color: ${theme().faint}`}>
                  {`${Array.from(draft()).length} 字`}
                </text>
              </Show>
            </view>
          </view>
        </view>
      </view>
    </view>
  );
}
