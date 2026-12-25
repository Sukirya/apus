# apus-render

## Boundaries

- Owns the CPU-first tile-based 2D software rasterizer (`SoftwareRenderer`), PNG encoder/decoder (`png`), SVG rasterizer (`svg`), image cache (`media`), and dirty-rect display-list diffing (`diff_display_list`).
- Never depends on `apus-style`, `apus-layout`, or `apus-platform`; consumes `DisplayList` (`DrawCmd`) only.
- `DrawCmd::PushClipRounded` clips at SDF antialiased rounded-rect coverage, intersecting enclosing rectangular clips and dirty-rect bounds across rects, gradients, strokes, images, and text.
- SVG rasterization supports `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path`, `text`, and `g` groups with inherited `fill`, `stroke`, `stroke-width`, cumulative `opacity`, font attributes (`font-size`, `font-family`, `font-weight`), and `text-anchor`.
- `load_image` accepts inline `<svg>`, filesystem PNG/SVG paths, and `data:` URLs for `image/svg+xml` (percent-encoded or `;base64`) and `image/png;base64`.

## Architecture decision (CPU tiles + optional compute coprocessor)

- Default rendering runs on CPU 64×16 L1-resident tiles with SWAR 32-bit pixel blending, opaque tile occlusion culling, solid-tile run coalescing, and a persistent zero-dependency worker pool (`apus_gpu::pool`), keeping process working set low (~10–20 MiB) with deterministic pixel parity across desktop, offscreen, and headless CI.
- `SoftwareRenderer::with_gpu()` (`--backend gpu`) attaches the platform-native `ComputeBackend` coprocessor for compute-dense effects (large box shadows and image scaling; the backend also exposes Gaussian blur for other callers) with automatic CPU fallback and <= 1 LSB parity.

## Verification

```bash
cargo test -p apus-render
apus/target/release/apus.exe bench apus/target/verify/perf-baseline/showcase.js --width 1920 --height 1080 --frames 60
```
