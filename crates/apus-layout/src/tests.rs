use super::*;

fn view(id: u32, style: Style, children: Vec<LayoutNode>) -> LayoutNode {
    LayoutNode { id, kind: LayoutKind::View, style, text: None, scroll_y: 0.0, children }
}

fn text(id: u32, content: &str, style: Style) -> LayoutNode {
    LayoutNode {
        id,
        kind: LayoutKind::Text,
        style,
        text: Some(Arc::from(content)),
        scroll_y: 0.0,
        children: Vec::new(),
    }
}

fn styled(pairs: &[(&str, &str)]) -> Style {
    let mut s = Style::default();
    for (k, v) in pairs {
        s.set(k, v).unwrap();
    }
    s
}

fn find(res: &LayoutResult, id: u32) -> &FlatNode {
    res.flat.iter().find(|n| n.id == id).unwrap()
}

#[test]
fn column_layout_with_centering_and_gap() {
    let root = view(
        1,
        styled(&[("padding", "20px"), ("gap", "12px"), ("align-items", "center")]),
        vec![view(
            2,
            styled(&[("padding", "16px"), ("gap", "8px"), ("width", "300px")]),
            vec![
                text(3, "Apus", styled(&[("font-size", "24px")])),
                text(4, "Hello from the headless renderer", styled(&[("font-size", "16px")])),
            ],
        )],
    );
    let res = layout(&LayoutTree { root }, 400.0, 300.0);
    assert_eq!(find(&res, 1).rect, Rect { x: 0.0, y: 0.0, w: 400.0, h: 300.0 });
    let card = find(&res, 2);
    assert_eq!((card.rect.x, card.rect.w, card.rect.y), (50.0, 300.0, 20.0));
    let (title, msg) = (find(&res, 3), find(&res, 4));
    assert_eq!((title.rect.x, title.rect.w, title.rect.h), (66.0, 268.0, apus_text::line_height(24.0)));
    assert!(msg.rect.h >= apus_text::line_height(16.0));
    assert_eq!(msg.rect.y, title.rect.bottom() + 8.0);
    assert_eq!(card.rect.h, 32.0 + title.rect.h + 8.0 + msg.rect.h);
}

#[test]
fn row_layout_and_flex_grow() {
    let root = view(
        1,
        styled(&[("flex-direction", "row"), ("padding", "10px"), ("gap", "10px"), ("align-items", "center")]),
        vec![
            view(2, styled(&[("width", "100px"), ("height", "40px")]), vec![]),
            view(3, styled(&[("height", "20px"), ("flex-grow", "1")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 300.0, 100.0);
    assert_eq!(find(&res, 2).rect, Rect { x: 10.0, y: 30.0, w: 100.0, h: 40.0 });
    assert_eq!(find(&res, 3).rect, Rect { x: 120.0, y: 40.0, w: 170.0, h: 20.0 });
}

#[test]
fn padding_edges_shorthand() {
    let mut s = Style::default();
    s.set("padding", "3px 5px").unwrap();
    assert_eq!((s.padding.horizontal(), s.padding.vertical()), (10.0, 6.0));
}

#[test]
fn overlay_positions_above_flow_without_affecting_siblings() {
    let root = view(
        1,
        styled(&[("padding", "10px"), ("gap", "10px")]),
        vec![
            view(
                2,
                styled(&[
                    ("position", "absolute"),
                    ("top", "20px"),
                    ("right", "15px"),
                    ("width", "100px"),
                    ("height", "50px"),
                ]),
                vec![],
            ),
            view(3, styled(&[("height", "30px")]), vec![]),
            view(4, styled(&[("height", "30px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 300.0, 200.0);
    assert_eq!((find(&res, 3).rect.y, find(&res, 4).rect.y), (10.0, 50.0));
    assert_eq!(find(&res, 2).rect, Rect { x: 185.0, y: 20.0, w: 100.0, h: 50.0 });
    assert_eq!(res.flat.last().unwrap().id, 2);
}

#[test]
fn z_index_orders_overlays_stably() {
    let root = view(
        1,
        styled(&[]),
        vec![
            view(
                2,
                styled(&[
                    ("position", "absolute"),
                    ("left", "0px"),
                    ("top", "0px"),
                    ("width", "10px"),
                    ("height", "10px"),
                    ("z-index", "2"),
                ]),
                vec![],
            ),
            view(
                3,
                styled(&[
                    ("position", "absolute"),
                    ("left", "0px"),
                    ("top", "0px"),
                    ("width", "10px"),
                    ("height", "10px"),
                    ("z-index", "-1"),
                ]),
                vec![],
            ),
            view(
                4,
                styled(&[
                    ("position", "absolute"),
                    ("left", "0px"),
                    ("top", "0px"),
                    ("width", "10px"),
                    ("height", "10px"),
                    ("z-index", "2"),
                ]),
                vec![],
            ),
            view(5, styled(&[("height", "20px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 100.0, 100.0);
    let ids: Vec<u32> = res.flat.iter().map(|n| n.id).collect();
    assert_eq!(ids, vec![1, 5, 3, 2, 4]);
}

#[test]
fn overflow_clip_radius_follows_rounded_container() {
    let root = view(
        1,
        styled(&[("overflow", "hidden"), ("border-radius", "12px"), ("height", "50px")]),
        vec![view(2, styled(&[("height", "80px")]), vec![])],
    );
    let res = layout(&LayoutTree { root }, 200.0, 100.0);
    let child = find(&res, 2);
    assert_eq!(child.clip, Some(Rect { x: 0.0, y: 0.0, w: 200.0, h: 50.0 }));
    assert_eq!(child.clip_radius, 12.0);
    assert_eq!(find(&res, 1).clip_radius, 0.0);
}

#[test]
fn scroll_container_shifts_children_and_sets_clip() {
    let mut scroller = view(
        1,
        styled(&[("overflow", "scroll"), ("height", "100px"), ("gap", "10px")]),
        vec![
            view(2, styled(&[("height", "60px")]), vec![]),
            view(3, styled(&[("height", "60px")]), vec![]),
            view(4, styled(&[("height", "60px")]), vec![]),
        ],
    );
    scroller.scroll_y = 40.0;
    let res = layout(&LayoutTree { root: scroller }, 200.0, 100.0);
    assert_eq!(find(&res, 1).content_height, 200.0);
    assert_eq!((find(&res, 2).rect.y, find(&res, 3).rect.y), (-40.0, 30.0));
    assert_eq!(find(&res, 3).clip, Some(Rect { x: 0.0, y: 0.0, w: 200.0, h: 100.0 }));
}

#[test]
fn enforces_min_and_max_dimensions_in_px_and_percent() {
    let root = view(
        1,
        styled(&[("padding", "10px"), ("gap", "8px")]),
        vec![
            view(2, styled(&[("max-width", "50%"), ("height", "20px")]), vec![]),
            view(3, styled(&[("width", "40px"), ("min-width", "120px"), ("height", "20px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 300.0, 200.0);
    assert_eq!(find(&res, 2).rect.w, 140.0);
    assert_eq!(find(&res, 3).rect.w, 120.0);
}

#[test]
fn flex_wrap_wraps_row_items_onto_multiple_lines() {
    let root = view(
        1,
        styled(&[("flex-direction", "row"), ("flex-wrap", "wrap"), ("gap", "10px")]),
        vec![
            view(2, styled(&[("width", "90px"), ("height", "24px")]), vec![]),
            view(3, styled(&[("width", "90px"), ("height", "24px")]), vec![]),
            view(4, styled(&[("width", "90px"), ("height", "24px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 200.0, 200.0);
    assert_eq!((find(&res, 2).rect.x, find(&res, 2).rect.y), (0.0, 0.0));
    assert_eq!((find(&res, 3).rect.x, find(&res, 3).rect.y), (100.0, 0.0));
    assert_eq!((find(&res, 4).rect.x, find(&res, 4).rect.y), (0.0, 34.0));
    assert_eq!(find(&res, 1).content_height, 200.0);
}

fn grid(columns: &str, rows: &str, gap: &str, children: Vec<LayoutNode>) -> LayoutNode {
    let mut style = Style::default();
    style.set("display", "grid").unwrap();
    if !columns.is_empty() {
        style.set("grid-template-columns", columns).unwrap();
    }
    if !rows.is_empty() {
        style.set("grid-template-rows", rows).unwrap();
    }
    if !gap.is_empty() {
        style.set("gap", gap).unwrap();
    }
    view(1, style, children)
}

#[test]
fn grid_2x2_with_fixed_columns_and_gap() {
    let root = grid(
        "120px 80px",
        "",
        "10px",
        vec![
            view(2, styled(&[("height", "30px")]), vec![]),
            view(3, styled(&[("height", "50px")]), vec![]),
            view(4, styled(&[("height", "20px")]), vec![]),
            view(5, styled(&[("height", "40px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 400.0, 300.0);
    assert_eq!(find(&res, 2).rect, Rect { x: 0.0, y: 0.0, w: 120.0, h: 30.0 });
    assert_eq!(find(&res, 3).rect, Rect { x: 130.0, y: 0.0, w: 80.0, h: 50.0 });
    assert_eq!(find(&res, 4).rect, Rect { x: 0.0, y: 60.0, w: 120.0, h: 20.0 });
    assert_eq!(find(&res, 5).rect, Rect { x: 130.0, y: 60.0, w: 80.0, h: 40.0 });
}

#[test]
fn grid_stretch_fills_cell_when_child_has_no_explicit_size() {
    let root = grid("100px", "60px", "", vec![view(2, Style::default(), vec![])]);
    let res = layout(&LayoutTree { root }, 200.0, 150.0);
    assert_eq!(find(&res, 2).rect, Rect { x: 0.0, y: 0.0, w: 100.0, h: 60.0 });
}

#[test]
fn grid_fr_tracks_split_remaining_space_proportionally() {
    let root = view(
        1,
        styled(&[("display", "grid"), ("grid-template-columns", "100px 1fr 2fr"), ("gap", "20px")]),
        vec![
            view(2, styled(&[("height", "10px")]), vec![]),
            view(3, styled(&[("height", "10px")]), vec![]),
            view(4, styled(&[("height", "10px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 400.0, 300.0);
    assert_eq!(find(&res, 2).rect.w, 100.0);
    assert_eq!(find(&res, 3).rect.x, 120.0);
    assert_eq!(find(&res, 3).rect.w, 260.0 / 3.0);
    assert_eq!(find(&res, 4).rect.x, 120.0 + 260.0 / 3.0 + 20.0);
    assert_eq!(find(&res, 4).rect.w, 520.0 / 3.0);
}

#[test]
fn grid_percent_tracks_and_auto_share_remaining_space() {
    let root = view(
        1,
        styled(&[("display", "grid"), ("grid-template-columns", "25% 50% auto"), ("padding", "10px")]),
        vec![
            view(2, styled(&[("height", "10px")]), vec![]),
            view(3, styled(&[("height", "10px")]), vec![]),
            view(4, styled(&[("height", "10px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 400.0, 300.0);
    assert_eq!(find(&res, 2).rect.x, 10.0);
    assert_eq!(find(&res, 2).rect.w, 95.0);
    assert_eq!(find(&res, 3).rect.x, 105.0);
    assert_eq!(find(&res, 3).rect.w, 190.0);
    assert_eq!(find(&res, 4).rect.x, 295.0);
    assert_eq!(find(&res, 4).rect.w, 95.0);
}

#[test]
fn grid_row_height_comes_from_tallest_child_and_auto_columns_share() {
    let root = view(
        1,
        styled(&[("display", "grid"), ("grid-template-columns", "auto auto"), ("gap", "10px")]),
        vec![
            view(2, styled(&[("height", "20px")]), vec![]),
            view(3, styled(&[("height", "40px")]), vec![]),
            view(4, styled(&[("height", "15px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 210.0, 300.0);
    assert_eq!(find(&res, 2).rect, Rect { x: 0.0, y: 0.0, w: 100.0, h: 20.0 });
    assert_eq!(find(&res, 3).rect, Rect { x: 110.0, y: 0.0, w: 100.0, h: 40.0 });
    assert_eq!(find(&res, 4).rect, Rect { x: 0.0, y: 50.0, w: 100.0, h: 15.0 });
}

#[test]
fn grid_wraps_children_row_major() {
    let root = view(
        1,
        styled(&[("display", "grid"), ("grid-template-columns", "50px 50px")]),
        vec![
            view(2, styled(&[("height", "10px")]), vec![]),
            view(3, styled(&[("height", "10px")]), vec![]),
            view(4, styled(&[("height", "10px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 200.0, 200.0);
    assert_eq!((find(&res, 2).rect.x, find(&res, 2).rect.y), (0.0, 0.0));
    assert_eq!((find(&res, 3).rect.x, find(&res, 3).rect.y), (50.0, 0.0));
    assert_eq!((find(&res, 4).rect.x, find(&res, 4).rect.y), (0.0, 10.0));
}

#[test]
fn grid_empty_columns_defaults_to_single_column() {
    let root = view(
        1,
        styled(&[("display", "grid"), ("gap", "5px")]),
        vec![view(2, styled(&[("height", "20px")]), vec![]), view(3, styled(&[("height", "30px")]), vec![])],
    );
    let res = layout(&LayoutTree { root }, 200.0, 200.0);
    assert_eq!(find(&res, 2).rect, Rect { x: 0.0, y: 0.0, w: 200.0, h: 20.0 });
    assert_eq!(find(&res, 3).rect, Rect { x: 0.0, y: 25.0, w: 200.0, h: 30.0 });
}

#[test]
fn grid_explicit_rows_and_span_columns() {
    let root = view(
        1,
        styled(&[
            ("display", "grid"),
            ("grid-template-columns", "100px 100px"),
            ("grid-template-rows", "50px 70px"),
            ("gap", "10px"),
        ]),
        vec![
            view(2, styled(&[("grid-column", "span 2"), ("height", "20px")]), vec![]),
            view(3, styled(&[("height", "20px")]), vec![]),
            view(4, styled(&[("height", "20px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 300.0, 300.0);
    assert_eq!(find(&res, 2).rect, Rect { x: 0.0, y: 0.0, w: 210.0, h: 20.0 });
    assert_eq!(find(&res, 3).rect, Rect { x: 0.0, y: 60.0, w: 100.0, h: 20.0 });
    assert_eq!(find(&res, 4).rect, Rect { x: 110.0, y: 60.0, w: 100.0, h: 20.0 });
}

#[test]
fn grid_alignment_centers_cell_content_when_align_is_not_stretch() {
    let root = view(
        1,
        styled(&[
            ("display", "grid"),
            ("grid-template-columns", "100px"),
            ("grid-template-rows", "60px"),
            ("align-items", "center"),
            ("justify-content", "center"),
        ]),
        vec![view(2, styled(&[("width", "40px"), ("height", "20px")]), vec![])],
    );
    let res = layout(&LayoutTree { root }, 200.0, 200.0);
    assert_eq!(find(&res, 2).rect, Rect { x: 30.0, y: 20.0, w: 40.0, h: 20.0 });
}

#[test]
fn grid_measure_reports_rows_plus_gaps_and_content_height_scrolls() {
    let root = view(
        1,
        styled(&[("display", "grid"), ("grid-template-columns", "100px 100px"), ("gap", "10px")]),
        vec![
            view(2, styled(&[("height", "30px")]), vec![]),
            view(3, styled(&[("height", "50px")]), vec![]),
            view(4, styled(&[("height", "40px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root: root.clone() }, 300.0, 100.0);
    assert_eq!(find(&res, 1).content_height, 100.0);
    let measured = measure(&root, 300.0, &mut MeasureCache::new());
    assert_eq!(measured, (210.0, 100.0));

    let mut scroller = grid(
        "100px",
        "",
        "10px",
        vec![
            view(2, styled(&[("height", "60px")]), vec![]),
            view(3, styled(&[("height", "60px")]), vec![]),
            view(4, styled(&[("height", "60px")]), vec![]),
        ],
    );
    scroller.style.set("overflow", "scroll").unwrap();
    scroller.style.set("height", "100px").unwrap();
    scroller.scroll_y = 40.0;
    let res = layout(&LayoutTree { root: scroller }, 200.0, 100.0);
    assert_eq!(find(&res, 1).content_height, 200.0);
    assert_eq!((find(&res, 2).rect.y, find(&res, 3).rect.y), (-40.0, 30.0));
    assert_eq!(find(&res, 3).clip, Some(Rect { x: 0.0, y: 0.0, w: 200.0, h: 100.0 }));
}

#[test]
fn grid_overlay_children_stay_overlay() {
    let root = grid(
        "50px 50px",
        "",
        "",
        vec![
            view(
                2,
                styled(&[
                    ("position", "absolute"),
                    ("top", "5px"),
                    ("left", "7px"),
                    ("width", "10px"),
                    ("height", "10px"),
                ]),
                vec![],
            ),
            view(3, styled(&[("height", "20px")]), vec![]),
        ],
    );
    let res = layout(&LayoutTree { root }, 200.0, 200.0);
    assert_eq!(find(&res, 3).rect, Rect { x: 0.0, y: 0.0, w: 50.0, h: 20.0 });
    assert_eq!(find(&res, 2).rect, Rect { x: 7.0, y: 5.0, w: 10.0, h: 10.0 });
    assert_eq!(res.flat.last().unwrap().id, 2);
}
