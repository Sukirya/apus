import assert from "node:assert/strict";
import { compileTsx } from "./compiler.mjs";

{
  const src = `
    import { signal, memo } from "@apus/runtime";

    function Badge(props: { label: string }) {
      return <view style="padding: 4px"><text>{props.label}</text></view>;
    }

    export default function Counter() {
      const count = signal(0);
      const doubled = memo(() => count() * 2);
      return (
        <view style="padding: 16px">
          <Badge label="Live" />
          <text style="font-size: 20px">Count: {count()} ({doubled()})</text>
          <view onClick={() => count.update((n: number) => n + 1)}>
            <text>+1</text>
          </view>
        </view>
      );
    }
  `;

  const { code, diagnostics } = compileTsx(src, { filename: "Counter.tsx" });
  assert.equal(diagnostics.length, 0);
  assert.match(code, /import \{ view as __apus_view, text as __apus_text, mount as __apus_mount \} from "@apus\/runtime";/);
  assert.match(code, /Badge\(\{ label: "Live" \}\)/);
  assert.match(code, /__apus_text\(\(\) =>/);
  assert.match(code, /__apus_text\("\+1"\)/);
  assert.match(code, /__apus_mount\(Counter\);/);
  assert.doesNotMatch(code, /: number/);
}

{
  const bad = `export default function Broken() { return <view>; }`;
  const { diagnostics } = compileTsx(bad, { filename: "Broken.tsx" });
  assert.ok(diagnostics.length > 0);
  assert.ok(diagnostics[0].line > 0);
}

{
  const src = `
    import { For, Show, signal } from "@apus/runtime";
    export default function ListDemo() {
      const open = signal(false);
      const items = signal([{ id: 1, name: "A" }]);
      return (
        <view>
          <Show when={open()} fallback={<text>Off</text>}>
            <text>On</text>
          </Show>
          <For each={items()} key={(x) => x.id}>
            {(item) => <text>{item().name}</text>}
          </For>
        </view>
      );
    }
  `;
  const { code, diagnostics } = compileTsx(src, { filename: "ListDemo.tsx" });
  assert.equal(diagnostics.length, 0);
  assert.match(code, /Show\(\{ when: \(\) => open\(\), fallback: \(\) => __apus_text\("Off"\), children: \(\) => \[__apus_text\("On"\)\] \}\)/);
  assert.match(code, /For\(\{ each: \(\) => items\(\),/);
}

{
  const src = `
    import { signal } from "@apus/runtime";

    interface BadgeProps {
      label: string;
    }

    function Badge(props: BadgeProps) {
      return <view><text>{props.label}</text></view>;
    }

    export default function App() {
      const count = signal(0);
      const label = signal("Live");
      return (
        <view style="padding: 8px">
          <Badge label={label()} />
          <text>{count()}</text>
        </view>
      );
    }
  `;
  const { code, map, diagnostics } = compileTsx(src, { filename: "App.tsx" });
  assert.equal(diagnostics.length, 0);
  assert.ok(code.length > 0);
  assert.equal(typeof map, "string");
  const parsed = JSON.parse(map);
  assert.equal(parsed.version, 3);
  assert.ok(parsed.mappings.length > 0);
  assert.ok(parsed.sources.includes("App.tsx"));
}

{
  const wrongProp = `
    function Badge(props: { label: string }) {
      return <view><text>{props.label}</text></view>;
    }
    export default function App() {
      return <view><Badge label={42} /></view>;
    }
  `;
  const { diagnostics } = compileTsx(wrongProp, { filename: "WrongProp.tsx" });
  assert.equal(diagnostics.length, 1);
  assert.equal(diagnostics[0].code, 2322);
  assert.match(diagnostics[0].message, /number.*string/);
  assert.equal(diagnostics[0].line, 6);
  assert.ok(diagnostics[0].column > 0);

  const unknownExport = `
    import { signal, notARealExport } from "@apus/runtime";
    export default function App() {
      const count = signal(0);
      return <text>{count()}{String(notARealExport)}</text>;
    }
  `;
  const unknown = compileTsx(unknownExport, { filename: "UnknownExport.tsx" });
  assert.equal(unknown.diagnostics.length, 1);
  assert.equal(unknown.diagnostics[0].code, 2305);
  assert.match(unknown.diagnostics[0].message, /notARealExport/);
  assert.equal(unknown.diagnostics[0].line, 2);
  assert.ok(unknown.diagnostics[0].column > 0);

  const runtimeMisuse = `
    import { signal } from "@apus/runtime";
    export default function App() {
      const count = signal(0);
      count.set("not a number");
      return <text>{count()}</text>;
    }
  `;
  const misuse = compileTsx(runtimeMisuse, { filename: "RuntimeMisuse.tsx" });
  assert.equal(misuse.diagnostics.length, 1);
  assert.equal(misuse.diagnostics[0].code, 2345);
  assert.equal(misuse.diagnostics[0].line, 5);
  assert.ok(misuse.diagnostics[0].column > 0);
}

{
  const src = `
    import { signal } from "@apus/runtime";
    export default function App() {
      const broken: number = "wrong";
      const s = signal(0);
      return <view style="padding: 4px"><text>{s()}{broken}</text></view>;
    }
  `;
  const { diagnostics } = compileTsx(src, { filename: "Sorted.tsx" });
  assert.ok(diagnostics.length >= 1);
  for (let i = 1; i < diagnostics.length; i++) {
    const prev = diagnostics[i - 1];
    const cur = diagnostics[i];
    assert.ok(prev.line < cur.line || (prev.line === cur.line && prev.column <= cur.column));
  }
}

{
  const src = `
    export default function Styled() {
      return (
        <view style="padding: 8px; background-color: #ffffff; flex-direction: row; gap: 4px">
          <text style={{ color: "#111111", "font-size": "14px", "background-color": "#222222" }}>ok</text>
        </view>
      );
    }
  `;
  const { diagnostics } = compileTsx(src, { filename: "ValidStyles.tsx" });
  assert.equal(diagnostics.length, 0);
}

{
  const src = `export default function Bad() {\n  return <view style="padding: 4px; bogus-prop: 1px">ok</view>;\n}`;
  const { diagnostics } = compileTsx(src, { filename: "BadStyleString.tsx" });
  assert.equal(diagnostics.length, 1);
  assert.equal(diagnostics[0].code, "APUS_STYLE_UNKNOWN");
  assert.equal(diagnostics[0].message, "unknown style property `bogus-prop`");
  assert.equal(diagnostics[0].line, 2);
  assert.equal(diagnostics[0].column, src.split("\n")[1].indexOf("style") + 1);
}

{
  const src = [
    "export default function Bad() {",
    '  return <view style={{ padding: 4, bogus: "x", "not-real": 1 }}>ok</view>;',
    "}",
  ].join("\n");
  const line = src.split("\n")[1];
  const { diagnostics } = compileTsx(src, { filename: "BadStyleObject.tsx" });
  assert.deepEqual(
    diagnostics.map((d) => ({
      code: d.code,
      message: d.message,
      line: d.line,
      column: d.column,
    })),
    [
      {
        code: "APUS_STYLE_UNKNOWN",
        message: "unknown style property `bogus`",
        line: 2,
        column: line.indexOf("bogus") + 1,
      },
      {
        code: "APUS_STYLE_UNKNOWN",
        message: "unknown style property `not-real`",
        line: 2,
        column: line.indexOf('"not-real"') + 1,
      },
    ]
  );
}

{
  const src = `
    import { signal } from "@apus/runtime";
    export default function Dynamic() {
      const styles = signal("bogus: 1px");
      const raw = "not-real: 2px";
      const custom: Record<string, string> = { alsoBogus: "3px" };
      const pick = () => "nope: 4px";
      return (
        <view style={styles()}>
          <text style={raw}>a</text>
          <text style={pick()}>b</text>
          <view style={() => "nope: 5px"}>c</view>
          <view style={{ ...custom, color: "#fff" }}>d</view>
        </view>
      );
    }
  `;
  const { diagnostics } = compileTsx(src, { filename: "DynamicStyles.tsx" });
  assert.equal(diagnostics.length, 0);
}

{
  const src = [
    "export default function Computed() {",
    '  const raw = "not-real";',
    '  return <view style={{ [raw]: "1px" }}>ok</view>;',
    "}",
  ].join("\n");
  const { diagnostics } = compileTsx(src, { filename: "ComputedStyle.tsx" });
  assert.ok(diagnostics.some((d) => d.code === 2353));
  assert.ok(!diagnostics.some((d) => d.code === "APUS_STYLE_UNKNOWN"));
}

console.log("[ok] @apus/compiler TSX transformer tests passed");
