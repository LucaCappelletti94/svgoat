//! Lights a scene states or an instance carries, and the shines and shades they draw on the
//! drawings that mark them, which face their lights however their bodies turn.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::light::Source;
use svgoat::state::{DifferenceKind, PartState};
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::Prop;
use svgoat::{
    BuildError, Built, Grains, InstanceSpec, Light, LightError, Mechanics, Params, Point, Rect,
    Registry, RenderCtx, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
};

/// A tube 48 units wide inside and 132 deep, its wall drawn in its `front`.
const TUBE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="83 30 74 182">
<defs><path id="inside" d="M96 72L96 137L115 198L120 204L125 198L144 137L144 72Z"/></defs>
<g id="front"><path d="M92 72L92 138L112 200Q120 212 128 200L148 138L148 72" fill="none" stroke="role:ink" stroke-linecap="round" stroke-linejoin="round" stroke-width="8"/></g>
<circle id="anchor-origin" cx="120" cy="206" r="1"/>
<circle id="anchor-inside" cx="120" cy="206" r="1"/>
<circle id="anchor-mouth" cx="120" cy="72" r="1"/>
</svg>"#;

/// A steel ball of radius 6 about its origin, an ink disc with one short glint on its upper
/// left marked as its shine.
const BALL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-6 -6 12 12">
<circle id="anchor-origin" cx="0" cy="0" r="1"/><circle cx="0" cy="0" r="6" fill="role:ink"/>
<path id="shine" d="M-3 -0.9Q-2.4 -3.2 0 -3.3" fill="none" stroke="role:paper" stroke-linecap="round" stroke-width="1.5"/></svg>"#;

/// The ball with its glint drawn as one more shape.
const PAINTED_BALL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-6 -6 12 12">
<circle id="anchor-origin" cx="0" cy="0" r="1"/><circle cx="0" cy="0" r="6" fill="role:ink"/>
<path d="M-3 -0.9Q-2.4 -3.2 0 -3.3" fill="none" stroke="role:paper" stroke-linecap="round" stroke-width="1.5"/></svg>"#;

/// A ball of radius 6 with a dark crescent on its lower right marked as its shade.
const SHADED_BALL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-6 -6 12 12">
<circle id="anchor-origin" cx="0" cy="0" r="1"/><circle cx="0" cy="0" r="6" fill="role:paper"/>
<path id="shade" d="M5.5 0A5.5 5.5 0 0 1 0 5.5A4 4 0 0 0 5.5 0Z" fill="role:ink"/></svg>"#;

/// A candle whose flame, in its `lit` state, carries a light.
const CANDLE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 40">
<circle id="anchor-origin" cx="10" cy="40" r="1"/><rect x="6" y="10" width="8" height="30" fill="role:ink"/>
<g id="state-lit"><path d="M10 2L13 9L7 9Z" fill="role:ink"/><circle id="anchor-light" cx="10" cy="6" r="1"/></g>
<g id="state-out"/></svg>"#;

/// A tray holding a liquid, a stripe of shine marked on the liquid's top left.
const TRAY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner"><rect x="4" y="4" width="32" height="32"/></clipPath></defs>
<rect x="2" y="2" width="36" height="36"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="4" y="20" width="32" height="16" fill="slot:liquid" stroke="none"/>
<path id="shine" d="M8 21.5H16" fill="none" stroke="role:paper" stroke-width="1"/></g></g>
</svg>"#;

/// A grain of radius 1.5 about the middle of its drawing, its glint on its upper left marked.
const GRAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="1.5" fill="role:ink"/>
<path id="shine" d="M19 19.3L19.6 18.9" fill="none" stroke="role:paper" stroke-width="0.4"/></svg>"#;

/// A stalk 140 units tall bending along its spine under a round head, a stripe of shine marked
/// across its tip.
const STALK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 200">
<g id="part-top"><path d="M47 200L47 60L53 60L53 200Z" fill="role:ink"/>
<path id="spine-top" d="M50 200L50 60" fill="none"/>
<path id="shine" d="M48.5 61.5H51.5" fill="none" stroke="role:paper" stroke-width="1"/>
<g id="part-head"><circle cx="50" cy="48" r="14" fill="role:ink"/></g></g>
<circle id="anchor-origin" cx="50" cy="200" r="1"/>
<circle id="anchor-pivot-top" cx="50" cy="200" r="1"/>
<circle id="anchor-pivot-head" cx="50" cy="48" r="1"/>
</svg>"#;

fn theme() -> Theme {
    let roles = [("ink", "#0F172B"), ("paper", "#FFFFFF")]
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

fn registry() -> Registry {
    let mut registry = Registry::standard();
    for (name, drawing) in [
        ("tube", TUBE),
        ("ball", BALL),
        ("painted-ball", PAINTED_BALL),
        ("shaded-ball", SHADED_BALL),
        ("candle", CANDLE),
        ("tray", TRAY),
        ("grain", GRAIN),
        ("stalk", STALK),
    ] {
        registry.register_asset(
            name.to_owned(),
            SvgAsset::parse(drawing).expect("The drawing parses."),
        );
    }
    registry
}

/// A scene of `seconds` in a view 240 units square.
fn builder<'a>(
    id: &str,
    seconds: f64,
    registry: &'a Registry,
    theme: &'a Theme,
) -> SceneBuilder<'a> {
    SceneBuilder::new(
        id,
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(seconds),
        registry,
        theme,
    )
}

/// The light from the upper left.
fn sun() -> Light {
    Light::distant("sun", [-1.0, -1.0])
}

/// Middle of the corners of the shape `path` draws at `time`, in the units of its group.
fn middle(scene: &StandardScene, path: &str, time: f64) -> Point {
    let corners = scene.timeline().tracks[path]
        .outline_at(time)
        .unwrap_or_else(|| panic!("`{path}` has an outline."));
    let (x, y, count) = corners
        .iter()
        .fold((0.0, 0.0, 0.0), |(x, y, count), corner| {
            (x + corner.x, y + corner.y, count + 1.0)
        });
    Point::new(x / count, y / count)
}

/// `local` as instance `id` turns and scales it when `scene` ends.
fn ending(scene: &StandardScene, id: &str, local: Point) -> Point {
    let state = &scene.exit_state().instances[id];
    let (x, y) = (local.x * state.scale_x, local.y * state.scale_y);
    let (sin, cos) = state.rotate.to_radians().sin_cos();
    Point::new(x * cos - y * sin, x * sin + y * cos)
}

/// Angle in degrees between `first` and `second`.
fn apart(first: Point, second: Point) -> f64 {
    let turn =
        (first.x * second.y - first.y * second.x).atan2(first.x * second.x + first.y * second.y);
    turn.to_degrees().abs()
}

/// Opacity of the group `id` at `time`.
fn opacity(scene: &StandardScene, id: &str, time: f64) -> f64 {
    scene.timeline().tracks[id]
        .channels
        .iter()
        .find(|channel| channel.prop == Prop::Opacity)
        .map_or(1.0, |channel| channel.value_at(time))
}

/// Three balls released over the tube, under `light` when given.
fn dropped(
    registry: &Registry,
    theme: &Theme,
    ball: &str,
    light: Option<Light>,
) -> Built<StandardScene> {
    let mut scene = builder("dropped", 4.0, registry, theme).instance_spec(
        InstanceSpec::new("tube", "tube", [120.0, 206.0]).mechanics(Mechanics::default()),
    );
    if let Some(light) = light {
        scene = scene.light(light);
    }
    for (id, place) in [
        ("ball-0", [120.0, 100.0]),
        ("ball-1", [112.0, 82.0]),
        ("ball-2", [128.0, 64.0]),
    ] {
        scene = scene
            .instance_spec(
                InstanceSpec::new(id, ball, place).mechanics(Mechanics::default().density(8.0)),
            )
            .step("release", &[id], 0.0, 0.0, Params::new());
    }
    scene.build().expect("The scene builds.")
}

#[test]
fn balls_rolling_to_rest_end_with_their_shine_towards_the_light() {
    let (registry, theme) = (registry(), theme());
    let scene = dropped(&registry, &theme, "ball", Some(sun())).output;
    let turns: Vec<f64> = ["ball-0", "ball-1", "ball-2"]
        .iter()
        .map(|id| scene.exit_state().instances[*id].rotate)
        .collect();
    assert!(
        turns
            .iter()
            .any(|turn| (turn + 180.0).rem_euclid(360.0) - 180.0 > 60.0),
        "{turns:?}"
    );
    for id in ["ball-0", "ball-1", "ball-2"] {
        for time in [0.0, 4.0] {
            let shine = middle(&scene, &format!("{id}--shine--sun--0"), time);
            let seen = if time == 0.0 {
                shine
            } else {
                ending(&scene, id, shine)
            };
            assert!(
                apart(seen, Point::new(-1.0, -1.0)) < 15.0,
                "{id} at {time}: {seen:?}"
            );
        }
    }
}

#[test]
fn a_drawing_marking_no_shine_plays_as_without_a_light() {
    let (registry, theme) = (registry(), theme());
    let lit = dropped(&registry, &theme, "painted-ball", Some(sun())).output;
    let unlit = dropped(&registry, &theme, "painted-ball", None).output;
    assert_eq!(
        lit.render(&RenderCtx::default()),
        unlit.render(&RenderCtx::default())
    );
}

#[test]
fn a_mirrored_ball_keeps_its_shine_towards_the_light() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("mirrored", 1.0, &registry, &theme)
        .light(Light::distant("sun", [-1.0, 0.0]))
        .instance("ball", "ball", [120.0, 120.0])
        .step(
            "tween",
            &["ball"],
            0.0,
            0.5,
            Params::new().with("scale", [-1.0, 1.0]),
        )
        .build()
        .expect("The scene builds.")
        .output;
    let seen = ending(&scene, "ball", middle(&scene, "ball--shine--sun--0", 1.0));
    assert!(apart(seen, Point::new(-1.0, 0.0)) < 15.0, "{seen:?}");
}

#[test]
fn a_light_at_a_place_shines_on_the_side_of_a_body_facing_it() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("lamp", 1.0, &registry, &theme)
        .light(Light::at("lamp", [200.0, 120.0]))
        .instance("ball", "ball", [120.0, 120.0])
        .build()
        .expect("The scene builds.")
        .output;
    let shine = middle(&scene, "ball--shine--lamp--0", 0.5);
    assert!(apart(shine, Point::new(1.0, 0.0)) < 15.0, "{shine:?}");
}

#[test]
fn a_ball_is_shaded_on_the_side_away_from_the_light() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("shaded", 1.0, &registry, &theme)
        .light(Light::distant("sun", [1.0, 0.0]))
        .instance("ball", "shaded-ball", [120.0, 120.0])
        .step(
            "tween",
            &["ball"],
            0.0,
            0.5,
            Params::new().with("rotate", 130.0),
        )
        .build()
        .expect("The scene builds.")
        .output;
    let seen = ending(&scene, "ball", middle(&scene, "ball--shade--0", 1.0));
    assert!(apart(seen, Point::new(-1.0, 0.0)) < 15.0, "{seen:?}");
    assert!((opacity(&scene, "ball--shade", 1.0) - 1.0).abs() < 1e-6);
}

#[test]
fn a_candle_lights_a_ball_only_while_it_burns() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("candle", 3.0, &registry, &theme)
        .instance_spec(InstanceSpec::new("candle", "candle", [60.0, 160.0]).state("lit"))
        .instance("ball", "ball", [140.0, 126.0])
        .step(
            "set-state",
            &["candle"],
            1.0,
            1.5,
            Params::new().with("to", "out"),
        )
        .build()
        .expect("The scene builds.")
        .output;
    let group = "ball--shine--candle-light";
    let shine = middle(&scene, &format!("{group}--0"), 0.5);
    assert!(apart(shine, Point::new(-1.0, 0.0)) < 15.0, "{shine:?}");
    assert!((opacity(&scene, group, 0.5) - 1.0).abs() < 1e-6);
    assert!(opacity(&scene, group, 2.5) < 1e-6);
}

#[test]
fn a_light_step_moves_and_dims_the_light_and_the_shine_follows() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("dawn", 3.0, &registry, &theme)
        .light(sun())
        .instance("ball", "ball", [120.0, 120.0])
        .step(
            "light",
            &["sun"],
            1.0,
            2.0,
            Params::new().with("from", [1.0, -1.0]),
        )
        .step(
            "light",
            &["sun"],
            2.0,
            2.5,
            Params::new().with("strength", 0.5),
        )
        .build()
        .expect("The scene builds.")
        .output;
    let shine = middle(&scene, "ball--shine--sun--0", 3.0);
    assert!(apart(shine, Point::new(1.0, -1.0)) < 15.0, "{shine:?}");
    assert!((opacity(&scene, "ball--shine--sun", 3.0) - 0.5).abs() < 0.02);
    let exit = &scene.exit_state().lights["sun"];
    let Source::From([x, y]) = exit.source else {
        panic!("The sun stays far away: {exit:?}");
    };
    assert!(
        apart(Point::new(x, y), Point::new(1.0, -1.0)) < 1e-6,
        "{exit:?}"
    );
    assert!((exit.strength - 0.5).abs() < 1e-9);
}

#[test]
fn a_light_step_starting_before_the_last_on_the_same_light_ends_is_refused() {
    let (registry, theme) = (registry(), theme());
    let error = builder("dawn", 3.0, &registry, &theme)
        .light(sun())
        .instance("ball", "ball", [120.0, 120.0])
        .step(
            "light",
            &["sun"],
            1.0,
            2.0,
            Params::new().with("strength", 0.2),
        )
        .step(
            "light",
            &["sun"],
            1.5,
            2.5,
            Params::new().with("strength", 0.8),
        )
        .build()
        .expect_err("The steps overlap.");
    assert!(
        matches!(
            &error,
            BuildError::Light { step: Some(_), error: LightError::Overlap(id), .. } if id == "sun"
        ),
        "{error:?}"
    );
}

#[test]
fn a_continued_scene_keeps_its_lights_and_a_changed_light_is_a_difference() {
    let (registry, theme) = (registry(), theme());
    let first = builder("first", 1.0, &registry, &theme)
        .light(sun())
        .instance("ball", "ball", [120.0, 120.0])
        .build()
        .expect("The first scene builds.")
        .output;
    let kept = builder("kept", 1.0, &registry, &theme)
        .continues(&first)
        .build()
        .expect("The kept scene builds.")
        .output;
    assert_eq!(kept.entry_state().lights, first.exit_state().lights);
    assert_eq!(
        first.exit_state().content_diff(kept.entry_state(), 1e-6),
        []
    );
    let moved = builder("moved", 1.0, &registry, &theme)
        .continues(&first)
        .light(Light::distant("sun", [1.0, -1.0]))
        .build()
        .expect("The moved scene builds.")
        .output;
    let differences = first.exit_state().content_diff(moved.entry_state(), 1e-6);
    assert!(
        differences
            .iter()
            .any(|difference| difference.kind == DifferenceKind::Light
                && difference.instance == "sun"),
        "{differences:?}"
    );
}

#[test]
fn the_shine_on_a_liquid_stays_on_its_surface_as_its_container_tilts() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("tilted", 3.0, &registry, &theme)
        .light(Light::distant("sun", [0.0, -1.0]))
        .instance_spec(
            InstanceSpec::new("tray", "tray", [120.0, 160.0])
                .slot("liquid", "ink")
                .part(
                    "liquid",
                    PartState {
                        scale_y: 1.0,
                        ..PartState::default()
                    },
                ),
        )
        .step(
            "tween",
            &["tray"],
            0.2,
            0.6,
            Params::new().with("rotate", 30.0),
        )
        .build()
        .expect("The scene builds.")
        .output;
    let surface = scene.timeline().tracks["tray--surface-liquid"]
        .outline_at(3.0)
        .expect("The liquid has an outline.");
    let (sin, cos) = (-scene.exit_state().instances["tray"].rotate)
        .to_radians()
        .sin_cos();
    let up = Point::new(sin, -cos);
    let height = |point: Point| point.x * up.x + point.y * up.y;
    let top = surface
        .iter()
        .map(|&corner| height(corner))
        .fold(f64::MIN, f64::max);
    let shine = middle(&scene, "tray--shine--sun--0", 3.0);
    assert!(
        (0.0..3.0).contains(&(top - height(shine))),
        "{shine:?} under a surface at {top}: {surface:?}"
    );
}

#[test]
fn every_grain_of_a_mass_gets_its_own_shine_towards_the_light() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("poured", 3.0, &registry, &theme)
        .light(sun())
        .instance_spec(
            InstanceSpec::new("beaker", "beaker", [120.0, 220.0])
                .scale(2.0)
                .slot("liquid", "paper")
                .mechanics(Mechanics::default()),
        )
        .instance_spec(
            InstanceSpec::new("sand", "grain", [0.0, 0.0])
                .grains(Grains::new(12))
                .inside("beaker")
                .mechanics(Mechanics::default()),
        )
        .build()
        .expect("The scene builds.")
        .output;
    let tracks = &scene.timeline().tracks;
    let grains: Vec<&String> = tracks
        .keys()
        .filter(|id| id.starts_with("sand--grain-") && !id.contains("--shine"))
        .collect();
    assert_eq!(grains.len(), 12, "{grains:?}");
    for grain in grains {
        let shine = middle(&scene, &format!("{grain}--shine--sun--0"), 3.0);
        let local = Point::new(shine.x - 20.0, shine.y - 20.0);
        let (sin, cos) = tracks[grain.as_str()]
            .pose_at(3.0)
            .rotate
            .to_radians()
            .sin_cos();
        let seen = Point::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos);
        assert!(
            apart(seen, Point::new(-1.0, -1.0)) < 15.0,
            "{grain}: {seen:?}"
        );
    }
}

#[test]
fn the_shine_on_a_bending_stalk_follows_its_bent_outline() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("sway", 2.0, &registry, &theme)
        .light(Light::distant("sun", [0.0, -1.0]))
        .instance_spec(
            InstanceSpec::new("stalk", "stalk", [120.0, 220.0])
                .mechanics(Mechanics::default().modulus(1.0e9)),
        )
        .step(
            "wind",
            &["stalk"],
            0.0,
            0.5,
            Params::new().with("strength", 300.0),
        )
        .build()
        .expect("The scene builds.")
        .output;
    let bent = &scene.timeline().tracks["stalk--bend-0"];
    for time in [0.4, 0.6, 0.8, 1.0] {
        let tip = bent
            .outline_at(time)
            .expect("The stalk bends.")
            .into_iter()
            .min_by(|first, second| first.y.total_cmp(&second.y))
            .expect("The stalk has corners.");
        let shine = middle(&scene, "stalk--shine--sun--0", time);
        assert!(
            shine.distance(tip) < 5.0,
            "{shine:?} away from {tip:?} at {time}"
        );
    }
    let leaning = bent.outline_at(1.0).expect("The stalk bends.");
    assert!(
        leaning
            .iter()
            .all(|corner| corner.x > 60.0 || corner.y > 100.0),
        "{leaning:?}"
    );
}
