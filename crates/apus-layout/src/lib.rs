#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::Arc;

use apus_style::{
    AlignItems, Dimension, Display, FlexDirection, FlexWrap, GridTrack, JustifyContent, Overflow, Position, Style,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug)]
struct ClipBounds {
    rect: Rect,
    radius: f32,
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
        Rect { x: x0, y: y0, w: (x1 - x0).max(0.0), h: (y1 - y0).max(0.0) }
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
    pub clip_radius: f32,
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
    pub clip_radius: f32,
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
                clip_radius: b.clip_radius,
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

fn px_or(dim: Option<Dimension>, fallback: f32) -> f32 {
    dim.and_then(Dimension::px).unwrap_or(fallback)
}

fn gap_sum(count: usize, gap: f32) -> f32 {
    if count > 1 {
        gap * (count - 1) as f32
    } else {
        0.0
    }
}

type MeasureCache = HashMap<(usize, u32), (f32, f32)>;

pub fn layout(tree: &LayoutTree, viewport_w: f32, viewport_h: f32) -> LayoutResult {
    let root_style = &tree.root.style;
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: px_or(root_style.width, viewport_w).max(0.0),
        h: px_or(root_style.height, viewport_h).max(0.0),
    };
    let mut cache = MeasureCache::new();
    let root = arrange(&tree.root, rect, None, &mut cache);
    let flat = LayoutResult::flatten(&root);
    LayoutResult { root, flat }
}

fn resolve_track_sizes(
    tracks: &[GridTrack],
    count: usize,
    total: Option<f32>,
    content: Option<&[f32]>,
    gap: f32,
    weight: impl Fn(GridTrack) -> f32,
) -> Vec<f32> {
    let mut tracks = tracks.to_vec();
    tracks.resize(count, GridTrack::Auto);
    let mut sizes: Vec<f32> = tracks
        .iter()
        .enumerate()
        .map(|(i, &track)| {
            let content = content.map_or(0.0, |heights| heights[i]);
            match track {
                GridTrack::Px(v) => v,
                GridTrack::Percent(p) => total.map_or(content, |t| t * p * 0.01),
                GridTrack::Auto | GridTrack::Fr(_) => content,
            }
        })
        .collect();
    if let Some(total) = total {
        let free = (total - sizes.iter().sum::<f32>() - gap_sum(count, gap)).max(0.0);
        distribute_fraction(&mut sizes, &tracks, weight, free);
    }
    sizes.into_iter().map(|size| size.max(0.0)).collect()
}

fn track_offsets(sizes: &[f32], gap: f32) -> Vec<f32> {
    let mut offsets = Vec::with_capacity(sizes.len());
    let mut cursor = 0.0f32;
    for (i, size) in sizes.iter().enumerate() {
        if i > 0 {
            cursor += gap;
        }
        offsets.push(cursor);
        cursor += size;
    }
    offsets
}

fn span_extent(sizes: &[f32], start: usize, span: usize, gap: f32) -> f32 {
    let end = (start + span).min(sizes.len());
    if start >= end {
        return 0.0;
    }
    sizes[start..end].iter().sum::<f32>() + gap_sum(end - start, gap)
}

fn distribute_fraction(sizes: &mut [f32], tracks: &[GridTrack], weight: impl Fn(GridTrack) -> f32, free: f32) {
    let total: f32 = tracks.iter().map(|&track| weight(track)).sum();
    if total > 0.0 {
        for (size, &track) in sizes.iter_mut().zip(tracks) {
            *size += free * weight(track) / total;
        }
    }
}

struct GridPlacement<'a> {
    child: &'a LayoutNode,
    col: usize,
    col_span: usize,
    row: usize,
    row_span: usize,
}

struct GridPlan<'a> {
    placements: Vec<GridPlacement<'a>>,
    measured: Vec<(f32, f32)>,
    col_sizes: Vec<f32>,
    row_sizes: Vec<f32>,
}

impl GridPlan<'_> {
    fn width(&self, gap: f32) -> f32 {
        span_extent(&self.col_sizes, 0, self.col_sizes.len(), gap)
    }

    fn height(&self, gap: f32) -> f32 {
        span_extent(&self.row_sizes, 0, self.row_sizes.len(), gap)
    }
}

fn cell_is_free(occupied: &[Vec<bool>], row: usize, col: usize, row_span: usize, col_span: usize) -> bool {
    occupied.iter().skip(row).take(row_span).all(|cells| !cells[col..col + col_span].iter().any(|&taken| taken))
}

fn mark_occupied(
    occupied: &mut Vec<Vec<bool>>,
    ncols: usize,
    row: usize,
    col: usize,
    row_span: usize,
    col_span: usize,
) {
    if occupied.len() < row + row_span {
        occupied.resize_with(row + row_span, || vec![false; ncols]);
    }
    for cells in &mut occupied[row..row + row_span] {
        cells[col..col + col_span].fill(true);
    }
}

fn place_grid<'a>(children: &[&'a LayoutNode], ncols: usize, max_rows: usize) -> (Vec<GridPlacement<'a>>, usize) {
    let mut occupied: Vec<Vec<bool>> = Vec::new();
    let mut placements = Vec::with_capacity(children.len());
    let mut cursor_row = 0usize;
    let mut cursor_col = 0usize;
    for &child in children {
        let col_span = (child.style.grid_column_span.max(1) as usize).min(ncols);
        let row_span = (child.style.grid_row_span.max(1) as usize).min(max_rows);
        let (mut row, mut col) = (cursor_row, cursor_col);
        loop {
            if col + col_span > ncols {
                row += 1;
                col = 0;
                continue;
            }
            if cell_is_free(&occupied, row, col, row_span, col_span) {
                break;
            }
            col += 1;
        }
        mark_occupied(&mut occupied, ncols, row, col, row_span, col_span);
        placements.push(GridPlacement { child, col, col_span, row, row_span });
        if col + col_span >= ncols {
            cursor_row = row + 1;
            cursor_col = 0;
        } else {
            cursor_row = row;
            cursor_col = col + col_span;
        }
    }
    (placements, occupied.len())
}

fn plan_grid<'a>(
    style: &Style,
    inner_w: f32,
    inner_h: Option<f32>,
    children: &[&'a LayoutNode],
    cache: &mut MeasureCache,
) -> GridPlan<'a> {
    let gap = style.gap;
    let ncols = style.grid_template_columns.len().max(1);
    let max_rows = children.len().max(style.grid_template_rows.len()).max(1);
    let (placements, placed_rows) = place_grid(children, ncols, max_rows);
    let row_count = placed_rows.max(style.grid_template_rows.len());
    let col_sizes =
        resolve_track_sizes(&style.grid_template_columns, ncols, Some(inner_w), None, gap, |track| match track {
            GridTrack::Fr(f) => f,
            GridTrack::Auto => 1.0,
            GridTrack::Px(_) | GridTrack::Percent(_) => 0.0,
        });
    let mut measured = Vec::with_capacity(placements.len());
    let mut content_heights = vec![0.0f32; row_count];
    let mut spanned: Vec<(&GridPlacement, f32)> = Vec::new();
    for p in &placements {
        let span_w = span_extent(&col_sizes, p.col, p.col_span, gap);
        let avail = (span_w - p.child.style.margin.horizontal()).max(0.0);
        let measurement = measure(p.child, avail, cache);
        measured.push(measurement);
        let outer_h = measurement.1 + p.child.style.margin.vertical();
        if p.row_span == 1 {
            content_heights[p.row] = content_heights[p.row].max(outer_h);
        } else {
            spanned.push((p, outer_h));
        }
    }
    for (p, outer_h) in spanned {
        let end = (p.row + p.row_span).min(row_count);
        let span_rows = end - p.row;
        if span_rows == 0 {
            continue;
        }
        let current = span_extent(&content_heights, p.row, span_rows, gap);
        if outer_h > current {
            let extra = (outer_h - current) / span_rows as f32;
            for height in &mut content_heights[p.row..end] {
                *height += extra;
            }
        }
    }
    let row_sizes =
        resolve_track_sizes(&style.grid_template_rows, row_count, inner_h, Some(&content_heights), gap, |track| {
            match track {
                GridTrack::Fr(f) => f,
                _ => 0.0,
            }
        });
    GridPlan { placements, measured, col_sizes, row_sizes }
}

fn column_extent(sizes: &[(f32, f32)], gap: f32) -> (f32, f32) {
    let max_w = sizes.iter().map(|(w, _)| *w).fold(0.0f32, f32::max);
    let sum_h: f32 = sizes.iter().map(|(_, h)| *h).sum();
    (max_w, sum_h + gap_sum(sizes.len(), gap))
}

fn row_extent(sizes: &[(f32, f32)], gap: f32) -> (f32, f32) {
    let sum_w: f32 = sizes.iter().map(|(w, _)| *w).sum();
    let max_h = sizes.iter().map(|(_, h)| *h).fold(0.0f32, f32::max);
    (sum_w + gap_sum(sizes.len(), gap), max_h)
}

fn wrap_lines(sizes: &[(f32, f32)], avail: f32, gap: f32) -> Vec<(Vec<usize>, f32, f32)> {
    let mut lines = Vec::new();
    let mut current = Vec::new();
    let mut line_w = 0.0f32;
    let mut line_h = 0.0f32;
    for (idx, &(item_w, item_h)) in sizes.iter().enumerate() {
        let next_w = if current.is_empty() { item_w } else { line_w + gap + item_w };
        if !current.is_empty() && next_w > avail {
            lines.push((std::mem::take(&mut current), line_w, line_h));
            line_w = item_w;
            line_h = item_h;
        } else {
            line_w = next_w;
            line_h = line_h.max(item_h);
        }
        current.push(idx);
    }
    if !current.is_empty() {
        lines.push((current, line_w, line_h));
    }
    lines
}

fn grid_intrinsic_size(
    style: &Style,
    children: &[&LayoutNode],
    inner_avail: f32,
    cache: &mut MeasureCache,
) -> (f32, f32) {
    if style.grid_template_columns.is_empty() {
        let sizes: Vec<(f32, f32)> = children
            .iter()
            .map(|c| {
                let avail = (inner_avail - c.style.margin.horizontal()).max(0.0);
                let (w, h) = measure(c, avail, cache);
                (w + c.style.margin.horizontal(), h + c.style.margin.vertical())
            })
            .collect();
        return column_extent(&sizes, style.gap);
    }
    let plan = plan_grid(style, inner_avail, None, children, cache);
    (plan.width(style.gap), plan.height(style.gap))
}

fn grid_child_rect(
    style: &Style,
    inner: Rect,
    p: &GridPlacement,
    measured: (f32, f32),
    cell: Rect,
    cache: &mut MeasureCache,
) -> Rect {
    let cs = &p.child.style;
    let explicit_w = resolve_dim(cs.width, cell.w);
    let explicit_h = resolve_dim(cs.height, cell.h);
    let margins_w = cs.margin.horizontal();
    let margins_h = cs.margin.vertical();
    let stretch = style.align_items == AlignItems::Stretch;
    let natural_w = match explicit_w {
        Some(v) => clamp_axis(v, cs.min_width, cs.max_width, cell.w),
        None if stretch => clamp_axis((cell.w - margins_w).max(0.0), cs.min_width, cs.max_width, inner.w),
        None => clamp_axis(measured.0, cs.min_width, cs.max_width, inner.w),
    };
    let natural_h = match explicit_h {
        Some(v) => clamp_axis(v, cs.min_height, cs.max_height, cell.h),
        None if stretch => clamp_axis((cell.h - margins_h).max(0.0), cs.min_height, cs.max_height, inner.h),
        None => {
            let remeasured = if (natural_w - measured.0).abs() < 0.25 {
                measured.1
            } else {
                measure(p.child, natural_w.max(0.0), cache).1
            };
            clamp_axis(remeasured, cs.min_height, cs.max_height, inner.h)
        }
    };
    let free_x = (cell.w - natural_w - margins_w).max(0.0);
    let free_y = (cell.h - natural_h - margins_h).max(0.0);
    Rect {
        x: cell.x + cs.margin.left + justify_offset(style.justify_content, free_x),
        y: cell.y + cs.margin.top + align_offset(style.align_items, free_y),
        w: natural_w,
        h: natural_h,
    }
}

fn arrange_grid(
    style: &Style,
    inner: Rect,
    children: &[&LayoutNode],
    child_clip: Option<ClipBounds>,
    cache: &mut MeasureCache,
) -> (Vec<LayoutBox>, f32) {
    let gap = style.gap;
    let plan = plan_grid(style, inner.w, Some(inner.h), children, cache);
    let col_offsets = track_offsets(&plan.col_sizes, gap);
    let row_offsets = track_offsets(&plan.row_sizes, gap);
    let mut out = Vec::with_capacity(plan.placements.len());
    for (p, &measured) in plan.placements.iter().zip(&plan.measured) {
        let cell = Rect {
            x: inner.x + col_offsets[p.col],
            y: inner.y + row_offsets[p.row],
            w: span_extent(&plan.col_sizes, p.col, p.col_span, gap),
            h: span_extent(&plan.row_sizes, p.row, p.row_span, gap),
        };
        let rect = grid_child_rect(style, inner, p, measured, cell, cache);
        out.push(arrange(p.child, rect, child_clip, cache));
    }
    let content_h = plan.height(gap) + style.padding.vertical();
    (out, content_h)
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

fn visible_children(node: &LayoutNode) -> impl Iterator<Item = &LayoutNode> {
    node.children.iter().filter(|c| c.style.display != Display::None)
}

fn flow_children(node: &LayoutNode) -> Vec<&LayoutNode> {
    visible_children(node).filter(|c| c.style.position != Position::Absolute).collect()
}

fn measure(node: &LayoutNode, avail_w: f32, cache: &mut MeasureCache) -> (f32, f32) {
    if node.style.display == Display::None {
        return (0.0, 0.0);
    }
    let key = (node as *const LayoutNode as usize, (avail_w.max(0.0) * 4.0).round() as u32);
    if let Some(&hit) = cache.get(&key) {
        return hit;
    }
    let result = match node.kind {
        LayoutKind::Text => measure_text(node, avail_w),
        LayoutKind::View => measure_view(node, avail_w, cache),
    };
    cache.insert(key, result);
    result
}

fn measure_avail(style: &Style, avail_w: f32) -> (Option<f32>, Option<f32>, f32) {
    let explicit_w = resolve_dim(style.width, avail_w);
    let max_w_cap = resolve_dim(style.max_width, avail_w).map(|m| m.min(avail_w)).unwrap_or(avail_w);
    let target_w = explicit_w.map(|w| clamp_axis(w, style.min_width, style.max_width, avail_w)).unwrap_or(max_w_cap);
    (explicit_w, style.height.and_then(Dimension::px), (target_w - style.padding.horizontal()).max(0.0))
}

fn clamp_measured(
    style: &Style,
    explicit_w: Option<f32>,
    explicit_h: Option<f32>,
    width: f32,
    height: f32,
    avail_w: f32,
) -> (f32, f32) {
    let w = clamp_axis(explicit_w.unwrap_or(width), style.min_width, style.max_width, avail_w);
    let h = clamp_axis(explicit_h.unwrap_or(height), style.min_height, style.max_height, 0.0);
    (w, h)
}

fn measure_text(node: &LayoutNode, avail_w: f32) -> (f32, f32) {
    let style = &node.style;
    let (explicit_w, explicit_h, inner_w) = measure_avail(style, avail_w);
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
    let (measured_w, content_h) =
        apus_text::measure_text_styled(node.text.as_deref().unwrap_or(""), font_size(style), Some(inner_w), font_style);
    let content_w = if explicit_w.is_some() { inner_w } else { measured_w.min(inner_w) };
    clamp_measured(
        style,
        explicit_w,
        explicit_h,
        content_w + style.padding.horizontal(),
        content_h + style.padding.vertical(),
        avail_w,
    )
}

fn measure_view(node: &LayoutNode, avail_w: f32, cache: &mut MeasureCache) -> (f32, f32) {
    let style = &node.style;
    let (explicit_w, explicit_h, inner_avail) = measure_avail(style, avail_w);
    let (content_w, content_h) = if style.display == Display::Grid {
        let visible = flow_children(node);
        grid_intrinsic_size(style, &visible, inner_avail, cache)
    } else {
        measure_flex_content(style, node, inner_avail, cache)
    };
    clamp_measured(
        style,
        explicit_w,
        explicit_h,
        (content_w + style.padding.horizontal()).min(avail_w),
        content_h + style.padding.vertical(),
        avail_w,
    )
}

fn measure_flex_content(style: &Style, node: &LayoutNode, inner_avail: f32, cache: &mut MeasureCache) -> (f32, f32) {
    let sizes: Vec<(f32, f32)> = flow_children(node)
        .into_iter()
        .map(|c| {
            let avail = (inner_avail - c.style.margin.horizontal()).max(0.0);
            let (w, h) = measure(c, avail, cache);
            (w + c.style.margin.horizontal(), h + c.style.margin.vertical())
        })
        .collect();
    match style.flex_direction {
        FlexDirection::Column => column_extent(&sizes, style.gap),
        FlexDirection::Row if style.flex_wrap == FlexWrap::Wrap => {
            let mut line_w = 0.0f32;
            let mut line_h = 0.0f32;
            let mut max_line_w = 0.0f32;
            let mut sum_h = 0.0f32;
            let mut line_count = 0usize;
            for &(iw, ih) in &sizes {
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
            (max_line_w, sum_h + gap_sum(line_count, style.gap))
        }
        FlexDirection::Row => row_extent(&sizes, style.gap),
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

fn split_children(node: &LayoutNode) -> (Vec<&LayoutNode>, Vec<&LayoutNode>) {
    visible_children(node).partition(|c| c.style.position != Position::Absolute)
}

fn clip_for(style: &Style, parent: Option<ClipBounds>, rect: Rect) -> Option<ClipBounds> {
    match style.overflow {
        Overflow::Visible => parent,
        Overflow::Hidden | Overflow::Scroll => {
            let rect = parent.map_or(rect, |pc| pc.rect.intersect(rect));
            let radius = if style.border_radius > 0.0 { style.border_radius } else { parent.map_or(0.0, |c| c.radius) };
            Some(ClipBounds { rect, radius })
        }
    }
}

struct FlexItem<'a> {
    child: &'a LayoutNode,
    cross: f32,
    main: f32,
    margin_cross: f32,
    margin_main: f32,
}

fn clamp_cross(column: bool, value: f32, style: &Style, inner_w: f32, inner_h: f32) -> f32 {
    if column {
        clamp_axis(value, style.min_width, style.max_width, inner_w)
    } else {
        clamp_axis(value, style.min_height, style.max_height, inner_h)
    }
}

fn clamp_main(column: bool, value: f32, style: &Style, inner_w: f32, inner_h: f32) -> f32 {
    if column {
        clamp_axis(value, style.min_height, style.max_height, inner_h)
    } else {
        clamp_axis(value, style.min_width, style.max_width, inner_w)
    }
}

fn measure_flex_items<'a>(
    container: &Style,
    flow: &[&'a LayoutNode],
    inner: Rect,
    column: bool,
    cache: &mut MeasureCache,
) -> Vec<FlexItem<'a>> {
    let mut items = Vec::with_capacity(flow.len());
    for &child in flow {
        let cs = &child.style;
        let (avail_cross, margin_cross, margin_main) = if column {
            (inner.w, cs.margin.horizontal(), cs.margin.vertical())
        } else {
            (inner.h, cs.margin.vertical(), cs.margin.horizontal())
        };
        let explicit_cross = if column { resolve_dim(cs.width, inner.w) } else { resolve_dim(cs.height, inner.h) };
        let avail_w = (inner.w - cs.margin.horizontal()).max(0.0);
        let (natural_w, natural_h) = measure(child, avail_w, cache);
        let natural_cross = if column { natural_w } else { natural_h };
        let raw_cross = match explicit_cross {
            Some(v) => v,
            None if container.align_items == AlignItems::Stretch => (avail_cross - margin_cross).max(0.0),
            None => natural_cross,
        };
        let cross = clamp_cross(column, raw_cross, cs, inner.w, inner.h);
        let explicit_main = if column { resolve_dim(cs.height, inner.h) } else { resolve_dim(cs.width, inner.w) };
        let raw_main = match explicit_main {
            Some(v) => v,
            None if column && (cross - avail_w).abs() >= 0.25 => measure(child, cross.max(0.0), cache).1,
            None if column => natural_h,
            None => natural_w,
        };
        let main = clamp_main(column, raw_main, cs, inner.w, inner.h);
        items.push(FlexItem { child, cross, main, margin_cross, margin_main });
    }
    items
}

fn arrange_flex_wrap(
    style: &Style,
    items: &[FlexItem],
    inner: Rect,
    child_clip: Option<ClipBounds>,
    cache: &mut MeasureCache,
) -> (Vec<LayoutBox>, f32) {
    let sizes: Vec<(f32, f32)> =
        items.iter().map(|it| (it.main + it.margin_main, it.cross + it.margin_cross)).collect();
    let lines = wrap_lines(&sizes, inner.w, style.gap);
    let mut children = Vec::new();
    let mut cy = inner.y;
    for (line_indices, lw, lh) in &lines {
        let mut cx = inner.x + justify_offset(style.justify_content, (inner.w - *lw).max(0.0));
        for &idx in line_indices {
            let item = &items[idx];
            let my = item.child.style.margin.top;
            let mx = item.child.style.margin.left;
            let cross_pos =
                cy + align_offset(style.align_items, (*lh - (item.cross + item.margin_cross)).max(0.0)) + my;
            children.push(arrange(
                item.child,
                Rect { x: cx + mx, y: cross_pos, w: item.main, h: item.cross },
                child_clip,
                cache,
            ));
            cx += item.main + item.margin_main + style.gap;
        }
        cy += *lh + style.gap;
    }
    let total_h =
        if lines.is_empty() { style.padding.vertical() } else { (cy - style.gap - inner.y) + style.padding.vertical() };
    (children, total_h)
}

fn arrange_flex(
    node: &LayoutNode,
    flow: &[&LayoutNode],
    inner: Rect,
    outer_h: f32,
    child_clip: Option<ClipBounds>,
    cache: &mut MeasureCache,
) -> (Vec<LayoutBox>, f32) {
    let style = &node.style;
    let column = style.flex_direction == FlexDirection::Column;
    let scrollable = style.overflow == Overflow::Scroll;
    let mut items = measure_flex_items(style, flow, inner, column, cache);
    if !column && style.flex_wrap == FlexWrap::Wrap {
        let (children, total_h) = arrange_flex_wrap(style, &items, inner, child_clip, cache);
        return (children, total_h.max(outer_h));
    }
    let n = items.len();
    let total_gap = gap_sum(n, style.gap);
    let margin_sum: f32 = items.iter().map(|it| it.margin_main).sum();
    let main_sum: f32 = items.iter().map(|it| it.main).sum::<f32>() + margin_sum + total_gap;
    let inner_main = if column { inner.h } else { inner.w };
    let free = inner_main - main_sum;
    if free > 0.0 {
        let grow_sum: f32 = items.iter().map(|it| it.child.style.flex_grow).sum();
        if grow_sum > 0.0 {
            for it in &mut items {
                let cs = &it.child.style;
                let grown = it.main + free * cs.flex_grow / grow_sum;
                it.main = clamp_main(column, grown, cs, inner.w, inner.h);
            }
        }
    } else if free < 0.0 && !(scrollable && column) {
        let shrink_sum: f32 = items.iter().map(|it| it.child.style.flex_shrink).sum();
        if shrink_sum > 0.0 {
            for it in &mut items {
                let cs = &it.child.style;
                let delta = -free * cs.flex_shrink / shrink_sum;
                let shrunk = (it.main - delta).max(0.0);
                it.main = clamp_main(column, shrunk, cs, inner.w, inner.h);
            }
        }
    }

    let final_main_sum: f32 = items.iter().map(|it| it.main).sum::<f32>() + margin_sum + total_gap;
    let remaining = inner_main - final_main_sum;
    let scroll_locked = scrollable && column;
    let start = if scroll_locked { 0.0 } else { justify_offset(style.justify_content, remaining) };
    let extra_gap = match style.justify_content {
        JustifyContent::SpaceBetween if n > 1 && remaining > 0.0 && !scroll_locked => remaining / (n - 1) as f32,
        _ => 0.0,
    };
    let scroll_offset = if scrollable { node.scroll_y.max(0.0) } else { 0.0 };
    let main_origin = if column { inner.y - scroll_offset } else { inner.x };
    let cross_origin = if column { inner.x } else { inner.y };
    let inner_cross = if column { inner.w } else { inner.h };
    let mut cursor = main_origin + start;
    let mut children = Vec::with_capacity(items.len());
    for item in &items {
        let margin_cross_start = if column { item.child.style.margin.left } else { item.child.style.margin.top };
        let margin_main_start = if column { item.child.style.margin.top } else { item.child.style.margin.left };
        let cross_free = inner_cross - (item.cross + item.margin_cross);
        let cross_pos = cross_origin + align_offset(style.align_items, cross_free) + margin_cross_start;
        let main_pos = cursor + margin_main_start;
        let (cx, cy, cw, ch) = if column {
            (cross_pos, main_pos, item.cross, item.main)
        } else {
            (main_pos, cross_pos, item.main, item.cross)
        };
        children.push(arrange(item.child, Rect { x: cx, y: cy, w: cw, h: ch }, child_clip, cache));
        cursor += margin_main_start + item.main + (item.margin_main - margin_main_start) + style.gap + extra_gap;
    }
    let content_height = if column { (main_sum + style.padding.vertical()).max(outer_h) } else { outer_h };
    (children, content_height)
}

fn arrange_overlay(
    overlay: &LayoutNode,
    rect: Rect,
    child_clip: Option<ClipBounds>,
    cache: &mut MeasureCache,
) -> LayoutBox {
    let cs = &overlay.style;
    let (nat_w, nat_h) = measure(overlay, rect.w, cache);
    let inset_size = |explicit: Option<f32>, start: Option<f32>, end: Option<f32>, span: f32| {
        explicit.or(match (start, end) {
            (Some(a), Some(b)) => Some((span - a - b).max(0.0)),
            _ => None,
        })
    };
    let ow = inset_size(cs.width.and_then(Dimension::px), cs.left, cs.right, rect.w).unwrap_or(nat_w);
    let oh = inset_size(cs.height.and_then(Dimension::px), cs.top, cs.bottom, rect.h).unwrap_or_else(|| {
        if (ow - rect.w).abs() < 0.25 {
            nat_h
        } else {
            measure(overlay, ow.max(0.0), cache).1
        }
    });
    let axis_pos = |start: Option<f32>, end: Option<f32>, origin: f32, span: f32, size: f32| match (start, end) {
        (Some(s), _) => origin + s,
        (None, Some(e)) => origin + span - e - size,
        (None, None) => origin,
    };
    let x = axis_pos(cs.left, cs.right, rect.x, rect.w, ow);
    let y = axis_pos(cs.top, cs.bottom, rect.y, rect.h, oh);
    arrange(overlay, Rect { x, y, w: ow, h: oh }, child_clip, cache)
}

fn arrange(node: &LayoutNode, rect: Rect, parent_clip: Option<ClipBounds>, cache: &mut MeasureCache) -> LayoutBox {
    let style = &node.style;
    let pad = style.padding;
    let mut out = LayoutBox {
        id: node.id,
        kind: node.kind,
        rect,
        content_height: rect.h,
        clip: parent_clip.map(|c| c.rect),
        clip_radius: parent_clip.map_or(0.0, |c| c.radius),
        style: style.clone(),
        text: node.text.clone(),
        children: Vec::new(),
    };
    if style.display == Display::None {
        out.rect.w = 0.0;
        out.rect.h = 0.0;
        out.content_height = 0.0;
        return out;
    }
    if node.kind == LayoutKind::Text {
        return out;
    }

    let child_clip = clip_for(style, parent_clip, rect);
    let inner = Rect {
        x: rect.x + pad.left,
        y: rect.y + pad.top,
        w: (rect.w - pad.horizontal()).max(0.0),
        h: (rect.h - pad.vertical()).max(0.0),
    };
    let (flow, mut overlays) = split_children(node);
    let (children, content_height) = if style.display == Display::Grid {
        let grid_y = if style.overflow == Overflow::Scroll { inner.y - node.scroll_y.max(0.0) } else { inner.y };
        arrange_grid(style, Rect { y: grid_y, ..inner }, &flow, child_clip, cache)
    } else {
        arrange_flex(node, &flow, inner, rect.h, child_clip, cache)
    };
    out.children = children;
    out.content_height = content_height.max(rect.h);

    overlays.sort_by_key(|child| child.style.z_index);
    for overlay in overlays {
        out.children.push(arrange_overlay(overlay, rect, child_clip, cache));
    }

    out
}

#[cfg(test)]
mod tests {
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
}
