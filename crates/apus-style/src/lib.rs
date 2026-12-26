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

macro_rules! keywords {
    ($name:ident { $($variant:ident => $pattern:pat),+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),+ }

        impl $name {
            fn parse(property: &str, value: &str) -> Result<Self, StyleError> {
                match value {
                    $($pattern => Ok(Self::$variant),)+
                    _ => Err(unsupported(property, value)),
                }
            }
        }
    };
}

keywords! { Display { Flex => "flex", Grid => "grid", None => "none" } }
keywords! { FlexDirection { Row => "row", Column => "column" } }
keywords! { FlexWrap { NoWrap => "nowrap", Wrap => "wrap" } }
keywords! { AlignItems {
    Start => "flex-start" | "start",
    Center => "center",
    End => "flex-end" | "end",
    Stretch => "stretch"
} }
keywords! { JustifyContent {
    Start => "flex-start" | "start",
    Center => "center",
    End => "flex-end" | "end",
    SpaceBetween => "space-between"
} }
keywords! { FontStyle { Normal => "normal", Italic => "italic" | "oblique" } }
keywords! { TextAlign { Start => "left" | "start", Center => "center", End => "right" | "end" } }
keywords! { Position { Relative => "relative", Absolute => "absolute" } }
keywords! { Overflow { Visible => "visible", Hidden => "hidden", Scroll => "scroll" | "auto" } }
keywords! { Cursor { Auto => "auto", Default => "default", Pointer => "pointer", Text => "text" } }
keywords! { UserSelect { None => "none", Text => "text" } }
keywords! { FontFamily {
    SansSerif => "sans-serif" | "sans" | "system-ui",
    Monospace => "monospace" | "mono" | "code"
} }
keywords! { FontWeight { Normal => "normal" | "400", Medium => "500", Bold => "bold" | "600" | "700" } }
keywords! { ObjectFit { Cover => "cover", Contain => "contain", Fill => "fill" } }
keywords! { ScrollStick { None => "none", Bottom => "bottom" } }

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
    fn edges_mut(&mut self) -> impl Iterator<Item = &mut BorderEdge> {
        [&mut self.top, &mut self.right, &mut self.bottom, &mut self.left].into_iter()
    }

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

/// Properties consumed by layout: box generation, sizing, flow, overflow clipping, z-order, and text metrics.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutStyle {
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
    pub border_radius: f32,
    pub z_index: i32,
    pub font_size: Option<f32>,
    pub line_height: Option<f32>,
    pub letter_spacing: f32,
    pub truncate: bool,
    pub font_family: FontFamily,
    pub font_weight: FontWeight,
    pub scroll_stick: ScrollStick,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub position: Position,
    pub top: Option<f32>,
    pub left: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub overflow: Overflow,
}

/// Properties consumed only by painting and interaction feedback.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintStyle {
    pub background: Option<Color>,
    pub background_gradient: Option<LinearGradient>,
    pub color: Option<Color>,
    pub borders: Borders,
    pub outline_width: f32,
    pub outline_color: Option<Color>,
    pub caret_color: Option<Color>,
    pub box_shadow: Option<BoxShadow>,
    pub opacity: f32,
    pub cursor: Cursor,
    pub user_select: UserSelect,
    pub object_fit: ObjectFit,
    pub font_style: FontStyle,
    pub text_align: TextAlign,
    pub transition: Option<TransitionSpec>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub layout: LayoutStyle,
    pub paint: PaintStyle,
}

impl std::ops::Deref for Style {
    type Target = PaintStyle;

    fn deref(&self) -> &PaintStyle {
        &self.paint
    }
}

impl Default for LayoutStyle {
    fn default() -> Self {
        LayoutStyle {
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
            border_radius: 0.0,
            z_index: 0,
            font_size: None,
            line_height: None,
            letter_spacing: 0.0,
            truncate: false,
            font_family: FontFamily::SansSerif,
            font_weight: FontWeight::Normal,
            scroll_stick: ScrollStick::None,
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

impl Default for PaintStyle {
    fn default() -> Self {
        PaintStyle {
            background: None,
            background_gradient: None,
            color: None,
            borders: Borders::default(),
            outline_width: 0.0,
            outline_color: None,
            caret_color: None,
            box_shadow: None,
            opacity: 1.0,
            cursor: Cursor::Auto,
            user_select: UserSelect::None,
            object_fit: ObjectFit::Cover,
            font_style: FontStyle::Normal,
            text_align: TextAlign::Start,
            transition: None,
        }
    }
}

macro_rules! style_fields {
    (|$key:ident, $value:ident| $( $name:literal => $variant:ident($ty:ty) -> $($field:ident).+ = $parse:expr; )+) => {
        #[derive(Clone, Debug, PartialEq)]
        pub enum StyleMutation {
            $($variant($ty),)+
            Background(Color), BackgroundGradient(LinearGradient),
            Border(BorderEdge), BorderWidth(f32), BorderColor(Color),
            Outline { width: f32, color: Option<Color> },
        }

        impl StyleMutation {
            pub fn parse($key: &str, input: &str) -> Result<Self, StyleError> {
                let $value = input.trim();
                match $key {
                    $($name => Ok(Self::$variant($parse)),)+
                    _ => Self::parse_shorthand($key, $value),
                }
            }

            pub fn apply(&self, style: &mut Style) {
                let paint = &mut style.paint;
                match self {
                    $(Self::$variant(v) => style.$($field).+ = v.clone().into(),)+
                    Self::Background(color) => {
                        paint.background = Some(*color);
                        paint.background_gradient = None;
                    }
                    Self::BackgroundGradient(gradient) => {
                        paint.background_gradient = Some(*gradient);
                        paint.background = None;
                    }
                    Self::Border(edge) => paint.borders.set_all(*edge),
                    Self::BorderWidth(width) => paint.borders.edges_mut().for_each(|e| e.width = *width),
                    Self::BorderColor(color) => paint.borders.edges_mut().for_each(|e| e.color = Some(*color)),
                    Self::Outline { width, color } => {
                        paint.outline_width = *width;
                        paint.outline_color = *color;
                    }
                }
            }
        }
    };
}

style_fields! { |key, value|
    "display" => Display(Display) -> layout.display = Display::parse(key, value)?;
    "flex-direction" => FlexDirection(FlexDirection) -> layout.flex_direction = FlexDirection::parse(key, value)?;
    "flex-wrap" => FlexWrap(FlexWrap) -> layout.flex_wrap = FlexWrap::parse(key, value)?;
    "align-items" => AlignItems(AlignItems) -> layout.align_items = AlignItems::parse(key, value)?;
    "justify-content" => JustifyContent(JustifyContent) -> layout.justify_content = JustifyContent::parse(key, value)?;
    "width" => Width(Dimension) -> layout.width = parse_dim(key, value)?;
    "height" => Height(Dimension) -> layout.height = parse_dim(key, value)?;
    "min-width" => MinWidth(Dimension) -> layout.min_width = parse_dim(key, value)?;
    "min-height" => MinHeight(Dimension) -> layout.min_height = parse_dim(key, value)?;
    "max-width" => MaxWidth(Dimension) -> layout.max_width = parse_dim(key, value)?;
    "max-height" => MaxHeight(Dimension) -> layout.max_height = parse_dim(key, value)?;
    "padding" => Padding(Edges) -> layout.padding = parse_edges(key, value)?;
    "padding-top" => PaddingTop(f32) -> layout.padding.top = parse_px(key, value)?;
    "padding-right" => PaddingRight(f32) -> layout.padding.right = parse_px(key, value)?;
    "padding-bottom" => PaddingBottom(f32) -> layout.padding.bottom = parse_px(key, value)?;
    "padding-left" => PaddingLeft(f32) -> layout.padding.left = parse_px(key, value)?;
    "margin" => Margin(Edges) -> layout.margin = parse_edges(key, value)?;
    "margin-top" => MarginTop(f32) -> layout.margin.top = parse_px(key, value)?;
    "margin-right" => MarginRight(f32) -> layout.margin.right = parse_px(key, value)?;
    "margin-bottom" => MarginBottom(f32) -> layout.margin.bottom = parse_px(key, value)?;
    "margin-left" => MarginLeft(f32) -> layout.margin.left = parse_px(key, value)?;
    "gap" => Gap(f32) -> layout.gap = parse_px(key, value)?;
    "grid-template-columns" => GridTemplateColumns(Vec<GridTrack>) -> layout.grid_template_columns = parse_grid_tracks(key, value)?;
    "grid-template-rows" => GridTemplateRows(Vec<GridTrack>) -> layout.grid_template_rows = parse_grid_tracks(key, value)?;
    "grid-column" => GridColumnSpan(u32) -> layout.grid_column_span = parse_grid_span(key, value)?;
    "grid-row" => GridRowSpan(u32) -> layout.grid_row_span = parse_grid_span(key, value)?;
    "color" => Color(Color) -> paint.color = parse_color(key, value)?;
    "border-radius" => BorderRadius(f32) -> layout.border_radius = parse_px(key, value)?;
    "border-top-width" => BorderTopWidth(f32) -> paint.borders.top.width = parse_px(key, value)?.max(0.0);
    "border-right-width" => BorderRightWidth(f32) -> paint.borders.right.width = parse_px(key, value)?.max(0.0);
    "border-bottom-width" => BorderBottomWidth(f32) -> paint.borders.bottom.width = parse_px(key, value)?.max(0.0);
    "border-left-width" => BorderLeftWidth(f32) -> paint.borders.left.width = parse_px(key, value)?.max(0.0);
    "border-top-color" => BorderTopColor(Color) -> paint.borders.top.color = parse_color(key, value)?;
    "border-right-color" => BorderRightColor(Color) -> paint.borders.right.color = parse_color(key, value)?;
    "border-bottom-color" => BorderBottomColor(Color) -> paint.borders.bottom.color = parse_color(key, value)?;
    "border-left-color" => BorderLeftColor(Color) -> paint.borders.left.color = parse_color(key, value)?;
    "border-top" => BorderTop(BorderEdge) -> paint.borders.top = parse_border_edge(key, value)?;
    "border-right" => BorderRight(BorderEdge) -> paint.borders.right = parse_border_edge(key, value)?;
    "border-bottom" => BorderBottom(BorderEdge) -> paint.borders.bottom = parse_border_edge(key, value)?;
    "border-left" => BorderLeft(BorderEdge) -> paint.borders.left = parse_border_edge(key, value)?;
    "box-shadow" => BoxShadow(Option<BoxShadow>) -> paint.box_shadow = match value { "none" => None, _ => Some(parse_box_shadow(key, value)?) };
    "outline-width" => OutlineWidth(f32) -> paint.outline_width = parse_outline_width(key, value)?;
    "outline-color" => OutlineColor(Color) -> paint.outline_color = parse_color(key, value)?;
    "caret-color" => CaretColor(Color) -> paint.caret_color = parse_color(key, value)?;
    "z-index" => ZIndex(i32) -> layout.z_index = value.parse::<i32>().map_err(|_| err(key, format!("invalid integer `{value}`")))?;
    "cursor" => Cursor(Cursor) -> paint.cursor = Cursor::parse(key, value)?;
    "user-select" => UserSelect(UserSelect) -> paint.user_select = UserSelect::parse(key, value)?;
    "opacity" => Opacity(f32) -> paint.opacity = parse_f32(key, value)?.clamp(0.0, 1.0);
    "line-height" => LineHeight(f32) -> layout.line_height = parse_text_length(key, value)?;
    "letter-spacing" => LetterSpacing(f32) -> layout.letter_spacing = parse_text_length(key, value)?;
    "text-overflow" => TextOverflow(bool) -> layout.truncate = match value {
        "ellipsis" => true,
        "clip" => false,
        _ => return Err(unsupported(key, value)),
    };
    "font-size" => FontSize(f32) -> layout.font_size = parse_px(key, value)?;
    "font-family" => FontFamily(FontFamily) -> layout.font_family = FontFamily::parse(key, value)?;
    "font-weight" => FontWeight(FontWeight) -> layout.font_weight = FontWeight::parse(key, value)?;
    "object-fit" => ObjectFit(ObjectFit) -> paint.object_fit = ObjectFit::parse(key, value)?;
    "scroll-stick" => ScrollStick(ScrollStick) -> layout.scroll_stick = ScrollStick::parse(key, value)?;
    "transition" => Transition(Option<TransitionSpec>) -> paint.transition = match value { "none" => None, _ => Some(parse_transition(key, value)?) };
    "font-style" => FontStyle(FontStyle) -> paint.font_style = FontStyle::parse(key, value)?;
    "text-align" => TextAlign(TextAlign) -> paint.text_align = TextAlign::parse(key, value)?;
    "flex-grow" => FlexGrow(f32) -> layout.flex_grow = parse_f32(key, value)?;
    "flex-shrink" => FlexShrink(f32) -> layout.flex_shrink = parse_f32(key, value)?;
    "position" => Position(Position) -> layout.position = Position::parse(key, value)?;
    "top" => Top(f32) -> layout.top = parse_px(key, value)?;
    "left" => Left(f32) -> layout.left = parse_px(key, value)?;
    "right" => Right(f32) -> layout.right = parse_px(key, value)?;
    "bottom" => Bottom(f32) -> layout.bottom = parse_px(key, value)?;
    "overflow" => Overflow(Overflow) -> layout.overflow = Overflow::parse(key, value)?;
}

impl StyleMutation {
    fn parse_shorthand(key: &str, value: &str) -> Result<Self, StyleError> {
        Ok(match key {
            "background" | "background-color" => match parse_linear_gradient(value) {
                Some(gradient) => Self::BackgroundGradient(gradient),
                None => Self::Background(parse_color(key, value)?),
            },
            "border" => Self::Border(parse_border_edge(key, value)?),
            "border-width" => Self::BorderWidth(parse_px(key, value)?.max(0.0)),
            "border-color" => Self::BorderColor(parse_color(key, value)?),
            "outline" if value == "none" => Self::Outline { width: 0.0, color: None },
            "outline" => {
                let (width, color) = parse_outline(key, value)?;
                Self::Outline { width, color: Some(color) }
            }
            _ => return Err(err(key, format!("unsupported property `{key}`"))),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleCondition {
    MinWidth(u16),
    Dark,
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
    StyleProperty { name: "line-height", syntax: "<px>", example: "24px" },
    StyleProperty { name: "letter-spacing", syntax: "<px>", example: "0.5px" },
    StyleProperty { name: "text-overflow", syntax: "clip | ellipsis", example: "ellipsis" },
    StyleProperty { name: "font-size", syntax: "<px>", example: "16px" },
    StyleProperty { name: "font-family", syntax: "sans-serif | sans | system-ui | monospace | mono | code", example: "sans-serif" },
    StyleProperty { name: "font-weight", syntax: "normal | 400 | 500 | bold | 600 | 700", example: "bold" },
    StyleProperty { name: "object-fit", syntax: "cover | contain | fill", example: "cover" },
    StyleProperty { name: "scroll-stick", syntax: "none | bottom", example: "bottom" },
    StyleProperty { name: "transition", syntax: "none | [<property>] <duration> [linear | ease-in | ease-out | ease | ease-in-out]; <duration> = <n>ms | <n>s", example: "200ms ease-out" },
    StyleProperty { name: "font-style", syntax: "normal | italic | oblique", example: "italic" },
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
    StyleProperty { name: "caret-color", syntax: "transparent | #rgb | #rrggbb | #rrggbbaa", example: "#ff8800" },
];

fn err(property: &str, message: impl Into<String>) -> StyleError {
    StyleError { property: property.to_string(), message: message.into() }
}

fn unsupported(property: &str, value: &str) -> StyleError {
    err(property, format!("unsupported {property} `{value}`"))
}

fn parse_text_length(property: &str, value: &str) -> Result<f32, StyleError> {
    let px = parse_px(property, value)?;
    if !px.is_finite() || (property == "line-height" && px <= 0.0) {
        return Err(err(property, format!("invalid length `{value}`")));
    }
    Ok(px)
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
        StyleMutation::parse(property, value)?.apply(self);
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
