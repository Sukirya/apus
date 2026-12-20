# apus-js

## Boundaries

- Embeds QuickJS-NG (`rquickjs`) and bridges `@apus/runtime` JS modules to `apus_runtime::UiTree`.
- Never depends on `apus-platform` or rendering crates; `unsafe` is quarantined solely inside the Windows WinHTTP helper in `src/net.rs` for `https://` requests (`http://` uses pure-Rust `std::net::TcpStream`).

## Invariants

- Registers `@apus/runtime` (embedded from `packages/apus-runtime/src/runtime.js`) as a built-in ES module and exposes `__apus_commit(ops)`, timers (`setTimeout`/`setInterval`), `fetch`, `streamSSE`, and `__apus_copy_text` (drained by the host via `JsEngine::take_copied_text`).
- All tree mutations produced during `eval_module`, `dispatch_handler`, timers, or network callbacks are buffered and committed atomically to `UiTree::apply_batch` after JS execution returns.
- Malformed host-bridge ops discard the pending batch and return `JsError::HostBridge` without mutating `UiTree`.
- Background HTTP worker threads notify the UI thread via an injected `WakeFn` callback (e.g. Win32 `PostMessageW`) so idle windows keep zero polling wakeups.

## Verification

```bash
cargo test -p apus-js
```
