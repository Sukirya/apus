# apus-js

## Boundaries

- Embeds QuickJS-NG (`rquickjs`) and bridges `@apus/runtime` JS modules to `apus_runtime::UiTree`.
- Never depends on `apus-platform` or rendering crates; `unsafe` is quarantined solely inside `src/net.rs`, in the Windows WinHTTP helper for `https://` and `wss://` (`http://` and `ws://` use pure-Rust `std::net::TcpStream`).

## Invariants

- Registers `@apus/runtime` (embedded from `packages/apus-runtime/src/runtime.js`) as a built-in ES module and exposes `__apus_commit(ops)`, timers (`setTimeout`/`setInterval`), `fetch`, `streamSSE`, `WebSocket`, `AbortController`/`AbortSignal`, and `__apus_copy_text` (drained by the host via `JsEngine::take_copied_text`).
- `setEvent` accepts `click`, `input`, `submit`, `pointerdown`, and `keydown`. Pointer-down handlers receive `{ x, y }` via `JsEngine::dispatch_handler_pointer`; key-down handlers receive the key label string via `dispatch_handler_arg`.
- `WebSocket` bridges to `__apus_ws_start`, `__apus_ws_send`, and `__apus_ws_close`; worker events reach JS through `__apus_ws_event` (`open`/`message`/`close`/`error`). Client frames are masked, server frames are unmasked; text frames and fragmented text are reassembled, pings are answered with pongs, binary frames are ignored, and `wss://` is Windows-only via WinHTTP (each connection uses a blocking receive thread plus a send/command coordinator thread).
- `fetch(url, { signal })` and `streamSSE(url, { signal })` reject/report `AbortError` and call `__apus_http_abort(id)`, which removes the pending cancel entry and stops the worker; both clear their `activeHttp` entry on settle, close, or abort.
- All tree mutations produced during `eval_module`, `dispatch_handler`, timers, or network callbacks are buffered and committed atomically to `UiTree::apply_batch` after JS execution returns.
- Malformed host-bridge ops discard the pending batch and return `JsError::HostBridge` without mutating `UiTree`.
- Background network worker threads notify the UI thread via an injected `WakeFn` callback (e.g. Win32 `PostMessageW`) so idle windows keep zero polling wakeups. `has_pending_net` stays true while any HTTP cancel handle or WebSocket connection remains registered; terminal events remove their entries.

## Verification

```bash
cargo test -p apus-js
```
