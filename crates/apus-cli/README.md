# apus-cli

## Boundaries

- Owns the `apus` binary: `dev` (file-watching TSX HMR window with preserved top-level signals and error overlay), `run-js` (interactive Win32 window), `render-js` (headless scripted render to PNG plus machine-readable dumps), `bench`, `style-manifest`, and CLI argument validation.
- Uses no external JSON dependency; inspection dumps and the style manifest are serialized by hand-written writers in `src/dump.rs` (`src/hmr.rs` parses watcher NDJSON).

## Contracts

- `style-manifest` takes no arguments, prints a JSON array `[{ "name", "syntax", "example" }]` sourced from `apus_style::STYLE_PROPERTIES` to stdout, and exits 0. It is the input for `scripts/api-surface.mjs` and the compiler's style validation list.

- `render-js` runs `--click`, `--drag`, `--wheel`, `--type`, `--key`, and `--wait` actions in order, then builds the display list and renders the final state. Dump flags write JSON reflecting that final state after rendering.
- `--dump-layout <path.json>` writes a JSON array in tree order: `{ "id": u32, "kind": "view"|"text"|"input"|"image", "rect": {x,y,w,h}, "clip": null|{x,y,w,h}, "scroll_y": f32, "text": string? }`. Nodes come from `LayoutResult`, so `display: none` subtrees are omitted.
- `--dump-commands <path.json>` writes a JSON array of `DrawCmd` objects tagged with `"type"` (`Clear`, `PushClip`, `PushClipRounded`, `PopClip`, `FillRect`, `FillGradientRect`, `StrokeRect`, `BoxShadow`, `Image`, `Text`) and its fields. `rect` is `{x,y,w,h}`, colors are `[r,g,b,a]`, and `TextRun` fields are flattened onto the `Text` object.
- `--dump-tree <path.json>` writes the full `UiTree::snapshot_tree()` in document order (including `display: none` subtrees): `{ "id", "kind", "parent": null|u32, "children": [u32], "text"?: string, "placeholder"?: string, "src"?: string, "multiline": bool, "scroll_y": f32, "disabled": bool, "role"?: string, "aria"?: Record<string, string>, "events": [...], "style": {...} }`.
- `dev <app.tsx>` spawns `packages/apus-compiler/src/watch.mjs`, wakes the Win32 event loop on rebuilds without polling, reloads the JS module in-place via `JsEngine::reload_module`, and renders a diagnostic error overlay over the last valid tree on compile or runtime errors.
- Dump flags are rejected by `dev`, `run-js`, and `bench`.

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
