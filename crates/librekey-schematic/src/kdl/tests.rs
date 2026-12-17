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
