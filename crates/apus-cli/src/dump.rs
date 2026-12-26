use apus_gpu::{DrawCmd, Rect};
use apus_runtime::NodeSnapshot;
use apus_style::{Color, GridTrack, Style};

pub(crate) struct LayoutDumpNode<'a> {
    pub source: Option<&'a str>,
    pub id: u32,
    pub kind: &'static str,
    pub rect: [f32; 4],
    pub clip: Option<[f32; 4]>,
    pub scroll_y: f32,
    pub text: Option<String>,
}

fn css_keyword(debug: &str) -> String {
    match debug {
        "NoWrap" => return "nowrap".into(),
        "SansSerif" => return "sans-serif".into(),
        _ => {}
    }
    let mut out = String::new();
    for (i, ch) in debug.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

struct Json(String);

impl Json {
    fn new() -> Self {
        Self(String::new())
    }

    fn open(&mut self, bracket: char, f: impl FnOnce(&mut Self)) {
        self.0.push(bracket);
        f(self);
        self.0.push(if bracket == '{' { '}' } else { ']' });
    }

    fn key(&mut self, name: &str) {
        if !self.0.ends_with(['{', '[']) {
            self.0.push(',');
        }
        self.0.push('"');
        self.0.push_str(name);
        self.0.push_str("\":");
    }

    fn raw(&mut self, v: &str) -> &mut Self {
        self.0.push_str(v);
        self
    }

    fn s(&mut self, name: &str, v: &str) -> &mut Self {
        self.key(name);
        write_json_string(&mut self.0, v);
        self
    }

    fn kw(&mut self, name: &str, v: impl std::fmt::Debug) -> &mut Self {
        self.s(name, &css_keyword(&format!("{v:?}")))
    }

    fn f(&mut self, name: &str, v: f32) -> &mut Self {
        self.key(name);
        self.num(v)
    }

    fn num(&mut self, v: f32) -> &mut Self {
        let text = if v.is_finite() { v.to_string() } else { "null".into() };
        self.raw(&text)
    }

    fn scalar(&mut self, name: &str, value: impl std::fmt::Display) -> &mut Self {
        self.key(name);
        self.raw(&value.to_string())
    }

    fn col(&mut self, name: &str, c: [u8; 4]) -> &mut Self {
        self.key(name);
        self.color(c)
    }

    fn color(&mut self, c: [u8; 4]) -> &mut Self {
        self.raw(&format!("[{},{},{},{}]", c[0], c[1], c[2], c[3]))
    }

    fn opt<T>(&mut self, name: &str, v: Option<T>, f: impl FnOnce(&mut Self, T)) -> &mut Self {
        self.key(name);
        match v {
            Some(v) => f(self, v),
            None => {
                self.raw("null");
            }
        }
        self
    }

    fn optf(&mut self, name: &str, v: Option<f32>) -> &mut Self {
        self.opt(name, v, |j, x| {
            j.num(x);
        })
    }

    fn optstr(&mut self, name: &str, v: Option<&str>) -> &mut Self {
        if let Some(s) = v {
            self.s(name, s);
        }
        self
    }

    fn s_val(&mut self, v: &str) -> &mut Self {
        write_json_string(&mut self.0, v);
        self
    }

    fn arr<T>(&mut self, name: &str, items: &[T], mut f: impl FnMut(&mut Self, &T)) -> &mut Self {
        if !name.is_empty() {
            self.key(name);
        }
        self.0.push('[');
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.0.push(',');
            }
            f(self, item);
        }
        self.0.push(']');
        self
    }

    fn rect(&mut self, name: &str, r: [f32; 4]) -> &mut Self {
        self.key(name);
        self.open('{', |j| {
            for (k, v) in ["x", "y", "w", "h"].into_iter().zip(r) {
                j.f(k, v);
            }
        });
        self
    }

    fn done(self) -> String {
        self.0 + "\n"
    }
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

macro_rules! fields {
    ($j:expr; $($m:ident $name:literal = $v:expr),* $(,)?) => {{
        $( $j.$m($name, $v); )*
    }};
}

pub(crate) fn print_style_manifest() {
    let mut j = Json::new();
    j.arr("", apus_style::STYLE_PROPERTIES, |j, prop| {
        j.open('{', |j| {
            j.s("name", prop.name).s("syntax", prop.syntax).s("example", prop.example);
        });
    });
    println!("{}", j.0);
}

fn write_style_json(j: &mut Json, style: &Style) {
    let (l, p) = (&style.layout, &style.paint);
    j.open('{', |j| {
        fields!(j;
            kw "display" = l.display,
            kw "position" = l.position,
            kw "flex_direction" = l.flex_direction,
            kw "flex_wrap" = l.flex_wrap,
            kw "align_items" = l.align_items,
            kw "justify_content" = l.justify_content,
            kw "overflow" = l.overflow,
            f "gap" = l.gap,
            f "flex_grow" = l.flex_grow,
            f "flex_shrink" = l.flex_shrink,
            f "opacity" = p.opacity,
            f "border_radius" = l.border_radius,
        );
        for (name, e) in [
            ("padding", [l.padding.top, l.padding.right, l.padding.bottom, l.padding.left]),
            ("margin", [l.margin.top, l.margin.right, l.margin.bottom, l.margin.left]),
        ] {
            j.key(name);
            j.open('{', |j| {
                for (side, v) in ["top", "right", "bottom", "left"].into_iter().zip(e) {
                    j.f(side, v);
                }
            });
        }
        fields!(j;
            optf "top" = l.top,
            optf "left" = l.left,
            optf "right" = l.right,
            optf "bottom" = l.bottom,
            optf "font_size" = l.font_size,
            optf "line_height" = l.line_height,
            f "letter_spacing" = l.letter_spacing,
            kw "font_family" = l.font_family,
            kw "font_weight" = l.font_weight,
            kw "text_align" = p.text_align,
            kw "object_fit" = p.object_fit,
            kw "cursor" = p.cursor,
            kw "user_select" = p.user_select,
        );
        j.s("text_overflow", if l.truncate { "ellipsis" } else { "clip" });
        let track = |j: &mut Json, t: &GridTrack| {
            let s = match t {
                GridTrack::Px(v) => format!("{v}px"),
                GridTrack::Percent(v) => format!("{v}%"),
                GridTrack::Fr(v) => format!("{v}fr"),
                GridTrack::Auto => "auto".into(),
            };
            j.s_val(&s);
        };
        j.arr("grid_template_columns", &l.grid_template_columns, track);
        j.arr("grid_template_rows", &l.grid_template_rows, track);
        fields!(j; scalar "grid_column_span" = l.grid_column_span, scalar "grid_row_span" = l.grid_row_span, f "outline_width" = p.outline_width);
        j.opt("outline_color", p.outline_color.map(Color::to_array), |j, c| { j.color(c); });
        j.scalar("z_index", l.z_index);
    });
}

pub(crate) fn layout_dump_json(nodes: &[LayoutDumpNode<'_>]) -> String {
    let mut j = Json::new();
    j.arr("", nodes, |j, node| {
        j.open('{', |j| {
            fields!(j; scalar "id" = node.id, s "kind" = node.kind);
            j.optstr("source", node.source);
            j.rect("rect", node.rect);
            j.opt("clip", node.clip, |j, r| {
                j.open('{', |j| {
                    for (k, v) in ["x", "y", "w", "h"].into_iter().zip(r) {
                        j.f(k, v);
                    }
                });
            });
            j.f("scroll_y", node.scroll_y);
            j.optstr("text", node.text.as_deref());
        });
    });
    j.done()
}

pub(crate) fn tree_dump_json(snapshots: &[NodeSnapshot]) -> String {
    let mut j = Json::new();
    j.arr("", snapshots, |j, node| {
        j.open('{', |j| {
            fields!(j; scalar "id" = node.id.0, s "kind" = node.kind.as_str());
            j.opt("parent", node.parent.map(|p| p.0), |j, v| {
                j.raw(&v.to_string());
            });
            j.arr("children", &node.children, |j, c| {
                j.raw(&c.0.to_string());
            });
            fields!(j;
                optstr "text" = node.text.as_deref(),
                optstr "placeholder" = node.placeholder.as_deref(),
                optstr "src" = node.src.as_deref(),
                scalar "multiline" = node.multiline,
                f "scroll_y" = node.scroll_y,
                scalar "disabled" = node.disabled,
                optstr "role" = node.role.as_deref(),
            );
            for (name, attrs) in [("aria", &node.aria), ("data", &node.data)] {
                if attrs.is_empty() {
                    continue;
                }
                j.key(name);
                j.open('{', |j| {
                    for (k, v) in attrs {
                        j.s(k, v);
                    }
                });
            }
            j.arr("events", &node.events, |j, (event, _)| {
                j.s_val(event.as_str());
            });
            j.key("style");
            write_style_json(j, &node.style);
        });
    });
    j.done()
}

pub(crate) fn commands_dump_json(cmds: &[DrawCmd]) -> String {
    let mut j = Json::new();
    j.arr("", cmds, |j, cmd| {
        j.open('{', |j| write_command_json(j, cmd));
    });
    j.done()
}

fn write_command_json(j: &mut Json, cmd: &DrawCmd) {
    let rect = |j: &mut Json, r: &Rect| {
        j.rect("rect", [r.x, r.y, r.w, r.h]);
    };
    fn named<'a>(j: &'a mut Json, s: &str) -> &'a mut Json {
        j.s("type", s)
    }
    match cmd {
        DrawCmd::Clear(c) => {
            named(j, "Clear").col("color", *c);
        }
        DrawCmd::PushClip(r) => {
            named(j, "PushClip");
            rect(j, r);
        }
        DrawCmd::PushClipRounded { rect: r, radius } => {
            named(j, "PushClipRounded");
            rect(j, r);
            j.f("radius", *radius);
        }
        DrawCmd::PopClip => {
            named(j, "PopClip");
        }
        DrawCmd::FillRect { rect: r, color, radius } => {
            named(j, "FillRect");
            rect(j, r);
            j.col("color", *color).f("radius", *radius);
        }
        DrawCmd::FillGradientRect { rect: r, start_color, end_color, angle_deg, radius } => {
            named(j, "FillGradientRect");
            rect(j, r);
            j.col("start_color", *start_color).col("end_color", *end_color);
            j.f("angle_deg", *angle_deg).f("radius", *radius);
        }
        DrawCmd::StrokeRect { rect: r, color, width, radius } => {
            named(j, "StrokeRect");
            rect(j, r);
            j.col("color", *color).f("width", *width).f("radius", *radius);
        }
        DrawCmd::BoxShadow { rect: r, offset_x, offset_y, blur, color, radius } => {
            named(j, "BoxShadow");
            rect(j, r);
            j.f("offset_x", *offset_x).f("offset_y", *offset_y).f("blur", *blur);
            j.col("color", *color).f("radius", *radius);
        }
        DrawCmd::Image { rect: r, src, radius, object_fit, opacity } => {
            named(j, "Image");
            rect(j, r);
            j.s("src", src).f("radius", *radius);
            j.kw("object_fit", object_fit);
            j.f("opacity", *opacity);
        }
        DrawCmd::Text(run) => {
            named(j, "Text");
            j.f("x", run.x).f("y", run.y).s("text", &run.text).f("font_size", run.font_size);
            j.kw("font_family", run.font_family);
            j.kw("font_weight", run.font_weight);
            j.col("color", run.color);
            j.optf("max_width", run.max_width);
            j.kw("align", run.align);
        }
    }
}
