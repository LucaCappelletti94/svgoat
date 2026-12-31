//! Instances attached at an anchor of another instance.

use std::time::Duration;
use svgoat_test_support::pacing::UNPACED;
use svgoat_test_support::theme::DEFAULT as THEME;

use svgoat::state::InstanceState;
use svgoat::{
    BuildError, InstanceSpec, MismatchPolicy, Params, Rect, Registry, Scene, SceneBuilder,
    SequenceBuilder, SvgAsset,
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
  <circle id="anchor-hook" cx="5" cy="0" r="1"/>
</svg>"#;

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("stand", SvgAsset::parse(STAND).unwrap());
    registry.register_asset("tag", SvgAsset::parse(TAG).unwrap());
    registry
}

fn stand() -> InstanceSpec {
    InstanceSpec::scene("stand", "stand", [100.0, 200.0]).scale(2.0)
}

fn tag(anchor: &str, at: [f64; 2]) -> InstanceSpec {
    InstanceSpec::scene("tag", "tag", at).attach("stand", anchor)
}

fn near(state: &InstanceState, x: f64, y: f64) -> bool {
    (state.x - x).abs() < 1e-6 && (state.y - y).abs() < 1e-6
}

#[test]
fn attached_instance_follows_its_parent_and_reports_scene_units() {
    let (registry, theme) = (registry(), THEME.build());
    let built = SceneBuilder::new("follow", VIEW, Duration::from_secs(2), &registry, &theme)
        .allowances(UNPACED)
        .instance_spec(stand())
        .instance_spec(tag("top", [5.0, 0.0]))
        .step(
            "move",
            &["stand"],
            0.0,
            1.0,
            Params::new().with("to", [150.0, 200.0]),
        )
        .build()
        .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    let scene = built.output;
    let entry = &scene.entry_state().instances["tag"];
    let exit = &scene.exit_state().instances["tag"];
    assert!(near(entry, 110.0, 120.0), "{entry:?}");
    assert!(near(exit, 160.0, 120.0), "{exit:?}");
    assert_eq!(exit.parent.as_deref(), Some("stand"));
    assert!((exit.scale_x - 2.0).abs() < 1e-9);
    assert!(scene.entry_state().instances["stand"].parent.is_none());
    let root = &scene.timeline().root;
    assert!(root.find("stand").unwrap().find("tag").is_some());
}

#[test]
fn what_hangs_in_a_nested_part_follows_it_in_a_cut_drawing_as_in_the_whole() {
    const CENTRIFUGE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-20 -20 40 40">
      <g id="part-carrier"><g transform="translate(2 0) scale(0.5)"><g id="part-rotor">
        <rect x="-20" y="-20" width="40" height="40" fill="role:paper" stroke="role:ink"/>
        <circle id="anchor-seat" cx="16" cy="0" r="1"/>
        <circle id="anchor-inside" cx="0" cy="12" r="1"/></g></g></g>
      <circle id="anchor-origin" cx="0" cy="0" r="1"/>
      <circle id="anchor-pivot-carrier" cx="0" cy="0" r="1"/>
      <circle id="anchor-pivot-rotor" cx="2" cy="0" r="1"/>
    </svg>"#;
    let (mut registry, theme) = (registry(), THEME.build());
    registry.register_asset("centrifuge", SvgAsset::parse(CENTRIFUGE).unwrap());
    for asset in ["centrifuge", "centrifuge/carrier"] {
        let scene = SceneBuilder::new("spin", VIEW, Duration::from_secs(2), &registry, &theme)
            .allowances(UNPACED)
            .scene("centrifuge", asset, [100.0, 100.0])
            .instance_spec(
                InstanceSpec::scene("vial", "tag", [0.0, 0.0]).attach("centrifuge", "seat"),
            )
            .instance_spec(InstanceSpec::scene("sample", "tag", [0.0, 0.0]).inside("centrifuge"))
            .step(
                "tween",
                &["centrifuge"],
                0.0,
                1.0,
                Params::new().with("part", "rotor").with("rotate", 90.0),
            )
            .build()
            .unwrap()
            .output;
        let (entry, exit) = (scene.entry_state(), scene.exit_state());
        for (instance, from, to) in [
            ("vial", [110.0, 100.0], [102.0, 108.0]),
            ("sample", [102.0, 106.0], [96.0, 100.0]),
        ] {
            let (before, after) = (&entry.instances[instance], &exit.instances[instance]);
            assert!(near(before, from[0], from[1]), "{asset} {before:?}");
            assert!(near(after, to[0], to[1]), "{asset} {after:?}");
        }
    }
}

#[test]
fn attached_steps_move_in_the_parent_units() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = SceneBuilder::new("own", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(stand())
        .instance_spec(tag("top", [0.0, 0.0]))
        .step(
            "move",
            &["tag"],
            0.0,
            1.0,
            Params::new().with("to", [30.0, 0.0]),
        )
        .build()
        .unwrap()
        .output;
    let exit = &scene.exit_state().instances["tag"];
    assert!(near(exit, 120.0, 120.0), "{exit:?}");
}

#[test]
fn an_anchor_inside_a_part_rides_that_part() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = SceneBuilder::new("ride", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(stand())
        .instance_spec(tag("tip", [0.0, 0.0]))
        .step(
            "tween",
            &["stand"],
            0.0,
            1.0,
            Params::new().with("part", "arm").with("rotate", 90.0),
        )
        .build()
        .unwrap()
        .output;
    let entry = &scene.entry_state().instances["tag"];
    let exit = &scene.exit_state().instances["tag"];
    assert!(near(entry, 132.0, 140.0), "{entry:?}");
    assert!(near(exit, 100.0, 172.0), "{exit:?}");
    assert!((exit.rotate - 90.0).abs() < 1e-9, "{exit:?}");
    let arm = scene.timeline().root.find("stand--part-arm").unwrap();
    assert!(arm.find("tag").is_some());
}

#[test]
fn attachment_needs_a_known_parent_and_anchor_and_no_cycle() {
    let (registry, theme) = (registry(), THEME.build());
    let build = |instances: Vec<InstanceSpec>| {
        instances
            .into_iter()
            .fold(
                SceneBuilder::new("bad", VIEW, Duration::from_secs(1), &registry, &theme),
                SceneBuilder::instance_spec,
            )
            .build()
    };
    assert!(matches!(
        build(vec![InstanceSpec::scene("tag", "tag", [0.0, 0.0]).attach("nobody", "top")]),
        Err(BuildError::UnknownInstance { name, .. }) if name == "nobody"
    ));
    assert!(matches!(
        build(vec![stand(), tag("nowhere", [0.0, 0.0])]),
        Err(BuildError::MissingPart { kind: "anchor", name, .. }) if name == "nowhere"
    ));
    assert!(matches!(
        build(vec![
            InstanceSpec::scene("first", "tag", [0.0, 0.0]).attach("second", "hook"),
            InstanceSpec::scene("second", "tag", [0.0, 0.0]).attach("first", "hook"),
        ]),
        Err(BuildError::AttachmentCycle { .. })
    ));
}

#[test]
fn a_continued_scene_keeps_the_attachment() {
    let (registry, theme) = (registry(), THEME.build());
    let first = SceneBuilder::new("first", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(stand())
        .instance_spec(tag("top", [5.0, 0.0]))
        .step(
            "move",
            &["tag"],
            0.0,
            1.0,
            Params::new().with("to", [30.0, 0.0]),
        )
        .build()
        .unwrap()
        .output;
    let second = SceneBuilder::new("second", VIEW, Duration::from_secs(2), &registry, &theme)
        .continues(&first)
        .step(
            "move",
            &["stand"],
            0.0,
            1.0,
            Params::new().with("to", [150.0, 200.0]),
        )
        .build()
        .unwrap()
        .output;
    let continued = second
        .spec()
        .instances
        .iter()
        .find(|instance| instance.id == "tag")
        .unwrap();
    assert_eq!(continued.at, [10.0, 0.0].into());
    assert!(near(&second.exit_state().instances["tag"], 170.0, 120.0));
    SequenceBuilder::new("joined")
        .scene(std::sync::Arc::new(first))
        .scene(std::sync::Arc::new(second))
        .on_mismatch(MismatchPolicy::Error)
        .build()
        .unwrap();
}

#[test]
fn unit_scale_attachment_keeps_its_default_stroke_width() {
    fn rect_width(element: &svgoat::xml::Element, inherited: f64) -> Option<f64> {
        let width = element
            .get("stroke-width")
            .map_or(inherited, |width| width.parse().unwrap());
        if element.name == "rect" {
            return Some(width);
        }
        element
            .elements()
            .find_map(|child| rect_width(child, width))
    }
    let (mut registry, theme) = (registry(), THEME.build());
    registry.register_asset(
        "tag",
        SvgAsset::parse(&TAG.replace(r#"fill="role:ink""#, r#"fill="none" stroke="role:ink""#))
            .unwrap(),
    );
    let scene = SceneBuilder::new("width", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(stand())
        .instance_spec(tag("tip", [0.0, 0.0]).scale(0.5))
        .build()
        .unwrap()
        .output;
    let tag = scene.timeline().root.find("tag").unwrap();
    assert_eq!(rect_width(tag, 0.5), Some(1.0));
}

/// A scene in which a tag at twice its size, its origin at (110, 120), plays `motion`, the tag
/// attached at the top of the stand when `attached` and free otherwise.
fn played(motion: &str, attached: bool) -> svgoat::scene::StandardScene {
    let (registry, theme) = (registry(), THEME.build());
    let builder = SceneBuilder::new("snap", VIEW, Duration::from_secs(4), &registry, &theme)
        .instance_spec(stand());
    let builder = if attached {
        builder.instance_spec(tag("top", [5.0, 0.0]))
    } else {
        builder.instance_spec(InstanceSpec::scene("tag", "tag", [110.0, 120.0]).scale(2.0))
    };
    builder
        .step(motion, &["tag"], 0.5, 3.5, Params::new())
        .build()
        .unwrap()
        .output
}

#[test]
fn a_snap_of_an_attached_instance_sends_its_thumbnail_from_where_it_is_drawn() {
    let (free, attached) = (played("snap", false), played("snap", true));
    let thumbnail = |scene: &svgoat::scene::StandardScene| {
        (
            scene.timeline().root.find("ov2").unwrap().to_string(),
            scene.timeline().tracks["ov2"].pose_at(3.2),
        )
    };
    assert_eq!(thumbnail(&attached), thumbnail(&free));
}

#[test]
fn a_framing_bracket_attached_to_another_instance_waits_and_leaves_where_a_free_one_does() {
    let (free, attached) = (played("frame", false), played("frame", true));
    for state in [svgoat::Scene::entry_state, svgoat::Scene::exit_state] {
        let (free, attached) = (
            &state(&free).instances["tag"],
            &state(&attached).instances["tag"],
        );
        assert!(
            near(attached, free.x, free.y),
            "{attached:?} against {free:?}"
        );
    }
}

#[test]
fn flakes_on_an_attached_instance_keep_the_size_they_have_on_a_free_one() {
    let (free, attached) = (played("cold", false), played("cold", true));
    let overlays = |scene: &svgoat::scene::StandardScene| {
        scene
            .timeline()
            .tracks
            .iter()
            .filter(|(name, _)| name.starts_with("tag--ov"))
            .map(|(name, track)| {
                (
                    scene.timeline().root.find(name).unwrap().to_string(),
                    track.pose_at(2.0),
                )
            })
            .collect::<Vec<_>>()
    };
    let flakes = overlays(&free);
    assert_eq!(flakes.len(), 6);
    assert_eq!(overlays(&attached), flakes);
}

#[test]
fn a_framing_bracket_on_a_flattened_instance_does_not_build() {
    let (registry, theme) = (registry(), THEME.build());
    let flattened = svgoat::state::PartState {
        scale_y: 0.0,
        ..svgoat::state::PartState::default()
    };
    let Err(error) = SceneBuilder::new("flat", VIEW, Duration::from_secs(4), &registry, &theme)
        .instance_spec(stand().pose(flattened))
        .instance_spec(tag("top", [5.0, 0.0]))
        .step("frame", &["tag"], 0.5, 3.5, Params::new())
        .build()
    else {
        panic!("A bracket on a flattened stand frames.");
    };
    assert!(
        error
            .to_string()
            .contains("what carries a bracket is flattened"),
        "{error}"
    );
}
