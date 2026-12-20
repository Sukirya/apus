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

console.log("[ok] @apus/compiler TSX transformer tests passed");
