# @apus/runtime

## Boundaries

- Owns fine-grained push-pull reactivity (`signal`, `memo`, `effect`, `batch`, `createRoot`, `onCleanup`) and the host view-tree op emitter (`view`, `text`, `mount`, `flushOps`).
- Zero external npm dependencies; `src/runtime.js` is standard ES2022 shared directly by Node tests and `apus-js` (QuickJS-NG).

## Invariants

- Push-pull evaluation: `signal.set` marks dependents dirty and defers `memo` recomputation until read; diamond dependencies recompute at most once per transaction without glitches.
- `batch` defers both `effect` flushes and `__apus_commit` host op commits until the outermost batch exits.
- `createRoot` / `effect` disposal unsubscribes all owned computations and releases registered click handlers.
- `copyText` forwards text to the host `__apus_copy_text` bridge when present and returns `false` otherwise.

## Verification

```bash
node packages/apus-runtime/src/runtime.test.mjs
```
