//! JSON that remembers where every value was, so errors can point at it.

use crate::limits::short;
use std::collections::HashSet;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    pub line: u32,
    pub column: u32,
}

/// A value and where it started. Object fields keep the order they came in.
#[derive(Clone, Debug)]
pub struct Node {
    pub spot: Spot,
    pub value: Json,
}

#[derive(Clone, Debug)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Node>),
    Object(Vec<(String, Node)>),
}

impl From<Json> for Node {
    fn from(value: Json) -> Node {
        Node { spot: Spot::default(), value }
    }
}

/// Same data, wherever it was written.
impl PartialEq for Node {
    fn eq(&self, o: &Node) -> bool {
        self.value == o.value
    }
}
impl PartialEq for Json {
    fn eq(&self, o: &Json) -> bool {
        match (self, o) {
            (Json::Null, Json::Null) => true,
            (Json::Bool(a), Json::Bool(b)) => a == b,
            (Json::Number(a), Json::Number(b)) => a == b,
            (Json::Text(a), Json::Text(b)) => a == b,
            (Json::List(a), Json::List(b)) => a == b,
            (Json::Object(a), Json::Object(b)) => a == b,
            _ => false,
        }
    }
}

impl Json {
    pub fn kind(&self) -> &'static str {
        match self {
            Json::Null => "null",
            Json::Bool(_) => "true or false",
            Json::Number(_) => "a number",
            Json::Text(_) => "text",
            Json::List(_) => "a list",
            Json::Object(_) => "an object",
        }
    }

    /// Short values stay on one line; longer ones open up, two spaces a level.
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out.push('\n');
        out
    }

    fn flat(&self) -> String {
        match self {
            Json::Null => "null".into(),
            Json::Bool(b) => b.to_string(),
            Json::Number(n) => number(*n),
            Json::Text(t) => quote(t),
            Json::List(l) => {
                format!("[{}]", l.iter().map(|n| n.value.flat()).collect::<Vec<_>>().join(", "))
            }
            Json::Object(o) if o.is_empty() => "{}".into(),
            Json::Object(o) => format!(
                "{{ {} }}",
                o.iter()
                    .map(|(k, n)| format!("{}: {}", quote(k), n.value.flat()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    fn write(&self, out: &mut String, indent: usize) {
        const WIDTH: usize = 100;
        let flat = self.flat();
        if flat.len() + indent * 2 <= WIDTH || !matches!(self, Json::List(_) | Json::Object(_)) {
            out.push_str(&flat);
            return;
        }
        let pad = "  ".repeat(indent + 1);
        let (open, close) = if matches!(self, Json::List(_)) { ('[', ']') } else { ('{', '}') };
        out.push(open);
        let mut first = true;
        let mut line = |out: &mut String| {
            if !std::mem::take(&mut first) {
                out.push(',');
            }
            out.push('\n');
            out.push_str(&pad);
        };
        match self {
            Json::List(l) => {
                for n in l {
                    line(out);
                    n.value.write(out, indent + 1);
                }
            }
            Json::Object(o) => {
                for (k, n) in o {
                    line(out);
                    out.push_str(&quote(k));
                    out.push_str(": ");
                    n.value.write(out, indent + 1);
                }
            }
            _ => {}
        }
        out.push('\n');
        out.push_str(&"  ".repeat(indent));
        out.push(close);
    }
}

fn number(n: f64) -> String {
    let (plain, exp) = (format!("{n}"), format!("{n:e}"));
    if n.is_finite() {
        if exp.len() + 2 < plain.len() {
            exp
        } else {
            plain
        }
    } else {
        "null".into()
    }
}

fn quote(t: &str) -> String {
    let mut s = String::from("\"");
    for c in t.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\t' => s.push_str("\\t"),
            '\r' => s.push_str("\\r"),
            c if (c as u32) < 32 => {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub spot: Spot,
    pub message: String,
}

pub fn parse(text: &str) -> Result<Node, SyntaxError> {
    parse_within(text, usize::MAX)
}

/// As `parse`, for a text with at most `most` values in it.
pub fn parse_within(text: &str, most: usize) -> Result<Node, SyntaxError> {
    let mut p = Parser { rest: text, spot: Spot { line: 1, column: 1 }, depth: 0, left: most };
    let node = p.value()?;
    p.space();
    if p.rest.is_empty() {
        Ok(node)
    } else {
        p.fail("there is more text after the scene ends; check for an extra bracket")
    }
}

struct Parser<'a> {
    rest: &'a str,
    spot: Spot,
    depth: u32,
    /** values that may still come */
    left: usize,
}

impl Parser<'_> {
    fn fail<T>(&self, message: impl Into<String>) -> Result<T, SyntaxError> {
        Err(SyntaxError { spot: self.spot, message: message.into() })
    }
    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.rest = &self.rest[c.len_utf8()..];
        if c == '\n' {
            self.spot = Spot { line: self.spot.line + 1, column: 1 };
        } else {
            self.spot.column += 1;
        }
        Some(c)
    }
    fn space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.next();
        }
    }
    fn found(&self) -> String {
        self.peek().map_or("the end of the text".into(), |c| format!("{c:?}"))
    }

    fn value(&mut self) -> Result<Node, SyntaxError> {
        self.space();
        let spot = self.spot;
        self.depth += 1;
        if self.depth > 100 {
            return self.fail("nested more than 100 deep");
        }
        if self.left == 0 {
            return self.fail("there are too many values in this scene; put large meshes in files");
        }
        self.left -= 1;
        let value = match self.peek() {
            Some('{') => {
                let mut fields: Vec<(String, Node)> = Vec::new();
                // Looking through the list is quicker for the usual few, and hopeless for many.
                let mut names: HashSet<String> = HashSet::new();
                self.items('}', |p| {
                    if p.peek() != Some('"') {
                        return p.fail(format!(
                            "expected a field name in double quotes, found {}",
                            p.found()
                        ));
                    }
                    let at = p.spot;
                    let key = p.text()?;
                    if fields.len() == 16 {
                        names = fields.iter().map(|f| f.0.clone()).collect();
                    }
                    if if fields.len() < 16 {
                        fields.iter().any(|f| f.0 == key)
                    } else {
                        !names.insert(key.clone())
                    } {
                        return Err(SyntaxError {
                            spot: at,
                            message: format!(
                                "{:?} appears twice in this object; keep one",
                                short(&key, 60)
                            ),
                        });
                    }
                    p.space();
                    if p.peek() != Some(':') {
                        return p.fail(format!(
                            "expected ':' after {:?}, found {}",
                            short(&key, 60),
                            p.found()
                        ));
                    }
                    p.next();
                    let v = p.value()?;
                    fields.push((key, v));
                    Ok(())
                })?;
                Json::Object(fields)
            }
            Some('[') => {
                let mut list = Vec::new();
                self.items(']', |p| {
                    let v = p.value()?;
                    list.push(v);
                    Ok(())
                })?;
                Json::List(list)
            }
            Some('"') => Json::Text(self.text()?),
            Some(c) if c == '-' || c.is_ascii_digit() => {
                let n = self
                    .rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c)))
                    .unwrap_or(self.rest.len());
                let Ok(v) = self.rest[..n].parse::<f64>() else {
                    return self.fail(format!("{:?} is not a number", short(&self.rest[..n], 60)));
                };
                for _ in 0..n {
                    self.next();
                }
                if !v.is_finite() {
                    return Err(SyntaxError { spot, message: "this number is too large".into() });
                }
                Json::Number(v)
            }
            Some(c) if c.is_alphabetic() => {
                let n = self.rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(self.rest.len());
                let v = match &self.rest[..n] {
                    "true" => Json::Bool(true),
                    "false" => Json::Bool(false),
                    "null" => Json::Null,
                    word => {
                        return self.fail(format!(
                            "{:?} needs double quotes if it is text",
                            short(word, 60)
                        ))
                    }
                };
                for _ in 0..n {
                    self.next();
                }
                v
            }
            Some('/') => {
                return self.fail("comments are not allowed in a scene; use a \"note\" field")
            }
            _ => return self.fail(format!("expected a value, found {}", self.found())),
        };
        self.depth -= 1;
        Ok(Node { spot, value })
    }

    fn items(
        &mut self,
        close: char,
        mut item: impl FnMut(&mut Self) -> Result<(), SyntaxError>,
    ) -> Result<(), SyntaxError> {
        self.next();
        self.space();
        if self.peek() == Some(close) {
            self.next();
            return Ok(());
        }
        loop {
            self.space();
            if self.peek() == Some(close) {
                return self.fail(format!("a comma before {close:?}; remove the comma"));
            }
            item(self)?;
            self.space();
            match self.peek() {
                Some(',') => {
                    self.next();
                }
                Some(c) if c == close => {
                    self.next();
                    return Ok(());
                }
                _ => {
                    return self.fail(format!("expected ',' or {close:?}, found {}", self.found()))
                }
            }
        }
    }

    fn text(&mut self) -> Result<String, SyntaxError> {
        self.next();
        let mut s = String::new();
        loop {
            match self.next() {
                None | Some('\n') => {
                    return self.fail(
                        "text started here or just before is missing its closing double quote",
                    )
                }
                Some('"') => return Ok(s),
                Some('\\') => match self.next() {
                    Some('n') => s.push('\n'),
                    Some('t') => s.push('\t'),
                    Some('r') => s.push('\r'),
                    Some('b') => s.push('\u{8}'),
                    Some('f') => s.push('\u{c}'),
                    Some(c @ ('"' | '\\' | '/')) => s.push(c),
                    Some('u') => {
                        let hi = self.hex()?;
                        let code = if (0xD800..0xDC00).contains(&hi) && self.rest.starts_with("\\u")
                        {
                            self.next();
                            self.next();
                            let lo = self.hex()?;
                            0x10000 + ((hi - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF)
                        } else {
                            hi
                        };
                        s.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                    }
                    _ => {
                        return self
                            .fail("unknown escape after '\\'; write \"\\\\\" for a backslash")
                    }
                },
                Some(c) => s.push(c),
            }
        }
    }

    fn hex(&mut self) -> Result<u32, SyntaxError> {
        let v = self.rest.get(..4).and_then(|h| u32::from_str_radix(h, 16).ok());
        match v {
            Some(v) => {
                for _ in 0..4 {
                    self.next();
                }
                Ok(v)
            }
            None => self.fail("\\u needs four hex digits"),
        }
    }
}
