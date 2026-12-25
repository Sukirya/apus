use super::*;
use apus_gpu::DrawCmd;
use apus_style::Color as StyleColor;

fn create(id: u32, kind: NodeKind) -> TreeOp {
    TreeOp::Create { id: NodeId(id), kind }
}
fn style(id: u32, k: &str, v: &str) -> TreeOp {
    TreeOp::SetStyle { id: NodeId(id), key: k.into(), value: v.into() }
}
fn append(p: u32, c: u32) -> TreeOp {
    TreeOp::AppendChild { parent: NodeId(p), child: NodeId(c) }
}
fn event(id: u32, ev: EventKind, h: u32) -> TreeOp {
    TreeOp::SetEvent { id: NodeId(id), event: ev, handler: Some(HandlerId(h)) }
}
fn set_text(id: u32, t: &str) -> TreeOp {
    TreeOp::SetText { id: NodeId(id), text: t.into() }
}
fn root(id: u32) -> TreeOp {
    TreeOp::SetRoot { id: NodeId(id) }
}
fn input_callback(node: u32, handler: u32, value: &str) -> InputDispatch {
    InputDispatch::Callback { node: NodeId(node), handler: HandlerId(handler), value: value.into() }
}
fn build(ops: &[TreeOp]) -> UiTree {
    let mut tree = UiTree::new();
    tree.apply_batch(ops).unwrap();
    tree
}

#[test]
fn builds_tree_hit_tests_and_bubbles_click_to_ancestor_button() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        style(1, "padding", "20px"),
        create(2, NodeKind::View),
        style(2, "width", "120px"),
        style(2, "height", "40px"),
        event(2, EventKind::Click, 7),
        create(3, NodeKind::Text),
        set_text(3, "+1"),
        append(2, 3),
        append(1, 2),
        root(1),
    ]);

    assert!(tree.is_dirty());
    tree.layout(400.0, 300.0).unwrap();
    assert!(!tree.is_dirty());
    assert_eq!(tree.dispatch_click(25.0, 25.0), Some((NodeId(2), HandlerId(7))));
    assert_eq!(tree.dispatch_click(200.0, 200.0), None);
}

#[test]
fn invalid_batch_rolls_back_atomically() {
    let mut tree = build(&[create(1, NodeKind::View), root(1)]);
    let err = tree.apply_batch(&[create(2, NodeKind::View), append(99, 2)]).unwrap_err();
    assert_eq!(err, RuntimeError::UnknownNode(NodeId(99)));
    assert_eq!(tree.node_count(), 1);
}

#[test]
fn removes_subtree_recursively() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        create(3, NodeKind::Text),
        append(2, 3),
        append(1, 2),
        root(1),
    ]);
    assert_eq!(tree.node_count(), 3);
    tree.apply_batch(&[TreeOp::Remove { id: NodeId(2) }]).unwrap();
    assert_eq!(tree.node_count(), 1);
}

#[test]
fn wheel_scrolls_and_clamps_within_scrollable_container() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        style(1, "overflow", "scroll"),
        style(1, "height", "100px"),
        create(2, NodeKind::View),
        style(2, "height", "250px"),
        append(1, 2),
        root(1),
    ]);

    tree.layout(200.0, 100.0).unwrap();
    assert!(tree.dispatch_wheel(50.0, 50.0, 60.0));
    assert_eq!(tree.scroll_y(NodeId(1)), 60.0);
    assert!(tree.dispatch_wheel(50.0, 50.0, 500.0));
    assert_eq!(tree.scroll_y(NodeId(1)), 150.0);
    assert!(!tree.dispatch_wheel(50.0, 50.0, 30.0));
}

#[test]
fn input_focus_utf8_editing_ime_and_submit() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        style(2, "width", "240px"),
        style(2, "height", "36px"),
        TreeOp::SetPlaceholder { id: NodeId(2), text: "输入消息...".into() },
        event(2, EventKind::Input, 10),
        event(2, EventKind::Submit, 11),
        append(1, 2),
        root(1),
    ]);

    tree.layout(400.0, 200.0).unwrap();
    assert_eq!(tree.focused(), None);
    tree.dispatch_click(50.0, 18.0);
    assert_eq!(tree.focused(), Some(NodeId(2)));

    let cb = |h: u32, v: &str| input_callback(2, h, v);
    assert_eq!(tree.dispatch_ime("nihao", false), InputDispatch::RedrawOnly);
    assert_eq!(tree.dispatch_ime("你好", true), cb(10, "你好"));
    assert_eq!(tree.dispatch_text("!"), cb(10, "你好!"));
    assert_eq!(tree.dispatch_key(KeyAction::Backspace), cb(10, "你好"));
    assert_eq!(tree.dispatch_key(KeyAction::Enter), cb(11, "你好"));
    assert_eq!(tree.dispatch_key(KeyAction::SelectAll), InputDispatch::RedrawOnly);
    assert_eq!(tree.selected_text().as_deref(), Some("你好"));
    let (cut, dispatch) = tree.cut_selection();
    assert_eq!(cut.as_deref(), Some("你好"));
    assert_eq!(dispatch, cb(10, ""));
}

#[test]
fn user_select_is_opt_in_and_drag_selects_a_substring() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Text),
        set_text(2, "Non-selectable title"),
        create(3, NodeKind::Text),
        style(3, "user-select", "text"),
        set_text(3, "Copyable message"),
        append(1, 2),
        append(1, 3),
        root(1),
    ]);

    tree.layout(300.0, 200.0).unwrap();
    let (r2, r3) = (tree.node_rect(NodeId(2)).unwrap(), tree.node_rect(NodeId(3)).unwrap());
    tree.dispatch_click(r2.x + 5.0, r2.y + 5.0);
    assert_eq!(tree.selected_text(), None);
    assert_eq!(tree.dispatch_pointer_move(r2.x + 5.0, r2.y + 5.0).1, CursorStyle::Default);

    tree.dispatch_click(r3.x + 1.0, r3.y + 5.0);
    assert_eq!(tree.selected_text(), None);
    let layout = apus_text::text_layout("Copyable message", 14.0, None);
    let end_x = layout.caret_position(8).1;
    tree.dispatch_pointer_move(r3.x + end_x, r3.y + 5.0);
    tree.dispatch_pointer_up();
    assert_eq!(tree.selected_text().as_deref(), Some("Copyable"));
    assert_eq!(tree.dispatch_pointer_move(r3.x + 5.0, r3.y + 5.0).1, CursorStyle::Text);
}

#[test]
fn clicking_input_places_caret_at_pointer_and_typing_inserts_there() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        style(2, "width", "240px"),
        style(2, "height", "36px"),
        set_text(2, "hello world"),
        event(2, EventKind::Input, 10),
        append(1, 2),
        root(1),
    ]);
    tree.layout(400.0, 200.0).unwrap();
    let r = tree.node_rect(NodeId(2)).unwrap();
    let layout = apus_text::text_layout("hello world", 14.0, Some(220.0));
    let x = r.x + 10.0 + layout.caret_position(5).1;
    tree.dispatch_click(x, r.y + 18.0);
    let cb = |v: &str| input_callback(2, 10, v);
    assert_eq!(tree.dispatch_text("!"), cb("hello! world"));
    tree.dispatch_pointer_up();
}

#[test]
fn multiline_input_up_down_navigates_lines_and_scrolls_internally() {
    let text = "line one\nline two\nline three\nline four\nline five\nline six";
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        style(2, "width", "240px"),
        style(2, "height", "60px"),
        TreeOp::SetMultiline { id: NodeId(2), multiline: true },
        set_text(2, text),
        event(2, EventKind::Input, 10),
        append(1, 2),
        root(1),
    ]);
    tree.layout(400.0, 200.0).unwrap();
    let r = tree.node_rect(NodeId(2)).unwrap();
    tree.dispatch_click(r.x + 10.0, r.y + 10.0);
    tree.dispatch_pointer_up();
    assert_eq!(tree.dispatch_key(KeyAction::End), InputDispatch::RedrawOnly);
    assert_eq!(tree.dispatch_key(KeyAction::Down), InputDispatch::RedrawOnly);
    let cb = |v: &str| input_callback(2, 10, v);
    assert_eq!(tree.dispatch_text("X"), cb("line one\nline twoX\nline three\nline four\nline five\nline six"));
    for _ in 0..6 {
        tree.dispatch_key(KeyAction::Down);
    }
    assert!(tree.scroll_y(NodeId(2)) > 0.0);
    for _ in 0..6 {
        tree.dispatch_key(KeyAction::Up);
    }
    assert_eq!(tree.scroll_y(NodeId(2)), 0.0);
}

#[test]
fn scrollbar_thumb_can_be_dragged_and_track_clicked() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        style(1, "overflow", "scroll"),
        style(1, "height", "100px"),
        create(2, NodeKind::View),
        style(2, "height", "300px"),
        append(1, 2),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    assert!(tree.dispatch_click(196.0, 12.0).is_none());
    assert!(tree.dispatch_pointer_move(196.0, 60.0).0);
    tree.dispatch_pointer_up();
    let dragged = tree.scroll_y(NodeId(1));
    assert!(dragged > 100.0 && dragged <= 200.0, "dragged to {dragged}");

    tree.dispatch_click(196.0, 95.0);
    tree.dispatch_pointer_up();
    assert!(tree.scroll_y(NodeId(1)) > dragged);
}

#[test]
fn undo_redo_snapshots_text_and_caret_across_edit_kinds() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        style(2, "width", "240px"),
        style(2, "height", "36px"),
        event(2, EventKind::Input, 10),
        append(1, 2),
        root(1),
    ]);
    tree.layout(400.0, 200.0).unwrap();
    let r = tree.node_rect(NodeId(2)).unwrap();
    tree.dispatch_click(r.x + 10.0, r.y + 10.0);
    tree.dispatch_pointer_up();

    let cb = |v: &str| input_callback(2, 10, v);
    assert_eq!(tree.dispatch_text("ab"), cb("ab"));
    assert_eq!(tree.dispatch_key(KeyAction::Backspace), cb("a"));
    assert_eq!(tree.dispatch_text("c"), cb("ac"));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb("a"));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb("ab"));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb(""));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), InputDispatch::None);
    assert_eq!(tree.dispatch_key(KeyAction::Redo), cb("ab"));
    assert_eq!(tree.dispatch_key(KeyAction::Redo), cb("a"));
    assert_eq!(tree.dispatch_text("z"), cb("az"));
    assert_eq!(tree.dispatch_key(KeyAction::Redo), InputDispatch::None);
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb("a"));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb("ab"));
    assert_eq!(tree.dispatch_key(KeyAction::SelectAll), InputDispatch::RedrawOnly);
    let (cut, dispatch) = tree.cut_selection();
    assert_eq!(cut.as_deref(), Some("ab"));
    assert_eq!(dispatch, cb(""));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb("ab"));
    assert_eq!(tree.dispatch_key(KeyAction::Redo), cb(""));
    assert_eq!(tree.dispatch_key(KeyAction::Redo), InputDispatch::None);

    assert_eq!(tree.dispatch_text("x"), cb("x"));
    assert_eq!(tree.dispatch_key(KeyAction::Left), InputDispatch::RedrawOnly);
    assert_eq!(tree.dispatch_key(KeyAction::Delete), cb(""));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb("x"));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb(""));
    assert_eq!(tree.dispatch_key(KeyAction::Redo), cb("x"));
}

#[test]
fn tab_and_shift_tab_cycle_inputs_in_tree_order_and_wrap() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        create(3, NodeKind::Input),
        create(4, NodeKind::Input),
        create(5, NodeKind::View),
        create(6, NodeKind::Input),
        append(5, 6),
        append(2, 3),
        append(2, 4),
        append(1, 2),
        append(1, 5),
        root(1),
    ]);

    let tab = KeyAction::Tab { backwards: false };
    let shift_tab = KeyAction::Tab { backwards: true };
    assert_eq!((tab.label(), shift_tab.label()), ("tab", "shift+tab"));
    assert_eq!(tree.focused(), None);
    assert_eq!(tree.dispatch_key(tab), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), Some(NodeId(3)));
    assert_eq!(tree.dispatch_key(tab), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), Some(NodeId(4)));
    assert_eq!(tree.dispatch_key(tab), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), Some(NodeId(6)));
    assert_eq!(tree.dispatch_key(tab), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), Some(NodeId(3)));
    assert_eq!(tree.dispatch_key(shift_tab), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), Some(NodeId(6)));
    assert_eq!(tree.dispatch_key(shift_tab), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), Some(NodeId(4)));
    assert_eq!(tree.dispatch_key(KeyAction::Escape), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), None);
    assert_eq!(tree.dispatch_key(shift_tab), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), Some(NodeId(6)));
}

#[test]
fn pointer_down_bubbles_and_key_down_walks_from_focus_to_root() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        style(2, "width", "100px"),
        style(2, "height", "40px"),
        event(1, EventKind::PointerDown, 20),
        event(1, EventKind::KeyDown, 21),
        create(3, NodeKind::Input),
        style(3, "width", "100px"),
        style(3, "height", "40px"),
        append(1, 2),
        append(2, 3),
        root(1),
    ]);
    tree.layout(300.0, 200.0).unwrap();

    assert_eq!(tree.dispatch_pointer_down(10.0, 10.0), Some((NodeId(1), HandlerId(20))));
    assert_eq!(tree.active, Some(NodeId(1)));
    assert_eq!(
        tree.dispatch_key_down("escape"),
        Some(KeyDownDispatch { node: NodeId(1), handler: HandlerId(21), key: "escape".into() })
    );

    let r = tree.node_rect(NodeId(3)).unwrap();
    tree.dispatch_click(r.x + 5.0, r.y + 5.0);
    tree.dispatch_pointer_up();
    assert_eq!(tree.focused(), Some(NodeId(3)));
    assert_eq!(
        tree.dispatch_key_down("tab"),
        Some(KeyDownDispatch { node: NodeId(1), handler: HandlerId(21), key: "tab".into() })
    );
}

#[test]
fn single_side_border_renders_as_edge_strip() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        style(1, "height", "40px"),
        style(1, "border-bottom", "1px solid #ff0000"),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    let cmds = tree.build_display_list([0, 0, 0, 255]);
    let strip = cmds.iter().find_map(|c| match c {
        DrawCmd::FillRect { rect, color, .. } if *color == [255, 0, 0, 255] => Some(*rect),
        _ => None,
    });
    let strip = strip.expect("expected bottom border FillRect");
    assert_eq!((strip.x, strip.y, strip.w, strip.h), (0.0, 39.0, 200.0, 1.0));
    assert!(!cmds.iter().any(|c| matches!(c, DrawCmd::StrokeRect { .. })));
}

#[test]
fn overflowing_scroll_container_emits_scrollbar_thumb() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        style(1, "overflow", "scroll"),
        style(1, "height", "100px"),
        create(2, NodeKind::View),
        style(2, "height", "300px"),
        append(1, 2),
        root(1),
    ]);

    tree.layout(200.0, 100.0).unwrap();
    let cmds = tree.build_display_list([0, 0, 0, 255]);
    let thumb = cmds.iter().find_map(|c| match c {
        DrawCmd::FillRect { rect, radius, .. } if rect.w > 2.0 && rect.w <= 6.0 && *radius >= 2.0 => Some(*rect),
        _ => None,
    });
    let thumb = thumb.expect("expected scrollbar thumb FillRect");
    assert!(thumb.x > 190.0 && thumb.h >= 20.0 && thumb.h < 100.0);
}

#[test]
fn paint_only_style_change_skips_relayout_and_updates_display_list() {
    let mut tree = build(&[create(1, NodeKind::View), style(1, "background", "#112233"), root(1)]);

    tree.layout(200.0, 100.0).unwrap();
    assert!(!tree.layout_dirty);

    tree.apply_batch(&[style(1, "background", "#445566")]).unwrap();
    assert!(tree.is_dirty());
    assert!(!tree.layout_dirty);

    tree.layout(200.0, 100.0).unwrap();
    let cmds = tree.build_display_list([0, 0, 0, 255]);
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::FillRect { color: [0x44, 0x55, 0x66, 255], .. })));

    tree.apply_batch(&[style(1, "padding", "12px")]).unwrap();
    assert!(tree.layout_dirty);
}

#[test]
fn higher_z_index_overlay_hit_tests_first() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        style(2, "position", "absolute"),
        style(2, "left", "0px"),
        style(2, "top", "0px"),
        style(2, "width", "100px"),
        style(2, "height", "100px"),
        style(2, "z-index", "5"),
        event(2, EventKind::Click, 20),
        create(3, NodeKind::View),
        style(3, "position", "absolute"),
        style(3, "left", "0px"),
        style(3, "top", "0px"),
        style(3, "width", "100px"),
        style(3, "height", "100px"),
        style(3, "z-index", "1"),
        event(3, EventKind::Click, 30),
        append(1, 2),
        append(1, 3),
        root(1),
    ]);
    tree.layout(300.0, 200.0).unwrap();
    assert_eq!(tree.hit_test(50.0, 50.0), Some(NodeId(2)));
    assert_eq!(tree.dispatch_click(50.0, 50.0), Some((NodeId(2), HandlerId(20))));
}

#[test]
fn active_and_hover_variants_paint_according_to_state() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        TreeOp::SetClassStyle {
            id: NodeId(1),
            base: vec![("height".into(), "40px".into()), ("background".into(), "#112233".into())],
            variants: vec![
                VariantRule {
                    conditions: vec![StyleCondition::Hover],
                    key: "background".into(),
                    value: "#223344".into(),
                },
                VariantRule {
                    conditions: vec![StyleCondition::Active],
                    key: "background".into(),
                    value: "#aa0000".into(),
                },
            ],
            is_group: false,
        },
        event(1, EventKind::PointerDown, 5),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.dispatch_pointer_move(10.0, 10.0).1, CursorStyle::Default);
    assert_eq!(tree.dispatch_pointer_down(10.0, 10.0), Some((NodeId(1), HandlerId(5))));

    let cmds = tree.build_display_list([0, 0, 0, 255]);
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::FillRect { color: [170, 0, 0, 255], .. })));

    tree.dispatch_pointer_up();
    let cmds = tree.build_display_list([0, 0, 0, 255]);
    assert!(!cmds.iter().any(|c| matches!(c, DrawCmd::FillRect { color: [170, 0, 0, 255], .. })));
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::FillRect { color: [34, 51, 68, 255], .. })));
}

#[test]
fn disabled_node_ignores_clicks_hover_focus_and_typing() {
    let hover_rule =
        VariantRule { conditions: vec![StyleCondition::Hover], key: "background".into(), value: "#ff0000".into() };
    let mut disabled = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        style(2, "width", "120px"),
        style(2, "height", "32px"),
        TreeOp::SetDisabled { id: NodeId(2), disabled: true },
        style(2, "cursor", "pointer"),
        TreeOp::SetClassStyle { id: NodeId(2), base: Vec::new(), variants: vec![hover_rule.clone()], is_group: false },
        event(2, EventKind::Click, 7),
        append(1, 2),
        root(1),
    ]);
    disabled.layout(300.0, 200.0).unwrap();
    let r = disabled.node_rect(NodeId(2)).unwrap();
    assert_eq!(disabled.hit_test(r.x + 5.0, r.y + 5.0), Some(NodeId(1)));
    assert_eq!(disabled.dispatch_click(r.x + 5.0, r.y + 5.0), None);
    assert_eq!(disabled.focused(), None);
    assert_eq!(disabled.dispatch_pointer_move(r.x + 5.0, r.y + 5.0), (false, CursorStyle::Default));
    assert_eq!(disabled.hovered, None);
    assert!(!disabled.set_focus(Some(NodeId(2))));

    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        style(2, "width", "120px"),
        style(2, "height", "32px"),
        TreeOp::SetClassStyle { id: NodeId(2), base: Vec::new(), variants: vec![hover_rule], is_group: false },
        set_text(2, "abc"),
        event(2, EventKind::Click, 7),
        event(2, EventKind::Input, 10),
        append(1, 2),
        root(1),
    ]);
    tree.layout(300.0, 200.0).unwrap();
    let r = tree.node_rect(NodeId(2)).unwrap();
    assert_eq!(tree.dispatch_click(r.x + 5.0, r.y + 5.0), Some((NodeId(2), HandlerId(7))));
    assert_eq!(tree.focused(), Some(NodeId(2)));
    tree.dispatch_pointer_up();
    tree.dispatch_pointer_move(r.x + 5.0, r.y + 5.0);
    assert_eq!(tree.hovered, Some(NodeId(2)));

    tree.apply_batch(&[TreeOp::SetDisabled { id: NodeId(2), disabled: true }]).unwrap();
    assert_eq!(tree.focused(), None);
    assert_eq!(tree.hovered, None);
    assert_eq!(tree.dispatch_text("x"), InputDispatch::None);
    assert_eq!(tree.dispatch_ime("x", false), InputDispatch::None);
    assert_eq!(tree.dispatch_key(KeyAction::Backspace), InputDispatch::None);
    assert_eq!(tree.dispatch_click(r.x + 5.0, r.y + 5.0), None);
    assert_eq!(tree.dispatch_pointer_move(r.x + 5.0, r.y + 5.0).1, CursorStyle::Default);
    assert_eq!(tree.node_text(NodeId(2)), Some("abc"));

    let mut tab_tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        TreeOp::SetDisabled { id: NodeId(2), disabled: true },
        create(3, NodeKind::Input),
        append(1, 2),
        append(1, 3),
        root(1),
    ]);
    let tab = KeyAction::Tab { backwards: false };
    assert_eq!(tab_tree.dispatch_key(tab), InputDispatch::RedrawOnly);
    assert_eq!(tab_tree.focused(), Some(NodeId(3)));
    assert_eq!(tab_tree.dispatch_key(tab), InputDispatch::None);
    assert_eq!(tab_tree.focused(), Some(NodeId(3)));
}

#[test]
fn tokens_data_group_and_focus_visible_variants_resolve_reactively() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        TreeOp::SetTokens {
            id: NodeId(1),
            tokens: vec![
                ("surface".into(), "#111111".into()),
                ("accent".into(), "#2563eb".into()),
                ("fg".into(), "#eeeeee".into()),
            ],
        },
        create(2, NodeKind::View),
        TreeOp::SetFocusable { id: NodeId(2), focusable: true },
        TreeOp::SetClassStyle {
            id: NodeId(2),
            base: vec![("height".into(), "40px".into()), ("background".into(), "var(--surface)".into())],
            variants: vec![
                VariantRule {
                    conditions: vec![StyleCondition::DataPresent("active".into())],
                    key: "background".into(),
                    value: "var(--accent)".into(),
                },
                VariantRule {
                    conditions: vec![StyleCondition::FocusVisible],
                    key: "outline".into(),
                    value: "2px solid var(--accent)".into(),
                },
            ],
            is_group: true,
        },
        create(3, NodeKind::Text),
        set_text(3, "Item"),
        TreeOp::SetClassStyle {
            id: NodeId(3),
            base: vec![("color".into(), "#888888".into())],
            variants: vec![VariantRule {
                conditions: vec![StyleCondition::GroupDataPresent("active".into())],
                key: "color".into(),
                value: "var(--fg)".into(),
            }],
            is_group: false,
        },
        append(2, 3),
        append(1, 2),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.node_snapshot(NodeId(2)).unwrap().style.background, StyleColor::parse_hex("#111111"));
    assert_eq!(tree.node_snapshot(NodeId(3)).unwrap().style.color, StyleColor::parse_hex("#888888"));

    tree.apply_batch(&[TreeOp::SetData { id: NodeId(2), key: "active".into(), value: Some(String::new()) }]).unwrap();
    assert_eq!(tree.node_snapshot(NodeId(2)).unwrap().style.background, StyleColor::parse_hex("#2563eb"));
    assert_eq!(tree.node_snapshot(NodeId(3)).unwrap().style.color, StyleColor::parse_hex("#eeeeee"));

    tree.apply_batch(&[TreeOp::SetTokens {
        id: NodeId(1),
        tokens: vec![
            ("surface".into(), "#ffffff".into()),
            ("accent".into(), "#10b981".into()),
            ("fg".into(), "#111111".into()),
        ],
    }])
    .unwrap();
    assert_eq!(tree.node_snapshot(NodeId(2)).unwrap().style.background, StyleColor::parse_hex("#10b981"));
    assert_eq!(tree.node_snapshot(NodeId(3)).unwrap().style.color, StyleColor::parse_hex("#111111"));

    assert!(tree.set_focus(Some(NodeId(2))));
    assert_eq!(tree.node_snapshot(NodeId(2)).unwrap().style.outline_width, 0.0);
    tree.set_focus(None);
    tree.dispatch_key(KeyAction::Tab { backwards: false });
    assert_eq!(tree.focused(), Some(NodeId(2)));
    assert_eq!(tree.node_snapshot(NodeId(2)).unwrap().style.outline_width, 2.0);
    assert_eq!(tree.node_snapshot(NodeId(2)).unwrap().style.outline_color, StyleColor::parse_hex("#10b981"));
}

#[test]
fn rounded_overflow_container_emits_push_clip_rounded() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        style(1, "overflow", "hidden"),
        style(1, "border-radius", "12px"),
        style(1, "height", "80px"),
        create(2, NodeKind::View),
        style(2, "height", "200px"),
        append(1, 2),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    let cmds = tree.build_display_list([0, 0, 0, 255]);
    assert!(cmds.iter().any(|c| matches!(
        c,
        DrawCmd::PushClipRounded { rect, radius }
            if *radius == 12.0 && rect.w == 200.0 && rect.h == 80.0
    )));
    assert!(!cmds.iter().any(|c| matches!(c, DrawCmd::PushClip(_))));

    let mut plain = build(&[
        create(1, NodeKind::View),
        style(1, "overflow", "hidden"),
        style(1, "height", "80px"),
        create(2, NodeKind::View),
        style(2, "height", "200px"),
        append(1, 2),
        root(1),
    ]);
    plain.layout(200.0, 100.0).unwrap();
    let cmds = plain.build_display_list([0, 0, 0, 255]);
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::PushClip(_))));
    assert!(!cmds.iter().any(|c| matches!(c, DrawCmd::PushClipRounded { .. })));
}

#[test]
fn focused_input_and_outlined_node_emit_stroke_outline() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        style(2, "width", "160px"),
        style(2, "height", "32px"),
        style(2, "outline", "2px solid #ff8800"),
        create(3, NodeKind::View),
        style(3, "height", "20px"),
        style(3, "outline-width", "1px"),
        style(3, "outline-color", "#00ff00"),
        append(1, 2),
        append(1, 3),
        root(1),
    ]);
    tree.layout(300.0, 100.0).unwrap();
    assert!(tree.set_focus(Some(NodeId(2))));
    let cmds = tree.build_display_list([0, 0, 0, 255]);
    assert!(cmds.iter().any(|c| matches!(
        c,
        DrawCmd::StrokeRect { color: [255, 136, 0, 255], width, .. } if *width == 2.0
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        DrawCmd::StrokeRect { color: [0, 255, 0, 255], width, .. } if *width == 1.0
    )));
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::StrokeRect { color: [56, 189, 248, 255], .. })));
}

#[test]
fn snapshot_tree_reports_document_order_links_styles_events_text_and_scroll() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        event(1, EventKind::Click, 7),
        create(2, NodeKind::View),
        style(2, "overflow", "scroll"),
        style(2, "height", "50px"),
        create(3, NodeKind::Text),
        set_text(3, "hello"),
        create(4, NodeKind::Input),
        TreeOp::SetDisabled { id: NodeId(4), disabled: true },
        TreeOp::SetPlaceholder { id: NodeId(4), text: "type".into() },
        TreeOp::SetMultiline { id: NodeId(4), multiline: true },
        event(4, EventKind::Submit, 11),
        event(4, EventKind::Input, 10),
        create(5, NodeKind::View),
        style(5, "display", "none"),
        create(6, NodeKind::Image),
        style(6, "height", "200px"),
        TreeOp::SetSrc { id: NodeId(6), src: "a.png".into() },
        append(2, 3),
        append(2, 4),
        append(2, 6),
        append(1, 2),
        append(1, 5),
        root(1),
    ]);
    tree.layout(200.0, 50.0).unwrap();
    assert!(tree.dispatch_wheel(10.0, 10.0, 40.0));

    let snapshots = tree.snapshot_tree();
    let ids: Vec<NodeId> = snapshots.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![NodeId(1), NodeId(2), NodeId(3), NodeId(4), NodeId(6), NodeId(5)]);

    let root = &snapshots[0];
    assert_eq!(root.kind, NodeKind::View);
    assert_eq!(root.parent, None);
    assert_eq!(root.children, vec![NodeId(2), NodeId(5)]);
    assert_eq!(root.events, vec![(EventKind::Click, HandlerId(7))]);

    let scroll = &snapshots[1];
    assert_eq!(scroll.parent, Some(NodeId(1)));
    assert_eq!(scroll.children, vec![NodeId(3), NodeId(4), NodeId(6)]);
    assert_eq!(scroll.style.overflow, Overflow::Scroll);
    assert_eq!(scroll.scroll_y, tree.scroll_y(NodeId(2)));
    assert!(scroll.scroll_y > 0.0);

    let text = &snapshots[2];
    assert_eq!(text.kind, NodeKind::Text);
    assert_eq!(text.parent, Some(NodeId(2)));
    assert!(text.children.is_empty());
    assert_eq!(text.text.as_deref(), Some("hello"));

    let input = &snapshots[3];
    assert_eq!(input.kind, NodeKind::Input);
    assert_eq!(input.parent, Some(NodeId(2)));
    assert!(input.disabled);
    assert_eq!(input.placeholder.as_deref(), Some("type"));
    assert!(input.multiline);
    assert_eq!(input.events, vec![(EventKind::Input, HandlerId(10)), (EventKind::Submit, HandlerId(11))]);

    let image = &snapshots[4];
    assert_eq!(image.kind, NodeKind::Image);
    assert_eq!(image.parent, Some(NodeId(2)));
    assert_eq!(image.src.as_deref(), Some("a.png"));

    let hidden = &snapshots[5];
    assert_eq!(hidden.kind, NodeKind::View);
    assert_eq!(hidden.parent, Some(NodeId(1)));
    assert_eq!(hidden.style.display, apus_style::Display::None);

    assert_eq!(tree.node_snapshot(NodeId(1)), Some(root.clone()));
    assert_eq!(tree.node_snapshot(NodeId(99)), None);

    let empty = UiTree::new();
    assert!(empty.snapshot_tree().is_empty());
    assert_eq!(empty.node_snapshot(NodeId(1)), None);
}

#[test]
fn portal_hoists_above_clip_anchors_and_flips_on_viewport_overflow() {
    let mut tree = UiTree::new();
    tree.apply_batch(&[
        TreeOp::Create { id: NodeId(1), kind: NodeKind::View },
        TreeOp::SetRoot { id: NodeId(1) },
        TreeOp::Create { id: NodeId(2), kind: NodeKind::View },
        TreeOp::SetStyle { id: NodeId(2), key: "height".into(), value: "100px".into() },
        TreeOp::SetStyle { id: NodeId(2), key: "overflow".into(), value: "hidden".into() },
        TreeOp::SetStyle { id: NodeId(2), key: "margin-top".into(), value: "210px".into() },
        TreeOp::Create { id: NodeId(3), kind: NodeKind::View },
        TreeOp::SetStyle { id: NodeId(3), key: "width".into(), value: "100px".into() },
        TreeOp::SetStyle { id: NodeId(3), key: "height".into(), value: "30px".into() },
        TreeOp::Create { id: NodeId(4), kind: NodeKind::View },
        TreeOp::SetStyle { id: NodeId(4), key: "width".into(), value: "120px".into() },
        TreeOp::SetStyle { id: NodeId(4), key: "height".into(), value: "80px".into() },
        TreeOp::SetPortal {
            id: NodeId(4),
            enabled: true,
            anchor: Some(PortalAnchor {
                target: NodeId(3),
                placement: AnchorPlacement::BottomStart,
                offset: 8.0,
                flip: true,
            }),
        },
        TreeOp::SetEvent { id: NodeId(4), event: EventKind::PointerDownOutside, handler: Some(HandlerId(9)) },
        TreeOp::AppendChild { parent: NodeId(1), child: NodeId(2) },
        TreeOp::AppendChild { parent: NodeId(2), child: NodeId(3) },
        TreeOp::AppendChild { parent: NodeId(2), child: NodeId(4) },
    ])
    .unwrap();

    tree.layout(400.0, 300.0).unwrap();
    let anchor_rect = tree.node_rect(NodeId(3)).unwrap();
    let portal_rect = tree.node_rect(NodeId(4)).unwrap();
    assert!((anchor_rect.y - 210.0).abs() < 1.0);
    assert!(
        (portal_rect.y - (anchor_rect.y - 8.0 - 80.0)).abs() < 1.0,
        "expected portal to flip above anchor: anchor={anchor_rect:?}, portal={portal_rect:?}"
    );
    assert_eq!(tree.hit_test(portal_rect.x + 10.0, portal_rect.y + 10.0), Some(NodeId(4)));

    let (_, outside_when_inside) = tree.dispatch_pointer_down_path(portal_rect.x + 10.0, portal_rect.y + 10.0);
    assert!(outside_when_inside.is_empty());

    let (_, outside_when_outside) = tree.dispatch_pointer_down_path(5.0, 5.0);
    assert_eq!(outside_when_outside, vec![EventTarget { node: NodeId(4), handler: HandlerId(9) }]);
}

#[test]
fn focus_trap_cycles_inside_modal_restores_focus_and_emits_focus_blur_events() {
    let mut tree = UiTree::new();
    tree.apply_batch(&[
        TreeOp::Create { id: NodeId(1), kind: NodeKind::View },
        TreeOp::SetRoot { id: NodeId(1) },
        TreeOp::Create { id: NodeId(2), kind: NodeKind::View },
        TreeOp::SetFocusable { id: NodeId(2), focusable: true },
        TreeOp::SetEvent { id: NodeId(2), event: EventKind::Focus, handler: Some(HandlerId(1)) },
        TreeOp::SetEvent { id: NodeId(2), event: EventKind::Blur, handler: Some(HandlerId(2)) },
        TreeOp::AppendChild { parent: NodeId(1), child: NodeId(2) },
        TreeOp::Focus { id: Some(NodeId(2)) },
    ])
    .unwrap();
    assert_eq!(tree.focused(), Some(NodeId(2)));
    assert_eq!(tree.take_focus_events(), vec![FocusEvent::Focus { node: NodeId(2), handler: HandlerId(1) }]);

    tree.apply_batch(&[
        TreeOp::Create { id: NodeId(3), kind: NodeKind::View },
        TreeOp::SetPortal { id: NodeId(3), enabled: true, anchor: None },
        TreeOp::SetFocusTrap { id: NodeId(3), enabled: true, restore_focus: true },
        TreeOp::Create { id: NodeId(4), kind: NodeKind::Input },
        TreeOp::SetEvent { id: NodeId(4), event: EventKind::Focus, handler: Some(HandlerId(3)) },
        TreeOp::Create { id: NodeId(5), kind: NodeKind::View },
        TreeOp::SetFocusable { id: NodeId(5), focusable: true },
        TreeOp::AppendChild { parent: NodeId(3), child: NodeId(4) },
        TreeOp::AppendChild { parent: NodeId(3), child: NodeId(5) },
        TreeOp::AppendChild { parent: NodeId(1), child: NodeId(3) },
    ])
    .unwrap();

    assert_eq!(tree.focused(), Some(NodeId(4)));
    assert_eq!(
        tree.take_focus_events(),
        vec![
            FocusEvent::Blur { node: NodeId(2), handler: HandlerId(2) },
            FocusEvent::Focus { node: NodeId(4), handler: HandlerId(3) },
        ]
    );

    tree.dispatch_key(KeyAction::Tab { backwards: false });
    assert_eq!(tree.focused(), Some(NodeId(5)));
    tree.dispatch_key(KeyAction::Tab { backwards: false });
    assert_eq!(tree.focused(), Some(NodeId(4)));

    tree.apply_batch(&[TreeOp::Remove { id: NodeId(3) }]).unwrap();
    assert_eq!(tree.focused(), Some(NodeId(2)));
}

#[test]
fn semantics_role_and_aria_appear_in_snapshot_and_event_paths_bubble() {
    let mut tree = UiTree::new();
    tree.apply_batch(&[
        TreeOp::Create { id: NodeId(1), kind: NodeKind::View },
        TreeOp::SetRoot { id: NodeId(1) },
        TreeOp::SetRole { id: NodeId(1), role: Some("dialog".into()) },
        TreeOp::SetAria { id: NodeId(1), key: "modal".into(), value: Some("true".into()) },
        TreeOp::SetAria { id: NodeId(1), key: "label".into(), value: Some("Settings".into()) },
        TreeOp::SetEvent { id: NodeId(1), event: EventKind::Click, handler: Some(HandlerId(10)) },
        TreeOp::Create { id: NodeId(2), kind: NodeKind::View },
        TreeOp::SetStyle { id: NodeId(2), key: "width".into(), value: "80px".into() },
        TreeOp::SetStyle { id: NodeId(2), key: "height".into(), value: "32px".into() },
        TreeOp::SetRole { id: NodeId(2), role: Some("button".into()) },
        TreeOp::SetEvent { id: NodeId(2), event: EventKind::Click, handler: Some(HandlerId(20)) },
        TreeOp::AppendChild { parent: NodeId(1), child: NodeId(2) },
    ])
    .unwrap();
    tree.layout(300.0, 200.0).unwrap();

    let snap = tree.node_snapshot(NodeId(1)).unwrap();
    assert_eq!(snap.role.as_deref(), Some("dialog"));
    assert_eq!(snap.aria, vec![("label".into(), "Settings".into()), ("modal".into(), "true".into())]);

    let path = tree.dispatch_click_path(20.0, 10.0).unwrap();
    assert_eq!(path.target, NodeId(2));
    assert_eq!(
        path.listeners,
        vec![
            EventTarget { node: NodeId(2), handler: HandlerId(20) },
            EventTarget { node: NodeId(1), handler: HandlerId(10) },
        ]
    );
}

#[test]
fn measure_node_and_scroll_resize_observers_report_geometry_changes() {
    let mut tree = UiTree::new();
    tree.apply_batch(&[
        TreeOp::Create { id: NodeId(1), kind: NodeKind::View },
        TreeOp::SetRoot { id: NodeId(1) },
        TreeOp::SetStyle { id: NodeId(1), key: "overflow".into(), value: "scroll".into() },
        TreeOp::SetEvent { id: NodeId(1), event: EventKind::Scroll, handler: Some(HandlerId(1)) },
        TreeOp::SetEvent { id: NodeId(1), event: EventKind::Resize, handler: Some(HandlerId(2)) },
        TreeOp::Create { id: NodeId(2), kind: NodeKind::View },
        TreeOp::SetStyle { id: NodeId(2), key: "height".into(), value: "400px".into() },
        TreeOp::AppendChild { parent: NodeId(1), child: NodeId(2) },
    ])
    .unwrap();

    tree.layout(240.0, 120.0).unwrap();
    let resize1 = tree.take_resize_events();
    assert_eq!(resize1.len(), 1);
    assert_eq!(resize1[0].width, 240.0);
    assert_eq!(resize1[0].height, 120.0);

    let m = tree.measure_node(NodeId(1)).unwrap();
    assert_eq!(m.width, 240.0);
    assert_eq!(m.height, 120.0);
    assert_eq!(m.scroll_height, 400.0);
    assert_eq!(m.scroll_y, 0.0);

    assert!(tree.dispatch_wheel(20.0, 20.0, 50.0));
    let scroll = tree.take_scroll_events();
    assert_eq!(scroll.len(), 1);
    assert_eq!(scroll[0].handler, HandlerId(1));
    assert_eq!(scroll[0].scroll_y, 50.0);
    assert_eq!(scroll[0].viewport_height, 120.0);
    assert_eq!(scroll[0].scroll_height, 400.0);
}
