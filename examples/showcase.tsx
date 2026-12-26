import {
  For,
  Image,
  Input,
  ScrollView,
  Text,
  View,
  createContext,
  defineTheme,
  memo,
  signal,
  useContext,
} from "@apus/runtime";

type Status = "todo" | "progress" | "review" | "done";
type Priority = "P0" | "P1" | "P2";
type Area = "Engine" | "Compiler" | "Renderer" | "Runtime";
type ThemeName = "obsidian" | "paper";

interface Issue {
  id: number;
  key: string;
  title: string;
  summary: string;
  note: string;
  status: Status;
  priority: Priority;
  area: Area;
  assignee: string;
  estimate: string;
  updated: string;
}

const OBSIDIAN = defineTheme({
  page: "#0b0d12",
  sidebar: "#0f1218",
  panel: "#12161f",
  surface: "#171c27",
  "surface-hover": "#1e2534",
  "surface-active": "#242d40",
  line: "#232938",
  "line-strong": "#323b4f",
  fg: "#e8edf5",
  muted: "#94a0b8",
  faint: "#636e85",
  accent: "#3b82f6",
  "accent-hover": "#5294ff",
  "accent-soft": "#172542",
  "accent-fg": "#93c5fd",
  ok: "#22c55e",
  "ok-bg": "#11281d",
  "ok-fg": "#86efac",
  warn: "#f59e0b",
  "warn-bg": "#2b2111",
  "warn-fg": "#fcd34d",
  danger: "#ef4444",
  "danger-bg": "#2c1418",
  "danger-fg": "#fca5a5",
  info: "#38bdf8",
  "info-bg": "#112534",
  "info-fg": "#7dd3fc",
  "input-bg": "#0d1017",
});

const PAPER = defineTheme({
  page: "#f6f7f9",
  sidebar: "#eef0f4",
  panel: "#ffffff",
  surface: "#f8f9fb",
  "surface-hover": "#edf0f5",
  "surface-active": "#e4e9f2",
  line: "#e1e5ed",
  "line-strong": "#cbd2df",
  fg: "#141821",
  muted: "#566074",
  faint: "#8792a6",
  accent: "#2563eb",
  "accent-hover": "#1d4ed8",
  "accent-soft": "#e8f0fe",
  "accent-fg": "#1d4ed8",
  ok: "#16a34a",
  "ok-bg": "#e7f7ed",
  "ok-fg": "#15803d",
  warn: "#d97706",
  "warn-bg": "#fef3dc",
  "warn-fg": "#b45309",
  danger: "#dc2626",
  "danger-bg": "#fde8e8",
  "danger-fg": "#b91c1c",
  info: "#0284c7",
  "info-bg": "#e6f4fc",
  "info-fg": "#0369a1",
  "input-bg": "#ffffff",
});

const THEMES = { obsidian: OBSIDIAN, paper: PAPER };

function icon(body: string, stroke = "%238792a6"): string {
  return `data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="${stroke}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
}

const ICON_MARK = icon(
  '<path d="M8 2.2L13.6 13H2.4Z" stroke="%23ffffff"/><path d="M5.4 9.6H10.6" stroke="%23ffffff"/>',
  "%23ffffff"
);
const ICON_INBOX = icon('<rect x="2.5" y="3" width="11" height="10" rx="2"/><path d="M2.5 9.5H5.5L6.8 11H9.2L10.5 9.5H13.5"/>');
const ICON_BOLT = icon('<path d="M9 2L4 8.5H8L7 14L12 7.5H8L9 2Z"/>');
const ICON_EYE = icon('<path d="M2 8C3.6 5 5.6 3.8 8 3.8C10.4 3.8 12.4 5 14 8C12.4 11 10.4 12.2 8 12.2C5.6 12.2 3.6 11 2 8Z"/><circle cx="8" cy="8" r="2"/>');
const ICON_CHECK_CIRCLE = icon('<circle cx="8" cy="8" r="5.5"/><path d="M5.6 8.1L7.3 9.8L10.6 6.4"/>');
const ICON_CHECK = icon('<path d="M3.5 8.3L6.6 11.4L12.6 4.8"/>', "%23ffffff");
const ICON_PLUS = icon('<path d="M8 3.2V12.8M3.2 8H12.8"/>', "%23ffffff");
const ICON_SEARCH = icon('<circle cx="7.2" cy="7.2" r="4.4"/><path d="M10.5 10.5L13.6 13.6"/>');
const ICON_SUN = icon('<circle cx="8" cy="8" r="2.8"/><path d="M8 1.8V3.2M8 12.8V14.2M1.8 8H3.2M12.8 8H14.2M3.6 3.6L4.6 4.6M11.4 11.4L12.4 12.4M12.4 3.6L11.4 4.6M4.6 11.4L3.6 12.4"/>');
const ICON_MOON = icon('<path d="M8.4 2C5 2 2.2 4.8 2.2 8.2C2.2 11.6 5 14.4 8.4 14.4C10.7 14.4 12.7 13.1 13.7 11.2C10.6 11.4 8.2 9 8.4 5.8C8.5 4.4 8.9 3.1 9.6 2.1C9.2 2 8.8 2 8.4 2Z"/>');
const ICON_TRASH = icon('<path d="M3.5 4.5H12.5M6 4.5V3H10V4.5M5 4.5L5.5 12.8H10.5L11 4.5"/>');

const INITIAL_ISSUES: Issue[] = [
  {
    id: 1,
    key: "APU-101",
    title: "Compile-time Tailwind & variant lowering",
    summary: "Lower utility classes and state/data/group variants into compact Rust style ops.",
    note: "Verified 67 style properties with Levenshtein diagnostics and zero runtime CSS parser overhead.",
    status: "done",
    priority: "P0",
    area: "Compiler",
    assignee: "YL",
    estimate: "5pt",
    updated: "10m ago",
  },
  {
    id: 2,
    key: "APU-102",
    title: "Reactive getter props & destructuring",
    summary: "Eliminate manual () => wrappers while preserving fine-grained signal tracking.",
    note: "Component parameters destructured with defaults now rewrite cleanly to __apus_props reads.",
    status: "done",
    priority: "P0",
    area: "Compiler",
    assignee: "YL",
    estimate: "5pt",
    updated: "24m ago",
  },
  {
    id: 3,
    key: "APU-103",
    title: "In-process HMR with signal preservation",
    summary: "Watch TSX modules, recompile fast, preserve signals, and show an error overlay.",
    note: "Next up in Wave 2. Keep last valid render tree mounted while overlay displays compile diagnostics.",
    status: "progress",
    priority: "P0",
    area: "Runtime",
    assignee: "MK",
    estimate: "8pt",
    updated: "2m ago",
  },
  {
    id: 4,
    key: "APU-104",
    title: "Portal & anchored overlay collision flip",
    summary: "Render popovers and menus in a root overlay stack with viewport flip.",
    note: "Required chassis primitive for apus-base Popover, Select, and Dialog.",
    status: "progress",
    priority: "P1",
    area: "Engine",
    assignee: "SR",
    estimate: "5pt",
    updated: "18m ago",
  },
  {
    id: 5,
    key: "APU-105",
    title: "Vulkan dirty-rect scissor for text carets",
    summary: "Restrict GPU replay to the blinking caret box when the frame is unchanged.",
    note: "Reduces idle-edit frame cost by avoiding full-surface quad uploads.",
    status: "review",
    priority: "P1",
    area: "Renderer",
    assignee: "AK",
    estimate: "3pt",
    updated: "1h ago",
  },
  {
    id: 6,
    key: "APU-106",
    title: "Focus trap & return-focus modal stack",
    summary: "Constrain Tab cycling inside active dialogs and restore trigger focus on close.",
    note: "Depends on focusable attribute and focus-visible tracking landed in Wave 1.",
    status: "todo",
    priority: "P1",
    area: "Engine",
    assignee: "SR",
    estimate: "3pt",
    updated: "2h ago",
  },
  {
    id: 7,
    key: "APU-107",
    title: "Element measurement & ResizeObserver",
    summary: "Expose getBoundingRect() and reactive size hooks for virtualized lists.",
    note: "Batch layout readbacks at end of commit to prevent layout thrashing.",
    status: "todo",
    priority: "P2",
    area: "Runtime",
    assignee: "MK",
    estimate: "5pt",
    updated: "3h ago",
  },
];

const STATUS_LABEL: Record<Status, string> = {
  todo: "Todo",
  progress: "In Progress",
  review: "In Review",
  done: "Done",
};

const AREAS: Area[] = ["Engine", "Compiler", "Renderer", "Runtime"];

interface WorkspaceActions {
  selectedId: () => number;
  selectIssue: (id: number) => void;
  toggleDone: (id: number) => void;
}

const WorkspaceContext = createContext<WorkspaceActions>({
  selectedId: () => 0,
  selectIssue: () => {},
  toggleDone: () => {},
});

interface ButtonProps {
  label: string;
  variant?: "primary" | "secondary" | "ghost" | "danger";
  size?: "sm" | "md";
  iconSrc?: string;
  disabled?: boolean;
  onClick?: () => void;
}

function Button({
  label,
  variant = "secondary",
  size = "md",
  iconSrc,
  disabled = false,
  ...rest
}: ButtonProps) {
  return (
    <View
      {...rest}
      focusable={!disabled}
      disabled={disabled}
      data-variant={variant}
      data-size={size}
      class="group flex-row items-center justify-center gap-1.5 rounded-lg border cursor-pointer transition duration-150 ease-out focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-40 px-3 py-1.5 data-[size=sm]:px-2.5 data-[size=sm]:py-1 bg-surface border-line hover:bg-surface-hover active:bg-surface-active data-[variant=primary]:bg-accent data-[variant=primary]:border-accent data-[variant=primary]:hover:bg-accent-hover data-[variant=ghost]:bg-transparent data-[variant=ghost]:border-transparent data-[variant=ghost]:hover:bg-surface-hover data-[variant=danger]:bg-danger-bg data-[variant=danger]:border-danger-bg data-[variant=danger]:hover:bg-surface-hover"
    >
      {Boolean(iconSrc) && <Image src={iconSrc ?? ""} class="size-3.5" />}
      <Text class="text-xs font-semibold text-fg group-data-[variant=primary]:text-white group-data-[variant=danger]:text-danger-fg">
        {label}
      </Text>
    </View>
  );
}

function ToneBadge({
  label,
  tone = "neutral",
}: {
  label: string;
  tone?: "ok" | "warn" | "danger" | "info" | "neutral";
}) {
  return (
    <View
      data-tone={tone}
      class="group shrink-0 px-2 py-0.5 rounded-full bg-surface data-[tone=ok]:bg-ok-bg data-[tone=warn]:bg-warn-bg data-[tone=danger]:bg-danger-bg data-[tone=info]:bg-info-bg"
    >
      <Text class="text-[11px] font-semibold text-muted group-data-[tone=ok]:text-ok-fg group-data-[tone=warn]:text-warn-fg group-data-[tone=danger]:text-danger-fg group-data-[tone=info]:text-info-fg">
        {label}
      </Text>
    </View>
  );
}

function statusTone(status: Status): "ok" | "warn" | "info" | "neutral" {
  if (status === "done") return "ok";
  if (status === "progress") return "info";
  if (status === "review") return "warn";
  return "neutral";
}

function priorityTone(priority: Priority): "danger" | "warn" | "neutral" {
  if (priority === "P0") return "danger";
  if (priority === "P1") return "warn";
  return "neutral";
}

function NavItem({
  label,
  iconSrc,
  count,
  active,
  onClick,
}: {
  label: string;
  iconSrc: string;
  count: number;
  active: boolean;
  onClick: () => void;
}) {
  return (
    <View
      data-active={active}
      class="group flex-row items-center gap-2 px-2.5 py-[7px] rounded-lg border-l-2 border-l-transparent cursor-pointer transition duration-150 ease-out hover:bg-surface-hover data-[active]:bg-surface-active data-[active]:border-l-accent"
      onClick={onClick}
    >
      <Image src={iconSrc} class="size-3.5 opacity-75 group-data-[active]:opacity-100" />
      <Text class="flex-1 text-[13px] text-muted group-hover:text-fg group-data-[active]:text-fg group-data-[active]:font-semibold">
        {label}
      </Text>
      <View class="px-1.5 py-0.5 rounded-md bg-surface">
        <Text class="text-[11px] font-mono text-faint group-data-[active]:text-accent-fg">
          {count}
        </Text>
      </View>
    </View>
  );
}

function KpiCard({
  label,
  value,
  sub,
  tone = "info",
  progress,
}: {
  label: string;
  value: string;
  sub: string;
  tone?: "ok" | "warn" | "danger" | "info";
  progress?: number;
}) {
  return (
    <View class="p-3.5 gap-2 bg-panel border border-line rounded-xl">
      <View class="flex-row items-center justify-between">
        <Text class="text-[11px] font-semibold text-muted">{label}</Text>
        <View
          data-tone={tone}
          class="size-2 rounded-full bg-info data-[tone=ok]:bg-ok data-[tone=warn]:bg-warn data-[tone=danger]:bg-danger"
        />
      </View>
      <View class="flex-row items-end justify-between">
        <Text class="text-2xl font-bold text-fg">{value}</Text>
        <Text class="text-[11px] text-faint">{sub}</Text>
      </View>
      {progress !== undefined && (
        <View class="h-1.5 w-full bg-surface rounded-full overflow-hidden">
          <View
            class="h-full bg-accent rounded-full"
            style={{ width: `${Math.max(0, Math.min(100, progress))}%` }}
          />
        </View>
      )}
    </View>
  );
}

function IssueRow({ issue }: { issue: Issue }) {
  const ctx = useContext(WorkspaceContext);
  const isSelected = () => ctx.selectedId() === issue.id;
  const isDone = () => issue.status === "done";

  return (
    <View
      data-active={isSelected()}
      data-done={isDone()}
      class="group flex-col gap-1.5 px-3.5 py-2.5 bg-panel border border-line rounded-xl cursor-pointer transition duration-150 ease-out hover:bg-surface-hover data-[active]:bg-surface-active data-[active]:border-accent"
      onClick={() => ctx.selectIssue(issue.id)}
    >
      <View class="flex-row items-center gap-2.5">
        <View
          data-done={isDone()}
          class="size-[18px] shrink-0 items-center justify-center rounded-md border border-line-strong bg-surface cursor-pointer hover:border-accent data-[done]:bg-ok data-[done]:border-ok"
          onClick={() => ctx.toggleDone(issue.id)}
        >
          {isDone() && <Image src={ICON_CHECK} class="size-3" />}
        </View>

        <Text class="hidden sm:flex w-[58px] shrink-0 text-[11px] font-mono text-faint">{issue.key}</Text>

        <Text class="flex-1 text-[13px] font-semibold text-fg group-data-[done]:opacity-50">
          {issue.title}
        </Text>

        <ToneBadge label={issue.priority} tone={priorityTone(issue.priority)} />
        <ToneBadge label={STATUS_LABEL[issue.status]} tone={statusTone(issue.status)} />

        <View class="hidden sm:flex size-6 shrink-0 items-center justify-center rounded-full bg-accent-soft">
          <Text class="text-[10px] font-bold text-accent-fg">{issue.assignee}</Text>
        </View>
      </View>

      <View class="flex-row items-center gap-2 pl-[28px]">
        <View class="shrink-0 px-1.5 py-0.5 rounded-md bg-surface border border-line">
          <Text class="text-[10px] font-mono text-muted">{issue.area}</Text>
        </View>
        <Text class="flex-1 text-[11px] text-muted">{issue.summary}</Text>
        <Text class="hidden sm:flex shrink-0 text-[10px] font-mono text-faint">{issue.updated}</Text>
      </View>
    </View>
  );
}

export default function Showcase() {
  let nextId = 8;
  let nextKeyNum = 108;

  const theme = signal<ThemeName>("obsidian");
  const issues = signal<Issue[]>(INITIAL_ISSUES);
  const statusFilter = signal<"all" | Status>("all");
  const areaFilter = signal<"all" | Area>("all");
  const query = signal("");
  const draftTitle = signal("");
  const panel = signal<"list" | "filters" | "details">("list");
  const selectedId = signal<number>(3);

  const filteredIssues = memo(() => {
    const q = query().trim().toLowerCase();
    const sf = statusFilter();
    const af = areaFilter();
    return issues().filter((item) => {
      if (sf !== "all" && item.status !== sf) return false;
      if (af !== "all" && item.area !== af) return false;
      if (q && !item.title.toLowerCase().includes(q) && !item.key.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
  });

  const selectedIssue = memo<Issue>(() => {
    const list = issues();
    return list.find((i) => i.id === selectedId()) ?? list[0];
  });

  const totalCount = memo(() => issues().length);
  const doneCount = memo(() => issues().filter((i) => i.status === "done").length);
  const progressCount = memo(() => issues().filter((i) => i.status === "progress").length);
  const reviewCount = memo(() => issues().filter((i) => i.status === "review").length);
  const openCount = memo(() => totalCount() - doneCount());
  const urgentCount = memo(
    () => issues().filter((i) => i.status !== "done" && (i.priority === "P0" || i.priority === "P1")).length
  );
  const completionPct = memo(() =>
    totalCount() === 0 ? 0 : Math.round((doneCount() / totalCount()) * 100)
  );

  const patchIssue = (id: number, patch: Partial<Issue>) => {
    issues.update((list) =>
      list.map((item) => (item.id === id ? { ...item, ...patch, updated: "just now" } : item))
    );
  };

  const toggleDone = (id: number) => {
    issues.update((list) =>
      list.map((item) =>
        item.id === id
          ? {
              ...item,
              status: item.status === "done" ? "progress" : "done",
              updated: "just now",
            }
          : item
      )
    );
  };

  const createIssue = () => {
    const title = draftTitle().trim();
    if (!title) return;
    const id = nextId++;
    const key = `APU-${nextKeyNum++}`;
    const area: Area = areaFilter() === "all" ? "Runtime" : (areaFilter() as Area);
    const created: Issue = {
      id,
      key,
      title,
      summary: "Created from Apus Studio quick composer.",
      note: "",
      status: statusFilter() === "all" ? "todo" : (statusFilter() as Status),
      priority: "P1",
      area,
      assignee: "YL",
      estimate: "3pt",
      updated: "just now",
    };
    issues.update((list) => [created, ...list]);
    selectedId.set(id);
    draftTitle.set("");
  };

  const archiveSelected = () => {
    if (issues().length <= 1) return;
    const current = selectedIssue().id;
    const nextList = issues().filter((i) => i.id !== current);
    issues.set(nextList);
    selectedId.set(nextList[0].id);
  };

  const actions: WorkspaceActions = {
    selectedId,
    selectIssue: (id) => {
      selectedId.set(id);
      panel.set("details");
    },
    toggleDone,
  };

  return (
    <View tokens={THEMES[theme()]} class="flex-row bg-page">
      <View data-open={panel() === "filters"} class="hidden data-[open]:flex md:flex w-full md:w-[220px] shrink-0 px-3 py-3.5 gap-4 bg-sidebar border-r border-r-line">
        <View class="flex-row items-center justify-between px-1">
          <View class="flex-row items-center gap-2">
            <View class="size-7 items-center justify-center rounded-lg bg-[linear-gradient(135deg,#2563eb,#0ea5e9)]">
              <Image src={ICON_MARK} class="size-4" />
            </View>
            <View class="gap-0">
              <Text class="text-sm font-bold text-fg">Apus Studio</Text>
              <Text class="text-[10px] font-mono text-faint">v0.4 · Vulkan</Text>
            </View>
          </View>
          <View
            focusable
            class="size-7 items-center justify-center rounded-lg bg-surface border border-line cursor-pointer hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => theme.set(theme() === "obsidian" ? "paper" : "obsidian")}
          >
            <Image src={theme() === "obsidian" ? ICON_SUN : ICON_MOON} class="size-3.5" />
          </View>
        </View>

        <View class="md:hidden">
          <Button label="Show issues" onClick={() => panel.set("list")} />
        </View>
        <View class="gap-1">
          <Text class="px-2 pb-1 text-[10px] font-semibold text-faint">VIEWS</Text>
          <NavItem
            label="All Issues"
            iconSrc={ICON_INBOX}
            count={totalCount()}
            active={statusFilter() === "all"}
            onClick={() => statusFilter.set("all")}
          />
          <NavItem
            label="In Progress"
            iconSrc={ICON_BOLT}
            count={progressCount()}
            active={statusFilter() === "progress"}
            onClick={() => statusFilter.set("progress")}
          />
          <NavItem
            label="In Review"
            iconSrc={ICON_EYE}
            count={reviewCount()}
            active={statusFilter() === "review"}
            onClick={() => statusFilter.set("review")}
          />
          <NavItem
            label="Completed"
            iconSrc={ICON_CHECK_CIRCLE}
            count={doneCount()}
            active={statusFilter() === "done"}
            onClick={() => statusFilter.set("done")}
          />
        </View>

        <View class="gap-1">
          <Text class="px-2 pb-1 text-[10px] font-semibold text-faint">SUBSYSTEMS</Text>
          <View
            data-active={areaFilter() === "all"}
            class="flex-row items-center justify-between px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-surface-hover data-[active]:bg-surface-active"
            onClick={() => areaFilter.set("all")}
          >
            <Text class="text-xs text-muted">All subsystems</Text>
          </View>
          {AREAS.map((area) => (
            <View
              data-active={areaFilter() === area}
              class="group flex-row items-center gap-2 px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-surface-hover data-[active]:bg-surface-active"
              onClick={() => areaFilter.set(area)}
            >
              <View class="size-1.5 rounded-full bg-accent opacity-70 group-data-[active]:opacity-100" />
              <Text class="flex-1 text-xs text-muted group-hover:text-fg group-data-[active]:text-fg group-data-[active]:font-semibold">
                {area}
              </Text>
            </View>
          ))}
        </View>

        <View class="flex-1" />

        <View class="p-3 gap-2 bg-panel border border-line rounded-xl">
          <View class="flex-row items-center justify-between">
            <Text class="text-xs font-semibold text-fg">Wave 1-2 Sprint</Text>
            <Text class="text-[11px] font-mono text-accent-fg">{`${completionPct()}%`}</Text>
          </View>
          <View class="h-1.5 w-full bg-surface rounded-full overflow-hidden">
            <View
              class="h-full bg-ok rounded-full"
              style={{ width: `${completionPct()}%` }}
            />
          </View>
          <Text class="text-[11px] text-faint">
            {`${doneCount()} of ${totalCount()} milestones shipped`}
          </Text>
        </View>
      </View>

      <WorkspaceContext.Provider value={actions}>
        <View data-panel={panel()} class="flex-1 flex-col data-[panel=filters]:hidden md:flex data-[panel=details]:hidden lg:flex">
          <View class="shrink-0 gap-2 sm:flex-row sm:items-center sm:justify-between px-5 py-3 bg-panel border-b border-b-line">
            <View class="gap-0.5">
              <Text class="text-base font-bold tracking-tight text-fg">Engineering Roadmap</Text>
              <Text class="text-xs text-muted">
                {filteredIssues().length} visible · {openCount()} open
              </Text>
            </View>

            <View class="flex-row items-center gap-2">
              <View class="md:hidden">
                <Button label="Filters" size="sm" onClick={() => panel.set("filters")} />
              </View>
              <View class="flex-row items-center gap-2 flex-1 sm:flex-none sm:w-[210px] px-2.5 py-1.5 bg-input-bg border border-line rounded-lg">
                <Image src={ICON_SEARCH} class="size-3.5 opacity-60" />
                <Input
                  value={query()}
                  placeholder="Filter by key or title…"
                  class="flex-1 text-xs text-fg bg-transparent"
                  onInput={(v) => query.set(v)}
                />
              </View>
              <Button
                label="Reset"
                size="sm"
                variant="ghost"
                disabled={statusFilter() === "all" && areaFilter() === "all" && query().length === 0}
                onClick={() => {
                  statusFilter.set("all");
                  areaFilter.set("all");
                  query.set("");
                }}
              />
            </View>
          </View>

          <View class="hidden sm:grid shrink-0 grid-cols-3 gap-3 px-5 pt-4">
            <KpiCard
              label="ACTIVE WORK"
              value={String(openCount())}
              sub={`${progressCount()} in flight`}
              tone="info"
            />
            <KpiCard
              label="SPRINT COMPLETION"
              value={`${completionPct()}%`}
              sub={`${doneCount()}/${totalCount()} done`}
              tone="ok"
              progress={completionPct()}
            />
            <KpiCard
              label="HIGH PRIORITY"
              value={String(urgentCount())}
              sub="P0 & P1 open"
              tone={urgentCount() > 0 ? "warn" : "ok"}
            />
          </View>

          <View class="shrink-0 flex-row items-center gap-2 px-5 pt-3">
            <Input
              value={draftTitle()}
              placeholder="Add a milestone and press Enter…"
              class="flex-1 px-3 py-2 bg-input-bg border border-line rounded-lg text-xs text-fg focus:border-accent"
              onInput={(v) => draftTitle.set(v)}
              onSubmit={createIssue}
            />
            <Button
              label="Create"
              variant="primary"
              iconSrc={ICON_PLUS}
              disabled={draftTitle().trim().length === 0}
              onClick={createIssue}
            />
          </View>

          <ScrollView class="flex-1 px-5 py-3">
            {filteredIssues().length === 0 && (
              <View class="items-center gap-2 py-12 px-4 bg-panel border border-line rounded-xl">
                <Text class="text-sm font-semibold text-fg">No matching issues</Text>
                <Text class="text-xs text-muted">
                  Clear your search query or switch subsystem filters to view all items.
                </Text>
              </View>
            )}
            <For class="gap-2" each={filteredIssues()} key={(item: Issue) => item.id}>
              {(item) => <IssueRow issue={item()} />}
            </For>
          </ScrollView>
        </View>
      </WorkspaceContext.Provider>

      <View data-open={panel() === "details"} class="hidden data-[open]:flex lg:flex flex-1 lg:flex-none lg:w-[300px] shrink-0 flex-col bg-panel border-l border-l-line">
        <View class="flex-row items-center justify-between px-4 py-3 border-b border-b-line">
          <View class="lg:hidden">
            <Button label="Back" size="sm" onClick={() => panel.set("list")} />
          </View>
          <Text class="text-xs font-mono font-bold text-accent-fg">{selectedIssue().key}</Text>
          <ToneBadge
            label={STATUS_LABEL[selectedIssue().status]}
            tone={statusTone(selectedIssue().status)}
          />
        </View>

        <ScrollView class="flex-1 p-4 gap-4">
          <View class="gap-1.5">
            <Text class="text-[15px] font-bold text-fg select-text">
              {selectedIssue().title}
            </Text>
            <Text class="text-xs text-muted select-text">{selectedIssue().summary}</Text>
          </View>

          <View class="gap-1.5">
            <Text class="text-[10px] font-semibold text-faint">STATUS</Text>
            <View class="grid grid-cols-2 gap-1.5">
              {(["todo", "progress", "review", "done"] as Status[]).map((st) => (
                <View
                  data-active={selectedIssue().status === st}
                  class="group px-2.5 py-1.5 rounded-lg bg-surface border border-line items-center cursor-pointer transition duration-150 ease-out hover:bg-surface-hover data-[active]:bg-accent-soft data-[active]:border-accent"
                  onClick={() => patchIssue(selectedIssue().id, { status: st })}
                >
                  <Text class="text-xs text-muted group-data-[active]:text-accent-fg group-data-[active]:font-semibold">
                    {STATUS_LABEL[st]}
                  </Text>
                </View>
              ))}
            </View>
          </View>

          <View class="gap-1.5">
            <Text class="text-[10px] font-semibold text-faint">PRIORITY</Text>
            <View class="flex-row gap-1.5">
              {(["P0", "P1", "P2"] as Priority[]).map((p) => (
                <View
                  data-active={selectedIssue().priority === p}
                  class="group flex-1 py-1.5 rounded-lg bg-surface border border-line items-center cursor-pointer hover:bg-surface-hover data-[active]:bg-accent-soft data-[active]:border-accent"
                  onClick={() => patchIssue(selectedIssue().id, { priority: p })}
                >
                  <Text class="text-xs font-mono text-muted group-data-[active]:text-accent-fg group-data-[active]:font-bold">
                    {p}
                  </Text>
                </View>
              ))}
            </View>
          </View>

          <View class="p-3 gap-2 bg-surface border border-line rounded-xl">
            <View class="flex-row items-center justify-between">
              <Text class="text-xs text-faint">Subsystem</Text>
              <Text class="text-xs font-semibold text-fg">{selectedIssue().area}</Text>
            </View>
            <View class="flex-row items-center justify-between">
              <Text class="text-xs text-faint">Owner</Text>
              <Text class="text-xs font-semibold text-fg">{selectedIssue().assignee}</Text>
            </View>
            <View class="flex-row items-center justify-between">
              <Text class="text-xs text-faint">Estimate</Text>
              <Text class="text-xs font-mono text-fg">{selectedIssue().estimate}</Text>
            </View>
            <View class="flex-row items-center justify-between">
              <Text class="text-xs text-faint">Updated</Text>
              <Text class="text-xs text-muted">{selectedIssue().updated}</Text>
            </View>
          </View>

          <View class="gap-1.5">
            <Text class="text-[10px] font-semibold text-faint">ENGINEERING NOTES</Text>
            <Input
              multiline
              value={selectedIssue().note}
              placeholder="Record verification notes or blockers…"
              class="min-h-[84px] p-2.5 bg-input-bg border border-line rounded-lg text-xs text-fg focus:border-accent"
              onInput={(v) => patchIssue(selectedIssue().id, { note: v })}
            />
          </View>
        </ScrollView>

        <View class="flex-row items-center gap-2 px-4 py-3 border-t border-t-line">
          <View class="flex-1">
            <Button
              label={selectedIssue().status === "done" ? "Reopen Issue" : "Mark Done"}
              variant="primary"
              onClick={() => toggleDone(selectedIssue().id)}
            />
          </View>
          <Button
            label="Archive"
            variant="danger"
            iconSrc={ICON_TRASH}
            disabled={issues().length <= 1}
            onClick={archiveSelected}
          />
        </View>
      </View>
    </View>
  );
}
