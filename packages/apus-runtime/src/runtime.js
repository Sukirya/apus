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

const hmrActiveSignals = new Map();
let hmrPreservedValues = null;
let hmrBackupSignals = null;
let hmrPrepared = false;
let activeMount = null;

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

export function __hmrSignal(key, initial) {
  const value = hmrPreservedValues && hmrPreservedValues.has(key) ? hmrPreservedValues.get(key) : initial;
  const sig = signal(value);
  hmrActiveSignals.set(key, sig);
  return sig;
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
    parent: currentOwner,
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
  const owner = { parent: currentOwner, owned: [] };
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

export function createContext(defaultValue) {
  const id = Symbol("apus.context");
  function Provider(props = {}) {
    const parentOwner = currentOwner;
    let result;
    createRoot((dispose) => {
      if (parentOwner) {
        parentOwner.owned.push(dispose);
      }
      if (currentOwner) {
        currentOwner.context = new Map([[id, () => props.value]]);
      }
      const children = props.children;
      result = typeof children === "function" ? children() : children;
    });
    return result;
  }
  return { id, defaultValue, Provider };
}

export function useContext(ctx) {
  let owner = currentOwner;
  while (owner) {
    if (owner.context && owner.context.has(ctx.id)) {
      return owner.context.get(ctx.id)();
    }
    owner = owner.parent;
  }
  return ctx.defaultValue;
}

export function defineTheme(tokens) {
  return tokens;
}

export function splitProps(props, keys) {
  const picked = {};
  const rest = {};
  const keySet = new Set(keys);
  if (props) {
    for (const key of Object.keys(props)) {
      const desc = Object.getOwnPropertyDescriptor(props, key);
      if (desc) {
        Object.defineProperty(keySet.has(key) ? picked : rest, key, desc);
      }
    }
  }
  return [picked, rest];
}

export function mergeProps(...sources) {
  const target = {};
  for (const src of sources) {
    if (!src) continue;
    for (const key of Object.keys(src)) {
      const desc = Object.getOwnPropertyDescriptor(src, key);
      if (desc) {
        Object.defineProperty(target, key, desc);
      }
    }
  }
  return target;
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
  ["pointerdownoutside", "onPointerDownOutside"],
  ["keydown", "onKeyDown"],
  ["focus", "onFocus"],
  ["blur", "onBlur"],
  ["scroll", "onScroll"],
  ["resize", "onResize"],
];
const INPUT_EVENTS = [
  ["input", "onInput"],
  ["submit", "onSubmit"],
  ["pointerdown", "onPointerDown"],
  ["keydown", "onKeyDown"],
  ["focus", "onFocus"],
  ["blur", "onBlur"],
  ["resize", "onResize"],
];

function resolveNodeId(target) {
  if (typeof target === "number") return target;
  if (target && typeof target.id === "number") return target.id;
  return null;
}

export function focus(target) {
  const id = resolveNodeId(target);
  if (id === null) return;
  enqueueOp({ op: "focus", id });
  flushOps();
}

export function blur() {
  enqueueOp({ op: "focus", id: null });
  flushOps();
}

export function measure(target) {
  const id = resolveNodeId(target);
  if (id === null || typeof globalThis.__apus_measure !== "function") return null;
  const raw = globalThis.__apus_measure(id);
  if (!raw) return null;
  if (Array.isArray(raw)) {
    return {
      x: raw[0],
      y: raw[1],
      width: raw[2],
      height: raw[3],
      scrollY: raw[4],
      scrollHeight: raw[5],
    };
  }
  return raw;
}

function createElementRef(id) {
  return {
    id,
    focus() {
      focus(id);
    },
    blur() {
      blur();
    },
    getBoundingRect() {
      return measure(id);
    },
  };
}

function parseStyleDecls(style) {
  const decls = [];
  if (!style) return decls;
  if (typeof style === "string") {
    for (const part of style.split(";")) {
      const idx = part.indexOf(":");
      if (idx === -1) continue;
      const key = part.slice(0, idx).trim();
      const value = part.slice(idx + 1).trim();
      if (key && value) {
        decls.push([key, value]);
      }
    }
    return decls;
  }
  for (const [key, value] of Object.entries(style)) {
    if (value === undefined || value === null) continue;
    const cssValue =
      typeof value === "number" && !UNITLESS_STYLES.has(key) ? `${value}px` : String(value);
    decls.push([key, cssValue]);
  }
  return decls;
}

function collectClassSpec(value, base, variants, state) {
  if (!value) return;
  if (Array.isArray(value)) {
    for (const item of value) {
      collectClassSpec(item, base, variants, state);
    }
    return;
  }
  if (typeof value === "object") {
    if (Array.isArray(value.b)) {
      for (const pair of value.b) base.push(pair);
    }
    if (Array.isArray(value.v)) {
      for (const rule of value.v) variants.push(rule);
    }
    if (value.g) state.isGroup = true;
  }
}

function applyClassProp(id, value, defaultBase) {
  const base = defaultBase ? defaultBase.slice() : [];
  const variants = [];
  const state = { isGroup: false };
  collectClassSpec(value, base, variants, state);
  enqueueOp({ op: "setClassStyle", id, base, variants, isGroup: state.isGroup });
}

function bindProp(props, key, apply) {
  if (!props || !Object.prototype.hasOwnProperty.call(props, key)) return;
  const desc = Object.getOwnPropertyDescriptor(props, key);
  if (desc && typeof desc.get === "function") {
    effect(() => {
      apply(props[key]);
      flushOps();
    });
    return;
  }
  const value = props[key];
  if (typeof value === "function") {
    effect(() => {
      apply(value());
      flushOps();
    });
  } else {
    apply(value);
  }
}

function hasProp(props, key) {
  return Boolean(props && Object.prototype.hasOwnProperty.call(props, key));
}

function readPropGetter(props, key) {
  if (!hasProp(props, key)) return null;
  const desc = Object.getOwnPropertyDescriptor(props, key);
  if (desc && typeof desc.get === "function") {
    return () => props[key];
  }
  const value = props[key];
  return typeof value === "function" ? value : () => value;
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

function bindCommonProps(id, props, defaultClassBase) {
  if (hasProp(props, "class")) {
    bindProp(props, "class", (next) => applyClassProp(id, next, defaultClassBase));
  } else if (defaultClassBase && defaultClassBase.length > 0) {
    enqueueOp({ op: "setClassStyle", id, base: defaultClassBase, variants: [], isGroup: false });
  }
  if (hasProp(props, "style")) {
    bindProp(props, "style", (next) => {
      enqueueOp({ op: "setInlineStyle", id, decls: parseStyleDecls(next) });
    });
  }
  if (hasProp(props, "tokens")) {
    bindProp(props, "tokens", (next) => {
      const entries = next ? Object.entries(next).map(([k, v]) => [k, String(v)]) : [];
      enqueueOp({ op: "setTokens", id, tokens: entries });
    });
  }
  if (hasProp(props, "disabled")) {
    bindProp(props, "disabled", (next) => {
      enqueueOp({ op: "setDisabled", id, disabled: Boolean(next) });
    });
  }
  if (hasProp(props, "focusable")) {
    bindProp(props, "focusable", (next) => {
      enqueueOp({ op: "setFocusable", id, focusable: Boolean(next) });
    });
  }
  if (hasProp(props, "trapFocus")) {
    bindProp(props, "trapFocus", (next) => {
      const restore = hasProp(props, "restoreFocus") ? Boolean(props.restoreFocus) : true;
      enqueueOp({ op: "setFocusTrap", id, enabled: Boolean(next), restoreFocus: restore });
    });
  }
  if (hasProp(props, "role")) {
    bindProp(props, "role", (next) => {
      enqueueOp({ op: "setRole", id, role: next == null || next === "" ? null : String(next) });
    });
  }
  if (props) {
    for (const key of Object.keys(props)) {
      if (key.startsWith("data-") && key.length > 5) {
        const dataKey = key.slice(5);
        bindProp(props, key, (val) => {
          if (val === false || val === null || val === undefined) {
            enqueueOp({ op: "setData", id, key: dataKey, value: null });
          } else if (val === true) {
            enqueueOp({ op: "setData", id, key: dataKey, value: "" });
          } else {
            enqueueOp({ op: "setData", id, key: dataKey, value: String(val) });
          }
        });
      } else if (key.startsWith("aria-") && key.length > 5) {
        const ariaKey = key.slice(5);
        bindProp(props, key, (val) => {
          if (val === null || val === undefined) {
            enqueueOp({ op: "setAria", id, key: ariaKey, value: null });
          } else {
            enqueueOp({ op: "setAria", id, key: ariaKey, value: String(val) });
          }
        });
      }
    }
    if (hasProp(props, "ref")) {
      const ref = props.ref;
      const handle = createElementRef(id);
      if (typeof ref === "function") {
        ref(handle);
        onCleanup(() => ref(null));
      } else if (ref && typeof ref === "object") {
        ref.current = handle;
        onCleanup(() => {
          if (ref.current === handle) ref.current = null;
        });
      }
    }
  }
}

function createNode(kind, props, defaultClassBase) {
  const id = nextNodeId++;
  enqueueOp({ op: "create", id, kind });
  bindCommonProps(id, props, defaultClassBase);
  return id;
}

function collectNodeIds(value, out = []) {
  if (typeof value === "function") {
    collectNodeIds(value(), out);
  } else if (typeof value === "number") {
    out.push(value);
  } else if (Array.isArray(value)) {
    for (const item of value) {
      collectNodeIds(item, out);
    }
  }
  return out;
}

function flattenTextValue(value) {
  if (value === null || value === undefined || value === false) return "";
  if (Array.isArray(value)) return value.map(flattenTextValue).join("");
  return String(value);
}

function mountChildren(parentId, children) {
  for (const child of collectNodeIds(children)) {
    enqueueOp({ op: "appendChild", parent: parentId, child });
  }
}

export function View(props = {}) {
  const id = createNode("view", props);
  if (props?.autoScroll) {
    enqueueOp({ op: "setAutoScroll", id, enabled: true });
  }
  bindEvents(id, props, POINTER_EVENTS);
  if (hasProp(props, "children")) {
    mountChildren(id, props.children);
  }
  return id;
}

export function ScrollView(props = {}) {
  const id = createNode("view", props, [["overflow", "scroll"]]);
  if (props?.autoScroll || props?.scrollStick === "bottom") {
    enqueueOp({ op: "setAutoScroll", id, enabled: true });
  }
  bindEvents(id, props, POINTER_EVENTS);
  if (hasProp(props, "children")) {
    mountChildren(id, props.children);
  }
  return id;
}

export function Portal(props = {}) {
  const id = createNode("view", props);
  const anchorGetter = readPropGetter(props, "anchor");
  const placementGetter = readPropGetter(props, "placement");
  const offsetGetter = readPropGetter(props, "offset");
  const flipGetter = readPropGetter(props, "flip");

  effect(() => {
    const rawAnchor = anchorGetter ? anchorGetter() : null;
    const target = resolveNodeId(rawAnchor);
    const placement = placementGetter ? placementGetter() ?? "bottom-start" : "bottom-start";
    const offset = offsetGetter ? Number(offsetGetter() ?? 0) : 0;
    const flip = flipGetter ? Boolean(flipGetter()) : true;
    enqueueOp({
      op: "setPortal",
      id,
      enabled: true,
      anchor: target !== null ? { target, placement: String(placement), offset, flip } : null,
    });
    flushOps();
  });

  bindEvents(id, props, POINTER_EVENTS);
  if (hasProp(props, "children")) {
    mountChildren(id, props.children);
  }
  return id;
}

export function Image(props = {}) {
  const id = createNode("image", props);
  if (hasProp(props, "src")) {
    bindProp(props, "src", (src) => enqueueOp({ op: "setSrc", id, src: String(src) }));
  }
  bindEvents(id, props, POINTER_EVENTS);
  return id;
}

export function Text(props = {}) {
  const id = createNode("text", props);
  if (hasProp(props, "children")) {
    bindProp(props, "children", (value) => {
      enqueueOp({ op: "setText", id, text: flattenTextValue(value) });
    });
  }
  return id;
}

export function Input(props = {}) {
  const id = createNode("input", props);
  if (props?.multiline) {
    enqueueOp({ op: "setMultiline", id, multiline: true });
  }
  if (hasProp(props, "placeholder")) {
    bindProp(props, "placeholder", (text) => {
      enqueueOp({ op: "setPlaceholder", id, text: text == null ? "" : String(text) });
    });
  }
  if (hasProp(props, "value")) {
    bindProp(props, "value", (value) => {
      enqueueOp({ op: "setText", id, text: flattenTextValue(value) });
    });
  }
  bindEvents(id, props, INPUT_EVENTS);
  return id;
}

export function Show(props = {}) {
  const containerId = createNode("view", props);
  const baseInline = hasProp(props, "style") ? parseStyleDecls(props.style) : [];
  const whenFn = readPropGetter(props, "when") ?? (() => false);

  let activeBranch = null;
  let activeDispose = null;
  let activeNodes = [];
  let hidden = false;

  const setHidden = (nextHidden) => {
    if (hidden === nextHidden) return;
    hidden = nextHidden;
    if (nextHidden) {
      enqueueOp({ op: "setInlineStyle", id: containerId, decls: [...baseInline, ["display", "none"]] });
    } else {
      enqueueOp({ op: "setInlineStyle", id: containerId, decls: baseInline });
    }
  };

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
      if (!source) {
        setHidden(true);
        return;
      }
      createRoot((dispose) => {
        activeDispose = dispose;
        const rendered =
          typeof source === "function"
            ? source()
            : Array.isArray(source)
              ? source.map((c) => (typeof c === "function" ? c() : c))
              : source;
        activeNodes = collectNodeIds(rendered);
        setHidden(activeNodes.length === 0);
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
  const containerId = createNode("view", props);

  const eachFn = readPropGetter(props, "each") ?? (() => []);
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

function snapshotHmrSignals() {
  const snap = new Map();
  for (const [key, sig] of hmrActiveSignals.entries()) {
    snap.set(key, sig());
  }
  return snap;
}

globalThis.__apus_hmr_prepare = () => {
  hmrBackupSignals = new Map(hmrActiveSignals);
  hmrPreservedValues = snapshotHmrSignals();
  hmrActiveSignals.clear();
  hmrPrepared = true;
};

globalThis.__apus_hmr_rollback = () => {
  pendingOps.length = 0;
  if (hmrBackupSignals) {
    hmrActiveSignals.clear();
    for (const [k, s] of hmrBackupSignals.entries()) {
      hmrActiveSignals.set(k, s);
    }
  }
  hmrBackupSignals = null;
  hmrPreservedValues = null;
  hmrPrepared = false;
};

export function mount(rootFn) {
  const prevMount = activeMount;
  const startedHere = !hmrPrepared && prevMount !== null;
  if (startedHere) {
    hmrBackupSignals = new Map(hmrActiveSignals);
    hmrPreservedValues = snapshotHmrSignals();
    hmrActiveSignals.clear();
  }

  let nextDispose = null;
  let nextRootId = null;

  try {
    batch(() => {
      createRoot((dispose) => {
        nextDispose = dispose;
        nextRootId = rootFn();
      });
      if (prevMount) {
        prevMount.dispose();
        enqueueOp({ op: "remove", id: prevMount.rootId });
      }
      enqueueOp({ op: "setRoot", id: nextRootId });
    });
  } catch (err) {
    if (nextDispose) {
      nextDispose();
    }
    globalThis.__apus_hmr_rollback();
    throw err;
  }

  hmrBackupSignals = null;
  hmrPreservedValues = null;
  hmrPrepared = false;
  const current = { dispose: nextDispose, rootId: nextRootId };
  activeMount = current;

  return () => {
    if (activeMount === current) {
      activeMount = null;
      hmrActiveSignals.clear();
    }
    batch(() => {
      nextDispose();
      enqueueOp({ op: "remove", id: nextRootId });
    });
  };
}

globalThis.__apus_dispatch = (handlerId, arg) => {
  const fn = handlers.get(handlerId);
  if (!fn) return;
  batch(() => {
    fn(arg);
  });
};

globalThis.__apus_dispatch_event = (type, targetId, listeners, payload) => {
  let propagationStopped = false;
  let defaultPrevented = false;
  const event = Object.assign(
    {
      type,
      target: targetId,
      currentTarget: targetId,
      get defaultPrevented() {
        return defaultPrevented;
      },
      stopPropagation() {
        propagationStopped = true;
      },
      preventDefault() {
        defaultPrevented = true;
      },
    },
    payload || null
  );
  batch(() => {
    for (const pair of listeners) {
      if (propagationStopped) break;
      const fn = handlers.get(pair[1]);
      if (!fn) continue;
      event.currentTarget = pair[0];
      fn(event);
    }
  });
  return defaultPrevented;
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

