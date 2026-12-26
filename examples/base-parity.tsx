import {
  ScrollView,
  Show,
  Text,
  View,
  signal,
} from "@apus/runtime";
import {
  Button,
  Checkbox,
  Dialog,
  DialogClose,
  DialogContent,
  DialogTrigger,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Tooltip,
} from "@apus/base";

export default function BaseParity() {
  const alerts = signal(true);
  const beta = signal(false);
  const presses = signal(0);
  const tab = signal("overview");
  const env = signal("stage");
  const region = signal("iad");
  const dialogOpen = signal(false);
  const popoverOpen = signal(false);
  const lastAction = signal("none");
  const plan = signal("team");

  const note = (value: string) => lastAction.set(value);

  return (
    <ScrollView class="p-5 gap-4 bg-[#0b1020]">
      <View class="gap-3 md:flex-row md:items-center md:justify-between px-4 py-3.5 rounded-2xl bg-[linear-gradient(135deg,#0e7490,#4338ca)] shadow-lg">
        <View class="gap-0.5">
          <Text class="text-xl font-bold text-white">Nimbus Headless Kit</Text>
          <Text class="text-[12px] text-[#cffafe]">
            @apus/base primitives with zero engine coupling
          </Text>
        </View>
        <View class="flex-row flex-wrap items-center gap-2">
          <View class="px-2.5 py-1 rounded-full bg-[#ffffff22] border border-[#ffffff55]">
            <Text class="text-[11px] font-mono text-white">tab: {tab()}</Text>
          </View>
          <View class="px-2.5 py-1 rounded-full bg-[#ffffff22] border border-[#ffffff55]">
            <Text class="text-[11px] font-mono text-white">env: {env()}</Text>
          </View>
          <View class="px-2.5 py-1 rounded-full bg-[#0f766e]">
            <Text class="text-[11px] font-mono text-[#ecfeff]">press: {presses()}</Text>
          </View>
        </View>
      </View>

      <View class="gap-4 lg:flex-row lg:items-start">
        <View class="lg:w-[382px] shrink-0 p-4 gap-3 bg-[#111827] border border-[#1f2937] rounded-2xl">
          <Text class="text-[13px] font-bold text-[#94a3b8]">Controls</Text>
          <Button
            aria-label="Primary action"
            class="px-3.5 py-2 rounded-xl bg-[#06b6d4] items-center cursor-pointer hover:bg-[#0891b2] active:bg-[#0e7490] focus-visible:outline-2 focus-visible:outline-[#67e8f9]"
            onPress={() => {
              presses.update((n) => n + 1);
              note("button:primary");
            }}
          >
            <Text class="text-[13px] font-semibold text-[#052e36]">Primary action</Text>
          </Button>
          <View class="flex-row gap-2">
            <Button
              aria-label="Secondary action"
              class="flex-1 px-3 py-2 rounded-xl bg-[#1f2937] border border-[#334155] items-center cursor-pointer hover:bg-[#273449] active:bg-[#0e7490]"
              onPress={() => note("button:secondary")}
            >
              <Text class="text-[12px] font-semibold text-[#dbeafe]">Secondary</Text>
            </Button>
            <Button
              aria-label="Disabled action"
              disabled
              class="flex-1 px-3 py-2 rounded-xl bg-[#1f2937] border border-[#334155] items-center cursor-pointer disabled:opacity-40"
              onPress={() => note("button:disabled")}
            >
              <Text class="text-[12px] font-semibold text-[#94a3b8]">Disabled</Text>
            </Button>
          </View>

          <View class="h-px w-full bg-[#1f2937]" />

          <Checkbox
            checked={alerts()}
            onCheckedChange={(checked) => {
              alerts.set(checked);
              note(`checkbox:${checked}`);
            }}
            aria-label="Email alerts"
            class="group flex-row items-center gap-2.5 px-3 py-2 rounded-xl bg-[#0f172a] border border-[#1f2937] cursor-pointer hover:bg-[#172033] focus-visible:outline-2 focus-visible:outline-[#22d3ee]"
          >
            <View class="size-[18px] shrink-0 items-center justify-center rounded-md border border-[#334155] bg-[#0b1020] group-data-[state=checked]:bg-[#06b6d4] group-data-[state=checked]:border-[#06b6d4]">
              <Show when={alerts()}>
                <Text class="text-[11px] font-bold text-[#052e36]">x</Text>
              </Show>
            </View>
            <Text class="flex-1 text-[13px] text-[#dbeafe]">Email alerts</Text>
          </Checkbox>

          <Switch
            checked={beta()}
            onCheckedChange={(checked) => {
              beta.set(checked);
              note(`switch:${checked}`);
            }}
            aria-label="Beta channel"
            class="group flex-row items-center gap-2.5 px-3 py-2 rounded-xl bg-[#0f172a] border border-[#1f2937] cursor-pointer hover:bg-[#172033] focus-visible:outline-2 focus-visible:outline-[#22d3ee]"
          >
            <View class="w-9 h-5 shrink-0 p-0.5 rounded-full bg-[#334155] group-data-[state=checked]:bg-[#06b6d4]">
              <View class="size-4 rounded-full bg-white group-data-[state=checked]:bg-[#052e36]" />
            </View>
            <Text class="flex-1 text-[13px] text-[#dbeafe]">Beta channel</Text>
          </Switch>
        </View>

        <View class="lg:flex-1 p-4 gap-3 bg-[#111827] border border-[#1f2937] rounded-2xl">
          <Text class="text-[13px] font-bold text-[#94a3b8]">Tabs</Text>
          <Tabs
            value={tab()}
            onValueChange={(value) => {
              tab.set(value);
              note(`tab:${value}`);
            }}
            class="gap-2.5"
          >
            <TabsList class="flex-row gap-1 p-1 rounded-xl bg-[#0b1020] border border-[#1f2937]">
              <TabsTrigger
                value="overview"
                class="flex-1 px-3 py-1.5 rounded-lg items-center cursor-pointer data-[state=active]:bg-[#0891b2] data-[state=inactive]:hover:bg-[#172033]"
              >
                <Text class="text-[12px] font-semibold text-[#dbeafe]">Overview</Text>
              </TabsTrigger>
              <TabsTrigger
                value="billing"
                class="flex-1 px-3 py-1.5 rounded-lg items-center cursor-pointer data-[state=active]:bg-[#0891b2] data-[state=inactive]:hover:bg-[#172033]"
              >
                <Text class="text-[12px] font-semibold text-[#dbeafe]">Billing</Text>
              </TabsTrigger>
              <TabsTrigger
                value="access"
                disabled
                class="flex-1 px-3 py-1.5 rounded-lg items-center cursor-pointer data-[state=active]:bg-[#0891b2] disabled:opacity-40"
              >
                <Text class="text-[12px] font-semibold text-[#dbeafe]">Access</Text>
              </TabsTrigger>
            </TabsList>
            <TabsContent value="overview" class="p-3 gap-1.5 rounded-xl bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[12px] font-semibold text-[#e0f2fe]">Workspace overview</Text>
              <Text class="text-[11px] text-[#94a3b8]">
                Tabs use roving focus, Home/End, and Arrow keys. Active trigger is the only tab stop.
              </Text>
            </TabsContent>
            <TabsContent value="billing" class="p-3 gap-1.5 rounded-xl bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[12px] font-semibold text-[#e0f2fe]">Billing plan</Text>
              <View class="flex-row gap-2 mt-1">
                <Button
                  class="px-2.5 py-1 rounded-lg bg-[#4338ca] items-center cursor-pointer hover:bg-[#4f46e5]"
                  onPress={() => {
                    plan.set("pro");
                    note("plan:pro");
                  }}
                >
                  <Text class="text-[11px] text-white">Pro</Text>
                </Button>
                <Button
                  class="px-2.5 py-1 rounded-lg bg-[#0f766e] items-center cursor-pointer hover:bg-[#0d9488]"
                  onPress={() => {
                    plan.set("team");
                    note("plan:team");
                  }}
                >
                  <Text class="text-[11px] text-white">Team</Text>
                </Button>
                <Text class="flex-1 text-[11px] text-[#94a3b8]">current: {plan()}</Text>
              </View>
            </TabsContent>
          </Tabs>

          <View class="h-px w-full bg-[#1f2937]" />

          <Text class="text-[13px] font-bold text-[#94a3b8]">Overlays</Text>
          <View class="flex-row flex-wrap gap-2">
            <Dialog open={dialogOpen()} onOpenChange={(open) => dialogOpen.set(open)}>
              <DialogTrigger
                aria-label="Open upgrade dialog"
                class="px-3 py-1.5 rounded-xl bg-[#4338ca] items-center cursor-pointer hover:bg-[#4f46e5] active:bg-[#3730a3]"
              >
                <Text class="text-[12px] font-semibold text-white">Upgrade dialog</Text>
              </DialogTrigger>
              <DialogContent
                aria-label="Upgrade plan"
                class="inset-0 items-center justify-center bg-[#020617cc]"
              >
                <View class="w-full max-w-[420px] p-5 gap-3 bg-[#111827] border border-[#334155] rounded-2xl">
                  <Text class="text-[15px] font-bold text-[#e0f2fe]">Upgrade workspace</Text>
                  <Text class="text-[12px] text-[#94a3b8]">
                    Focus is trapped inside the dialog, Escape and outside clicks close it, and focus returns to the trigger.
                  </Text>
                  <View class="flex-row justify-end gap-2 mt-1">
                    <DialogClose class="px-3 py-1.5 rounded-xl bg-[#1f2937] items-center cursor-pointer hover:bg-[#273449]">
                      <Text class="text-[12px] text-[#dbeafe]">Cancel</Text>
                    </DialogClose>
                    <Button
                      class="px-3 py-1.5 rounded-xl bg-[#06b6d4] items-center cursor-pointer hover:bg-[#0891b2]"
                      onPress={() => {
                        plan.set("pro");
                        dialogOpen.set(false);
                        note("dialog:upgrade");
                      }}
                    >
                      <Text class="text-[12px] font-semibold text-[#052e36]">Confirm</Text>
                    </Button>
                  </View>
                </View>
              </DialogContent>
            </Dialog>

            <Popover open={popoverOpen()} onOpenChange={(open) => popoverOpen.set(open)}>
              <PopoverTrigger
                aria-label="Open filters popover"
                class="px-3 py-1.5 rounded-xl bg-[#0f766e] items-center cursor-pointer hover:bg-[#0d9488]"
              >
                <Text class="text-[12px] font-semibold text-white">Filters</Text>
              </PopoverTrigger>
              <PopoverContent class="w-[260px] p-3 gap-2 bg-[#111827] border border-[#334155] rounded-xl">
                <Text class="text-[12px] font-semibold text-[#e0f2fe]">Anchored popover</Text>
                <Text class="text-[11px] text-[#94a3b8]">
                  Portal-anchored, flips at the viewport edge, closes on outside press or Escape.
                </Text>
                <Button
                  class="px-2.5 py-1 rounded-lg bg-[#06b6d4] items-center cursor-pointer"
                  onPress={() => {
                    note("popover:apply");
                    popoverOpen.set(false);
                  }}
                >
                  <Text class="text-[11px] font-semibold text-[#052e36]">Apply</Text>
                </Button>
              </PopoverContent>
            </Popover>

            <DropdownMenu>
              <DropdownMenuTrigger
                aria-label="Open actions menu"
                class="px-3 py-1.5 rounded-xl bg-[#1f2937] border border-[#334155] items-center cursor-pointer hover:bg-[#273449]"
              >
                <Text class="text-[12px] font-semibold text-[#dbeafe]">Actions</Text>
              </DropdownMenuTrigger>
              <DropdownMenuContent class="w-[210px] p-1.5 gap-1 bg-[#111827] border border-[#334155] rounded-xl">
                <DropdownMenuItem
                  class="px-2.5 py-1.5 rounded-lg cursor-pointer data-[highlighted]:bg-[#1f2937]"
                  onSelect={() => note("menu:duplicate")}
                >
                  <Text class="text-[12px] text-[#dbeafe]">Duplicate</Text>
                </DropdownMenuItem>
                <DropdownMenuItem
                  class="px-2.5 py-1.5 rounded-lg cursor-pointer data-[highlighted]:bg-[#1f2937]"
                  onSelect={() => note("menu:archive")}
                >
                  <Text class="text-[12px] text-[#dbeafe]">Archive</Text>
                </DropdownMenuItem>
                <DropdownMenuItem
                  disabled
                  class="px-2.5 py-1.5 rounded-lg cursor-pointer disabled:opacity-40"
                  onSelect={() => note("menu:delete")}
                >
                  <Text class="text-[12px] text-[#dbeafe]">Delete</Text>
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>

            <Tooltip
              content={
                <View class="px-2.5 py-1.5 rounded-lg bg-[#1e1b4b] border border-[#4c1d95]">
                  <Text class="text-[11px] text-[#ede9fe]">
                    Tooltips appear on focus or click and close on blur or Escape.
                  </Text>
                </View>
              }
              placement="top"
            >
              <Text class="px-3 py-1.5 rounded-xl bg-[#7c3aed] text-[12px] font-semibold text-white">
                Tooltip
              </Text>
            </Tooltip>
          </View>
        </View>
      </View>

      <View class="gap-4 lg:flex-row lg:items-start">
        <View class="lg:w-[382px] shrink-0 p-4 gap-3 bg-[#111827] border border-[#1f2937] rounded-2xl">
          <Text class="text-[13px] font-bold text-[#94a3b8]">Select</Text>
          <Text class="text-[11px] text-[#94a3b8]">Environment</Text>
          <Select
            value={env()}
            onValueChange={(value) => {
              env.set(value);
              note(`select:${value}`);
            }}
          >
            <SelectTrigger
              aria-label="Environment"
              class="px-3 py-2 rounded-xl bg-[#0b1020] border border-[#334155] cursor-pointer hover:border-[#06b6d4] focus-visible:outline-2 focus-visible:outline-[#22d3ee]"
            >
              <SelectValue placeholder="Pick environment" class="text-[13px] text-[#e0f2fe]" />
            </SelectTrigger>
            <SelectContent class="w-[260px] p-1.5 gap-1 bg-[#111827] border border-[#334155] rounded-xl">
              <SelectItem value="dev" label="Development" class="px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-[#172033] data-[highlighted]:bg-[#1f2937] data-[state=selected]:bg-[#0e7490]">
                <Text class="text-[12px] text-[#dbeafe]">Development</Text>
              </SelectItem>
              <SelectItem value="stage" label="Staging" class="px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-[#172033] data-[highlighted]:bg-[#1f2937] data-[state=selected]:bg-[#0e7490]">
                <Text class="text-[12px] text-[#dbeafe]">Staging</Text>
              </SelectItem>
              <SelectItem value="prod" label="Production" class="px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-[#172033] data-[highlighted]:bg-[#1f2937] data-[state=selected]:bg-[#0e7490]">
                <Text class="text-[12px] text-[#dbeafe]">Production</Text>
              </SelectItem>
              <SelectItem value="offline" label="Offline mirror" disabled class="px-2.5 py-1.5 rounded-lg cursor-pointer disabled:opacity-40">
                <Text class="text-[12px] text-[#dbeafe]">Offline mirror</Text>
              </SelectItem>
            </SelectContent>
          </Select>
          <Text class="text-[11px] text-[#94a3b8]">Region</Text>
          <Select
            value={region()}
            onValueChange={(value) => {
              region.set(value);
              note(`region:${value}`);
            }}
          >
            <SelectTrigger
              aria-label="Region"
              class="px-3 py-2 rounded-xl bg-[#0b1020] border border-[#334155] cursor-pointer hover:border-[#06b6d4] focus-visible:outline-2 focus-visible:outline-[#22d3ee]"
            >
              <SelectValue placeholder="Pick region" class="text-[13px] text-[#e0f2fe]" />
            </SelectTrigger>
            <SelectContent class="w-[260px] p-1.5 gap-1 bg-[#111827] border border-[#334155] rounded-xl">
              <SelectItem value="iad" label="us-east (iad)" class="px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-[#172033] data-[highlighted]:bg-[#1f2937] data-[state=selected]:bg-[#0e7490]">
                <Text class="text-[12px] text-[#dbeafe]">us-east (iad)</Text>
              </SelectItem>
              <SelectItem value="sfo" label="us-west (sfo)" class="px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-[#172033] data-[highlighted]:bg-[#1f2937] data-[state=selected]:bg-[#0e7490]">
                <Text class="text-[12px] text-[#dbeafe]">us-west (sfo)</Text>
              </SelectItem>
              <SelectItem value="fra" label="eu-central (fra)" class="px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-[#172033] data-[highlighted]:bg-[#1f2937] data-[state=selected]:bg-[#0e7490]">
                <Text class="text-[12px] text-[#dbeafe]">eu-central (fra)</Text>
              </SelectItem>
              <SelectItem value="sin" label="ap-south (sin)" class="px-2.5 py-1.5 rounded-lg cursor-pointer hover:bg-[#172033] data-[highlighted]:bg-[#1f2937] data-[state=selected]:bg-[#0e7490]">
                <Text class="text-[12px] text-[#dbeafe]">ap-south (sin)</Text>
              </SelectItem>
            </SelectContent>
          </Select>
        </View>

        <View class="lg:flex-1 p-4 gap-3 bg-[#111827] border border-[#1f2937] rounded-2xl">
          <Text class="text-[13px] font-bold text-[#94a3b8]">Live state</Text>
          <View class="flex-row flex-wrap gap-2">
            <View class="px-2.5 py-1 rounded-lg bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[11px] font-mono text-[#67e8f9]">alerts: {alerts() ? "on" : "off"}</Text>
            </View>
            <View class="px-2.5 py-1 rounded-lg bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[11px] font-mono text-[#67e8f9]">beta: {beta() ? "on" : "off"}</Text>
            </View>
            <View class="px-2.5 py-1 rounded-lg bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[11px] font-mono text-[#67e8f9]">env: {env()}</Text>
            </View>
            <View class="px-2.5 py-1 rounded-lg bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[11px] font-mono text-[#67e8f9]">region: {region()}</Text>
            </View>
            <View class="px-2.5 py-1 rounded-lg bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[11px] font-mono text-[#67e8f9]">plan: {plan()}</Text>
            </View>
            <View class="px-2.5 py-1 rounded-lg bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[11px] font-mono text-[#67e8f9]">dialog: {dialogOpen() ? "open" : "closed"}</Text>
            </View>
            <View class="px-2.5 py-1 rounded-lg bg-[#0b1020] border border-[#1f2937]">
              <Text class="text-[11px] font-mono text-[#67e8f9]">popover: {popoverOpen() ? "open" : "closed"}</Text>
            </View>
          </View>
          <Text class="text-[13px] font-bold text-[#94a3b8] mt-1">Action log</Text>
          <View class="p-3 rounded-xl bg-[#0b1020] border border-[#1f2937]">
            <Text class="text-[12px] font-mono text-[#a5f3fc]">{lastAction()}</Text>
          </View>
          <Text class="text-[11px] text-[#94a3b8]">
            Every primitive is composed from @apus/runtime only; this page owns all visual styling.
          </Text>
        </View>
      </View>

      <View class="flex-row items-center gap-2 px-4 py-2.5 rounded-xl bg-[#0f172a] border border-[#1f2937]">
        <Text class="text-[11px] font-mono text-[#64748b]">
          tabs: arrows/Home/End · menus: arrows/Enter/Escape · select: arrows/Enter · dialog: Tab trap + Escape
        </Text>
      </View>
    </ScrollView>
  );
}
