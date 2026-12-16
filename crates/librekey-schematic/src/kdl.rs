//! Thin adapter over the official [`kdl`] crate (KDL v2, v6.x).
//!
//! The renderer only needs a small owned tree (`KNode`), so this module
//! converts `kdl::KdlDocument` into that tree and keeps the rest of the crate
//! free of the upstream AST details.

use kdl::{KdlDocument, KdlNode, KdlValue};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    String(String),
    Number(f64),
    Bool(bool),
    Ident(String),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) | Value::Ident(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KNode {
    pub name: String,
    pub args: Vec<Value>,
    pub props: Vec<(String, Value)>,
    pub children: Vec<KNode>,
}

impl KNode {
    pub fn arg(&self, index: usize) -> Option<&Value> {
        self.args.get(index)
    }

    pub fn arg_str(&self, index: usize) -> Option<&str> {
        self.args.get(index).and_then(Value::as_str)
    }

    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn prop_str(&self, key: &str) -> Option<&str> {
        self.prop(key).and_then(Value::as_str)
    }

    pub fn prop_f64(&self, key: &str) -> Option<f64> {
        self.prop(key).and_then(Value::as_f64)
    }

    pub fn prop_bool(&self, key: &str) -> Option<bool> {
        self.prop(key).and_then(Value::as_bool)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

fn convert_value(v: &KdlValue) -> Value {
    match v {
        KdlValue::String(s) => Value::String(s.clone()),
        KdlValue::Integer(i) => Value::Number(*i as f64),
        KdlValue::Float(f) => Value::Number(*f),
        KdlValue::Bool(b) => Value::Bool(*b),
        KdlValue::Null => Value::Ident("null".to_string()),
    }
}

fn convert_node(node: &KdlNode) -> KNode {
    let mut args = Vec::new();
    let mut props = Vec::new();
    for entry in node.entries() {
        let value = convert_value(entry.value());
        match entry.name() {
            Some(name) => props.push((name.value().to_string(), value)),
            None => args.push(value),
        }
    }
    let children = node
        .children()
        .map(|doc: &KdlDocument| doc.nodes().iter().map(convert_node).collect())
        .unwrap_or_default();
    KNode { name: node.name().value().to_string(), args, props, children }
}

fn format_error(err: &kdl::KdlError, src: &str) -> String {
    let mut out = String::from("KDL parse error");
    for d in &err.diagnostics {
        let offset = d.span.offset().min(src.len());
        let line = src.as_bytes()[..offset].iter().filter(|b| **b == b'\n').count() + 1;
        let column = offset - src.as_bytes()[..offset].iter().rposition(|b| *b == b'\n').map(|p| p + 1).unwrap_or(0) + 1;
        let message = d.message.clone().unwrap_or_else(|| "invalid syntax".to_string());
        out.push_str(&format!(" at line {line}, column {column}: {message}"));
        if let Some(help) = &d.help {
            out.push_str(&format!(" (help: {help})"));
        }
    }
    out
}

/// Parse a KDL v2 document into a list of top-level [`KNode`]s.
pub fn parse(src: &str) -> Result<Vec<KNode>, Error> {
    let doc = KdlDocument::parse(src).map_err(|e| Error { message: format_error(&e, src) })?;
    Ok(doc.nodes().iter().map(convert_node).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nodes_args_props_and_children() {
        let doc = parse(
            r#"
            // comment
            schematic width=1600 height=1180 {
                title "LibreKey"
                rect x=10 y=-2.5 w=100 h=50 fill="white" visible=#true
                rows x=1 y=2 {
                    row "one"
                    row "two"
                }
            }
            "#,
        )
        .unwrap();
        assert_eq!(doc.len(), 1);
        let root = &doc[0];
        assert_eq!(root.name, "schematic");
        assert_eq!(root.prop_f64("width"), Some(1600.0));
        assert_eq!(root.children.len(), 3);
        let title = &root.children[0];
        assert_eq!(title.arg_str(0), Some("LibreKey"));
        let rect = &root.children[1];
        assert_eq!(rect.prop_f64("x"), Some(10.0));
        assert_eq!(rect.prop_f64("y"), Some(-2.5));
        assert_eq!(rect.prop_str("fill"), Some("white"));
        assert_eq!(rect.prop_bool("visible"), Some(true));
        let rows = &root.children[2];
        assert_eq!(rows.children.len(), 2);
        assert_eq!(rows.children[1].arg_str(0), Some("two"));
    }

    #[test]
    fn parses_string_escapes_comments_and_semicolon_separators() {
        let doc = parse(
            "/* block\ncomment */ text x=1 \"a\\\"b\\n\"; row \"r\"\n",
        )
        .unwrap();
        assert_eq!(doc.len(), 2);
        assert_eq!(doc[0].name, "text");
        assert_eq!(doc[0].arg_str(0), Some("a\"b\n"));
        assert_eq!(doc[1].name, "row");
        assert_eq!(doc[1].arg_str(0), Some("r"));
    }

    #[test]
    fn reports_syntax_errors_from_official_parser() {
        let err = parse("a\n  \"unterminated").unwrap_err();
        assert!(err.message.contains("line"), "{}", err.message);
        let err = parse("a { b").unwrap_err();
        assert!(err.message.contains("line"), "{}", err.message);
    }
}
