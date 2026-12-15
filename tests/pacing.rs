//! How a scene paces what it shows, raising `Resting`, `Recurring`, `Waiting` and `Rushed`.

use core::time::Duration;
use svgoat_test_support::theme::{MECHANICS, ThemeFixture};

use svgoat::state::PartState;
use svgoat::{
    Allowances, BuildError, Built, Composite, CompositeStep, DiagnosticCode, InstanceSpec,
    Mechanics, Params, Rect, Registry, Scene, SceneBuilder, StandardScene, StepSpec, SvgAsset,
    Theme,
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

/// A square sliding 100 units over `sliding` and a wheel turning `turns` times over `turning`,
/// both at one speed, in a scene lasting `lasts` seconds.
fn paced<'a>(
    registry: &'a Registry,
    theme: &'a Theme,
    lasts: f64,
    sliding: (f64, f64),
    turning: (f64, f64),
    turns: f64,
) -> SceneBuilder<'a> {
    SceneBuilder::new(
        "paced",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(lasts),
        registry,
        theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance("wheel", "wheel", [120.0, 150.0])
    .step(
        "tween",
        &["square"],
        sliding.0,
        sliding.1,
        Params::new()
            .with("translate", [100.0, 0.0])
            .with("easing", "linear"),
    )
    .step(
        "tween",
        &["wheel"],
        turning.0,
        turning.1,
        Params::new()
            .with("rotate", 360.0 * turns)
            .with("easing", "linear"),
    )
}

/// The scene resting for 4.5 of its 8 seconds and turning the wheel six times alike.
fn dragging<'a>(registry: &'a Registry, theme: &'a Theme) -> SceneBuilder<'a> {
    paced(registry, theme, 8.0, (0.5, 1.0), (3.0, 6.0), 6.0)
}

/// Seconds between which each diagnostic of `code` lies, with its message.
fn raised(built: &Built<StandardScene>, code: DiagnosticCode) -> Vec<(f64, f64, &str)> {
    built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == code)
        .map(|diagnostic| {
            let (from, to) = diagnostic
                .location
                .time
                .expect("The diagnostic names its seconds.");
            (from, to, diagnostic.message.as_str())
        })
        .collect()
}

/// Whether `found` holds exactly the spans of `expected`, each within a thirtieth of a second.
fn spans(found: &[(f64, f64, &str)], expected: &[(f64, f64)]) -> bool {
    found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|((from, to, _), (start, end))| {
                (from - start).abs() < 0.034 && (to - end).abs() < 0.034
            })
}

#[test]
fn rests_past_the_allowance_raise_resting_with_the_excess() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = dragging(&registry, &theme).build().unwrap();
    let rests = raised(&built, DiagnosticCode::Resting);
    assert!(spans(&rests, &[(1.0, 3.0), (6.0, 8.0)]), "{rests:?}");
    assert!(rests[0].2.contains("2.00 s"), "{}", rests[0].2);
    assert!(rests[0].2.contains("1.50 s over"), "{}", rests[0].2);
}

#[test]
fn motion_that_repeats_pictures_shown_before_raises_recurring() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = dragging(&registry, &theme).build().unwrap();
    let recurrences = raised(&built, DiagnosticCode::Recurring);
    assert!(spans(&recurrences, &[(3.5, 6.0)]), "{recurrences:?}");
    assert!(
        recurrences[0].2.contains("2.00 s over"),
        "{}",
        recurrences[0].2
    );
}

#[test]
fn a_scene_that_keeps_its_beat_raises_neither() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = paced(&registry, &theme, 1.5, (0.2, 0.7), (0.8, 1.3), 1.0)
        .build()
        .unwrap();
    assert_eq!(raised(&built, DiagnosticCode::Resting), []);
    assert_eq!(raised(&built, DiagnosticCode::Recurring), []);
}

#[test]
fn a_turn_at_a_speed_off_the_sampling_grid_still_recurs() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = paced(&registry, &theme, 4.0, (0.0, 0.2), (0.2, 4.0), 7.3)
        .build()
        .unwrap();
    let recurrences = raised(&built, DiagnosticCode::Recurring);
    let first_turn = 0.2 + 3.8 / 7.3;
    assert!(spans(&recurrences, &[(first_turn, 4.0)]), "{recurrences:?}");
}

#[test]
fn stated_allowances_replace_the_defaults() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = dragging(&registry, &theme)
        .allowances(Allowances {
            rest: Duration::from_secs(2),
            recurrence: Duration::from_secs(3),
            ..Allowances::default()
        })
        .build()
        .unwrap();
    assert_eq!(raised(&built, DiagnosticCode::Resting), []);
    assert_eq!(raised(&built, DiagnosticCode::Recurring), []);
}

#[test]
fn a_hold_step_grants_the_time_it_spans() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = dragging(&registry, &theme)
        .step("hold", &[], 1.2, 2.8, Params::new())
        .step("hold", &[], 3.5, 6.0, Params::new())
        .build()
        .unwrap();
    let rests = raised(&built, DiagnosticCode::Resting);
    assert!(spans(&rests, &[(6.0, 8.0)]), "{rests:?}");
    assert_eq!(raised(&built, DiagnosticCode::Recurring), []);
}

#[test]
fn a_hold_step_names_no_instance() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let error = dragging(&registry, &theme)
        .step("hold", &["wheel"], 1.0, 3.0, Params::new())
        .build()
        .unwrap_err();
    assert!(
        matches!(&error, BuildError::Animation { animation, .. } if animation == "hold"),
        "{error}"
    );
}

#[test]
fn a_hold_step_takes_no_param() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let error = dragging(&registry, &theme)
        .step("hold", &[], 1.0, 3.0, Params::new().with("for", 1.0))
        .build()
        .unwrap_err();
    assert!(
        matches!(&error, BuildError::Animation { animation, .. } if animation == "hold"),
        "{error}"
    );
}

#[test]
fn what_turns_out_of_the_frame_ends_no_rest() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = SceneBuilder::new(
        "framed",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(8),
        &registry,
        &theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance("wheel", "wheel", [120.0, 150.0])
    .camera("square", 4.0)
    .step(
        "tween",
        &["wheel"],
        3.0,
        6.0,
        Params::new().with("rotate", 2160.0),
    )
    .build()
    .unwrap();
    let rests = raised(&built, DiagnosticCode::Resting);
    assert!(spans(&rests, &[(0.0, 8.0)]), "{rests:?}");
}

#[test]
fn what_turns_fixed_to_the_frame_ends_a_rest_the_camera_zooms_away_from() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = SceneBuilder::new(
        "framed",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(8),
        &registry,
        &theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance_spec(InstanceSpec::new("wheel", "wheel", [120.0, 150.0]).fixed())
    .camera("square", 4.0)
    .step(
        "tween",
        &["wheel"],
        3.0,
        6.0,
        Params::new().with("rotate", 2160.0),
    )
    .build()
    .unwrap();
    let rests = raised(&built, DiagnosticCode::Resting);
    assert!(spans(&rests, &[(0.0, 3.0), (6.0, 8.0)]), "{rests:?}");
}

#[test]
fn what_turns_unseen_ends_no_rest() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = dragging(&registry, &theme)
        .step(
            "fade",
            &["wheel"],
            0.0,
            0.0,
            Params::new().with("from", 0.0).with("to", 0.0),
        )
        .build()
        .unwrap();
    let rests = raised(&built, DiagnosticCode::Resting);
    assert!(spans(&rests, &[(1.0, 8.0)]), "{rests:?}");
}

#[test]
fn a_camera_that_moves_ends_a_rest() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = dragging(&registry, &theme)
        .step(
            "camera",
            &["wheel"],
            1.5,
            2.5,
            Params::new().with("zoom", 2.0).with("easing", "linear"),
        )
        .build()
        .unwrap();
    let rests = raised(&built, DiagnosticCode::Resting);
    assert!(spans(&rests, &[(6.0, 8.0)]), "{rests:?}");
}

/// The square sliding until 0.5 s and the wheel turning a quarter from 0.5 s to 2.5 s, of a scene
/// of 3 s, the turn aesthetic when `aesthetic`.
fn lid_first(registry: &Registry, theme: &Theme, aesthetic: bool) -> Built<StandardScene> {
    let builder = paced(registry, theme, 3.0, (0.0, 0.5), (0.5, 0.5), 0.0);
    let turn = Params::new().with("rotate", 90.0).with("easing", "linear");
    let builder = if aesthetic {
        builder.aesthetic_step("tween", &["wheel"], 0.5, 2.5, turn)
    } else {
        builder.step("tween", &["wheel"], 0.5, 2.5, turn)
    };
    builder.build().unwrap()
}

#[test]
fn an_aesthetic_step_played_alone_ends_no_rest() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let aesthetic = lid_first(&registry, &theme, true);
    let rests = raised(&aesthetic, DiagnosticCode::Resting);
    assert!(spans(&rests, &[(0.5, 3.0)]), "{rests:?}");
    let told = lid_first(&registry, &theme, false);
    assert_eq!(raised(&told, DiagnosticCode::Resting), []);
}

#[test]
fn an_aesthetic_step_played_with_one_that_tells_raises_nothing() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = paced(&registry, &theme, 2.5, (0.0, 2.5), (0.0, 0.0), 0.0)
        .aesthetic_step(
            "tween",
            &["wheel"],
            0.0,
            2.5,
            Params::new().with("rotate", 90.0),
        )
        .build()
        .unwrap();
    assert_eq!(raised(&built, DiagnosticCode::Resting), []);
    assert_eq!(raised(&built, DiagnosticCode::Recurring), []);
}

#[test]
fn a_liquid_sloshing_once_its_container_stops_ends_no_rest() {
    let registry = Registry::standard();
    let theme = ThemeFixture {
        roles: &[("liquid", "#7039D0", None)],
        ..MECHANICS
    }
    .build();
    let built = SceneBuilder::new(
        "jolt",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("bottle", "bottle", [120.0, 210.0])
            .scale(1.8)
            .slot("liquid", "liquid")
            .part(
                "liquid",
                PartState {
                    scale_y: 0.6,
                    ..PartState::default()
                },
            ),
    )
    .step(
        "move",
        &["bottle"],
        0.2,
        0.4,
        Params::new().with("by", [30.0, 0.0]),
    )
    .build()
    .unwrap();
    let surface = &built.output.timeline().tracks["bottle--surface-liquid"];
    assert_ne!(surface.outline_at(0.4), surface.outline_at(2.0));
    let rests = raised(&built, DiagnosticCode::Resting);
    assert!(spans(&rests, &[(0.4, 4.0)]), "{rests:?}");
}

#[test]
fn a_body_falling_once_released_ends_a_rest_until_it_lies_still() {
    let mut registry = registry();
    registry.register_asset(
        "slab",
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 20">
<circle id="anchor-origin" cx="100" cy="10" r="1"/><rect x="0" y="4" width="200" height="12" fill="role:ink"/></svg>"#,
        )
        .expect("The slab parses."),
    );
    let theme = MECHANICS.build();
    let built = SceneBuilder::new(
        "drop",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("slab", "slab", [120.0, 220.0]).mechanics(Mechanics::default()),
    )
    .instance_spec(
        InstanceSpec::new("square", "square", [120.0, 40.0])
            .mechanics(Mechanics::default().restitution(0.6)),
    )
    .step("release", &["square"], 0.0, 0.0, Params::new())
    .build()
    .unwrap();
    let track = &built.output.timeline().tracks["square"];
    let rested = track.pose_at(4.0);
    let lies_still = (0..=120)
        .map(|sample| f64::from(sample) / 30.0)
        .rev()
        .find(|&time| {
            let pose = track.pose_at(time);
            (pose.translate_x - rested.translate_x).abs() > 0.02 * 240.0
                || (pose.translate_y - rested.translate_y).abs() > 0.02 * 240.0
                || (pose.rotate - rested.rotate).abs() > 2.0
        })
        .expect("The square falls.")
        + 1.0 / 30.0;
    let rests = raised(&built, DiagnosticCode::Resting);
    assert!(
        spans(&rests, &[(lies_still, 4.0)]),
        "{rests:?} {lies_still}"
    );
}

/// The messages of every `Waiting` note of `built`.
fn waiting(built: &Built<StandardScene>) -> Vec<&str> {
    built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == DiagnosticCode::Waiting)
        .map(|diagnostic| diagnostic.message.as_str())
        .collect()
}

#[test]
fn two_telling_steps_on_instances_apart_keep_their_order() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = paced(&registry, &theme, 8.0, (0.5, 1.0), (1.0, 4.0), 6.0)
        .build()
        .unwrap();
    assert_eq!(waiting(&built), [] as [&str; 0]);
}

#[test]
fn a_telling_step_waiting_for_an_aesthetic_one_on_an_instance_apart_could_start_with_it() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = paced(&registry, &theme, 8.0, (0.0, 0.0), (1.0, 4.0), 6.0)
        .aesthetic_step(
            "tween",
            &["square"],
            0.5,
            1.0,
            Params::new().with("translate", [100.0, 0.0]),
        )
        .build()
        .unwrap();
    assert_eq!(
        waiting(&built),
        ["step 1 waits for step 2 to end though it could start with it at 0.50 s"]
    );
}

/// The square sliding by `by` from 0 s to 1 s, then the wheel and the square stepped with `then`
/// from 1 s to 2 s, the wheel aesthetically when `aesthetic`.
fn slid_then(
    registry: &Registry,
    theme: &Theme,
    by: [f64; 2],
    then: Params,
    aesthetic: bool,
) -> Vec<String> {
    let builder = SceneBuilder::new(
        "chained",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        registry,
        theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance("wheel", "wheel", [120.0, 150.0])
    .step(
        "tween",
        &["square"],
        0.0,
        1.0,
        Params::new().with("translate", by),
    );
    let builder = if aesthetic {
        builder.aesthetic_step("tween", &["wheel"], 1.0, 2.0, then.clone())
    } else {
        builder.step("tween", &["wheel"], 1.0, 2.0, then.clone())
    };
    let built = builder
        .step("tween", &["square"], 1.0, 2.0, then)
        .build()
        .unwrap();
    waiting(&built).into_iter().map(str::to_owned).collect()
}

#[test]
fn a_step_composing_with_the_one_before_on_its_instance_could_start_with_it() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let notes = slid_then(
        &registry,
        &theme,
        [20.0, 0.0],
        Params::new().with("rotate", 90.0),
        false,
    );
    assert_eq!(
        notes,
        ["step 2 waits for step 0 to end though it could start with it at 0.00 s"]
    );
}

#[test]
fn a_step_driving_what_the_one_before_drives_waits_for_it() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let notes = slid_then(
        &registry,
        &theme,
        [20.0, 0.0],
        Params::new().with("translate", [20.0, 0.0]),
        false,
    );
    assert_eq!(notes, [] as [String; 0]);
}

#[test]
fn an_aesthetic_step_on_an_instance_the_one_before_never_meets_could_start_with_it() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let notes = slid_then(
        &registry,
        &theme,
        [20.0, 0.0],
        Params::new().with("rotate", 90.0),
        true,
    );
    assert_eq!(
        notes,
        [
            "step 1 waits for step 0 to end though it could start with it at 0.00 s",
            "step 2 waits for step 0 to end though it could start with it at 0.00 s",
        ]
    );
}

#[test]
fn an_aesthetic_step_on_an_instance_the_one_before_reaches_waits_for_it() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let notes = slid_then(
        &registry,
        &theme,
        [80.0, 90.0],
        Params::new().with("rotate", 90.0),
        true,
    );
    assert_eq!(
        notes,
        ["step 2 waits for step 0 to end though it could start with it at 0.00 s"]
    );
}

#[test]
fn a_step_on_what_the_one_before_carries_could_start_with_it() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let carried = InstanceSpec::new("wheel", "wheel", [0.0, 0.0]).attach("square", "origin");
    let built = SceneBuilder::new(
        "carried",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance("square", "square", [60.0, 120.0])
    .instance_spec(carried)
    .step(
        "tween",
        &["square"],
        0.0,
        1.0,
        Params::new().with("translate", [100.0, 0.0]),
    )
    .step(
        "tween",
        &["wheel"],
        1.0,
        2.0,
        Params::new().with("rotate", 180.0),
    )
    .build()
    .unwrap();
    assert_eq!(
        waiting(&built),
        ["step 1 waits for step 0 to end though it could start with it at 0.00 s"]
    );
}

/// The messages of every `Rushed` warning of `built`.
fn rushed(built: &Built<StandardScene>) -> Vec<&str> {
    built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == DiagnosticCode::Rushed)
        .map(|diagnostic| diagnostic.message.as_str())
        .collect()
}

/// The square sliding from 0 s to 1 s, then `then` stepping `target` from `start` to 2 s, in a
/// scene of 2.5 s.
fn followed_by(
    registry: &Registry,
    theme: &Theme,
    target: &str,
    start: f64,
    aesthetic: bool,
) -> Vec<String> {
    let builder = SceneBuilder::new(
        "followed",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(2.5),
        registry,
        theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance("wheel", "wheel", [120.0, 150.0])
    .step(
        "tween",
        &["square"],
        0.0,
        1.0,
        Params::new().with("translate", [20.0, 0.0]),
    );
    let turn = Params::new().with("rotate", 90.0);
    let builder = if aesthetic {
        builder.aesthetic_step("tween", &[target], start, 2.0, turn)
    } else {
        builder.step("tween", &[target], start, 2.0, turn)
    };
    let built = builder.build().unwrap();
    rushed(&built).into_iter().map(str::to_owned).collect()
}

#[test]
fn a_step_elsewhere_inside_the_grace_raises_rushed() {
    let (registry, theme) = (registry(), MECHANICS.build());
    assert_eq!(
        followed_by(&registry, &theme, "wheel", 1.2, false),
        ["step 1 starts 0.20 s after step 0 ends, 0.30 s inside its grace of 0.50 s"]
    );
    assert_eq!(
        followed_by(&registry, &theme, "wheel", 1.5, false),
        [] as [String; 0]
    );
}

#[test]
fn a_step_on_what_the_eye_follows_owes_the_shorter_grace() {
    let (registry, theme) = (registry(), MECHANICS.build());
    assert_eq!(
        followed_by(&registry, &theme, "square", 1.35, false),
        [] as [String; 0]
    );
    assert_eq!(
        followed_by(&registry, &theme, "square", 1.1, false),
        ["step 1 starts 0.10 s after step 0 ends, 0.20 s inside its grace of 0.30 s"]
    );
}

#[test]
fn an_aesthetic_step_may_play_inside_the_grace() {
    let (registry, theme) = (registry(), MECHANICS.build());
    assert_eq!(
        followed_by(&registry, &theme, "wheel", 1.0, true),
        [] as [String; 0]
    );
}

#[test]
fn a_camera_moving_inside_the_grace_raises_rushed() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = paced(&registry, &theme, 2.5, (0.0, 1.0), (0.0, 0.0), 0.0)
        .step(
            "camera",
            &["square"],
            1.1,
            2.0,
            Params::new().with("zoom", 2.0),
        )
        .build()
        .unwrap();
    assert_eq!(
        rushed(&built),
        ["step 2 starts 0.10 s after step 0 ends, 0.40 s inside its grace of 0.50 s"]
    );
}

const SIGN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 20">
<text x="4" y="14" font-size="10" fill="role:ink">25.0 °C</text><circle id="anchor-origin" cx="30" cy="10" r="1"/></svg>"#;

/// A sign of seven characters fading in from 0 s to 0.5 s, stating `characters` in place of its
/// own, and the square sliding from 1 s to 1.5 s.
fn read_then_slid(characters: Option<usize>) -> Vec<String> {
    let mut registry = registry();
    registry.register_asset("sign", SvgAsset::parse(SIGN).expect("The sign parses."));
    let theme = MECHANICS.build();
    let built = SceneBuilder::new(
        "read",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance("sign", "sign", [160.0, 200.0])
    .step_spec(StepSpec {
        animation: "fade".to_owned(),
        targets: vec!["sign".to_owned()],
        params: Params::new().with("from", 0.0).with("to", 1.0),
        start: 0.0,
        end: 0.5,
        aesthetic: false,
        characters,
    })
    .step(
        "tween",
        &["square"],
        1.0,
        1.5,
        Params::new().with("translate", [20.0, 0.0]),
    )
    .build()
    .unwrap();
    rushed(&built).into_iter().map(str::to_owned).collect()
}

#[test]
fn text_a_step_brings_into_view_owes_its_reading_time() {
    assert_eq!(
        read_then_slid(None),
        ["step 1 starts 0.50 s after step 0 ends, 0.33 s inside its grace of 0.83 s"]
    );
    assert_eq!(
        read_then_slid(Some(40)),
        ["step 1 starts 0.50 s after step 0 ends, 1.50 s inside its grace of 2.00 s"]
    );
}

const LABEL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 40">
<g id="part-flap"><rect width="60" height="20" fill="role:paper"/><text x="4" y="14" font-size="10" fill="role:ink">25.0 °C</text></g>
<circle id="anchor-pivot-flap" cx="0" cy="20" r="1"/><circle id="anchor-axis-flap" cx="60" cy="20" r="1"/>
<circle id="anchor-origin" cx="30" cy="20" r="1"/></svg>"#;

#[test]
fn turning_over_a_part_brings_none_of_its_text_into_view() {
    let mut registry = registry();
    registry.register_asset("label", SvgAsset::parse(LABEL).expect("The label parses."));
    let theme = MECHANICS.build();
    let built = SceneBuilder::new(
        "turned",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance("label", "label", [160.0, 200.0])
    .step(
        "tween",
        &["label"],
        0.0,
        1.0,
        Params::new()
            .with("part", "flap")
            .with("scale", [1.0, -1.0])
            .with("easing", "linear"),
    )
    .step(
        "tween",
        &["square"],
        1.6,
        2.0,
        Params::new().with("translate", [20.0, 0.0]),
    )
    .build()
    .unwrap();
    assert!(
        built
            .output
            .timeline()
            .tracks
            .contains_key("label--part-flap--flip")
    );
    assert_eq!(rushed(&built), [] as [&str; 0]);
}

#[test]
fn text_shown_elsewhere_while_a_step_plays_owes_it_no_reading_time() {
    let mut registry = registry();
    registry.register_asset("sign", SvgAsset::parse(SIGN).expect("The sign parses."));
    let theme = MECHANICS.build();
    let built = SceneBuilder::new(
        "beside",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance("wheel", "wheel", [120.0, 150.0])
    .instance("sign", "sign", [160.0, 200.0])
    .step(
        "tween",
        &["square"],
        0.0,
        1.0,
        Params::new().with("translate", [20.0, 0.0]),
    )
    .aesthetic_step(
        "fade",
        &["sign"],
        0.0,
        1.0,
        Params::new().with("from", 0.0).with("to", 1.0),
    )
    .step(
        "tween",
        &["wheel"],
        1.6,
        2.0,
        Params::new().with("rotate", 90.0),
    )
    .build()
    .unwrap();
    assert_eq!(rushed(&built), [] as [&str; 0]);
}

const NOTICE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 20">
<text x="4" y="14" font-size="10" fill="role:ink">Spin it at 4000 rpm for ten minutes then let it rest</text><circle id="anchor-origin" cx="100" cy="10" r="1"/></svg>"#;

/// A composite fading a notice of 52 characters in over its first beat and sliding the square
/// over its second, called from 0 s to 1 s stating `characters`, then the wheel turning from
/// 1.5 s.
fn revealed_then_turned(characters: Option<usize>) -> Vec<String> {
    let mut registry = registry();
    registry.register_asset(
        "notice",
        SvgAsset::parse(NOTICE).expect("The notice parses."),
    );
    let inner = |animation: &str, role: &str, params: Params, start: f64, end: f64| CompositeStep {
        animation: animation.to_owned(),
        roles: vec![role.to_owned()],
        params,
        start,
        end,
    };
    registry.register_composite(
        "reveal",
        Composite {
            roles: vec!["notice".to_owned(), "item".to_owned()],
            beats: 2.0,
            params: Params::new(),
            steps: vec![
                inner(
                    "fade",
                    "notice",
                    Params::new().with("from", 0.0).with("to", 1.0),
                    0.0,
                    1.0,
                ),
                inner(
                    "tween",
                    "item",
                    Params::new().with("translate", [20.0, 0.0]),
                    1.0,
                    2.0,
                ),
            ],
        },
    );
    let theme = MECHANICS.build();
    let built = SceneBuilder::new(
        "revealed",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance("square", "square", [40.0, 60.0])
    .instance("wheel", "wheel", [120.0, 150.0])
    .instance("notice", "notice", [120.0, 220.0])
    .step_spec(StepSpec {
        animation: "reveal".to_owned(),
        targets: vec!["notice".to_owned(), "square".to_owned()],
        params: Params::new(),
        start: 0.0,
        end: 1.0,
        aesthetic: false,
        characters,
    })
    .step(
        "tween",
        &["wheel"],
        1.5,
        2.0,
        Params::new().with("rotate", 90.0),
    )
    .build()
    .unwrap();
    rushed(&built).into_iter().map(str::to_owned).collect()
}

#[test]
fn a_composite_stating_its_characters_replaces_the_text_of_every_inner_step() {
    assert_eq!(
        revealed_then_turned(None),
        ["step 1 starts 1.00 s after step 0 ends, 1.60 s inside its grace of 2.60 s"]
    );
    assert_eq!(revealed_then_turned(Some(0)), [] as [String; 0]);
}
