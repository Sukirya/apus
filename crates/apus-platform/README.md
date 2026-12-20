# apus-platform

## Boundaries

- Owns native window creation, DPI awareness, message loop, and input translation into platform-neutral `WindowEvent`s.
- Keeps all OS-specific types (`windows-sys`) confined here; layout, runtime, and rendering crates never depend on `apus-platform`.

## Invariants

- Enables Per-Monitor V2 DPI awareness on Win32; pointer coordinates are converted to logical pixels (`physical / scale`) before emission.
- Idle renders zero frames: `Window::run` blocks in `GetMessageW` and `WM_PAINT` validates the update region via `BeginPaint`/`EndPaint`. Redraws occur only on OS paint/resize/DPI events or explicit `request_redraw()`.
- `Window::drop` clears `GWLP_USERDATA` before `DestroyWindow` so `wnd_proc` never dereferences freed state.
- Any `WindowTarget` created from `Window::raw_handle()` must be dropped before `Window` is dropped.

## Unencodable pitfalls

- On Win32, hidden windows (`visible: false`) do not receive `WM_PAINT` from `InvalidateRect`. Tests verifying paint/present must use a visible window.
- `SetWindowPos` dispatches `WM_SIZE` synchronously; call `WindowHandle::set_client_size` inside the active event loop if the caller needs the `Resized` callback.

## Verification

```bash
cargo test -p apus-platform
```
