import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { bundleTsx } from "../../apus-compiler/src/compiler.mjs";

const entry = new URL("./composition.tsx", import.meta.url);
const { code, diagnostics } = bundleTsx(fileURLToPath(entry));
assert.deepEqual(diagnostics, []);
const runtime = new URL("../../apus-runtime/src/runtime.js", entry);
const ops = [];
globalThis.__apus_commit = batch => ops.push(...batch);
await import("data:text/javascript;base64," + Buffer.from(code.replace("@apus/runtime", runtime.href)).toString("base64"));

const children = parent => ops.filter(o => o.parent === parent && o.op === "appendChild").map(o => o.child);
const text = id => ops.findLast(o => o.id === id && o.op === "setText")?.text;
const label = id => ops.find(o => o.id === id && o.op === "setAria" && o.key === "label")?.value;
const dispatch = (id, event, arg) => globalThis.__apus_dispatch(ops.find(o => o.id === id && o.event === event).handler, arg);
const [add, clear, field] = children(ops.find(o => o.op === "setRoot").id);
assert.deepEqual(children(add).map(text), ["+", "New"]);
assert.equal(label(add), "Add");
assert.equal(label(clear), "Clear");
assert.deepEqual(children(clear).map(text), ["x"]);
assert.deepEqual(children(field).map(text), ["$", "initial", "USD"]);
const input = children(field)[1];
dispatch(input, "input", "25");
assert.equal(text(input), "25");
dispatch(clear, "click", {});
assert.equal(text(input), "");
