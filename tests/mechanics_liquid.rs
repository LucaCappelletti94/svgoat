//! Bodies sink, float and stir in the liquid of a container that states mechanics.

use core::f64::consts::{FRAC_PI_2, PI};
use core::time::Duration;
use svgoat_test_support::mechanics::disc;
use svgoat_test_support::theme::{MECHANICS, ThemeFixture};

use svgoat::liquid::{Carried, Deposit, Liquid, LiquidError, Sediment, Swing};
use svgoat::state::PartState;
use svgoat::timeline::Track;
use svgoat::{
    BuildError, Built, Hinge, Hold, InstanceSpec, Mechanics, Params, Point, Rect, Registry, Scene,
    SceneBuilder, StandardScene, SvgAsset,
};

const WIDTH: f64 = 41.0;

const DISC_AREA: f64 = PI * 12.0 * 12.0;

const THEME: ThemeFixture = ThemeFixture {
    roles: &[("liquid", "#7039D0", None)],
    ..MECHANICS
};

/// The standard beaker drawn at twice its size with its bottom at 280, `full` of `liquid`.
fn beaker(full: f64, liquid: Liquid) -> InstanceSpec {
    InstanceSpec::scene("beaker", "beaker", [200.0, 280.0])
        .scale(2.0)
        .slot("liquid", "liquid")
        .part(
            "liquid",
            PartState {
                scale_y: full,
                ..PartState::default()
            },
        )
        .liquid(liquid)
        .mechanics(Mechanics::default())
}

/// A scene of `seconds` in which `beaker` stands still and, when `disc` gives a density and
/// where its centre starts, a disc of that density is let go there.
fn scene(
    beaker: InstanceSpec,
    disc: Option<(f64, [f64; 2])>,
    seconds: f64,
) -> Result<Built<StandardScene>, BuildError> {
    let theme = THEME.build();
    let mut registry = Registry::standard();
    registry.register_asset("disc", self::disc(12.0));
    let mut builder = SceneBuilder::new(
        "sink",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs_f64(seconds),
        &registry,
        &theme,
    )
    .instance_spec(beaker);
    if let Some((density, at)) = disc {
        builder = builder
            .instance_spec(
                InstanceSpec::scene("disc", "disc", at)
                    .mechanics(Mechanics::default().density(density)),
            )
            .step("release", &["disc"], 0.0, 0.0, Params::new());
    }
    builder.build()
}

/// A scene of `seconds` in which `beaker` stands still and, when `density` is given, a disc of
/// that density is let go at `x`, 100 units down the frame.
fn dropped(
    beaker: InstanceSpec,
    density: Option<f64>,
    x: f64,
    seconds: f64,
) -> Built<StandardScene> {
    scene(
        beaker,
        density.map(|density| (density, [x, 100.0])),
        seconds,
    )
    .expect("The scene builds.")
}

/// The track of the copy of the disc that lies in the beaker.
fn held(scene: &StandardScene) -> &Track {
    scene
        .timeline()
        .tracks
        .iter()
        .find_map(|(name, track)| name.starts_with("disc--held").then_some(track))
        .expect("The disc falls into the beaker.")
}

/// First instant at which the disc in the beaker comes within half a unit of where it ends.
fn landing(scene: &StandardScene, seconds: f64) -> f64 {
    let track = held(scene);
    let end = track.pose_at(seconds);
    (0..=6000_u32)
        .map(|step| seconds * f64::from(step) / 6000.0)
        .find(|&time| {
            let pose = track.pose_at(time);
            libm::hypot(
                pose.translate_x - end.translate_x,
                pose.translate_y - end.translate_y,
            ) < 0.5
        })
        .expect("The disc ends where it ends.")
}

/// Points of the surface of the liquid at `time`, in the units of the beaker.
fn surface(scene: &StandardScene, time: f64) -> Vec<Point> {
    let corners = scene.timeline().tracks["beaker--surface-liquid"]
        .outline_at(time)
        .expect("The liquid has an outline.");
    corners[1..corners.len() - 3].to_vec()
}

/// Mean height of the surface at `time` in the units of the beaker, down positive.
fn level(scene: &StandardScene, time: f64) -> f64 {
    let points = surface(scene, time);
    points.iter().map(|point| point.y).sum::<f64>()
        / f64::from(u32::try_from(points.len()).expect("few points"))
}

/// Centre of the disc in the scene when the scene ends.
fn centre(scene: &StandardScene) -> Point {
    scene.exit_state().instances["disc"].bounds.center()
}

#[test]
fn a_modelled_beaker_states_how_full_it_is() {
    let built = dropped(beaker(0.6, Liquid::default()), Some(20.0), 197.0, 1.0);
    let exit = &built.output.exit_state().instances["beaker"];
    assert!(
        (exit.parts["liquid"].scale_y - 0.6).abs() < 1e-9,
        "{:?}",
        exit.parts
    );
}

#[test]
fn a_heavy_disc_reaches_the_floor_later_through_a_liquid_than_through_an_empty_beaker() {
    let seconds = 1.5;
    let empty = dropped(beaker(0.0, Liquid::default()), Some(20.0), 197.0, seconds).output;
    let full = dropped(beaker(1.0, Liquid::default()), Some(20.0), 197.0, seconds).output;
    let (dry, wet) = (landing(&empty, seconds), landing(&full, seconds));
    assert!(wet > dry, "through air {dry} s, through the liquid {wet} s");
    for scene in [&empty, &full] {
        let bottom = centre(scene).y + 12.0;
        assert_eq!(
            scene.exit_state().instances["disc"].inside.as_deref(),
            Some("beaker")
        );
        assert!(
            (270.0..=277.0).contains(&bottom),
            "the disc rests with its bottom at {bottom}"
        );
    }
}

/// Share of the area of the disc under the surface when `scene` ends at `seconds`.
fn share_under(scene: &StandardScene, seconds: f64) -> f64 {
    let surface = 280.0 + 2.0 * (level(scene, seconds) - 58.0);
    let depth = (centre(scene).y + 12.0 - surface).clamp(0.0, 24.0);
    let angle = 2.0 * libm::acos((12.0 - depth) / 12.0);
    (angle - libm::sin(angle)) / (2.0 * PI)
}

#[test]
fn a_light_disc_floats_with_its_share_of_area_under_the_surface() {
    let scene = dropped(beaker(0.6, Liquid::default()), Some(0.05), 197.0, 5.0).output;
    let share = share_under(&scene, 5.0);
    assert!(
        (0.04..=0.06).contains(&share),
        "{share} of the disc lies under the surface"
    );
    assert_eq!(
        scene.exit_state().instances["disc"].inside.as_deref(),
        Some("beaker")
    );
}

#[test]
fn a_light_disc_let_go_under_the_surface_rises_to_float_on_it() {
    let scene = scene(
        beaker(0.6, Liquid::default()),
        Some((0.05, [197.0, 255.0])),
        5.0,
    )
    .expect("The scene builds.")
    .output;
    let share = share_under(&scene, 5.0);
    assert!(
        (0.04..=0.06).contains(&share),
        "{share} of the disc lies under the surface"
    );
}

#[test]
fn a_held_beaker_gives_more_under_a_heavier_disc_floating_in_it() {
    let give = |density: f64| {
        let held = beaker(0.6, Liquid::default())
            .mechanics(Mechanics::default().hold(Hold::new(2.0, 0.5)));
        let scene = dropped(held, Some(density), 197.0, 4.0).output;
        assert!(
            share_under(&scene, 4.0) < 0.9,
            "the disc of density {density} floats"
        );
        scene.timeline().tracks["beaker"].pose_at(4.0).translate_y
    };
    let (light, heavier) = (give(0.1), give(0.6));
    assert!(
        heavier > light + 0.1,
        "the beaker gives {light} under the light disc and {heavier} under the heavier one"
    );
}

#[test]
fn a_liquid_out_of_range_fails_the_build() {
    for (liquid, setting) in [
        (
            Liquid {
                density: 0.0,
                ..Liquid::default()
            },
            "density",
        ),
        (
            Liquid {
                drag: -1.0,
                ..Liquid::default()
            },
            "drag",
        ),
    ] {
        assert!(
            matches!(
                scene(beaker(0.6, liquid), None, 1.0),
                Err(BuildError::Liquid {
                    error: LiquidError::OutOfRange { setting: failing, .. },
                    ..
                }) if failing == setting
            ),
            "{setting}"
        );
    }
}

#[test]
fn the_surface_rises_by_the_area_the_sunken_disc_takes_and_the_liquid_keeps_its_own() {
    let scene = dropped(beaker(0.6, Liquid::default()), Some(20.0), 197.0, 3.0).output;
    let rise = level(&scene, 0.0) - level(&scene, 3.0);
    let stated = WIDTH * 0.6 * 52.0;
    let taken = DISC_AREA / 4.0;
    assert!(
        (rise * WIDTH - taken).abs() < stated * 0.01,
        "the surface rises by {rise}, holding {} for a disc of {taken}",
        rise * WIDTH
    );
}

#[test]
fn a_disc_let_go_where_it_rests_holds_the_surface_where_it_ends_from_the_first_instant() {
    let fallen = dropped(beaker(0.6, Liquid::default()), Some(20.0), 197.0, 3.0).output;
    let rests = &fallen.exit_state().instances["disc"];
    let standing = scene(
        beaker(0.6, Liquid::default()),
        Some((20.0, [rests.x, rests.y])),
        3.0,
    )
    .expect("The scene builds.")
    .output;
    let raised = level(&fallen, 3.0);
    for time in [0.0, 1.0 / 60.0, 0.1, 3.0] {
        let at = level(&standing, time);
        assert!(
            (at - raised).abs() < 0.05,
            "the surface stands at {at} at {time} s and at {raised} beside the fallen disc"
        );
    }
    assert_eq!(
        standing.entry_state().instances["disc"].inside.as_deref(),
        Some("beaker")
    );
    assert_eq!(standing.exit_state().instances["beaker"].swing, None);
}

#[test]
fn a_disc_dropped_in_the_middle_stirs_the_surface_and_the_end_holds_how_it_moves() {
    let scene = dropped(beaker(0.6, Liquid::default()), Some(20.0), 197.0, 0.6).output;
    let bent = (1..=60_u32)
        .map(|step| 0.6 * f64::from(step) / 60.0)
        .map(|time| {
            let points = surface(&scene, time);
            let (first, last) = (points[0], points[points.len() - 1]);
            points
                .iter()
                .map(|point| {
                    let along = (point.x - first.x) / (last.x - first.x);
                    (point.y - (first.y + (last.y - first.y) * along)).abs()
                })
                .fold(0.0, libm::fmaximum_num)
        })
        .fold(0.0, libm::fmaximum_num);
    assert!(bent > 0.5, "the surface bends by at most {bent}");
    let exit = scene.exit_state();
    assert!(exit.instances["beaker"].swing.is_some());
    assert!(exit.instances["disc"].bodies.is_some());
    assert_eq!(exit.instances["disc"].inside.as_deref(), Some("beaker"));
}

#[test]
fn a_swinging_liquid_pushes_the_disc_floating_on_it() {
    let still = dropped(beaker(0.6, Liquid::default()), Some(0.05), 197.0, 1.0).output;
    let mut swinging = beaker(0.6, Liquid::default());
    swinging.swing = Some(Swing {
        tilt: 0.3,
        ..Swing::default()
    });
    let swung = dropped(swinging, Some(0.05), 197.0, 1.0).output;
    let (calm, pushed) = (centre(&still).x, centre(&swung).x);
    assert!(
        (pushed - calm).abs() > 3.0,
        "the disc ends at {calm} on a still liquid and {pushed} on a swinging one"
    );
}

/// How far a disc of density 1.5 resting on the floor of `beaker` rises from it, relative to the
/// beaker, while the beaker falls at twice gravity for a tenth of a second.
fn risen_in_a_falling(beaker: InstanceSpec) -> f64 {
    let theme = THEME.build();
    let mut registry = Registry::standard();
    registry.register_asset("disc", self::disc(12.0));
    let built = SceneBuilder::new(
        "fall",
        Rect::new(0.0, 0.0, 400.0, 400.0),
        Duration::from_secs_f64(1.2),
        &registry,
        &theme,
    )
    .instance_spec(beaker)
    .instance_spec(
        InstanceSpec::scene("disc", "disc", [197.0, 255.0])
            .mechanics(Mechanics::default().density(1.5)),
    )
    .step("release", &["disc"], 0.0, 0.0, Params::new())
    .step(
        "move",
        &["beaker"],
        1.0,
        1.1,
        Params::new()
            .with("by", [0.0, 40.0])
            .with("easing", "quad-in"),
    )
    .build()
    .expect("The scene builds.");
    let scene = &built.output;
    let (disc, beaker) = (held(scene), &scene.timeline().tracks["beaker"]);
    let above = |time: f64| beaker.pose_at(time).translate_y - disc.pose_at(time).translate_y;
    above(1.1) - above(1.0)
}

#[test]
fn a_disc_rises_slower_through_a_liquid_a_falling_container_holds_down_than_through_air() {
    let (wet, dry) = (
        risen_in_a_falling(beaker(0.6, Liquid::default())),
        risen_in_a_falling(beaker(0.0, Liquid::default())),
    );
    assert!(
        wet > 0.0 && wet < dry,
        "the disc rises {wet} through the liquid and {dry} through air"
    );
}

/// A liquid carrying a fifth of its amount, sinking at `sedimentation`.
fn suspension(sedimentation: f64) -> Liquid {
    Liquid {
        carries: vec![Carried {
            share: 0.2,
            sedimentation,
            paint: "role:ink".to_owned(),
            takes_up: None,
        }],
        ..Liquid::default()
    }
}

/// A pellet of the solid [`suspension`] carries in a beaker 0.6 full, packed at its floor under
/// clear liquid.
fn settled() -> Sediment {
    Sediment {
        layers: vec![Deposit {
            pellet: 0.12,
            afloat: 0.0,
        }],
        towards: FRAC_PI_2,
    }
}

/// Where the one solid the liquid of instance `id` carries lies when `scene` ends, with the
/// direction it packed towards.
fn sediment(scene: &StandardScene, id: &str) -> (Deposit, f64) {
    let sediment = scene.exit_state().instances[id]
        .sediment
        .clone()
        .expect("The liquid carries a solid.");
    let [layer] = sediment.layers.as_slice() else {
        panic!("The liquid carries one solid: {sediment:?}");
    };
    (layer.clone(), sediment.towards)
}

#[test]
fn a_modelled_beaker_packs_what_its_liquid_carries_beside_the_disc_sunk_in_it() {
    let scene = dropped(beaker(0.6, suspension(0.05)), Some(20.0), 197.0, 2.0).output;
    let (sediment, towards) = sediment(&scene, "beaker");
    assert!((sediment.pellet - 0.12).abs() < 0.002, "{sediment:?}");
    assert!(sediment.afloat < 1e-6, "{sediment:?}");
    assert!((towards - FRAC_PI_2).abs() < 0.01, "{towards}");
    assert!(
        scene
            .timeline()
            .tracks
            .contains_key("beaker--pellet-0-liquid")
    );
}

#[test]
fn a_modelled_beaker_that_starts_settled_keeps_its_pellet() {
    let settled_beaker = InstanceSpec {
        sediment: Some(settled()),
        ..beaker(0.6, suspension(1e-5))
    };
    let scene = scene(settled_beaker, None, 1.0)
        .expect("The scene builds.")
        .output;
    let (sediment, _) = sediment(&scene, "beaker");
    assert!((sediment.pellet - 0.12).abs() < 1e-9, "{sediment:?}");
    assert!(sediment.afloat < 1e-9, "{sediment:?}");
}

#[test]
fn a_settled_vial_dropped_into_a_beaker_keeps_its_pellet() {
    let theme = THEME.build();
    let registry = Registry::standard();
    let vial = InstanceSpec::scene("vial", "beaker", [200.0, 120.0])
        .slot("liquid", "liquid")
        .part(
            "liquid",
            PartState {
                scale_y: 0.6,
                ..PartState::default()
            },
        )
        .liquid(suspension(1e-5))
        .mechanics(Mechanics::default());
    let scene = SceneBuilder::new(
        "nest",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(beaker(0.0, Liquid::default()))
    .instance_spec(InstanceSpec {
        sediment: Some(settled()),
        ..vial
    })
    .step("release", &["vial"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene builds.")
    .output;
    assert_eq!(
        scene.exit_state().instances["vial"].inside.as_deref(),
        Some("beaker")
    );
    let sediment = scene.exit_state().instances["vial"]
        .sediment
        .clone()
        .expect("The liquid carries a solid.");
    assert!(sediment.close(&settled()), "{sediment:?}");
}

#[test]
fn a_liquid_in_a_hinged_part_of_a_modelled_instance_sloshes_as_the_part_swings() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner"><rect x="178" y="112" width="24" height="38"/></clipPath></defs>
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<circle id="anchor-pivot-cup" cx="190" cy="110" r="1"/>
<g id="part-stand"><path d="M117 220L117 104L190 104L190 110L123 110L123 220Z"/>
<g id="part-cup"><rect x="176" y="110" width="28" height="42"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="178" y="130" width="24" height="20" fill="slot:liquid" stroke="none"/></g></g></g></g>
</svg>"#;
    let theme = THEME.build();
    let mut registry = Registry::standard();
    registry.register_asset("lamp", SvgAsset::parse(drawing).expect("The lamp parses."));
    let built = SceneBuilder::new(
        "swing",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("lamp", "lamp", [120.0, 220.0])
            .slot("liquid", "liquid")
            .mechanics(Mechanics::default().hinge("cup", Hinge::new(1.5))),
    )
    .step(
        "wind",
        &["lamp"],
        0.5,
        0.8,
        Params::new().with("strength", 2000.0).with("heading", 0.0),
    )
    .build()
    .expect("The scene builds.");
    let timeline = built.output.timeline();
    let swung = (0..300)
        .map(|step| {
            timeline.tracks["lamp--part-cup"]
                .pose_at(f64::from(step) / 100.0)
                .rotate
                .abs()
        })
        .fold(0.0, libm::fmaximum_num);
    assert!(swung > 5.0, "the cup swings by {swung} degrees");
    assert!(timeline.tracks["lamp--surface-liquid"].reshapes());
}

#[test]
fn a_scene_of_no_length_keeps_a_modelled_beaker_as_full_as_it_starts() {
    let built = scene(beaker(0.6, Liquid::default()), None, 0.0).expect("The scene builds.");
    let exit = &built.output.exit_state().instances["beaker"];
    assert!(
        (exit.parts["liquid"].scale_y - 0.6).abs() < 1e-9,
        "{:?}",
        exit.parts
    );
}
