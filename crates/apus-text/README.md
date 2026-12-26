# apus-text

## Boundaries

- Owns text shaping, line breaking (Latin + CJK), font fallback, measurement, and anti-aliased alpha-mask glyph rasterization.
- `#![forbid(unsafe_code)]`. Never depends on `apus-gpu`, `apus-platform`, or rendering crates.

## Invariants

- Measurement, shaping and caret placement share typography settings and cache identities. Tracking applies once per grapheme. Single-line ellipsis removes whole trailing graphemes and maps the mark to the omitted byte range.

- Measurement, glyph placement and caret layout wrap using the same fractional width. Line breaks and caret stops respect extended grapheme boundaries, even when one grapheme maps to multiple glyphs.
- `text_layout_styled` shares the same shaping metrics and exposes UTF-8 byte-offset mapping (`hit`, `caret_position`, `selection_spans`) used for caret placement, vertical line navigation, and drag selection; a trailing newline yields a final empty visual line.
- Windows starts with Segoe UI. Medium, bold and monospace faces load on first use. CJK fallback loads only for missing visible glyphs after primary and eligible emoji coverage checks. Bold prefers Microsoft YaHei Bold and falls back to regular when unavailable.
- For TTF/TTC files of at least 2 MiB the selected face keeps an open file and up to 16 MiB of shaping and indexing tables. Each outline read is bounded by its loca range, the glyf table and a 1 MiB limit. Composite glyphs release the file lock before reading components. Smaller files stay in memory.
- Emoji fallback loads Segoe UI Emoji lazily on Windows. For a complete grapheme, direct GSUB `ccmp` ligatures with format 1 coverage can supply a single outline (e.g. 👩‍💻). Otherwise visible components use ordinary fallback. Joiners and presentation selectors do not paint boxes. Output uses monochrome outlines, with sequence coverage determined by the installed font.
- Rasterized glyph bitmaps are cached in-process by `CacheKey` and shared via `Arc<[u8]>`.
- For messages of 128 bytes to 128 KiB of UTF-8, measurement, glyph placement and caret layout share up to eight recent line layouts with a combined source limit of 256 KiB. A matching append reuses completed paragraphs and lines whose overflow was determined before the final grapheme. The tail is shaped again to account for kerning and grapheme extensions. Truncation and edits outside the cached prefix use full layout.

## Verification

The checked-in Unicode 17.0 data keeps builds offline. To regenerate it, collect the original files from https://www.unicode.org/Public/17.0.0/ucd/ into one directory, flattening paths (DerivedCoreProperties.txt, emoji/emoji-data.txt, auxiliary/GraphemeBreakProperty.txt and auxiliary/GraphemeBreakTest.txt). Run `node scripts/generate-graphemes.mjs <directory>` from the workspace root. When upgrading, review UAX #29 rules and update the input hashes and conformance cases together.

```bash
cargo test -p apus-text
```
