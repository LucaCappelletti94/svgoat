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
    AnimError, Animation, AnimationContext, BuildError, InstanceSpec, Join, MismatchPolicy,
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
    assert!(
        exit.parts.is_empty(),
        "slosh settles by the end of the move"
    );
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
            "slosh",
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

/// Whether a 3 second scene warns `OutOfBounds` for `jar` placed at `path[0]` and moved through
/// the rest of `path`, one second per leg from 1 s.
fn out_of_bounds(path: &[[f64; 2]], declare: fn(InstanceSpec) -> InstanceSpec) -> bool {
    let (registry, theme) = (registry(), theme());
    let mut scene = SceneBuilder::new("bounds", VIEW, Duration::from_secs(3), &registry, &theme)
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

#[test]
fn sequences_fade_on_mismatch_or_refuse() {
    let (registry, theme) = (registry(), theme());
    let first = SceneBuilder::new("a", VIEW, Duration::from_secs(2), &registry, &theme)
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
    assert_eq!(clean.output.offsets(), [0.0, 2.0]);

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
    assert_eq!((entry.rotate, entry.opacity), (30.0, 0.5));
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
        context.animate(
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
    let mut builder =
        SceneBuilder::new(identifier, VIEW, Duration::from_secs(2), &registry, &theme)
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
        "0%{opacity:0;",
        "12.5%{opacity:1;",
        "87.5%{opacity:1;",
        "100%{opacity:0;",
    ] {
        assert!(fade.contains(expected), "{expected} missing from {fade}");
    }
    let travel = keyframes_of(&svg, "svgoat-looped--jar");
    let transforms: Vec<(&str, &str)> = travel
        .split('}')
        .filter_map(|frame| frame.split_once("%{transform:"))
        .map(|(percent, rest)| (percent, rest.split(';').next().unwrap()))
        .collect();
    let at = |percent: &str| {
        transforms
            .iter()
            .find(|(time, _)| *time == percent)
            .unwrap_or_else(|| panic!("no {percent}% in {travel}"))
            .1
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
    let document = roxmltree::Document::parse(&held).unwrap();
    let group = document
        .descendants()
        .find(|node| node.attribute("id") == Some("svgoat-held--scene--seam"))
        .unwrap();
    assert_eq!(
        group.attribute("class"),
        None,
        "a seam without fade only holds"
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
    let builder = SceneBuilder::new("round", VIEW, Duration::from_secs(2), &registry, &theme)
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
