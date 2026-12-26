import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { bundleTsx, compileTsx } from "./compiler.mjs";
import { compileClassString } from "./tailwind.mjs";

const ok = (src, opts) => {
  const result = compileTsx(src, opts);
  assert.equal(result.diagnostics.length, 0, JSON.stringify(result.diagnostics));
  return result;
};

const diagCodes = (src, filename) => compileTsx(src, { filename }).diagnostics;

function withDir(prefix, fn) {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  try {
    fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

{
  const { code } = ok(
    `import { Text, View, memo, signal } from "@apus/runtime";
    function Badge(props: { label: string }) {
      return <View class="p-1"><Text>{props.label}</Text></View>;
    }
    export default function Counter() {
      const count = signal(0);
      const doubled = memo(() => count() * 2);
      return (
        <View class="p-4">
          <Badge label="Live" />
          <Text class="text-xl">Count: {count()} ({doubled()})</Text>
          <View onClick={() => count.update((n: number) => n + 1)}><Text>+1</Text></View>
        </View>
      );
    }`,
    { filename: "Counter.tsx" }
  );
  assert.match(code, /import \{ mount as __apus_mount \} from "@apus\/runtime";/);
  assert.match(code, /Badge\(\{ label: "Live" \}\)/);
  assert.match(code, /get children\(\)/);
  assert.match(code, /Text\(\{ children: "\+1" \}\)/);
  assert.match(code, /__apus_mount\(Counter\);/);
  assert.doesNotMatch(code, /: number/);
}

{
  const { code } = ok(
    `import { Text, View, signal } from "@apus/runtime";
    function Chip({ label = "Default", active, ...rest }: { label?: string; active: boolean; onClick?: () => void }) {
      return <View data-active={active} class="px-2 py-1 data-[active]:bg-[#2563eb]" {...rest}><Text>{label}</Text></View>;
    }
    export default function App() {
      const selected = signal(false);
      return <Chip active={selected()} onClick={() => selected.update((v) => !v)} />;
    }`,
    { filename: "Destructure.tsx" }
  );
  assert.match(code, /function Chip\(__apus_props\)/);
  assert.match(code, /__apus_splitProps\(__apus_props, \["label", "active"\]\)/);
  assert.match(code, /__apus_mergeProps\(/);
  assert.match(code, /get "data-active"\(\) \{\s*return __apus_props\.active;\s*\}/);
  assert.match(code, /get active\(\) \{\s*return selected\(\);\s*\}/);
}

{
  const { code } = ok(
    `import { For, Show, Text, View, signal } from "@apus/runtime";
    export default function ControlFlow() {
      const open = signal(false);
      const mode = signal<"a" | "b">("a");
      const items = signal([{ id: 1, name: "A" }]);
      return (
        <View>
          <Show when={open()} fallback={<Text>Off</Text>}><Text>On</Text></Show>
          {open() && <Text>InlineAnd</Text>}
          {mode() === "a" ? <Text>ModeA</Text> : <Text>ModeB</Text>}
          <For each={items()} key={(x) => x.id}>{(item) => <Text>{item().name}</Text>}</For>
        </View>
      );
    }`,
    { filename: "ControlFlow.tsx" }
  );
  assert.match(code, /Show\(\{ get when\(\) \{ return open\(\); \}, fallback: \(\) => Text\(\{ children: "Off" \}\), children: \(\) => \[Text\(\{ children: "On" \}\)\] \}\)/);
  assert.match(code, /__apus_Show\(\{ get when\(\) \{ return open\(\); \}, children: \(\) => \[Text\(\{ children: "InlineAnd" \}\)\] \}\)/);
  assert.match(code, /__apus_Show\(\{ get when\(\) \{ return mode\(\) === "a"; \}, children: \(\) => \[Text\(\{ children: "ModeA" \}\)\], fallback: \(\) => \[Text\(\{ children: "ModeB" \}\)\] \}\)/);
  assert.match(code, /For\(\{ get each\(\) \{ return items\(\); \},/);
}

{
  const { code } = ok(
    `import { Text, View, defineTheme, signal } from "@apus/runtime";
    const DARK = defineTheme({ surface: "#0f1115", accent: "#3b6fe0", fg: "#d9e0ea" });
    export default function Themed() {
      const active = signal(true);
      return (
        <View tokens={DARK} data-active={active()}
          class="group flex-row items-center gap-2 px-2.5 py-2 rounded-md border-l-2 border-transparent hover:bg-surface data-[active]:border-accent transition duration-140 ease-out">
          <Text class="text-sm text-fg group-data-[active]:font-bold">Hello</Text>
        </View>
      );
    }`,
    { filename: "Themed.tsx" }
  );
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
  const diagnostics = diagCodes(
    `import { Text, View, defineTheme } from "@apus/runtime";
    const THEME = defineTheme({ surface: "#000000", accent: "#2563eb" });
    export default function BadClasses() {
      return <View tokens={THEME} class="flex-roow bg-surfce bogus:bg-accent"><Text>err</Text></View>;
    }`,
    "BadClasses.tsx"
  );
  assert.ok(diagnostics.some((d) => d.code === "APUS_CLASS_UNKNOWN" && d.message.includes("flex-row")));
  assert.ok(diagnostics.some((d) => d.code === "APUS_TOKEN_UNKNOWN" && d.message.includes("surface")));
  assert.ok(diagnostics.some((d) => d.code === "APUS_CLASS_UNKNOWN" && d.message.includes("bogus:")));
}

{
  const diagnostics = diagCodes(
    `export default function LegacyTag() { return <view><text>old</text></view>; }`,
    "LegacyTag.tsx"
  );
  assert.ok(diagnostics.some((d) => d.code === "APUS_INTRINSIC_REMOVED" && d.message.includes("<View>")));
  assert.ok(diagnostics.some((d) => d.code === "APUS_INTRINSIC_REMOVED" && d.message.includes("<Text>")));
}

{
  const { code, map } = ok(
    `import { Text, View, signal } from "@apus/runtime";
    interface BadgeProps { label: string; }
    function Badge(props: BadgeProps) { return <View><Text>{props.label}</Text></View>; }
    export default function App() {
      const count = signal(0);
      const label = signal("Live");
      return <View class="p-2"><Badge label={label()} /><Text>{count()}</Text></View>;
    }`,
    { filename: "App.tsx" }
  );
  assert.ok(code.length > 0);
  assert.equal(typeof map, "string");
  const parsed = JSON.parse(map);
  assert.equal(parsed.version, 3);
  assert.ok(parsed.mappings.length > 0);
  assert.ok(parsed.sources.includes("App.tsx"));
}

{
  const diagnostics = diagCodes(
    `import { Text, View } from "@apus/runtime";
    function Badge(props: { label: string }) { return <View><Text>{props.label}</Text></View>; }
    export default function App() { return <View><Badge label={42} /></View>; }`,
    "WrongProp.tsx"
  );
  assert.equal(diagnostics.length, 1);
  assert.equal(diagnostics[0].code, 2322);
  assert.match(diagnostics[0].message, /number.*string/);
  assert.equal(diagnostics[0].line, 3);

  const unknown = diagCodes(
    `import { Text, signal, notARealExport } from "@apus/runtime";
    export default function App() {
      const count = signal(0);
      return <Text>{count()}{String(notARealExport)}</Text>;
    }`,
    "UnknownExport.tsx"
  );
  assert.equal(unknown.length, 1);
  assert.equal(unknown[0].code, 2305);
  assert.match(unknown[0].message, /notARealExport/);
}

{
  const diagnostics = diagCodes(
    `import { View } from "@apus/runtime";\nexport default function Bad() {\n  return <View style="padding: 4px; bogus-prop: 1px" />;\n}`,
    "BadStyleString.tsx"
  );
  assert.equal(diagnostics.length, 1);
  assert.equal(diagnostics[0].code, "APUS_STYLE_UNKNOWN");
  assert.equal(diagnostics[0].message, "unknown style property `bogus-prop`");
  assert.equal(diagnostics[0].line, 3);
}

{
  const src = `import { Text, View, signal } from "@apus/runtime";
    const theme = signal("dark");
    function Row() { const local = signal(1); return <Text>{local()}</Text>; }
    export default function App() {
      const count = signal<number>(0);
      return <View><Text>{theme()}:{count()}</Text><Row /></View>;
    }`;
  const first = ok(src, { filename: "HmrApp.tsx", hmr: true, reuseProgram: true });
  assert.match(first.code, /__hmrSignal as __apus___hmrSignal/);
  assert.match(first.code, /__apus___hmrSignal\("module:theme#0",\s*"dark"\)/);
  assert.match(first.code, /__apus___hmrSignal\("App:count#0",\s*0\)/);
  assert.doesNotMatch(first.code, /__apus___hmrSignal\("Row:local/);

  const second = ok(src.replace("dark", "light"), { filename: "HmrApp.tsx", hmr: true, reuseProgram: true });
  assert.match(second.code, /__apus___hmrSignal\("module:theme#0",\s*"light"\)/);
}

{
  const { code } = ok(
    `import { Text, View } from "@apus/runtime";
    import type { ApusChild } from "@apus/runtime";
    function Card(props: { children?: ApusChild }) { return <View>{props.children}</View>; }
    export default function App() { return <Card><Text>Lazy</Text></Card>; }`,
    { filename: "LazyChildren.tsx" }
  );
  assert.ok(code.includes('Card({ children: () => [Text({ children: "Lazy" })] })'));
}

withDir("apus-bundle-", (dir) => {
  writeFileSync(
    join(dir, "widget.tsx"),
    `import { Text, View } from "@apus/runtime";
export function Widget({ label }: { label: string }) { return <View><Text>{label}</Text></View>; }`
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
  assert.ok(!result.code.includes("data-apus-source"));
  const traced = bundleTsx(join(dir, "app.tsx"), { sourceLocations: true });
  assert.deepEqual(traced.diagnostics, []);
  assert.ok(traced.code.includes('"data-apus-source": "./app.tsx:5:10"'));
  assert.ok(traced.code.includes('"data-apus-source": "./widget.tsx:2:69"'));
  assert.ok(!traced.code.includes("./app.tsx:5:16"));
  assert.ok(map.mappings.length > 0);

  writeFileSync(join(dir, "missing.tsx"), `import { View } from "@apus/runtime"; import { Nope } from "./nope"; export default function App() { return <View><Nope /></View>; }`);
  const missing = bundleTsx(join(dir, "missing.tsx"));
  assert.ok(missing.diagnostics.some((d) => d.code === "APUS_MODULE_UNKNOWN" && d.message.includes("./nope")));
});

{
  const { code } = ok(
    `import { Text, View, signal } from "@apus/runtime";
    export default function TextSpace() {
      const name = signal("Ada");
      const n = signal(2);
      return (
        <View>
          <Text>Hello {name()}!</Text>
          <Text>({n()})</Text>
          <Text>tab:{n()}</Text>
          <Text>
            Hello
            {name()}
          </Text>
          <Text>
            {name()} world
          </Text>
        </View>
      );
    }`,
    { filename: "TextSpace.tsx" }
  );
  assert.match(code, /return "Hello " \+ name\(\) \+ "!";/);
  assert.match(code, /return "\(" \+ n\(\) \+ "\)";/);
  assert.match(code, /return "tab:" \+ n\(\);/);
  assert.match(code, /return "Hello" \+ name\(\);/);
}

{
  const diagnostics = diagCodes(
    `import { Text, View, signal } from "@apus/runtime";
    export default function BadText() {
      const s = signal("x");
      return <View>hello<View>{s()}</View></View>;
    }`,
    "BadText.tsx"
  );
  assert.ok(diagnostics.some((d) => d.code === "APUS_TEXT_CHILD" && d.message.includes("<View>")));
}

{
  const { code, diagnostics } = compileTsx(
    `import { View, signal } from "@apus/runtime";
    export default function DynamicClass() {
      const tone = signal("red");
      return (
        <View>
          <View class="p-2" />
          <View class={["p-1", tone() === "red" && "bg-red-500"]} />
          <View class={tone()} />
        </View>
      );
    }`,
    { filename: "DynamicClass.tsx" }
  );
  assert.ok(diagnostics.some((d) => d.code === "APUS_CLASS_DYNAMIC"));
  assert.match(code, /tone\(\) === "red" && \{ b:/);
}

withDir("apus-dynimport-", (dir) => {
  writeFileSync(join(dir, "lazy.ts"), `export const value = 42;`);
  writeFileSync(
    join(dir, "app.tsx"),
    `import { Text, View } from "@apus/runtime";
export default function App() {
  const load = () => import("./lazy");
  return <View><Text>ok</Text></View>;
}`
  );
  const result = bundleTsx(join(dir, "app.tsx"));
  assert.equal(result.diagnostics.length, 0, JSON.stringify(result.diagnostics));
  assert.match(result.code, /__apus_define\("\.\/lazy\.ts"/);
  assert.match(result.code, /__apus_define\("\.\/app\.tsx", \{[^}]*"\.\/lazy":"\.\/lazy\.ts"/);
});

{
  const { code } = ok(`import { View, type ClassValue } from "@apus/runtime";
    const surface = "p-4 rounded-lg" as const;
    function Card(props: { class?: ClassValue }) { return <View class={[surface, props.class]} />; }
    export default function App() { return <Card class="md:dark:hover:bg-[#abcdef]" />; }`);
  assert.match(code, /"padding", "16px"/);
  assert.match(code, /"min-width:768", "dark", "hover"/);
  assert.ok(code.includes("get class()"));
}

withDir("apus-theme-", (dir) => {
  writeFileSync(join(dir, "child.tsx"), `import { View } from "@apus/runtime";
    export const Child = () => <View class="bg-accent text-accnet" disabled="yes" />;`);
  writeFileSync(join(dir, "app.tsx"), `import { defineTheme } from "@apus/runtime";
    import { Child } from "./child";
    const theme = defineTheme({ accent: "#123456" });
    export default Child;`);
  const { diagnostics } = bundleTsx(join(dir, "app.tsx"));
  assert.ok(diagnostics.some(d => d.file === "./child.tsx" && d.code === 2322));
  assert.deepEqual(diagnostics.filter(d => d.code === "APUS_TOKEN_UNKNOWN").map(d => d.file), ["./child.tsx"]);
});

{
  const { diagnostics } = compileTsx(`<View {...{ class: "p-4" }} class="bg-blue-500 text-red-500">
    {rows().map(row => <Text>{row}</Text>)}
  </View>`, { check: false });
  assert.equal(diagnostics.filter(d => d.code === "APUS_TOKEN_UNKNOWN").length, 2);
  assert.ok(diagnostics.some(d => d.code === "APUS_CLASS_SPREAD"));
  assert.ok(diagnostics.some(d => d.code === "APUS_REACTIVE_MAP" && d.message.includes("<For")));
}

{
  ok(`import { View, Text, defineTheme as palette } from "@apus/runtime";
    const tokens = { ink: "#101010" };
    const theme = palette({ ...tokens, line: "#eeeeee" });
    const label = "text-ink leading-6 tracking-tight truncate";
    export default function App() {
      return <View tokens={theme} class="border-line">
        {Object.keys(tokens).map(key => <Text class={label}>{key}</Text>)}
      </View>;
    }`);
  assert.deepEqual(compileClassString("font-medium").base, [["font-weight", "500"]]);
  const { base } = compileClassString("leading-6 tracking-tight truncate");
  assert.deepEqual(base, [["line-height", "24px"], ["letter-spacing", "-0.4px"], ["text-overflow", "ellipsis"]]);
}

withDir("apus-images-", (dir) => {
  const entry = join(dir, "app.tsx");
  const svg = join(dir, "logo.svg");
  const png = join(dir, "photo.png");
  const logo = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"/>');
  const photo = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=", "base64");
  writeFileSync(svg, logo);
  writeFileSync(png, photo);
  writeFileSync(entry, `import { Image, View } from "@apus/runtime";
    import { Search } from "@apus/icons";
    import logo from "./logo.svg";
    import photo from "./photo.png";
    export default function App() {
      return <View><Search size={16} /><Image src={logo} /><Image src={photo} /></View>;
    }`);
  const result = bundleTsx(entry, { hmr: true });
  assert.deepEqual(result.diagnostics, []);
  assert.ok(result.modules.includes(svg) && result.modules.includes(png));
  assert.ok(result.modules.includes(join(import.meta.dirname, "../../apus-icons/src/index.tsx")));
  assert.ok(result.code.includes(`data:image/svg+xml;base64,${logo.toString("base64")}`));
  assert.ok(result.code.includes(`data:image/png;base64,${photo.toString("base64")}`));
  const errors = diagCodes('import logo from "./logo.svg"; const bad: number = logo;', entry);
  assert.ok(errors.some(d => d.code === 2322));
});

console.log("[ok] @apus/compiler TSX transformer tests passed");
