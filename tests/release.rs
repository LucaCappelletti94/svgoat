//! `release` swaps an attached instance or a part for a free instance at the same pose.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use svgoat_test_support::pacing::UNPACED;
use svgoat_test_support::theme::{DEFAULT, ThemeFixture};

use svgoat::asset::AssetError;
use svgoat::state::{DifferenceKind, InstanceState, PartState};
use svgoat::{
    BuildError, InstanceSpec, MismatchPolicy, Params, Point, Rect, Registry, ReleaseError, Scene,
    SceneBuilder, SequenceBuilder, SvgAsset,
};

const STAND: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
  <rect x="10" y="10" width="20" height="30" fill="role:paper" stroke="role:ink"/>
  <g id="part-arm"><path d="M20 10H36" stroke="role:ink"/><circle id="anchor-tip" cx="36" cy="10" r="1"/></g>
  <circle id="anchor-origin" cx="20" cy="40" r="1"/>
  <circle id="anchor-top" cx="20" cy="0" r="1"/>
  <circle id="anchor-pivot-arm" cx="20" cy="10" r="1"/>
</svg>"#;

const TAG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
  <rect width="10" height="10" fill="role:ink"/>
  <circle id="anchor-origin" cx="5" cy="5" r="1"/>
</svg>"#;

const FLOWER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
  <g stroke="role:ink" fill="role:ink/40">
    <path d="M20 40V20" fill="none"/>
    <g id="part-head">
      <circle cx="20" cy="10" r="6"/>
      <g id="part-petal"><path d="M26 10h6"/></g>
      <circle id="anchor-bee" cx="20" cy="4" r="1"/>
    </g>
    <g id="stump-head"><path d="M18 20h4"/></g>
  </g>
  <circle id="anchor-pivot-head" cx="20" cy="16" r="1"/>
  <circle id="anchor-axis-petal" cx="32" cy="16" r="1"/>
</svg>"#;

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

const THEME: ThemeFixture = ThemeFixture {
    roles: &[("accent", "#C62828", None)],
    ..DEFAULT
};

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("stand", SvgAsset::parse(STAND).unwrap());
    registry.register_asset("tag", SvgAsset::parse(TAG).unwrap());
    registry.register_asset("flower", SvgAsset::parse(FLOWER).unwrap());
    registry
}

fn stand() -> InstanceSpec {
    InstanceSpec::scene("stand", "stand", [100.0, 200.0]).scale(2.0)
}

fn near(state: &InstanceState, x: f64, y: f64) -> bool {
    (state.x - x).abs() < 1e-6 && (state.y - y).abs() < 1e-6
}

fn turn_arm(degrees: f64) -> Params {
    Params::new().with("part", "arm").with("rotate", degrees)
}

#[test]
fn a_released_instance_keeps_its_pose_and_id_and_stops_following() {
    let (registry, theme) = (registry(), THEME.build());
    let built = SceneBuilder::new("drop", VIEW, Duration::from_secs(2), &registry, &theme)
        .allowances(UNPACED)
        .instance_spec(stand())
        .instance_spec(InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("stand", "tip"))
        .step("tween", &["stand"], 0.0, 1.0, turn_arm(90.0))
        .step("release", &["tag"], 1.0, 1.0, Params::new())
        .step("tween", &["stand"], 1.0, 2.0, turn_arm(-90.0))
        .build()
        .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    let scene = built.output;
    let entry = &scene.entry_state().instances["tag"];
    assert_eq!(entry.parent.as_deref(), Some("stand"));
    let exit = &scene.exit_state().instances["tag"];
    assert!(near(exit, 100.0, 172.0), "{exit:?}");
    assert!((exit.rotate - 90.0).abs() < 1e-6, "{exit:?}");
    assert!((exit.scale_x - 2.0).abs() < 1e-6, "{exit:?}");
    assert!((exit.scale_y - 2.0).abs() < 1e-6, "{exit:?}");
    assert_eq!(exit.parent, None);
    let root = &scene.timeline().root;
    let held = root.find("stand").unwrap();
    assert!(held.find("tag--held1").is_some());
    assert!(held.find("tag").is_none());
    assert!(root.find("tag").is_some());
}

#[test]
fn steps_after_a_release_move_the_free_instance_in_scene_units() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = SceneBuilder::new("carry", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(stand())
        .instance_spec(InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("stand", "top"))
        .step("release", &["tag"], 0.5, 0.5, Params::new())
        .step(
            "move",
            &["tag"],
            0.5,
            1.0,
            Params::new().with("to", [300.0, 50.0]),
        )
        .step(
            "move",
            &["stand"],
            1.0,
            2.0,
            Params::new().with("to", [150.0, 200.0]),
        )
        .build()
        .unwrap()
        .output;
    let exit = &scene.exit_state().instances["tag"];
    assert!(near(exit, 300.0, 50.0), "{exit:?}");
}

#[test]
fn a_rider_released_from_an_axis_scaled_part_keeps_its_position() {
    let (mut registry, theme) = (registry(), THEME.build());
    registry.register_asset(
        "packet",
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
              <g id="part-flap">
                <rect width="40" height="20"/>
                <circle id="anchor-corner" cx="20" cy="20" r="1"/>
              </g>
              <circle id="anchor-origin" cx="20" cy="40" r="1"/>
              <circle id="anchor-pivot-flap" cx="0" cy="20" r="1"/>
              <circle id="anchor-axis-flap" cx="20" cy="40" r="1"/>
            </svg>"#,
        )
        .unwrap(),
    );
    let scene = SceneBuilder::new("fold", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(InstanceSpec::scene("packet", "packet", [100.0, 100.0]))
        .instance_spec(InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("packet", "corner"))
        .step(
            "tween",
            &["packet"],
            0.0,
            1.0,
            Params::new().with("part", "flap").with("scale", [2.0, 1.0]),
        )
        .step("release", &["tag"], 1.0, 1.0, Params::new())
        .build()
        .unwrap()
        .output;
    let exit = &scene.exit_state().instances["tag"];
    assert!(near(exit, 110.0, 90.0), "{exit:?}");
    let released = scene.timeline().tracks["tag"].pose_at(2.0);
    let placement = svgoat::animation::Placement {
        at: Point::new(exit.x, exit.y),
        origin: Point::new(5.0, 5.0),
        scale: exit.scale_x,
    };
    let transform = released
        .affine(placement.to_scene(Point::new(5.0, 5.0)))
        .then(&placement.affine());
    let corner = transform.apply(Point::new(10.0, 5.0));
    assert!((corner.x - 117.5).abs() < 1e-6, "{corner:?}");
    assert!((corner.y - 92.5).abs() < 1e-6, "{corner:?}");
}

#[test]
fn releasing_a_parent_keeps_its_previously_released_child_free() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = SceneBuilder::new("detach", VIEW, Duration::from_secs(3), &registry, &theme)
        .instance_spec(InstanceSpec::scene("base", "stand", [100.0, 200.0]))
        .instance_spec(InstanceSpec::scene("stand", "stand", [0.0, 0.0]).attach("base", "top"))
        .instance_spec(InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("stand", "top"))
        .step("release", &["tag"], 1.0, 1.0, Params::new())
        .step("release", &["stand"], 1.5, 1.5, Params::new())
        .step(
            "move",
            &["tag"],
            2.0,
            3.0,
            Params::new().with("to", [300.0, 50.0]),
        )
        .build()
        .unwrap()
        .output;
    assert_eq!(
        scene
            .timeline()
            .root
            .to_string()
            .matches("id=\"tag\"")
            .count(),
        1
    );
    let exit = &scene.exit_state().instances["tag"];
    assert!(near(exit, 300.0, 50.0), "{exit:?}");
    assert_eq!(exit.parent, None);
}

#[test]
fn releasing_a_part_preserves_nested_internal_pivot_and_axis_markers() {
    let (mut registry, theme) = (registry(), THEME.build());
    let flower = FLOWER
        .replace(
            "<g id=\"part-petal\">",
            "<g id=\"part-petal\"><circle id=\"anchor-pivot-petal\" cx=\"26\" cy=\"10\" r=\"1\"/><circle id=\"anchor-axis-petal\" cx=\"32\" cy=\"16\" r=\"1\"/>",
        )
        .replace("  <circle id=\"anchor-axis-petal\" cx=\"32\" cy=\"16\" r=\"1\"/>\n", "");
    registry.register_asset("flower", SvgAsset::parse(&flower).unwrap());
    let head = registry.asset("flower/head").unwrap().info();
    assert_eq!(head.part("petal").unwrap().pivot, Point::new(26.0, 10.0));
    assert!((head.part("petal").unwrap().axis - 45.0).abs() < 1e-6);
    let scene = SceneBuilder::new("snip", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(InstanceSpec::scene("flower", "flower", [100.0, 200.0]))
        .step(
            "release",
            &["flower"],
            1.0,
            1.0,
            Params::new().with("part", "head").with("as", "bloom"),
        )
        .build()
        .unwrap()
        .output;
    assert_eq!(scene.exit_state().instances["bloom"].asset, "flower/head");
}

#[test]
fn a_release_needs_a_still_parent_and_an_attached_or_part_target() {
    let (registry, theme) = (registry(), THEME.build());
    let moving = SceneBuilder::new("moving", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(stand())
        .instance_spec(InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("stand", "top"))
        .step(
            "move",
            &["stand"],
            0.0,
            2.0,
            Params::new().with("to", [150.0, 200.0]),
        )
        .step("release", &["tag"], 1.0, 1.0, Params::new())
        .build();
    assert!(
        matches!(
            &moving,
            Err(BuildError::Release { error: ReleaseError::Moving(element), .. })
                if element == "stand"
        ),
        "{moving:?}"
    );
    let free = SceneBuilder::new("free", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(stand())
        .step("release", &["stand"], 1.0, 1.0, Params::new())
        .build();
    assert!(
        matches!(
            &free,
            Err(BuildError::Release {
                error: ReleaseError::Free,
                ..
            })
        ),
        "{free:?}"
    );
}

#[test]
fn a_part_cut_from_its_asset_is_an_asset_with_the_part_pivot_as_origin() {
    let registry = registry();
    let head = registry.asset("flower/head").unwrap().info();
    assert_eq!(head.origin, Point::new(20.0, 16.0));
    let axis = registry
        .asset("flower")
        .unwrap()
        .info()
        .part("petal")
        .unwrap()
        .axis;
    assert!(axis.abs() > 1.0);
    assert!((head.part("petal").unwrap().axis - axis).abs() < 1e-9);
    assert!(head.anchors.contains_key("bee"));
    assert!(registry.asset("flower/stem").is_none());
    assert!(registry.assets().all(|(name, _)| !name.contains('/')));
}

#[test]
fn a_released_part_becomes_an_instance_and_shows_its_stump() {
    let (registry, theme) = (registry(), THEME.build());
    let built = SceneBuilder::new("snip", VIEW, Duration::from_secs(2), &registry, &theme)
        .allowances(UNPACED)
        .instance_spec(
            InstanceSpec::scene("flower", "flower", [100.0, 200.0]).part_role("head", "accent"),
        )
        .instance_spec(InstanceSpec::scene("bee", "tag", [0.0, 0.0]).attach("flower", "bee"))
        .step(
            "release",
            &["flower"],
            1.0,
            1.0,
            Params::new().with("part", "head").with("as", "bloom"),
        )
        .step(
            "move",
            &["bloom"],
            1.0,
            2.0,
            Params::new().with("to", [300.0, 50.0]),
        )
        .build()
        .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    let scene = built.output;
    assert!(!scene.entry_state().instances.contains_key("bloom"));
    let exit = &scene.exit_state().instances;
    assert_eq!(exit["bloom"].asset, "flower/head");
    assert!(near(&exit["bloom"], 300.0, 50.0), "{:?}", exit["bloom"]);
    assert_eq!(exit["bloom"].role.as_deref(), Some("accent"));
    assert!(exit["flower"].parts["head"].opacity < 1e-6);
    assert_eq!(exit["bee"].parent.as_deref(), Some("bloom"));
    assert!(near(&exit["bee"], 300.0, 38.0), "{:?}", exit["bee"]);
    let root = &scene.timeline().root;
    assert!(root.find("flower--stump-head").is_some());
    assert!(root.find("bloom").unwrap().find("bee").is_some());
}

#[test]
fn a_part_release_needs_a_fresh_id() {
    let (registry, theme) = (registry(), THEME.build());
    let taken = SceneBuilder::new("snip", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(InstanceSpec::scene("flower", "flower", [100.0, 200.0]))
        .step(
            "release",
            &["flower"],
            1.0,
            1.0,
            Params::new().with("part", "head").with("as", "flower"),
        )
        .build();
    assert!(
        matches!(&taken, Err(BuildError::InvalidInstanceId { id, .. }) if id == "flower"),
        "{taken:?}"
    );
}

#[test]
fn a_stump_needs_its_part() {
    let orphan = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
  <g id="stump-leaf"><path d="M0 0h4"/></g>
</svg>"#;
    assert_eq!(
        SvgAsset::parse(orphan).err(),
        Some(AssetError::StumpWithoutPart("leaf".to_owned()))
    );
}

#[test]
fn a_continued_scene_keeps_the_released_part_and_the_free_piece() {
    let (registry, theme) = (registry(), THEME.build());
    let first = SceneBuilder::new("snip", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(InstanceSpec::scene("flower", "flower", [100.0, 200.0]))
        .step(
            "release",
            &["flower"],
            1.0,
            1.0,
            Params::new().with("part", "head").with("as", "bloom"),
        )
        .build()
        .unwrap()
        .output;
    let second = SceneBuilder::new("after", VIEW, Duration::from_secs(2), &registry, &theme)
        .continues(&first)
        .build()
        .unwrap()
        .output;
    let entry = &second.entry_state().instances;
    assert!(entry["flower"].parts["head"].opacity < 1e-6);
    assert_eq!(entry["bloom"].asset, "flower/head");
    let stump = second.timeline().root.find("flower-stump-head").unwrap();
    assert_eq!(stump.get("display"), None);
    SequenceBuilder::new("joined")
        .scene(Arc::new(first))
        .scene(Arc::new(second))
        .on_mismatch(MismatchPolicy::Error)
        .build()
        .unwrap();
}

#[test]
fn a_release_names_one_known_target_a_known_part_and_text_ids() {
    let (registry, theme) = (registry(), THEME.build());
    let release = |targets: &[&str], params: Params| {
        SceneBuilder::new("bad", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(InstanceSpec::scene("flower", "flower", [100.0, 200.0]))
            .instance_spec(stand())
            .step("release", targets, 1.0, 1.0, params)
            .build()
    };
    let snip = |part: &str| Params::new().with("part", part).with("as", "bloom");
    let two = release(&["flower", "stand"], snip("head"));
    assert!(
        matches!(&two, Err(BuildError::TargetCount { got: 2, expected, .. }) if expected == "1"),
        "{two:?}"
    );
    let unknown = release(&["daisy"], snip("head"));
    assert!(
        matches!(&unknown, Err(BuildError::UnknownInstance { name, .. }) if name == "daisy"),
        "{unknown:?}"
    );
    let number = release(&["flower"], Params::new().with("part", 3.0));
    assert!(
        matches!(
            &number,
            Err(BuildError::Release {
                error: ReleaseError::NotAName("part"),
                ..
            })
        ),
        "{number:?}"
    );
    let missing = release(&["flower"], snip("leaf"));
    assert!(
        matches!(&missing, Err(BuildError::MissingPart { name, .. }) if name == "leaf"),
        "{missing:?}"
    );
}

#[test]
fn a_state_change_or_an_overlay_under_way_blocks_a_release() {
    let (registry, theme) = (registry(), THEME.build());
    let release = |step: &str, params: Params| {
        SceneBuilder::new("busy", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(stand())
            .instance_spec(
                InstanceSpec::scene("label", "qr-label", [0.0, 0.0])
                    .attach("stand", "top")
                    .state("blank"),
            )
            .step(step, &["label"], 0.0, 0.8, params.clone())
            .step(step, &["label"], 0.5, 1.5, params)
            .step("release", &["label"], 1.0, 1.0, Params::new())
            .build()
    };
    let fading = release("set-state", Params::new().with("to", "coded"));
    assert!(
        matches!(
            &fading,
            Err(BuildError::Release { error: ReleaseError::Moving(element), .. })
                if element.contains("state-coded")
        ),
        "{fading:?}"
    );
    let scanning = release("scan", Params::new());
    assert!(
        matches!(
            &scanning,
            Err(BuildError::Release { error: ReleaseError::Moving(element), .. })
                if element.starts_with("label--ov")
        ),
        "{scanning:?}"
    );
}

#[test]
fn a_released_instance_keeps_its_state_parts_released_parts_and_part_roles() {
    let (registry, theme) = (registry(), THEME.build());
    let built = SceneBuilder::new("keep", VIEW, Duration::from_secs(3), &registry, &theme)
        .allowances(UNPACED)
        .instance_spec(stand())
        .instance_spec(
            InstanceSpec::scene("label", "qr-label", [0.0, 0.0])
                .attach("stand", "top")
                .state("blank"),
        )
        .instance_spec(
            InstanceSpec::scene("flower", "flower", [0.0, 0.0])
                .attach("stand", "tip")
                .part_role("head", "accent")
                .part_role("petal", "accent"),
        )
        .step(
            "set-state",
            &["label"],
            0.0,
            0.2,
            Params::new().with("to", "coded"),
        )
        .step(
            "set-state",
            &["label"],
            0.3,
            0.5,
            Params::new().with("to", "blank"),
        )
        .step("pulse", &["flower"], 0.0, 0.5, Params::new())
        .step(
            "tween",
            &["flower"],
            0.0,
            0.5,
            Params::new().with("part", "petal").with("rotate", 30.0),
        )
        .step(
            "release",
            &["flower"],
            0.5,
            0.5,
            Params::new().with("part", "head").with("as", "bloom"),
        )
        .step("release", &["label"], 1.0, 1.0, Params::new())
        .step("release", &["flower"], 1.0, 1.0, Params::new())
        .build()
        .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    let exit = &built.output.exit_state().instances;
    assert_eq!(exit["label"].parent, None);
    assert_eq!(exit["label"].state.as_deref(), Some("blank"));
    assert_eq!(exit["flower"].parent, None);
    assert!(exit["flower"].parts["head"].opacity < 1e-6);
    assert!((exit["flower"].parts["petal"].rotate - 30.0).abs() < 1e-6);
    assert_eq!(exit["bloom"].role.as_deref(), Some("accent"));
    assert_eq!(
        exit["bloom"].part_roles,
        BTreeMap::from([("petal".to_owned(), "accent".to_owned())])
    );
    assert!((exit["bloom"].parts["petal"].rotate - 30.0).abs() < 1e-6);
}

#[test]
fn a_release_from_a_collapsed_parent_stays_collapsed() {
    let (registry, theme) = (registry(), THEME.build());
    for (pose, horizontal) in [
        (
            PartState {
                scale_x: 0.0,
                ..PartState::default()
            },
            true,
        ),
        (
            PartState {
                scale_y: 0.0,
                ..PartState::default()
            },
            false,
        ),
    ] {
        let built = SceneBuilder::new("flat", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(stand().pose(pose))
            .instance_spec(InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("stand", "top"))
            .step("release", &["tag"], 1.0, 1.0, Params::new())
            .build()
            .unwrap();
        let (entry, exit) = (
            &built.output.entry_state().instances["tag"],
            &built.output.exit_state().instances["tag"],
        );
        let width = |state: &InstanceState| {
            if horizontal {
                state.scale_x
            } else {
                state.scale_y
            }
        };
        assert!(width(entry).abs() < 1e-9, "{entry:?}");
        assert!(width(exit).abs() < 1e-9, "{exit:?}");
    }
}

#[test]
fn a_join_that_detaches_an_instance_is_a_parent_difference() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = |attached: bool| {
        let tag = InstanceSpec::scene("tag", "tag", [100.0, 120.0]).scale(2.0);
        let tag = if attached {
            InstanceSpec {
                at: [0.0, 0.0].into(),
                scale: 1.0,
                ..tag
            }
            .attach("stand", "top")
        } else {
            tag
        };
        SceneBuilder::new("join", VIEW, Duration::from_secs(1), &registry, &theme)
            .instance_spec(stand())
            .instance_spec(tag)
            .build()
            .unwrap()
            .output
    };
    let differences = scene(true)
        .exit_state()
        .diff(scene(false).entry_state(), 0.5);
    assert_eq!(
        differences
            .iter()
            .map(|difference| difference.kind)
            .collect::<Vec<_>>(),
        [DifferenceKind::Parent]
    );
}

fn release_body(registry: &Registry, asset: &str) -> Result<(), BuildError> {
    let theme = THEME.build();
    SceneBuilder::new("cut", VIEW, Duration::from_secs(1), registry, &theme)
        .instance_spec(InstanceSpec::scene("source", asset, [100.0, 100.0]))
        .step(
            "release",
            &["source"],
            0.5,
            0.5,
            Params::new().with("part", "body").with("as", "piece"),
        )
        .build()
        .map(|_| ())
}

#[test]
fn release_body_carries_reserved_anchors() {
    let mut registry = Registry::empty();
    registry.register_asset("shape", SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g id="part-body"><rect width="20" height="20"/><circle id="anchor-origin" cx="1" cy="2" r="1"/><circle id="anchor-pivot" cx="3" cy="4" r="1"/></g></svg>"#).unwrap());
    release_body(&registry, "shape").unwrap();
}

#[test]
fn release_body_carries_top_level_clip_paths() {
    let mut registry = Registry::empty();
    registry.register_asset("shape", SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><clipPath id="clip"><rect width="10" height="10"/></clipPath><g id="part-body" clip-path="url(#clip)"><rect width="20" height="20"/></g></svg>"#).unwrap());
    release_body(&registry, "shape").unwrap();
    assert!(
        registry
            .asset("shape/body")
            .unwrap()
            .render()
            .find("clip")
            .is_some()
    );
}

#[test]
fn release_body_drops_stumps_for_external_parts() {
    let mut registry = Registry::empty();
    registry.register_asset("shape", SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g id="part-body"><rect width="20" height="20"/><g id="stump-lid"><rect width="2" height="2"/></g></g><g id="part-lid"><rect width="5" height="5"/></g></svg>"#).unwrap());
    release_body(&registry, "shape").unwrap();
    assert!(
        registry
            .asset("shape/body")
            .unwrap()
            .render()
            .find("stump-lid")
            .is_none()
    );
}

#[test]
fn release_body_reports_cut_errors_without_poisoning_other_assets() {
    let mut registry = Registry::empty();
    registry.register_asset("broken", SvgAsset::parse(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g id="outside"><rect width="10" height="10"/></g><g id="part-body"><use href="#outside" width="10" height="10"/></g></svg>"##).unwrap());
    registry.register_asset("healthy", SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g id="part-body"><rect width="20" height="20"/></g></svg>"#).unwrap());
    assert!(matches!(
        release_body(&registry, "broken"),
        Err(BuildError::PartCut { asset, part, error: AssetError::Unsafe(_), .. })
            if asset == "broken" && part == "body"
    ));
    release_body(&registry, "healthy").unwrap();
}

const ARM: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
  <g id="part-arm">
    <path d="M0 20H20" stroke="role:ink"/>
    <g id="part-hand">
      <text x="20" y="20">grip</text>
      <g id="part-finger"><path d="M30 20h6" stroke="role:ink"/></g>
    </g>
  </g>
  <circle id="anchor-pivot-arm" cx="0" cy="20" r="1"/>
  <circle id="anchor-pivot-hand" cx="20" cy="20" r="1"/>
  <circle id="anchor-pivot-finger" cx="30" cy="20" r="1"/>
  <circle id="anchor-axis-finger" cx="30" cy="30" r="1"/>
</svg>"#;

/// An asset that declares the parts of `info` but draws nothing.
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
fn a_cut_part_keeps_its_nested_parts_text_and_axes() {
    let mut registry = Registry::empty();
    registry.register_asset("arm", SvgAsset::parse(ARM).unwrap());
    let arm = registry.asset("arm/arm").unwrap();
    let finger = arm.info().part("finger").unwrap();
    assert_eq!(finger.within.as_deref(), Some("hand"));
    assert!((finger.axis - 90.0).abs() < 1e-9, "{}", finger.axis);
    assert!(arm.render().to_string().contains("grip"));
    assert!(registry.asset("hand/arm").is_none());
}

#[test]
fn a_cut_of_an_absent_or_undrawn_part_is_none() {
    let asset = SvgAsset::parse(ARM).unwrap();
    assert!(svgoat::asset::cut(&asset, "leg").unwrap().is_none());
    let undrawn = Undrawn(svgoat::Asset::info(&asset).clone());
    assert!(svgoat::asset::cut(&undrawn, "arm").unwrap().is_none());
}

#[test]
fn releasing_a_part_its_asset_declares_but_never_draws_fails() {
    let (mut registry, theme) = (registry(), THEME.build());
    let stand = SvgAsset::parse(STAND).unwrap();
    registry.register_asset("ghost", Undrawn(svgoat::Asset::info(&stand).clone()));
    let built = SceneBuilder::new("ghost", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(InstanceSpec::scene("ghost", "ghost", [100.0, 200.0]))
        .step(
            "release",
            &["ghost"],
            0.5,
            0.5,
            Params::new().with("part", "arm").with("as", "arm"),
        )
        .build();
    assert!(
        matches!(&built, Err(BuildError::UnknownAsset { name, .. }) if name == "ghost/arm"),
        "{built:?}"
    );
}

const BADGE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
  <rect width="10" height="10" fill="role:ink"/>
  <circle id="anchor-origin" cx="5" cy="5" r="1"/>
  <circle id="anchor-display" cx="5" cy="0" r="1"/>
</svg>"#;

fn display() -> svgoat::DisplaySpec {
    svgoat::DisplaySpec {
        key: "load.mass".into(),
        unit: String::new(),
        style: svgoat::scene::DisplayStyle::Lcd,
        instance: Some("tag".into()),
        anchor: None,
        at: None,
        scale: 1.0,
    }
}

#[test]
fn display_follows_instance_through_release() {
    let (mut registry, theme) = (registry(), THEME.build());
    registry.register_asset("badge", SvgAsset::parse(BADGE).unwrap());
    let values = svgoat::Values::new().with("load.mass", svgoat::Value::Number(4242.5));
    let scene = SceneBuilder::new("label", VIEW, Duration::from_secs(2), &registry, &theme)
        .values(&values)
        .instance_spec(stand())
        .instance_spec(InstanceSpec::scene("tag", "badge", [0.0, 0.0]).attach("stand", "tip"))
        .step("release", &["tag"], 1.0, 1.0, Params::new())
        .display(display())
        .build()
        .unwrap()
        .output;
    let root = &scene.timeline().root;
    let free = root.find("tag").unwrap();
    assert!(
        free.to_string().contains("4242"),
        "display left in tag--held1"
    );
    assert!(
        root.find("tag--held1")
            .unwrap()
            .to_string()
            .contains("4242")
    );
    assert_eq!(scene.entry_state().overlays, scene.exit_state().overlays);
}

#[test]
fn display_size_independent_of_scale_source() {
    let (mut registry, theme) = (registry(), THEME.build());
    registry.register_asset("badge", SvgAsset::parse(BADGE).unwrap());
    let values = svgoat::Values::new().with("load.mass", svgoat::Value::Number(1.0));
    let transform = |scene: &dyn Scene| {
        let overlay = scene.timeline().root.find("tag--ov0").unwrap();
        overlay
            .elements()
            .next()
            .unwrap()
            .get("transform")
            .unwrap()
            .to_owned()
    };
    let free = SceneBuilder::new("free", VIEW, Duration::from_secs(1), &registry, &theme)
        .values(&values)
        .instance_spec(InstanceSpec::scene("tag", "badge", [100.0, 100.0]).scale(2.0))
        .display(display())
        .build()
        .unwrap()
        .output;
    let attached = SceneBuilder::new("attached", VIEW, Duration::from_secs(1), &registry, &theme)
        .values(&values)
        .instance_spec(stand())
        .instance_spec(InstanceSpec::scene("tag", "badge", [0.0, 0.0]).attach("stand", "top"))
        .display(display())
        .build()
        .unwrap()
        .output;
    assert_eq!(transform(&free), transform(&attached));
}

#[test]
fn overlapping_moves_report_each_property_once() {
    let (registry, theme) = (registry(), THEME.build());
    let to = |x: f64, y: f64| Params::new().with("to", [x, y]);
    let built = SceneBuilder::new("busy", VIEW, Duration::from_secs(3), &registry, &theme)
        .scene("tag", "tag", [100.0, 150.0])
        .step("move", &["tag"], 0.0, 2.0, to(200.0, 200.0))
        .step("move", &["tag"], 0.5, 2.5, to(250.0, 100.0))
        .step("move", &["tag"], 1.0, 3.0, to(300.0, 250.0))
        .build()
        .unwrap();
    let conflicts: Vec<_> = built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == svgoat::DiagnosticCode::PropertyConflict)
        .collect();
    assert_eq!(conflicts.len(), 2);
    for conflict in conflicts {
        assert!(conflict.message.starts_with("steps 0 and 1 "));
    }
}

#[test]
fn unknown_parent_asset_reported_as_such() {
    let (registry, theme) = (registry(), THEME.build());
    let error = SceneBuilder::new("orphan", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("stand", "tip"))
        .instance_spec(InstanceSpec::scene(
            "stand",
            "no-such-asset",
            [100.0, 200.0],
        ))
        .build()
        .unwrap_err();
    assert!(
        matches!(&error, BuildError::UnknownAsset { name, .. } if name == "no-such-asset"),
        "{error:?}"
    );
}

#[test]
fn displays_follow_repeated_containment_and_release() {
    let (mut registry, theme) = (registry(), THEME.build());
    registry.register_asset("badge", SvgAsset::parse(BADGE).unwrap());
    registry.register_asset(
        "jar",
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
      <defs><path id="inside" d="M4 -40H36V56H4Z"/></defs>
      <rect x="2" y="10" width="36" height="48" fill="role:ink"/>
      <g id="front"><rect x="2" y="30" width="36" height="28" fill="role:paper"/></g>
      <circle id="anchor-mouth" cx="20" cy="10" r="1"/>
      <circle id="anchor-inside" cx="20" cy="56" r="1"/>
    </svg>"#,
        )
        .unwrap(),
    );
    let values = svgoat::Values::new().with("load.mass", svgoat::Value::Number(4242.5));
    for animation in ["contain", "place-into"] {
        let scene = SceneBuilder::new("swaps", VIEW, Duration::from_secs(4), &registry, &theme)
            .values(&values)
            .scene("tag", "badge", [100.0, 100.0])
            .scene("jar", "jar", [200.0, 200.0])
            .step(animation, &["tag", "jar"], 0.5, 1.0, Params::new())
            .step("release", &["tag"], 2.0, 2.0, Params::new())
            .step(animation, &["tag", "jar"], 2.5, 3.0, Params::new())
            .display(display())
            .build()
            .unwrap()
            .output;
        let timeline = scene.timeline();
        for key in ["tag", "tag--held1", "tag--held2", "tag--held3"] {
            assert!(
                timeline
                    .root
                    .find(key)
                    .unwrap()
                    .to_string()
                    .contains("4242")
            );
        }
        for time in [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0] {
            assert_eq!(visible_displays(&timeline.root, timeline, time, 1.0), 1);
        }
        assert_eq!(scene.entry_state().overlays, scene.exit_state().overlays);
    }
}

fn visible_displays(
    element: &svgoat::xml::Element,
    timeline: &svgoat::timeline::Timeline,
    time: f64,
    inherited_opacity: f64,
) -> usize {
    let opacity = inherited_opacity
        * element
            .id()
            .and_then(|identifier| timeline.tracks.get(identifier))
            .map_or(1.0, |track| track.pose_at(time).opacity);
    if opacity <= 0.01 {
        return 0;
    }
    usize::from(
        element
            .id()
            .is_some_and(|identifier| identifier.ends_with("--ov0")),
    ) + element
        .elements()
        .map(|child| visible_displays(child, timeline, time, opacity))
        .sum::<usize>()
}

#[test]
fn exit_state_omits_overlays_on_hidden_instance_copies() {
    struct Marker;

    impl svgoat::Animation for Marker {
        fn requirements(&self, _: &Params) -> svgoat::Requirements {
            svgoat::Requirements::exactly(vec![svgoat::TargetReq::new("subject")])
        }

        fn params(&self) -> Vec<svgoat::ParamSpec> {
            Vec::new()
        }

        fn apply(
            &self,
            context: &mut svgoat::AnimationContext<'_>,
        ) -> Result<(), svgoat::AnimError> {
            context.overlay(svgoat::Overlay::asset("tag", Point::default()).on(0));
            Ok(())
        }
    }

    let (mut registry, theme) = (registry(), THEME.build());
    registry.register_animation("marker", Marker);
    let scene = SceneBuilder::new("marked", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(stand())
        .instance_spec(InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("stand", "top"))
        .step("marker", &["tag"], 0.0, 0.5, Params::new())
        .step("release", &["tag"], 1.0, 1.0, Params::new())
        .build()
        .unwrap()
        .output;
    assert_eq!(scene.entry_state().overlays.len(), 1);
    assert!(scene.exit_state().instances.contains_key("tag"));
    assert!(scene.exit_state().overlays.is_empty());
}
