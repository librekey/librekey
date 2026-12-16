use std::path::PathBuf;

#[test]
fn renders_all_docs_schematics() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/schematics");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).expect("docs/schematics must exist") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("kdl") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        let rendered = librekey_schematic::render(&src).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(rendered.svg.starts_with("<svg "), "{}", path.display());
        assert!(rendered.svg.contains("</svg>"), "{}", path.display());
        assert!(rendered.width >= 800.0 && rendered.height >= 600.0, "{}", path.display());
        count += 1;
    }
    assert!(count >= 3, "expected at least 3 schematic KDL files, found {count}");
}
