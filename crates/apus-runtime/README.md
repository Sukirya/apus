# apus-runtime

## Boundaries

- Owns the retained UI node tree (`UiTree`), branded IDs (`NodeId`, `HandlerId`), atomic batch mutation protocol (`TreeOp`), layout/display-list coordination, and pointer hit-testing/click bubbling.
- `#![forbid(unsafe_code)]`. Never depends on `apus-platform` or `apus-js`; usable identically from pure Rust UI, headless tests, and JS host bridges.

## Invariants

- `apply_batch` is atomic: any invalid op (unknown/duplicate node, non-container parent, cycle, invalid style, or quota exceeded) rejects the entire batch without mutating prior tree state.
- `Remove` deletes the entire subtree and detaches it from its parent and root.
- `hit_test` walks laid-out boxes back-to-front (topmost painted first); `dispatch_click` bubbles up `parent` pointers to the nearest `EventKind::Click` listener.
- `dispatch_wheel` walks up `parent` pointers to the nearest `Overflow::Scroll` container and clamps `scroll_y` to `0..=(content_height - rect.h)`.
- `is_dirty()` is set only when a batch or scroll mutates visual/layout state and cleared by `layout(...)`.
- Threading model (measured on release vertical slice, 760x460, 48 nodes, 347 quads, NVIDIA GeForce 940MX): CPU `layout + lower` median is `0.23 ms` (`< 1.5%` of 16.67 ms budget); single-threaded UI + render submission stays the default until CPU work approaches ~4 ms.

## Verification

```bash
cargo test -p apus-runtime
```
