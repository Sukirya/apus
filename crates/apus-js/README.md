# apus-js

## Boundaries

- Embeds QuickJS-NG (`rquickjs`) and bridges `@apus/runtime` JS modules to `apus_runtime::UiTree`.
- Never depends on `apus-platform` or rendering crates. The network transport uses Windows WinHTTP for HTTP, HTTPS, WS and WSS. Other targets report unsupported network requests asynchronously.

## Invariants

- Registers `@apus/runtime` (embedded from `packages/apus-runtime/src/runtime.js`) as a built-in ES module and exposes `__apus_commit(ops)`, timers (`setTimeout`/`setInterval`), `fetch`, `streamSSE`, `WebSocket`, `AbortController`/`AbortSignal`, and `__apus_copy_text` (drained by the host via `JsEngine::take_copied_text`).
- `setEvent` accepts `click`, `input`, `submit`, `pointerdown`, `pointerdownoutside`, `keydown`, `focus`, `blur`, `scroll`, and `resize`. Path-based pointer and key events dispatch through `__apus_dispatch_event` with `{ type, target, currentTarget, defaultPrevented, stopPropagation(), preventDefault() }`; `sync_layout_metrics` populates `__apus_measure(id)` for synchronous `getBoundingRect()` reads.
- `WebSocket` bridges to `__apus_ws_start`, `__apus_ws_send`, and `__apus_ws_close`; worker events reach JS through `__apus_ws_event` (`open`/`message`/`close`/`error`). Client frames are masked, server frames are unmasked; text frames and fragmented text are reassembled, pings are answered with pongs, binary frames are ignored, and `wss://` is Windows-only via WinHTTP (each connection uses a blocking receive thread plus a send/command coordinator thread).
- `fetch(url, { signal })` and `streamSSE(url, { signal })` reject/report `AbortError` and call `__apus_http_abort(id)`, which removes the pending cancel entry and stops the worker; both clear their `activeHttp` entry on settle, close, or abort.
- All tree mutations produced during `eval_module`, `reload_module`, `dispatch_handler`, timers, or network callbacks are buffered and committed atomically to `UiTree::apply_batch` after JS execution returns. `reload_module` calls `__apus_hmr_prepare` before module evaluation and rolls back via `__apus_hmr_rollback` on error so the previous valid tree and signal values remain intact.
- The JS runtime retains replaced roots and branch handlers until the tree accepts the batch. Failure restores signal assignments, memo dependencies and the previous mount. Mutations inside signal values, arbitrary user side effects and external I/O are outside this guarantee.
- Each due timer and network event runs in its own transaction, including queued microtasks even if the callback throws. One-shot timers are consumed once. Polling continues after a failure and returns the first error. Interactive hosts must still present successful updates.
- Each frame delivers focus, scroll and resize observations in that order. Each handler commits independently. Layout and metrics settle before the first error is returned. After eight rounds, interactive hosts schedule a follow-up frame if observations remain, even on error.
- Desktop requests become visible to the host only after commit. Rollback rejects staged requests with `ABORTED` and discards reactive changes made by rejection handlers. Cancellation remains final across rollback.
- Each bridge call shares a budget of 4096 QuickJS jobs and 100,000 VM interrupt checks across execution, cleanup and rollback. The interrupt count bounds synchronous JS loops independently of machine speed. It cannot preempt blocking native calls. Rollback handles up to 16 rounds of new requests or cleanup jobs. Microtasks queued by successful disposal run in separate transactions before the next event. A subsequent cleanup failure cannot undo an already committed tree.
- Exhaustion stops timers, discards queued desktop requests, signals network cancellation and disables further dispatch. `reload_module` evaluates the replacement in a fresh engine and tree, keeping the clock and waker. A failed replacement leaves the last tree visible. Successful recovery resets JS state and plugins. Hosts must discard old desktop replies before dispatching to the new engine.
- Malformed host-bridge ops discard the pending batch and return `JsError::HostBridge` without mutating `UiTree`.
- Background network worker threads notify the UI thread via an injected `WakeFn` callback (e.g. Win32 `PostMessageW`) so idle windows keep zero polling wakeups. `has_pending_net` stays true while any HTTP cancel handle or WebSocket connection remains registered; terminal events remove their entries.

## Plugin UI

PluginRealm owns an independent QuickJS runtime without application globals or a module loader. The host assigns the subject, drains Message batches and checks the supplied token before executing any request. A plugin uses bridge.request(token, body) to get a promise and a cancel function. Drop the realm to destroy it. Discard outstanding work on the host when its owner goes away.

PluginView binds a UI-only realm to a host-owned slot. Call flush at frame boundaries with an authorization callback. Each authorized body is a JSON array of TreeOps, applied atomically. Version 1 reserves local ID 0 for the scope root. Child IDs range from 1 to 65535. Each batch allows 1024 operations, each scope allows 2048 children with depth at most 64. Raw image sources, global focus, focus traps, portals and root replacement are rejected. Pass host event handler IDs and string payloads to dispatch for routing to bridge.onEvent. Call unmount before releasing the view to remove its nodes. The host owns scheduling and error reporting.

For automatic routing, call `JsEngine::mount_plugin` with a host slot, protocol version, subject, source and authorization callback. Pass the engine and tree to the normal window loop or drive `poll_timers` yourself. The returned root identifies the view for `unmount_plugin`. Each tick delivers up to eight queued events and processes up to eight bridge messages per view. The callback checks each token at execution time. Removing the slot releases its realm on the next bridge commit or poll. A failed plugin callback removes only that view.

Managed events are asynchronous. The listener receives a local handler ID and a JSON string. Path events carry type, local target, local currentTarget and pointer or key data. Direct callbacks carry the serialized argument or null. A plugin cannot cancel host propagation. Outside pointer listeners are forbidden. Events from rejected host transactions are discarded. Each host transaction and each plugin queue retain up to 256 events, each at most 64 KiB. Excess events are dropped.

Run cargo test -p apus-js realm and cargo test -p apus-runtime scope::.

## Verification

```bash
cargo test -p apus-js
cargo test --locked -p apus-js --test long_list -- --include-ignored
```

The ignored test scrolls through all 10,010 rows and back. Set `APUS_LIST_ROUNDS` to repeat within the same engine. Each step checks mounted rows, native nodes, timers and event handlers. Unmount must release the tree and timers.
