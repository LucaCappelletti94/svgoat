//! Masses of grains, stated as one instance whose asset draws one grain, heaping in containers,
//! giving way to bodies, flowing when their container turns and carried on to the next scene.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::state::{DifferenceKind, PartState};
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::Prop;
use svgoat::{
    BuildError, Built, DiagnosticCode, Fracture, GrainState, Grains, Heap, InstanceSpec, Mechanics,
    MechanicsError, Params, Rect, Registry, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
};

/// Radius of a grain in the asset units of its mass, 3 in the scene inside the beaker at twice its size.
const RADIUS: f64 = 1.5;

/// Radius of a grain of dust in the asset units of its mass, 1 in the scene inside the beaker,
/// fine enough to be drawn as a powder.
const DUST_RADIUS: f64 = 0.5;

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

/// A disc of `radius` about its origin.
fn disc(radius: f64) -> SvgAsset {
    SvgAsset::parse(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="{radius}" fill="role:ink"/></svg>"#
    ))
    .expect("The disc parses.")
}

/// A tray 200 units wide inside and 50 deep, open along its top, its origin under its middle.
fn tray() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 220 70">
<defs><path id="inside" d="M10 -100H210V60H10Z"/></defs>
<path d="M2 2H10V60H210V2H218V68H2Z" fill="role:ink"/>
<circle id="anchor-origin" cx="110" cy="68" r="1"/>
<circle id="anchor-inside" cx="110" cy="60" r="1"/>
<circle id="anchor-mouth" cx="110" cy="10" r="1"/>
</svg>"#,
    )
    .expect("The tray parses.")
}

/// A rod 8 units wide and 60 long hanging below its origin.
fn rod() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 80">
<circle id="anchor-origin" cx="20" cy="10" r="1"/><rect x="16" y="10" width="8" height="60" fill="role:ink"/></svg>"#,
    )
    .expect("The rod parses.")
}

/// A cup 28 units wide inside and 30 deep, open along its top, its origin at the middle of its
/// floor, painted as a floor and two walls apart.
fn cup() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="30" r="1"/><rect x="0" y="30" width="40" height="8" fill="role:ink"/>
<rect x="0" y="0" width="6" height="30" fill="role:ink"/><rect x="34" y="0" width="6" height="30" fill="role:ink"/></svg>"#,
    )
    .expect("The cup parses.")
}

/// The registry with the grain, a bead of radius 12, the rod, the tray, the cup, a grain whose
/// origin is the bottom of its drawing, a grain of dust painted from its root, a grain of dust
/// painted by a gradient and an asset painting no grain.
fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("grain".to_owned(), disc(RADIUS));
    registry.register_asset("bead".to_owned(), disc(12.0));
    registry.register_asset("rod".to_owned(), rod());
    registry.register_asset("tray".to_owned(), tray());
    registry.register_asset("dust".to_owned(), disc(DUST_RADIUS));
    registry.register_asset("cup".to_owned(), cup());
    registry.register_asset(
        "footed".to_owned(),
        SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle cx="20" cy="20" r="{RADIUS}" fill="role:ink"/></svg>"#
        ))
        .expect("The footed grain parses."),
    );
    registry.register_asset(
        "inked-dust".to_owned(),
        SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" fill="role:ink">
<circle id="anchor-origin" cx="20" cy="20" r="0.1"/><circle cx="20" cy="20" r="{DUST_RADIUS}"/></svg>"#
        ))
        .expect("The inked dust parses."),
    );
    registry.register_asset(
        "painted-dust".to_owned(),
        SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" fill="role:paper">
<circle id="anchor-origin" cx="20" cy="20" r="0.1"/><circle cx="20" cy="20" r="{DUST_RADIUS}" fill="role:ink"/></svg>"#
        ))
        .expect("The painted dust parses."),
    );
    registry.register_asset(
        "sheen".to_owned(),
        SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<defs><linearGradient id="sheen"><stop offset="0" stop-color="role:ink"/><stop offset="1" stop-color="role:paper"/></linearGradient></defs>
<circle id="anchor-origin" cx="20" cy="20" r="0.1"/><circle cx="20" cy="20" r="{DUST_RADIUS}" fill="url(#sheen)"/></svg>"#
        ))
        .expect("The sheen parses."),
    );
    registry.register_asset(
        "speck".to_owned(),
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/></svg>"#,
        )
        .expect("The speck parses."),
    );
    registry
}

/// The standard beaker at twice its size at `at`, holding things, its origin at the middle of its
/// foot.
fn beaker_at(at: [f64; 2]) -> InstanceSpec {
    InstanceSpec::new("beaker", "beaker", at)
        .scale(2.0)
        .slot("liquid", "paper")
        .mechanics(Mechanics::default())
}

/// The beaker in the middle of the foot of the scene.
fn beaker() -> InstanceSpec {
    beaker_at([200.0, 280.0])
}

/// A mass of `count` grains in the beaker.
fn sand(count: u32) -> InstanceSpec {
    InstanceSpec::new("sand", "grain", [0.0, 0.0])
        .grains(Grains::new(count))
        .inside("beaker")
        .mechanics(Mechanics::default())
}

/// A mass of `count` grains of dust in the beaker.
fn dust(count: u32) -> InstanceSpec {
    InstanceSpec::new("dust", "dust", [0.0, 0.0])
        .grains(Grains::new(count))
        .inside("beaker")
        .mechanics(Mechanics::default())
}

/// Area enclosed by the polygon `corners`.
fn enclosed(corners: &[svgoat::Point]) -> f64 {
    let twice: f64 = (0..corners.len())
        .map(|index| {
            let (one, next) = (corners[index], corners[(index + 1) % corners.len()]);
            one.x * next.y - next.x * one.y
        })
        .sum();
    twice.abs() / 2.0
}

/// Area of the outline of the powder of mass `id` at each key of its lying band, in its asset
/// units, its flying band included.
fn powder_areas(built: &Built<StandardScene>, id: &str) -> Vec<(f64, f64)> {
    let tracks = &built.output.timeline().tracks;
    let flying = tracks.get(&format!("{id}--powder-flying"));
    tracks[&format!("{id}--powder")]
        .outlines
        .iter()
        .map(|outline| {
            let flown = flying
                .and_then(|track| track.outline_at(outline.time))
                .map_or(0.0, |corners| enclosed(&corners));
            (outline.time, enclosed(&outline.corners) + flown)
        })
        .collect()
}

/// The last outline of the lying band of the powder of mass `id`, in its asset units.
fn last_outline(built: &Built<StandardScene>, id: &str) -> Vec<svgoat::Point> {
    built.output.timeline().tracks[&format!("{id}--powder")]
        .outlines
        .last()
        .expect("The powder has an outline.")
        .corners
        .clone()
}

/// A scene of `seconds` holding `instances` and playing `steps`.
fn scene(
    seconds: f64,
    instances: Vec<InstanceSpec>,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> Result<Built<StandardScene>, BuildError> {
    let (registry, theme) = (registry(), theme());
    let mut builder = SceneBuilder::new(
        "grains",
        Rect::new(0.0, 0.0, 400.0, 300.0),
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

/// The heap mass `id` ends `built` with.
fn exit_heap(built: &Built<StandardScene>, id: &str) -> Heap {
    exit_heap_of(&built.output, id)
}

/// The heap mass `id` ends `scene` with.
fn exit_heap_of(scene: &StandardScene, id: &str) -> Heap {
    scene.exit_state().instances[id]
        .heap
        .clone()
        .expect("The mass ends with a heap.")
}

/// Opacity the element of track `id` of `built` takes at `time`, 1 when nothing keys it.
fn opacity(built: &Built<StandardScene>, id: &str, time: f64) -> f64 {
    built.output.timeline().tracks[id]
        .channels
        .iter()
        .find(|channel| channel.prop == Prop::Opacity)
        .map_or(1.0, |channel| channel.value_at(time))
}

/// Smallest distance between two centres of `heap` as a share of the sum of their radii.
fn nearest(heap: &Heap) -> f64 {
    let mut nearest = f64::MAX;
    for (index, one) in heap.grains.iter().enumerate() {
        for other in &heap.grains[index + 1..] {
            let apart = (one.at[0] - other.at[0]).hypot(one.at[1] - other.at[1]);
            nearest = nearest.min(apart / ((one.size + other.size) * RADIUS));
        }
    }
    nearest
}

/// Codes of the warnings of `built`, each with how often it is given.
fn warned(built: &Built<StandardScene>) -> BTreeMap<String, usize> {
    let mut warned = BTreeMap::new();
    for diagnostic in &built.diagnostics {
        *warned.entry(format!("{:?}", diagnostic.code)).or_insert(0) += 1;
    }
    warned
}

/// Height between the lowest and highest centre of `heap`.
fn height(heap: &Heap) -> f64 {
    let (low, high) = heap
        .grains
        .iter()
        .fold((f64::MIN, f64::MAX), |(low, high), grain| {
            (low.max(grain.at[1]), high.min(grain.at[1]))
        });
    low - high
}

/// Number of grains of `heap`.
fn counted(heap: &Heap) -> f64 {
    f64::from(u32::try_from(heap.grains.len()).expect("A heap holds fewer grains than u32 counts."))
}

/// Mean of the centres of `heap` across.
fn middle(heap: &Heap) -> f64 {
    heap.grains.iter().map(|grain| grain.at[0]).sum::<f64>() / counted(heap)
}

#[test]
fn a_mass_of_150_grains_in_a_beaker_lies_still_without_overlapping_when_the_scene_ends() {
    let built = scene(3.0, vec![beaker(), sand(150)], &[]).expect("The scene builds.");
    let heap = exit_heap(&built, "sand");
    assert_eq!(heap.grains.len(), 150);
    assert!(
        heap.grains.iter().all(|grain| grain.resting),
        "a grain still moves"
    );
    let apart = nearest(&heap);
    assert!(apart > 0.95, "two grains lie {apart} of their radii apart");
    assert!(
        !built
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::Settling),
        "warnings {:?}",
        warned(&built)
    );
}

#[test]
fn grains_with_more_friction_heap_higher_and_narrower() {
    let poured = |friction: f64| {
        let built = scene(
            3.0,
            vec![
                InstanceSpec::new("tray", "tray", [200.0, 290.0]).mechanics(Mechanics {
                    friction,
                    ..Mechanics::default()
                }),
                InstanceSpec::new("sand", "grain", [0.0, 0.0])
                    .grains(Grains::new(1))
                    .inside("tray")
                    .mechanics(Mechanics {
                        friction,
                        ..Mechanics::default()
                    }),
            ],
            &[(
                "add-grains",
                &["sand"],
                0.0,
                0.0,
                Params::new()
                    .with("count", 120.0)
                    .with("at", [200.0, 262.0]),
            )],
        )
        .expect("The scene builds.");
        let heap = exit_heap(&built, "sand");
        let across = middle(&heap);
        let spread = heap
            .grains
            .iter()
            .map(|grain| (grain.at[0] - across).powi(2))
            .sum::<f64>()
            / counted(&heap);
        (height(&heap), spread.sqrt())
    };
    let ((slippery_height, slippery_spread), (rough_height, rough_spread)) =
        (poured(0.0), poured(1.0));
    assert!(
        rough_height > 1.5 * slippery_height && rough_spread < 0.75 * slippery_spread,
        "rough grains heap {rough_height} high and {rough_spread} wide, slippery ones \
         {slippery_height} and {slippery_spread}"
    );
}

#[test]
fn a_bead_dropped_on_a_heap_rests_on_it_without_crushing_its_grains() {
    let bead = || {
        InstanceSpec::new("bead", "bead", [200.0, 40.0]).mechanics(Mechanics {
            density: 8.0,
            ..Mechanics::default()
        })
    };
    let built = scene(
        2.5,
        vec![beaker(), sand(150), bead()],
        &[("release", &["bead"], 0.5, 0.5, Params::new())],
    )
    .expect("The scene builds.");
    let empty = scene(
        2.5,
        vec![beaker(), bead()],
        &[("release", &["bead"], 0.5, 0.5, Params::new())],
    )
    .expect("The scene builds.");
    let bottom =
        |built: &Built<StandardScene>| built.output.exit_state().instances["bead"].bounds.bottom();
    let heap = exit_heap(&built, "sand");
    let scale = built.output.exit_state().instances["sand"].bounds.width / 40.0;
    let thickness = (height(&heap) + 2.0 * RADIUS) * scale;
    let (on_floor, on_heap) = (bottom(&empty), bottom(&built));
    let raised = on_floor - on_heap;
    assert!(
        raised > 0.75 * thickness && raised < thickness + RADIUS * scale,
        "the bead rests {raised} above the floor on a heap {thickness} thick"
    );
    assert!(nearest(&heap) > 0.95);
}

/// Fails when a grain of the mass `sand` lies in the rod as `built` ends, or lies on nothing,
/// neither the floor of the beaker, another grain below it, nor the rod.
fn assert_clear_of_rod(built: &Built<StandardScene>) {
    let exit = built.output.exit_state();
    let (mass, rod) = (exit.instances["sand"].bounds, exit.instances["rod"].bounds);
    // The asset of a grain is 40 units wide, its middle at 20 across and down.
    let scale = mass.width / 40.0;
    let to_scene = |at: [f64; 2]| {
        (
            mass.center().x + (at[0] - 20.0) * scale,
            mass.center().y + (at[1] - 20.0) * scale,
        )
    };
    let heap = exit_heap(built, "sand");
    let (left, right) = (rod.center().x - 4.0, rod.center().x + 4.0);
    for grain in &heap.grains {
        let (x, y) = to_scene(grain.at);
        // The rod ends hanging 60 units down from 205.
        assert!(
            !(x > left - 0.5 * RADIUS * scale
                && x < right + 0.5 * RADIUS * scale
                && y > 205.0
                && y < 265.0),
            "a grain lies in the rod at {x}, {y}"
        );
        let reach = grain.size * RADIUS;
        // The floor of the inside of the beaker lies 20 down the grain.
        let on_floor = grain.at[1] + reach > 20.0 - 0.5 * RADIUS;
        let on_grain = heap.grains.iter().any(|other| {
            other.at[1] > grain.at[1]
                && (other.at[0] - grain.at[0]).hypot(other.at[1] - grain.at[1])
                    < 1.1 * (grain.size + other.size) * RADIUS
        });
        let margin = 1.1 * reach * scale;
        let on_rod =
            x > left - margin && x < right + margin && y > 205.0 - margin && y < 265.0 + margin;
        assert!(
            on_floor || on_grain || on_rod,
            "a grain lies on nothing at {x}, {y}"
        );
    }
    assert!(nearest(&heap) > 0.9);
}

/// A scene of `seconds` in which the rod hanging from `at` is tweened by `translate` from `start`
/// to `end` through 60 grains in the beaker.
fn rod_through(
    seconds: f64,
    at: [f64; 2],
    translate: [f64; 2],
    start: f64,
    end: f64,
) -> Built<StandardScene> {
    scene(
        seconds,
        vec![
            beaker(),
            sand(60),
            InstanceSpec::new("rod", "rod", at).mechanics(Mechanics::default()),
        ],
        &[(
            "tween",
            &["rod"],
            start,
            end,
            Params::new().with("translate", translate),
        )],
    )
    .expect("The scene builds.")
}

#[test]
fn a_rod_pushed_through_a_heap_ploughs_the_grains_aside() {
    assert_clear_of_rod(&rod_through(3.0, [175.0, 205.0], [50.0, 0.0], 1.0, 2.0));
}

#[test]
fn a_rod_lowered_into_a_heap_parts_its_grains() {
    assert_clear_of_rod(&rod_through(3.0, [200.0, 150.0], [0.0, 55.0], 1.0, 2.0));
}

#[test]
fn a_rod_pushed_slowly_through_a_sleeping_heap_still_ploughs_it() {
    assert_clear_of_rod(&rod_through(6.0, [175.0, 205.0], [40.0, 0.0], 1.0, 5.5));
}

/// The cup held with its floor at 200 down the middle of the scene and a loose mass `pile` of
/// `count` footed grains around 190 in it, playing `steps` over `seconds`.
fn on_cup(
    seconds: f64,
    count: u32,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> Built<StandardScene> {
    scene(
        seconds,
        vec![
            InstanceSpec::new("cup", "cup", [200.0, 200.0]).mechanics(Mechanics::default()),
            InstanceSpec::new("pile", "footed", [200.0, 190.0])
                .grains(Grains::new(count))
                .mechanics(Mechanics::default()),
        ],
        steps,
    )
    .expect("The scene builds.")
}

#[test]
fn a_loose_mass_starts_around_its_origin_and_rests_on_a_body_into_the_next_scene() {
    let built = on_cup(2.0, 30, &[]);
    let entry = built.output.entry_state().instances["pile"]
        .heap
        .clone()
        .expect("The mass starts with a heap.");
    let down = entry.grains.iter().map(|grain| grain.at[1]).sum::<f64>() / counted(&entry);
    // The footed grain's origin is the middle of the bottom of its 40 units square drawing.
    assert!(
        (middle(&entry) - 20.0).abs() < 1.0 && (down - 40.0).abs() < 1.0,
        "the grains start around {}, {down}",
        middle(&entry)
    );
    let heap = exit_heap(&built, "pile");
    assert!(heap.grains.iter().all(|grain| grain.resting));
    assert!(
        heap.grains.iter().all(|grain| grain.at[1] < 50.0),
        "a grain falls through the cup"
    );
    let (registry, theme) = (registry(), theme());
    let next = SceneBuilder::new(
        "more",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&built.output)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert!(
        heap.close(&exit_heap_of(&next, "pile"), 0.2 * RADIUS),
        "the grains move in the continued scene"
    );
}

#[test]
fn grains_lying_on_a_body_fall_with_it_when_it_drops_away() {
    let held = exit_heap(&on_cup(2.0, 30, &[]), "pile");
    let dropped = exit_heap(
        &on_cup(
            2.0,
            30,
            &[(
                "tween",
                &["cup"],
                1.0,
                1.4,
                Params::new().with("translate", [0.0, 40.0]),
            )],
        ),
        "pile",
    );
    for (before, after) in held.grains.iter().zip(&dropped.grains) {
        assert!(
            after.at[1] - before.at[1] > 30.0,
            "a grain stays at {} over the cup dropped from under {}",
            after.at[1],
            before.at[1]
        );
    }
}

#[test]
fn wind_blows_a_settled_loose_mass_downwind() {
    let calm = exit_heap(&on_cup(2.0, 30, &[]), "pile");
    let blown = exit_heap(
        &on_cup(
            2.0,
            30,
            &[(
                "wind",
                &["pile"],
                1.0,
                1.5,
                Params::new().with("strength", 6000.0),
            )],
        ),
        "pile",
    );
    assert!(
        middle(&blown) > middle(&calm) + 0.5 * RADIUS,
        "the grains lie around {} after the wind, {} in the calm",
        middle(&blown),
        middle(&calm)
    );
}

#[test]
fn a_rod_lowered_into_a_loose_mass_parts_its_grains() {
    let built = scene(
        2.5,
        vec![
            InstanceSpec::new("cup", "cup", [200.0, 200.0]).mechanics(Mechanics::default()),
            InstanceSpec::new("pile", "footed", [200.0, 190.0])
                .grains(Grains::new(30))
                .mechanics(Mechanics::default()),
            InstanceSpec::new("rod", "rod", [200.0, 110.0]).mechanics(Mechanics::default()),
        ],
        &[(
            "tween",
            &["rod"],
            1.0,
            1.8,
            Params::new().with("translate", [0.0, 25.0]),
        )],
    )
    .expect("The scene builds.");
    let heap = exit_heap(&built, "pile");
    // The footed grain's origin, 20 across and 40 down its drawing, lies at 200, 190, and the rod
    // ends 8 wide about 200 from 135 down to 195.
    for grain in &heap.grains {
        let (x, y) = (grain.at[0] + 180.0, grain.at[1] + 150.0);
        assert!(
            !((x - 200.0).abs() < 4.0 + 0.5 * RADIUS && y > 135.0 && y < 195.0),
            "a grain lies in the rod at {x}, {y}"
        );
    }
    assert!(nearest(&heap) > 0.9);
}

#[test]
fn grains_flow_down_when_their_container_tips() {
    let tipped = |turn: f64| {
        let built = scene(
            3.0,
            vec![beaker(), sand(0)],
            &[
                (
                    "add-grains",
                    &["sand"],
                    0.0,
                    0.0,
                    Params::new().with("count", 60.0).with("at", [200.0, 200.0]),
                ),
                (
                    "tween",
                    &["beaker"],
                    1.0,
                    2.0,
                    Params::new().with("rotate", turn),
                ),
            ],
        )
        .expect("The scene builds.");
        exit_heap(&built, "sand")
    };
    let level = tipped(0.0);
    let across = middle(&level);
    for turn in [-60.0_f64, 60.0] {
        // The beaker turned clockwise lowers the side of its grains further across.
        let high = |heap: &Heap| {
            heap.grains
                .iter()
                .filter(|grain| (grain.at[0] - across) * turn < 0.0)
                .count()
        };
        let (before, after) = (high(&level), high(&tipped(turn)));
        assert!(
            3 * after < 2 * before,
            "{after} grains of {before} stay on the high side of the beaker turned by {turn}"
        );
    }
}

#[test]
fn a_scene_continuing_a_mass_starts_with_its_grains_where_they_lie() {
    let first = scene(2.0, vec![beaker(), sand(60)], &[])
        .expect("The scene builds.")
        .output;
    let (registry, theme) = (registry(), theme());
    let next = SceneBuilder::new(
        "more",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&first)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert_eq!(first.exit_state().diff(next.entry_state(), 0.01), []);
    let (before, after) = (
        first.exit_state().instances["sand"].heap.clone(),
        next.exit_state().instances["sand"].heap.clone(),
    );
    assert!(
        before
            .expect("The first scene ends with a heap.")
            .close(&after.expect("The next one too."), 0.2 * RADIUS),
        "the grains move in the continued scene"
    );
}

#[test]
fn grains_added_above_a_beaker_fall_into_it() {
    let built = scene(
        3.0,
        vec![beaker(), sand(20)],
        &[(
            "add-grains",
            &["sand"],
            0.5,
            0.5,
            Params::new().with("count", 40.0).with("at", [200.0, 80.0]),
        )],
    )
    .expect("The scene builds.");
    let heap = exit_heap(&built, "sand");
    assert_eq!(heap.grains.len(), 60);
    assert!(nearest(&heap) > 0.95);
    // The mouth of the beaker lies 50 units of the mass above its foot, at 20 down the grain.
    assert!(
        heap.grains
            .iter()
            .all(|grain| grain.resting && grain.at[1] > -30.0),
        "a grain ends outside the beaker or moving"
    );
    assert!(
        opacity(&built, "sand--grain-59", 0.4) < 1e-9
            && (opacity(&built, "sand--grain-59", 0.6) - 1.0).abs() < 1e-9,
        "an added grain shows before it is added"
    );
}

#[test]
fn a_fine_powder_is_drawn_as_one_surface_whose_area_holds_while_its_beaker_tips() {
    let built = scene(
        3.0,
        vec![beaker(), dust(400)],
        &[
            (
                "tween",
                &["beaker"],
                0.5,
                1.5,
                Params::new().with("rotate", 40.0),
            ),
            (
                "tween",
                &["beaker"],
                1.5,
                2.5,
                Params::new().with("rotate", -40.0),
            ),
        ],
    )
    .expect("The scene builds.");
    let areas = powder_areas(&built, "dust");
    assert!(areas.len() > 2, "the powder keeps still");
    let first = areas[0].1;
    let grains = 400.0 * core::f64::consts::PI * DUST_RADIUS * DUST_RADIUS;
    assert!(
        first > grains,
        "the powder covers {first}, less than its {grains} of grains"
    );
    for (time, area) in &areas {
        assert!(
            (area / first - 1.0).abs() < 0.02,
            "the powder covers {area} at {time}, {first} at the start"
        );
    }
    let drawing = built.output.render(&svgoat::RenderCtx::default());
    assert!(
        !drawing.as_str().contains("dust--grain-0\""),
        "a grain of the powder is drawn alone"
    );
    let heap = exit_heap(&built, "dust");
    let outline = last_outline(&built, "dust");
    let surface = outline
        .iter()
        .map(|corner| corner.y)
        .fold(f64::MAX, f64::min);
    let highest = heap
        .grains
        .iter()
        .map(|grain| grain.at[1] - grain.size * DUST_RADIUS)
        .fold(f64::MAX, f64::min);
    assert!(
        (surface - highest).abs() < 2.0 * DUST_RADIUS,
        "the surface lies at {surface}, the highest grain reaches {highest}"
    );
    let (left, right) = outline
        .iter()
        .fold((f64::MAX, f64::MIN), |(left, right), corner| {
            (left.min(corner.x), right.max(corner.x))
        });
    let (outermost_left, outermost_right) =
        heap.grains
            .iter()
            .fold((f64::MAX, f64::MIN), |(low, high), grain| {
                let reach = grain.size * DUST_RADIUS;
                (low.min(grain.at[0] - reach), high.max(grain.at[0] + reach))
            });
    assert!(
        left <= outermost_left + 0.05 && right >= outermost_right - 0.05,
        "the powder spans {left} to {right}, its grains {outermost_left} to {outermost_right}"
    );
}

#[test]
fn a_powder_in_a_tipped_beaker_reaches_as_high_as_its_highest_grain() {
    let built = scene(
        2.5,
        vec![beaker(), dust(400)],
        &[(
            "tween",
            &["beaker"],
            0.5,
            1.0,
            Params::new().with("rotate", 40.0),
        )],
    )
    .expect("The scene builds.");
    // How high a point of the turned beaker lies in the scene, upwards negative.
    let (sine, cosine) = 40.0_f64.to_radians().sin_cos();
    let down = |x: f64, y: f64| x * sine + y * cosine;
    let outline = last_outline(&built, "dust");
    // The outline runs along the surface and back along the bottom, so corner `index` and
    // corner `len - 1 - index` bound one column, which holds powder where they part.
    let surface = (0..outline.len() / 2)
        .map(|index| (outline[index], outline[outline.len() - 1 - index]))
        .filter(|(top, bottom)| (top.x - bottom.x).hypot(top.y - bottom.y) > 1e-6)
        .map(|(top, _)| down(top.x, top.y))
        .fold(f64::MAX, f64::min);
    let highest = exit_heap(&built, "dust")
        .grains
        .iter()
        .map(|grain| down(grain.at[0], grain.at[1]) - grain.size * DUST_RADIUS)
        .fold(f64::MAX, f64::min);
    assert!(
        (surface - highest).abs() < 2.0 * DUST_RADIUS,
        "the surface lies at {surface}, the highest grain reaches {highest}"
    );
}

#[test]
fn grains_of_powder_falling_into_a_beaker_are_drawn_alone_until_they_join_its_surface() {
    let built = scene(
        3.0,
        vec![beaker(), dust(200)],
        &[(
            "add-grains",
            &["dust"],
            0.5,
            0.5,
            Params::new().with("count", 100.0).with("at", [200.0, 80.0]),
        )],
    )
    .expect("The scene builds.");
    assert_eq!(exit_heap(&built, "dust").grains.len(), 300);
    let areas = powder_areas(&built, "dust");
    let (start, end) = (areas[0].1, areas[areas.len() - 1].1);
    assert!(
        (end / start - 1.5).abs() < 0.05,
        "the powder grows from {start} to {end} taking in half as many grains again"
    );
    let drawing = built.output.render(&svgoat::RenderCtx::default());
    assert!(
        drawing.as_str().contains("dust--grain-250\""),
        "a falling grain is not drawn"
    );
    let shown = |time| opacity(&built, "dust--grain-250", time);
    assert!(
        shown(0.4) < 1e-9 && (shown(0.6) - 1.0).abs() < 1e-9 && shown(3.0) < 1e-9,
        "a falling grain shows {}, {} and {} before it falls, as it falls and in the powder",
        shown(0.4),
        shown(0.6),
        shown(3.0)
    );
}

/// Lowest and highest corner of the outline track `id` of `built` at `time`, downwards positive.
fn reach_at(built: &Built<StandardScene>, id: &str, time: f64) -> (f64, f64) {
    built.output.timeline().tracks[id]
        .outline_at(time)
        .expect("The track has an outline.")
        .iter()
        .fold((f64::MIN, f64::MAX), |(low, high), corner| {
            (low.max(corner.y), high.min(corner.y))
        })
}

#[test]
fn a_grain_falling_inside_a_beaker_over_a_powder_leaves_its_surface_where_it_lies() {
    let built = scene(
        2.0,
        vec![beaker(), dust(200)],
        &[(
            "add-grains",
            &["dust"],
            1.0,
            1.0,
            Params::new().with("count", 1.0).with("at", [200.0, 200.0]),
        )],
    )
    .expect("The scene builds.");
    let (_, rested) = reach_at(&built, "dust--powder", 0.95);
    for sixtieth in 60..=120 {
        let time = f64::from(sixtieth) / 60.0;
        let (_, surface) = reach_at(&built, "dust--powder", time);
        assert!(
            rested - surface < 4.0 * DUST_RADIUS,
            "the surface rises from {rested} to {surface} at {time}"
        );
    }
    assert!(
        (opacity(&built, "dust--grain-200", 1.05) - 1.0).abs() < 1e-9,
        "the falling grain is not drawn alone"
    );
}

#[test]
fn a_powder_its_beaker_drops_away_from_is_drawn_where_it_flies() {
    let built = scene(
        1.5,
        vec![beaker_at([200.0, 240.0]), dust(200)],
        &[(
            "tween",
            &["beaker"],
            1.0,
            1.05,
            Params::new()
                .with("translate", [0.0, 40.0])
                .with("easing", "bezier(0.37,0,0.63,1)"),
        )],
    )
    .expect("The scene builds.");
    let (floor, _) = reach_at(&built, "dust--powder", 0.95);
    let (bottom, _) = reach_at(&built, "dust--powder-flying", 1.04);
    assert!(
        bottom < floor - 5.0,
        "the powder thrown clear of the floor at {floor} is drawn down to {bottom}"
    );
    let lying = powder_areas(&built, "dust")[0].1;
    let (corners, flown) = (
        built.output.timeline().tracks["dust--powder"]
            .outline_at(1.04)
            .expect("The powder has an outline."),
        built.output.timeline().tracks["dust--powder-flying"]
            .outline_at(1.04)
            .expect("The flying powder has an outline."),
    );
    assert!(
        enclosed(&flown) > 0.9 * lying && enclosed(&corners) < 0.1 * lying,
        "{} of {lying} flies and {} lies",
        enclosed(&flown),
        enclosed(&corners)
    );
}

/// The error building a scene of the beaker and `instances` playing `steps` fails with.
fn failure(
    instances: Vec<InstanceSpec>,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> BuildError {
    let mut all = vec![beaker()];
    all.extend(instances);
    match scene(1.0, all, steps) {
        Ok(_) => panic!("The scene builds."),
        Err(error) => error,
    }
}

#[test]
fn a_mass_is_refused_when_a_step_or_its_pose_moves_it() {
    for (instance, steps) in [
        (
            sand(10),
            vec![("release", &["sand"][..], 0.0, 0.0, Params::new())],
        ),
        (
            sand(10),
            vec![(
                "tween",
                &["sand"][..],
                0.0,
                0.5,
                Params::new().with("translate", [10.0, 0.0]),
            )],
        ),
        (
            sand(10).pose(PartState {
                rotate: 10.0,
                ..PartState::default()
            }),
            vec![],
        ),
    ] {
        let moved = failure(vec![instance], &steps);
        assert!(
            matches!(
                moved,
                BuildError::Mechanics {
                    error: MechanicsError::MovedGrains,
                    ..
                }
            ),
            "{moved:?}"
        );
    }
}

#[test]
fn a_mass_is_refused_when_overfull_miscounted_without_grain_or_in_an_unmodelled_container() {
    let grainless = failure(
        vec![
            InstanceSpec::new("specks", "speck", [0.0, 0.0])
                .grains(Grains::new(10))
                .inside("beaker")
                .mechanics(Mechanics::default()),
        ],
        &[],
    );
    assert!(
        matches!(
            grainless,
            BuildError::Mechanics {
                error: MechanicsError::Grainless,
                ..
            }
        ),
        "{grainless:?}"
    );
    let overfull = failure(vec![sand(5000)], &[]);
    assert!(
        matches!(
            overfull,
            BuildError::Mechanics {
                error: MechanicsError::Overfull(5000),
                ..
            }
        ),
        "{overfull:?}"
    );
    let miscounted = failure(vec![sand(10).heap(Heap::default())], &[]);
    assert!(
        matches!(
            miscounted,
            BuildError::Mechanics {
                error: MechanicsError::HeapCount(0, 10),
                ..
            }
        ),
        "{miscounted:?}"
    );
    let unmodelled = {
        let (registry, theme) = (registry(), theme());
        SceneBuilder::new(
            "grains",
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
        .instance_spec(
            InstanceSpec::new("beaker", "beaker", [200.0, 280.0]).slot("liquid", "paper"),
        )
        .instance_spec(sand(10))
        .build()
        .expect_err("The scene fails.")
    };
    assert!(
        matches!(
            unmodelled,
            BuildError::Mechanics {
                error: MechanicsError::UnmodelledContainer,
                ..
            }
        ),
        "{unmodelled:?}"
    );
}

#[test]
fn a_mass_is_refused_when_attached_unscaled_or_out_of_range() {
    let refusal = |mass: InstanceSpec| match failure(vec![mass], &[]) {
        BuildError::Mechanics { error, .. } => error,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        refusal(
            InstanceSpec::new("sand", "grain", [0.0, 0.0])
                .grains(Grains::new(10))
                .attach("beaker", "mouth")
                .mechanics(Mechanics::default())
        ),
        MechanicsError::Mounted
    );
    assert_eq!(
        refusal(sand(10).mechanics(Mechanics::default().friction(-1.0))),
        MechanicsError::OutOfRange("friction")
    );
    assert_eq!(
        refusal(sand(10).scale(0.0)),
        MechanicsError::OutOfRange("scale")
    );
    assert_eq!(
        refusal(sand(1).heap(Heap {
            grains: vec![GrainState {
                size: 0.0,
                ..GrainState::default()
            }],
        })),
        MechanicsError::OutOfRange("size")
    );
}

#[test]
fn grains_still_falling_when_the_scene_ends_warn_that_they_settle() {
    let built = scene(
        1.0,
        vec![beaker(), sand(20)],
        &[(
            "add-grains",
            &["sand"],
            0.9,
            0.9,
            Params::new().with("count", 40.0).with("at", [200.0, 80.0]),
        )],
    )
    .expect("The scene builds.");
    assert!(
        built
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::Settling
                && diagnostic.location.instance.as_deref() == Some("sand")),
        "warnings {:?}",
        built.diagnostics
    );
}

#[test]
fn grains_ride_a_container_moved_gently() {
    let heap = |steps: &[(&str, &[&str], f64, f64, Params)]| {
        exit_heap(
            &scene(3.5, vec![beaker_at([180.0, 280.0]), sand(60)], steps)
                .expect("The scene builds."),
            "sand",
        )
    };
    let (still, moved) = (
        heap(&[]),
        heap(&[(
            "tween",
            &["beaker"],
            1.0,
            3.0,
            Params::new().with("translate", [40.0, 0.0]),
        )]),
    );
    assert!(
        still.close(&moved, 0.2 * RADIUS),
        "the grains shift in the beaker moved gently"
    );
}

#[test]
fn a_container_jolted_past_a_tenth_of_the_gravity_of_its_own_grains_wakes_them() {
    let built = scene(
        1.25,
        vec![
            beaker(),
            sand(30),
            InstanceSpec::new("tray", "tray", [200.0, 100.0]).mechanics(Mechanics::default()),
            InstanceSpec::new("lead", "grain", [0.0, 0.0])
                .grains(Grains::new(30))
                .inside("tray")
                .mechanics(Mechanics::default().gravity(40000.0)),
        ],
        &[(
            "tween",
            &["beaker"],
            1.0,
            1.2,
            Params::new().with("translate", [0.0, -5.0]),
        )],
    )
    .expect("The scene builds.");
    assert!(
        !exit_heap(&built, "sand")
            .grains
            .iter()
            .all(|grain| grain.resting),
        "the jolt leaves the grains asleep"
    );
}

#[test]
fn a_scene_continuing_a_falling_container_keeps_its_grains_falling_with_it() {
    let first = scene(
        0.4,
        vec![beaker(), sand(30)],
        &[("release", &["beaker"], 0.3, 0.3, Params::new())],
    )
    .expect("The scene builds.")
    .output;
    let (registry, theme) = (registry(), theme());
    let next = SceneBuilder::new(
        "more",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs_f64(0.1),
        &registry,
        &theme,
    )
    .continues(&first)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert!(
        exit_heap_of(&first, "sand").close(&exit_heap_of(&next, "sand"), 0.2 * RADIUS),
        "the grains shift in the falling beaker as the next scene starts"
    );
}

#[test]
fn powder_spilled_over_the_mouth_leaves_the_surface_and_is_drawn_alone() {
    let built = scene(
        2.0,
        vec![beaker(), dust(400)],
        &[(
            "tween",
            &["beaker"],
            0.5,
            1.5,
            Params::new().with("rotate", 120.0),
        )],
    )
    .expect("The scene builds.");
    let areas = powder_areas(&built, "dust");
    let (start, end) = (areas[0].1, areas[areas.len() - 1].1);
    assert!(
        end < 0.9 * start,
        "the powder covers {end} of {start} after spilling"
    );
    let heap = exit_heap(&built, "dust");
    let spilled: Vec<[f64; 2]> = (0..400)
        .filter(|grain| {
            let id = format!("dust--grain-{grain}");
            built.output.timeline().tracks.contains_key(&id)
                && opacity(&built, &id, 0.0) < 1e-9
                && (opacity(&built, &id, 2.0) - 1.0).abs() < 1e-9
        })
        .map(|grain| heap.grains[grain].at)
        .collect();
    assert!(!spilled.is_empty(), "no spilled grain is drawn alone");
    // Below its mouth, 30 up the grain, the inside of the beaker and its walls span -2 to 39
    // across and reach 22 down.
    for at in spilled {
        assert!(
            !(at[0] > -2.0 && at[0] < 39.0 && at[1] > -30.0 && at[1] < 22.0),
            "a spilled grain lies in the beaker at {at:?}"
        );
    }
}

#[test]
fn two_masses_in_one_beaker_start_and_end_apart() {
    let built = scene(
        2.0,
        vec![
            beaker(),
            sand(40),
            InstanceSpec::new("grit", "grain", [0.0, 0.0])
                .grains(Grains::new(40))
                .inside("beaker")
                .mechanics(Mechanics::default()),
        ],
        &[],
    )
    .expect("The scene builds.");
    for state in [built.output.entry_state(), built.output.exit_state()] {
        let heap_of = |id: &str| {
            state.instances[id]
                .heap
                .clone()
                .expect("The mass has a heap.")
        };
        let mut both = heap_of("sand");
        both.grains.extend(heap_of("grit").grains);
        assert!(nearest(&both) > 0.9, "two grains overlap");
    }
}

#[test]
fn a_powder_painted_by_a_gradient_keeps_it() {
    let built = scene(
        1.0,
        vec![
            beaker(),
            InstanceSpec::new("sheen", "sheen", [0.0, 0.0])
                .grains(Grains::new(100))
                .inside("beaker")
                .mechanics(Mechanics::default()),
        ],
        &[],
    )
    .expect("The scene builds.");
    let drawing = built.output.render(&svgoat::RenderCtx::default());
    let drawn = drawing.as_str();
    let powder = drawn
        .split("<path")
        .find(|element| element.contains("sheen--powder"))
        .expect("The powder is drawn.");
    let paint = powder
        .split("url(#")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .expect("The powder is painted by a gradient.");
    assert!(
        drawn.contains(&format!("id=\"{paint}\"")),
        "the powder is painted by {paint}, which the drawing lacks"
    );
}

#[test]
fn grains_added_as_the_scene_starts_lie_in_its_entry_state() {
    let built = scene(
        1.0,
        vec![beaker(), sand(10)],
        &[(
            "add-grains",
            &["sand"],
            0.0,
            0.0,
            Params::new().with("count", 20.0).with("at", [200.0, 150.0]),
        )],
    )
    .expect("The scene builds.");
    let entry = built.output.entry_state().instances["sand"]
        .heap
        .clone()
        .expect("The mass starts with a heap.");
    assert_eq!(entry.grains.len(), 30);
}

#[test]
fn heaps_whose_grains_differ_in_size_are_apart() {
    let heap = |size| Heap {
        grains: vec![GrainState {
            size,
            ..GrainState::default()
        }],
    };
    assert!(!heap(1.0).close(&heap(1.1), 0.5));
}

#[test]
fn a_join_to_a_scene_starting_with_other_grains_reports_them() {
    let settled = scene(2.0, vec![beaker(), sand(60)], &[])
        .expect("The scene builds.")
        .output;
    let starting = |count| {
        scene(1.0, vec![beaker(), sand(count)], &[])
            .expect("The scene builds.")
            .output
    };
    let differences = |next: &StandardScene| -> Vec<(String, String)> {
        settled
            .exit_state()
            .diff(next.entry_state(), 0.01)
            .into_iter()
            .filter(|difference| difference.kind == DifferenceKind::Grains)
            .map(|difference| (difference.instance, difference.detail))
            .collect()
    };
    assert_eq!(
        differences(&starting(50)),
        [("sand".to_owned(), "60 grains → 50 grains".to_owned())]
    );
    assert_eq!(
        differences(&starting(60)),
        [(
            "sand".to_owned(),
            "grains lie or move differently".to_owned()
        )]
    );
}

#[test]
fn grains_added_into_a_container_that_moved_there_lie_in_it() {
    let built = scene(
        3.0,
        vec![beaker_at([100.0, 280.0]), sand(20)],
        &[
            (
                "tween",
                &["beaker"],
                0.1,
                0.6,
                Params::new().with("translate", [100.0, 0.0]),
            ),
            (
                "add-grains",
                &["sand"],
                1.0,
                1.0,
                Params::new().with("count", 20.0).with("at", [200.0, 230.0]),
            ),
        ],
    )
    .expect("The scene builds.");
    let heap = exit_heap(&built, "sand");
    assert!(nearest(&heap) > 0.95);
    assert!(
        heap.grains
            .iter()
            .all(|grain| grain.resting && grain.at[1] > -30.0),
        "an added grain ends outside the beaker or moving"
    );
}

#[test]
fn a_powder_takes_the_paint_its_grain_states_on_its_root() {
    let built = scene(
        1.0,
        vec![
            beaker(),
            InstanceSpec::new("dust", "inked-dust", [0.0, 0.0])
                .grains(Grains::new(100))
                .inside("beaker")
                .mechanics(Mechanics::default()),
        ],
        &[],
    )
    .expect("The scene builds.");
    let drawing = built.output.render(&svgoat::RenderCtx::default());
    let powder = drawing
        .as_str()
        .split('<')
        .find(|tag| tag.starts_with("path") && tag.contains("dust--powder\""))
        .expect("The powder is drawn.");
    assert!(
        powder.contains("ink") && !powder.contains("paper"),
        "the powder is painted {powder}"
    );
}

#[test]
fn a_powder_takes_the_paint_of_its_grain_before_that_of_the_grain_root() {
    let built = scene(
        1.0,
        vec![
            beaker(),
            InstanceSpec::new("dust", "painted-dust", [0.0, 0.0])
                .grains(Grains::new(100))
                .inside("beaker")
                .mechanics(Mechanics::default()),
        ],
        &[],
    )
    .expect("The scene builds.");
    let drawing = built.output.render(&svgoat::RenderCtx::default());
    let powder = drawing
        .as_str()
        .split('<')
        .find(|tag| tag.starts_with("path") && tag.contains("dust--powder\""))
        .expect("The powder is drawn.");
    assert!(
        powder.contains("ink") && !powder.contains("paper"),
        "the powder is painted {powder}"
    );
}

#[test]
fn a_scene_continuing_a_mass_fed_grains_starts_with_all_of_them_and_their_friction() {
    let rough = || Mechanics::default().friction(0.9);
    let first = scene(
        2.0,
        vec![beaker(), sand(20).mechanics(rough())],
        &[(
            "add-grains",
            &["sand"],
            0.5,
            0.5,
            Params::new().with("count", 40.0).with("at", [200.0, 80.0]),
        )],
    )
    .expect("The scene builds.")
    .output;
    let (registry, theme) = (registry(), theme());
    let tipped = |builder: SceneBuilder| {
        builder
            .step(
                "tween",
                &["beaker"],
                0.2,
                0.8,
                Params::new().with("rotate", 35.0),
            )
            .build()
            .expect("The tipped scene builds.")
            .output
    };
    let next = || {
        SceneBuilder::new(
            "more",
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
    };
    let continued = exit_heap_of(&tipped(next().continues(&first)), "sand");
    assert_eq!(continued.grains.len(), 60);
    let stated = |mechanics: Mechanics| {
        exit_heap_of(
            &tipped(
                next().instance_spec(beaker()).instance_spec(
                    sand(60)
                        .heap(exit_heap_of(&first, "sand"))
                        .mechanics(mechanics),
                ),
            ),
            "sand",
        )
    };
    assert!(
        continued.close(&stated(rough()), 0.05 * RADIUS),
        "the continued grains flow otherwise than grains stated with their friction"
    );
    assert!(
        !continued.close(&stated(Mechanics::default().friction(0.05)), 0.05 * RADIUS),
        "the continued grains flow as smooth ones"
    );
}

#[test]
fn add_grains_without_one_mass_a_whole_count_a_point_or_a_start_in_the_scene_fails_the_build() {
    let added = |targets: &'static [&'static str], start: f64, params: Params| {
        failure(
            vec![sand(10)],
            &[("add-grains", targets, start, start, params)],
        )
    };
    let fine = || Params::new().with("count", 5.0).with("at", [200.0, 80.0]);
    let refusals = [
        (added(&["beaker"], 0.5, fine()), "`beaker` states no grains"),
        (
            added(&["sand"], 0.5, fine().with("count", 0.0)),
            "`count` needs a whole number of grains, at least 1",
        ),
        (
            added(&["sand"], 0.5, fine().with("count", 2.5)),
            "`count` needs a whole number of grains, at least 1",
        ),
        (
            added(&["sand"], 0.5, fine().with("count", "many")),
            "`count` needs a whole number of grains, at least 1",
        ),
        (
            added(&["sand"], 0.5, Params::new().with("count", 5.0)),
            "`at` needs the point of the scene the grains appear around",
        ),
        (
            added(&["sand"], 0.5, fine().with("at", [f64::NAN, 80.0])),
            "`at` needs the point of the scene the grains appear around",
        ),
        (added(&["sand"], 1.0, fine()), "it starts outside the scene"),
    ];
    assert!(
        matches!(
            added(&["sand"], -0.5, fine()),
            BuildError::InvalidSpan { .. }
        ),
        "a step starting before the scene is taken"
    );
    for (refused, expected) in refusals {
        match refused {
            BuildError::Animation {
                animation, message, ..
            } if animation == "add-grains" => assert_eq!(message, expected),
            other => panic!("the scene fails otherwise {other:?}"),
        }
    }
    assert!(
        matches!(
            added(&["sand", "sand"], 0.5, fine()),
            BuildError::TargetCount { .. }
        ),
        "two masses are taken"
    );
}

#[test]
fn a_body_breaking_between_keys_leaves_the_grains_moving_as_they_would() {
    let course = |steps: &[(&str, &[&str], f64, f64, Params)]| {
        let built = scene(
            1.0,
            vec![
                InstanceSpec::new("sand", "grain", [300.0, 20.0])
                    .grains(Grains::new(20))
                    .mechanics(Mechanics::default()),
                InstanceSpec::new("bead", "bead", [40.0, 40.0])
                    .mechanics(Mechanics::default().fracture(Fracture::new(1.0e5, 2.0))),
            ],
            steps,
        )
        .expect("The scene builds.");
        let track = &built.output.timeline().tracks["sand--grain-0"];
        (1..=20)
            .map(|tenth| {
                let time = f64::from(tenth) / 20.0;
                [Prop::TranslateX, Prop::TranslateY].map(|prop| {
                    track
                        .channels
                        .iter()
                        .find(|channel| channel.prop == prop)
                        .map_or(0.0, |channel| channel.value_at(time))
                })
            })
            .collect::<Vec<_>>()
    };
    let unbroken = course(&[]);
    let broken = course(&[(
        "fragment",
        &["bead"],
        0.503,
        0.503,
        Params::new().with("energy", 1.0e7),
    )]);
    for (time, (one, other)) in unbroken.iter().zip(&broken).enumerate() {
        assert!(
            (one[0] - other[0]).abs() < 0.2 && (one[1] - other[1]).abs() < 0.2,
            "at key {time} the grain lies at {other:?}, not {one:?}"
        );
    }
}

#[test]
fn a_mass_stating_a_fracture_is_refused() {
    let fractured = sand(10).mechanics(Mechanics::default().fracture(Fracture::new(1.0e5, 2.0)));
    for steps in [
        Vec::new(),
        vec![(
            "fragment",
            &["sand"][..],
            0.5,
            0.5,
            Params::new().with("energy", 1.0e7),
        )],
    ] {
        let refused = failure(vec![fractured.clone()], &steps);
        if steps.is_empty() {
            assert!(
                matches!(
                    refused,
                    BuildError::Mechanics {
                        error: MechanicsError::FracturedGrains,
                        ..
                    }
                ),
                "{refused:?}"
            );
        } else {
            assert!(
                matches!(
                    refused,
                    BuildError::Animation { ref animation, ref message, .. }
                        if animation == "fragment" && message.contains("rigid body")
                ),
                "{refused:?}"
            );
        }
    }
}

#[test]
fn a_resting_loose_grain_a_slow_container_sweeps_in_stays_where_it_lay() {
    let pile = InstanceSpec::new("pile", "grain", [200.0, 175.0])
        .grains(Grains::new(1))
        .heap(Heap {
            grains: vec![GrainState {
                at: [20.0, 20.0],
                resting: true,
                ..GrainState::default()
            }],
        })
        .mechanics(Mechanics {
            gravity: 0.0,
            ..Mechanics::default()
        });
    let built = scene(
        9.0,
        vec![beaker(), pile],
        &[(
            "tween",
            &["beaker"],
            0.5,
            8.5,
            Params::new().with("translate", [0.0, -4.0]),
        )],
    )
    .expect("The scene builds.");
    let at = exit_heap(&built, "pile").grains[0].at;
    assert!(
        (at[0] - 20.0).abs() < 2.0 && (at[1] - 20.0).abs() < 2.0,
        "the grain ends at {at:?}"
    );
}

#[test]
fn two_grains_stated_on_one_place_part() {
    let twin = GrainState {
        at: [20.0, 20.0],
        ..GrainState::default()
    };
    let built = scene(
        2.0,
        vec![
            beaker(),
            sand(2).heap(Heap {
                grains: vec![twin, twin],
            }),
        ],
        &[],
    )
    .expect("The scene builds.");
    assert!(nearest(&exit_heap(&built, "sand")) > 0.95);
}

#[test]
fn a_heap_stating_a_place_or_velocity_that_is_no_number_is_refused() {
    for (grain, name) in [
        (
            GrainState {
                at: [f64::NAN, 20.0],
                ..GrainState::default()
            },
            "at",
        ),
        (
            GrainState {
                velocity: [0.0, f64::INFINITY],
                ..GrainState::default()
            },
            "velocity",
        ),
    ] {
        assert_eq!(
            match failure(
                vec![sand(1).heap(Heap {
                    grains: vec![grain]
                })],
                &[]
            ) {
                BuildError::Mechanics { error, .. } => error,
                other => panic!("{other:?}"),
            },
            MechanicsError::OutOfRange(name)
        );
    }
}

#[test]
fn grains_packed_around_a_body_in_their_container_stay_in_it() {
    let built = scene(
        2.5,
        vec![
            beaker(),
            sand(100),
            InstanceSpec::new("bead", "bead", [200.0, 250.0]).mechanics(Mechanics {
                density: 8.0,
                ..Mechanics::default()
            }),
        ],
        &[("release", &["bead"], 0.0, 0.0, Params::new())],
    )
    .expect("The scene builds.");
    let lowest = exit_heap(&built, "sand")
        .grains
        .iter()
        .map(|grain| grain.at[1])
        .fold(f64::MIN, f64::max);
    assert!(lowest < 40.0, "a grain ends at {lowest}, out of the beaker");
}

#[test]
fn a_heavy_rod_dropped_into_grains_settles_alike_from_nearby_starts() {
    let turns: Vec<f64> = [0.0, 0.001, 0.01, -0.01]
        .into_iter()
        .map(|shift| {
            let built = scene(
                3.0,
                vec![
                    beaker(),
                    sand(100),
                    InstanceSpec::new("rod", "rod", [200.0 + shift, 180.0]).mechanics(Mechanics {
                        density: 8.0,
                        ..Mechanics::default()
                    }),
                ],
                &[("release", &["rod"], 0.0, 0.0, Params::new())],
            )
            .expect("The scene builds.");
            built.output.exit_state().instances["rod"].rotate
        })
        .collect();
    let spread = turns.iter().fold(f64::MIN, |most, &turn| most.max(turn))
        - turns.iter().fold(f64::MAX, |least, &turn| least.min(turn));
    assert!(spread < 1.0, "the rod ends turned {turns:?}");
}
