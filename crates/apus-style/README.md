# apus-style

## Boundaries

- Owns validated CSS-like style properties, colors, dimensions, and border edge parsing. Never performs layout or rendering.

## Invariants

- `Style::set` rejects unknown properties and malformed values with a structured `StyleError`; all lengths are logical pixels.
- `border-top`, `border-right`, `border-bottom`, and `border-left` populate per-side `Borders`; uniform borders expose `uniform_edge()` so rounded `StrokeRect` rendering stays available, while non-uniform borders render as edge strips.

## Verification

```bash
cargo test -p apus-style
```
