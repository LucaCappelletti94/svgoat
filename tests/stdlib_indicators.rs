//! Indicator composition contracts.

use core::time::Duration;
use std::collections::BTreeMap;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::xml::Element;
use svgoat::{
    Binding, Params, Rect, Registry, RenderCtx, Scene, SceneBuilder, SvgAsset, Theme, Value, Values,
};

const NAMES: [&str; 9] = [
    "cold", "hot", "shaking", "spinning", "vacuum", "drying", "timer", "done", "hazard",
];
const BOX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="10 20 40 60"><rect x="10" y="20" width="40" height="60" fill="none" stroke="role:ink"/></svg>"#;
const CUSTOM: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><text x="6" y="6" fill="role:ink">custom {label}</text><g id="part-hand"><path d="M6 6V1" stroke="role:ink"/></g><circle id="anchor-origin" cx="6" cy="6" r="1"/><circle id="anchor-pivot-hand" cx="6" cy="6" r="1"/></svg>"#;

fn theme() -> Theme {
    Theme::new(ThemeSpec {
        min_delta_e: 0.0,
        roles: BTreeMap::from([
            (
                "ink".into(),
                Role {
                    color: "#1A1A1A".parse().unwrap(),
                    pattern: None,
                },
            ),
            (
                "paper".into(),
                Role {
                    color: "#FFFFFF".parse().unwrap(),
                    pattern: None,
                },
            ),
        ]),
    })
    .unwrap()
}

fn build(
    name: &str,
    params: Params,
    values: &Values,
) -> svgoat::diagnostic::Built<svgoat::scene::StandardScene> {
    let mut registry = Registry::standard();
    registry.register_asset("box", SvgAsset::parse(BOX).unwrap());
    registry.register_asset("custom", SvgAsset::parse(CUSTOM).unwrap());
    SceneBuilder::new(
        "indicator",
        Rect::new(0.0, 0.0, 240.0, 200.0),
        Duration::from_secs(5),
        &registry,
        &theme(),
    )
    .instance("subject", "box", [110.0, 130.0])
    .values(values)
    .step(name, &["subject"], 1.0, 4.0, params)
    .build()
    .unwrap()
}

fn overlays(scene: &impl Scene) -> Vec<&str> {
    scene
        .timeline()
        .tracks
        .keys()
        .filter(|name| name.starts_with("subject--ov"))
        .map(String::as_str)
        .collect()
}

#[test]
fn indicators_only_show_during_the_step() {
    for name in NAMES {
        for fade in [0.0, 0.15] {
            let built = build(name, Params::new().with("fade", fade), &Values::new());
            assert!(
                built.diagnostics.is_empty(),
                "{name}: {:?}",
                built.diagnostics
            );
            let identifiers = overlays(&built.output);
            assert!(!identifiers.is_empty(), "{name}");
            for time in [0.0, 1.0, 2.5, 4.0, 5.0] {
                let svg =
                    svgoat::compile::frame(built.output.timeline(), time, &RenderCtx::default());
                let root = Element::parse(svg.as_str()).unwrap();
                for identifier in &identifiers {
                    let opacity = root
                        .find(&format!("svgoat-{identifier}"))
                        .unwrap()
                        .get("opacity")
                        .unwrap_or("1")
                        .parse::<f64>()
                        .unwrap();
                    let inside = (1.0..=4.0).contains(&time);
                    let boundary =
                        (time - 1.0).abs() < f64::EPSILON || (time - 4.0).abs() < f64::EPSILON;
                    if inside && (fade < f64::EPSILON || !boundary) {
                        assert!(opacity > 0.0, "{name} at {time} with fade {fade}");
                    } else {
                        assert!(
                            opacity.abs() < f64::EPSILON,
                            "{name} at {time} with fade {fade}"
                        );
                    }
                }
            }
            assert_eq!(built.output.entry_state(), built.output.exit_state());
        }
    }
}

#[test]
fn intensity_resolves_bound_values_and_warns_when_missing() {
    let params = Params::new().with(
        "intensity",
        Binding {
            placeholder: "strength".into(),
            from: Some([0.0, 100.0]),
            to: Some([1.0, 4.0]),
        },
    );
    let low = build(
        "cold",
        params.clone(),
        &Values::new().with("strength", Value::Number(0.0)),
    );
    let high = build(
        "cold",
        params.clone(),
        &Values::new().with("strength", Value::Number(100.0)),
    );
    assert!(overlays(&high.output).len() > overlays(&low.output).len());
    for name in NAMES {
        let missing = build(name, params.clone(), &Values::new());
        assert!(
            missing
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("strength")),
            "{name}"
        );
    }
}

#[test]
fn drawings_are_swappable_and_timer_labels_are_substituted() {
    for name in NAMES {
        let built = build(
            name,
            Params::new()
                .with("asset", "custom")
                .with("label", "{minutes} min"),
            &Values::new()
                .with("minutes", Value::Number(3.0))
                .with("label", Value::Text("cue".into())),
        );
        assert!(
            built.diagnostics.is_empty(),
            "{name}: {:?}",
            built.diagnostics
        );
        let svg = svgoat::compile::frame(built.output.timeline(), 2.0, &RenderCtx::default());
        assert!(svg.as_str().contains("custom"), "{name}");
        if name == "timer" {
            assert!(svg.as_str().contains("3 min"));
        }
    }
}

#[test]
fn timer_rotates_only_its_hand_about_the_hand_pivot() {
    let built = build("timer", Params::new(), &Values::new());
    let timeline = built.output.timeline();
    let hand = timeline
        .tracks
        .values()
        .find(|track| {
            track
                .channels
                .iter()
                .any(|channel| channel.prop == svgoat::timeline::Prop::Rotate)
        })
        .unwrap();
    assert!((hand.pose_at(1.0).rotate).abs() < f64::EPSILON);
    assert!((hand.pose_at(2.5).rotate - 180.0).abs() < f64::EPSILON);
    assert!((hand.pose_at(4.0).rotate - 360.0).abs() < f64::EPSILON);
    assert_eq!(hand.pivot, svgoat::Point::new(72.0, 46.0));
    let frame = svgoat::compile::frame(timeline, 2.5, &RenderCtx::default());
    assert!(frame.as_str().contains("rotate(180)"));
    assert_eq!(
        timeline
            .tracks
            .values()
            .filter(|track| track.pose_at(2.5).rotate.abs() > f64::EPSILON)
            .count(),
        1
    );
}

#[test]
fn intensity_controls_motion_and_is_bounded() {
    for (name, property, expected) in [
        ("spinning", svgoat::timeline::Prop::Rotate, 2880.0),
        ("hot", svgoat::timeline::Prop::TranslateY, -26.0),
        ("drying", svgoat::timeline::Prop::TranslateY, -26.0),
    ] {
        let built = build(name, Params::new().with("intensity", 100.0), &Values::new());
        let track = &built.output.timeline().tracks["subject--ov0"];
        let pose = track.pose_at(4.0);
        let actual = match property {
            svgoat::timeline::Prop::Rotate => pose.rotate,
            _ => pose.translate_y,
        };
        assert!((actual - expected).abs() < 1e-8, "{name} {actual}");
    }
    for name in ["cold", "hot", "drying"] {
        let built = build(name, Params::new().with("intensity", -1.0), &Values::new());
        assert!(overlays(&built.output).is_empty(), "{name}");
    }
}

#[test]
fn vacuum_arrows_move_inward_and_return() {
    let built = build(
        "vacuum",
        Params::new().with("intensity", 2.0),
        &Values::new(),
    );
    for (index, horizontal, vertical, rotation) in [
        (0, -12.0, 0.0, 180.0),
        (1, 0.0, -12.0, 270.0),
        (2, 12.0, 0.0, 360.0),
        (3, 0.0, 12.0, 450.0),
    ] {
        let track = &built.output.timeline().tracks[&format!("subject--ov{index}")];
        let pose = track.pose_at(1.9);
        assert!((pose.translate_x - horizontal).abs() < 1e-8);
        assert!((pose.translate_y - vertical).abs() < 1e-8);
        assert!((pose.rotate - rotation).abs() < 1e-8);
        let rest = track.pose_at(4.0);
        assert!(rest.translate_x.abs() < 1e-8);
        assert!(rest.translate_y.abs() < 1e-8);
    }
}

#[test]
fn timer_accepts_a_face_without_a_hand() {
    let built = build("timer", Params::new().with("asset", "box"), &Values::new());
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    assert_eq!(overlays(&built.output), ["subject--ov0"]);
    let face = &built.output.timeline().tracks["subject--ov0"];
    assert!((face.pose_at(2.5).opacity - 1.0).abs() < 1e-8);
    assert!(face.pose_at(2.5).rotate.abs() < 1e-8);
    let drawing = built.output.timeline().root.find("subject--ov0").unwrap();
    assert!(
        drawing
            .elements()
            .any(|element| element.get("transform").is_some())
    );
}

#[test]
fn unknown_indicator_drawing_reports_its_name() {
    let mut registry = Registry::standard();
    registry.register_asset("box", SvgAsset::parse(BOX).unwrap());
    for name in NAMES {
        let error = SceneBuilder::new(
            "unknown",
            Rect::new(0.0, 0.0, 240.0, 200.0),
            Duration::from_secs(5),
            &registry,
            &theme(),
        )
        .instance("subject", "box", [110.0, 130.0])
        .step(
            name,
            &["subject"],
            1.0,
            4.0,
            Params::new().with("asset", "missing-drawing"),
        )
        .build()
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unknown indicator asset `missing-drawing`"),
            "{error}"
        );
    }
}

#[test]
fn timer_colors_face_and_hand_slots_and_preserves_definitions() {
    let mut registry = Registry::standard();
    registry.register_asset("box", SvgAsset::parse(BOX).unwrap());
    registry.register_asset(
        "slotted-clock",
        SvgAsset::parse(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12">
<defs><linearGradient id="shade"><stop stop-color="#1A1A1A"/></linearGradient></defs>
<circle cx="6" cy="6" r="5" fill="slot:face"/>
<g id="part-hand"><path d="M6 6V1" stroke="slot:hand"/></g>
<circle id="anchor-origin" cx="6" cy="6" r="1"/>
<circle id="anchor-pivot-hand" cx="6" cy="6" r="1"/>
</svg>"##,
        )
        .unwrap(),
    );
    let built = SceneBuilder::new(
        "clock",
        Rect::new(0.0, 0.0, 240.0, 200.0),
        Duration::from_secs(5),
        &registry,
        &theme(),
    )
    .instance("subject", "box", [110.0, 130.0])
    .step(
        "timer",
        &["subject"],
        1.0,
        4.0,
        Params::new()
            .with("asset", "slotted-clock")
            .with("role", "paper"),
    )
    .build()
    .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    let frame = svgoat::compile::frame(built.output.timeline(), 2.5, &RenderCtx::default());
    let root = Element::parse(frame.as_str()).unwrap();
    let face = root.find("svgoat-subject--ov0").unwrap();
    let hand = root.find("svgoat-subject--ov1").unwrap();
    let mut face_colored = false;
    let mut hand_colored = false;
    face.walk(&mut |element| {
        face_colored |= element.name == "circle" && element.get("fill") == Some("#FFFFFF");
    });
    hand.walk(&mut |element| {
        hand_colored |= element.name == "path" && element.get("stroke") == Some("#FFFFFF");
    });
    assert!(face_colored);
    assert!(hand_colored);
    assert!(hand.find("svgoat-subject--ov1-shade").is_some());
    assert!(
        (built.output.timeline().tracks["subject--ov1"]
            .pose_at(2.5)
            .rotate
            - 180.0)
            .abs()
            < 1e-8
    );
}
