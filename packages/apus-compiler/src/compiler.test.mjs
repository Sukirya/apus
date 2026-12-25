import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { bundleTsx, compileTsx } from "./compiler.mjs";
import { compileClassString } from "./tailwind.mjs";

{
  const src = `
    import { Text, View, memo, signal } from "@apus/runtime";

    function Badge(props: { label: string }) {
      return (
        <View class="p-1">
          <Text>{props.label}</Text>
        </View>
      );
    }

    export default function Counter() {
      const count = signal(0);
      const doubled = memo(() => count() * 2);
      return (
        <View class="p-4">
          <Badge label="Live" />
          <Text class="text-xl">Count: {count()} ({doubled()})</Text>
          <View onClick={() => count.update((n: number) => n + 1)}>
            <Text>+1</Text>
          </View>
        </View>
      );
    }
  `;

  const { code, diagnostics } = compileTsx(src, { filename: "Counter.tsx" });
  assert.equal(diagnostics.length, 0, JSON.stringify(diagnostics));
  assert.match(code, /import \{ mount as __apus_mount \} from "@apus\/runtime";/);
  assert.match(code, /Badge\(\{ label: "Live" \}\)/);
  assert.match(code, /get children\(\)/);
  assert.match(code, /Text\(\{ children: "\+1" \}\)/);
  assert.match(code, /__apus_mount\(Counter\);/);
  assert.doesNotMatch(code, /: number/);
}

{
  const src = `
    import { Text, View, signal } from "@apus/runtime";

    function Chip({ label = "Default", active, ...rest }: { label?: string; active: boolean; onClick?: () => void }) {
      return (
        <View data-active={active} class="px-2 py-1 data-[active]:bg-[#2563eb]" {...rest}>
          <Text>{label}</Text>
        </View>
      );
    }

    export default function App() {
      const selected = signal(false);
      return <Chip active={selected()} onClick={() => selected.update((v) => !v)} />;
    }
  `;
  const { code, diagnostics } = compileTsx(src, { filename: "Destructure.tsx" });
  assert.equal(diagnostics.length, 0, JSON.stringify(diagnostics));
  assert.match(code, /function Chip\(__apus_props\)/);
  assert.match(code, /__apus_splitProps\(__apus_props, \["label", "active"\]\)/);
  assert.match(code, /__apus_mergeProps\(/);
  assert.match(code, /get "data-active"\(\) \{\s*return __apus_props\.active;\s*\}/);
  assert.match(code, /get active\(\) \{\s*return selected\(\);\s*\}/);
}

{
  const src = `
    import { For, Show, Text, View, signal } from "@apus/runtime";
    export default function ControlFlow() {
      const open = signal(false);
      const mode = signal<"a" | "b">("a");
      const items = signal([{ id: 1, name: "A" }]);
      return (
        <View>
          <Show when={open()} fallback={<Text>Off</Text>}>
            <Text>On</Text>
          </Show>
          {open() && <Text>InlineAnd</Text>}
          {mode() === "a" ? <Text>ModeA</Text> : <Text>ModeB</Text>}
          <For each={items()} key={(x) => x.id}>
            {(item) => <Text>{item().name}</Text>}
          </For>
        </View>
      );
    }
  `;
  const { code, diagnostics } = compileTsx(src, { filename: "ControlFlow.tsx" });
  assert.equal(diagnostics.length, 0, JSON.stringify(diagnostics));
  assert.match(code, /Show\(\{ get when\(\) \{ return open\(\); \}, fallback: \(\) => Text\(\{ children: "Off" \}\), children: \(\) => \[Text\(\{ children: "On" \}\)\] \}\)/);
  assert.match(code, /__apus_Show\(\{ get when\(\) \{ return open\(\); \}, children: \(\) => \[Text\(\{ children: "InlineAnd" \}\)\] \}\)/);
  assert.match(code, /__apus_Show\(\{ get when\(\) \{ return mode\(\) === "a"; \}, children: \(\) => \[Text\(\{ children: "ModeA" \}\)\], fallback: \(\) => \[Text\(\{ children: "ModeB" \}\)\] \}\)/);
  assert.match(code, /For\(\{ get each\(\) \{ return items\(\); \},/);
}

{
  const src = `
    import { Text, View, defineTheme, signal } from "@apus/runtime";

    const DARK = defineTheme({
      surface: "#0f1115",
      accent: "#3b6fe0",
      fg: "#d9e0ea",
    });

    export default function Themed() {
      const active = signal(true);
      return (
        <View
          tokens={DARK}
          data-active={active()}
          class="group flex-row items-center gap-2 px-2.5 py-2 rounded-md border-l-2 border-transparent hover:bg-surface data-[active]:border-accent transition duration-140 ease-out"
        >
          <Text class="text-sm text-fg group-data-[active]:font-bold">Hello</Text>
        </View>
      );
    }
  `;
  const { code, diagnostics } = compileTsx(src, { filename: "Themed.tsx" });
  assert.equal(diagnostics.length, 0, JSON.stringify(diagnostics));
  assert.match(code, /"var\(--surface\)"/);
  assert.match(code, /"var\(--accent\)"/);
  assert.match(code, /"group-data:active"/);
  assert.match(code, /"140ms ease-out"/);
  assert.match(code, /g: 1/);
}

{
  const compiled = compileClassString("flex-row gap-2 -right-1.5 z-10 hover:bg-[#112233] data-[state=open]:border-b-2");
  assert.equal(compiled.errors.length, 0);
  assert.deepEqual(compiled.base, [
    ["flex-direction", "row"],
    ["gap", "8px"],
    ["right", "-6px"],
    ["z-index", "10"],
  ]);
  assert.deepEqual(compiled.variants, [
    [["hover"], "background", "#112233"],
    [["data:state=open"], "border-bottom-width", "2px"],
  ]);
}

{
  const src = `
    import { Text, View, defineTheme } from "@apus/runtime";
    const THEME = defineTheme({ surface: "#000000", accent: "#2563eb" });
    export default function BadClasses() {
      return (
        <View tokens={THEME} class="flex-roow bg-surfce bogus:bg-accent">
          <Text>err</Text>
        </View>
      );
    }
  `;
  const { diagnostics } = compileTsx(src, { filename: "BadClasses.tsx" });
  assert.ok(diagnostics.some((d) => d.code === "APUS_CLASS_UNKNOWN" && d.message.includes("flex-row")));
  assert.ok(diagnostics.some((d) => d.code === "APUS_TOKEN_UNKNOWN" && d.message.includes("surface")));
  assert.ok(diagnostics.some((d) => d.code === "APUS_CLASS_UNKNOWN" && d.message.includes("bogus:")));
}

{
  const src = `
    export default function LegacyTag() {
      return <view><text>old</text></view>;
    }
  `;
  const { diagnostics } = compileTsx(src, { filename: "LegacyTag.tsx" });
  assert.ok(diagnostics.some((d) => d.code === "APUS_INTRINSIC_REMOVED" && d.message.includes("<View>")));
  assert.ok(diagnostics.some((d) => d.code === "APUS_INTRINSIC_REMOVED" && d.message.includes("<Text>")));
}

{
  const src = `
    import { Text, View, signal } from "@apus/runtime";

    interface BadgeProps {
      label: string;
    }

    function Badge(props: BadgeProps) {
      return <View><Text>{props.label}</Text></View>;
    }

    export default function App() {
      const count = signal(0);
      const label = signal("Live");
      return (
        <View class="p-2">
          <Badge label={label()} />
          <Text>{count()}</Text>
        </View>
      );
    }
  `;
  const { code, map, diagnostics } = compileTsx(src, { filename: "App.tsx" });
  assert.equal(diagnostics.length, 0, JSON.stringify(diagnostics));
  assert.ok(code.length > 0);
  assert.equal(typeof map, "string");
  const parsed = JSON.parse(map);
  assert.equal(parsed.version, 3);
  assert.ok(parsed.mappings.length > 0);
  assert.ok(parsed.sources.includes("App.tsx"));
}

{
  const wrongProp = `
    import { Text, View } from "@apus/runtime";
    function Badge(props: { label: string }) {
      return <View><Text>{props.label}</Text></View>;
    }
    export default function App() {
      return <View><Badge label={42} /></View>;
    }
  `;
  const { diagnostics } = compileTsx(wrongProp, { filename: "WrongProp.tsx" });
  assert.equal(diagnostics.length, 1);
  assert.equal(diagnostics[0].code, 2322);
  assert.match(diagnostics[0].message, /number.*string/);
  assert.equal(diagnostics[0].line, 7);

  const unknownExport = `
    import { Text, signal, notARealExport } from "@apus/runtime";
    export default function App() {
      const count = signal(0);
      return <Text>{count()}{String(notARealExport)}</Text>;
    }
  `;
  const unknown = compileTsx(unknownExport, { filename: "UnknownExport.tsx" });
  assert.equal(unknown.diagnostics.length, 1);
  assert.equal(unknown.diagnostics[0].code, 2305);
  assert.match(unknown.diagnostics[0].message, /notARealExport/);
}

{
  const src = `import { View } from "@apus/runtime";\nexport default function Bad() {\n  return <View style="padding: 4px; bogus-prop: 1px" />;\n}`;
  const { diagnostics } = compileTsx(src, { filename: "BadStyleString.tsx" });
  assert.equal(diagnostics.length, 1);
  assert.equal(diagnostics[0].code, "APUS_STYLE_UNKNOWN");
  assert.equal(diagnostics[0].message, "unknown style property `bogus-prop`");
  assert.equal(diagnostics[0].line, 3);
}

{
  const src = `
    import { Text, View, signal } from "@apus/runtime";
    const theme = signal("dark");
    function Row() {
      const local = signal(1);
      return <Text>{local()}</Text>;
    }
    export default function App() {
      const count = signal<number>(0);
      return <View><Text>{theme()}:{count()}</Text><Row /></View>;
    }
  `;
  const first = compileTsx(src, { filename: "HmrApp.tsx", hmr: true, reuseProgram: true });
  assert.equal(first.diagnostics.length, 0, JSON.stringify(first.diagnostics));
  assert.match(first.code, /__hmrSignal as __apus___hmrSignal/);
  assert.match(first.code, /__apus___hmrSignal\("module:theme#0",\s*"dark"\)/);
  assert.match(first.code, /__apus___hmrSignal\("App:count#0",\s*0\)/);
  assert.doesNotMatch(first.code, /__apus___hmrSignal\("Row:local/);

  const second = compileTsx(src.replace("dark", "light"), {
    filename: "HmrApp.tsx",
    hmr: true,
    reuseProgram: true,
  });
  assert.equal(second.diagnostics.length, 0, JSON.stringify(second.diagnostics));
  assert.match(second.code, /__apus___hmrSignal\("module:theme#0",\s*"light"\)/);
}

{
  const src = `
    import { Text, View } from "@apus/runtime";
    import type { ApusChild } from "@apus/runtime";
    function Card(props: { children?: ApusChild }) {
      return <View>{props.children}</View>;
    }
    export default function App() {
      return <Card><Text>Lazy</Text></Card>;
    }
  `;
  const { code, diagnostics } = compileTsx(src, { filename: "LazyChildren.tsx" });
  assert.equal(diagnostics.length, 0, JSON.stringify(diagnostics));
  assert.ok(code.includes('Card({ children: () => [Text({ children: "Lazy" })] })'));
}

{
  const dir = mkdtempSync(join(tmpdir(), "apus-bundle-"));
  try {
    writeFileSync(
      join(dir, "widget.tsx"),
      `import { Text, View } from "@apus/runtime";
export function Widget({ label }: { label: string }) {
  return <View><Text>{label}</Text></View>;
}`
    );
    writeFileSync(
      join(dir, "app.tsx"),
      `import { Text, View } from "@apus/runtime";
import { Button } from "@apus/base";
import { Widget } from "./widget";
export default function App() {
  return <View><Widget label="Hi" /><Button onPress={() => {}}><Text>Go</Text></Button></View>;
}`
    );
    const result = bundleTsx(join(dir, "app.tsx"));
    assert.equal(result.diagnostics.length, 0, JSON.stringify(result.diagnostics));
    assert.match(result.code, /__apus_define\("\.\/app\.tsx"/);
    assert.match(result.code, /__apus_define\("\.\/widget\.tsx"/);
    assert.match(result.code, /apus-base\/src\/button\.tsx/);
    assert.match(result.code, /__apus_load\("\.\/app\.tsx"\);/);
    const map = JSON.parse(result.map);
    assert.ok(map.sources.includes("./app.tsx"));
    assert.ok(map.sources.includes("./widget.tsx"));
    assert.ok(map.mappings.length > 0);

    writeFileSync(join(dir, "missing.tsx"), `import { View } from "@apus/runtime"; import { Nope } from "./nope"; export default function App() { return <View><Nope /></View>; }`);
    const missing = bundleTsx(join(dir, "missing.tsx"));
    assert.ok(missing.diagnostics.some((d) => d.code === "APUS_MODULE_UNKNOWN" && d.message.includes("./nope")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

console.log("[ok] @apus/compiler TSX transformer tests passed");
