//! Bodies that break under a blow, through a chip struck by a falling disc, broken on cue by a
//! `fragment` step, a jar whose lid breaks off, and grit too small to halve ground into a mass of
//! grains.

use core::f64::consts::PI;
use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::state::DifferenceKind;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{
    BuildError, Built, Fracture, GrainState, Grains, InstanceSpec, Mechanics, MechanicsError,
    Params, Rect, Registry, RenderCtx, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
};

/// Energy one scene unit of crack takes in every breaking body here.
const TOUGHNESS: f64 = 1.0e5;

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

fn parsed(drawing: &str) -> SvgAsset {
    SvgAsset::parse(drawing).expect("The drawing parses.")
}

/// The assets of every scene here.
fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset(
        "disc",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="12" fill="role:ink"/></svg>"#,
        ),
    );
    registry.register_asset(
        "slab",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 20">
<circle id="anchor-origin" cx="100" cy="10" r="1"/><rect x="0" y="4" width="200" height="12" fill="role:ink"/></svg>"#,
        ),
    );
    registry.register_asset(
        "chip",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 6">
<circle id="anchor-origin" cx="20" cy="3" r="1"/><rect x="0" y="0" width="40" height="6" fill="role:ink"/></svg>"#,
        ),
    );
    registry.register_asset(
        "jar",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="40" r="1"/><rect x="4" y="12" width="32" height="28" fill="role:ink"/>
<g id="part-lid"><rect x="2" y="4" width="36" height="8" fill="role:ink"/></g></svg>"#,
        ),
    );
    registry.register_asset(
        "tile",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 6">
<circle id="anchor-origin" cx="20" cy="3" r="1"/><g id="state-plain"><rect x="0" y="0" width="40" height="6" fill="role:ink"/></g>
<g id="state-marked"><rect x="0" y="0" width="40" height="6" fill="role:paper"/></g></svg>"#,
        ),
    );
    registry.register_asset(
        "tagged",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 6">
<circle id="anchor-origin" cx="20" cy="3" r="1"/><rect x="0" y="0" width="40" height="6" fill="role:ink"/>
<g id="part-label"><rect x="16" y="1" width="8" height="4" fill="role:paper"/></g></svg>"#,
        ),
    );
    registry.register_asset(
        "dome",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="40" r="1"/><g id="part-glass"><path id="inside" d="M4 6H12V36H4Z"/>
<rect x="2" y="4" width="36" height="34" fill="role:ink"/></g></svg>"#,
        ),
    );
    registry.register_asset(
        "pot",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 44 40">
<circle id="anchor-origin" cx="20" cy="40" r="1"/><defs><path id="inside" d="M6 -100H34V38H6Z"/></defs>
<path d="M4 12H6V38H34V12H36V40H4Z" fill="role:ink"/><g id="part-handle"><rect x="36" y="20" width="6" height="12" fill="role:ink"/></g></svg>"#,
        ),
    );
    registry.register_asset(
        "grit",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 6 5">
<circle id="anchor-origin" cx="3" cy="2.5" r="1"/><rect x="0" y="0" width="6" height="5" fill="role:ink"/></svg>"#,
        ),
    );
    for (name, fill, stroke) in [
        ("haloed-grit", "role:ink", "role:paper"),
        ("inked-grit", "role:ink", "role:ink"),
        ("outlined-grit", "none", "role:ink"),
    ] {
        registry.register_asset(
            name,
            parsed(&format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-1 -1 8 7">
<circle id="anchor-origin" cx="3" cy="2.5" r="1"/><rect x="0" y="0" width="6" height="5" fill="{fill}" stroke="{stroke}" stroke-width="1" paint-order="stroke fill"/></svg>"#
            )),
        );
    }
    registry.register_asset(
        "haloed-speck",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-6 -6 18 18">
<circle id="anchor-origin" cx="3" cy="3" r="1"/><rect x="0" y="0" width="6" height="6" fill="role:ink" stroke="role:paper" stroke-width="12" paint-order="stroke fill"/></svg>"#,
        ),
    );
    registry.register_asset(
        "grain",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4">
<circle id="anchor-origin" cx="2" cy="2" r="1"/><circle cx="2" cy="2" r="1" fill="role:ink"/></svg>"#,
        ),
    );
    registry
}

/// The chip breaking under `fracture` lying on a slab, with `extra` instances and `steps`.
fn scene(
    fracture: Option<Fracture>,
    extra: Vec<InstanceSpec>,
    steps: &[(&str, &[&str], f64, Params)],
) -> Result<Built<StandardScene>, BuildError> {
    let registry = registry();
    let theme = theme();
    let chip = fracture.map_or_else(Mechanics::default, |fracture| {
        Mechanics::default().fracture(fracture)
    });
    let mut builder = SceneBuilder::new(
        "blow",
        Rect::new(0.0, 0.0, 240.0, 600.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("slab", "slab", [120.0, 580.0]).mechanics(Mechanics::default()),
    )
    .instance_spec(InstanceSpec::new("chip", "chip", [120.0, 571.0]).mechanics(chip));
    for spec in extra {
        builder = builder.instance_spec(spec);
    }
    for (animation, targets, start, params) in steps {
        builder = builder.step(*animation, targets, *start, *start, params.clone());
    }
    builder.build()
}

/// A disc of `density` dropped on the chip from `height` units above it.
fn dropped(density: f64, height: f64) -> Result<Built<StandardScene>, BuildError> {
    scene(
        Some(Fracture::new(TOUGHNESS, 2.0)),
        vec![
            InstanceSpec::new("disc", "disc", [120.0, 556.0 - height])
                .mechanics(Mechanics::default().density(density)),
        ],
        &[
            ("release", &["chip"], 0.0, Params::new()),
            ("release", &["disc"], 0.0, Params::new()),
        ],
    )
}

fn area(outline: &[[f64; 2]]) -> f64 {
    (0..outline.len())
        .map(|index| {
            let [ax, ay] = outline[index];
            let [bx, by] = outline[(index + 1) % outline.len()];
            ax * by - bx * ay
        })
        .sum::<f64>()
        .abs()
        / 2.0
}

/// Ids and outlines of the pieces of the chip the scene ends with.
fn pieces(built: &Built<StandardScene>) -> BTreeMap<String, Vec<[f64; 2]>> {
    built
        .output
        .exit_state()
        .instances
        .iter()
        .filter_map(|(id, state)| Some((id.clone(), state.piece.clone()?)))
        .collect()
}

#[test]
fn a_heavy_blow_breaks_the_chip_into_pieces_that_paint_all_of_it() {
    let built = dropped(50.0, 300.0).expect("The scene of the blow builds.");
    let exit = built.output.exit_state();
    assert!(!exit.instances.contains_key("chip"));
    let pieces = pieces(&built);
    assert!(pieces.len() > 1, "{pieces:?}");
    assert!(
        pieces.keys().all(|id| id.starts_with("chip-")),
        "{pieces:?}"
    );
    let painted: f64 = pieces.values().map(|outline| area(outline)).sum();
    assert!((painted - 240.0).abs() <= 2.4, "{painted}");
    let mut resting = 0;
    for id in pieces.keys() {
        let piece = &exit.instances[id];
        assert_eq!(piece.asset, "chip");
        let (left, right) = (piece.bounds.x, piece.bounds.x + piece.bounds.width);
        if left >= 220.0 || right <= 20.0 {
            continue;
        }
        let bottom = piece.bounds.y + piece.bounds.height;
        assert!(
            (500.0..586.0).contains(&bottom),
            "{id} ends over the slab with its bottom at {bottom}, the slab's lying at 586"
        );
        resting += 1;
    }
    assert!(resting * 2 > pieces.len(), "{resting} of {pieces:?}");
    let svg = built.output.render(&RenderCtx::default()).into_string();
    for id in pieces.keys() {
        assert!(svg.contains(&format!("{id}--piece)")), "{id}");
    }
}

#[test]
fn a_light_blow_leaves_the_chip_whole() {
    let built = dropped(0.01, 10.0).expect("The scene of the blow builds.");
    assert!(built.output.exit_state().instances.contains_key("chip"));
    assert!(pieces(&built).is_empty());
}

#[test]
fn two_builds_break_alike() {
    let first = dropped(50.0, 300.0).expect("The first build holds.");
    let second = dropped(50.0, 300.0).expect("The second build holds.");
    assert_eq!(pieces(&first), pieces(&second));
    assert_eq!(
        first.output.render(&RenderCtx::default()).into_string(),
        second.output.render(&RenderCtx::default()).into_string()
    );
}

#[test]
fn a_continuing_scene_starts_with_the_pieces() {
    let first = dropped(50.0, 300.0).expect("The scene of the blow builds.");
    let registry = registry();
    let theme = theme();
    let next = SceneBuilder::new(
        "after",
        Rect::new(0.0, 0.0, 240.0, 600.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&first.output)
    .build()
    .expect("The continuing scene builds.");
    assert_eq!(pieces(&next), pieces(&first));
}

#[test]
fn a_fragment_step_breaks_the_chip_where_it_says() {
    let params = Params::new().with("energy", 1.0e7).with("at", [5.0, 3.0]);
    let built = scene(
        Some(Fracture::new(TOUGHNESS, 2.0)),
        Vec::new(),
        &[("fragment", &["chip"], 0.5, params)],
    )
    .expect("The scene of the fragment builds.");
    let pieces = pieces(&built);
    assert!(pieces.len() > 1, "{pieces:?}");
    let painted: f64 = pieces.values().map(|outline| area(outline)).sum();
    assert!((painted - 240.0).abs() <= 2.4, "{painted}");
    let smallest = pieces
        .values()
        .min_by(|first, second| area(first).total_cmp(&area(second)))
        .expect("Some piece is smallest.");
    let centre = smallest
        .iter()
        .fold([0.0, 0.0], |sum, [x, y]| [sum[0] + x, sum[1] + y]);
    let left = centre[0] / f64::from(u32::try_from(smallest.len()).expect("Few corners."));
    assert!(left < 20.0, "the smallest piece lies about {left}");
}

#[test]
fn a_fragment_step_too_weak_to_break_fails() {
    let built = scene(
        Some(Fracture::new(TOUGHNESS, 2.0)),
        Vec::new(),
        &[(
            "fragment",
            &["chip"],
            0.5,
            Params::new().with("energy", 1.0),
        )],
    );
    assert!(
        matches!(
&built, Err(BuildError::Animation { animation, .. }) if animation == "fragment"),
        "{built:?}"
    );
}

#[test]
fn a_fragment_step_on_what_states_no_fracture_fails() {
    let built = scene(
        None,
        Vec::new(),
        &[(
            "fragment",
            &["chip"],
            0.5,
            Params::new().with("energy", 1.0e7),
        )],
    );
    assert!(
        matches!(
&built, Err(BuildError::Animation { animation, .. }) if animation == "fragment"),
        "{built:?}"
    );
}

#[test]
fn a_piece_named_as_an_instance_fails() {
    let built = scene(
        Some(Fracture::new(TOUGHNESS, 2.0)),
        vec![InstanceSpec::new("chip-1", "disc", [20.0, 20.0])],
        &[(
            "fragment",
            &["chip"],
            0.5,
            Params::new().with("energy", 1.0e7),
        )],
    );
    assert!(
        matches!(
&built, Err(BuildError::PieceId { id, .. }) if id == "chip-1"),
        "{built:?}"
    );
}

#[test]
fn a_lid_breaks_off_its_jar_in_pieces() {
    let registry = registry();
    let theme = theme();
    let built = SceneBuilder::new(
        "lid",
        Rect::new(0.0, 0.0, 240.0, 600.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("slab", "slab", [120.0, 580.0]).mechanics(Mechanics::default()),
    )
    .instance_spec(
        InstanceSpec::new("jar", "jar", [120.0, 574.0])
            .mechanics(Mechanics::default().part_fracture("lid", Fracture::new(TOUGHNESS, 2.0)))
            .part_role("lid", "paper"),
    )
    .step(
        "fragment",
        &["jar"],
        0.2,
        0.2,
        Params::new().with("energy", 1.0e7).with("part", "lid"),
    )
    .build()
    .expect("The scene of the lid builds.");
    let exit = built.output.exit_state();
    assert!(exit.instances.contains_key("jar"));
    let pieces = pieces(&built);
    assert!(pieces.len() > 1, "{pieces:?}");
    assert!(
        pieces.keys().all(|id| id.starts_with("jar-lid-")),
        "{pieces:?}"
    );
    for id in pieces.keys() {
        assert_eq!(exit.instances[id].asset, "jar/lid");
        assert_eq!(exit.instances[id].role.as_deref(), Some("paper"), "{id}");
        assert!(exit.instances[id].part_roles.is_empty(), "{id}");
    }
    let painted: f64 = pieces.values().map(|outline| area(outline)).sum();
    assert!((painted - 288.0).abs() <= 2.9, "{painted}");
}

#[test]
fn a_breaking_body_on_a_hinge_fails() {
    let registry = registry();
    let theme = theme();
    let built = SceneBuilder::new(
        "hinged",
        Rect::new(0.0, 0.0, 240.0, 600.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("jar", "jar", [120.0, 574.0]).mechanics(
            Mechanics::default()
                .hinge("lid", svgoat::Hinge::new(2.0))
                .part_fracture("lid", Fracture::new(TOUGHNESS, 2.0)),
        ),
    )
    .build();
    assert!(
        matches!(
            &built,
            Err(BuildError::Mechanics {
                error: MechanicsError::PartFractureJointed(part),
                ..
            }) if part == "lid"
        ),
        "{built:?}"
    );
}

#[test]
fn a_piece_outline_that_is_not_convex_or_not_finite_fails() {
    let registry = registry();
    let theme = theme();
    for outline in [
        vec![
            [0.0, 0.0],
            [40.0, 0.0],
            [20.0, 3.0],
            [40.0, 6.0],
            [0.0, 6.0],
        ],
        vec![[0.0, 0.0], [40.0, 0.0], [40.0, f64::NAN], [0.0, 6.0]],
    ] {
        let mut chip = InstanceSpec::new("chip", "chip", [120.0, 571.0]);
        chip.piece = Some(outline);
        let built = SceneBuilder::new(
            "piece",
            Rect::new(0.0, 0.0, 240.0, 600.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
        .instance_spec(chip)
        .build();
        assert!(
            matches!(
    &built, Err(BuildError::InvalidPiece { instance, .. }) if instance == "chip"),
            "{built:?}"
        );
    }
}

#[test]
fn a_blow_struck_beside_the_chip_too_weak_to_crack_it_fails() {
    let params = Params::new().with("energy", 1.0).with("at", [100.0, 3.0]);
    let built = scene(
        Some(Fracture::new(TOUGHNESS, 2.0)),
        Vec::new(),
        &[("fragment", &["chip"], 0.5, params)],
    );
    assert!(
        matches!(&built, Err(BuildError::Animation { animation, .. }) if animation == "fragment"),
        "{built:?}"
    );
}

#[test]
fn a_lid_released_after_it_broke_fails() {
    let registry = registry();
    let theme = theme();
    let built = SceneBuilder::new(
        "lid",
        Rect::new(0.0, 0.0, 240.0, 600.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("jar", "jar", [120.0, 574.0])
            .mechanics(Mechanics::default().part_fracture("lid", Fracture::new(TOUGHNESS, 2.0))),
    )
    .step(
        "fragment",
        &["jar"],
        0.2,
        0.2,
        Params::new().with("energy", 1.0e7).with("part", "lid"),
    )
    .step(
        "release",
        &["jar"],
        0.5,
        0.5,
        Params::new().with("part", "lid").with("as", "lid"),
    )
    .build();
    assert!(
        matches!(
            &built,
            Err(BuildError::Mechanics {
                error: MechanicsError::ReleasedBroken(part),
                ..
            }) if part == "lid"
        ),
        "{built:?}"
    );
}

#[test]
fn a_chip_broken_in_a_beaker_that_then_moves_stays_in_pieces_inside_it() {
    let mut registry = registry();
    registry.register_asset(
        "flake",
        parsed(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 6">
<circle id="anchor-origin" cx="8" cy="3" r="1"/><rect x="0" y="0" width="16" height="6" fill="role:ink"/></svg>"#,
        ),
    );
    let theme = theme();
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
            .mechanics(Mechanics::default()),
    )
    .instance_spec(
        InstanceSpec::new("flake", "flake", [200.0, 100.0])
            .mechanics(Mechanics::default().fracture(Fracture::new(TOUGHNESS, 2.0))),
    )
    .step("release", &["flake"], 0.0, 0.0, Params::new())
    .step(
        "fragment",
        &["flake"],
        1.0,
        1.0,
        Params::new().with("energy", 1.0e7),
    )
    .step(
        "move",
        &["beaker"],
        1.2,
        1.8,
        Params::new().with("by", [0.0, 150.0]),
    )
    .build()
    .expect("The scene of the beaker builds.");
    let exit = built.output.exit_state();
    assert!(
        !exit.instances.contains_key("flake"),
        "{:?}",
        exit.instances.keys()
    );
    let whole = |name: &str| name == "flake" || name.starts_with("flake--");
    for (name, track) in &built.output.timeline().tracks {
        if !whole(name) {
            continue;
        }
        for step in 1..50 {
            let time = 1.0 + 0.02 * f64::from(step);
            let opacity = track.pose_at(time).opacity;
            assert!(
                opacity < 0.01,
                "{name} shows at {time} with opacity {opacity}"
            );
        }
    }
    let pieces = pieces(&built);
    assert!(pieces.len() > 1, "{pieces:?}");
    for id in pieces.keys() {
        assert_eq!(exit.instances[id].inside.as_deref(), Some("beaker"), "{id}");
    }
}

/// Steps of a scene, each an animation, its targets, its start and its end.
type Steps<'a> = [(&'a str, &'a [&'a str], f64, f64, Params)];

/// A scene of `seconds` of `specs` and `steps` around the slab.
fn on_slab(
    seconds: u64,
    specs: Vec<InstanceSpec>,
    steps: &Steps<'_>,
) -> Result<Built<StandardScene>, BuildError> {
    let registry = registry();
    let theme = theme();
    let mut builder = SceneBuilder::new(
        "slab",
        Rect::new(0.0, 0.0, 240.0, 600.0),
        Duration::from_secs(seconds),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("slab", "slab", [120.0, 580.0]).mechanics(Mechanics::default()),
    );
    for spec in specs {
        builder = builder.instance_spec(spec);
    }
    for (animation, targets, start, end, params) in steps {
        builder = builder.step(*animation, targets, *start, *end, params.clone());
    }
    builder.build()
}

/// Instance `chip` drawing `asset` on the slab, breaking under blows.
fn breaking_chip(asset: &str) -> InstanceSpec {
    InstanceSpec::new("chip", asset, [120.0, 571.0])
        .mechanics(Mechanics::default().fracture(Fracture::new(TOUGHNESS, 2.0)))
}

fn blow() -> Params {
    Params::new().with("energy", 1.0e7)
}

/// The instance and the reason of a failed model of bodies.
fn mechanics_error(
    built: &Result<Built<StandardScene>, BuildError>,
) -> Option<(&str, &MechanicsError)> {
    match built {
        Err(BuildError::Mechanics {
            instance, error, ..
        }) => Some((instance.as_str(), error)),
        _ => None,
    }
}

#[test]
fn fragment_steps_stating_no_blow_fail() {
    let cases: [(&[&str], Params); 6] = [
        (&["chip"], Params::new()),
        (&["chip"], Params::new().with("energy", -1.0)),
        (&["chip"], blow().with("at", "middle")),
        (&["chip"], blow().with("part", 3.0)),
        (&["chip"], blow().with("part", "label")),
        (&[], blow()),
    ];
    for (targets, params) in cases {
        let built = on_slab(
            1,
            vec![breaking_chip("chip")],
            &[("fragment", targets, 0.5, 0.5, params.clone())],
        );
        assert!(
            matches!(&built, Err(BuildError::Animation { animation, .. }) if animation == "fragment"),
            "{params:?}: {built:?}"
        );
    }
}

#[test]
fn a_second_fragment_step_on_a_broken_chip_fails() {
    let built = on_slab(
        1,
        vec![breaking_chip("chip")],
        &[
            ("fragment", &["chip"], 0.3, 0.3, blow()),
            ("fragment", &["chip"], 0.6, 0.6, blow()),
        ],
    );
    assert!(
        matches!(&built, Err(BuildError::Animation { animation, .. }) if animation == "fragment"),
        "{built:?}"
    );
}

#[test]
fn a_lid_released_before_its_fragment_step_breaks_as_the_instance_it_went_on_as() {
    let jar = InstanceSpec::new("jar", "jar", [120.0, 574.0])
        .mechanics(Mechanics::default().part_fracture("lid", Fracture::new(TOUGHNESS, 2.0)));
    let built = on_slab(
        1,
        vec![jar],
        &[
            (
                "release",
                &["jar"],
                0.1,
                0.1,
                Params::new().with("part", "lid").with("as", "lid"),
            ),
            ("fragment", &["lid"], 0.3, 0.3, blow()),
        ],
    )
    .expect("The scene of the lid builds.");
    let exit = built.output.exit_state();
    assert!(exit.instances.contains_key("jar"));
    assert!(!exit.instances.contains_key("lid"));
    let pieces = pieces(&built);
    assert!(pieces.len() > 1, "{pieces:?}");
    assert!(pieces.keys().all(|id| id.starts_with("lid-")), "{pieces:?}");
}

#[test]
fn bodies_no_crack_can_cut_alone_fail_to_state_a_fracture() {
    let fracture = || Fracture::new(TOUGHNESS, 2.0);
    let hinged = InstanceSpec::new("jar", "jar", [120.0, 574.0]).mechanics(
        Mechanics::default()
            .hinge("lid", svgoat::Hinge::new(2.0))
            .fracture(fracture()),
    );
    let beaker = InstanceSpec::new("beaker", "beaker", [120.0, 574.0])
        .mechanics(Mechanics::default().fracture(fracture()));
    let tube = InstanceSpec::new("tube", "tube", [120.0, 574.0])
        .mechanics(Mechanics::default().part_fracture("solid", fracture()));
    let dome = InstanceSpec::new("dome", "dome", [120.0, 574.0])
        .mechanics(Mechanics::default().part_fracture("glass", fracture()));
    for (spec, expected) in [
        (hinged, MechanicsError::FractureJointed),
        (beaker, MechanicsError::FractureContainer),
        (tube, MechanicsError::PartFractureInside("solid".to_owned())),
        (
            dome,
            MechanicsError::PartFractureContainer("glass".to_owned()),
        ),
    ] {
        let id = spec.id.clone();
        let built = on_slab(1, vec![spec], &[]);
        assert_eq!(
            mechanics_error(&built),
            Some((id.as_str(), &expected)),
            "{built:?}"
        );
    }
}

#[test]
fn a_lid_gone_before_the_scene_states_its_fracture_on_a_hinge_freely() {
    let mut jar = InstanceSpec::new("jar", "jar", [120.0, 574.0]).mechanics(
        Mechanics::default()
            .hinge("lid", svgoat::Hinge::new(2.0))
            .part_fracture("lid", Fracture::new(TOUGHNESS, 2.0)),
    );
    jar.released.insert("lid".to_owned());
    let built = on_slab(1, vec![jar], &[]).expect("The scene of the jar without its lid builds.");
    assert!(built.output.exit_state().instances.contains_key("jar"));
}

#[test]
fn a_handle_breaks_off_its_pot_in_pieces() {
    let pot = InstanceSpec::new("pot", "pot", [120.0, 574.0])
        .mechanics(Mechanics::default().part_fracture("handle", Fracture::new(TOUGHNESS, 2.0)));
    let built = on_slab(
        1,
        vec![pot],
        &[(
            "fragment",
            &["pot"],
            0.3,
            0.3,
            blow().with("part", "handle"),
        )],
    )
    .expect("The scene of the pot builds.");
    let pieces = pieces(&built);
    assert!(pieces.len() > 1, "{pieces:?}");
    assert!(
        pieces.keys().all(|id| id.starts_with("pot-handle-")),
        "{pieces:?}"
    );
}

#[test]
fn a_join_onto_another_piece_of_the_chip_reports_it() {
    let built = on_slab(
        1,
        vec![breaking_chip("chip")],
        &[("fragment", &["chip"], 0.3, 0.3, blow())],
    )
    .expect("The scene of the fragment builds.");
    let exit = built.output.exit_state();
    let mut next = exit.clone();
    let (id, piece) = next
        .instances
        .iter_mut()
        .find(|(_, state)| state.piece.is_some())
        .expect("Some piece is left.");
    let id = id.clone();
    piece.piece = Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    let differences = exit.diff(&next, 0.5);
    assert!(
        differences
            .iter()
            .any(|difference| difference.instance == id
                && difference.kind == DifferenceKind::Asset
                && difference.detail == "another piece of chip"),
        "{differences:?}"
    );
}

#[test]
fn the_pieces_keep_the_state_the_chip_was_set_to() {
    let built = on_slab(
        1,
        vec![breaking_chip("tile")],
        &[
            (
                "set-state",
                &["chip"],
                0.02,
                0.05,
                Params::new().with("to", "plain"),
            ),
            (
                "set-state",
                &["chip"],
                0.1,
                0.2,
                Params::new().with("to", "marked"),
            ),
            ("fragment", &["chip"], 0.3, 0.3, blow()),
        ],
    )
    .expect("The scene of the marked tile builds.");
    let exit = built.output.exit_state();
    let pieces = pieces(&built);
    assert!(pieces.len() > 1, "{pieces:?}");
    for id in pieces.keys() {
        assert_eq!(exit.instances[id].state.as_deref(), Some("marked"), "{id}");
    }
}

#[test]
fn a_label_gone_before_the_blow_weighs_nothing_in_the_pieces() {
    let struck = |chip: InstanceSpec| {
        let disc = InstanceSpec::new("disc", "disc", [120.0, 256.0])
            .mechanics(Mechanics::default().density(50.0));
        let built = on_slab(
            2,
            vec![chip, disc],
            &[
                ("release", &["chip"], 0.0, 0.0, Params::new()),
                ("release", &["disc"], 0.0, 0.0, Params::new()),
            ],
        )
        .expect("The scene of the blow builds.");
        let exit = built.output.exit_state();
        pieces(&built)
            .into_iter()
            .map(|(id, outline)| {
                let state = &exit.instances[&id];
                (id, outline, [state.x, state.y])
            })
            .collect::<Vec<_>>()
    };
    let plain = struck(breaking_chip("chip"));
    assert!(plain.len() > 1, "{plain:?}");
    let mut tagged = breaking_chip("tagged");
    tagged.released.insert("label".to_owned());
    assert_eq!(struck(tagged), plain);
}

#[test]
fn wind_blowing_once_the_chip_broke_blows_its_pieces() {
    let reach = |blown: &str| {
        let steps = [
            ("fragment", &["chip"][..], 0.2, 0.2, blow()),
            (
                "wind",
                &[blown][..],
                0.4,
                1.4,
                Params::new().with("strength", 20000.0).with("heading", 0.0),
            ),
        ];
        let built =
            on_slab(2, vec![breaking_chip("chip")], &steps).expect("The scene of the wind builds.");
        let exit = built.output.exit_state();
        let pieces = pieces(&built);
        let count = f64::from(u32::try_from(pieces.len()).expect("Few pieces."));
        pieces.keys().map(|id| exit.instances[id].x).sum::<f64>() / count
    };
    let (calm, blown) = (reach("slab"), reach("chip"));
    assert!(blown > calm + 5.0, "calm {calm}, blown {blown}");
}

const GRAIN_AREA: f64 = PI * 1.15 * 1.15;

/// The loose mass `dust`, starting with no grains, whose grains are 1 unit in radius.
fn dust_mass() -> InstanceSpec {
    InstanceSpec::new("dust", "grain", [40.0, 400.0])
        .grains(Grains::new(0))
        .mechanics(Mechanics::default())
}

/// Grit of 30 square units on the slab, too small to halve into pieces of 16, grinding into
/// `mass`.
fn grit(mass: &str) -> InstanceSpec {
    InstanceSpec::new("grit", "grit", [120.0, 571.5])
        .mechanics(Mechanics::default().fracture(Fracture::new(TOUGHNESS, 4.0).grinds_into(mass)))
}

/// A disc of `density` dropped from `height` units above the grit.
fn disc_over_grit(density: f64, height: f64) -> InstanceSpec {
    InstanceSpec::new("disc", "disc", [120.0, 557.0 - height])
        .mechanics(Mechanics::default().density(density))
}

/// The grit and the mass `dust` on the slab under a disc of `density` dropped from `height`.
fn grit_struck(density: f64, height: f64) -> Result<Built<StandardScene>, BuildError> {
    on_slab(
        2,
        vec![dust_mass(), grit("dust"), disc_over_grit(density, height)],
        &[
            ("release", &["grit"], 0.0, 0.0, Params::new()),
            ("release", &["disc"], 0.0, 0.0, Params::new()),
        ],
    )
}

/// The grains the mass `dust` ends the scene with.
fn dust(built: &Built<StandardScene>) -> &[GrainState] {
    built.output.exit_state().instances["dust"]
        .heap
        .as_ref()
        .map_or(&[], |heap| &heap.grains)
}

/// Square scene units the grains of `dust` paint.
fn painted(grains: &[GrainState]) -> f64 {
    grains
        .iter()
        .map(|grain| PI * grain.size * grain.size)
        .sum()
}

#[test]
fn a_blow_grinds_grit_too_small_to_halve_into_its_mass() {
    let built = grit_struck(50.0, 300.0).expect("The scene of the blow builds.");
    let exit = built.output.exit_state();
    assert!(!exit.instances.contains_key("grit"));
    assert!(pieces(&built).is_empty(), "{:?}", pieces(&built));
    let grains = dust(&built);
    let area = painted(grains);
    assert!((area - 30.0).abs() <= GRAIN_AREA, "{area} in {grains:?}");
    for grain in grains {
        let (x, y) = (40.0 + grain.at[0] - 2.0, 400.0 + grain.at[1] - 2.0);
        assert!(
            (0.0..240.0).contains(&x) && (540.0..574.5).contains(&y),
            "a grain ends at {x}, {y}, off the slab whose top lies at 574"
        );
    }
}

#[test]
fn a_light_blow_leaves_the_grit_whole() {
    let built = grit_struck(0.01, 10.0).expect("The scene of the blow builds.");
    assert!(built.output.exit_state().instances.contains_key("grit"));
    assert_eq!(dust(&built), []);
}

#[test]
fn a_fragment_step_grinds_the_grit_only_when_its_energy_pays_for_the_cracks() {
    let fragment = |energy: f64| {
        on_slab(
            1,
            vec![dust_mass(), grit("dust")],
            &[(
                "fragment",
                &["grit"],
                0.5,
                0.5,
                Params::new().with("energy", energy),
            )],
        )
    };
    let ground = fragment(1.0e7).expect("The scene of the blow builds.");
    assert!(!ground.output.exit_state().instances.contains_key("grit"));
    let area = painted(dust(&ground));
    assert!((area - 30.0).abs() <= GRAIN_AREA, "{area}");
    let refused = fragment(1.0e5);
    assert!(
        matches!(
            &refused,
            Err(BuildError::Animation { animation, message, .. })
                if animation == "fragment" && message == "`grit` takes more energy to break"
        ),
        "{refused:?}"
    );
}

#[test]
fn a_fracture_grinding_into_what_is_no_mass_fails() {
    for named in ["slab", "sand"] {
        let built = on_slab(1, vec![dust_mass(), grit(named)], &[]);
        assert_eq!(
            mechanics_error(&built),
            Some(("grit", &MechanicsError::UnknownMass(named.to_owned()))),
            "{built:?}"
        );
    }
}

#[test]
fn two_builds_grind_alike() {
    let first = grit_struck(50.0, 300.0).expect("The first build holds.");
    let second = grit_struck(50.0, 300.0).expect("The second build holds.");
    assert_eq!(dust(&first), dust(&second));
    assert_eq!(
        first.output.render(&RenderCtx::default()).into_string(),
        second.output.render(&RenderCtx::default()).into_string()
    );
}

#[test]
fn a_continuing_scene_starts_with_the_ground_grains() {
    let first = grit_struck(50.0, 300.0).expect("The scene of the blow builds.");
    let registry = registry();
    let theme = theme();
    let next = SceneBuilder::new(
        "after",
        Rect::new(0.0, 0.0, 240.0, 600.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&first.output)
    .build()
    .expect("The continuing scene builds.");
    assert!(!next.output.exit_state().instances.contains_key("grit"));
    assert_eq!(dust(&next).len(), dust(&first).len());
    assert_ne!(dust(&first), []);
}

#[test]
fn pieces_a_blow_breaks_off_grind_into_the_mass_keeping_the_area() {
    let built = on_slab(
        2,
        vec![
            dust_mass(),
            InstanceSpec::new("chip", "chip", [120.0, 571.0]).mechanics(
                Mechanics::default().fracture(Fracture::new(TOUGHNESS, 4.0).grinds_into("dust")),
            ),
            InstanceSpec::new("disc", "disc", [120.0, 256.0])
                .mechanics(Mechanics::default().density(50.0)),
        ],
        &[
            ("release", &["chip"], 0.0, 0.0, Params::new()),
            ("release", &["disc"], 0.0, 0.0, Params::new()),
        ],
    )
    .expect("The scene of the blow builds.");
    let grains = dust(&built);
    assert_ne!(grains, []);
    let pieces = pieces(&built);
    let area = pieces.values().map(|outline| area(outline)).sum::<f64>() + painted(grains);
    let bound = 2.4 + GRAIN_AREA / 2.0 * f64::from(u32::try_from(grains.len()).unwrap_or(0));
    assert!(
        (area - 240.0).abs() <= bound,
        "{area} of {pieces:?} and {grains:?}"
    );
}

/// The grains the grit drawn as `asset`, a rectangle of 30 square units with an outline 1 unit
/// wide, grinds into under a `fragment` step.
fn stroked_grit_ground(asset: &str) -> Vec<GrainState> {
    let built = on_slab(
        1,
        vec![
            dust_mass(),
            InstanceSpec::new("grit", asset, [120.0, 571.0]).mechanics(
                Mechanics::default().fracture(Fracture::new(TOUGHNESS, 5.0).grinds_into("dust")),
            ),
        ],
        &[("fragment", &["grit"], 0.5, 0.5, blow())],
    )
    .expect("The scene of the blow builds.");
    assert!(!built.output.exit_state().instances.contains_key("grit"));
    dust(&built).to_vec()
}

#[test]
fn stroked_grit_grinds_into_the_grains_its_fill_paints() {
    for asset in ["haloed-grit", "inked-grit"] {
        let area = painted(&stroked_grit_ground(asset));
        assert!(
            (area - 30.0).abs() <= GRAIN_AREA,
            "`{asset}` grinds into {area}"
        );
    }
}

#[test]
fn grit_painting_only_its_outline_grinds_into_no_grains() {
    assert_eq!(stroked_grit_ground("outlined-grit"), []);
}

/// Square units of the convex `outline` within the rectangle from the origin to `corner`.
fn area_within(outline: &[[f64; 2]], corner: [f64; 2]) -> f64 {
    let mut kept = outline.to_vec();
    for (axis, bound, below) in [
        (0, 0.0, false),
        (0, corner[0], true),
        (1, 0.0, false),
        (1, corner[1], true),
    ] {
        let keeps = |point: &[f64; 2]| {
            if below {
                point[axis] <= bound
            } else {
                point[axis] >= bound
            }
        };
        let mut clipped = Vec::new();
        for (index, point) in kept.iter().enumerate() {
            let next = kept[(index + 1) % kept.len()];
            if keeps(point) {
                clipped.push(*point);
            }
            if keeps(point) != keeps(&next) {
                let share = (bound - point[axis]) / (next[axis] - point[axis]);
                clipped.push([
                    point[0] + share * (next[0] - point[0]),
                    point[1] + share * (next[1] - point[1]),
                ]);
            }
        }
        kept = clipped;
    }
    if kept.len() < 3 { 0.0 } else { area(&kept) }
}

#[test]
fn a_grinding_speck_drawn_over_a_wide_halo_leaves_no_piece_of_its_halo_alone() {
    for at in [[-5.0, -5.0], [3.0, 3.0], [11.0, -2.0]] {
        let built = on_slab(
            1,
            vec![
                dust_mass(),
                InstanceSpec::new("speck", "haloed-speck", [120.0, 565.0]).mechanics(
                    Mechanics::default()
                        .fracture(Fracture::new(TOUGHNESS, 1.0).grinds_into("dust")),
                ),
            ],
            &[(
                "fragment",
                &["speck"],
                0.5,
                0.5,
                Params::new().with("energy", 1.0e8).with("at", at),
            )],
        )
        .expect("The scene of the fragment builds.");
        let pieces = pieces(&built);
        assert!(!pieces.is_empty(), "struck at {at:?}");
        for (id, outline) in &pieces {
            let filled = area_within(outline, [6.0, 6.0]);
            assert!(
                filled >= GRAIN_AREA / 4.0,
                "struck at {at:?}, `{id}` holds {filled} of the fill in {outline:?}"
            );
        }
    }
}

#[test]
fn grit_falling_into_a_beaker_grinds_into_the_powder_of_its_mass_there() {
    let registry = registry();
    let theme = theme();
    let built = SceneBuilder::new(
        "beaker",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("beaker", "beaker", [200.0, 280.0]).mechanics(Mechanics::default()),
    )
    .instance_spec(dust_mass().inside("beaker"))
    .instance_spec(InstanceSpec::new("grit", "grit", [200.0, 100.0]).mechanics(
        Mechanics::default().fracture(Fracture::new(TOUGHNESS, 4.0).grinds_into("dust")),
    ))
    .step("release", &["grit"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene of the beaker builds.");
    assert!(!built.output.exit_state().instances.contains_key("grit"));
    let ground = painted(dust(&built));
    assert!((ground - 30.0).abs() <= GRAIN_AREA, "{ground}");
    let powder = &built.output.timeline().tracks["dust--powder"].outlines;
    let surface = |at: usize| {
        let corners: Vec<[f64; 2]> = powder[at]
            .corners
            .iter()
            .map(|corner| [corner.x, corner.y])
            .collect();
        area(&corners)
    };
    assert!(
        surface(0) < 1.0 && surface(powder.len() - 1) > 20.0,
        "the powder covers {} at first and {} at the end",
        surface(0),
        surface(powder.len() - 1)
    );
}

#[test]
fn a_fragment_step_on_a_mass_with_a_part_fracture_fails() {
    let mass = InstanceSpec::new("dust", "grain", [40.0, 400.0])
        .grains(Grains::new(0))
        .mechanics(Mechanics::default().part_fracture("chunk", Fracture::new(TOUGHNESS, 4.0)));
    assert!(
        on_slab(
            1,
            vec![mass],
            &[(
                "fragment",
                &["dust"],
                0.5,
                0.5,
                blow().with("part", "chunk")
            )],
        )
        .is_err()
    );
}

#[test]
fn a_mass_with_a_part_fracture_fails_without_a_fragment_step() {
    let mass = dust_mass()
        .mechanics(Mechanics::default().part_fracture("chunk", Fracture::new(TOUGHNESS, 4.0)));
    assert!(matches!(
        mechanics_error(&on_slab(1, vec![mass], &[])),
        Some(("dust", MechanicsError::FracturedGrains))
    ));
}

#[test]
fn a_fracture_painting_nothing_fails_without_hanging() {
    let fracture = || Fracture::new(TOUGHNESS, 4.0).grinds_into("dust");
    for (drawing, mechanics, params, expected) in [
        (
            r#"<rect x="0" y="0" width="40" height="6" fill="role:ink"/><g id="part-ghost"></g>"#,
            Mechanics::default().part_fracture("ghost", fracture()),
            blow().with("part", "ghost"),
            MechanicsError::PartFractureEmpty("ghost".to_owned()),
        ),
        (
            "",
            Mechanics::default().fracture(fracture()),
            blow(),
            MechanicsError::FractureEmpty,
        ),
    ] {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut registry = registry();
            registry.register_asset(
                "ghosted",
                parsed(&format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 6">
<circle id="anchor-origin" cx="20" cy="3" r="1"/>{drawing}</svg>"#
                )),
            );
            let theme = theme();
            let built = SceneBuilder::new(
                "slab",
                Rect::new(0.0, 0.0, 240.0, 600.0),
                Duration::from_secs(1),
                &registry,
                &theme,
            )
            .instance_spec(
                InstanceSpec::new("slab", "slab", [120.0, 580.0]).mechanics(Mechanics::default()),
            )
            .instance_spec(dust_mass())
            .instance_spec(
                InstanceSpec::new("ghosted", "ghosted", [120.0, 571.0]).mechanics(mechanics),
            )
            .step("fragment", &["ghosted"], 0.5, 0.5, params)
            .build();
            sender
                .send(mechanics_error(&built).map(|(_, error)| error.clone()))
                .ok();
        });
        let result = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("the build returns");
        assert_eq!(result, Some(expected));
    }
}

#[test]
fn bodies_ground_in_one_frame_get_distinct_grain_sizes() {
    let grit_at = |id: &str, position: f64| {
        InstanceSpec::new(id, "grit", [position, 571.5]).mechanics(
            Mechanics::default().fracture(Fracture::new(TOUGHNESS, 4.0).grinds_into("dust")),
        )
    };
    let disc_at = |id: &str, position: f64| {
        InstanceSpec::new(id, "disc", [position, 257.0])
            .mechanics(Mechanics::default().density(50.0))
    };
    let built = on_slab(
        2,
        vec![
            dust_mass(),
            grit_at("grit-a", 70.0),
            grit_at("grit-b", 170.0),
            disc_at("disc-a", 70.0),
            disc_at("disc-b", 170.0),
        ],
        &[
            ("release", &["grit-a"], 0.0, 0.0, Params::new()),
            ("release", &["grit-b"], 0.0, 0.0, Params::new()),
            ("release", &["disc-a"], 0.0, 0.0, Params::new()),
            ("release", &["disc-b"], 0.0, 0.0, Params::new()),
        ],
    )
    .expect("The scene builds.");
    let sizes: Vec<f64> = dust(&built).iter().map(|grain| grain.size).collect();
    let half = sizes.len() / 2;
    assert!(half > 0, "{sizes:?}");
    assert_ne!(sizes[..half], sizes[half..], "{sizes:?}");
}
