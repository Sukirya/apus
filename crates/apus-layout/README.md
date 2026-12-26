# apus-layout

## Boundaries

- Owns box layout: flexbox (`column`/`row`, `wrap`, `flex-grow`/`flex-shrink`), basic CSS grid, absolute overlays, scroll offset and clip propagation, and intrinsic measurement. Never parses styles or draws.
- `#![forbid(unsafe_code)]`.

## Invariants

- Non-wrapping rows measure auto-height children at their post-shrink widths. Wrapped rows stretch within a line.

- Grid containers (`display: grid`) resolve column tracks against inner width: `Npx` and `N%` are fixed, `fr` shares remaining space (after all fixed tracks and gaps), and `auto` in a column track shares remaining space equally with `fr` (simple behavior, not content-sized). An empty `grid-template-columns` defaults to a single column.
- Row tracks resolve against inner height when known; `auto` rows take the tallest child in the row (plus margins), explicit `grid-template-rows` `px`/`%`/`fr` override, and `fr` rows split remaining space only when height is known. With unknown height (`measure`), `fr` rows fall back to content height.
- Children flow row-major; `grid-column`/`grid-row: span N` reserve cells and the cursor skips occupied cells. Absolute children keep overlay semantics and paint after grid children.
- Grid cell alignment: `align-items: stretch` (default) fills the cell when the child has no explicit size; `center`/`end` offset within the free space, and `justify-content` offsets horizontally. `measure` reports the grid's intrinsic size (track widths and rows plus gaps plus padding), and `content_height` includes rows, gaps, and padding so `Overflow::Scroll` works.
- `LayoutBox` children are ordered: grid/flex flow children first, then absolute overlays sorted stably ascending by `z-index` (higher values paint later/on top; ties keep tree order).
- Overflow clipping propagates the nearest rounded container's `border-radius` as `clip_radius` alongside the clip rect so the runtime emits `PushClipRounded`; rounded radius is preserved through nested rectangular clips.

## Verification

```bash
cargo test -p apus-layout
```
