use std::collections::BTreeMap;
use std::fmt;

pub const IR_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeKind {
    #[default]
    View,
    Text,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub props: BTreeMap<String, String>,
    pub style: BTreeMap<String, String>,
    pub children: Vec<Node>,
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub version: u32,
    /// Logical design canvas size (px), used by the headless renderer defaults.
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub root: Node,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrError {
    pub message: String,
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for IrError {}

fn err<T>(message: impl Into<String>) -> Result<T, IrError> {
    Err(IrError {
        message: message.into(),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }
    fn as_obj(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Json::Obj(o) => Some(o),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Parser {
            src: src.as_bytes(),
            pos: 0,
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, IrError> {
        let line = 1 + self.src[..self.pos.min(self.src.len())]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        err(format!(
            "JSON error at line {line} (byte {}): {what}",
            self.pos
        ))
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.src.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn expect(&mut self, b: u8) -> Result<(), IrError> {
        if self.peek() == Some(b) {
            self.pos += 1;
            Ok(())
        } else {
            self.err(&format!("expected `{}`", b as char))
        }
    }

    fn parse_value(&mut self) -> Result<Json, IrError> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(Json::Str),
            Some(b't') => self.parse_literal("true", Json::Bool(true)),
            Some(b'f') => self.parse_literal("false", Json::Bool(false)),
            Some(b'n') => self.parse_literal("null", Json::Null),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            Some(_) => self.err("unexpected character"),
            None => self.err("unexpected end of input"),
        }
    }

    fn parse_literal(&mut self, lit: &str, val: Json) -> Result<Json, IrError> {
        if self.src[self.pos..].starts_with(lit.as_bytes()) {
            self.pos += lit.len();
            Ok(val)
        } else {
            self.err(&format!("expected `{lit}`"))
        }
    }

    fn parse_object(&mut self) -> Result<Json, IrError> {
        self.expect(b'{')?;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return self.err("expected string key");
            }
            let key = self.parse_string()?;
            self.skip_ws();
            self.expect(b':')?;
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(map));
                }
                _ => return self.err("expected `,` or `}`"),
            }
        }
    }

    fn parse_array(&mut self) -> Result<Json, IrError> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return self.err("expected `,` or `]`"),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, IrError> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let Some(b) = self.peek() else {
                return self.err("unterminated string");
            };
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(esc) = self.peek() else {
                        return self.err("unterminated escape");
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex =
                                self.src
                                    .get(self.pos..self.pos + 4)
                                    .ok_or_else(|| IrError {
                                        message: "truncated \\u escape".into(),
                                    })?;
                            let hex = std::str::from_utf8(hex).map_err(|_| IrError {
                                message: "invalid \\u escape".into(),
                            })?;
                            let code = u32::from_str_radix(hex, 16).map_err(|_| IrError {
                                message: format!("invalid \\u escape `{hex}`"),
                            })?;
                            self.pos += 4;
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        other => return self.err(&format!("invalid escape `\\{}`", other as char)),
                    }
                }
                b if b < 0x20 => return self.err("control character in string"),
                _ => {
                    let start = self.pos - 1;
                    let len = match b {
                        0x00..=0x7F => 1,
                        0xC0..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        _ => 4,
                    };
                    if start + len > self.src.len() {
                        return self.err("truncated UTF-8 sequence");
                    }
                    let s = std::str::from_utf8(&self.src[start..start + len]).map_err(|_| {
                        IrError {
                            message: "invalid UTF-8 in string".into(),
                        }
                    })?;
                    out.push_str(s);
                    self.pos = start + len;
                }
            }
        }
    }

    fn parse_number(&mut self) -> Result<Json, IrError> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = std::str::from_utf8(&self.src[start..self.pos]).map_err(|_| IrError {
            message: "invalid number".into(),
        })?;
        match text.parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(Json::Num(n)),
            _ => self.err(&format!("invalid number `{text}`")),
        }
    }
}

pub fn parse_json(src: &str) -> Result<Json, IrError> {
    let mut p = Parser::new(src);
    let value = p.parse_value()?;
    p.skip_ws();
    if p.pos != p.src.len() {
        return p.err("trailing characters after JSON value");
    }
    Ok(value)
}

fn node_from_json(value: &Json, path: &str) -> Result<Node, IrError> {
    let obj = value.as_obj().ok_or_else(|| IrError {
        message: format!("{path}: node must be an object"),
    })?;
    let id = obj
        .get("id")
        .and_then(Json::as_str)
        .ok_or_else(|| IrError {
            message: format!("{path}: missing string `id`"),
        })?
        .to_string();
    let kind = match obj.get("type").and_then(Json::as_str) {
        Some("view") => NodeKind::View,
        Some("text") => NodeKind::Text,
        Some(other) => return err(format!("{path}: unknown node type `{other}`")),
        None => return err(format!("{path}: missing string `type`")),
    };
    let text = match obj.get("text") {
        Some(Json::Str(s)) => Some(s.clone()),
        Some(Json::Null) | None => None,
        Some(_) => return err(format!("{path}: `text` must be a string or null")),
    };
    let mut props = BTreeMap::new();
    if let Some(p) = obj.get("props") {
        let po = p.as_obj().ok_or_else(|| IrError {
            message: format!("{path}: `props` must be an object"),
        })?;
        for (k, v) in po {
            match v {
                Json::Str(s) => {
                    props.insert(k.clone(), s.clone());
                }
                Json::Num(n) => {
                    props.insert(k.clone(), n.to_string());
                }
                Json::Bool(b) => {
                    props.insert(k.clone(), b.to_string());
                }
                _ => {
                    return err(format!(
                        "{path}: prop `{k}` must be a string, number, or bool"
                    ))
                }
            }
        }
    }
    let mut style = BTreeMap::new();
    if let Some(s) = obj.get("style") {
        let so = s.as_obj().ok_or_else(|| IrError {
            message: format!("{path}: `style` must be an object"),
        })?;
        for (k, v) in so {
            match v {
                Json::Str(s) => {
                    style.insert(k.clone(), s.clone());
                }
                Json::Num(n) => {
                    style.insert(k.clone(), n.to_string());
                }
                _ => return err(format!("{path}: style `{k}` must be a string or number")),
            }
        }
    }
    let mut children = Vec::new();
    if let Some(c) = obj.get("children") {
        let co = c.as_arr().ok_or_else(|| IrError {
            message: format!("{path}: `children` must be an array"),
        })?;
        for (i, child) in co.iter().enumerate() {
            children.push(node_from_json(child, &format!("{path}.children[{i}]"))?);
        }
    }
    Ok(Node {
        id,
        kind,
        props,
        style,
        children,
        text,
    })
}

pub fn document_from_json(src: &str) -> Result<Document, IrError> {
    let value = parse_json(src)?;
    let obj = value.as_obj().ok_or_else(|| IrError {
        message: "document must be a JSON object".into(),
    })?;
    let version = obj
        .get("version")
        .and_then(Json::as_f64)
        .ok_or_else(|| IrError {
            message: "missing numeric `version`".into(),
        })? as u32;
    if version != IR_VERSION {
        return err(format!(
            "unsupported IR version {version} (expected {IR_VERSION})"
        ));
    }
    let width = obj.get("width").and_then(Json::as_f64).map(|v| v as f32);
    let height = obj.get("height").and_then(Json::as_f64).map(|v| v as f32);
    let root_val = obj.get("root").ok_or_else(|| IrError {
        message: "missing `root`".into(),
    })?;
    let root = node_from_json(root_val, "root")?;
    Ok(Document {
        version,
        width,
        height,
        root,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_document() {
        let src = r#"{
            "version": 1, "width": 400, "height": 300,
            "root": { "id": "root", "type": "view", "style": {"padding": "8px", "gap": 4},
                "children": [
                    { "id": "t", "type": "text", "text": "Hi \"Apus\"\nline2", "style": {"font-size": "14px"} }
                ] }
        }"#;
        let doc = document_from_json(src).unwrap();
        assert_eq!(doc.version, 1);
        assert_eq!(doc.width, Some(400.0));
        assert_eq!(doc.root.style.get("gap").map(String::as_str), Some("4"));
        assert_eq!(doc.root.children.len(), 1);
        let t = &doc.root.children[0];
        assert_eq!(t.kind, NodeKind::Text);
        assert_eq!(t.text.as_deref(), Some("Hi \"Apus\"\nline2"));
    }

    #[test]
    fn rejects_bad_json_and_bad_version() {
        assert!(parse_json("{").is_err());
        assert!(parse_json("[1, 2,]").is_err());
        assert!(parse_json("{\"a\":1} extra").is_err());
        let e =
            document_from_json(r#"{"version": 99, "root": {"id":"r","type":"view"}}"#).unwrap_err();
        assert!(e.message.contains("unsupported IR version"));
    }
}
