# @apus/runtime

## Boundaries

- Owns fine-grained push-pull reactivity (`signal`, `memo`, `effect`, `batch`, `createRoot`, `onCleanup`), the host view-tree op emitter (`view`, `text`, `mount`, `flushOps`), and host-bridged networking (`fetch`, `streamSSE`, `WebSocket`, `AbortController`/`AbortSignal`).
- Zero external npm dependencies; `src/runtime.js` is standard ES2022 shared directly by Node tests and `apus-js` (QuickJS-NG).

## Invariants

- Push-pull evaluation: `signal.set` marks dependents dirty and defers `memo` recomputation until read; diamond dependencies recompute at most once per transaction without glitches.
- `batch` defers both `effect` flushes and `__apus_commit` host op commits until the outermost batch exits.
- `createRoot` / `effect` disposal unsubscribes all owned computations and releases registered click handlers.
- `view`, `image`, and `input` bind `onClick`/`onPointerDown`/`onKeyDown` (`click`/`pointerdown`/`keydown` host events); `input` also binds `onInput`/`onSubmit`.
- Object `style` maps stringify values; numeric values get a `px` suffix except the unitless properties `opacity`, `flex-grow`, `flex-shrink`, `z-index`, and `font-weight`.
- `copyText` forwards text to the host `__apus_copy_text` bridge when present and returns `false` otherwise.
- `fetch(url, { signal })` and `streamSSE(url, { signal })` reject/report an `AbortError` (already-aborted signals reject immediately without starting a request), call `__apus_http_abort(id)`, and remove the `activeHttp` entry; settled/closed/failed requests also remove their entry and abort listener.
- `WebSocket` state machine (`CONNECTING` -> `OPEN` -> `CLOSING` -> `CLOSED`) dispatches `onopen`/`onmessage`/`onclose`/`onerror` from `__apus_ws_event`; `send`/`close` forward to `__apus_ws_send`/`__apus_ws_close`. Bridge events are evaluated inside `batch` so handler-driven ops flush once. `onerror` is followed by `onclose` with code 1006; text messages only (binary frames ignored).

## Verification

```bash
node packages/apus-runtime/src/runtime.test.mjs
```
