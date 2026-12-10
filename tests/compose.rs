//! End-to-end composition on a synthetic asset set.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use svgoat::diagnostic::DiagnosticCode;
use svgoat::geom::Point;
use svgoat::scene::DisplayStyle;
use svgoat::state::DifferenceKind;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::{Key, Prop};
use svgoat::{
    AnimError, Animation, AnimationContext, Asset, BuildError, InstanceSpec, Join, MismatchPolicy,
    Overlay, ParamKind, ParamSpec, ParamValue, Params, PlaceholderSpec, Rect, RenderCtx,
    Requirements, Scene, SceneBuilder, SequenceBuilder, SvgAsset, TargetPath, TargetReq, Theme,
    Value, Values,
};

const JAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" data-default-state="open">
  <defs><clipPath id="inner"><rect x="4" y="12" width="32" height="46"/></clipPath></defs>
  <g clip-path="url(#inner)"><g id="part-liquid"><rect x="4" y="30" width="32" height="28" fill="slot:content"/></g></g>
  <rect x="4" y="12" width="32" height="46" fill="none" stroke="role:ink" stroke-width="2"/>
  <g id="state-open"/><g id="state-closed"><rect x="2" y="6" width="36" height="6" fill="role:ink"/></g>
  <circle id="anchor-pivot-liquid" cx="20" cy="58" r="1"/>
</svg>"#;

const PANEL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 12">
  <rect width="30" height="12" fill="role:paper" stroke="role:ink"/><text x="15" y="9" font-size="8" text-anchor="middle" fill="role:ink">{value}{unit}</text>
</svg>"#;

const BAD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="orange"/></svg>"#;

fn theme() -> Theme {
    let role = |hex: &str| Role {
        color: hex.parse().unwrap(),
        pattern: None,
    };
    let roles = BTreeMap::from([
        ("ink".to_owned(), role("#1A1A1A")),
        ("paper".to_owned(), role("#FFFFFF")),
        ("fluid".to_owned(), role("#56B4E9")),
    ]);
    Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles,
    })
    .unwrap()
}

fn registry() -> svgoat::Registry {
    let mut registry = svgoat::Registry::standard();
    registry.register_asset("jar", SvgAsset::parse(JAR).unwrap());
    registry.register_asset("lcd", SvgAsset::parse(PANEL).unwrap());
    registry.register_asset("bad", SvgAsset::parse(BAD).unwrap());
    registry
}

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

fn jar(at: [f64; 2]) -> InstanceSpec {
    InstanceSpec::new("jar", "jar", at).slot("content", "fluid")
}

#[test]
fn moving_jar_compiles_to_keyframes_and_reports_states() {
    let (registry, theme) = (registry(), theme());
    let built = SceneBuilder::new("s1", VIEW, Duration::from_secs(4), &registry, &theme)
        .caption("S1", "Jar moves right")
        .instance_spec(jar([100.0, 250.0]))
        .step(
            "move",
            &["jar"],
            0.5,
            2.5,
            Params::new().with("to", [300.0, 250.0]),
        )
        .step(
            "set-state",
            &["jar"],
            3.0,
            3.5,
            Params::new().with("to", "closed"),
        )
        .build()
        .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    let scene = built.output;
    let entry = &scene.entry_state().instances["jar"];
    let exit = &scene.exit_state().instances["jar"];
    assert_eq!((entry.x, entry.state.as_deref()), (100.0, Some("open")));
    assert_eq!((exit.x, exit.state.as_deref()), (300.0, Some("closed")));
    assert!(exit.parts.is_empty(), "the move leaves no part posed");
    let svg = scene.render(&RenderCtx::default()).into_string();
    assert!(svg.contains("@keyframes"));
    assert!(svg.contains("prefers-reduced-motion"));
    assert!(svg.contains("#56B4E9"), "slot resolved through the theme");
    assert!(
        svg.contains("url(#svgoat-s1--jar-inner)"),
        "asset ids are prefixed per render, scene and instance"
    );
    assert!(svg.contains("<tspan font-weight=\"bold\">S1</tspan>"));
}

#[test]
fn colours_outside_the_theme_fail() {
    let (registry, theme) = (registry(), theme());
    let error = SceneBuilder::new("s", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("thing", "bad", [5.0, 10.0])
        .build();
    assert!(matches!(error, Err(BuildError::Paint { .. })), "{error:?}");
}

#[test]
fn unknown_names_and_missing_parts_fail() {
    let (registry, theme) = (registry(), theme());
    let builder = || SceneBuilder::new("s", VIEW, Duration::from_secs(1), &registry, &theme);
    assert!(matches!(
        builder().instance("x", "nope", [0.0, 0.0]).build(),
        Err(BuildError::UnknownAsset { .. })
    ));
    let unknown_animation = builder()
        .instance_spec(jar([50.0, 100.0]))
        .step("wobble", &["jar"], 0.0, 1.0, Params::new())
        .build();
    assert!(matches!(
        unknown_animation,
        Err(BuildError::UnknownAnimation { .. })
    ));
    let missing_part = builder()
        .instance_spec(jar([50.0, 100.0]))
        .step(
            "settle",
            &["jar"],
            0.0,
            1.0,
            Params::new().with("part", "foam"),
        )
        .build();
    assert!(
        matches!(
            missing_part,
            Err(BuildError::MissingPart { kind: "part", .. })
        ),
        "{missing_part:?}"
    );
}

#[test]
fn warnings_for_bounds_conflicts_slots_and_placeholders() {
    let (registry, theme) = (registry(), theme());
    let values = Values::new().with("set.speed", Value::Number(1200.0));
    let built = SceneBuilder::new("s", VIEW, Duration::from_secs(3), &registry, &theme)
        .values(&values)
        .caption("S", "{set.speed} rpm, {set.time} s")
        .instance("plain", "jar", [200.0, 250.0])
        .instance_spec(jar([100.0, 250.0]))
        .step(
            "move",
            &["jar"],
            0.0,
            2.0,
            Params::new().with("to", [395.0, 250.0]),
        )
        .step(
            "move",
            &["jar"],
            1.0,
            3.0,
            Params::new().with("by", [-10.0, -10.0]),
        )
        .placeholder(PlaceholderSpec {
            key: "set.temperature".into(),
            unit: " °C".into(),
            display: DisplayStyle::Lcd,
            instance: None,
            anchor: None,
            at: Some([20.0, 40.0]),
            scale: 1.0,
        })
        .build()
        .unwrap();
    let codes: Vec<DiagnosticCode> = built
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect();
    for expected in [
        DiagnosticCode::OutOfBounds,
        DiagnosticCode::PropertyConflict,
        DiagnosticCode::UnboundSlot,
        DiagnosticCode::MissingPlaceholder,
    ] {
        assert!(
            codes.contains(&expected),
            "{expected:?} missing from {:#?}",
            built.diagnostics
        );
    }
    let svg = built.output.render(&RenderCtx::default()).into_string();
    assert!(svg.contains("1200 rpm, — s"));
    assert!(svg.contains("— °C"));
    let caption = built.output.caption().unwrap();
    assert_eq!(
        caption.text, "1200 rpm, — s",
        "players and storyboards read the filled-in caption"
    );
}

/// Whether a scene warns `OutOfBounds` for `jar` placed at `path[0]` and moved through the rest of
/// `path`, one second per leg from 1 s, in at least 3 seconds.
fn out_of_bounds(path: &[[f64; 2]], declare: fn(InstanceSpec) -> InstanceSpec) -> bool {
    turning_out_of_bounds(path, declare, None)
}

/// [`out_of_bounds`] with the jar also turned by `turn.1` degrees over the second from `turn.0`.
fn turning_out_of_bounds(
    path: &[[f64; 2]],
    declare: fn(InstanceSpec) -> InstanceSpec,
    turn: Option<(f64, f64)>,
) -> bool {
    let (registry, theme) = (registry(), theme());
    let seconds = u64::try_from(path.len()).unwrap().max(3);
    let mut scene = SceneBuilder::new(
        "bounds",
        VIEW,
        Duration::from_secs(seconds),
        &registry,
        &theme,
    )
    .instance_spec(declare(jar(path[0])));
    for (leg, to) in path[1..].iter().enumerate() {
        let start = 1.0 + f64::from(u32::try_from(leg).unwrap());
        scene = scene.step(
            "move",
            &["jar"],
            start,
            start + 1.0,
            Params::new().with("to", *to),
        );
    }
    if let Some((start, degrees)) = turn {
        scene = scene.step(
            "tween",
            &["jar"],
            start,
            start + 1.0,
            Params::new().with("rotate", degrees),
        );
    }
    scene
        .build()
        .unwrap()
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds)
}

const PARKED: [f64; 2] = [560.0, -100.0];
const CENTRE: [f64; 2] = [200.0, 150.0];
const EDGE: [f64; 2] = [395.0, 150.0];
/// Wholly above the frame.
const ABOVE: [f64; 2] = [200.0, -100.0];
/// Painted 19 units past the top edge.
const STRADDLE: [f64; 2] = [200.0, 30.0];
/// Painted 29 units past the top edge.
const RAISED: [f64; 2] = [200.0, 20.0];
/// Painted 9 units past the top edge.
const LOWER: [f64; 2] = [200.0, 40.0];

#[test]
fn declared_entrances_and_exits_may_cross_the_frame_edge() {
    let undeclared = |spec| spec;
    let enters = |spec: InstanceSpec| spec.enters();
    let exits = |spec: InstanceSpec| spec.exits();
    let both = |spec: InstanceSpec| spec.enters().exits();
    assert!(out_of_bounds(&[PARKED, CENTRE], undeclared));
    assert!(!out_of_bounds(&[PARKED, CENTRE], enters));
    assert!(out_of_bounds(&[PARKED, CENTRE], exits));
    assert!(out_of_bounds(&[CENTRE, PARKED], undeclared));
    assert!(!out_of_bounds(&[CENTRE, PARKED], exits));
    assert!(out_of_bounds(&[CENTRE, PARKED], enters));
    assert!(out_of_bounds(&[PARKED, CENTRE, PARKED], enters));
    assert!(!out_of_bounds(&[PARKED, CENTRE, PARKED], both));
    assert!(out_of_bounds(&[CENTRE, PARKED, CENTRE], both));
    assert!(out_of_bounds(&[PARKED, EDGE, PARKED], both));
    assert!(out_of_bounds(&[PARKED], both));
}

#[test]
fn entrances_and_exits_excuse_only_the_move_across_the_edge() {
    let enters = |spec: InstanceSpec| spec.enters();
    let exits = |spec: InstanceSpec| spec.exits();
    assert!(!out_of_bounds(&[ABOVE, STRADDLE, CENTRE], enters));
    assert!(!out_of_bounds(&[CENTRE, STRADDLE, ABOVE], exits));
    assert!(out_of_bounds(&[ABOVE, STRADDLE, RAISED, CENTRE], enters));
    assert!(out_of_bounds(&[CENTRE, RAISED, STRADDLE, ABOVE], exits));
    assert!(out_of_bounds(&[ABOVE, STRADDLE, STRADDLE, CENTRE], enters));
    assert!(out_of_bounds(&[CENTRE, STRADDLE, STRADDLE, ABOVE], exits));
    assert!(!turning_out_of_bounds(
        &[ABOVE, STRADDLE, LOWER, CENTRE],
        enters,
        None
    ));
    assert!(turning_out_of_bounds(
        &[ABOVE, STRADDLE, LOWER, CENTRE],
        enters,
        Some((2.0, 90.0))
    ));
}

#[test]
fn entrances_and_exits_may_wait_unseen_past_the_frame() {
    // A square painted above the frame while the lower half of its view box lies inside.
    let padded = (
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200">
            <rect x="90" y="0" width="20" height="20" fill="role:ink"/>
            <circle id="anchor-origin" cx="100" cy="100" r="1"/>
        </svg>"#,
        [200.0, 50.0],
        0.0,
    );
    // A bar turned along the top left corner, its stroke 0.5 units short of it.
    let cornered = (
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
            <line x1="0" y1="50" x2="100" y2="50" stroke="role:ink" stroke-width="4"/>
            <circle id="anchor-origin" cx="50" cy="50" r="1"/>
        </svg>"#,
        [-1.77, -1.77],
        -45.0,
    );
    let theme = theme();
    for (drawing, unseen, rotate) in [padded, cornered] {
        let mut registry = registry();
        registry.register_asset("drawing", SvgAsset::parse(drawing).unwrap());
        let warns = |from: [f64; 2], to: [f64; 2], declare: fn(InstanceSpec) -> InstanceSpec| {
            let instance =
                InstanceSpec::new("drawing", "drawing", from).pose(svgoat::state::PartState {
                    rotate,
                    ..Default::default()
                });
            SceneBuilder::new("waits", VIEW, Duration::from_secs(3), &registry, &theme)
                .instance_spec(declare(instance))
                .step("move", &["drawing"], 1.0, 2.0, Params::new().with("to", to))
                .build()
                .unwrap()
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds)
        };
        assert!(!warns(unseen, CENTRE, InstanceSpec::enters), "{drawing}");
        assert!(!warns(CENTRE, unseen, InstanceSpec::exits), "{drawing}");
        assert!(warns(unseen, CENTRE, |spec| spec), "{drawing}");
    }
}

#[test]
fn entrances_and_exits_read_from_scene_files() {
    let instance: InstanceSpec = serde_json::from_value(serde_json::json!({
        "id": "jar", "asset": "jar", "at": [0.0, 0.0], "enters": true, "exits": true
    }))
    .unwrap();
    assert_eq!(
        instance,
        InstanceSpec::new("jar", "jar", [0.0, 0.0]).enters().exits()
    );
    let plain = serde_json::to_value(InstanceSpec::new("jar", "jar", [0.0, 0.0])).unwrap();
    assert!(
        plain.get("enters").is_none() && plain.get("exits").is_none(),
        "{plain}"
    );
}

fn painted_warning(drawing: &str, instance: InstanceSpec) -> bool {
    let mut registry = registry();
    registry.register_asset("drawing", SvgAsset::parse(drawing).unwrap());
    SceneBuilder::new("ink", VIEW, Duration::from_secs(1), &registry, &theme())
        .instance_spec(instance)
        .build()
        .unwrap()
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds)
}

#[test]
fn painted_bounds_include_skewed_strokes() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
        <line x1="5" y1="10" x2="15" y2="10" stroke="role:ink" stroke-width="8"/>
        <circle id="anchor-origin" cx="10" cy="10" r="1"/>
        <circle id="anchor-pivot" cx="10" cy="10" r="1"/>
    </svg>"#;
    assert!(painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [390.0, 150.0]).pose(svgoat::state::PartState {
            skew_x: 60.0,
            ..Default::default()
        })
    ));
}

#[test]
fn painted_bounds_include_independently_painted_use_and_text() {
    for shape in [
        r##"<defs><rect id="dot" width="20" height="20" fill="role:ink"/></defs><use href="#dot"/>"##,
        r#"<text fill="none"><tspan fill="role:ink">a</tspan></text>"#,
    ] {
        let drawing = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">{shape}</svg>"#
        );
        assert!(
            painted_warning(
                &drawing,
                InstanceSpec::new("drawing", "drawing", [1000.0, 1000.0])
            ),
            "{shape}"
        );
    }
}

#[test]
fn painted_bounds_limit_near_reversal_miters() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
        <path d="M0 0 L17 8 L0 0.000000001" fill="none" stroke="role:ink" stroke-width="8"/>
    </svg>"#;
    assert!(!painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [200.0, 150.0])
    ));
}

#[test]
fn painted_bounds_ignore_rotated_empty_corners() {
    let scissors = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200">
        <path d="M90 90 L110 110 M90 110 L110 90" fill="none" stroke="role:ink" stroke-width="2"/>
        <circle id="anchor-origin" cx="100" cy="100" r="1"/>
    </svg>"#;
    let instance = |height| {
        InstanceSpec::new("drawing", "drawing", [200.0, height]).pose(svgoat::state::PartState {
            rotate: -45.0,
            ..Default::default()
        })
    };
    assert!(!painted_warning(scissors, instance(20.0)));
    assert!(painted_warning(scissors, instance(5.0)));
}

#[test]
fn painted_bounds_follow_part_poses() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g id="part-tip"><rect x="8" y="8" width="4" height="4"/></g></svg>"#;
    let instance = InstanceSpec::new("drawing", "drawing", [200.0, 20.0]);
    assert!(!painted_warning(drawing, instance.clone()));
    assert!(painted_warning(
        drawing,
        instance.part(
            "tip",
            svgoat::state::PartState {
                translate_y: -20.0,
                ..Default::default()
            }
        )
    ));
}

#[test]
fn painted_bounds_include_inherited_stroke_width() {
    for (width, expected) in [(1, false), (8, true)] {
        let drawing = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g style="fill:none;stroke:role:ink;stroke-width:{width}"><line x1="5" y1="2" x2="15" y2="2"/></g></svg>"#
        );
        assert_eq!(
            painted_warning(
                &drawing,
                InstanceSpec::new("drawing", "drawing", [200.0, 20.0])
            ),
            expected
        );
    }
}

#[test]
fn painted_bounds_match_placement_stroke_compensation() {
    for (group, shape) in [
        ("stroke-width=\"8\"", ""),
        ("style=\"stroke-width:8\"", ""),
        ("style=\"stroke-width:8px\"", "stroke-width=\"8\""),
        (
            "stroke-width=\"8\"",
            "stroke-width=\"2\" style=\"stroke-width:8\"",
        ),
    ] {
        let drawing = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
            <g fill="none" stroke="role:ink" {group}>
                <line x1="5" y1="0" x2="15" y2="0" {shape}/>
            </g>
            <circle id="anchor-origin" cx="10" cy="0" r="1"/>
        </svg>"#
        );
        for (scale, height, expected) in [(0.25, 2.0, true), (4.0, 5.0, false)] {
            assert_eq!(
                painted_warning(
                    &drawing,
                    InstanceSpec::new("drawing", "drawing", [200.0, height]).scale(scale)
                ),
                expected,
                "{group} {shape} at {scale}"
            );
        }
    }
}

#[test]
fn painted_bounds_widen_strokes_that_follow_the_size() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
        <line x1="5" y1="0" x2="15" y2="0" fill="none" stroke="role:ink" stroke-width="8"/>
        <circle id="anchor-origin" cx="10" cy="0" r="1"/>
    </svg>"#;
    for (scale, height, expected) in [(4.0, 5.0, true), (4.0, 17.0, false), (0.25, 2.0, false)] {
        assert_eq!(
            painted_warning(
                drawing,
                InstanceSpec::new("drawing", "drawing", [200.0, height])
                    .scale(scale)
                    .strokes_follow_size()
            ),
            expected,
            "{scale} {height}"
        );
    }
}

#[test]
fn painted_bounds_compensate_default_stroke_width() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
        <line x1="5" y1="0" x2="15" y2="0" fill="none" stroke="role:ink"/>
        <circle id="anchor-origin" cx="10" cy="0" r="1"/>
    </svg>"#;
    assert!(!painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [200.0, 0.5]).scale(4.0)
    ));
}

#[test]
fn painted_bounds_squeeze_strokes_with_the_pose() {
    let drawing = |cut: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-3 -3 130 132">
            <clipPath id="all"><rect x="-50" y="-50" width="300" height="300"/></clipPath>
            <rect width="124" height="126" fill="role:ink" stroke="role:ink" stroke-width="5" {cut}/>
            <circle id="anchor-origin" cx="0" cy="0" r="1"/>
            <circle id="anchor-pivot" cx="0" cy="0" r="1"/>
        </svg>"#
        )
    };
    let squeezed = |x: f64, scale_x: f64| {
        InstanceSpec::new("drawing", "drawing", [x, 50.0]).pose(svgoat::state::PartState {
            scale_x,
            scale_y: 1.0,
            ..Default::default()
        })
    };
    for cut in ["", r#"clip-path="url(#all)""#] {
        for (x, scale_x, warns) in [
            (374.0, 0.2, false),
            (375.5, 0.2, true),
            (26.0, -0.2, false),
            (24.5, -0.2, true),
        ] {
            assert_eq!(
                painted_warning(&drawing(cut), squeezed(x, scale_x)),
                warns,
                "{cut} at {x} squeezed to {scale_x}"
            );
        }
    }
}

#[test]
fn painted_bounds_squeeze_strokes_turned_by_asset_transforms_and_poses() {
    let drawing = |shape: &str, cut: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-3 -3 130 132">
            <clipPath id="all"><rect x="-50" y="-50" width="300" height="300"/></clipPath>
            <g fill="none" stroke="role:ink" {cut}>{shape}</g>
            <circle id="anchor-origin" cx="0" cy="0" r="1"/>
            <circle id="anchor-pivot" cx="0" cy="0" r="1"/>
        </svg>"#
        )
    };
    let wide = r#"<rect width="620" height="126" transform="scale(0.2 1)" stroke-width="5"/>"#;
    let turned = r#"<g transform="rotate(90)"><line x1="-1" x2="1" transform="scale(1 0.1)" stroke-width="40"/></g>"#;
    let bar = r#"<line x1="-1" x2="1" stroke-width="40"/>"#;
    let at = |x: f64| InstanceSpec::new("drawing", "drawing", [x, 150.0]);
    let posed = |x: f64| {
        at(x).pose(svgoat::state::PartState {
            rotate: 90.0,
            scale_x: 1.0,
            scale_y: 0.1,
            ..Default::default()
        })
    };
    for cut in ["", r#"clip-path="url(#all)""#] {
        for (shape, instance, warns, case) in [
            (wide, at(275.5), false, "wide inside"),
            (wide, at(276.5), true, "wide outside"),
            (turned, at(398.0), false, "turned inside"),
            (turned, at(399.0), true, "turned outside"),
            (bar, posed(398.0), false, "posed inside"),
            (bar, posed(399.0), true, "posed outside"),
        ] {
            assert_eq!(
                painted_warning(&drawing(shape, cut), instance),
                warns,
                "{case} {cut}"
            );
        }
    }
}

#[test]
fn painted_bounds_of_a_flat_part_cut_by_a_wide_clip() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
        <g id="part-flap">
            <clipPath id="cut"><rect x="-400" y="-400" width="800" height="450"/></clipPath>
            <g clip-path="url(#cut)"><rect x="20" y="20" width="60" height="30" fill="role:ink"/></g>
        </g>
        <circle id="anchor-origin" cx="50" cy="50" r="1"/>
        <circle id="anchor-pivot-flap" cx="50" cy="50" r="1"/>
    </svg>"#;
    let flat = |at: [f64; 2], scale_y: f64| {
        InstanceSpec::new("drawing", "drawing", at).part(
            "flap",
            svgoat::state::PartState {
                scale_y,
                ..Default::default()
            },
        )
    };
    assert!(!painted_warning(drawing, flat([200.0, 150.0], 1.0)));
    assert!(!painted_warning(drawing, flat([200.0, 150.0], 1e-6)));
    assert!(
        !painted_warning(drawing, flat([200.0, 150.0], 0.0)),
        "a flat part inside the view box paints nothing outside it"
    );
    assert!(
        painted_warning(drawing, flat([380.0, 150.0], 0.0)),
        "a flat part painted past the edge still warns"
    );
}

#[test]
fn painted_hulls_stay_out_of_serialized_asset_info() {
    let asset = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><g id="part-body"><rect width="10" height="10"/></g></svg>"#,
    )
    .unwrap();
    assert_eq!(asset.info().painted_hulls.len(), 1);
    let value = serde_json::to_value(asset.info()).unwrap();
    assert!(value.get("painted_hulls").is_none(), "{value}");
    assert_eq!(value["parts"][0]["name"], "body");
}

#[test]
fn painted_bounds_ignore_definitions_and_unpainted_shapes() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200">
        <defs><rect x="-500" y="-500" width="1000" height="1000"/></defs>
        <g fill="none"><rect x="-500" y="-500" width="1000" height="1000"/></g>
    </svg>"#;
    assert!(!painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [200.0, 20.0])
    ));
}

#[test]
fn painted_bounds_sample_curves_instead_of_control_points() {
    for path in ["M0 10 Q10 -10 20 10", "M0 10 C0 -3 20 -3 20 10"] {
        let drawing = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="{path}"/></svg>"#
        );
        assert!(!painted_warning(
            &drawing,
            InstanceSpec::new("drawing", "drawing", [200.0, 20.0])
        ));
        assert!(painted_warning(
            &drawing,
            InstanceSpec::new("drawing", "drawing", [200.0, 18.0])
        ));
    }
}

#[test]
fn painted_bounds_transform_ellipses_and_nested_parts() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
        <g id="part-outer" transform="translate(50 50)">
            <g id="part-inner" transform="rotate(45)">
                <ellipse rx="10" ry="10"/>
            </g>
        </g>
        <circle id="anchor-origin" cx="50" cy="50" r="1"/>
    </svg>"#;
    let instance = InstanceSpec::new("drawing", "drawing", [200.0, 11.0]);
    assert!(!painted_warning(drawing, instance.clone()));
    assert!(painted_warning(
        drawing,
        instance.part(
            "outer",
            svgoat::state::PartState {
                translate_y: -3.0,
                ..Default::default()
            }
        )
    ));
}

#[test]
fn painted_bounds_style_overrides_inherited_and_presentation_paints() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
        <g fill="role:ink" stroke="role:ink" stroke-width="20">
            <rect x="-500" y="-500" width="1000" height="1000" fill="role:ink" style="fill:none;stroke:none"/>
            <rect x="5" y="2" width="10" height="5" stroke-width="20" style="stroke-width:1"/>
        </g>
    </svg>"#;
    assert!(!painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [200.0, 20.0])
    ));
}

#[test]
fn painted_bounds_use_stock_person_view_box() {
    let registry = svgoat::Registry::standard();
    for state in ["standing", "walking", "crouching"] {
        for position in [[200.0, 299.0], [369.0, 200.0]] {
            let mut instance = InstanceSpec::new("person", "person", position);
            instance.state = Some(state.into());
            let built =
                SceneBuilder::new("person", VIEW, Duration::from_secs(1), &registry, &theme())
                    .instance_spec(instance)
                    .build()
                    .unwrap();
            assert!(
                !built
                    .diagnostics
                    .iter()
                    .any(|entry| entry.code == DiagnosticCode::OutOfBounds),
                "{state} {position:?}"
            );
        }
    }
}

#[test]
fn painted_bounds_sampling_uses_asset_units() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200">
        <circle r="1" transform="translate(100 100) scale(100)"/>
        <circle id="anchor-origin" cx="100" cy="100" r="1"/>
        <circle id="anchor-pivot" cx="100" cy="100" r="1"/>
    </svg>"#;
    assert!(painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [200.0, 98.6]).pose(svgoat::state::PartState {
            rotate: 11.25,
            ..Default::default()
        })
    ));
}

/// Discs reaching 60 units about the origin of a 200 by 40 unit asset, in a group carrying `cut`.
fn clipped_disc(cut: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-100 -20 200 40">
        <defs>
            <clipPath id="pane"><rect id="square" x="-20" y="-20" width="40" height="40"/></clipPath>
            <clipPath id="hidden">
                <rect x="-20" y="-20" width="40" height="40"/>
                <rect x="-500" y="-500" width="1000" height="1000" display="none"/>
            </clipPath>
            <clipPath id="stand-in"><use href="#square"/></clipPath>
            <clipPath id="whole" clipPathUnits="objectBoundingBox"><rect width="1" height="1"/></clipPath>
            <clipPath id="empty"/>
            <mask id="veil"><rect x="-20" y="-20" width="40" height="40" fill="role:paper"/></mask>
        </defs>
        <g {cut}><circle r="60"/><circle cx="10" r="50"/></g>
        <circle id="anchor-origin" cx="0" cy="0" r="1"/>
    </svg>"##
    )
}

#[test]
fn painted_bounds_keep_only_paint_inside_clip_paths_and_masks() {
    let near_edge = || InstanceSpec::new("drawing", "drawing", [370.0, 150.0]);
    for (cut, warns) in [
        ("", true),
        (r#"clip-path="url(#pane)""#, false),
        (r#"style="clip-path:url(#pane)""#, false),
        (r#"mask="url(#veil)""#, false),
        (r#"clip-path="url(#empty)""#, false),
        (r#"clip-path="url(#hidden)""#, false),
        (r#"clip-path="url(#stand-in)""#, true),
        (r#"clip-path="url(#whole)""#, true),
        (r#"clip-path="url(#veil)""#, true),
        (r#"mask="url(#pane)""#, true),
    ] {
        assert_eq!(
            painted_warning(&clipped_disc(cut), near_edge()),
            warns,
            "{cut}"
        );
    }
}

#[test]
fn painted_bounds_pose_each_clip_with_the_part_it_is_drawn_in() {
    let drawing = |outer: &str, inner: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-20 -20 40 40">
            <clipPath id="pane"><rect x="-20" y="-20" width="40" height="40"/></clipPath>
            <g {outer}><g id="part-arm" {inner}><circle r="60"/></g></g>
            <circle id="anchor-origin" cx="0" cy="0" r="1"/>
        </svg>"#
        )
    };
    let moved = |by: f64| {
        InstanceSpec::new("drawing", "drawing", [200.0, 150.0]).part(
            "arm",
            svgoat::state::PartState {
                translate_x: by,
                ..Default::default()
            },
        )
    };
    let clip = r#"clip-path="url(#pane)""#;
    assert!(painted_warning(&drawing("", ""), moved(150.0)));
    assert!(!painted_warning(&drawing("", clip), moved(150.0)));
    assert!(painted_warning(&drawing("", clip), moved(190.0)));
    assert!(!painted_warning(&drawing(clip, ""), moved(190.0)));
}

#[test]
fn painted_bounds_ignore_unrendered_geometry() {
    for shape in [
        r#"<g display="none"><rect x="-100" width="10" height="10"/></g>"#,
        r#"<g visibility="hidden"><rect x="-100" width="10" height="10"/></g>"#,
        r#"<line x1="-100" x2="-90" y2="10"/>"#,
    ] {
        let drawing =
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">{shape}</svg>"#);
        assert!(
            !painted_warning(
                &drawing,
                InstanceSpec::new("drawing", "drawing", [20.0, 20.0])
            ),
            "{shape}"
        );
    }
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g visibility="hidden"><rect visibility="visible" x="-100" width="10" height="10"/></g></svg>"#;
    assert!(painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [20.0, 20.0])
    ));
}

#[test]
fn painted_bounds_include_miters_and_square_caps() {
    for (shape, expected) in [
        (r#"<polygon points="10,5 15,13.660254 5,13.660254"/>"#, true),
        (
            r#"<polygon points="10,5 15,13.660254 5,13.660254" stroke-linejoin="round"/>"#,
            false,
        ),
        (
            r#"<polygon points="10,5 15,13.660254 5,13.660254" stroke-linejoin="round" style="stroke-linejoin:miter"/>"#,
            true,
        ),
        (
            r#"<polygon points="10,5 15,13.660254 5,13.660254" stroke-miterlimit="1"/>"#,
            false,
        ),
        (r#"<path d="M10 5 L15 13.660254 L5 13.660254 Z"/>"#, true),
        (
            r#"<path d="M5 13.660254 Q7.5 9.330127 10 5 Q12.5 9.330127 15 13.660254"/>"#,
            true,
        ),
        (
            r#"<polygon points="10,5 15,13.660254 5,13.660254 10,5"/>"#,
            true,
        ),
        (
            r#"<g stroke-linejoin="round"><polygon points="10,5 15,13.660254 5,13.660254"/></g>"#,
            false,
        ),
        (
            r#"<g stroke-linejoin="round" style="stroke-linejoin:miter"><polygon points="10,5 15,13.660254 5,13.660254"/></g>"#,
            true,
        ),
        (
            r#"<g stroke-miterlimit="1"><polygon points="10,5 15,13.660254 5,13.660254"/></g>"#,
            false,
        ),
        (
            r#"<g stroke-miterlimit="1" style="stroke-miterlimit:4"><polygon points="10,5 15,13.660254 5,13.660254"/></g>"#,
            true,
        ),
        (
            r#"<path d="M10 5 L15 13.660254 L5 13.660254 L10 5 Z"/>"#,
            true,
        ),
        (
            r#"<path d="M5 20 L10 20 C10 20 10 20 10 20 L15 20"/>"#,
            false,
        ),
        (
            r#"<polyline points="5,13.660254 10,5 15,13.660254"/>"#,
            true,
        ),
        (r#"<polygon points="10,5 11,20 9,20"/>"#, false),
        (
            r#"<line x1="10" y1="5" x2="20" y2="15" stroke-linecap="square"/>"#,
            true,
        ),
        (
            r#"<line x1="10" y1="5" x2="20" y2="15" stroke-linecap="butt"/>"#,
            false,
        ),
        (
            r#"<line x1="10" y1="5" x2="20" y2="15" stroke-linecap="square" stroke-linejoin="round"/>"#,
            true,
        ),
        (
            r#"<g stroke-linecap="square"><line x1="10" y1="5" x2="20" y2="15"/></g>"#,
            true,
        ),
        (
            r#"<g stroke-linecap="square" style="stroke-linecap:butt"><line x1="10" y1="5" x2="20" y2="15"/></g>"#,
            false,
        ),
    ] {
        let drawing = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 30"><g fill="none" stroke="role:ink" stroke-width="8">{shape}</g><circle id="anchor-origin" cx="10" cy="5" r="1"/></svg>"#
        );
        assert_eq!(
            painted_warning(
                &drawing,
                InstanceSpec::new("drawing", "drawing", [200.0, 5.0])
            ),
            expected,
            "{shape}"
        );
    }
}

#[test]
fn painted_bounds_compensate_pixel_stroke_width() {
    fn line_widths(element: &svgoat::xml::Element) -> Vec<&str> {
        element
            .elements()
            .flat_map(line_widths)
            .chain((element.name == "line").then(|| element.get("stroke-width").unwrap()))
            .collect()
    }
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><line id="ink" x1="5" x2="15" stroke="role:ink" stroke-width="8px"/><circle id="anchor-origin" cx="10" cy="0" r="1"/></svg>"#;
    assert!(!painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [200.0, 5.0]).scale(4.0)
    ));
    let mut registry = registry();
    registry.register_asset("drawing", SvgAsset::parse(drawing).unwrap());
    let scene = SceneBuilder::new("ink", VIEW, Duration::from_secs(1), &registry, &theme())
        .instance_spec(InstanceSpec::new("drawing", "drawing", [200.0, 5.0]).scale(4.0))
        .build()
        .unwrap()
        .output;
    assert_eq!(line_widths(&scene.timeline().root), ["2"]);
}

#[test]
fn geometry_bounds_skip_markers_and_sample_curves() {
    use svgoat::geom::Affine;
    let asset = SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><marker><rect x="-100" width="10" height="10"/></marker><path d="M0 10 Q10 -10 20 10"/></svg>"#).unwrap();
    let bounds = svgoat::asset::bounds(&asset.render(), Affine::default()).unwrap();
    assert!(bounds.y.abs() < 1e-12);
    assert_eq!((bounds.x, bounds.width, bounds.height), (0.0, 20.0, 10.0));
}

#[test]
fn painted_bounds_compensate_join_and_cap_extents() {
    for (shape, height) in [
        (r#"<polygon points="10,5 15,13.660254 5,13.660254"/>"#, 9.0),
        (
            r#"<line x1="10" y1="5" x2="20" y2="15" stroke-linecap="square"/>"#,
            6.0,
        ),
    ] {
        for scale in [0.25, 4.0] {
            let drawing = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 30"><g fill="none" stroke="role:ink" stroke-width="8">{shape}</g><circle id="anchor-origin" cx="10" cy="5" r="1"/></svg>"#
            );
            assert!(!painted_warning(
                &drawing,
                InstanceSpec::new("drawing", "drawing", [200.0, height]).scale(scale)
            ));
            assert!(painted_warning(
                &drawing,
                InstanceSpec::new("drawing", "drawing", [200.0, height - 2.0]).scale(scale)
            ));
        }
    }
}

#[test]
fn painted_bounds_include_release_stumps() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g id="part-tip"><rect x="5" y="5" width="2" height="2"/></g><g id="stump-tip"><rect x="-100" width="10" height="10"/></g></svg>"#;
    assert!(painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [20.0, 20.0])
    ));
}

#[test]
fn painted_bounds_include_rotated_rectangle_miters() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect width="10" height="10" fill="none" stroke="role:ink" stroke-width="8"/><circle id="anchor-origin" cx="0" cy="0" r="1"/><circle id="anchor-pivot" cx="0" cy="0" r="1"/></svg>"#;
    assert!(painted_warning(
        drawing,
        InstanceSpec::new("drawing", "drawing", [200.0, 5.0]).pose(svgoat::state::PartState {
            rotate: 45.0,
            ..Default::default()
        })
    ));
}

#[test]
fn sequences_fade_on_mismatch_or_refuse() {
    let (registry, theme) = (registry(), theme());
    let first = SceneBuilder::new("a", VIEW, Duration::from_secs(3), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]))
        .step(
            "move",
            &["jar"],
            0.0,
            2.0,
            Params::new().with("to", [200.0, 250.0]),
        )
        .build()
        .unwrap()
        .output;
    let joined = SceneBuilder::new("b", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([200.0, 250.0]))
        .build()
        .unwrap()
        .output;
    let jumps = SceneBuilder::new("c", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([50.0, 250.0]))
        .build()
        .unwrap()
        .output;
    let (first, joined, jumps): (Arc<dyn Scene>, Arc<dyn Scene>, Arc<dyn Scene>) =
        (Arc::new(first), Arc::new(joined), Arc::new(jumps));

    let clean = SequenceBuilder::new("ok")
        .scene(first.clone())
        .scene(joined.clone())
        .deny_warnings()
        .build()
        .unwrap();
    assert_eq!(clean.diagnostics, []);
    assert_eq!(clean.output.offsets(), [0.0, 3.0]);

    let faded = SequenceBuilder::new("fade")
        .scene(joined.clone())
        .scene(jumps.clone())
        .build()
        .unwrap();
    assert_eq!(faded.diagnostics[0].code, DiagnosticCode::StateMismatch);
    assert_eq!(faded.output.duration(), Duration::from_millis(4500));

    let refused = SequenceBuilder::new("strict")
        .scene(joined)
        .scene(jumps)
        .on_mismatch(MismatchPolicy::Error)
        .build();
    let Err(BuildError::StateMismatch { differences, .. }) = refused else {
        panic!("expected a mismatch")
    };
    assert_eq!(differences[0].kind, DifferenceKind::Position);
}

#[test]
fn a_part_carried_in_empty_fills_again() {
    let (registry, theme) = (registry(), theme());
    let drained = SceneBuilder::new("drain", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]))
        .step("drain", &["jar"], 0.0, 2.0, Params::new().with("to", 0.0))
        .build()
        .unwrap()
        .output;
    let empty = drained.exit_state().instances["jar"].parts["liquid"];
    assert_eq!(empty.scale_y, 0.0);
    let refilled = SceneBuilder::new("refill", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]).part("liquid", empty))
        .step("fill", &["jar"], 1.0, 2.0, Params::new().with("to", 1.0))
        .build()
        .unwrap()
        .output;
    let level = |state: &svgoat::state::SceneState| {
        state.instances["jar"]
            .parts
            .get("liquid")
            .map_or(1.0, |liquid| liquid.scale_y)
    };
    assert_eq!(level(refilled.entry_state()), 0.0);
    assert_eq!(level(refilled.exit_state()), 1.0);
}

#[test]
fn declared_part_pose_continues_a_drained_scene() {
    let (registry, theme) = (registry(), theme());
    let drained = SceneBuilder::new("drain", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]))
        .step("drain", &["jar"], 0.0, 2.0, Params::new().with("to", 0.4))
        .build()
        .unwrap()
        .output;
    let pose = drained.exit_state().instances["jar"].parts["liquid"];
    let resumed = SceneBuilder::new("resume", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]).part("liquid", pose))
        .build()
        .unwrap()
        .output;
    assert_eq!(resumed.entry_state(), drained.exit_state());
    let (drained, resumed): (Arc<dyn Scene>, Arc<dyn Scene>) =
        (Arc::new(drained), Arc::new(resumed));
    SequenceBuilder::new("chain")
        .scene(drained)
        .scene(resumed)
        .on_mismatch(MismatchPolicy::Error)
        .deny_warnings()
        .build()
        .unwrap();

    let unknown = SceneBuilder::new("bad", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]).part("lid", pose))
        .build();
    assert!(matches!(unknown, Err(BuildError::UnknownPart { part, .. }) if part == "lid"));

    let posed = SceneBuilder::new("posed", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]).pose(svgoat::state::PartState {
            rotate: 30.0,
            opacity: 0.5,
            ..Default::default()
        }))
        .step("fade", &["jar"], 0.0, 1.0, Params::new().with("to", 0.0))
        .build()
        .unwrap()
        .output;
    let entry = &posed.entry_state().instances["jar"];
    assert_eq!(
        (entry.rotate, entry.opacity),
        (30.0, 1.0),
        "the fade states its starting opacity in place of the declared one"
    );
    assert_eq!(posed.exit_state().instances.get("jar"), None);
}

/// A jar scaled, turned, squashed, moved, faded, drained and closed, with three more jars beside it.
fn turned_jar_scene(registry: &svgoat::Registry, theme: &Theme) -> svgoat::StandardScene {
    let jar_named =
        |id: &str, at: [f64; 2]| InstanceSpec::new(id, "jar", at).slot("content", "fluid");
    SceneBuilder::new("a", VIEW, Duration::from_secs(2), registry, theme)
        .instance_spec(jar([100.0, 250.0]).scale(1.5).state("closed"))
        .instance_spec(jar_named("spare", [200.0, 250.0]))
        .instance_spec(jar_named("gone", [260.0, 250.0]))
        .instance_spec(jar_named("top", [320.0, 250.0]))
        .step(
            "tween",
            &["jar"],
            0.0,
            2.0,
            Params::new()
                .with("rotate", 30.0)
                .with("scale", [1.2, 0.8])
                .with("translate", [40.0, -10.0]),
        )
        .step(
            "fade",
            &["jar"],
            0.0,
            2.0,
            Params::new().with("from", 1.0).with("to", 0.6),
        )
        .step("drain", &["jar"], 0.0, 2.0, Params::new().with("to", 0.4))
        .step("fade", &["gone"], 0.0, 2.0, Params::new().with("to", 0.0))
        .build()
        .unwrap()
        .output
}

#[test]
fn continuation_starts_from_the_exit_state_with_its_cast_edits() {
    let (registry, theme) = (registry(), theme());
    let previous = turned_jar_scene(&registry, &theme);
    let next = SceneBuilder::new("b", VIEW, Duration::from_secs(2), &registry, &theme)
        .continues(&previous)
        .remove("top")
        .instance_spec(InstanceSpec::new("spare", "jar", [210.0, 240.0]))
        .instance_spec(InstanceSpec::new("extra", "jar", [60.0, 250.0]))
        .build()
        .unwrap()
        .output;
    let ids: Vec<&str> = next
        .spec()
        .instances
        .iter()
        .map(|instance| instance.id.as_str())
        .collect();
    assert_eq!(ids, ["jar", "spare", "extra"]);
    let differences = previous.exit_state().diff(next.entry_state(), 1e-6);
    let summary: Vec<(&str, DifferenceKind)> = differences
        .iter()
        .map(|difference| (difference.instance.as_str(), difference.kind))
        .collect();
    assert_eq!(
        summary,
        [
            ("spare", DifferenceKind::Position),
            ("spare", DifferenceKind::Slots),
            ("top", DifferenceKind::Disappears),
            ("extra", DifferenceKind::Appears),
        ]
    );
    let (before, after) = (
        &previous.exit_state().instances["jar"],
        &next.entry_state().instances["jar"],
    );
    assert_eq!(after.state.as_deref(), Some("closed"));
    for (was, is) in [
        (before.bounds.x, after.bounds.x),
        (before.bounds.y, after.bounds.y),
        (before.bounds.width, after.bounds.width),
        (before.bounds.height, after.bounds.height),
    ] {
        assert!((was - is).abs() < 1e-9, "{before:?} {after:?}");
    }

    let again = SceneBuilder::new("c", VIEW, Duration::from_secs(2), &registry, &theme)
        .continues(&next)
        .build()
        .unwrap()
        .output;
    assert_eq!(next.exit_state().diff(again.entry_state(), 1e-6), []);
    let rebuilt = SceneBuilder::from_spec(next.spec().clone(), &registry, &theme)
        .continues(&previous)
        .build()
        .unwrap()
        .output;
    assert_eq!(rebuilt.entry_state(), next.entry_state());
}

#[test]
fn continuation_preserves_a_draw_only_part_pose() {
    let (registry, theme) = (registry(), theme());
    let previous = SceneBuilder::new("a", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]).part(
            "liquid",
            svgoat::state::PartState {
                draw: 0.0,
                ..Default::default()
            },
        ))
        .build()
        .unwrap()
        .output;
    let next = SceneBuilder::new("b", VIEW, Duration::from_secs(2), &registry, &theme)
        .continues(&previous)
        .build()
        .unwrap()
        .output;
    assert_eq!(
        previous.timeline().tracks["jar--part-liquid"]
            .pose_at(2.0)
            .draw,
        0.0
    );
    assert_eq!(
        next.timeline().tracks["jar--part-liquid"].pose_at(0.0).draw,
        0.0
    );
    assert_eq!(previous.exit_state().diff(next.entry_state(), 1e-6), []);
}

#[test]
fn join_comparison_reports_a_draw_only_part_difference() {
    let (registry, theme) = (registry(), theme());
    let previous = SceneBuilder::new("a", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]).part(
            "liquid",
            svgoat::state::PartState {
                draw: 0.0,
                ..Default::default()
            },
        ))
        .build()
        .unwrap()
        .output;
    let next = SceneBuilder::new("b", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]))
        .build()
        .unwrap()
        .output;
    let differences = previous.exit_state().diff(next.entry_state(), 1e-6);
    assert_eq!(differences.len(), 1);
    assert_eq!(differences[0].instance, "jar");
    assert_eq!(differences[0].kind, DifferenceKind::Part);
}

#[cfg(feature = "render")]
#[test]
fn continuation_first_frame_matches_the_previous_last_frame() {
    let (registry, theme) = (registry(), theme());
    let previous = turned_jar_scene(&registry, &theme);
    let next = SceneBuilder::new("b", VIEW, Duration::from_secs(2), &registry, &theme)
        .continues(&previous)
        .build()
        .unwrap()
        .output;
    let difference = svgoat::render::Renderer::new()
        .seam_difference(&previous, &next, 400)
        .unwrap();
    assert!(difference < 1e-8, "{difference}");
}

#[test]
fn continuation_needs_its_predecessor_and_removes_only_inherited_instances() {
    let (registry, theme) = (registry(), theme());
    let previous = turned_jar_scene(&registry, &theme);
    let mut spec = SceneBuilder::new("b", VIEW, Duration::from_secs(1), &registry, &theme)
        .continues(&previous)
        .build()
        .unwrap()
        .output
        .spec()
        .clone();
    assert_eq!(spec.continues.as_deref(), Some("a"));
    let orphan = SceneBuilder::from_spec(spec.clone(), &registry, &theme).build();
    assert!(matches!(
        orphan,
        Err(BuildError::MissingPredecessor { scene, continues }) if scene == "b" && continues == "a"
    ));
    spec.remove.push("gone".to_owned());
    let invisible = SceneBuilder::from_spec(spec, &registry, &theme)
        .continues(&previous)
        .build();
    assert!(matches!(
        invisible,
        Err(BuildError::UnknownRemoval { scene, id }) if scene == "b" && id == "gone"
    ));
    let standalone = SceneBuilder::new("d", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(jar([100.0, 250.0]))
        .remove("jar")
        .build();
    assert!(matches!(
        standalone,
        Err(BuildError::UnknownRemoval { id, .. }) if id == "jar"
    ));
}

#[test]
fn cuts_join_any_scenes_without_comparing_or_fading() {
    let (registry, theme) = (registry(), theme());
    let scene = |id: &str, at: [f64; 2]| -> Arc<dyn Scene> {
        Arc::new(
            SceneBuilder::new(id, VIEW, Duration::from_secs(2), &registry, &theme)
                .instance_spec(jar(at))
                .build()
                .unwrap()
                .output,
        )
    };
    let (first, second, third) = (
        scene("a", [100.0, 250.0]),
        scene("b", [300.0, 250.0]),
        scene("c", [300.0, 250.0]),
    );
    let built = SequenceBuilder::new("cut")
        .scene(first)
        .cut(second)
        .scene(third)
        .on_mismatch(MismatchPolicy::Error)
        .deny_warnings()
        .build()
        .unwrap();
    assert_eq!(built.diagnostics, []);
    assert_eq!(built.output.joins(), [Join::Cut, Join::Matched]);
    assert_eq!(built.output.duration(), Duration::from_secs(6));
    let tracks = &built.output.timeline().tracks;
    assert_eq!(tracks["s0"].pose_at(1.99).opacity, 1.0);
    assert_eq!(tracks["s0"].pose_at(2.01).opacity, 0.0);
    assert_eq!(tracks["s1"].pose_at(1.99).opacity, 0.0);
    assert_eq!(tracks["s1"].pose_at(2.01).opacity, 1.0);
}

#[test]
fn placeholder_displays_and_indicators_take_part_in_joins() {
    let (registry, theme) = (registry(), theme());
    let fast = Values::new().with("set.speed", Value::Number(1200.0));
    let slow = Values::new().with("set.speed", Value::Number(900.0));
    let readout = |id: &str, values: &Values| -> Arc<dyn Scene> {
        let scene = SceneBuilder::new(id, VIEW, Duration::from_secs(2), &registry, &theme)
            .values(values)
            .instance_spec(jar([100.0, 250.0]))
            .placeholder(PlaceholderSpec {
                key: "set.speed".into(),
                unit: " rpm".into(),
                display: DisplayStyle::Lcd,
                instance: None,
                anchor: None,
                at: Some([300.0, 40.0]),
                scale: 1.0,
            })
            .build()
            .unwrap()
            .output;
        Arc::new(scene)
    };
    let plain: Arc<dyn Scene> = Arc::new(
        SceneBuilder::new("plain", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(jar([100.0, 250.0]))
            .build()
            .unwrap()
            .output,
    );
    let chilled: Arc<dyn Scene> = Arc::new(
        SceneBuilder::new("chilled", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(jar([100.0, 250.0]))
            .step("cold", &["jar"], 0.0, 2.0, Params::new().with("fade", 0.0))
            .build()
            .unwrap()
            .output,
    );
    let differences = |first: &Arc<dyn Scene>, second: &Arc<dyn Scene>| {
        let refused = SequenceBuilder::new("strict")
            .scene(Arc::clone(first))
            .scene(Arc::clone(second))
            .on_mismatch(MismatchPolicy::Error)
            .build();
        let Err(BuildError::StateMismatch { differences, .. }) = refused else {
            panic!("{} → {} should not join", first.id(), second.id())
        };
        differences
            .into_iter()
            .map(|difference| (difference.instance, difference.kind))
            .collect::<Vec<_>>()
    };

    let display = "placeholder:set.speed:1".to_owned();
    assert_eq!(
        differences(&readout("a", &fast), &plain),
        [(display.clone(), DifferenceKind::Disappears)]
    );
    assert_eq!(
        differences(&readout("a", &fast), &readout("b", &slow)),
        [(display, DifferenceKind::Overlay)]
    );
    let appearing: Vec<_> = differences(&plain, &chilled)
        .into_iter()
        .map(|(name, kind)| (kind, name))
        .collect();
    assert_eq!(
        appearing,
        (4..=6)
            .map(|index| (DifferenceKind::Appears, format!("cold:jar:{index}")))
            .collect::<Vec<_>>(),
        "the falling flakes appear while the poster flakes stay out of the animation"
    );
    assert!(
        differences(&chilled, &chilled)
            .iter()
            .all(|(_, kind)| *kind == DifferenceKind::Overlay),
        "drifting snowflakes end elsewhere than they start"
    );
    SequenceBuilder::new("held")
        .scene(readout("a", &fast))
        .scene(readout("b", &fast))
        .on_mismatch(MismatchPolicy::Error)
        .deny_warnings()
        .build()
        .unwrap();
}

/// Holds its target skewed by `skew` degrees, with a jar drawn on it in state `lid`.
struct Tag;

impl Animation for Tag {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "skew",
                ParamKind::Number,
                Some(ParamValue::Number(0.0)),
                "Held skew.",
            ),
            ParamSpec::new(
                "lid",
                ParamKind::Text,
                Some("open".into()),
                "Overlay state.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let skew = context.number("skew", 0.0);
        let lid = context.text("lid", "open");
        let (start, end) = (context.start(), context.end());
        context.change(
            TargetPath::Root(0),
            Prop::SkewX,
            vec![Key::new(start, skew), Key::new(end, skew)],
        );
        context.overlay(
            Overlay::asset("jar", Point::new(50.0, 0.0))
                .on(0)
                .in_state(lid),
        );
        Ok(())
    }
}

#[test]
fn skew_overlay_drawing_and_drawing_order_take_part_in_joins() {
    let mut registry = registry();
    registry.register_animation("tag", Tag);
    let theme = theme();
    let tagged = |id: &str, skew: f64, lid: &str| -> Arc<dyn Scene> {
        let params = Params::new().with("skew", skew).with("lid", lid);
        Arc::new(
            SceneBuilder::new(id, VIEW, Duration::from_secs(2), &registry, &theme)
                .instance_spec(jar([100.0, 250.0]))
                .step("tag", &["jar"], 0.0, 2.0, params)
                .build()
                .unwrap()
                .output,
        )
    };
    let stacked = |id: &str, bottom: (&str, f64), top: (&str, f64)| -> Arc<dyn Scene> {
        let mut builder = SceneBuilder::new(id, VIEW, Duration::from_secs(2), &registry, &theme);
        for (name, x) in [bottom, top] {
            builder = builder.instance_spec(InstanceSpec::new(name, "jar", [x, 250.0]));
        }
        Arc::new(builder.build().unwrap().output)
    };
    let join = |first: Arc<dyn Scene>, second: Arc<dyn Scene>| match SequenceBuilder::new("strict")
        .scene(first)
        .scene(second)
        .on_mismatch(MismatchPolicy::Error)
        .deny_warnings()
        .build()
    {
        Ok(_) => Vec::new(),
        Err(BuildError::StateMismatch { differences, .. }) => differences
            .into_iter()
            .map(|difference| (difference.instance, difference.kind))
            .collect(),
        Err(other) => panic!("{other}"),
    };

    assert_eq!(join(tagged("a", 0.0, "open"), tagged("b", 0.0, "open")), []);
    assert_eq!(
        join(tagged("a", 0.0, "open"), tagged("b", 12.0, "open")),
        [("jar".to_owned(), DifferenceKind::Transform)]
    );
    assert_eq!(
        join(tagged("a", 0.0, "open"), tagged("b", 0.0, "closed")),
        [("tag:jar:1".to_owned(), DifferenceKind::Overlay)]
    );
    assert_eq!(
        join(
            stacked("a", ("left", 100.0), ("right", 120.0)),
            stacked("b", ("right", 120.0), ("left", 100.0))
        ),
        [("left".to_owned(), DifferenceKind::Order)]
    );
    assert_eq!(
        join(
            stacked("a", ("left", 100.0), ("right", 300.0)),
            stacked("b", ("right", 300.0), ("left", 100.0))
        ),
        []
    );
}

/// Every element id, class token and keyframe name of a rendered SVG, plus the `url(#…)` targets it references.
fn names_and_references(svg: &str) -> (BTreeMap<String, usize>, Vec<String>) {
    let document = roxmltree::Document::parse(svg).unwrap();
    let mut names = BTreeMap::new();
    let mut references = Vec::new();
    for node in document.descendants() {
        if let Some(id) = node.attribute("id") {
            *names.entry(id.to_owned()).or_default() += 1;
        }
        for class in node.attribute("class").unwrap_or("").split_whitespace() {
            *names.entry(class.to_owned()).or_default() += 1;
        }
        for attribute in node.attributes() {
            let mut value = attribute.value();
            while let Some(start) = value.find("url(#") {
                let target = &value[start + 5..];
                let end = target.find(')').unwrap();
                references.push(target[..end].to_owned());
                value = &target[end..];
            }
        }
        if node.has_tag_name(("http://www.w3.org/2000/svg", "style")) {
            let css = node.text().unwrap_or("");
            for chunk in css.split("@keyframes ").skip(1) {
                let name = chunk.split('{').next().unwrap();
                *names.entry(name.to_owned()).or_default() += 1;
            }
        }
    }
    (names, references)
}

#[test]
fn renders_on_one_page_share_no_ids_classes_or_keyframes() {
    let (registry, theme) = (registry(), theme());
    let build = |identifier: &str| {
        SceneBuilder::new(identifier, VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(jar([100.0, 250.0]))
            .step(
                "move",
                &["jar"],
                0.0,
                2.0,
                Params::new().with("to", [300.0, 250.0]),
            )
            .build()
            .unwrap()
            .output
    };
    let (first, second) = (build("first"), build("second"));
    let renders = [
        first.render(&RenderCtx::default()).into_string(),
        first
            .render(&RenderCtx {
                prefix: "playlist-".into(),
                ..RenderCtx::default()
            })
            .into_string(),
        second.render(&RenderCtx::default()).into_string(),
    ];
    let mut seen = BTreeMap::<String, usize>::new();
    for svg in &renders {
        let (names, references) = names_and_references(svg);
        assert!(names.keys().any(|name| name.contains("jar")), "{svg}");
        for target in references {
            assert!(names.contains_key(&target), "`{target}` dangles in {svg}");
        }
        for name in names.into_keys() {
            *seen.entry(name).or_default() += 1;
        }
    }
    let shared: Vec<_> = seen.iter().filter(|(_, count)| **count > 1).collect();
    assert!(shared.is_empty(), "{shared:?}");
}

#[test]
fn role_paints_follow_page_variables_over_theme_fallbacks() {
    let mut registry = svgoat::Registry::empty();
    registry.register_asset(
        "swatch",
        SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="role:fluid" stroke="role:ink/35" style="stroke-width:2;fill-opacity:0.5"/><circle r="2" style="fill:role:paper"/></svg>"#)
            .unwrap(),
    );
    let theme = theme();
    let svg = SceneBuilder::new("swatch", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("chip", "swatch", [50.0, 50.0])
        .build()
        .unwrap()
        .output
        .render(&RenderCtx::default())
        .into_string();
    for expected in [
        r##"fill="#56B4E9""##,
        "fill:var(--svgoat-fluid, #56B4E9);stroke:color-mix(in srgb-linear, var(--svgoat-ink, #1A1A1A) 35%, var(--svgoat-paper, #FFFFFF));fill-opacity:0.5",
        "fill:#FFFFFF;fill:var(--svgoat-paper, #FFFFFF)",
    ] {
        assert!(svg.contains(expected), "{expected} missing from {svg}");
    }
}

#[test]
fn scene_builders_reject_unsafe_render_identifiers() {
    let (registry, theme) = (registry(), theme());
    for identifier in [
        "",
        "intro.v2",
        "intro v2",
        "first<&",
        "1intro",
        "Intro",
        "intro--v2",
        "intro-",
    ] {
        assert!(
            matches!(
                SceneBuilder::new(identifier, VIEW, Duration::from_secs(1), &registry, &theme).build(),
                Err(BuildError::InvalidSceneId(rejected)) if rejected == identifier
            ),
            "{identifier:?}"
        );
    }
}

#[test]
fn sequence_builders_reject_unsafe_render_identifiers() {
    let (registry, theme) = (registry(), theme());
    let scene = Arc::new(
        SceneBuilder::new("intro-v2", VIEW, Duration::from_secs(1), &registry, &theme)
            .build()
            .unwrap()
            .output,
    );
    for identifier in [
        "",
        "intro.v2",
        "intro v2",
        "first<&",
        "1intro",
        "Intro",
        "intro--v2",
        "intro-",
    ] {
        assert!(
            matches!(
                SequenceBuilder::new(identifier).scene(scene.clone()).build(),
                Err(BuildError::InvalidSceneId(rejected)) if rejected == identifier
            ),
            "{identifier:?}"
        );
    }
}

#[test]
fn hyphenated_scene_and_instance_names_remain_distinct() {
    let (registry, theme) = (registry(), theme());
    let mut seen = BTreeMap::new();
    for (scene, instance) in [("s1", "pour-jar"), ("s1-pour", "jar")] {
        let svg = SceneBuilder::new(scene, VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(
                InstanceSpec::new(instance, "jar", [100.0, 250.0]).slot("content", "fluid"),
            )
            .step(
                "move",
                &[instance],
                0.0,
                2.0,
                Params::new().with("to", [300.0, 250.0]),
            )
            .build()
            .unwrap()
            .output
            .render(&RenderCtx::default())
            .into_string();
        let (names, references) = names_and_references(&svg);
        for target in references {
            assert!(names.contains_key(&target));
        }
        for name in names.into_keys() {
            assert!(seen.insert(name.clone(), scene).is_none(), "{name}");
        }
    }
}

#[test]
fn asset_style_paints_override_presentation_paints() {
    let mut registry = svgoat::Registry::empty();
    registry.register_asset(
        "swatch",
        SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="role:ink" style="fill:role:paper"/></svg>"#).unwrap(),
    );
    let theme = theme();
    let svg = SceneBuilder::new("swatch", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("chip", "swatch", [50.0, 50.0])
        .build()
        .unwrap()
        .output
        .render(&RenderCtx::default())
        .into_string();
    let document = roxmltree::Document::parse(&svg).unwrap();
    let rectangle = document
        .descendants()
        .find(|node| node.has_tag_name("rect") && node.attribute("fill").is_some())
        .unwrap();
    assert_eq!(
        rectangle.attribute("style"),
        Some("fill:var(--svgoat-ink, #1A1A1A);fill:#FFFFFF;fill:var(--svgoat-paper, #FFFFFF)")
    );
}

/// The `@keyframes` body driving the element with `id`, found through its animation class.
fn keyframes_of(svg: &str, id: &str) -> String {
    let document = roxmltree::Document::parse(svg).unwrap();
    let element = document
        .descendants()
        .find(|node| node.attribute("id") == Some(id))
        .unwrap_or_else(|| panic!("no `{id}` in {svg}"));
    let class = element
        .attribute("class")
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap();
    let css = document
        .descendants()
        .find(|node| node.has_tag_name(("http://www.w3.org/2000/svg", "style")))
        .and_then(|node| node.text())
        .unwrap();
    let names = css
        .split(&format!(".{class}{{animation-name:"))
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    names
        .split(',')
        .map(|name| {
            let body = css.split(&format!("@keyframes {name}{{")).nth(1).unwrap();
            body[..=body.find("}}").unwrap()].to_owned()
        })
        .collect()
}

fn travelling(identifier: &str, back: bool, seam: Option<(f64, f64)>) -> svgoat::StandardScene {
    let (registry, theme) = (registry(), theme());
    let mut builder = SceneBuilder::new(
        identifier,
        VIEW,
        Duration::from_secs(if back { 4 } else { 2 }),
        &registry,
        &theme,
    )
    .instance_spec(jar([100.0, 250.0]))
    .step(
        "move",
        &["jar"],
        0.0,
        1.0,
        Params::new().with("to", [300.0, 250.0]),
    );
    if back {
        builder = builder.step(
            "move",
            &["jar"],
            1.0,
            2.0,
            Params::new().with("to", [100.0, 250.0]),
        );
    }
    if let Some((hold, fade)) = seam {
        builder = builder.seam(Duration::from_secs_f64(hold), Duration::from_secs_f64(fade));
    }
    builder.build().unwrap().output
}

#[test]
fn infinite_renders_hold_the_last_frame_then_fade_through_the_loop() {
    let seamed = travelling("looped", false, Some((1.0, 0.5)));
    let plain = travelling("looped", false, None);
    let svg = seamed.render(&RenderCtx::default()).into_string();
    assert!(svg.contains("animation-duration:4s"), "{svg}");
    let fade = keyframes_of(&svg, "svgoat-looped--scene--seam");
    for expected in [
        "0%{opacity:0}",
        "12.5%{opacity:1}",
        "87.5%{opacity:1}",
        "100%{opacity:0}",
    ] {
        assert!(fade.contains(expected), "{expected} missing from {fade}");
    }
    let transforms = keyframe_transforms(&svg, "svgoat-looped--jar");
    let at = |percent: &str| {
        transforms
            .iter()
            .find(|(time, _)| time == percent)
            .unwrap_or_else(|| panic!("no {percent}% in {transforms:?}"))
            .1
            .as_str()
    };
    assert_eq!(at("0"), at("12.5"), "the jar waits for the fade in");
    assert_ne!(
        at("12.5"),
        at("37.5"),
        "the jar moves for the scene's second"
    );
    assert_eq!(at("37.5"), at("100"), "the jar holds its last pose");
    let document = roxmltree::Document::parse(&svg).unwrap();
    let poster = |id: &str| {
        document
            .descendants()
            .find(|node| node.attribute("id") == Some(id))
            .unwrap()
    };
    assert_eq!(
        poster("svgoat-looped--scene--seam").attribute("opacity"),
        None,
        "the still frame shows the scene"
    );
    let plain_svg = plain.render(&RenderCtx::default()).into_string();
    let plain_document = roxmltree::Document::parse(&plain_svg).unwrap();
    assert_eq!(
        poster("svgoat-looped--jar").attribute("transform"),
        plain_document
            .descendants()
            .find(|node| node.attribute("id") == Some("svgoat-looped--jar"))
            .unwrap()
            .attribute("transform"),
        "the still frame is the scene's last frame"
    );
    let once = RenderCtx {
        repeat: svgoat::Repeat::Once,
        ..RenderCtx::default()
    };
    assert_eq!(seamed.render(&once), plain.render(&once));
    let held = travelling("held", false, Some((1.0, 0.0)))
        .render(&RenderCtx::default())
        .into_string();
    assert!(held.contains("animation-duration:3s"), "{held}");
    assert!(
        !held.contains("scene--seam"),
        "a seam without fade only holds, so nothing names it: {held}"
    );
}

#[test]
fn scenes_that_end_where_they_start_loop_without_a_seam() {
    let mut specification = travelling("round", true, None).spec().clone();
    let mut described = serde_json::to_value(&specification).unwrap();
    described["seam"] = serde_json::json!({ "hold": 1.0, "fade": 0.5 });
    specification = serde_json::from_value(described).unwrap();
    let (registry, theme) = (registry(), theme());
    let seamed = SceneBuilder::from_spec(specification, &registry, &theme)
        .build()
        .unwrap()
        .output;
    assert_eq!(
        seamed.render(&RenderCtx::default()),
        travelling("round", true, None).render(&RenderCtx::default())
    );
}

#[test]
fn relative_round_trips_loop_without_a_seam() {
    let (registry, theme) = (registry(), theme());
    let builder = SceneBuilder::new("round", VIEW, Duration::from_secs(3), &registry, &theme)
        .instance_spec(jar([100.4, 250.0]))
        .step(
            "move",
            &["jar"],
            0.0,
            1.0,
            Params::new().with("by", [33.3, 0.0]),
        )
        .step(
            "move",
            &["jar"],
            1.0,
            2.0,
            Params::new().with("by", [-33.3, 0.0]),
        );
    let plain = builder.build().unwrap().output;
    let seamed = SceneBuilder::from_spec(plain.spec().clone(), &registry, &theme)
        .seam(Duration::from_secs(1), Duration::from_millis(500))
        .build()
        .unwrap()
        .output;
    assert!(seamed.seam().is_none());
    assert_eq!(
        seamed.render(&RenderCtx::default()),
        plain.render(&RenderCtx::default())
    );
}

const LID_AT_ROOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
  <rect x="2" y="30" width="36" height="28" fill="role:ink"/>
  <g id="part-lid"><rect id="cover" x="2" y="10" width="36" height="20" fill="role:paper"/><circle id="anchor-hinge" cx="38" cy="10" r="1"/></g>
  <circle id="anchor-origin" cx="20" cy="30" r="1"/>
  <circle id="anchor-pivot-lid" cx="20" cy="30" r="1"/>
  <circle id="anchor-axis-lid" cx="30" cy="40" r="1"/>
</svg>"#;

const LID_IN_GROUP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" transform="translate(0 30)">
  <rect x="2" y="0" width="36" height="28" fill="role:ink"/>
  <g transform="rotate(30)"><g id="part-lid" transform="skewX(20) scale(2 1)"><g transform="scale(0.5 1) skewX(-20) rotate(-30) translate(0 -30)"><rect id="cover" x="2" y="10" width="36" height="20" fill="role:paper"/><circle id="anchor-hinge" cx="38" cy="10" r="1"/></g></g></g>
  <circle id="anchor-origin" cx="20" cy="0" r="1"/>
  <circle id="anchor-pivot-lid" cx="20" cy="0" r="1"/>
  <circle id="anchor-axis-lid" cx="30" cy="10" r="1"/>
</svg>"#;

const RIDER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
  <rect width="10" height="10" fill="role:ink"/>
  <circle id="anchor-origin" cx="5" cy="5" r="1"/>
</svg>"#;

/// Transform from `element`'s parent units to the units of the first element `target` accepts,
/// searched inside the descendant with id `within` when given.
fn transform_to(
    element: &svgoat::xml::Element,
    within: Option<&str>,
    target: &dyn Fn(&svgoat::xml::Element) -> bool,
) -> Option<svgoat::geom::Affine> {
    let transform = element
        .get("transform")
        .and_then(svgoat::geom::Affine::parse)
        .unwrap_or_default();
    let within = within.filter(|id| element.id() != Some(*id));
    if within.is_none() && target(element) {
        return Some(transform);
    }
    element
        .elements()
        .find_map(|child| transform_to(child, within, target).map(|inner| transform.then(&inner)))
}

/// Whether `element` is the `cover` rect of a lid.
fn is_cover(element: &svgoat::xml::Element) -> bool {
    element.name == "rect" && element.get("height") == Some("20")
}

/// Asserts what `target` accepts inside the element with id `in_group` is drawn where it is drawn
/// inside `at_root` moved by `shift`, to the hundredth of a unit the four-decimal output allows
/// across the corners of a 40 by 60 box.
fn assert_shifted(
    frame: &svgoat::xml::Element,
    (at_root, in_group): (&str, &str),
    target: &dyn Fn(&svgoat::xml::Element) -> bool,
    shift: svgoat::geom::Affine,
) {
    let expected = shift.then(&transform_to(frame, Some(at_root), target).unwrap());
    let actual = transform_to(frame, Some(in_group), target).unwrap();
    for (x, y) in [(0.0, 0.0), (40.0, 0.0), (0.0, 60.0), (40.0, 60.0)] {
        let (expected, actual) = (
            expected.apply(Point::new(x, y)),
            actual.apply(Point::new(x, y)),
        );
        assert!(
            (expected.x - actual.x).hypot(expected.y - actual.y) < 0.01,
            "`{in_group}` draws ({x}, {y}) at {actual:?}, `{at_root}` shifted at {expected:?}"
        );
    }
}

/// What the class rule of the element with `id` sets its transform to.
fn transform_rule(svg: &str, id: &str) -> String {
    let document = roxmltree::Document::parse(svg).unwrap();
    let class = document
        .descendants()
        .find(|node| node.attribute("id") == Some(id))
        .and_then(|node| node.attribute("class"))
        .and_then(|class| class.split_whitespace().last())
        .unwrap();
    let start = format!(".{class}{{transform:");
    let rule = &svg[svg.find(&start).unwrap() + start.len()..];
    rule[..rule.find('}').unwrap()].to_owned()
}

/// Percentage and transform, in SVG attribute syntax, of each keyframe driving the element with
/// `id`, every part its transform rule reads taken at that keyframe.
fn keyframe_transforms(svg: &str, id: &str) -> Vec<(String, String)> {
    let mut parts: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for frame in keyframes_of(svg, id).split('}') {
        let Some((percent, declarations)) = frame.split_once('{') else {
            continue;
        };
        let (property, value) = declarations
            .split(';')
            .next()
            .and_then(|declaration| declaration.split_once(':'))
            .unwrap();
        parts
            .entry(property.to_owned())
            .or_default()
            .push((percent.trim_end_matches('%').to_owned(), value.to_owned()));
    }
    let rule = transform_rule(svg, id);
    let read: Vec<&str> = parts
        .keys()
        .map(String::as_str)
        .filter(|property| rule.contains(&format!("var({property})")))
        .collect();
    parts[read[0]]
        .iter()
        .map(|(percent, _)| {
            let transform = read.iter().fold(rule.clone(), |transform, property| {
                let value = &parts[*property]
                    .iter()
                    .find(|(at, _)| at == percent)
                    .unwrap_or_else(|| panic!("{property} has no {percent}%"))
                    .1;
                transform.replace(&format!("var({property})"), value)
            });
            let transform = transform.replace("px", "").replace("deg", "");
            (percent.clone(), transform)
        })
        .collect()
}

#[test]
fn parts_under_transformed_groups_pose_and_carry_in_asset_units() {
    let theme = theme();
    let mut registry = svgoat::Registry::standard();
    registry.register_asset("plain", SvgAsset::parse(LID_AT_ROOT).unwrap());
    registry.register_asset("grouped", SvgAsset::parse(LID_IN_GROUP).unwrap());
    registry.register_asset("rider", SvgAsset::parse(RIDER).unwrap());
    let pose = || {
        Params::new()
            .with("part", "lid")
            .with("rotate", 30.0)
            .with("scale", [1.0, 0.5])
            .with("translate", [5.0, -3.0])
    };
    let scene = SceneBuilder::new("lids", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("plain", "plain", [100.0, 150.0])
        .instance("grouped", "grouped", [250.0, 150.0])
        .instance_spec(InstanceSpec::new("rider-a", "rider", [0.0, 0.0]).attach("plain", "hinge"))
        .instance_spec(InstanceSpec::new("rider-b", "rider", [0.0, 0.0]).attach("grouped", "hinge"))
        .step("tween", &["plain"], 0.0, 1.0, pose())
        .step("tween", &["grouped"], 0.0, 1.0, pose())
        .build()
        .unwrap()
        .output;
    let shift = svgoat::geom::Affine::translate(150.0, 0.0);
    let unprefixed = RenderCtx {
        prefix: String::new(),
        ..RenderCtx::default()
    };
    for time in [0.0, 0.5, 1.0] {
        let frame = svgoat::compile::frame_element(scene.timeline(), time, &unprefixed);
        assert_shifted(&frame, ("plain", "grouped"), &is_cover, shift);
        assert_shifted(&frame, ("rider-a", "rider-b"), &|_| true, shift);
    }

    let svg = scene.render(&RenderCtx::default()).into_string();
    let at_root = keyframe_transforms(&svg, "svgoat-lids--plain--part-lid");
    let in_group = keyframe_transforms(&svg, "svgoat-lids--grouped--part-lid");
    assert_eq!(at_root.len(), in_group.len());
    let mut animated = svgoat::xml::Element::parse(&svg).unwrap();
    for ((_, at_root), (_, in_group)) in at_root.into_iter().zip(in_group) {
        for (id, transform) in [
            ("svgoat-lids--plain--part-lid", at_root),
            ("svgoat-lids--grouped--part-lid", in_group),
        ] {
            animated.find_mut(id).unwrap().set("transform", transform);
        }
        assert_shifted(
            &animated,
            ("svgoat-lids--plain", "svgoat-lids--grouped"),
            &is_cover,
            shift,
        );
    }
}

#[test]
fn faded_in_scene_stays_opaque_until_matched_join() {
    let (registry, theme) = (registry(), theme());
    let at = |id: &str, position: f64| -> Arc<dyn Scene> {
        Arc::new(
            SceneBuilder::new(id, VIEW, Duration::from_secs(2), &registry, &theme)
                .instance_spec(jar([position, 250.0]))
                .build()
                .unwrap()
                .output,
        )
    };
    let sequence = SequenceBuilder::new("fade-then-join")
        .scene(at("a", 200.0))
        .scene(at("b", 50.0))
        .scene(at("c", 50.0))
        .build()
        .unwrap()
        .output;
    assert!(matches!(sequence.joins(), [Join::Fade(_), Join::Matched]));
    for time in [2.6, 3.0, 3.5, 4.0, 4.4] {
        assert_eq!(sequence.timeline().tracks["s1"].pose_at(time).opacity, 1.0);
    }
    let faded = SequenceBuilder::new("fade-then-fade")
        .scene(at("a", 200.0))
        .scene(at("b", 50.0))
        .scene(at("c", 200.0))
        .build()
        .unwrap()
        .output;
    let easing = svgoat::Fade::default().easing;
    assert_eq!(
        faded.timeline().tracks["s1"].channels[0].keys,
        [
            Key::new(2.0, 0.0).eased(easing.clone()),
            Key::new(2.5, 1.0),
            Key::new(4.5, 1.0).eased(easing),
            Key::new(5.0, 0.0),
        ]
    );
}
