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
    pub const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };

    /// Parses `#rgb`, `#rrggbb`, or `#rrggbbaa` (leading `#` optional).
    pub fn parse_hex(s: &str) -> Option<Color> {
        let h = s.trim().strip_prefix('#').unwrap_or(s.trim());
        let nib = |c: u8| -> Option<u8> { (c as char).to_digit(16).map(|d| (d * 17) as u8) };
        let byte = |hi: u8, lo: u8| -> Option<u8> {
            let hi = (hi as char).to_digit(16)? as u8;
            let lo = (lo as char).to_digit(16)? as u8;
            Some(hi * 16 + lo)
        };
        let b = h.as_bytes();
        match b.len() {
            3 => Some(Color {
                r: nib(b[0])?,
                g: nib(b[1])?,
                b: nib(b[2])?,
                a: 255,
            }),
            6 => Some(Color {
                r: byte(b[0], b[1])?,
                g: byte(b[2], b[3])?,
                b: byte(b[4], b[5])?,
                a: 255,
            }),
            8 => Some(Color {
                r: byte(b[0], b[1])?,
                g: byte(b[2], b[3])?,
                b: byte(b[4], b[5])?,
                a: byte(b[6], b[7])?,
            }),
            _ => None,
        }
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
        Edges {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }
    pub fn xy(x: f32, y: f32) -> Edges {
        Edges {
            top: y,
            right: x,
            bottom: y,
            left: x,
        }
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
        Self {
            top: edge,
            right: edge,
            bottom: edge,
            left: edge,
        }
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
    pub background: Option<Color>,
    pub hover_background: Option<Color>,
    pub background_gradient: Option<LinearGradient>,
    pub color: Option<Color>,
    pub border_radius: f32,
    pub borders: Borders,
    pub box_shadow: Option<BoxShadow>,
    pub opacity: f32,
    pub cursor: Cursor,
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
            background: None,
            hover_background: None,
            background_gradient: None,
            color: None,
            border_radius: 0.0,
            borders: Borders::default(),
            box_shadow: None,
            opacity: 1.0,
            cursor: Cursor::Auto,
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

fn err(property: &str, message: impl Into<String>) -> StyleError {
    StyleError {
        property: property.to_string(),
        message: message.into(),
    }
}

fn parse_px(property: &str, value: &str) -> Result<f32, StyleError> {
    match Dimension::parse(value) {
        Some(Dimension::Px(v)) => Ok(v),
        Some(_) => Err(err(
            property,
            format!("only px is supported in Phase 0, got `{value}`"),
        )),
        None => Err(err(property, format!("invalid length `{value}`"))),
    }
}

fn parse_f32(property: &str, value: &str) -> Result<f32, StyleError> {
    value
        .trim()
        .parse::<f32>()
        .map_err(|_| err(property, format!("invalid number `{value}`")))
}

fn parse_color(property: &str, value: &str) -> Result<Color, StyleError> {
    Color::parse_hex(value).ok_or_else(|| err(property, format!("unsupported color `{value}`")))
}

fn parse_edges(property: &str, value: &str) -> Result<Edges, StyleError> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    let v: Vec<f32> = parts
        .iter()
        .map(|p| parse_px(property, p))
        .collect::<Result<_, _>>()?;
    match v.as_slice() {
        [a] => Ok(Edges::all(*a)),
        [y, x] => Ok(Edges::xy(*x, *y)),
        [t, x, b, l] => Ok(Edges {
            top: *t,
            right: *x,
            bottom: *b,
            left: *l,
        }),
        _ => Err(err(
            property,
            format!("expected 1, 2, or 4 lengths, got `{value}`"),
        )),
    }
}

impl Style {
    pub fn set(&mut self, property: &str, value: &str) -> Result<(), StyleError> {
        let value = value.trim();
        match property {
            "display" => {
                self.display = match value {
                    "flex" => Display::Flex,
                    "none" => Display::None,
                    _ => return Err(err(property, format!("unsupported display `{value}`"))),
                }
            }
            "flex-direction" => {
                self.flex_direction = match value {
                    "row" => FlexDirection::Row,
                    "column" => FlexDirection::Column,
                    _ => {
                        return Err(err(
                            property,
                            format!("unsupported flex-direction `{value}`"),
                        ))
                    }
                }
            }
            "flex-wrap" => {
                self.flex_wrap = match value {
                    "nowrap" => FlexWrap::NoWrap,
                    "wrap" => FlexWrap::Wrap,
                    _ => return Err(err(property, format!("unsupported flex-wrap `{value}`"))),
                }
            }
            "align-items" => {
                self.align_items = match value {
                    "flex-start" | "start" => AlignItems::Start,
                    "center" => AlignItems::Center,
                    "flex-end" | "end" => AlignItems::End,
                    "stretch" => AlignItems::Stretch,
                    _ => return Err(err(property, format!("unsupported align-items `{value}`"))),
                }
            }
            "justify-content" => {
                self.justify_content = match value {
                    "flex-start" | "start" => JustifyContent::Start,
                    "center" => JustifyContent::Center,
                    "flex-end" | "end" => JustifyContent::End,
                    "space-between" => JustifyContent::SpaceBetween,
                    _ => {
                        return Err(err(
                            property,
                            format!("unsupported justify-content `{value}`"),
                        ))
                    }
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
                for edge in [
                    &mut self.borders.top,
                    &mut self.borders.right,
                    &mut self.borders.bottom,
                    &mut self.borders.left,
                ] {
                    edge.width = width;
                }
            }
            "border-color" => {
                let color = parse_color(property, value)?;
                for edge in [
                    &mut self.borders.top,
                    &mut self.borders.right,
                    &mut self.borders.bottom,
                    &mut self.borders.left,
                ] {
                    edge.color = Some(color);
                }
            }
            "border" => self.borders.set_all(parse_border_edge(property, value)?),
            "border-top" => self.borders.top = parse_border_edge(property, value)?,
            "border-right" => self.borders.right = parse_border_edge(property, value)?,
            "border-bottom" => self.borders.bottom = parse_border_edge(property, value)?,
            "border-left" => self.borders.left = parse_border_edge(property, value)?,
            "box-shadow" => {
                if value == "none" {
                    self.box_shadow = None;
                } else {
                    self.box_shadow = Some(parse_box_shadow(property, value)?);
                }
            }
            "hover-background" => {
                self.hover_background = Some(parse_color(property, value)?);
            }
            "cursor" => {
                self.cursor = match value {
                    "auto" => Cursor::Auto,
                    "default" => Cursor::Default,
                    "pointer" => Cursor::Pointer,
                    "text" => Cursor::Text,
                    _ => return Err(err(property, format!("unsupported cursor `{value}`"))),
                }
            }
            "user-select" => {
                self.user_select = match value {
                    "none" => UserSelect::None,
                    "text" => UserSelect::Text,
                    _ => return Err(err(property, format!("unsupported user-select `{value}`"))),
                }
            }
            "opacity" => self.opacity = parse_f32(property, value)?.clamp(0.0, 1.0),
            "font-size" => self.font_size = Some(parse_px(property, value)?),
            "font-family" => {
                self.font_family = match value {
                    "sans-serif" | "sans" | "system-ui" => FontFamily::SansSerif,
                    "monospace" | "mono" | "code" => FontFamily::Monospace,
                    _ => return Err(err(property, format!("unsupported font-family `{value}`"))),
                }
            }
            "font-weight" => {
                self.font_weight = match value {
                    "normal" | "400" => FontWeight::Normal,
                    "bold" | "600" | "700" => FontWeight::Bold,
                    _ => return Err(err(property, format!("unsupported font-weight `{value}`"))),
                }
            }
            "object-fit" => {
                self.object_fit = match value {
                    "cover" => ObjectFit::Cover,
                    "contain" => ObjectFit::Contain,
                    "fill" => ObjectFit::Fill,
                    _ => return Err(err(property, format!("unsupported object-fit `{value}`"))),
                }
            }
            "scroll-stick" => {
                self.scroll_stick = match value {
                    "none" => ScrollStick::None,
                    "bottom" => ScrollStick::Bottom,
                    _ => return Err(err(property, format!("unsupported scroll-stick `{value}`"))),
                }
            }
            "transition" => {
                self.transition = if value == "none" {
                    None
                } else {
                    Some(parse_transition(property, value)?)
                };
            }
            "text-align" => {
                self.text_align = match value {
                    "left" | "start" => TextAlign::Start,
                    "center" => TextAlign::Center,
                    "right" | "end" => TextAlign::End,
                    _ => return Err(err(property, format!("unsupported text-align `{value}`"))),
                }
            }
            "flex-grow" => self.flex_grow = parse_f32(property, value)?,
            "flex-shrink" => self.flex_shrink = parse_f32(property, value)?,
            "position" => {
                self.position = match value {
                    "relative" => Position::Relative,
                    "absolute" => Position::Absolute,
                    _ => return Err(err(property, format!("unsupported position `{value}`"))),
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
                    _ => return Err(err(property, format!("unsupported overflow `{value}`"))),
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

fn parse_border_edge(property: &str, value: &str) -> Result<BorderEdge, StyleError> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    match parts.as_slice() {
        ["none"] | ["0"] => Ok(BorderEdge::default()),
        [w, "solid", c] | [w, c] => Ok(BorderEdge {
            width: parse_px(property, w)?.max(0.0),
            color: Some(parse_color(property, c)?),
        }),
        _ => Err(err(property, format!("invalid border `{value}`"))),
    }
}

fn parse_linear_gradient(value: &str) -> Option<LinearGradient> {
    let inner = value.strip_prefix("linear-gradient(")?.strip_suffix(')')?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    match parts.as_slice() {
        [c1, c2] => Some(LinearGradient {
            angle_deg: 180.0,
            start: Color::parse_hex(c1)?,
            end: Color::parse_hex(c2)?,
        }),
        [dir, c1, c2] => {
            let angle_deg = match *dir {
                "to top" => 0.0,
                "to right" => 90.0,
                "to bottom" => 180.0,
                "to left" => 270.0,
                other => other.strip_suffix("deg")?.trim().parse::<f32>().ok()?,
            };
            Some(LinearGradient {
                angle_deg,
                start: Color::parse_hex(c1)?,
                end: Color::parse_hex(c2)?,
            })
        }
        _ => None,
    }
}

fn parse_transition(property: &str, value: &str) -> Result<TransitionSpec, StyleError> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    let parse_dur = |s: &str| -> Result<u32, StyleError> {
        if let Some(ms) = s.strip_suffix("ms") {
            let v = ms.trim().parse::<f32>().map_err(|_| err(property, format!("invalid duration `{s}`")))?;
            Ok(v.max(0.0).round() as u32)
        } else if let Some(sec) = s.strip_suffix('s') {
            let v = sec.trim().parse::<f32>().map_err(|_| err(property, format!("invalid duration `{s}`")))?;
            Ok((v.max(0.0) * 1000.0).round() as u32)
        } else {
            Err(err(property, format!("invalid duration `{s}`")))
        }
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
        [dur, ease] => Ok(TransitionSpec { duration_ms: parse_dur(dur)?, easing: parse_ease(ease)? }),
        [_, dur, ease] => Ok(TransitionSpec { duration_ms: parse_dur(dur)?, easing: parse_ease(ease)? }),
        _ => Err(err(property, format!("invalid transition `{value}`"))),
    }
}

fn parse_box_shadow(property: &str, value: &str) -> Result<BoxShadow, StyleError> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    if parts.len() != 4 {
        return Err(err(
            property,
            format!("expected `<ox> <oy> <blur> <color>`, got `{value}`"),
        ));
    }
    Ok(BoxShadow {
        offset_x: parse_px(property, parts[0])?,
        offset_y: parse_px(property, parts[1])?,
        blur: parse_px(property, parts[2])?.max(0.0),
        color: parse_color(property, parts[3])?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors() {
        assert_eq!(
            Color::parse_hex("#fff"),
            Some(Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255
            })
        );
        assert_eq!(
            Color::parse_hex("#1f2937"),
            Some(Color {
                r: 0x1f,
                g: 0x29,
                b: 0x37,
                a: 255
            })
        );
        assert_eq!(Color::parse_hex("nope"), None);
    }

    #[test]
    fn parses_border_gradient_shadow_and_opacity() {
        let mut s = Style::default();
        s.set("border", "2px solid #334155").unwrap();
        let edge = BorderEdge {
            width: 2.0,
            color: Color::parse_hex("#334155"),
        };
        assert_eq!(s.borders.uniform_edge(), Some(edge));

        s.set("border-bottom", "1px solid #0f172a").unwrap();
        assert_eq!(s.borders.bottom.width, 1.0);
        assert_eq!(s.borders.bottom.color, Color::parse_hex("#0f172a"));
        assert_eq!(s.borders.top, edge);
        assert_eq!(s.borders.uniform_edge(), None);

        s.set("border-right", "none").unwrap();
        assert_eq!(s.borders.right, BorderEdge::default());

        s.set("background", "linear-gradient(135deg, #2563eb, #7c3aed)")
            .unwrap();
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
    fn sets_supported_properties_and_rejects_unknown() {
        let mut s = Style::default();
        s.set("flex-direction", "row").unwrap();
        s.set("gap", "12px").unwrap();
        s.set("padding", "8px 16px").unwrap();
        s.set("background", "#ffffff").unwrap();
        assert_eq!(s.flex_direction, FlexDirection::Row);
        assert_eq!(s.gap, 12.0);
        assert_eq!(
            s.padding,
            Edges {
                top: 8.0,
                right: 16.0,
                bottom: 8.0,
                left: 16.0
            }
        );
        assert_eq!(
            s.background,
            Some(Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255
            })
        );
        let e = s.set("grid-template-columns", "1fr").unwrap_err();
        assert_eq!(e.property, "grid-template-columns");
    }
}
