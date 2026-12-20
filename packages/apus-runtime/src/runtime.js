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

export function view(props = {}, ...children) {
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind: "view" });
  if (props && props.style) {
    if (typeof props.style === "function") {
      effect(() => {
        applyStyleProps(id, props.style());
        flushOps();
      });
    } else {
      applyStyleProps(id, props.style);
    }
  }
  if (props && typeof props.onClick === "function") {
    const handlerId = nextHandlerId++;
    handlers.set(handlerId, props.onClick);
    enqueueOp({ op: "setEvent", id, event: "click", handler: handlerId });
    onCleanup(() => {
      handlers.delete(handlerId);
    });
  }
  for (const child of children.flat()) {
    if (typeof child === "number") {
      enqueueOp({ op: "appendChild", parent: id, child });
    }
  }
  return id;
}

export function text(content, props = {}) {
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind: "text" });
  if (props && props.style) {
    applyStyleProps(id, props.style);
  }
  if (typeof content === "function") {
    effect(() => {
      enqueueOp({ op: "setText", id, text: String(content()) });
      flushOps();
    });
  } else {
    enqueueOp({ op: "setText", id, text: String(content) });
  }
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

globalThis.__apus_dispatch = (handlerId) => {
  const fn = handlers.get(handlerId);
  if (!fn) return;
  batch(() => {
    fn();
  });
};
