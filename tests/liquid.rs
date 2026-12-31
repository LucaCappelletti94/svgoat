//! Liquids answer the motion of the containers holding them.

use core::time::Duration;
use svgoat_test_support::raster;
use svgoat_test_support::theme::{MECHANICS, ThemeFixture};

use svgoat::diagnostic::DiagnosticCode;
use svgoat::liquid::Liquid;
use svgoat::render::Renderer;
use svgoat::state::{DifferenceKind, PartState};
use svgoat::{
    Built, InstanceSpec, Params, Rect, Registry, RenderCtx, Scene, SceneBuilder, StandardScene,
    SvgAsset,
};

const THEME: ThemeFixture = ThemeFixture {
    roles: &[("liquid", "#7039D0", None)],
    ..MECHANICS
};

fn bottle(full: f64) -> InstanceSpec {
    InstanceSpec::scene("bottle", "bottle", [120.0, 210.0])
        .scale(1.8)
        .slot("liquid", "liquid")
        .part(
            "liquid",
            PartState {
                scale_y: full,
                ..PartState::default()
            },
        )
}

fn jolted(
    registry: &Registry,
    instance: InstanceSpec,
    seconds: u64,
    distance: f64,
) -> Built<StandardScene> {
    let theme = THEME.build();
    SceneBuilder::new(
        "jolt",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(seconds),
        registry,
        &theme,
    )
    .instance_spec(instance)
    .step(
        "move",
        &["bottle"],
        0.2,
        0.4,
        Params::new().with("by", [distance, 0.0]),
    )
    .build()
    .expect("The scene builds.")
}

#[test]
fn a_dispenser_drawn_full_shows_its_dose_until_it_expels_it() {
    let filled = |scale_y: f64| PartState {
        scale_y,
        ..PartState::default()
    };
    let registry = Registry::standard();
    let theme = THEME.build();
    let renderer = Renderer::new();
    let cylinder = Rect::new(100.0, 40.0, 40.0, 70.0);
    let dosed = |amount: f64, expels: bool| {
        let builder = SceneBuilder::new(
            "dose",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(3),
            &registry,
            &theme,
        )
        .instance_spec(
            InstanceSpec::scene("bottle", "bottle", [120.0, 200.0])
                .slot("liquid", "liquid")
                .part("liquid", filled(0.9)),
        )
        .instance_spec(
            InstanceSpec::scene("dispenser", "dispenser", [0.0, -93.0])
                .inside("bottle")
                .slot("liquid", "liquid")
                .part("liquid", filled(0.0)),
        )
        .instance_spec(
            InstanceSpec::scene("vial", "vial", [160.0, 200.0])
                .slot("liquid", "liquid")
                .slot("powder", "ink")
                .slot("solid", "ink")
                .part("liquid", filled(0.0)),
        )
        .step(
            "draw",
            &["dispenser"],
            0.3,
            0.9,
            Params::new().with("amount", amount),
        );
        if expels {
            builder.step("expel", &["dispenser"], 1.2, 1.8, Params::new())
        } else {
            builder
        }
        .build()
        .expect("The scene builds.")
        .output
    };
    let shown = |scene: &StandardScene, time: f64| {
        raster::painted_in(
            &renderer,
            scene,
            (time, 960),
            cylinder,
            [112.0, 57.0, 208.0],
        )
    };
    for (expels, times) in [
        (true, &[0.9, 0.95, 1.1, 1.19][..]),
        (false, &[0.95, 2.0, 3.0]),
    ] {
        let (nearly, full) = (dosed(0.999, expels), dosed(1.0, expels));
        for &time in times {
            let (nearly, full) = (shown(&nearly, time), shown(&full, time));
            assert!(nearly > 400.0, "{nearly} at {time} s");
            assert!(full >= nearly, "{full} of {nearly} at {time} s");
        }
    }
    let expelled = shown(&dosed(1.0, true), 2.5);
    assert!(expelled < 1.0, "{expelled}");
}

fn warned(built: &Built<StandardScene>, code: DiagnosticCode) -> bool {
    built
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == code)
}

#[test]
fn a_label_hiding_most_of_a_moving_surface_is_reported() {
    let registry = Registry::standard();
    assert!(warned(
        &jolted(&registry, bottle(0.6), 6, 4.0),
        DiagnosticCode::HiddenSurface
    ));
    assert!(!warned(
        &jolted(&registry, bottle(0.85), 6, 4.0),
        DiagnosticCode::HiddenSurface
    ));
}

#[test]
fn a_liquid_still_moving_at_the_end_is_reported() {
    let registry = Registry::standard();
    assert!(warned(
        &jolted(&registry, bottle(0.85), 1, 30.0),
        DiagnosticCode::Sloshing
    ));
    assert!(!warned(
        &jolted(&registry, bottle(0.85), 6, 30.0),
        DiagnosticCode::Sloshing
    ));
}

#[test]
fn a_bottle_lying_still_on_its_side_holds_its_liquid_level() {
    let registry = Registry::standard();
    let theme = THEME.build();
    let lying = bottle(0.4).pose(PartState {
        rotate: 90.0,
        ..PartState::default()
    });
    let scene = SceneBuilder::new(
        "lying",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(lying)
    .build()
    .expect("The scene builds.")
    .output;
    let corners = scene.timeline().tracks["bottle--surface-liquid"]
        .outline_at(0.5)
        .expect("The liquid has an outline.");
    let (surface, deep) = corners.split_at(corners.len() - 2);
    for corner in surface {
        assert!((corner.x - surface[0].x).abs() < 1e-6, "{corners:?}");
    }
    assert!(
        deep.iter().all(|corner| corner.x > surface[0].x),
        "{corners:?}"
    );
}

/// A scene of `instance` of asset `name`, drawn by `drawing`, jolted across for 2 seconds.
fn tray_scene(name: &str, drawing: &str, instance: InstanceSpec) -> Built<StandardScene> {
    let mut registry = Registry::standard();
    registry.register_asset(name, SvgAsset::parse(drawing).expect("The tray parses."));
    jolted(&registry, instance, 2, 30.0)
}

/// Places a bottle with the liquid slot filled.
fn bottle_instance(name: &str) -> InstanceSpec {
    InstanceSpec::scene("bottle", name, [120.0, 210.0]).slot("liquid", "liquid")
}

#[test]
fn a_liquid_in_no_clip_it_can_read_rides_its_container_unchanged() {
    let unclipped = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" fill="role:paper" stroke="role:ink">
<rect x="2" y="2" width="36" height="36"/>
<g id="part-liquid"><rect x="4" y="20" width="32" height="16" fill="slot:liquid" stroke="none"/></g>
</svg>"#;
    let relative = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner" clipPathUnits="objectBoundingBox"><rect x="0" y="0" width="1" height="1"/></clipPath></defs>
<rect x="2" y="2" width="36" height="36"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="4" y="20" width="32" height="16" fill="slot:liquid" stroke="none"/></g></g>
</svg>"#;
    let twofold = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner"><rect x="4" y="4" width="14" height="32"/><rect x="22" y="4" width="14" height="32"/></clipPath></defs>
<rect x="2" y="2" width="36" height="36"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="4" y="20" width="32" height="16" fill="slot:liquid" stroke="none"/></g></g>
</svg>"#;
    for drawing in [unclipped, relative, twofold] {
        let scene = tray_scene("open-tray", drawing, bottle_instance("open-tray")).output;
        assert!(
            !scene
                .timeline()
                .tracks
                .contains_key("bottle--surface-liquid"),
            "{drawing}"
        );
    }
}

#[test]
fn a_liquid_in_a_part_sloshes_when_that_part_moves() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner"><rect x="4" y="4" width="32" height="52"/></clipPath></defs>
<g id="part-body"><rect x="2" y="2" width="36" height="56"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="4" y="30" width="32" height="26" fill="slot:liquid" stroke="none"/></g></g>
</g>
</svg>"#;
    let mut registry = Registry::standard();
    registry.register_asset("rack", SvgAsset::parse(drawing).expect("The rack parses."));
    let theme = THEME.build();
    let scene = SceneBuilder::new(
        "rack",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(bottle_instance("rack"))
    .step(
        "tween",
        &["bottle"],
        0.2,
        0.4,
        Params::new()
            .with("part", "body")
            .with("translate", [30.0, 0.0]),
    )
    .build()
    .expect("The scene builds.")
    .output;
    assert!(scene.timeline().tracks["bottle--surface-liquid"].reshapes());
}

#[test]
fn a_liquid_drawn_after_an_empty_group_keeps_the_paint_of_its_shape() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner"><rect x="4" y="4" width="32" height="32"/></clipPath></defs>
<rect x="2" y="2" width="36" height="36"/>
<g clip-path="url(#inner)"><g id="part-liquid"><g/><rect x="4" y="20" width="32" height="16" fill="slot:liquid" stroke="none"/></g></g>
</svg>"#;
    let built = tray_scene("tray", drawing, bottle_instance("tray"));
    let svg = built
        .output
        .render(&RenderCtx::default())
        .into_string()
        .to_uppercase();
    let start = svg
        .find(r#"--BOTTLE--SURFACE-LIQUID""#)
        .expect("The liquid is drawn as its surface.");
    let tag = &svg[svg[..start].rfind('<').expect("The surface is an element.")..];
    let tag = &tag[..tag.find('>').expect("The element closes.")];
    assert!(tag.contains("#7039D0"), "{tag}");
}

#[test]
fn a_liquid_set_straight_keeps_its_surface_straight() {
    let corners = |instance: InstanceSpec| {
        let registry = Registry::standard();
        let scene = jolted(&registry, instance, 2, 30.0).output;
        let track = &scene.timeline().tracks["bottle--surface-liquid"];
        assert!(track.reshapes());
        track.outlines[0].corners.len()
    };
    let straight = Liquid {
        waves: 0,
        ..Liquid::default()
    };
    assert_eq!(corners(bottle(0.6).liquid(straight)), 4);
    assert!(corners(bottle(0.6)) > 4);
}

#[test]
fn a_bottle_squashed_flat_throughout_draws_no_surface() {
    let mut flat = bottle(0.6);
    flat.pose.scale_y = 0.0;
    let registry = Registry::standard();
    let scene = jolted(&registry, flat, 2, 30.0).output;
    assert_eq!(
        scene.timeline().tracks["bottle--surface-liquid"].outlines,
        []
    );
}

#[test]
fn a_continued_scene_moves_its_liquid_on_from_where_the_last_left_it() {
    let registry = Registry::standard();
    let theme = THEME.build();
    let first = jolted(&registry, bottle(0.85), 1, 30.0).output;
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
    let swing = first.exit_state().instances["bottle"].swing.clone();
    assert!(swing.is_some());
    assert_eq!(next.entry_state().instances["bottle"].swing, swing);
    assert_eq!(first.exit_state().diff(next.entry_state(), 1e-9), []);
    let outline = |scene: &StandardScene, time: f64| {
        scene.timeline().tracks["bottle--surface-liquid"]
            .outline_at(time)
            .expect("The liquid has an outline.")
    };
    for (end, start) in outline(&first, 1.0).iter().zip(outline(&next, 0.0)) {
        assert!(end.distance(start) < 1e-6, "{end:?} {start:?}");
    }
    assert!(next.timeline().tracks["bottle--surface-liquid"].reshapes());
}

#[test]
fn a_bottle_popping_in_keeps_its_liquid_on_time() {
    let registry = Registry::standard();
    let theme = THEME.build();
    let scene = SceneBuilder::new(
        "pop",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(bottle(0.85))
    .step("pop", &["bottle"], 1.0, 1.4, Params::new())
    .step(
        "move",
        &["bottle"],
        1.6,
        2.0,
        Params::new().with("by", [30.0, 0.0]),
    )
    .build()
    .expect("The scene builds.")
    .output;
    let track = &scene.timeline().tracks["bottle--surface-liquid"];
    let last = track.outlines.last().expect("The liquid has outlines.");
    assert!((last.time - 3.0).abs() < 1e-9, "{}", last.time);
    let resting = track.outline_at(0.5).expect("The liquid has an outline.");
    let before = track.outline_at(1.55).expect("The liquid has an outline.");
    for (one, other) in resting.iter().zip(&before) {
        assert!(one.distance(*other) < 0.25, "{one:?} {other:?}");
    }
}

#[test]
fn a_liquid_tilted_apart_at_a_join_is_a_difference() {
    let registry = Registry::standard();
    let exit = jolted(&registry, bottle(0.85), 1, 30.0)
        .output
        .exit_state()
        .clone();
    let mut entry = exit.clone();
    let bottle = entry
        .instances
        .get_mut("bottle")
        .expect("The bottle is on screen.");
    let swing = bottle.swing.as_mut().expect("The liquid moves.");
    swing.tilt += 3.0_f64.to_radians();
    let differences = exit.diff(&entry, 0.5);
    assert_eq!(differences.len(), 1, "{differences:?}");
    assert_eq!(differences[0].kind, DifferenceKind::Liquid);
}

#[test]
fn a_settled_liquid_writes_no_more_keyframes() {
    let registry = Registry::standard();
    let scene = jolted(&registry, bottle(0.85), 20, 30.0).output;
    let late = scene.timeline().tracks["bottle--surface-liquid"]
        .outlines
        .iter()
        .filter(|outline| outline.time > 8.0 && outline.time < 20.0)
        .count();
    assert_eq!(late, 0);
}

/// Largest slope of the surface of the bottle's liquid over the scene, in scene units.
fn steepest(built: &Built<StandardScene>) -> f64 {
    let timeline = built.output.timeline();
    let track = &timeline.tracks["bottle--surface-liquid"];
    (0..=30)
        .filter_map(|tenth| {
            let time = 3.0 * f64::from(tenth) / 30.0;
            let outline = track.outline_at(time)?;
            let pose = timeline.tracks["bottle"].pose_at(time);
            let (first, last) = (
                outline.first()?,
                outline.get(outline.len().checked_sub(3)?)?,
            );
            let (across, down) = (last.x - first.x, last.y - first.y);
            let turn = pose.rotate.to_radians();
            let level = (across * libm::cos(turn) - down * libm::sin(turn)).abs();
            let slope = (across * libm::sin(turn) + down * libm::cos(turn)).abs();
            (level > 1e-9).then_some(slope / level)
        })
        .fold(0.0, libm::fmaximum_num)
}

fn scene_of(instance: InstanceSpec, step: (&str, f64, f64, Params)) -> Built<StandardScene> {
    let registry = Registry::standard();
    let theme = THEME.build();
    let (animation, start, end, params) = step;
    SceneBuilder::new(
        "still",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(instance)
    .step(animation, &["bottle"], start, end, params)
    .build()
    .expect("The scene builds.")
}

#[test]
fn a_turned_bottle_popping_in_keeps_its_liquid_level() {
    let mut turned = bottle(0.6);
    turned.pose.rotate = 90.0;
    let built = scene_of(turned, ("pop", 0.5, 1.5, Params::new()));
    assert!(!warned(&built, DiagnosticCode::Sloshing));
    assert!(
        built.output.exit_state().instances["bottle"]
            .swing
            .is_none()
    );
}

#[test]
fn a_bottle_flipped_about_its_pivot_keeps_its_liquid_level() {
    let built = scene_of(
        bottle(0.6),
        ("tween", 0.2, 1.0, Params::new().with("scale", [-1.0, 1.0])),
    );
    assert!(steepest(&built) < 0.05, "{}", steepest(&built));
}

#[test]
fn a_bottle_moving_off_at_the_start_has_its_liquid_level_at_first() {
    let built = scene_of(
        bottle(0.6),
        ("move", 0.0, 1.0, Params::new().with("by", [30.0, 0.0])),
    );
    let timeline = built.output.timeline();
    let outline = timeline.tracks["bottle--surface-liquid"]
        .outline_at(0.0)
        .expect("The liquid has an outline.");
    let (first, last) = (outline[0], outline[outline.len() - 3]);
    assert!((first.y - last.y).abs() < 0.5, "{first:?} {last:?}");
}

const BEAKER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="40 40 160 160" data-tags="container">
<defs><clipPath id="inner"><path d="M60 60L60 180L180 180L180 60Z"/></clipPath></defs>
<g clip-path="url(#inner)" stroke="none"><g id="part-liquid"><rect x="60" y="60" width="120" height="120" fill="role:liquid"/></g></g>
<path d="M56 56L56 184L184 184L184 56" fill="none" stroke="role:ink" stroke-width="8"/>
<circle id="anchor-origin" cx="120" cy="120" r="1"/>
<circle id="anchor-inside" cx="120" cy="180" r="1"/>
<circle id="anchor-mouth" cx="120" cy="60" r="1"/>
</svg>"#;

/// Area of the polygon through `corners` lying inside the beaker.
fn inside_beaker(corners: &[svgoat::Point]) -> f64 {
    let mut kept = corners.to_vec();
    for (normal, level) in [
        (svgoat::Point::new(1.0, 0.0), 60.0),
        (svgoat::Point::new(-1.0, 0.0), -180.0),
        (svgoat::Point::new(0.0, 1.0), 60.0),
        (svgoat::Point::new(0.0, -1.0), -180.0),
    ] {
        let side = |point: svgoat::Point| point.x * normal.x + point.y * normal.y - level;
        let mut clipped = Vec::new();
        for (index, &point) in kept.iter().enumerate() {
            let previous = kept[(index + kept.len() - 1) % kept.len()];
            if (side(previous) >= 0.0) != (side(point) >= 0.0) {
                let fraction = side(previous) / (side(previous) - side(point));
                clipped.push(svgoat::Point::new(
                    previous.x + (point.x - previous.x) * fraction,
                    previous.y + (point.y - previous.y) * fraction,
                ));
            }
            if side(point) >= 0.0 {
                clipped.push(point);
            }
        }
        kept = clipped;
    }
    let doubled: f64 = kept
        .iter()
        .zip(kept.iter().cycle().skip(1))
        .map(|(from, to)| from.x * to.y - to.x * from.y)
        .sum();
    doubled.abs() / 2.0
}

#[test]
fn a_shallow_liquid_turned_over_fast_draws_no_more_between_keys_than_it_holds() {
    let mut registry = Registry::standard();
    registry.register_asset(
        "beaker",
        SvgAsset::parse(BEAKER).expect("The beaker parses."),
    );
    let theme = THEME.build();
    let beaker = InstanceSpec::scene("beaker", "beaker", [120.0, 120.0])
        .part(
            "liquid",
            PartState {
                scale_y: 0.02,
                ..PartState::default()
            },
        )
        .liquid(Liquid::default());
    let built = SceneBuilder::new(
        "turned",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(beaker)
    .step(
        "tween",
        &["beaker"],
        0.5,
        0.75,
        Params::new().with("rotate", 180.0),
    )
    .build()
    .expect("The scene builds.");
    let timeline = built.output.timeline();
    let track = &timeline.tracks["beaker--surface-liquid"];
    let held = 0.02 * 120.0 * 120.0;
    for step in 0..=960 {
        let time = f64::from(step) / 480.0;
        let drawn = inside_beaker(&track.outline_at(time).expect("The liquid has an outline."));
        assert!(drawn < 1.1 * held, "{drawn} at {time}");
    }
}

#[test]
fn a_bottle_poured_empty_lies_still() {
    let registry = Registry::standard();
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "poured",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::scene("bottle", "bottle", [60.0, 210.0]).slot("liquid", "liquid"))
    .instance_spec(InstanceSpec::scene("beaker", "beaker", [190.0, 210.0]).slot("liquid", "liquid"))
    .step(
        "pour",
        &["bottle", "beaker"],
        0.5,
        3.5,
        Params::new().with("keep", 0.0),
    )
    .build()
    .expect("The scene builds.");
    assert!(!warned(&built, DiagnosticCode::Sloshing));
    let timeline = built.output.timeline();
    for outline in &timeline.tracks["bottle--surface-liquid"].outlines {
        assert!(
            outline
                .corners
                .iter()
                .all(|corner| corner.x.is_finite() && corner.y.is_finite()),
            "{outline:?}"
        );
    }
}
