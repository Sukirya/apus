use apus_gpu::{DrawCmd, FontFamily, FontWeight, ObjectFit, TextAlign};
use apus_runtime::{EventKind, NodeKind, NodeSnapshot};
use apus_style::{GridTrack, Style};

pub(crate) struct LayoutDumpNode {
    pub id: u32,
    pub kind: &'static str,
    pub rect: [f32; 4],
    pub clip: Option<[f32; 4]>,
    pub scroll_y: f32,
    pub text: Option<String>,
}

pub(crate) fn node_kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::View => "view",
        NodeKind::Text => "text",
        NodeKind::Input => "input",
        NodeKind::Image => "image",
    }
}

fn event_name(event: EventKind) -> &'static str {
    match event {
        EventKind::Click => "click",
        EventKind::Input => "input",
        EventKind::Submit => "submit",
        EventKind::PointerDown => "pointerdown",
        EventKind::PointerDownOutside => "pointerdownoutside",
        EventKind::KeyDown => "keydown",
        EventKind::Focus => "focus",
        EventKind::Blur => "blur",
        EventKind::Scroll => "scroll",
        EventKind::Resize => "resize",
    }
}

fn grid_track_string(track: &GridTrack) -> String {
    match track {
        GridTrack::Px(v) => format!("{v}px"),
        GridTrack::Percent(v) => format!("{v}%"),
        GridTrack::Fr(v) => format!("{v}fr"),
        GridTrack::Auto => "auto".into(),
    }
}

fn css_keyword(debug: &str) -> String {
    let debug = match debug {
        "NoWrap" => "nowrap",
        "SansSerif" => "sans-serif",
        other => other,
    };
    let mut out = String::new();
    for (index, ch) in debug.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

struct Json {
    out: String,
    first: bool,
}

impl Json {
    fn new() -> Self {
        Self { out: String::new(), first: true }
    }

    fn raw(&mut self, value: &str) -> &mut Self {
        self.out.push_str(value);
        self
    }

    fn sep(&mut self) -> &mut Self {
        if self.first {
            self.first = false;
        } else {
            self.out.push(',');
        }
        self
    }

    fn object(&mut self, f: impl FnOnce(&mut Self)) -> &mut Self {
        self.out.push('{');
        let outer_first = std::mem::replace(&mut self.first, true);
        f(self);
        self.first = outer_first;
        self.out.push('}');
        self
    }

    fn array<T>(&mut self, items: &[T], mut f: impl FnMut(&mut Self, &T)) -> &mut Self {
        self.out.push('[');
        let outer_first = std::mem::replace(&mut self.first, true);
        for item in items {
            self.sep();
            f(self, item);
        }
        self.first = outer_first;
        self.out.push(']');
        self
    }

    fn key(&mut self, name: &str) -> &mut Self {
        self.sep();
        self.out.push('"');
        self.out.push_str(name);
        self.out.push_str("\":");
        self
    }

    fn string(&mut self, value: &str) -> &mut Self {
        write_json_string(&mut self.out, value);
        self
    }

    fn f32(&mut self, value: f32) -> &mut Self {
        if value.is_finite() {
            self.out.push_str(&value.to_string());
        } else {
            self.out.push_str("null");
        }
        self
    }

    fn opt<T>(&mut self, value: Option<T>, f: impl FnOnce(&mut Self, T) -> &mut Self) -> &mut Self {
        match value {
            Some(value) => f(self, value),
            None => self.raw("null"),
        }
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.out.push_str(&value.to_string());
        self
    }

    fn i32(&mut self, value: i32) -> &mut Self {
        self.out.push_str(&value.to_string());
        self
    }

    fn bool(&mut self, value: bool) -> &mut Self {
        self.raw(if value { "true" } else { "false" })
    }

    fn color(&mut self, color: [u8; 4]) -> &mut Self {
        self.raw(&format!("[{},{},{},{}]", color[0], color[1], color[2], color[3]))
    }

    fn rect(&mut self, rect: [f32; 4]) -> &mut Self {
        self.object(|j| {
            j.key("x").f32(rect[0]);
            j.key("y").f32(rect[1]);
            j.key("w").f32(rect[2]);
            j.key("h").f32(rect[3]);
        })
    }

    fn edges(&mut self, edges: [f32; 4]) -> &mut Self {
        self.object(|j| {
            j.key("top").f32(edges[0]);
            j.key("right").f32(edges[1]);
            j.key("bottom").f32(edges[2]);
            j.key("left").f32(edges[3]);
        })
    }
}

pub(crate) fn print_style_manifest() {
    let mut j = Json::new();
    j.array(apus_style::STYLE_PROPERTIES, |j, prop| {
        j.object(|j| {
            j.key("name").string(prop.name);
            j.key("syntax").string(prop.syntax);
            j.key("example").string(prop.example);
        });
    });
    println!("{}", j.out);
}

fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_style_json(j: &mut Json, style: &Style) {
    j.object(|j| {
        j.key("display").string(&css_keyword(&format!("{:?}", style.display)));
        j.key("position").string(&css_keyword(&format!("{:?}", style.position)));
        j.key("flex_direction").string(&css_keyword(&format!("{:?}", style.flex_direction)));
        j.key("flex_wrap").string(&css_keyword(&format!("{:?}", style.flex_wrap)));
        j.key("align_items").string(&css_keyword(&format!("{:?}", style.align_items)));
        j.key("justify_content").string(&css_keyword(&format!("{:?}", style.justify_content)));
        j.key("overflow").string(&css_keyword(&format!("{:?}", style.overflow)));
        j.key("gap").f32(style.gap);
        j.key("flex_grow").f32(style.flex_grow);
        j.key("flex_shrink").f32(style.flex_shrink);
        j.key("opacity").f32(style.opacity);
        j.key("border_radius").f32(style.border_radius);
        j.key("padding").edges([style.padding.top, style.padding.right, style.padding.bottom, style.padding.left]);
        j.key("margin").edges([style.margin.top, style.margin.right, style.margin.bottom, style.margin.left]);
        j.key("top").opt(style.top, Json::f32);
        j.key("left").opt(style.left, Json::f32);
        j.key("right").opt(style.right, Json::f32);
        j.key("bottom").opt(style.bottom, Json::f32);
        j.key("font_size").opt(style.font_size, Json::f32);
        j.key("font_family").string(&css_keyword(&format!("{:?}", style.font_family)));
        j.key("font_weight").string(&css_keyword(&format!("{:?}", style.font_weight)));
        j.key("text_align").string(&css_keyword(&format!("{:?}", style.text_align)));
        j.key("object_fit").string(&css_keyword(&format!("{:?}", style.object_fit)));
        j.key("cursor").string(&css_keyword(&format!("{:?}", style.cursor)));
        j.key("user_select").string(&css_keyword(&format!("{:?}", style.user_select)));
        j.key("grid_template_columns").array(&style.grid_template_columns, |j, track| {
            j.string(&grid_track_string(track));
        });
        j.key("grid_template_rows").array(&style.grid_template_rows, |j, track| {
            j.string(&grid_track_string(track));
        });
        j.key("grid_column_span").u32(style.grid_column_span);
        j.key("grid_row_span").u32(style.grid_row_span);
        j.key("outline_width").f32(style.outline_width);
        j.key("outline_color").opt(style.outline_color.map(|c| c.to_array()), Json::color);
        j.key("z_index").i32(style.z_index);
    });
}

pub(crate) fn layout_dump_json(nodes: &[LayoutDumpNode]) -> String {
    let mut j = Json::new();
    j.array(nodes, |j, node| {
        j.object(|j| {
            j.key("id").u32(node.id);
            j.key("kind").string(node.kind);
            j.key("rect").rect(node.rect);
            j.key("clip").opt(node.clip, Json::rect);
            j.key("scroll_y").f32(node.scroll_y);
            if let Some(text) = &node.text {
                j.key("text").string(text);
            }
        });
    });
    j.raw("\n");
    j.out
}

pub(crate) fn tree_dump_json(snapshots: &[NodeSnapshot]) -> String {
    let mut j = Json::new();
    j.array(snapshots, |j, node| {
        j.object(|j| {
            j.key("id").u32(node.id.0);
            j.key("kind").string(node_kind_name(node.kind));
            j.key("parent").opt(node.parent.map(|parent| parent.0), Json::u32);
            j.key("children").array(&node.children, |j, child| {
                j.u32(child.0);
            });
            if let Some(text) = &node.text {
                j.key("text").string(text);
            }
            if let Some(placeholder) = &node.placeholder {
                j.key("placeholder").string(placeholder);
            }
            if let Some(src) = &node.src {
                j.key("src").string(src);
            }
            j.key("multiline").bool(node.multiline);
            j.key("scroll_y").f32(node.scroll_y);
            j.key("disabled").bool(node.disabled);
            if let Some(role) = &node.role {
                j.key("role").string(role);
            }
            if !node.aria.is_empty() {
                j.key("aria").object(|j| {
                    for (k, v) in &node.aria {
                        j.key(k).string(v);
                    }
                });
            }
            j.key("events").array(&node.events, |j, (event, _)| {
                j.string(event_name(*event));
            });
            j.key("style");
            write_style_json(j, &node.style);
        });
    });
    j.raw("\n");
    j.out
}

pub(crate) fn commands_dump_json(cmds: &[DrawCmd]) -> String {
    let mut j = Json::new();
    j.array(cmds, write_command_json);
    j.raw("\n");
    j.out
}

fn write_command_json(j: &mut Json, cmd: &DrawCmd) {
    j.object(|j| match cmd {
        DrawCmd::Clear(color) => {
            j.key("type").string("Clear");
            j.key("color").color(*color);
        }
        DrawCmd::PushClip(rect) => {
            j.key("type").string("PushClip");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
        }
        DrawCmd::PushClipRounded { rect, radius } => {
            j.key("type").string("PushClipRounded");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("radius").f32(*radius);
        }
        DrawCmd::PopClip => {
            j.key("type").string("PopClip");
        }
        DrawCmd::FillRect { rect, color, radius } => {
            j.key("type").string("FillRect");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("color").color(*color);
            j.key("radius").f32(*radius);
        }
        DrawCmd::FillGradientRect { rect, start_color, end_color, angle_deg, radius } => {
            j.key("type").string("FillGradientRect");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("start_color").color(*start_color);
            j.key("end_color").color(*end_color);
            j.key("angle_deg").f32(*angle_deg);
            j.key("radius").f32(*radius);
        }
        DrawCmd::StrokeRect { rect, color, width, radius } => {
            j.key("type").string("StrokeRect");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("color").color(*color);
            j.key("width").f32(*width);
            j.key("radius").f32(*radius);
        }
        DrawCmd::BoxShadow { rect, offset_x, offset_y, blur, color, radius } => {
            j.key("type").string("BoxShadow");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("offset_x").f32(*offset_x);
            j.key("offset_y").f32(*offset_y);
            j.key("blur").f32(*blur);
            j.key("color").color(*color);
            j.key("radius").f32(*radius);
        }
        DrawCmd::Image { rect, src, radius, object_fit, opacity } => {
            j.key("type").string("Image");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("src").string(src);
            j.key("radius").f32(*radius);
            j.key("object_fit").string(match object_fit {
                ObjectFit::Cover => "cover",
                ObjectFit::Contain => "contain",
                ObjectFit::Fill => "fill",
            });
            j.key("opacity").f32(*opacity);
        }
        DrawCmd::Text(run) => {
            j.key("type").string("Text");
            j.key("x").f32(run.x);
            j.key("y").f32(run.y);
            j.key("text").string(&run.text);
            j.key("font_size").f32(run.font_size);
            j.key("font_family").string(match run.font_family {
                FontFamily::SansSerif => "sans-serif",
                FontFamily::Monospace => "monospace",
            });
            j.key("font_weight").string(match run.font_weight {
                FontWeight::Normal => "normal",
                FontWeight::Bold => "bold",
            });
            j.key("color").color(run.color);
            j.key("max_width").opt(run.max_width, Json::f32);
            j.key("align").string(match run.align {
                TextAlign::Start => "start",
                TextAlign::Center => "center",
                TextAlign::End => "end",
            });
        }
    });
}
