//! JSON parser that keeps key order, duplicate keys and the text of every token.

use std::borrow::Cow;
use std::fmt;

/// Deepest accepted nesting of objects and arrays.
pub const MAX_DEPTH: usize = 512;

/// Type of a JSON value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Object,
    Array,
    String,
    Number,
    Bool,
    Null,
}

impl Kind {
    pub fn is_container(self) -> bool {
        matches!(self, Self::Object | Self::Array)
    }
}

/// One value. Nodes are stored in document (pre-)order, so the first child of node `i` is
/// `i + 1` and the next sibling of a node is its `end`.
#[derive(Debug, Clone, Copy)]
pub struct Node {
    pub kind: Kind,
    /// Nesting level; the root is 0.
    pub depth: u16,
    /// Parent node; the root is its own parent.
    pub parent: u32,
    /// Position among the parent's children.
    pub index: u32,
    /// One past the last node of this subtree.
    pub end: u32,
    /// Byte offset of a scalar token.
    start: u32,
    /// Byte length of a scalar token, or the number of children of a container.
    len: u32,
    key_start: u32,
    /// Byte length of the key token including its quotes; 0 without a key.
    key_len: u32,
}

/// Why a document was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub column: usize,
    pub message: &'static str,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.column, self.message
        )
    }
}

/// A parsed document: the source text plus its nodes.
#[derive(Debug)]
pub struct Document {
    text: String,
    pub nodes: Vec<Node>,
}

impl Document {
    /// Parses exactly one JSON value (RFC 8259); a leading byte order mark is ignored.
    pub fn parse(bytes: Vec<u8>) -> Result<Self, ParseError> {
        // Offsets are stored as u32.
        if u32::try_from(bytes.len()).is_err() {
            return Err(ParseError {
                line: 1,
                column: 1,
                message: "document is 4 GiB or larger",
            });
        }
        let text = String::from_utf8(bytes).map_err(|e| {
            let at = e.utf8_error().valid_up_to();
            error_at(e.as_bytes(), at, "invalid UTF-8")
        })?;
        let mut parser = Parser {
            bytes: text.as_bytes(),
            pos: if text.starts_with('\u{feff}') { 3 } else { 0 },
            nodes: Vec::new(),
        };
        parser
            .document()
            .map_err(|message| error_at(text.as_bytes(), parser.pos, message))?;
        let nodes = parser.nodes;
        Ok(Self { text, nodes })
    }

    fn slice(&self, start: u32, len: u32) -> &str {
        &self.text[start as usize..start as usize + len as usize]
    }

    /// Source text of a scalar value; empty for containers.
    pub fn token(&self, i: usize) -> &str {
        let node = &self.nodes[i];
        if node.kind.is_container() {
            ""
        } else {
            self.slice(node.start, node.len)
        }
    }

    /// Source text of the key, quotes included; `None` for the root and array items.
    pub fn key(&self, i: usize) -> Option<&str> {
        let node = &self.nodes[i];
        (node.key_len > 0).then(|| self.slice(node.key_start, node.key_len))
    }

    /// Number of members or items of a container.
    pub fn child_count(&self, i: usize) -> usize {
        let node = &self.nodes[i];
        if node.kind.is_container() {
            node.len as usize
        } else {
            0
        }
    }

    /// jq filter selecting node `i`. Among duplicate keys jq picks the last one.
    pub fn path(&self, mut i: usize) -> String {
        let mut parts = Vec::new();
        while i != 0 {
            let node = &self.nodes[i];
            parts.push(match self.key(i) {
                Some(key) if is_identifier(unquote(key)) => format!(".{}", unquote(key)),
                Some(key) => format!("[{}]", escape_controls(key)),
                None => format!("[{}]", node.index),
            });
            i = node.parent as usize;
        }
        parts.reverse();
        let path = parts.concat();
        if path.starts_with('.') {
            path
        } else {
            format!(".{path}")
        }
    }

    /// Nodes whose key or scalar value contains `query`, ignoring case, in document order.
    pub fn search(&self, query: &str) -> Vec<u32> {
        let query = query.to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let hit = |token: &str| contains_lowercase(&decode(token), &query);
        (0..self.nodes.len())
            .filter(|&i| {
                self.key(i).is_some_and(hit)
                    || (!self.nodes[i].kind.is_container() && hit(self.token(i)))
            })
            .map(|i| i as u32)
            .collect()
    }
}

/// Text of a string token without its quotes, escapes left as written.
pub fn unquote(token: &str) -> &str {
    token
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(token)
}

/// Writes DEL and C1 characters (the only controls a valid JSON string may hold literally)
/// as `\u00XX`: the same value, safe for a terminal.
pub fn escape_controls(token: &str) -> Cow<'_, str> {
    if !token.chars().any(char::is_control) {
        return Cow::Borrowed(token);
    }
    let mut out = String::with_capacity(token.len());
    for c in token.chars() {
        if c.is_control() {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// Value of a string token; other tokens, and strings with lone surrogates, stay as written.
fn decode(token: &str) -> Cow<'_, str> {
    if token.starts_with('"')
        && token.contains('\\')
        && let Ok(text) = serde_json::from_str::<String>(token)
    {
        return Cow::Owned(text);
    }
    Cow::Borrowed(unquote(token))
}

fn contains_lowercase(haystack: &str, needle: &str) -> bool {
    if haystack.is_ascii() {
        // No allocation for the common case, which keeps search fast on large documents.
        haystack
            .as_bytes()
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
    } else {
        haystack.to_lowercase().contains(needle)
    }
}

/// Whether jq accepts `.key` for this key.
fn is_identifier(key: &str) -> bool {
    const KEYWORDS: [&str; 20] = [
        "and", "or", "not", "if", "then", "elif", "else", "end", "as", "def", "reduce", "foreach",
        "try", "catch", "import", "include", "label", "break", "module", "__loc__",
    ];
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !KEYWORDS.contains(&key)
}

fn error_at(bytes: &[u8], at: usize, message: &'static str) -> ParseError {
    let before = &bytes[..at.min(bytes.len())];
    let line_start = before
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |p| p + 1);
    ParseError {
        line: before.iter().filter(|&&b| b == b'\n').count() + 1,
        // Characters, not bytes: UTF-8 continuation bytes do not count.
        column: before[line_start..]
            .iter()
            .filter(|&&b| b & 0xC0 != 0x80)
            .count()
            + 1,
        message,
    }
}

/// Iterative parser: nesting uses a `Vec`, never the call stack.
struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    nodes: Vec<Node>,
}

type Step<T = ()> = Result<T, &'static str>;

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.pos += usize::from(found);
        found
    }

    fn document(&mut self) -> Step {
        // Indices of the containers still open.
        let mut open: Vec<usize> = Vec::new();
        let mut key = (0, 0);
        loop {
            self.skip_space();
            let node = self.nodes.len();
            let parent = open.last().copied().unwrap_or(0);
            let index = match open.last() {
                Some(&p) => {
                    self.nodes[p].len += 1;
                    self.nodes[p].len - 1
                }
                None => 0,
            };
            let start = self.pos;
            let kind = self.value()?;
            self.nodes.push(Node {
                kind,
                depth: open.len() as u16,
                parent: parent as u32,
                index,
                end: node as u32 + 1,
                start: start as u32,
                len: if kind.is_container() {
                    0
                } else {
                    (self.pos - start) as u32
                },
                key_start: key.0,
                key_len: key.1,
            });
            key = (0, 0);

            if kind.is_container() {
                if open.len() >= MAX_DEPTH {
                    self.pos = start;
                    return Err("nesting is deeper than 512 levels");
                }
                self.skip_space();
                let close = if kind == Kind::Object { b'}' } else { b']' };
                if !self.eat(close) {
                    open.push(node);
                    if kind == Kind::Object {
                        key = self.member_key()?;
                    }
                    continue;
                }
            }

            // A value is complete: close containers until a comma asks for another one.
            loop {
                self.skip_space();
                let Some(&top) = open.last() else {
                    return match self.peek() {
                        None => Ok(()),
                        Some(_) => Err("unexpected text after the value"),
                    };
                };
                let object = self.nodes[top].kind == Kind::Object;
                if self.eat(b',') {
                    if object {
                        key = self.member_key()?;
                    }
                    break;
                }
                if !self.eat(if object { b'}' } else { b']' }) {
                    return Err(if object {
                        "expected `,` or `}`"
                    } else {
                        "expected `,` or `]`"
                    });
                }
                self.nodes[top].end = self.nodes.len() as u32;
                open.pop();
            }
        }
    }

    /// Consumes a scalar, or the opening bracket of a container.
    fn value(&mut self) -> Step<Kind> {
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                Ok(Kind::Object)
            }
            Some(b'[') => {
                self.pos += 1;
                Ok(Kind::Array)
            }
            Some(b'"') => self.string().map(|()| Kind::String),
            Some(b'-' | b'0'..=b'9') => self.number().map(|()| Kind::Number),
            Some(_) => {
                for (word, kind) in [
                    ("true", Kind::Bool),
                    ("false", Kind::Bool),
                    ("null", Kind::Null),
                ] {
                    if self.bytes[self.pos..].starts_with(word.as_bytes()) {
                        self.pos += word.len();
                        return Ok(kind);
                    }
                }
                Err("expected a value")
            }
            None => Err("unexpected end of input, expected a value"),
        }
    }

    fn member_key(&mut self) -> Step<(u32, u32)> {
        self.skip_space();
        if self.peek() != Some(b'"') {
            return Err("expected a string key");
        }
        let start = self.pos;
        self.string()?;
        let key = (start as u32, (self.pos - start) as u32);
        self.skip_space();
        if !self.eat(b':') {
            return Err("expected `:`");
        }
        Ok(key)
    }

    fn string(&mut self) -> Step {
        self.pos += 1;
        loop {
            match self.peek() {
                None => return Err("unterminated string"),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(());
                }
                Some(b'\\') => {
                    self.pos += 1;
                    match self.peek() {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                            self.pos += 1;
                        }
                        Some(b'u') => {
                            self.pos += 1;
                            for _ in 0..4 {
                                if !self.peek().is_some_and(|b| b.is_ascii_hexdigit()) {
                                    return Err("invalid \\u escape");
                                }
                                self.pos += 1;
                            }
                        }
                        _ => return Err("invalid escape"),
                    }
                }
                Some(0..=0x1F) => return Err("control character in string"),
                Some(_) => self.pos += 1,
            }
        }
    }

    fn digits(&mut self) -> Step {
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            Err("expected a digit")
        } else {
            Ok(())
        }
    }

    fn number(&mut self) -> Step {
        self.eat(b'-');
        if self.eat(b'0') {
            if self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err("leading zero in number");
            }
        } else {
            self.digits()?;
        }
        if self.eat(b'.') {
            self.digits()?;
        }
        if self.eat(b'e') || self.eat(b'E') {
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            self.digits()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Document, ParseError> {
        Document::parse(text.as_bytes().to_vec())
    }

    #[test]
    fn keeps_order_duplicates_and_number_text() {
        let doc = parse(r#"{"z":1.50,"a":[1E+400,-0,{}],"z":12345678901234567890123}"#).unwrap();
        let keys: Vec<_> = (0..doc.nodes.len()).filter_map(|i| doc.key(i)).collect();
        assert_eq!(keys, [r#""z""#, r#""a""#, r#""z""#]);
        let tokens: Vec<_> = (0..doc.nodes.len())
            .map(|i| doc.token(i))
            .filter(|t| !t.is_empty())
            .collect();
        assert_eq!(tokens, ["1.50", "1E+400", "-0", "12345678901234567890123"]);
        assert_eq!(doc.child_count(0), 3);
        assert_eq!(doc.child_count(2), 3);
        assert_eq!(doc.nodes[2].end, 6);
    }

    #[test]
    fn accepts_scalars_and_bom() {
        for text in ["1", "\"x\"", " null \r\n", "\u{feff}[]", r#""\ud800\n\/""#] {
            assert!(parse(text).is_ok(), "{text:?}");
        }
    }

    #[test]
    fn rejects_invalid_documents() {
        for text in [
            "",
            "{",
            "[1,]",
            "[1 2]",
            "[1}",
            r#"{"a":1,}"#,
            r#"{a:1}"#,
            r#"{"a" 1}"#,
            "01",
            "1.",
            ".5",
            "1e",
            "-",
            "+1",
            "NaN",
            "tru",
            "truex",
            "\"abc",
            "\"\\x\"",
            "\"\\u12g4\"",
            "\"a\tb\"",
            "1 2",
            "{} x",
            "]",
        ] {
            assert!(parse(text).is_err(), "{text:?}");
        }
        assert!(Document::parse(b"\"\xff\"".to_vec()).is_err());
    }

    #[test]
    fn reports_line_and_column_in_characters() {
        let err = parse("{\n  \"é\": x\n}").unwrap_err();
        assert_eq!((err.line, err.column), (2, 8));
        assert_eq!(err.to_string(), "line 2, column 8: expected a value");
    }

    #[test]
    fn limits_depth_without_overflowing() {
        let nest = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(parse(&nest(MAX_DEPTH)).is_ok());
        assert!(parse(&nest(MAX_DEPTH + 1)).is_err());
        assert!(parse(&"[".repeat(5_000_000)).is_err());
        assert!(parse(&"{\"a\":".repeat(1_000_000)).is_err());
    }

    #[test]
    fn builds_jq_paths() {
        let doc = parse(r#"{"a":[{"b c":1,"if":2,"_d":[[3]],"é\"":4}]}"#).unwrap();
        let paths: Vec<_> = (0..doc.nodes.len()).map(|i| doc.path(i)).collect();
        assert_eq!(
            paths,
            [
                ".",
                ".a",
                ".a[0]",
                r#".a[0]["b c"]"#,
                r#".a[0]["if"]"#,
                ".a[0]._d",
                ".a[0]._d[0]",
                ".a[0]._d[0][0]",
                r#".a[0]["é\""]"#,
            ]
        );
        assert_eq!(parse("[1]").unwrap().path(1), ".[0]");
        assert_eq!(parse(r#"{"1":0}"#).unwrap().path(1), r#".["1"]"#);
        assert_eq!(parse("{\"\u{7f}\":0}").unwrap().path(1), r#".["\u007f"]"#);
    }

    #[test]
    fn searches_decoded_keys_and_values() {
        let doc =
            parse(r#"{"Name":"caf\u00e9","n":[12.5,true,null],"ÇAY":{"name":"x\ny"}}"#).unwrap();
        assert_eq!(doc.search("name"), [1, 7]);
        assert_eq!(doc.search("CAFÉ"), [1]);
        assert_eq!(doc.search("çay"), [6]);
        assert_eq!(doc.search("2.5"), [3]);
        assert_eq!(doc.search("ru"), [4]);
        assert_eq!(doc.search("x\ny"), [7]);
        assert!(doc.search("").is_empty());
        assert!(doc.search("u00e9").is_empty());
    }
}
