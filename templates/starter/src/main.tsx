import { desktop, For, Image, Input, ScrollView, Text, View, signal } from "@apus/runtime";
import { Button } from "@apus/base/button";
import { Check, Folder, Plus } from "@apus/icons";
import mark from "../assets/mark.svg";

export default function Daybook() {
  const focused = signal(false);
  const draft = signal("");
  const tasks = signal<string[]>([]);
  const error = signal("");
  const pending = signal(false);
  async function request(name: "list" | "add" | "complete", payload = "") {
    if (pending()) return;
    pending.set(true);
    error.set("");
    try {
      const rows = await desktop.invoke(name, payload);
      tasks.set(rows ? rows.split("\n") : []);
      if (name === "add" && draft() === payload) draft.set("");
    } catch (e) {
      error.set(String(e));
    } finally {
      pending.set(false);
    }
  }
  request("list");
  function add() {
    if (draft().trim()) request("add", draft());
  }
  return (
    <View class="bg-[#f2f6f5] p-5 gap-5">
      <View class="flex-row items-center gap-3">
        <Image src={mark} class="w-10 h-10" />
        <View class="flex-1">
          <Text class="text-xl font-bold text-[#173631]">Daybook</Text>
          <Text class="text-sm text-[#516961]">Today · {tasks().length} remaining</Text>
        </View>
      </View>
      <View class="flex-row gap-2">
        <View data-focused={focused() ? "" : undefined}
          class="flex-1 flex-row items-center gap-2 px-3 rounded-xl border border-[#dce3ea] bg-white data-[focused]:border-[#287564]">
          <Folder size={18} color="#52736a" />
          <Input class="flex-1 py-2 text-sm text-[#27364a]" aria-label="Task"
            onFocus={() => focused.set(true)} onBlur={() => focused.set(false)}
            placeholder="Add a task" value={draft()} onInput={draft.set} onSubmit={add} />
        </View>
        <Button aria-label="Add" disabled={pending()} onPress={add}
          class="flex-row items-center justify-center gap-2 px-4 py-2.5 rounded-lg bg-[#00695c] hover:bg-[#00574c] active:bg-[#00483e] cursor-pointer disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-[#0d9488]">
          <Plus size={16} color="#ffffff" />
          <Text class="text-white font-semibold text-sm">Add</Text>
        </Button>
      </View>
      {error() && <Text class="text-[#ae251c]">{error()}</Text>}
      <ScrollView class="flex-1">
        <For each={tasks()} key={title => title} class="gap-2">
          {task => (
            <View class="flex-row items-center gap-2 px-4 py-2 rounded-xl border border-[#dce3ea] bg-white">
              <Text class="flex-1 text-sm text-[#173631]">{task()}</Text>
              <Button class="w-10 h-10 items-center justify-center rounded-lg cursor-pointer hover:bg-[#edf2f7] disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-[#0d9488]"
                aria-label={"Complete " + task()} disabled={pending()}
                onPress={() => request("complete", task())}>
                <Check size={20} color="#00695c" />
              </Button>
            </View>
          )}
        </For>
      </ScrollView>
      {!pending() && !error() && tasks().length === 0 && <Text class="text-[#00695c]">All done for today</Text>}
    </View>
  );
}
