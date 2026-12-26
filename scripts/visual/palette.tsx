import { ScrollView, View, signal } from "@apus/runtime";

export default function Palette() {
  const selected = signal(false);
  return (
    <View class="p-3 gap-3 bg-[#112339]">
      <View class="h-10 shrink-0 flex-row items-center gap-3">
        <View class="size-10 rounded-full items-center justify-center bg-[#69e2c4]"
          onClick={() => selected.set(!selected())}>
          <View class="size-4 rounded-full bg-[#112339]" />
        </View>
        <View class="flex-1 h-4 rounded bg-[#29435f]">
          <View class="h-4 rounded bg-[#69e2c4]" style={{ width: selected() ? 128 : 48 }} />
        </View>
      </View>
      <ScrollView class="h-24 p-2 gap-2 rounded-xl border border-[#59728a] bg-[#203650]">
        <View class="shrink-0 h-12 rounded-lg bg-[#f49d77]" />
        <View class="shrink-0 h-12 rounded-lg bg-[#ffce6b]" />
        <View class="shrink-0 h-12 rounded-lg bg-[#a898ed]" />
        <View class="shrink-0 h-12 rounded-lg bg-[#76bdf4]" />
      </ScrollView>
    </View>
  );
}
