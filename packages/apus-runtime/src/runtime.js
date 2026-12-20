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

function runEffect(eff) {
  if (eff.disposed) return;
  if (eff.cleanup) {
    const fn = eff.cleanup;
    eff.cleanup = null;
    fn();
  }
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
  if (eff.cleanup) {
    const fn = eff.cleanup;
    eff.cleanup = null;
    fn();
  }
  for (const child of eff.owned) {
    child();
  }
  eff.owned.length = 0;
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
  const dispose = () => {
    for (const d of owner.owned) {
      d();
    }
    owner.owned.length = 0;
  };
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
    if (value !== undefined && value !== null) {
      enqueueOp({ op: "setStyle", id, key, value: String(value) });
    }
  }
}

function bindStyle(id, style) {
  if (!style) return;
  if (typeof style === "function") {
    effect(() => {
      applyStyleProps(id, style());
      flushOps();
    });
  } else {
    applyStyleProps(id, style);
  }
}

function bindText(id, content) {
  if (typeof content === "function") {
    effect(() => {
      enqueueOp({ op: "setText", id, text: String(content()) });
      flushOps();
    });
  } else {
    enqueueOp({ op: "setText", id, text: String(content) });
  }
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

export function view(props = {}, ...children) {
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind: "view" });
  bindStyle(id, props?.style);
  if (props?.autoScroll) {
    enqueueOp({ op: "setAutoScroll", id, enabled: true });
  }
  bindEvent(id, "click", props?.onClick);
  for (const child of children.flat()) {
    if (typeof child === "number") {
      enqueueOp({ op: "appendChild", parent: id, child });
    }
  }
  return id;
}

export function image(props = {}) {
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind: "image" });
  bindStyle(id, props?.style);
  if (props && props.src !== undefined) {
    if (typeof props.src === "function") {
      effect(() => {
        enqueueOp({ op: "setSrc", id, src: String(props.src()) });
        flushOps();
      });
    } else {
      enqueueOp({ op: "setSrc", id, src: String(props.src) });
    }
  }
  bindEvent(id, "click", props?.onClick);
  return id;
}

export function text(content, props = {}) {
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind: "text" });
  bindStyle(id, props?.style);
  bindText(id, content);
  return id;
}

function collectNodeIds(value) {
  if (typeof value === "number") return [value];
  if (Array.isArray(value)) return value.flatMap(collectNodeIds);
  return [];
}

export function Show(props = {}) {
  const containerId = nextNodeId++;
  enqueueOp({ op: "create", id: containerId, kind: "view" });
  if (props.style) {
    applyStyleProps(containerId, props.style);
  }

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
  const containerId = nextNodeId++;
  enqueueOp({ op: "create", id: containerId, kind: "view" });
  if (props.style) {
    applyStyleProps(containerId, props.style);
  }

  const eachFn = typeof props.each === "function" ? props.each : () => props.each ?? [];
  const keyFn =
    typeof props.key === "function" ? props.key : (item, idx) => (item && item.id != null ? item.id : idx);
  const renderFn = Array.isArray(props.children) ? props.children[0] : props.children;

  const entries = new Map();
  let currentOrder = [];

  effect(() => {
    const list = eachFn() ?? [];
    const nextKeys = [];
    const nextKeySet = new Set();
    for (let i = 0; i < list.length; i++) {
      const k = keyFn(list[i], i);
      nextKeys.push(k);
      nextKeySet.add(k);
    }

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
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind: "input" });
  bindStyle(id, props?.style);
  if (props?.multiline) {
    enqueueOp({ op: "setMultiline", id, multiline: true });
  }
  if (props && props.placeholder !== undefined) {
    enqueueOp({ op: "setPlaceholder", id, text: String(props.placeholder) });
  }
  if (props && props.value !== undefined) {
    bindText(id, props.value);
  }
  bindEvent(id, "input", props?.onInput);
  bindEvent(id, "submit", props?.onSubmit);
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

let nextHttpId = 1;
const activeHttp = new Map();

function normalizeHeaders(headers) {
  if (!headers) return [];
  if (Array.isArray(headers)) {
    return headers.map(([k, v]) => [String(k), String(v)]);
  }
  return Object.entries(headers).map(([k, v]) => [String(k), String(v)]);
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
      if (entry.onHead) entry.onHead(ev.status, entry.headers);
    } else if (ev.type === "chunk") {
      if (entry.onChunk) {
        entry.onChunk(ev.data);
      } else {
        entry.chunks.push(ev.data);
      }
    } else if (ev.type === "done") {
      activeHttp.delete(ev.id);
      if (entry.onDone) entry.onDone();
      if (entry.resolve) entry.resolve(makeResponse(entry.status, entry.headers, entry.chunks));
    } else if (ev.type === "error") {
      activeHttp.delete(ev.id);
      const err = new Error(ev.message || "network error");
      if (entry.onError) entry.onError(err);
      if (entry.reject) entry.reject(err);
    }
  });
};

if (typeof globalThis.fetch !== "function") {
  globalThis.fetch = (url, init = {}) => {
    if (typeof globalThis.__apus_http_start !== "function") {
      return Promise.reject(new Error("native HTTP bridge unavailable"));
    }
    const id = nextHttpId++;
    return new Promise((resolve, reject) => {
      activeHttp.set(id, { status: 0, headers: {}, chunks: [], resolve, reject });
      globalThis.__apus_http_start({
        id,
        method: String(init.method || "GET").toUpperCase(),
        url: String(url),
        headers: normalizeHeaders(init.headers),
        body: init.body != null ? String(init.body) : undefined,
        stream: false,
      });
    });
  };
}

export function copyText(text) {
  if (typeof globalThis.__apus_copy_text === "function") {
    globalThis.__apus_copy_text(String(text));
    return true;
  }
  return false;
}

export function streamSSE(url, opts = {}) {
  if (typeof globalThis.__apus_http_start !== "function") {
    if (opts.onError) opts.onError(new Error("native HTTP bridge unavailable"));
    return { close() {} };
  }
  const id = nextHttpId++;
  let buf = "";
  let eventName = "message";
  let dataLines = [];
  let closed = false;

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

  activeHttp.set(id, {
    status: 0,
    headers: {},
    chunks: [],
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
          const val = line.slice(5);
          dataLines.push(val.startsWith(" ") ? val.slice(1) : val);
        }
      }
    },
    onDone: () => {
      if (buf.startsWith("data:")) {
        const val = buf.slice(5);
        dataLines.push(val.startsWith(" ") ? val.slice(1) : val);
      }
      flushEvent();
      if (!closed && opts.onDone) opts.onDone();
    },
    onError: (err) => {
      if (!closed && opts.onError) opts.onError(err);
    },
  });

  globalThis.__apus_http_start({
    id,
    method: String(opts.method || (opts.body != null ? "POST" : "GET")).toUpperCase(),
    url: String(url),
    headers,
    body: opts.body != null ? String(opts.body) : undefined,
    stream: true,
  });

  return {
    close() {
      if (closed) return;
      closed = true;
      activeHttp.delete(id);
      if (typeof globalThis.__apus_http_abort === "function") {
        globalThis.__apus_http_abort(id);
      }
    },
  };
}

