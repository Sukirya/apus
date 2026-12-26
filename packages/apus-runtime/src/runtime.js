let currentObserver = null;
let currentOwner = null;
let batchDepth = 0;
const pendingEffects = new Set();
const journal = globalThis.__apus_transactional ? { undo: [], retired: new Set() } : null;
let finishing = false;

function retire(dispose) {
  if (journal && !finishing) journal.retired.add(dispose);
  else dispose();
}

if (journal) globalThis.__apus_finish_bridge = (accepted) => {
  finishing = true;
  const actions = accepted ? journal.retired : journal.undo.reverse();
  try {
    for (const action of actions) {
      try { action(); } catch (error) { console.warn(String(error)); }
    }
    if (!accepted) {
      pendingEffects.clear();
      globalThis.__apus_hmr_rollback();
    } else {
      clearHmrCapture();
    }
  } finally {
    pendingOps.length = 0;
    journal.undo.length = 0;
    journal.retired.clear();
    finishing = false;
  }
};

function resetDependencies(comp) {
  if (!journal || finishing || !comp.deps.size) return unsubscribe(comp);
  const deps = comp.deps;
  journal.undo.push(() => {
    unsubscribe(comp);
    if (comp.disposed) return;
    comp.deps = deps;
    for (const source of deps.keys()) source.subs.add(comp);
  });
  for (const source of deps.keys()) source.subs.delete(comp);
  comp.deps = new Map();
}

function track(source) {
  if (!currentObserver) return;
  currentObserver.deps.set(source, source.version);
  source.subs.add(currentObserver);
}

function withContext(observer, owner, fn) {
  const prevObserver = currentObserver;
  const prevOwner = currentOwner;
  currentObserver = observer;
  currentOwner = owner;
  try {
    return fn();
  } finally {
    currentObserver = prevObserver;
    currentOwner = prevOwner;
  }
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
    if (journal && !finishing) journal.undo.push(() => { comp.dirty = false; });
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

  if (journal && !finishing) {
    const { value, version, initialized } = m;
    journal.undo.push(() => Object.assign(m, { value, version, initialized, dirty: true }));
  }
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

  resetDependencies(m);
  const next = withContext(m, currentOwner, () => m.fn());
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
  if (journal?.retired.size) {
    for (let owner = eff.parent; owner; owner = owner.parent) {
      if (journal.retired.has(owner.dispose)) return;
    }
  }
  runCleanup(eff);
  resetDependencies(eff);
  const res = withContext(eff, eff, () => eff.fn());
  if (typeof res === "function") eff.cleanup = res;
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
    if (journal && !finishing) {
      const previous = state.value;
      journal.undo.push(() => { state.value = previous; state.version--; });
    }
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
  return createEffect(fn, false);
}

function createEffect(fn, defer) {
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
  if (journal && !finishing) journal.undo.push(dispose);
  if (defer && batchDepth > 0) pendingEffects.add(eff);
  else runEffect(eff);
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
  owner.dispose = () => runOwned(owner.owned);
  return withContext(currentObserver, owner, () => fn(owner.dispose));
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
    return createRoot((dispose) => {
      parentOwner?.owned.push(dispose);
      if (currentOwner) currentOwner.context = new Map([[id, () => props.value]]);
      const children = props.children;
      return typeof children === "function" ? children() : children;
    });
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

function copyDescriptors(target, source, accept = () => true) {
  if (!source) return target;
  for (const key of Object.keys(source)) {
    const desc = Object.getOwnPropertyDescriptor(source, key);
    if (desc && accept(key)) Object.defineProperty(target, key, desc);
  }
  return target;
}

export function splitProps(props, keys) {
  const keySet = new Set(keys);
  const picked = {};
  const rest = {};
  copyDescriptors(picked, props, (key) => keySet.has(key));
  copyDescriptors(rest, props, (key) => !keySet.has(key));
  return [picked, rest];
}

export function mergeProps(...sources) {
  const target = {};
  for (const src of sources) copyDescriptors(target, src);
  return target;
}

let nextNodeId = 1;
let nextHandlerId = 1;
const handlers = new Map();
const pendingOps = [];

function enqueueOp(op) {
  if (!finishing) pendingOps.push(op);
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
  ["pointerenter", "onPointerEnter"],
  ["pointerleave", "onPointerLeave"],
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
  ["pointerenter", "onPointerEnter"],
  ["pointerleave", "onPointerLeave"],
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
  if (typeof value === "string") {
    throw new Error(
      "dynamic class strings are not supported at runtime; pass compiled class specs or ensure the class attribute is a compile-time string literal"
    );
  }
  if (Array.isArray(value)) {
    for (const item of value) {
      collectClassSpec(item, base, variants, state);
    }
    return;
  }
  if (typeof value !== "object") {
    throw new Error(`unsupported dynamic class value: ${typeof value}`);
  }
  if (Array.isArray(value.b)) {
    for (const pair of value.b) base.push(pair);
  }
  if (Array.isArray(value.v)) {
    for (const rule of value.v) variants.push(rule);
  }
  if (value.g) state.isGroup = true;
}

function applyClassProp(id, value, defaultBase) {
  const base = defaultBase ? defaultBase.slice() : [];
  const variants = [];
  const state = { isGroup: false };
  collectClassSpec(value, base, variants, state);
  enqueueOp({ op: "setClassStyle", id, base, variants, isGroup: state.isGroup });
}

function hasProp(props, key) {
  return Boolean(props && Object.prototype.hasOwnProperty.call(props, key));
}

function bindProp(props, key, apply) {
  if (!hasProp(props, key)) return;
  const desc = Object.getOwnPropertyDescriptor(props, key);
  const reactive =
    (desc && typeof desc.get === "function") || typeof props[key] === "function";
  if (!reactive) {
    apply(props[key]);
    return;
  }
  effect(() => {
    apply(desc && typeof desc.get === "function" ? props[key] : props[key]());
    flushOps();
  });
}

function readPropGetter(props, key) {
  if (!hasProp(props, key)) return null;
  const desc = Object.getOwnPropertyDescriptor(props, key);
  if (desc && typeof desc.get === "function") return () => props[key];
  const value = props[key];
  return typeof value === "function" ? value : () => value;
}

function bindEvent(id, event, fn) {
  if (typeof fn !== "function") return;
  const handlerId = nextHandlerId++;
  handlers.set(handlerId, fn);
  if (journal) journal.undo.push(() => handlers.delete(handlerId));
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
  const simpleOps = [
    ["style", (next) => enqueueOp({ op: "setInlineStyle", id, decls: parseStyleDecls(next) })],
    [
      "tokens",
      (next) =>
        enqueueOp({
          op: "setTokens",
          id,
          tokens: next ? Object.entries(next).map(([k, v]) => [k, String(v)]) : [],
        }),
    ],
    ["disabled", (next) => enqueueOp({ op: "setDisabled", id, disabled: Boolean(next) })],
    ["focusable", (next) => enqueueOp({ op: "setFocusable", id, focusable: Boolean(next) })],
    [
      "trapFocus",
      (next) =>
        enqueueOp({
          op: "setFocusTrap",
          id,
          enabled: Boolean(next),
          restoreFocus: hasProp(props, "restoreFocus") ? Boolean(props.restoreFocus) : true,
        }),
    ],
    [
      "role",
      (next) => enqueueOp({ op: "setRole", id, role: next == null || next === "" ? null : String(next) }),
    ],
  ];
  for (const [key, apply] of simpleOps) {
    if (hasProp(props, key)) bindProp(props, key, apply);
  }
  if (props) {
    for (const key of Object.keys(props)) {
      if (key.startsWith("data-") && key.length > 5) {
        const dataKey = key.slice(5);
        bindProp(props, key, (val) => {
          const value = val === false || val === null || val === undefined ? null : val === true ? "" : String(val);
          enqueueOp({ op: "setData", id, key: dataKey, value });
        });
      } else if (key.startsWith("aria-") && key.length > 5) {
        const ariaKey = key.slice(5);
        bindProp(props, key, (val) =>
          enqueueOp({ op: "setAria", id, key: ariaKey, value: val === null || val === undefined ? null : String(val) })
        );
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

function finishView(id, props, events) {
  bindEvents(id, props, events);
  if (hasProp(props, "children")) mountChildren(id, props.children);
  return id;
}

export function View(props = {}) {
  const id = createNode("view", props);
  if (props?.autoScroll) enqueueOp({ op: "setAutoScroll", id, enabled: true });
  return finishView(id, props, POINTER_EVENTS);
}

export function ScrollView(props = {}) {
  const id = createNode("view", props, [["overflow", "scroll"]]);
  if (props?.autoScroll || props?.scrollStick === "bottom") {
    enqueueOp({ op: "setAutoScroll", id, enabled: true });
  }
  return finishView(id, props, POINTER_EVENTS);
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

  return finishView(id, props, POINTER_EVENTS);
}

export function Image(props = {}) {
  const id = createNode("image", props);
  bindProp(props, "src", (src) => enqueueOp({ op: "setSrc", id, src: String(src) }));
  bindEvents(id, props, POINTER_EVENTS);
  return id;
}

export function Text(props = {}) {
  const id = createNode("text", props);
  bindProp(props, "children", (value) => enqueueOp({ op: "setText", id, text: flattenTextValue(value) }));
  return id;
}

export function Input(props = {}) {
  const id = createNode("input", props);
  if (props?.multiline) enqueueOp({ op: "setMultiline", id, multiline: true });
  bindProp(props, "placeholder", (text) =>
    enqueueOp({ op: "setPlaceholder", id, text: text == null ? "" : String(text) })
  );
  bindProp(props, "value", (value) => enqueueOp({ op: "setText", id, text: flattenTextValue(value) }));
  bindEvents(id, props, INPUT_EVENTS);
  return id;
}

function createBranch(containerId) {
  let dispose = null;
  let nodes = [];

  const clear = () => {
    if (journal && !finishing) {
      const oldDispose = dispose, oldNodes = nodes;
      journal.undo.push(() => { dispose = oldDispose; nodes = oldNodes; });
    }
    if (dispose) {
      retire(dispose);
      dispose = null;
    }
    for (const nid of nodes) enqueueOp({ op: "remove", id: nid });
    nodes = [];
  };

  const render = (source, invoke, beforeAppend = () => {}) => {
    clear();
    createRoot((disposeFn) => {
      dispose = disposeFn;
      if (journal) journal.undo.push(disposeFn);
      try {
        const rendered = invoke(source);
        nodes = collectNodeIds(rendered);
        beforeAppend(nodes);
        for (const nid of nodes) {
          enqueueOp({ op: "appendChild", parent: containerId, child: nid });
        }
      } catch (err) {
        disposeFn();
        dispose = null;
        throw err;
      }
    });
    return nodes;
  };

  return { clear, render };
}

export function Show(props = {}) {
  const containerId = createNode("view", props);
  const baseInline = hasProp(props, "style") ? parseStyleDecls(props.style) : [];
  const whenFn = readPropGetter(props, "when") ?? (() => false);

  const branch = createBranch(containerId);
  let activeBranch = null;
  let hidden = false;

  const setHidden = (nextHidden) => {
    if (hidden === nextHidden) return;
    hidden = nextHidden;
    enqueueOp({
      op: "setInlineStyle",
      id: containerId,
      decls: nextHidden ? [...baseInline, ["display", "none"]] : baseInline,
    });
  };

  effect(() => {
    const cond = Boolean(whenFn());
    const nextBranch = cond ? "then" : "else";
    if (nextBranch === activeBranch) return;
    if (journal) {
      const previous = activeBranch, wasHidden = hidden;
      journal.undo.push(() => { activeBranch = previous; hidden = wasHidden; });
    }
    activeBranch = nextBranch;

    batch(() => {
      branch.clear();
      const source = cond ? props.children : props.fallback;
      if (!source) {
        setHidden(true);
        return;
      }
      branch.render(
        source,
        (value) =>
          typeof value === "function"
            ? value()
            : Array.isArray(value)
              ? value.map((c) => (typeof c === "function" ? c() : c))
              : value,
        (rendered) => setHidden(rendered.length === 0)
      );
    });
  });

  onCleanup(branch.clear);
  return containerId;
}

function defaultForKey(item, idx) {
  if (typeof item === "string" || typeof item === "number") return item;
  return item && item.id != null ? item.id : idx;
}

function readListProps(props) {
  return {
    eachFn: readPropGetter(props, "each") ?? (() => []),
    keyFn: typeof props.key === "function" ? props.key : defaultForKey,
    renderFn: Array.isArray(props.children) ? props.children[0] : props.children,
  };
}

function createItemEntry(renderFn, item, index, parentId, insertIndex) {
  const itemSig = signal(item);
  const indexSig = signal(index);
  let nodeId = null;
  let disposeFn = null;
  createRoot((dispose) => {
    disposeFn = dispose;
    nodeId = typeof renderFn === "function" ? renderFn(itemSig, indexSig) : null;
  });
  if (typeof nodeId !== "number") return null;
  enqueueOp({ op: "insertChild", parent: parentId, child: nodeId, index: insertIndex });
  return { nodeId, dispose: disposeFn, itemSig, indexSig };
}

function createListRenderer(parent, { keyFn, renderFn }) {
  const entries = new Map();
  let order = [];

  function remove(entry) {
    retire(entry.dispose);
    enqueueOp({ op: "remove", id: entry.nodeId });
  }
  onCleanup(() => {
    entries.forEach(remove);
    entries.clear();
  });

  return (list, start = 0, end = list.length) => {
    const keys = [];
    for (let i = start; i < end; i++) keys.push(keyFn(list[i], i));
    const active = new Set(keys);
    if (journal) {
      const previous = order;
      journal.undo.push(() => { order = previous; });
    }
    batch(() => {
      for (const [key, entry] of entries) {
        if (active.has(key)) continue;
        remove(entry);
        if (journal) journal.undo.push(() => entries.set(key, entry));
        entries.delete(key);
      }
      for (let index = 0; index < keys.length; index++) {
        const key = keys[index];
        const i = start + index;
        const entry = entries.get(key);
        if (!entry) {
          const created = createItemEntry(renderFn, list[i], i, parent, index);
          if (created) {
            entries.set(key, created);
            if (journal) journal.undo.push(() => { entries.delete(key); created.dispose(); });
          }
          continue;
        }
        entry.itemSig.set(list[i]);
        entry.indexSig.set(i);
        if (order[index] !== key) {
          enqueueOp({ op: "insertChild", parent, child: entry.nodeId, index });
        }
      }
    });
    order = keys;
  };
}

export function For(props = {}) {
  const container = createNode("view", props);
  const list = readListProps(props);
  const render = createListRenderer(container, list);
  createEffect(() => render(list.eachFn() ?? []), props.deferMount);
  return container;
}

export function VirtualFor(props = {}) {
  const positive = (n, fallback) => Number.isFinite(n) && n > 0 ? n : fallback;
  const itemHeight = positive(Number(props.itemHeight), 32);
  const extra = Number(props.overscan);
  const overscan = Number.isFinite(extra) && extra >= 0 ? Math.floor(extra) : 2;
  const source = readListProps(props);
  const owner = currentOwner;
  const spacerId = createNode("view", { style: { height: 0 } });
  const measured = new Map();
  const revision = signal(0);
  const render = createListRenderer(spacerId, !props.measureItems ? source : {
    keyFn: source.keyFn,
    renderFn(item, index) {
      return View({
        style: { "flex-shrink": 0 },
        onResize({ height }) {
          if (!(height > 0 && Number.isFinite(height))) return;
          const key = source.keyFn(item(), index());
          const old = measured.get(key);
          if (old === height) return;
          const current = offsets();
          const i = index();
          if (i >= current.list.length || source.keyFn(current.list[i], i) !== key) return;
          if (journal && !finishing) {
            const prior = current.top(i + 1) - current.top(i);
            journal.undo.push(() => {
              if (old === undefined) measured.delete(key);
              else measured.set(key, old);
              current.resize(i, prior);
            });
          }
          measured.set(key, height);
          current.resize(i, height);
          revision.update(n => n + 1);
        },
        children: source.renderFn(item, index),
      });
    },
  });
  let viewportHeight = positive(Number(props.viewportHeight), itemHeight * 12);
  let scrollY = positive(Number(props.initialScrollY), 0);
  let pinned = !scrollY && (props.scrollStick === "bottom" || props.autoScroll);
  let spacerHeight = -1, padding = -1;
  let anchor, previous, lastRevision;
  let restore = scrollY > 0;
  const offsets = memo(() => {
    const list = source.eachFn() ?? [];
    if (!props.heightFor && !props.measureItems) return { list, top: i => i * itemHeight };
    const sums = new Float64Array(list.length + 1);
    const keys = new Set();
    for (let i = 1; i <= list.length; i++) {
      const key = source.keyFn(list[i - 1], i - 1);
      keys.add(key);
      const h = measured.get(key) ?? props.heightFor?.(list[i - 1], i - 1);
      sums[i] += Number.isFinite(h) && h > 0 ? h : itemHeight;
      const parent = i + (i & -i);
      if (parent <= list.length) sums[parent] += sums[i];
    }
    for (const [key, height] of measured) {
      if (keys.has(key)) continue;
      if (journal && !finishing) journal.undo.push(() => measured.set(key, height));
      measured.delete(key);
    }
    function top(i) {
      let sum = 0;
      for (; i > 0; i -= i & -i) sum += sums[i];
      return sum;
    }
    function resize(index, height) {
      const delta = height - (top(index + 1) - top(index));
      for (let i = index + 1; i <= list.length; i += i & -i) sums[i] += delta;
    }
    return { list, top, resize };
  });
  const updateRange = (scroll, height) => {
    if (journal && !finishing) {
      const saved = [spacerHeight, padding, anchor, previous, lastRevision, restore, scrollY, pinned, viewportHeight];
      journal.undo.push(() => {
        [spacerHeight, padding, anchor, previous, lastRevision, restore, scrollY, pinned, viewportHeight] = saved;
      });
    }
    viewportHeight = positive(Number(height), viewportHeight);
    if (scroll) {
      scrollY = positive(Number(scroll.scrollY), 0);
      pinned = (props.scrollStick === 'bottom' || props.autoScroll) &&
        scrollY + viewportHeight >= scroll.scrollHeight - 4;
    }
    const current = offsets();
    const { list, top } = current;
    const total = top(list.length);
    const max = Math.max(0, total - viewportHeight);
    const version = revision();
    if (!pinned && (previous !== current || lastRevision !== version) && anchor && list.length) {
      let i = anchor.index;
      if (i >= list.length || source.keyFn(list[i], i) !== anchor.key) {
        i = list.findIndex((item, index) => source.keyFn(item, index) === anchor.key);
      }
      if (i >= 0) {
        const target = Math.min(max, top(i) + anchor.inset);
        if (target !== scrollY) {
          scrollY = target;
          restore = true;
        }
      }
    }
    previous = current;
    lastRevision = version;
    const y = pinned ? max : Math.min(scrollY, max);
    let lo = 0, hi = list.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (top(mid + 1) <= y) lo = mid + 1;
      else hi = mid;
    }
    anchor = lo < list.length ? { index: lo, key: source.keyFn(list[lo], lo), inset: y - top(lo) } : null;
    if (restore && list.length) {
      enqueueOp({ op: "setScrollY", id: containerId, y: scrollY });
      restore = false;
    }
    const start = Math.max(0, lo - overscan);
    while (lo < list.length && top(lo) < y + viewportHeight) lo++;
    if (total !== spacerHeight || padding !== top(start)) {
      spacerHeight = total;
      padding = top(start);
      enqueueOp({ op: "setInlineStyle", id: spacerId, decls: [
        ["height", total + "px"], ["padding-top", padding + "px"], ["flex-shrink", "0"],
      ] });
    }
    withContext(null, owner, () => render(list, start, Math.min(list.length, lo + overscan)));
  };

  const containerId = ScrollView(
    mergeProps(props, {
      onScroll: (event) => {
        updateRange(event, event?.viewportHeight);
        flushOps();
        props.onScroll?.(event);
      },
      onResize: (event) => {
        updateRange(null, event?.height);
        flushOps();
        props.onResize?.(event);
      },
      children: [spacerId],
    })
  );

  effect(() => {
    updateRange();
    flushOps();
  });

  return containerId;
}

export function createResource(fetcher, options = {}) {
  const loading = signal(false);
  const data = signal(undefined);
  const error = signal(null);
  const source = typeof options.source === "function" ? options.source : null;
  let token = 0;

  const load = () => {
    const current = ++token;
    loading.set(true);
    error.set(null);
    let pending;
    try {
      pending = Promise.resolve(fetcher(source ? source() : undefined));
    } catch (err) {
      pending = Promise.reject(err);
    }
    pending.then(
      (value) => {
        if (current !== token) return;
        batch(() => {
          data.set(value);
          loading.set(false);
        });
      },
      (err) => {
        if (current !== token) return;
        batch(() => {
          error.set(err instanceof Error ? err : new Error(String(err)));
          loading.set(false);
        });
      }
    );
    return pending;
  };

  const resource = {
    loading: () => loading(),
    data: () => data(),
    error: () => error(),
    refetch: load,
  };
  if (source) {
    effect(() => {
      source();
      load();
    });
  } else {
    load();
  }
  return resource;
}

export function ErrorBoundary(props = {}) {
  const containerId = createNode("view", props);
  const fallbackFn = readPropGetter(props, "fallback");
  const childrenFn = readPropGetter(props, "children");
  const branch = createBranch(containerId);

  effect(() => {
    try {
      branch.render(childrenFn ?? (() => null), (render) => (typeof render === "function" ? render() : render));
    } catch (err) {
      branch.clear();
      const error = err instanceof Error ? err : new Error(String(err));
      const fallback = fallbackFn;
      branch.render(() => (fallback ? fallback(error) : Text({ children: error.message })), (render) =>
        typeof render === "function" ? render() : render
      );
    }
  });

  onCleanup(branch.clear);
  return containerId;
}

function snapshotHmrSignals() {
  const snap = new Map();
  for (const [key, sig] of hmrActiveSignals.entries()) {
    snap.set(key, sig());
  }
  return snap;
}

function captureHmrSignals() {
  hmrBackupSignals = new Map(hmrActiveSignals);
  hmrPreservedValues = snapshotHmrSignals();
  hmrActiveSignals.clear();
}

function clearHmrCapture() {
  hmrBackupSignals = null;
  hmrPreservedValues = null;
  hmrPrepared = false;
}

globalThis.__apus_hmr_prepare = () => {
  captureHmrSignals();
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
  clearHmrCapture();
};

export function mount(rootFn) {
  const prevMount = activeMount;
  if (!hmrPrepared && prevMount !== null) captureHmrSignals();

  let nextDispose = null;
  let nextRootId = null;

  try {
    batch(() => {
      createRoot((dispose) => {
        nextDispose = dispose;
        nextRootId = rootFn();
      });
      if (prevMount) {
        retire(prevMount.dispose);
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

  if (!journal) clearHmrCapture();
  else journal.undo.push(() => { activeMount = prevMount; nextDispose(); });
  const current = { dispose: nextDispose, rootId: nextRootId };
  activeMount = current;

  return () => {
    if (activeMount !== current) return;
    if (journal) {
      if (!hmrBackupSignals) captureHmrSignals();
      journal.undo.push(() => { activeMount = current; });
    }
    activeMount = null;
    hmrActiveSignals.clear();
    batch(() => {
      retire(nextDispose);
      enqueueOp({ op: "remove", id: nextRootId });
    });
  };
}

globalThis.__apus_dispatch = (handlerId, arg) => {
  if ((handlerId >>> 0) >= 0x80000000) {
    globalThis.__apus_plugin_event?.(handlerId >>> 0, null, JSON.stringify(arg ?? null));
    return;
  }
  const fn = handlers.get(handlerId);
  if (fn) batch(() => fn(arg));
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
      if ((pair[1] >>> 0) >= 0x80000000) {
        const sameScope = (targetId >>> 16) === (pair[1] >>> 16);
        globalThis.__apus_plugin_event?.(pair[1] >>> 0, pair[0] >>> 0, JSON.stringify({
          ...payload, type, target: sameScope ? targetId & 0xffff : null, currentTarget: pair[0] & 0xffff,
        }));
        continue;
      }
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
  if (journal) journal.undo.push(() => activeTimers.delete(id));
  if (typeof globalThis.__apus_timer_set === "function") {
    globalThis.__apus_timer_set(id, delay, repeat);
  }
  return id;
}

function cancelTimer(id) {
  const previous = activeTimers.get(id);
  if (!activeTimers.delete(id)) return;
  if (journal && !finishing) journal.undo.push(() => activeTimers.set(id, previous));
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
  globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
}

globalThis.__apus_timer_fire = (id, repeating) => {
  const fn = activeTimers.get(id);
  if (!fn) return;
  if (!repeating) activeTimers.delete(id);
  batch(() => fn());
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
    if (type === "abort" && typeof listener === "function") this._listeners.add(listener);
  }

  removeEventListener(type, listener) {
    if (type === "abort") this._listeners.delete(listener);
  }

  throwIfAborted() {
    if (this.aborted) throw this.reason;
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
    for (const listener of listeners) listener(event);
    if (typeof signal.onabort === "function") signal.onabort(event);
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

function requestHttp(url, opts, stream, handlers) {
  const { signal, body } = opts;
  const available = typeof globalThis.__apus_http_start === "function";
  if (!available || signal?.aborted) {
    const aborted = signal?.aborted && (stream || available);
    handlers.onError(aborted ? abortRejection(signal) : new Error("native HTTP bridge unavailable"));
    return { close() {} };
  }

  const id = nextHttpId++;
  function finish() {
    if (!activeHttp.delete(id)) return false;
    unlistenAbort(signal, onAbort);
    return true;
  }
  function cancel() {
    if (!finish()) return false;
    if (typeof globalThis.__apus_http_abort === "function") globalThis.__apus_http_abort(id);
    return true;
  }
  function onAbort() {
    if (cancel()) handlers.onError(abortRejection(signal));
  }

  activeHttp.set(id, { ...handlers, finish });
  try {
    listenAbort(signal, onAbort);
    const headers = normalizeHeaders(opts.headers);
    if (stream && !headers.some(([key]) => key.toLowerCase() === "accept")) {
      headers.push(["Accept", "text/event-stream"]);
    }
    const method = opts.method || (stream && body != null ? "POST" : "GET");
    globalThis.__apus_http_start({
      id, stream, headers,
      method: String(method).toUpperCase(),
      url: String(url),
      body: body != null ? String(body) : undefined,
    });
  } catch (err) {
    if (finish()) handlers.onError(err);
  }
  return { close() { cancel(); } };
}

globalThis.__apus_http_event = (ev) => {
  const entry = activeHttp.get(ev.id);
  if (!entry) return;
  batch(() => {
    if (ev.type === "head") entry.onHead(ev.status, ev.headers || {});
    else if (ev.type === "chunk") entry.onChunk(ev.data);
    else if (ev.type === "done" && entry.finish()) entry.onDone();
    else if (ev.type === "error" && entry.finish()) entry.onError(new Error(ev.message || "network error"));
  });
};

export function fetch(url, init = {}) {
  return new Promise((resolve, reject) => {
    let status = 0;
    let headers = {};
    const chunks = [];
    requestHttp(url, init ?? {}, false, {
      onHead(code, values) {
        status = code;
        headers = values;
      },
      onChunk: (data) => chunks.push(data),
      onDone: () => resolve(makeResponse(status, headers, chunks)),
      onError: reject,
    });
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
  let buf = "";
  let eventName = "message";
  let dataLines = [];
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

  return requestHttp(url, opts, true, {
    onHead: (status, hdrs) => opts.onOpen?.({ status, headers: hdrs }),
    onChunk: (chunk) => {
      buf += chunk.replace(/\r\n/g, "\n");
      let nl;
      while ((nl = buf.indexOf("\n")) !== -1) {
        const line = buf.slice(0, nl);
        buf = buf.slice(nl + 1);
        if (line === "") flushEvent();
        else if (line.startsWith(":")) continue;
        else if (line.startsWith("event:")) eventName = line.slice(6).trim() || "message";
        else if (line.startsWith("data:")) addDataLine(line);
      }
    },
    onDone: () => {
      if (buf.startsWith("data:")) addDataLine(buf);
      flushEvent();
      opts.onDone?.();
    },
    onError: (err) => opts.onError?.(err),
  });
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


export class DesktopError extends Error {
  constructor(method, code, message) {
    super(message);
    this.name = "DesktopError";
    this.method = method;
    this.code = code;
  }
}

let desktopId = 0;
const desktopPending = new Map();
globalThis.__apus_desktop_result = (id, code, value) => desktopPending.get(id)?.(code, value);

function desktopRequest(method, options = {}, argument = "", extra = "") {
  return new Promise((resolve, reject) => {
    const { signal } = options;
    const id = ++desktopId;
    const abort = () => {
      globalThis.__apus_desktop_cancel?.(id);
      finish("ABORTED", "Request aborted");
    };
    const finish = (code, value) => {
      desktopPending.delete(id);
      unlistenAbort(signal, abort);
      if (code) return reject(new DesktopError(method, code, value));
      if (method === "invoke") return resolve(value);
      if (method === "readBytes") {
        if (typeof value !== "string" || !/^(?:[0-9a-f]{2})*$/i.test(value)) {
          return reject(new DesktopError(method, "PLATFORM_ERROR", "Invalid byte data"));
        }
        const bytes = new Uint8Array(value.length / 2);
        for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(value.slice(i*2, i*2+2), 16);
        return resolve(bytes);
      }
      if (["isMaximized", "reducedMotion", "isFullscreen"].includes(method)) return resolve(value === "true");
      if (method === "clientSize") {
        try {
          const [width, height] = JSON.parse(value);
          return resolve({ width, height });
        } catch {
          return reject(new DesktopError(method, "PLATFORM_ERROR", "Invalid client size"));
        }
      }
      resolve(["openFile", "saveFile", "readClipboard", "theme", "appDataDir", "readText", "kvGet", "locale"].includes(method) ? (value ?? null) : undefined);
    };
    if (signal?.aborted) return finish("ABORTED", "Request aborted");
    if (typeof globalThis.__apus_desktop !== "function") return finish("UNSUPPORTED", "Desktop unavailable");
    if (typeof argument !== "string" || typeof extra !== "string") return finish("INVALID_ARGUMENT", "Expected string");
    desktopPending.set(id, finish);
    listenAbort(signal, abort);
    try {
      globalThis.__apus_desktop(id, method, argument, extra);
    } catch (error) {
      finish("PLATFORM_ERROR", String(error));
    }
  });
}

const DESKTOP_METHODS = [
  ["invoke", (name, payload = "", options) => desktopRequest("invoke", options, name, payload)],
  ...["appDataDir", "locale", "reducedMotion", "isFullscreen"].map(name => [name, o => desktopRequest(name, o)]),
  ...["readText", "readBytes", "kvGet", "kvDelete"].map(name => [name, (key, o) => desktopRequest(name, o, key)]),
  ...["writeText", "kvSet"].map(name => [name, (key, value, o) => desktopRequest(name, o, key, value)]),
  ["writeBytes", (path, bytes, o) => {
    const hex = Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
    return desktopRequest("writeBytes", o, path, hex);
  }],
  ["openFile", (o) => desktopRequest("openFile", o, o?.title ?? "")],
  ["saveFile", (o) => desktopRequest("saveFile", o, o?.title ?? "", o?.defaultName ?? "")],
  ["readClipboard", (o) => desktopRequest("readClipboard", o)],
  ["writeClipboard", (text, o) => desktopRequest("writeClipboard", o, text)],
  ["theme", (o) => desktopRequest("theme", o)],
  ["setTitle", (title, o) => desktopRequest("setTitle", o, title)],
  ["minimize", (o) => desktopRequest("minimize", o)],
  ["maximize", (o) => desktopRequest("maximize", o)],
  ["restore", (o) => desktopRequest("restore", o)],
  ["toggleMaximize", (o) => desktopRequest("toggleMaximize", o)],
  ["startDrag", (o) => desktopRequest("startDrag", o)],
  ["isMaximized", (o) => desktopRequest("isMaximized", o)],
  ["clientSize", (o) => desktopRequest("clientSize", o)],
  ["openExternal", (url, o) => desktopRequest("openExternal", o, url)],
  ["revealInFolder", (path, o) => desktopRequest("revealInFolder", o, path)],
];

export const desktop = Object.fromEntries(DESKTOP_METHODS);
