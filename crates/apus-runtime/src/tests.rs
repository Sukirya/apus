use super::*;
use apus_gpu::DrawCmd;
use apus_style::Color as StyleColor;

fn node(id: u32) -> NodeId {
    NodeId(id)
}
fn create(id: u32, kind: NodeKind) -> TreeOp {
    TreeOp::Create { id: node(id), kind }
}
fn style(id: u32, k: &str, v: &str) -> TreeOp {
    TreeOp::SetStyle { id: node(id), key: k.into(), value: v.into() }
}
fn append(p: u32, c: u32) -> TreeOp {
    TreeOp::AppendChild { parent: node(p), child: node(c) }
}
fn event(id: u32, ev: EventKind, h: u32) -> TreeOp {
    TreeOp::SetEvent { id: node(id), event: ev, handler: Some(HandlerId(h)) }
}
fn set_text(id: u32, t: &str) -> TreeOp {
    TreeOp::SetText { id: node(id), text: t.into() }
}
fn root(id: u32) -> TreeOp {
    TreeOp::SetRoot { id: node(id) }
}
fn disabled(id: u32, on: bool) -> TreeOp {
    TreeOp::SetDisabled { id: node(id), disabled: on }
}
fn focusable(id: u32, on: bool) -> TreeOp {
    TreeOp::SetFocusable { id: node(id), focusable: on }
}
fn rule(cond: StyleCondition, key: &str, value: &str) -> VariantRule {
    VariantRule { conditions: vec![cond], key: key.into(), value: value.into() }
}
fn class_style(id: u32, base: &[(&str, &str)], variants: Vec<VariantRule>, is_group: bool) -> TreeOp {
    TreeOp::SetClassStyle {
        id: node(id),
        base: base.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        variants,
        is_group,
    }
}
fn input_callback(id: u32, handler: u32, value: &str) -> InputDispatch {
    InputDispatch::Callback { node: node(id), handler: HandlerId(handler), value: value.into() }
}
fn build(ops: &[TreeOp]) -> UiTree {
    let mut tree = UiTree::new();
    tree.apply_batch(ops).unwrap();
    tree
}
fn input_ops(extra: &[TreeOp]) -> Vec<TreeOp> {
    let mut ops = vec![
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        style(2, "width", "240px"),
        style(2, "height", "36px"),
    ];
    ops.extend_from_slice(extra);
    ops.extend([append(1, 2), root(1)]);
    ops
}
fn input_app(extra: &[TreeOp]) -> UiTree {
    build(&input_ops(extra))
}
fn focused_input(extra: &[TreeOp]) -> UiTree {
    let mut tree = input_app(extra);
    tree.layout(400.0, 200.0).unwrap();
    let r = rect(&tree, 2);
    tree.dispatch_click(r.x + 10.0, r.y + 10.0);
    tree.dispatch_pointer_up();
    tree
}
fn rect(tree: &UiTree, id: u32) -> Rect {
    tree.node_rect(node(id)).unwrap()
}
fn draw(tree: &UiTree) -> Vec<DrawCmd> {
    tree.build_display_list([0, 0, 0, 255])
}
fn scroll_box(content_h: &str) -> UiTree {
    let mut tree = build(&[
        create(1, NodeKind::View),
        style(1, "overflow", "scroll"),
        style(1, "height", "100px"),
        create(2, NodeKind::View),
        style(2, "height", content_h),
        append(1, 2),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    tree
}
fn has_fill(cmds: &[DrawCmd], color: [u8; 4]) -> bool {
    cmds.iter().any(|c| matches!(c, DrawCmd::FillRect { color: c, .. } if *c == color))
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
    assert_eq!(tree.dispatch_click(25.0, 25.0), Some((node(2), HandlerId(7))));
    assert_eq!(tree.dispatch_click(200.0, 200.0), None);
}

#[test]
fn invalid_batch_rolls_back_atomically() {
    let mut tree = build(&[create(1, NodeKind::View), root(1)]);
    let err = tree.apply_batch(&[create(2, NodeKind::View), append(99, 2)]).unwrap_err();
    assert_eq!(err, RuntimeError::UnknownNode(node(99)));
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
    tree.apply_batch(&[TreeOp::Remove { id: node(2) }]).unwrap();
    assert_eq!(tree.node_count(), 1);
}

#[test]
fn wheel_scrolls_and_clamps_within_scrollable_container() {
    let mut tree = scroll_box("250px");
    assert!(tree.dispatch_wheel(50.0, 50.0, 60.0));
    assert_eq!(tree.scroll_y(node(1)), 60.0);
    assert!(tree.dispatch_wheel(50.0, 50.0, 500.0));
    assert_eq!(tree.scroll_y(node(1)), 150.0);
    assert!(!tree.dispatch_wheel(50.0, 50.0, 30.0));
}

#[test]
fn input_focus_utf8_editing_ime_and_submit() {
    let mut tree = input_app(&[
        TreeOp::SetPlaceholder { id: node(2), text: "输入消息...".into() },
        event(2, EventKind::Input, 10),
        event(2, EventKind::Submit, 11),
    ]);
    tree.layout(400.0, 200.0).unwrap();
    assert_eq!(tree.focused(), None);
    tree.dispatch_click(50.0, 18.0);
    assert_eq!(tree.focused(), Some(node(2)));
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
fn ime_empty_update_or_commit_cancels_preedit_and_preserves_selection() {
    for committed in [false, true] {
        let mut tree = focused_input(&[event(2, EventKind::Input, 10)]);
        tree.dispatch_text("原文");
        tree.dispatch_key(KeyAction::SelectAll);
        assert_eq!(tree.dispatch_ime("zhong", false), InputDispatch::RedrawOnly);
        assert_eq!(tree.dispatch_ime("", committed), InputDispatch::RedrawOnly);
        assert_eq!(tree.dispatch_ime("", committed), InputDispatch::None);
        assert_eq!(tree.selected_text().as_deref(), Some("原文"));
        assert_eq!(tree.dispatch_key(KeyAction::Undo), input_callback(2, 10, ""));
    }
}

#[test]
fn ime_chinese_preedit_keeps_selection_until_commit_replaces_it_in_one_edit() {
    let mut tree = focused_input(&[event(2, EventKind::Input, 10), event(2, EventKind::Submit, 11)]);
    tree.dispatch_text("旧值");
    tree.dispatch_key(KeyAction::SelectAll);
    assert_eq!(tree.dispatch_ime("zhong", false), InputDispatch::RedrawOnly);
    assert_eq!(tree.dispatch_ime("中wen", false), InputDispatch::RedrawOnly);
    assert_eq!(tree.dispatch_ime("中wen", false), InputDispatch::None);
    tree.layout(400.0, 200.0).unwrap();
    assert!(draw(&tree).iter().any(|cmd| matches!(cmd, DrawCmd::Text(run) if &*run.text == "中wen")));
    for key in [KeyAction::Left, KeyAction::Backspace, KeyAction::Enter, KeyAction::Undo] {
        assert_eq!(tree.dispatch_key(key), InputDispatch::None);
    }
    assert_eq!(tree.selected_text().as_deref(), Some("旧值"));
    assert_eq!(tree.dispatch_ime("中文", true), input_callback(2, 10, "中文"));
    assert_eq!(tree.selected_text(), None);
    assert_eq!(tree.dispatch_ime("", false), InputDispatch::None);
    assert_eq!(tree.dispatch_key(KeyAction::Enter), input_callback(2, 11, "中文"));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), input_callback(2, 10, "旧值"));
    assert_eq!(tree.dispatch_key(KeyAction::Redo), input_callback(2, 10, "中文"));
    assert_eq!(tree.dispatch_text("！"), input_callback(2, 10, "中文！"));
}

#[test]
fn ime_blur_discards_preedit_and_selection_and_ignores_unfocused_commit() {
    let mut tree = focused_input(&[event(2, EventKind::Input, 10)]);
    tree.dispatch_text("原文");
    tree.dispatch_key(KeyAction::SelectAll);
    assert_eq!(tree.dispatch_ime("pin", false), InputDispatch::RedrawOnly);
    assert!(tree.set_focus(None));
    assert_eq!(tree.dispatch_ime("拼", true), InputDispatch::None);
    assert!(tree.set_focus(Some(node(2))));
    assert_eq!(tree.selected_text(), None);
    assert_eq!(tree.dispatch_key(KeyAction::Backspace), input_callback(2, 10, "原"));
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
    let (r2, r3) = (rect(&tree, 2), rect(&tree, 3));
    tree.dispatch_click(r2.x + 5.0, r2.y + 5.0);
    assert_eq!(tree.selected_text(), None);
    assert_eq!(tree.dispatch_pointer_move(r2.x + 5.0, r2.y + 5.0).1, CursorStyle::Default);

    tree.dispatch_click(r3.x + 1.0, r3.y + 5.0);
    assert_eq!(tree.selected_text(), None);
    let end_x = apus_text::text_layout("Copyable message", 14.0, None).caret_position(8).1;
    tree.dispatch_pointer_move(r3.x + end_x, r3.y + 5.0);
    tree.dispatch_pointer_up();
    assert_eq!(tree.selected_text().as_deref(), Some("Copyable"));
    assert_eq!(tree.dispatch_pointer_move(r3.x + 5.0, r3.y + 5.0).1, CursorStyle::Text);
}

#[test]
fn clicking_input_places_caret_at_pointer_and_typing_inserts_there() {
    let mut tree = input_app(&[set_text(2, "hello world"), event(2, EventKind::Input, 10)]);
    tree.layout(400.0, 200.0).unwrap();
    let r = rect(&tree, 2);
    let x = r.x + 10.0 + apus_text::text_layout("hello world", 14.0, Some(220.0)).caret_position(5).1;
    tree.dispatch_click(x, r.y + 18.0);
    assert_eq!(tree.dispatch_text("!"), input_callback(2, 10, "hello! world"));
    tree.dispatch_pointer_up();
}

#[test]
fn multiline_input_up_down_navigates_lines_and_scrolls_internally() {
    let text = "line one\nline two\nline three\nline four\nline five\nline six";
    let mut tree = input_app(&[
        style(2, "height", "60px"),
        TreeOp::SetMultiline { id: node(2), multiline: true },
        set_text(2, text),
        event(2, EventKind::Input, 10),
    ]);
    tree.layout(400.0, 200.0).unwrap();
    let r = rect(&tree, 2);
    tree.dispatch_click(r.x + 10.0, r.y + 10.0);
    tree.dispatch_pointer_up();
    assert_eq!(tree.dispatch_key(KeyAction::End), InputDispatch::RedrawOnly);
    assert_eq!(tree.dispatch_key(KeyAction::Down), InputDispatch::RedrawOnly);
    let cb = |v: &str| input_callback(2, 10, v);
    assert_eq!(tree.dispatch_text("X"), cb("line one\nline twoX\nline three\nline four\nline five\nline six"));
    for _ in 0..6 {
        tree.dispatch_key(KeyAction::Down);
    }
    assert!(tree.scroll_y(node(2)) > 0.0);
    for _ in 0..6 {
        tree.dispatch_key(KeyAction::Up);
    }
    assert_eq!(tree.scroll_y(node(2)), 0.0);
}

#[test]
fn scrollbar_thumb_can_be_dragged_and_track_clicked() {
    let mut tree = scroll_box("300px");
    assert!(tree.dispatch_click(196.0, 12.0).is_none());
    assert!(tree.dispatch_pointer_move(196.0, 60.0).0);
    tree.dispatch_pointer_up();
    let dragged = tree.scroll_y(node(1));
    assert!(dragged > 100.0 && dragged <= 200.0, "dragged to {dragged}");

    tree.dispatch_click(196.0, 95.0);
    tree.dispatch_pointer_up();
    assert!(tree.scroll_y(node(1)) > dragged);
}

#[test]
fn overflowing_scroll_container_emits_scrollbar_thumb() {
    let tree = scroll_box("300px");
    let cmds = draw(&tree);
    let thumb = cmds
        .iter()
        .find_map(|c| match c {
            DrawCmd::FillRect { rect, radius, .. } if rect.w > 2.0 && rect.w <= 6.0 && *radius >= 2.0 => Some(*rect),
            _ => None,
        })
        .expect("expected scrollbar thumb FillRect");
    assert!(thumb.x > 190.0 && thumb.h >= 20.0 && thumb.h < 100.0);
}

#[test]
fn undo_redo_snapshots_text_and_caret_across_edit_kinds() {
    let mut tree = focused_input(&[event(2, EventKind::Input, 10)]);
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
    for expected in [Some(3), Some(4), Some(6), Some(3)] {
        assert_eq!(tree.dispatch_key(tab), InputDispatch::RedrawOnly);
        assert_eq!(tree.focused(), expected.map(node));
    }
    for expected in [Some(6), Some(4)] {
        assert_eq!(tree.dispatch_key(shift_tab), InputDispatch::RedrawOnly);
        assert_eq!(tree.focused(), expected.map(node));
    }
    assert_eq!(tree.dispatch_key(KeyAction::Escape), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), None);
    assert_eq!(tree.dispatch_key(shift_tab), InputDispatch::RedrawOnly);
    assert_eq!(tree.focused(), Some(node(6)));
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
    assert_eq!(tree.dispatch_pointer_down(10.0, 10.0), Some((node(1), HandlerId(20))));
    assert_eq!(tree.active, Some(node(1)));
    let expect_key = |key: &str| Some(KeyDownDispatch { node: node(1), handler: HandlerId(21), key: key.into() });
    assert_eq!(tree.dispatch_key_down("escape"), expect_key("escape"));
    let r = rect(&tree, 3);
    tree.dispatch_click(r.x + 5.0, r.y + 5.0);
    tree.dispatch_pointer_up();
    assert_eq!(tree.focused(), Some(node(3)));
    assert_eq!(tree.dispatch_key_down("tab"), expect_key("tab"));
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
    let cmds = draw(&tree);
    let strip = cmds
        .iter()
        .find_map(|c| match c {
            DrawCmd::FillRect { rect, color, .. } if *color == [255, 0, 0, 255] => Some(*rect),
            _ => None,
        })
        .expect("expected bottom border FillRect");
    assert_eq!((strip.x, strip.y, strip.w, strip.h), (0.0, 39.0, 200.0, 1.0));
    assert!(!cmds.iter().any(|c| matches!(c, DrawCmd::StrokeRect { .. })));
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
    assert!(has_fill(&draw(&tree), [0x44, 0x55, 0x66, 255]));
    tree.apply_batch(&[style(1, "padding", "12px")]).unwrap();
    assert!(tree.layout_dirty);
}

#[test]
fn higher_z_index_overlay_hit_tests_first() {
    let overlay = |id: u32, z: &str, handler: u32| {
        [
            create(id, NodeKind::View),
            style(id, "position", "absolute"),
            style(id, "left", "0px"),
            style(id, "top", "0px"),
            style(id, "width", "100px"),
            style(id, "height", "100px"),
            style(id, "z-index", z),
            event(id, EventKind::Click, handler),
        ]
    };
    let mut ops = vec![create(1, NodeKind::View)];
    ops.extend(overlay(2, "5", 20));
    ops.extend(overlay(3, "1", 30));
    ops.extend([append(1, 2), append(1, 3), root(1)]);
    let mut tree = build(&ops);
    tree.layout(300.0, 200.0).unwrap();
    assert_eq!(tree.hit_test(50.0, 50.0), Some(node(2)));
    assert_eq!(tree.dispatch_click(50.0, 50.0), Some((node(2), HandlerId(20))));
}

#[test]
fn active_and_hover_variants_paint_according_to_state() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        class_style(
            1,
            &[("height", "40px"), ("background", "#112233")],
            vec![
                rule(StyleCondition::Hover, "background", "#223344"),
                rule(StyleCondition::Active, "background", "#aa0000"),
            ],
            false,
        ),
        event(1, EventKind::PointerDown, 5),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.dispatch_pointer_move(10.0, 10.0).1, CursorStyle::Default);
    assert_eq!(tree.dispatch_pointer_down(10.0, 10.0), Some((node(1), HandlerId(5))));
    assert!(has_fill(&draw(&tree), [170, 0, 0, 255]));

    tree.dispatch_pointer_up();
    let cmds = draw(&tree);
    assert!(!has_fill(&cmds, [170, 0, 0, 255]));
    assert!(has_fill(&cmds, [34, 51, 68, 255]));
}

#[test]
fn disabled_node_ignores_clicks_hover_focus_and_typing() {
    let hover_rule = rule(StyleCondition::Hover, "background", "#ff0000");
    let mut disabled_tree = input_app(&[
        disabled(2, true),
        style(2, "cursor", "pointer"),
        class_style(2, &[], vec![hover_rule.clone()], false),
        event(2, EventKind::Click, 7),
    ]);
    disabled_tree.layout(300.0, 200.0).unwrap();
    let r = rect(&disabled_tree, 2);
    assert_eq!(disabled_tree.hit_test(r.x + 5.0, r.y + 5.0), Some(node(1)));
    assert_eq!(disabled_tree.dispatch_click(r.x + 5.0, r.y + 5.0), None);
    assert_eq!(disabled_tree.focused(), None);
    assert_eq!(disabled_tree.dispatch_pointer_move(r.x + 5.0, r.y + 5.0), (false, CursorStyle::Default));
    assert_eq!(disabled_tree.hovered, None);
    assert!(!disabled_tree.set_focus(Some(node(2))));

    let mut tree = input_app(&[
        class_style(2, &[], vec![hover_rule], false),
        set_text(2, "abc"),
        event(2, EventKind::Click, 7),
        event(2, EventKind::Input, 10),
    ]);
    tree.layout(300.0, 200.0).unwrap();
    let r = rect(&tree, 2);
    assert_eq!(tree.dispatch_click(r.x + 5.0, r.y + 5.0), Some((node(2), HandlerId(7))));
    assert_eq!(tree.focused(), Some(node(2)));
    tree.dispatch_pointer_up();
    tree.dispatch_pointer_move(r.x + 5.0, r.y + 5.0);
    assert_eq!(tree.hovered, Some(node(2)));

    tree.apply_batch(&[disabled(2, true)]).unwrap();
    assert_eq!(tree.focused(), None);
    assert_eq!(tree.hovered, None);
    assert_eq!(tree.dispatch_text("x"), InputDispatch::None);
    assert_eq!(tree.dispatch_ime("x", false), InputDispatch::None);
    assert_eq!(tree.dispatch_key(KeyAction::Backspace), InputDispatch::None);
    assert_eq!(tree.dispatch_click(r.x + 5.0, r.y + 5.0), None);
    assert_eq!(tree.dispatch_pointer_move(r.x + 5.0, r.y + 5.0).1, CursorStyle::Default);
    assert_eq!(tree.node_text(node(2)), Some("abc"));

    let mut tab_tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Input),
        disabled(2, true),
        create(3, NodeKind::Input),
        append(1, 2),
        append(1, 3),
        root(1),
    ]);
    let tab = KeyAction::Tab { backwards: false };
    assert_eq!(tab_tree.dispatch_key(tab), InputDispatch::RedrawOnly);
    assert_eq!(tab_tree.focused(), Some(node(3)));
    assert_eq!(tab_tree.dispatch_key(tab), InputDispatch::None);
    assert_eq!(tab_tree.focused(), Some(node(3)));
}

#[test]
fn viewport_and_nearest_theme_restyle_existing_nodes() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        class_style(
            2,
            &[("background", "#ffffff"), ("color", "#000000")],
            vec![
                rule(StyleCondition::MinWidth(768), "background", "#112233"),
                rule(StyleCondition::Dark, "color", "#abcdef"),
            ],
            false,
        ),
        append(1, 2),
        root(1),
    ]);
    let theme = |id, value: &str| TreeOp::SetData { id: node(id), key: "theme".into(), value: Some(value.into()) };
    let style = |tree: &UiTree| tree.node_snapshot(node(2)).unwrap().style;
    tree.layout(768.0, 100.0).unwrap();
    assert_eq!(style(&tree).background, StyleColor::parse_hex("#112233"));
    tree.apply_batch(&[theme(1, "dark")]).unwrap();
    assert_eq!(style(&tree).color, StyleColor::parse_hex("#abcdef"));
    tree.layout(767.99, 100.0).unwrap();
    assert_eq!(style(&tree).background, StyleColor::parse_hex("#ffffff"));
    tree.apply_batch(&[theme(2, "light")]).unwrap();
    assert_eq!(style(&tree).color, StyleColor::parse_hex("#000000"));
}

#[test]
fn tokens_data_group_and_focus_visible_variants_resolve_reactively() {
    let tokens = |v: [&str; 3]| TreeOp::SetTokens {
        id: node(1),
        tokens: vec![("surface".into(), v[0].into()), ("accent".into(), v[1].into()), ("fg".into(), v[2].into())],
    };
    let mut tree = build(&[
        create(1, NodeKind::View),
        tokens(["#111111", "#2563eb", "#eeeeee"]),
        create(2, NodeKind::View),
        focusable(2, true),
        class_style(
            2,
            &[("height", "40px"), ("background", "var(--surface)")],
            vec![
                rule(StyleCondition::DataPresent("active".into()), "background", "var(--accent)"),
                rule(StyleCondition::FocusVisible, "outline", "2px solid var(--accent)"),
            ],
            true,
        ),
        create(3, NodeKind::Text),
        set_text(3, "Item"),
        class_style(
            3,
            &[("color", "#888888")],
            vec![rule(StyleCondition::GroupDataPresent("active".into()), "color", "var(--fg)")],
            false,
        ),
        append(2, 3),
        append(1, 2),
        root(1),
    ]);
    let bg = |tree: &UiTree, id: u32| tree.node_snapshot(node(id)).unwrap().style.background;
    let color = |tree: &UiTree, id: u32| tree.node_snapshot(node(id)).unwrap().style.color;
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(bg(&tree, 2), StyleColor::parse_hex("#111111"));
    assert_eq!(color(&tree, 3), StyleColor::parse_hex("#888888"));

    tree.apply_batch(&[TreeOp::SetData { id: node(2), key: "active".into(), value: Some(String::new()) }]).unwrap();
    assert_eq!(bg(&tree, 2), StyleColor::parse_hex("#2563eb"));
    assert_eq!(color(&tree, 3), StyleColor::parse_hex("#eeeeee"));

    tree.apply_batch(&[tokens(["#ffffff", "#10b981", "#111111"])]).unwrap();
    assert_eq!(bg(&tree, 2), StyleColor::parse_hex("#10b981"));
    assert_eq!(color(&tree, 3), StyleColor::parse_hex("#111111"));

    assert!(tree.set_focus(Some(node(2))));
    assert_eq!(tree.node_snapshot(node(2)).unwrap().style.outline_width, 0.0);
    tree.set_focus(None);
    tree.dispatch_key(KeyAction::Tab { backwards: false });
    assert_eq!(tree.focused(), Some(node(2)));
    assert_eq!(tree.node_snapshot(node(2)).unwrap().style.outline_width, 2.0);
    assert_eq!(tree.node_snapshot(node(2)).unwrap().style.outline_color, StyleColor::parse_hex("#10b981"));
}

#[test]
fn rounded_overflow_container_emits_push_clip_rounded() {
    let clip_cmds = |radius: Option<&str>| {
        let mut ops = vec![create(1, NodeKind::View), style(1, "overflow", "hidden")];
        if let Some(radius) = radius {
            ops.push(style(1, "border-radius", radius));
        }
        ops.extend([
            style(1, "height", "80px"),
            create(2, NodeKind::View),
            style(2, "height", "200px"),
            append(1, 2),
            root(1),
        ]);
        let mut tree = build(&ops);
        tree.layout(200.0, 100.0).unwrap();
        draw(&tree)
    };
    let rounded = clip_cmds(Some("12px"));
    assert!(rounded.iter().any(|c| matches!(
        c,
        DrawCmd::PushClipRounded { rect, radius } if *radius == 12.0 && rect.w == 200.0 && rect.h == 80.0
    )));
    assert!(!rounded.iter().any(|c| matches!(c, DrawCmd::PushClip(_))));
    let plain = clip_cmds(None);
    assert!(plain.iter().any(|c| matches!(c, DrawCmd::PushClip(_))));
    assert!(!plain.iter().any(|c| matches!(c, DrawCmd::PushClipRounded { .. })));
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
    assert!(tree.set_focus(Some(node(2))));
    let cmds = draw(&tree);
    let stroke = |color: [u8; 4], width: f32| {
        cmds.iter().any(|c| matches!(c, DrawCmd::StrokeRect { color: c, width: w, .. } if *c == color && *w == width))
    };
    assert!(stroke([255, 136, 0, 255], 2.0));
    assert!(stroke([0, 255, 0, 255], 1.0));
    assert_eq!(cmds.iter().filter(|c| matches!(c, DrawCmd::StrokeRect { .. })).count(), 2);
}

#[test]
fn caret_obeys_style_blink_and_selection() {
    let mut tree = focused_input(&[style(2, "caret-color", "#123456")]);
    let caret = |cmd: &DrawCmd| matches!(cmd, DrawCmd::FillRect { rect, color: [18, 52, 86, 255], radius } if rect.w == 1.0 && *radius == 0.0);
    assert!(draw(&tree).iter().any(caret));
    assert!(!tree.build_display_list_with_caret([0; 4], false).iter().any(caret));
    tree.dispatch_text("test");
    tree.dispatch_key(KeyAction::SelectAll);
    assert_eq!(tree.active_caret(), None);
    assert!(!draw(&tree).iter().any(caret));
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
        disabled(4, true),
        TreeOp::SetPlaceholder { id: node(4), text: "type".into() },
        TreeOp::SetMultiline { id: node(4), multiline: true },
        event(4, EventKind::Submit, 11),
        event(4, EventKind::Input, 10),
        create(5, NodeKind::View),
        style(5, "display", "none"),
        create(6, NodeKind::Image),
        style(6, "height", "200px"),
        TreeOp::SetSrc { id: node(6), src: "a.png".into() },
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
    assert_eq!(
        snapshots.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![node(1), node(2), node(3), node(4), node(6), node(5)]
    );
    let root = &snapshots[0];
    assert_eq!((root.kind, root.parent, root.children.clone()), (NodeKind::View, None, vec![node(2), node(5)]));
    assert_eq!(root.events, vec![(EventKind::Click, HandlerId(7))]);
    let scroll = &snapshots[1];
    assert_eq!(scroll.parent, Some(node(1)));
    assert_eq!(scroll.children, vec![node(3), node(4), node(6)]);
    assert_eq!(scroll.style.layout.overflow, Overflow::Scroll);
    assert_eq!(scroll.scroll_y, tree.scroll_y(node(2)));
    assert!(scroll.scroll_y > 0.0);
    let text = &snapshots[2];
    assert_eq!((text.kind, text.parent), (NodeKind::Text, Some(node(2))));
    assert!(text.children.is_empty());
    assert_eq!(text.text.as_deref(), Some("hello"));
    let input = &snapshots[3];
    assert_eq!((input.kind, input.parent), (NodeKind::Input, Some(node(2))));
    assert!(input.disabled && input.multiline);
    assert_eq!(input.placeholder.as_deref(), Some("type"));
    assert_eq!(input.events, vec![(EventKind::Input, HandlerId(10)), (EventKind::Submit, HandlerId(11))]);
    let image = &snapshots[4];
    assert_eq!((image.kind, image.parent, image.src.as_deref()), (NodeKind::Image, Some(node(2)), Some("a.png")));
    let hidden = &snapshots[5];
    assert_eq!((hidden.kind, hidden.parent), (NodeKind::View, Some(node(1))));
    assert_eq!(hidden.style.layout.display, apus_style::Display::None);
    assert_eq!(tree.node_snapshot(node(1)), Some(root.clone()));
    assert_eq!(tree.node_snapshot(node(99)), None);
    let empty = UiTree::new();
    assert!(empty.snapshot_tree().is_empty());
    assert_eq!(empty.node_snapshot(node(1)), None);
}

#[test]
fn portal_hoists_above_clip_anchors_and_flips_on_viewport_overflow() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        root(1),
        create(2, NodeKind::View),
        style(2, "height", "100px"),
        style(2, "overflow", "hidden"),
        style(2, "margin-top", "210px"),
        create(3, NodeKind::View),
        style(3, "width", "100px"),
        style(3, "height", "30px"),
        create(4, NodeKind::View),
        style(4, "width", "120px"),
        style(4, "height", "80px"),
        TreeOp::SetPortal {
            id: node(4),
            enabled: true,
            anchor: Some(PortalAnchor {
                target: node(3),
                placement: AnchorPlacement::BottomStart,
                offset: 8.0,
                flip: true,
            }),
        },
        TreeOp::SetEvent { id: node(4), event: EventKind::PointerDownOutside, handler: Some(HandlerId(9)) },
        append(1, 2),
        append(2, 3),
        append(2, 4),
    ]);
    tree.layout(400.0, 300.0).unwrap();
    let (anchor_rect, portal_rect) = (rect(&tree, 3), rect(&tree, 4));
    assert!((anchor_rect.y - 210.0).abs() < 1.0);
    assert!(
        (portal_rect.y - (anchor_rect.y - 8.0 - 80.0)).abs() < 1.0,
        "expected portal to flip above anchor: anchor={anchor_rect:?}, portal={portal_rect:?}"
    );
    assert_eq!(tree.hit_test(portal_rect.x + 10.0, portal_rect.y + 10.0), Some(node(4)));
    let (_, inside) = tree.dispatch_pointer_down_path(portal_rect.x + 10.0, portal_rect.y + 10.0);
    assert!(inside.is_empty());
    let (_, outside) = tree.dispatch_pointer_down_path(5.0, 5.0);
    assert_eq!(outside, vec![EventTarget { node: node(4), handler: HandlerId(9) }]);
}

#[test]
fn focus_trap_cycles_inside_modal_restores_focus_and_emits_focus_blur_events() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        root(1),
        create(2, NodeKind::View),
        focusable(2, true),
        event(2, EventKind::Focus, 1),
        event(2, EventKind::Blur, 2),
        append(1, 2),
        TreeOp::Focus { id: Some(node(2)) },
    ]);
    assert_eq!(tree.focused(), Some(node(2)));
    assert_eq!(tree.take_focus_events(), vec![FocusEvent::Focus { node: node(2), handler: HandlerId(1) }]);
    tree.apply_batch(&[
        create(3, NodeKind::View),
        TreeOp::SetPortal { id: node(3), enabled: true, anchor: None },
        TreeOp::SetFocusTrap { id: node(3), enabled: true, restore_focus: true },
        create(4, NodeKind::Input),
        event(4, EventKind::Focus, 3),
        create(5, NodeKind::View),
        focusable(5, true),
        append(3, 4),
        append(3, 5),
        append(1, 3),
    ])
    .unwrap();
    assert_eq!(tree.focused(), Some(node(4)));
    assert_eq!(
        tree.take_focus_events(),
        vec![
            FocusEvent::Blur { node: node(2), handler: HandlerId(2) },
            FocusEvent::Focus { node: node(4), handler: HandlerId(3) },
        ]
    );
    tree.dispatch_key(KeyAction::Tab { backwards: false });
    assert_eq!(tree.focused(), Some(node(5)));
    tree.dispatch_key(KeyAction::Tab { backwards: false });
    assert_eq!(tree.focused(), Some(node(4)));
    tree.apply_batch(&[style(3, "display", "none")]).unwrap();
    assert_eq!(tree.focused(), Some(node(2)));
    tree.apply_batch(&[style(3, "display", "flex")]).unwrap();
    assert_eq!(tree.focused(), Some(node(4)));
    tree.apply_batch(&[TreeOp::Remove { id: node(3) }]).unwrap();
    assert_eq!(tree.focused(), Some(node(2)));
}

#[test]
fn semantics_role_and_aria_appear_in_snapshot_and_event_paths_bubble() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        root(1),
        TreeOp::SetRole { id: node(1), role: Some("dialog".into()) },
        TreeOp::SetAria { id: node(1), key: "modal".into(), value: Some("true".into()) },
        TreeOp::SetAria { id: node(1), key: "label".into(), value: Some("Settings".into()) },
        event(1, EventKind::Click, 10),
        create(2, NodeKind::View),
        style(2, "width", "80px"),
        style(2, "height", "32px"),
        TreeOp::SetRole { id: node(2), role: Some("button".into()) },
        event(2, EventKind::Click, 20),
        append(1, 2),
    ]);
    tree.layout(300.0, 200.0).unwrap();
    let snap = tree.node_snapshot(node(1)).unwrap();
    assert_eq!(snap.role.as_deref(), Some("dialog"));
    assert_eq!(snap.aria, vec![("label".into(), "Settings".into()), ("modal".into(), "true".into())]);
    let path = tree.dispatch_click_path(20.0, 10.0).unwrap();
    assert_eq!(path.target, node(2));
    assert_eq!(
        path.listeners,
        vec![
            EventTarget { node: node(2), handler: HandlerId(20) },
            EventTarget { node: node(1), handler: HandlerId(10) },
        ]
    );
}

#[test]
fn measure_node_and_scroll_resize_observers_report_geometry_changes() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        root(1),
        style(1, "overflow", "scroll"),
        event(1, EventKind::Scroll, 1),
        event(1, EventKind::Resize, 2),
        create(2, NodeKind::View),
        style(2, "height", "400px"),
        append(1, 2),
    ]);
    tree.layout(240.0, 120.0).unwrap();
    let resize1 = tree.take_resize_events();
    assert_eq!(resize1.len(), 1);
    assert_eq!((resize1[0].width, resize1[0].height), (240.0, 120.0));
    let m = tree.measure_node(node(1)).unwrap();
    assert_eq!((m.width, m.height, m.scroll_height, m.scroll_y), (240.0, 120.0, 400.0, 0.0));
    assert!(tree.dispatch_wheel(20.0, 20.0, 50.0));
    let scroll = tree.take_scroll_events();
    assert_eq!(scroll.len(), 1);
    assert_eq!(
        (scroll[0].handler, scroll[0].scroll_y, scroll[0].viewport_height, scroll[0].scroll_height),
        (HandlerId(1), 50.0, 120.0, 400.0)
    );
}

#[test]
fn selection_crosses_containers_and_reverses_in_document_order() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(4, NodeKind::Text),
        style(4, "user-select", "text"),
        set_text(4, "abc"),
        create(3, NodeKind::View),
        create(2, NodeKind::Text),
        style(2, "user-select", "text"),
        set_text(2, "xyz"),
        append(1, 4),
        append(1, 3),
        append(3, 2),
        root(1),
    ]);
    tree.layout(320.0, 200.0).unwrap();
    let (a, b) = (rect(&tree, 4), rect(&tree, 2));
    let (start, end) = ((a.x + 0.1, a.y + 3.0), (b.right() - 0.1, b.y + 3.0));
    for ((x, y), (u, v)) in [(start, end), (end, start)] {
        tree.dispatch_click(x, y);
        tree.dispatch_pointer_move(u, v);
        tree.dispatch_pointer_up();
        assert_eq!(tree.selected_text().as_deref(), Some("abc\nxyz"));
    }
    tree.dispatch_click(a.x + 1.0, a.y + 3.0);
    assert_eq!(tree.selected_text(), None);
}

#[test]
fn pointer_boundaries_skip_shared_parent() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::Text),
        set_text(2, "one"),
        create(3, NodeKind::Text),
        set_text(3, "two"),
        append(1, 2),
        append(1, 3),
        event(1, EventKind::PointerEnter, 1),
        event(1, EventKind::PointerLeave, 2),
        event(2, EventKind::PointerLeave, 3),
        event(3, EventKind::PointerEnter, 4),
        root(1),
    ]);
    tree.layout(320.0, 200.0).unwrap();
    let b = rect(&tree, 3);
    assert_eq!(tree.pointer_boundaries(Some((1.0, 2.0))).len(), 1);
    assert!(tree.pointer_boundaries(Some((1.0, 2.0))).is_empty());
    let events = tree.pointer_boundaries(Some((1.0, b.y + 2.0)));
    assert_eq!(
        events.iter().map(|(kind, path)| (*kind, path.target.0)).collect::<Vec<_>>(),
        vec![("pointerleave", 2), ("pointerenter", 3)]
    );
    assert_eq!(tree.pointer_boundaries(None).len(), 1);
}

#[test]
fn controlled_input_echo_keeps_undo_while_external_value_clears_it() {
    let mut tree = focused_input(&[event(2, EventKind::Input, 10)]);
    let cb = |v: &str| input_callback(2, 10, v);
    assert_eq!(tree.dispatch_text("ab"), cb("ab"));
    tree.apply_batch(&[set_text(2, "ab")]).unwrap();
    assert_eq!(tree.dispatch_key(KeyAction::Undo), cb(""));
    tree.apply_batch(&[set_text(2, "external")]).unwrap();
    assert_eq!(tree.dispatch_key(KeyAction::Undo), InputDispatch::None);
    assert_eq!(tree.node_text(node(2)), Some("external"));
}

#[test]
fn external_value_update_clears_redo_history_too() {
    let mut tree = focused_input(&[event(2, EventKind::Input, 10)]);
    assert_eq!(tree.dispatch_text("ab"), input_callback(2, 10, "ab"));
    assert_eq!(tree.dispatch_key(KeyAction::Undo), input_callback(2, 10, ""));
    tree.apply_batch(&[set_text(2, "ab")]).unwrap();
    assert_eq!(tree.dispatch_key(KeyAction::Redo), InputDispatch::None);
}

#[test]
fn remove_prunes_stale_interaction_and_geometry_references() {
    let mut tree = input_app(&[
        style(2, "width", "120px"),
        style(2, "height", "32px"),
        event(2, EventKind::Click, 7),
        event(2, EventKind::Input, 10),
        create(3, NodeKind::Text),
        style(3, "user-select", "text"),
        set_text(3, "selectable"),
        append(1, 3),
    ]);
    tree.layout(300.0, 200.0).unwrap();
    let r = rect(&tree, 2);
    tree.dispatch_click(r.x + 5.0, r.y + 5.0);
    assert_eq!(tree.focused(), Some(node(2)));
    tree.dispatch_pointer_up();
    tree.dispatch_pointer_move(r.x + 5.0, r.y + 5.0);
    assert_eq!(tree.hovered, Some(node(2)));
    tree.dispatch_pointer_down(r.x + 5.0, r.y + 5.0);
    assert_eq!(tree.active, Some(node(2)));
    tree.apply_batch(&[TreeOp::Remove { id: node(2) }]).unwrap();
    assert_eq!(tree.focused(), None);
    assert_eq!(tree.hovered, None);
    assert_eq!(tree.active, None);
    assert!(tree.drag.is_none());
    assert_eq!(tree.node_rect(node(2)), None);
    assert_eq!(tree.dispatch_key(KeyAction::Backspace), InputDispatch::None);
    tree.layout(300.0, 200.0).unwrap();
    assert_ne!(tree.hit_test(r.x + 5.0, r.y + 5.0), Some(node(2)));
    assert!(tree.measure_node(node(2)).is_none());
}

#[test]
fn atomic_structural_batch_rejects_every_invalid_case_without_mutating_state() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        style(2, "width", "50px"),
        append(1, 2),
        root(1),
    ]);
    let snapshot = tree.snapshot_tree();
    let bad_style = TreeOp::SetStyle { id: node(3), key: "height".into(), value: "nope".into() };
    let cases: Vec<(Vec<TreeOp>, RuntimeError)> = vec![
        (vec![create(3, NodeKind::View), create(3, NodeKind::View)], RuntimeError::DuplicateNode(node(3))),
        (vec![create(3, NodeKind::View), append(3, 99)], RuntimeError::UnknownNode(node(99))),
        (
            vec![create(3, NodeKind::Text), append(1, 3), create(4, NodeKind::View), append(3, 4)],
            RuntimeError::NotAContainer(node(3)),
        ),
        (
            vec![create(3, NodeKind::View), append(2, 3), append(3, 1)],
            RuntimeError::CycleDetected { parent: node(3), child: node(1) },
        ),
        (
            vec![create(3, NodeKind::View), bad_style],
            RuntimeError::InvalidStyle { id: node(3), key: "height".into(), value: "nope".into() },
        ),
        (
            vec![TreeOp::Remove { id: node(1) }, create(3, NodeKind::View), append(1, 3)],
            RuntimeError::UnknownNode(node(1)),
        ),
    ];
    for (ops, expected) in cases {
        let err = tree.apply_batch(&ops).unwrap_err();
        assert_eq!(err, expected, "ops={ops:?}");
        assert_eq!(tree.snapshot_tree(), snapshot, "state mutated after {expected:?}");
    }
}

#[test]
fn moving_and_recreating_nodes_in_one_batch_commits_only_final_links() {
    use NodeKind::{Text, View};
    let mut tree = build(&[create(1, View), create(2, View), create(3, Text), append(1, 2), append(2, 3), root(1)]);
    let edits = [
        append(1, 3),
        TreeOp::Remove { id: node(2) },
        create(2, Text),
        TreeOp::InsertChild { parent: node(1), child: node(2), index: 0 },
        set_text(2, "new"),
    ];
    let before = tree.snapshot_tree();
    let mut invalid = edits.to_vec();
    invalid.push(append(2, 3));
    assert_eq!(tree.apply_batch(&invalid), Err(RuntimeError::NotAContainer(node(2))));
    assert_eq!(tree.snapshot_tree(), before);
    tree.apply_batch(&edits).unwrap();
    assert_eq!(tree.nodes[&node(1)].children, [node(2), node(3)]);
    assert_eq!(tree.nodes[&node(3)].parent, Some(node(1)));
    assert_eq!(tree.node_text(node(2)), Some("new"));
}

#[test]
fn layout_generation_advances_only_on_real_recompute() {
    let mut tree = build(&[create(1, NodeKind::View), style(1, "background", "#112233"), root(1)]);
    assert_eq!(tree.layout_generation(), 0);
    tree.layout(200.0, 100.0).unwrap();
    let first = tree.layout_generation();
    assert_eq!(first, 1);
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.layout_generation(), first);
    tree.apply_batch(&[style(1, "background", "#445566")]).unwrap();
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.layout_generation(), first);
    tree.apply_batch(&[style(1, "padding", "8px")]).unwrap();
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.layout_generation(), first + 1);
}

#[test]
fn disabled_paint_reuses_layout_and_updates_hit_testing() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        style(2, "height", "40px"),
        class_style(2, &[], vec![rule(StyleCondition::Disabled, "background", "#445566")], false),
        append(1, 2),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    let first = tree.layout_generation();
    assert_eq!(tree.hit_test(5.0, 5.0), Some(node(2)));
    tree.apply_batch(&[disabled(2, true)]).unwrap();
    assert!(tree.is_dirty());
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.layout_generation(), first);
    assert!(has_fill(&draw(&tree), [0x44, 0x55, 0x66, 255]));
    assert_eq!(tree.hit_test(5.0, 5.0), Some(node(1)));
}

#[test]
fn disabled_width_variant_still_recomputes_layout() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        class_style(2, &[("width", "80px")], vec![rule(StyleCondition::Disabled, "width", "40px")], false),
        append(1, 2),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    let first = tree.layout_generation();
    assert_eq!(rect(&tree, 2).w, 80.0);
    for (index, (on, width)) in [(true, 40.0), (false, 80.0)].into_iter().enumerate() {
        tree.apply_batch(&[disabled(2, on)]).unwrap();
        tree.layout(200.0, 100.0).unwrap();
        assert_eq!(tree.layout_generation(), first + index as u64 + 1);
        assert_eq!(rect(&tree, 2).w, width);
    }
}

#[test]
fn hidden_subtree_text_waits_for_reveal_before_relayout() {
    let mut tree = build(&[
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        style(2, "display", "none"),
        create(3, NodeKind::Text),
        set_text(3, "old"),
        append(2, 3),
        append(1, 2),
        root(1),
    ]);
    tree.layout(200.0, 100.0).unwrap();
    let first = tree.layout_generation();
    tree.apply_batch(&[set_text(3, "updated")]).unwrap();
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.layout_generation(), first);
    assert!(tree.node_rect(node(3)).is_none());

    tree.apply_batch(&[style(2, "display", "flex")]).unwrap();
    let layout = tree.layout(200.0, 100.0).unwrap();
    let text = layout.flat.iter().find(|n| n.id == 3).unwrap();
    assert_eq!(text.text.as_deref(), Some("updated"));
    assert_eq!(tree.layout_generation(), first + 1);
    tree.apply_batch(&[set_text(3, "visible")]).unwrap();
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.layout_generation(), first + 2);
}

#[test]
fn fixed_cards_relayout_only_changed_subtrees_like_full_layout() {
    let mut ops = vec![create(1, NodeKind::View), style(1, "overflow", "hidden"), root(1)];
    for id in [2, 5, 8] {
        ops.extend([
            create(id, NodeKind::View),
            style(id, "width", "105px"),
            style(id, "height", "68px"),
            create(id + 1, NodeKind::Text),
            set_text(id + 1, "old"),
            event(id + 1, EventKind::Resize, id),
            create(id + 2, NodeKind::View),
            style(id + 2, "height", "8px"),
            append(id, id + 1),
            append(id, id + 2),
            append(1, id),
        ]);
    }
    let mut tree = build(&ops);
    let mut reference = build(&ops);
    let cards = tree.layout(260.0, 300.0).unwrap().root.children.as_ptr();
    reference.layout(260.0, 300.0).unwrap();
    tree.take_resize_events();
    reference.take_resize_events();
    let first = tree.layout_generation();
    let batches = [
        vec![set_text(6, "a much longer text with wrapping")],
        vec![set_text(9, "last with a forced\nline break"), set_text(3, "first also has\ntwo lines")],
    ];
    for batch in batches {
        tree.apply_batch(&batch).unwrap();
        reference.apply_batch(&batch).unwrap();
        reference.invalidate_layout();
        let actual = tree.layout(260.0, 300.0).unwrap();
        assert_eq!(actual, reference.layout(260.0, 300.0).unwrap());
        assert_eq!(actual.root.children.as_ptr(), cards);
        assert_eq!(tree.take_resize_events(), reference.take_resize_events());
        assert_eq!(tree.hit_test(4.0, 95.0), reference.hit_test(4.0, 95.0));
    }
    assert_eq!(tree.layout_generation(), first + 2);
}

#[test]
fn nested_fixed_grid_and_sorted_overlays_match_full_layout_across_batches() {
    let ops = [
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        style(2, "position", "absolute"),
        style(2, "z-index", "5"),
        style(2, "width", "175px"),
        style(2, "height", "110px"),
        style(2, "display", "grid"),
        style(2, "overflow", "hidden"),
        style(2, "border-radius", "6px"),
        create(3, NodeKind::View),
        style(3, "display", "none"),
        create(4, NodeKind::View),
        style(4, "width", "80px"),
        style(4, "height", "65px"),
        create(5, NodeKind::Text),
        create(6, NodeKind::Text),
        create(7, NodeKind::View),
        style(7, "position", "absolute"),
        append(1, 2),
        append(1, 7),
        append(2, 3),
        append(2, 4),
        append(4, 5),
        append(2, 6),
        root(1),
    ];
    let mut tree = build(&ops);
    let siblings = tree.layout(300.0, 160.0).unwrap().root.children.as_ptr();
    let mut reference = build(&ops);
    for i in 1..=12 {
        for t in [&mut tree, &mut reference] {
            t.apply_batch(&[set_text(5, &"wrapped words ".repeat(i))]).unwrap();
            if i % 2 == 1 {
                t.apply_batch(&[set_text(6, &format!("outer {i}"))]).unwrap();
            }
        }
        let actual = tree.layout(300.0, 160.0).unwrap();
        assert_eq!(actual.root.children.as_ptr(), siblings);
        reference.invalidate_layout();
        assert_eq!(actual, reference.layout(300.0, 160.0).unwrap());
    }
}

#[test]
fn text_relayout_falls_back_for_mixed_changes_scroll_and_viewport() {
    let ops = [
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        style(2, "width", "85px"),
        style(2, "height", "50px"),
        create(3, NodeKind::Text),
        create(4, NodeKind::Text),
        append(2, 3),
        append(1, 2),
        append(1, 4),
        root(1),
    ];
    let mut tree = build(&ops);
    let mut reference = build(&ops);
    for t in [&mut tree, &mut reference] {
        t.layout(240.0, 200.0).unwrap();
    }
    let batches = [
        (240.0, vec![set_text(4, "outside"), set_text(3, "inside")]),
        (240.0, vec![set_text(3, "repaint"), style(4, "color", "#123456")]),
        (240.1, vec![set_text(3, "fractional viewport")]),
        (240.1, vec![set_text(3, "resize"), style(2, "width", "60px")]),
        (240.1, vec![style(2, "overflow", "scroll"), event(2, EventKind::Scroll, 5)]),
        (240.1, vec![set_text(3, "one\ntwo\nthree\nfour\nfive"), TreeOp::SetScrollY { id: node(2), y: 35.0 }]),
        (240.1, vec![set_text(3, "short")]),
        (240.1, vec![set_text(3, "moved"), append(1, 3)]),
    ];
    for (width, batch) in batches {
        for op in batch {
            tree.apply_batch(std::slice::from_ref(&op)).unwrap();
            reference.apply_batch(&[op]).unwrap();
        }
        reference.invalidate_layout();
        assert_eq!(tree.layout(width, 200.0), reference.layout(width, 200.0));
        assert_eq!(tree.all_measures(), reference.all_measures());
        assert_eq!(tree.take_scroll_events(), reference.take_scroll_events());
    }
}

#[test]
fn portal_order_and_visibility_match_fresh_trees_after_mutations() {
    let portal = |id, enabled| TreeOp::SetPortal { id: node(id), enabled, anchor: None };
    let mut ops = vec![
        create(1, NodeKind::View),
        create(2, NodeKind::View),
        create(3, NodeKind::View),
        create(4, NodeKind::View),
        create(5, NodeKind::View),
        create(6, NodeKind::Text),
        append(1, 2),
        append(2, 5),
        append(5, 4),
        append(1, 3),
        append(3, 6),
        root(1),
    ];
    let mut tree = build(&ops);
    tree.layout(200.0, 140.0).unwrap();
    for batch in [
        vec![portal(3, true), portal(4, true), portal(5, true)],
        vec![set_text(6, "portal text")],
        vec![style(2, "display", "none")],
        vec![style(2, "display", "flex")],
        vec![append(1, 2)],
        vec![portal(5, false)],
        vec![TreeOp::Remove { id: node(2) }],
        vec![portal(3, false)],
    ] {
        tree.apply_batch(&batch).unwrap();
        ops.extend(batch);
        let mut fresh = build(&ops);
        assert_eq!(tree.layout(200.0, 140.0), fresh.layout(200.0, 140.0));
    }
}

#[test]
fn hidden_or_disabled_ancestors_exclude_descendants_from_interaction() {
    let mut tree = input_app(&[event(2, EventKind::PointerDownOutside, 10), create(3, NodeKind::Input)]);
    assert!(!tree.set_focus(Some(node(3))));
    assert!(tree.set_focus(Some(node(2))));
    tree.dispatch_text("A");
    tree.apply_batch(&[style(1, "display", "none")]).unwrap();
    assert_eq!(tree.focused(), None);
    tree.dispatch_key(KeyAction::Tab { backwards: false });
    assert_eq!(tree.dispatch_text("B"), InputDispatch::None);
    assert_eq!(tree.node_text(node(2)), Some("A"));
    assert!(tree.dispatch_pointer_down_path(500., 500.).1.is_empty());
    tree.apply_batch(&[style(1, "display", "flex"), disabled(1, true)]).unwrap();
    assert!(!tree.set_focus(Some(node(2))));
    tree.apply_batch(&[disabled(1, false)]).unwrap();
    tree.dispatch_key(KeyAction::Tab { backwards: false });
    assert_eq!(tree.focused(), Some(node(2)));
}

#[test]
fn arrows_and_deletion_preserve_extended_graphemes() {
    let mut tree = input_app(&[set_text(2, "e\u{301}\u{1f469}\u{200d}\u{1f4bb}!")]);
    tree.set_focus(Some(node(2)));
    tree.dispatch_key(KeyAction::Left);
    tree.dispatch_key(KeyAction::Backspace);
    assert_eq!(tree.node_text(node(2)), Some("e\u{301}!"));
    tree.dispatch_key(KeyAction::Backspace);
    assert_eq!(tree.node_text(node(2)), Some("!"));
    tree.dispatch_key(KeyAction::Undo);
    tree.dispatch_key(KeyAction::Left);
    tree.dispatch_key(KeyAction::Delete);
    assert_eq!(tree.node_text(node(2)), Some("!"));
}
