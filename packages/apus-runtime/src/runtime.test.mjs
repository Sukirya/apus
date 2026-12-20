import assert from "node:assert/strict";
import { batch, copyText, createRoot, effect, For, memo, mount, onCleanup, Show, signal, text, view } from "./runtime.js";

{
  const a = signal(1);
  const b = memo(() => a() * 2);
  const c = memo(() => a() * 3);
  let sumRuns = 0;
  const sum = memo(() => {
    sumRuns += 1;
    return b() + c();
  });

  const observed = [];
  const dispose = createRoot((d) => {
    effect(() => {
      observed.push(sum());
    });
    return d;
  });

  assert.deepEqual(observed, [5]);
  assert.equal(sumRuns, 1);

  a.set(2);
  assert.deepEqual(observed, [5, 10]);
  assert.equal(sumRuns, 2);

  batch(() => {
    a.set(3);
    a.set(4);
  });
  assert.deepEqual(observed, [5, 10, 20]);
  assert.equal(sumRuns, 3);

  dispose();
  a.set(5);
  assert.deepEqual(observed, [5, 10, 20]);
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);

  const count = signal(0);
  const doubled = memo(() => count() * 2);
  const dispose = mount(() =>
    view(
      { style: "padding: 16px" },
      text(() => `Count: ${count()} (x2=${doubled()})`),
      view({ onClick: () => count.update((n) => n + 1) }, text("+1"))
    )
  );

  assert.equal(committed.length, 1);
  const setEventOp = committed[0].find((op) => op.op === "setEvent");
  assert.ok(setEventOp);

  globalThis.__apus_dispatch(setEventOp.handler);
  assert.equal(committed.length, 2);
  assert.equal(committed[1].length, 1);
  assert.equal(committed[1][0].op, "setText");
  assert.equal(committed[1][0].text, "Count: 1 (x2=2)");

  dispose();
  delete globalThis.__apus_commit;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);

  const visible = signal(false);
  let branchMounts = 0;
  let branchCleanups = 0;

  const dispose = mount(() =>
    Show({
      when: () => visible(),
      fallback: () => text("Hidden"),
      children: () => {
        branchMounts += 1;
        onCleanup(() => {
          branchCleanups += 1;
        });
        return text("Shown");
      },
    })
  );

  assert.equal(branchMounts, 0);
  assert.equal(branchCleanups, 0);

  visible.set(true);
  assert.equal(branchMounts, 1);
  assert.equal(branchCleanups, 0);

  visible.set(true);
  assert.equal(branchMounts, 1);

  visible.set(false);
  assert.equal(branchCleanups, 1);

  dispose();
  delete globalThis.__apus_commit;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);

  const items = signal([
    { id: "a", label: "Alpha" },
    { id: "b", label: "Beta" },
  ]);
  const created = [];
  const cleaned = [];

  const dispose = mount(() =>
    For({
      each: () => items(),
      key: (m) => m.id,
      children: (item) => {
        const id = item().id;
        created.push(id);
        onCleanup(() => cleaned.push(id));
        return text(() => item().label);
      },
    })
  );

  assert.deepEqual(created, ["a", "b"]);
  assert.deepEqual(cleaned, []);

  items.set([
    { id: "b", label: "Beta-2" },
    { id: "c", label: "Gamma" },
  ]);
  assert.deepEqual(created, ["a", "b", "c"]);
  assert.deepEqual(cleaned, ["a"]);

  const lastBatch = committed[committed.length - 1];
  assert.ok(lastBatch.some((op) => op.op === "remove"));
  assert.ok(lastBatch.some((op) => op.op === "setText" && op.text === "Beta-2"));
  assert.ok(lastBatch.some((op) => op.op === "setText" && op.text === "Gamma"));

  dispose();
  assert.deepEqual(cleaned.sort(), ["a", "b", "c"]);
  delete globalThis.__apus_commit;
}

{
  const copied = [];
  globalThis.__apus_copy_text = (value) => copied.push(value);
  assert.equal(copyText("hello"), true);
  assert.deepEqual(copied, ["hello"]);
  delete globalThis.__apus_copy_text;
  assert.equal(copyText("missing"), false);
}

console.log("[ok] @apus/runtime reactivity & host batch tests passed");
