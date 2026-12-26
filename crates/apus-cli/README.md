# apus-cli

## Boundaries

- Owns the `apus` binary: `dev` (file-watching TSX HMR window with preserved top-level signals and error overlay), `run-js` (interactive Win32 window), `render-js` (headless scripted render to PNG plus machine-readable dumps), `bench`, `style-manifest`, and CLI argument validation.
- Uses no external JSON dependency; inspection dumps and the style manifest are serialized by hand-written writers in `src/dump.rs` (`src/hmr.rs` parses watcher NDJSON).

## Contracts

- `style-manifest` takes no arguments, prints a JSON array `[{ "name", "syntax", "example" }]` sourced from `apus_style::STYLE_PROPERTIES` to stdout, and exits 0. It is the input for `scripts/api-surface.mjs` and the compiler's style validation list.

- `render-js` runs actions in order and dumps the final state. Mix coordinate input with `--click-on text=+1 --expect text=Positive`. Each selector matches exactly one laid-out node intersecting the viewport and its clip. Match a literal `text`, `role`, `aria-label` or `data-testid` value after the first equals sign. The tree dump exposes `aria` and `data` keys without prefixes.
- Replay focused input with `--ime-preedit zhong --ime-commit 中` or `--ime-cancel`. The command dump includes preedit text while selectors and tree dumps see committed values. These actions drive the editor directly without a system candidate window.
- `--advance <ms>` starts the render at virtual time zero before module evaluation. Repeat it to sample timers and native transitions in order. `--advance 0` drains current timers. Use `--wait` separately for real I/O. `Date` and network events still use real time.
- `--expect` checks geometry and attributes immediately, including covered nodes. `--click-on` also requires the clipped center to hit the target or a descendant. A failed action exits with its one-based step number. Use an assertion after a click to verify its effect.
- Compile with `node packages/apus-compiler/src/cli.mjs examples/counter.tsx target/counter.js --source-locations` to include `source` in layout dumps and source locations in ambiguous selector errors. Both read `data["apus-source"]` from the tree dump.
- `--dump-layout <path.json>` writes a JSON array in tree order: `{ "id": u32, "kind": "view"|"text"|"input"|"image", "rect": {x,y,w,h}, "clip": null|{x,y,w,h}, "scroll_y": f32, "text": string? }`. Nodes come from `LayoutResult`, so `display: none` subtrees are omitted.
- `--dump-commands <path.json>` writes a JSON array of `DrawCmd` objects tagged with `"type"` (`Clear`, `PushClip`, `PushClipRounded`, `PopClip`, `FillRect`, `FillGradientRect`, `StrokeRect`, `BoxShadow`, `Image`, `Text`) and its fields. `rect` is `{x,y,w,h}`, colors are `[r,g,b,a]`, and `TextRun` fields are flattened onto the `Text` object.
- `--dump-tree <path.json>` writes the full `UiTree::snapshot_tree()` in document order (including `display: none` subtrees): `{ "id", "kind", "parent": null|u32, "children": [u32], "text"?: string, "placeholder"?: string, "src"?: string, "multiline": bool, "scroll_y": f32, "disabled": bool, "role"?: string, "aria"?: Record<string, string>, "events": [...], "style": {...} }`.
- `dev <app.tsx>` spawns `packages/apus-compiler/src/watch.mjs`, wakes the Win32 event loop on rebuilds without polling, reloads the JS module in-place via `JsEngine::reload_module`, and renders a diagnostic error overlay over the last valid tree on compile or runtime errors.
- Dump flags are rejected by `dev`, `run-js`, and `bench`.

The MSVC CLI reserves 8 MiB for the main thread. The default 1 MiB overflows on nested rich content in debug builds even with just 20 virtual rows. Verify with the history interaction test.

## Verification

Run from the `apus/` directory:

```bash
cargo build -p apus-cli
cargo clippy -p apus-cli --all-targets -- -D warnings
cargo run -q -p apus-cli -- style-manifest | node -e "const rows=JSON.parse(require('fs').readFileSync(0,'utf8')); if (!Array.isArray(rows) || rows.length === 0) process.exit(1); console.log(rows.length + ' style properties')"
node packages/apus-compiler/src/cli.mjs examples/counter.tsx target/verify/dumps/counter.js
cargo run -p apus-cli -- render-js target/verify/dumps/counter.js --width 720 --height 320 --out target/verify/dumps/counter.png --dump-layout target/verify/dumps/layout.json --dump-commands target/verify/dumps/commands.json --dump-tree target/verify/dumps/tree.json --stats
node -e "for (const name of ['layout','commands','tree']) JSON.parse(require('fs').readFileSync('target/verify/dumps/' + name + '.json', 'utf8')); console.log('dump json valid')"
node -e "console.log(JSON.parse(require('fs').readFileSync('target/verify/dumps/commands.json', 'utf8')).slice(0, 8))"
```
