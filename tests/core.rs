//! Public compositor, asset, theme and timing contracts.

use std::{collections::BTreeMap, sync::Arc, time::Duration};
use svgoat_test_support::pacing::UNPACED;
use svgoat_test_support::theme::{DEFAULT, ThemeFixture};

use svgoat::{
    AnimError, Animation, AnimationContext, Asset, DiagnosticCode, Easing, InstanceSpec, ParamSpec,
    Params, Point, Rect, Registry, RenderCtx, Repeat, Requirements, Scene, SceneBuilder, Svg,
    SvgAsset, TargetPath, TargetReq, Theme,
    animation::parse_easing,
    asset::{AssetError, Closure, ClosureKind, bounds, cut},
    color::Color,
    compile,
    geom::Affine,
    state::{DifferenceKind, PartState},
    theme::{Paint, PaintError, Pattern, Resolved, Role, ThemeError},
    timeline::{Basis, Channel, Key, Prop, Strokes, Timeline, Track},
    xml::{Element, XmlError},
};

const THEME: ThemeFixture = ThemeFixture {
    ink: "#000000",
    min_delta_e: 0.0,
    ..DEFAULT
};

/// Parses a namespaced asset containing the given drawing.
fn asset(drawing: &str) -> SvgAsset {
    SvgAsset::parse(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\">{drawing}</svg>"
    ))
    .unwrap()
}

/// Render options that keep the timeline's own ids, for tests that look elements up by them.
fn unprefixed() -> RenderCtx {
    RenderCtx {
        prefix: String::new(),
        ..RenderCtx::default()
    }
}

/// Builds a two-second scene in a visible positive coordinate frame.
fn scene<'resource>(
    registry: &'resource Registry,
    theme: &'resource Theme,
) -> SceneBuilder<'resource> {
    SceneBuilder::new(
        "demo",
        Rect::new(0.0, 0.0, 100.0, 100.0),
        Duration::from_secs(2),
        registry,
        theme,
    )
    .allowances(UNPACED)
}

#[test]
fn malformed_assets_report_the_failed_contract() {
    for view_box in ["1 2 3", "0 0 0 20", "0 0 20 -1", "0 0 wide 20"] {
        assert_eq!(
            SvgAsset::parse(&format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{view_box}\"/>"
            )),
            Err(AssetError::MissingViewBox)
        );
    }
    for (drawing, expected) in [
        (
            "<g id=\"state-open\"/><g id=\"state-open\"/>",
            AssetError::Duplicate {
                kind: "state",
                name: "open".into(),
            },
        ),
        (
            "<g id=\"part-arm\"/><g id=\"part-arm\"/>",
            AssetError::Duplicate {
                kind: "part",
                name: "arm".into(),
            },
        ),
        (
            "<circle id=\"anchor-tip\" cx=\"1\" cy=\"2\"/><circle id=\"anchor-tip\" x=\"3\" y=\"4\"/>",
            AssetError::Duplicate {
                kind: "anchor",
                name: "tip".into(),
            },
        ),
        (
            "<circle id=\"anchor-tip\" cx=\"1\"/>",
            AssetError::BadAnchor("tip".into()),
        ),
    ] {
        let source = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\">{drawing}</svg>"
        );
        assert_eq!(SvgAsset::parse(&source), Err(expected));
    }
    assert_eq!(
        SvgAsset::parse(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" data-default-state=\"absent\"/>"
        ),
        Err(AssetError::UnknownDefaultState("absent".into()))
    );
    assert_eq!(
        SvgAsset::parse(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" data-closure=\"screw\"/>"
        ),
        Err(AssetError::UnknownClosure("screw".into()))
    );
    assert_eq!(
        Element::parse("<html/>"),
        Err(XmlError::NotSvg("html".into()))
    );
    assert!(matches!(Element::parse("<svg>"), Err(XmlError::Syntax(_))));
}

#[test]
fn closure_marks_belong_to_the_innermost_part_and_follow_it_when_it_is_cut_out() {
    let vial = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
        <g id="state-full" data-closure="cap"><rect width="20" height="20"/></g>
        <g id="part-strap">
          <g id="state-shut" data-closure="plug"><rect width="4" height="4"/>
            <g id="part-seal"><rect width="2" height="2"/></g></g>
          <g id="state-pressed" data-closure="plug"><rect width="4" height="3"/></g>
          <g id="state-open"><rect width="4" height="2"/></g>
          <g id="part-pin" data-closure="cap"><rect width="1" height="1"/></g>
          <g id="part-tab"><g id="state-bent" data-closure="cap"><rect width="1" height="1"/></g></g>
        </g></svg>"#,
    )
    .unwrap();
    let closure = |kind, states: &[&str]| {
        Some(Closure {
            kind,
            states: states.iter().map(|&state| state.to_owned()).collect(),
        })
    };
    let strap = cut(&vial, "strap").unwrap().unwrap();
    for asset in [&vial, &strap] {
        let part = |name| asset.info().part(name).unwrap().closure.clone();
        assert_eq!(part("seal"), None);
        assert_eq!(part("pin"), closure(ClosureKind::Cap, &[]));
        assert_eq!(part("tab"), closure(ClosureKind::Cap, &["bent"]));
        assert!(!asset.render().to_string().contains("data-closure"));
    }
    assert_eq!(vial.info().closure, closure(ClosureKind::Cap, &["full"]));
    let shut = closure(ClosureKind::Plug, &["shut", "pressed"]);
    assert_eq!(vial.info().part("strap").unwrap().closure, shut);
    assert_eq!(strap.info().closure, shut);
    let seal = cut(&vial, "seal").unwrap().unwrap();
    assert_eq!(seal.info().closure, None);
    for (owner, mixed) in [
        ("the drawing", r#"<g id="state-shut" data-closure="plug"/>"#),
        (
            "part `strap`",
            r#"<g id="part-strap" data-closure="cap"><g id="state-shut" data-closure="plug"/></g>"#,
        ),
    ] {
        assert_eq!(
            SvgAsset::parse(&format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" data-closure="cap">{mixed}</svg>"#
            ))
            .unwrap_err()
            .to_string(),
            format!("{owner} is marked both `cap` and `plug`")
        );
    }
}

#[test]
fn anchors_of_nested_parts_stay_in_them_at_their_place_when_the_part_around_is_cut_out() {
    let centrifuge = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-40 -40 80 80">
        <g transform="translate(3 4)"><g id="part-carrier" transform="rotate(30) scale(0.013)">
          <circle id="anchor-rim" cx="900" cy="0" r="1"/>
          <g transform="skewX(20)"><g id="part-rotor" transform="translate(70 5)">
            <rect width="800" height="600"/>
            <circle id="anchor-seat" cx="613" cy="17" r="1"/>
            <circle id="anchor-pivot-rotor" cx="400" cy="300" r="1"/>
            <circle id="anchor-axis-rotor" cx="700" cy="300" r="1"/>
            <g id="state-lit"><circle id="anchor-light-lid" cx="50" cy="60" r="1"/></g>
            <g transform="scale(2)"><g id="part-vial"><rect width="50" height="90"/>
              <circle id="anchor-inside" cx="25" cy="45" r="1"/></g></g>
          </g></g>
          <g id="state-on"><g id="part-lamp"><rect width="90" height="90"/>
            <circle id="anchor-light" cx="40" cy="40" r="1"/></g></g>
        </g></g>
        <circle id="anchor-pivot-vial" cx="1" cy="2" r="1"/>
        <circle id="anchor-axis-vial" cx="3" cy="7" r="1"/></svg>"#,
    )
    .unwrap();
    let carrier = cut(&centrifuge, "carrier").unwrap().unwrap();
    let near = |first: Point, second: Point| first.distance(second) < 1e-9;
    for name in ["rotor", "vial", "lamp"] {
        let whole = centrifuge.info().part(name).unwrap();
        let piece = carrier.info().part(name).unwrap();
        assert_eq!(piece.anchors, whole.anchors);
        assert!(near(piece.pivot, whole.pivot), "{name}");
        assert!((piece.axis - whole.axis).abs() < 1e-9, "{name}");
        for anchor in &whole.anchors {
            assert!(
                near(
                    carrier.info().anchors[anchor],
                    centrifuge.info().anchors[anchor]
                ),
                "{anchor}"
            );
        }
    }
    assert!(near(
        carrier.info().anchors["rim"],
        centrifuge.info().anchors["rim"]
    ));
    assert!(
        carrier
            .info()
            .parts
            .iter()
            .all(|part| !part.anchors.contains(&"rim".to_owned()))
    );
}

#[test]
fn an_anchor_in_a_nested_part_squashed_flat_keeps_its_place_when_the_part_around_is_cut_out() {
    let drawing = asset(
        r#"<g id="part-box"><rect width="9" height="9"/><g id="part-lid" transform="translate(0 3) scale(1 0)">
        <rect width="9" height="2"/><circle id="anchor-knob" cx="4" cy="1" r="1"/></g></g>"#,
    );
    let piece = cut(&drawing, "box").unwrap().unwrap();
    assert_eq!(piece.info().anchors["knob"], Point::new(4.0, 3.0));
}

#[test]
fn a_cut_part_keeps_the_inside_of_its_drawing_with_the_transforms_around_it() {
    let inside = r#"<rect id="inside" transform="translate(1 0)" width="4" height="6"/>"#;
    for body in [
        format!(r#"<defs>{inside}</defs><g id="part-body"><rect width="9" height="9"/></g>"#),
        format!(r#"<g id="part-body"><defs>{inside}</defs><rect width="9" height="9"/></g>"#),
        format!(r#"<g id="part-body">{inside}<rect width="9" height="9"/></g>"#),
    ] {
        let drawing = asset(&format!(
            r#"<g transform="scale(2 3)"><g transform="translate(5 0)">{body}</g></g>"#
        ));
        let piece = cut(&drawing, "body").unwrap().unwrap();
        let kept = piece.info().inside.as_ref().unwrap();
        assert_eq!(
            kept.get("transform"),
            Some("matrix(2 0 0 3 12 0)"),
            "{body}"
        );
        assert_eq!(piece.info().inside, drawing.info().inside, "{body}");
    }
    let beside = asset(&format!(
        r#"{inside}<g id="part-lid"><rect width="9" height="9"/></g>"#
    ));
    assert_eq!(cut(&beside, "lid").unwrap().unwrap().info().inside, None);
}

#[test]
fn the_view_box_of_a_cut_part_holds_its_outlines_and_its_pivot() {
    for (part, pivot, expected) in [
        (
            r##"<rect x="-10" y="-10" width="20" height="20" stroke="#000000" stroke-width="6"/>"##,
            [0, 0],
            Rect::new(-13.0, -13.0, 26.0, 26.0),
        ),
        (
            r##"<g transform="scale(2 1)" stroke="#000000"><g id="part-inner"><rect width="4" height="4" style="stroke-width:2"/></g></g>"##,
            [0, 20],
            Rect::new(-2.0, -1.0, 12.0, 21.0),
        ),
        (
            r##"<path d="M0 0H4" stroke="#000000" stroke-width="2" stroke-linecap="square"/>"##,
            [2, 0],
            Rect::new(-1.0, -1.0, 6.0, 2.0),
        ),
        (
            r#"<rect width="4" height="4" stroke="none" stroke-width="2"/>"#,
            [2, 2],
            Rect::new(0.0, 0.0, 4.0, 4.0),
        ),
    ] {
        let [x, y] = pivot;
        let drawing = asset(&format!(
            r#"<g id="part-piece">{part}</g><circle id="anchor-pivot-piece" cx="{x}" cy="{y}" r="1"/>"#
        ));
        let piece = cut(&drawing, "piece").unwrap().unwrap();
        assert_eq!(piece.info().view_box, expected, "{part}");
    }
}

#[test]
fn root_tags_list_the_asset_under_each_word() {
    let tagged = SvgAsset::parse(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" data-tags=\" container  glassware\n\"><rect width=\"20\" height=\"20\"/></svg>",
    )
    .unwrap();
    assert_eq!(tagged.info().tags, ["container", "glassware"]);
    assert!(!tagged.render().to_string().contains("data-tags"));
    let plain =
        SvgAsset::parse("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\"/>")
            .unwrap();
    assert_eq!(plain.info().tags, Vec::<String>::new());
}

#[test]
fn transformed_anchors_and_shape_bounds_are_in_asset_coordinates() {
    let drawing = asset(
        "<g transform=\"translate(10 5)\"><rect id=\"anchor-origin\" x=\"2\" y=\"3\"/><g id=\"part-arm\"><line x1=\"-2\" y1=\"1\" x2=\"6\" y2=\"8\"/></g></g><rect style=\"fill:slot:sample;stroke:slot:outline\"/>",
    );
    assert_eq!(drawing.info().origin, Point::new(12.0, 8.0));
    assert_eq!(
        drawing.info().part("arm").unwrap().bounds,
        Rect::new(8.0, 6.0, 8.0, 7.0)
    );
    assert_eq!(drawing.info().slots, ["outline", "sample"]);
    assert!(drawing.render().find("anchor-origin").is_none());
    for (drawing, expected) in [
        (
            "<polygon points=\"1,2 7,3 4,9\"/>",
            Rect::new(1.0, 2.0, 6.0, 7.0),
        ),
        (
            "<use x=\"4\" y=\"5\" width=\"8\" height=\"9\"/>",
            Rect::new(4.0, 5.0, 8.0, 9.0),
        ),
        (
            "<text x=\"20\" y=\"30\" font-size=\"10px\" text-anchor=\"middle\">AB</text>",
            Rect::new(14.0, 20.0, 12.0, 12.0),
        ),
        (
            "<text x=\"20\" y=\"30\" font-size=\"10\" text-anchor=\"end\">AB</text>",
            Rect::new(8.0, 20.0, 12.0, 12.0),
        ),
        (
            "<path d=\"M0 0 C2 8 6 -4 10 2\"/>",
            Rect::new(0.0, 0.0, 10.0, 2.85),
        ),
    ] {
        let actual = bounds(&asset(drawing).render(), Affine::default()).unwrap();
        if drawing.starts_with("<path") {
            assert_eq!((actual.x, actual.y, actual.width), (0.0, 0.0, 10.0));
            assert!((actual.height - expected.height).abs() < 0.025);
        } else {
            assert_eq!(actual, expected);
        }
    }
    assert_eq!(
        bounds(
            &asset("<defs><rect width=\"900\" height=\"900\"/></defs>").render(),
            Affine::default()
        ),
        None
    );
}

#[test]
fn theme_rejects_bad_thresholds_names_and_indistinct_roles() {
    for threshold in [-1.0, f64::INFINITY, f64::NAN] {
        let mut specification = THEME.build().spec().clone();
        specification.min_delta_e = threshold;
        assert!(matches!(
            Theme::new(specification),
            Err(ThemeError::InvalidThreshold(_))
        ));
    }
    for name in ["", "Ink", "2ink", "bad name"] {
        let mut specification = THEME.build().spec().clone();
        specification
            .roles
            .insert(name.into(), specification.roles["ink"]);
        assert_eq!(
            Theme::new(specification),
            Err(ThemeError::InvalidName(name.into()))
        );
    }
    let mut specification = THEME.build().spec().clone();
    specification.min_delta_e = 1.0;
    specification
        .roles
        .insert("paper".into(), specification.roles["ink"]);
    let error = Theme::new(specification).unwrap_err();
    let ThemeError::Indistinct(pairs) = &error else {
        panic!("expected contrast failure")
    };
    assert_eq!(
        pairs.iter().map(|pair| pair.vision).collect::<Vec<_>>(),
        svgoat::color::Vision::ALL
    );
    assert!(pairs.iter().all(|pair| pair.first == "ink"
        && pair.second == "paper"
        && pair.delta_e.abs() < f64::EPSILON));
    assert!(error.to_string().contains("ink vs paper"));
}

#[test]
fn paint_resolution_distinguishes_patterns_strokes_and_tints() {
    let mut specification = THEME.build().spec().clone();
    for (name, pattern) in [
        ("dots_1", Pattern::Dots),
        ("hatch-2", Pattern::Hatch),
        ("cross", Pattern::CrossHatch),
        ("waves", Pattern::Waves),
    ] {
        specification.roles.insert(
            name.into(),
            Role {
                color: Color::new(0, 0, 0),
                pattern: Some(pattern),
            },
        );
    }
    let palette = Theme::new(specification).unwrap();
    assert_eq!(
        palette.resolve_role("dots_1", true).unwrap().literal,
        "url(#svgoat-pattern-dots_1)"
    );
    assert_eq!(palette.resolve_role("dots_1", true).unwrap().themed, None);
    assert_eq!(
        palette.resolve_role("dots_1", false).unwrap().literal,
        "#000000"
    );
    assert_eq!(
        palette.resolve_role("dots_1/50", true).unwrap().literal,
        "#BCBCBC"
    );
    for token in ["ink/no", "ink/-1", "ink/101", "ink/NaN"] {
        assert_eq!(
            palette.resolve_role(token, false),
            Err(PaintError::BadTint(token.into()))
        );
    }
    assert_eq!(
        palette.resolve_role("absent", true),
        Err(PaintError::UnknownRole("absent".into()))
    );
    assert_eq!(
        palette
            .resolve("CURRENTcolor", true, &str::to_owned)
            .unwrap(),
        Paint::Value(Resolved {
            literal: "#000000".into(),
            themed: Some("var(--svgoat-ink, #000000)".into()),
        })
    );
    assert_eq!(
        palette.resolve("nonsense", true, &str::to_owned),
        Err(PaintError::NotInTheme("nonsense".into()))
    );
    for (name, shape, geometry) in [
        ("dots_1", "circle", ""),
        ("hatch-2", "path", "M-1 1L1 -1M0 6L6 0M5 7L7 5"),
        (
            "cross",
            "path",
            "M-1 1L1 -1M0 6L6 0M5 7L7 5M-1 5L1 7M0 0L6 6M5 -1L7 1",
        ),
        ("waves", "path", "M0 3Q1.5 1.5 3 3T6 3"),
    ] {
        let definitions = palette.pattern_defs();
        let definition = definitions
            .iter()
            .find(|element| element.id() == Some(&Theme::pattern_id(name)))
            .unwrap();
        let texture = definition.elements().nth(1).unwrap();
        assert_eq!(texture.name, shape);
        if shape == "path" {
            assert_eq!(texture.get("d"), Some(geometry));
        } else {
            assert_eq!(texture.get("r"), Some("0.9"));
        }
    }
}

#[test]
fn colour_serialization_preserves_channels_and_rejects_non_hex_input() {
    let colour: Color = serde_json::from_str("\" #aB3 \"").unwrap();
    assert_eq!(colour, Color::new(170, 187, 51));
    assert_eq!(serde_json::to_string(&colour).unwrap(), "\"#AABB33\"");
    for text in ["red", "#abcd", "#ggg", "112233"] {
        assert!(
            serde_json::from_str::<Color>(&format!("\"{text}\""))
                .unwrap_err()
                .to_string()
                .contains("is not a #rrggbb colour")
        );
    }
}

#[test]
fn scene_errors_identify_invalid_instances_states_parts_and_spans() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset("box", asset("<rect width=\"20\" height=\"20\"/>"));
    for identifier in ["", "UPPER", "1box", "box_name", "ov", "ov123"] {
        assert_eq!(
            scene(&registry, &palette)
                .scene(identifier, "box", [30.0, 30.0])
                .build()
                .unwrap_err()
                .to_string(),
            format!(
                "scene `demo`: instance id `{identifier}` is duplicated or not [a-z][a-z0-9-]*"
            )
        );
    }
    let duplicate = scene(&registry, &palette)
        .scene("box", "box", [30.0, 30.0])
        .scene("box", "box", [40.0, 40.0])
        .build()
        .unwrap_err();
    assert!(matches!(
        duplicate,
        svgoat::BuildError::InvalidInstanceId { .. }
    ));
    assert_eq!(
        scene(&registry, &palette)
            .scene("item", "absent", [0.0, 0.0])
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: unknown asset `absent`"
    );
    assert_eq!(
        scene(&registry, &palette)
            .instance_spec(InstanceSpec::scene("item", "box", [30.0, 30.0]).state("open"))
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: asset of `item` has no state `open`"
    );
    assert_eq!(
        scene(&registry, &palette)
            .instance_spec(
                InstanceSpec::scene("item", "box", [30.0, 30.0]).part("lid", PartState::default())
            )
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: asset of `item` has no part `lid`"
    );
    for (start, end) in [(-0.1, 1.0), (1.0, 0.0), (0.0, 2.1)] {
        assert!(matches!(
            scene(&registry, &palette)
                .step("missing", &[], start, end, Params::new())
                .build(),
            Err(svgoat::BuildError::InvalidSpan { step: 0, .. })
        ));
    }
    assert_eq!(
        scene(&registry, &palette)
            .step("missing", &[], 0.0, 1.0, Params::new())
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: unknown animation `missing`"
    );
}

#[derive(Clone)]
struct RequiredAnimation(Requirements);

impl Animation for RequiredAnimation {
    fn requirements(&self, _: &Params) -> Requirements {
        self.0.clone()
    }
    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }
    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        context.set_state(0, context.end(), "absent", 0.0)
    }
}

#[test]
fn animation_requirements_report_missing_targets_and_anchors() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset("box", asset("<rect width=\"20\" height=\"20\"/>"));
    for (requirements, targets, expected) in [
        (
            Requirements::exactly(vec![TargetReq::new("item")]),
            vec!["missing"],
            "scene `demo`: step 0 targets unknown instance `missing`",
        ),
        (
            Requirements::exactly(vec![TargetReq::new("item")]),
            vec![],
            "scene `demo`: `required` got 0 target(s), expects 1",
        ),
        (
            Requirements::at_least(vec![TargetReq::new("item")]),
            vec![],
            "scene `demo`: `required` got 0 target(s), expects at least 1",
        ),
        (
            Requirements::exactly(vec![TargetReq::new("item").anchor("tip")]),
            vec!["item"],
            "scene `demo`: `required` needs anchor `tip` on `item`",
        ),
        (
            Requirements::exactly(vec![TargetReq::new("item").part("lid")]),
            vec!["item"],
            "scene `demo`: `required` needs part `lid` on `item`",
        ),
        (
            Requirements::exactly(vec![TargetReq::new("item")]),
            vec!["item"],
            "scene `demo`: `required` in step 0: asset `box` has no state `absent`",
        ),
    ] {
        registry.register_animation("required", RequiredAnimation(requirements));
        assert_eq!(
            scene(&registry, &palette)
                .scene("item", "box", [30.0, 30.0])
                .step("required", &targets, 0.0, 1.0, Params::new())
                .build()
                .unwrap_err()
                .to_string(),
            expected
        );
    }
}

#[test]
fn styles_resolve_slots_and_diagnostics_identify_unbound_content() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset("box", asset("<rect width=\"20\" height=\"20\" style=\"fill:slot:sample;stroke:none;stroke-width:2\"/><text>{missing}</text><text>{missing}</text>"));
    let built = scene(&registry, &palette)
        .scene("item", "box", [30.0, 30.0])
        .element_limit(1)
        .build()
        .unwrap();
    let codes: Vec<_> = built
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect();
    assert_eq!(
        codes,
        [
            DiagnosticCode::UnboundSlot,
            DiagnosticCode::MissingValue,
            DiagnosticCode::OutOfBounds,
            DiagnosticCode::ElementLimit
        ]
    );
    assert_eq!(
        built.diagnostics[0].location.instance.as_deref(),
        Some("item")
    );
    assert_eq!(
        built.diagnostics[0].message,
        "slot `sample` has no role, drawn as ink/35"
    );
    assert!(
        built
            .output
            .render(&RenderCtx::default())
            .as_str()
            .contains("style=\"fill:#D3D3D3;fill:color-mix(in srgb-linear, var(--svgoat-ink, #000000) 35%, var(--svgoat-paper, #FFFFFF));stroke:none\"")
    );
    registry.register_asset("bad", asset("<rect style=\"fill:role:absent\"/>"));
    assert_eq!(
        scene(&registry, &palette)
            .scene("item", "bad", [30.0, 30.0])
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`, `item`: unknown role `absent`"
    );
}

#[test]
fn timing_names_preserve_browser_curves_and_step_boundaries() {
    for (name, css) in [
        ("linear", "linear"),
        ("quad-in", "cubic-bezier(0.55,0.085,0.68,0.53)"),
        ("quad-out", "cubic-bezier(0.25,0.46,0.45,0.94)"),
        ("cubic-in", "cubic-bezier(0.55,0.055,0.675,0.19)"),
        ("cubic-out", "cubic-bezier(0.215,0.61,0.355,1)"),
        ("cubic-in-out", "cubic-bezier(0.645,0.045,0.355,1)"),
        ("bezier(0,0,1,1)", "cubic-bezier(0,0,1,1)"),
        ("steps-0", "steps(1,end)"),
    ] {
        let easing = parse_easing(name).unwrap();
        assert_eq!(easing.css().as_deref(), Some(css));
        assert!(easing.apply(-1.0).abs() < 1e-6);
        assert!((easing.apply(2.0) - 1.0).abs() < 1e-6);
    }
    for name in [
        "quad-side",
        "cubic-side",
        "steps-no",
        "bezier(0,no,1,1)",
        "bezier(0,1)",
    ] {
        assert!(parse_easing(name).is_none());
    }
    assert!((Easing::Steps(4).apply(0.74) - 0.5).abs() < f64::EPSILON);
    assert!((Easing::Steps(4).apply(0.75) - 0.75).abs() < f64::EPSILON);
    let easing = Easing::CubicBezier(1.0, 0.0, 0.0, 1.0);
    assert!((easing.apply(0.50001) - 0.520_352).abs() < 0.0001);
}

/// Supplies simultaneous custom motion and opacity with a reusable paint definition.
fn timeline() -> Timeline {
    let track = Track {
        pivot: Point::new(2.0, 3.0),
        axis: 0.0,
        to_parent: Affine::default(),
        channels: vec![
            Channel::new(
                Prop::TranslateX,
                Basis::Relative,
                vec![
                    Key::new(0.0, 0.0).eased(Easing::Custom(Arc::new(|progress: f64| {
                        progress * progress
                    }))),
                    Key::new(2.0, 8.0),
                ],
            ),
            Channel::new(
                Prop::Opacity,
                Basis::Relative,
                vec![Key::new(0.0, 0.0), Key::new(2.0, 1.0)],
            ),
            Channel::constant(Prop::SkewX, Basis::Relative, 15.0),
        ],
        poster: Vec::new(),
        outlines: Vec::new(),
        contours: Vec::new(),
        strokes: Strokes::Inherited,
        connector: None,
        depth: None,
    };
    Timeline {
        view_box: Rect::new(10.0, 20.0, 100.0, 50.0),
        duration: 2.0,
        defs: vec![Element::new("linearGradient").with("id", "paint")],
        root: Element::new("g")
            .child("retained")
            .child(
                Element::new("rect")
                    .with("id", "item")
                    .with("class", "original")
                    .with("fill", "url(#paint)"),
            )
            .child(
                Element::new("g")
                    .with("class", "svgoat-caption")
                    .child("caption"),
            ),
        tracks: BTreeMap::from([("item".into(), track)]),
    }
}

#[test]
fn compiled_output_preserves_poster_repeat_sampling_and_definitions() {
    let timeline = timeline();
    let options = RenderCtx {
        repeat: Repeat::Once,
        poster: Some(1.0),
        captions: false,
        sample_rate: 2.0,
        size: Some((200.0, 100.0)),
        prefix: "p-".into(),
        tolerance: 0.0,
        fonts: Vec::new(),
    };
    let svg = compile::animated(&timeline, &options);
    let root = Element::parse(svg.as_str()).unwrap();
    assert_eq!(root.get("width"), Some("200"));
    assert_eq!(root.get("height"), Some("100"));
    assert_eq!(
        root.find("p-item").unwrap().get("transform"),
        Some("translate(4 3) skewX(15) translate(-2 -3)")
    );
    assert_eq!(root.find("p-item").unwrap().get("opacity"), Some("0.5"));
    assert_eq!(
        root.find("p-item").unwrap().get("class"),
        Some("original p-a p-a0")
    );
    assert!(root.find("p-paint").is_some());
    assert!(svg.as_str().contains("25%{--p-k0x:2.5px}"));
    assert!(svg.as_str().contains(
        ".p-a0{transform:translate(var(--p-k0x),3px) skewX(15deg) translate(-2px,-3px)}"
    ));
    assert!(svg.as_str().contains("animation-iteration-count:1;"));
    assert!(svg.as_str().contains("translate(-10 -20)"));
    assert!(!svg.as_str().contains("caption"));
    assert!(root.text().contains("retained"));
    assert_eq!(
        compile::animated_props(&timeline.tracks["item"]),
        [Prop::TranslateX, Prop::Opacity]
    );
    assert!(compile::is_animated(&timeline));
    assert!(
        compile::animated(&timeline, &RenderCtx::default())
            .as_str()
            .contains("animation-iteration-count:infinite;")
    );
    let frame = compile::frame_element(&timeline, 1.0, &options);
    assert!(frame.find("p-paint").is_some());
    assert_eq!(frame.find("p-item").unwrap().get("opacity"), Some("0.5"));
    let mut stationary = timeline;
    stationary.duration = 0.0;
    assert!(
        !compile::animated(&stationary, &options)
            .as_str()
            .contains("@keyframes")
    );
}

/// Product of the terms of the last `stroke-width` calc in `style`, each custom property read from
/// `frame`, the opening `{0%` or closing `}100%` keyframe of `svg` that sets it.
fn styled_width(svg: &str, style: &str, frame: &str) -> f64 {
    let calc = style.split("stroke-width:calc(").last().unwrap();
    let calc = &calc[..calc.find("px)").unwrap()];
    calc.split(" * ")
        .map(|term| {
            match term
                .strip_prefix("var(")
                .and_then(|term| term.strip_suffix(')'))
            {
                Some(property) => {
                    let value = svg.split(&format!("{frame}{{{property}:")).nth(1).unwrap();
                    value[..value.find([';', '}']).unwrap()]
                        .parse::<f64>()
                        .unwrap()
                }
                None => term.parse::<f64>().unwrap(),
            }
        })
        .product()
}

/// The shape drawn in the group `svgoat-inner` of `root`.
fn inner_shape(root: &Element) -> &Element {
    root.find("svgoat-inner")
        .unwrap()
        .elements()
        .next()
        .unwrap()
}

#[test]
fn nested_stroke_factors_multiply_in_animated_and_still_frames() {
    let stroke = |channel: Channel| {
        let mut track = Track::new(Point::default());
        track.channels.push(channel);
        track
    };
    let timeline = Timeline {
        view_box: Rect::new(0.0, 0.0, 100.0, 100.0),
        duration: 2.0,
        defs: Vec::new(),
        root: Element::new("g").with("id", "outer").child(
            Element::new("g").with("id", "middle").child(
                Element::new("g").with("id", "inner").child(
                    Element::new("rect")
                        .with("id", "shape")
                        .with("stroke-width", "2"),
                ),
            ),
        ),
        tracks: BTreeMap::from([
            (
                "outer".into(),
                stroke(Channel::new(
                    Prop::Stroke,
                    Basis::Relative,
                    vec![Key::new(0.0, 1.0), Key::new(2.0, 0.5)],
                )),
            ),
            (
                "middle".into(),
                stroke(Channel::constant(Prop::Stroke, Basis::Relative, 0.25)),
            ),
            (
                "inner".into(),
                stroke(Channel::new(
                    Prop::Stroke,
                    Basis::Relative,
                    vec![Key::new(0.0, 2.0), Key::new(2.0, 3.0)],
                )),
            ),
        ]),
    };
    let options = RenderCtx::default();
    let svg = compile::animated(&timeline, &options);
    let root = Element::parse(svg.as_str()).unwrap();
    let style = inner_shape(&root).get("style").unwrap();
    for (frame, time, expected) in [("{0%", 0.0, 1.0), ("}100%", 2.0, 0.75)] {
        let animated = styled_width(svg.as_str(), style, frame);
        assert!(
            (animated - expected).abs() < 1e-9,
            "{frame}: {animated} {svg}"
        );
        let still = compile::frame_element(&timeline, time, &options);
        let width: f64 = inner_shape(&still)
            .get("stroke-width")
            .unwrap()
            .parse()
            .unwrap();
        assert!((width - expected).abs() < 1e-9, "{time}: {width}");
    }
}

#[test]
fn frames_leave_out_subtrees_at_zero_opacity_unless_referenced_from_outside() {
    let fading = |keys: Vec<Key>| {
        let mut track = Track::new(Point::default());
        track
            .channels
            .push(Channel::new(Prop::Opacity, Basis::Absolute, keys));
        track
    };
    let timeline = Timeline {
        view_box: Rect::new(0.0, 0.0, 100.0, 100.0),
        duration: 2.0,
        defs: vec![Element::new("filter").with("id", "blur")],
        root: Element::new("g")
            .child(
                Element::new("g")
                    .with("id", "glow")
                    .child(Element::new("rect").with("filter", "url(#blur)"))
                    .child(Element::new("defs").child(Element::new("circle").with("id", "dot")))
                    .child(Element::new("use").with("href", "#dot")),
            )
            .child(
                Element::new("g")
                    .with("id", "source")
                    .child(Element::new("rect").with("id", "shared")),
            )
            .child(Element::new("use").with("href", "#shared")),
        tracks: BTreeMap::from([
            (
                "glow".into(),
                fading(vec![
                    Key::new(0.0, 0.0),
                    Key::new(1.0, 0.0),
                    Key::new(2.0, 1.0),
                ]),
            ),
            ("source".into(), fading(vec![Key::new(0.0, 0.0)])),
        ]),
    };
    let options = unprefixed();
    let hidden = compile::frame_element(&timeline, 0.5, &options);
    assert!(hidden.find("glow").is_none());
    assert!(hidden.find("dot").is_none());
    assert_eq!(hidden.find("source").unwrap().get("opacity"), Some("0"));
    assert!(hidden.find("shared").is_some());
    let shown = compile::frame_element(&timeline, 2.0, &options);
    assert_eq!(shown.find("glow").unwrap().get("opacity"), None);
    assert!(shown.find("dot").is_some());
}

#[test]
fn xml_edits_and_serialization_preserve_namespaces_and_escaping() {
    let mut root = Element::parse("<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"><g id=\"shape\"><text xml:space=\"preserve\">old<tspan> text</tspan></text></g><use xlink:href=\"#shape\"/></svg>").unwrap();
    root.find_mut("shape")
        .unwrap()
        .set("aria-label", "<a & \"b\">");
    root.prefix_ids("scene-");
    let svg = Svg::from_root(root);
    assert!(svg.as_str().contains("xlink:href=\"#scene-shape\""));
    assert!(
        svg.as_str()
            .contains("xmlns:xlink=\"http://www.w3.org/1999/xlink\"")
    );
    assert!(svg.as_str().contains("xml:space=\"preserve\""));
    assert!(svg.as_str().contains("&lt;a &amp; &quot;b&quot;>"));
    let parsed = Element::parse(svg.as_str()).unwrap();
    assert_eq!(parsed.find("scene-shape").unwrap().text(), "old text");
    assert_eq!(
        parsed.find("scene-shape").unwrap().get("aria-label"),
        Some("<a & \"b\">")
    );
}

#[test]
fn state_differences_distinguish_asset_opacity_slots_and_parts() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset("box", asset("<rect width=\"20\" height=\"20\"/>"));
    let before = scene(&registry, &palette)
        .scene("item", "box", [30.0, 30.0])
        .build()
        .unwrap()
        .output
        .entry_state()
        .clone();
    let mut after = before.clone();
    let instance = after.instances.get_mut("item").unwrap();
    instance.opacity = 0.4;
    instance.slots.insert("sample".into(), "ink".into());
    instance.parts.insert(
        "lid".into(),
        PartState {
            rotate: 20.0,
            ..PartState::default()
        },
    );
    let differences = before.diff(&after, 0.1);
    assert_eq!(
        differences
            .iter()
            .map(|difference| difference.kind)
            .collect::<Vec<_>>(),
        [
            DifferenceKind::Opacity,
            DifferenceKind::Slots,
            DifferenceKind::Part
        ]
    );
    assert_eq!(differences[0].detail, "1.00 → 0.40");
    assert_eq!(differences[2].detail, "part `lid` posed differently");
    after.instances.get_mut("item").unwrap().asset = "replacement".into();
    let differences = before.diff(&after, 0.1);
    assert_eq!(differences.len(), 1);
    assert_eq!(differences[0].kind, DifferenceKind::Asset);
    assert_eq!(differences[0].detail, "box → replacement");
}

#[cfg(feature = "render")]
#[test]
fn raster_comparison_rejects_different_dimensions() {
    let renderer = svgoat::render::Renderer::new();
    let svg = Svg::from_root(
        Element::new("svg").with("viewBox", "0 0 10 10").child(
            Element::new("rect")
                .with("width", "10")
                .with("height", "10")
                .with("fill", "black"),
        ),
    );
    let small = renderer.rasterise(&svg, 2).unwrap();
    let large = renderer.rasterise(&svg, 4).unwrap();
    assert!(matches!(
        svgoat::render::pixel_difference(&small, &large),
        Err(svgoat::render::RenderError::SizeMismatch)
    ));
    assert!(matches!(
        renderer.rasterise(&svg, 0),
        Err(svgoat::render::RenderError::Dimensions)
    ));
}

struct InvalidChannel(TargetPath);

impl Animation for InvalidChannel {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("item")])
    }
    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }
    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        context.change(self.0.clone(), Prop::Rotate, vec![Key::new(0.0, 20.0)]);
        Ok(())
    }
}

#[test]
fn custom_animation_channels_reject_nonexistent_destinations() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset("box", asset("<rect width=\"20\" height=\"20\"/>"));
    for (path, expected) in [
        (
            TargetPath::Root(3),
            "scene `demo`: `invalid` in step 0: Root(3) is not a target",
        ),
        (
            TargetPath::Overlay(0),
            "scene `demo`: `invalid` in step 0: Overlay(0) does not exist",
        ),
        (
            TargetPath::Part(0, "lid".into()),
            "scene `demo`: `invalid` needs part `lid` on `item`",
        ),
    ] {
        registry.register_animation("invalid", InvalidChannel(path));
        assert_eq!(
            scene(&registry, &palette)
                .scene("item", "box", [30.0, 30.0])
                .step("invalid", &["item"], 0.0, 1.0, Params::new())
                .build()
                .unwrap_err()
                .to_string(),
            expected
        );
    }
}

/// Places a dial on a named parent anchor.
fn display() -> svgoat::DisplaySpec {
    svgoat::DisplaySpec {
        key: "temperature".into(),
        unit: "C".into(),
        style: svgoat::scene::DisplayStyle::Dial {
            min: 0.0,
            max: 100.0,
        },
        instance: Some("item".into()),
        anchor: None,
        at: None,
        scale: 1.0,
    }
}

#[test]
fn anchored_dials_report_placement_and_clamp_their_needles() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset(
        "box",
        asset(
            "<circle id=\"anchor-display\" cx=\"3\" cy=\"4\"/><rect width=\"20\" height=\"20\"/>",
        ),
    );
    registry.register_asset("dial", asset("<g id=\"part-needle\"><line x1=\"0\" y1=\"0\" x2=\"10\" y2=\"0\"/></g><text>{value}{unit}</text>"));
    for (value, angle) in [(-10.0, "-120"), (75.0, "60"), (150.0, "120")] {
        let values = svgoat::Values::new().with("temperature", svgoat::Value::Number(value));
        let built = scene(&registry, &palette)
            .instance_spec(InstanceSpec::scene("item", "box", [30.0, 30.0]).scale(2.0))
            .display(display())
            .values(&values)
            .build()
            .unwrap();
        let overlay = &built.output.entry_state().overlays["display:temperature@item:1"];
        assert_eq!(overlay.parent.as_deref(), Some("item"));
        assert!((overlay.x - 3.0).abs() < f64::EPSILON);
        assert!((overlay.y - 4.0).abs() < f64::EPSILON);
        assert!((overlay.scale_x - 0.5).abs() < f64::EPSILON);
        assert_eq!(overlay.text.as_deref(), Some(format!("{value}C").as_str()));
        assert!(
            built
                .output
                .render(&RenderCtx::default())
                .as_str()
                .contains(&format!("rotate({angle} 5 0)"))
        );
        assert_eq!(built.output.assets_used(), ["box", "dial"]);
    }
    let mut missing = display();
    missing.instance = Some("absent".into());
    assert!(
        matches!(scene(&registry, &palette).display(missing).build(), Err(svgoat::BuildError::UnknownInstance { name, .. }) if name == "absent")
    );
    let mut missing = display();
    missing.anchor = Some("absent".into());
    assert_eq!(
        scene(&registry, &palette)
            .scene("item", "box", [30.0, 30.0])
            .display(missing)
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: `display temperature` needs anchor `absent` on `item`"
    );
    let empty = Registry::empty();
    assert_eq!(
        scene(&empty, &palette)
            .display(display())
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: unknown asset `dial`"
    );
}

#[test]
fn scene_data_round_trip_preserves_fractional_duration_and_rejects_negative_time() {
    let source = r#"{"id":"fractional","view_box":{"x":0,"y":0,"width":20,"height":10},"duration":1.125,"instances":[{"id":"item","drawing":"box","at":[5,8]}]}"#;
    let specification: svgoat::SceneSpec = serde_json::from_str(source).unwrap();
    assert_eq!(specification.duration, Duration::from_millis(1125));
    let encoded = serde_json::to_value(&specification).unwrap();
    assert_eq!(encoded["duration"], 1.125);
    assert!(serde_json::from_str::<svgoat::SceneSpec>(&source.replace("1.125", "-1")).is_err());
}

#[test]
fn scene_data_refuses_an_unknown_key_at_every_depth() {
    let source = serde_json::json!({
        "id": "full",
        "view_box": {"x": 0, "y": 0, "width": 20, "height": 10},
        "duration": 2,
        "caption": {"step": "A1", "text": "Oven"},
        "seam": {"hold": 1, "fade": 0.5},
        "lights": [{"id": "sun", "from": [0, -1], "strength": 0.5}],
        "instances": [
            {
                "id": "item",
                "placeholder": {"key": "container", "view": "open"},
                "at": [5, 8],
                "pose": {"rotate": 10},
                "parts": {"lid": {"rotate": 10}},
                "attach": {"to": "table", "anchor": "top"}
            },
            {
                "id": "shelf",
                "redraw": {"of": ["container"], "drawing": "box", "fits": "any", "reason": "Too small."},
                "at": [5, 8]
            },
            {"id": "table", "drawing": "box", "at": [5, 8]}
        ],
        "steps": [{
            "animation": "shake",
            "targets": ["item"],
            "start": 0,
            "end": 1,
            "params": {"intensity": {"value": "oven.temperature"}}
        }],
        "displays": [{"key": "oven.temperature", "style": {"dial": {"min": 0, "max": 100}}}]
    });
    serde_json::from_value::<svgoat::SceneSpec>(source.clone()).unwrap();
    for (pointer, message) in [
        ("", "unknown field `mistyped`"),
        ("/view_box", "unknown field `mistyped`"),
        ("/caption", "unknown field `mistyped`"),
        ("/seam", "unknown field `mistyped`"),
        ("/lights/0", "unknown field `mistyped`"),
        ("/instances/0", "unknown field `mistyped`"),
        ("/instances/1", "unknown field `mistyped`"),
        ("/instances/1/redraw", "unknown field `mistyped`"),
        ("/instances/2", "unknown field `mistyped`"),
        (
            "/instances/0/placeholder",
            "a placeholder is a key or a table",
        ),
        ("/instances/0/pose", "unknown field `mistyped`"),
        ("/instances/0/parts/lid", "unknown field `mistyped`"),
        ("/instances/0/attach", "unknown field `mistyped`"),
        ("/steps/0", "unknown field `mistyped`"),
        (
            "/steps/0/params/intensity",
            "did not match any variant of untagged enum ParamValue",
        ),
        ("/displays/0", "unknown field `mistyped`"),
        ("/displays/0/style/dial", "unknown field `mistyped`"),
    ] {
        let mut mistyped = source.clone();
        mistyped.pointer_mut(pointer).unwrap()["mistyped"] = 1.into();
        match serde_json::from_value::<svgoat::SceneSpec>(mistyped) {
            Ok(_) => panic!("`{pointer}` ignores an unknown key"),
            Err(error) => assert!(error.to_string().contains(message), "{pointer}: {error}"),
        }
    }
}

#[test]
fn a_light_comes_from_exactly_one_place() {
    let read = |light| serde_json::from_value::<svgoat::Light>(light);
    for (written, light) in [
        (
            serde_json::json!({"id": "sun", "from": [0.0, -1.0]}),
            svgoat::Light::distant("sun", [0.0, -1.0]),
        ),
        (
            serde_json::json!({"id": "lamp", "at": [3.0, 4.0]}),
            svgoat::Light::at("lamp", [3.0, 4.0]),
        ),
    ] {
        assert_eq!(serde_json::to_value(&light).unwrap(), written);
        assert_eq!(read(written).unwrap(), light);
    }
    for light in [
        serde_json::json!({"id": "sun"}),
        serde_json::json!({"id": "sun", "from": [0.0, -1.0], "at": [3.0, 4.0]}),
    ] {
        assert_eq!(
            read(light).unwrap_err().to_string(),
            "a light needs exactly one of `from` and `at`"
        );
    }
}

struct ParameterMotion;

impl Animation for ParameterMotion {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("item")])
    }
    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }
    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let destination = context.point("destination").unwrap_or_default();
        let amount = context.number("amount", 7.0);
        let easing = context.easing("easing", Easing::Linear)?;
        for index in 0..context.targets().len() {
            context.change(
                TargetPath::Root(index),
                Prop::TranslateX,
                vec![
                    Key::new(context.start(), 0.0).eased(easing.clone()),
                    Key::new(context.end(), destination.x + amount),
                ],
            );
        }
        if context.flag("warning", false) {
            context.warn("motion requires clearance");
            context.note("check the destination");
        }
        Ok(())
    }
}

#[test]
fn custom_motion_parameters_drive_all_variadic_targets_and_report_locations() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset("box", asset("<rect width=\"20\" height=\"20\"/>"));
    registry.register_animation("motion", ParameterMotion);
    let parameters = Params::new()
        .with("destination", Point::new(4.0, 0.0))
        .with("warning", true)
        .with(
            "amount",
            svgoat::Binding {
                value: "distance".into(),
                from: None,
                to: None,
            },
        );
    let values = svgoat::Values::new().with("distance", svgoat::Value::Number(12.0));
    let built = scene(&registry, &palette)
        .scene("first", "box", [30.0, 30.0])
        .scene("second", "box", [60.0, 60.0])
        .step("motion", &["first", "second"], 0.5, 1.5, parameters)
        .values(&values)
        .build()
        .unwrap();
    assert!((built.output.exit_state().instances["first"].x - 46.0).abs() < f64::EPSILON);
    assert!((built.output.exit_state().instances["second"].x - 76.0).abs() < f64::EPSILON);
    assert_eq!(
        built
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.severity)
            .collect::<Vec<_>>(),
        [svgoat::Severity::Warning, svgoat::Severity::Note]
    );
    assert_eq!(built.diagnostics[0].code, DiagnosticCode::Animation);
    assert_eq!(
        built.diagnostics[0].message,
        "motion: motion requires clearance"
    );
    assert_eq!(
        built.diagnostics[0].location.instance.as_deref(),
        Some("first")
    );
    assert_eq!(built.diagnostics[0].location.time, Some((0.5, 1.5)));
    assert_eq!(built.output.steps()[0].targets, ["first", "second"]);
    assert_eq!(
        scene(&registry, &palette)
            .scene("item", "box", [30.0, 30.0])
            .step(
                "motion",
                &["item"],
                0.0,
                1.0,
                Params::new().with("easing", "bad")
            )
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: `motion` in step 0: unknown easing `bad`"
    );
}

#[test]
fn patterned_fills_include_only_referenced_definitions() {
    let mut specification = THEME.build().spec().clone();
    specification.roles.get_mut("ink").unwrap().pattern = Some(Pattern::Hatch);
    specification.roles.get_mut("paper").unwrap().pattern = Some(Pattern::Dots);
    let palette = Theme::new(specification).unwrap();
    let mut registry = Registry::empty();
    registry.register_asset(
        "box",
        asset("<rect width=\"20\" height=\"20\" fill=\"role:ink\" stroke=\"role:paper\"/><circle r=\"4\" style=\"fill:role:ink\"/>"),
    );
    let built = scene(&registry, &palette)
        .scene("item", "box", [30.0, 30.0])
        .build()
        .unwrap();
    let root = compile::frame_element(built.output.timeline(), 0.0, &unprefixed());
    assert!(root.find("svgoat-pattern-ink").is_some());
    assert!(root.find("svgoat-pattern-paper").is_none());
    let drawn = root.to_string();
    assert!(drawn.contains("stroke=\"#FFFFFF\""));
    assert!(
        drawn.contains("style=\"fill:url(#svgoat-pattern-ink)\""),
        "a pattern paint has no page variable: {drawn}"
    );
}

#[test]
fn empty_channels_preserve_neutral_composition() {
    let track = Track {
        pivot: Point::default(),
        axis: 0.0,
        to_parent: Affine::default(),
        channels: vec![
            Channel::constant(Prop::TranslateX, Basis::Relative, 7.0),
            Channel::new(Prop::TranslateX, Basis::Relative, vec![]),
            Channel::new(Prop::TranslateX, Basis::Absolute, vec![]),
            Channel::constant(Prop::ScaleX, Basis::Relative, 2.0),
            Channel::new(Prop::ScaleX, Basis::Relative, vec![]),
            Channel::new(Prop::ScaleX, Basis::Absolute, vec![]),
            Channel::constant(Prop::Opacity, Basis::Relative, 0.4),
            Channel::new(Prop::Opacity, Basis::Relative, vec![]),
            Channel::new(Prop::Opacity, Basis::Absolute, vec![]),
        ],
        poster: Vec::new(),
        outlines: Vec::new(),
        contours: Vec::new(),
        strokes: Strokes::Inherited,
        connector: None,
        depth: None,
    };
    let pose = track.pose_at(1.0);
    assert!((pose.translate_x - 7.0).abs() < f64::EPSILON);
    assert!((pose.scale_x - 2.0).abs() < f64::EPSILON);
    assert!((pose.opacity - 0.4).abs() < f64::EPSILON);
    assert_eq!(compile::animated_props(&track), []);
}

#[test]
fn point_distance_avoids_overflow_for_large_finite_coordinates() {
    let distance = Point::new(0.0, 0.0).distance(Point::new(3e200, 4e200));
    assert!((distance / 5e200 - 1.0).abs() < 1e-14);
    assert!((Point::new(-1.0, -2.0).distance(Point::new(2.0, 2.0)) - 5.0).abs() < f64::EPSILON);
}

#[cfg(feature = "render")]
#[test]
fn storyboard_png_preserves_sheet_dimensions_and_scene_pixels() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset(
        "box",
        asset("<rect width=\"20\" height=\"20\" fill=\"role:ink\"/>"),
    );
    let built = scene(&registry, &palette)
        .instance_spec(InstanceSpec::scene("item", "box", [50.0, 100.0]).scale(5.0))
        .build()
        .unwrap();
    let renderer = svgoat::render::Renderer::new();
    let encoded = renderer
        .storyboard_png(
            "",
            &[&built.output],
            &palette,
            &svgoat::storyboard::StoryboardOptions {
                columns: 1,
                frame_width: 100.0,
                at: 1.0,
            },
            116,
        )
        .unwrap();
    let pixels = resvg::tiny_skia::Pixmap::decode_png(&encoded).unwrap();
    assert_eq!((pixels.width(), pixels.height()), (116, 144));
    assert_eq!(pixels.pixel(58, 66).unwrap().red(), 0);
    assert_eq!(pixels.pixel(58, 66).unwrap().alpha(), 255);
    assert_eq!(pixels.pixel(2, 66).unwrap().red(), 255);
}

struct AssetOverlay(svgoat::Overlay);

impl Animation for AssetOverlay {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("item")])
    }
    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }
    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        context.overlay(self.0.clone());
        Ok(())
    }
}

/// Whether the first element named `name` below `element` is drawn under `display="none"`, set on
/// it or on an ancestor when `hidden`.
fn hidden_named(element: &Element, name: &str, hidden: bool) -> Option<bool> {
    let hidden = hidden || element.get("display") == Some("none");
    if element.name == name {
        return Some(hidden);
    }
    element
        .elements()
        .find_map(|child| hidden_named(child, name, hidden))
}

#[test]
fn asset_overlays_resolve_sources_states_and_draw_behind_their_parent() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset(
        "box",
        asset("<rect id=\"body\" width=\"20\" height=\"20\"/>"),
    );
    registry.register_asset("cue", asset("<g id=\"state-on\"><circle r=\"2\"/></g><g id=\"state-off\"><rect width=\"4\" height=\"4\"/></g>"));
    registry.register_animation(
        "cue",
        AssetOverlay(
            svgoat::Overlay::asset("cue", Point::new(1.0, 2.0))
                .in_state("off")
                .on(0)
                .behind(),
        ),
    );
    let built = scene(&registry, &palette)
        .scene("item", "box", [30.0, 30.0])
        .step("cue", &["item"], 0.0, 1.0, Params::new())
        .build()
        .unwrap();
    let root = compile::frame_element(built.output.timeline(), 1.0, &unprefixed());
    let children: Vec<_> = root
        .find("item")
        .unwrap()
        .elements()
        .next()
        .unwrap()
        .elements()
        .collect();
    assert_eq!(children[0].id(), Some("item--ov0"));
    let mut holds_body = false;
    children[1].walk(&mut |element| {
        holds_body |= element.name == "rect" && element.get("width") == Some("20");
    });
    assert!(holds_body, "{}", children[1]);
    let overlay = root.find("item--ov0").unwrap();
    assert_eq!(hidden_named(overlay, "circle", false), Some(true));
    assert_eq!(hidden_named(overlay, "rect", false), Some(false));
    registry.register_animation(
        "cue",
        AssetOverlay(svgoat::Overlay::asset("missing", Point::default())),
    );
    assert_eq!(
        scene(&registry, &palette)
            .scene("item", "box", [30.0, 30.0])
            .step("cue", &["item"], 0.0, 1.0, Params::new())
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: unknown asset `missing`"
    );
    registry.register_animation(
        "cue",
        AssetOverlay(svgoat::Overlay::asset("cue", Point::default()).on(2)),
    );
    assert_eq!(
        scene(&registry, &palette)
            .scene("item", "box", [30.0, 30.0])
            .step("cue", &["item"], 0.0, 1.0, Params::new())
            .build()
            .unwrap_err()
            .to_string(),
        "scene `demo`: `cue` in step 0: overlay parent #2 is not a target"
    );
}

#[test]
fn overlay_order_changes_are_reported_in_both_directions() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset(
        "box",
        asset(
            "<circle id=\"anchor-display\" cx=\"3\" cy=\"4\"/><rect width=\"20\" height=\"20\"/>",
        ),
    );
    registry.register_asset("dial", asset("<g id=\"part-needle\"><line x1=\"0\" y1=\"0\" x2=\"10\" y2=\"0\"/></g><text>{value}{unit}</text>"));
    let first = display();
    let mut second = display();
    second.key = "pressure".into();
    let values = svgoat::Values::new()
        .with("temperature", svgoat::Value::Number(10.0))
        .with("pressure", svgoat::Value::Number(20.0));
    let before = scene(&registry, &palette)
        .scene("item", "box", [30.0, 30.0])
        .display(first)
        .display(second)
        .values(&values)
        .build()
        .unwrap()
        .output
        .entry_state()
        .clone();
    let mut after = before.clone();
    after
        .overlays
        .get_mut("display:temperature@item:1")
        .unwrap()
        .layer = 1;
    after
        .overlays
        .get_mut("display:pressure@item:1")
        .unwrap()
        .layer = 0;
    for (first, second) in [(&before, &after), (&after, &before)] {
        let differences = first.diff(second, 0.1);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].kind, DifferenceKind::Order);
        assert!(differences[0].detail.contains("display:temperature@item:1"));
        assert!(differences[0].detail.contains("display:pressure@item:1"));
    }
    after
        .overlays
        .get_mut("display:temperature@item:1")
        .unwrap()
        .text = Some("30C".into());
    let differences = before.diff(&after, 0.1);
    let changed = differences
        .iter()
        .find(|difference| difference.kind == DifferenceKind::Overlay)
        .unwrap();
    assert!(changed.detail.contains("showing \"10C\""));
    assert!(changed.detail.contains("showing \"30C\""));
}

struct HiddenParent;

impl Animation for HiddenParent {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("item")])
    }
    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }
    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        context.change(TargetPath::Root(0), Prop::Opacity, vec![Key::new(0.0, 0.0)]);
        context.overlay(svgoat::Overlay::asset("box", Point::default()).on(0));
        Ok(())
    }
}

#[test]
fn hidden_parents_hide_their_overlays_and_report_never_visible() {
    let palette = THEME.build();
    let mut registry = Registry::empty();
    registry.register_asset("box", asset("<rect width=\"20\" height=\"20\"/>"));
    registry.register_animation("hide", HiddenParent);
    let built = scene(&registry, &palette)
        .scene("item", "box", [30.0, 30.0])
        .step("hide", &["item"], 0.0, 2.0, Params::new())
        .build()
        .unwrap();
    let empty = svgoat::SceneState {
        view_box: built.output.view_box(),
        ..svgoat::SceneState::default()
    };
    assert_eq!(built.output.entry_state(), &empty);
    assert_eq!(built.output.exit_state(), &empty);
    assert_eq!(built.diagnostics.len(), 1);
    assert_eq!(built.diagnostics[0].code, DiagnosticCode::NeverVisible);
    assert_eq!(built.diagnostics[0].severity, svgoat::Severity::Note);
    assert_eq!(
        built.diagnostics[0].location.instance.as_deref(),
        Some("item")
    );
    let frame = compile::frame_element(built.output.timeline(), 1.0, &unprefixed());
    assert!(frame.find("item").is_none());
    assert!(frame.find("item--ov0").is_none());
}

#[test]
fn invalid_bezier_coordinates_are_rejected() {
    for easing in [
        "bezier(1.5, 0, 0.5, 1)",
        "bezier(0, 0, -0.5, 1)",
        "bezier(NaN, 0, 0.5, 1)",
        "bezier(0, inf, 0.5, 1)",
        "bezier(0, 0, 0.5, -inf)",
    ] {
        assert_eq!(svgoat::animation::parse_easing(easing), None, "{easing}");
    }
    assert!(svgoat::animation::parse_easing("bezier(0, -2, 1, 3)").is_some());
}
