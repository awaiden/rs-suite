//! Streaming pretty printer, laid out like `jq .`.

use std::io::{self, Write};

use crate::model::{Document, Kind, escape_controls};

const ANSI_RESET: &str = "\x1b[0m";
const ANSI_BOLD: &str = "\x1b[1m";
const ANSI_KEY: &str = "\x1b[1;34m";
const ANSI_STRING: &str = "\x1b[32m";
const ANSI_NULL: &str = "\x1b[2m";

/// Writes `doc` with two-space indentation, keeping every token as written.
pub fn write_pretty(out: &mut impl Write, doc: &Document, color: bool) -> io::Result<()> {
    let paint = |out: &mut dyn Write, style: &str, text: &str| {
        if color && !style.is_empty() {
            write!(out, "{style}{text}{ANSI_RESET}")
        } else {
            out.write_all(text.as_bytes())
        }
    };
    // Containers still open.
    let mut open: Vec<usize> = Vec::new();
    for (i, node) in doc.nodes.iter().enumerate() {
        write!(out, "{:width$}", "", width = 2 * open.len())?;
        if let Some(key) = doc.key(i) {
            paint(out, ANSI_KEY, &escape_controls(key))?;
            out.write_all(b": ")?;
        }
        if node.kind.is_container() {
            let (start, end) = brackets(node.kind);
            paint(out, ANSI_BOLD, start)?;
            if doc.child_count(i) > 0 {
                out.write_all(b"\n")?;
                open.push(i);
                continue;
            }
            paint(out, ANSI_BOLD, end)?;
        } else {
            let style = match node.kind {
                Kind::String => ANSI_STRING,
                Kind::Null => ANSI_NULL,
                _ => "",
            };
            paint(out, style, &escape_controls(doc.token(i)))?;
        }
        // Close every container that ends with this node.
        while let Some(&top) = open.last() {
            if doc.nodes[top].end as usize != i + 1 {
                break;
            }
            open.pop();
            write!(out, "\n{:width$}", "", width = 2 * open.len())?;
            paint(out, ANSI_BOLD, brackets(doc.nodes[top].kind).1)?;
        }
        if !open.is_empty() {
            out.write_all(b",")?;
        }
        out.write_all(b"\n")?;
    }
    out.flush()
}

fn brackets(kind: Kind) -> (&'static str, &'static str) {
    if kind == Kind::Object {
        ("{", "}")
    } else {
        ("[", "]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(text: &str, color: bool) -> String {
        let doc = Document::parse(text.as_bytes().to_vec()).unwrap();
        let mut out = Vec::new();
        write_pretty(&mut out, &doc, color).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn matches_jq_layout_and_keeps_tokens() {
        let out = render(
            r#"{"b":1.00,"a":[[],{},{"c":"\u00e9"}],"d":null,"e":{"f":[true]}}"#,
            false,
        );
        assert_eq!(
            out,
            "{\n  \"b\": 1.00,\n  \"a\": [\n    [],\n    {},\n    {\n      \"c\": \"\\u00e9\"\n    }\n  ],\n  \"d\": null,\n  \"e\": {\n    \"f\": [\n      true\n    ]\n  }\n}\n"
        );
        assert_eq!(render(" 7 ", false), "7\n");
        assert_eq!(render("{ }", false), "{}\n");
    }

    #[test]
    fn colors_only_when_asked_and_escapes_controls() {
        let input = "{\"k\u{9b}\":\"\u{7f}\"}";
        let plain = render(input, false);
        assert_eq!(plain, "{\n  \"k\\u009b\": \"\\u007f\"\n}\n");
        assert!(render(input, true).contains(ANSI_STRING));
        assert!(!render(input, true).contains('\u{9b}'));
    }
}
