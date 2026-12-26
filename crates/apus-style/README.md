# apus-style

## Boundaries

- Owns validated CSS-like style properties, colors, dimensions, and border edge parsing. Never performs layout or rendering.

## Invariants

- `Style::set` rejects unknown properties and malformed values with a structured `StyleError`; all lengths are logical pixels.
- `grid-template-columns`/`grid-template-rows` parse a whitespace-separated list of `Npx`, `N%`, `Nfr`, `auto`, or `0` into `GridTrack`; empty lists and negative/non-finite values are rejected. `grid-column`/`grid-row` accept `span <n>` with `n >= 1` (default span 1).
- `border-top`, `border-right`, `border-bottom`, and `border-left` (plus per-side `-width` and `-color`) populate per-side `Borders`; uniform borders expose `uniform_edge()` so rounded `StrokeRect` rendering stays available, while non-uniform borders render as edge strips.
- `caret-color` accepts the same colors as `color`. Omitting it keeps the insertion caret in the text color.
- `outline` accepts `<px> <color>` (optional `solid`) or `none`; `outline-width` and `outline-color` set each part independently. Outline widths are finite and non-negative.
- `z-index` accepts any `i32` (negative values included); colors accept `transparent`, `#rgb`, `#rrggbb`, and `#rrggbbaa`. Interaction states (`hover:`, `active:`, `focus:`, `focus-visible:`, `disabled:`, `data-[...]:`, `group-*`) are modeled as `VariantRule` + `StyleCondition` and evaluated by `apus-runtime`; `disabled` is a node property rather than a style property. Out-of-range or malformed values reject with `StyleError` and leave prior state unchanged.
- `STYLE_PROPERTIES` is the single source of truth for accepted property names, value grammars, and valid examples; aliases are named in `syntax` as `alias: <name>`. A test parses every example through `Style::set`, so table drift fails the suite. `apus style-manifest` prints it as JSON; `scripts/api-surface.mjs` derives the compiler's `style-properties.json` from that output.

## Verification

```bash
cargo test -p apus-style
```
