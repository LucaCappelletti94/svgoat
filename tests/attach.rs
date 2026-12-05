//! Instances attached at an anchor of another instance.

use std::collections::BTreeMap;
use std::time::Duration;

use svgoat::state::InstanceState;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{
    BuildError, InstanceSpec, MismatchPolicy, Params, Rect, Registry, Scene, SceneBuilder,
    SequenceBuilder, SvgAsset, Theme,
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

fn theme() -> Theme {
    let role = |hex: &str| Role {
        color: hex.parse().unwrap(),
        pattern: None,
    };
    Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles: BTreeMap::from([
            ("ink".to_owned(), role("#1A1A1A")),
            ("paper".to_owned(), role("#FFFFFF")),
        ]),
    })
    .unwrap()
}

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("stand", SvgAsset::parse(STAND).unwrap());
    registry.register_asset("tag", SvgAsset::parse(TAG).unwrap());
    registry
}

fn stand() -> InstanceSpec {
    InstanceSpec::new("stand", "stand", [100.0, 200.0]).scale(2.0)
}

fn tag(anchor: &str, at: [f64; 2]) -> InstanceSpec {
    InstanceSpec::new("tag", "tag", at).attach("stand", anchor)
}

fn near(state: &InstanceState, x: f64, y: f64) -> bool {
    (state.x - x).abs() < 1e-6 && (state.y - y).abs() < 1e-6
}

#[test]
fn attached_instance_follows_its_parent_and_reports_scene_units() {
    let (registry, theme) = (registry(), theme());
    let built = SceneBuilder::new("follow", VIEW, Duration::from_secs(2), &registry, &theme)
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
fn attached_steps_move_in_the_parent_units() {
    let (registry, theme) = (registry(), theme());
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
    let (registry, theme) = (registry(), theme());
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
    let (registry, theme) = (registry(), theme());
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
        build(vec![InstanceSpec::new("tag", "tag", [0.0, 0.0]).attach("nobody", "top")]),
        Err(BuildError::UnknownInstance { name, .. }) if name == "nobody"
    ));
    assert!(matches!(
        build(vec![stand(), tag("nowhere", [0.0, 0.0])]),
        Err(BuildError::MissingPart { kind: "anchor", name, .. }) if name == "nowhere"
    ));
    assert!(matches!(
        build(vec![
            InstanceSpec::new("first", "tag", [0.0, 0.0]).attach("second", "hook"),
            InstanceSpec::new("second", "tag", [0.0, 0.0]).attach("first", "hook"),
        ]),
        Err(BuildError::AttachmentCycle { .. })
    ));
}

#[test]
fn a_continued_scene_keeps_the_attachment() {
    let (registry, theme) = (registry(), theme());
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
    assert_eq!(continued.at, [10.0, 0.0]);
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
    let (mut registry, theme) = (registry(), theme());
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
