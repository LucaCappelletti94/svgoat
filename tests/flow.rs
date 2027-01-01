//! Liquid leaves a container through its open mouth or a tool through its tip, and lands in the
//! containers it falls into.

use core::time::Duration;
use svgoat_test_support::mechanics::disc;
use svgoat_test_support::raster::{self, mixed_colour};
use svgoat_test_support::theme::{MECHANICS, ThemeFixture};
use svgoat_test_support::vessels::{DROPPER, FLASK, TUB};

use svgoat::diagnostic::DiagnosticCode;
use svgoat::liquid::{Carried, Extract, Liquid, LiquidError, Mixed};
use svgoat::render::Renderer;
use svgoat::state::{DifferenceKind, PartState};
use svgoat::xml::Element;
use svgoat::{
    BuildError, Built, Grains, InstanceSpec, Mechanics, Params, Point, Rect, Registry, Scene,
    SceneBuilder, StandardScene, SvgAsset,
};

/// A holder a flask hangs from by its `grip`.
const HOLDER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect width="20" height="20" fill="role:ink"/><circle id="anchor-origin" cx="10" cy="20" r="1"/><circle id="anchor-grip" cx="10" cy="10" r="1"/></svg>"#;
/// A tub whose mouth lies on the edge of its inside, so nothing falls in through it.
const SEALED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 40"><defs><clipPath id="inner"><path d="M0 0H60V40H0Z"/></clipPath></defs><g clip-path="url(#inner)"><g id="part-liquid"><rect x="0" y="2" width="60" height="38" fill="slot:liquid"/></g></g><circle id="anchor-origin" cx="30" cy="40" r="1"/><circle id="anchor-mouth" cx="30" cy="0" r="1"/><circle id="anchor-pivot-liquid" cx="30" cy="40" r="1"/></svg>"#;
/// A flask whose mouth is a quarter as wide as its base.
const NARROW: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60"><defs><clipPath id="inner"><path d="M15 6H25V22L37 56H3L15 22Z"/></clipPath></defs><g clip-path="url(#inner)"><g id="part-liquid"><rect x="2" y="6" width="36" height="52" fill="slot:liquid"/></g></g><circle id="anchor-origin" cx="20" cy="57" r="1"/><circle id="anchor-mouth" cx="20" cy="8" r="1"/><circle id="anchor-pivot-liquid" cx="20" cy="56" r="1"/></svg>"#;
const LIQUID: [u8; 3] = [0x70, 0x39, 0xD0];
const WIDTH: u32 = 960;

const THEME: ThemeFixture = ThemeFixture {
    roles: &[("liquid", "#7039D0", None)],
    ..MECHANICS
};

const RED: [f64; 3] = [208.0, 57.0, 57.0];
const BLUE: [f64; 3] = [57.0, 85.0, 208.0];

const PAINTS: ThemeFixture = ThemeFixture {
    roles: &[("red", "#D03939", None), ("blue", "#3955D0", None)],
    ..MECHANICS
};

fn full(amount: f64) -> PartState {
    PartState {
        scale_y: amount,
        ..PartState::default()
    }
}

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("flask", SvgAsset::parse(FLASK).expect("The flask parses."));
    registry.register_asset("tub", SvgAsset::parse(TUB).expect("The tub parses."));
    registry.register_asset(
        "dropper",
        SvgAsset::parse(DROPPER).expect("The dropper parses."),
    );
    registry.register_asset(
        "holder",
        SvgAsset::parse(HOLDER).expect("The holder parses."),
    );
    registry.register_asset("sealed", SvgAsset::parse(SEALED).expect("The tub parses."));
    registry.register_asset(
        "narrow",
        SvgAsset::parse(NARROW).expect("The flask parses."),
    );
    registry
}

/// A scene in which a standard bottle 0.6 full at `at`, drawn at `scale`, with `cap` screwed on
/// its mouth when given, turns by `rotate` and rises by `rise`.
fn turned(
    cap: Option<&str>,
    rotate: f64,
    rise: f64,
    at: [f64; 2],
    scale: f64,
) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    let builder = SceneBuilder::new(
        "turn",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("bottle", "bottle", at)
            .scale(scale)
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    );
    match cap {
        Some(cap) => builder
            .instance_spec(InstanceSpec::scene("cap", cap, [0.0, 0.0]).attach("bottle", "mouth")),
        None => builder,
    }
    .step(
        "tween",
        &["bottle"],
        0.2,
        1.2,
        Params::new()
            .with("rotate", rotate)
            .with("translate", [0.0, -rise]),
    )
    .build()
    .expect("The scene builds.")
}

/// A scene of `seconds` in which a flask 0.6 full turns by 120° over a tub at `tub` across
/// holding `held`.
fn poured(tub: f64, held: f64, seconds: f64) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    SceneBuilder::new(
        "pour",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(seconds),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("flask", "flask", [70.0, 120.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [tub, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(held)),
    )
    .step(
        "tween",
        &["flask"],
        0.2,
        0.8,
        Params::new().with("rotate", 120.0),
    )
    .build()
    .expect("The scene builds.")
}

/// How full `instance` ends, an untouched liquid being full.
fn ends(built: &Built<StandardScene>, instance: &str) -> f64 {
    built.output.exit_state().instances[instance]
        .parts
        .get("liquid")
        .map_or(1.0, |liquid| liquid.scale_y)
}

/// Instances `code` is reported on.
fn warned(built: &Built<StandardScene>, code: DiagnosticCode) -> Vec<String> {
    built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == code)
        .filter_map(|diagnostic| diagnostic.location.instance.clone())
        .collect()
}

/// Square units of the scene painted in the colour of the liquid at `time`.
fn coverage(renderer: &Renderer, scene: &StandardScene, time: f64) -> f64 {
    coverage_in(renderer, scene, time, scene.view_box())
}

/// Square units of `region` of the scene painted in the colour of the liquid at `time`.
fn coverage_in(renderer: &Renderer, scene: &StandardScene, time: f64, region: Rect) -> f64 {
    painted_in(renderer, scene, time, region, LIQUID.map(f64::from))
}

/// Square units of `region` of the scene painted in `paint` at `time`.
fn painted_in(
    renderer: &Renderer,
    scene: &StandardScene,
    time: f64,
    region: Rect,
    paint: [f64; 3],
) -> f64 {
    raster::painted_in(renderer, scene, (time, WIDTH), region, paint)
}

#[test]
fn a_bottle_turned_upside_down_pours_out_all_its_liquid() {
    let built = turned(None, 180.0, 60.0, [120.0, 160.0], 1.0);
    assert!(ends(&built, "bottle") < 1e-3, "{}", ends(&built, "bottle"));
    assert_eq!(warned(&built, DiagnosticCode::Spilled), ["bottle"]);
    assert!(
        built
            .output
            .timeline()
            .tracks
            .contains_key("bottle--stream-liquid")
    );
}

#[test]
fn a_closed_bottle_turned_upside_down_keeps_its_liquid() {
    for cap in ["screw-cap", "vented-cap", "plug-lid"] {
        let built = turned(Some(cap), 180.0, 60.0, [120.0, 160.0], 1.0);
        assert!((ends(&built, "bottle") - 0.6).abs() < 1e-9, "{cap}");
        assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0], "{cap}");
        assert!(
            !built
                .output
                .timeline()
                .tracks
                .contains_key("bottle--stream-liquid"),
            "{cap}"
        );
    }
}

/// Share of its height the liquid of a vial 0.6 full keeps when it is turned over from 0.2 s to
/// 1.2 s with a strap, cut out of the same drawing, on its mouth. `part` and `shut` are the
/// attributes of the strap and of its state `shut`. The strap starts in `state` and changes to the
/// state of each of `changes` at its time.
fn strapped(part: &str, shut: &str, state: &str, changes: &[(f64, &str)]) -> f64 {
    let vial = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -4 60 84"><defs><clipPath id="inner"><path d="M14 0H26V20L40 26V80H0V26L14 20Z"/></clipPath></defs><g id="part-body"><g clip-path="url(#inner)"><g id="part-liquid"><rect x="0" y="2" width="40" height="78" fill="slot:liquid"/></g></g><circle id="anchor-mouth" cx="20" cy="2" r="1"/><circle id="anchor-pivot-body" cx="20" cy="50" r="1"/><circle id="anchor-pivot-liquid" cx="20" cy="80" r="1"/></g><g id="part-strap"{part}><g id="state-shut"{shut}><rect x="12" y="-4" width="16" height="4" fill="role:ink"/></g><g id="state-open"><rect x="44" y="8" width="4" height="16" fill="role:ink"/></g><circle id="anchor-pivot-strap" cx="20" cy="2" r="1"/></g></svg>"#
    );
    let mut registry = registry();
    registry.register_asset("vial", SvgAsset::parse(&vial).expect("The vial parses."));
    let theme = THEME.build();
    let mut builder = SceneBuilder::new(
        "strap",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("vial", "vial/body", [120.0, 120.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("strap", "vial/strap", [0.0, 0.0])
            .attach("vial", "mouth")
            .state(state),
    )
    .step(
        "tween",
        &["vial"],
        0.2,
        1.2,
        Params::new().with("rotate", 180.0),
    );
    for &(at, to) in changes {
        builder = builder.step(
            "set-state",
            &["strap"],
            at,
            at,
            Params::new().with("to", to),
        );
    }
    ends(&builder.build().expect("The scene builds."), "vial")
}

#[test]
fn a_strap_cut_out_of_the_drawing_of_its_vial_holds_the_liquid_in_the_states_that_close() {
    const CAP: &str = r#" data-closure="cap""#;
    let kept = |share: f64| (share - 0.6).abs() < 1e-9;
    assert!(kept(strapped("", CAP, "shut", &[])));
    assert!(!kept(strapped("", CAP, "open", &[])));
    assert!(!kept(strapped("", "", "shut", &[])));
    for state in ["shut", "open"] {
        assert!(kept(strapped(CAP, "", state, &[])), "{state}");
        assert!(kept(strapped(CAP, CAP, state, &[])), "{state}");
    }
    assert!(kept(strapped("", CAP, "open", &[(0.1, "shut")])));
    assert!(!kept(strapped("", CAP, "shut", &[(1.6, "open")])));
    let resealed = strapped("", CAP, "shut", &[(1.6, "open"), (1.8, "shut")]);
    assert!(!kept(resealed) && resealed > strapped("", CAP, "shut", &[(1.6, "open")]));
}

#[test]
fn a_bottle_tilted_with_its_surface_under_the_mouth_keeps_its_liquid() {
    let built = turned(None, 55.0, 0.0, [60.0, 210.0], 1.8);
    assert!((ends(&built, "bottle") - 0.6).abs() < 1e-9);
    assert!(
        !built
            .output
            .timeline()
            .tracks
            .contains_key("bottle--stream-liquid")
    );
}

#[test]
fn liquid_poured_into_a_tub_keeps_its_area_throughout() {
    let built = poured(140.0, 0.0, 3.0);
    assert!(ends(&built, "flask") < 1e-3);
    assert!(ends(&built, "tub") > 0.7, "{}", ends(&built, "tub"));
    let renderer = Renderer::new();
    let start = coverage(&renderer, &built.output, 0.0);
    assert!(start > 1500.0, "{start}");
    for sixth in 1..=18_u32 {
        let time = f64::from(sixth) / 6.0;
        let now = coverage(&renderer, &built.output, time);
        assert!(
            (now - start).abs() < start * 0.01,
            "{now} at {time} against {start}"
        );
    }
}

#[test]
fn liquid_poured_beside_a_mouth_is_lost_and_reported() {
    let built = poured(225.0, 0.0, 3.0);
    assert!(ends(&built, "flask") < 1e-3);
    assert!(ends(&built, "tub") < 1e-9);
    assert_eq!(warned(&built, DiagnosticCode::Spilled), ["flask"]);
}

#[test]
fn liquid_a_full_tub_cannot_hold_overflows_and_is_reported() {
    let built = poured(140.0, 0.5, 3.0);
    assert!(ends(&built, "tub") > 0.98, "{}", ends(&built, "tub"));
    assert!(warned(&built, DiagnosticCode::Spilled).contains(&"tub".to_owned()));
}

#[test]
fn a_scene_ending_while_liquid_falls_is_reported() {
    assert_eq!(
        warned(&poured(140.0, 0.0, 0.9), DiagnosticCode::Pouring),
        ["flask"]
    );
    assert_eq!(
        warned(&poured(140.0, 0.0, 3.0), DiagnosticCode::Pouring),
        [""; 0]
    );
}

#[test]
fn a_continued_scene_starts_with_the_poured_amounts() {
    let first = poured(140.0, 0.0, 3.0).output;
    let registry = registry();
    let theme = THEME.build();
    let next = SceneBuilder::new(
        "next",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&first)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert_eq!(first.exit_state().diff(next.entry_state(), 1e-9), []);
    let renderer = Renderer::new();
    let (end, start) = (
        coverage(&renderer, &first, 3.0),
        coverage(&renderer, &next, 0.0),
    );
    assert!((end - start).abs() < end * 0.01, "{end} {start}");
}

/// How full the empty tub ends after a flask 0.6 full hanging from a holder turns by 120° over
/// it, the flask released from the holder at `release` when given.
fn released_over_tub(release: Option<f64>) -> f64 {
    let registry = registry();
    let theme = THEME.build();
    let builder = SceneBuilder::new(
        "release",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::scene("holder", "holder", [70.0, 60.0]))
    .instance_spec(
        InstanceSpec::scene("flask", "flask", [0.0, 70.0])
            .attach("holder", "grip")
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [140.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step(
        "tween",
        &["flask"],
        0.2,
        0.8,
        Params::new().with("rotate", 120.0),
    );
    let builder = match release {
        Some(at) => builder.step("release", &["flask"], at, at, Params::new()),
        None => builder,
    };
    ends(&builder.build().expect("The scene builds."), "tub")
}

/// How full a tub standing on a holder ends after a flask 0.6 full hanging from another turns by
/// 120° over it, the tub released from its holder at `release` when given.
fn released_while_filled(release: Option<f64>) -> f64 {
    let registry = registry();
    let theme = THEME.build();
    let builder = SceneBuilder::new(
        "fill",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::scene("holder", "holder", [70.0, 60.0]))
    .instance_spec(
        InstanceSpec::scene("flask", "flask", [0.0, 70.0])
            .attach("holder", "grip")
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(InstanceSpec::scene("stand", "holder", [140.0, 240.0]))
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [0.0, 5.0])
            .attach("stand", "grip")
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step(
        "tween",
        &["flask"],
        0.2,
        0.8,
        Params::new().with("rotate", 120.0),
    );
    let builder = match release {
        Some(at) => builder.step("release", &["tub"], at, at, Params::new()),
        None => builder,
    };
    ends(&builder.build().expect("The scene builds."), "tub")
}

#[test]
fn a_tub_released_while_liquid_falls_into_it_catches_all_of_it() {
    let held = released_while_filled(None);
    assert!(held > 0.7, "{held}");
    for release in [0.5, 0.75, 0.85, 1.1] {
        let now = released_while_filled(Some(release));
        assert!(
            (now - held).abs() * 2280.0 < 0.1,
            "{now} against {held} released at {release}"
        );
    }
}

#[test]
fn a_flask_released_while_it_pours_lets_its_liquid_out_once() {
    let held = released_over_tub(None);
    assert!(held > 0.7, "{held}");
    for release in [0.85, 0.9008, 0.95, 1.15] {
        let now = released_over_tub(Some(release));
        assert!(
            (now - held).abs() * 2280.0 < 0.1,
            "{now} against {held} released at {release}"
        );
    }
}

#[test]
fn a_full_container_without_a_mouth_loses_nothing_when_shaken() {
    let mut registry = registry();
    registry.register_asset(
        "sealed",
        SvgAsset::parse(&FLASK.replace(r#"<circle id="anchor-mouth" cx="20" cy="2" r="1"/>"#, ""))
            .expect("The sealed flask parses."),
    );
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "shake",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::scene("sealed", "sealed", [120.0, 200.0]).slot("liquid", "liquid"))
    .step(
        "tween",
        &["sealed"],
        0.2,
        0.6,
        Params::new()
            .with("rotate", 40.0)
            .with("translate", [30.0, 0.0]),
    )
    .build()
    .expect("The scene builds.");
    assert!(
        built
            .output
            .timeline()
            .tracks
            .contains_key("sealed--surface-liquid")
    );
    assert!((ends(&built, "sealed") - 1.0).abs() < 1e-9);
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
}

#[test]
fn a_brim_full_flask_tilted_and_held_spills_and_settles() {
    let registry = registry();
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "tilt",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::scene("flask", "flask", [120.0, 120.0]).slot("liquid", "liquid"))
    .step(
        "tween",
        &["flask"],
        0.2,
        0.8,
        Params::new().with("rotate", 40.0),
    )
    .build()
    .expect("The scene builds.");
    assert!(ends(&built, "flask") < 0.99, "{}", ends(&built, "flask"));
    assert_eq!(warned(&built, DiagnosticCode::Spilled), ["flask"]);
    assert_eq!(warned(&built, DiagnosticCode::Pouring), [""; 0]);
}

/// A scene of 4 seconds in which a dropper with its tip at `tip`, over a tub 0.6 full at 120
/// across and an empty cup at 40 across, draws `amount` of itself, moves by `by` and lets all of
/// it out.
fn dropped(tip: [f64; 2], by: [f64; 2], amount: f64) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    SceneBuilder::new(
        "dropper",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("source", "tub", [120.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("cup", "tub", [40.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .instance_spec(
        InstanceSpec::scene("dropper", "dropper", tip)
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step(
        "draw",
        &["dropper"],
        0.3,
        0.9,
        Params::new().with("amount", amount),
    )
    .step("move", &["dropper"], 1.0, 1.6, Params::new().with("by", by))
    .step("expel", &["dropper"], 1.8, 2.4, Params::new())
    .build()
    .expect("The scene builds.")
}

#[test]
fn a_dropper_carries_liquid_from_one_tub_into_another() {
    let built = dropped([120.0, 228.0], [-80.0, -43.0], 0.8);
    assert!(
        ends(&built, "dropper") < 1e-3,
        "{}",
        ends(&built, "dropper")
    );
    assert!(
        (ends(&built, "source") - 928.0 / 2280.0).abs() < 0.01,
        "{}",
        ends(&built, "source")
    );
    assert!(
        (ends(&built, "cup") - 440.0 / 2280.0).abs() < 0.01,
        "{}",
        ends(&built, "cup")
    );
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    assert_eq!(warned(&built, DiagnosticCode::ShortTransfer), [""; 0]);
    assert!(
        built
            .output
            .timeline()
            .tracks
            .contains_key("dropper--stream-liquid")
    );
    let renderer = Renderer::new();
    let held = 0.6 * 60.0 * 38.0;
    // While the dropper stands in the source the source draws its liquid behind it too.
    for sixth in 8..=24_u32 {
        let time = f64::from(sixth) / 6.0;
        let now = coverage(&renderer, &built.output, time);
        assert!(
            (now - held).abs() < held * 0.01,
            "{now} at {time} against {held}"
        );
    }
}

#[test]
fn a_tool_whose_liquid_no_clip_confines_fills_by_the_amount_asked() {
    let mut registry = registry();
    registry.register_asset(
        "dropper",
        SvgAsset::parse(&DROPPER.replace(r#" clip-path="url(#inner)""#, ""))
            .expect("The dropper parses."),
    );
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "unclipped",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("dropper", "dropper", [120.0, 200.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.2)),
    )
    .step(
        "draw",
        &["dropper"],
        0.3,
        0.9,
        Params::new().with("amount", 0.5),
    )
    .build()
    .expect("The scene builds.");
    assert!((ends(&built, "dropper") - 0.7).abs() < 1e-9);
}

#[test]
fn a_tip_over_the_surface_draws_nothing_and_is_reported() {
    let built = dropped([120.0, 200.0], [0.0, 0.0], 0.5);
    assert!(
        ends(&built, "dropper") < 1e-9,
        "{}",
        ends(&built, "dropper")
    );
    assert!((ends(&built, "source") - 0.6).abs() < 1e-9);
    assert_eq!(warned(&built, DiagnosticCode::ShortTransfer), ["dropper"]);
}

#[test]
fn a_tip_inside_a_container_lets_its_liquid_into_it() {
    let built = dropped([120.0, 228.0], [-80.0, -5.0], 0.8);
    assert!(
        (ends(&built, "cup") - 440.0 / 2280.0).abs() < 0.01,
        "{}",
        ends(&built, "cup")
    );
    assert!(
        !built
            .output
            .timeline()
            .tracks
            .contains_key("dropper--stream-liquid")
    );
    assert_eq!(warned(&built, DiagnosticCode::ShortTransfer), [""; 0]);
}

/// A scene of 4 seconds in which a dropper riding on a tub draws from it, rises out of it, is
/// released and expels what it holds into a cup, its stream beneath itself when `under`.
fn lifted(under: bool) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    let dropper = InstanceSpec::scene("dropper", "dropper", [0.0, 31.0])
        .attach("source", "mouth")
        .slot("liquid", "liquid")
        .part("liquid", full(0.0));
    SceneBuilder::new(
        "lift",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("source", "tub", [120.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("cup", "tub", [40.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .instance_spec(if under {
        dropper.stream_under("dropper")
    } else {
        dropper
    })
    .step(
        "draw",
        &["dropper"],
        0.3,
        0.9,
        Params::new().with("amount", 0.8),
    )
    .step(
        "tween",
        &["dropper"],
        1.0,
        1.6,
        Params::new().with("translate", [0.0, -70.0]),
    )
    .step("release", &["dropper"], 1.6, 1.6, Params::new())
    .step(
        "move",
        &["dropper"],
        1.7,
        2.2,
        Params::new().with("by", [-80.0, 27.0]),
    )
    .step("expel", &["dropper"], 2.4, 3.0, Params::new())
    .build()
    .expect("The scene builds.")
}

#[test]
fn a_stream_is_beneath_the_copy_of_a_released_instance_drawn_as_it_flows() {
    let stream = "dropper--stream-liquid";
    assert_eq!(drawn(&lifted(false)), ["source", "cup", "dropper", stream]);
    assert_eq!(drawn(&lifted(true)), ["source", "cup", stream, "dropper"]);
}

#[test]
fn a_dropper_lifted_out_of_its_holder_and_released_keeps_its_liquid() {
    let built = lifted(false);
    assert!(
        (ends(&built, "cup") - 440.0 / 2280.0).abs() < 0.01,
        "{}",
        ends(&built, "cup")
    );
    let renderer = Renderer::new();
    let held = 0.6 * 60.0 * 38.0;
    for tenth in 10..=24_u32 {
        let time = f64::from(tenth) / 10.0;
        let now = coverage(&renderer, &built.output, time);
        assert!(
            (now - held).abs() < held * 0.01,
            "{now} at {time} against {held}"
        );
    }
}

/// A scene of 3 seconds in which a dispenser on a bottle at `depth` draws up half its measure and
/// expels it into a vial listed after both, `stated` finishing the dispenser.
fn dispensed(
    depth: f64,
    stated: impl FnOnce(InstanceSpec) -> InstanceSpec,
) -> Result<Built<StandardScene>, BuildError> {
    let registry = Registry::standard();
    let theme = PAINTS.build();
    SceneBuilder::new(
        "dose",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("bottle", "bottle", [120.0, 200.0])
            .slot("liquid", "blue")
            .liquid(half_red())
            .depth(depth)
            .part("liquid", full(0.6)),
    )
    .instance_spec(stated(
        InstanceSpec::scene("dispenser", "dispenser", [0.0, -93.0])
            .inside("bottle")
            .slot("liquid", "blue")
            .part("liquid", full(0.0)),
    ))
    .instance_spec(
        InstanceSpec::scene("vial", "vial", [160.0, 200.0])
            .slot("liquid", "blue")
            .slot("powder", "ink")
            .slot("solid", "ink")
            .part("liquid", full(0.0)),
    )
    .step(
        "draw",
        &["dispenser"],
        0.3,
        0.9,
        Params::new().with("amount", 0.5),
    )
    .step("expel", &["dispenser"], 1.2, 1.8, Params::new())
    .build()
}

/// Ids of the free instances and streams of `built` in drawing order, those at a depth of their
/// own after the id of the group that depth gives them.
fn drawn(built: &Built<StandardScene>) -> Vec<String> {
    let root = &built.output.timeline().root;
    let camera = root.find("camera--frame").expect("The scene is framed.");
    let mut ids = Vec::new();
    for element in camera.elements() {
        let id = element.id().expect("What the camera moves has an id.");
        ids.push(id.to_owned());
        if id.starts_with("camera--depth-") {
            ids.extend(
                element
                    .elements()
                    .filter_map(Element::id)
                    .map(str::to_owned),
            );
        }
    }
    ids
}

#[test]
fn a_dispenser_on_a_bottle_doses_into_a_vial() {
    let built = dispensed(1.0, |dispenser| dispenser).expect("The scene builds.");
    assert!(ends(&built, "dispenser") < 1e-3);
    assert!(ends(&built, "bottle") < 0.6 - 1e-3);
    assert!(ends(&built, "vial") > 0.2, "{}", ends(&built, "vial"));
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    assert_eq!(warned(&built, DiagnosticCode::ShortTransfer), [""; 0]);
    let plunger = &built.output.timeline().tracks["dispenser--part-plunger"];
    for (time, down) in [(0.0, 22.0), (0.9, 11.0), (3.0, 22.0)] {
        let at = plunger.pose_at(time).translate_y;
        assert!((at - down).abs() < 1e-9, "{at} at {time}");
    }
}

#[test]
fn a_stream_is_drawn_beneath_the_free_instance_carrying_the_one_it_is_under() {
    let streams = ["dispenser--stream-liquid", "dispenser--stream-mix-0-liquid"];
    let order = |under: Option<&str>| {
        drawn(
            &dispensed(1.0, |dispenser| match under {
                Some(under) => dispenser.stream_under(under),
                None => dispenser,
            })
            .expect("The scene builds."),
        )
    };
    let [base, mix] = streams;
    assert_eq!(order(None), ["bottle", "vial", base, mix]);
    assert_eq!(order(Some("dispenser")), [base, mix, "bottle", "vial"]);
    assert_eq!(order(Some("bottle")), [base, mix, "bottle", "vial"]);
    assert_eq!(order(Some("vial")), ["bottle", base, mix, "vial"]);
}

#[test]
fn a_stream_drawn_beneath_an_instance_keeps_the_depth_of_its_source() {
    let [base, mix] = ["dispenser--stream-liquid", "dispenser--stream-mix-0-liquid"];
    let order = |under: &str| {
        drawn(
            &dispensed(2.0, |dispenser| dispenser.stream_under(under)).expect("The scene builds."),
        )
    };
    assert_eq!(
        order("dispenser"),
        ["camera--depth-1", base, mix, "bottle", "vial"]
    );
    assert_eq!(
        order("vial"),
        ["camera--depth-1", "bottle", base, mix, "vial"]
    );
}

#[test]
fn a_stream_under_an_instance_the_scene_lacks_does_not_build() {
    let refused = dispensed(1.0, |dispenser| dispenser.stream_under("rack")).map(|_| ());
    assert!(
        matches!(
            &refused,
            Err(BuildError::UnknownStreamUnder { instance, under, .. })
                if instance == "dispenser" && under == "rack"
        ),
        "{refused:?}"
    );
}

#[test]
fn a_scene_file_states_what_a_stream_is_under() {
    let source = serde_json::json!({
        "id": "dispenser", "drawing": "dispenser", "at": [0.0, 0.0], "stream_under": "dispenser"
    });
    let read: InstanceSpec = serde_json::from_value(source).expect("The instance reads.");
    let stated =
        InstanceSpec::scene("dispenser", "dispenser", [0.0, 0.0]).stream_under("dispenser");
    assert_eq!(read, stated);
    let written = serde_json::to_value(&stated).expect("The instance writes.");
    assert_eq!(written["stream_under"], "dispenser");
}

#[test]
fn a_dose_outside_the_view_box_lands_in_the_vial_a_camera_shows() {
    let registry = Registry::standard();
    let theme = THEME.build();
    for [across, down] in [[-300.0, 0.0], [300.0, 0.0], [0.0, 300.0], [0.0, -300.0]] {
        let built = SceneBuilder::new(
            "dose",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(3),
            &registry,
            &theme,
        )
        .camera("bottle", 1.0)
        .instance_spec(
            InstanceSpec::scene("bottle", "bottle", [120.0 + across, 200.0 + down])
                .slot("liquid", "liquid")
                .part("liquid", full(0.6)),
        )
        .instance_spec(
            InstanceSpec::scene("dispenser", "dispenser", [0.0, -93.0])
                .inside("bottle")
                .slot("liquid", "liquid")
                .part("liquid", full(0.0)),
        )
        .instance_spec(
            InstanceSpec::scene("vial", "vial", [160.0 + across, 200.0 + down])
                .slot("liquid", "liquid")
                .slot("powder", "ink")
                .slot("solid", "ink")
                .part("liquid", full(0.0)),
        )
        .step(
            "draw",
            &["dispenser"],
            0.3,
            0.9,
            Params::new().with("amount", 0.5),
        )
        .step("expel", &["dispenser"], 1.2, 1.8, Params::new())
        .build()
        .expect("The scene builds.");
        assert!(
            ends(&built, "vial") > 0.2,
            "{} at {across}, {down}",
            ends(&built, "vial")
        );
        assert_eq!(
            warned(&built, DiagnosticCode::Spilled),
            [""; 0],
            "at {across}, {down}"
        );
    }
}

#[test]
fn a_pipette_bulb_squeezes_as_it_empties_and_swells_as_it_fills() {
    let registry = Registry::standard();
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "pipette",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("beaker", "beaker", [80.0, 225.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("pipette", "pipette", [80.0, 212.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step(
        "draw",
        &["pipette"],
        0.3,
        1.0,
        Params::new().with("amount", 0.5),
    )
    .step("expel", &["pipette"], 1.5, 2.5, Params::new())
    .build()
    .expect("The scene builds.");
    assert!(
        ends(&built, "pipette") < 1e-9,
        "{}",
        ends(&built, "pipette")
    );
    assert_eq!(warned(&built, DiagnosticCode::ShortTransfer), [""; 0]);
    let bulb = &built.output.timeline().tracks["pipette--part-bulb"];
    for (time, width) in [(0.0, 0.45), (1.2, 0.725), (3.0, 0.45)] {
        let at = bulb.pose_at(time).scale_x;
        assert!((at - width).abs() < 1e-9, "{at} at {time}");
    }
}

/// A scene of 4 seconds in which a dropper with its tip at the bottom of a tub 0.1 full draws
/// up all it holds, moves into a tub 0.6 full and draws half of itself there.
fn drawn_twice() -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    SceneBuilder::new(
        "twice",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("shallow", "tub", [120.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.1)),
    )
    .instance_spec(
        InstanceSpec::scene("deep", "tub", [40.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("dropper", "dropper", [120.0, 233.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step("draw", &["dropper"], 0.3, 0.9, Params::new())
    .step(
        "move",
        &["dropper"],
        1.0,
        1.6,
        Params::new().with("by", [-80.0, 0.0]),
    )
    .step(
        "draw",
        &["dropper"],
        1.8,
        2.4,
        Params::new().with("amount", 0.5),
    )
    .build()
    .expect("The scene builds.")
}

#[test]
fn a_dropper_whose_draw_fell_short_draws_its_next_share_in_full() {
    let built = drawn_twice();
    let held = ends(&built, "dropper");
    assert!((0.6..0.85).contains(&held), "{held}");
    let short: Vec<_> = built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == DiagnosticCode::ShortTransfer)
        .map(|diagnostic| diagnostic.location.time)
        .collect();
    assert!(
        matches!(short.as_slice(), [Some((_, until))] if *until < 1.0),
        "{short:?}"
    );
}

#[test]
fn a_pour_into_a_destination_whose_mouth_misses_its_inside_does_not_build() {
    let registry = registry();
    let theme = THEME.build();
    let Err(error) = SceneBuilder::new(
        "sealed",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(5),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("flask", "flask", [60.0, 120.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("tub", "sealed", [170.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step("pour", &["flask", "tub"], 0.3, 4.3, Params::new())
    .build() else {
        panic!("A pour into a sealed tub builds.");
    };
    assert!(
        error
            .to_string()
            .contains("destination has no liquid inside a clip its mouth crosses"),
        "{error}"
    );
}

/// A scene of 9 seconds in which a flask 0.6 full at `flask` pours into an empty tub at `tub`
/// across for 8 seconds until it keeps `keep`.
fn decanted(flask: [f64; 2], tub: f64, keep: f64) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    SceneBuilder::new(
        "decant",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(9),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("flask", "flask", flask)
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [tub, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step(
        "pour",
        &["flask", "tub"],
        0.3,
        8.3,
        Params::new().with("keep", keep),
    )
    .build()
    .expect("The scene builds.")
}

/// A scene of 9 seconds in which a flask 0.6 full drawn at three quarters size pours into an
/// empty tub until it keeps 0.2, the flask hanging from a holder drawn at that size and stretched
/// across by `held_flask` when given and the tub standing on a holder when `held_tub`, each where
/// it stands free otherwise.
fn poured_between(
    held_flask: Option<f64>,
    held_tub: bool,
) -> Result<Built<StandardScene>, BuildError> {
    let registry = registry();
    let theme = THEME.build();
    let flask = |at: [f64; 2]| {
        InstanceSpec::scene("flask", "flask", at)
            .slot("liquid", "liquid")
            .part("liquid", full(0.6))
    };
    let tub = |at: [f64; 2]| {
        InstanceSpec::scene("tub", "tub", at)
            .slot("liquid", "liquid")
            .part("liquid", full(0.0))
    };
    let mut builder = SceneBuilder::new(
        "between",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(9),
        &registry,
        &theme,
    );
    builder = if let Some(across) = held_flask {
        builder
            .instance_spec(
                InstanceSpec::scene("holder", "holder", [180.0, 127.5])
                    .scale(0.75)
                    .pose(PartState {
                        scale_x: across,
                        ..PartState::default()
                    }),
            )
            .instance_spec(flask([0.0, 0.0]).attach("holder", "grip"))
    } else {
        builder.instance_spec(flask([180.0, 120.0]).scale(0.75))
    };
    builder = if held_tub {
        builder
            .instance_spec(InstanceSpec::scene("stand", "holder", [60.0, 245.0]))
            .instance_spec(tub([0.0, 0.0]).attach("stand", "grip"))
    } else {
        builder.instance_spec(tub([60.0, 235.0]))
    };
    builder
        .step(
            "pour",
            &["flask", "tub"],
            0.3,
            8.3,
            Params::new().with("keep", 0.2),
        )
        .build()
}

#[test]
fn a_pour_between_held_containers_lands_as_between_free_ones() {
    let free = ends(
        &poured_between(None, false).expect("The scene builds."),
        "tub",
    );
    assert!(free > 0.1, "{free}");
    for (held_flask, held_tub) in [
        (Some(1.0), false),
        (None, true),
        (Some(1.0), true),
        (Some(-1.0), true),
    ] {
        let built = poured_between(held_flask, held_tub).expect("The scene builds.");
        let held = ends(&built, "tub");
        assert!(
            (held - free).abs() < free * 0.01,
            "{held} against {free} with the flask held {held_flask:?} and the tub held {held_tub}"
        );
        assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    }
}

#[test]
fn a_pour_from_a_flask_on_a_flattened_holder_does_not_build() {
    let Err(error) = poured_between(Some(0.0), false) else {
        panic!("A pour from a flattened holder builds.");
    };
    assert!(
        error
            .to_string()
            .contains("what carries the source is flattened"),
        "{error}"
    );
}

#[test]
fn a_pour_lets_out_all_but_what_it_keeps_into_the_destination() {
    for (flask, tub, turn) in [([60.0, 120.0], 170.0, 1.0), ([180.0, 120.0], 60.0, -1.0)] {
        let built = decanted(flask, tub, 0.2);
        let kept = ends(&built, "flask");
        assert!((0.2..0.24).contains(&kept), "{kept}");
        let held = kept * 3120.0 + ends(&built, "tub") * 2280.0;
        assert!((held - 0.6 * 3120.0).abs() < 0.01 * 0.6 * 3120.0, "{held}");
        assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
        let timeline = built.output.timeline();
        assert!(timeline.tracks["flask"].pose_at(4.0).rotate * turn > 0.0);
        assert!(
            timeline.tracks["flask"]
                .pose_at(9.0)
                .is_identity_transform()
        );
        assert!(!timeline.tracks.keys().any(|name| name.starts_with("ov")));
        let inside = Rect::new(tub - 29.0, 199.0, 58.0, 13.0);
        let falling = coverage_in(&Renderer::new(), &built.output, 3.6, inside);
        assert!(falling > 5.0, "{falling}");
    }
}

/// A scene of 9 seconds in which a flask 0.6 full of a liquid painted `role` holding `liquid`
/// pours until it keeps 0.2 into a tub holding `held` of a `blue` liquid.
fn decanted_paints(role: &str, liquid: Liquid, held: f64) -> Built<StandardScene> {
    decanted_onto(role, liquid, (held, None))
}

/// [`decanted_paints`] with the `blue` liquid the tub holds stated by `tub` when given.
fn decanted_onto(
    role: &str,
    liquid: Liquid,
    (held, tub): (f64, Option<Liquid>),
) -> Built<StandardScene> {
    let registry = registry();
    let theme = PAINTS.build();
    SceneBuilder::new(
        "paints",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(9),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("flask", "flask", [60.0, 120.0])
            .slot("liquid", role)
            .liquid(liquid)
            .part("liquid", full(0.6)),
    )
    .instance_spec({
        let spec = InstanceSpec::scene("tub", "tub", [170.0, 235.0])
            .slot("liquid", "blue")
            .part("liquid", full(held));
        match tub {
            Some(liquid) => spec.liquid(liquid),
            None => spec,
        }
    })
    .step(
        "pour",
        &["flask", "tub"],
        0.3,
        8.3,
        Params::new().with("keep", 0.2),
    )
    .build()
    .expect("The scene builds.")
}

/// The liquid inside the tub of [`decanted_paints`] filled to `full`, clear of its walls and
/// surface.
fn inside_tub(full: f64) -> Rect {
    Rect::new(143.0, 235.0 - 38.0 * full + 3.0, 54.0, 38.0 * full - 5.0)
}

#[test]
fn liquid_poured_into_an_empty_tub_keeps_its_paint() {
    let built = decanted_paints("red", Liquid::default(), 0.0);
    let renderer = Renderer::new();
    let view = built.output.view_box();
    for time in [3.6, 9.0] {
        let blue = painted_in(&renderer, &built.output, time, view, BLUE);
        assert!(blue < 1.0, "{blue} at {time}");
    }
    let full = ends(&built, "tub");
    let inside = inside_tub(full);
    let red = painted_in(&renderer, &built.output, 9.0, inside, RED);
    assert!(
        red > 0.95 * inside.width * inside.height,
        "{red} of {inside:?}"
    );
}

#[test]
fn liquid_poured_onto_another_shows_both_mixed_by_amount() {
    let built = decanted_paints("red", Liquid::default(), 0.3);
    let full = ends(&built, "tub");
    let share = (full - 0.3) / full;
    assert!(share > 0.3, "{share}");
    let mixed = &built.output.exit_state().instances["tub"].mixed;
    assert_eq!(mixed.len(), 1, "{mixed:?}");
    assert_eq!(mixed[0].paint, "role:red");
    assert!((mixed[0].share - share).abs() < 0.01, "{mixed:?} {share}");
    let inside = inside_tub(full);
    let painted = painted_in(
        &Renderer::new(),
        &built.output,
        9.0,
        inside,
        mixed_colour(BLUE, RED, share),
    );
    assert!(
        painted > 0.95 * inside.width * inside.height,
        "{painted} of {inside:?}"
    );
}

#[test]
fn a_continued_scene_starts_with_the_poured_paints() {
    let first = decanted_paints("red", Liquid::default(), 0.3).output;
    let registry = registry();
    let theme = PAINTS.build();
    let next = SceneBuilder::new(
        "next",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&first)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert_eq!(first.exit_state().diff(next.entry_state(), 1e-9), []);
    let full = first.exit_state().instances["tub"].parts["liquid"].scale_y;
    let share = first.exit_state().instances["tub"].mixed[0].share;
    let inside = inside_tub(full);
    let painted = painted_in(
        &Renderer::new(),
        &next,
        0.0,
        inside,
        mixed_colour(BLUE, RED, share),
    );
    assert!(
        painted > 0.95 * inside.width * inside.height,
        "{painted} of {inside:?}"
    );
}

#[test]
fn a_mixed_liquid_falls_and_lands_in_its_mix() {
    let built = decanted_paints("blue", half_red(), 0.0);
    let renderer = Renderer::new();
    let mix = mixed_colour(BLUE, RED, 0.5);
    let view = built.output.view_box();
    for paint in [RED, BLUE] {
        let pure = painted_in(&renderer, &built.output, 3.6, view, paint);
        assert!(pure < 1.0, "{pure} of {paint:?}");
    }
    let falling = painted_in(
        &renderer,
        &built.output,
        3.6,
        Rect::new(141.0, 199.0, 58.0, 13.0),
        mix,
    );
    assert!(falling > 5.0, "{falling}");
    let inside = inside_tub(ends(&built, "tub"));
    let landed = painted_in(&renderer, &built.output, 9.0, inside, mix);
    assert!(
        landed > 0.95 * inside.width * inside.height,
        "{landed} of {inside:?}"
    );
}

/// A liquid painted `paint` tinted `share` of it.
fn tinted(paint: &str, share: f64) -> Liquid {
    Liquid {
        extracts: vec![Extract {
            paint: paint.to_owned(),
            share,
        }],
        ..Liquid::default()
    }
}

/// Share of the tint in `paint` among `extracts`, none being 0.
fn tint_of(extracts: &[Extract], paint: &str) -> f64 {
    extracts
        .iter()
        .find(|extract| extract.paint == paint)
        .map_or(0.0, |extract| extract.share)
}

/// Colour of a liquid of `base` under `extracts` layered in their order, each veiling it by the
/// square root of its share.
fn tinted_colour(base: [f64; 3], extracts: &[Extract]) -> [f64; 3] {
    extracts.iter().fold(base, |colour, extract| {
        let paint = match extract.paint.as_str() {
            "role:red" => RED,
            "role:blue" => BLUE,
            paint => panic!("{paint} is no paint of the theme."),
        };
        mixed_colour(colour, paint, extract.share.sqrt())
    })
}

#[test]
fn a_tinted_liquid_poured_into_an_empty_tub_keeps_its_tint() {
    let built = decanted_paints("red", tinted("role:blue", 0.25), 0.0);
    let extracts = &built.output.exit_state().instances["tub"].extracts;
    assert_eq!(extracts.len(), 1, "{extracts:?}");
    assert!(
        (tint_of(extracts, "role:blue") - 0.25).abs() < 0.01,
        "{extracts:?}"
    );
    let renderer = Renderer::new();
    let colour = mixed_colour(RED, BLUE, 0.5);
    let falling = painted_in(
        &renderer,
        &built.output,
        3.6,
        Rect::new(141.0, 199.0, 58.0, 13.0),
        colour,
    );
    assert!(falling > 5.0, "{falling}");
    let red = painted_in(&renderer, &built.output, 3.6, built.output.view_box(), RED);
    assert!(red < 1.0, "{red}");
    let inside = inside_tub(ends(&built, "tub"));
    let landed = painted_in(&renderer, &built.output, 9.0, inside, colour);
    assert!(
        landed > 0.95 * inside.width * inside.height,
        "{landed} of {inside:?}"
    );
}

#[test]
fn a_tinted_liquid_poured_onto_another_tint_holds_both_by_amount() {
    let built = decanted_onto(
        "red",
        tinted("role:blue", 0.25),
        (0.3, Some(tinted("role:red", 0.5))),
    );
    let full = ends(&built, "tub");
    let poured = (full - 0.3) / full;
    let tub = &built.output.exit_state().instances["tub"];
    assert_eq!(tub.extracts.len(), 2, "{:?}", tub.extracts);
    let blue = tint_of(&tub.extracts, "role:blue");
    let red = tint_of(&tub.extracts, "role:red");
    assert!((blue - 0.25 * poured).abs() < 0.01, "{blue} {poured}");
    assert!((red - 0.5 * (1.0 - poured)).abs() < 0.01, "{red} {poured}");
    let inside = inside_tub(full);
    let painted = painted_in(
        &Renderer::new(),
        &built.output,
        9.0,
        inside,
        tinted_colour(mixed_colour(BLUE, RED, poured), &tub.extracts),
    );
    assert!(
        painted > 0.95 * inside.width * inside.height,
        "{painted} of {inside:?}"
    );
}

#[test]
fn an_untinted_liquid_poured_onto_a_tinted_one_dilutes_its_tint() {
    let built = decanted_onto(
        "blue",
        Liquid::default(),
        (0.3, Some(tinted("role:red", 0.5))),
    );
    let full = ends(&built, "tub");
    let red = tint_of(
        &built.output.exit_state().instances["tub"].extracts,
        "role:red",
    );
    assert!((red - 0.5 * 0.3 / full).abs() < 0.01, "{red} {full}");
}

/// A liquid painted its container's paint, half of it `red`.
fn half_red() -> Liquid {
    Liquid {
        mixed: vec![Mixed {
            paint: "role:red".to_owned(),
            share: 0.5,
        }],
        ..Liquid::default()
    }
}

/// A scene of 2 seconds in which a lone tub 0.3 full of a `blue` liquid holding `liquid` steps by
/// `step` from 0.3 to `to`.
fn keyed(step: &str, to: f64, liquid: Liquid) -> Built<StandardScene> {
    let registry = registry();
    let theme = PAINTS.build();
    SceneBuilder::new(
        "keyed",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [170.0, 235.0])
            .slot("liquid", "blue")
            .liquid(liquid)
            .part("liquid", full(0.3)),
    )
    .step(
        step,
        &["tub"],
        0.0,
        1.0,
        Params::new().with("from", 0.3).with("to", to),
    )
    .build()
    .expect("The scene builds.")
}

#[test]
fn a_keyed_rise_comes_in_the_paint_of_the_container() {
    let built = keyed("fill", 0.6, half_red());
    let mixed = &built.output.exit_state().instances["tub"].mixed;
    assert_eq!(mixed.len(), 1, "{mixed:?}");
    assert!((mixed[0].share - 0.25).abs() < 0.01, "{mixed:?}");
    let inside = inside_tub(0.6);
    let painted = painted_in(
        &Renderer::new(),
        &built.output,
        2.0,
        inside,
        mixed_colour(BLUE, RED, 0.25),
    );
    assert!(
        painted > 0.95 * inside.width * inside.height,
        "{painted} of {inside:?}"
    );
}

#[test]
fn a_drained_liquid_ends_holding_no_mix() {
    let built = keyed("drain", 0.0, half_red());
    assert_eq!(built.output.exit_state().instances["tub"].mixed, []);
}

#[test]
fn a_keyed_rise_dilutes_the_tint() {
    let built = keyed("fill", 0.6, tinted("role:red", 0.5));
    let extracts = &built.output.exit_state().instances["tub"].extracts;
    assert!(
        (tint_of(extracts, "role:red") - 0.25).abs() < 0.01,
        "{extracts:?}"
    );
    let inside = inside_tub(0.6);
    let painted = painted_in(
        &Renderer::new(),
        &built.output,
        2.0,
        inside,
        mixed_colour(BLUE, RED, 0.5),
    );
    assert!(
        painted > 0.95 * inside.width * inside.height,
        "{painted} of {inside:?}"
    );
}

#[test]
fn a_tub_released_after_a_pour_keeps_the_poured_paint() {
    let registry = registry();
    let theme = PAINTS.build();
    let built = SceneBuilder::new(
        "released",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::scene("holder", "holder", [70.0, 60.0]))
    .instance_spec(
        InstanceSpec::scene("flask", "flask", [0.0, 70.0])
            .attach("holder", "grip")
            .slot("liquid", "red")
            .part("liquid", full(0.6)),
    )
    .instance_spec(InstanceSpec::scene("stand", "holder", [140.0, 240.0]))
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [0.0, 5.0])
            .attach("stand", "grip")
            .slot("liquid", "blue")
            .part("liquid", full(0.0)),
    )
    .step(
        "tween",
        &["flask"],
        0.2,
        0.8,
        Params::new().with("rotate", 120.0),
    )
    .step("release", &["tub"], 2.0, 2.0, Params::new())
    .build()
    .expect("The scene builds.");
    let mixed = &built.output.exit_state().instances["tub"].mixed;
    assert_eq!(mixed.len(), 1, "{mixed:?}");
    assert_eq!(mixed[0].paint, "role:red");
    assert!((mixed[0].share - 1.0).abs() < 1e-6, "{mixed:?}");
    let renderer = Renderer::new();
    let view = built.output.view_box();
    let blue = painted_in(&renderer, &built.output, 3.0, view, BLUE);
    assert!(blue < 1.0, "{blue}");
}

/// A scene of a second in which a lone tub 0.3 full of a `blue` liquid holding `liquid` stands
/// still, its slot `ink` and its slot `rust` bound to `red`.
fn standing(liquid: Liquid) -> Result<Built<StandardScene>, BuildError> {
    let registry = registry();
    let theme = PAINTS.build();
    SceneBuilder::new(
        "standing",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [170.0, 235.0])
            .slot("liquid", "blue")
            .slot("ink", "red")
            .slot("rust", "red")
            .liquid(liquid)
            .part("liquid", full(0.3)),
    )
    .build()
}

/// A solid in `paint` taking a fifth of the liquid, sinking at no speed.
fn lying_in(paint: &str) -> Carried {
    Carried {
        share: 0.2,
        sedimentation: 0.0,
        paint: paint.to_owned(),
        takes_up: None,
    }
}

#[test]
fn a_still_tub_starts_holding_what_its_slots_paint_as_it_ends() {
    let liquid = Liquid {
        carries: vec![lying_in("slot:ink")],
        extracts: vec![Extract {
            paint: "slot:ink".to_owned(),
            share: 0.25,
        }],
        mixed: vec![Mixed {
            paint: "slot:ink".to_owned(),
            share: 0.5,
        }],
        ..Liquid::default()
    };
    let built = standing(liquid).expect("The scene builds.");
    let entry = &built.output.entry_state().instances["tub"];
    assert_eq!(entry.carries, [lying_in("role:red")]);
    assert_eq!(
        entry.extracts,
        [Extract {
            paint: "role:red".to_owned(),
            share: 0.25,
        }]
    );
    assert_eq!(
        entry.mixed,
        [Mixed {
            paint: "role:red".to_owned(),
            share: 0.5,
        }]
    );
    assert_eq!(
        built
            .output
            .entry_state()
            .diff(built.output.exit_state(), 1e-9),
        []
    );
}

#[test]
fn solids_or_tints_whose_slots_give_one_paint_do_not_build() {
    let refused = |liquid| match standing(liquid) {
        Err(BuildError::Liquid { error, .. }) => error,
        other => panic!("{:?}", other.err()),
    };
    for second in ["slot:rust", "role:red"] {
        assert_eq!(
            refused(Liquid {
                carries: vec![lying_in("slot:ink"), lying_in(second)],
                ..Liquid::default()
            }),
            LiquidError::Solids("role:red".to_owned())
        );
        let tint = |paint: &str, share| Extract {
            paint: paint.to_owned(),
            share,
        };
        assert_eq!(
            refused(Liquid {
                extracts: vec![tint("slot:ink", 0.2), tint(second, 0.3)],
                ..Liquid::default()
            }),
            LiquidError::Extracts("role:red".to_owned())
        );
    }
}

#[test]
fn a_continued_scene_reports_a_mix_it_does_not_start_with() {
    let exit = decanted_paints("red", Liquid::default(), 0.3)
        .output
        .exit_state()
        .clone();
    let mut entry = exit.clone();
    let share = &mut entry
        .instances
        .get_mut("tub")
        .expect("The tub is on screen.")
        .mixed[0]
        .share;
    *share += 0.2;
    let expected = format!("mixed with {share:.2} of role:red");
    let differences = exit.diff(&entry, 1e-9);
    assert_eq!(differences.len(), 1, "{differences:?}");
    assert_eq!(differences[0].kind, DifferenceKind::Liquid);
    assert!(
        differences[0].detail.contains(&expected),
        "{expected} in {differences:?}"
    );
}

#[test]
fn liquids_mixed_in_beyond_all_of_it_do_not_build() {
    let registry = registry();
    let theme = PAINTS.build();
    let mixing = |shares: &[f64]| Liquid {
        mixed: shares
            .iter()
            .map(|&share| Mixed {
                paint: "role:red".to_owned(),
                share,
            })
            .collect(),
        ..Liquid::default()
    };
    for (liquid, expected) in [
        (mixing(&[1.5]), LiquidError::Mixed(1.5)),
        (mixing(&[-0.25]), LiquidError::Mixed(-0.25)),
        (mixing(&[0.75, 0.5]), LiquidError::Mixes(1.25)),
    ] {
        let built = SceneBuilder::new(
            "wrong",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
        .instance_spec(
            InstanceSpec::scene("tub", "tub", [120.0, 235.0])
                .slot("liquid", "blue")
                .liquid(liquid),
        )
        .build();
        let error = match &built {
            Err(BuildError::Liquid { error, .. }) => error,
            other => panic!("{:?}", other.as_ref().err()),
        };
        assert_eq!(error, &expected);
    }
}

/// The scene of the request, a bottle 0.6 full drawn at 1.8 times its size poured with `params`
/// into an empty beaker for `length` seconds.
fn poured_into_beaker(params: Params, length: u32) -> Built<StandardScene> {
    let registry = Registry::standard();
    let theme = THEME.build();
    SceneBuilder::new(
        "pour",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(u64::from(length) + 1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("bottle", "bottle", [60.0, 210.0])
            .scale(1.8)
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("beaker", "beaker", [190.0, 210.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step(
        "pour",
        &["bottle", "beaker"],
        0.5,
        0.5 + f64::from(length),
        params,
    )
    .build()
    .expect("The scene builds.")
}

#[test]
fn the_standard_pour_lets_out_only_what_the_destination_holds() {
    let built = poured_into_beaker(Params::new(), 12);
    let (bottle, beaker) = (ends(&built, "bottle"), ends(&built, "beaker"));
    assert!(bottle > 0.3, "{bottle}");
    assert!((0.9..=1.0).contains(&beaker), "{beaker}");
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    let built = poured_into_beaker(Params::new().with("keep", 0.0), 3);
    assert!(ends(&built, "bottle") < 0.05, "{}", ends(&built, "bottle"));
    assert!(ends(&built, "beaker") > 0.97, "{}", ends(&built, "beaker"));
    assert!(warned(&built, DiagnosticCode::Spilled).contains(&"beaker".to_owned()));
}

/// A scene in which a standard bottle 0.6 full pours for `seconds` into an empty flask whose mouth
/// is a quarter as wide as its base.
fn poured_into_narrow(seconds: f64) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    SceneBuilder::new(
        "narrow",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(seconds + 3.0),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("bottle", "bottle", [60.0, 210.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("flask", "narrow", [170.0, 210.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step(
        "pour",
        &["bottle", "flask"],
        0.5,
        0.5 + seconds,
        Params::new(),
    )
    .build()
    .expect("The scene builds.")
}

#[test]
fn a_short_pour_into_a_narrow_mouth_lets_out_only_what_lands_in_it() {
    let built = poured_into_narrow(4.0);
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    let flask = ends(&built, "flask");
    assert!((0.2..0.9).contains(&flask), "{flask}");
}

#[test]
fn a_long_pour_into_a_narrow_mouth_fills_it_into_its_neck() {
    let built = poured_into_narrow(12.0);
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    assert!(ends(&built, "flask") > 0.8, "{}", ends(&built, "flask"));
}

#[test]
fn a_second_standard_pour_keeps_what_the_first_left_no_room_for() {
    let registry = registry();
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "twice",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(9),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("first", "flask", [40.0, 120.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("second", "flask", [200.0, 120.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [120.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .step("pour", &["first", "tub"], 0.3, 4.3, Params::new())
    .step("pour", &["second", "tub"], 4.5, 8.5, Params::new())
    .build()
    .expect("The scene builds.");
    assert!(ends(&built, "first") < 0.05, "{}", ends(&built, "first"));
    assert!(ends(&built, "second") > 0.35, "{}", ends(&built, "second"));
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
}

#[test]
fn a_pour_keeping_all_it_holds_keys_its_source_a_handful_of_times() {
    let built = poured_into_beaker(Params::new().with("keep", 1.0), 3);
    for channel in &built.output.timeline().tracks["bottle"].channels {
        assert!(
            channel.keys.len() <= 6,
            "{:?} {}",
            channel.prop,
            channel.keys.len()
        );
    }
}

/// Centre and width of the stream of `instance` at each instant, one for each pair of opposite
/// corners of its outline.
fn streams(built: &Built<StandardScene>, instance: &str) -> Vec<Vec<(Point, f64)>> {
    built.output.timeline().tracks[&format!("{instance}--stream-liquid")]
        .outlines
        .iter()
        .map(|outline| {
            let corners = &outline.corners;
            (0..corners.len() / 2)
                .map(|index| {
                    let (left, right) = (corners[index], corners[corners.len() - 1 - index]);
                    (
                        Point::new(
                            f64::midpoint(left.x, right.x),
                            f64::midpoint(left.y, right.y),
                        ),
                        left.distance(right),
                    )
                })
                .collect()
        })
        .collect()
}

/// Sharpest turn in degrees the stream of `instance` takes at any instant between two stretches
/// it shows along.
fn sharpest_bend(built: &Built<StandardScene>, instance: &str) -> f64 {
    streams(built, instance)
        .iter()
        .flat_map(|spine| {
            spine
                .windows(3)
                .filter(|three| three.iter().all(|&(_, width)| width > 0.05))
                .map(|three| {
                    let [(first, _), (middle, _), (last, _)] = [three[0], three[1], three[2]];
                    let (before, after) = (
                        libm::atan2(middle.y - first.y, middle.x - first.x),
                        libm::atan2(last.y - middle.y, last.x - middle.x),
                    );
                    let turn = (after - before).to_degrees().abs() % 360.0;
                    libm::fminimum_num(turn, 360.0 - turn)
                })
                .collect::<Vec<_>>()
        })
        .fold(0.0, libm::fmaximum_num)
}

#[test]
fn the_standard_pour_falls_in_a_smooth_stream() {
    let built = poured_into_beaker(Params::new(), 3);
    let bend = sharpest_bend(&built, "bottle");
    assert!(bend < 35.0, "{bend}");
}

/// Widest over narrowest the stream of `instance` shows at one instant, away from its breaks.
fn unevenness(built: &Built<StandardScene>, instance: &str) -> f64 {
    let shown: Vec<Vec<f64>> = streams(built, instance)
        .iter()
        .map(|spine| spine.iter().map(|&(_, width)| width).collect::<Vec<_>>())
        .map(|widths| widths.into_iter().filter(|&width| width > 0.05).collect())
        .filter(|widths: &Vec<f64>| !widths.is_empty())
        .collect();
    assert!(!shown.is_empty(), "nothing leaves {instance}");
    shown
        .iter()
        .map(|widths| {
            let widest = widths.iter().copied().fold(0.0, libm::fmaximum_num);
            let narrowest = widths
                .iter()
                .copied()
                .fold(f64::INFINITY, libm::fminimum_num);
            widest / narrowest
        })
        .fold(1.0, libm::fmaximum_num)
}

#[test]
fn a_falling_stream_is_as_wide_where_it_lands_as_where_it_leaves() {
    for (built, instance) in [
        (dosed(None, Held::Nothing), "dispenser"),
        (poured_into_beaker(Params::new(), 3), "bottle"),
    ] {
        let uneven = unevenness(&built, instance);
        assert!(uneven < 1.01, "{instance} {uneven}");
    }
}

#[test]
fn a_jolted_flask_breaks_its_stream_instead_of_folding_it() {
    let registry = registry();
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "jolt",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("flask", "flask", [70.0, 120.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .step(
        "tween",
        &["flask"],
        0.2,
        0.5,
        Params::new().with("rotate", 110.0).with("easing", "linear"),
    )
    .step(
        "tween",
        &["flask"],
        1.2,
        1.4,
        Params::new().with("rotate", -60.0).with("easing", "linear"),
    )
    .build()
    .expect("The scene builds.");
    let bend = sharpest_bend(&built, "flask");
    assert!(bend < 35.0, "{bend}");
    assert!(
        streams(&built, "flask").iter().any(|spine| {
            let shown: Vec<bool> = spine.iter().map(|&(_, width)| width > 0.05).collect();
            shown
                .iter()
                .position(|&shown| shown)
                .zip(shown.iter().rposition(|&shown| shown))
                .is_some_and(|(first, last)| shown[first..last].contains(&false))
        }),
        "the stream never breaks"
    );
}

/// What lies in the vial of [`dosed`] as the scene starts.
#[derive(Clone, Copy)]
enum Held {
    Nothing,
    /// A disc of radius 3 let go into it.
    Disc,
    /// A powder of 10 heavy square grains.
    Powder,
}

/// The dose of `a_dispenser_on_a_bottle_doses_into_a_vial` into a vial stating `mechanics` that
/// holds `held`.
fn dosed(mechanics: Option<Mechanics>, held: Held) -> Built<StandardScene> {
    let mut registry = Registry::standard();
    registry.register_asset("disc", disc(3.0));
    registry.register_asset(
        "grain",
        SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><circle id="anchor-origin" cx="2" cy="2" r="1"/><path d="M0 0H4V4H0Z" fill="role:ink"/></svg>"#)
            .expect("The grain parses."),
    );
    let theme = THEME.build();
    let mut vial = InstanceSpec::scene("vial", "vial", [160.0, 200.0])
        .slot("liquid", "liquid")
        .slot("powder", "ink")
        .slot("solid", "ink")
        .part("liquid", full(0.0));
    if let Some(mechanics) = mechanics {
        vial = vial.mechanics(mechanics);
    }
    let mut builder = SceneBuilder::new(
        "dose",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("bottle", "bottle", [120.0, 200.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("dispenser", "dispenser", [0.0, -93.0])
            .inside("bottle")
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .instance_spec(vial)
    .step(
        "draw",
        &["dispenser"],
        0.3,
        0.9,
        Params::new().with("amount", 0.5),
    )
    .step("expel", &["dispenser"], 1.2, 1.8, Params::new());
    match held {
        Held::Nothing => {}
        Held::Disc => {
            builder = builder
                .instance_spec(
                    InstanceSpec::scene("disc", "disc", [160.0, 150.0])
                        .mechanics(Mechanics::default().density(3.0)),
                )
                .step("release", &["disc"], 0.0, 0.0, Params::new());
        }
        Held::Powder => {
            builder = builder.instance_spec(
                InstanceSpec::scene("powder", "grain", [0.0, 0.0])
                    .grains(Grains::new(10))
                    .inside("vial")
                    .mechanics(Mechanics::default().density(8.0)),
            );
        }
    }
    builder.build().expect("The scene builds.")
}

#[test]
fn a_dose_lands_in_a_vial_that_states_mechanics_as_in_one_that_does_not() {
    let unmodelled = ends(&dosed(None, Held::Nothing), "vial");
    assert!(unmodelled > 0.2, "{unmodelled}");
    for held in [Held::Nothing, Held::Disc, Held::Powder] {
        let built = dosed(Some(Mechanics::default()), held);
        let vial = ends(&built, "vial");
        assert!(
            (vial - unmodelled).abs() < 0.02,
            "{vial} against {unmodelled}"
        );
        assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    }
}

/// The standard bottle 0.6 full and stating `source` pouring for 12 seconds from 1.5 seconds on
/// into the standard beaker stating `destination`, a disc of radius `held` let go into the beaker
/// at the start when given.
fn poured_onto(
    source: Option<Mechanics>,
    destination: Option<Mechanics>,
    held: Option<f64>,
) -> Built<StandardScene> {
    let mut registry = Registry::standard();
    let theme = THEME.build();
    let mut bottle = InstanceSpec::scene("bottle", "bottle", [60.0, 210.0])
        .scale(1.8)
        .slot("liquid", "liquid")
        .part("liquid", full(0.6));
    if let Some(mechanics) = source {
        bottle = bottle.mechanics(mechanics);
    }
    let mut beaker = InstanceSpec::scene("beaker", "beaker", [190.0, 210.0])
        .slot("liquid", "liquid")
        .part("liquid", full(0.0));
    if let Some(mechanics) = destination {
        beaker = beaker.mechanics(mechanics);
    }
    if let Some(radius) = held {
        registry.register_asset("disc", disc(radius));
    }
    let mut builder = SceneBuilder::new(
        "pour",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(14),
        &registry,
        &theme,
    )
    .instance_spec(bottle)
    .instance_spec(beaker)
    .step("pour", &["bottle", "beaker"], 1.5, 13.5, Params::new());
    if held.is_some() {
        builder = builder
            .instance_spec(
                InstanceSpec::scene("disc", "disc", [188.0, 140.0])
                    .mechanics(Mechanics::default().density(3.0)),
            )
            .step("release", &["disc"], 0.0, 0.0, Params::new());
    }
    builder.build().expect("The scene builds.")
}

#[test]
fn a_pour_lands_in_a_beaker_that_states_mechanics_as_in_one_that_does_not() {
    let unmodelled = ends(&poured_onto(None, None, None), "beaker");
    let built = poured_onto(None, Some(Mechanics::default()), None);
    let beaker = ends(&built, "beaker");
    assert!(
        (beaker - unmodelled).abs() < 0.02,
        "{beaker} against {unmodelled}"
    );
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
}

#[test]
fn a_bottle_that_states_mechanics_pours_as_one_that_does_not() {
    let unmodelled = poured_onto(None, None, None);
    let built = poured_onto(Some(Mechanics::default()), None, None);
    for instance in ["bottle", "beaker"] {
        let (modelled, unmodelled) = (ends(&built, instance), ends(&unmodelled, instance));
        assert!(
            (modelled - unmodelled).abs() < 0.02,
            "{instance} ends {modelled} against {unmodelled}"
        );
    }
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
}

#[test]
fn the_standard_pour_leaves_room_for_a_disc_sunk_in_the_destination() {
    let empty = ends(
        &poured_onto(None, Some(Mechanics::default()), None),
        "beaker",
    );
    let built = poured_onto(None, Some(Mechanics::default()), Some(12.0));
    let beaker = ends(&built, "beaker");
    assert!(beaker < empty - 0.1, "{beaker} against {empty}");
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
}

/// The pour of [`poured`] into a tub 0.3 full, the flask holding a liquid of `density`.
fn poured_of_density(density: f64) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    SceneBuilder::new(
        "pour",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("flask", "flask", [70.0, 120.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6))
            .liquid(Liquid {
                density,
                ..Liquid::default()
            }),
    )
    .instance_spec(
        InstanceSpec::scene("tub", "tub", [100.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.3)),
    )
    .step(
        "tween",
        &["flask"],
        0.2,
        0.8,
        Params::new().with("rotate", 120.0),
    )
    .build()
    .expect("The scene builds.")
}

/// How far the highest point of the tub's liquid rises and falls once the pour of
/// [`poured_of_density`] of `density` reaches it.
fn crest_swing(density: f64) -> f64 {
    let built = poured_of_density(density);
    let track = &built.output.timeline().tracks["tub--surface-liquid"];
    let crests: Vec<f64> = (180..=300)
        .map(|step| {
            track
                .outline_at(f64::from(step) / 100.0)
                .expect("The tub holds liquid.")
                .iter()
                .map(|corner| corner.y)
                .fold(f64::INFINITY, libm::fminimum_num)
        })
        .collect();
    let highest = crests
        .iter()
        .copied()
        .fold(f64::INFINITY, libm::fminimum_num);
    let lowest = crests
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, libm::fmaximum_num);
    lowest - highest
}

#[test]
fn a_denser_stream_stirs_the_liquid_it_lands_in_harder() {
    let (light, dense) = (crest_swing(1.0), crest_swing(3.0));
    assert!(dense > 1.2 * light, "{dense} against {light}");
}

/// `vessel` with its liquid red in its first state, `red`, blue in its second, `blue`, and not drawn
/// in its last, `bare`.
fn stated_vessel(vessel: &str) -> SvgAsset {
    let (before, liquid) = vessel
        .split_once(r#"<g id="part-liquid">"#)
        .expect("The vessel has a liquid.");
    let (rect, after) = liquid.split_once("</g>").expect("The liquid closes.");
    let state = |name: &str| {
        format!(
            r#"<g id="state-{name}">{}</g>"#,
            rect.replace("slot:liquid", &format!("role:{name}"))
        )
    };
    let states = format!(r#"{}{}<g id="state-bare"/>"#, state("red"), state("blue"));
    SvgAsset::parse(&format!(
        r#"{before}<g id="part-liquid">{states}</g>{after}"#
    ))
    .expect("The vessel parses.")
}

/// A step on `target` named `.0` from `.1` to `.2` seconds.
type Step<'s> = (&'s str, &'s str, [f64; 2], Params);

/// A scene of `seconds` with a flask over a tub, each of [`stated_vessel`], the flask 0.6 full in the state `.0` and the tub `.2` full in the state `.1`.
fn stated(
    seconds: u64,
    (flask, tub, held): (&str, &str, f64),
    steps: &[Step<'_>],
) -> Built<StandardScene> {
    let mut registry = registry();
    registry.register_asset("flasks", stated_vessel(FLASK));
    registry.register_asset("tubs", stated_vessel(TUB));
    let theme = PAINTS.build();
    let mut scene = SceneBuilder::new(
        "states",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(seconds),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("flask", "flasks", [60.0, 120.0])
            .state(flask)
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::scene("tub", "tubs", [170.0, 235.0])
            .state(tub)
            .part("liquid", full(held)),
    );
    for (animation, target, [start, end], params) in steps {
        let targets: Vec<&str> = target.split(' ').collect();
        scene = scene.step(*animation, &targets, *start, *end, params.clone());
    }
    scene.build().expect("The scene builds.")
}

fn pours() -> Step<'static> {
    (
        "pour",
        "flask tub",
        [0.3, 8.3],
        Params::new().with("keep", 0.2),
    )
}

fn jolts(target: &str) -> Step<'_> {
    (
        "tween",
        target,
        [0.0, 0.3],
        Params::new().with("translate", [6.0, 0.0]),
    )
}

fn turns<'s>(target: &'s str, state: &str, [start, end]: [f64; 2]) -> Step<'s> {
    (
        "set-state",
        target,
        [start, end],
        Params::new().with("to", state),
    )
}

/// Square units of the whole scene painted red and blue at `time`.
fn reds_and_blues(built: &Built<StandardScene>, time: f64) -> [f64; 2] {
    let renderer = Renderer::new();
    let view = built.output.view_box();
    [RED, BLUE].map(|paint| painted_in(&renderer, &built.output, time, view, paint))
}

#[test]
fn liquid_shows_and_pours_in_the_paint_of_the_state_shown() {
    let built = stated(9, ("blue", "blue", 0.0), &[pours()]);
    for time in [0.0, 3.6, 9.0] {
        let [red, blue] = reds_and_blues(&built, time);
        assert!(red < 1.0, "{red} at {time}");
        assert!(blue > 500.0, "{blue} at {time}");
    }
    assert_eq!(built.output.exit_state().instances["tub"].mixed, []);
}

#[test]
fn liquid_starting_in_a_state_that_draws_none_takes_the_first_paint_drawn() {
    let built = stated(9, ("bare", "blue", 0.0), &[pours()]);
    let mixed = &built.output.exit_state().instances["tub"].mixed;
    assert_eq!(mixed.len(), 1, "{mixed:?}");
    assert_eq!(mixed[0].paint, "role:red");
    let [red, blue] = reds_and_blues(&built, 0.0);
    assert!(red > 500.0, "{red}");
    assert!(blue < 1.0, "{blue}");
}

#[test]
fn moving_liquid_turns_to_the_paint_of_the_state_it_changes_to() {
    let built = stated(
        3,
        ("red", "blue", 0.5),
        &[
            jolts("flask"),
            jolts("tub"),
            turns("flask", "blue", [1.0, 1.0]),
        ],
    );
    let [red, _] = reds_and_blues(&built, 0.8);
    assert!(red > 500.0, "{red}");
    for time in [1.2, 3.0] {
        let [red, blue] = reds_and_blues(&built, time);
        assert!(red < 1.0, "{red} at {time}");
        assert!(blue > 1500.0, "{blue} at {time}");
    }
    assert_eq!(built.output.exit_state().instances["flask"].mixed, []);
}

#[test]
fn liquid_half_through_its_change_shows_both_paints_by_half() {
    let built = stated(
        3,
        ("red", "blue", 0.5),
        &[jolts("flask"), turns("flask", "blue", [1.0, 2.0])],
    );
    let inside = Rect::new(50.0, 90.0, 26.0, 26.0);
    let half = painted_in(
        &Renderer::new(),
        &built.output,
        1.5,
        inside,
        mixed_colour(RED, BLUE, 0.5),
    );
    assert!(half > 0.95 * inside.width * inside.height, "{half}");
}

#[test]
fn liquid_changed_back_before_it_turned_ends_in_its_first_paint() {
    let built = stated(
        3,
        ("red", "blue", 0.5),
        &[
            jolts("flask"),
            turns("flask", "blue", [0.5, 1.5]),
            turns("flask", "red", [1.0, 2.0]),
        ],
    );
    let inside = Rect::new(50.0, 90.0, 26.0, 26.0);
    let red = painted_in(&Renderer::new(), &built.output, 3.0, inside, RED);
    assert!(red > 0.95 * inside.width * inside.height, "{red}");
    assert_eq!(built.output.exit_state().instances["flask"].mixed, []);
}

#[test]
fn liquid_poured_after_a_change_lands_in_the_new_paint() {
    let built = stated(
        9,
        ("red", "red", 0.3),
        &[pours(), turns("flask", "blue", [0.1, 0.1])],
    );
    let full = ends(&built, "tub");
    let share = (full - 0.3) / full;
    let mixed = &built.output.exit_state().instances["tub"].mixed;
    assert_eq!(mixed.len(), 1, "{mixed:?}");
    assert_eq!(mixed[0].paint, "role:blue");
    assert!((mixed[0].share - share).abs() < 0.01, "{mixed:?} {share}");
}

#[test]
fn a_continued_scene_starts_in_the_paint_its_liquid_was_turning_to() {
    let first = stated(
        2,
        ("red", "blue", 0.5),
        &[jolts("flask"), turns("flask", "blue", [1.0, 2.0])],
    );
    let mut registry = registry();
    registry.register_asset("flasks", stated_vessel(FLASK));
    registry.register_asset("tubs", stated_vessel(TUB));
    let theme = PAINTS.build();
    let next = SceneBuilder::new(
        "next",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&first.output)
    .build()
    .expect("The continued scene builds.");
    assert_eq!(
        first
            .output
            .exit_state()
            .diff(next.output.entry_state(), 1e-9),
        []
    );
    let [red, _] = reds_and_blues(&next, 0.5);
    assert!(red < 1.0, "{red}");
}

#[test]
fn liquid_keeps_its_paint_through_a_state_that_draws_none() {
    let built = stated(
        3,
        ("blue", "blue", 0.5),
        &[jolts("flask"), turns("flask", "bare", [1.0, 1.0])],
    );
    let [red, blue] = reds_and_blues(&built, 3.0);
    assert!(red < 1.0, "{red}");
    assert!(blue > 1500.0, "{blue}");
}

/// A scene of 3 seconds in which a flask 0.6 full of a red liquid holding `liquid` takes the step
/// `moves` and changes at 1 second to its blue state over `fade` seconds, its liquid drawn with `red` in the
/// one state and with `blue` in the other.
fn see_through(
    moves: Step<'_>,
    [red, blue]: [&str; 2],
    liquid: Liquid,
    fade: f64,
) -> Built<StandardScene> {
    let mut registry = registry();
    let (before, rest) = FLASK
        .split_once(r#"<rect x="0" y="2" width="40" height="78" fill="slot:liquid"/>"#)
        .expect("The flask draws its liquid.");
    let state = |name: &str, drawn: &str| {
        format!(r#"<g id="state-{name}"><rect y="2" width="40" height="78" {drawn}/></g>"#)
    };
    let drawing = format!("{before}{}{}{rest}", state("red", red), state("blue", blue));
    registry.register_asset(
        "clear",
        SvgAsset::parse(&drawing).expect("The flask parses."),
    );
    let theme = PAINTS.build();
    let mut scene = SceneBuilder::new(
        "clear",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("flask", "clear", [60.0, 120.0])
            .liquid(liquid)
            .part("liquid", full(0.6)),
    );
    for (animation, target, [start, end], params) in
        [moves, turns("flask", "blue", [1.0, 1.0 + fade])]
    {
        scene = scene.step(animation, &[target], start, end, params);
    }
    scene.build().expect("The scene builds.")
}

/// Asserts that the middle of the flask of `built` shows `paint` at `opacity` at `time`.
fn shows(built: &Built<StandardScene>, time: f64, paint: [f64; 3], opacity: f64) {
    let inside = Rect::new(52.0, 90.0, 24.0, 24.0);
    let painted = painted_in(&Renderer::new(), &built.output, time, inside, paint);
    let wanted = opacity * inside.width * inside.height;
    assert!(
        (painted - wanted).abs() < 0.03 * inside.width * inside.height,
        "{painted} for {wanted} at {time}"
    );
}

#[test]
fn a_see_through_liquid_stays_so_as_its_state_changes() {
    for (red, blue) in [
        (
            r#"fill="role:red" fill-opacity="0.5""#,
            r#"fill="role:blue" fill-opacity="0.5""#,
        ),
        (
            r#"fill="role:red" opacity="0.5""#,
            r#"fill="role:blue" opacity="0.5""#,
        ),
        (
            r#"style="fill:role:red;fill-opacity:0.5""#,
            r#"style="fill:role:blue;opacity:0.5""#,
        ),
    ] {
        let built = see_through(jolts("flask"), [red, blue], Liquid::default(), 1.0);
        shows(&built, 0.8, RED, 0.5);
        shows(&built, 1.5, mixed_colour(RED, BLUE, 0.5), 0.5);
        shows(&built, 3.0, BLUE, 0.5);
    }
}

#[test]
fn a_liquid_takes_the_opacity_of_the_state_it_changes_to() {
    let (clear, solid) = (r#"fill="role:red" opacity="0.4""#, r#"fill="role:blue""#);
    let built = see_through(jolts("flask"), [clear, solid], Liquid::default(), 1.0);
    shows(&built, 0.8, RED, 0.4);
    shows(&built, 1.5, mixed_colour(RED, BLUE, 0.5), 0.7);
    shows(&built, 3.0, BLUE, 1.0);
}

#[test]
fn a_see_through_liquid_of_two_paints_shows_both_at_its_opacity() {
    let clear = r#"fill="role:red" fill-opacity="0.5""#;
    let blue = Liquid {
        mixed: vec![Mixed {
            paint: "role:blue".to_owned(),
            share: 0.25,
        }],
        ..Liquid::default()
    };
    let built = see_through(jolts("flask"), [clear, clear], blue, 0.0);
    for time in [0.0, 3.0] {
        shows(&built, time, mixed_colour(RED, BLUE, 0.25), 0.5);
    }
}

#[test]
fn a_see_through_liquid_falls_in_its_opacity_as_its_state_changes() {
    let falling = |opacity: &str| {
        let red = format!(r#"fill="role:red" fill-opacity="{opacity}""#);
        let blue = format!(r#"fill="role:blue" fill-opacity="{opacity}""#);
        let turn = Params::new().with("rotate", 120.0);
        let built = see_through(
            ("tween", "flask", [0.2, 0.8], turn),
            [&red, &blue],
            Liquid::default(),
            0.0,
        );
        let under = Rect::new(0.0, 160.0, 240.0, 80.0);
        painted_in(&Renderer::new(), &built.output, 1.2, under, BLUE)
    };
    let (solid, clear) = (falling("1"), falling("0.5"));
    assert!(solid > 20.0, "{solid}");
    assert!(
        (clear - solid / 2.0).abs() < 0.05 * solid,
        "{clear} {solid}"
    );
}
