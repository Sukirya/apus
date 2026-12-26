import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { bundleTsx } from "../../apus-compiler/src/compiler.mjs";

const entry = fileURLToPath(new URL("./gallery.tsx", import.meta.url));
const { code, diagnostics } = bundleTsx(entry, { autoMount: true });
assert.deepEqual(diagnostics, []);
const runtime = new URL("../../apus-runtime/src/runtime.js", import.meta.url);
const ops = [];
globalThis.__apus_commit = batch => ops.push(...batch);
await import("data:text/javascript," + encodeURIComponent(code.replace("@apus/runtime", runtime.href)));
delete globalThis.__apus_commit;

const images = ops.filter(op => op.op === "setSrc");
assert.equal(images.length, 7);
const paths = new Set();
for (const { id, src } of images) {
  assert.ok(src.startsWith("data:image/svg+xml,"));
  const svg = decodeURIComponent(src.split(",")[1]);
  assert.match(svg, /viewBox="0 0 24 24"/);
  paths.add(svg.match(/<path d="([^"]+)"/)[1]);
  const custom = id === images[0].id;
  assert.ok(svg.includes(custom ? 'stroke="#2563eb"' : 'stroke="#1f2937"'));
  const size = custom ? "32px" : "24px";
  const style = ops.find(op => op.id === id && op.op === "setInlineStyle");
  assert.deepEqual(style.decls, [["width", size], ["height", size]]);
  if (custom) {
    const classes = ops.find(op => op.id === id && op.op === "setClassStyle");
    assert.deepEqual(classes.base, [["opacity", "0.8"]]);
  }
}
assert.equal(paths.size, 7);
