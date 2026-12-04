//! Consumer-visible motion outcomes on synthetic assets.

use std::collections::BTreeMap;
use std::time::Duration;
use svgoat::scene::StandardScene;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{BuildError, Params, Rect, Registry, Scene, SceneBuilder, SvgAsset, Theme};

const SUBJECT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" data-default-state="open">
<rect x="3" y="10" width="34" height="48" fill="none" stroke="role:ink"/>
<g id="part-liquid"><rect x="5" y="20" width="30" height="36" fill="role:ink/25"/></g>
<g id="part-powder"><rect x="5" y="51" width="30" height="5" fill="role:ink/60"/></g>
<g id="part-solid"><rect x="12" y="39" width="16" height="12" fill="role:ink"/></g>
<g id="part-rotor"><path d="M10 30H30M20 20V40" stroke="role:ink"/></g>
<g id="part-cap"><rect x="2" y="5" width="36" height="5" fill="role:ink"/></g>
<g id="state-open"/><g id="state-capped"/><g id="state-coded"/><g id="state-dried"/><g id="state-viewfinder"/>
<circle id="anchor-mouth" cx="20" cy="10" r="1"/><circle id="anchor-label" cx="20" cy="30" r="1"/>
<circle id="anchor-pivot-liquid" cx="20" cy="56" r="1"/>
</svg>"#;

fn setup() -> (Registry, Theme) {
    let mut registry = Registry::standard();
    for name in ["tube", "phone", "rotor", "qr-label"] {
        registry.register_asset(name, SvgAsset::parse(SUBJECT).unwrap());
    }
    let roles = [("ink", "#202020"), ("paper", "#FFFFFF")]
        .into_iter()
        .map(|(name, color)| {
            (
                name.to_owned(),
                Role {
                    color: color.parse().unwrap(),
                    pattern: None,
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    (
        registry,
        Theme::new(ThemeSpec {
            min_delta_e: 0.0,
            roles,
        })
        .unwrap(),
    )
}

fn scenario(motion: &str, params: Params) -> StandardScene {
    let (registry, theme) = setup();
    let targets = if matches!(motion, "pour" | "dispense") {
        vec!["subject", "destination"]
    } else {
        vec!["subject"]
    };
    let built = SceneBuilder::new(
        "motion",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance(
        "subject",
        if motion == "snap" { "phone" } else { "tube" },
        [120.0, 130.0],
    )
    .instance("destination", "tube", [220.0, 210.0])
    .step(motion, &targets, 0.5, 3.5, params)
    .build()
    .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    for track in built.output.timeline().tracks.values() {
        for channel in &track.channels {
            if channel.step.is_some() {
                assert!(
                    channel
                        .keys
                        .iter()
                        .all(|key| (0.5..=3.5).contains(&key.time))
                );
            }
        }
    }
    built.output
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
}

#[test]
fn settle_returns_powder_to_rest() {
    let scene = scenario("settle", Params::new());
    let track = &scene.timeline().tracks["subject--part-powder"];
    assert!(track.is_animated());
    assert!(track.pose_at(4.0).is_identity_transform());
}

#[test]
fn shake_returns_root_and_contents_to_rest() {
    let scene = scenario("shake", Params::new().with("contents", "liquid"));
    assert!(scene.timeline().tracks["subject"].is_animated());
    assert!(
        scene.timeline().tracks["subject"]
            .pose_at(4.0)
            .is_identity_transform()
    );
    let contents = &scene.timeline().tracks["subject--part-liquid"];
    assert!(contents.pose_at(1.0).opacity < 1.0);
    assert!(contents.pose_at(4.0).is_identity_transform());
}

#[test]
fn spin_finishes_requested_turns() {
    let scene = scenario("spin", Params::new().with("turns", 3.0));
    near(
        scene.timeline().tracks["subject--part-rotor"]
            .pose_at(4.0)
            .rotate,
        1080.0,
    );
}

#[test]
fn separate_replaces_mixture_with_visible_layers() {
    let scene = scenario("separate", Params::new());
    near(
        scene.timeline().tracks["subject--part-liquid"]
            .pose_at(4.0)
            .opacity,
        0.0,
    );
    assert_eq!(
        scene
            .timeline()
            .tracks
            .iter()
            .filter(|(name, track)| name.starts_with("subject--ov")
                && track.pose_at(4.0).opacity > 0.99)
            .count(),
        2
    );
}

#[test]
fn pour_transfers_level_and_restores_source() {
    let scene = scenario("pour", Params::new().with("from", 0.2).with("to", 0.8));
    near(
        scene.exit_state().instances["destination"].parts["liquid"].scale_y,
        0.8,
    );
    assert!(
        scene.timeline().tracks["subject"]
            .pose_at(4.0)
            .is_identity_transform()
    );
    assert!(
        scene.timeline().tracks["subject--part-liquid"]
            .pose_at(4.0)
            .scale_y
            < 1.0
    );
}

#[test]
fn dispense_draws_requested_drops_and_raises_level() {
    let scene = scenario("dispense", Params::new().with("drops", 4.0).with("to", 0.7));
    near(
        scene.exit_state().instances["destination"].parts["liquid"].scale_y,
        0.7,
    );
    assert_eq!(
        scene
            .timeline()
            .tracks
            .keys()
            .filter(|name| name.starts_with("ov"))
            .count(),
        4
    );
}

#[test]
fn fill_scales_liquid_about_bottom() {
    let scene = scenario("fill", Params::new().with("to", 0.75));
    near(
        scene.exit_state().instances["subject"].parts["liquid"].scale_y,
        0.75,
    );
    near(
        scene.timeline().tracks["subject--part-liquid"].pivot.y,
        56.0,
    );
}

#[test]
fn drain_empties_liquid() {
    let scene = scenario("drain", Params::new());
    near(
        scene.exit_state().instances["subject"].parts["liquid"].scale_y,
        0.0,
    );
}

#[test]
fn fragment_replaces_solid_with_powder() {
    let scene = scenario("fragment", Params::new());
    near(
        scene.timeline().tracks["subject--part-solid"]
            .pose_at(4.0)
            .opacity,
        0.0,
    );
    near(
        scene.timeline().tracks["subject--part-powder"]
            .pose_at(4.0)
            .opacity,
        1.0,
    );
}

#[test]
fn wither_shrinks_solid_and_selects_dried() {
    let scene = scenario("wither", Params::new());
    near(
        scene.exit_state().instances["subject"].parts["solid"].scale_x,
        0.85,
    );
    assert_eq!(
        scene.exit_state().instances["subject"].state.as_deref(),
        Some("dried")
    );
}

#[test]
fn pulse_restores_scale_and_hides_outline() {
    let scene = scenario("pulse", Params::new());
    assert!(scene.timeline().tracks["subject"].pose_at(2.0).scale_x > 1.0);
    assert!(
        scene.timeline().tracks["subject"]
            .pose_at(4.0)
            .is_identity_transform()
    );
    near(
        scene.timeline().tracks["subject--ov0"].pose_at(4.0).opacity,
        0.0,
    );
}

#[test]
fn scan_selects_coded_and_shows_check() {
    let scene = scenario("scan", Params::new());
    assert_eq!(
        scene.exit_state().instances["subject"].state.as_deref(),
        Some("coded")
    );
    assert!(
        scene.timeline().tracks.iter().any(
            |(name, track)| name.starts_with("subject--ov") && track.pose_at(3.0).opacity > 0.0
        )
    );
}

#[test]
fn snap_flashes_and_sends_thumbnail() {
    let scene = scenario("snap", Params::new());
    assert!(
        scene
            .timeline()
            .tracks
            .iter()
            .any(|(name, track)| name.starts_with("ov")
                && track.pose_at(3.0).translate_x.abs() > 1.0)
    );
    assert!(
        scene
            .timeline()
            .tracks
            .iter()
            .filter(|(name, _)| name.contains("ov"))
            .all(|(_, track)| track.pose_at(4.0).opacity < 0.01)
    );
}

#[test]
fn cap_on_selects_capped() {
    let scene = scenario("cap-on", Params::new());
    assert_eq!(
        scene.exit_state().instances["subject"].state.as_deref(),
        Some("capped")
    );
    assert!(
        scene.timeline().tracks["subject--part-cap"]
            .pose_at(4.0)
            .is_identity_transform()
    );
}

#[test]
fn cap_off_selects_open_and_lifts_cap() {
    let scene = scenario("cap-off", Params::new());
    assert_eq!(
        scene.exit_state().instances["subject"].state.as_deref(),
        Some("open")
    );
    assert!(
        scene.timeline().tracks["subject--part-cap"]
            .pose_at(4.0)
            .translate_y
            < 0.0
    );
}

#[test]
fn required_parts_fail_before_applying() {
    let (registry, theme) = setup();
    for motion in ["settle", "spin", "fill", "drain", "shake"] {
        let result = SceneBuilder::new(
            "missing",
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
        .instance("subject", "tube", [120.0, 130.0])
        .step(
            motion,
            &["subject"],
            0.0,
            1.0,
            Params::new().with("part", "absent"),
        )
        .build();
        assert!(
            matches!(result, Err(BuildError::MissingPart { kind: "part", .. })),
            "{motion}"
        );
    }
}

#[test]
fn fixed_part_requirements_reject_empty_assets() {
    let (mut registry, theme) = setup();
    registry.register_asset("empty", SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect width="20" height="20" fill="role:ink"/></svg>"#).unwrap());
    for motion in ["separate", "fragment", "wither", "cap-on", "cap-off"] {
        let result = SceneBuilder::new(
            "missing",
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
        .instance("subject", "empty", [120.0, 130.0])
        .step(motion, &["subject"], 0.0, 1.0, Params::new())
        .build();
        assert!(
            matches!(result, Err(BuildError::MissingPart { kind: "part", .. })),
            "{motion}"
        );
    }
}

#[test]
fn wither_without_dried_state_crossfades_solid_copy() {
    let (mut registry, theme) = setup();
    registry.register_asset(
        "plain",
        SvgAsset::parse(&SUBJECT.replace("<g id=\"state-dried\"/>", "")).unwrap(),
    );
    let built = SceneBuilder::new(
        "plain",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance("subject", "plain", [120.0, 130.0])
    .step("wither", &["subject"], 0.0, 1.0, Params::new())
    .build()
    .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    near(
        built.output.timeline().tracks["subject--part-solid"]
            .pose_at(1.0)
            .opacity,
        0.45,
    );
    near(
        built.output.timeline().tracks["subject--ov0"]
            .pose_at(1.0)
            .opacity,
        0.55,
    );
    let overlay = built.output.timeline().root.find("subject--ov0").unwrap();
    assert!(overlay.find("subject--ov0-part-solid").is_some());
    assert!(overlay.find("subject--ov0-part-liquid").is_none());
}

#[test]
fn separate_resolves_target_slots_for_layers() {
    let (registry, theme) = setup();
    let built = SceneBuilder::new(
        "slots",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(
        svgoat::InstanceSpec::new("subject", "tube", [120.0, 130.0]).slot("bottom", "ink"),
    )
    .step(
        "separate",
        &["subject"],
        0.0,
        1.0,
        Params::new().with("pellet", "slot:bottom"),
    )
    .build()
    .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    let overlay = built.output.timeline().root.find("subject--ov0").unwrap();
    assert_eq!(
        overlay.elements().next().unwrap().get("fill"),
        Some("#202020")
    );
}
