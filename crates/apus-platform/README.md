# apus-platform

## Boundaries

- Owns native window creation, window controls, native file dialogs, system theme queries, external URL / folder reveal, DPI awareness, message loop, and input translation into platform-neutral `WindowEvent`s.
- Keeps all OS-specific types (`windows-sys`) confined here; layout, runtime, and rendering crates never depend on `apus-platform`.

## Invariants

- MSAA exposes the focused name on the client object and restores its default name on blur. UI Automation requests a control tree through `WM_GETOBJECT`. The app supplies nodes in parent-first order with physical client bounds. Actions return to the window thread by node ID.
- The UI Automation tree is built on demand. Clean repaints and paint-only animation ticks reuse the snapshot. The provider exposes navigation, screen bounds, focus, names, control types, enabled state and applicable Invoke, Toggle, SelectionItem and ExpandCollapse patterns. Text editing and multi-selection are unsupported.
- Enables Per-Monitor V2 DPI awareness on Win32; pointer coordinates are converted to logical pixels (`physical / scale`) before emission.
- Presents software surfaces directly from BGRA pixel buffers (`present_bgra` / `present_bgra_rect`) via `StretchDIBits` without an intermediate RGBA-to-BGRA scratch buffer; partial blits adjust `ySrc = height - (y + h)` for top-down DIBs.
- Idle renders zero frames: `Window::run` blocks in `GetMessageW` and `WM_PAINT` validates the update region via `BeginPaint`/`EndPaint`. Redraws occur only on OS paint/resize/DPI events, active animation, caret blink or JS timers, background `WindowWaker::wake()` posts, or explicit `request_redraw()`.
- `Window::drop` clears `GWLP_USERDATA` before `DestroyWindow` so `wnd_proc` never dereferences freed state.
- Any handle derived from `Window::raw_handle()` is valid only while the `Window` is alive; embed it nowhere that can outlive the window.
- Win32 IME emits committed text before any new preedit from the same message. Zero flags and end-of-composition clear the preview. Each window pairs UTF-16 surrogate units from WM_CHAR and discards pending halves on focus loss or IME composition.
- `WindowHandle::close` posts `WM_CLOSE`, so it reaches the `CloseRequested` handler exactly like the title-bar button; the message loop exits only when the handler returns `ControlFlow::Exit`.
- File dialogs are modal and block the calling thread; they must be called on the window's owning thread and return UTF-8 paths (`None` on cancel). Open uses `OFN_FILEMUSTEXIST`; save uses `OFN_OVERWRITEPROMPT` and does not require the target to exist.
- `system_theme_is_dark` reads `HKCU\...\Themes\Personalize\AppsUseLightTheme`; it returns `false` (light) when the value is missing or unreadable.
- `open_external_url` and `reveal_in_folder` delegate to the shell (`ShellExecuteW`) and surface shell failure codes as `PlatformError::OsError`; non-Windows targets return `PlatformError::UnsupportedPlatform`.

## Unencodable pitfalls

- On Win32, hidden windows (`visible: false`) do not receive `WM_PAINT` from `InvalidateRect`. Tests verifying paint/present must use a visible window.
- `SetWindowPos` dispatches `WM_SIZE` synchronously; call `WindowHandle::set_client_size` inside the active event loop if the caller needs the `Resized` callback.
- `start_drag` enters the Win32 modal move loop; call it from a pointer-down handler on the custom title-bar region and do not expect `PointerMoved` events until the drag ends.
- `minimize`/`maximize`/`restore` and `close` post or send synchronously on the window's thread; do not call them from other threads via a copied `HWND`.

## Verification

```bash
cargo test -p apus-platform
cargo clippy -p apus-platform --all-targets -- -D warnings
```
