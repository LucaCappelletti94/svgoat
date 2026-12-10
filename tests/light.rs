//! Lights a scene states or an instance carries, and the shines and shades they draw on the
//! drawings that mark them, which face their lights however their bodies turn.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::asset::AssetError;
use svgoat::light::Source;
use svgoat::state::{DifferenceKind, PartState};
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::Prop;
use svgoat::{
    BuildError, Built, Grains, InstanceSpec, Light, LightError, Mechanics, ParamValue, Params,
    Point, Rect, Registry, RenderCtx, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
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
<g id="part-head"><circle cx="50" cy="48" r="14" fill="role:ink"/>
<path id="shine-head" d="M42 40L46 36.7" transform="rotate(-10 50 48)" fill="none" stroke="role:paper" stroke-width="1"/></g></g>
<circle id="anchor-origin" cx="50" cy="200" r="1"/>
<circle id="anchor-pivot-top" cx="50" cy="200" r="1"/>
<circle id="anchor-pivot-head" cx="50" cy="48" r="1"/>
</svg>"#;

/// A lantern whose lamp, a part, carries a light in its `lit` state, its glass marked with a
/// shine of two strokes and a hidden third.
const LANTERN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
<circle id="anchor-origin" cx="20" cy="60" r="1"/><rect x="14" y="50" width="12" height="10" fill="role:ink"/>
<g id="part-lamp"><rect x="10" y="10" width="20" height="40" fill="role:ink"/>
<g id="state-lit"><circle id="anchor-light" cx="20" cy="30" r="1"/></g><g id="state-out"/>
<g id="shine-glass" fill="none" stroke="role:paper"><path d="M12 14V20"/>
<g stroke-width="0.5"><path d="M14 12H18" transform="translate(1 0)"/></g><path d="M12 30V40" display="none"/></g></g>
<circle id="anchor-pivot-lamp" cx="20" cy="50" r="1"/></svg>"#;

/// The lantern with its lamp inside the state group that lights it.
const LANTERN_IN_STATE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
<circle id="anchor-origin" cx="20" cy="60" r="1"/><rect x="14" y="50" width="12" height="10" fill="role:ink"/>
<g id="state-lit"><g id="part-lamp"><rect x="10" y="10" width="20" height="40" fill="role:ink"/>
<circle id="anchor-light" cx="20" cy="30" r="1"/></g></g><g id="state-out"/>
<circle id="anchor-pivot-lamp" cx="20" cy="50" r="1"/></svg>"#;

/// A grain of radius 1.5 marking no shine.
const PLAIN_GRAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="1.5" fill="role:ink"/></svg>"#;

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
        ("lantern", LANTERN),
        ("lantern-in-state", LANTERN_IN_STATE),
        ("plain-grain", PLAIN_GRAIN),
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
    let group = "ball--shine--candle--light";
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
    let head = middle(&scene, "stalk--shine-head--sun--0", 1.0);
    let reach = head.distance(Point::new(50.0, 48.0));
    assert!(
        (9.0..14.0).contains(&reach),
        "{head:?} {reach} from the head"
    );
}

/// A lantern lit at `[60, 160]`, its lamp at `[60, 130]`, and a ball to its right.
fn lantern_and_ball<'a>(
    registry: &'a Registry,
    theme: &'a Theme,
    lantern: &str,
    state: Option<&str>,
) -> SceneBuilder<'a> {
    let mut spec = InstanceSpec::new("lantern", lantern, [60.0, 160.0]);
    if let Some(state) = state {
        spec = spec.state(state);
    }
    builder("lantern", 1.0, registry, theme)
        .instance_spec(spec)
        .instance("ball", "ball", [140.0, 130.0])
}

#[test]
fn a_lamp_a_part_carries_shines_on_the_ball_beside_it() {
    let (registry, theme) = (registry(), theme());
    let scene = lantern_and_ball(&registry, &theme, "lantern", Some("lit"))
        .build()
        .expect("The scene builds.")
        .output;
    let shine = middle(&scene, "ball--shine--lantern--light--0", 0.5);
    assert!(apart(shine, Point::new(-1.0, 0.0)) < 15.0, "{shine:?}");
}

#[test]
fn each_shown_shape_of_a_mark_group_is_drawn_with_the_paint_of_the_groups_around_it() {
    let (registry, theme) = (registry(), theme());
    let scene = lantern_and_ball(&registry, &theme, "lantern", Some("lit"))
        .light(sun())
        .build()
        .expect("The scene builds.")
        .output;
    let tracks = &scene.timeline().tracks;
    let shapes: Vec<&String> = tracks
        .keys()
        .filter(|id| id.starts_with("lantern--shine-glass--sun--"))
        .collect();
    assert_eq!(
        shapes,
        [
            "lantern--shine-glass--sun--0",
            "lantern--shine-glass--sun--1"
        ]
    );
    let rendered = scene.render(&RenderCtx::default()).to_string();
    let start = rendered
        .find(r#"id="svgoat-lantern--lantern--shine-glass--sun--1""#)
        .expect("The second stroke is drawn.");
    let opened = rendered[..start]
        .rfind('<')
        .expect("The stroke is an element.");
    let element = &rendered[opened..start + rendered[start..].find('>').expect("It closes.")];
    assert!(element.contains(r#"stroke-width="0.5""#), "{element}");
}

#[test]
fn a_lamp_cut_out_with_its_part_keeps_its_marks_and_shines_in_the_state_it_shone_in() {
    let (mut registry, theme) = (registry(), theme());
    for (name, drawing) in [("lamp", LANTERN), ("lamp-in-state", LANTERN_IN_STATE)] {
        let lantern = SvgAsset::parse(drawing).expect("The lantern parses.");
        let lamp = svgoat::asset::cut(&lantern, "lamp")
            .expect("The lamp cuts out.")
            .expect("The lamp is drawn.");
        registry.register_asset(name.to_owned(), lamp);
    }
    for (lamp, state, lit) in [
        ("lamp", Some("lit"), true),
        ("lamp", Some("out"), false),
        ("lamp-in-state", None, true),
    ] {
        let scene = lantern_and_ball(&registry, &theme, lamp, state)
            .light(sun())
            .build()
            .expect("The scene builds.")
            .output;
        let tracks = &scene.timeline().tracks;
        assert_eq!(
            tracks.contains_key("ball--shine--lantern--light"),
            lit,
            "{lamp} {state:?}"
        );
        assert_eq!(
            tracks.contains_key("lantern--shine-glass--sun--0"),
            lamp == "lamp",
            "{lamp} {state:?}"
        );
    }
}

/// An asset that declares the parts and marks of `info` but draws nothing.
struct Undrawn(svgoat::AssetInfo);

impl svgoat::Asset for Undrawn {
    fn info(&self) -> &svgoat::AssetInfo {
        &self.0
    }

    fn render(&self) -> svgoat::xml::Element {
        svgoat::xml::Element::new("g")
    }
}

#[test]
fn a_cut_of_a_marked_part_that_is_never_drawn_is_none() {
    let lantern = SvgAsset::parse(LANTERN).expect("The lantern parses.");
    let undrawn = Undrawn(svgoat::Asset::info(&lantern).clone());
    assert!(
        svgoat::asset::cut(&undrawn, "lamp")
            .expect("The cut holds.")
            .is_none()
    );
}

#[test]
fn a_shine_squashed_flat_is_not_drawn() {
    let (mut registry, theme) = (registry(), theme());
    registry.register_asset(
        "flat-ball",
        SvgAsset::parse(&BALL.replace(r#"id="shine""#, r#"id="shine" transform="scale(0 1)""#))
            .expect("The ball parses."),
    );
    let scene = builder("flat", 1.0, &registry, &theme)
        .light(sun())
        .instance("ball", "flat-ball", [120.0, 120.0])
        .build()
        .expect("The scene builds.")
        .output;
    let tracks = &scene.timeline().tracks;
    assert!(tracks.contains_key("ball"));
    assert!(
        !tracks.keys().any(|id| id.contains("--shine")),
        "{tracks:?}"
    );
}

#[test]
fn a_drawing_marking_one_name_twice_a_mark_on_text_or_a_mark_on_no_area_is_refused() {
    let parse = |body: &str| {
        SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">{body}</svg>"#
        ))
        .expect_err("The drawing is refused.")
    };
    let disc = r#"<circle cx="5" cy="5" r="4" fill="role:ink"/>"#;
    let twice = parse(&format!(
        r#"{disc}<path id="shine" d="M2 2H3"/><g><path id="shine" d="M2 4H3"/></g>"#
    ));
    assert!(
        matches!(&twice, AssetError::Duplicate { kind: "mark", name } if name == "shine"),
        "{twice:?}"
    );
    let text = parse(&format!(
        r#"{disc}<text id="shade-rim" x="2" y="2">a</text>"#
    ));
    assert!(
        matches!(&text, AssetError::MarkElement { id, element } if id == "shade-rim" && element == "text"),
        "{text:?}"
    );
    let bare = parse(
        r#"<line x1="1" y1="1" x2="9" y2="1" stroke="role:ink"/><path id="shine" d="M2 2H3"/>"#,
    );
    assert!(
        matches!(&bare, AssetError::MarkWithoutBody(id) if id == "shine"),
        "{bare:?}"
    );
    let used = parse(&format!(
        r##"{disc}<defs><path id="glint" d="M2 2H3"/></defs><g id="shine"><g><use href="#glint"/></g></g>"##
    ));
    assert!(
        matches!(&used, AssetError::MarkElement { id, element } if id == "shine" && element == "use"),
        "{used:?}"
    );
}

/// The `n` bytes of `rendered` before the element with id `id`, scene `scene`.
fn before<'r>(rendered: &'r str, scene: &str, id: &str, n: usize) -> &'r str {
    let at = rendered
        .find(&format!(r#"id="svgoat-{scene}--{id}""#))
        .unwrap_or_else(|| panic!("`{id}` is drawn."));
    &rendered[at.saturating_sub(n)..at]
}

#[test]
fn a_mark_keeps_the_opacity_and_style_it_is_drawn_with() {
    let (mut registry, theme) = (registry(), theme());
    let glint = r#"d="M-3 -0.9Q-2.4 -3.2 0 -3.3" fill="none""#;
    for (name, mark) in [
        (
            "faint",
            format!(r#"<path id="shine" opacity="0.5" {glint} stroke="role:paper"/>"#),
        ),
        (
            "nested",
            format!(
                r#"<g id="shine" opacity="0.5"><g opacity="0.5"><path {glint} stroke="role:paper" opacity="0.8"/></g></g>"#
            ),
        ),
        (
            "styled",
            format!(
                r#"<g id="shine"><g style="stroke:role:paper"><path {glint} style="stroke-linecap:round"/></g></g>"#
            ),
        ),
    ] {
        let drawing = BALL.replace(
            r#"<path id="shine" d="M-3 -0.9Q-2.4 -3.2 0 -3.3" fill="none" stroke="role:paper" stroke-linecap="round" stroke-width="1.5"/>"#,
            &mark,
        );
        registry.register_asset(
            name.to_owned(),
            SvgAsset::parse(&drawing).expect("The ball parses."),
        );
    }
    for (name, expected) in [
        ("faint", r#"<g opacity="0.5"><path"#),
        ("nested", r#"<g opacity="0.2"><path"#),
        ("styled", "stroke:#FFFFFF"),
    ] {
        let rendered = builder("marked", 1.0, &registry, &theme)
            .light(sun())
            .instance("ball", name, [120.0, 120.0])
            .build()
            .expect("The scene builds.")
            .output
            .render(&RenderCtx::default())
            .to_string();
        let at = rendered
            .find(r#"id="svgoat-marked--ball--shine--sun--0""#)
            .expect("The shine is drawn.");
        let element = &rendered[at.saturating_sub(300)..(at + 200).min(rendered.len())];
        assert!(element.contains(expected), "{name}: {element}");
    }
}

#[test]
fn a_shine_on_a_poured_liquid_keeps_the_paint_of_its_mark_group() {
    let (mut registry, theme) = (registry(), theme());
    let tray = TRAY.replace(
        r#"<path id="shine" d="M8 21.5H16" fill="none" stroke="role:paper" stroke-width="1"/>"#,
        r#"<g id="shine" fill="none" stroke="role:paper" stroke-width="1"><path d="M8 21.5H16"/></g>"#,
    );
    registry.register_asset(
        "painted-tray",
        SvgAsset::parse(&tray).expect("The tray parses."),
    );
    let scene = builder("poured", 1.0, &registry, &theme)
        .light(Light::distant("sun", [0.0, -1.0]))
        .instance_spec(
            InstanceSpec::new("tray", "painted-tray", [120.0, 160.0])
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
    assert!(scene.timeline().tracks.contains_key("tray--surface-liquid"));
    let rendered = scene.render(&RenderCtx::default()).to_string();
    let opened = before(&rendered, "poured", "tray--shine--sun--0", 200);
    let start = opened.rfind("<path").expect("The shine is a path.");
    assert!(
        opened[start..].contains(r##"stroke="#FFFFFF""##),
        "{}",
        &opened[start..]
    );
}

#[test]
fn a_scene_light_named_like_a_carried_light_draws_its_own_shine() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("clash", 1.0, &registry, &theme)
        .light(Light::distant("candle-light", [1.0, 0.0]).strength(0.4))
        .instance_spec(InstanceSpec::new("candle", "candle", [60.0, 160.0]).state("lit"))
        .instance("ball", "ball", [140.0, 126.0])
        .build()
        .expect("The scene builds.")
        .output;
    assert!((opacity(&scene, "ball--shine--candle-light", 0.5) - 0.4).abs() < 1e-6);
    assert!((opacity(&scene, "ball--shine--candle--light", 0.5) - 1.0).abs() < 1e-6);
    let rendered = scene.render(&RenderCtx::default()).to_string();
    let mut ids: Vec<&str> = rendered
        .split(r#"id=""#)
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count, "{ids:?}");
}

#[test]
fn a_light_step_naming_no_light_is_refused() {
    let (registry, theme) = (registry(), theme());
    let error = builder("dawn", 2.0, &registry, &theme)
        .light(sun())
        .step("light", &[], 0.0, 1.0, Params::new().with("strength", 0.2))
        .build()
        .expect_err("The step is refused.");
    assert!(
        matches!(&error, BuildError::TargetCount { got: 0, .. }),
        "{error:?}"
    );
}

#[test]
fn a_scene_light_from_nowhere_stronger_than_full_or_named_twice_is_refused() {
    let (registry, theme) = (registry(), theme());
    let refused = |lights: &[Light]| {
        let scene = lights
            .iter()
            .fold(builder("bad", 1.0, &registry, &theme), |scene, light| {
                scene.light(light.clone())
            });
        match scene.build().expect_err("The lights are refused.") {
            BuildError::Light {
                step: None, error, ..
            } => error,
            other => panic!("{other:?}"),
        }
    };
    assert!(matches!(
        refused(&[Light::distant("sun", [0.0, 0.0])]),
        LightError::Nowhere(id) if id == "sun"
    ));
    assert!(matches!(
        refused(&[sun().strength(1.5)]),
        LightError::Strength(strength) if (strength - 1.5).abs() < 1e-12
    ));
    assert!(matches!(
        refused(&[sun(), Light::at("sun", [1.0, 1.0])]),
        LightError::InvalidId(id) if id == "sun"
    ));
}

#[test]
fn a_light_step_with_a_bad_param_an_unknown_light_or_a_changed_kind_is_refused() {
    let (registry, theme) = (registry(), theme());
    let refused = |target: &str, params: Params| {
        let error = builder("bad", 2.0, &registry, &theme)
            .light(sun())
            .step("light", &[target], 0.0, 1.0, params)
            .build()
            .expect_err("The step is refused.");
        match error {
            BuildError::Light {
                step: Some(0),
                error,
                ..
            } => error,
            other => panic!("{other:?}"),
        }
    };
    let param = |name: &str, value: ParamValue| refused("sun", Params::new().with(name, value));
    for (name, value, refusal) in [
        ("strength", ParamValue::from(2.0), "strength"),
        ("strength", ParamValue::from("bright"), "strength"),
        ("from", ParamValue::from("left"), "from"),
        ("easing", ParamValue::from("wobbly"), "easing"),
        ("easing", ParamValue::from(1.0), "easing"),
    ] {
        let error = param(name, value);
        let expected = match &error {
            LightError::Strength(strength) => (strength - 2.0).abs() < 1e-12,
            LightError::Param(named) => named == refusal,
            _ => false,
        };
        assert!(expected, "{name}: {error:?}");
    }
    assert!(matches!(
        refused("moon", Params::new().with("strength", 0.5)),
        LightError::UnknownLight(id) if id == "moon"
    ));
    assert!(matches!(
        param("at", ParamValue::from([1.0, 2.0])),
        LightError::KindChange(id) if id == "sun"
    ));
    assert!(matches!(
        param("from", ParamValue::from([0.0, 0.0])),
        LightError::Nowhere(id) if id == "sun"
    ));
}

#[test]
fn a_light_moved_onto_the_middle_of_a_ball_leaves_its_shine_dark() {
    let (registry, theme) = (registry(), theme());
    let scene = builder("eclipse", 2.0, &registry, &theme)
        .light(Light::at("lamp", [200.0, 120.0]))
        .instance("ball", "ball", [120.0, 120.0])
        .step(
            "light",
            &["lamp"],
            0.5,
            1.0,
            Params::new().with("at", [120.0, 120.0]),
        )
        .build()
        .expect("The scene builds.")
        .output;
    assert!((opacity(&scene, "ball--shine--lamp", 0.25) - 1.0).abs() < 1e-6);
    assert!(opacity(&scene, "ball--shine--lamp", 1.5) < 1e-6);
    assert_eq!(
        scene.exit_state().lights["lamp"].source,
        Source::At([120.0, 120.0])
    );
}

#[test]
fn a_continued_lamp_kept_in_place_is_the_same_and_one_turned_distant_is_a_difference() {
    let (registry, theme) = (registry(), theme());
    let first = builder("first", 1.0, &registry, &theme)
        .light(Light::at("lamp", [200.0, 120.0]))
        .build()
        .expect("The first scene builds.")
        .output;
    let kept = builder("kept", 1.0, &registry, &theme)
        .continues(&first)
        .light(Light::at("lamp", [200.0, 120.0]))
        .build()
        .expect("The kept scene builds.")
        .output;
    assert_eq!(
        first.exit_state().content_diff(kept.entry_state(), 1e-6),
        []
    );
    let turned = builder("turned", 1.0, &registry, &theme)
        .continues(&first)
        .light(Light::distant("lamp", [1.0, 0.0]))
        .build()
        .expect("The turned scene builds.")
        .output;
    let differences = first.exit_state().content_diff(turned.entry_state(), 1e-6);
    assert!(
        differences
            .iter()
            .any(|difference| difference.kind == DifferenceKind::Light
                && difference.detail.starts_with("light at (200.0, 120.0)")),
        "{differences:?}"
    );
}

#[test]
fn a_light_at_full_strength_is_written_without_its_strength() {
    let full = serde_json::to_value(Light::at("lamp", [1.0, 2.0])).expect("A light writes.");
    assert_eq!(full, serde_json::json!({"id": "lamp", "at": [1.0, 2.0]}));
    let dim = Light::distant("sun", [0.0, -1.0]).strength(0.5);
    let written = serde_json::to_value(&dim).expect("A light writes.");
    assert_eq!(
        written,
        serde_json::json!({"id": "sun", "from": [0.0, -1.0], "strength": 0.5})
    );
    let read: Light = serde_json::from_value(full).expect("A light reads.");
    assert!((read.strength - 1.0).abs() < f64::EPSILON);
}

#[test]
fn grains_marking_no_shine_or_under_no_light_draw_no_shine() {
    let (registry, theme) = (registry(), theme());
    for (grain, light) in [("plain-grain", Some(sun())), ("grain", None)] {
        let mut scene = builder("poured", 1.0, &registry, &theme)
            .instance_spec(
                InstanceSpec::new("beaker", "beaker", [120.0, 220.0])
                    .scale(2.0)
                    .slot("liquid", "paper")
                    .mechanics(Mechanics::default()),
            )
            .instance_spec(
                InstanceSpec::new("sand", grain, [0.0, 0.0])
                    .grains(Grains::new(4))
                    .inside("beaker")
                    .mechanics(Mechanics::default()),
            );
        if let Some(light) = light {
            scene = scene.light(light);
        }
        let scene = scene.build().expect("The scene builds.").output;
        let tracks = &scene.timeline().tracks;
        assert!(
            tracks.keys().any(|id| id.starts_with("sand--grain-")),
            "{grain}"
        );
        assert!(!tracks.keys().any(|id| id.contains("--shine")), "{grain}");
    }
}
