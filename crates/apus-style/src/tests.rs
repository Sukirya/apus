use super::*;

#[test]
fn parses_colors() {
    assert_eq!(Color::parse_hex("#fff"), Some(Color { r: 255, g: 255, b: 255, a: 255 }));
    assert_eq!(Color::parse_hex("#1f2937"), Some(Color { r: 0x1f, g: 0x29, b: 0x37, a: 255 }));
    assert_eq!(Color::parse_hex("nope"), None);
}

#[test]
fn parses_border_gradient_shadow_and_opacity() {
    let mut s = Style::default();
    s.set("border", "2px solid #334155").unwrap();
    let edge = BorderEdge { width: 2.0, color: Color::parse_hex("#334155") };
    assert_eq!(s.borders.uniform_edge(), Some(edge));

    s.set("border-bottom", "1px solid #0f172a").unwrap();
    assert_eq!(s.borders.bottom.width, 1.0);
    assert_eq!(s.borders.bottom.color, Color::parse_hex("#0f172a"));
    assert_eq!(s.borders.top, edge);
    assert_eq!(s.borders.uniform_edge(), None);

    s.set("border-right", "none").unwrap();
    assert_eq!(s.borders.right, BorderEdge::default());

    s.set("background", "linear-gradient(135deg, #2563eb, #7c3aed)").unwrap();
    let g = s.background_gradient.unwrap();
    assert_eq!(g.angle_deg, 135.0);
    assert_eq!(g.start, Color::parse_hex("#2563eb").unwrap());
    assert_eq!(g.end, Color::parse_hex("#7c3aed").unwrap());

    s.set("box-shadow", "0px 4px 12px #00000044").unwrap();
    let sh = s.box_shadow.unwrap();
    assert_eq!(sh.offset_y, 4.0);
    assert_eq!(sh.blur, 12.0);

    s.set("opacity", "0.5").unwrap();
    assert_eq!(s.opacity, 0.5);
}

#[test]
fn style_properties_table_examples_parse() {
    let mut names = std::collections::HashSet::new();
    for prop in STYLE_PROPERTIES {
        assert!(names.insert(prop.name), "duplicate style property `{}`", prop.name);
        let mut s = Style::default();
        if let Err(error) = s.set(prop.name, prop.example) {
            panic!("STYLE_PROPERTIES `{}` example `{}` rejected: {error}", prop.name, prop.example);
        }
    }
}

#[test]
fn rejects_unknown_style_property() {
    let mut s = Style::default();
    let error = s.set("not-a-property", "1px").unwrap_err();
    assert_eq!(error.property, "not-a-property");
    assert!(error.message.contains("unsupported property"));
}

#[test]
fn sets_supported_properties_and_rejects_unknown() {
    let mut s = Style::default();
    s.set("flex-direction", "row").unwrap();
    s.set("gap", "12px").unwrap();
    s.set("padding", "8px 16px").unwrap();
    s.set("background", "#ffffff").unwrap();
    assert_eq!(s.layout.flex_direction, FlexDirection::Row);
    assert_eq!(s.layout.gap, 12.0);
    assert_eq!(s.layout.padding, Edges { top: 8.0, right: 16.0, bottom: 8.0, left: 16.0 });
    assert_eq!(s.background, Some(Color { r: 255, g: 255, b: 255, a: 255 }));
    let e = s.set("not-a-property", "1px").unwrap_err();
    assert_eq!(e.property, "not-a-property");
}

#[test]
fn parses_overlay_outline_and_per_side_edges() {
    let mut s = Style::default();
    assert_eq!(s.layout.z_index, 0);
    assert_eq!(s.outline_width, 0.0);
    assert_eq!(s.outline_color, None);

    s.set("z-index", "7").unwrap();
    assert_eq!(s.layout.z_index, 7);
    s.set("z-index", "-3").unwrap();
    assert_eq!(s.layout.z_index, -3);

    s.set("outline", "2px solid #ff8800").unwrap();
    assert_eq!(s.outline_width, 2.0);
    assert_eq!(s.outline_color, Color::parse_hex("#ff8800"));
    s.set("outline-width", "3px").unwrap();
    assert_eq!(s.outline_width, 3.0);
    s.set("outline-color", "#00ff00").unwrap();
    assert_eq!(s.outline_color, Color::parse_hex("#00ff00"));
    s.set("outline", "1px #112233").unwrap();
    assert_eq!(s.outline_width, 1.0);
    assert_eq!(s.outline_color, Color::parse_hex("#112233"));
    s.set("outline", "none").unwrap();
    assert_eq!(s.outline_width, 0.0);
    assert_eq!(s.outline_color, None);

    s.set("padding-top", "4px").unwrap();
    s.set("padding-left", "12px").unwrap();
    assert_eq!(s.layout.padding, Edges { top: 4.0, right: 0.0, bottom: 0.0, left: 12.0 });
    s.set("margin-bottom", "6px").unwrap();
    assert_eq!(s.layout.margin.bottom, 6.0);
    s.set("border-left-width", "2px").unwrap();
    s.set("border-left-color", "transparent").unwrap();
    assert_eq!(s.borders.left, BorderEdge { width: 2.0, color: Some(Color::TRANSPARENT) });
}

#[test]
fn rejects_invalid_overlay_and_outline_values() {
    let mut s = Style::default();
    let cases: &[(&str, &str)] = &[
        ("z-index", "1.5"),
        ("z-index", "abc"),
        ("z-index", ""),
        ("outline", "2px"),
        ("outline", "red"),
        ("outline", "-1px #ffffff"),
        ("outline", "2px solid red"),
        ("outline-width", "-2px"),
        ("outline-width", "50%"),
        ("outline-color", "blue"),
        ("hover-background", "#111111"),
        ("active-background", "#222222"),
        ("disabled", "true"),
    ];
    for &(property, value) in cases {
        let e = s.set(property, value).unwrap_err();
        assert_eq!(e.property, property, "value `{value}`");
        assert!(!e.message.is_empty(), "value `{value}`");
    }
    assert_eq!(s.layout.z_index, 0);
    assert_eq!(s.outline_width, 0.0);
    assert_eq!(s.outline_color, None);
}

#[test]
fn parses_grid_tracks_and_spans() {
    let mut s = Style::default();
    assert_eq!(s.layout.display, Display::Flex);
    assert!(s.layout.grid_template_columns.is_empty());
    assert!(s.layout.grid_template_rows.is_empty());
    assert_eq!((s.layout.grid_column_span, s.layout.grid_row_span), (1, 1));

    s.set("display", "grid").unwrap();
    assert_eq!(s.layout.display, Display::Grid);
    s.set("grid-template-columns", "100px 25% 1fr 2fr auto").unwrap();
    assert_eq!(
        s.layout.grid_template_columns,
        vec![GridTrack::Px(100.0), GridTrack::Percent(25.0), GridTrack::Fr(1.0), GridTrack::Fr(2.0), GridTrack::Auto,]
    );
    s.set("grid-template-rows", "0 40px").unwrap();
    assert_eq!(s.layout.grid_template_rows, vec![GridTrack::Px(0.0), GridTrack::Px(40.0)]);
    s.set("grid-column", "span 2").unwrap();
    assert_eq!((s.layout.grid_column_span, s.layout.grid_row_span), (2, 1));
    s.set("grid-row", "span 3").unwrap();
    assert_eq!((s.layout.grid_column_span, s.layout.grid_row_span), (2, 3));
}

#[test]
fn rejects_invalid_grid_values_with_structured_errors() {
    let mut s = Style::default();
    let cases: &[(&str, &str)] = &[
        ("grid-template-columns", ""),
        ("grid-template-columns", "1fr bogus"),
        ("grid-template-columns", "-1fr"),
        ("grid-template-columns", "10em"),
        ("grid-template-columns", "NaNpx"),
        ("grid-template-columns", "inf%"),
        ("grid-template-rows", "5"),
        ("grid-template-rows", "   "),
        ("grid-column", "2"),
        ("grid-column", "span"),
        ("grid-column", "span 0"),
        ("grid-column", "span -1"),
        ("grid-row", "span x"),
        ("display", "inline-grid"),
    ];
    for &(property, value) in cases {
        let e = s.set(property, value).unwrap_err();
        assert_eq!(e.property, property, "value `{value}`");
        assert!(!e.message.is_empty(), "value `{value}`");
    }
    assert!(s.layout.grid_template_columns.is_empty());
    assert!(s.layout.grid_template_rows.is_empty());
    assert_eq!(s.layout.display, Display::Flex);
}
