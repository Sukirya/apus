# apus-runtime

## Boundaries

- Owns the retained UI node tree (`UiTree`), branded IDs (`NodeId`, `HandlerId`), atomic batch mutation protocol (`TreeOp`), layout/display-list coordination, and pointer hit-testing/click bubbling.
- `#![forbid(unsafe_code)]`. Never depends on `apus-platform` or `apus-js`; usable identically from pure Rust UI, headless tests, and JS host bridges.

## Invariants

- `apply_batch` is atomic: any invalid op (unknown/duplicate node, non-container parent, cycle, invalid style, or quota exceeded) rejects the entire batch without mutating prior tree state.
- `Remove` deletes the entire subtree and detaches it from its parent and root.
- `hit_test` walks laid-out boxes back-to-front (topmost painted first), so ascending `z-index` overlay order from layout makes higher overlays hit-test first, and skips `disabled` nodes. `dispatch_click` first checks scrollbar strips (starting thumb drag or track jump), then places the input caret or starts a text-selection drag at the pointer offset, then bubbles to the nearest `EventKind::Click` listener.
- Disabled nodes are inert: hit-testing, click/pointer-down bubbling, hover, pointer cursor, focus acquisition, `Tab` cycling, text/IME/key input and selection cut all skip or reject them; setting `disabled` via batch clears stale focus, hover, active, and drag state.
- While a node is active, `active-background` paints at full opacity ahead of hover/background; without `active-background`, active views keep the 0.85 opacity factor.
- Any node with `outline-width > 0` and `outline-color` set emits a `StrokeRect` at its bounds; focused inputs retain the focus border in addition to any outline.
- `build_display_list` emits `PushClipRounded` whenever the active clip carries a `clip_radius` from a rounded overflow container (including scrollbar clips); otherwise it emits `PushClip`.
- `dispatch_pointer_down` bubbles from the hit node to the nearest `EventKind::PointerDown` listener and marks that node active until `dispatch_pointer_up`; `dispatch_key_down(label)` walks from the focused node up to root (or starts at root when nothing is focused) and returns the nearest `EventKind::KeyDown` handler with the key label.
- Each input owns undo/redo stacks of text+caret snapshots (depth 256) pushed by every text-mutating edit (`dispatch_text`, Backspace, Delete, cut); external `SetText` clears both stacks. Undo/redo go through the same `finish_input_edit` path as Backspace.
- `KeyAction::Tab { backwards }` cycles focus through all `NodeKind::Input` nodes in depth-first tree order with wrap-around, focusing the first input from none; `Escape` clears focus.
- `dispatch_pointer_move` updates active scrollbar, input-selection, or text-selection drags before hover state; `dispatch_pointer_up` ends them. `selected_text()` returns the selected byte-range slice of the focused input or selected text node.
- `dispatch_wheel` walks up `parent` pointers to the nearest `Overflow::Scroll` container and clamps `scroll_y` to `0..=(content_height - rect.h)`; overflowing inputs consume wheel deltas for internal text scrolling first.
- Multiline input editing maps clicks and `Up`/`Down`/`Home`/`End` through `apus_text::text_layout_styled`, and keeps the caret's visual line inside the input's padded box via `scroll_y`; `scroll-stick: bottom` enables auto-scroll stickiness.
- `is_dirty()` is set only when a batch or scroll mutates visual/layout state and cleared by `layout(...)`. Paint-only style changes skip relayout; `z-index` and `disabled` are layout-affecting because they reorder paint/hit boxes and interaction state.
- `node_snapshot` and `snapshot_tree` expose read-only owned views of the retained tree, not layout geometry: `snapshot_tree` is depth-first document order from the root including `display: none` subtrees and is empty without a root; `node_snapshot` returns `None` for unknown IDs. Introspection neither mutates state nor touches `is_dirty()`.
- Threading model (measured on release vertical slice, 760x460, 48 nodes, 347 quads, NVIDIA GeForce 940MX): CPU `layout + lower` median is `0.23 ms` (`< 1.5%` of 16.67 ms budget); single-threaded UI + render submission stays the default until CPU work approaches ~4 ms.

## Verification

```bash
cargo test -p apus-runtime
```
