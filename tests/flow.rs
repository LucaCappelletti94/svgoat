//! Liquid leaves a container through its open mouth or a tool through its tip, and lands in the
//! containers it falls into.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::diagnostic::DiagnosticCode;
use svgoat::render::Renderer;
use svgoat::state::PartState;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{
    Built, InstanceSpec, Params, Point, Rect, Registry, RenderCtx, Scene, SceneBuilder,
    StandardScene, SvgAsset, Theme,
};

const FLASK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 80"><defs><clipPath id="inner"><path d="M14 0H26V20L40 26V80H0V26L14 20Z"/></clipPath></defs><g clip-path="url(#inner)"><g id="part-liquid"><rect x="0" y="2" width="40" height="78" fill="slot:liquid"/></g></g><circle id="anchor-origin" cx="20" cy="80" r="1"/><circle id="anchor-mouth" cx="20" cy="2" r="1"/><circle id="anchor-pivot" cx="20" cy="50" r="1"/><circle id="anchor-pivot-liquid" cx="20" cy="80" r="1"/></svg>"#;
const TUB: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 40"><defs><clipPath id="inner"><path d="M0 0H60V40H0Z"/></clipPath></defs><g clip-path="url(#inner)"><g id="part-liquid"><rect x="0" y="2" width="60" height="38" fill="slot:liquid"/></g></g><circle id="anchor-origin" cx="30" cy="40" r="1"/><circle id="anchor-mouth" cx="30" cy="2" r="1"/><circle id="anchor-pivot-liquid" cx="30" cy="40" r="1"/></svg>"#;
const DROPPER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 60"><defs><clipPath id="inner"><path d="M0 0H10V50L6 60H4L0 50Z"/></clipPath></defs><g clip-path="url(#inner)"><g id="part-liquid"><rect x="0" y="0" width="10" height="60" fill="slot:liquid"/></g></g><circle id="anchor-origin" cx="5" cy="60" r="1"/><circle id="anchor-tip" cx="5" cy="60" r="1"/><circle id="anchor-pivot-liquid" cx="5" cy="60" r="1"/></svg>"#;
const LIQUID: [u8; 3] = [0x70, 0x39, 0xD0];
const WIDTH: u32 = 960;

fn theme() -> Theme {
    let roles = [
        ("ink", "#0F172B"),
        ("paper", "#FFFFFF"),
        ("liquid", "#7039D0"),
    ]
    .into_iter()
    .map(|(name, color)| {
        (
            name.to_owned(),
            Role {
                color: color.parse().expect("A color parses."),
                pattern: None,
            },
        )
    })
    .collect::<BTreeMap<_, _>>();
    Theme::new(ThemeSpec {
        min_delta_e: 8.0,
        roles,
    })
    .expect("The theme holds.")
}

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
    let theme = theme();
    let builder = SceneBuilder::new(
        "turn",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("bottle", "bottle", at)
            .scale(scale)
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    );
    match cap {
        Some(cap) => builder
            .instance_spec(InstanceSpec::new("cap", cap, [0.0, 0.0]).attach("bottle", "mouth")),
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
    let theme = theme();
    SceneBuilder::new(
        "pour",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(seconds),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("flask", "flask", [70.0, 120.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::new("tub", "tub", [tub, 235.0])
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
    let frame = svgoat::compile::frame(scene.timeline(), time, &RenderCtx::default());
    let pixels = renderer
        .rasterise(&frame, WIDTH)
        .expect("The frame rasterises.");
    let view = scene.view_box();
    let per = f64::from(WIDTH) / view.width;
    let across = pixels.width();
    let painted: f64 = pixels
        .pixels()
        .iter()
        .zip(0_u32..)
        .filter(|&(_, index)| {
            let x = view.x + (f64::from(index % across) + 0.5) / per;
            let y = view.y + (f64::from(index / across) + 0.5) / per;
            (region.x..region.right()).contains(&x) && (region.y..region.bottom()).contains(&y)
        })
        .filter_map(|(pixel, _)| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue()]
                .iter()
                .zip(LIQUID)
                .all(|(channel, liquid)| channel.abs_diff(liquid) < 12)
                .then(|| f64::from(color.alpha()) / 255.0)
        })
        .sum();
    painted / (per * per)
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
fn a_capped_bottle_turned_upside_down_keeps_its_liquid() {
    let built = turned(Some("screw-cap"), 180.0, 60.0, [120.0, 160.0], 1.0);
    assert!((ends(&built, "bottle") - 0.6).abs() < 1e-9);
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    assert!(
        !built
            .output
            .timeline()
            .tracks
            .contains_key("bottle--stream-liquid")
    );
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
    let theme = theme();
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

#[test]
fn a_full_container_without_a_mouth_loses_nothing_when_shaken() {
    let mut registry = registry();
    registry.register_asset(
        "sealed",
        SvgAsset::parse(&FLASK.replace(r#"<circle id="anchor-mouth" cx="20" cy="2" r="1"/>"#, ""))
            .expect("The sealed flask parses."),
    );
    let theme = theme();
    let built = SceneBuilder::new(
        "shake",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::new("sealed", "sealed", [120.0, 200.0]).slot("liquid", "liquid"))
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
    let theme = theme();
    let built = SceneBuilder::new(
        "tilt",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::new("flask", "flask", [120.0, 120.0]).slot("liquid", "liquid"))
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
    let theme = theme();
    SceneBuilder::new(
        "dropper",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("source", "tub", [120.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::new("cup", "tub", [40.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .instance_spec(
        InstanceSpec::new("dropper", "dropper", tip)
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

#[test]
fn a_dropper_lifted_out_of_its_holder_and_released_keeps_its_liquid() {
    let registry = registry();
    let theme = theme();
    let built = SceneBuilder::new(
        "lift",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("source", "tub", [120.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::new("cup", "tub", [40.0, 235.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .instance_spec(
        InstanceSpec::new("dropper", "dropper", [0.0, 31.0])
            .attach("source", "mouth")
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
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
    .expect("The scene builds.");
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

#[test]
fn a_dispenser_on_a_bottle_doses_into_a_vial() {
    let registry = Registry::standard();
    let theme = theme();
    let built = SceneBuilder::new(
        "dose",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("bottle", "bottle", [120.0, 200.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::new("dispenser", "dispenser", [0.0, -93.0])
            .inside("bottle")
            .slot("liquid", "liquid")
            .part("liquid", full(0.0)),
    )
    .instance_spec(
        InstanceSpec::new("vial", "vial", [160.0, 200.0])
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
    assert!(ends(&built, "dispenser") < 1e-3);
    assert!(ends(&built, "bottle") < 0.6 - 1e-3);
    assert!(ends(&built, "vial") > 0.2, "{}", ends(&built, "vial"));
    assert_eq!(warned(&built, DiagnosticCode::Spilled), [""; 0]);
    assert_eq!(warned(&built, DiagnosticCode::ShortTransfer), [""; 0]);
    let plunger = &built.output.timeline().tracks["dispenser--part-plunger"];
    for (time, down) in [(0.0, 36.0), (0.9, 18.0), (3.0, 36.0)] {
        let at = plunger.pose_at(time).translate_y;
        assert!((at - down).abs() < 1e-9, "{at} at {time}");
    }
}

#[test]
fn a_pipette_bulb_squeezes_as_it_empties_and_swells_as_it_fills() {
    let registry = Registry::standard();
    let theme = theme();
    let built = SceneBuilder::new(
        "pipette",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("beaker", "beaker", [80.0, 225.0])
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::new("pipette", "pipette", [80.0, 212.0])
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
    .build()
    .expect("The scene builds.");
    assert!((ends(&built, "pipette") - 0.5).abs() < 1e-9);
    assert_eq!(warned(&built, DiagnosticCode::ShortTransfer), [""; 0]);
    let bulb = &built.output.timeline().tracks["pipette--part-bulb"];
    for (time, width) in [(0.0, 0.45), (3.0, 0.725)] {
        let at = bulb.pose_at(time).scale_x;
        assert!((at - width).abs() < 1e-9, "{at} at {time}");
    }
}

/// A scene of 9 seconds in which a flask 0.6 full at `flask` pours into an empty tub at `tub`
/// across for 8 seconds until it keeps `keep`.
fn decanted(flask: [f64; 2], tub: f64, keep: f64) -> Built<StandardScene> {
    let registry = registry();
    let theme = theme();
    SceneBuilder::new(
        "decant",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(9),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("flask", "flask", flask)
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::new("tub", "tub", [tub, 235.0])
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

/// The scene of the request, a bottle 0.6 full drawn at 1.8 times its size poured with `params`
/// into an empty beaker for `length` seconds.
fn poured_into_beaker(params: Params, length: u32) -> Built<StandardScene> {
    let registry = Registry::standard();
    let theme = theme();
    SceneBuilder::new(
        "pour",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(u64::from(length) + 1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("bottle", "bottle", [60.0, 210.0])
            .scale(1.8)
            .slot("liquid", "liquid")
            .part("liquid", full(0.6)),
    )
    .instance_spec(
        InstanceSpec::new("beaker", "beaker", [190.0, 210.0])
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
                        (middle.y - first.y).atan2(middle.x - first.x),
                        (last.y - middle.y).atan2(last.x - middle.x),
                    );
                    let turn = (after - before).to_degrees().abs() % 360.0;
                    turn.min(360.0 - turn)
                })
                .collect::<Vec<_>>()
        })
        .fold(0.0, f64::max)
}

#[test]
fn the_standard_pour_falls_in_a_smooth_stream() {
    let built = poured_into_beaker(Params::new(), 3);
    let bend = sharpest_bend(&built, "bottle");
    assert!(bend < 35.0, "{bend}");
}

#[test]
fn a_jolted_flask_breaks_its_stream_instead_of_folding_it() {
    let registry = registry();
    let theme = theme();
    let built = SceneBuilder::new(
        "jolt",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("flask", "flask", [70.0, 120.0])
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
    assert!(bend < 30.0, "{bend}");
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
