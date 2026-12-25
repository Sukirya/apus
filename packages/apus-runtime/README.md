# @apus/runtime

## Boundaries

- Owns fine-grained push-pull reactivity (`signal`, `memo`, `effect`, `batch`, `createRoot`, `onCleanup`, `createContext`, `useContext`, `splitProps`, `defineTheme`), PascalCase UI primitives (`View`, `ScrollView`, `Text`, `Input`, `Image`, `Show`, `For`, `mount`, `flushOps`), and host-bridged networking (`fetch`, `streamSSE`, `WebSocket`, `AbortController`/`AbortSignal`).
- Zero external npm dependencies; `src/runtime.js` is standard ES2022 shared directly by Node tests and `apus-js` (QuickJS-NG).

## Invariants

- Push-pull evaluation: `signal.set` marks dependents dirty and defers `memo` recomputation until read; diamond dependencies recompute at most once per transaction without glitches.
- `batch` defers both `effect` flushes and `__apus_commit` host op commits until the outermost batch exits.
- `createRoot` / `effect` disposal unsubscribes all owned computations and releases registered event handlers. `createContext` / `useContext` resolve through the owner parent chain.
- `mount` tracks the active root; re-mounting during HMR disposes the previous root and replaces it atomically in one batch while `__hmrSignal` restores preserved values captured by `__apus_hmr_prepare` (and rolls back via `__apus_hmr_rollback` if the new root throws).
- Reactive props are passed as JS property getters (or accessor functions); `splitProps` preserves property descriptors so forwarded props stay reactive.
- `View`, `ScrollView`, `Portal`, `Image`, and `Input` bind `class` (precompiled class specs), `style` (`setInlineStyle`), `tokens` (`setTokens`), `disabled` (`setDisabled`), `focusable` (`setFocusable`), `trapFocus`/`restoreFocus` (`setFocusTrap`), `role` (`setRole`), `aria-*` (`setAria`), `data-*` (`setData`), `ref` (`ElementRef` with `focus()`, `blur()`, `getBoundingRect()`), and host events (`onClick`/`onPointerDown`/`onPointerDownOutside`/`onKeyDown`/`onFocus`/`onBlur`/`onScroll`/`onResize`; `Input` also binds `onInput`/`onSubmit`). Pointer and key events receive full event objects with `stopPropagation()` and `preventDefault()`.
- Empty `<Show>` containers hide via `display: none` so inactive conditional branches take no flex space or gap.
- Child values accept functions recursively (`collectNodeIds` invokes thunks before flattening), so compiler-emitted lazy component children and nested component wrappers mount only when a container reads `props.children`.
- Object `style` maps stringify values; numeric values get a `px` suffix except the unitless properties `opacity`, `flex-grow`, `flex-shrink`, `z-index`, and `font-weight`.
- `copyText` forwards text to the host `__apus_copy_text` bridge when present and returns `false` otherwise.
- `fetch(url, { signal })` and `streamSSE(url, { signal })` reject/report an `AbortError` (already-aborted signals reject immediately without starting a request), call `__apus_http_abort(id)`, and remove the `activeHttp` entry; settled/closed/failed requests also remove their entry and abort listener.
- `WebSocket` state machine (`CONNECTING` -> `OPEN` -> `CLOSING` -> `CLOSED`) dispatches `onopen`/`onmessage`/`onclose`/`onerror` from `__apus_ws_event`; `send`/`close` forward to `__apus_ws_send`/`__apus_ws_close`. Bridge events are evaluated inside `batch` so handler-driven ops flush once. `onerror` is followed by `onclose` with code 1006; text messages only (binary frames ignored).

## Verification

```bash
node packages/apus-runtime/src/runtime.test.mjs
```
