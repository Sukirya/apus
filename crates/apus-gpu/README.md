# apus-gpu

## Boundaries

- Owns GPU HAL types (`GpuQuad`, `GpuFrame`, `AlphaAtlas`, `RawWindowHandle`, `DrawCmd`) and the Vulkan 1.3 backend (`OffscreenTarget`, `WindowTarget`).
- Never depends on `apus-platform`, `apus-text`, `apus-style`, or `apus-layout`. Window surfaces are created solely from platform-tagged raw handles (`cfg(windows)` Win32 `HINSTANCE`/`HWND`).
- Shaders (`shaders/quad.wgsl`) compile to SPIR-V 1.3 at build time in pure Rust (`build.rs` + `naga`), with no external `glslc`/`dxc`.

## Invariants

- `DrawCmd::PushClipRounded { rect, radius }` carries a corner radius for display-list producers; GPU lowering currently treats it as a rectangular clip (renderer-side approximation, not an invariant the HAL can enforce).
- Requires Vulkan 1.3+ with core `dynamic_rendering` and `synchronization2` (prefers discrete GPU when multiple devices are present).
- Targets (`OffscreenTarget`, `WindowTarget`) share `Arc<VulkanCore>` so device/instance teardown always happens after all swapchain, image, and buffer handles are destroyed.
- `WindowTarget::resize` defers swapchain recreation until the next non-zero `render_window` call; minimized (`0x0`) surfaces skip presentation without error.
- `WindowTarget` requires the caller's native window handle to outlive the `WindowTarget`.

## Verification

```bash
cargo test -p apus-gpu
cargo run -p apus-cli -- render-js target/verify/smoke/chat.js --backend vulkan --width 760 --height 500 --out target/verify/vulkan-slice/chat-vulkan.png --stats
```
