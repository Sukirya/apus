import { For, Text, View, defineTheme, signal } from "@apus/runtime";
import { Button } from "@apus/base/button";

const control = "items-center justify-center px-4 py-2.5 rounded-lg cursor-pointer focus-visible:outline-2 focus-visible:outline-accent";

const day = defineTheme({ canvas: "#F5F6F8", ink: "#162435", muted: "#536477", accent: "#00695C" });
const night = defineTheme({ canvas: "#0E1621", ink: "#F1F5F9", muted: "#A8B9CD", accent: "#99F6E4" });

export default function ReviewQueue() {
  const dark = signal(false);
  const tasks = signal([
    { id: 31, title: "检查窄屏下的导航布局" },
    { id: 32, title: "核对深色主题的文字对比度" },
    { id: 33, title: "用键盘走完提交流程" },
  ]);
  const complete = () => tasks.update(rows => rows.slice(1));

  return (
    <View tokens={dark() ? night : day} data-theme={dark() ? "dark" : "light"} class="bg-canvas p-5 gap-5">
      <View class="gap-3 sm:flex-row sm:items-center sm:justify-between">
        <View class="gap-1">
          <Text class="text-xl leading-7 tracking-tight font-bold text-ink">发布前检查</Text>
          <Text class="text-sm text-muted">设计验收  /  剩余 {tasks().length} 项</Text>
        </View>
        <View class="flex-row gap-2 items-center">
          {tasks().length > 0 && (
            <Button aria-label="完成第一项" onPress={complete}
              class={[control, "bg-accent hover:opacity-90 active:opacity-80"]}>
              <Text class="font-semibold text-sm text-canvas">完成第一项</Text>
            </Button>
          )}
          <Button aria-label={dark() ? "浅色模式" : "深色模式"} onPress={() => dark.update(v => !v)}
            class={[control, "border border-muted hover:opacity-80"]}>
            <Text class="font-semibold text-sm text-ink">{dark() ? "浅色模式" : "深色模式"}</Text>
          </Button>
        </View>
      </View>
      <For each={tasks()} key={item => item.id} class="gap-2">
        {item => (
          <View class="flex-row items-center gap-3 px-4 py-3 rounded-xl border border-[#dce3ea] bg-white dark:bg-[#192330] dark:border-[#334155]">
            <Text class="font-mono text-xs font-bold text-accent">#{item().id}</Text>
            <Text class="flex-1 text-sm font-medium leading-5 text-ink">{item().title}</Text>
          </View>
        )}
      </For>
      {tasks().length === 0 && <Text class="text-base font-semibold text-accent">全部检查已完成</Text>}
    </View>
  );
}
