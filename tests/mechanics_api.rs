//! The settings of the model of bodies, the state a scene starts its bodies in, and the drawings,
//! settings and steps the model refuses.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::asset::AssetError;
use svgoat::geom::Affine;
use svgoat::state::PartState;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::Timeline;
use svgoat::{
    Asset, Bodies, BuildError, Built, Hinge, InstanceSpec, JointState, Mechanics, MechanicsError,
    Params, Point, Rect, Registry, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
};

/// A stem on its foot that bears a branch, and the branch a round load of the given radius
/// hanging from its tip. Stem and branch draw the spines they bend along.
fn plant(radius: f64) -> SvgAsset {
    let drawing = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<circle id="anchor-pivot-load" cx="190" cy="110" r="1"/>
<g id="part-stem"><path d="M117 220L117 80L123 80L123 220Z" fill="role:ink"/>
<path id="spine-stem" d="M120 220L120 80" fill="none"/>
<g id="part-branch"><path d="M120 117L190 107L190 113L120 123Z" fill="role:ink"/>
<path id="spine-branch" d="M120 120L190 110" fill="none"/>
<g id="part-load"><circle cx="190" cy="{}" r="{radius}" fill="role:ink"/></g></g></g>
</svg>"#,
        110.0 + radius
    );
    SvgAsset::parse(&drawing).expect("The plant parses.")
}

/// A disc of radius 12 about its origin.
fn disc() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="12" fill="role:ink"/></svg>"#,
    )
    .expect("The disc parses.")
}

/// A theme of ink on paper.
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

/// The plant with a load of radius 24 as `plant` specifies it, playing `steps` over `seconds`.
fn planted_as(
    plant_spec: InstanceSpec,
    seconds: u64,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> Result<Built<StandardScene>, BuildError> {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("plant".to_owned(), plant(24.0));
    let mut builder = SceneBuilder::new(
        "spring",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(seconds),
        &registry,
        &theme,
    )
    .instance_spec(plant_spec);
    for (animation, targets, start, end, params) in steps {
        builder = builder.step(*animation, targets, *start, *end, params.clone());
    }
    builder.build()
}

/// The plant with a load of radius 24 under `mechanics`, playing `steps` over `seconds`.
fn planted(
    mechanics: Mechanics,
    seconds: u64,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> Result<Built<StandardScene>, BuildError> {
    planted_as(
        InstanceSpec::new("plant", "plant", [120.0, 220.0]).mechanics(mechanics),
        seconds,
        steps,
    )
}

/// The plant with its load swinging on a hinge.
fn hinged() -> Mechanics {
    Mechanics::default().hinge("load", Hinge::new(1.5))
}

/// The error of a build expected to fail.
fn refused(built: Result<Built<StandardScene>, BuildError>) -> BuildError {
    match built {
        Ok(_) => panic!("the scene builds"),
        Err(error) => error,
    }
}

/// The error of a build expected to fail on the mechanics of `instance`.
fn refused_mechanics(
    built: Result<Built<StandardScene>, BuildError>,
    instance: &str,
) -> MechanicsError {
    match refused(built) {
        BuildError::Mechanics {
            instance: failing,
            error,
            ..
        } if failing == instance => error,
        other => panic!("the scene fails otherwise {other:?}"),
    }
}

/// Map from the units of the element `chain` ends in to the scene at `time`, through the tracks
/// of `chain`, outermost first.
fn posed(timeline: &Timeline, chain: &[&str], time: f64) -> Affine {
    chain.iter().fold(Affine::default(), |map, id| {
        timeline.tracks.get(*id).map_or(map, |track| {
            map.then(&track.to_parent)
                .then(&track.pose_at(time).affine(track.pivot))
        })
    })
}

/// Where the tip of the branch lies at `time`, the corner of its bent outline furthest right at
/// the start.
fn tip(timeline: &Timeline, time: f64) -> Point {
    let track = &timeline.tracks["plant--bend-1"];
    let start = track.outline_at(0.0).expect("The branch bends.");
    let furthest = (0..start.len())
        .max_by(|first, second| {
            let along = |index: usize| start[index].x - 0.01 * start[index].y;
            along(*first).total_cmp(&along(*second))
        })
        .expect("The outline has corners.");
    let outline = track.outline_at(time).expect("The branch bends.");
    posed(
        timeline,
        &["plant", "plant--part-stem", "plant--part-branch"],
        time,
    )
    .apply(outline[furthest])
}

/// Instants from `from` to `to` every hundredth of a second.
fn instants(from: f64, to: f64) -> impl Iterator<Item = f64> {
    (0..)
        .map(move |step| from + 0.01 * f64::from(step))
        .take_while(move |instant| *instant <= to + 1e-9)
}

/// The plant under `mechanics` blown by a gust from 0.5 s to 0.8 s, over 3 s.
fn blown(mechanics: Mechanics) -> Built<StandardScene> {
    let gust: &[(&str, &[&str], f64, f64, Params)] = &[(
        "wind",
        &["plant"],
        0.5,
        0.8,
        Params::new().with("strength", 400.0),
    )];
    planted(mechanics, 3, gust).expect("The scene builds.")
}

/// Seconds between the first two instants after the gust on the blown plant under `mechanics`
/// at which the tip of the branch is furthest right.
fn ringing(mechanics: Mechanics) -> f64 {
    let built = blown(mechanics);
    let timeline = built.output.timeline();
    let across: Vec<(f64, f64)> = instants(0.8, 2.8)
        .map(|instant| (instant, tip(timeline, instant).x))
        .collect();
    let peaks: Vec<f64> = across
        .windows(3)
        .filter(|three| three[1].1 > three[0].1 && three[1].1 >= three[2].1)
        .map(|three| three[1].0)
        .collect();
    peaks[1] - peaks[0]
}

/// How far the tip of the branch of the blown plant under `mechanics` moves from where it is
/// drawn by 1 s, and the most degrees its load turns by 2 s.
fn swung(mechanics: Mechanics) -> (f64, f64) {
    let built = blown(mechanics);
    let timeline = built.output.timeline();
    let pushed = instants(0.5, 1.0)
        .map(|instant| tip(timeline, instant).distance(Point::new(190.0, 107.0)))
        .fold(0.0, f64::max);
    let turned = instants(0.5, 2.0)
        .map(|instant| {
            timeline.tracks["plant--part-load"]
                .pose_at(instant)
                .rotate
                .abs()
        })
        .fold(0.0, f64::max);
    (pushed, turned)
}

/// Degrees each joint of the plant under `mechanics`, damped to 0.6 of critical, would rest at
/// when the scene ends, after a gust blowing right from 0.5 s to 1.5 s.
fn sets(mechanics: Mechanics) -> BTreeMap<String, f64> {
    let gust: &[(&str, &[&str], f64, f64, Params)] = &[(
        "wind",
        &["plant"],
        0.5,
        1.5,
        Params::new().with("strength", 2000.0).with("heading", 0.0),
    )];
    let built = planted(mechanics.damping(0.6), 5, gust).expect("The scene builds.");
    built.output.exit_state().instances["plant"]
        .bodies
        .as_ref()
        .expect("The plant moves.")
        .joints
        .iter()
        .map(|(name, joint)| (name.clone(), joint.set))
        .collect()
}

/// Whether joint `name` is one of the joints of `part`.
fn joint_of(name: &str, part: &str) -> bool {
    name.split(':').next() == Some(part)
}

/// How far a disc released at the start under `mechanics` has fallen by 0.2 s.
fn fallen(mechanics: Mechanics) -> f64 {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    let built = SceneBuilder::new(
        "fall",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::new("load", "load", [200.0, 40.0]).mechanics(mechanics))
    .step("release", &["load"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene builds.");
    let track = &built.output.timeline().tracks["load"];
    track.pose_at(0.2).translate_y - track.pose_at(0.0).translate_y
}

#[test]
fn a_disc_under_four_times_the_gravity_falls_four_times_as_far() {
    let standard = fallen(Mechanics::default().gravity(1000.0));
    let stronger = fallen(Mechanics::default().gravity(4000.0));
    assert!(standard > 5.0, "the disc falls {standard}");
    let ratio = stronger / standard;
    assert!((3.6..=4.4).contains(&ratio), "{standard} then {stronger}");
}

#[test]
fn a_denser_plant_rings_slower() {
    let light = ringing(hinged());
    let dense = ringing(hinged().density(4.0));
    assert!(dense > 1.5 * light, "light {light} dense {dense}");
}

#[test]
fn a_denser_load_turns_less_and_a_lighter_one_more_under_the_same_gust() {
    let (_, standard) = swung(hinged());
    let (_, dense) = swung(hinged().part_density("load", 4.0));
    let (_, light) = swung(hinged().part_density("load", 0.25));
    assert!(dense < 0.6 * standard, "standard {standard} dense {dense}");
    assert!(light > 2.0 * standard, "standard {standard} light {light}");
}

#[test]
fn a_softer_branch_bends_further_under_the_same_gust() {
    // How far the tip of the outline of the branch moves from where it is drawn in the branch's
    // own frame, which the branch's bending alone moves it in.
    let furthest = |mechanics: Mechanics| {
        let built = blown(mechanics.part_yield_strain("branch", 1.0));
        let track = &built.output.timeline().tracks["plant--bend-1"];
        let drawn = track.outline_at(0.0).expect("The branch bends.");
        let end = (0..drawn.len())
            .max_by(|first, second| drawn[*first].x.total_cmp(&drawn[*second].x))
            .expect("The outline has corners.");
        instants(0.5, 3.0)
            .map(|instant| {
                track.outline_at(instant).expect("The branch bends.")[end].distance(drawn[end])
            })
            .fold(0.0, f64::max)
    };
    let stiff = furthest(hinged());
    let soft = furthest(hinged().part_modulus("branch", 2.0e9));
    assert!(soft > 5.0 * stiff, "stiff {stiff} soft {soft}");
}

#[test]
fn a_branch_yielding_sooner_takes_a_new_set_and_the_stem_keeps_its_own() {
    let elastic = sets(hinged());
    let yielding = sets(hinged().part_yield_strain("branch", 0.002));
    let moved = |part: &str| {
        elastic
            .iter()
            .filter(|(name, _)| joint_of(name, part))
            .map(|(name, set)| (yielding[name] - set).abs())
            .fold(0.0, f64::max)
    };
    assert!(
        moved("branch") > 3.0,
        "the branch sets by {}",
        moved("branch")
    );
    assert!(moved("stem") < 0.01, "the stem sets by {}", moved("stem"));
}

/// Degrees the gust of [`sets`] moves the set of each stem joint taking a new one, on the plant
/// with a stem yielding at a strain of 0.007 and hardening by `hardening`, against the plant
/// that stays elastic.
fn stem_sets_moved(hardening: f64) -> BTreeMap<String, f64> {
    let elastic = sets(hinged());
    let yielding = sets(
        hinged()
            .part_yield_strain("stem", 0.007)
            .part_hardening("stem", hardening),
    );
    elastic
        .iter()
        .filter(|(name, _)| joint_of(name, "stem"))
        .map(|(name, set)| (name.clone(), (yielding[name] - set).abs()))
        .filter(|(_, moved)| *moved > 0.5)
        .collect()
}

#[test]
fn a_hardening_stem_spreads_its_new_set_along_itself_where_a_perfectly_plastic_one_folds_at_its_foot()
 {
    let folded = stem_sets_moved(0.0);
    assert!(
        folded.keys().all(|name| name == "stem" || name == "stem:1")
            && folded.values().sum::<f64>() > 90.0,
        "the perfectly plastic stem sets by {folded:?}"
    );
    let spread = stem_sets_moved(0.1);
    let total: f64 = spread.values().sum();
    let largest = spread.values().copied().fold(0.0, f64::max);
    assert!(
        spread.len() >= 5 && total < 60.0 && largest < 0.3 * total,
        "the hardening stem sets by {spread:?}"
    );
}

/// The outline of the stem in the scene at the start, on the plant started in `bodies`.
fn stem_outline(bodies: Bodies) -> Vec<Point> {
    let built = planted_as(
        InstanceSpec::new("plant", "plant", [120.0, 220.0])
            .mechanics(hinged())
            .bodies(bodies),
        1,
        &[],
    )
    .expect("The scene builds.");
    let timeline = built.output.timeline();
    let map = posed(timeline, &["plant", "plant--part-stem"], 0.0);
    timeline.tracks["plant--bend-0"]
        .outline_at(0.0)
        .expect("The stem bends.")
        .into_iter()
        .map(|corner| map.apply(corner))
        .collect()
}

#[test]
fn a_stem_started_with_a_set_at_its_foot_keeps_its_foot_where_it_is_drawn() {
    let drawn = stem_outline(Bodies::default());
    let bent = stem_outline(Bodies {
        joints: BTreeMap::from([(
            "stem".to_owned(),
            JointState {
                angle: 20.0,
                set: 20.0,
                ..JointState::default()
            },
        )]),
        ..Bodies::default()
    });
    let moved = |index: usize| bent[index].distance(drawn[index]);
    let foot: Vec<usize> = (0..drawn.len())
        .filter(|&index| drawn[index].y > 219.9)
        .collect();
    assert!(foot.len() >= 2, "the foot draws {foot:?}");
    for &index in &foot {
        assert!(
            moved(index) < 0.01,
            "the foot moves by {} at {:?}",
            moved(index),
            drawn[index]
        );
    }
    let top = (0..drawn.len())
        .min_by(|first, second| drawn[*first].y.total_cmp(&drawn[*second].y))
        .expect("The stem has corners.");
    assert!(moved(top) > 20.0, "the top moves by {}", moved(top));
}

#[test]
fn a_stem_started_with_a_set_turns_its_outline_evenly_over_whole_segments() {
    let outline = |bodies: Bodies| {
        let built = planted_as(
            InstanceSpec::new("plant", "plant", [120.0, 220.0])
                .mechanics(hinged())
                .bodies(bodies),
            1,
            &[],
        )
        .expect("The scene builds.");
        built.output.timeline().tracks["plant--bend-0"]
            .outline_at(0.0)
            .expect("The stem bends.")
    };
    let drawn = outline(Bodies::default());
    let bent = outline(Bodies {
        joints: BTreeMap::from([(
            "stem:3".to_owned(),
            JointState {
                angle: 30.0,
                set: 30.0,
                ..JointState::default()
            },
        )]),
        ..Bodies::default()
    });
    let side: Vec<Point> = (0..drawn.len())
        .filter(|&index| drawn[index].x > 122.0)
        .map(|index| bent[index])
        .collect();
    let headings: Vec<f64> = side
        .windows(2)
        .map(|pair| {
            (pair[1].y - pair[0].y)
                .atan2(pair[1].x - pair[0].x)
                .to_degrees()
        })
        .collect();
    let turns: Vec<f64> = headings
        .windows(2)
        .map(|pair| (pair[1] - pair[0] + 540.0).rem_euclid(360.0) - 180.0)
        .collect();
    let total: f64 = turns.iter().sum();
    let sharpest = turns.iter().map(|turn| turn.abs()).fold(0.0, f64::max);
    assert!(
        (total.abs() - 30.0).abs() < 2.0,
        "the side turns {total} in all {turns:?}"
    );
    assert!(
        sharpest < 10.0,
        "the side turns {sharpest} at once {turns:?}"
    );
}

#[test]
fn a_yielding_hinge_takes_a_new_set_after_a_gust() {
    let elastic = sets(hinged())["load"];
    let yielding = sets(Mechanics::default().hinge("load", Hinge::new(1.5).yielding(5.0)))["load"];
    assert!(elastic.abs() < 0.01, "the elastic hinge sets by {elastic}");
    assert!(
        yielding.abs() > 3.0,
        "the yielding hinge sets by {yielding}"
    );
}

#[test]
fn a_load_started_turned_swings_back_from_there() {
    let turned = Bodies {
        joints: BTreeMap::from([(
            "load".to_owned(),
            JointState {
                angle: 30.0,
                ..JointState::default()
            },
        )]),
        ..Bodies::default()
    };
    let built = planted_as(
        InstanceSpec::new("plant", "plant", [120.0, 220.0])
            .mechanics(hinged())
            .bodies(turned),
        2,
        &[],
    )
    .expect("The scene builds.");
    let load = &built.output.timeline().tracks["plant--part-load"];
    let start = load.pose_at(0.0).rotate;
    assert!((start - 30.0).abs() < 1.0, "the load starts at {start}");
    let swung = instants(0.0, 1.0)
        .map(|instant| load.pose_at(instant).rotate)
        .fold(f64::INFINITY, f64::min);
    assert!(swung < -10.0, "the load swings back only to {swung}");
}

#[test]
fn a_start_naming_a_joint_the_plant_lacks_fails_the_build() {
    let bodies = Bodies {
        joints: BTreeMap::from([("root".to_owned(), JointState::default())]),
        ..Bodies::default()
    };
    let error = refused_mechanics(
        planted_as(
            InstanceSpec::new("plant", "plant", [120.0, 220.0])
                .mechanics(hinged())
                .bodies(bodies),
            1,
            &[],
        ),
        "plant",
    );
    assert_eq!(error, MechanicsError::UnknownJoint("root".to_owned()));
}

#[test]
fn mechanics_naming_a_part_the_drawing_lacks_fail_the_build() {
    let error = refused_mechanics(planted(hinged().part_density("root", 2.0), 1, &[]), "plant");
    assert_eq!(error, MechanicsError::UnknownPart("root".to_owned()));
}

#[test]
fn part_settings_out_of_range_fail_the_build() {
    for (mechanics, setting) in [
        (hinged().part_density("load", -1.0), "density"),
        (hinged().part_modulus("branch", 0.0), "modulus"),
        (hinged().part_yield_strain("stem", f64::NAN), "yield_strain"),
        (hinged().part_hardening("stem", 1.5), "hardening"),
        (
            Mechanics::default().hinge("load", Hinge::new(1.5).yielding(-5.0)),
            "hinge.yield_angle",
        ),
    ] {
        let error = refused_mechanics(planted(mechanics, 1, &[]), "plant");
        assert_eq!(error, MechanicsError::OutOfRange(setting));
    }
}

#[test]
fn releasing_a_plant_twice_fails_the_build() {
    let release: &[(&str, &[&str], f64, f64, Params)] = &[
        ("release", &["plant"], 0.2, 0.2, Params::new()),
        ("release", &["plant"], 0.5, 0.5, Params::new()),
    ];
    let error = refused_mechanics(planted(hinged(), 1, release), "plant");
    assert_eq!(error, MechanicsError::Dropped);
}

#[test]
fn releasing_a_piece_already_cut_free_fails_the_build() {
    let release: &[(&str, &[&str], f64, f64, Params)] = &[
        (
            "release",
            &["plant"],
            0.2,
            0.2,
            Params::new().with("part", "load").with("as", "berry"),
        ),
        ("release", &["berry"], 0.5, 0.5, Params::new()),
    ];
    let error = refused_mechanics(planted(hinged(), 1, release), "berry");
    assert_eq!(error, MechanicsError::Dropped);
}

#[test]
fn releasing_a_plant_that_starts_free_fails_the_build() {
    let release: &[(&str, &[&str], f64, f64, Params)] =
        &[("release", &["plant"], 0.2, 0.2, Params::new())];
    let error = refused_mechanics(
        planted_as(
            InstanceSpec::new("plant", "plant", [120.0, 220.0])
                .mechanics(hinged())
                .bodies(Bodies {
                    free: true,
                    ..Bodies::default()
                }),
            1,
            release,
        ),
        "plant",
    );
    assert_eq!(error, MechanicsError::Dropped);
}

/// The message of a `wind` step that fails the build.
fn wind_refusal(built: Result<Built<StandardScene>, BuildError>) -> String {
    match refused(built) {
        BuildError::Animation {
            animation, message, ..
        } if animation == "wind" => message,
        other => panic!("the scene fails otherwise {other:?}"),
    }
}

#[test]
fn wind_without_a_number_for_its_strength_or_heading_fails_the_build() {
    for (params, name) in [
        (Params::new().with("strength", "strong"), "strength"),
        (
            Params::new()
                .with("strength", 400.0)
                .with("heading", "east"),
            "heading",
        ),
        (Params::new().with("strength", f64::INFINITY), "strength"),
    ] {
        let message = wind_refusal(planted(
            hinged(),
            1,
            &[("wind", &["plant"], 0.2, 0.5, params)],
        ));
        assert_eq!(message, format!("`{name}` needs a number"));
    }
}

#[test]
fn wind_naming_no_instance_fails_the_build() {
    let message = wind_refusal(planted(
        hinged(),
        1,
        &[("wind", &[], 0.2, 0.5, Params::new().with("strength", 400.0))],
    ));
    assert_eq!(message, "it names no instance");
}

#[test]
fn wind_on_an_instance_without_mechanics_fails_the_build() {
    let message = wind_refusal(planted_as(
        InstanceSpec::new("plant", "plant", [120.0, 220.0]),
        1,
        &[(
            "wind",
            &["plant"],
            0.2,
            0.5,
            Params::new().with("strength", 400.0),
        )],
    ));
    assert_eq!(message, "`plant` states no mechanics");
}

#[test]
fn a_modelled_part_keyed_by_the_instance_or_a_step_fails_the_build() {
    let bent = PartState {
        rotate: 10.0,
        ..PartState::default()
    };
    let keyed = refused_mechanics(
        planted_as(
            InstanceSpec::new("plant", "plant", [120.0, 220.0])
                .mechanics(hinged())
                .part("branch", bent),
            1,
            &[],
        ),
        "plant",
    );
    assert_eq!(keyed, MechanicsError::KeyedPart("branch".to_owned()));
    let stepped = refused_mechanics(
        planted(
            hinged(),
            1,
            &[(
                "tween",
                &["plant"],
                0.0,
                0.5,
                Params::new().with("part", "branch").with("rotate", 10.0),
            )],
        ),
        "plant",
    );
    assert_eq!(stepped, MechanicsError::KeyedPart("branch".to_owned()));
}

/// A scene of a beaker at twice its size and the disc `load` states, playing `steps`.
fn beaker_scene(
    load: InstanceSpec,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> Result<Built<StandardScene>, BuildError> {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    let mut builder = SceneBuilder::new(
        "beaker",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::new("beaker", "beaker", [200.0, 280.0]).scale(2.0))
    .instance_spec(load);
    for (animation, targets, start, end, params) in steps {
        builder = builder.step(*animation, targets, *start, *end, params.clone());
    }
    builder.build()
}

#[test]
fn a_modelled_disc_drawn_inside_a_beaker_fails_the_build() {
    let error = refused_mechanics(
        beaker_scene(
            InstanceSpec::new("load", "load", [200.0, 250.0])
                .inside("beaker")
                .mechanics(Mechanics::default()),
            &[],
        ),
        "load",
    );
    assert_eq!(error, MechanicsError::Mounted);
}

#[test]
fn a_step_putting_a_modelled_disc_into_a_beaker_fails_the_build() {
    let error = refused_mechanics(
        beaker_scene(
            InstanceSpec::new("load", "load", [80.0, 100.0]).mechanics(Mechanics::default()),
            &[("contain", &["load", "beaker"], 0.2, 1.0, Params::new())],
        ),
        "load",
    );
    assert_eq!(error, MechanicsError::Transferred);
}

/// The plant drawing with `marker` in place of the spine of its stem and `anchor` beside its
/// other anchors.
fn plant_marked(anchor: &str, marker: &str) -> Result<SvgAsset, AssetError> {
    SvgAsset::parse(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>{anchor}
<g id="part-stem"><path d="M117 220L117 80L123 80L123 220Z" fill="role:ink"/>{marker}</g>
</svg>"#
    ))
}

#[test]
fn a_spine_starting_near_its_pivot_anchor_keeps_the_anchor_as_pivot() {
    let asset = plant_marked(
        r#"<circle id="anchor-pivot-stem" cx="120" cy="220.3" r="1"/>"#,
        r#"<path id="spine-stem" d="M120 220L120 80" fill="none"/>"#,
    )
    .expect("The plant parses.");
    let stem = asset.info().part("stem").expect("The stem is a part.");
    assert_eq!(stem.pivot, Point::new(120.0, 220.3));
    assert_eq!(
        stem.spine.as_deref(),
        Some([Point::new(120.0, 220.0), Point::new(120.0, 80.0)].as_slice())
    );
}

#[test]
fn a_spine_starting_away_from_its_pivot_anchor_fails_to_parse() {
    let error = plant_marked(
        r#"<circle id="anchor-pivot-stem" cx="120" cy="200" r="1"/>"#,
        r#"<path id="spine-stem" d="M120 220L120 80" fill="none"/>"#,
    )
    .expect_err("The plant fails to parse.");
    assert!(
        matches!(&error, AssetError::SpineOffPivot(name) if name == "stem"),
        "{error:?}"
    );
}

#[test]
fn a_spine_for_a_part_the_drawing_lacks_fails_to_parse() {
    let error = plant_marked(
        "",
        r#"<path id="spine-branch" d="M120 120L190 110" fill="none"/>"#,
    )
    .expect_err("The plant fails to parse.");
    assert!(
        matches!(&error, AssetError::SpineWithoutPart(name) if name == "branch"),
        "{error:?}"
    );
}

#[test]
fn a_spine_drawing_no_line_fails_to_parse() {
    for (marker, label) in [
        (
            r#"<path id="spine-stem" d="M120 220L120 220" fill="none"/>"#,
            "stem",
        ),
        (r#"<path id="spine" d="M120 220" fill="none"/>"#, "spine"),
    ] {
        let error = plant_marked("", marker).expect_err("The plant fails to parse.");
        assert!(
            matches!(&error, AssetError::BadSpine(name) if name == label),
            "{error:?}"
        );
    }
}

#[test]
fn two_spines_for_the_same_part_fail_to_parse() {
    for (marker, label) in [
        (
            r#"<path id="spine-stem" d="M120 220L120 80"/><g><path id="spine-stem" d="M120 220L120 90"/></g>"#,
            "stem",
        ),
        (
            r#"<path id="spine" d="M120 220L120 80"/><path id="spine-" d="M120 220L120 90"/>"#,
            "spine",
        ),
    ] {
        let error = plant_marked("", marker).expect_err("The plant fails to parse.");
        assert!(
            matches!(&error, AssetError::Duplicate { kind: "spine", name } if name == label),
            "{error:?}"
        );
    }
}

#[test]
fn an_unnamed_spine_belongs_to_the_drawing_outside_its_parts() {
    let asset = plant_marked("", r#"<path id="spine" d="M120 220L120 80" fill="none"/>"#)
        .expect("The plant parses.");
    let info = asset.info();
    assert_eq!(
        info.spine.as_deref(),
        Some([Point::new(120.0, 220.0), Point::new(120.0, 80.0)].as_slice())
    );
    assert_eq!(info.part("stem").and_then(|stem| stem.spine.as_ref()), None);
}
