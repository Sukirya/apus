import assert from "node:assert/strict";
import {
  AbortController,
  batch,
  copyText,
  createRoot,
  effect,
  fetch,
  For,
  input,
  memo,
  mount,
  onCleanup,
  Show,
  signal,
  streamSSE,
  text,
  view,
  WebSocket,
} from "./runtime.js";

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
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);

  const last = [];
  const dispose = mount(() =>
    view(
      {},
      view(
        { onPointerDown: (e) => last.push(["view", e.x, e.y]), onKeyDown: (k) => last.push(["view", k]) },
        text("Panel")
      ),
      input({ onPointerDown: (e) => last.push(["input", e.x, e.y]), onKeyDown: (k) => last.push(["input", k]) })
    )
  );
  const events = committed.flat().filter((op) => op.op === "setEvent").map((op) => op.event);
  assert.ok(events.includes("pointerdown"));
  assert.ok(events.includes("keydown"));

  const pointerHandlers = committed.flat().filter((op) => op.op === "setEvent" && op.event === "pointerdown");
  const keyHandlers = committed.flat().filter((op) => op.op === "setEvent" && op.event === "keydown");
  assert.equal(pointerHandlers.length, 2);
  assert.equal(keyHandlers.length, 2);

  globalThis.__apus_dispatch(pointerHandlers[0].handler, { x: 4, y: 9 });
  globalThis.__apus_dispatch(keyHandlers[0].handler, "tab");
  globalThis.__apus_dispatch(pointerHandlers[1].handler, { x: 1, y: 2 });
  globalThis.__apus_dispatch(keyHandlers[1].handler, "undo");
  assert.deepEqual(last, [
    ["view", 4, 9],
    ["view", "tab"],
    ["input", 1, 2],
    ["input", "undo"],
  ]);

  dispose();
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

{
  const started = [];
  const aborted = [];
  globalThis.__apus_http_start = (req) => started.push(req);
  globalThis.__apus_http_abort = (id) => aborted.push(id);

  const controller = new AbortController();
  let rejection = null;
  const pending = fetch("http://example.test/slow", { signal: controller.signal }).catch((err) => {
    rejection = err;
  });
  assert.equal(started.length, 1);
  assert.equal(rejection, null);
  controller.abort();
  await pending;
  assert.equal(rejection?.name, "AbortError");
  assert.deepEqual(aborted, [started[0].id]);

  globalThis.__apus_http_event({ id: started[0].id, type: "done" });

  const preAborted = new AbortController();
  preAborted.abort();
  const beforeCount = started.length;
  let preRejection = null;
  await fetch("http://example.test/never", { signal: preAborted.signal }).catch((err) => {
    preRejection = err;
  });
  assert.equal(preRejection?.name, "AbortError");
  assert.equal(started.length, beforeCount);

  const beforeSse = started.length;
  const preAbortedSse = streamSSE("http://example.test/sse", {
    signal: controller.signal,
    onError: (err) => assert.equal(err.name, "AbortError"),
  });
  assert.equal(started.length, beforeSse);
  preAbortedSse.close();

  const sseController = new AbortController();
  const sseErrors = [];
  const sseEvents = [];
  const liveSSE = streamSSE("http://example.test/sse", {
    signal: sseController.signal,
    onEvent: (ev) => sseEvents.push(ev),
    onError: (err) => sseErrors.push(err.name),
  });
  const sseId = started[started.length - 1].id;
  sseController.abort();
  assert.deepEqual(sseErrors, ["AbortError"]);
  assert.deepEqual(aborted[aborted.length - 1], sseId);
  globalThis.__apus_http_event({ id: sseId, type: "chunk", data: "data: late\n\n" });
  assert.deepEqual(sseEvents, []);
  liveSSE.close();
  assert.equal(aborted.filter((id) => id === sseId).length, 1);

  delete globalThis.__apus_http_start;
  delete globalThis.__apus_http_abort;
}

{
  const started = [];
  const sent = [];
  const closed = [];
  globalThis.__apus_ws_start = (opts) => started.push(opts);
  globalThis.__apus_ws_send = (id, text) => sent.push([id, text]);
  globalThis.__apus_ws_close = (id, code, reason) => closed.push([id, code, reason]);

  const ws = new WebSocket("ws://127.0.0.1:9/chat");
  assert.equal(ws.readyState, WebSocket.CONNECTING);
  assert.deepEqual(started, [{ id: ws._id, url: "ws://127.0.0.1:9/chat" }]);

  const events = [];
  ws.onopen = () => events.push("open");
  ws.onmessage = (ev) => events.push(`msg:${ev.data}`);
  ws.onclose = (ev) => events.push(`close:${ev.code}:${ev.reason}`);
  ws.onerror = (ev) => events.push(`err:${ev.message}`);

  const { id } = started[0];
  globalThis.__apus_ws_event({ id, type: "open" });
  assert.equal(ws.readyState, WebSocket.OPEN);
  ws.send("hello");
  assert.deepEqual(sent, [[id, "hello"]]);
  globalThis.__apus_ws_event({ id, type: "message", data: "echo" });
  ws.close(1000, "bye");
  assert.equal(ws.readyState, WebSocket.CLOSING);
  assert.deepEqual(closed, [[id, 1000, "bye"]]);
  ws.close();
  assert.equal(closed.length, 1);
  globalThis.__apus_ws_event({ id, type: "close", code: 1000, reason: "bye" });
  assert.equal(ws.readyState, WebSocket.CLOSED);
  assert.deepEqual(events, ["open", "msg:echo", "close:1000:bye"]);

  const failingEvents = [];
  const failing = new WebSocket("ws://127.0.0.1:9/fail");
  failing.onerror = (ev) => failingEvents.push(`err:${ev.message}`);
  failing.onclose = (ev) => failingEvents.push(`close:${ev.code}:${ev.reason}`);
  globalThis.__apus_ws_event({ id: started[1].id, type: "error", message: "boom" });
  assert.equal(failing.readyState, WebSocket.CLOSED);
  assert.deepEqual(failingEvents, ["err:boom", "close:1006:"]);

  delete globalThis.__apus_ws_start;
  delete globalThis.__apus_ws_send;
  delete globalThis.__apus_ws_close;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);
  const dispose = mount(() =>
    view({
      style: {
        padding: 8,
        gap: 12,
        opacity: 0.5,
        "font-size": 14,
        "z-index": 3,
        "flex-grow": 1,
        "font-weight": 700,
      },
    })
  );
  const styleOps = committed[0]
    .filter((op) => op.op === "setStyle")
    .map((op) => [op.key, op.value]);
  assert.deepEqual(styleOps, [
    ["padding", "8px"],
    ["gap", "12px"],
    ["opacity", "0.5"],
    ["font-size", "14px"],
    ["z-index", "3"],
    ["flex-grow", "1"],
    ["font-weight", "700"],
  ]);
  dispose();
  delete globalThis.__apus_commit;
}

console.log("[ok] @apus/runtime reactivity & host batch tests passed");
