//! Consumer-visible motion outcomes on synthetic assets.

use std::collections::BTreeMap;
use std::time::Duration;
use svgoat::scene::StandardScene;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::Pose;
use svgoat::{
    BuildError, Built, DiagnosticCode, InstanceSpec, Params, Rect, Registry, Scene, SceneBuilder,
    SvgAsset, Theme, stdlib::timed::SLICE_CUT,
};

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
    for motion in ["separate", "fragment", "wither"] {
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

/// Builds a motion against an asset variant.
fn variant(
    motion: &str,
    params: Params,
    source: &str,
    targets: &[&str],
) -> Result<svgoat::diagnostic::Built<StandardScene>, BuildError> {
    let (mut registry, theme) = setup();
    registry.register_asset("variant", SvgAsset::parse(source).unwrap());
    SceneBuilder::new(
        "variant",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance("subject", "variant", [120.0, 130.0])
    .instance("destination", "variant", [20.0, 210.0])
    .step(motion, targets, 0.5, 3.5, params)
    .build()
}

#[test]
fn move_combines_linear_travel_with_lift_and_directional_slosh() {
    let scene = scenario(
        "move",
        Params::new()
            .with("by", [60.0, 30.0])
            .with("lift", 20.0)
            .with("easing", "linear"),
    );
    let root = &scene.timeline().tracks["subject"];
    near(root.pose_at(2.0).translate_x, 30.0);
    near(root.pose_at(2.0).translate_y, -5.0);
    near(root.pose_at(3.5).translate_x, 60.0);
    near(root.pose_at(3.5).translate_y, 30.0);
    let liquid = &scene.timeline().tracks["subject--part-liquid"];
    near(liquid.pose_at(1.1).skew_x, -14.0);
    near(liquid.pose_at(2.9).skew_x, 12.6);
    near(liquid.pose_at(3.5).skew_x, 0.0);
}

#[test]
fn absolute_move_overrides_offset_and_can_disable_slosh() {
    let scene = scenario(
        "move",
        Params::new()
            .with("to", [150.0, 170.0])
            .with("by", [900.0, 900.0])
            .with("slosh", false),
    );
    let pose = scene.timeline().tracks["subject"].pose_at(4.0);
    near(pose.translate_x, 30.0);
    near(pose.translate_y, 40.0);
    assert!(
        scene
            .timeline()
            .tracks
            .get("subject--part-liquid")
            .is_none_or(|track| track.pose_at(1.1).is_identity_transform())
    );
}

#[test]
fn slosh_reverses_direction_and_targets_the_selected_part() {
    for (direction, tilt) in [("left", 10.0), ("right", -10.0)] {
        let scene = scenario(
            "slosh",
            Params::new()
                .with("part", "powder")
                .with("direction", direction)
                .with("intensity", 10.0),
        );
        let track = &scene.timeline().tracks["subject--part-powder"];
        near(track.pose_at(1.1).skew_x, tilt);
        near(track.pose_at(2.9).skew_x, -tilt * 0.9);
        near(track.pose_at(4.0).skew_x, 0.0);
    }
}

#[test]
fn fade_clamps_opacity_and_applies_to_every_target() {
    let built = variant(
        "fade",
        Params::new()
            .with("from", -2.0)
            .with("to", 3.0)
            .with("easing", "linear"),
        SUBJECT,
        &["subject", "destination"],
    )
    .unwrap();
    for name in ["subject", "destination"] {
        let track = &built.output.timeline().tracks[name];
        near(track.pose_at(0.0).opacity, 0.0);
        near(track.pose_at(2.0).opacity, 0.5);
        near(track.pose_at(4.0).opacity, 1.0);
    }
    let scene = scenario("fade", Params::new().with("to", 0.0));
    near(scene.timeline().tracks["subject"].pose_at(0.0).opacity, 1.0);
    near(scene.timeline().tracks["subject"].pose_at(4.0).opacity, 0.0);
}

#[test]
fn an_instance_faded_out_shows_again_when_faded_in() {
    let scene = packet(&[
        (
            "fade",
            0.5,
            1.0,
            Params::new().with("from", 1.0).with("to", 0.0),
        ),
        (
            "fade",
            2.0,
            2.5,
            Params::new().with("from", 0.0).with("to", 1.0),
        ),
    ])
    .unwrap();
    let track = &scene.timeline().tracks["packet"];
    for (time, opacity) in [(0.25, 1.0), (1.5, 0.0), (2.0, 0.0), (3.0, 1.0)] {
        near(track.pose_at(time).opacity, opacity);
    }
}

#[test]
fn cross_fade_exchanges_visibility() {
    let built = variant(
        "cross-fade",
        Params::new().with("easing", "linear"),
        SUBJECT,
        &["subject", "destination"],
    )
    .unwrap();
    for (time, outgoing, incoming) in [(0.0, 1.0, 0.0), (1.25, 0.75, 0.25), (4.0, 0.0, 1.0)] {
        near(
            built.output.timeline().tracks["subject"]
                .pose_at(time)
                .opacity,
            outgoing,
        );
        near(
            built.output.timeline().tracks["destination"]
                .pose_at(time)
                .opacity,
            incoming,
        );
    }
}

#[test]
fn set_state_updates_every_target() {
    let built = variant(
        "set-state",
        Params::new().with("to", "capped"),
        SUBJECT,
        &["subject", "destination"],
    )
    .unwrap();
    for name in ["subject", "destination"] {
        assert_eq!(
            built.output.entry_state().instances[name].state.as_deref(),
            Some("open")
        );
        assert_eq!(
            built.output.exit_state().instances[name].state.as_deref(),
            Some("capped")
        );
    }
}

#[test]
fn invalid_motion_parameters_report_the_cause() {
    for (motion, params, message) in [
        ("move", Params::new(), "needs `to` or `by`"),
        (
            "move",
            Params::new().with("by", [1.0, 0.0]).with("easing", "bogus"),
            "bogus",
        ),
        ("fade", Params::new().with("easing", "bogus"), "bogus"),
        (
            "slosh",
            Params::new().with("direction", "up"),
            "direction must be left or right",
        ),
        ("slosh", Params::new().with("part", "absent"), "absent"),
        ("set-state", Params::new(), "needs `to`"),
        ("set-state", Params::new().with("to", "absent"), "absent"),
        (
            "snap",
            Params::new().with("corner", "center"),
            "unknown thumbnail corner",
        ),
    ] {
        let error = variant(motion, params, SUBJECT, &["subject"]).unwrap_err();
        assert!(error.to_string().contains(message), "{motion} {error}");
    }
    for motion in ["move", "slosh", "cross-fade", "pour", "dispense"] {
        assert!(
            matches!(
                variant(motion, Params::new(), SUBJECT, &[]),
                Err(BuildError::TargetCount { .. })
            ),
            "{motion}"
        );
    }
}

#[test]
fn process_rejects_nonfinite_parameters() {
    for (motion, parameter) in [
        ("settle", "amplitude"),
        ("shake", "frequency"),
        ("shake", "amplitude"),
        ("spin", "turns"),
        ("fill", "from"),
        ("drain", "to"),
        ("pour", "to"),
        ("dispense", "drops"),
    ] {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let targets = if matches!(motion, "pour" | "dispense") {
                vec!["subject", "destination"]
            } else {
                vec!["subject"]
            };
            let error = variant(
                motion,
                Params::new().with(parameter, value),
                SUBJECT,
                &targets,
            )
            .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("`{parameter}` must be finite")),
                "{error}"
            );
        }
    }
}

#[test]
fn shake_selected_part_warns_for_missing_optional_contents() {
    let built = variant(
        "shake",
        Params::new()
            .with("part", "solid")
            .with("contents", "absent")
            .with("frequency", 1.0)
            .with("amplitude", 6.0),
        SUBJECT,
        &["subject"],
    )
    .unwrap();
    assert!(built.diagnostics.iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("optional contents part `absent` is absent")
    }));
    near(
        built.output.timeline().tracks["subject--part-solid"]
            .pose_at(1.75)
            .translate_x,
        6.0,
    );
    let scene = scenario(
        "shake",
        Params::new().with("contents", "").with("frequency", 0.0),
    );
    near(
        scene.timeline().tracks["subject"].pose_at(2.0).translate_x,
        0.0,
    );
}

#[test]
fn pour_tilts_toward_left_destination_and_warns_without_liquid() {
    let source = SUBJECT.replace("part-liquid", "part-water");
    let built = variant("pour", Params::new(), &source, &["subject", "destination"]).unwrap();
    assert!(built.diagnostics.iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("destination has no liquid part")
    }));
    near(
        built.output.timeline().tracks["subject"]
            .pose_at(2.0)
            .rotate,
        -55.0,
    );
    near(
        built.output.timeline().tracks["ov0"].pose_at(2.0).opacity,
        1.0,
    );
    let source = SUBJECT.replace("anchor-mouth", "anchor-other");
    for motion in ["pour", "dispense"] {
        assert!(matches!(
            variant(motion, Params::new(), &source, &["subject", "destination"]),
            Err(BuildError::MissingPart { kind: "anchor", .. })
        ));
    }
}

#[test]
fn fragments_remain_as_grains_without_powder_part() {
    let source = SUBJECT.replace("part-powder", "part-dust");
    let built = variant("fragment", Params::new(), &source, &["subject"]).unwrap();
    let grains = built
        .output
        .timeline()
        .tracks
        .iter()
        .filter(|(name, _)| name.starts_with("subject--ov"));
    assert_eq!(grains.clone().count(), 12);
    for (_, track) in grains {
        let pose = track.pose_at(4.0);
        near(pose.opacity, 1.0);
        near(pose.scale_x, 0.15);
        near(pose.scale_y, 0.15);
        assert!(pose.translate_y > 0.0);
    }
}

#[test]
fn snap_sends_thumbnail_to_each_corner() {
    for (corner, horizontal, vertical) in [
        ("top-left", 16.0, 16.0),
        ("top-right", 384.0, 16.0),
        ("bottom-left", 16.0, 284.0),
        ("bottom-right", 384.0, 284.0),
    ] {
        let scene = scenario("snap", Params::new().with("corner", corner));
        let pose = scene.timeline().tracks["ov2"].pose_at(3.2);
        near(pose.translate_x, horizontal - 120.0);
        near(pose.translate_y, vertical - 130.0);
        assert!(pose.opacity > 0.0);
    }
}

#[test]
fn scan_without_label_warns_and_preserves_state() {
    let source = SUBJECT
        .replace("anchor-label", "anchor-other")
        .replace("state-coded", "state-other");
    let built = variant("scan", Params::new(), &source, &["subject"]).unwrap();
    assert!(built.diagnostics.iter().any(|diagnostic| {
        diagnostic
            .message
            .ends_with("target has no label anchor and no coded state")
    }));
    assert_eq!(built.output.entry_state(), built.output.exit_state());
}

#[test]
fn scan_draws_its_check_without_bundled_indicator_assets() {
    let (_, theme) = setup();
    let mut registry = Registry::empty();
    svgoat::stdlib::process::register(&mut registry);
    registry.register_asset(
        "sample-code",
        SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" data-default-state="coded"><rect width="40" height="60" fill="role:ink"/><g id="state-blank"/><g id="state-coded"/></svg>"#).unwrap(),
    );
    let built = SceneBuilder::new(
        "scan",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::new("subject", "sample-code", [120.0, 130.0]).state("blank"))
    .step("scan", &["subject"], 0.5, 3.5, Params::new())
    .build()
    .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    assert_eq!(
        built.output.exit_state().instances["subject"]
            .state
            .as_deref(),
        Some("coded")
    );
    near(
        built.output.timeline().tracks["subject--ov0"]
            .pose_at(2.45)
            .translate_y,
        20.0,
    );
    near(
        built.output.timeline().tracks["subject--ov1"]
            .pose_at(3.0)
            .opacity,
        1.0,
    );
    let drawing = built.output.timeline().root.find("subject--ov1").unwrap();
    assert_eq!(
        drawing.elements().next().unwrap().get("d"),
        Some("M10 30 l7 6 l13 -12")
    );
}

#[test]
fn scan_sweeps_each_standard_code_label_across_its_width() {
    let (_, theme) = setup();
    let registry = Registry::standard();
    for (name, width) in [
        ("qr-label", 18.0),
        ("barcode-label", 26.0),
        ("data-matrix-label", 18.0),
    ] {
        let built = SceneBuilder::new(
            "scan",
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Duration::from_secs(4),
            &registry,
            &theme,
        )
        .instance_spec(InstanceSpec::new("subject", name, [120.0, 130.0]).state("blank"))
        .step("scan", &["subject"], 0.5, 3.5, Params::new())
        .build()
        .unwrap();
        assert!(
            built.diagnostics.is_empty(),
            "{name} {:?}",
            built.diagnostics
        );
        assert_eq!(
            built.output.exit_state().instances["subject"]
                .state
                .as_deref(),
            Some("coded"),
            "{name}"
        );
        let beam = built.output.timeline().root.find("subject--ov0").unwrap();
        let line = beam.elements().next().unwrap();
        let coordinate = |attribute: &str| line.get(attribute).unwrap().parse::<f64>().unwrap();
        near(coordinate("x1"), 1.0);
        near(coordinate("x2"), width - 1.0);
        near(coordinate("y1"), 4.5);
        near(
            built.output.timeline().tracks["subject--ov0"]
                .pose_at(2.45)
                .translate_y,
            9.0,
        );
    }
}

#[test]
fn scan_on_a_container_label_anchor_leaves_a_stateless_container_as_it_was() {
    let (_, theme) = setup();
    let registry = Registry::standard();
    let built = SceneBuilder::new(
        "scan",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("subject", "tube", [120.0, 130.0])
            .slot("liquid", "paper")
            .slot("powder", "paper")
            .slot("solid", "paper"),
    )
    .step("scan", &["subject"], 0.5, 3.5, Params::new())
    .build()
    .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    assert_eq!(built.output.entry_state(), built.output.exit_state());
    let beam = built.output.timeline().root.find("subject--ov0").unwrap();
    let line = beam.elements().next().unwrap();
    let coordinate = |attribute: &str| line.get(attribute).unwrap().parse::<f64>().unwrap();
    near(coordinate("x1"), 7.5);
    near(coordinate("x2"), 22.5);
    near(coordinate("y1"), 43.5);
}

const PACKET: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<rect x="0" y="20" width="40" height="20" fill="role:paper" stroke="role:ink"/>
<g id="part-flap"><path d="M0 20L20 0L40 20Z" fill="role:paper" stroke="role:ink"/></g>
<g id="part-tick"><path d="M10 30L18 36L30 24" fill="none" stroke="role:ink"/></g>
<circle id="anchor-pivot-flap" cx="0" cy="20" r="1"/><circle id="anchor-axis-flap" cx="20" cy="40" r="1"/>
</svg>"#;

fn packet(steps: &[(&str, f64, f64, Params)]) -> Result<StandardScene, BuildError> {
    let (mut registry, theme) = setup();
    registry.register_asset("packet", SvgAsset::parse(PACKET).unwrap());
    let mut builder = SceneBuilder::new(
        "packet",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance("packet", "packet", [100.0, 100.0]);
    for (motion, start, end, params) in steps {
        builder = builder.step(*motion, &["packet"], *start, *end, params.clone());
    }
    builder.build().map(|built| built.output)
}

/// The element with `id` in the static frame at `time`.
fn frame_element(scene: &StandardScene, time: f64, id: &str) -> svgoat::xml::Element {
    let options = svgoat::RenderCtx {
        prefix: String::new(),
        ..svgoat::RenderCtx::default()
    };
    svgoat::compile::frame_element(scene.timeline(), time, &options)
        .find(id)
        .unwrap_or_else(|| panic!("no `{id}`"))
        .clone()
}

#[test]
fn tween_flips_a_part_across_its_fold_line() {
    let scene = packet(&[(
        "tween",
        0.5,
        1.5,
        Params::new()
            .with("part", "flap")
            .with("scale", [1.0, -1.0]),
    )])
    .unwrap();
    assert_eq!(
        frame_element(&scene, 0.0, "packet--part-flap").get("transform"),
        None
    );
    assert_eq!(
        frame_element(&scene, 1.5, "packet--part-flap").get("transform"),
        Some("translate(0 20) rotate(45) scale(1 -1) rotate(-45) translate(0 -20)"),
        "scales along the axis from `anchor-pivot-flap` to `anchor-axis-flap`"
    );
    let flap = scene.exit_state().instances["packet"].parts["flap"];
    near(flap.scale_y, -1.0);
    near(flap.scale_x, 1.0);
    let svg = scene.render(&svgoat::RenderCtx::default()).into_string();
    assert!(
        svg.contains("rotate(45deg) scale(1,-1) rotate(-45deg)"),
        "the animated flip folds along the same axis: {svg}"
    );
    let negative_axis = variant(
        "tween",
        Params::new()
            .with("part", "flap")
            .with("scale", [1.0, -1.0]),
        &PACKET.replace(r#"cx="20" cy="40""#, r#"cx="20" cy="0""#),
        &["subject"],
    )
    .unwrap()
    .output;
    let flap = frame_element(&negative_axis, 3.5, "subject--part-flap");
    let transform = flap.get("transform").unwrap();
    assert_eq!(
        transform,
        "translate(0 20) rotate(-45) scale(1 -1) rotate(45) translate(0 -20)"
    );
    assert!(!transform.contains("--"));
    let svg = negative_axis
        .render(&svgoat::RenderCtx::default())
        .into_string();
    assert!(svg.contains("rotate(-45deg) scale(1,-1) rotate(45deg)"));
    assert!(!svg.contains("rotate(--"));
    assert!(matches!(
        SvgAsset::parse(&PACKET.replace(r#"cx="20" cy="40""#, r#"cx="0" cy="20""#)),
        Err(svgoat::asset::AssetError::AxisOnPivot(part)) if part == "flap"
    ));
}

#[test]
fn tween_turns_moves_and_scales_relative_to_the_pose_before_it() {
    let scene = packet(&[
        (
            "tween",
            0.0,
            1.0,
            Params::new()
                .with("rotate", 90.0)
                .with("translate", [10.0, -5.0]),
        ),
        (
            "tween",
            1.0,
            2.0,
            Params::new()
                .with("rotate", -30.0)
                .with("scale", [2.0, 2.0])
                .with("easing", "back-out"),
        ),
    ])
    .unwrap();
    let exit = &scene.exit_state().instances["packet"];
    near(exit.x, 110.0);
    near(exit.y, 95.0);
    near(exit.rotate, 60.0);
    near(exit.scale_x, 2.0);
    let svg = scene.render(&svgoat::RenderCtx::default()).into_string();
    assert!(
        svg.contains("cubic-bezier(0.175,0.885,0.32,1.275)"),
        "back-out overshoots through CSS: {svg}"
    );
}

#[test]
fn spring_easing_settles_past_its_target_and_back() {
    let spring = svgoat::animation::parse_easing("spring(170, 12)").unwrap();
    near(spring.apply(0.0), 0.0);
    near(spring.apply(1.0), 1.0);
    assert!(spring.css().is_none(), "a spring is sampled into keyframes");
    let peak = (1..100)
        .map(|step| spring.apply(f64::from(step) / 100.0))
        .fold(0.0, f64::max);
    assert!(peak > 1.05, "overshoots its target, peak {peak}");
    assert!((spring.apply(0.9) - 1.0).abs() < 0.01, "settles by the end");
    for rejected in [
        "spring(170, 60)",
        "spring(0, 1)",
        "spring(170)",
        "spring(a, b)",
    ] {
        assert_eq!(
            svgoat::animation::parse_easing(rejected),
            None,
            "{rejected}"
        );
    }
    let decoded: svgoat::time::Easing = serde_json::from_str(r#"{"spring":[170,12]}"#).unwrap();
    assert_eq!(decoded, spring);
    assert_eq!(
        serde_json::to_string(&spring).unwrap(),
        r#"{"spring":[170.0,12.0]}"#
    );
    assert!(serde_json::from_str::<svgoat::time::Easing>(r#"{"spring":[170,60]}"#).is_err());
    let scene = packet(&[(
        "tween",
        0.0,
        2.0,
        Params::new()
            .with("part", "flap")
            .with("rotate", 90.0)
            .with("easing", "spring(170, 12)"),
    )])
    .unwrap();
    let track = &scene.timeline().tracks["packet--part-flap"];
    assert!(track.pose_at(0.6).rotate > 95.0);
    near(track.pose_at(2.0).rotate, 90.0);
    assert!(matches!(
        packet(&[(
            "tween",
            0.0,
            2.0,
            Params::new()
                .with("rotate", 90.0)
                .with("easing", "spring(1, 10)"),
        )]),
        Err(BuildError::Animation { .. })
    ));
}

#[test]
fn draw_on_reveals_a_stroke_from_its_start() {
    let scene = packet(&[("draw-on", 1.0, 3.0, Params::new().with("part", "tick"))]).unwrap();
    let tick = |time: f64| frame_element(&scene, time, "packet--part-tick");
    let hidden = tick(0.0);
    assert_eq!(hidden.get("stroke-dasharray"), Some("1"));
    assert_eq!(hidden.get("stroke-dashoffset"), Some("1"));
    let mut lengths = Vec::new();
    hidden.walk(&mut |element| {
        if element.name == "path" {
            lengths.push(element.get("pathLength").map(str::to_owned));
        }
    });
    assert_eq!(lengths, [Some("1".to_owned())], "the tick path measures 1");
    assert_eq!(tick(2.0).get("stroke-dashoffset"), Some("0.5"));
    assert_eq!(tick(4.0).get("stroke-dashoffset"), None);
    assert!(
        !scene.exit_state().instances["packet"]
            .parts
            .contains_key("tick"),
        "a finished draw-on leaves the drawing as drawn"
    );
    let svg = scene.render(&svgoat::RenderCtx::default()).into_string();
    assert!(svg.contains("stroke-dashoffset:1;"), "{svg}");
    assert!(svg.contains("stroke-dashoffset:0;"), "{svg}");
    assert!(matches!(
        packet(&[("draw-on", 1.0, 3.0, Params::new())]),
        Err(BuildError::Animation { .. })
    ));
}

#[test]
fn back_easings_pull_back_or_overshoot() {
    let range = |name: &str| {
        let curve = svgoat::animation::parse_easing(name).unwrap();
        (1..100)
            .map(|step| curve.apply(f64::from(step) / 100.0))
            .fold((f64::MAX, f64::MIN), |(low, high), value| {
                (low.min(value), high.max(value))
            })
    };
    let (low, high) = range("back-in");
    assert!(
        low < -0.05 && high < 1.0,
        "back-in pulls back first: {low}..{high}"
    );
    let (low, high) = range("back-out");
    assert!(
        low > 0.0 && high > 1.05,
        "back-out overshoots: {low}..{high}"
    );
    let (low, high) = range("back-in-out");
    assert!(
        low < -0.05 && high > 1.05,
        "back-in-out does both: {low}..{high}"
    );
}

/// Builds a scene of 4 s whose `closure` rides the mouth of `container`, running `steps` on it.
fn closed(
    container: &str,
    closure: &str,
    steps: &[(&str, f64, f64, Params)],
) -> Result<Built<StandardScene>, BuildError> {
    let (mut registry, theme) = setup();
    for (name, drawing) in [("bare-cap", BARE_CAP), ("empty-grip", EMPTY_GRIP)] {
        registry.register_asset(name, SvgAsset::parse(drawing).unwrap());
    }
    let mut builder = SceneBuilder::new(
        "closure",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance("container", container, [120.0, 230.0])
    .instance_spec(InstanceSpec::new("closure", closure, [0.0, 0.0]).attach("container", "mouth"));
    for (motion, start, end, params) in steps {
        builder = builder.step(*motion, &["closure"], *start, *end, params.clone());
    }
    let built = builder.build()?;
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    Ok(built)
}

fn closure(container: &str, closure: &str, steps: &[(&str, f64, f64)]) -> Built<StandardScene> {
    let steps: Vec<_> = steps
        .iter()
        .map(|&(motion, start, end)| (motion, start, end, Params::new()))
        .collect();
    closed(container, closure, &steps).unwrap()
}

const BARE_CAP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 14">
<rect x="1" y="1" width="28" height="12" fill="role:ink"/>
</svg>"#;

const EMPTY_GRIP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 14">
<g id="part-grip"><rect x="1" y="1" width="28" height="12" fill="role:ink"/></g>
</svg>"#;

fn closure_height(built: &Built<StandardScene>, time: f64) -> (f64, f64) {
    let entry = built.output.entry_state().instances["closure"].y;
    let pose = built.output.timeline().tracks["closure"].pose_at(time);
    (
        built.output.exit_state().instances["closure"].y - entry,
        pose.translate_y,
    )
}

/// Asserts that the closure keeps level through the whole scene.
fn level(built: &Built<StandardScene>) {
    let track = &built.output.timeline().tracks["closure"];
    for hundredth in 0..=400 {
        near(track.pose_at(f64::from(hundredth) / 100.0).rotate, 0.0);
    }
}

#[test]
fn cap_off_turns_a_screw_cap_up_its_thread_and_lifts_it_off_the_mouth() {
    let built = closure("tube", "screw-cap", &[("cap-off", 0.5, 3.5)]);
    level(&built);
    let track = &built.output.timeline().tracks["closure"];
    near(track.pose_at(0.5).translate_y, 0.0);
    near(track.pose_at(3.25).translate_y, -2.1);
    let (risen, _) = closure_height(&built, 4.0);
    near(risen, -21.0);
}

#[test]
fn cap_on_screws_a_seated_cap_down_from_above_and_reseats_a_lifted_one() {
    let lowered = closure("tube", "screw-cap", &[("cap-on", 0.5, 3.5)]);
    level(&lowered);
    let (moved, before) = closure_height(&lowered, 0.0);
    near(before, -21.0);
    near(moved, 21.0);
    near(closure_height(&lowered, 0.75).1, -2.1);
    let reseated = closure(
        "tube",
        "screw-cap",
        &[("cap-off", 0.5, 1.5), ("cap-on", 2.0, 3.5)],
    );
    let (moved, between) = closure_height(&reseated, 1.75);
    near(between, -21.0);
    near(moved, 0.0);
    near(closure_height(&reseated, 2.25).1, -2.1);
}

#[test]
fn cap_on_brings_a_cap_moved_away_over_the_mouth_before_it_turns() {
    let built = closed(
        "tube",
        "screw-cap",
        &[
            (
                "tween",
                0.0,
                0.5,
                Params::new().with("translate", [40.0, -30.0]),
            ),
            ("cap-on", 1.0, 3.5, Params::new()),
        ],
    )
    .unwrap();
    level(&built);
    let track = &built.output.timeline().tracks["closure"];
    let above = track.pose_at(1.25);
    near(above.translate_x, 0.0);
    near(above.translate_y, -2.1);
    let seated = track.pose_at(3.5);
    near(seated.translate_x, 0.0);
    near(seated.translate_y, 0.0);
}

/// The radius of the standard screw cap's grip and each rib in it, by name and offset from its axis.
fn screw_cap_ribs() -> (f64, Vec<(String, f64)>) {
    let registry = Registry::standard();
    let info = registry.asset("screw-cap").unwrap().info();
    let grip = info.part("grip").unwrap().bounds;
    let ribs = info
        .parts
        .iter()
        .filter(|part| part.within.as_deref() == Some("grip"))
        .map(|part| (part.name.clone(), part.bounds.center().x - grip.center().x))
        .collect();
    (grip.width / 2.0, ribs)
}

/// The offset of rib `rib` drawn at `rest` from its cap's axis at `time`, and its width.
fn rib_at(built: &Built<StandardScene>, rib: &str, rest: f64, time: f64) -> (f64, f64) {
    let pose =
        built.output.timeline().tracks[format!("closure--part-{rib}").as_str()].pose_at(time);
    (rest + pose.translate_x, pose.scale_x)
}

#[test]
fn a_turning_cap_carries_each_rib_round_its_face_and_home_after_a_turn() {
    let (radius, ribs) = screw_cap_ribs();
    assert!(ribs.len() > 1);
    for (motion, from, to, leftward) in [("cap-on", 0.75, 3.5, true), ("cap-off", 0.5, 3.25, false)]
    {
        let built = closure("tube", "screw-cap", &[(motion, 0.5, 3.5)]);
        for (rib, rest) in &ribs {
            let (rib, rest) = (rib.as_str(), *rest);
            let place = |time: f64| rib_at(&built, rib, rest, time);
            let (early, _) = place(from + 0.1);
            assert!(
                if leftward { early < rest } else { early > rest },
                "{motion} {rib}"
            );
            let mut crossings = 0;
            let mut previous = place(from);
            for millisecond in 1..=2750 {
                let now = place(from + f64::from(millisecond) / 1000.0);
                assert!(now.0.abs() <= radius + 1e-9, "{motion} {rib} {now:?}");
                if (now.0 - previous.0).abs() > radius {
                    crossings += 1;
                    assert!(previous.1 < 0.1 && now.1 < 0.1, "{motion} {rib}");
                    assert_eq!(now.0 > 0.0, leftward, "{motion} {rib}");
                }
                previous = now;
            }
            assert_eq!(crossings, 2, "{motion} {rib}");
            let (home, width) = place(to);
            near(home, rest);
            near(width, 1.0);
        }
    }
}

#[test]
fn a_turn_starts_each_rib_where_the_turn_before_left_it() {
    let (_, ribs) = screw_cap_ribs();
    let built = closed(
        "tube",
        "screw-cap",
        &[
            ("cap-off", 0.5, 1.5, Params::new().with("turns", 0.3)),
            ("cap-on", 2.0, 3.5, Params::new()),
        ],
    )
    .unwrap();
    let mut moved = false;
    for (rib, rest) in &ribs {
        let left = rib_at(&built, rib, *rest, 1.25);
        moved |= (left.0 - rest).abs() > 1.0;
        for time in [2.0, 2.25 - 1e-6, 2.25 + 1e-6] {
            let now = rib_at(&built, rib, *rest, time);
            assert!(
                (now.0 - left.0).abs() < 1e-3 && (now.1 - left.1).abs() < 1e-3,
                "{rib} at {time}: {now:?} != {left:?}"
            );
        }
    }
    assert!(moved);
}

#[test]
fn a_threaded_closure_refuses_a_step_shorter_than_its_beats() {
    for motion in ["cap-on", "cap-off"] {
        assert!(closed("tube", "screw-cap", &[(motion, 0.5, 1.0, Params::new())]).is_ok());
        assert!(
            matches!(
                closed("tube", "screw-cap", &[(motion, 0.5, 0.9, Params::new())]),
                Err(BuildError::Animation { .. })
            ),
            "{motion}"
        );
    }
}

#[test]
fn a_threaded_closure_without_ribs_in_a_grip_is_refused() {
    for closure in ["bare-cap", "empty-grip"] {
        for motion in ["cap-on", "cap-off"] {
            assert!(
                matches!(
                    closed("tube", closure, &[(motion, 0.5, 3.5, Params::new())]),
                    Err(BuildError::Animation { .. })
                ),
                "{closure} {motion}"
            );
        }
    }
}

#[test]
fn plug_lid_seats_and_lifts_without_a_turn() {
    for (motion, start, end) in [("cap-off", 0.0, -33.0), ("cap-on", -33.0, 0.0)] {
        let built = closure("box", "plug-lid", &[(motion, 0.5, 3.5)]);
        level(&built);
        let track = &built.output.timeline().tracks["closure"];
        near(track.pose_at(0.5).translate_y, start);
        near(track.pose_at(2.0).translate_y, f64::midpoint(start, end));
        near(track.pose_at(3.5).translate_y, end);
    }
}

#[test]
fn plug_lid_moved_away_travels_straight_back_onto_its_seat() {
    let built = closed(
        "box",
        "plug-lid",
        &[
            (
                "tween",
                0.0,
                0.5,
                Params::new().with("translate", [20.0, -40.0]),
            ),
            ("cap-on", 1.0, 3.0, Params::new()),
        ],
    )
    .unwrap();
    level(&built);
    let track = &built.output.timeline().tracks["closure"];
    for (time, across, down) in [(1.0, 20.0, -40.0), (2.0, 10.0, -20.0), (3.0, 0.0, 0.0)] {
        let pose = track.pose_at(time);
        near(pose.translate_x, across);
        near(pose.translate_y, down);
    }
}

#[test]
fn a_rib_shrunk_to_nothing_stays_hidden_through_a_turn() {
    let built = closed(
        "tube",
        "screw-cap",
        &[
            (
                "tween",
                0.0,
                0.5,
                Params::new()
                    .with("part", "rib-1")
                    .with("scale", [0.0, 1.0]),
            ),
            ("cap-on", 1.0, 3.5, Params::new()),
        ],
    )
    .unwrap();
    let track = &built.output.timeline().tracks["closure--part-rib-1"];
    for hundredth in 100..=350 {
        let pose = track.pose_at(f64::from(hundredth) / 100.0);
        assert!(pose.translate_x.is_finite(), "{pose:?}");
        near(pose.scale_x, 0.0);
    }
}

#[test]
fn scan_with_a_label_target_codes_the_label_riding_the_subject() {
    let (_, theme) = setup();
    let mut standard = Registry::standard();
    standard.register_asset("tube", SvgAsset::parse(SUBJECT).unwrap());
    for label in ["qr-label", "barcode-label", "data-matrix-label"] {
        let scene = |targets: &[&str]| {
            SceneBuilder::new(
                "scan",
                Rect::new(0.0, 0.0, 400.0, 300.0),
                Duration::from_secs(4),
                &standard,
                &theme,
            )
            .instance("subject", "tube", [120.0, 230.0])
            .instance_spec(
                InstanceSpec::new("label", label, [0.0, 0.0])
                    .attach("subject", "label")
                    .state("blank"),
            )
            .step("scan", targets, 0.5, 3.5, Params::new())
            .build()
        };
        let built = scene(&["subject", "label"]).unwrap();
        assert!(
            built.diagnostics.is_empty(),
            "{label} {:?}",
            built.diagnostics
        );
        let exit = built.output.exit_state();
        assert_eq!(exit.instances["label"].state.as_deref(), Some("coded"));
        assert_eq!(exit.instances["subject"].state.as_deref(), Some("open"));
        let tracks = &built.output.timeline().tracks;
        assert!(tracks.contains_key("label--ov0"));
        assert!(!tracks.keys().any(|name| name.starts_with("subject--ov")));
        assert!(matches!(
            scene(&["subject", "label", "subject"]),
            Err(BuildError::TargetCount { got: 3, expected, .. }) if expected == "1 to 2"
        ));
    }
}

/// Builds a scene of 5 s with one `motion` step over `span` on tubes standing at `instances`.
fn staged(
    instances: &[(&str, [f64; 2])],
    motion: &str,
    span: (f64, f64),
    params: Params,
) -> Result<Built<StandardScene>, BuildError> {
    let (registry, theme) = setup();
    let mut builder = SceneBuilder::new(
        "timed",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(5),
        &registry,
        &theme,
    );
    for (id, at) in instances {
        builder = builder.instance(*id, "tube", *at);
    }
    let targets: Vec<&str> = instances.iter().map(|(id, _)| *id).collect();
    let built = builder
        .step(motion, &targets, span.0, span.1, params)
        .build()?;
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    Ok(built)
}

/// Asserts the offset, turn and size of `track` at each of `poses`.
fn poses(built: &Built<StandardScene>, track: &str, poses: &[(f64, [f64; 4])]) {
    let track = &built.output.timeline().tracks[track];
    for &(time, [across, down, turn, size]) in poses {
        let pose = track.pose_at(time);
        for (actual, expected) in [
            (pose.translate_x, across),
            (pose.translate_y, down),
            (pose.rotate, turn),
            (pose.scale_x, size),
            (pose.scale_y, size),
        ] {
            assert!(
                (actual - expected).abs() < 1e-6,
                "{time} s: {actual} != {expected}"
            );
        }
    }
}

const LOAD: [(&str, [f64; 2]); 2] = [("load", [200.0, 70.0]), ("container", [200.0, 230.0])];
const LID: [(&str, [f64; 2]); 2] = [("lid", [150.0, 200.0]), ("container", [150.0, 210.0])];
const SCANNER: [(&str, [f64; 2]); 5] = [
    ("line", [110.0, 60.0]),
    ("north-west", [62.0, 66.0]),
    ("north-east", [178.0, 66.0]),
    ("south-east", [178.0, 112.0]),
    ("south-west", [62.0, 112.0]),
];

fn fall() -> Params {
    Params::new().with("fall", 160.0)
}

fn swing() -> Params {
    Params::new()
        .with("from", [95.0, -135.0])
        .with("hover", [7.0, -18.0])
        .with("turn", -14.0)
}

fn travel() -> Params {
    Params::new().with("travel", 34.0)
}

#[test]
fn pop_hides_its_targets_until_they_swell_past_their_size_and_settle() {
    let built = staged(
        &[("check", [200.0, 120.0]), ("cross", [280.0, 120.0])],
        "pop",
        (4.4, 4.72),
        Params::new(),
    )
    .unwrap();
    for track in ["check", "cross"] {
        poses(
            &built,
            track,
            &[
                (0.0, [0.0, 0.0, 0.0, 0.0]),
                (4.4, [0.0, 0.0, 0.0, 0.0]),
                (4.58, [0.0, 0.0, 0.0, 1.18]),
                (4.72, [0.0, 0.0, 0.0, 1.0]),
                (5.0, [0.0, 0.0, 0.0, 1.0]),
            ],
        );
    }
}

#[test]
fn drop_in_tips_the_load_and_drops_it_into_a_container_that_gives() {
    let built = staged(&LOAD, "drop-in", (0.5, 1.65), fall()).unwrap();
    poses(
        &built,
        "load",
        &[
            (0.5, [0.0, 0.0, 0.0, 1.0]),
            (0.75, [-6.0, -5.0, -8.0, 1.0]),
            (1.25, [0.0, 160.0, 0.0, 1.0]),
            (5.0, [0.0, 160.0, 0.0, 1.0]),
        ],
    );
    poses(
        &built,
        "container",
        &[
            (1.25, [0.0, 0.0, 0.0, 1.0]),
            (1.33, [0.0, 3.0, 0.0, 1.0]),
            (1.65, [0.0, 0.0, 0.0, 1.0]),
        ],
    );
}

#[test]
fn drop_in_takes_its_tip_and_give_from_parameters_and_gives_a_named_part() {
    let params = fall()
        .with("tip", [-10.0, -8.0])
        .with("tilt", -12.0)
        .with("give", 6.0)
        .with("part", "liquid");
    let built = staged(&LOAD, "drop-in", (0.5, 1.65), params).unwrap();
    poses(&built, "load", &[(0.75, [-10.0, -8.0, -12.0, 1.0])]);
    poses(
        &built,
        "container--part-liquid",
        &[(1.33, [0.0, 6.0, 0.0, 1.0]), (1.65, [0.0, 0.0, 0.0, 1.0])],
    );
    assert!(!built.output.timeline().tracks["container"].is_animated());
}

#[test]
fn seat_shows_a_waiting_lid_swings_it_to_hover_and_seats_it_level() {
    let built = staged(&LID, "seat", (1.6, 2.8), swing()).unwrap();
    let lid = &built.output.timeline().tracks["lid"];
    for (time, opacity) in [(0.0, 0.0), (1.6, 0.0), (1.7, 1.0), (5.0, 1.0)] {
        near(lid.pose_at(time).opacity, opacity);
    }
    poses(
        &built,
        "lid",
        &[
            (1.7, [95.0, -135.0, -14.0, 1.0]),
            (2.1, [7.0, -18.0, -14.0, 1.0]),
            (2.2, [7.0, -18.0, -14.0, 1.0]),
            (2.4, [0.0, 0.0, 0.0, 1.0]),
            (2.48, [0.0, 3.0, 0.0, 1.0]),
            (2.8, [0.0, 0.0, 0.0, 1.0]),
        ],
    );
    poses(
        &built,
        "container",
        &[
            (2.4, [0.0, 0.0, 0.0, 1.0]),
            (2.48, [0.0, 3.0, 0.0, 1.0]),
            (2.8, [0.0, 0.0, 0.0, 1.0]),
        ],
    );
    let given = staged(&LID, "seat", (1.6, 2.8), swing().with("give", 6.0)).unwrap();
    for track in ["lid", "container"] {
        poses(&given, track, &[(2.48, [0.0, 6.0, 0.0, 1.0])]);
    }
    let level = staged(
        &LID,
        "seat",
        (1.6, 2.8),
        Params::new()
            .with("from", [95.0, -135.0])
            .with("hover", [7.0, -18.0]),
    )
    .unwrap();
    poses(
        &level,
        "lid",
        &[
            (1.7, [95.0, -135.0, 0.0, 1.0]),
            (2.2, [7.0, -18.0, 0.0, 1.0]),
        ],
    );
}

#[test]
fn read_code_closes_brackets_on_their_corners_and_sweeps_the_line_down() {
    let built = staged(&SCANNER, "read-code", (2.9, 4.35), travel()).unwrap();
    for (bracket, turn, (across, down)) in [
        ("north-west", 0.0, (-3.0, -3.0)),
        ("north-east", 90.0, (3.0, -3.0)),
        ("south-east", 180.0, (3.0, 3.0)),
        ("south-west", 270.0, (-3.0, 3.0)),
    ] {
        poses(
            &built,
            bracket,
            &[
                (0.0, [across, down, turn, 0.0]),
                (2.9, [across, down, turn, 0.0]),
                (3.22, [0.0, 0.0, turn, 1.0]),
                (4.1, [0.0, 0.0, turn, 1.0]),
                (4.35, [0.0, 0.0, turn, 0.0]),
            ],
        );
    }
    poses(
        &built,
        "line",
        &[
            (3.15, [0.0, 0.0, 0.0, 0.0]),
            (3.47, [0.0, 0.0, 0.0, 1.0]),
            (3.5, [0.0, 0.0, 0.0, 1.0]),
            (4.0, [0.0, 34.0, 0.0, 1.0]),
            (4.15, [0.0, 34.0, 0.0, 0.0]),
        ],
    );
    let opened = staged(
        &SCANNER,
        "read-code",
        (2.9, 4.35),
        travel().with("open", 5.0),
    )
    .unwrap();
    poses(&opened, "south-east", &[(2.9, [5.0, 5.0, 180.0, 0.0])]);
}

#[test]
fn timed_motions_refuse_a_step_shorter_than_their_beats() {
    for (motion, instances, params) in [
        ("pop", &LOAD[..1], Params::new()),
        ("drop-in", &LOAD[..], fall()),
        ("seat", &LID[..], swing()),
        ("read-code", &SCANNER[..], travel()),
    ] {
        assert!(staged(instances, motion, (1.0, 2.1), params.clone()).is_ok());
        assert!(
            matches!(
                staged(instances, motion, (1.0, 1.1), params),
                Err(BuildError::Animation { .. })
            ),
            "{motion}"
        );
    }
}

#[test]
fn timed_motions_refuse_a_missing_required_parameter() {
    for (motion, instances, params) in [
        ("drop-in", &LOAD[..], Params::new()),
        ("seat", &LID[..], Params::new().with("from", [95.0, -135.0])),
        ("seat", &LID[..], Params::new().with("hover", [7.0, -18.0])),
        ("read-code", &SCANNER[..], Params::new()),
    ] {
        assert!(
            matches!(
                staged(instances, motion, (1.0, 2.1), params),
                Err(BuildError::Animation { .. })
            ),
            "{motion}"
        );
    }
}

const BRACKET: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-4 -4 26 26">
<path d="M0 18V0H18" fill="none" stroke="role:ink" stroke-width="8"/>
<circle id="anchor-origin" cx="0" cy="0" r="1"/><circle id="anchor-pivot" cx="0" cy="0" r="1"/>
</svg>"#;

const NODDER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<g id="part-top"><rect x="10" y="2" width="20" height="18" fill="role:ink"/></g>
<g id="part-head-over"><circle cx="30" cy="30" r="6" fill="role:ink"/></g>
<g id="part-bite-0"><circle cx="30" cy="34" r="2" fill="role:paper"/></g>
<circle id="anchor-pivot-top" cx="20" cy="20" r="1"/>
<circle id="anchor-pivot-head-over" cx="26" cy="30" r="1"/>
</svg>"#;

type Step<'a> = (&'a str, &'a [&'a str], (f64, f64), Params);

/// Builds a scene of 240 by 240 units and 5 s with `instances`, each an id, an asset and a place,
/// playing `steps`. Only brackets, which wait and leave past the view box, may be out of bounds.
fn photographed(
    instances: &[(&str, &str, [f64; 2])],
    steps: &[Step<'_>],
) -> Result<Built<StandardScene>, BuildError> {
    let (mut registry, theme) = setup();
    registry.register_asset("bracket", SvgAsset::parse(BRACKET).unwrap());
    registry.register_asset("nodder", SvgAsset::parse(NODDER).unwrap());
    let mut builder = SceneBuilder::new(
        "photo",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(5),
        &registry,
        &theme,
    );
    for (id, asset, at) in instances {
        builder = builder.instance(*id, *asset, *at);
    }
    for (motion, targets, (start, end), params) in steps {
        builder = builder.step(*motion, targets, *start, *end, params.clone());
    }
    let built = builder.build()?;
    assert!(
        built.diagnostics.iter().all(|diagnostic| {
            diagnostic.code == DiagnosticCode::OutOfBounds
                && instances.iter().any(|(id, asset, _)| {
                    *asset == "bracket" && diagnostic.location.instance.as_deref() == Some(*id)
                })
        }),
        "{:?}",
        built.diagnostics
    );
    Ok(built)
}

const CORNERS: [&str; 4] = ["north-west", "north-east", "south-east", "south-west"];
const WIDE: [[f64; 2]; 4] = [[7.0, 16.75], [141.4, 16.75], [141.4, 164.5], [7.0, 164.5]];
const FINE: [[f64; 2]; 4] = [
    [41.15, 19.75],
    [86.85, 19.75],
    [86.85, 65.45],
    [41.15, 65.45],
];

/// Brackets at the corners `places`, clockwise from the north-west, with a glint and a card.
fn viewfinder(places: [[f64; 2]; 4]) -> Vec<(&'static str, &'static str, [f64; 2])> {
    CORNERS
        .into_iter()
        .zip(places)
        .map(|(corner, at)| (corner, "bracket", at))
        .chain([
            ("glint", "tube", [127.0, 120.0]),
            ("card", "tube", [192.7, 160.25]),
        ])
        .collect()
}

/// The turn of `pose`.
fn turn(pose: &Pose) -> f64 {
    pose.rotate
}

/// The size of `pose`, alike along both axes.
fn size(pose: &Pose) -> f64 {
    near(pose.scale_x, pose.scale_y);
    pose.scale_x
}

/// Asserts what `read` reads from the pose of `track` at each of `values`.
fn values(
    built: &Built<StandardScene>,
    track: &str,
    read: fn(&Pose) -> f64,
    values: &[(f64, f64)],
) {
    let track = &built.output.timeline().tracks[track];
    for &(time, expected) in values {
        let actual = read(&track.pose_at(time));
        assert!(
            (actual - expected).abs() < 1e-6,
            "{time} s: {actual} != {expected}"
        );
    }
}

#[test]
fn frame_brings_brackets_from_beyond_the_scene_and_takes_them_out_of_it() {
    let framed = |params: Params| {
        photographed(
            &viewfinder(WIDE),
            &[("frame", &CORNERS, (0.5, 3.95), params)],
        )
        .unwrap()
    };
    let built = framed(Params::new());
    for (corner, turn, waiting, gone) in [
        ("north-west", 0.0, (-17.0, -26.75), -98.5),
        ("north-east", 90.0, (108.6, -26.75), -98.5),
        ("south-east", 180.0, (108.6, 85.5), 98.5),
        ("south-west", 270.0, (-17.0, 85.5), 98.5),
    ] {
        poses(
            &built,
            corner,
            &[
                (0.0, [waiting.0, waiting.1, turn, 1.0]),
                (0.5, [waiting.0, waiting.1, turn, 1.0]),
                (1.1, [0.0, 0.0, turn, 1.0]),
                (3.35, [0.0, 0.0, turn, 1.0]),
                (3.95, [0.0, gone, turn, 1.0]),
                (5.0, [0.0, gone, turn, 1.0]),
            ],
        );
    }
    let wider = framed(Params::new().with("margin", 20.0));
    poses(&wider, "north-west", &[(0.5, [-27.0, -36.75, 0.0, 1.0])]);
}

#[test]
fn focus_pops_brackets_closing_on_a_detail_and_shrinks_them_away() {
    let focused = |params: Params| {
        photographed(
            &viewfinder(FINE),
            &[("focus", &CORNERS, (0.5, 3.6), params)],
        )
        .unwrap()
    };
    let built = focused(Params::new());
    for (corner, turn, open) in [
        ("north-west", 0.0, (-3.0, -3.0)),
        ("north-east", 90.0, (3.0, -3.0)),
        ("south-east", 180.0, (3.0, 3.0)),
        ("south-west", 270.0, (-3.0, 3.0)),
    ] {
        poses(
            &built,
            corner,
            &[
                (0.0, [open.0, open.1, turn, 0.0]),
                (0.5, [open.0, open.1, turn, 0.0]),
                (1.1, [0.0, 0.0, turn, 1.0]),
                (3.35, [0.0, 0.0, turn, 1.0]),
                (3.6, [0.0, 0.0, turn, 0.0]),
            ],
        );
        values(&built, corner, size, &[(0.68, 1.18), (0.82, 1.0)]);
    }
    let opened = focused(Params::new().with("open", 5.0));
    poses(&opened, "south-east", &[(0.5, [5.0, 5.0, 180.0, 0.0])]);
}

#[test]
fn shutter_pinches_the_brackets_and_pops_the_glint_at_the_shot() {
    let targets = [
        "glint",
        "north-west",
        "north-east",
        "south-east",
        "south-west",
    ];
    let shot = |params: Params| {
        photographed(
            &viewfinder(WIDE),
            &[("shutter", &targets, (1.4, 2.32), params)],
        )
        .unwrap()
    };
    let built = shot(Params::new());
    values(
        &built,
        "glint",
        size,
        &[
            (0.0, 0.0),
            (1.72, 0.0),
            (1.9, 1.18),
            (2.04, 1.0),
            (2.14, 1.0),
            (2.32, 0.0),
        ],
    );
    for (corner, out) in [
        ("north-west", (-2.0, -2.0)),
        ("north-east", (2.0, -2.0)),
        ("south-east", (2.0, 2.0)),
        ("south-west", (-2.0, 2.0)),
    ] {
        poses(
            &built,
            corner,
            &[
                (1.4, [0.0, 0.0, 0.0, 1.0]),
                (1.6, [out.0, out.1, 0.0, 1.0]),
                (1.72, [-out.0, -out.1, 0.0, 1.0]),
                (2.02, [0.0, 0.0, 0.0, 1.0]),
            ],
        );
    }
    let gentle = shot(Params::new().with("pinch", 1.0));
    poses(
        &gentle,
        "north-west",
        &[(1.6, [-1.0, -1.0, 0.0, 1.0]), (1.72, [1.0, 1.0, 0.0, 1.0])],
    );
}

#[test]
fn shutter_after_frame_pinches_each_bracket_from_the_corner_it_closed_on() {
    let targets = [
        "glint",
        "north-west",
        "north-east",
        "south-east",
        "south-west",
    ];
    let built = photographed(
        &viewfinder(WIDE),
        &[
            ("frame", &CORNERS, (0.5, 3.95), Params::new()),
            ("shutter", &targets, (1.4, 2.32), Params::new()),
        ],
    )
    .unwrap();
    poses(
        &built,
        "south-east",
        &[
            (1.6, [2.0, 2.0, 180.0, 1.0]),
            (1.72, [-2.0, -2.0, 180.0, 1.0]),
        ],
    );
}

#[test]
fn print_drops_a_card_from_its_offset_and_rests_it_level() {
    let built = photographed(
        &viewfinder(WIDE),
        &[(
            "print",
            &["card"],
            (2.4, 3.25),
            Params::new().with("from", [-74.3, -120.5]),
        )],
    )
    .unwrap();
    poses(
        &built,
        "card",
        &[
            (0.0, [-74.3, -120.5, -14.0, 0.0]),
            (2.4, [-74.3, -120.5, -14.0, 0.0]),
            (2.85, [0.0, 0.0, -6.0, 1.0]),
            (3.25, [0.0, 0.0, 0.0, 1.0]),
        ],
    );
    near(
        built.output.timeline().tracks["card"]
            .pose_at(2.95)
            .translate_y,
        3.0,
    );
    values(&built, "card", turn, &[(3.07, 2.0)]);
}

#[test]
fn sway_leans_a_part_or_the_whole_instance_and_back() {
    for (part, track) in [("top", "plant--part-top"), ("", "plant")] {
        let built = photographed(
            &[("plant", "nodder", [120.0, 200.0])],
            &[(
                "sway",
                &["plant"],
                (0.0, 1.1),
                Params::new().with("lean", 1.2).with("part", part),
            )],
        )
        .unwrap();
        values(&built, track, turn, &[(0.0, 0.0), (0.55, 1.2), (1.1, 0.0)]);
    }
}

#[test]
fn copy_pose_holds_the_pose_of_its_subject_at_the_shot_through_the_scene() {
    let built = photographed(
        &[
            ("plant", "nodder", [120.0, 200.0]),
            ("picture", "nodder", [190.0, 160.0]),
        ],
        &[
            (
                "sway",
                &["plant"],
                (1.17, 2.27),
                Params::new().with("lean", 1.2).with("part", "top"),
            ),
            (
                "copy-pose",
                &["picture", "plant"],
                (1.72, 2.4),
                Params::new(),
            ),
        ],
    )
    .unwrap();
    values(
        &built,
        "picture--part-top",
        turn,
        &[(0.0, 1.2), (1.72, 1.2), (2.27, 1.2), (5.0, 1.2)],
    );
    values(&built, "plant--part-top", turn, &[(1.72, 1.2), (2.27, 0.0)]);
    assert!(
        built
            .output
            .timeline()
            .tracks
            .get("picture--part-head-over")
            .is_none_or(|track| !track.is_animated())
    );
    assert!(matches!(
        photographed(
            &[
                ("plant", "nodder", [120.0, 200.0]),
                ("picture", "tube", [190.0, 160.0]),
            ],
            &[(
                "copy-pose",
                &["picture", "plant"],
                (1.72, 2.4),
                Params::new()
            )],
        ),
        Err(BuildError::Animation { .. })
    ));
}

#[test]
fn nod_strikes_a_part_and_opens_its_mark_as_it_lands() {
    let built = photographed(
        &[("caterpillar", "nodder", [120.0, 200.0])],
        &[(
            "nod",
            &["caterpillar"],
            (0.2, 0.62),
            Params::new()
                .with("dip", -34.0)
                .with("part", "head-over")
                .with("mark", "bite-0"),
        )],
    )
    .unwrap();
    values(
        &built,
        "caterpillar--part-head-over",
        turn,
        &[(0.2, 0.0), (0.32, -34.0), (0.62, 0.0)],
    );
    values(
        &built,
        "caterpillar--part-bite-0",
        size,
        &[(0.0, 0.0), (0.32, 0.0), (0.44, 1.15), (0.58, 1.0)],
    );
}

#[test]
fn photograph_motions_refuse_a_step_shorter_than_their_beats() {
    let shutter = [
        "glint",
        "north-west",
        "north-east",
        "south-east",
        "south-west",
    ];
    let bite = Params::new().with("dip", -34.0).with("mark", "bite-0");
    for (motion, targets, beats, short, params) in [
        ("frame", &CORNERS[..], 1.2, 1.0, Params::new()),
        ("focus", &CORNERS[..], 0.85, 0.8, Params::new()),
        ("shutter", &shutter[..], 0.82, 0.8, Params::new()),
        (
            "print",
            &["card"][..],
            0.41,
            0.4,
            Params::new().with("from", [-74.3, -120.5]),
        ),
        (
            "nod",
            &["nodder"][..],
            0.12,
            0.1,
            Params::new().with("dip", -34.0),
        ),
        ("nod", &["nodder"][..], 0.38, 0.3, bite),
    ] {
        let staged = |length: f64| {
            let mut instances = viewfinder(WIDE);
            instances.push(("nodder", "nodder", [120.0, 200.0]));
            photographed(
                &instances,
                &[(motion, targets, (1.0, 1.0 + length), params.clone())],
            )
        };
        assert!(staged(beats).is_ok(), "{motion} on {beats} s");
        assert!(
            matches!(staged(short), Err(BuildError::Animation { .. })),
            "{motion} on {short} s"
        );
    }
}

#[test]
fn photograph_motions_refuse_a_missing_required_parameter() {
    for (motion, target) in [("print", "card"), ("sway", "plant"), ("nod", "plant")] {
        assert!(
            matches!(
                photographed(
                    &[
                        ("card", "tube", [192.7, 160.25]),
                        ("plant", "nodder", [120.0, 200.0])
                    ],
                    &[(motion, &[target], (1.0, 2.0), Params::new())],
                ),
                Err(BuildError::Animation { .. })
            ),
            "{motion}"
        );
    }
}

/// Builds a scene of 400 by 300 units and 5.45 s with a bottle, a tissue, two drops, a scalpel and
/// three glints, playing `steps`.
fn cleaned(steps: &[Step<'_>]) -> Result<Built<StandardScene>, BuildError> {
    let (registry, theme) = setup();
    let mut builder = SceneBuilder::new(
        "clean",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_millis(5450),
        &registry,
        &theme,
    )
    .instance("scalpel", "tube", [200.0, 290.0])
    .instance("sheet", "tissue", [200.0, 150.0])
    .instance("drop-0", "drop", [200.0, 60.0])
    .instance("drop-1", "drop", [200.0, 60.0])
    .instance("bottle", "tube", [200.0, 240.0]);
    for (glint, across) in [("glint-0", 80.0), ("glint-1", 120.0), ("glint-2", 160.0)] {
        builder = builder.instance(glint, "glint", [across, 60.0]);
    }
    for (motion, targets, (start, end), params) in steps {
        builder = builder.step(*motion, targets, *start, *end, params.clone());
    }
    let built = builder.build()?;
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    Ok(built)
}

const DROPS: [&str; 4] = ["bottle", "sheet", "drop-0", "drop-1"];
const WIPED: [&str; 2] = ["sheet", "scalpel"];
const GLINTS: [&str; 3] = ["glint-0", "glint-1", "glint-2"];

fn wetting() -> Params {
    Params::new()
        .with("from", [150.0, -150.0])
        .with("tilt", -18.0)
        .with("fall", 36.0)
}

fn throwing() -> Params {
    Params::new()
        .with("back", [6.0, -12.0])
        .with("cock", -10.0)
        .with("to", [-24.0, 110.0])
        .with("turn", -150.0)
}

/// The offset across of `pose`.
fn across(pose: &Pose) -> f64 {
    pose.translate_x
}

/// The offset down of `pose`.
fn down(pose: &Pose) -> f64 {
    pose.translate_y
}

/// The size across of `pose`.
fn size_across(pose: &Pose) -> f64 {
    pose.scale_x
}

/// The size down of `pose`.
fn size_down(pose: &Pose) -> f64 {
    pose.scale_y
}

/// The tissue wetted, folded, wiped over the scalpel and tossed while the glints twinkle.
fn blade_cleaned() -> Built<StandardScene> {
    cleaned(&[
        ("wet", &DROPS, (0.5, 2.1), wetting()),
        (
            "fold",
            &["sheet"],
            (2.35, 2.55),
            Params::new().with("part", "flap"),
        ),
        (
            "wipe",
            &WIPED,
            (2.65, 3.85),
            Params::new().with("stroke", [-52.0, 0.0]),
        ),
        ("toss", &["sheet"], (3.7, 4.25), throwing()),
        ("twinkle", &GLINTS, (3.95, 5.03), Params::new()),
    ])
    .unwrap()
}

#[test]
fn wet_brings_the_bottle_squeezes_a_drop_onto_the_subject_for_each_drop_and_takes_it_away() {
    let built = blade_cleaned();
    let bottle = [(0.5, 150.0, -150.0, 0.0), (0.85, 0.0, 0.0, -18.0)]
        .into_iter()
        .chain([(1.75, 0.0, 0.0, -18.0), (2.1, 150.0, -150.0, 0.0)]);
    for (time, offset_across, offset_down, turned) in bottle {
        values(&built, "bottle", across, &[(time, offset_across)]);
        values(&built, "bottle", down, &[(time, offset_down)]);
        values(&built, "bottle", turn, &[(time, turned)]);
    }
    values(
        &built,
        "bottle",
        size_across,
        &[
            (0.95, 1.0),
            (1.03, 0.88),
            (1.25, 1.0),
            (1.35, 1.0),
            (1.43, 0.88),
            (1.65, 1.0),
        ],
    );
    values(&built, "bottle", size_down, &[(1.03, 1.0), (1.43, 1.0)]);
    for (drop, later) in [("drop-0", 0.0), ("drop-1", 0.4)] {
        values(
            &built,
            drop,
            size,
            &[
                (0.0, 0.0),
                (0.95 + later, 0.0),
                (1.05 + later, 1.0),
                (1.33 + later, 0.0),
            ],
        );
        values(
            &built,
            drop,
            down,
            &[(1.05 + later, 0.0), (1.25 + later, 36.0)],
        );
    }
    values(
        &built,
        "sheet",
        down,
        &[
            (1.25, 0.0),
            (1.33, 2.0),
            (1.55, 0.0),
            (1.65, 0.0),
            (1.73, 2.0),
            (1.95, 0.0),
        ],
    );
}

#[test]
fn fold_closes_a_part_onto_its_pivot_line() {
    let built = blade_cleaned();
    values(
        &built,
        "sheet--part-flap",
        size_down,
        &[(2.35, 1.0), (2.55, 0.0)],
    );
    values(
        &built,
        "sheet--part-flap",
        size_across,
        &[(2.35, 1.0), (2.55, 1.0)],
    );
}

#[test]
fn wipe_strokes_hops_back_and_gives_the_subject_and_toss_throws_from_where_it_ended() {
    let built = blade_cleaned();
    for (time, offset_across, offset_down) in [
        (2.65, 0.0, 0.0),
        (3.0, -52.0, 0.0),
        (3.15, -26.0, -30.0),
        (3.3, 0.0, 0.0),
        (3.65, -52.0, 0.0),
        (3.7, -52.0, 0.0),
        (3.82, -46.0, -12.0),
        (4.25, -76.0, 110.0),
    ] {
        values(&built, "sheet", across, &[(time, offset_across)]);
        values(&built, "sheet", down, &[(time, offset_down)]);
    }
    values(
        &built,
        "sheet",
        turn,
        &[(3.7, 0.0), (3.82, -10.0), (4.25, -150.0)],
    );
    values(
        &built,
        "scalpel",
        across,
        &[
            (2.65, 0.0),
            (3.0, -2.0),
            (3.2, 0.0),
            (3.3, 0.0),
            (3.65, -2.0),
            (3.85, 0.0),
        ],
    );
    values(&built, "scalpel", down, &[(3.0, 0.0), (3.65, 0.0)]);
}

#[test]
fn twinkle_pops_glints_one_after_another_and_dims_each_once() {
    let built = blade_cleaned();
    values(
        &built,
        "glint-0",
        size,
        &[
            (3.95, 0.0),
            (4.13, 1.18),
            (4.27, 1.0),
            (4.45, 1.0),
            (4.6, 0.5),
            (4.75, 1.0),
        ],
    );
    values(&built, "glint-1", size, &[(4.09, 0.0), (4.74, 0.5)]);
    values(
        &built,
        "glint-2",
        size,
        &[(4.23, 0.0), (4.88, 0.5), (5.03, 1.0)],
    );
}

#[test]
fn a_slanted_wipe_gives_the_subject_along_its_stroke_and_ends_the_cloth_after_every_stroke() {
    let built = cleaned(&[(
        "wipe",
        &WIPED,
        (2.65, 4.35),
        Params::new()
            .with("stroke", [30.0, 40.0])
            .with("strokes", 3.0),
    )])
    .unwrap();
    values(
        &built,
        "scalpel",
        across,
        &[(2.95, 1.2), (4.15, 1.2), (4.35, 0.0)],
    );
    values(
        &built,
        "scalpel",
        down,
        &[(2.95, 1.6), (4.15, 1.6), (4.35, 0.0)],
    );
    values(
        &built,
        "sheet",
        across,
        &[(2.95, 30.0), (3.25, 0.0), (4.15, 30.0)],
    );
    values(
        &built,
        "sheet",
        down,
        &[(2.95, 40.0), (3.25, 0.0), (4.15, 40.0)],
    );
}

#[test]
fn cleaning_motions_refuse_a_step_shorter_than_their_beats() {
    let wiping = Params::new().with("stroke", [-52.0, 0.0]);
    for (motion, targets, beats, short, params) in [
        ("wet", &DROPS[..], 1.5, 1.4, wetting()),
        ("wipe", &WIPED[..], 0.51, 0.5, wiping),
        ("toss", &["sheet"][..], 0.13, 0.12, throwing()),
        ("twinkle", &GLINTS[..], 0.9, 0.8, Params::new()),
    ] {
        let staged =
            |length: f64| cleaned(&[(motion, targets, (1.0, 1.0 + length), params.clone())]);
        assert!(staged(beats).is_ok(), "{motion} on {beats} s");
        assert!(
            matches!(staged(short), Err(BuildError::Animation { .. })),
            "{motion} on {short} s"
        );
    }
}

#[test]
fn cleaning_motions_refuse_a_missing_or_impossible_parameter() {
    let wet_without = |name: &str| {
        ["from", "tilt", "fall"]
            .into_iter()
            .filter(|kept| *kept != name)
            .fold(Params::new(), |params, kept| match kept {
                "from" => params.with(kept, [150.0, -150.0]),
                _ => params.with(kept, 20.0),
            })
    };
    for (motion, targets, params) in [
        ("wet", &DROPS[..], wet_without("from")),
        ("wet", &DROPS[..], wet_without("tilt")),
        ("wet", &DROPS[..], wet_without("fall")),
        ("fold", &["sheet"][..], Params::new()),
        ("wipe", &WIPED[..], Params::new()),
        ("wipe", &WIPED[..], Params::new().with("stroke", [0.0, 0.0])),
        (
            "wipe",
            &WIPED[..],
            Params::new()
                .with("stroke", [-52.0, 0.0])
                .with("strokes", 1.5),
        ),
        (
            "toss",
            &["sheet"][..],
            Params::new().with("to", [-24.0, 110.0]),
        ),
        (
            "toss",
            &["sheet"][..],
            Params::new().with("back", [6.0, -12.0]),
        ),
        ("twinkle", &GLINTS[..], Params::new().with("stagger", -0.1)),
    ] {
        assert!(
            matches!(
                cleaned(&[(motion, targets, (1.0, 3.0), params)]),
                Err(BuildError::Animation { .. })
            ),
            "{motion}"
        );
    }
}

/// Builds a scene of 240 by 240 units and 5 s with a scalpel, a plant, a leaf and a filter,
/// playing `steps`.
fn harvested(steps: &[Step<'_>]) -> Result<Built<StandardScene>, BuildError> {
    photographed(
        &[
            ("scalpel", "scalpel", [150.0, 30.0]),
            ("plant", "nodder", [120.0, 200.0]),
            ("leaf", "tube", [60.0, 120.0]),
            ("filter", "tube", [100.0, 200.0]),
        ],
        steps,
    )
}

fn slicing() -> Params {
    Params::new()
        .with("reach", [-120.762_442, 93.499_277])
        .with("lean", -9.0)
        .with("press", [-6.867_897, 13.595_293])
        .with("dig", 3.0)
        .with("draw", [10.156_715, -6.564_385])
        .with("lift", [41.538_033, -40.728_881])
        .with("roll", 2.0)
}

fn kicking() -> Params {
    Params::new().with("part", "top").with("kick", -5.0)
}

fn catching() -> Params {
    Params::new()
        .with("by", [21.454_032, 37.761_29])
        .with("turn", 27.886_267)
        .with("give", 5.0)
}

/// The leaf cut off the plant, falling into the filter while the top of the plant springs back.
fn leaf_cut() -> Built<StandardScene> {
    let cut = 1.1 + SLICE_CUT;
    harvested(&[
        ("slice", &["scalpel"], (1.1, 3.09), slicing()),
        ("recoil", &["plant"], (cut, cut + 1.0), kicking()),
        ("catch", &["leaf", "filter"], (cut, cut + 0.7), catching()),
    ])
    .unwrap()
}

#[test]
fn slice_reaches_presses_draws_through_lifts_off_and_takes_the_blade_back() {
    let built = leaf_cut();
    near(SLICE_CUT, 1.14);
    poses(
        &built,
        "scalpel",
        &[
            (0.0, [0.0, 0.0, 0.0, 1.0]),
            (1.1, [0.0, 0.0, 0.0, 1.0]),
            (1.75, [-120.762_442, 93.499_277, -9.0, 1.0]),
            (1.95, [-127.630_339, 107.094_57, -6.0, 1.0]),
            (2.24, [-117.473_624, 100.530_185, -6.0, 1.0]),
            (2.4, [-75.935_591, 59.801_304, -4.0, 1.0]),
            (3.09, [0.0, 0.0, 0.0, 1.0]),
            (5.0, [0.0, 0.0, 0.0, 1.0]),
        ],
    );
}

#[test]
fn recoil_kicks_a_part_or_the_whole_instance_and_swings_it_back_four_times_smaller() {
    let built = leaf_cut();
    values(
        &built,
        "plant--part-top",
        turn,
        &[
            (2.24, 0.0),
            (2.36, -5.0),
            (2.58, 3.2),
            (2.8, -1.8),
            (3.02, 0.8),
            (3.24, 0.0),
        ],
    );
    assert!(!built.output.timeline().tracks["plant"].is_animated());
    let whole = harvested(&[(
        "recoil",
        &["plant"],
        (1.0, 1.52),
        Params::new().with("kick", 10.0),
    )])
    .unwrap();
    values(
        &whole,
        "plant",
        turn,
        &[
            (1.12, 10.0),
            (1.22, -6.4),
            (1.32, 3.6),
            (1.42, -1.6),
            (1.52, 0.0),
        ],
    );
}

#[test]
fn catch_lands_the_load_turned_rocks_it_and_gives_the_catcher_under_it() {
    let built = leaf_cut();
    let (by, turned) = ([21.454_032, 37.761_29], 27.886_267);
    poses(
        &built,
        "leaf",
        &[
            (2.24, [0.0, 0.0, 0.0, 1.0]),
            (2.54, [by[0], by[1], turned, 1.0]),
            (2.64, [by[0], by[1], turned + 5.0, 1.0]),
            (2.94, [by[0], by[1], turned, 1.0]),
            (5.0, [by[0], by[1], turned, 1.0]),
        ],
    );
    poses(
        &built,
        "filter",
        &[
            (2.54, [0.0, 0.0, 0.0, 1.0]),
            (2.64, [0.0, 5.0, 0.0, 1.0]),
            (2.94, [0.0, 0.0, 0.0, 1.0]),
        ],
    );
    let gentle = harvested(&[(
        "catch",
        &["leaf", "filter"],
        (1.0, 2.0),
        Params::new().with("by", [0.0, 40.0]),
    )])
    .unwrap();
    poses(
        &gentle,
        "leaf",
        &[(1.6, [0.0, 40.0, 0.0, 1.0]), (1.7, [0.0, 40.0, 5.0, 1.0])],
    );
    poses(&gentle, "filter", &[(1.7, [0.0, 3.0, 0.0, 1.0])]);
}

#[test]
fn cutting_motions_refuse_a_step_shorter_than_their_beats() {
    for (motion, targets, beats, params) in [
        ("slice", &["scalpel"][..], 1.3, slicing()),
        ("recoil", &["plant"][..], 0.12, kicking()),
        ("catch", &["leaf", "filter"][..], 0.4, catching()),
    ] {
        let staged =
            |length: f64| harvested(&[(motion, targets, (1.0, 1.0 + length), params.clone())]);
        assert!(
            staged(beats + 0.01).is_ok(),
            "{motion} on {beats} s and more"
        );
        assert!(
            matches!(staged(beats), Err(BuildError::Animation { .. })),
            "{motion} on {beats} s"
        );
    }
}

#[test]
fn cutting_motions_refuse_a_missing_parameter_or_part() {
    let slice_without = |name: &str| {
        ["reach", "press", "draw", "lift"]
            .into_iter()
            .filter(|kept| *kept != name)
            .fold(Params::new(), |params, kept| params.with(kept, [1.0, 1.0]))
    };
    for (motion, targets, params) in [
        ("slice", &["scalpel"][..], slice_without("reach")),
        ("slice", &["scalpel"][..], slice_without("press")),
        ("slice", &["scalpel"][..], slice_without("draw")),
        ("slice", &["scalpel"][..], slice_without("lift")),
        ("recoil", &["plant"][..], Params::new().with("part", "top")),
        (
            "catch",
            &["leaf", "filter"][..],
            Params::new().with("turn", 20.0),
        ),
    ] {
        assert!(
            matches!(
                harvested(&[(motion, targets, (1.0, 3.0), params)]),
                Err(BuildError::Animation { .. })
            ),
            "{motion}"
        );
    }
    assert!(matches!(
        harvested(&[("recoil", &["leaf"], (1.0, 3.0), kicking())]),
        Err(BuildError::MissingPart { kind: "part", .. })
    ));
}
