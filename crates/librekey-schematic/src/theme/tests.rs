use super::*;

#[test]
fn themes_are_unique_and_aliases_resolve() {
    let mut names: Vec<&str> = all().iter().map(|t| t.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all().len());
    assert!(all().len() >= 5);
    assert_eq!(lookup("datasheet").unwrap().name, "paper");
    assert_eq!(lookup("print").unwrap().name, "mono");
    assert_eq!(lookup("poster").unwrap().name, "pinout");
    assert!(lookup("nonsense").is_none());
    let pinout = lookup("pinout").unwrap();
    assert!(pinout.poster && !pinout.frame && !pinout.grid_default);
    assert_eq!(lookup("handdrawn").unwrap().name, "sketch");
    let sketch = lookup("sketch").unwrap();
    assert!(sketch.sketch && sketch.dots && sketch.grid_default);
    assert_eq!(lookup("8bit").unwrap().name, "pixel");
    assert_eq!(lookup("8-bit").unwrap().name, "pixel");
    let pixel = lookup("pixel").unwrap();
    assert!(pixel.pixel && pixel.frame && !pixel.sketch && !pixel.poster);
}

#[test]
fn raw_hex_and_none_pass_through() {
    let t = lookup("paper").unwrap();
    assert_eq!(t.resolve("#123456"), "#123456");
    assert_eq!(t.resolve("none"), "none");
    assert_eq!(t.resolve("white"), t.surface());
}
