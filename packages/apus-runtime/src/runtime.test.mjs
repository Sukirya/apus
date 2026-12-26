import assert from "node:assert/strict";
import {
  __hmrSignal,
  AbortController,
  batch,
  blur,
  copyText,
  createContext,
  createResource,
  createRoot,
  defineTheme,
  effect,
  ErrorBoundary,
  fetch,
  focus,
  For,
  Input,
  measure,
  memo,
  mount,
  onCleanup,
  Portal,
  ScrollView,
  Show,
  signal,
  splitProps,
  streamSSE,
  Text,
  useContext,
  View,
  VirtualFor,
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
    View({
      style: "padding: 16px",
      children: [
        Text({ get children() { return `Count: ${count()} (x2=${doubled()})`; } }),
        View({
          onClick: () => count.update((n) => n + 1),
          children: [Text({ children: "+1" })],
        }),
      ],
    })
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
      fallback: () => Text({ children: "Hidden" }),
      children: () => {
        branchMounts += 1;
        onCleanup(() => {
          branchCleanups += 1;
        });
        return Text({ children: "Shown" });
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
        return Text({ get children() { return item().label; } });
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
    View({
      children: [
        View({
          onPointerDown: (e) => last.push(["view", e.x, e.y]),
          onKeyDown: (k) => last.push(["view", k]),
          children: [Text({ children: "Panel" })],
        }),
        Input({
          onPointerDown: (e) => last.push(["input", e.x, e.y]),
          onKeyDown: (k) => last.push(["input", k]),
        }),
      ],
    })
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
    View({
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
  const inlineOp = committed[0].find((op) => op.op === "setInlineStyle");
  assert.deepEqual(inlineOp.decls, [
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

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);
  const ThemeCtx = createContext("fallback");
  const count = signal(1);
  const theme = defineTheme({ bg: "#0f1115" });
  const seen = [];

  const [picked, rest] = splitProps(
    {
      get count() {
        return count();
      },
      label: "ok",
    },
    ["label"]
  );
  assert.equal(picked.label, "ok");
  assert.equal(rest.count, 1);
  count.set(2);
  assert.equal(rest.count, 2);

  const dispose = mount(() =>
    ThemeCtx.Provider({
      value: "dark",
      children: () => {
        seen.push(useContext(ThemeCtx));
        return ScrollView({
          tokens: theme,
          "data-active": true,
          disabled: false,
          class: [
            { b: [["gap", "8px"]], v: [[["hover"], "background", "var(--bg)"]], g: 1 },
            false,
            { b: [["padding", "4px"]], v: [] },
          ],
        });
      },
    })
  );
  assert.deepEqual(seen, ["dark"]);
  assert.equal(useContext(ThemeCtx), "fallback");
  const ops = committed[0];
  const classOp = ops.find((op) => op.op === "setClassStyle");
  assert.deepEqual(classOp.base, [
    ["overflow", "scroll"],
    ["gap", "8px"],
    ["padding", "4px"],
  ]);
  assert.equal(classOp.isGroup, true);
  assert.ok(ops.some((op) => op.op === "setTokens" && op.tokens[0][0] === "bg"));
  assert.ok(ops.some((op) => op.op === "setData" && op.key === "active" && op.value === ""));
  dispose();
  delete globalThis.__apus_commit;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);

  let cleaned = 0;
  let modSigV1 = __hmrSignal("module:theme#0", "dark");
  let appSigV1 = null;
  mount(() => {
    appSigV1 = __hmrSignal("App:count#0", 0);
    onCleanup(() => {
      cleaned += 1;
    });
    return View({ children: [Text({ get children() { return `${modSigV1()}:${appSigV1()}`; } })] });
  });
  modSigV1.set("light");
  appSigV1.set(42);
  const firstRootId = committed[0].find((op) => op.op === "setRoot").id;

  globalThis.__apus_hmr_prepare();
  const modSigV2 = __hmrSignal("module:theme#0", "dark");
  let appSigV2 = null;
  const disposeV2 = mount(() => {
    appSigV2 = __hmrSignal("App:count#0", 0);
    return View({ children: [Text({ get children() { return `v2:${modSigV2()}:${appSigV2()}`; } })] });
  });
  assert.equal(cleaned, 1);
  assert.equal(modSigV2(), "light");
  assert.equal(appSigV2(), 42);
  const reloadBatch = committed[committed.length - 1];
  assert.ok(reloadBatch.some((op) => op.op === "remove" && op.id === firstRootId));
  assert.ok(reloadBatch.some((op) => op.op === "setText" && op.text === "v2:light:42"));

  const beforeBroken = committed.length;
  globalThis.__apus_hmr_prepare();
  __hmrSignal("module:theme#0", "dark");
  assert.throws(() => {
    mount(() => {
      throw new Error("broken render");
    });
  }, /broken render/);
  assert.equal(committed.length, beforeBroken);

  globalThis.__apus_hmr_prepare();
  const modSigV3 = __hmrSignal("module:theme#0", "dark");
  let appSigV3 = null;
  const disposeV3 = mount(() => {
    appSigV3 = __hmrSignal("App:count#0", 0);
    return View({ children: [Text({ children: "recovered" })] });
  });
  assert.equal(modSigV3(), "light");
  assert.equal(appSigV3(), 42);
  disposeV2();
  disposeV3();
  delete globalThis.__apus_commit;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);
  globalThis.__apus_measure = (id) => ({ x: 10, y: 20, width: 100, height: 40, scrollY: 0, scrollHeight: 40, id });

  let triggerRef = null;
  const log = [];
  const dispose = mount(() =>
    View({
      role: "main",
      "aria-label": "Workspace",
      onClick: (e) => log.push(["parent", e.currentTarget, e.target]),
      children: [
        View({
          ref: (el) => {
            triggerRef = el;
          },
          role: "button",
          "aria-expanded": true,
          onClick: (e) => {
            log.push(["child", e.currentTarget, e.target]);
            e.stopPropagation();
            e.preventDefault();
          },
        }),
        Portal({
          anchor: triggerRef,
          placement: "bottom-start",
          offset: 6,
          flip: true,
          trapFocus: true,
          restoreFocus: true,
          role: "dialog",
          "aria-modal": true,
          onPointerDownOutside: () => log.push(["outside"]),
          onScroll: (e) => log.push(["scroll", e.scrollY]),
          onResize: (e) => log.push(["resize", e.width, e.height]),
        }),
      ],
    })
  );

  const flat = committed.flat();
  assert.ok(flat.some((op) => op.op === "setRole" && op.role === "dialog"));
  assert.ok(flat.some((op) => op.op === "setAria" && op.key === "modal" && op.value === "true"));
  assert.ok(flat.some((op) => op.op === "setFocusTrap" && op.enabled === true && op.restoreFocus === true));
  const portalOp = flat.find((op) => op.op === "setPortal");
  assert.equal(portalOp.enabled, true);
  assert.equal(portalOp.anchor.target, triggerRef.id);
  assert.equal(portalOp.anchor.placement, "bottom-start");
  assert.equal(portalOp.anchor.offset, 6);
  assert.equal(portalOp.anchor.flip, true);

  assert.equal(triggerRef.getBoundingRect().width, 100);
  assert.equal(measure(triggerRef).height, 40);
  focus(triggerRef);
  blur();
  assert.ok(committed.flat().some((op) => op.op === "focus" && op.id === triggerRef.id));
  assert.ok(committed.flat().some((op) => op.op === "focus" && op.id === null));

  const clickOps = flat.filter((op) => op.op === "setEvent" && op.event === "click");
  const childClick = clickOps.find((op) => op.id === triggerRef.id);
  const parentClick = clickOps.find((op) => op.id !== triggerRef.id);
  const prevented = globalThis.__apus_dispatch_event(
    "click",
    triggerRef.id,
    [
      [childClick.id, childClick.handler],
      [parentClick.id, parentClick.handler],
    ],
    { x: 12, y: 24 }
  );
  assert.equal(prevented, true);
  assert.deepEqual(log, [["child", triggerRef.id, triggerRef.id]]);

  dispose();
  assert.equal(triggerRef, null);
  delete globalThis.__apus_commit;
  delete globalThis.__apus_measure;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);

  const dispose = mount(() =>
    View({
      children: () => [
        View({
          children: [() => Text({ children: "Lazy component child" })],
        }),
      ],
    })
  );

  const ops = committed.flat();
  const createText = ops.find((op) => op.op === "create" && op.kind === "text");
  assert.ok(createText, "lazy function children should create text nodes");
  assert.ok(
    ops.some((op) => op.op === "appendChild" && op.child === createText.id),
    "lazy function children should attach created nodes"
  );

  dispose();
  delete globalThis.__apus_commit;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);
  const items = signal(["a", "b", "c"]);
  const created = [];
  const cleaned = [];
  const dispose = mount(() =>
    For({
      each: () => items(),
      children: (item) => {
        const v = item();
        created.push(v);
        onCleanup(() => cleaned.push(v));
        return Text({ get children() { return item(); } });
      },
    })
  );
  assert.deepEqual(created, ["a", "b", "c"]);
  items.set(["c", "b", "a"]);
  assert.deepEqual(created, ["a", "b", "c"]);
  assert.deepEqual(cleaned, []);
  const orderOps = committed[committed.length - 1].filter((op) => op.op === "insertChild");
  assert.ok(orderOps.some((op) => op.index === 0));
  assert.ok(orderOps.some((op) => op.index === 2));
  dispose();
  assert.deepEqual(cleaned.sort(), ["a", "b", "c"]);
  delete globalThis.__apus_commit;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);
  const items = signal(Array.from({ length: 100 }, (_, i) => `row-${i}`));
  const created = [];
  const dispose = mount(() =>
    VirtualFor({
      each: () => items(),
      itemHeight: 20,
      overscan: 0,
      children: (item) => {
        created.push(item());
        return Text({ get children() { return item(); } });
      },
    })
  );
  const resizeHandler = committed
    .flat()
    .find((op) => op.op === "setEvent" && op.event === "resize");
  globalThis.__apus_dispatch(resizeHandler.handler, { width: 300, height: 60 });
  created.length = 0;
  items.set(Array.from({ length: 100 }, (_, i) => `row-${i}`));
  assert.ok(created.length <= 5, `created ${created.length}`);
  const scrollHandler = committed
    .flat()
    .find((op) => op.op === "setEvent" && op.event === "scroll");
  const before = committed.length;
  globalThis.__apus_dispatch(scrollHandler.handler, { scrollY: 400, scrollHeight: 2000, viewportHeight: 60 });
  assert.ok(committed.length > before);
  const removed = committed.slice(before).flat().filter((op) => op.op === "remove");
  assert.ok(removed.length > 0);
  const spacer = committed.flat().find((op) => op.op === "setInlineStyle" && op.decls.some(([k, v]) => k === "height" && v === "2000px"));
  assert.ok(spacer);
  dispose();
  delete globalThis.__apus_commit;
}

{
  const items = Array.from({ length: 10_000 }, (_, i) => i);
  const tick = signal(0);
  const observed = [];
  const clicked = [];
  const live = new Map();
  const handlers = new Map();
  let scroll;
  let commits = 0;
  globalThis.__apus_commit = (ops) => {
    commits++;
    for (const op of ops) {
      if (op.op !== "setEvent") continue;
      if (op.event === "scroll") scroll = op.handler;
      if (op.event === "click") handlers.set(op.id, op.handler);
    }
  };

  const dispose = mount(() => VirtualFor({
    each: items, itemHeight: 20, viewportHeight: 60, overscan: 0,
    children(item) {
      const key = item();
      const ref = {};
      const id = View({ ref, onClick: () => clicked.push(key) });
      assert.ok(!live.has(key));
      live.set(key, { id, ref });
      effect(() => {
        tick();
        observed.push(key);
      });
      onCleanup(() => assert.ok(live.delete(key), `duplicate cleanup for row ${key}`));
      return id;
    },
  }));

  function checkWindow(expected, previous) {
    assert.deepEqual([...live.keys()].sort((a, b) => a - b), expected);
    for (const [key, row] of previous) {
      if (live.has(key)) {
        assert.equal(live.get(key), row);
      } else {
        assert.equal(row.ref.current, null);
        globalThis.__apus_dispatch(handlers.get(row.id));
      }
    }
    for (const key of expected) {
      const row = live.get(key);
      assert.ok(row.ref.current);
      globalThis.__apus_dispatch(handlers.get(row.id));
    }
    assert.deepEqual(clicked.splice(0), expected);
    observed.length = 0;
    tick.update(n => n + 1);
    assert.deepEqual(observed.sort((a, b) => a - b), expected);
  }

  checkWindow([0, 1, 2], []);
  for (let round = 0; round < 50; round++) {
    for (const first of [1, 5000, 9997, 9996, 0]) {
      const previous = new Map(live);
      globalThis.__apus_dispatch(scroll, { scrollY: first * 20, viewportHeight: 60, scrollHeight: 200_000 });
      checkWindow([first, first + 1, first + 2], previous);
    }
  }
  const previous = new Map(live);
  dispose();
  const afterDispose = commits;
  globalThis.__apus_dispatch(scroll, { scrollY: 400, viewportHeight: 60, scrollHeight: 200_000 });
  for (const handler of handlers.values()) globalThis.__apus_dispatch(handler);
  checkWindow([], previous);
  assert.equal(commits, afterDispose);
  delete globalThis.__apus_commit;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);
  assert.throws(() => View({ class: "p-4" }), /dynamic class strings/);
  const dispose = mount(() =>
    ErrorBoundary({
      fallback: (error) => Text({ children: `caught: ${error.message}` }),
      children: () => {
        throw new Error("boom");
      },
    })
  );
  assert.ok(committed.flat().some((op) => op.op === "setText" && op.text === "caught: boom"));
  dispose();
  delete globalThis.__apus_commit;
}

{
  const committed = [];
  globalThis.__apus_commit = (ops) => committed.push(ops);
  const resource = createResource(() => Promise.resolve(7));
  assert.equal(resource.loading(), true);
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(resource.loading(), false);
  assert.equal(resource.data(), 7);
  assert.equal(resource.error(), null);
  delete globalThis.__apus_commit;
}

console.log("[ok] @apus/runtime reactivity & host batch tests passed");
