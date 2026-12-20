# apus-text

## Boundaries

- Owns text shaping, line breaking (Latin + CJK), font fallback, measurement, and anti-aliased alpha-mask glyph rasterization via `cosmic-text` (`swash` + `rustybuzz` + `fontdb`).
- `#![forbid(unsafe_code)]`. Never depends on `apus-gpu`, `apus-platform`, or rendering crates.

## Invariants

- Single source of truth for text metrics: `apus-layout` (`measure_text`) and `apus-render` (`shape_text`) share the same `FontSystem`, `Metrics`, and `Wrap::WordOrGlyph` rules.
- On Windows, loads a minimal default UI + CJK font set (`Segoe UI`, `Microsoft YaHei`, `Consolas`) to avoid scanning hundreds of unused system fonts at startup; falls back to `load_system_fonts()` when unavailable (e.g. Linux/CI).
- Rasterized glyph bitmaps are cached in-process by `CacheKey` and shared via `Arc<[u8]>`.

## Verification

```bash
cargo test -p apus-text
```
