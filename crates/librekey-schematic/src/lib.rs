//! LibreKey schematic toolkit: KDL v2 text definitions rendered to SVG (and PNG).
//!
//! The crate is host-only tooling (std). Parsing uses the official `kdl` crate;
//! rendering produces SVG with one of several built-in themes (`paper`,
//! `blueprint`, `dark`, `mono`), and PNG output is produced by the CLI through
//! a locally installed headless Chrome/Chromium.

pub mod kdl;
pub mod render;
pub mod theme;

pub use render::{SchematicError, render_svg, render_svg_with_style};
pub use theme::{Theme, all as themes, lookup as lookup_theme, names as theme_names};

/// A rendered schematic together with its declared canvas size.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub svg: String,
    pub width: f64,
    pub height: f64,
}

/// Render a KDL schematic source into SVG plus canvas dimensions, using the
/// document's own `style` property (default `paper`).
pub fn render(src: &str) -> Result<Rendered, SchematicError> {
    render_with_style(src, None)
}

/// Render a KDL schematic source with an optional style override.
pub fn render_with_style(
    src: &str,
    style_override: Option<&str>,
) -> Result<Rendered, SchematicError> {
    let nodes = kdl::parse(src).map_err(|e| SchematicError::new(e.to_string()))?;
    let root = nodes
        .iter()
        .find(|n| n.name == "schematic")
        .ok_or_else(|| SchematicError::new("document must contain a top-level <schematic> node"))?;
    let width = root
        .prop_f64("width")
        .ok_or_else(|| SchematicError::new("<schematic> requires numeric property `width`"))?;
    let height = root
        .prop_f64("height")
        .ok_or_else(|| SchematicError::new("<schematic> requires numeric property `height`"))?;
    let svg = render::render_svg_with_style(src, style_override)?;
    Ok(Rendered { svg, width, height })
}
