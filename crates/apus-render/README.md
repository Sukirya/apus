# apus-render

## Boundaries

- Owns the CPU-first 2D software rasterizer (`SoftwareRenderer`), PNG encoder, and GPU display-list lowering (`lower_display_list`).
- Never depends on `apus-style`, `apus-layout`, or `apus-platform`; consumes `DisplayList` (`DrawCmd`) only.
- SVG rasterization inherits root `<svg>` `fill`, `stroke`, and `stroke-width` presentation attributes onto child shapes, matching browser behavior for line icons.

## Architecture decision (CPU-first)

- CPU software rasterization is the default rendering backend for standard 2D UI windows: zero GPU driver working-set bloat (~8–12 MiB total vs ~28–50 MiB with Vulkan/DX12 drivers), instant startup, and 100% deterministic pixel parity across desktop, offscreen capture, and headless CI.
- `apus-gpu` (Vulkan 1.3, and future GPU backends) remains available as an opt-in backend (`--backend vulkan`) for heavy shaders, 3D/canvas/video, or high-throughput animations.

## Verification

```bash
cargo test -p apus-render
apus/target/release/apus.exe bench apus/target/verify/tsx-slice/counter.js --backend software --width 760 --height 460 --frames 60
```
