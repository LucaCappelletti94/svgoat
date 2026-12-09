//! Corners of the model of bodies: joints drawn too weak for their load, parts nested in parts
//! that do not move, shapes that weigh nothing, held instances let go, and the states scenes join
//! on.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::geom::Affine;
use svgoat::state::DifferenceKind;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::{Prop, Timeline};
use svgoat::{
    Bodies, BuildError, Built, DiagnosticCode, Hinge, Hold, InstanceSpec, JointState, Mechanics,
    Params, Point, Rect, Registry, Scene, SceneBuilder, Severity, StandardScene, SvgAsset, Theme,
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

/// A disc of radius 12 about its origin, drawing `extra` too.
fn disc_with(extra: &str) -> SvgAsset {
    SvgAsset::parse(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="12" fill="role:ink"/>{extra}</svg>"#
    ))
    .expect("The disc parses.")
}

/// A flat tray 100 units wide whose top lies 6 units above its origin.
fn tray() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 20">
<circle id="anchor-origin" cx="50" cy="10" r="1"/><rect x="0" y="4" width="100" height="12" fill="role:ink"/></svg>"#,
    )
    .expect("The tray parses.")
}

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

/// A scene of `seconds` over a 240 square showing `instances` drawn from `assets`, playing
/// `steps` each on the instances it names.
fn scene(
    assets: Vec<(&str, SvgAsset)>,
    seconds: f64,
    instances: Vec<InstanceSpec>,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> Result<Built<StandardScene>, BuildError> {
    let theme = theme();
    let mut registry = Registry::standard();
    for (name, asset) in assets {
        registry.register_asset(name.to_owned(), asset);
    }
    let mut builder = SceneBuilder::new(
        "solver",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(seconds),
        &registry,
        &theme,
    );
    for instance in instances {
        builder = builder.instance_spec(instance);
    }
    for (animation, targets, start, end, params) in steps {
        builder = builder.step(*animation, targets, *start, *end, params.clone());
    }
    builder.build()
}

/// The plant with a load of `radius` placed as `plant_spec` says, playing `steps` over `seconds`.
fn planted(
    radius: f64,
    plant_spec: InstanceSpec,
    seconds: f64,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> Built<StandardScene> {
    scene(
        vec![("plant", plant(radius))],
        seconds,
        vec![plant_spec],
        steps,
    )
    .expect("The scene builds.")
}

/// The plant placed at the bottom middle of the scene under `mechanics`.
fn plant_spec(mechanics: Mechanics) -> InstanceSpec {
    InstanceSpec::new("plant", "plant", [120.0, 220.0]).mechanics(mechanics)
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

/// Instants from `from` to `to` every hundredth of a second.
fn instants(from: f64, to: f64) -> impl Iterator<Item = f64> {
    (0..)
        .map(move |step| from + 0.01 * f64::from(step))
        .take_while(move |instant| *instant <= to + 1e-9)
}

/// Where the corner of the bent outline of the branch furthest right lies in the scene at `time`.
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

/// Largest distance the tip of the branch strays from where it is drawn over `seconds`.
fn strayed(timeline: &Timeline, seconds: f64) -> f64 {
    instants(0.0, seconds)
        .map(|instant| tip(timeline, instant).distance(Point::new(190.0, 107.0)))
        .fold(0.0, f64::max)
}

#[test]
fn a_spine_too_weak_for_what_is_drawn_on_it_warns_that_it_yields() {
    let overloaded = |mechanics: Mechanics| {
        planted(4.0, plant_spec(mechanics), 0.2, &[])
            .diagnostics
            .into_iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::Overloaded)
            .collect::<Vec<_>>()
    };
    assert_eq!(overloaded(Mechanics::default()), []);
    let warned = overloaded(Mechanics::default().yield_strain(1e-7));
    assert_ne!(warned, []);
    assert!(warned.iter().all(|diagnostic| {
        diagnostic.severity == Severity::Warning
            && diagnostic.location.instance.as_deref() == Some("plant")
    }));
    assert!(
        warned
            .iter()
            .any(|diagnostic| diagnostic.message.contains("`stem`")),
        "{warned:?}"
    );
}

/// An arm swinging on a loose hinge that carries a welded cap, the cap carrying a flag on a stiff
/// hinge of its own.
fn semaphore() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="40" r="1"/>
<circle id="anchor-pivot-arm" cx="120" cy="40" r="1"/>
<circle id="anchor-pivot-flag" cx="120" cy="140" r="1"/>
<rect x="100" y="30" width="40" height="10" fill="role:ink"/>
<g id="part-arm"><rect x="117" y="40" width="6" height="90" fill="role:ink"/>
<g id="part-cap"><rect x="110" y="130" width="20" height="10" fill="role:ink"/>
<g id="part-flag"><rect x="120" y="140" width="40" height="30" fill="role:ink"/></g></g></g>
</svg>"#,
    )
    .expect("The semaphore parses.")
}

#[test]
fn a_part_hinged_on_a_welded_part_swings_with_what_carries_that_part() {
    let built = scene(
        vec![("semaphore", semaphore())],
        1.5,
        vec![
            InstanceSpec::new("semaphore", "semaphore", [120.0, 40.0]).mechanics(
                Mechanics::default()
                    .hinge("arm", Hinge::new(0.5))
                    .hinge("flag", Hinge::new(6.0)),
            ),
        ],
        &[(
            "wind",
            &["semaphore"],
            0.2,
            1.2,
            Params::new().with("strength", 1200.0),
        )],
    )
    .expect("The scene builds.");
    let tracks = &built.output.timeline().tracks;
    let largest = |id: &str| {
        instants(0.0, 1.5)
            .map(|instant| tracks[id].pose_at(instant).rotate.abs())
            .fold(0.0, f64::max)
    };
    let (arm, flag) = (
        largest("semaphore--part-arm"),
        largest("semaphore--part-flag"),
    );
    assert!(arm > 10.0, "the arm swings by {arm} degrees");
    assert!(
        flag < arm / 5.0,
        "the flag turns {flag} degrees on the arm swinging {arm}"
    );
}

/// Where the disc drawing `extra` too lies when a scene of half a second ends, released at once.
fn fallen(extra: &str) -> Rect {
    scene(
        vec![("load", disc_with(extra))],
        0.5,
        vec![InstanceSpec::new("load", "load", [120.0, 40.0]).mechanics(Mechanics::default())],
        &[("release", &["load"], 0.0, 0.0, Params::new())],
    )
    .expect("The scene builds.")
    .output
    .exit_state()
    .instances["load"]
        .bounds
}

#[test]
fn shapes_of_no_size_weigh_nothing() {
    let plain = fallen("");
    for extra in [
        r#"<polygon fill="role:ink"/>"#,
        r#"<rect x="10" y="10" width="20" height="20" transform="scale(0)" fill="role:ink"/>"#,
    ] {
        assert_eq!(fallen(extra), plain, "{extra}");
    }
    assert!(plain.y > 60.0, "the disc falls to {}", plain.y);
}

#[test]
fn a_held_instance_released_leaves_its_hold_and_falls_while_its_neighbour_stays_held() {
    let give = |steps: &[(&str, &[&str], f64, f64, Params)]| {
        let built = scene(
            vec![("tray", tray())],
            1.0,
            vec![
                InstanceSpec::new("tray", "tray", [60.0, 40.0])
                    .mechanics(Mechanics::default().hold(Hold::new(4.0, 0.3))),
                InstanceSpec::new("neighbour", "tray", [180.0, 40.0])
                    .mechanics(Mechanics::default().hold(Hold::new(4.0, 0.3))),
            ],
            steps,
        )
        .expect("The scene builds.");
        let sag = |id: &str| built.output.timeline().tracks[id].pose_at(1.0).translate_y;
        (sag("tray"), sag("neighbour"))
    };
    let (held, _) = give(&[]);
    let (released, neighbour) = give(&[("release", &["tray"], 0.2, 0.2, Params::new())]);
    assert!(held.abs() < 2.0, "the held tray sags by {held}");
    assert!(released > 50.0, "the released tray falls by {released}");
    assert!(
        neighbour.abs() < 2.0,
        "the neighbour sags by {neighbour} when the other tray is released"
    );
}

#[test]
fn a_part_that_never_moves_gets_no_motion_written() {
    let built = planted(
        24.0,
        plant_spec(
            Mechanics::default()
                .gravity(0.0)
                .hinge("load", Hinge::new(1.5)),
        ),
        0.5,
        &[],
    );
    let tracks = &built.output.timeline().tracks;
    for id in ["plant--part-stem", "plant--part-branch", "plant--part-load"] {
        assert!(
            tracks.get(id).is_none_or(|track| track
                .channels
                .iter()
                .all(|channel| channel.prop == Prop::Opacity)),
            "{id} moves"
        );
    }
}

#[test]
fn an_overlay_keeps_moving_beside_a_modelled_instance() {
    let built = planted(
        4.0,
        plant_spec(Mechanics::default()),
        2.0,
        &[("hot", &["plant"], 0.5, 1.5, Params::new())],
    );
    let overlay = &built.output.timeline().tracks["plant--ov0"];
    let (start, end) = (overlay.pose_at(0.5), overlay.pose_at(1.5));
    assert!(
        (end.translate_y - start.translate_y).abs() > 5.0,
        "the overlay rises from {} to {}",
        start.translate_y,
        end.translate_y
    );
}

#[test]
fn a_plant_too_small_to_bend_in_two_draws_no_bent_outline() {
    let built = scene(
        vec![("plant", plant(4.0))],
        0.5,
        vec![plant_spec(Mechanics::default()).scale(0.08)],
        &[],
    )
    .expect("The scene builds.");
    let bent: Vec<&String> = built
        .output
        .timeline()
        .tracks
        .keys()
        .filter(|id| id.contains("--bend-"))
        .collect();
    assert_eq!(bent, Vec::<&String>::new());
}

#[test]
fn a_released_instance_drawn_at_no_size_writes_no_motion_it_cannot_place() {
    let built = scene(
        vec![("load", disc_with(""))],
        0.5,
        vec![
            InstanceSpec::new("load", "load", [120.0, 40.0])
                .scale(0.0)
                .mechanics(Mechanics::default()),
        ],
        &[("release", &["load"], 0.0, 0.0, Params::new())],
    )
    .expect("The scene builds.");
    let pose = built.output.timeline().tracks["load"].pose_at(0.5);
    assert!(
        pose.translate_x.is_finite() && pose.translate_y.is_finite(),
        "{pose:?}"
    );
}

#[test]
fn a_piece_drawn_by_its_own_asset_falls_with_parts_the_source_never_had() {
    let piece = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="8" fill="role:ink"/>
<g id="part-seed"><circle cx="20" cy="20" r="2" fill="role:paper"/></g></svg>"#,
    )
    .expect("The piece parses.");
    let built = scene(
        vec![("plant", plant(4.0)), ("plant/load", piece)],
        1.5,
        vec![plant_spec(Mechanics::default())],
        &[(
            "release",
            &["plant"],
            0.5,
            0.5,
            Params::new().with("part", "load").with("as", "berry"),
        )],
    )
    .expect("The scene builds.");
    let tracks = &built.output.timeline().tracks;
    let berry = &tracks["berry"];
    let dropped = berry.pose_at(1.5).translate_y - berry.pose_at(0.5).translate_y;
    assert!(dropped > 20.0, "the berry drops by {dropped}");
    assert!(
        tracks.get("berry--part-seed").is_none_or(|track| track
            .channels
            .iter()
            .all(|channel| channel.prop == Prop::Opacity)),
        "the seed moves within the berry"
    );
}

/// A block whose inside lies wholly above its mouth.
fn sealed() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<defs><rect id="inside" x="4" y="4" width="32" height="10"/></defs>
<rect x="0" y="0" width="40" height="40" fill="role:ink"/>
<circle id="anchor-origin" cx="20" cy="40" r="1"/>
<circle id="anchor-mouth" cx="20" cy="30" r="1"/>
<circle id="anchor-inside" cx="20" cy="12" r="1"/></svg>"#,
    )
    .expect("The block parses.")
}

#[test]
fn a_block_whose_inside_lies_above_its_mouth_holds_nothing_and_stops_what_falls_on_it() {
    let built = scene(
        vec![("load", disc_with("")), ("block", sealed())],
        1.5,
        vec![
            InstanceSpec::new("block", "block", [120.0, 200.0]).mechanics(Mechanics::default()),
            InstanceSpec::new("load", "load", [120.0, 60.0]).mechanics(Mechanics::default()),
        ],
        &[("release", &["load"], 0.0, 0.0, Params::new())],
    )
    .expect("The scene builds.");
    let exit = built.output.exit_state();
    let (load, block) = (&exit.instances["load"], &exit.instances["block"]);
    assert_eq!(load.inside, None);
    let gap = block.bounds.y - (load.bounds.bottom() - 8.0);
    assert!(gap.abs() < 3.0, "the disc rests {gap} above the block");
}

#[test]
fn a_scene_of_no_length_warns_nothing_about_bodies_still_moving() {
    let built = planted(4.0, plant_spec(Mechanics::default()), 0.0, &[]);
    assert!(
        built
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != DiagnosticCode::Settling),
        "{:?}",
        built.diagnostics
    );
}

#[test]
fn joints_a_continued_plant_leaves_out_keep_the_set_that_bears_their_load() {
    let built = planted(
        24.0,
        plant_spec(Mechanics::default().hinge("load", Hinge::new(1.5))).bodies(Bodies {
            joints: BTreeMap::from([("load".to_owned(), JointState::default())]),
            ..Bodies::default()
        }),
        1.0,
        &[],
    );
    let drift = strayed(built.output.timeline(), 1.0);
    assert!(drift < 1.0, "the branch tip strays by {drift}");
}

#[test]
fn states_differ_in_their_bodies_only_where_a_joint_one_leaves_out_does_not_rest_at_its_set() {
    let built = planted(4.0, plant_spec(Mechanics::default()), 0.2, &[]);
    let exit = built.output.exit_state();
    let with = |joints: &[(&str, JointState)]| {
        let mut state = exit.clone();
        state
            .instances
            .get_mut("plant")
            .expect("The plant shows.")
            .bodies = Some(Bodies {
            joints: joints
                .iter()
                .map(|(name, joint)| ((*name).to_owned(), *joint))
                .collect(),
            ..Bodies::default()
        });
        state
    };
    let bodies_differ = |before: &svgoat::SceneState, after: &svgoat::SceneState| {
        before
            .diff(after, 0.01)
            .iter()
            .any(|difference| difference.kind == DifferenceKind::Bodies)
    };
    let resting = JointState {
        set: 4.0,
        ..JointState::default()
    };
    let bent = JointState {
        angle: 3.0,
        set: 4.0,
        ..JointState::default()
    };
    let none = with(&[]);
    assert!(!bodies_differ(&with(&[("stem", resting)]), &none));
    assert!(!bodies_differ(&none, &with(&[("stem", resting)])));
    assert!(bodies_differ(&with(&[("stem", bent)]), &none));
    assert!(bodies_differ(&none, &with(&[("stem", bent)])));
}
