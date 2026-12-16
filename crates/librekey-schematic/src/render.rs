//! SVG renderer for the KDL schematic format.
//!
//! A `schematic` document is a flat/pre-order list of semantic primitives
//! (`panel`, `rect`, `text`, `rows`, `pill`, `line`, `polyline`, `circle`,
//! `dot`, `arrow`, `ground`, `button`, `resistor`, `led`) plus `pin`/`wire`
//! connectivity. Pins register named connection points and `wire` routes an
//! orthogonal polyline between two pins (optionally through `via` points).

use crate::kdl::{parse, KNode};
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fmt::Write as _;

const FONT: &str = "-apple-system, 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei', 'Helvetica Neue', Arial, sans-serif";
const MONO: &str = "'SF Mono', 'JetBrains Mono', Menlo, Consolas, 'Liberation Mono', monospace";

const INK: &str = "#0f172a";
const MUTED: &str = "#475569";
const FAINT: &str = "#94a3b8";

#[derive(Debug, Clone, PartialEq)]
pub struct SchematicError {
    pub message: String,
}

impl SchematicError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl fmt::Display for SchematicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SchematicError {}

fn color(name: &str) -> String {
    let mapped = match name {
        "bg" => "#f8fafc",
        "ink" => INK,
        "muted" => MUTED,
        "faint" => FAINT,
        "panel" | "white" => "#ffffff",
        "blue" => "#1d4ed8",
        "sky" => "#0369a1",
        "teal" => "#0f766e",
        "green" => "#15803d",
        "amber" => "#b45309",
        "red" => "#b91c1c",
        "purple" => "#6d28d9",
        "slate-100" => "#f1f5f9",
        "slate-200" => "#e2e8f0",
        "slate-300" => "#cbd5e1",
        "slate-400" => "#94a3b8",
        "slate-500" => "#64748b",
        "blue-50" => "#eff6ff",
        "blue-100" => "#dbeafe",
        "blue-900" => "#1e3a8a",
        "indigo-50" => "#eef2ff",
        "indigo-100" => "#e0e7ff",
        "indigo-800" => "#312e81",
        "indigo-900" => "#3730a3",
        "indigo-600" => "#4f46e5",
        "violet-50" => "#ede9fe",
        "violet-600" => "#7c3aed",
        "amber-50" => "#fef3c7",
        "amber-100" => "#fde68a",
        "amber-900" => "#78350f",
        "teal-50" => "#ecfdf5",
        "teal-100" => "#f0fdfa",
        "teal-900" => "#115e59",
        "teal-950" => "#065f46",
        "green-50" => "#f0fdf4",
        "red-50" => "#fef2f2",
        "none" | "transparent" => "none",
        other => other,
    };
    mapped.to_string()
}

fn resolve(value: Option<&str>, default: &str) -> String {
    color(value.unwrap_or(default))
}

fn num(v: f64) -> String {
    if (v.fract()).abs() < 1e-9 {
        format!("{}", v as i64)
    } else {
        let mut s = format!("{:.2}", v);
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        s
    }
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn weight(w: Option<&str>) -> String {
    match w {
        None => "400".into(),
        Some("normal") => "400".into(),
        Some("bold") => "700".into(),
        Some("heavy") | Some("black") => "800".into(),
        Some(other) => other.to_string(),
    }
}

fn parse_points(points: &str) -> Result<Vec<(f64, f64)>, SchematicError> {
    let mut out = Vec::new();
    for pair in points.split_whitespace() {
        let (x, y) = pair
            .split_once(',')
            .ok_or_else(|| SchematicError::new(format!("invalid point {pair:?}, expected \"x,y\"")))?;
        let x = x.trim().parse::<f64>().map_err(|_| SchematicError::new(format!("invalid x in point {pair:?}")))?;
        let y = y.trim().parse::<f64>().map_err(|_| SchematicError::new(format!("invalid y in point {pair:?}")))?;
        out.push((x, y));
    }
    Ok(out)
}

fn prop_f64(n: &KNode, key: &str, default: f64) -> f64 {
    n.prop_f64(key).unwrap_or(default)
}

fn req_f64(n: &KNode, key: &str) -> Result<f64, SchematicError> {
    n.prop_f64(key).ok_or_else(|| SchematicError::new(format!("<{}> requires numeric property `{key}`", n.name)))
}

fn prop_color(n: &KNode, key: &str, default: &str) -> String {
    resolve(n.prop_str(key), default)
}

fn prop_raw<'a>(n: &'a KNode, key: &str, default: &'a str) -> &'a str {
    n.prop_str(key).unwrap_or(default)
}

struct Renderer {
    pins: HashMap<String, (f64, f64)>,
    markers: BTreeSet<String>,
    body: String,
}

impl Renderer {
    fn new() -> Self {
        Self { pins: HashMap::new(), markers: BTreeSet::new(), body: String::new() }
    }

    fn collect_pins(&mut self, nodes: &[KNode]) -> Result<(), SchematicError> {
        for n in nodes {
            if n.name == "pin" || n.name == "anchor" {
                let id = n
                    .prop_str("id")
                    .or_else(|| n.arg_str(0))
                    .ok_or_else(|| SchematicError::new(format!("<{}> requires an `id` property", n.name)))?
                    .to_string();
                let x = req_f64(n, "x")?;
                let y = req_f64(n, "y")?;
                if self.pins.insert(id.clone(), (x, y)).is_some() {
                    return Err(SchematicError::new(format!("duplicate pin id {id:?}")));
                }
            }
            self.collect_pins(&n.children)?;
        }
        Ok(())
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, fill: &str, stroke: &str, sw: f64, radius: f64, dash: Option<&str>) {
        let mut extra = String::new();
        if let Some(d) = dash {
            let _ = write!(extra, " stroke-dasharray=\"{}\"", esc(d));
        }
        let _ = writeln!(
            self.body,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"{}/>",
            num(x), num(y), num(w), num(h), num(radius), fill, stroke, num(sw), extra
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, x: f64, y: f64, s: &str, size: f64, fill: &str, anchor: &str, weight: &str, mono: bool, italic: bool) {
        let fam = if mono { MONO } else { FONT };
        let style = if italic { " font-style=\"italic\"" } else { "" };
        let _ = writeln!(
            self.body,
            "<text x=\"{}\" y=\"{}\" font-size=\"{}\" fill=\"{}\" text-anchor=\"{}\" font-family=\"{}\" font-weight=\"{}\"{}>{}</text>",
            num(x), num(y), num(size), fill, esc(anchor), fam, weight, style, esc(s)
        );
    }

    fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, stroke: &str, sw: f64, dash: Option<&str>) {
        let mut extra = String::new();
        if let Some(d) = dash {
            let _ = write!(extra, " stroke-dasharray=\"{}\"", esc(d));
        }
        let _ = writeln!(
            self.body,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"{}/>",
            num(x1), num(y1), num(x2), num(y2), stroke, num(sw), extra
        );
    }

    fn polyline(&mut self, pts: &[(f64, f64)], stroke: &str, sw: f64, dash: Option<&str>) {
        let p = pts.iter().map(|(x, y)| format!("{},{}", num(*x), num(*y))).collect::<Vec<_>>().join(" ");
        let mut extra = String::new();
        if let Some(d) = dash {
            let _ = write!(extra, " stroke-dasharray=\"{}\"", esc(d));
        }
        let _ = writeln!(
            self.body,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{}/>",
            p, stroke, num(sw), extra
        );
    }

    fn circle(&mut self, x: f64, y: f64, r: f64, fill: &str, stroke: &str, sw: f64) {
        let _ = writeln!(
            self.body,
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
            num(x), num(y), num(r), fill, stroke, num(sw)
        );
    }

    fn dot(&mut self, x: f64, y: f64, r: f64, fill: &str) {
        let _ = writeln!(self.body, "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>", num(x), num(y), num(r), fill);
    }

    fn pill(&mut self, x: f64, cy: f64, label: &str, color_hex: &str, align: &str, size: f64, mono: bool) {
        let mut w = 16.0;
        for ch in label.chars() {
            w += if (ch as u32) > 0x2E80 { size * 1.02 } else { size * 0.62 };
        }
        let h = size + 10.0;
        let x0 = match align {
            "center" => x - w / 2.0,
            "right" => x - w,
            _ => x,
        };
        let _ = writeln!(
            self.body,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"#ffffff\" stroke=\"{}\" stroke-width=\"1.7\"/>",
            num(x0), num(cy - h / 2.0), num(w), num(h), num(h / 2.0), color_hex
        );
        self.text(x0 + w / 2.0, cy + size * 0.36, label, size, color_hex, "middle", "700", mono, false);
    }

    fn ground(&mut self, x: f64, y: f64, c: &str) {
        self.line(x, y, x, y + 10.0, c, 2.0, None);
        self.line(x - 11.0, y + 10.0, x + 11.0, y + 10.0, c, 2.2, None);
        self.line(x - 7.0, y + 15.0, x + 7.0, y + 15.0, c, 2.2, None);
        self.line(x - 3.0, y + 20.0, x + 3.0, y + 20.0, c, 2.2, None);
    }

    fn button(&mut self, x: f64, y: f64, c: &str) {
        self.circle(x, y, 4.0, "#ffffff", c, 2.0);
        self.circle(x + 46.0, y, 4.0, "#ffffff", c, 2.0);
        self.line(x - 2.0, y - 14.0, x + 48.0, y - 14.0, c, 2.6, None);
        self.line(x + 23.0, y - 14.0, x + 23.0, y - 26.0, c, 2.6, None);
    }

    fn resistor(&mut self, x: f64, y: f64, w: f64, h: f64, c: &str) {
        self.rect(x, y - h / 2.0, w, h, "#ffffff", c, 2.0, 3.0, None);
    }

    fn led(&mut self, x: f64, y: f64) {
        let fill = color("amber-50");
        let stroke = color("amber");
        let _ = writeln!(
            self.body,
            "<polygon points=\"{0},{1} {0},{2} {3},{4}\" fill=\"{5}\" stroke=\"{6}\" stroke-width=\"2.2\" stroke-linejoin=\"round\"/>",
            num(x), num(y - 12.0), num(y + 12.0), num(x + 20.0), num(y), fill, stroke
        );
        self.line(x + 20.0, y - 13.0, x + 20.0, y + 13.0, &stroke, 2.6, None);
        self.line(x + 8.0, y - 22.0, x + 16.0, y - 32.0, &stroke, 1.8, None);
        self.line(x + 16.0, y - 32.0, x + 19.0, y - 27.0, &stroke, 1.8, None);
        self.line(x + 17.0, y - 19.0, x + 25.0, y - 29.0, &stroke, 1.8, None);
        self.line(x + 25.0, y - 29.0, x + 28.0, y - 24.0, &stroke, 1.8, None);
    }

    fn arrow(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, c: &str) {
        let id = format!("arr-{}", c.trim_start_matches('#').chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect::<String>());
        self.markers.insert(c.to_string());
        let _ = writeln!(
            self.body,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2.4\" marker-end=\"url(#{})\"/>",
            num(x1), num(y1), num(x2), num(y2), c, id
        );
    }

    fn render_nodes(&mut self, nodes: &[KNode]) -> Result<(), SchematicError> {
        for n in nodes {
            self.render_node(n)?;
        }
        Ok(())
    }

    fn render_node(&mut self, n: &KNode) -> Result<(), SchematicError> {
        match n.name.as_str() {
            "title" | "subtitle" | "badge" | "footer" | "anchor" => return Ok(()),
            "group" => {}
            "panel" => {
                let (x, y) = (req_f64(n, "x")?, req_f64(n, "y")?);
                let (w, h) = (req_f64(n, "w")?, req_f64(n, "h")?);
                let fill = prop_color(n, "fill", "white");
                let stroke = prop_color(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.0);
                let radius = prop_f64(n, "radius", 10.0);
                self.rect(x, y, w, h, &fill, &stroke, sw, radius, None);
                if let Some(title) = n.prop_str("title") {
                    let tsize = prop_f64(n, "title-size", 15.5);
                    let tcolor = prop_color(n, "title-color", "ink");
                    self.text(x + 16.0, y + 30.0, title, tsize, &tcolor, "start", "800", false, false);
                }
                if let Some(sub) = n.prop_str("subtitle") {
                    let scolor = prop_color(n, "subtitle-color", "muted");
                    self.text(x + 16.0, y + 50.0, sub, 11.8, &scolor, "start", "400", false, false);
                }
            }
            "rect" => {
                let (x, y) = (req_f64(n, "x")?, req_f64(n, "y")?);
                let (w, h) = (req_f64(n, "w")?, req_f64(n, "h")?);
                let fill = prop_color(n, "fill", "white");
                let stroke = prop_color(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.0);
                let radius = prop_f64(n, "radius", 10.0);
                let dash = n.prop_str("dash").map(|s| s.to_string());
                self.rect(x, y, w, h, &fill, &stroke, sw, radius, dash.as_deref());
            }
            "text" => {
                let s = n.arg_str(0).ok_or_else(|| SchematicError::new("<text> requires a string argument"))?;
                let (x, y) = (req_f64(n, "x")?, req_f64(n, "y")?);
                let size = prop_f64(n, "size", 13.0);
                let fill = prop_color(n, "fill", "ink");
                let anchor = prop_raw(n, "anchor", "start");
                let weight = weight(n.prop_str("weight"));
                let mono = n.prop_bool("mono").unwrap_or(false);
                let italic = n.prop_bool("italic").unwrap_or(false);
                self.text(x, y, s, size, &fill, anchor, &weight, mono, italic);
            }
            "rows" => {
                let x = req_f64(n, "x")?;
                let y = req_f64(n, "y")?;
                let size = prop_f64(n, "size", 12.5);
                let lh = prop_f64(n, "lh", 20.0);
                let fill = prop_color(n, "fill", "ink");
                let weight = weight(n.prop_str("weight"));
                for (i, child) in n.children.iter().enumerate() {
                    if child.name != "row" {
                        continue;
                    }
                    let s = child.arg_str(0).or_else(|| child.prop_str("text")).ok_or_else(|| {
                        SchematicError::new("<row> requires a string argument")
                    })?;
                    self.text(x, y + i as f64 * lh, s, size, &fill, "start", &weight, false, false);
                }
                return Ok(());
            }
            "pill" => {
                let s = n.arg_str(0).ok_or_else(|| SchematicError::new("<pill> requires a label argument"))?;
                let x = req_f64(n, "x")?;
                let y = req_f64(n, "y")?;
                let c = prop_color(n, "color", "blue");
                let align = prop_raw(n, "align", "left");
                let size = prop_f64(n, "size", 12.0);
                let mono = n.prop_bool("mono").unwrap_or(true);
                self.pill(x, y, s, &c, align, size, mono);
            }
            "line" => {
                let c = prop_color(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.2);
                let dash = n.prop_str("dash").map(|s| s.to_string());
                self.line(req_f64(n, "x1")?, req_f64(n, "y1")?, req_f64(n, "x2")?, req_f64(n, "y2")?, &c, sw, dash.as_deref());
            }
            "polyline" => {
                let pts = parse_points(prop_raw(n, "points", ""))?;
                let c = prop_color(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.4);
                let dash = n.prop_str("dash").map(|s| s.to_string());
                self.polyline(&pts, &c, sw, dash.as_deref());
            }
            "circle" => {
                let fill = prop_color(n, "fill", "white");
                let stroke = prop_color(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.0);
                self.circle(req_f64(n, "x")?, req_f64(n, "y")?, req_f64(n, "r")?, &fill, &stroke, sw);
            }
            "dot" => {
                let fill = prop_color(n, "fill", "ink");
                self.dot(req_f64(n, "x")?, req_f64(n, "y")?, prop_f64(n, "r", 4.0), &fill);
            }
            "arrow" => {
                let c = prop_color(n, "color", "ink");
                self.arrow(req_f64(n, "x1")?, req_f64(n, "y1")?, req_f64(n, "x2")?, req_f64(n, "y2")?, &c);
            }
            "ground" => {
                let c = prop_color(n, "color", "ink");
                self.ground(req_f64(n, "x")?, req_f64(n, "y")?, &c);
            }
            "button" => {
                let c = prop_color(n, "color", "ink");
                self.button(req_f64(n, "x")?, req_f64(n, "y")?, &c);
            }
            "resistor" => {
                let c = prop_color(n, "color", "ink");
                let x = req_f64(n, "x")?;
                let y = req_f64(n, "y")?;
                self.resistor(x, y, prop_f64(n, "w", 62.0), prop_f64(n, "h", 20.0), &c);
            }
            "led" => {
                self.led(req_f64(n, "x")?, req_f64(n, "y")?);
            }
            "pin" => {
                let side = prop_raw(n, "side", "left");
                let x = req_f64(n, "x")?;
                let y = req_f64(n, "y")?;
                let stub = prop_f64(n, "stub", 50.0);
                let c = prop_color(n, "color", "ink");
                let name = n
                    .prop_str("name")
                    .or_else(|| n.arg_str(0))
                    .ok_or_else(|| SchematicError::new("<pin> requires a `name` property"))?;
                let name_size = prop_f64(n, "name-size", 14.0);
                let note_size = prop_f64(n, "note-size", 11.8);
                let note_color = prop_color(n, "note-color", "muted");
                match side {
                    "left" => {
                        self.line(x, y, x + stub, y, &c, 2.4, None);
                        self.text(x + stub + 14.0, y + 5.0, name, name_size, &c, "start", "700", true, false);
                        if let Some(note) = n.prop_str("note") {
                            self.text(x + stub + 68.0, y + 5.0, note, note_size, &note_color, "start", "400", false, false);
                        }
                    }
                    "right" => {
                        self.line(x - stub, y, x, y, &c, 2.4, None);
                        self.text(x - stub - 14.0, y + 5.0, name, name_size, &c, "end", "700", true, false);
                        if let Some(note) = n.prop_str("note") {
                            self.text(x - stub - 68.0, y + 5.0, note, note_size, &note_color, "end", "400", false, false);
                        }
                    }
                    other => {
                        return Err(SchematicError::new(format!("<pin> side must be left/right, got {other:?}")));
                    }
                }
            }
            "wire" => {
                let from = n.arg_str(0).ok_or_else(|| SchematicError::new("<wire> requires `from` pin id"))?;
                let to = n.arg_str(1).ok_or_else(|| SchematicError::new("<wire> requires `to` pin id"))?;
                let start = *self
                    .pins
                    .get(from)
                    .ok_or_else(|| SchematicError::new(format!("<wire> unknown pin {from:?}")))?;
                let end = *self
                    .pins
                    .get(to)
                    .ok_or_else(|| SchematicError::new(format!("<wire> unknown pin {to:?}")))?;
                let mut pts = vec![start];
                if let Some(via) = n.prop_str("via") {
                    pts.extend(parse_points(via)?);
                }
                pts.push(end);
                let c = prop_color(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.4);
                let dash = n.prop_str("dash").map(|s| s.to_string());
                self.polyline(&pts, &c, sw, dash.as_deref());
            }
            other => {
                return Err(SchematicError::new(format!("unknown schematic node <{other}>")));
            }
        }
        if !n.children.is_empty() {
            self.render_nodes(&n.children)?;
        }
        Ok(())
    }

}

/// Render a KDL schematic document into an SVG string.
pub fn render_svg(src: &str) -> Result<String, SchematicError> {
    let nodes = parse(src).map_err(|e| SchematicError::new(e.to_string()))?;
    let root = nodes
        .iter()
        .find(|n| n.name == "schematic")
        .ok_or_else(|| SchematicError::new("document must contain a top-level <schematic> node"))?;
    let w = req_f64(root, "width")?;
    let h = req_f64(root, "height")?;
    let bg = prop_color(root, "bg", "bg");

    let mut r = Renderer::new();
    r.collect_pins(&root.children)?;

    r.rect(0.0, 0.0, w, h, &bg, "none", 0.0, 0.0, None);

    // Header / footer (declarative nodes, independent of order).
    let mut title = None;
    let mut subtitle = None;
    let mut badge = None;
    let mut footer = None;
    for n in &root.children {
        match n.name.as_str() {
            "title" => title = n.arg_str(0).map(str::to_string),
            "subtitle" => subtitle = n.arg_str(0).map(str::to_string),
            "badge" => badge = n.arg_str(0).map(str::to_string),
            "footer" => footer = n.arg_str(0).map(str::to_string),
            _ => {}
        }
    }
    if let Some(t) = &title {
        r.text(44.0, 50.0, t, 29.0, INK, "start", "800", false, false);
    }
    if let Some(s) = &subtitle {
        r.text(44.0, 82.0, s, 15.0, MUTED, "start", "400", false, false);
    }
    if let Some(b) = &badge {
        r.pill(w - 44.0, 46.0, b, &color("muted"), "right", 12.0, false);
    }
    r.line(44.0, 98.0, w - 44.0, 98.0, &color("slate-300"), 1.5, None);
    if let Some(f) = &footer {
        r.text(w / 2.0, h - 16.0, f, 12.0, FAINT, "middle", "400", false, false);
    }

    r.render_nodes(&root.children)?;

    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">",
        num(w), num(h), num(w), num(h)
    );
    let _ = writeln!(out, "<defs>");
    for c in &r.markers {
        let id = format!(
            "arr-{}",
            c.trim_start_matches('#')
                .chars()
                .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
                .collect::<String>()
        );
        let _ = writeln!(
            out,
            "  <marker id=\"{id}\" markerWidth=\"10\" markerHeight=\"10\" refX=\"8\" refY=\"3\" orient=\"auto\" markerUnits=\"strokeWidth\"><path d=\"M0,0 L0,6 L9,3 z\" fill=\"{c}\"/></marker>"
        );
    }
    let _ = writeln!(out, "</defs>");
    out.push_str(&r.body);
    out.push_str("</svg>\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = r#"
schematic width=400 height=300 {
    title "测试 原理图"
    subtitle "sub"
    badge "demo"
    footer "foot"
    panel x=10 y=110 w=120 h=80 title="P1" stroke="blue" {
        rows x=26 y=160 size=12 lh=18 {
            row "line one"
            row "line <two> & more"
        }
    }
    pin id="a" side="left" x=180 y=150 name="PA0"
    pin id="b" side="right" x=380 y=150 name="PB8" note="SCL"
    wire "a" "b" via="300,150" stroke="red"
    pill x=300 y=250 "3V3" color="red"
    arrow x1=200 y1=220 x2=260 y2=220 color="green"
}
"#;

    #[test]
    fn renders_svg_with_header_pins_wire_marker_and_escaped_text() {
        let svg = render_svg(MINI).unwrap();
        assert!(svg.starts_with("<svg xmlns="));
        assert!(svg.contains("width=\"400\" height=\"300\""));
        assert!(svg.contains("测试 原理图"));
        assert!(svg.contains("line &lt;two&gt; &amp; more"));
        assert!(svg.contains("points=\"180,150 300,150 380,150\""));
        assert!(svg.contains("stroke=\"#b91c1c\""));
        assert!(svg.contains("<marker id=\"arr-15803d\""));
        assert!(svg.contains("marker-end=\"url(#arr-15803d)\""));
        assert!(svg.contains("PA0"));
        assert!(svg.contains("PB8"));
        assert!(svg.contains("SCL"));
    }

    #[test]
    fn unknown_pin_and_node_are_errors() {
        let err = render_svg("schematic width=10 height=10 { wire \"x\" \"y\" }").unwrap_err();
        assert!(err.message.contains("unknown pin"));
        let err = render_svg("schematic width=10 height=10 { bogus }").unwrap_err();
        assert!(err.message.contains("unknown schematic node"));
    }

    #[test]
    fn missing_root_is_error() {
        assert!(render_svg("foo 1").is_err());
    }

    #[test]
    fn duplicate_pin_id_is_error() {
        let src = "schematic width=10 height=10 { pin id=\"a\" x=0 y=0 name=\"A\"; pin id=\"a\" x=1 y=1 name=\"B\" }";
        assert!(render_svg(src).unwrap_err().message.contains("duplicate pin"));
    }
}