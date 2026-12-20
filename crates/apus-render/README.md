# apus-render

## Boundaries

- Owns the CPU-first 2D software rasterizer (`SoftwareRenderer`), PNG encoder, and GPU display-list lowering (`lower_display_list`).
- Never depends on `apus-style`, `apus-layout`, or `apus-platform`; consumes `DisplayList` (`DrawCmd`) only.
- `DrawCmd::PushClipRounded` clips in software at SDF antialiased rounded-rect coverage, intersecting any enclosing rectangular clips and dirty-rect bounds. Rounded masks are accounted per pixel for rects, gradients, strokes, images, and text.
- `lower_display_list` approximates `PushClipRounded` as its rectangular clip; the Vulkan path does not yet mask rounded corners.
- SVG rasterization supports `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path`, `text`, and `g` groups with inherited `fill`, `stroke`, `stroke-width`, cumulative `opacity`, font attributes (`font-size`, `font-family`, `font-weight`), and `text-anchor`. Shapes and groups accept `transform` with `translate`, `scale`, and `rotate` (composed in document order); rotated shapes are rasterized via polygon tessellation.
- SVG `<text>` is shaped through `apus-text` using the same glyph cache and metrics as `SoftwareRenderer` at the scaled pixel font size; `x`/`y` place the text origin and baseline (baseline is derived from line metrics, not exact font ascent). Nested tags inside text are stripped and XML entities (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&#39;`, numeric decimal/hex) are decoded. Text inherits group `transform` translation and uniform scale via mean scale; rotation of glyphs is not applied, non-uniform scale is approximated by mean scale, and text stroke is ignored.
- `load_image` accepts inline `<svg>`, filesystem PNG/SVG paths, and `data:` URLs for `image/svg+xml` (percent-encoded or `;base64`) and `image/png;base64`, with an inline base64 decoder. Other MIME types, non-base64 PNG data URLs, and other image formats are unsupported.

## Architecture decision (CPU-first)

- CPU software rasterization is the default rendering backend for standard 2D UI windows: zero GPU driver working-set bloat (~8–12 MiB total vs ~28–50 MiB with Vulkan/DX12 drivers), instant startup, and 100% deterministic pixel parity across desktop, offscreen capture, and headless CI.
- `apus-gpu` (Vulkan 1.3, and future GPU backends) remains available as an opt-in backend (`--backend vulkan`) for heavy shaders, 3D/canvas/video, or high-throughput animations.

## Verification

```bash
cargo test -p apus-render
apus/target/release/apus.exe bench apus/target/verify/tsx-slice/counter.js --backend software --width 760 --height 460 --frames 60
```
