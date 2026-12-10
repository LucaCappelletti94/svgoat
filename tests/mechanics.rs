//! The model of bodies, through a plant that springs and rings when its load is cut, a load that
//! falls and lands in a held tray, and a disc that falls into a beaker.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::geom::Affine;
use svgoat::state::PartState;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::Timeline;
use svgoat::{
    BuildError, Built, DiagnosticCode, Hinge, Hold, InstanceSpec, Mechanics, MechanicsError,
    Params, Point, PullError, Rect, Registry, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
};

/// A stem on its foot that bears a branch, and the branch a round load of the given radius
/// hanging from its tip. Stem and branch draw the spines they bend along, the stem marks its top
/// `top` and the load its middle `grip`.
fn plant(radius: f64) -> SvgAsset {
    let centre = 110.0 + radius;
    let drawing = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<circle id="anchor-pivot-load" cx="190" cy="110" r="1"/>
<g id="part-stem"><path d="M117 220L117 80L123 80L123 220Z" fill="role:ink"/>
<path id="spine-stem" d="M120 220L120 80" fill="none"/>
<circle id="anchor-top" cx="120" cy="80" r="1"/>
<g id="part-branch"><path d="M120 117L190 107L190 113L120 123Z" fill="role:ink"/>
<path id="spine-branch" d="M120 120L190 110" fill="none"/>
<g id="part-load"><circle cx="190" cy="{centre}" r="{radius}" fill="role:ink"/>
<circle id="anchor-grip" cx="190" cy="{centre}" r="1"/></g></g></g>
</svg>"#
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

/// The plant with a load of `radius` under `mechanics`, playing `steps` over `seconds`.
fn planted(
    radius: f64,
    mechanics: Mechanics,
    seconds: u64,
    steps: &[(&str, f64, f64, Params)],
) -> Result<Built<StandardScene>, BuildError> {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("plant".to_owned(), plant(radius));
    let mut builder = SceneBuilder::new(
        "spring",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(seconds),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::new("plant", "plant", [120.0, 220.0]).mechanics(mechanics));
    for (animation, start, end, params) in steps {
        builder = builder.step(*animation, &["plant"], *start, *end, params.clone());
    }
    builder.build()
}

/// The plant with its load swinging on a hinge.
fn hinged() -> Mechanics {
    Mechanics::default().hinge("load", Hinge::new(1.5))
}

/// Cuts the load free at 1 s as `berry`.
fn cut_at_one() -> (&'static str, f64, f64, Params) {
    (
        "release",
        1.0,
        1.0,
        Params::new().with("part", "load").with("as", "berry"),
    )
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

/// Where the corner of the bent outline `shape` of the part at the end of `chain` that lies
/// furthest along `direction` at the start lies in the scene at `time`.
fn corner(timeline: &Timeline, chain: &[&str], shape: &str, direction: Point, time: f64) -> Point {
    let track = &timeline.tracks[shape];
    let start = track.outline_at(0.0).expect("The shape bends.");
    let furthest = (0..start.len())
        .max_by(|first, second| {
            let along = |index: usize| start[index].x * direction.x + start[index].y * direction.y;
            along(*first).total_cmp(&along(*second))
        })
        .expect("The outline has corners.");
    let outline = track.outline_at(time).expect("The shape bends.");
    posed(timeline, chain, time).apply(outline[furthest])
}

const BRANCH: [&str; 3] = ["plant", "plant--part-stem", "plant--part-branch"];
const STEM: [&str; 2] = ["plant", "plant--part-stem"];

/// Where the tip of the branch lies at `time`.
fn tip(timeline: &Timeline, time: f64) -> Point {
    corner(
        timeline,
        &BRANCH,
        "plant--bend-1",
        Point::new(1.0, -0.01),
        time,
    )
}

/// Where the top of the stem lies at `time`.
fn top(timeline: &Timeline, time: f64) -> Point {
    corner(
        timeline,
        &STEM,
        "plant--bend-0",
        Point::new(0.01, -1.0),
        time,
    )
}

/// Instants from `from` to `to` every hundredth of a second.
fn instants(from: f64, to: f64) -> impl Iterator<Item = f64> {
    (0..)
        .map(move |step| from + 0.01 * f64::from(step))
        .take_while(move |instant| *instant <= to + 1e-9)
}

/// Instant after `from` by which the tip of the branch first turns back, and how far from where
/// it was at `from` it has gone by then.
fn first_swing(timeline: &Timeline, from: f64) -> (f64, f64) {
    let start = tip(timeline, from);
    let mut farthest = (from, 0.0);
    for instant in instants(from, from + 1.5) {
        let reached = tip(timeline, instant).distance(start);
        if reached < farthest.1 - 0.01 {
            break;
        }
        farthest = (instant, reached);
    }
    farthest
}

#[test]
fn a_heavier_load_cut_free_leaves_a_larger_spring_back() {
    let [light, heavy] = [4.0, 24.0].map(|radius| {
        let built = planted(radius, hinged(), 3, &[cut_at_one()]).expect("The scene builds.");
        first_swing(built.output.timeline(), 1.0).1
    });
    assert!(heavy > 5.0 * light, "light {light} heavy {heavy}");
}

/// Seconds between the first two instants after `from` at which the tip of the branch is
/// furthest right.
fn period(timeline: &Timeline, from: f64) -> f64 {
    let across: Vec<(f64, f64)> = instants(from, from + 2.0)
        .map(|instant| (instant, tip(timeline, instant).x))
        .collect();
    let peaks: Vec<f64> = across
        .windows(3)
        .filter(|three| three[1].1 > three[0].1 && three[1].1 >= three[2].1)
        .map(|three| three[1].0)
        .collect();
    peaks[1] - peaks[0]
}

#[test]
fn a_plant_bearing_a_heavier_load_rings_slower_after_a_gust() {
    let gust = ("wind", 0.5, 0.8, Params::new().with("strength", 400.0));
    let [light, heavy] = [4.0, 24.0].map(|radius| {
        let built =
            planted(radius, hinged(), 3, std::slice::from_ref(&gust)).expect("The scene builds.");
        period(built.output.timeline(), 0.8)
    });
    assert!(heavy > 1.5 * light, "light {light} heavy {heavy}");
}

#[test]
fn the_plant_stands_still_as_drawn_until_something_happens_to_it() {
    for radius in [4.0, 24.0] {
        let built = planted(radius, hinged(), 3, &[cut_at_one()]).expect("The scene builds.");
        let timeline = built.output.timeline();
        for instant in instants(0.0, 1.0) {
            let drift = tip(timeline, instant).distance(Point::new(190.0, 107.0));
            assert!(drift < 1.0, "radius {radius} drifts {drift} by {instant}");
        }
    }
}

#[test]
fn the_stem_rocks_as_the_branch_springs_back_and_the_piece_cut_free_falls() {
    let built = planted(24.0, hinged(), 3, &[cut_at_one()]).expect("The scene builds.");
    let timeline = built.output.timeline();
    let before = top(timeline, 1.0);
    let rocked = instants(1.0, 2.0)
        .map(|instant| top(timeline, instant).distance(before))
        .fold(0.0, f64::max);
    assert!(rocked > 5.0, "the stem rocks by {rocked}");
    assert!(timeline.tracks["plant--bend-0"].reshapes());
    assert!(timeline.tracks["plant--bend-1"].reshapes());
    let berry = &timeline.tracks["berry"];
    let fallen: Vec<f64> = [1.0, 1.05, 1.1, 1.15, 1.2, 1.25, 1.3]
        .map(|instant| berry.pose_at(instant).translate_y)
        .to_vec();
    assert!(
        fallen
            .windows(3)
            .all(|three| three[2] - three[1] > three[1] - three[0]),
        "the berry falls faster and faster {fallen:?}"
    );
}

#[test]
fn wind_swings_the_load_on_its_hinge_and_a_yielding_branch_keeps_its_new_set() {
    let gust = (
        "wind",
        0.5,
        1.5,
        Params::new().with("strength", 2000.0).with("heading", 0.0),
    );
    let settled = |mechanics: Mechanics| {
        let built = planted(24.0, mechanics.damping(0.6), 5, std::slice::from_ref(&gust))
            .expect("The scene builds.");
        let timeline = built.output.timeline();
        let swung = instants(0.5, 2.0)
            .map(|instant| {
                timeline.tracks["plant--part-load"]
                    .pose_at(instant)
                    .rotate
                    .abs()
            })
            .fold(0.0, f64::max);
        let pushed = instants(0.5, 2.0)
            .map(|instant| tip(timeline, instant).distance(Point::new(190.0, 107.0)))
            .fold(0.0, f64::max);
        let kept = tip(timeline, 5.0).distance(Point::new(190.0, 107.0));
        let codes: Vec<DiagnosticCode> = built
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect();
        (swung, pushed, kept, codes)
    };
    let elastic = settled(hinged());
    let yielding = settled(hinged().yield_strain(0.007));
    assert!(elastic.0 > 1.0, "the load swings by {} degrees", elastic.0);
    assert!(elastic.1 > 3.0, "the wind pushes the tip by {}", elastic.1);
    assert!(
        elastic.2 < 0.5,
        "the elastic plant comes back to {}",
        elastic.2
    );
    assert!(yielding.2 > 3.0, "the yielding plant keeps {}", yielding.2);
    assert!(!elastic.3.contains(&DiagnosticCode::Settling));
}

#[test]
fn a_plant_still_ringing_when_the_scene_ends_warns_that_it_settles() {
    let built = planted(4.0, hinged(), 2, &[cut_at_one()]).expect("The scene builds.");
    assert!(
        built
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::Settling
                && diagnostic.location.instance.as_deref() == Some("plant"))
    );
}

/// A stalk 140 units tall bending along its spine under a round head, pushed once by a gust over
/// its first half second under `damping`, and where its head lies across, every hundredth of a
/// second over 5 s.
fn swaying(damping: f64) -> Vec<f64> {
    let stalk = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 200">
<g id="part-top"><path d="M47 200L47 60L53 60L53 200Z" fill="role:ink"/>
<path id="spine-top" d="M50 200L50 60" fill="none"/>
<g id="part-head"><circle cx="50" cy="48" r="14" fill="role:ink"/></g></g>
<circle id="anchor-origin" cx="50" cy="200" r="1"/>
<circle id="anchor-pivot-top" cx="50" cy="200" r="1"/>
<circle id="anchor-pivot-head" cx="50" cy="48" r="1"/>
</svg>"#,
    )
    .expect("The stalk parses.");
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("stalk".to_owned(), stalk);
    let built = SceneBuilder::new(
        "sway",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(5),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("stalk", "stalk", [120.0, 220.0])
            .mechanics(Mechanics::default().damping(damping)),
    )
    .step(
        "wind",
        &["stalk"],
        0.0,
        0.5,
        Params::new().with("strength", 300.0),
    )
    .build()
    .expect("The scene builds.");
    let head = &built.output.timeline().tracks["stalk--part-head"];
    instants(0.0, 5.0)
        .map(|instant| head.pose_at(instant).translate_x)
        .collect()
}

#[test]
fn a_critically_damped_spine_comes_back_without_swinging_past_its_rest() {
    let across = swaying(1.0);
    let farthest = across
        .iter()
        .copied()
        .max_by(|first, second| first.abs().total_cmp(&second.abs()))
        .expect("The head is sampled.");
    let past = across
        .iter()
        .map(|place| -place * farthest.signum())
        .fold(0.0, f64::max);
    assert!(
        farthest.abs() > 0.1,
        "the gust pushes the head by {farthest}"
    );
    assert!(
        past < 0.02 * farthest.abs(),
        "pushed {farthest}, the head swings {past} past its rest"
    );
}

#[test]
fn an_undamped_spine_keeps_its_swing() {
    let across = swaying(0.0);
    let swing = |from: usize| {
        let (low, high) = across[from..from + 50]
            .iter()
            .fold((f64::MAX, f64::MIN), |(low, high), &place| {
                (low.min(place), high.max(place))
            });
        high - low
    };
    let (first, last) = (swing(50), swing(450));
    assert!(first > 0.5, "the head swings by {first}");
    assert!(last > 0.9 * first, "the swing falls from {first} to {last}");
}

#[test]
fn a_spine_damped_by_an_eighth_loses_over_half_its_swing_in_one_swing() {
    let across = swaying(0.12);
    let mut turns = Vec::new();
    let mut rising = None;
    for pair in across[50..].windows(2) {
        let step = pair[1] - pair[0];
        if step.abs() < 1e-12 {
            continue;
        }
        let up = step > 0.0;
        if rising.is_some_and(|was| was != up) {
            turns.push(pair[0]);
        }
        rising = Some(up);
    }
    assert!(turns.len() >= 3, "the head turns back at {turns:?}");
    assert!(
        turns[2].abs() < 0.5 * turns[0].abs(),
        "the head turns back at {turns:?}"
    );
}

/// When the tray first gives under a disc dropped from `fall` units above it, and how far it
/// gives at most.
fn landing(fall: f64) -> (f64, f64) {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    registry.register_asset("tray".to_owned(), tray());
    let built = SceneBuilder::new(
        "fall",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("tray", "tray", [120.0, 38.0 + fall])
            .mechanics(Mechanics::default().hold(Hold::new(4.0, 0.3))),
    )
    .instance_spec(InstanceSpec::new("load", "load", [120.0, 20.0]).mechanics(Mechanics::default()))
    .step("release", &["load"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene builds.");
    let tray = &built.output.timeline().tracks["tray"];
    let landed = instants(0.0, 1.0)
        .find(|instant| tray.pose_at(*instant).translate_y > 0.05)
        .expect("The disc lands.");
    let give = instants(0.0, 1.0)
        .map(|instant| tray.pose_at(instant).translate_y)
        .fold(0.0, f64::max);
    (landed, give)
}

#[test]
fn a_fall_four_times_higher_takes_twice_the_time_and_the_held_tray_gives_more() {
    let (low, high) = (landing(40.0), landing(160.0));
    assert!(
        (high.0 / low.0 - 2.0).abs() < 0.1,
        "low {low:?} high {high:?}"
    );
    assert!(high.1 > 1.5 * low.1, "low {low:?} high {high:?}");
}

/// Height above its rest, every thousandth of a second over 3 s, of a disc dropped from `fall`
/// units onto a slab that does not move, both keeping `restitution` of their speed along the
/// contact, with the diagnostics of the scene.
fn bounce(fall: f64, restitution: f64) -> (Vec<f64>, Vec<DiagnosticCode>) {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("disc".to_owned(), disc());
    registry.register_asset("slab".to_owned(), tray());
    let mechanics = || Mechanics::default().restitution(restitution);
    let rest = 580.0 - 6.0 - 12.0;
    let built = SceneBuilder::new(
        "bounce",
        Rect::new(0.0, 0.0, 240.0, 600.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::new("slab", "slab", [120.0, 580.0]).mechanics(mechanics()))
    .instance_spec(InstanceSpec::new("disc", "disc", [120.0, rest - fall]).mechanics(mechanics()))
    .step("release", &["disc"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene builds.");
    let disc = &built.output.timeline().tracks["disc"];
    let heights = (0..=3000_u32)
        .map(|step| fall - disc.pose_at(0.001 * f64::from(step)).translate_y)
        .collect();
    let codes = built
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect();
    (heights, codes)
}

/// Each height above 0.5 at which `heights` turns from rising to falling.
fn rebounds(heights: &[f64]) -> Vec<f64> {
    heights
        .windows(3)
        .filter(|around| around[0] < around[1] && around[1] >= around[2] && around[1] > 0.5)
        .map(|around| around[1])
        .collect()
}

#[test]
fn a_disc_keeping_half_its_speed_comes_back_up_a_quarter_then_a_sixteenth_and_comes_to_rest() {
    let (heights, codes) = bounce(100.0, 0.5);
    let peaks = rebounds(&heights);
    assert!(
        peaks.len() >= 2 && (peaks[0] - 25.0).abs() < 2.0 && (peaks[1] - 6.25).abs() < 1.0,
        "the disc comes back up to {peaks:?}"
    );
    let last = &heights[2500..];
    assert!(
        last.iter().all(|height| height.abs() < 0.05),
        "the disc lies at {:?} as the scene ends",
        &last[last.len() - 5..]
    );
    assert!(!codes.contains(&DiagnosticCode::Settling), "{codes:?}");
}

#[test]
fn a_disc_keeping_none_of_its_speed_stays_down() {
    for fall in [50.0, 400.0] {
        let (heights, _) = bounce(fall, 0.0);
        let lowest = heights.iter().copied().fold(f64::MAX, f64::min);
        let turned = heights
            .iter()
            .position(|height| *height <= lowest)
            .expect("The disc has a lowest instant.");
        let rebound = heights[turned..].iter().copied().fold(f64::MIN, f64::max);
        assert!(
            rebound - lowest < 1e-3,
            "fall {fall} comes back up by {}",
            rebound - lowest
        );
    }
}

#[test]
fn a_disc_lying_on_the_slab_stays_there_at_any_share() {
    for restitution in [0.0, 0.5, 1.0] {
        let (heights, codes) = bounce(0.0, restitution);
        let strayed = heights
            .iter()
            .map(|height| height.abs())
            .fold(0.0, f64::max);
        assert!(
            strayed < 1e-3,
            "at {restitution} the disc strays by {strayed}"
        );
        assert!(!codes.contains(&DiagnosticCode::Settling), "{codes:?}");
    }
}

#[test]
fn mechanics_out_of_range_fail_the_build() {
    for (mechanics, setting) in [
        (Mechanics::default().modulus(-1.0), "modulus"),
        (Mechanics::default().hardening(1.0), "hardening"),
        (Mechanics::default().hardening(-0.1), "hardening"),
        (Mechanics::default().restitution(-0.1), "restitution"),
        (Mechanics::default().restitution(1.1), "restitution"),
    ] {
        assert!(
            matches!(
                planted(4.0, mechanics, 1, &[]),
                Err(BuildError::Mechanics {
                    error: MechanicsError::OutOfRange(failing),
                    ..
                }) if failing == setting
            ),
            "{setting}"
        );
    }
}

/// The outline of the branch of a plant in the scene at `time`.
fn branch(timeline: &Timeline, time: f64) -> Vec<Point> {
    let map = posed(timeline, &BRANCH, time);
    timeline.tracks["plant--bend-1"]
        .outline_at(time)
        .expect("The branch bends.")
        .into_iter()
        .map(|point| map.apply(point))
        .collect()
}

/// How far the berry has moved from `from` to `time`.
fn berry_moved(timeline: &Timeline, from: f64, time: f64) -> Point {
    let (start, end) = (
        timeline.tracks["berry"].pose_at(from),
        timeline.tracks["berry"].pose_at(time),
    );
    Point::new(
        end.translate_x - start.translate_x,
        end.translate_y - start.translate_y,
    )
}

/// Largest distance between corners of the same index of `first` and `second`.
fn apart(first: &[Point], second: &[Point]) -> f64 {
    assert_eq!(first.len(), second.len());
    first
        .iter()
        .zip(second)
        .map(|(one, other)| one.distance(*other))
        .fold(0.0, f64::max)
}

#[test]
fn a_scene_continuing_a_cut_moves_as_one_longer_scene_would() {
    let theme = theme();
    for mechanics in [hinged(), Mechanics::default()] {
        let mechanics = mechanics.damping(0.6);
        let first = planted(24.0, mechanics.clone(), 3, &[cut_at_one()])
            .expect("The scene builds.")
            .output;
        let longer = planted(24.0, mechanics, 5, &[cut_at_one()])
            .expect("The longer scene builds.")
            .output;
        let mut registry = Registry::standard();
        registry.register_asset("plant".to_owned(), plant(24.0));
        let next = SceneBuilder::new(
            "next",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(2),
            &registry,
            &theme,
        )
        .continues(&first)
        .build()
        .expect("The continued scene builds.")
        .output;
        assert_eq!(first.exit_state().diff(next.entry_state(), 0.01), []);
        for instant in instants(0.0, 2.0) {
            let whole = branch(longer.timeline(), 3.0 + instant);
            let bent = apart(&branch(next.timeline(), instant), &whole);
            let fell = berry_moved(next.timeline(), 0.0, instant).distance(berry_moved(
                longer.timeline(),
                3.0,
                3.0 + instant,
            ));
            assert!(bent < 1.0, "the branch at {instant} s lies {bent} off");
            assert!(fell < 0.5, "the berry at {instant} s lies {fell} off");
        }
        assert!(berry_moved(next.timeline(), 0.0, 0.1).y > 30.0);
    }
}

#[test]
fn a_bent_stem_draws_a_curve_not_a_sheared_quad() {
    let built = planted(24.0, hinged(), 3, &[cut_at_one()]).expect("The scene builds.");
    let track = &built.output.timeline().tracks["plant--bend-0"];
    let drawn = track.outline_at(0.0).expect("The stem bends.");
    let mut left: Vec<usize> = (0..drawn.len())
        .filter(|&index| drawn[index].x < 118.0)
        .collect();
    left.sort_by(|first, second| drawn[*first].y.total_cmp(&drawn[*second].y));
    assert!(
        left.len() >= 5,
        "the stem's side has {} corners",
        left.len()
    );
    let (top, middle, foot) = (left[0], left[left.len() / 2], left[left.len() - 1]);
    let bow = instants(1.0, 2.0)
        .map(|instant| {
            let outline = track.outline_at(instant).expect("The stem bends.");
            let (start, end, point) = (outline[top], outline[foot], outline[middle]);
            let (across, down) = (end.x - start.x, end.y - start.y);
            ((point.x - start.x) * down - (point.y - start.y) * across).abs() / across.hypot(down)
        })
        .fold(0.0, f64::max);
    assert!(
        bow > 0.5,
        "the middle of the stem leaves the chord by {bow}"
    );
}

/// Where the berry cut free at 1 s lies at 1.45 s under a gust from 1.05 s to 1.45 s blowing on
/// `blown`, or under none.
fn blown_berry(blown: Option<&str>) -> f64 {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("plant".to_owned(), plant(24.0));
    let (_, start, end, params) = cut_at_one();
    let mut builder = SceneBuilder::new(
        "gust",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::new("plant", "plant", [120.0, 220.0]).mechanics(hinged()))
    .step("release", &["plant"], start, end, params);
    if let Some(target) = blown {
        builder = builder.step(
            "wind",
            &[target],
            1.05,
            1.45,
            Params::new().with("strength", 20_000.0),
        );
    }
    let built = builder.build().expect("The scene builds.");
    built.output.timeline().tracks["berry"]
        .pose_at(1.45)
        .translate_x
}

#[test]
fn wind_pushes_the_piece_it_names_and_not_a_piece_cut_off_what_it_names() {
    let still = blown_berry(None);
    let on_berry = blown_berry(Some("berry"));
    let on_plant = blown_berry(Some("plant"));
    assert!(on_berry - still > 5.0, "still {still} blown {on_berry}");
    assert!(
        (on_plant - still).abs() < 0.5,
        "still {still} blown {on_plant}"
    );
}

#[test]
fn a_disc_released_above_a_beaker_falls_in_and_rests_on_its_bottom() {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    let built = SceneBuilder::new(
        "beaker",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("beaker", "beaker", [200.0, 280.0])
            .scale(2.0)
            .part(
                "liquid",
                PartState {
                    scale_y: 0.0,
                    ..PartState::default()
                },
            )
            .mechanics(Mechanics::default()),
    )
    .instance_spec(
        InstanceSpec::new("load", "load", [197.0, 100.0]).mechanics(Mechanics::default()),
    )
    .step("release", &["load"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene builds.");
    let exit = &built.output.exit_state().instances["load"];
    assert_eq!(exit.inside.as_deref(), Some("beaker"));
    let bottom = exit.bounds.bottom() - 8.0;
    assert!(
        (250.0..=277.0).contains(&bottom),
        "the circle rests with its bottom at {bottom}"
    );
}

#[test]
fn a_disc_released_in_one_scene_keeps_falling_in_the_scene_continuing_it() {
    let theme = theme();
    let frame = Rect::new(0.0, 0.0, 400.0, 2000.0);
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    let first = SceneBuilder::new("fall", frame, Duration::from_millis(300), &registry, &theme)
        .instance_spec(
            InstanceSpec::new("load", "load", [200.0, 100.0]).mechanics(Mechanics::default()),
        )
        .step("release", &["load"], 0.0, 0.0, Params::new())
        .build()
        .expect("The scene builds.")
        .output;
    let next = SceneBuilder::new("more", frame, Duration::from_millis(300), &registry, &theme)
        .continues(&first)
        .build()
        .expect("The continued scene builds.")
        .output;
    let height = |scene: &StandardScene| scene.exit_state().instances["load"].bounds.y;
    let (before, after) = (height(&first), height(&next));
    let (dropped, falls) = (before - 100.0, after - before);
    assert!(
        falls > 2.0 * dropped,
        "the disc drops {dropped} then {falls}"
    );
}

/// A scene of `seconds` in which a disc drops 160 units onto a tray on a soft hold, `aside` units
/// right of its middle, both rough.
fn soft_landing(seconds: f64, aside: f64) -> StandardScene {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    registry.register_asset("tray".to_owned(), tray());
    SceneBuilder::new(
        "landing",
        Rect::new(0.0, 0.0, 240.0, 400.0),
        Duration::from_secs_f64(seconds),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("tray", "tray", [120.0, 198.0]).mechanics(
            Mechanics::default()
                .hold(Hold::new(2.0, 0.05))
                .friction(1.0),
        ),
    )
    .instance_spec(
        InstanceSpec::new("load", "load", [120.0 + aside, 20.0])
            .mechanics(Mechanics::default().friction(1.0)),
    )
    .step("release", &["load"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene builds.")
    .output
}

#[test]
fn a_held_tray_continued_at_its_deepest_give_settles_where_one_longer_scene_does() {
    let theme = theme();
    let longer = soft_landing(4.0, 0.0);
    let held = &longer.timeline().tracks["tray"];
    let deepest = instants(0.0, 2.0)
        .max_by(|first, second| {
            let give = |instant: f64| held.pose_at(instant).translate_y;
            give(*first).total_cmp(&give(*second))
        })
        .expect("The scene has instants.");
    assert!(held.pose_at(deepest).translate_y > 10.0);
    let first = soft_landing(deepest, 0.0);
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    registry.register_asset("tray".to_owned(), tray());
    let next = SceneBuilder::new(
        "rest",
        Rect::new(0.0, 0.0, 240.0, 400.0),
        Duration::from_secs_f64(4.0 - deepest),
        &registry,
        &theme,
    )
    .continues(&first)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert_eq!(first.exit_state().diff(next.entry_state(), 0.01), []);
    for id in ["tray", "load"] {
        let (whole, joined) = (
            longer.exit_state().instances[id].bounds,
            next.exit_state().instances[id].bounds,
        );
        assert!(
            (whole.y - joined.y).abs() < 0.5 && (whole.x - joined.x).abs() < 0.5,
            "the {id} ends at {joined:?} where one scene leaves it at {whole:?}"
        );
    }
}

/// Whether a disc released at `x` over a `bottle` at scale 2 whose neck spans 176 to 224 ends
/// inside it.
fn bottled(x: f64) -> bool {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    let built = SceneBuilder::new(
        "bottle",
        Rect::new(0.0, 0.0, 400.0, 400.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("bottle", "bottle", [200.0, 380.0])
            .scale(2.0)
            .mechanics(Mechanics::default()),
    )
    .instance_spec(InstanceSpec::new("load", "load", [x, 60.0]).mechanics(Mechanics::default()))
    .step("release", &["load"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene builds.");
    built.output.exit_state().instances["load"]
        .inside
        .as_deref()
        == Some("bottle")
}

#[test]
fn a_disc_enters_a_bottle_through_its_neck_and_not_through_its_shoulder() {
    assert!(bottled(200.0));
    assert!(!bottled(230.0));
}

#[test]
fn a_disc_tumbling_past_half_a_turn_turns_on_across_the_seam() {
    let theme = theme();
    let longer = soft_landing(4.0, 30.0);
    let load = &longer.timeline().tracks["load"];
    let split = instants(0.0, 3.0)
        .find(|instant| load.pose_at(*instant).rotate.abs() > 200.0)
        .expect("The disc tumbles past half a turn.");
    let first = soft_landing(split, 30.0);
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    registry.register_asset("tray".to_owned(), tray());
    let next = SceneBuilder::new(
        "rest",
        Rect::new(0.0, 0.0, 240.0, 400.0),
        Duration::from_secs_f64(4.0 - split),
        &registry,
        &theme,
    )
    .continues(&first)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert_eq!(first.exit_state().diff(next.entry_state(), 0.01), []);
    let (whole, joined) = (
        longer.exit_state().instances["load"].rotate,
        next.exit_state().instances["load"].rotate,
    );
    assert!(
        (whole - joined).abs() < 1.0,
        "the disc ends turned {joined} where one scene leaves it at {whole}"
    );
}

/// A scene of `seconds` in which a gust from 0.2 s to 0.6 s whirls the load of radius 24 round
/// its loose hinge.
fn whirled(seconds: f64) -> StandardScene {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("plant".to_owned(), plant(24.0));
    SceneBuilder::new(
        "whirl",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(seconds),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("plant", "plant", [120.0, 220.0])
            .mechanics(Mechanics::default().hinge("load", Hinge::new(0.5))),
    )
    .step(
        "wind",
        &["plant"],
        0.2,
        0.6,
        Params::new().with("strength", 80_000.0),
    )
    .build()
    .expect("The scene builds.")
    .output
}

#[test]
fn a_part_whirled_past_half_a_turn_turns_on_across_the_seam() {
    let theme = theme();
    let longer = whirled(2.0);
    let load = &longer.timeline().tracks["plant--part-load"];
    let split = instants(0.6, 1.5)
        .find(|instant| load.pose_at(*instant).rotate.abs() > 200.0)
        .expect("The load whirls past half a turn after the gust.");
    let first = whirled(split);
    let mut registry = Registry::standard();
    registry.register_asset("plant".to_owned(), plant(24.0));
    let next = SceneBuilder::new(
        "on",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(2.0 - split),
        &registry,
        &theme,
    )
    .continues(&first)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert_eq!(first.exit_state().diff(next.entry_state(), 0.5), []);
}

/// A `pull` of anchor `point` of the plant from `start` to `end` with `params`.
fn pull(point: &str, start: f64, end: f64, params: Params) -> (&'static str, f64, f64, Params) {
    ("pull", start, end, params.with("point", point))
}

#[test]
fn a_pulled_top_follows_its_place_holds_still_and_springs_back_unless_the_stem_yields() {
    let bent = |mechanics: Mechanics| {
        let built = planted(
            24.0,
            mechanics.damping(0.6),
            6,
            &[
                pull("top", 0.5, 1.0, Params::new().with("by", [30.0, 6.0])),
                pull("top", 1.0, 1.5, Params::new().with("by", [0.0, 0.0])),
            ],
        )
        .expect("The scene builds.");
        let timeline = built.output.timeline();
        let start = top(timeline, 0.0);
        let reached = top(timeline, 1.0);
        let drift = instants(1.0, 1.5)
            .map(|instant| top(timeline, instant).distance(reached))
            .fold(0.0, f64::max);
        let moved = Point::new(reached.x - start.x, reached.y - start.y);
        (moved, drift, top(timeline, 6.0).distance(start))
    };
    let elastic = bent(hinged());
    let yielding = bent(hinged().yield_strain(0.01));
    assert!(
        elastic.0.distance(Point::new(30.0, 6.0)) < 2.0,
        "the top is pulled by {:?}",
        elastic.0
    );
    assert!(elastic.1 < 0.5, "the held top drifts by {}", elastic.1);
    assert!(
        elastic.2 < 1.0,
        "the elastic stem comes back to {}",
        elastic.2
    );
    assert!(yielding.2 > 10.0, "the yielding stem keeps {}", yielding.2);
}

#[test]
fn a_soft_pull_lags_its_place_where_a_stiff_one_follows_it() {
    let lag = |ring: f64| {
        let built = planted(
            24.0,
            hinged().damping(0.6),
            2,
            &[pull(
                "top",
                0.5,
                1.0,
                Params::new().with("by", [30.0, 6.0]).with("ring", ring),
            )],
        )
        .expect("The scene builds.");
        let timeline = built.output.timeline();
        let (start, reached) = (top(timeline, 0.0), top(timeline, 1.0));
        Point::new(reached.x - start.x, reached.y - start.y).distance(Point::new(30.0, 6.0))
    };
    let (stiff, soft) = (lag(20.0), lag(2.0));
    assert!(stiff < 2.0, "the stiff pull lags by {stiff}");
    assert!(soft > 5.0, "the soft pull lags by {soft}");
}

#[test]
fn a_pull_starting_as_one_of_its_point_ends_carries_on_from_its_place() {
    let soft = || Params::new().with("ring", 2.0);
    let travel = pull("top", 0.5, 1.0, soft().with("by", [30.0, 6.0]));
    let chained = |key: &str, place: [f64; 2]| {
        planted(
            24.0,
            hinged().damping(0.6),
            3,
            &[
                travel.clone(),
                pull("top", 1.0, 3.0, soft().with(key, place)),
            ],
        )
        .expect("The scene builds.")
        .output
    };
    let still = chained("by", [0.0, 0.0]);
    let corners = [0.01, -0.01].map(|side| {
        corner(
            still.timeline(),
            &STEM,
            "plant--bend-0",
            Point::new(side, -1.0),
            0.5,
        )
    });
    // The top anchor lies midway between the two top corners of the stem.
    let start = Point::new(
        corners[0].x.midpoint(corners[1].x),
        corners[0].y.midpoint(corners[1].y),
    );
    let placed = chained("to", [start.x + 30.0, start.y + 6.0]);
    for instant in instants(1.0, 3.0) {
        let apart = top(still.timeline(), instant).distance(top(placed.timeline(), instant));
        assert!(apart < 0.1, "the tops lie {apart} apart at {instant} s");
    }
}

#[test]
fn a_part_cut_off_while_pulled_hangs_on_the_pull_until_it_lets_go() {
    let built = planted(
        24.0,
        hinged().damping(0.6),
        3,
        &[
            pull("grip", 0.5, 2.0, Params::new().with("by", [-20.0, 0.0])),
            cut_at_one(),
        ],
    )
    .expect("The scene builds.");
    let timeline = built.output.timeline();
    let track = &timeline.tracks["berry"];
    let middle = Point::new(track.pivot.x, track.pivot.y + 24.0);
    let height = |instant: f64| posed(timeline, &["berry"], instant).apply(middle).y;
    let sunk = instants(1.0, 2.0)
        .map(|instant| (height(instant) - height(1.0)).abs())
        .fold(0.0, f64::max);
    assert!(
        sunk < 0.5,
        "the middle of the berry sinks by {sunk} while pulled"
    );
    let fallen = height(2.4) - height(2.0);
    assert!(fallen > 50.0, "the berry falls by {fallen} once let go");
}

/// A stem 90 units tall on its foot that bends along its spine and bears a round head centred 20
/// units past its paint and drawn 2 units into it, turning about the middle of the head, where the
/// stem marks `tip`. The stem marks its top `top`.
fn sprout() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<circle id="anchor-pivot-head" cx="120" cy="110" r="1"/>
<g id="part-stem"><path d="M117 220L117 130L123 130L123 220Z" fill="role:ink"/>
<path id="spine-stem" d="M120 220L120 130" fill="none"/>
<circle id="anchor-tip" cx="120" cy="110" r="1"/><circle id="anchor-top" cx="120" cy="130" r="1"/>
<g id="part-head"><circle cx="120" cy="110" r="22" fill="role:ink"/></g></g>
</svg>"#,
    )
    .expect("The sprout parses.")
}

#[test]
fn a_part_to_be_cut_off_rides_a_rigidly_pulled_stem_as_one_never_cut_does() {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("sprout".to_owned(), sprout());
    let tip = |by: [f64; 2]| Params::new().with("point", "tip").with("by", by);
    let played = |cut: bool| {
        let mut builder = SceneBuilder::new(
            "pulled",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(3),
            &registry,
            &theme,
        )
        .instance_spec(
            InstanceSpec::new("sprout", "sprout", [120.0, 220.0]).mechanics(Mechanics::default()),
        )
        .step("pull", &["sprout"], 0.5, 1.0, tip([5.0, 0.0]))
        .step("pull", &["sprout"], 1.0, 1.5, tip([0.0, 0.0]));
        if cut {
            builder = builder.step(
                "release",
                &["sprout"],
                2.5,
                2.5,
                Params::new().with("part", "head").with("as", "bud"),
            );
        }
        builder.build().expect("The scene builds.").output
    };
    let (cut, whole) = (played(true), played(false));
    let head = ["sprout", "sprout--part-stem", "sprout--part-head"];
    let middle = Point::new(120.0, 110.0);
    let at = |timeline: &Timeline, instant: f64| posed(timeline, &head, instant).apply(middle);
    for instant in instants(0.0, 2.49) {
        let apart = at(cut.timeline(), instant).distance(at(whole.timeline(), instant));
        assert!(apart < 0.5, "the heads lie {apart} apart at {instant} s");
    }
    let pivot = cut.timeline().tracks["bud"].pivot;
    let bud = |instant: f64| posed(cut.timeline(), &["bud"], instant).apply(pivot).y;
    let fallen = bud(3.0) - bud(2.5);
    assert!(fallen > 10.0, "the head falls by {fallen} once cut");
}

#[test]
fn a_critically_damped_stem_follows_a_rigid_pull_of_its_top_and_holds_still() {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("sprout".to_owned(), sprout());
    let top = |by: [f64; 2]| Params::new().with("point", "top").with("by", by);
    let built = SceneBuilder::new(
        "pulled",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("sprout", "sprout", [120.0, 220.0])
            .mechanics(Mechanics::default().damping(1.0)),
    )
    .step("pull", &["sprout"], 0.5, 1.0, top([5.0, 0.0]))
    .step("pull", &["sprout"], 1.0, 1.5, top([0.0, 0.0]))
    .build()
    .expect("The scene builds.");
    let timeline = built.output.timeline();
    let head = ["sprout", "sprout--part-stem", "sprout--part-head"];
    let middle = Point::new(120.0, 110.0);
    let at = |instant: f64| posed(timeline, &head, instant).apply(middle);
    let reached = at(1.0);
    assert!(
        reached.x - middle.x > 4.0,
        "the head is pulled to {reached:?}"
    );
    for instant in instants(1.0, 1.5) {
        let drift = at(instant).distance(reached);
        assert!(
            drift < 0.5,
            "the held head drifts by {drift} at {instant} s"
        );
    }
    assert!(
        !built
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds),
        "the sprout leaves the view"
    );
}

#[test]
fn a_rigid_pull_beyond_the_reach_of_a_stem_draws_it_out_to_its_reach_and_holds_it_there() {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("sprout".to_owned(), sprout());
    let tip = |by: [f64; 2]| Params::new().with("point", "tip").with("by", by);
    let foot = Point::new(120.0, 220.0);
    let middle = Point::new(120.0, 110.0);
    let place = Point::new(180.0, 110.0);
    let reach = middle.distance(foot);
    let short = place.distance(foot) - reach;
    let head = ["sprout", "sprout--part-stem", "sprout--part-head"];
    for (mechanics, cut) in [
        (Mechanics::default(), false),
        (Mechanics::default(), true),
        (Mechanics::default().hinge("head", Hinge::new(40.0)), false),
    ] {
        let mut builder = SceneBuilder::new(
            "pulled",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(3),
            &registry,
            &theme,
        )
        .instance_spec(InstanceSpec::new("sprout", "sprout", [120.0, 220.0]).mechanics(mechanics))
        .step("pull", &["sprout"], 0.5, 1.0, tip([60.0, 0.0]))
        .step("pull", &["sprout"], 1.0, 1.5, tip([0.0, 0.0]));
        if cut {
            builder = builder.step(
                "release",
                &["sprout"],
                2.5,
                2.5,
                Params::new().with("part", "head").with("as", "bud"),
            );
        }
        let built = builder.build().expect("The scene builds.");
        let timeline = built.output.timeline();
        let at = |instant: f64| posed(timeline, &head, instant).apply(middle);
        let drawn = at(1.0);
        for instant in instants(1.0, 1.5) {
            let reached = at(instant);
            let left = reached.distance(place) - short;
            assert!(
                left.abs() < 2.0,
                "the head lies {left} past its reach from the place at {instant} s, cut {cut}"
            );
            let drift = reached.distance(drawn);
            assert!(
                drift < 0.5,
                "the held head drifts by {drift} at {instant} s, cut {cut}"
            );
        }
        assert!(
            !built
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds
                    && diagnostic.location.instance.as_deref() == Some("sprout")),
            "the sprout leaves the view, cut {cut}"
        );
    }
}

#[test]
fn a_pull_naming_no_anchor_no_place_or_a_point_already_pulled_fails_the_build() {
    let by = || Params::new().with("by", [10.0, 0.0]);
    assert!(matches!(
        planted(4.0, hinged(), 2, &[pull("nowhere", 0.5, 1.0, by())]),
        Err(BuildError::MissingPart { kind: "anchor", name, .. }) if name == "nowhere"
    ));
    for (steps, expected) in [
        (
            vec![pull("top", 0.5, 1.0, Params::new())],
            PullError::NoPlace,
        ),
        (
            vec![pull("top", 0.5, 1.0, by().with("damping", 1.0))],
            PullError::RigidDamping,
        ),
        (
            vec![pull("top", 0.5, 1.0, by().with("ring", 0.0))],
            PullError::Param("ring"),
        ),
        (
            vec![pull("top", 0.5, 1.0, Params::new().with("by", 10.0))],
            PullError::Param("by"),
        ),
        (
            vec![pull("top", 0.5, 1.0, by().with("easing", "wobbly"))],
            PullError::Param("easing"),
        ),
        (
            vec![pull("top", 0.5, 1.0, by()), pull("top", 0.8, 1.2, by())],
            PullError::Overlapping {
                start: 0.5,
                end: 1.0,
            },
        ),
        (vec![("pull", 0.5, 1.0, by())], PullError::Param("point")),
        (
            vec![("pull", 0.5, 1.0, by().with("point", 3.0))],
            PullError::Param("point"),
        ),
        (
            vec![pull("top", 0.5, 1.0, by().with("easing", 2.0))],
            PullError::Param("easing"),
        ),
        (vec![pull("top", 1.0, 1.0, by())], PullError::Instant),
    ] {
        match planted(4.0, hinged(), 2, &steps) {
            Err(BuildError::Pull { error, .. }) => assert_eq!(error, expected),
            other => panic!("{expected:?} builds as {:?}", other.map(|_| ())),
        }
    }
}

#[test]
fn a_pull_on_a_plant_without_mechanics_a_piece_or_a_part_cut_off_before_fails_the_build() {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("plant".to_owned(), plant(24.0));
    let grip = || Params::new().with("point", "grip").with("by", [10.0, 0.0]);
    let scene = |seconds: u64| {
        SceneBuilder::new(
            "pulled",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(seconds),
            &registry,
            &theme,
        )
    };
    let refused = |built: Result<Built<StandardScene>, BuildError>| match built {
        Err(BuildError::Pull { error, .. }) => error,
        other => panic!("the pull builds as {:?}", other.map(|_| ())),
    };
    let unmodelled = scene(2)
        .instance_spec(InstanceSpec::new("plant", "plant", [120.0, 220.0]))
        .step("pull", &["plant"], 0.5, 1.0, grip())
        .build();
    assert_eq!(refused(unmodelled), PullError::Unmodelled);
    assert!(matches!(
        scene(2)
            .instance_spec(InstanceSpec::new("plant", "plant", [120.0, 220.0]).mechanics(hinged()))
            .step("pull", &[], 0.5, 1.0, grip())
            .build(),
        Err(BuildError::TargetCount { got: 0, .. })
    ));
    let (_, start, end, params) = cut_at_one();
    let piece = scene(2)
        .instance_spec(InstanceSpec::new("plant", "plant", [120.0, 220.0]).mechanics(hinged()))
        .step("release", &["plant"], start, end, params)
        .step("pull", &["berry"], 1.2, 1.5, grip())
        .build();
    assert_eq!(refused(piece), PullError::Piece);
    let first = planted(24.0, hinged(), 2, &[cut_at_one()])
        .expect("The scene builds.")
        .output;
    let after = scene(1)
        .continues(&first)
        .step("pull", &["plant"], 0.0, 0.5, grip())
        .build();
    assert_eq!(
        refused(after),
        PullError::CutOff {
            point: "grip".to_owned(),
            part: "load".to_owned(),
        }
    );
}

#[test]
fn a_pull_on_the_planted_root_leaves_the_plant_as_it_stands() {
    let standing = planted(24.0, hinged(), 2, &[])
        .expect("The scene builds.")
        .output;
    for params in [
        Params::new().with("by", [10.0, 0.0]),
        Params::new().with("by", [0.0, 0.0]).with("ring", 2.0),
    ] {
        let pulled = planted(24.0, hinged(), 2, &[pull("origin", 0.5, 1.5, params)])
            .expect("The scene builds.")
            .output;
        for instant in instants(0.0, 2.0) {
            let apart = top(pulled.timeline(), instant).distance(top(standing.timeline(), instant));
            assert!(apart < 1e-9, "the tops lie {apart} apart at {instant} s");
        }
    }
}
