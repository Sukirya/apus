# apus-text

## Boundaries

- Owns text shaping, line breaking (Latin + CJK), font fallback, measurement, and anti-aliased alpha-mask glyph rasterization via `cosmic-text` (`swash` + `rustybuzz` + `fontdb`).
- `#![forbid(unsafe_code)]`. Never depends on `apus-gpu`, `apus-platform`, or rendering crates.

## Invariants

- Single source of truth for text metrics: `apus-layout` (`measure_text`) and `apus-render` (`shape_text`) share the same `FontSystem`, `Metrics`, and `Wrap::WordOrGlyph` rules.
- `text_layout_styled` shares the same shaping metrics and exposes UTF-8 byte-offset mapping (`hit`, `caret_position`, `selection_spans`) used for caret placement, vertical line navigation, and drag selection; a trailing newline yields a final empty visual line.
- On Windows, starts with `segoeui.ttf` + `msyh.ttc` and lazily loads bold (`segoeuib.ttf`, `msyhbd.ttc` only on non-ASCII bold) and monospace (`consola.ttf`, `consolab.ttf`) on first use; falls back to `load_system_fonts()` when unavailable (e.g. Linux/CI).
- Rasterized glyph bitmaps are cached in-process by `CacheKey` and shared via `Arc<[u8]>`.

## Verification

```bash
cargo test -p apus-text
```
