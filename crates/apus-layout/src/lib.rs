use apus_style::{AlignItems, Display, FlexDirection, JustifyContent, Overflow, Position, Style};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn intersect(&self, other: Rect) -> Rect {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        Rect {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0.0),
            h: (y1 - y0).max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutKind {
    View,
    Text,
}

#[derive(Clone, Debug)]
pub struct LayoutNode {
    pub id: String,
    pub kind: LayoutKind,
    pub style: Style,
    pub text: Option<String>,
    pub scroll_y: f32,
    pub children: Vec<LayoutNode>,
}

#[derive(Clone, Debug)]
pub struct LayoutTree {
    pub root: LayoutNode,
}

#[derive(Clone, Debug)]
pub struct LayoutBox {
    pub id: String,
    pub kind: LayoutKind,
    pub rect: Rect,
    pub content_height: f32,
    pub clip: Option<Rect>,
    pub style: Style,
    pub text: Option<String>,
    pub lines: Vec<String>,
    pub children: Vec<LayoutBox>,
}

#[derive(Clone, Debug)]
pub struct FlatNode {
    pub id: String,
    pub kind: LayoutKind,
    pub rect: Rect,
    pub content_height: f32,
    pub clip: Option<Rect>,
    pub style: Style,
    pub text: Option<String>,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LayoutResult {
    pub root: LayoutBox,
    pub flat: Vec<FlatNode>,
}

impl LayoutResult {
    fn flatten(root: &LayoutBox) -> Vec<FlatNode> {
        fn walk(b: &LayoutBox, out: &mut Vec<FlatNode>) {
            out.push(FlatNode {
                id: b.id.clone(),
                kind: b.kind,
                rect: b.rect,
                content_height: b.content_height,
                clip: b.clip,
                style: b.style.clone(),
                text: b.text.clone(),
                lines: b.lines.clone(),
            });
            for c in &b.children {
                walk(c, out);
            }
        }
        let mut out = Vec::new();
        walk(root, &mut out);
        out
    }
}

pub const DEFAULT_FONT_SIZE: f32 = 14.0;

fn font_size(style: &Style) -> f32 {
    style.font_size.unwrap_or(DEFAULT_FONT_SIZE)
}

pub fn layout(tree: &LayoutTree, viewport_w: f32, viewport_h: f32) -> LayoutResult {
    let root_style = &tree.root.style;
    let w = root_style
        .width
        .and_then(|d| d.px())
        .unwrap_or(viewport_w)
        .max(0.0);
    let h = root_style
        .height
        .and_then(|d| d.px())
        .unwrap_or(viewport_h)
        .max(0.0);
    let root = arrange(&tree.root, 0.0, 0.0, w, h, None);
    let flat = LayoutResult::flatten(&root);
    LayoutResult { root, flat }
}

fn measure(node: &LayoutNode, avail_w: f32) -> (f32, f32) {
    let style = &node.style;
    if style.display == Display::None {
        return (0.0, 0.0);
    }
    let pad = style.padding;
    match node.kind {
        LayoutKind::Text => {
            let text = node.text.as_deref().unwrap_or("");
            let fs = font_size(style);
            let explicit_w = style.width.and_then(|d| d.px());
            let inner_w = (explicit_w.unwrap_or(avail_w) - pad.horizontal()).max(0.0);
            let lines = apus_text::wrap_text(text, fs, Some(inner_w));
            let max_line_w = lines
                .iter()
                .map(|l| apus_text::estimate_width(l, fs))
                .fold(0.0f32, f32::max);
            let content_w = if explicit_w.is_some() {
                inner_w
            } else {
                max_line_w.min(inner_w)
            };
            let content_h = apus_text::block_height(lines.len(), fs);
            let w = explicit_w.unwrap_or(content_w + pad.horizontal());
            let h = style
                .height
                .and_then(|d| d.px())
                .unwrap_or(content_h + pad.vertical());
            (w, h)
        }
        LayoutKind::View => {
            let explicit_w = style.width.and_then(|d| d.px());
            let explicit_h = style.height.and_then(|d| d.px());
            let inner_avail = (explicit_w.unwrap_or(avail_w) - pad.horizontal()).max(0.0);
            let visible: Vec<(&LayoutNode, (f32, f32))> = node
                .children
                .iter()
                .filter(|c| c.style.display != Display::None && c.style.position != Position::Absolute)
                .map(|c| {
                    let avail = (inner_avail - c.style.margin.horizontal()).max(0.0);
                    (c, measure(c, avail))
                })
                .collect();
            let n = visible.len();
            let total_gap = if n > 1 {
                style.gap * (n - 1) as f32
            } else {
                0.0
            };
            let (content_w, content_h) = match style.flex_direction {
                FlexDirection::Column => {
                    let max_w = visible
                        .iter()
                        .map(|(c, (w, _))| w + c.style.margin.horizontal())
                        .fold(0.0f32, f32::max);
                    let sum_h: f32 = visible
                        .iter()
                        .map(|(c, (_, h))| h + c.style.margin.vertical())
                        .sum();
                    (max_w, sum_h + total_gap)
                }
                FlexDirection::Row => {
                    let sum_w: f32 = visible
                        .iter()
                        .map(|(c, (w, _))| w + c.style.margin.horizontal())
                        .sum();
                    let max_h = visible
                        .iter()
                        .map(|(c, (_, h))| h + c.style.margin.vertical())
                        .fold(0.0f32, f32::max);
                    (sum_w + total_gap, max_h)
                }
            };
            let w = explicit_w.unwrap_or((content_w + pad.horizontal()).min(avail_w));
            let h = explicit_h.unwrap_or(content_h + pad.vertical());
            (w, h)
        }
    }
}

fn align_offset(align: AlignItems, free: f32) -> f32 {
    match align {
        AlignItems::Center => free / 2.0,
        AlignItems::End => free,
        AlignItems::Start | AlignItems::Stretch => 0.0,
    }
}

fn justify_offset(justify: JustifyContent, free: f32) -> f32 {
    match justify {
        JustifyContent::Center => free / 2.0,
        JustifyContent::End => free,
        JustifyContent::Start | JustifyContent::SpaceBetween => 0.0,
    }
}

fn arrange(
    node: &LayoutNode,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    parent_clip: Option<Rect>,
) -> LayoutBox {
    let style = &node.style;
    let pad = style.padding;
    let rect = Rect { x, y, w, h };
    let mut out = LayoutBox {
        id: node.id.clone(),
        kind: node.kind,
        rect,
        content_height: h,
        clip: parent_clip,
        style: style.clone(),
        text: node.text.clone(),
        lines: Vec::new(),
        children: Vec::new(),
    };
    if style.display == Display::None {
        out.rect = Rect {
            x,
            y,
            w: 0.0,
            h: 0.0,
        };
        out.content_height = 0.0;
        return out;
    }
    if node.kind == LayoutKind::Text {
        let text = node.text.as_deref().unwrap_or("");
        let fs = font_size(style);
        let inner_w = (w - pad.horizontal()).max(0.0);
        out.lines = apus_text::wrap_text(text, fs, Some(inner_w));
        return out;
    }

    let child_clip = match style.overflow {
        Overflow::Visible => parent_clip,
        Overflow::Hidden | Overflow::Scroll => Some(match parent_clip {
            Some(pc) => pc.intersect(rect),
            None => rect,
        }),
    };

    let inner_x = x + pad.left;
    let inner_y = y + pad.top;
    let inner_w = (w - pad.horizontal()).max(0.0);
    let inner_h = (h - pad.vertical()).max(0.0);
    let column = style.flex_direction == FlexDirection::Column;
    let scrollable = style.overflow == Overflow::Scroll;

    let mut items: Vec<(&LayoutNode, f32, f32, f32, f32)> = Vec::new();
    let mut overlays: Vec<&LayoutNode> = Vec::new();
    for child in &node.children {
        let cs = &child.style;
        if cs.display == Display::None {
            continue;
        }
        if cs.position == Position::Absolute {
            overlays.push(child);
            continue;
        }
        let (avail_cross, margin_cross, margin_main) = if column {
            (inner_w, cs.margin.horizontal(), cs.margin.vertical())
        } else {
            (inner_h, cs.margin.vertical(), cs.margin.horizontal())
        };
        let explicit_cross = if column {
            cs.width.and_then(|d| d.px())
        } else {
            cs.height.and_then(|d| d.px())
        };
        let avail_w = (inner_w - cs.margin.horizontal()).max(0.0);
        let (natural_w, natural_h) = measure(child, avail_w);
        let natural_cross = if column { natural_w } else { natural_h };
        let cross = match explicit_cross {
            Some(v) => v,
            None if style.align_items == AlignItems::Stretch => {
                (avail_cross - margin_cross).max(0.0)
            }
            None => natural_cross,
        };
        let explicit_main = if column {
            cs.height.and_then(|d| d.px())
        } else {
            cs.width.and_then(|d| d.px())
        };
        let main = match explicit_main {
            Some(v) => v,
            None => {
                if column {
                    let (_, mh) = measure(child, cross.max(0.0));
                    mh
                } else {
                    natural_w
                }
            }
        };
        items.push((child, cross, main, margin_cross, margin_main));
    }

    let n = items.len();
    let total_gap = if n > 1 {
        style.gap * (n - 1) as f32
    } else {
        0.0
    };
    let margin_sum: f32 = items.iter().map(|it| it.4).sum();
    let main_sum: f32 = items.iter().map(|it| it.2).sum::<f32>() + margin_sum + total_gap;
    if column {
        out.content_height = (main_sum + pad.vertical()).max(h);
    }

    let inner_main = if column { inner_h } else { inner_w };
    let free = inner_main - main_sum;
    if free > 0.0 {
        let grow_sum: f32 = items.iter().map(|it| it.0.style.flex_grow).sum();
        if grow_sum > 0.0 {
            for it in items.iter_mut() {
                it.2 += free * it.0.style.flex_grow / grow_sum;
            }
        }
    } else if free < 0.0 && !(scrollable && column) {
        let shrink_sum: f32 = items.iter().map(|it| it.0.style.flex_shrink).sum();
        if shrink_sum > 0.0 {
            for it in items.iter_mut() {
                let delta = -free * it.0.style.flex_shrink / shrink_sum;
                it.2 = (it.2 - delta).max(0.0);
            }
        }
    }

    let final_main_sum: f32 = items.iter().map(|it| it.2).sum::<f32>() + margin_sum + total_gap;
    let remaining = inner_main - final_main_sum;
    let start = if scrollable && column {
        0.0
    } else {
        justify_offset(style.justify_content, remaining)
    };
    let extra_gap = match style.justify_content {
        JustifyContent::SpaceBetween if n > 1 && remaining > 0.0 && !(scrollable && column) => {
            remaining / (n - 1) as f32
        }
        _ => 0.0,
    };

    let scroll_offset = if scrollable { node.scroll_y.max(0.0) } else { 0.0 };
    let main_origin = if column {
        inner_y - scroll_offset
    } else {
        inner_x
    };
    let cross_origin = if column { inner_x } else { inner_y };
    let inner_cross = if column { inner_w } else { inner_h };
    let mut cursor = main_origin + start;
    for (child, cross, main, margin_cross, margin_main) in &items {
        let margin_cross_start = if column {
            child.style.margin.left
        } else {
            child.style.margin.top
        };
        let margin_main_start = if column {
            child.style.margin.top
        } else {
            child.style.margin.left
        };
        let cross_free = inner_cross - (*cross + *margin_cross);
        let cross_pos =
            cross_origin + align_offset(style.align_items, cross_free) + margin_cross_start;
        let main_pos = cursor + margin_main_start;
        let (cx, cy, cw, ch) = if column {
            (cross_pos, main_pos, *cross, *main)
        } else {
            (main_pos, cross_pos, *main, *cross)
        };
        out.children.push(arrange(child, cx, cy, cw, ch, child_clip));
        cursor +=
            margin_main_start + *main + (*margin_main - margin_main_start) + style.gap + extra_gap;
    }

    for overlay in overlays {
        let cs = &overlay.style;
        let (nat_w, _) = measure(overlay, w);
        let ow = match (cs.width.and_then(|d| d.px()), cs.left, cs.right) {
            (Some(ew), _, _) => ew,
            (None, Some(l), Some(r)) => (w - l - r).max(0.0),
            _ => nat_w,
        };
        let oh = match (cs.height.and_then(|d| d.px()), cs.top, cs.bottom) {
            (Some(eh), _, _) => eh,
            (None, Some(t), Some(b)) => (h - t - b).max(0.0),
            _ => {
                let (_, mh) = measure(overlay, ow.max(0.0));
                mh
            }
        };
        let ox = match (cs.left, cs.right) {
            (Some(l), _) => x + l,
            (None, Some(r)) => x + w - r - ow,
            (None, None) => x,
        };
        let oy = match (cs.top, cs.bottom) {
            (Some(t), _) => y + t,
            (None, Some(b)) => y + h - b - oh,
            (None, None) => y,
        };
        out.children.push(arrange(overlay, ox, oy, ow, oh, child_clip));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(id: &str, style: Style, children: Vec<LayoutNode>) -> LayoutNode {
        LayoutNode {
            id: id.into(),
            kind: LayoutKind::View,
            style,
            text: None,
            scroll_y: 0.0,
            children,
        }
    }

    fn text(id: &str, content: &str, style: Style) -> LayoutNode {
        LayoutNode {
            id: id.into(),
            kind: LayoutKind::Text,
            style,
            text: Some(content.into()),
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

    fn find<'a>(res: &'a LayoutResult, id: &str) -> &'a FlatNode {
        res.flat.iter().find(|n| n.id == id).unwrap()
    }

    #[test]
    fn column_layout_with_centering_and_gap() {
        let root = view(
            "root",
            styled(&[
                ("padding", "20px"),
                ("gap", "12px"),
                ("align-items", "center"),
            ]),
            vec![view(
                "card",
                styled(&[("padding", "16px"), ("gap", "8px"), ("width", "300px")]),
                vec![
                    text("title", "Apus", styled(&[("font-size", "24px")])),
                    text(
                        "msg",
                        "Hello from the headless renderer",
                        styled(&[("font-size", "16px")]),
                    ),
                ],
            )],
        );
        let res = layout(&LayoutTree { root }, 400.0, 300.0);
        assert_eq!(
            find(&res, "root").rect,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 400.0,
                h: 300.0
            }
        );

        let card = find(&res, "card");
        assert_eq!(card.rect.x, 50.0);
        assert_eq!(card.rect.w, 300.0);
        assert_eq!(card.rect.y, 20.0);

        let title = find(&res, "title");
        let msg = find(&res, "msg");
        assert_eq!(title.rect.x, 66.0);
        assert_eq!(title.rect.w, 268.0);
        assert_eq!(title.rect.h, 24.0);
        assert_eq!(msg.rect.h, 48.0);
        assert_eq!(msg.lines, vec!["Hello from the", "headless", "renderer"]);
        assert_eq!(msg.rect.y, title.rect.bottom() + 8.0);
        assert_eq!(card.rect.h, 112.0);
    }

    #[test]
    fn row_layout_and_flex_grow() {
        let root = view(
            "root",
            styled(&[
                ("flex-direction", "row"),
                ("padding", "10px"),
                ("gap", "10px"),
                ("align-items", "center"),
            ]),
            vec![
                view(
                    "a",
                    styled(&[("width", "100px"), ("height", "40px")]),
                    vec![],
                ),
                view(
                    "b",
                    styled(&[("height", "20px"), ("flex-grow", "1")]),
                    vec![],
                ),
            ],
        );
        let res = layout(&LayoutTree { root }, 300.0, 100.0);
        let a = find(&res, "a");
        let b = find(&res, "b");
        assert_eq!(
            a.rect,
            Rect {
                x: 10.0,
                y: 30.0,
                w: 100.0,
                h: 40.0
            }
        );
        assert_eq!(b.rect.x, 120.0);
        assert_eq!(b.rect.w, 170.0);
        assert_eq!(b.rect.y, 40.0);
        assert_eq!(b.rect.h, 20.0);
    }

    #[test]
    fn padding_edges_shorthand() {
        let mut s = Style::default();
        s.set("padding", "3px 5px").unwrap();
        assert_eq!(s.padding.horizontal(), 10.0);
        assert_eq!(s.padding.vertical(), 6.0);
    }

    #[test]
    fn overlay_positions_above_flow_without_affecting_siblings() {
        let root = view(
            "root",
            styled(&[("padding", "10px"), ("gap", "10px")]),
            vec![
                view(
                    "modal",
                    styled(&[
                        ("position", "absolute"),
                        ("top", "20px"),
                        ("right", "15px"),
                        ("width", "100px"),
                        ("height", "50px"),
                    ]),
                    vec![],
                ),
                view("a", styled(&[("height", "30px")]), vec![]),
                view("b", styled(&[("height", "30px")]), vec![]),
            ],
        );
        let res = layout(&LayoutTree { root }, 300.0, 200.0);
        assert_eq!(find(&res, "a").rect.y, 10.0);
        assert_eq!(find(&res, "b").rect.y, 50.0);
        assert_eq!(
            find(&res, "modal").rect,
            Rect {
                x: 185.0,
                y: 20.0,
                w: 100.0,
                h: 50.0,
            }
        );
        assert_eq!(res.flat.last().unwrap().id, "modal");
    }

    #[test]
    fn scroll_container_shifts_children_and_sets_clip() {
        let mut scroller = view(
            "scroll",
            styled(&[("overflow", "scroll"), ("height", "100px"), ("gap", "10px")]),
            vec![
                view("i1", styled(&[("height", "60px")]), vec![]),
                view("i2", styled(&[("height", "60px")]), vec![]),
                view("i3", styled(&[("height", "60px")]), vec![]),
            ],
        );
        scroller.scroll_y = 40.0;
        let res = layout(&LayoutTree { root: scroller }, 200.0, 100.0);
        let s = find(&res, "scroll");
        assert_eq!(s.content_height, 200.0);
        let i1 = find(&res, "i1");
        let i2 = find(&res, "i2");
        assert_eq!(i1.rect.y, -40.0);
        assert_eq!(i2.rect.y, 30.0);
        assert_eq!(
            i2.clip,
            Some(Rect {
                x: 0.0,
                y: 0.0,
                w: 200.0,
                h: 100.0,
            })
        );
    }
}
