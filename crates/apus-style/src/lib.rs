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
pub enum StyleCondition {
    Hover,
    Active,
    Focus,
    FocusVisible,
    Disabled,
    DataPresent(String),
    DataEquals { key: String, value: String },
    GroupHover,
    GroupActive,
    GroupFocus,
    GroupDataPresent(String),
    GroupDataEquals { key: String, value: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantRule {
    pub conditions: Vec<StyleCondition>,
    pub key: String,
    pub value: String,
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
    StyleProperty { name: "padding-top", syntax: "<px>", example: "8px" },
    StyleProperty { name: "padding-right", syntax: "<px>", example: "12px" },
    StyleProperty { name: "padding-bottom", syntax: "<px>", example: "8px" },
    StyleProperty { name: "padding-left", syntax: "<px>", example: "12px" },
    StyleProperty { name: "margin", syntax: "<px> | <vertical> <horizontal> | <top> <right> <bottom> <left>", example: "0px 8px" },
    StyleProperty { name: "margin-top", syntax: "<px>", example: "4px" },
    StyleProperty { name: "margin-right", syntax: "<px>", example: "8px" },
    StyleProperty { name: "margin-bottom", syntax: "<px>", example: "4px" },
    StyleProperty { name: "margin-left", syntax: "<px>", example: "8px" },
    StyleProperty { name: "gap", syntax: "<px>", example: "12px" },
    StyleProperty { name: "background", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa | linear-gradient([<angle>deg | to <side>,] <color>, <color>); alias: background-color", example: "linear-gradient(135deg, #2563eb, #7c3aed)" },
    StyleProperty { name: "color", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa", example: "#ffffff" },
    StyleProperty { name: "border-radius", syntax: "<px>", example: "12px" },
    StyleProperty { name: "border-width", syntax: "<px>", example: "1px" },
    StyleProperty { name: "border-top-width", syntax: "<px>", example: "1px" },
    StyleProperty { name: "border-right-width", syntax: "<px>", example: "1px" },
    StyleProperty { name: "border-bottom-width", syntax: "<px>", example: "1px" },
    StyleProperty { name: "border-left-width", syntax: "<px>", example: "2px" },
    StyleProperty { name: "border-color", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa", example: "#334155" },
    StyleProperty { name: "border-top-color", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa", example: "#334155" },
    StyleProperty { name: "border-right-color", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa", example: "#334155" },
    StyleProperty { name: "border-bottom-color", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa", example: "#334155" },
    StyleProperty { name: "border-left-color", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa", example: "#334155" },
    StyleProperty { name: "border", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "border-top", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "border-right", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "border-bottom", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "border-left", syntax: "none | 0 | <px> <color> | <px> solid <color>", example: "1px solid #334155" },
    StyleProperty { name: "box-shadow", syntax: "none | <ox> <oy> <blur> <color>", example: "0px 4px 12px #00000044" },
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
    StyleProperty { name: "outline-color", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa", example: "#ff8800" },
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
    if value.trim() == "transparent" {
        return Ok(Color::TRANSPARENT);
    }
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
    pub fn is_known_property(property: &str) -> bool {
        property == "background-color" || STYLE_PROPERTIES.iter().any(|p| p.name == property)
    }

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
            "padding-top" => self.padding.top = parse_px(property, value)?,
            "padding-right" => self.padding.right = parse_px(property, value)?,
            "padding-bottom" => self.padding.bottom = parse_px(property, value)?,
            "padding-left" => self.padding.left = parse_px(property, value)?,
            "margin" => self.margin = parse_edges(property, value)?,
            "margin-top" => self.margin.top = parse_px(property, value)?,
            "margin-right" => self.margin.right = parse_px(property, value)?,
            "margin-bottom" => self.margin.bottom = parse_px(property, value)?,
            "margin-left" => self.margin.left = parse_px(property, value)?,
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
            "border-top-width" => self.borders.top.width = parse_px(property, value)?.max(0.0),
            "border-right-width" => self.borders.right.width = parse_px(property, value)?.max(0.0),
            "border-bottom-width" => self.borders.bottom.width = parse_px(property, value)?.max(0.0),
            "border-left-width" => self.borders.left.width = parse_px(property, value)?.max(0.0),
            "border-color" => {
                let color = parse_color(property, value)?;
                for edge in
                    [&mut self.borders.top, &mut self.borders.right, &mut self.borders.bottom, &mut self.borders.left]
                {
                    edge.color = Some(color);
                }
            }
            "border-top-color" => self.borders.top.color = Some(parse_color(property, value)?),
            "border-right-color" => self.borders.right.color = Some(parse_color(property, value)?),
            "border-bottom-color" => self.borders.bottom.color = Some(parse_color(property, value)?),
            "border-left-color" => self.borders.left.color = Some(parse_color(property, value)?),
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
mod tests;
