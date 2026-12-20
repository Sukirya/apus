# apus-js

## Boundaries

- Embeds QuickJS-NG (`rquickjs`) and bridges `@apus/runtime` JS modules to `apus_runtime::UiTree`.
- `#![forbid(unsafe_code)]`. Never depends on `apus-platform` or rendering crates.

## Invariants

- Registers `@apus/runtime` (embedded from `packages/apus-runtime/src/runtime.js`) as a built-in ES module and exposes `__apus_commit(ops)` on `globalThis`.
- All tree mutations produced during `eval_module` or `dispatch_handler` are buffered and committed atomically to `UiTree::apply_batch` after JS execution returns.
- Malformed host-bridge ops discard the pending batch and return `JsError::HostBridge` without mutating `UiTree`.

## Verification

```bash
cargo test -p apus-js
```
