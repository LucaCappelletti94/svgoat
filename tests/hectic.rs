//! A scene too hectic to follow raises `Brief`, `Speeding` or `Crowded`.

use core::time::Duration;
use svgoat_test_support::theme::MECHANICS;

use svgoat::{
    Built, Composite, CompositeStep, DiagnosticCode, InstanceSpec, Params, Rect, Registry,
    SceneBuilder, StandardScene, SvgAsset, Theme,
};

const SQUARE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-10 -10 20 20">
<rect x="-10" y="-10" width="20" height="20" fill="role:ink"/><circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#;

const WHEEL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-30 -30 60 60">
<circle cx="0" cy="0" r="30" fill="role:ink"/><path d="M0 0L0 -26" fill="none" stroke="role:paper" stroke-width="4"/>
<circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#;

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset(
        "square",
        SvgAsset::parse(SQUARE).expect("The square parses."),
    );
    registry.register_asset("wheel", SvgAsset::parse(WHEEL).expect("The wheel parses."));
    registry
}

/// A square and a wheel in a frame 240 units wide, for 2 seconds.
fn stage<'a>(registry: &'a Registry, theme: &'a Theme) -> SceneBuilder<'a> {
    SceneBuilder::new(
        "hectic",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        registry,
        theme,
    )
    .instance("square", "square", [20.0, 60.0])
    .instance("wheel", "wheel", [120.0, 160.0])
}

/// The messages of every diagnostic of `built` of code `code`.
fn raised(built: &Built<StandardScene>, code: DiagnosticCode) -> Vec<&str> {
    built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == code)
        .map(|diagnostic| diagnostic.message.as_str())
        .collect()
}

/// A slide of the square by `by` units from `start` to `end` seconds, at one speed.
fn slide(by: f64) -> Params {
    Params::new()
        .with("translate", [by, 0.0])
        .with("easing", "linear")
}

/// A turn of `degrees`, at one speed.
fn turn(degrees: f64) -> Params {
    Params::new()
        .with("rotate", degrees)
        .with("easing", "linear")
}

/// Registers `name` as slides of its one role by 20 units over the beats of `spans`, out of
/// `beats`.
fn slides(registry: &mut Registry, name: &str, beats: f64, spans: &[(f64, f64)]) {
    registry.register_composite(
        name,
        Composite {
            roles: vec!["mover".to_owned()],
            beats,
            params: Params::new(),
            steps: spans
                .iter()
                .map(|&(start, end)| CompositeStep {
                    animation: "tween".to_owned(),
                    roles: vec!["mover".to_owned()],
                    params: slide(20.0),
                    start,
                    end,
                })
                .collect(),
        },
    );
}

#[test]
fn a_step_shorter_than_the_eye_follows_raises_brief() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let short = stage(&registry, &theme)
        .step("tween", &["square"], 0.0, 0.2, slide(20.0))
        .build()
        .unwrap();
    assert_eq!(
        raised(&short, DiagnosticCode::Brief),
        ["step 0 lasts 0.20 s, 0.10 s under the least of 0.30 s"]
    );
    let enough = stage(&registry, &theme)
        .step("tween", &["square"], 0.0, 0.3, slide(20.0))
        .build()
        .unwrap();
    assert_eq!(raised(&enough, DiagnosticCode::Brief), [] as [&str; 0]);
}

#[test]
fn a_step_taking_no_time_is_brief_only_when_something_jumps() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let jump = stage(&registry, &theme)
        .step("tween", &["square"], 1.0, 1.0, slide(60.0))
        .build()
        .unwrap();
    assert_eq!(
        raised(&jump, DiagnosticCode::Brief),
        ["step 0 lasts 0.00 s, 0.30 s under the least of 0.30 s"]
    );
    assert_eq!(raised(&jump, DiagnosticCode::Speeding), [] as [&str; 0]);
    let cut = stage(&registry, &theme)
        .step(
            "fade",
            &["square"],
            1.0,
            1.0,
            Params::new().with("from", 1.0).with("to", 0.0),
        )
        .build()
        .unwrap();
    assert_eq!(raised(&cut, DiagnosticCode::Brief), [] as [&str; 0]);
}

#[test]
fn a_composite_is_brief_by_its_shortest_inner_step() {
    let (mut registry, theme) = (registry(), MECHANICS.build());
    slides(&mut registry, "twitch", 10.0, &[(0.0, 2.0), (2.0, 3.0)]);
    let built = stage(&registry, &theme)
        .step("twitch", &["square"], 0.0, 1.0, Params::new())
        .build()
        .unwrap();
    assert_eq!(
        raised(&built, DiagnosticCode::Brief),
        ["step 0 lasts 0.10 s, 0.20 s under the least of 0.30 s"]
    );
}

#[test]
fn a_drawing_crossing_the_screen_faster_than_the_eye_tracks_raises_speeding() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let fast = stage(&registry, &theme)
        .step("tween", &["square"], 0.0, 0.5, slide(200.0))
        .build()
        .unwrap();
    assert_eq!(
        raised(&fast, DiagnosticCode::Speeding),
        ["square crosses the screen at 1.67 view widths a second, over the allowance of 1.00"]
    );
    let calm = stage(&registry, &theme)
        .step("tween", &["square"], 0.0, 1.0, slide(200.0))
        .build()
        .unwrap();
    assert_eq!(raised(&calm, DiagnosticCode::Speeding), [] as [&str; 0]);
}

#[test]
fn a_wheel_turning_in_place_speeds_by_its_rim() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let spinning = stage(&registry, &theme)
        .step("tween", &["wheel"], 0.0, 0.5, turn(360.0))
        .build()
        .unwrap();
    assert_eq!(raised(&spinning, DiagnosticCode::Speeding).len(), 1);
    let turning = stage(&registry, &theme)
        .step("tween", &["wheel"], 0.0, 1.0, turn(360.0))
        .build()
        .unwrap();
    assert_eq!(raised(&turning, DiagnosticCode::Speeding), [] as [&str; 0]);
}

#[test]
fn particles_an_indicator_draws_never_speed() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = stage(&registry, &theme)
        .step(
            "cold",
            &["square"],
            0.0,
            2.0,
            Params::new().with("intensity", 1.0),
        )
        .build()
        .unwrap();
    assert_eq!(raised(&built, DiagnosticCode::Speeding), [] as [&str; 0]);
}

#[test]
fn aesthetic_steps_may_be_brief_fast_and_at_once() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = stage(&registry, &theme)
        .aesthetic_step("tween", &["square"], 0.0, 0.1, slide(200.0))
        .step("tween", &["wheel"], 0.0, 1.0, turn(90.0))
        .build()
        .unwrap();
    for code in [
        DiagnosticCode::Brief,
        DiagnosticCode::Speeding,
        DiagnosticCode::Crowded,
    ] {
        assert_eq!(raised(&built, code), [] as [&str; 0], "{code:?}");
    }
}

#[test]
fn two_telling_steps_on_instances_apart_at_once_raise_crowded() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let crowded = stage(&registry, &theme)
        .step("tween", &["square"], 0.0, 1.0, slide(20.0))
        .step("tween", &["wheel"], 0.0, 1.0, turn(90.0))
        .build()
        .unwrap();
    assert_eq!(
        raised(&crowded, DiagnosticCode::Crowded),
        [
            "steps 0 and 1 play at once on instances apart for 1.00 s, 0.70 s past the handoff of 0.30 s"
        ]
    );
    let handed = stage(&registry, &theme)
        .step("tween", &["square"], 0.0, 1.0, slide(20.0))
        .step("tween", &["wheel"], 0.8, 1.8, turn(90.0))
        .build()
        .unwrap();
    assert_eq!(raised(&handed, DiagnosticCode::Crowded), [] as [&str; 0]);
}

#[test]
fn steps_holding_one_focus_play_at_once() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let together = stage(&registry, &theme)
        .step("tween", &["square"], 0.0, 1.0, slide(20.0))
        .step("tween", &["square"], 0.0, 1.0, turn(90.0))
        .build()
        .unwrap();
    assert_eq!(raised(&together, DiagnosticCode::Crowded), [] as [&str; 0]);
    let carried = SceneBuilder::new(
        "carried",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance("square", "square", [60.0, 120.0])
    .instance_spec(InstanceSpec::new("wheel", "wheel", [0.0, 0.0]).attach("square", "origin"))
    .step("tween", &["square"], 0.0, 1.0, slide(20.0))
    .step("tween", &["wheel"], 0.0, 1.0, turn(90.0))
    .build()
    .unwrap();
    assert_eq!(raised(&carried, DiagnosticCode::Crowded), [] as [&str; 0]);
}

#[test]
fn steps_crowding_more_than_once_report_their_longest_overlap() {
    let (mut registry, theme) = (registry(), MECHANICS.build());
    slides(&mut registry, "twice", 4.0, &[(0.0, 1.0), (1.0, 4.0)]);
    let built = stage(&registry, &theme)
        .step("twice", &["square"], 0.0, 2.0, Params::new())
        .step("tween", &["wheel"], 0.0, 2.0, turn(90.0))
        .build()
        .unwrap();
    assert_eq!(
        raised(&built, DiagnosticCode::Crowded),
        [
            "steps 0 and 1 play at once on instances apart for 1.50 s, 1.20 s past the handoff of 0.30 s"
        ]
    );
}
