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
                        .find(identifier)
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
