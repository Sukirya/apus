# apus-runtime

## Boundaries

- Owns the retained UI node tree (`UiTree`), branded IDs (`NodeId`, `HandlerId`), atomic batch mutation protocol (`TreeOp`), layout/display-list coordination, and pointer hit-testing/click bubbling.
- `#![forbid(unsafe_code)]`. Never depends on `apus-platform` or `apus-js`; usable identically from pure Rust UI, headless tests, and JS host bridges.

## Invariants

- Width conditions use logical viewport pixels and are reevaluated before reusing a cached layout. The nearest ancestor or self with `data-theme` determines `dark`. Changing this attribute restyles descendants, including non-group nodes.

- A disabled-state change reuses existing geometry unless its resolved styles change layout. Leaf updates outside the layout retain their latest values until attachment or reveal triggers layout.
- Visible text edits can reflow the nearest non-root view with pixel width and height. Nested edits coalesce, and disjoint subtrees emit resize events in layout order. A changed viewport, stale snapshot, visible portal, scroll container, or missing fixed boundary falls back to full layout. Both paths advance `layout_generation()` once. Use `invalidate_layout()` to force a full pass for comparison.
- Portal discovery skips trees without portals and caches visible IDs in document order across layout passes. Structural operations, display changes and portal updates invalidate the list.
- `apply_batch` is atomic: any invalid op (unknown/duplicate node, non-container parent, cycle, invalid style, or quota exceeded) rejects the entire batch without mutating prior tree state.
- `Remove` deletes the entire subtree and detaches it from its parent and root.
- `hit_test` walks laid-out boxes back-to-front (topmost painted first), so ascending `z-index` overlay order from layout makes higher overlays hit-test first, and skips `disabled` nodes. `dispatch_click` first checks scrollbar strips (starting thumb drag or track jump), then places the input caret or starts a text-selection drag at the pointer offset, then bubbles to the nearest `EventKind::Click` listener.
- Interaction requires a logical path to the current root with no disabled or display-none ancestor, including across portals. Clipping alone does not remove a node from keyboard navigation. Hiding a focus trap releases its saved focus and showing it activates the trap again.
- Input motion and deletion use extended grapheme boundaries at UTF-8 byte offsets.
- IME preedit visually replaces the selection while preserving the input value and selection. Empty IME text cancels preedit even when marked committed. A nonempty commit replaces the selection as one undoable edit. Blur clears both preedit and selection.
- Disabled nodes (`TreeOp::SetDisabled`) are inert: hit-testing, click/pointer-down bubbling, hover, pointer cursor, focus acquisition, `Tab` cycling, text/IME/key input and selection cut all skip or reject them; setting `disabled` via batch clears stale focus, hover, active, and drag state.
- Style layers resolve in order `class_base` → matching `VariantRule`s (`hover`, `active`, `focus`, `focus-visible`, `disabled`, `data-*`, `group-*`) → `inline_decls`, substituting `var(--name)` against ancestor `SetTokens` maps. Active views without an explicit `Active` variant keep the 0.85 opacity press feedback.
- `Portal` nodes (`TreeOp::SetPortal`) stay in their logical parent for `tokens`, `group`, `Remove`, and event bubbling, but hoist to root-level `Position::Absolute` (`z_index >= 1000`) during `layout()` to escape ancestor clipping; anchored portals resolve placement + offset and flip to the opposite side when overflowing the viewport.
- Focus traps (`TreeOp::SetFocusTrap`) restrict `Tab`/`Shift+Tab` cycling to the topmost active trap subtree and optionally push/pop the previous focus onto `focus_restore_stack` on activation/removal. Programmatic `TreeOp::Focus` and focus transitions enqueue `FocusEvent::Focus`/`Blur` drained via `take_focus_events()`.
- Semantic attributes (`TreeOp::SetRole`, `TreeOp::SetAria`) are stored on `UiNode` and exported in `NodeSnapshot`.
- Path-based dispatchers (`dispatch_pointer_down_path`, `dispatch_click_path`, `dispatch_key_down_path`) return full target-to-root listener paths (plus `EventKind::PointerDownOutside` targets) for `stopPropagation()` and `preventDefault()`.
- `measure_node` / `all_measures` expose laid-out geometry + scroll metrics; `EventKind::Scroll` and `EventKind::Resize` enqueue events drained via `take_scroll_events()` / `take_resize_events()`.
- `KeyAction::Tab { backwards }` cycles focus through all enabled `NodeKind::Input` and `focusable` nodes in depth-first tree order with wrap-around and sets `focus-visible`; pointer clicks clear `focus-visible`; `Escape` clears focus.
- Any node with `outline-width > 0` and `outline-color` set emits a `StrokeRect` at its bounds. Inputs paint only caller-supplied backgrounds, borders and outlines. A focused input uses a thin caret in the text color unless overridden by `caret-color`. A selection suppresses the caret except during IME preedit.
- `build_display_list` emits `PushClipRounded` whenever the active clip carries a `clip_radius` from a rounded overflow container (including scrollbar clips); otherwise it emits `PushClip`.
- `dispatch_pointer_down` bubbles from the hit node to the nearest `EventKind::PointerDown` listener and marks that node active until `dispatch_pointer_up`; `dispatch_key_down(label)` walks from the focused node up to root (or starts at root when nothing is focused) and returns the nearest `EventKind::KeyDown` handler with the key label.
- Each input owns undo/redo stacks of text+caret snapshots (depth 256) pushed by every text-mutating edit (`dispatch_text`, Backspace, Delete, cut); external `SetText` clears both stacks. Undo/redo go through the same `finish_input_edit` path as Backspace.
- `dispatch_pointer_move` updates active scrollbar, input-selection, or text-selection drags before hover state; `dispatch_pointer_up` ends them. `selected_text()` returns the selected byte-range slice of the focused input or selected text node.
- `dispatch_wheel` walks up `parent` pointers to the nearest `Overflow::Scroll` container and clamps `scroll_y` to `0..=(content_height - rect.h)`; overflowing inputs consume wheel deltas for internal text scrolling first.
- Multiline input editing maps clicks and `Up`/`Down`/`Home`/`End` through `apus_text::text_layout_styled`, and keeps the caret's visual line inside the input's padded box via `scroll_y`; `scroll-stick: bottom` enables auto-scroll stickiness.
- `is_dirty()` is set only when a batch or scroll mutates visual/layout state and cleared by `layout(...)`. Paint-only style changes skip relayout. Changes to `z-index` require layout to reorder paint and hit boxes.
- `node_snapshot` and `snapshot_tree` expose read-only owned views of the retained tree, not layout geometry: `snapshot_tree` is depth-first document order from the root including `display: none` subtrees and is empty without a root; `node_snapshot` returns `None` for unknown IDs. Introspection neither mutates state nor touches `is_dirty()`.
- Threading model (measured with release `apus bench` on `showcase.js` at 1920x1080, 280 nodes, 60 frames): CPU layout median `0.9 ms`, raster median `2.0 ms`, frame total median `3.2 ms`; single-threaded UI + render submission stays the default until CPU work approaches ~4 ms.

## Verification

```bash
cargo test -p apus-runtime
```
