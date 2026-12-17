//! SVG renderer for the KDL schematic format.
//!
//! A `schematic` document is a flat/pre-order list of semantic primitives
//! (`panel`, `rect`, `text`, `rows`, `pill`, `line`, `polyline`, `circle`,
//! `dot`, `arrow`, `ground`, `button`, `resistor`, `led`) plus `pin`/`wire`
//! connectivity. Pins register named connection points and `wire` routes an
//! orthogonal polyline between two pins (optionally through `via` points).
//!
//! Visual appearance is driven by a [`Theme`] (see `theme.rs`); select one with
//! `<schematic style="paper|blueprint|dark|mono|pinout|sketch|pixel" …>` or the CLI `--style` flag.

use crate::kdl::{KNode, parse};
use crate::theme::{self, Theme};
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fmt::Write as _;

const FONT: &str = "-apple-system, 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei', 'Helvetica Neue', Arial, sans-serif";
const MONO: &str = "'SF Mono', 'JetBrains Mono', Menlo, Consolas, 'Liberation Mono', monospace";
const HAND_FONT: &str = "'Hannotate SC', 'HanziPen SC', 'Kaiti SC', 'STKaiti', 'Bradley Hand', 'Segoe Print', 'Comic Sans MS', 'PingFang SC', cursive";
const PIXEL_FONT: &str = "'Press Start 2P', 'Silkscreen', 'Pixelify Sans', 'Courier New', Menlo, 'PingFang SC', monospace";

#[derive(Debug, Clone, PartialEq)]
pub struct SchematicError {
    pub message: String,
}

impl SchematicError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SchematicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SchematicError {}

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

fn est_width(s: &str, size: f64, mono: bool) -> f64 {
    let mut w = 0.0;
    for ch in s.chars() {
        let wide = (ch as u32) > 0x2E80;
        w += if wide {
            size * 1.02
        } else if mono {
            size * 0.6
        } else {
            size * 0.58
        };
    }
    w
}

/// Pastel background + deep foreground colors for the pinout-style function tags.
fn soft_tag(raw: &str) -> (&'static str, &'static str) {
    match raw {
        "blue" => ("#dbeafe", "#1d4ed8"),
        "sky" => ("#e0f2fe", "#0369a1"),
        "teal" => ("#ccfbf1", "#0f766e"),
        "green" => ("#dcfce7", "#15803d"),
        "amber" => ("#fef3c7", "#b45309"),
        "red" => ("#fee2e2", "#b91c1c"),
        "purple" | "violet-600" | "violet-50" => ("#ede9fe", "#6d28d9"),
        "indigo-600" | "indigo-800" | "indigo-900" | "indigo-50" | "indigo-100" => {
            ("#e0e7ff", "#3730a3")
        }
        _ => ("#f1f5f9", "#475569"),
    }
}

fn parse_points(points: &str) -> Result<Vec<(f64, f64)>, SchematicError> {
    let mut out = Vec::new();
    for pair in points.split_whitespace() {
        let (x, y) = pair.split_once(',').ok_or_else(|| {
            SchematicError::new(format!("invalid point {pair:?}, expected \"x,y\""))
        })?;
        let x = x
            .trim()
            .parse::<f64>()
            .map_err(|_| SchematicError::new(format!("invalid x in point {pair:?}")))?;
        let y = y
            .trim()
            .parse::<f64>()
            .map_err(|_| SchematicError::new(format!("invalid y in point {pair:?}")))?;
        out.push((x, y));
    }
    Ok(out)
}

fn prop_f64(n: &KNode, key: &str, default: f64) -> f64 {
    n.prop_f64(key).unwrap_or(default)
}

fn req_f64(n: &KNode, key: &str) -> Result<f64, SchematicError> {
    n.prop_f64(key).ok_or_else(|| {
        SchematicError::new(format!("<{}> requires numeric property `{key}`", n.name))
    })
}

fn prop_raw<'a>(n: &'a KNode, key: &str, default: &'a str) -> &'a str {
    n.prop_str(key).unwrap_or(default)
}

fn marker_id(c: &str) -> String {
    format!(
        "arr-{}",
        c.trim_start_matches('#')
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
            .collect::<String>()
    )
}

struct Renderer {
    theme: &'static Theme,
    pins: HashMap<String, (f64, f64)>,
    terminals: Vec<(f64, f64, String)>,
    terminals_enabled: bool,
    markers: BTreeSet<String>,
    body: String,
    labels: String,
}

impl Renderer {
    fn new(theme: &'static Theme, terminals_enabled: bool) -> Self {
        Self {
            theme,
            pins: HashMap::new(),
            terminals: Vec::new(),
            terminals_enabled,
            markers: BTreeSet::new(),
            body: String::new(),
            labels: String::new(),
        }
    }

    fn col(&self, name: &str) -> String {
        self.theme.resolve(name)
    }

    fn prop_col(&self, n: &KNode, key: &str, default: &str) -> String {
        self.col(n.prop_str(key).unwrap_or(default))
    }

    fn collect_pins(&mut self, nodes: &[KNode]) -> Result<(), SchematicError> {
        for n in nodes {
            if n.name == "pin" || n.name == "anchor" {
                let id = n
                    .prop_str("id")
                    .or_else(|| n.arg_str(0))
                    .ok_or_else(|| {
                        SchematicError::new(format!("<{}> requires an `id` property", n.name))
                    })?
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

    #[allow(clippy::too_many_arguments)]
    fn rect(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        fill: &str,
        stroke: &str,
        sw: f64,
        radius: f64,
        dash: Option<&str>,
    ) {
        let mut extra = String::new();
        if let Some(d) = dash {
            let _ = write!(extra, " stroke-dasharray=\"{}\"", esc(d));
        }
        if self.theme.pixel {
            // 8-bit style: square corners, with stepped/notched corners on larger boxes.
            if w >= 10.0 && h >= 10.0 && radius > 0.0 {
                let c = 4.0_f64.min(w / 2.0).min(h / 2.0);
                let d = format!(
                    "M{} {}H{}V{}H{}V{}H{}V{}H{}V{}H{}V{}H{}Z",
                    num(x + c),
                    num(y),
                    num(x + w - c),
                    num(y + c),
                    num(x + w),
                    num(y + h - c),
                    num(x + w - c),
                    num(y + h),
                    num(x + c),
                    num(y + h - c),
                    num(x),
                    num(y + c),
                    num(x + c)
                );
                let _ = writeln!(
                    self.body,
                    "<path d=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\" stroke-linejoin=\"miter\"{}/>",
                    d,
                    fill,
                    stroke,
                    num(sw),
                    extra
                );
            } else {
                let _ = writeln!(
                    self.body,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"{}/>",
                    num(x),
                    num(y),
                    num(w),
                    num(h),
                    fill,
                    stroke,
                    num(sw),
                    extra
                );
            }
            return;
        }
        let _ = writeln!(
            self.body,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"{}/>",
            num(x),
            num(y),
            num(w),
            num(h),
            num(radius),
            fill,
            stroke,
            num(sw),
            extra
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn rect_opacity(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        fill: &str,
        radius: f64,
        opacity: &str,
    ) {
        let _ = writeln!(
            self.body,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" fill-opacity=\"{}\"/>",
            num(x),
            num(y),
            num(w),
            num(h),
            num(radius),
            fill,
            opacity
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        x: f64,
        y: f64,
        s: &str,
        size: f64,
        fill: &str,
        anchor: &str,
        weight: &str,
        mono: bool,
        italic: bool,
    ) {
        let fam = if self.theme.pixel {
            PIXEL_FONT
        } else if mono {
            MONO
        } else if self.theme.sketch {
            HAND_FONT
        } else {
            FONT
        };
        let style = if italic { " font-style=\"italic\"" } else { "" };
        let _ = writeln!(
            self.labels,
            "<text x=\"{}\" y=\"{}\" font-size=\"{}\" fill=\"{}\" text-anchor=\"{}\" font-family=\"{}\" font-weight=\"{}\"{}>{}</text>",
            num(x),
            num(y),
            num(size),
            fill,
            esc(anchor),
            fam,
            weight,
            style,
            esc(s)
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        stroke: &str,
        sw: f64,
        dash: Option<&str>,
    ) {
        let mut extra = String::new();
        if let Some(d) = dash {
            let _ = write!(extra, " stroke-dasharray=\"{}\"", esc(d));
        }
        let cap = if self.theme.pixel { "square" } else { "round" };
        let _ = writeln!(
            self.body,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"{}\"{}/>",
            num(x1),
            num(y1),
            num(x2),
            num(y2),
            stroke,
            num(sw),
            cap,
            extra
        );
    }

    fn polyline(&mut self, pts: &[(f64, f64)], stroke: &str, sw: f64, dash: Option<&str>) {
        let p = pts
            .iter()
            .map(|(x, y)| format!("{},{}", num(*x), num(*y)))
            .collect::<Vec<_>>()
            .join(" ");
        let mut extra = String::new();
        if let Some(d) = dash {
            let _ = write!(extra, " stroke-dasharray=\"{}\"", esc(d));
        }
        let (cap, join) = if self.theme.pixel {
            ("square", "miter")
        } else {
            ("round", "round")
        };
        let _ = writeln!(
            self.body,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"{}\" stroke-linejoin=\"{}\"{}/>",
            p,
            stroke,
            num(sw),
            cap,
            join,
            extra
        );
    }

    fn circle(&mut self, x: f64, y: f64, r: f64, fill: &str, stroke: &str, sw: f64) {
        if self.theme.pixel {
            self.rect(x - r, y - r, 2.0 * r, 2.0 * r, fill, stroke, sw, 0.0, None);
            return;
        }
        let _ = writeln!(
            self.body,
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
            num(x),
            num(y),
            num(r),
            fill,
            stroke,
            num(sw)
        );
    }

    fn dot(&mut self, x: f64, y: f64, r: f64, fill: &str) {
        if self.theme.pixel {
            let s = r * 1.7;
            self.rect(x - s / 2.0, y - s / 2.0, s, s, fill, "none", 0.0, 0.0, None);
            return;
        }
        let _ = writeln!(
            self.body,
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>",
            num(x),
            num(y),
            num(r),
            fill
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn pill(
        &mut self,
        x: f64,
        cy: f64,
        label: &str,
        color_hex: &str,
        raw_color: &str,
        align: &str,
        size: f64,
        mono: bool,
    ) {
        let mut w = 16.0;
        for ch in label.chars() {
            w += if (ch as u32) > 0x2E80 {
                size * 1.02
            } else {
                size * 0.62
            };
        }
        let h = size + 10.0;
        let x0 = match align {
            "center" => x - w / 2.0,
            "right" => x - w,
            _ => x,
        };
        if self.theme.poster {
            // Power / ground nets become solid high-contrast capsules; signal nets
            // become pastel function tags (inspired by pinout posters).
            let solid = label == "GND"
                || matches!(label, "3V3" | "5V" | "VCC" | "VBUS")
                || raw_color == "red";
            if solid {
                let fill = if label == "GND" { "#111827" } else { "#e60012" };
                let _ = writeln!(
                    self.body,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.7\"/>",
                    num(x0),
                    num(cy - h / 2.0),
                    num(w),
                    num(h),
                    num(h / 2.0),
                    fill,
                    fill
                );
                self.text(
                    x0 + w / 2.0,
                    cy + size * 0.36,
                    label,
                    size,
                    "#ffffff",
                    "middle",
                    "800",
                    mono,
                    false,
                );
            } else {
                let (bg, fg) = soft_tag(raw_color);
                let _ = writeln!(
                    self.body,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.4\"/>",
                    num(x0),
                    num(cy - h / 2.0),
                    num(w),
                    num(h),
                    num(h / 2.0),
                    bg,
                    fg
                );
                self.text(
                    x0 + w / 2.0,
                    cy + size * 0.36,
                    label,
                    size,
                    fg,
                    "middle",
                    "700",
                    mono,
                    false,
                );
            }
            return;
        }
        let fill = self.theme.surface();
        if self.theme.pixel {
            self.rect(x0, cy - h / 2.0, w, h, fill, color_hex, 2.4, 0.0, None);
        } else {
            let _ = writeln!(
                self.body,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.7\"/>",
                num(x0),
                num(cy - h / 2.0),
                num(w),
                num(h),
                num(h / 2.0),
                fill,
                color_hex
            );
        }
        self.text(
            x0 + w / 2.0,
            cy + size * 0.36,
            label,
            size,
            color_hex,
            "middle",
            "700",
            mono,
            false,
        );
    }

    fn ground(&mut self, x: f64, y: f64, c: &str) {
        self.line(x, y, x, y + 10.0, c, 2.0, None);
        self.line(x - 11.0, y + 10.0, x + 11.0, y + 10.0, c, 2.2, None);
        self.line(x - 7.0, y + 15.0, x + 7.0, y + 15.0, c, 2.2, None);
        self.line(x - 3.0, y + 20.0, x + 3.0, y + 20.0, c, 2.2, None);
    }

    fn button(&mut self, x: f64, y: f64, c: &str) {
        let fill = self.theme.surface();
        self.circle(x, y, 3.4, fill, c, 2.0);
        self.circle(x + 46.0, y, 3.4, fill, c, 2.0);
        self.line(x + 2.0, y - 15.0, x + 44.0, y - 15.0, c, 2.6, None);
        self.line(x + 23.0, y - 15.0, x + 23.0, y - 27.0, c, 2.6, None);
        self.line(x + 15.0, y - 29.0, x + 31.0, y - 29.0, c, 2.6, None);
    }

    fn resistor(&mut self, x: f64, y: f64, w: f64, h: f64, c: &str) {
        let fill = self.theme.surface();
        self.rect(x, y - h / 2.0, w, h, fill, c, 2.0, 2.0, None);
    }

    fn led(&mut self, x: f64, y: f64) {
        let fill = self.theme.resolve("amber-50");
        let stroke = self.theme.resolve("amber");
        let _ = writeln!(
            self.body,
            "<polygon points=\"{0},{1} {0},{2} {3},{4}\" fill=\"{5}\" stroke=\"{6}\" stroke-width=\"2.2\" stroke-linejoin=\"round\"/>",
            num(x),
            num(y - 12.0),
            num(y + 12.0),
            num(x + 20.0),
            num(y),
            fill,
            stroke
        );
        self.line(x + 20.0, y - 13.0, x + 20.0, y + 13.0, &stroke, 2.6, None);
        self.line(x + 8.0, y - 22.0, x + 16.0, y - 32.0, &stroke, 1.8, None);
        self.line(x + 16.0, y - 32.0, x + 19.0, y - 27.0, &stroke, 1.8, None);
        self.line(x + 17.0, y - 19.0, x + 25.0, y - 29.0, &stroke, 1.8, None);
        self.line(x + 25.0, y - 29.0, x + 28.0, y - 24.0, &stroke, 1.8, None);
    }

    fn arrow(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, c: &str) {
        let id = marker_id(c);
        self.markers.insert(c.to_string());
        let _ = writeln!(
            self.body,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2.4\" marker-end=\"url(#{})\"/>",
            num(x1),
            num(y1),
            num(x2),
            num(y2),
            c,
            id
        );
    }

    fn grid(&mut self, w: f64, h: f64) {
        let (minor, major, opacity) = self.theme.grid();
        let step = 20.0;
        let major_step = 100.0;
        if self.theme.pixel {
            let _ = writeln!(
                self.body,
                "<rect x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"url(#pixel-checker)\"/>",
                num(w),
                num(h)
            );
            return;
        }
        if self.theme.dots {
            let mut minor_d = String::new();
            let mut major_d = String::new();
            let mut yi = 1;
            let mut y = step;
            while y < h - 0.01 {
                let mut xi = 1;
                let mut x = step;
                while x < w - 0.01 {
                    let d = if xi % 5 == 0 && yi % 5 == 0 {
                        &mut major_d
                    } else {
                        &mut minor_d
                    };
                    let _ = write!(d, "M{} {}l0.01 0", num(x), num(y));
                    x += step;
                    xi += 1;
                }
                y += step;
                yi += 1;
            }
            if !minor_d.is_empty() {
                let _ = writeln!(
                    self.body,
                    "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"2.1\" stroke-linecap=\"round\" stroke-opacity=\"{}\"/>",
                    minor_d, minor, opacity
                );
            }
            if !major_d.is_empty() {
                let _ = writeln!(
                    self.body,
                    "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"3.0\" stroke-linecap=\"round\" stroke-opacity=\"{}\"/>",
                    major_d, major, opacity
                );
            }
            return;
        }
        let mut minor_d = String::new();
        let mut major_d = String::new();
        let mut x = step;
        while x < w - 0.01 {
            let d = if (x / major_step).fract().abs() < 1e-9 {
                &mut major_d
            } else {
                &mut minor_d
            };
            let _ = write!(d, "M{} 0V{}", num(x), num(h));
            x += step;
        }
        let mut y = step;
        while y < h - 0.01 {
            let d = if (y / major_step).fract().abs() < 1e-9 {
                &mut major_d
            } else {
                &mut minor_d
            };
            let _ = write!(d, "M0 {}H{}", num(y), num(w));
            y += step;
        }
        if !minor_d.is_empty() {
            let _ = writeln!(
                self.body,
                "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"0.7\" stroke-opacity=\"{}\"/>",
                minor_d, minor, opacity
            );
        }
        if !major_d.is_empty() {
            let _ = writeln!(
                self.body,
                "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.0\" stroke-opacity=\"{}\"/>",
                major_d, major, opacity
            );
        }
    }

    fn frame(&mut self, w: f64, h: f64) {
        let c = self.theme.rule();
        if self.theme.pixel {
            // Chunky arcade screen border with solid corner brackets.
            self.rect(10.0, 10.0, w - 20.0, h - 20.0, "none", c, 3.0, 4.0, None);
            let a = self.theme.header_accent();
            for (x, y, bw, bh) in [
                (10.0, 10.0, 22.0, 5.0),
                (10.0, 10.0, 5.0, 22.0),
                (w - 32.0, 10.0, 22.0, 5.0),
                (w - 15.0, 10.0, 5.0, 22.0),
                (10.0, h - 15.0, 22.0, 5.0),
                (10.0, h - 32.0, 5.0, 22.0),
                (w - 32.0, h - 15.0, 22.0, 5.0),
                (w - 15.0, h - 32.0, 5.0, 22.0),
            ] {
                self.rect(x, y, bw, bh, a, "none", 0.0, 0.0, None);
            }
            return;
        }
        self.rect(12.0, 12.0, w - 24.0, h - 24.0, "none", c, 1.0, 2.5, None);
        let t = 12.0;
        for (cx, cy, sx, sy) in [
            (12.0, 12.0, 1.0, 1.0),
            (w - 12.0, 12.0, -1.0, 1.0),
            (12.0, h - 12.0, 1.0, -1.0),
            (w - 12.0, h - 12.0, -1.0, -1.0),
        ] {
            self.line(cx, cy, cx + sx * t, cy, c, 1.8, None);
            self.line(cx, cy, cx, cy + sy * t, c, 1.8, None);
        }
    }

    fn render_terminals(&mut self) {
        let terminals = std::mem::take(&mut self.terminals);
        for (x, y, c) in terminals {
            let fill = self.theme.terminal_fill();
            self.circle(x, y, 3.2, fill, &c, 1.8);
        }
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
                let fill = self.prop_col(n, "fill", "white");
                let stroke = self.prop_col(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.0);
                let radius = prop_f64(n, "radius", 10.0);
                if self.theme.pixel {
                    // Hard offset drop shadow block (no blur/opacity), classic 8-bit depth.
                    self.rect(x + 5.0, y + 5.0, w, h, "#000000", "none", 0.0, radius, None);
                } else if self.theme.box_shadow_enabled() {
                    let (sc, so) = self.theme.shadow();
                    self.rect_opacity(x + 3.0, y + 4.0, w, h, sc, radius + 1.0, so);
                }
                self.rect(x, y, w, h, &fill, &stroke, sw, radius, None);
                if let Some(title) = n.prop_str("title") {
                    let tsize = prop_f64(n, "title-size", 15.5);
                    let tcolor = self.prop_col(n, "title-color", "ink");
                    let accent = match n.prop_str("accent") {
                        Some(a) => self.col(a),
                        None => match n.prop_str("stroke") {
                            Some(s) if s != "ink" => self.col(s),
                            _ => self.theme.panel_accent().to_string(),
                        },
                    };
                    self.rect(
                        x + 16.0,
                        y + 16.0,
                        4.0,
                        (tsize * 0.8).max(9.0),
                        &accent,
                        "none",
                        0.0,
                        2.0,
                        None,
                    );
                    self.text(
                        x + 28.0,
                        y + 30.0,
                        title,
                        tsize,
                        &tcolor,
                        "start",
                        "800",
                        false,
                        false,
                    );
                }
                if let Some(sub) = n.prop_str("subtitle") {
                    let scolor = self.prop_col(n, "subtitle-color", "muted");
                    self.text(
                        x + 28.0,
                        y + 50.0,
                        sub,
                        11.8,
                        &scolor,
                        "start",
                        "400",
                        false,
                        false,
                    );
                }
            }
            "rect" => {
                let (x, y) = (req_f64(n, "x")?, req_f64(n, "y")?);
                let (w, h) = (req_f64(n, "w")?, req_f64(n, "h")?);
                let fill = self.prop_col(n, "fill", "white");
                let stroke = self.prop_col(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.0);
                let radius = prop_f64(n, "radius", 10.0);
                let dash = n.prop_str("dash").map(|s| s.to_string());
                self.rect(x, y, w, h, &fill, &stroke, sw, radius, dash.as_deref());
            }
            "text" => {
                let s = n
                    .arg_str(0)
                    .ok_or_else(|| SchematicError::new("<text> requires a string argument"))?;
                let (x, y) = (req_f64(n, "x")?, req_f64(n, "y")?);
                let size = prop_f64(n, "size", 13.0);
                let fill = self.prop_col(n, "fill", "ink");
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
                let fill = self.prop_col(n, "fill", "ink");
                let weight = weight(n.prop_str("weight"));
                for (i, child) in n.children.iter().enumerate() {
                    if child.name != "row" {
                        continue;
                    }
                    let s = child
                        .arg_str(0)
                        .or_else(|| child.prop_str("text"))
                        .ok_or_else(|| SchematicError::new("<row> requires a string argument"))?;
                    self.text(
                        x,
                        y + i as f64 * lh,
                        s,
                        size,
                        &fill,
                        "start",
                        &weight,
                        false,
                        false,
                    );
                }
                return Ok(());
            }
            "pill" => {
                let s = n
                    .arg_str(0)
                    .ok_or_else(|| SchematicError::new("<pill> requires a label argument"))?;
                let x = req_f64(n, "x")?;
                let y = req_f64(n, "y")?;
                let raw_color = prop_raw(n, "color", "blue");
                let c = self.col(raw_color);
                let align = prop_raw(n, "align", "left");
                let size = prop_f64(n, "size", 12.0);
                let mono = n.prop_bool("mono").unwrap_or(true);
                self.pill(x, y, s, &c, raw_color, align, size, mono);
            }
            "line" => {
                let c = self.prop_col(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.2);
                let dash = n.prop_str("dash").map(|s| s.to_string());
                self.line(
                    req_f64(n, "x1")?,
                    req_f64(n, "y1")?,
                    req_f64(n, "x2")?,
                    req_f64(n, "y2")?,
                    &c,
                    sw,
                    dash.as_deref(),
                );
            }
            "polyline" => {
                let pts = parse_points(prop_raw(n, "points", ""))?;
                let c = self.prop_col(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.4);
                let dash = n.prop_str("dash").map(|s| s.to_string());
                self.polyline(&pts, &c, sw, dash.as_deref());
            }
            "circle" => {
                let fill = self.prop_col(n, "fill", "white");
                let stroke = self.prop_col(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.0);
                self.circle(
                    req_f64(n, "x")?,
                    req_f64(n, "y")?,
                    req_f64(n, "r")?,
                    &fill,
                    &stroke,
                    sw,
                );
            }
            "dot" => {
                let fill = self.prop_col(n, "fill", "ink");
                self.dot(
                    req_f64(n, "x")?,
                    req_f64(n, "y")?,
                    prop_f64(n, "r", 4.0),
                    &fill,
                );
            }
            "arrow" => {
                let c = self.prop_col(n, "color", "ink");
                self.arrow(
                    req_f64(n, "x1")?,
                    req_f64(n, "y1")?,
                    req_f64(n, "x2")?,
                    req_f64(n, "y2")?,
                    &c,
                );
            }
            "ground" => {
                let c = self.prop_col(n, "color", "ink");
                self.ground(req_f64(n, "x")?, req_f64(n, "y")?, &c);
            }
            "button" => {
                let c = self.prop_col(n, "color", "ink");
                self.button(req_f64(n, "x")?, req_f64(n, "y")?, &c);
            }
            "resistor" => {
                let c = self.prop_col(n, "color", "ink");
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
                let c = self.prop_col(n, "color", "ink");
                let name = n
                    .prop_str("name")
                    .or_else(|| n.arg_str(0))
                    .ok_or_else(|| SchematicError::new("<pin> requires a `name` property"))?;
                let name_size = prop_f64(n, "name-size", 14.0);
                let note_size = prop_f64(n, "note-size", 11.8);
                let note_color = self.prop_col(n, "note-color", "muted");
                let raw_note_color = prop_raw(n, "note-color", "muted");
                if self.theme.poster {
                    // Pinout-poster style: pin name becomes a pale blue chip and the note
                    // becomes a pastel function tag.
                    let chip_h = name_size + 9.0;
                    let nw = est_width(name, name_size, true) + 16.0;
                    let note_h = note_size + 8.0;
                    match side {
                        "left" => {
                            self.line(x, y, x + stub, y, &c, 2.4, None);
                            let nx = x + stub + 12.0;
                            self.rect(
                                nx,
                                y - chip_h / 2.0,
                                nw,
                                chip_h,
                                "#e8f1fb",
                                "#9ec5e8",
                                1.3,
                                6.0,
                                None,
                            );
                            self.text(
                                nx + 8.0,
                                y + name_size * 0.36,
                                name,
                                name_size,
                                "#0f172a",
                                "start",
                                "700",
                                true,
                                false,
                            );
                            if let Some(note) = n.prop_str("note") {
                                let (bg, fg) = soft_tag(raw_note_color);
                                let note_w = est_width(note, note_size, false) + 14.0;
                                let note_x = nx + nw + 8.0;
                                self.rect(
                                    note_x,
                                    y - note_h / 2.0,
                                    note_w,
                                    note_h,
                                    bg,
                                    "none",
                                    0.0,
                                    5.0,
                                    None,
                                );
                                self.text(
                                    note_x + 7.0,
                                    y + note_size * 0.36 + 0.6,
                                    note,
                                    note_size,
                                    fg,
                                    "start",
                                    "600",
                                    false,
                                    false,
                                );
                            }
                        }
                        "right" => {
                            self.line(x - stub, y, x, y, &c, 2.4, None);
                            let right = x - stub - 12.0;
                            let nx = right - nw;
                            self.rect(
                                nx,
                                y - chip_h / 2.0,
                                nw,
                                chip_h,
                                "#e8f1fb",
                                "#9ec5e8",
                                1.3,
                                6.0,
                                None,
                            );
                            self.text(
                                nx + 8.0,
                                y + name_size * 0.36,
                                name,
                                name_size,
                                "#0f172a",
                                "start",
                                "700",
                                true,
                                false,
                            );
                            if let Some(note) = n.prop_str("note") {
                                let (bg, fg) = soft_tag(raw_note_color);
                                let note_w = est_width(note, note_size, false) + 14.0;
                                let note_x = nx - 8.0 - note_w;
                                self.rect(
                                    note_x,
                                    y - note_h / 2.0,
                                    note_w,
                                    note_h,
                                    bg,
                                    "none",
                                    0.0,
                                    5.0,
                                    None,
                                );
                                self.text(
                                    note_x + 7.0,
                                    y + note_size * 0.36 + 0.6,
                                    note,
                                    note_size,
                                    fg,
                                    "start",
                                    "600",
                                    false,
                                    false,
                                );
                            }
                        }
                        other => {
                            return Err(SchematicError::new(format!(
                                "<pin> side must be left/right, got {other:?}"
                            )));
                        }
                    }
                } else {
                    match side {
                        "left" => {
                            self.line(x, y, x + stub, y, &c, 2.4, None);
                            self.text(
                                x + stub + 14.0,
                                y + 5.0,
                                name,
                                name_size,
                                &c,
                                "start",
                                "700",
                                true,
                                false,
                            );
                            if let Some(note) = n.prop_str("note") {
                                self.text(
                                    x + stub + 68.0,
                                    y + 5.0,
                                    note,
                                    note_size,
                                    &note_color,
                                    "start",
                                    "400",
                                    false,
                                    false,
                                );
                            }
                        }
                        "right" => {
                            self.line(x - stub, y, x, y, &c, 2.4, None);
                            self.text(
                                x - stub - 14.0,
                                y + 5.0,
                                name,
                                name_size,
                                &c,
                                "end",
                                "700",
                                true,
                                false,
                            );
                            if let Some(note) = n.prop_str("note") {
                                self.text(
                                    x - stub - 68.0,
                                    y + 5.0,
                                    note,
                                    note_size,
                                    &note_color,
                                    "end",
                                    "400",
                                    false,
                                    false,
                                );
                            }
                        }
                        other => {
                            return Err(SchematicError::new(format!(
                                "<pin> side must be left/right, got {other:?}"
                            )));
                        }
                    }
                }
                if self.terminals_enabled {
                    self.terminals.push((x, y, c));
                }
            }
            "wire" => {
                let from = n
                    .arg_str(0)
                    .ok_or_else(|| SchematicError::new("<wire> requires `from` pin id"))?;
                let to = n
                    .arg_str(1)
                    .ok_or_else(|| SchematicError::new("<wire> requires `to` pin id"))?;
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
                let c = self.prop_col(n, "stroke", "ink");
                let sw = prop_f64(n, "sw", 2.4);
                let dash = n.prop_str("dash").map(|s| s.to_string());
                self.polyline(&pts, &c, sw, dash.as_deref());
            }
            other => {
                return Err(SchematicError::new(format!(
                    "unknown schematic node <{other}>"
                )));
            }
        }
        if !n.children.is_empty() {
            self.render_nodes(&n.children)?;
        }
        Ok(())
    }
}

/// Render a KDL schematic document into an SVG string using its own `style`
/// property (default: `paper`).
pub fn render_svg(src: &str) -> Result<String, SchematicError> {
    render_svg_with_style(src, None)
}

/// Render a KDL schematic document into an SVG string, optionally overriding
/// the document's `style` property (`paper`, `blueprint`, `dark`, `mono`, `pinout`,
/// `sketch`, `pixel`, or an alias).
pub fn render_svg_with_style(
    src: &str,
    style_override: Option<&str>,
) -> Result<String, SchematicError> {
    let nodes = parse(src).map_err(|e| SchematicError::new(e.to_string()))?;
    let root = nodes
        .iter()
        .find(|n| n.name == "schematic")
        .ok_or_else(|| SchematicError::new("document must contain a top-level <schematic> node"))?;
    let w = req_f64(root, "width")?;
    let h = req_f64(root, "height")?;

    let style_name = style_override
        .or_else(|| root.prop_str("style"))
        .or_else(|| root.prop_str("theme"))
        .unwrap_or("paper");
    let theme = theme::lookup(style_name).ok_or_else(|| {
        SchematicError::new(format!(
            "unknown style {style_name:?}; available: {}",
            theme::names().join(", ")
        ))
    })?;

    let grid_enabled = root.prop_bool("grid").unwrap_or(theme.grid_default);
    let terminals_enabled = root.prop_bool("terminals").unwrap_or(true);
    let bg = match root.prop_str("bg") {
        Some(name) => theme.resolve(name),
        None => theme.resolve("bg"),
    };

    let mut r = Renderer::new(theme, terminals_enabled);
    r.collect_pins(&root.children)?;

    if grid_enabled {
        r.grid(w, h);
    }
    if theme.frame {
        r.frame(w, h);
    }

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
    let accent = theme.header_accent();
    let rule = theme.rule();
    if theme.pixel {
        // 8-bit HUD header: boxed title plate with hard shadow, boxed badge, thick divider.
        let ink = theme.resolve("ink");
        let muted = theme.resolve("muted");
        if let Some(t) = &title {
            let tw = est_width(t, 24.0, false) + 58.0;
            let (hx, hy) = (36.0, 18.0);
            r.rect(
                hx + 5.0,
                hy + 5.0,
                tw,
                46.0,
                "#000000",
                "none",
                0.0,
                0.0,
                None,
            );
            r.rect(
                hx,
                hy,
                tw,
                46.0,
                theme.resolve("slate100").as_str(),
                accent,
                3.0,
                0.0,
                None,
            );
            r.rect(
                hx + 10.0,
                hy + 11.0,
                8.0,
                24.0,
                accent,
                "none",
                0.0,
                0.0,
                None,
            );
            r.text(
                hx + 28.0,
                hy + 31.0,
                t,
                24.0,
                &ink,
                "start",
                "800",
                false,
                false,
            );
        }
        if let Some(s) = &subtitle {
            r.text(40.0, 90.0, s, 13.5, &muted, "start", "400", false, false);
        }
        if let Some(b) = &badge {
            let bw = est_width(b, 13.0, false) + 44.0;
            let bx = w - 36.0 - bw;
            let by = 18.0;
            r.rect(
                bx + 4.0,
                by + 4.0,
                bw,
                38.0,
                "#000000",
                "none",
                0.0,
                0.0,
                None,
            );
            r.rect(bx, by, bw, 38.0, theme.surface(), accent, 3.0, 0.0, None);
            r.text(
                bx + bw / 2.0,
                by + 25.0,
                b,
                13.0,
                accent,
                "middle",
                "700",
                false,
                false,
            );
        }
        r.rect(36.0, 100.0, w - 72.0, 4.0, rule, "none", 0.0, 0.0, None);
        r.rect(36.0, 100.0, 72.0, 4.0, accent, "none", 0.0, 0.0, None);
        if let Some(f) = &footer {
            r.text(
                w / 2.0,
                h - 20.0,
                f,
                11.5,
                theme.resolve("faint").as_str(),
                "middle",
                "400",
                false,
                false,
            );
        }
    } else if theme.poster {
        // Pinout-poster header: solid orange title banner + outlined badge box.
        let title_text = title.as_deref().unwrap_or("");
        if !title_text.is_empty() {
            let tw = est_width(title_text, 23.0, false) + 52.0;
            r.rect(36.0, 20.0, tw, 54.0, accent, "none", 0.0, 16.0, None);
            r.text(
                62.0, 56.0, title_text, 23.0, "#ffffff", "start", "800", false, false,
            );
        }
        if let Some(b) = &badge {
            let bw = est_width(b, 18.0, false) + 46.0;
            let bx = w - 36.0 - bw;
            r.rect(bx, 20.0, bw, 54.0, "#ffffff", "#111827", 2.4, 16.0, None);
            r.text(
                bx + bw / 2.0,
                55.0,
                b,
                18.0,
                accent,
                "middle",
                "800",
                false,
                false,
            );
        }
        if let Some(s) = &subtitle {
            r.text(
                40.0,
                102.0,
                s,
                14.0,
                theme.resolve("muted").as_str(),
                "start",
                "500",
                false,
                false,
            );
        }
        if let Some(f) = &footer {
            r.text(
                w / 2.0,
                h - 20.0,
                f,
                11.5,
                theme.resolve("faint").as_str(),
                "middle",
                "400",
                false,
                false,
            );
        }
    } else {
        r.rect(36.0, 24.0, 6.0, 42.0, accent, "none", 0.0, 3.0, None);
        if let Some(t) = &title {
            r.text(
                56.0,
                50.0,
                t,
                29.0,
                theme.resolve("ink").as_str(),
                "start",
                "800",
                false,
                false,
            );
        }
        if let Some(s) = &subtitle {
            r.text(
                56.0,
                81.0,
                s,
                14.5,
                theme.resolve("muted").as_str(),
                "start",
                "400",
                false,
                false,
            );
        }
        if let Some(b) = &badge {
            r.pill(
                w - 44.0,
                46.0,
                b,
                theme.resolve("muted").as_str(),
                "muted",
                "right",
                12.0,
                false,
            );
        }
        r.line(36.0, 98.0, w - 36.0, 98.0, rule, 1.2, None);
        r.line(36.0, 98.0, 92.0, 98.0, accent, 3.0, None);
        if let Some(f) = &footer {
            r.text(
                w / 2.0,
                h - 20.0,
                f,
                11.5,
                theme.resolve("faint").as_str(),
                "middle",
                "400",
                false,
                false,
            );
        }
    }

    r.render_nodes(&root.children)?;
    r.render_terminals();

    let mut out = String::new();
    let _ = writeln!(
        out,
        "<!-- generated by librekey-schematic · style={} -->",
        theme.name
    );
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">",
        num(w),
        num(h),
        num(w),
        num(h)
    );
    let _ = writeln!(out, "<defs>");
    if theme.pixel {
        let (minor, _, _) = theme.grid();
        let _ = writeln!(
            out,
            "  <pattern id=\"pixel-checker\" width=\"16\" height=\"16\" patternUnits=\"userSpaceOnUse\">"
        );
        let _ = writeln!(
            out,
            "    <rect width=\"8\" height=\"8\" fill=\"{minor}\" fill-opacity=\"0.55\"/>"
        );
        let _ = writeln!(
            out,
            "    <rect x=\"8\" y=\"8\" width=\"8\" height=\"8\" fill=\"{minor}\" fill-opacity=\"0.55\"/>"
        );
        let _ = writeln!(out, "  </pattern>");
    }
    if theme.sketch {
        // Wobble strokes/rects slightly so they read as hand-drawn ink.
        let _ = writeln!(
            out,
            "  <filter id=\"rough\" x=\"-2%\" y=\"-2%\" width=\"104%\" height=\"104%\">"
        );
        let _ = writeln!(
            out,
            "    <feTurbulence type=\"fractalNoise\" baseFrequency=\"0.015 0.022\" numOctaves=\"2\" seed=\"11\" result=\"noise\"/>"
        );
        let _ = writeln!(
            out,
            "    <feDisplacementMap in=\"SourceGraphic\" in2=\"noise\" scale=\"3.6\" xChannelSelector=\"R\" yChannelSelector=\"G\"/>"
        );
        let _ = writeln!(out, "  </filter>");
    }
    let marker_path = if theme.pixel {
        "M0,0 L0,8 L8,4 z"
    } else {
        "M0,0 L0,6 L9,3 z"
    };
    let (marker_refx, marker_refy) = if theme.pixel { ("7", "4") } else { ("8", "3") };
    for c in &r.markers {
        let id = marker_id(c);
        let _ = writeln!(
            out,
            "  <marker id=\"{id}\" markerWidth=\"10\" markerHeight=\"10\" refX=\"{marker_refx}\" refY=\"{marker_refy}\" orient=\"auto\" markerUnits=\"strokeWidth\"><path d=\"{marker_path}\" fill=\"{c}\"/></marker>"
        );
    }
    let _ = writeln!(out, "</defs>");
    let _ = writeln!(
        out,
        "<rect x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
        num(w),
        num(h),
        bg
    );
    if theme.sketch {
        let _ = writeln!(out, "<g filter=\"url(#rough)\">");
    } else if theme.pixel {
        let _ = writeln!(out, "<g class=\"shapes\" shape-rendering=\"crispEdges\">");
    } else {
        let _ = writeln!(out, "<g class=\"shapes\">");
    }
    out.push_str(&r.body);
    let _ = writeln!(out, "</g>");
    let _ = writeln!(out, "<g class=\"labels\">");
    out.push_str(&r.labels);
    let _ = writeln!(out, "</g>");
    out.push_str("</svg>\n");
    Ok(out)
}

#[cfg(test)]
mod tests;
