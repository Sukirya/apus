#![forbid(unsafe_code)]

use std::fmt;

/// Straight-alpha RGBA8 color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    /// Parses `#rgb`, `#rrggbb`, or `#rrggbbaa` (leading `#` optional).
    pub fn parse_hex(s: &str) -> Option<Color> {
        let h = s.trim().strip_prefix('#').unwrap_or(s.trim());
        let nibble = |c: u8| (c as char).to_digit(16).map(|d| (d * 17) as u8);
        let byte = |hi: u8, lo: u8| -> Option<u8> {
            let hi = (hi as char).to_digit(16)? as u8;
            let lo = (lo as char).to_digit(16)? as u8;
            Some(hi * 16 + lo)
        };
        let b = h.as_bytes();
        let (r, g, b, a) = match b.len() {
            3 => (nibble(b[0])?, nibble(b[1])?, nibble(b[2])?, 255),
            6 => (byte(b[0], b[1])?, byte(b[2], b[3])?, byte(b[4], b[5])?, 255),
            8 => (byte(b[0], b[1])?, byte(b[2], b[3])?, byte(b[4], b[5])?, byte(b[6], b[7])?),
            _ => return None,
        };
        Some(Color { r, g, b, a })
    }

    pub fn to_array(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dimension {
    Px(f32),
    Percent(f32),
    Auto,
}

impl Dimension {
    pub fn parse(s: &str) -> Option<Dimension> {
        let s = s.trim();
        if s == "auto" {
            return Some(Dimension::Auto);
        }
        if let Some(v) = s.strip_suffix("px") {
            return v.trim().parse::<f32>().ok().map(Dimension::Px);
        }
        if let Some(v) = s.strip_suffix('%') {
            return v.trim().parse::<f32>().ok().map(Dimension::Percent);
        }
        if s == "0" {
            return Some(Dimension::Px(0.0));
        }
        None
    }

    pub fn px(self) -> Option<f32> {
        match self {
            Dimension::Px(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridTrack {
    Px(f32),
    Percent(f32),
    Fr(f32),
    Auto,
}

impl GridTrack {
    pub fn parse(s: &str) -> Option<GridTrack> {
        let s = s.trim();
        if s == "auto" {
            return Some(GridTrack::Auto);
        }
        if s == "0" {
            return Some(GridTrack::Px(0.0));
        }
        let number = |v: &str| -> Option<f32> {
            let n = v.trim().parse::<f32>().ok()?;
            (n.is_finite() && n >= 0.0).then_some(n)
        };
        if let Some(v) = s.strip_suffix("px") {
            return number(v).map(GridTrack::Px);
        }
        if let Some(v) = s.strip_suffix('%') {
            return number(v).map(GridTrack::Percent);
        }
        if let Some(v) = s.strip_suffix("fr") {
            return number(v).map(GridTrack::Fr);
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexWrap {
    NoWrap,
    Wrap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignItems {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JustifyContent {
    Start,
    Center,
    End,
    SpaceBetween,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Relative,
    Absolute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overflow {
    Visible,
    Hidden,
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Auto,
    Default,
    Pointer,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserSelect {
    None,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontFamily {
    SansSerif,
    Monospace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontWeight {
    Normal,
    Bold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectFit {
    Cover,
    Contain,
    Fill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollStick {
    None,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionEasing {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionSpec {
    pub duration_ms: u32,
    pub easing: TransitionEasing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearGradient {
    pub angle_deg: f32,
    pub start: Color,
    pub end: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub color: Color,
}

/// Four-sided edge lengths (padding/margin), in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    pub fn all(v: f32) -> Edges {
        Edges { top: v, right: v, bottom: v, left: v }
    }
    pub fn xy(x: f32, y: f32) -> Edges {
        Edges { top: y, right: x, bottom: y, left: x }
    }
    pub fn horizontal(&self) -> f32 {
        self.left + self.right
    }
    pub fn vertical(&self) -> f32 {
        self.top + self.bottom
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BorderEdge {
    pub width: f32,
    pub color: Option<Color>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Borders {
    pub top: BorderEdge,
    pub right: BorderEdge,
    pub bottom: BorderEdge,
    pub left: BorderEdge,
}

impl Borders {
    pub fn uniform(width: f32, color: Option<Color>) -> Self {
        let edge = BorderEdge { width, color };
        Self { top: edge, right: edge, bottom: edge, left: edge }
    }

    pub fn set_all(&mut self, edge: BorderEdge) {
        *self = Self::uniform(edge.width, edge.color);
    }

    pub fn uniform_edge(&self) -> Option<BorderEdge> {
        let edge = self.top;
        if edge.width <= 0.0 || edge.color.is_none() {
            return None;
        }
        (self.right == edge && self.bottom == edge && self.left == edge).then_some(edge)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub display: Display,
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub align_items: AlignItems,
    pub justify_content: JustifyContent,
    pub width: Option<Dimension>,
    pub height: Option<Dimension>,
    pub min_width: Option<Dimension>,
    pub min_height: Option<Dimension>,
    pub max_width: Option<Dimension>,
    pub max_height: Option<Dimension>,
    pub padding: Edges,
    pub margin: Edges,
    pub gap: f32,
    pub grid_template_columns: Vec<GridTrack>,
    pub grid_template_rows: Vec<GridTrack>,
    pub grid_column_span: u32,
    pub grid_row_span: u32,
    pub background: Option<Color>,
    pub hover_background: Option<Color>,
    pub active_background: Option<Color>,
    pub background_gradient: Option<LinearGradient>,
    pub color: Option<Color>,
    pub border_radius: f32,
    pub borders: Borders,
    pub outline_width: f32,
    pub outline_color: Option<Color>,
    pub box_shadow: Option<BoxShadow>,
    pub opacity: f32,
    pub cursor: Cursor,
    pub z_index: i32,
    pub disabled: bool,
    pub user_select: UserSelect,
    pub font_size: Option<f32>,
    pub font_family: FontFamily,
    pub font_weight: FontWeight,
    pub object_fit: ObjectFit,
    pub scroll_stick: ScrollStick,
    pub text_align: TextAlign,
    pub transition: Option<TransitionSpec>,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub position: Position,
    pub top: Option<f32>,
    pub left: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub overflow: Overflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Flex,
    Grid,
    None,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_wrap: FlexWrap::NoWrap,
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Start,
            width: None,
            height: None,
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
            padding: Edges::default(),
            margin: Edges::default(),
            gap: 0.0,
            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_column_span: 1,
            grid_row_span: 1,
            background: None,
            hover_background: None,
            active_background: None,
            background_gradient: None,
            color: None,
            border_radius: 0.0,
            borders: Borders::default(),
            outline_width: 0.0,
            outline_color: None,
            box_shadow: None,
            opacity: 1.0,
            cursor: Cursor::Auto,
            z_index: 0,
            disabled: false,
            user_select: UserSelect::None,
            font_size: None,
            font_family: FontFamily::SansSerif,
            font_weight: FontWeight::Normal,
            object_fit: ObjectFit::Cover,
            scroll_stick: ScrollStick::None,
            text_align: TextAlign::Start,
            transition: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            position: Position::Relative,
            top: None,
            left: None,
            right: None,
            bottom: None,
            overflow: Overflow::Visible,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleError {
    pub property: String,
    pub message: String,
}

impl fmt::Display for StyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "style `{}`: {}", self.property, self.message)
    }
}

impl std::error::Error for StyleError {}

/// A style property accepted by [`Style::set`], with its value grammar and a valid example.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleProperty {
    pub name: &'static str,
    pub syntax: &'static str,
    pub example: &'static str,
}

/// Single source of truth for accepted style property names, grammars, and examples.
/// Aliases are listed in `syntax` as `alias: <name>`.
pub const STYLE_PROPERTIES: &[StyleProperty] = &[
    StyleProperty { name: "display", syntax: "flex | grid | none", example: "flex" },
    StyleProperty { name: "flex-direction", syntax: "row | column", example: "row" },
    StyleProperty { name: "flex-wrap", syntax: "nowrap | wrap", example: "wrap" },
    StyleProperty { name: "align-items", syntax: "flex-start | start | center | flex-end | end | stretch", example: "center" },
    StyleProperty { name: "justify-content", syntax: "flex-start | start | center | flex-end | end | space-between", example: "space-between" },
    StyleProperty { name: "width", syntax: "<n>px | <n>% | auto | 0", example: "100%" },
    StyleProperty { name: "height", syntax: "<n>px | <n>% | auto | 0", example: "48px" },
    StyleProperty { name: "min-width", syntax: "<n>px | <n>% | auto | 0", example: "120px" },
    StyleProperty { name: "min-height", syntax: "<n>px | <n>% | auto | 0", example: "32px" },
    StyleProperty { name: "max-width", syntax: "<n>px | <n>% | auto | 0", example: "480px" },
    StyleProperty { name: "max-height", syntax: "<n>px | <n>% | auto | 0", example: "240px" },
    StyleProperty { name: "padding", syntax: "<px> | <vertical> <horizontal> | <top> <right> <bottom> <left>", example: "8px 16px" },
    StyleProperty { name: "margin", syntax: "<px> | <vertical> <horizontal> | <top> <right> <bottom> <left>", example: "0px 8px" },
    StyleProperty { name: "gap", syntax: "<px>", example: "12px" },
    StyleProperty { name: "background", syntax: "#rgb | #rrggbb | #rrggbbaa | linear-gradient([<angle>deg | to <side>,] <color>, <color>); alias: background-color", example: "linear-gradient(135deg, #2563eb, #7c3aed)" },
    StyleProperty { name: "color", syntax: "#rgb | #rrggbb | #rrggbbaa", example: "#ffffff" },
    StyleProperty { name: "border-radius", syntax: "<px>", example: "12px" },
    StyleProperty { name: "border-width", syntax: "<px>", example: "1px" },
    StyleProperty { name: "border-color", syntax: "#rgb | #rrggbb | #rrggbbaa", example: "#334155" },
    StyleProperty { name: "border", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "border-top", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "border-right", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "border-bottom", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "border-left", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "box-shadow", syntax: "none | <ox> <oy> <blur> <color>", example: "0px 4px 12px #00000044" },
    StyleProperty { name: "hover-background", syntax: "#rgb | #rrggbb | #rrggbbaa", example: "#1e293b" },
    StyleProperty { name: "active-background", syntax: "#rgb | #rrggbb | #rrggbbaa", example: "#334155" },
    StyleProperty { name: "cursor", syntax: "auto | default | pointer | text", example: "pointer" },
    StyleProperty { name: "user-select", syntax: "none | text", example: "text" },
    StyleProperty { name: "opacity", syntax: "<number 0..1>", example: "0.5" },
    StyleProperty { name: "font-size", syntax: "<px>", example: "16px" },
    StyleProperty { name: "font-family", syntax: "sans-serif | sans | system-ui | monospace | mono | code", example: "sans-serif" },
    StyleProperty { name: "font-weight", syntax: "normal | 400 | bold | 600 | 700", example: "bold" },
    StyleProperty { name: "object-fit", syntax: "cover | contain | fill", example: "cover" },
    StyleProperty { name: "scroll-stick", syntax: "none | bottom", example: "bottom" },
    StyleProperty { name: "transition", syntax: "none | [<property>] <duration> [linear | ease-in | ease-out | ease | ease-in-out]; <duration> = <n>ms | <n>s", example: "200ms ease-out" },
    StyleProperty { name: "text-align", syntax: "left | start | center | right | end", example: "center" },
    StyleProperty { name: "flex-grow", syntax: "<number>", example: "1" },
    StyleProperty { name: "flex-shrink", syntax: "<number>", example: "0" },
    StyleProperty { name: "position", syntax: "relative | absolute", example: "absolute" },
    StyleProperty { name: "top", syntax: "<px>", example: "12px" },
    StyleProperty { name: "left", syntax: "<px>", example: "0px" },
    StyleProperty { name: "right", syntax: "<px>", example: "8px" },
    StyleProperty { name: "bottom", syntax: "<px>", example: "4px" },
    StyleProperty { name: "overflow", syntax: "visible | hidden | scroll | auto", example: "hidden" },
    StyleProperty { name: "grid-template-columns", syntax: "<track>+; <track> = <n>px | <n>% | <n>fr | auto | 0", example: "1fr 2fr" },
    StyleProperty { name: "grid-template-rows", syntax: "<track>+; <track> = <n>px | <n>% | <n>fr | auto | 0", example: "auto 48px" },
    StyleProperty { name: "grid-column", syntax: "span <n>", example: "span 2" },
    StyleProperty { name: "grid-row", syntax: "span <n>", example: "span 2" },
    StyleProperty { name: "z-index", syntax: "<integer>", example: "10" },
    StyleProperty { name: "outline", syntax: "none | <px> <color> | <px> solid <color>", example: "2px solid #ff8800" },
    StyleProperty { name: "outline-width", syntax: "<px>", example: "2px" },
    StyleProperty { name: "outline-color", syntax: "#rgb | #rrggbb | #rrggbbaa", example: "#ff8800" },
    StyleProperty { name: "disabled", syntax: "true | false", example: "true" },
];

fn err(property: &str, message: impl Into<String>) -> StyleError {
    StyleError { property: property.to_string(), message: message.into() }
}

fn unsupported(property: &str, value: &str) -> StyleError {
    err(property, format!("unsupported {property} `{value}`"))
}

fn parse_px(property: &str, value: &str) -> Result<f32, StyleError> {
    match Dimension::parse(value) {
        Some(Dimension::Px(v)) => Ok(v),
        Some(_) => Err(err(property, format!("only px is supported, got `{value}`"))),
        None => Err(err(property, format!("invalid length `{value}`"))),
    }
}

fn parse_f32(property: &str, value: &str) -> Result<f32, StyleError> {
    value.trim().parse::<f32>().map_err(|_| err(property, format!("invalid number `{value}`")))
}

fn parse_color(property: &str, value: &str) -> Result<Color, StyleError> {
    Color::parse_hex(value).ok_or_else(|| err(property, format!("unsupported color `{value}`")))
}

fn parse_edges(property: &str, value: &str) -> Result<Edges, StyleError> {
    let lengths: Vec<f32> = value.split_whitespace().map(|p| parse_px(property, p)).collect::<Result<_, _>>()?;
    match lengths.as_slice() {
        [a] => Ok(Edges::all(*a)),
        [y, x] => Ok(Edges::xy(*x, *y)),
        [t, x, b, l] => Ok(Edges { top: *t, right: *x, bottom: *b, left: *l }),
        _ => Err(err(property, format!("expected 1, 2, or 4 lengths, got `{value}`"))),
    }
}

impl Style {
    pub fn set(&mut self, property: &str, value: &str) -> Result<(), StyleError> {
        let value = value.trim();
        match property {
            "display" => {
                self.display = match value {
                    "flex" => Display::Flex,
                    "grid" => Display::Grid,
                    "none" => Display::None,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "flex-direction" => {
                self.flex_direction = match value {
                    "row" => FlexDirection::Row,
                    "column" => FlexDirection::Column,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "flex-wrap" => {
                self.flex_wrap = match value {
                    "nowrap" => FlexWrap::NoWrap,
                    "wrap" => FlexWrap::Wrap,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "align-items" => {
                self.align_items = match value {
                    "flex-start" | "start" => AlignItems::Start,
                    "center" => AlignItems::Center,
                    "flex-end" | "end" => AlignItems::End,
                    "stretch" => AlignItems::Stretch,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "justify-content" => {
                self.justify_content = match value {
                    "flex-start" | "start" => JustifyContent::Start,
                    "center" => JustifyContent::Center,
                    "flex-end" | "end" => JustifyContent::End,
                    "space-between" => JustifyContent::SpaceBetween,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "width" => self.width = Some(parse_dim(property, value)?),
            "height" => self.height = Some(parse_dim(property, value)?),
            "min-width" => self.min_width = Some(parse_dim(property, value)?),
            "min-height" => self.min_height = Some(parse_dim(property, value)?),
            "max-width" => self.max_width = Some(parse_dim(property, value)?),
            "max-height" => self.max_height = Some(parse_dim(property, value)?),
            "padding" => self.padding = parse_edges(property, value)?,
            "margin" => self.margin = parse_edges(property, value)?,
            "gap" => self.gap = parse_px(property, value)?,
            "grid-template-columns" => {
                self.grid_template_columns = parse_grid_tracks(property, value)?;
            }
            "grid-template-rows" => {
                self.grid_template_rows = parse_grid_tracks(property, value)?;
            }
            "grid-column" => self.grid_column_span = parse_grid_span(property, value)?,
            "grid-row" => self.grid_row_span = parse_grid_span(property, value)?,
            "background" | "background-color" => {
                if let Some(grad) = parse_linear_gradient(value) {
                    self.background_gradient = Some(grad);
                    self.background = None;
                } else {
                    self.background = Some(parse_color(property, value)?);
                    self.background_gradient = None;
                }
            }
            "color" => self.color = Some(parse_color(property, value)?),
            "border-radius" => self.border_radius = parse_px(property, value)?,
            "border-width" => {
                let width = parse_px(property, value)?.max(0.0);
                for edge in
                    [&mut self.borders.top, &mut self.borders.right, &mut self.borders.bottom, &mut self.borders.left]
                {
                    edge.width = width;
                }
            }
            "border-color" => {
                let color = parse_color(property, value)?;
                for edge in
                    [&mut self.borders.top, &mut self.borders.right, &mut self.borders.bottom, &mut self.borders.left]
                {
                    edge.color = Some(color);
                }
            }
            "border" => self.borders.set_all(parse_border_edge(property, value)?),
            "border-top" => self.borders.top = parse_border_edge(property, value)?,
            "border-right" => self.borders.right = parse_border_edge(property, value)?,
            "border-bottom" => self.borders.bottom = parse_border_edge(property, value)?,
            "border-left" => self.borders.left = parse_border_edge(property, value)?,
            "box-shadow" => {
                self.box_shadow = match value {
                    "none" => None,
                    _ => Some(parse_box_shadow(property, value)?),
                };
            }
            "hover-background" => {
                self.hover_background = Some(parse_color(property, value)?);
            }
            "active-background" => {
                self.active_background = Some(parse_color(property, value)?);
            }
            "outline" => {
                if value == "none" {
                    self.outline_width = 0.0;
                    self.outline_color = None;
                } else {
                    let (width, color) = parse_outline(property, value)?;
                    self.outline_width = width;
                    self.outline_color = Some(color);
                }
            }
            "outline-width" => {
                self.outline_width = parse_outline_width(property, value)?;
            }
            "outline-color" => {
                self.outline_color = Some(parse_color(property, value)?);
            }
            "z-index" => {
                self.z_index = value.parse::<i32>().map_err(|_| err(property, format!("invalid integer `{value}`")))?;
            }
            "disabled" => {
                self.disabled = match value {
                    "true" => true,
                    "false" => false,
                    _ => return Err(err(property, format!("expected `true` or `false`, got `{value}`"))),
                };
            }
            "cursor" => {
                self.cursor = match value {
                    "auto" => Cursor::Auto,
                    "default" => Cursor::Default,
                    "pointer" => Cursor::Pointer,
                    "text" => Cursor::Text,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "user-select" => {
                self.user_select = match value {
                    "none" => UserSelect::None,
                    "text" => UserSelect::Text,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "opacity" => self.opacity = parse_f32(property, value)?.clamp(0.0, 1.0),
            "font-size" => self.font_size = Some(parse_px(property, value)?),
            "font-family" => {
                self.font_family = match value {
                    "sans-serif" | "sans" | "system-ui" => FontFamily::SansSerif,
                    "monospace" | "mono" | "code" => FontFamily::Monospace,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "font-weight" => {
                self.font_weight = match value {
                    "normal" | "400" => FontWeight::Normal,
                    "bold" | "600" | "700" => FontWeight::Bold,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "object-fit" => {
                self.object_fit = match value {
                    "cover" => ObjectFit::Cover,
                    "contain" => ObjectFit::Contain,
                    "fill" => ObjectFit::Fill,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "scroll-stick" => {
                self.scroll_stick = match value {
                    "none" => ScrollStick::None,
                    "bottom" => ScrollStick::Bottom,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "transition" => {
                self.transition = match value {
                    "none" => None,
                    _ => Some(parse_transition(property, value)?),
                };
            }
            "text-align" => {
                self.text_align = match value {
                    "left" | "start" => TextAlign::Start,
                    "center" => TextAlign::Center,
                    "right" | "end" => TextAlign::End,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "flex-grow" => self.flex_grow = parse_f32(property, value)?,
            "flex-shrink" => self.flex_shrink = parse_f32(property, value)?,
            "position" => {
                self.position = match value {
                    "relative" => Position::Relative,
                    "absolute" => Position::Absolute,
                    _ => return Err(unsupported(property, value)),
                }
            }
            "top" => self.top = Some(parse_px(property, value)?),
            "left" => self.left = Some(parse_px(property, value)?),
            "right" => self.right = Some(parse_px(property, value)?),
            "bottom" => self.bottom = Some(parse_px(property, value)?),
            "overflow" => {
                self.overflow = match value {
                    "visible" => Overflow::Visible,
                    "hidden" => Overflow::Hidden,
                    "scroll" | "auto" => Overflow::Scroll,
                    _ => return Err(unsupported(property, value)),
                }
            }
            _ => return Err(err(property, format!("unsupported property `{property}`"))),
        }
        Ok(())
    }
}

fn parse_dim(property: &str, value: &str) -> Result<Dimension, StyleError> {
    Dimension::parse(value).ok_or_else(|| err(property, format!("invalid size `{value}`")))
}

fn parse_grid_tracks(property: &str, value: &str) -> Result<Vec<GridTrack>, StyleError> {
    let tracks = value
        .split_whitespace()
        .map(|token| GridTrack::parse(token).ok_or_else(|| err(property, format!("invalid grid track `{token}`"))))
        .collect::<Result<Vec<_>, _>>()?;
    if tracks.is_empty() {
        return Err(err(property, "expected at least one grid track"));
    }
    Ok(tracks)
}

fn parse_grid_span(property: &str, value: &str) -> Result<u32, StyleError> {
    let mut parts = value.split_whitespace();
    match (parts.next(), parts.next(), parts.next()) {
        (Some("span"), Some(n), None) => n
            .parse::<u32>()
            .ok()
            .filter(|&span| span >= 1)
            .ok_or_else(|| err(property, format!("invalid grid span `{value}`"))),
        _ => Err(err(property, format!("expected `span <n>`, got `{value}`"))),
    }
}

fn parse_border_edge(property: &str, value: &str) -> Result<BorderEdge, StyleError> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    match parts.as_slice() {
        ["none"] | ["0"] => Ok(BorderEdge::default()),
        [w, "solid", c] | [w, c] => {
            Ok(BorderEdge { width: parse_px(property, w)?.max(0.0), color: Some(parse_color(property, c)?) })
        }
        _ => Err(err(property, format!("invalid border `{value}`"))),
    }
}

fn parse_outline_width(property: &str, value: &str) -> Result<f32, StyleError> {
    let width = parse_px(property, value)?;
    if !width.is_finite() || width < 0.0 {
        return Err(err(property, format!("invalid outline width `{value}`")));
    }
    Ok(width)
}

fn parse_outline(property: &str, value: &str) -> Result<(f32, Color), StyleError> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    match parts.as_slice() {
        [w, "solid", c] | [w, c] => Ok((parse_outline_width(property, w)?, parse_color(property, c)?)),
        _ => Err(err(property, format!("expected `<px> <color>`, got `{value}`"))),
    }
}

fn parse_linear_gradient(value: &str) -> Option<LinearGradient> {
    let inner = value.strip_prefix("linear-gradient(")?.strip_suffix(')')?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    let (angle_deg, start, end) = match parts.as_slice() {
        [start, end] => (180.0, *start, *end),
        [dir, start, end] => {
            let angle_deg = match *dir {
                "to top" => 0.0,
                "to right" => 90.0,
                "to bottom" => 180.0,
                "to left" => 270.0,
                other => other.strip_suffix("deg")?.trim().parse::<f32>().ok()?,
            };
            (angle_deg, *start, *end)
        }
        _ => return None,
    };
    Some(LinearGradient { angle_deg, start: Color::parse_hex(start)?, end: Color::parse_hex(end)? })
}

fn parse_transition(property: &str, value: &str) -> Result<TransitionSpec, StyleError> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    let parse_dur = |s: &str| -> Result<u32, StyleError> {
        let scale = if let Some(ms) = s.strip_suffix("ms") {
            (ms, 1.0)
        } else if let Some(sec) = s.strip_suffix('s') {
            (sec, 1000.0)
        } else {
            return Err(err(property, format!("invalid duration `{s}`")));
        };
        let v = scale.0.trim().parse::<f32>().map_err(|_| err(property, format!("invalid duration `{s}`")))?;
        Ok((v.max(0.0) * scale.1).round() as u32)
    };
    let parse_ease = |s: &str| -> Result<TransitionEasing, StyleError> {
        match s {
            "linear" => Ok(TransitionEasing::Linear),
            "ease-in" => Ok(TransitionEasing::EaseIn),
            "ease-out" | "ease" => Ok(TransitionEasing::EaseOut),
            "ease-in-out" => Ok(TransitionEasing::EaseInOut),
            _ => Err(err(property, format!("unsupported easing `{s}`"))),
        }
    };
    match parts.as_slice() {
        [dur] => Ok(TransitionSpec { duration_ms: parse_dur(dur)?, easing: TransitionEasing::EaseOut }),
        [dur, ease] | [_, dur, ease] => Ok(TransitionSpec { duration_ms: parse_dur(dur)?, easing: parse_ease(ease)? }),
        _ => Err(err(property, format!("invalid transition `{value}`"))),
    }
}

fn parse_box_shadow(property: &str, value: &str) -> Result<BoxShadow, StyleError> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    match parts.as_slice() {
        [ox, oy, blur, color] => Ok(BoxShadow {
            offset_x: parse_px(property, ox)?,
            offset_y: parse_px(property, oy)?,
            blur: parse_px(property, blur)?.max(0.0),
            color: parse_color(property, color)?,
        }),
        _ => Err(err(property, format!("expected `<ox> <oy> <blur> <color>`, got `{value}`"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors() {
        assert_eq!(Color::parse_hex("#fff"), Some(Color { r: 255, g: 255, b: 255, a: 255 }));
        assert_eq!(Color::parse_hex("#1f2937"), Some(Color { r: 0x1f, g: 0x29, b: 0x37, a: 255 }));
        assert_eq!(Color::parse_hex("nope"), None);
    }

    #[test]
    fn parses_border_gradient_shadow_and_opacity() {
        let mut s = Style::default();
        s.set("border", "2px solid #334155").unwrap();
        let edge = BorderEdge { width: 2.0, color: Color::parse_hex("#334155") };
        assert_eq!(s.borders.uniform_edge(), Some(edge));

        s.set("border-bottom", "1px solid #0f172a").unwrap();
        assert_eq!(s.borders.bottom.width, 1.0);
        assert_eq!(s.borders.bottom.color, Color::parse_hex("#0f172a"));
        assert_eq!(s.borders.top, edge);
        assert_eq!(s.borders.uniform_edge(), None);

        s.set("border-right", "none").unwrap();
        assert_eq!(s.borders.right, BorderEdge::default());

        s.set("background", "linear-gradient(135deg, #2563eb, #7c3aed)").unwrap();
        let g = s.background_gradient.unwrap();
        assert_eq!(g.angle_deg, 135.0);
        assert_eq!(g.start, Color::parse_hex("#2563eb").unwrap());
        assert_eq!(g.end, Color::parse_hex("#7c3aed").unwrap());

        s.set("box-shadow", "0px 4px 12px #00000044").unwrap();
        let sh = s.box_shadow.unwrap();
        assert_eq!(sh.offset_y, 4.0);
        assert_eq!(sh.blur, 12.0);

        s.set("opacity", "0.5").unwrap();
        assert_eq!(s.opacity, 0.5);
    }

    #[test]
    fn style_properties_table_examples_parse() {
        let mut names = std::collections::HashSet::new();
        for prop in STYLE_PROPERTIES {
            assert!(names.insert(prop.name), "duplicate style property `{}`", prop.name);
            let mut s = Style::default();
            if let Err(error) = s.set(prop.name, prop.example) {
                panic!("STYLE_PROPERTIES `{}` example `{}` rejected: {error}", prop.name, prop.example);
            }
        }
    }

    #[test]
    fn rejects_unknown_style_property() {
        let mut s = Style::default();
        let error = s.set("not-a-property", "1px").unwrap_err();
        assert_eq!(error.property, "not-a-property");
        assert!(error.message.contains("unsupported property"));
    }

    #[test]
    fn sets_supported_properties_and_rejects_unknown() {
        let mut s = Style::default();
        s.set("flex-direction", "row").unwrap();
        s.set("gap", "12px").unwrap();
        s.set("padding", "8px 16px").unwrap();
        s.set("background", "#ffffff").unwrap();
        assert_eq!(s.flex_direction, FlexDirection::Row);
        assert_eq!(s.gap, 12.0);
        assert_eq!(s.padding, Edges { top: 8.0, right: 16.0, bottom: 8.0, left: 16.0 });
        assert_eq!(s.background, Some(Color { r: 255, g: 255, b: 255, a: 255 }));
        let e = s.set("not-a-property", "1px").unwrap_err();
        assert_eq!(e.property, "not-a-property");
    }

    #[test]
    fn parses_overlay_outline_and_interaction_states() {
        let mut s = Style::default();
        assert_eq!(s.z_index, 0);
        assert_eq!(s.outline_width, 0.0);
        assert_eq!(s.outline_color, None);
        assert_eq!(s.active_background, None);
        assert!(!s.disabled);

        s.set("z-index", "7").unwrap();
        assert_eq!(s.z_index, 7);
        s.set("z-index", "-3").unwrap();
        assert_eq!(s.z_index, -3);

        s.set("outline", "2px solid #ff8800").unwrap();
        assert_eq!(s.outline_width, 2.0);
        assert_eq!(s.outline_color, Color::parse_hex("#ff8800"));
        s.set("outline-width", "3px").unwrap();
        assert_eq!(s.outline_width, 3.0);
        s.set("outline-color", "#00ff00").unwrap();
        assert_eq!(s.outline_color, Color::parse_hex("#00ff00"));
        s.set("outline", "1px #112233").unwrap();
        assert_eq!(s.outline_width, 1.0);
        assert_eq!(s.outline_color, Color::parse_hex("#112233"));
        s.set("outline", "none").unwrap();
        assert_eq!(s.outline_width, 0.0);
        assert_eq!(s.outline_color, None);

        s.set("active-background", "#aa0000").unwrap();
        assert_eq!(s.active_background, Color::parse_hex("#aa0000"));

        s.set("disabled", "true").unwrap();
        assert!(s.disabled);
        s.set("disabled", "false").unwrap();
        assert!(!s.disabled);
    }

    #[test]
    fn rejects_invalid_overlay_outline_and_interaction_values() {
        let mut s = Style::default();
        let cases: &[(&str, &str)] = &[
            ("z-index", "1.5"),
            ("z-index", "abc"),
            ("z-index", ""),
            ("outline", "2px"),
            ("outline", "red"),
            ("outline", "-1px #ffffff"),
            ("outline", "2px solid red"),
            ("outline-width", "-2px"),
            ("outline-width", "50%"),
            ("outline-color", "blue"),
            ("active-background", "none"),
            ("disabled", "yes"),
            ("disabled", "1"),
        ];
        for &(property, value) in cases {
            let e = s.set(property, value).unwrap_err();
            assert_eq!(e.property, property, "value `{value}`");
            assert!(!e.message.is_empty(), "value `{value}`");
        }
        assert_eq!(s.z_index, 0);
        assert_eq!(s.outline_width, 0.0);
        assert_eq!(s.outline_color, None);
        assert_eq!(s.active_background, None);
        assert!(!s.disabled);
    }

    #[test]
    fn parses_grid_tracks_and_spans() {
        let mut s = Style::default();
        assert_eq!(s.display, Display::Flex);
        assert!(s.grid_template_columns.is_empty());
        assert!(s.grid_template_rows.is_empty());
        assert_eq!((s.grid_column_span, s.grid_row_span), (1, 1));

        s.set("display", "grid").unwrap();
        assert_eq!(s.display, Display::Grid);
        s.set("grid-template-columns", "100px 25% 1fr 2fr auto").unwrap();
        assert_eq!(
            s.grid_template_columns,
            vec![
                GridTrack::Px(100.0),
                GridTrack::Percent(25.0),
                GridTrack::Fr(1.0),
                GridTrack::Fr(2.0),
                GridTrack::Auto,
            ]
        );
        s.set("grid-template-rows", "0 40px").unwrap();
        assert_eq!(s.grid_template_rows, vec![GridTrack::Px(0.0), GridTrack::Px(40.0)]);
        s.set("grid-column", "span 2").unwrap();
        assert_eq!((s.grid_column_span, s.grid_row_span), (2, 1));
        s.set("grid-row", "span 3").unwrap();
        assert_eq!((s.grid_column_span, s.grid_row_span), (2, 3));
    }

    #[test]
    fn rejects_invalid_grid_values_with_structured_errors() {
        let mut s = Style::default();
        let cases: &[(&str, &str)] = &[
            ("grid-template-columns", ""),
            ("grid-template-columns", "1fr bogus"),
            ("grid-template-columns", "-1fr"),
            ("grid-template-columns", "10em"),
            ("grid-template-columns", "NaNpx"),
            ("grid-template-columns", "inf%"),
            ("grid-template-rows", "5"),
            ("grid-template-rows", "   "),
            ("grid-column", "2"),
            ("grid-column", "span"),
            ("grid-column", "span 0"),
            ("grid-column", "span -1"),
            ("grid-row", "span x"),
            ("display", "inline-grid"),
        ];
        for &(property, value) in cases {
            let e = s.set(property, value).unwrap_err();
            assert_eq!(e.property, property, "value `{value}`");
            assert!(!e.message.is_empty(), "value `{value}`");
        }
        assert!(s.grid_template_columns.is_empty());
        assert!(s.grid_template_rows.is_empty());
        assert_eq!(s.display, Display::Flex);
    }
}
