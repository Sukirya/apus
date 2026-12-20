let currentObserver = null;
let currentOwner = null;
let batchDepth = 0;
const pendingEffects = new Set();

function track(source) {
  if (!currentObserver) return;
  currentObserver.deps.set(source, source.version);
  source.subs.add(currentObserver);
}

function unsubscribe(comp) {
  for (const src of comp.deps.keys()) {
    src.subs.delete(comp);
  }
  comp.deps.clear();
}

function markDirty(comp) {
  if (comp.kind === "memo") {
    if (comp.dirty) return;
    comp.dirty = true;
    for (const sub of comp.subs) {
      markDirty(sub);
    }
  } else if (comp.kind === "effect") {
    if (!comp.disposed) {
      pendingEffects.add(comp);
    }
  }
}

function flushEffects() {
  if (batchDepth > 0) return;
  while (pendingEffects.size > 0) {
    const queue = Array.from(pendingEffects);
    pendingEffects.clear();
    for (const eff of queue) {
      if (!eff.disposed) {
        runEffect(eff);
      }
    }
  }
  flushOps();
}

function evaluateMemo(m) {
  if (!m.dirty && m.initialized) return m.value;

  if (m.initialized) {
    let anyChanged = false;
    for (const [dep, seenVersion] of m.deps.entries()) {
      if (dep.kind === "memo") {
        evaluateMemo(dep);
      }
      if (dep.version !== seenVersion) {
        anyChanged = true;
        break;
      }
    }
    if (!anyChanged) {
      m.dirty = false;
      return m.value;
    }
  }

  unsubscribe(m);
  const prevObserver = currentObserver;
  currentObserver = m;
  let next;
  try {
    next = m.fn();
  } finally {
    currentObserver = prevObserver;
  }

  m.dirty = false;
  if (!m.initialized || !Object.is(m.value, next)) {
    m.value = next;
    m.version += 1;
  }
  m.initialized = true;
  return m.value;
}

function runCleanup(eff) {
  if (!eff.cleanup) return;
  const fn = eff.cleanup;
  eff.cleanup = null;
  fn();
}

function runOwned(owned) {
  for (const fn of owned) {
    fn();
  }
  owned.length = 0;
}

function runEffect(eff) {
  if (eff.disposed) return;
  runCleanup(eff);
  unsubscribe(eff);
  const prevObserver = currentObserver;
  const prevOwner = currentOwner;
  currentObserver = eff;
  currentOwner = eff;
  try {
    const res = eff.fn();
    if (typeof res === "function") {
      eff.cleanup = res;
    }
  } finally {
    currentObserver = prevObserver;
    currentOwner = prevOwner;
  }
}

function disposeEffect(eff) {
  if (eff.disposed) return;
  eff.disposed = true;
  pendingEffects.delete(eff);
  unsubscribe(eff);
  runCleanup(eff);
  runOwned(eff.owned);
}

export function signal(initial) {
  const state = {
    kind: "signal",
    value: initial,
    version: 0,
    subs: new Set(),
  };

  function read() {
    track(state);
    return state.value;
  }

  read.set = (next) => {
    if (Object.is(state.value, next)) return;
    state.value = next;
    state.version += 1;
    for (const sub of Array.from(state.subs)) {
      markDirty(sub);
    }
    flushEffects();
  };

  read.update = (fn) => {
    read.set(fn(state.value));
  };

  return read;
}

export function memo(fn) {
  const state = {
    kind: "memo",
    fn,
    value: undefined,
    version: 0,
    dirty: true,
    initialized: false,
    deps: new Map(),
    subs: new Set(),
  };

  return function read() {
    const val = evaluateMemo(state);
    track(state);
    return val;
  };
}

export function effect(fn) {
  const eff = {
    kind: "effect",
    fn,
    deps: new Map(),
    cleanup: null,
    disposed: false,
    owned: [],
  };
  const dispose = () => disposeEffect(eff);
  if (currentOwner) {
    currentOwner.owned.push(dispose);
  }
  runEffect(eff);
  return dispose;
}

export function batch(fn) {
  batchDepth += 1;
  try {
    return fn();
  } finally {
    batchDepth -= 1;
    if (batchDepth === 0) {
      flushEffects();
    }
  }
}

export function createRoot(fn) {
  const owner = { owned: [] };
  const dispose = () => runOwned(owner.owned);
  const prev = currentOwner;
  currentOwner = owner;
  try {
    return fn(dispose);
  } finally {
    currentOwner = prev;
  }
}

export function onCleanup(fn) {
  if (currentOwner) {
    currentOwner.owned.push(fn);
  }
}

let nextNodeId = 1;
let nextHandlerId = 1;
const handlers = new Map();
const pendingOps = [];

function enqueueOp(op) {
  pendingOps.push(op);
}

export function flushOps() {
  if (batchDepth > 0 || pendingOps.length === 0) return;
  const ops = pendingOps.splice(0, pendingOps.length);
  if (typeof globalThis.__apus_commit === "function") {
    globalThis.__apus_commit(ops);
  }
}

const UNITLESS_STYLES = new Set(["opacity", "flex-grow", "flex-shrink", "z-index", "font-weight"]);
const POINTER_EVENTS = [
  ["click", "onClick"],
  ["pointerdown", "onPointerDown"],
  ["keydown", "onKeyDown"],
];
const INPUT_EVENTS = [
  ["input", "onInput"],
  ["submit", "onSubmit"],
  ["pointerdown", "onPointerDown"],
  ["keydown", "onKeyDown"],
];

function applyStyleProps(id, style) {
  if (!style) return;
  if (typeof style === "string") {
    for (const part of style.split(";")) {
      const idx = part.indexOf(":");
      if (idx === -1) continue;
      const key = part.slice(0, idx).trim();
      const value = part.slice(idx + 1).trim();
      if (key && value) {
        enqueueOp({ op: "setStyle", id, key, value });
      }
    }
    return;
  }
  for (const [key, value] of Object.entries(style)) {
    if (value === undefined || value === null) continue;
    const cssValue =
      typeof value === "number" && !UNITLESS_STYLES.has(key) ? `${value}px` : String(value);
    enqueueOp({ op: "setStyle", id, key, value: cssValue });
  }
}

function bindValue(value, set) {
  if (typeof value === "function") {
    effect(() => {
      set(value());
      flushOps();
    });
  } else {
    set(value);
  }
}

function bindStyle(id, style) {
  if (!style) return;
  bindValue(style, (next) => applyStyleProps(id, next));
}

function bindText(id, content) {
  bindValue(content, (value) => enqueueOp({ op: "setText", id, text: String(value) }));
}

function bindEvent(id, event, fn) {
  if (typeof fn !== "function") return;
  const handlerId = nextHandlerId++;
  handlers.set(handlerId, fn);
  enqueueOp({ op: "setEvent", id, event, handler: handlerId });
  onCleanup(() => {
    handlers.delete(handlerId);
  });
}

function bindEvents(id, props, events) {
  for (const [event, prop] of events) {
    bindEvent(id, event, props?.[prop]);
  }
}

function createNode(kind, props) {
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind });
  bindStyle(id, props?.style);
  return id;
}

function createContainer(props) {
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind: "view" });
  if (props.style) {
    applyStyleProps(id, props.style);
  }
  return id;
}

export function view(props = {}, ...children) {
  const id = createNode("view", props);
  if (props?.autoScroll) {
    enqueueOp({ op: "setAutoScroll", id, enabled: true });
  }
  bindEvents(id, props, POINTER_EVENTS);
  for (const child of children.flat()) {
    if (typeof child === "number") {
      enqueueOp({ op: "appendChild", parent: id, child });
    }
  }
  return id;
}

export function image(props = {}) {
  const id = createNode("image", props);
  if (props?.src !== undefined) {
    bindValue(props.src, (src) => enqueueOp({ op: "setSrc", id, src: String(src) }));
  }
  bindEvents(id, props, POINTER_EVENTS);
  return id;
}

export function text(content, props = {}) {
  const id = createNode("text", props);
  bindText(id, content);
  return id;
}

function collectNodeIds(value) {
  if (typeof value === "number") return [value];
  if (Array.isArray(value)) return value.flatMap(collectNodeIds);
  return [];
}

export function Show(props = {}) {
  const containerId = createContainer(props);

  const whenFn = typeof props.when === "function" ? props.when : () => props.when;
  let activeBranch = null;
  let activeDispose = null;
  let activeNodes = [];

  const clearBranch = () => {
    if (activeDispose) {
      activeDispose();
      activeDispose = null;
    }
    for (const nid of activeNodes) {
      enqueueOp({ op: "remove", id: nid });
    }
    activeNodes = [];
  };

  effect(() => {
    const cond = Boolean(whenFn());
    const nextBranch = cond ? "then" : "else";
    if (nextBranch === activeBranch) return;
    activeBranch = nextBranch;

    batch(() => {
      clearBranch();
      const source = cond ? props.children : props.fallback;
      if (!source) return;
      createRoot((dispose) => {
        activeDispose = dispose;
        const rendered =
          typeof source === "function"
            ? source()
            : Array.isArray(source)
              ? source.map((c) => (typeof c === "function" ? c() : c))
              : source;
        activeNodes = collectNodeIds(rendered);
        for (const nid of activeNodes) {
          enqueueOp({ op: "appendChild", parent: containerId, child: nid });
        }
      });
    });
  });

  onCleanup(() => {
    clearBranch();
  });

  return containerId;
}

export function For(props = {}) {
  const containerId = createContainer(props);

  const eachFn = typeof props.each === "function" ? props.each : () => props.each ?? [];
  const keyFn =
    typeof props.key === "function" ? props.key : (item, idx) => (item && item.id != null ? item.id : idx);
  const renderFn = Array.isArray(props.children) ? props.children[0] : props.children;

  const entries = new Map();
  let currentOrder = [];

  effect(() => {
    const list = eachFn() ?? [];
    const nextKeys = [];
    for (let i = 0; i < list.length; i++) nextKeys.push(keyFn(list[i], i));
    const nextKeySet = new Set(nextKeys);

    batch(() => {
      for (const [k, entry] of entries.entries()) {
        if (!nextKeySet.has(k)) {
          entry.dispose();
          enqueueOp({ op: "remove", id: entry.nodeId });
          entries.delete(k);
        }
      }

      for (let i = 0; i < list.length; i++) {
        const item = list[i];
        const k = nextKeys[i];
        let entry = entries.get(k);
        if (!entry) {
          const itemSig = signal(item);
          const indexSig = signal(i);
          let nodeId = null;
          let disposeFn = null;
          createRoot((dispose) => {
            disposeFn = dispose;
            nodeId = typeof renderFn === "function" ? renderFn(itemSig, indexSig) : null;
          });
          if (typeof nodeId === "number") {
            entry = { nodeId, dispose: disposeFn, itemSig, indexSig };
            entries.set(k, entry);
            enqueueOp({ op: "insertChild", parent: containerId, child: nodeId, index: i });
          }
        } else {
          entry.itemSig.set(item);
          entry.indexSig.set(i);
          if (currentOrder[i] !== k) {
            enqueueOp({ op: "insertChild", parent: containerId, child: entry.nodeId, index: i });
          }
        }
      }
    });

    currentOrder = nextKeys;
  });

  onCleanup(() => {
    for (const entry of entries.values()) {
      entry.dispose();
      enqueueOp({ op: "remove", id: entry.nodeId });
    }
    entries.clear();
  });

  return containerId;
}

export function input(props = {}) {
  const id = createNode("input", props);
  if (props?.multiline) {
    enqueueOp({ op: "setMultiline", id, multiline: true });
  }
  if (props?.placeholder !== undefined) {
    enqueueOp({ op: "setPlaceholder", id, text: String(props.placeholder) });
  }
  if (props?.value !== undefined) {
    bindText(id, props.value);
  }
  bindEvents(id, props, INPUT_EVENTS);
  return id;
}

export function mount(rootFn) {
  return createRoot((dispose) => {
    batch(() => {
      const rootId = rootFn();
      enqueueOp({ op: "setRoot", id: rootId });
    });
    return dispose;
  });
}

globalThis.__apus_dispatch = (handlerId, arg) => {
  const fn = handlers.get(handlerId);
  if (!fn) return;
  batch(() => {
    fn(arg);
  });
};

let nextTimerId = 1;
const activeTimers = new Map();

function registerTimer(fn, ms, repeat) {
  if (typeof fn !== "function") return 0;
  const id = nextTimerId++;
  const delay = Number.isFinite(ms) ? Math.max(0, ms) : 0;
  activeTimers.set(id, fn);
  if (typeof globalThis.__apus_timer_set === "function") {
    globalThis.__apus_timer_set(id, delay, repeat);
  }
  return id;
}

function cancelTimer(id) {
  if (!activeTimers.delete(id)) return;
  if (typeof globalThis.__apus_timer_clear === "function") {
    globalThis.__apus_timer_clear(id);
  }
}

if (typeof globalThis.setTimeout !== "function") {
  globalThis.setTimeout = (fn, ms = 0) => registerTimer(fn, ms, false);
  globalThis.setInterval = (fn, ms = 0) => registerTimer(fn, ms, true);
  globalThis.clearTimeout = (id) => cancelTimer(id);
  globalThis.clearInterval = (id) => cancelTimer(id);
}

if (typeof globalThis.queueMicrotask !== "function") {
  globalThis.queueMicrotask = (fn) => {
    Promise.resolve().then(fn);
  };
}

globalThis.__apus_timer_fire = (id, repeating) => {
  const fn = activeTimers.get(id);
  if (!fn) return;
  if (!repeating) {
    activeTimers.delete(id);
  }
  batch(() => {
    fn();
  });
};

function abortError(reason) {
  const err = new Error("The operation was aborted");
  err.name = "AbortError";
  if (reason !== undefined) err.cause = reason;
  return err;
}

function abortRejection(signal) {
  const reason = signal && signal.reason;
  if (reason && reason.name === "AbortError") return reason;
  return abortError(reason);
}

export class AbortSignal {
  constructor() {
    this.aborted = false;
    this.reason = undefined;
    this.onabort = null;
    this._listeners = new Set();
  }

  addEventListener(type, listener) {
    if (type === "abort" && typeof listener === "function") {
      this._listeners.add(listener);
    }
  }

  removeEventListener(type, listener) {
    if (type === "abort") {
      this._listeners.delete(listener);
    }
  }

  throwIfAborted() {
    if (this.aborted) {
      throw this.reason;
    }
  }
}

export class AbortController {
  constructor() {
    this.signal = new AbortSignal();
  }

  abort(reason) {
    const signal = this.signal;
    if (signal.aborted) return;
    signal.aborted = true;
    signal.reason = reason !== undefined ? reason : abortError();
    const event = { type: "abort", target: signal };
    const listeners = Array.from(signal._listeners);
    signal._listeners.clear();
    for (const listener of listeners) {
      listener(event);
    }
    if (typeof signal.onabort === "function") {
      signal.onabort(event);
    }
  }
}

if (typeof globalThis.AbortController !== "function") {
  globalThis.AbortController = AbortController;
}

if (typeof globalThis.AbortSignal !== "function") {
  globalThis.AbortSignal = AbortSignal;
}

let nextHttpId = 1;
const activeHttp = new Map();

function listenAbort(signal, listener) {
  if (signal && typeof signal.addEventListener === "function") {
    signal.addEventListener("abort", listener);
  }
}

function unlistenAbort(signal, listener) {
  if (signal && typeof signal.removeEventListener === "function") {
    signal.removeEventListener("abort", listener);
  }
}

function callHandler(owner, name, ...args) {
  const fn = owner[name];
  if (typeof fn === "function") fn.apply(owner, args);
}

function normalizeHeaders(headers) {
  if (!headers) return [];
  const entries = Array.isArray(headers) ? headers : Object.entries(headers);
  return entries.map(([k, v]) => [String(k), String(v)]);
}

function makeResponse(status, headersMap, chunks) {
  const full = chunks.join("");
  const headers = {
    get(name) {
      return headersMap[String(name).toLowerCase()] ?? null;
    },
    entries() {
      return Object.entries(headersMap);
    },
  };
  return {
    status,
    ok: status >= 200 && status < 300,
    headers,
    text: () => Promise.resolve(full),
    json: () => Promise.resolve().then(() => JSON.parse(full)),
  };
}

globalThis.__apus_http_event = (ev) => {
  const entry = activeHttp.get(ev.id);
  if (!entry) return;
  batch(() => {
    if (ev.type === "head") {
      entry.status = ev.status;
      entry.headers = ev.headers || {};
      callHandler(entry, "onHead", ev.status, entry.headers);
    } else if (ev.type === "chunk") {
      if (entry.onChunk) {
        entry.onChunk(ev.data);
      } else {
        entry.chunks.push(ev.data);
      }
    } else if (ev.type === "done" || ev.type === "error") {
      activeHttp.delete(ev.id);
      callHandler(entry, "cleanup");
      if (ev.type === "done") {
        callHandler(entry, "onDone");
        if (entry.resolve) entry.resolve(makeResponse(entry.status, entry.headers, entry.chunks));
      } else {
        const err = new Error(ev.message || "network error");
        callHandler(entry, "onError", err);
        callHandler(entry, "reject", err);
      }
    }
  });
};

export function fetch(url, init = {}) {
  if (typeof globalThis.__apus_http_start !== "function") {
    return Promise.reject(new Error("native HTTP bridge unavailable"));
  }
  const signal = init && init.signal;
  if (signal && signal.aborted) {
    return Promise.reject(abortRejection(signal));
  }
  const id = nextHttpId++;
  return new Promise((resolve, reject) => {
    let settled = false;
    const finish = () => {
      if (settled) return false;
      settled = true;
      unlistenAbort(signal, onAbort);
      activeHttp.delete(id);
      return true;
    };
    const settle = (fn) => (value) => {
      if (finish()) fn(value);
    };
    const onAbort = () => {
      if (!finish()) return;
      if (typeof globalThis.__apus_http_abort === "function") {
        globalThis.__apus_http_abort(id);
      }
      reject(abortRejection(signal));
    };
    listenAbort(signal, onAbort);
    activeHttp.set(id, {
      status: 0,
      headers: {},
      chunks: [],
      resolve: settle(resolve),
      reject: settle(reject),
    });
    try {
      globalThis.__apus_http_start({
        id,
        method: String((init && init.method) || "GET").toUpperCase(),
        url: String(url),
        headers: normalizeHeaders(init && init.headers),
        body: init && init.body != null ? String(init.body) : undefined,
        stream: false,
      });
    } catch (err) {
      settle(reject)(err);
    }
  });
}

if (typeof globalThis.fetch !== "function") {
  globalThis.fetch = fetch;
}

export function copyText(text) {
  if (typeof globalThis.__apus_copy_text === "function") {
    globalThis.__apus_copy_text(String(text));
    return true;
  }
  return false;
}

export function streamSSE(url, opts = {}) {
  const signal = opts.signal;
  const preflightError =
    signal && signal.aborted
      ? abortRejection(signal)
      : typeof globalThis.__apus_http_start !== "function"
        ? new Error("native HTTP bridge unavailable")
        : null;
  if (preflightError) {
    if (opts.onError) opts.onError(preflightError);
    return { close() {} };
  }
  const id = nextHttpId++;
  let buf = "";
  let eventName = "message";
  let dataLines = [];
  let closed = false;
  const detachSignal = () => unlistenAbort(signal, onSignalAbort);

  const closeStream = () => {
    if (closed) return;
    closed = true;
    activeHttp.delete(id);
    detachSignal();
    if (typeof globalThis.__apus_http_abort === "function") {
      globalThis.__apus_http_abort(id);
    }
  };

  function onSignalAbort() {
    if (closed) return;
    const err = abortRejection(signal);
    closeStream();
    if (opts.onError) opts.onError(err);
  }

  const addDataLine = (line) => {
    const val = line.slice(5);
    dataLines.push(val.startsWith(" ") ? val.slice(1) : val);
  };

  const flushEvent = () => {
    if (dataLines.length === 0) return;
    const data = dataLines.join("\n");
    const ev = eventName;
    eventName = "message";
    dataLines = [];
    if (opts.onEvent) opts.onEvent({ event: ev, data });
    if (opts.onData) opts.onData(data);
  };

  const headers = normalizeHeaders(opts.headers);
  if (!headers.some(([k]) => k.toLowerCase() === "accept")) {
    headers.push(["Accept", "text/event-stream"]);
  }

  listenAbort(signal, onSignalAbort);

  activeHttp.set(id, {
    status: 0,
    headers: {},
    chunks: [],
    cleanup: detachSignal,
    onHead: (status, hdrs) => {
      if (opts.onOpen) opts.onOpen({ status, headers: hdrs });
    },
    onChunk: (chunk) => {
      if (closed) return;
      buf += chunk.replace(/\r\n/g, "\n");
      let nl;
      while ((nl = buf.indexOf("\n")) !== -1) {
        const line = buf.slice(0, nl);
        buf = buf.slice(nl + 1);
        if (line === "") {
          flushEvent();
        } else if (line.startsWith(":")) {
          continue;
        } else if (line.startsWith("event:")) {
          eventName = line.slice(6).trim() || "message";
        } else if (line.startsWith("data:")) {
          addDataLine(line);
        }
      }
    },
    onDone: () => {
      detachSignal();
      if (buf.startsWith("data:")) {
        addDataLine(buf);
      }
      flushEvent();
      closed = true;
      if (opts.onDone) opts.onDone();
    },
    onError: (err) => {
      detachSignal();
      closed = true;
      if (opts.onError) opts.onError(err);
    },
  });

  try {
    globalThis.__apus_http_start({
      id,
      method: String(opts.method || (opts.body != null ? "POST" : "GET")).toUpperCase(),
      url: String(url),
      headers,
      body: opts.body != null ? String(opts.body) : undefined,
      stream: true,
    });
  } catch (err) {
    closed = true;
    activeHttp.delete(id);
    detachSignal();
    if (opts.onError) opts.onError(err);
    return { close() {} };
  }

  return { close: closeStream };
}

let nextWsId = 1;
const activeWs = new Map();

export class WebSocket {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSING = 2;
  static CLOSED = 3;

  constructor(url) {
    if (typeof globalThis.__apus_ws_start !== "function") {
      throw new Error("native WebSocket bridge unavailable");
    }
    this.url = String(url);
    this.readyState = WebSocket.CONNECTING;
    this.onopen = null;
    this.onmessage = null;
    this.onclose = null;
    this.onerror = null;
    this._id = nextWsId++;
    activeWs.set(this._id, this);
    try {
      globalThis.__apus_ws_start({ id: this._id, url: this.url });
    } catch (err) {
      activeWs.delete(this._id);
      this.readyState = WebSocket.CLOSED;
      throw err;
    }
  }

  send(data) {
    if (this.readyState === WebSocket.CONNECTING) {
      throw new Error("WebSocket is still connecting");
    }
    if (this.readyState !== WebSocket.OPEN) return;
    if (typeof globalThis.__apus_ws_send === "function") {
      globalThis.__apus_ws_send(this._id, String(data));
    }
  }

  close(code = 1000, reason = "") {
    if (this.readyState >= WebSocket.CLOSING) return;
    this.readyState = WebSocket.CLOSING;
    if (typeof globalThis.__apus_ws_close === "function") {
      globalThis.__apus_ws_close(this._id, code, String(reason ?? ""));
    }
  }
}

globalThis.__apus_ws_event = (ev) => {
  const ws = activeWs.get(ev.id);
  if (!ws) return;
  batch(() => {
    if (ev.type === "open") {
      if (ws.readyState !== WebSocket.CONNECTING) return;
      ws.readyState = WebSocket.OPEN;
      callHandler(ws, "onopen", { type: "open" });
    } else if (ev.type === "message") {
      if (ws.readyState !== WebSocket.OPEN) return;
      callHandler(ws, "onmessage", { type: "message", data: ev.data });
    } else if (ev.type === "close" || ev.type === "error") {
      activeWs.delete(ev.id);
      if (ws.readyState === WebSocket.CLOSED) return;
      ws.readyState = WebSocket.CLOSED;
      if (ev.type === "close") {
        callHandler(ws, "onclose", { type: "close", code: ev.code ?? 1000, reason: ev.reason ?? "" });
      } else {
        callHandler(ws, "onerror", { type: "error", message: ev.message || "WebSocket error" });
        callHandler(ws, "onclose", { type: "close", code: 1006, reason: "" });
      }
    }
  });
};

if (typeof globalThis.WebSocket !== "function") {
  globalThis.WebSocket = WebSocket;
}

