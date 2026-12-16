//! LibreKey schematic toolkit: KDL text definitions rendered to SVG (and PNG).
//!
//! The crate is host-only tooling (std) with zero external dependencies: it
//! ships a small KDL 1.0-subset parser and an SVG renderer. PNG output is
//! produced by the CLI through a locally installed headless Chrome/Chromium.

pub mod kdl;
pub mod render;

pub use render::{render_svg, SchematicError};

/// A rendered schematic together with its declared canvas size.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub svg: String,
    pub width: f64,
    pub height: f64,
}

/// Render a KDL schematic source into SVG plus canvas dimensions.
pub fn render(src: &str) -> Result<Rendered, SchematicError> {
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
    let svg = render::render_svg(src)?;
    Ok(Rendered { svg, width, height })
}
