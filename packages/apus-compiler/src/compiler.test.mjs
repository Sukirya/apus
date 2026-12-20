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

console.log("[ok] @apus/compiler TSX transformer tests passed");
