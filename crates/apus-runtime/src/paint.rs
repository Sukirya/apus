use std::sync::Arc;

use apus_anim::AnimProp;
use apus_gpu::{
    Color, DrawCmd, FontFamily as GpuFontFamily, FontWeight as GpuFontWeight, ObjectFit as GpuObjectFit,
    Rect as GpuRect, TextAlign as GpuTextAlign, TextRun,
};
use apus_layout::{FlatNode, LayoutKind};
use apus_style::{
    Borders, Color as StyleColor, Edges, FontFamily as StyleFontFamily, FontWeight as StyleFontWeight,
    ObjectFit as StyleObjectFit, PaintStyle, Style, TextAlign,
};

use crate::style_resolve::{gpu_rect, scale_alpha, to_gpu_clip, to_gpu_rect, update_clip};
use crate::types::{Drag, InputState, NodeBody, NodeId, UiNode};
use crate::UiTree;

struct PaintCtx {
    rect: GpuRect,
    opacity: f32,
    radius: f32,
}

impl UiTree {
    pub fn active_caret(&self) -> Option<NodeId> {
        let id = self.focused?;
        let node = self.nodes.get(&id)?;
        let NodeBody::Input(input) = &node.body else { return None };
        (!node.disabled && (node.selection_range().is_none() || input.composing.is_some())).then_some(id)
    }

    pub fn build_display_list(&self, clear: Color) -> Vec<DrawCmd> {
        self.build_display_list_with_caret(clear, true)
    }

    pub fn build_display_list_with_caret(&self, clear: Color, show_caret: bool) -> Vec<DrawCmd> {
        let caret = if show_caret { self.active_caret() } else { None };
        let Some(ref layout) = self.last_layout else {
            return vec![DrawCmd::Clear(clear)];
        };
        let mut cmds = vec![DrawCmd::Clear(clear)];
        let mut active_clip: Option<(GpuRect, f32)> = None;

        for n in &layout.flat {
            update_clip(&mut cmds, &mut active_clip, to_gpu_clip(n.clip, n.clip_radius));

            let node_id = NodeId(n.id);
            let ui_node = self.nodes.get(&node_id);
            let paint = ui_node.map(|u| &u.style.paint).unwrap_or(&n.paint);
            let opacity = self.animator.scalar(node_id.0, AnimProp::Opacity).unwrap_or(paint.opacity);
            if opacity <= 0.0 {
                continue;
            }
            let ctx = PaintCtx {
                rect: to_gpu_rect(n.rect),
                opacity,
                radius: ui_node.map_or(n.style.border_radius, |u| u.style.layout.border_radius),
            };

            if let Some(sh) = paint.box_shadow {
                cmds.push(DrawCmd::BoxShadow {
                    rect: ctx.rect,
                    offset_x: sh.offset_x,
                    offset_y: sh.offset_y,
                    blur: sh.blur,
                    color: scale_alpha(sh.color.to_array(), opacity),
                    radius: ctx.radius,
                });
            }

            match ui_node.map(|u| &u.body) {
                Some(NodeBody::Input(input)) => {
                    emit_input_cmds(
                        &mut cmds,
                        paint,
                        &ctx,
                        ui_node.expect("input node"),
                        input,
                        caret == Some(node_id),
                    );
                }
                Some(NodeBody::Image(src)) => {
                    emit_image_cmds(&mut cmds, paint, &ctx, src.as_ref());
                }
                _ => {
                    let is_active = ui_node.is_some_and(|u| !u.disabled) && self.active == Some(node_id);
                    let has_active_variant = ui_node.is_some_and(UiNode::has_active_variant);
                    let anim_bg = self.animator.color(node_id.0, AnimProp::Background);
                    let anim_color = self.animator.color(node_id.0, AnimProp::Color);

                    match n.kind {
                        LayoutKind::View => {
                            emit_view_cmds(&mut cmds, paint, &ctx, is_active, has_active_variant, anim_bg);
                        }
                        LayoutKind::Text => {
                            let selection = ui_node.and_then(UiNode::selection_range);
                            emit_text_cmds(&mut cmds, n, paint, &ctx, selection, anim_color);
                        }
                    }
                }
            }
            emit_outline(&mut cmds, paint, &ctx);
        }

        if active_clip.is_some() {
            cmds.push(DrawCmd::PopClip);
            active_clip = None;
        }
        for bar in &self.scrollbars {
            let opacity = self.nodes.get(&bar.container).map_or(1.0, |u| {
                self.animator.scalar(bar.container.0, AnimProp::Opacity).unwrap_or(u.style.paint.opacity)
            });
            update_clip(&mut cmds, &mut active_clip, to_gpu_clip(bar.clip, bar.clip_radius));
            let dragging = matches!(
                self.drag,
                Some(Drag::Scrollbar { bar: active, .. }) if active.container == bar.container
            );
            let color = if dragging { [148, 163, 184, 220] } else { [148, 163, 184, 128] };
            push_fill_rect(&mut cmds, to_gpu_rect(bar.thumb), color, 2.25, opacity);
        }
        if active_clip.is_some() {
            cmds.push(DrawCmd::PopClip);
        }
        cmds
    }
}

pub(crate) fn input_padding(style: &Style) -> Edges {
    if style.layout.padding.horizontal() == 0.0 && style.layout.padding.vertical() == 0.0 {
        Edges::xy(10.0, 8.0)
    } else {
        style.layout.padding
    }
}

fn to_gpu_font_family(f: StyleFontFamily) -> GpuFontFamily {
    match f {
        StyleFontFamily::SansSerif => GpuFontFamily::SansSerif,
        StyleFontFamily::Monospace => GpuFontFamily::Monospace,
    }
}

pub(crate) fn to_text_align(align: TextAlign) -> apus_text::TextAlign {
    match align {
        TextAlign::Start => apus_text::TextAlign::Start,
        TextAlign::Center => apus_text::TextAlign::Center,
        TextAlign::End => apus_text::TextAlign::End,
    }
}

fn to_gpu_text_align(align: TextAlign) -> GpuTextAlign {
    match align {
        TextAlign::Start => GpuTextAlign::Start,
        TextAlign::Center => GpuTextAlign::Center,
        TextAlign::End => GpuTextAlign::End,
    }
}

pub(crate) fn layout_text(
    text: &str,
    style: &Style,
    max_width: Option<f32>,
    align: apus_text::TextAlign,
    truncate: bool,
) -> Arc<apus_text::TextLayout> {
    apus_text::text_layout_styled(
        text,
        style.layout.font_size.unwrap_or(14.0),
        max_width,
        align,
        apus_layout::text_font_style(&style.layout, truncate),
    )
}

pub(crate) fn input_layout(node: &UiNode, inner_w: f32) -> Arc<apus_text::TextLayout> {
    let text = node.text().unwrap_or("");
    layout_text(text, &node.style, Some(inner_w), apus_text::TextAlign::Start, false)
}

fn to_gpu_font_weight(w: StyleFontWeight) -> GpuFontWeight {
    match w {
        StyleFontWeight::Normal => GpuFontWeight::Normal,
        StyleFontWeight::Medium => GpuFontWeight::Medium,
        StyleFontWeight::Bold => GpuFontWeight::Bold,
    }
}

fn to_gpu_object_fit(f: StyleObjectFit) -> GpuObjectFit {
    match f {
        StyleObjectFit::Cover => GpuObjectFit::Cover,
        StyleObjectFit::Contain => GpuObjectFit::Contain,
        StyleObjectFit::Fill => GpuObjectFit::Fill,
    }
}

fn emit_image_cmds(cmds: &mut Vec<DrawCmd>, s: &PaintStyle, ctx: &PaintCtx, src: Option<&Arc<str>>) {
    if let Some(bg) = s.background {
        push_fill_rect(cmds, ctx.rect, bg.to_array(), ctx.radius, ctx.opacity);
    }
    if let Some(src) = src {
        cmds.push(DrawCmd::Image {
            rect: ctx.rect,
            src: Arc::clone(src),
            radius: ctx.radius,
            object_fit: to_gpu_object_fit(s.object_fit),
            opacity: ctx.opacity,
        });
    }
    emit_borders(cmds, ctx.rect, &s.borders, ctx.radius, ctx.opacity);
}

fn push_fill_rect(cmds: &mut Vec<DrawCmd>, rect: GpuRect, color: Color, radius: f32, opacity: f32) {
    cmds.push(DrawCmd::FillRect { rect, color: scale_alpha(color, opacity), radius });
}

fn push_border(cmds: &mut Vec<DrawCmd>, rect: GpuRect, color: Option<Color>, width: f32, radius: f32, opacity: f32) {
    if let Some(bc) = color {
        if width > 0.0 {
            cmds.push(DrawCmd::StrokeRect { rect, color: scale_alpha(bc, opacity), width, radius });
        }
    }
}

fn emit_borders(cmds: &mut Vec<DrawCmd>, rect: GpuRect, borders: &Borders, radius: f32, opacity: f32) {
    if let Some(edge) = borders.uniform_edge() {
        push_border(cmds, rect, edge.color.map(StyleColor::to_array), edge.width, radius, opacity);
        return;
    }
    let mut emit = |r: GpuRect, edge: apus_style::BorderEdge| {
        if edge.width > 0.0 {
            if let Some(c) = edge.color {
                push_fill_rect(cmds, r, c.to_array(), 0.0, opacity);
            }
        }
    };
    let top = borders.top;
    let bottom = borders.bottom;
    let left = borders.left;
    let right = borders.right;
    emit(gpu_rect(rect.x, rect.y, rect.w, top.width), top);
    emit(gpu_rect(rect.x, rect.bottom() - bottom.width, rect.w, bottom.width), bottom);
    let top_off = if top.width > 0.0 && top.color.is_some() { top.width } else { 0.0 };
    let bottom_off = if bottom.width > 0.0 && bottom.color.is_some() { bottom.width } else { 0.0 };
    let inner_h = (rect.h - top_off - bottom_off).max(0.0);
    emit(gpu_rect(rect.x, rect.y + top_off, left.width, inner_h), left);
    emit(gpu_rect(rect.right() - right.width, rect.y + top_off, right.width, inner_h), right);
}

fn emit_input_cmds(
    cmds: &mut Vec<DrawCmd>,
    s: &PaintStyle,
    ctx: &PaintCtx,
    u: &UiNode,
    input: &InputState,
    show_caret: bool,
) {
    let (rect, opacity, radius) = (ctx.rect, ctx.opacity, ctx.radius);
    if let Some(bg) = s.background {
        push_fill_rect(cmds, rect, bg.to_array(), radius, opacity);
    }
    emit_borders(cmds, rect, &s.borders, radius, opacity);

    let font_size = u.style.layout.font_size.unwrap_or(14.0);
    let pad = input_padding(&u.style);
    let inner_w = (rect.w - pad.horizontal()).max(0.0);
    let visible_h = (rect.h - pad.vertical()).max(0.0);
    let text_x = rect.x + pad.left;
    let value = input.edit.text.as_deref().unwrap_or("");
    let comp = input.composing.as_deref().unwrap_or("");
    let caret = input.edit.caret.min(value.len());
    let showing_placeholder = value.is_empty() && comp.is_empty();
    let (start, end) = if comp.is_empty() { (caret, caret) } else { u.selection_range().unwrap_or((caret, caret)) };
    let display: Arc<str> = if showing_placeholder {
        Arc::from(input.placeholder.as_deref().unwrap_or(""))
    } else if comp.is_empty() {
        input.edit.text.clone().unwrap_or_else(|| Arc::from(""))
    } else {
        let mut buf = String::with_capacity(value.len() - (end - start) + comp.len());
        buf.push_str(&value[..start]);
        buf.push_str(comp);
        buf.push_str(&value[end..]);
        Arc::from(buf)
    };
    let foreground = s.color.map(StyleColor::to_array).unwrap_or([17, 24, 39, 255]);
    let color = if showing_placeholder { scale_alpha(foreground, 0.55) } else { foreground };
    let layout = layout_text(&display, &u.style, Some(inner_w), apus_text::TextAlign::Start, false);
    let max_scroll = (layout.height - visible_h).max(0.0);
    let scroll = input.scroll.scroll_y.clamp(0.0, max_scroll);
    let text_y = rect.y + pad.top - scroll;

    if inner_w <= 0.0 || visible_h <= 0.0 {
        return;
    }
    cmds.push(DrawCmd::PushClip(gpu_rect(text_x, rect.y + pad.top, inner_w, visible_h)));
    if !showing_placeholder && comp.is_empty() {
        if let Some(range) = u.selection_range() {
            emit_selection(cmds, &layout, (text_x, text_y), range, [59, 130, 246, 120], opacity);
        }
    }
    if !display.is_empty() {
        cmds.push(DrawCmd::Text(TextRun {
            x: text_x,
            y: text_y,
            text: display,
            font_size,
            line_height: u.style.layout.line_height,
            letter_spacing: u.style.layout.letter_spacing,
            truncate: false,
            font_family: to_gpu_font_family(u.style.layout.font_family),
            font_weight: to_gpu_font_weight(u.style.layout.font_weight),
            italic: u.style.paint.font_style == apus_style::FontStyle::Italic,
            color: scale_alpha(color, opacity),
            max_width: Some(inner_w),
            align: GpuTextAlign::Start,
        }));
    }
    if show_caret {
        let (top, x) = layout.caret_position(start + comp.len());
        let height = font_size.min(layout.line_height).max(1.0);
        let left = text_x + x.min((inner_w - 1.0).max(0.0));
        let y = text_y + top + (layout.line_height - height) * 0.5;
        push_fill_rect(
            cmds,
            gpu_rect(left, y, 1.0, height),
            s.caret_color.map(StyleColor::to_array).unwrap_or(foreground),
            0.0,
            opacity,
        );
    }
    cmds.push(DrawCmd::PopClip);
}

fn emit_selection(
    cmds: &mut Vec<DrawCmd>,
    layout: &apus_text::TextLayout,
    origin: (f32, f32),
    range: (usize, usize),
    color: Color,
    opacity: f32,
) {
    for (top, x0, x1) in layout.selection_spans(range.0, range.1) {
        push_fill_rect(
            cmds,
            gpu_rect(origin.0 + x0, origin.1 + top, (x1 - x0).max(2.0), layout.line_height),
            color,
            2.0,
            opacity,
        );
    }
}

fn emit_outline(cmds: &mut Vec<DrawCmd>, s: &PaintStyle, ctx: &PaintCtx) {
    push_border(cmds, ctx.rect, s.outline_color.map(StyleColor::to_array), s.outline_width, ctx.radius, ctx.opacity);
}

fn emit_view_cmds(
    cmds: &mut Vec<DrawCmd>,
    s: &PaintStyle,
    ctx: &PaintCtx,
    is_active: bool,
    has_active_variant: bool,
    anim_bg: Option<Color>,
) {
    let (rect, opacity, radius) = (ctx.rect, ctx.opacity, ctx.radius);
    let active_opacity = if is_active && !has_active_variant { opacity * 0.85 } else { opacity };
    if let Some(bg) = anim_bg {
        push_fill_rect(cmds, rect, bg, radius, active_opacity);
    } else if let Some(grad) = s.background_gradient {
        cmds.push(DrawCmd::FillGradientRect {
            rect,
            start_color: scale_alpha(grad.start.to_array(), active_opacity),
            end_color: scale_alpha(grad.end.to_array(), active_opacity),
            angle_deg: grad.angle_deg,
            radius,
        });
    } else if let Some(bg) = s.background {
        push_fill_rect(cmds, rect, bg.to_array(), radius, active_opacity);
    }
    emit_borders(cmds, rect, &s.borders, radius, opacity);
}

fn emit_text_cmds(
    cmds: &mut Vec<DrawCmd>,
    n: &FlatNode,
    s: &PaintStyle,
    ctx: &PaintCtx,
    selection: Option<(usize, usize)>,
    anim_color: Option<Color>,
) {
    let opacity = ctx.opacity;
    let text = n.text.as_deref().unwrap_or("");
    let max_width = Some((n.rect.w - n.style.padding.horizontal()).max(0.0));
    if let Some(range) = selection {
        let layout = apus_text::text_layout_styled(
            text,
            n.style.font_size.unwrap_or(14.0),
            max_width,
            to_text_align(s.text_align),
            apus_layout::text_font_style(&n.style, n.style.truncate),
        );
        emit_selection(
            cmds,
            &layout,
            (n.rect.x + n.style.padding.left, n.rect.y + n.style.padding.top),
            range,
            [59, 130, 246, 100],
            opacity,
        );
    }
    let color = anim_color.or_else(|| s.color.map(StyleColor::to_array)).unwrap_or([17, 24, 39, 255]);
    cmds.push(DrawCmd::Text(TextRun {
        x: n.rect.x + n.style.padding.left,
        y: n.rect.y + n.style.padding.top,
        text: n.text.clone().unwrap_or_else(|| Arc::from("")),
        font_size: n.style.font_size.unwrap_or(14.0),
        line_height: n.style.line_height,
        letter_spacing: n.style.letter_spacing,
        truncate: n.style.truncate,
        font_family: to_gpu_font_family(n.style.font_family),
        font_weight: to_gpu_font_weight(n.style.font_weight),
        italic: s.font_style == apus_style::FontStyle::Italic,
        color: scale_alpha(color, opacity),
        max_width,
        align: to_gpu_text_align(s.text_align),
    }));
}
