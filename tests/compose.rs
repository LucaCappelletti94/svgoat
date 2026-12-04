//! End-to-end composition on a synthetic asset set.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use svgoat::diagnostic::DiagnosticCode;
use svgoat::scene::DisplayStyle;
use svgoat::state::DifferenceKind;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{
    BuildError, InstanceSpec, MismatchPolicy, Params, PlaceholderSpec, Rect, RenderCtx, Scene,
    SceneBuilder, SequenceBuilder, SvgAsset, Theme, Value, Values,
};

const JAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" data-default-state="open">
  <defs><clipPath id="inside"><rect x="4" y="12" width="32" height="46"/></clipPath></defs>
  <g clip-path="url(#inside)"><g id="part-liquid"><rect x="4" y="30" width="32" height="28" fill="slot:content"/></g></g>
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
        svg.contains("url(#jar-inside)"),
        "asset ids are prefixed per instance"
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
}
