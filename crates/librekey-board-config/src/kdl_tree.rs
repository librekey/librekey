//! Minimal owned tree over the official `kdl` crate (KDL v2, v6.x).

use kdl::{KdlDocument, KdlNode, KdlValue};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    String(String),
    Integer(i128),
    Float(f64),
    Bool(bool),
    Null,
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i128(&self) -> Option<i128> {
        match self {
            Value::Integer(i) => Some(*i),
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

    pub fn child(&self, name: &str) -> Option<&KNode> {
        self.children.iter().find(|n| n.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a KNode> + 'a {
        self.children.iter().filter(move |n| n.name == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub message: String,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self { message }
    }
}

fn convert_value(v: &KdlValue) -> Value {
    match v {
        KdlValue::String(s) => Value::String(s.clone()),
        KdlValue::Integer(i) => Value::Integer(*i),
        KdlValue::Float(f) => Value::Float(*f),
        KdlValue::Bool(b) => Value::Bool(*b),
        KdlValue::Null => Value::Null,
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
    KNode {
        name: node.name().value().to_string(),
        args,
        props,
        children,
    }
}

fn format_error(err: &kdl::KdlError, src: &str) -> String {
    let mut out = String::from("KDL parse error");
    for d in &err.diagnostics {
        let offset = d.span.offset().min(src.len());
        let line = src.as_bytes()[..offset]
            .iter()
            .filter(|b| **b == b'\n')
            .count()
            + 1;
        let column = offset
            - src.as_bytes()[..offset]
                .iter()
                .rposition(|b| *b == b'\n')
                .map(|p| p + 1)
                .unwrap_or(0)
            + 1;
        let message = d
            .message
            .clone()
            .unwrap_or_else(|| "invalid syntax".to_string());
        out.push_str(&format!(" at line {line}, column {column}: {message}"));
    }
    out
}

pub fn parse(src: &str) -> Result<Vec<KNode>, Error> {
    let doc = KdlDocument::parse(src).map_err(|e| Error::new(format_error(&e, src)))?;
    Ok(doc.nodes().iter().map(convert_node).collect())
}
