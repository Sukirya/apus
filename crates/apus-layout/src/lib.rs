use std::collections::HashMap;
use std::sync::Arc;

use apus_style::{
    AlignItems, Dimension, Display, FlexDirection, FlexWrap, JustifyContent, Overflow, Position,
    Style,
};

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
    pub id: u32,
    pub kind: LayoutKind,
    pub style: Style,
    pub text: Option<Arc<str>>,
    pub scroll_y: f32,
    pub children: Vec<LayoutNode>,
}

#[derive(Clone, Debug)]
pub struct LayoutTree {
    pub root: LayoutNode,
}

#[derive(Clone, Debug)]
pub struct LayoutBox {
    pub id: u32,
    pub kind: LayoutKind,
    pub rect: Rect,
    pub content_height: f32,
    pub clip: Option<Rect>,
    pub style: Style,
    pub text: Option<Arc<str>>,
    pub children: Vec<LayoutBox>,
}

#[derive(Clone, Debug)]
pub struct FlatNode {
    pub id: u32,
    pub kind: LayoutKind,
    pub rect: Rect,
    pub content_height: f32,
    pub clip: Option<Rect>,
    pub style: Style,
    pub text: Option<Arc<str>>,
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
                id: b.id,
                kind: b.kind,
                rect: b.rect,
                content_height: b.content_height,
                clip: b.clip,
                style: b.style.clone(),
                text: b.text.clone(),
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

type MeasureCache = HashMap<(usize, u32), (f32, f32)>;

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
    let mut cache = MeasureCache::new();
    let root = arrange(&tree.root, 0.0, 0.0, w, h, None, &mut cache);
    let flat = LayoutResult::flatten(&root);
    LayoutResult { root, flat }
}

fn resolve_dim(dim: Option<Dimension>, parent: f32) -> Option<f32> {
    match dim? {
        Dimension::Px(v) => Some(v),
        Dimension::Percent(p) => Some((parent * p * 0.01).max(0.0)),
        Dimension::Auto => None,
    }
}

fn clamp_axis(val: f32, min: Option<Dimension>, max: Option<Dimension>, parent: f32) -> f32 {
    let mut v = val;
    if let Some(hi) = resolve_dim(max, parent) {
        v = v.min(hi);
    }
    if let Some(lo) = resolve_dim(min, parent) {
        v = v.max(lo);
    }
    v.max(0.0)
}

fn measure(node: &LayoutNode, avail_w: f32, cache: &mut MeasureCache) -> (f32, f32) {
    let style = &node.style;
    if style.display == Display::None {
        return (0.0, 0.0);
    }
    let key = (node as *const LayoutNode as usize, (avail_w.max(0.0) * 4.0).round() as u32);
    if let Some(&hit) = cache.get(&key) {
        return hit;
    }
    let pad = style.padding;
    let max_w_cap = resolve_dim(style.max_width, avail_w)
        .map(|m| m.min(avail_w))
        .unwrap_or(avail_w);
    let result = match node.kind {
        LayoutKind::Text => {
            let text = node.text.as_deref().unwrap_or("");
            let fs = font_size(style);
            let font_style = apus_text::FontStyle {
                family: match style.font_family {
                    apus_style::FontFamily::SansSerif => apus_text::FontFamily::SansSerif,
                    apus_style::FontFamily::Monospace => apus_text::FontFamily::Monospace,
                },
                weight: match style.font_weight {
                    apus_style::FontWeight::Normal => apus_text::FontWeight::Normal,
                    apus_style::FontWeight::Bold => apus_text::FontWeight::Bold,
                },
            };
            let explicit_w = resolve_dim(style.width, avail_w);
            let target_w = explicit_w
                .map(|w| clamp_axis(w, style.min_width, style.max_width, avail_w))
                .unwrap_or(max_w_cap);
            let inner_w = (target_w - pad.horizontal()).max(0.0);
            let (measured_w, content_h) =
                apus_text::measure_text_styled(text, fs, Some(inner_w), font_style);
            let content_w = if explicit_w.is_some() {
                inner_w
            } else {
                measured_w.min(inner_w)
            };
            let w = clamp_axis(
                explicit_w.unwrap_or(content_w + pad.horizontal()),
                style.min_width,
                style.max_width,
                avail_w,
            );
            let h = clamp_axis(
                style
                    .height
                    .and_then(|d| d.px())
                    .unwrap_or(content_h + pad.vertical()),
                style.min_height,
                style.max_height,
                0.0,
            );
            (w, h)
        }
        LayoutKind::View => {
            let explicit_w = resolve_dim(style.width, avail_w);
            let explicit_h = style.height.and_then(|d| d.px());
            let target_w = explicit_w
                .map(|w| clamp_axis(w, style.min_width, style.max_width, avail_w))
                .unwrap_or(max_w_cap);
            let inner_avail = (target_w - pad.horizontal()).max(0.0);
            let visible: Vec<(&LayoutNode, (f32, f32))> = node
                .children
                .iter()
                .filter(|c| c.style.display != Display::None && c.style.position != Position::Absolute)
                .map(|c| {
                    let avail = (inner_avail - c.style.margin.horizontal()).max(0.0);
                    (c, measure(c, avail, cache))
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
                FlexDirection::Row if style.flex_wrap == FlexWrap::Wrap => {
                    let mut line_w = 0.0f32;
                    let mut line_h = 0.0f32;
                    let mut max_line_w = 0.0f32;
                    let mut sum_h = 0.0f32;
                    let mut line_count = 0usize;
                    for (c, (cw, ch)) in &visible {
                        let iw = cw + c.style.margin.horizontal();
                        let ih = ch + c.style.margin.vertical();
                        let next_w = if line_w == 0.0 { iw } else { line_w + style.gap + iw };
                        if line_w > 0.0 && next_w > inner_avail {
                            max_line_w = max_line_w.max(line_w);
                            sum_h += line_h;
                            line_count += 1;
                            line_w = iw;
                            line_h = ih;
                        } else {
                            line_w = next_w;
                            line_h = line_h.max(ih);
                        }
                    }
                    if line_w > 0.0 || line_h > 0.0 {
                        max_line_w = max_line_w.max(line_w);
                        sum_h += line_h;
                        line_count += 1;
                    }
                    let row_gaps = if line_count > 1 {
                        style.gap * (line_count - 1) as f32
                    } else {
                        0.0
                    };
                    (max_line_w, sum_h + row_gaps)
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
            let w = clamp_axis(
                explicit_w.unwrap_or((content_w + pad.horizontal()).min(avail_w)),
                style.min_width,
                style.max_width,
                avail_w,
            );
            let h = clamp_axis(
                explicit_h.unwrap_or(content_h + pad.vertical()),
                style.min_height,
                style.max_height,
                0.0,
            );
            (w, h)
        }
    };
    cache.insert(key, result);
    result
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
    cache: &mut MeasureCache,
) -> LayoutBox {
    let style = &node.style;
    let pad = style.padding;
    let rect = Rect { x, y, w, h };
    let mut out = LayoutBox {
        id: node.id,
        kind: node.kind,
        rect,
        content_height: h,
        clip: parent_clip,
        style: style.clone(),
        text: node.text.clone(),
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
            resolve_dim(cs.width, inner_w)
        } else {
            resolve_dim(cs.height, inner_h)
        };
        let avail_w = (inner_w - cs.margin.horizontal()).max(0.0);
        let (natural_w, natural_h) = measure(child, avail_w, cache);
        let natural_cross = if column { natural_w } else { natural_h };
        let raw_cross = match explicit_cross {
            Some(v) => v,
            None if style.align_items == AlignItems::Stretch => {
                (avail_cross - margin_cross).max(0.0)
            }
            None => natural_cross,
        };
        let cross = if column {
            clamp_axis(raw_cross, cs.min_width, cs.max_width, inner_w)
        } else {
            clamp_axis(raw_cross, cs.min_height, cs.max_height, inner_h)
        };
        let explicit_main = if column {
            resolve_dim(cs.height, inner_h)
        } else {
            resolve_dim(cs.width, inner_w)
        };
        let raw_main = match explicit_main {
            Some(v) => v,
            None => {
                if column {
                    if (cross - avail_w).abs() < 0.25 {
                        natural_h
                    } else {
                        measure(child, cross.max(0.0), cache).1
                    }
                } else {
                    natural_w
                }
            }
        };
        let main = if column {
            clamp_axis(raw_main, cs.min_height, cs.max_height, inner_h)
        } else {
            clamp_axis(raw_main, cs.min_width, cs.max_width, inner_w)
        };
        items.push((child, cross, main, margin_cross, margin_main));
    }

    if !column && style.flex_wrap == FlexWrap::Wrap {
        let mut lines: Vec<(Vec<usize>, f32, f32)> = Vec::new();
        let mut cur_line: Vec<usize> = Vec::new();
        let mut line_w = 0.0f32;
        let mut line_h = 0.0f32;
        for (idx, (child, cross, main, margin_cross, margin_main)) in items.iter().enumerate() {
            let item_w = *main + *margin_main;
            let item_h = *cross + *margin_cross;
            let next_w = if cur_line.is_empty() {
                item_w
            } else {
                line_w + style.gap + item_w
            };
            if !cur_line.is_empty() && next_w > inner_w {
                lines.push((std::mem::take(&mut cur_line), line_w, line_h));
                line_w = item_w;
                line_h = item_h;
            } else {
                line_w = next_w;
                line_h = line_h.max(item_h);
            }
            cur_line.push(idx);
            let _ = child;
        }
        if !cur_line.is_empty() {
            lines.push((cur_line, line_w, line_h));
        }
        let mut cy = inner_y;
        for (line_indices, lw, lh) in &lines {
            let mut cx = inner_x + justify_offset(style.justify_content, (inner_w - *lw).max(0.0));
            for &idx in line_indices {
                let (child, cross, main, margin_cross, margin_main) = &items[idx];
                let my = child.style.margin.top;
                let mx = child.style.margin.left;
                let cross_pos = cy + align_offset(style.align_items, (*lh - (*cross + *margin_cross)).max(0.0)) + my;
                out.children.push(arrange(child, cx + mx, cross_pos, *main, *cross, child_clip, cache));
                cx += *main + *margin_main + style.gap;
            }
            cy += *lh + style.gap;
        }
        let total_h = if lines.is_empty() {
            pad.vertical()
        } else {
            (cy - style.gap - inner_y) + pad.vertical()
        };
        out.content_height = total_h.max(h);
    } else {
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
                    let grown = it.2 + free * it.0.style.flex_grow / grow_sum;
                    it.2 = if column {
                        clamp_axis(grown, it.0.style.min_height, it.0.style.max_height, inner_h)
                    } else {
                        clamp_axis(grown, it.0.style.min_width, it.0.style.max_width, inner_w)
                    };
                }
            }
        } else if free < 0.0 && !(scrollable && column) {
            let shrink_sum: f32 = items.iter().map(|it| it.0.style.flex_shrink).sum();
            if shrink_sum > 0.0 {
                for it in items.iter_mut() {
                    let delta = -free * it.0.style.flex_shrink / shrink_sum;
                    let shrunk = (it.2 - delta).max(0.0);
                    it.2 = if column {
                        clamp_axis(shrunk, it.0.style.min_height, it.0.style.max_height, inner_h)
                    } else {
                        clamp_axis(shrunk, it.0.style.min_width, it.0.style.max_width, inner_w)
                    };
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
            out.children.push(arrange(child, cx, cy, cw, ch, child_clip, cache));
            cursor +=
                margin_main_start + *main + (*margin_main - margin_main_start) + style.gap + extra_gap;
        }
    }

    for overlay in overlays {
        let cs = &overlay.style;
        let (nat_w, nat_h) = measure(overlay, w, cache);
        let ow = match (cs.width.and_then(|d| d.px()), cs.left, cs.right) {
            (Some(ew), _, _) => ew,
            (None, Some(l), Some(r)) => (w - l - r).max(0.0),
            _ => nat_w,
        };
        let oh = match (cs.height.and_then(|d| d.px()), cs.top, cs.bottom) {
            (Some(eh), _, _) => eh,
            (None, Some(t), Some(b)) => (h - t - b).max(0.0),
            _ => {
                if (ow - w).abs() < 0.25 {
                    nat_h
                } else {
                    measure(overlay, ow.max(0.0), cache).1
                }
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
        out.children.push(arrange(overlay, ox, oy, ow, oh, child_clip, cache));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(id: u32, style: Style, children: Vec<LayoutNode>) -> LayoutNode {
        LayoutNode {
            id,
            kind: LayoutKind::View,
            style,
            text: None,
            scroll_y: 0.0,
            children,
        }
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
                view(2, styled(&[("position", "absolute"), ("top", "20px"), ("right", "15px"), ("width", "100px"), ("height", "50px")]), vec![]),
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
}
