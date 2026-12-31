//! A liquid takes up the grains of a powder lying under it while it is stirred.

use core::time::Duration;
use svgoat_test_support::theme::{MECHANICS, ThemeFixture};

use svgoat::liquid::{Carried, Extract, Liquid, LiquidError, Uptake};
use svgoat::state::{DifferenceKind, InstanceState, PartState};
use svgoat::{
    BuildError, Built, Grains, InstanceSpec, Mechanics, Params, Rect, Registry, Scene,
    SceneBuilder, StandardScene, SvgAsset,
};

const TUBE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="83 30 74 182" data-tags="container">
<defs><clipPath id="inner"><path d="M96 72L96 137L115 198L120 204L125 198L144 137L144 72Z"/></clipPath><path id="inside" d="M96 72L96 137L115 198L120 204L125 198L144 137L144 72Z"/></defs>
<g clip-path="url(#inner)" stroke="none"><g id="part-liquid"><rect x="96" y="72" width="48" height="132" fill="role:liquid"/></g></g>
<path d="M92 72L92 138L112 200Q120 212 128 200L148 138L148 72" fill="none" stroke="role:ink" stroke-linecap="round" stroke-linejoin="round" stroke-width="8"/>
<circle id="anchor-origin" cx="120" cy="206" r="1"/>
<circle id="anchor-inside" cx="120" cy="204" r="1"/>
<circle id="anchor-mouth" cx="120" cy="72" r="1"/>
<circle id="anchor-pivot-liquid" cx="120" cy="204" r="1"/>
</svg>"#;

const INSIDE: [[f64; 2]; 7] = [
    [96.0, 72.0],
    [96.0, 137.0],
    [115.0, 198.0],
    [120.0, 204.0],
    [125.0, 198.0],
    [144.0, 137.0],
    [144.0, 72.0],
];

const LID: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="83 50 74 24">
<rect x="86" y="58" width="68" height="14" fill="role:ink"/>
<circle id="anchor-origin" cx="120" cy="72" r="1"/>
</svg>"#;

const DISC: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12">
<circle id="anchor-origin" cx="6" cy="6" r="1"/><circle cx="6" cy="6" r="6" fill="role:ink"/></svg>"#;

const GRAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4">
<circle id="anchor-origin" cx="2" cy="2" r="1"/><path d="M1 1H3V3H1Z" fill="role:sample"/></svg>"#;

const GRAIN_AREA: f64 = 4.0;

const STIRRED_SECONDS: f64 = 0.25;

const SHAKING: f64 = 2.0;

const STIRRING: f64 = 100.0;

const DISCS: [[f64; 2]; 3] = [[120.0, 188.0], [113.5, 175.5], [126.5, 174.5]];

const THEME: ThemeFixture = ThemeFixture {
    roles: &[
        ("liquid", "#0084D1", None),
        ("sample", "#009966", None),
        ("extract", "#E17100", None),
    ],
    ..MECHANICS
};

fn registry() -> Registry {
    let mut registry = Registry::standard();
    for (name, drawing) in [
        ("tube", TUBE),
        ("lid", LID),
        ("disc", DISC),
        ("grain", GRAIN),
    ] {
        registry.register_asset(
            name.to_owned(),
            SvgAsset::parse(drawing).expect("A drawing parses."),
        );
    }
    registry
}

/// Taking up `powder` after `seconds` of stirring, tinting the liquid in the extract paint.
fn uptake(seconds: f64) -> Uptake {
    Uptake {
        mass: "powder".to_owned(),
        seconds: Some(seconds),
        material: None,
        shaking: SHAKING,
        stirring: STIRRING,
        tint: Some("role:extract".to_owned()),
    }
}

/// A clear liquid whose one solid takes up what `uptake` states.
fn taking_up(uptake: Uptake) -> Liquid {
    Liquid {
        carries: vec![Carried {
            share: 0.0,
            sedimentation: 1.0e-4,
            paint: "role:sample".to_owned(),
            takes_up: Some(uptake),
        }],
        ..Liquid::default()
    }
}

/// A clear liquid that takes up `powder` after `seconds` of stirring, tinting itself in the
/// extract paint.
fn extracting(seconds: f64) -> Liquid {
    taking_up(uptake(seconds))
}

/// The one solid the liquid of `tube` carries.
fn solid(tube: &InstanceState) -> &Carried {
    let [carried] = tube.carries.as_slice() else {
        panic!("The liquid carries one solid: {tube:?}");
    };
    carried
}

fn powder(count: u32) -> InstanceSpec {
    InstanceSpec::scene("powder", "grain", [0.0, 0.0])
        .grains(Grains::new(count))
        .inside("tube")
        .mechanics(Mechanics::default())
}

/// How the tube is moved.
#[derive(Clone, Copy, PartialEq)]
enum Move {
    Still,
    /// Moved 5 units up and down eight times a second from 0.5 s to 3 s.
    Shaken,
    /// Carried 30 units sideways once from 0.5 s over this many seconds.
    Carried(f64),
}

/// The tube 0.45 deep in `liquid` with its lid and a powder of 40 grains in it, shaken with
/// three heavy discs in it when `shaken`.
fn scene(liquid: Liquid, shaken: bool) -> Built<StandardScene> {
    if shaken {
        filled(liquid, 0.45, 40, Move::Shaken, &DISCS)
    } else {
        filled(liquid, 0.45, 40, Move::Still, &[])
    }
}

/// The tube of a scene of 4 s `depth` deep, with a powder of `count` grains and a heavy disc
/// released at each of `discs`, moved as `motion` says.
fn filled(
    liquid: Liquid,
    depth: f64,
    count: u32,
    motion: Move,
    discs: &[[f64; 2]],
) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    let tube = InstanceSpec::scene("tube", "tube", [120.0, 206.0])
        .part(
            "liquid",
            PartState {
                scale_y: depth,
                ..PartState::default()
            },
        )
        .liquid(liquid)
        .mechanics(Mechanics::default());
    let mut scene = SceneBuilder::new(
        "wet",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .instance_spec(tube)
    .instance_spec(InstanceSpec::scene("lid", "lid", [120.0, 72.0]).mechanics(Mechanics::default()))
    .instance_spec(powder(count));
    for (index, &at) in discs.iter().enumerate() {
        let id = format!("disc-{index}");
        scene = scene
            .instance_spec(
                InstanceSpec::scene(&id, "disc", at)
                    .mechanics(Mechanics::default().density(8.0).restitution(0.5)),
            )
            .step("release", &[id.as_str()], 0.0, 0.0, Params::new());
    }
    if let Move::Carried(span) = motion {
        for thing in ["tube", "lid"] {
            scene = scene.step(
                "tween",
                &[thing],
                0.5,
                0.5 + span,
                Params::new()
                    .with("translate", [30.0, 0.0])
                    .with("easing", "bezier(0.65,0,0.35,1)"),
            );
        }
    } else if motion == Move::Shaken {
        let quarter = 1.0 / 32.0;
        let (mut instant, mut offset, mut heading) = (0.5, 0.0, -1.0);
        while instant + 2.0 * quarter <= 3.0 {
            let (by, span) = if offset == 0.0 {
                (heading * 5.0, quarter)
            } else {
                (heading * 10.0, 2.0 * quarter)
            };
            for thing in ["tube", "lid"] {
                scene = scene.step(
                    "tween",
                    &[thing],
                    instant,
                    instant + span,
                    Params::new().with("translate", [0.0, by]),
                );
            }
            offset += by;
            instant += span;
            heading = -heading;
        }
        for thing in ["tube", "lid"] {
            scene = scene.step(
                "tween",
                &[thing],
                instant,
                instant + quarter,
                Params::new().with("translate", [0.0, -offset]),
            );
        }
    }
    scene.build().expect("The scene builds.")
}

fn full() -> f64 {
    INSIDE
        .iter()
        .zip(INSIDE.iter().cycle().skip(1))
        .map(|(from, to)| from[0] * to[1] - to[0] * from[1])
        .sum::<f64>()
        .abs()
        / 2.0
}

/// Area of the grains of the powder and of the solid the tube's liquid carries, as the scene
/// starts and as it ends.
fn areas(built: &Built<StandardScene>) -> [(f64, f64); 2] {
    [built.output.entry_state(), built.output.exit_state()].map(|state| {
        let grains = state.instances["powder"].heap.as_ref().map_or(0.0, |heap| {
            heap.grains
                .iter()
                .map(|grain| GRAIN_AREA * grain.size * grain.size)
                .sum()
        });
        let tube = &state.instances["tube"];
        let solid: f64 = tube
            .sediment
            .iter()
            .flat_map(|sediment| sediment.layers.iter().zip(&tube.carries))
            .map(|(layer, carried)| (layer.pellet + carried.share * layer.afloat) * full())
            .sum();
        (grains, solid)
    })
}

fn grains_left(built: &Built<StandardScene>) -> usize {
    built.output.exit_state().instances["powder"]
        .heap
        .as_ref()
        .map_or(0, |heap| heap.grains.len())
}

#[test]
fn a_shaken_tube_takes_up_the_powder_its_liquid_names() {
    let built = scene(extracting(STIRRED_SECONDS), true);
    let left = grains_left(&built);
    assert!(left < 40, "{left}");
    let tube = &built.output.exit_state().instances["tube"];
    let carried = solid(tube);
    assert!(carried.share > 0.0, "{carried:?}");
    let sediment = tube.sediment.as_ref().expect("The solid lies somewhere.");
    assert!(sediment.layers[0].afloat > 0.0, "{sediment:?}");
}

#[test]
fn a_tube_left_still_keeps_its_powder_a_heap() {
    let built = scene(extracting(STIRRED_SECONDS), false);
    assert_eq!(grains_left(&built), 40);
    let exit = built.output.exit_state();
    let carried = solid(&exit.instances["tube"]);
    assert!(carried.share.abs() < 1e-12, "{carried:?}");
}

#[test]
fn a_liquid_stirred_for_less_than_its_seconds_keeps_its_powder() {
    let built = scene(extracting(10.0), true);
    assert_eq!(grains_left(&built), 40);
}

#[test]
fn a_liquid_naming_no_mass_leaves_the_powder_alone() {
    let built = scene(Liquid::default(), true);
    assert_eq!(grains_left(&built), 40);
    let tube = &built.output.exit_state().instances["tube"];
    assert!(
        tube.carries.is_empty() && tube.sediment.is_none(),
        "{tube:?}"
    );
}

#[test]
fn the_grains_and_the_solid_taken_up_keep_their_area() {
    let built = scene(extracting(STIRRED_SECONDS), true);
    let [(grains_before, solid_before), (grains_after, solid_after)] = areas(&built);
    assert!(solid_before.abs() < 1e-9, "{solid_before}");
    assert!(
        grains_after < grains_before,
        "{grains_after} {grains_before}"
    );
    let one_grain = GRAIN_AREA * 1.15 * 1.15;
    let lost = (grains_before + solid_before) - (grains_after + solid_after);
    assert!(lost.abs() <= one_grain, "{lost}");
}

#[test]
fn a_deep_liquid_takes_up_its_powder_grain_by_grain() {
    let built = filled(extracting(STIRRED_SECONDS), 0.7, 200, Move::Shaken, &DISCS);
    let track = &built.output.timeline().tracks["tube--turbid-0-liquid"];
    let veils: Vec<f64> = (0..=240)
        .map(|frame| track.pose_at(f64::from(frame) / 60.0).opacity)
        .collect();
    let deepest = veils.iter().copied().fold(0.0, libm::fmaximum_num);
    assert!(deepest > 0.1, "{deepest}");
    let steepest = veils
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .fold(0.0, libm::fmaximum_num);
    assert!(steepest < deepest / 4.0, "{steepest} of {deepest}");
    let shows = veils.iter().position(|&veil| veil > 0.0);
    let most = veils.iter().position(|&veil| veil >= 0.9 * deepest);
    assert!(
        shows
            .zip(most)
            .is_some_and(|(shows, most)| most - shows >= 30),
        "{shows:?} {most:?}"
    );
}

#[test]
fn a_tube_shaken_without_bodies_in_it_takes_up_its_powder() {
    let built = filled(extracting(STIRRED_SECONDS), 0.45, 40, Move::Shaken, &[]);
    let left = grains_left(&built);
    assert!(left < 40, "{left}");
}

#[test]
fn a_carried_tube_keeps_the_powder_a_shake_takes_up_whole() {
    assert_eq!(
        grains_left(&filled(extracting(0.045), 0.45, 300, Move::Shaken, &[])),
        0
    );
    for span in [0.45, 2.0] {
        for discs in [&DISCS[..], &[]] {
            let built = filled(extracting(0.045), 0.45, 300, Move::Carried(span), discs);
            assert_eq!(grains_left(&built), 300, "{span} {}", discs.len());
        }
    }
}

#[test]
fn a_body_falling_through_a_still_liquid_stirs_it_as_hard_as_it_states() {
    let stirred_past = |stirring| {
        let liquid = taking_up(Uptake {
            stirring,
            tint: None,
            ..uptake(0.045)
        });
        grains_left(&filled(liquid, 0.45, 40, Move::Still, &[[120.0, 110.0]]))
    };
    assert!(stirred_past(20.0) < 40);
    assert_eq!(stirred_past(1000.0), 40);
}

#[test]
fn a_shake_short_of_the_stated_shaking_keeps_the_powder() {
    let liquid = taking_up(Uptake {
        shaking: 100.0,
        tint: None,
        ..uptake(STIRRED_SECONDS)
    });
    assert_eq!(
        grains_left(&filled(liquid, 0.45, 40, Move::Shaken, &[])),
        40
    );
}

#[test]
fn a_liquid_under_the_top_of_its_powder_takes_up_what_it_covers() {
    let built = filled(extracting(STIRRED_SECONDS), 0.25, 300, Move::Shaken, &DISCS);
    let left = grains_left(&built);
    assert!(left < 300, "{left}");
}

#[test]
fn the_veil_and_the_tint_deepen_as_the_liquid_takes_up_the_powder() {
    let built = scene(extracting(STIRRED_SECONDS), true);
    let tracks = &built.output.timeline().tracks;
    for layer in ["tube--turbid-0-liquid", "tube--extract-0-liquid"] {
        let track = &tracks[layer];
        let (start, end) = (track.pose_at(0.0).opacity, track.pose_at(4.0).opacity);
        assert!(start.abs() < 1e-9, "{layer} {start}");
        assert!(end > 0.05, "{layer} {end}");
    }
    let root = &built.output.timeline().root;
    let liquid = root
        .find("tube--part-liquid")
        .expect("The tube draws its liquid.");
    let tint = liquid
        .find("tube--extract-0-liquid")
        .expect("The liquid draws its tint.");
    assert!(
        tint.get("fill")
            .is_some_and(|fill| fill.to_uppercase().contains("#E17100")),
        "{tint:?}"
    );
}

#[test]
fn a_liquid_takes_up_no_more_powder_than_it_can_hold() {
    let clear = taking_up(Uptake {
        tint: None,
        ..uptake(0.03)
    });
    let built = filled(clear, 0.2, 160, Move::Shaken, &DISCS);
    let left = grains_left(&built);
    assert!(0 < left && left < 160, "{left}");
    let tube = &built.output.exit_state().instances["tube"];
    let carried = solid(tube);
    assert!(0.9 < carried.share && carried.share < 1.0, "{carried:?}");
    assert_eq!(tube.extracts, []);
}

#[test]
fn a_still_liquid_stating_an_extract_is_drawn_in_its_tint() {
    let registry = registry();
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "tinted",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("tube", "tube", [120.0, 206.0]).liquid(Liquid {
            extracts: vec![Extract {
                paint: "role:extract".to_owned(),
                share: 0.25,
            }],
            ..Liquid::default()
        }),
    )
    .build()
    .expect("The scene builds.");
    let tint = built
        .output
        .timeline()
        .root
        .find("tube--extract-0-liquid")
        .expect("The liquid draws its tint.");
    assert_eq!(tint.get("fill-opacity"), Some("0.5"), "{tint:?}");
}

#[test]
fn tints_apart_at_a_join_are_a_difference_that_names_them() {
    let exit = scene(extracting(STIRRED_SECONDS), true)
        .output
        .exit_state()
        .clone();
    let mut entry = exit.clone();
    entry
        .instances
        .get_mut("tube")
        .expect("The tube is on screen.")
        .extracts
        .first_mut()
        .expect("The liquid is tinted.")
        .share = 0.5;
    let differences = exit.diff(&entry, 0.5);
    assert_eq!(differences.len(), 1, "{differences:?}");
    assert_eq!(differences[0].kind, DifferenceKind::Liquid);
    assert!(
        differences[0].detail.contains("tinted 0.5 of role:extract"),
        "{differences:?}"
    );
}

#[test]
fn a_scene_continuing_the_wet_grind_starts_with_what_the_liquid_took_up() {
    let first = scene(extracting(STIRRED_SECONDS), true).output;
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
    let (ended, started) = (
        &first.exit_state().instances["tube"],
        &next.entry_state().instances["tube"],
    );
    assert_eq!(started.carries, ended.carries);
    assert_eq!(started.extracts, ended.extracts);
    assert!(
        started.extracts.iter().any(|extract| extract.share > 0.0),
        "{started:?}"
    );
    let carried_on = first.exit_state().diff(next.entry_state(), 1e-6);
    assert!(
        carried_on.iter().all(|difference| !matches!(
            difference.kind,
            DifferenceKind::Liquid | DifferenceKind::Grains
        )),
        "{carried_on:?}"
    );
}

/// Why the tube holding `liquid` beside the powder and the lid does not build.
fn refused(liquid: Liquid) -> LiquidError {
    let registry = registry();
    let theme = THEME.build();
    let built = SceneBuilder::new(
        "wrong",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::scene("tube", "tube", [120.0, 206.0])
            .liquid(liquid)
            .mechanics(Mechanics::default()),
    )
    .instance_spec(InstanceSpec::scene("lid", "lid", [120.0, 72.0]).mechanics(Mechanics::default()))
    .instance_spec(powder(40))
    .build();
    match built {
        Err(BuildError::Liquid { error, .. }) => error,
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn a_liquid_carrying_two_solids_of_one_paint_or_taking_up_one_mass_does_not_build() {
    let [carried] = extracting(1.0)
        .carries
        .try_into()
        .expect("It carries one solid.");
    let beside = |second: Carried| Liquid {
        carries: vec![carried.clone(), second],
        ..Liquid::default()
    };
    assert_eq!(
        refused(beside(Carried {
            takes_up: None,
            ..carried.clone()
        })),
        LiquidError::Solids("role:sample".to_owned())
    );
    assert_eq!(
        refused(beside(Carried {
            paint: "role:other".to_owned(),
            ..carried.clone()
        })),
        LiquidError::Masses("powder".to_owned())
    );
}

#[test]
fn a_liquid_that_cannot_take_up_its_mass_does_not_build() {
    let stating = |mass: &str, shaking, stirring| {
        taking_up(Uptake {
            mass: mass.to_owned(),
            seconds: Some(1.0),
            material: None,
            shaking,
            stirring,
            tint: None,
        })
    };
    let tinted = |share| Extract {
        paint: "role:extract".to_owned(),
        share,
    };
    let tinted_whole = Liquid {
        extracts: vec![tinted(1.0)],
        ..extracting(1.0)
    };
    let tinted_twice = Liquid {
        extracts: vec![tinted(0.1), tinted(0.2)],
        ..extracting(1.0)
    };
    for (liquid, expected) in [
        (
            extracting(-1.0),
            LiquidError::Uptake {
                setting: "seconds",
                value: -1.0,
            },
        ),
        (
            extracting(f64::NAN),
            LiquidError::Uptake {
                setting: "seconds",
                value: f64::NAN,
            },
        ),
        (
            stating("powder", -1.0, STIRRING),
            LiquidError::Uptake {
                setting: "shaking",
                value: -1.0,
            },
        ),
        (
            stating("powder", SHAKING, f64::INFINITY),
            LiquidError::Uptake {
                setting: "stirring",
                value: f64::INFINITY,
            },
        ),
        (
            stating("lid", SHAKING, STIRRING),
            LiquidError::Mass("lid".to_owned()),
        ),
        (tinted_whole, LiquidError::Extract(1.0)),
        (
            tinted_twice,
            LiquidError::Extracts("role:extract".to_owned()),
        ),
    ] {
        assert_eq!(format!("{:?}", refused(liquid)), format!("{expected:?}"));
    }
}
