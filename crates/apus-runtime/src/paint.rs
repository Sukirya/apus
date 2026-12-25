use std::sync::Arc;

use apus_anim::AnimProp;
use apus_gpu::{
    Color, DrawCmd, FontFamily as GpuFontFamily, FontWeight as GpuFontWeight, ObjectFit as GpuObjectFit,
    Rect as GpuRect, TextAlign as GpuTextAlign, TextRun,
};
use apus_layout::LayoutKind;
use apus_style::{
    Borders, Color as StyleColor, FontFamily as StyleFontFamily, FontWeight as StyleFontWeight,
    ObjectFit as StyleObjectFit, Style, TextAlign,
};

use crate::style_resolve::{gpu_rect, scale_alpha, to_gpu_clip, to_gpu_rect, update_clip};
use crate::types::{Drag, NodeId, NodeKind, UiNode};
use crate::UiTree;

impl UiTree {
    pub fn build_display_list(&self, clear: Color) -> Vec<DrawCmd> {
        let Some(ref layout) = self.last_layout else {
            return vec![DrawCmd::Clear(clear)];
        };
        let mut cmds = vec![DrawCmd::Clear(clear)];
        let mut active_clip: Option<(GpuRect, f32)> = None;

        for n in &layout.flat {
            update_clip(&mut cmds, &mut active_clip, to_gpu_clip(n.clip, n.clip_radius));

            let node_id = NodeId(n.id);
            let ui_node = self.nodes.get(&node_id);
            let eff_style = ui_node.map(|u| &u.style).unwrap_or(&n.style);
            let opacity = self.animator.scalar(node_id.0, AnimProp::Opacity).unwrap_or(eff_style.opacity);
            if opacity <= 0.0 {
                continue;
            }
            let rect = to_gpu_rect(n.rect);

            if let Some(sh) = eff_style.box_shadow {
                cmds.push(DrawCmd::BoxShadow {
                    rect,
                    offset_x: sh.offset_x,
                    offset_y: sh.offset_y,
                    blur: sh.blur,
                    color: scale_alpha(sh.color.to_array(), opacity),
                    radius: eff_style.border_radius,
                });
            }

            if let Some(u) = ui_node.filter(|u| u.kind == NodeKind::Input) {
                let focused = !u.disabled && self.focused == Some(node_id);
                emit_input_cmds(&mut cmds, eff_style, u, rect, opacity, focused);
            } else if let Some(u) = ui_node.filter(|u| u.kind == NodeKind::Image) {
                emit_image_cmds(&mut cmds, eff_style, u, rect, opacity);
            } else {
                let is_active = ui_node.is_some_and(|u| !u.disabled) && self.active == Some(node_id);
                let has_active_variant = ui_node.is_some_and(UiNode::has_active_variant);
                let anim_bg = self.animator.color(node_id.0, AnimProp::Background);
                let anim_color = self.animator.color(node_id.0, AnimProp::Color);

                match n.kind {
                    LayoutKind::View => {
                        emit_view_cmds(&mut cmds, eff_style, rect, opacity, is_active, has_active_variant, anim_bg);
                    }
                    LayoutKind::Text => {
                        let selection = ui_node.and_then(UiNode::selection_range);
                        emit_text_cmds(&mut cmds, n, eff_style, opacity, selection, anim_color);
                    }
                }
            }
            emit_outline(&mut cmds, eff_style, rect, opacity);
        }

        if active_clip.is_some() {
            cmds.push(DrawCmd::PopClip);
            active_clip = None;
        }
        for bar in &self.scrollbars {
            let opacity = self
                .nodes
                .get(&bar.container)
                .map_or(1.0, |u| self.animator.scalar(bar.container.0, AnimProp::Opacity).unwrap_or(u.style.opacity));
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

pub(crate) fn input_padding(style: &Style) -> apus_style::Edges {
    if style.padding.horizontal() == 0.0 && style.padding.vertical() == 0.0 {
        apus_style::Edges::xy(10.0, 8.0)
    } else {
        style.padding
    }
}

fn to_gpu_font_family(f: StyleFontFamily) -> GpuFontFamily {
    match f {
        StyleFontFamily::SansSerif => GpuFontFamily::SansSerif,
        StyleFontFamily::Monospace => GpuFontFamily::Monospace,
    }
}

pub(crate) fn text_font_style(s: &Style) -> apus_text::FontStyle {
    apus_text::FontStyle {
        family: match s.font_family {
            StyleFontFamily::SansSerif => apus_text::FontFamily::SansSerif,
            StyleFontFamily::Monospace => apus_text::FontFamily::Monospace,
        },
        weight: match s.font_weight {
            StyleFontWeight::Normal => apus_text::FontWeight::Normal,
            StyleFontWeight::Bold => apus_text::FontWeight::Bold,
        },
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
) -> Arc<apus_text::TextLayout> {
    apus_text::text_layout_styled(text, style.font_size.unwrap_or(14.0), max_width, align, text_font_style(style))
}

pub(crate) fn input_layout(node: &UiNode, inner_w: f32) -> Arc<apus_text::TextLayout> {
    layout_text(node.text.as_deref().unwrap_or(""), &node.style, Some(inner_w), apus_text::TextAlign::Start)
}

fn to_gpu_font_weight(w: StyleFontWeight) -> GpuFontWeight {
    match w {
        StyleFontWeight::Normal => GpuFontWeight::Normal,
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

fn emit_image_cmds(cmds: &mut Vec<DrawCmd>, s: &Style, u: &UiNode, rect: GpuRect, opacity: f32) {
    if let Some(bg) = s.background {
        push_fill_rect(cmds, rect, bg.to_array(), s.border_radius, opacity);
    }
    if let Some(ref src) = u.src {
        cmds.push(DrawCmd::Image {
            rect,
            src: Arc::clone(src),
            radius: s.border_radius,
            object_fit: to_gpu_object_fit(s.object_fit),
            opacity,
        });
    }
    emit_borders(cmds, rect, &s.borders, s.border_radius, opacity);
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

fn emit_input_cmds(cmds: &mut Vec<DrawCmd>, s: &Style, u: &UiNode, rect: GpuRect, opacity: f32, focused: bool) {
    let bg =
        s.background.map(StyleColor::to_array).unwrap_or(if focused { [30, 41, 59, 255] } else { [15, 23, 42, 255] });
    push_fill_rect(cmds, rect, bg, s.border_radius, opacity);
    if focused {
        let width = [s.borders.top.width, s.borders.right.width, s.borders.bottom.width, s.borders.left.width]
            .into_iter()
            .fold(1.5f32, f32::max);
        push_border(cmds, rect, Some([56, 189, 248, 255]), width, s.border_radius, opacity);
    } else {
        emit_borders(cmds, rect, &s.borders, s.border_radius, opacity);
    }

    let font_size = s.font_size.unwrap_or(14.0);
    let pad = input_padding(s);
    let inner_w = (rect.w - pad.horizontal()).max(0.0);
    let visible_h = (rect.h - pad.vertical()).max(0.0);
    let text_x = rect.x + pad.left;
    let value = u.text.as_deref().unwrap_or("");
    let comp = u.composing.as_deref().unwrap_or("");
    let caret = u.caret.min(value.len());
    let showing_placeholder = value.is_empty() && comp.is_empty();
    let display = if showing_placeholder {
        u.placeholder.clone().unwrap_or_default()
    } else if comp.is_empty() {
        value.to_string()
    } else {
        let mut buf = String::with_capacity(value.len() + comp.len());
        buf.push_str(&value[..caret]);
        buf.push_str(comp);
        buf.push_str(&value[caret..]);
        buf
    };
    let color = if showing_placeholder {
        [100, 116, 139, 255]
    } else {
        s.color.map(StyleColor::to_array).unwrap_or([248, 250, 252, 255])
    };
    let layout = layout_text(&display, s, Some(inner_w), apus_text::TextAlign::Start);
    let max_scroll = (layout.height - visible_h).max(0.0);
    let scroll = u.scroll_y.clamp(0.0, max_scroll);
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
            text: Arc::from(display.clone()),
            font_size,
            font_family: to_gpu_font_family(s.font_family),
            font_weight: to_gpu_font_weight(s.font_weight),
            color: scale_alpha(color, opacity),
            max_width: Some(inner_w),
            align: GpuTextAlign::Start,
        }));
    }
    if focused {
        let caret_off = if comp.is_empty() { caret } else { caret + comp.len() };
        let (top, x) = layout.caret_position(caret_off.min(display.len()));
        push_fill_rect(
            cmds,
            gpu_rect(text_x + x, text_y + top + 1.0, 2.0, (layout.line_height - 2.0).max(8.0)),
            [56, 189, 248, 255],
            1.0,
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

fn emit_outline(cmds: &mut Vec<DrawCmd>, s: &Style, rect: GpuRect, opacity: f32) {
    push_border(cmds, rect, s.outline_color.map(StyleColor::to_array), s.outline_width, s.border_radius, opacity);
}

fn emit_view_cmds(
    cmds: &mut Vec<DrawCmd>,
    s: &Style,
    rect: GpuRect,
    opacity: f32,
    is_active: bool,
    has_active_variant: bool,
    anim_bg: Option<Color>,
) {
    let active_opacity = if is_active && !has_active_variant { opacity * 0.85 } else { opacity };
    if let Some(bg) = anim_bg {
        push_fill_rect(cmds, rect, bg, s.border_radius, active_opacity);
    } else if let Some(grad) = s.background_gradient {
        cmds.push(DrawCmd::FillGradientRect {
            rect,
            start_color: scale_alpha(grad.start.to_array(), active_opacity),
            end_color: scale_alpha(grad.end.to_array(), active_opacity),
            angle_deg: grad.angle_deg,
            radius: s.border_radius,
        });
    } else if let Some(bg) = s.background {
        push_fill_rect(cmds, rect, bg.to_array(), s.border_radius, active_opacity);
    }
    emit_borders(cmds, rect, &s.borders, s.border_radius, opacity);
}

fn emit_text_cmds(
    cmds: &mut Vec<DrawCmd>,
    n: &apus_layout::FlatNode,
    s: &Style,
    opacity: f32,
    selection: Option<(usize, usize)>,
    anim_color: Option<Color>,
) {
    let text = n.text.as_deref().unwrap_or("");
    let max_width = Some((n.rect.w - n.style.padding.horizontal()).max(0.0));
    if let Some(range) = selection {
        let layout = layout_text(text, s, max_width, to_text_align(s.text_align));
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
        font_size: s.font_size.unwrap_or(14.0),
        font_family: to_gpu_font_family(s.font_family),
        font_weight: to_gpu_font_weight(s.font_weight),
        color: scale_alpha(color, opacity),
        max_width,
        align: to_gpu_text_align(s.text_align),
    }));
}
