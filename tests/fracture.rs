//! Bodies that break under a blow, through a chip struck by a falling disc, broken on cue by a
//! `fragment` step, and a jar whose lid breaks off.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::theme::{Role, ThemeSpec};
use svgoat::{
    BuildError, Built, Fracture, InstanceSpec, Mechanics, MechanicsError, Params, Rect, Registry,
    RenderCtx, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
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
            .mechanics(Mechanics::default().part_fracture("lid", Fracture::new(TOUGHNESS, 2.0))),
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
fn a_piece_outline_that_is_not_convex_fails() {
    let mut chip = InstanceSpec::new("chip", "chip", [120.0, 571.0]);
    chip.piece = Some(vec![
        [0.0, 0.0],
        [40.0, 0.0],
        [20.0, 3.0],
        [40.0, 6.0],
        [0.0, 6.0],
    ]);
    let registry = registry();
    let theme = theme();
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
