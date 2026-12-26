# @apus/runtime

For accepts an optional deferMount flag. Inside a batch, it creates the container immediately and runs its first list reconciliation when the batch flushes. This uses the latest items and skips disposed lists. It keeps nested rich content in the same commit while reducing synchronous call depth. The default is immediate mounting.


## Boundaries

- Owns fine-grained push-pull reactivity (`signal`, `memo`, `effect`, `batch`, `createRoot`, `onCleanup`, `createContext`, `useContext`, `splitProps`, `defineTheme`), PascalCase UI primitives (`View`, `ScrollView`, `Text`, `Input`, `Image`, `Show`, `For`, `mount`, `flushOps`), and host-bridged networking (`fetch`, `streamSSE`, `WebSocket`, `AbortController`/`AbortSignal`).
- Zero external npm dependencies; `src/runtime.js` is standard ES2022 shared directly by Node tests and `apus-js` (QuickJS-NG).

## Invariants

- Push-pull evaluation: `signal.set` marks dependents dirty and defers `memo` recomputation until read; diamond dependencies recompute at most once per transaction without glitches.
- `batch` defers both `effect` flushes and `__apus_commit` host op commits until the outermost batch exits.
- `createRoot` / `effect` disposal unsubscribes all owned computations and releases registered event handlers. `createContext` / `useContext` resolve through the owner parent chain.
- Under QuickJS, committing ops stages a batch. Replaced roots and branches stop emitting updates immediately and release their handlers only after host acceptance. A rejected update can retry the same signal assignment. Standalone JS hosts commit synchronously.
- Reactive props are passed as JS property getters (or accessor functions); `splitProps` preserves property descriptors so forwarded props stay reactive.
- `View`, `ScrollView`, `Portal`, `Image`, and `Input` bind `class` (precompiled class specs), `style` (`setInlineStyle`), `tokens` (`setTokens`), `disabled` (`setDisabled`), `focusable` (`setFocusable`), `trapFocus`/`restoreFocus` (`setFocusTrap`), `role` (`setRole`), `aria-*` (`setAria`), `data-*` (`setData`), `ref` (`ElementRef` with `focus()`, `blur()`, `getBoundingRect()`), and host events (`onClick`/`onPointerDown`/`onPointerDownOutside`/`onKeyDown`/`onFocus`/`onBlur`/`onScroll`/`onResize`; `Input` also binds `onInput`/`onSubmit`). Pointer and key events receive full event objects with `stopPropagation()` and `preventDefault()`.
- Empty `<Show>` containers hide via `display: none` so inactive conditional branches take no flex space or gap.
- Child values accept functions recursively (`collectNodeIds` invokes thunks before flattening), so compiler-emitted lazy component children and nested component wrappers mount only when a container reads `props.children`.
- Object `style` maps stringify values; numeric values get a `px` suffix except the unitless properties `opacity`, `flex-grow`, `flex-shrink`, `z-index`, and `font-weight`.
- `copyText` forwards text to the host `__apus_copy_text` bridge when present and returns `false` otherwise.
- `fetch(url, { signal })` and `streamSSE(url, { signal })` reject/report an `AbortError` (already-aborted signals reject immediately without starting a request), call `__apus_http_abort(id)`, and remove the `activeHttp` entry; settled/closed/failed requests also remove their entry and abort listener.
- `WebSocket` state machine (`CONNECTING` -> `OPEN` -> `CLOSING` -> `CLOSED`) dispatches `onopen`/`onmessage`/`onclose`/`onerror` from `__apus_ws_event`; `send`/`close` forward to `__apus_ws_send`/`__apus_ws_close`. Bridge events are evaluated inside `batch` so handler-driven ops flush once. `onerror` is followed by `onclose` with code 1006; text messages only (binary frames ignored).

## Desktop data

The trusted Windows application can read and write UTF-8 text and Uint8Array files through desktop. Paths have the application's filesystem permissions. A worker processes file and KV requests in submission order. The queue holds 64 pending requests per window. A full queue rejects new requests with PLATFORM_ERROR. Closing the window waits for accepted writes. Aborting a promise after dispatch does not undo a write. Byte conversion still runs on the JS thread. Persistent KV uses UTF-8 strings, keys of 1 to 120 UTF-8 bytes without NUL, and null for missing entries. The application data directory is scoped to the canonical entry file path under LOCALAPPDATA. Moving the entry selects a different directory. Window fullscreen is detected by comparing window and monitor bounds.

## Verification

```bash
node packages/apus-runtime/src/runtime.test.mjs
```
