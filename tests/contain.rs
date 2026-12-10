//! Instances drawn inside a container, `place-into`, and the copy swap of a flipped part.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use svgoat::asset::AssetError;
use svgoat::state::{DifferenceKind, InstanceState, PartState};
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{
    Asset, BuildError, DiagnosticCode, InstanceSpec, MismatchPolicy, Params, PlaceError, Rect,
    Registry, Scene, SceneBuilder, SequenceBuilder, StandardScene, SvgAsset, Theme,
};

const JAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
  <defs><path id="inside" d="M4 -40H36V56H4Z"/></defs>
  <rect id="back" x="2" y="10" width="36" height="48" fill="role:ink/20" stroke="role:ink"/>
  <g id="front"><rect x="2" y="30" width="36" height="28" fill="role:paper" stroke="role:ink"/></g>
  <circle id="anchor-mouth" cx="20" cy="10" r="1"/>
  <circle id="anchor-inside" cx="20" cy="56" r="1"/>
  <circle id="anchor-top" cx="20" cy="0" r="1"/>
</svg>"#;

const PEBBLE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20">
  <rect width="10" height="20" fill="role:ink"/>
</svg>"#;

const PANEL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
  <g id="part-flap"><path d="M0 20L20 0L40 20Z" fill="role:paper" stroke="role:ink"/></g>
  <rect id="body" x="0" y="20" width="40" height="20" fill="role:paper" stroke="role:ink"/>
  <circle id="anchor-pivot-flap" cx="0" cy="20" r="1"/><circle id="anchor-axis-flap" cx="0" cy="40" r="1"/>
</svg>"#;

const TRAY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 10">
  <rect id="base" width="40" height="10" fill="role:paper" stroke="role:ink"/>
  <circle id="anchor-inside" cx="20" cy="5" r="1"/>
</svg>"#;

const CART: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">
  <rect id="frame" x="0" y="50" width="60" height="10" fill="role:paper" stroke="role:ink"/>
  <g id="part-bin">
    <rect x="10" y="10" width="40" height="40" fill="role:paper" stroke="role:ink"/>
    <circle id="anchor-mouth" cx="30" cy="10" r="1"/>
    <circle id="anchor-inside" cx="30" cy="48" r="1"/>
  </g>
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
            ("accent".to_owned(), role("#C62828")),
        ]),
    })
    .unwrap()
}

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("jar", SvgAsset::parse(JAR).unwrap());
    registry.register_asset("pebble", SvgAsset::parse(PEBBLE).unwrap());
    registry.register_asset("panel", SvgAsset::parse(PANEL).unwrap());
    registry.register_asset("tray", SvgAsset::parse(TRAY).unwrap());
    registry.register_asset("cart", SvgAsset::parse(CART).unwrap());
    registry
}

fn near(state: &InstanceState, x: f64, y: f64) -> bool {
    (state.x - x).abs() < 1e-6 && (state.y - y).abs() < 1e-6
}

fn position(text: &str, id: &str) -> usize {
    text.find(&format!(r#"id="{id}""#))
        .unwrap_or_else(|| panic!("no element `{id}`"))
}

#[test]
fn hidden_containment_copy_does_not_warn_during_container_entrance() {
    let (registry, theme) = (registry(), theme());
    let built = SceneBuilder::new("entrance", VIEW, Duration::from_secs(3), &registry, &theme)
        .instance_spec(InstanceSpec::new("jar", "jar", [560.0, 250.0]).enters())
        .instance("pebble", "pebble", [100.0, 200.0])
        .step(
            "move",
            &["jar"],
            0.0,
            1.0,
            Params::new().with("to", [300.0, 250.0]),
        )
        .step("place-into", &["pebble", "jar"], 1.5, 3.0, Params::new())
        .build()
        .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
}

#[test]
fn shown_instance_outside_the_frame_warns() {
    let (registry, theme) = (registry(), theme());
    let built = SceneBuilder::new("outside", VIEW, Duration::from_secs(3), &registry, &theme)
        .instance("pebble", "pebble", [560.0, 200.0])
        .build()
        .unwrap();
    assert!(
        built
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds),
        "{:?}",
        built.diagnostics
    );
}

#[test]
fn fading_instance_leaving_the_frame_warns_while_shown() {
    let (registry, theme) = (registry(), theme());
    let built = SceneBuilder::new("leaving", VIEW, Duration::from_secs(3), &registry, &theme)
        .instance("pebble", "pebble", [300.0, 200.0])
        .step(
            "move",
            &["pebble"],
            0.0,
            1.0,
            Params::new().with("to", [560.0, 200.0]),
        )
        .step("fade", &["pebble"], 0.0, 3.0, Params::new().with("to", 0.0))
        .build()
        .unwrap();
    let diagnostic = built
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds)
        .unwrap();
    let (first, last) = diagnostic.location.time.unwrap();
    assert!(first > 0.0 && first < 1.0, "{diagnostic:?}");
    assert!((1.0..3.0).contains(&last), "{diagnostic:?}");
    let track = &built.output.timeline().tracks["pebble"];
    assert!(track.pose_at(first).opacity > 0.01);
    assert!(track.pose_at(last).opacity > 0.01);
}

#[test]
fn camera_targets_precede_later_containment_copies() {
    let (registry, theme) = (registry(), theme());
    for entry in [false, true] {
        let builder = SceneBuilder::new("shot", VIEW, Duration::from_secs(3), &registry, &theme)
            .instance("pebble", "pebble", [100.0, 200.0])
            .instance("jar", "jar", [300.0, 250.0]);
        let builder = if entry {
            builder.camera("pebble", 2.0)
        } else {
            builder.step(
                "camera",
                &["pebble"],
                0.0,
                1.0,
                Params::new().with("zoom", 2.0),
            )
        };
        let scene = builder
            .step("place-into", &["pebble", "jar"], 1.0, 3.0, Params::new())
            .build()
            .unwrap()
            .output;
        let framing = if entry {
            scene.entry_state()
        } else {
            scene.exit_state()
        }
        .camera
        .unwrap();
        assert!((framing.x - 100.0).abs() < 1e-6, "{framing:?}");
        assert!((framing.y - 190.0).abs() < 1e-6, "{framing:?}");
    }
}

#[test]
fn contents_warn_only_for_paint_the_container_window_shows() {
    let frame = |inside: f64| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-30 -30 60 60">
            <g id="part-sash">
                <rect id="inside" x="{corner}" y="{corner}" width="{inside}" height="{inside}" fill="none"/>
                <g id="front"><rect x="-20" y="-20" width="40" height="40" fill="none" stroke="role:ink"/></g>
                <circle id="anchor-inside" cx="0" cy="0" r="1"/>
            </g>
            <circle id="anchor-origin" cx="0" cy="0" r="1"/>
        </svg>"#,
            corner = -inside / 2.0
        )
    };
    let disc = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-20 -20 40 40">
        <circle r="60" fill="role:ink"/><circle id="anchor-origin" cx="0" cy="0" r="1"/>
    </svg>"#;
    let warns = |inside: f64, at: [f64; 2], sash: f64| {
        let mut registry = registry();
        registry.register_asset("frame", SvgAsset::parse(&frame(inside)).unwrap());
        registry.register_asset("disc", SvgAsset::parse(disc).unwrap());
        let sash = PartState {
            translate_x: sash,
            ..Default::default()
        };
        SceneBuilder::new("window", VIEW, Duration::from_secs(1), &registry, &theme())
            .instance_spec(InstanceSpec::new("frame", "frame", at).part("sash", sash))
            .instance_spec(InstanceSpec::new("disc", "disc", [0.0, 0.0]).inside("frame"))
            .build()
            .unwrap()
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds)
            .map(|diagnostic| diagnostic.location.instance.clone().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(warns(40.0, [370.0, 150.0], 0.0), Vec::<String>::new());
    assert_eq!(warns(200.0, [370.0, 150.0], 0.0), ["disc"]);
    assert_eq!(warns(40.0, [200.0, 150.0], 150.0), Vec::<String>::new());
    assert_eq!(warns(40.0, [200.0, 150.0], 190.0), ["frame", "disc"]);
}

#[test]
fn a_contained_instance_sits_on_the_inside_anchor_between_back_and_front() {
    let (registry, theme) = (registry(), theme());
    let built = SceneBuilder::new("hold", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(
            InstanceSpec::new("jar", "jar", [100.0, 200.0])
                .scale(2.0)
                .role("accent"),
        )
        .instance_spec(InstanceSpec::new("tag", "pebble", [0.0, 0.0]).attach("jar", "top"))
        .instance_spec(InstanceSpec::new("pebble", "pebble", [3.0, 0.0]).inside("jar"))
        .step(
            "move",
            &["jar"],
            0.0,
            1.0,
            Params::new().with("to", [150.0, 200.0]),
        )
        .build()
        .unwrap();
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    let scene = built.output;
    let entry = &scene.entry_state().instances;
    assert!(
        near(&entry["pebble"], 106.0, 192.0),
        "{:?}",
        entry["pebble"]
    );
    assert_eq!(entry["pebble"].inside.as_deref(), Some("jar"));
    assert_eq!(entry["pebble"].parent, None);
    assert_eq!(entry["pebble"].role, None);
    assert!((entry["pebble"].scale_x - 2.0).abs() < 1e-9);
    assert!(entry["jar"].layer < entry["pebble"].layer);
    assert!(entry["pebble"].layer < entry["tag"].layer);
    let exit = &scene.exit_state().instances["pebble"];
    assert!(near(exit, 156.0, 192.0), "{exit:?}");
    let root = &scene.timeline().root;
    assert!(root.find("jar").unwrap().find("pebble").is_some());
    let text = root.to_string();
    assert!(position(&text, "jar-back") < position(&text, "pebble"));
    assert!(position(&text, "pebble") < position(&text, "jar-front"));
    assert!(position(&text, "jar-front") < position(&text, "tag"));
    let clip = root.find("pebble--clip").unwrap();
    assert_eq!(clip.name, "clipPath");
    assert_eq!(
        clip.elements().next().unwrap().get("d"),
        Some("M4 -40H36V56H4Z")
    );
    assert!(text.contains(r#"clip-path="url(#pebble--clip)""#));
}

#[test]
fn contents_of_a_container_whose_mouth_sits_on_its_inside_anchor_are_clipped_to_the_inside() {
    let (mut registry, theme) = (registry(), theme());
    let jar = JAR.replace(
        r#"<circle id="anchor-mouth" cx="20" cy="10" r="1"/>"#,
        r#"<circle id="anchor-mouth" cx="20" cy="56" r="1"/>"#,
    );
    registry.register_asset("jar", SvgAsset::parse(&jar).unwrap());
    let scene = SceneBuilder::new("hold", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("jar"))
        .build()
        .unwrap()
        .output;
    let clip = scene.timeline().root.find("pebble--clip").unwrap();
    let shapes: Vec<_> = clip.elements().map(|shape| shape.get("d")).collect();
    assert_eq!(shapes, [Some("M4 -40H36V56H4Z")]);
}

#[test]
fn nested_front_keeps_contents_and_clips_outside_its_transform() {
    let (mut registry, theme) = (registry(), theme());
    let jar = JAR
        .replace(
            r#"<g id="front">"#,
            r#"<g id="glass" transform="translate(10 0)"><g id="front">"#,
        )
        .replace("</g>", "</g></g>");
    registry.register_asset("jar", SvgAsset::parse(&jar).unwrap());
    let scene = SceneBuilder::new("hold", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("jar"))
        .build()
        .unwrap()
        .output;
    let root = &scene.timeline().root;
    let glass = root.find("jar-glass").unwrap();
    assert!(glass.find("pebble").is_some());
    assert!(glass.find("pebble--clip").is_some());
    let text = root.to_string();
    assert!(position(&text, "jar-back") < position(&text, "pebble"));
    assert!(position(&text, "pebble") < position(&text, "jar-front"));
    assert!(near(&scene.entry_state().instances["pebble"], 200.0, 196.0));
}

#[test]
fn shared_layers_keep_contents_above_back_in_anchor_coordinates() {
    for (opening, closing, root_transform) in [
        (r#"<g id="layer">"#, "</g>", ""),
        (
            r#"<g id="layer" transform="translate(7 3)"><g transform="translate(5 -2)">"#,
            "</g></g>",
            "",
        ),
        ("", "", r#" transform="translate(10 0)""#),
    ] {
        let jar = JAR
            .replace("<svg ", &format!("<svg{root_transform} "))
            .replace(
                r#"<rect id="back""#,
                &format!(r#"{opening}<rect id="back""#),
            )
            .replace("role:ink/20", "role:paper")
            .replace("</g>", &format!("</g>{closing}"));
        let (mut registry, theme) = (registry(), theme());
        registry.register_asset("jar", SvgAsset::parse(&jar).unwrap());
        let scene = SceneBuilder::new("hold", VIEW, Duration::from_secs(1), &registry, &theme)
            .instance("jar", "jar", [200.0, 200.0])
            .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("jar"))
            .instance_spec(InstanceSpec::new("tag", "pebble", [0.0, 0.0]).attach("jar", "top"))
            .build()
            .unwrap()
            .output;
        let root = &scene.timeline().root;
        let text = root.to_string();
        assert!(
            position(&text, "jar-back") < position(&text, "pebble"),
            "{text}"
        );
        assert!(
            position(&text, "pebble") < position(&text, "jar-front"),
            "{text}"
        );
        let pebble_transform = drawing_transform(root, "pebble").unwrap();
        let tag_transform = drawing_transform(root, "tag").unwrap();
        assert_eq!(pebble_transform, tag_transform);
        let clip_transform = drawing_transform(root, "pebble--clip").unwrap();
        assert_eq!(clip_transform, tag_transform);
    }
}

#[test]
fn contents_keep_anchor_coordinates_through_a_carrying_part_in_a_moved_group() {
    let jar = JAR
        .replace(
            r#"<rect id="back""#,
            r#"<g transform="translate(7 3)"><g id="part-layer"><g transform="translate(-7 -3)"><circle id="anchor-hook" cx="20" cy="0" r="1"/><rect id="back""#,
        )
        .replace("role:ink/20", "role:paper")
        .replace("</g>", "</g></g></g></g>");
    let (mut registry, theme) = (registry(), theme());
    registry.register_asset("jar", SvgAsset::parse(&jar).unwrap());
    let scene = SceneBuilder::new("hold", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("jar"))
        .instance_spec(InstanceSpec::new("tag", "pebble", [0.0, 0.0]).attach("jar", "top"))
        .instance_spec(InstanceSpec::new("rider", "pebble", [0.0, 0.0]).attach("jar", "hook"))
        .build()
        .unwrap()
        .output;
    let unprefixed = svgoat::RenderCtx {
        prefix: String::new(),
        ..svgoat::RenderCtx::default()
    };
    let frame = svgoat::compile::frame_element(scene.timeline(), 0.0, &unprefixed);
    let tag_transform = drawing_transform(&frame, "tag").unwrap();
    assert_eq!(drawing_transform(&frame, "pebble").unwrap(), tag_transform);
    assert_eq!(drawing_transform(&frame, "rider").unwrap(), tag_transform);
}

fn drawing_transform(element: &svgoat::xml::Element, target: &str) -> Option<svgoat::geom::Affine> {
    let transform = element
        .get("transform")
        .and_then(svgoat::geom::Affine::parse)
        .unwrap_or_default();
    if element.id() == Some(target) {
        return Some(transform);
    }
    element.elements().find_map(|child| {
        drawing_transform(child, target).map(|child_transform| transform.then(&child_transform))
    })
}

#[test]
fn animated_back_and_front_cannot_enclose_contents() {
    let jar = JAR
        .replace(
            r#"<rect id="back""#,
            r#"<g id="part-glass"><rect id="back""#,
        )
        .replace("</g>", "</g></g>");
    let (mut registry, theme) = (registry(), theme());
    registry.register_asset("jar", SvgAsset::parse(&jar).unwrap());
    let result = SceneBuilder::new("hold", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("jar"))
        .step(
            "tween",
            &["jar"],
            0.0,
            1.0,
            Params::new()
                .with("part", "glass")
                .with("translate", [50.0, 0.0]),
        )
        .build();
    assert!(
        matches!(result, Err(BuildError::Containment { .. })),
        "{result:?}"
    );
}

#[test]
fn root_transformed_open_container_preserves_anchor_coordinates() {
    let (mut registry, theme) = (registry(), theme());
    registry.register_asset(
        "tray",
        SvgAsset::parse(&TRAY.replace("<svg ", r#"<svg transform="translate(10 0)" "#)).unwrap(),
    );
    let scene = SceneBuilder::new("open", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("tray", "tray", [200.0, 200.0])
        .instance_spec(InstanceSpec::new("tag", "pebble", [0.0, 0.0]).attach("tray", "inside"))
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("tray"))
        .build()
        .unwrap()
        .output;
    let root = &scene.timeline().root;
    assert_eq!(
        drawing_transform(root, "pebble"),
        drawing_transform(root, "tag")
    );
}

#[test]
fn moving_front_does_not_carry_a_placed_item_or_its_clip() {
    let (mut registry, theme) = (registry(), theme());
    let jar = JAR
        .replace(r#"<g id="front">"#, r#"<g id="part-glass"><g id="front">"#)
        .replace("</g>", "</g></g>");
    registry.register_asset("jar", SvgAsset::parse(&jar).unwrap());
    let scene = SceneBuilder::new("place", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance("pebble", "pebble", [100.0, 200.0])
        .step("place-into", &["pebble", "jar"], 0.0, 1.0, Params::new())
        .step(
            "tween",
            &["jar"],
            0.0,
            1.0,
            Params::new()
                .with("part", "glass")
                .with("translate", [50.0, 0.0]),
        )
        .build()
        .unwrap()
        .output;
    let root = &scene.timeline().root;
    let glass = root.find("jar--part-glass").unwrap();
    assert!(glass.find("pebble").is_none());
    assert!(glass.find("pebble--clip").is_none());
    let text = root.to_string();
    assert!(position(&text, "pebble") < position(&text, "jar--part-glass"));
    assert!(near(&scene.exit_state().instances["pebble"], 200.0, 196.0));
}

#[test]
fn containment_needs_one_parent_and_an_inside_anchor() {
    let (registry, theme) = (registry(), theme());
    let build = |pebble: InstanceSpec| {
        SceneBuilder::new("bad", VIEW, Duration::from_secs(1), &registry, &theme)
            .instance_spec(InstanceSpec::new("jar", "jar", [100.0, 200.0]))
            .instance_spec(InstanceSpec::new("stone", "pebble", [300.0, 200.0]))
            .instance_spec(pebble)
            .build()
    };
    let both = build(
        InstanceSpec::new("pebble", "pebble", [0.0, 0.0])
            .inside("jar")
            .attach("jar", "top"),
    );
    assert!(
        matches!(&both, Err(BuildError::TwoParents { instance, .. }) if instance == "pebble"),
        "{both:?}"
    );
    let no_inside = build(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("stone"));
    assert!(
        matches!(
            &no_inside,
            Err(BuildError::MissingPart { kind: "anchor", name, .. }) if name == "inside"
        ),
        "{no_inside:?}"
    );
    let unknown = build(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("vase"));
    assert!(
        matches!(&unknown, Err(BuildError::UnknownInstance { name, .. }) if name == "vase"),
        "{unknown:?}"
    );
}

#[test]
fn inside_is_a_shape_and_front_is_a_group() {
    let parse = |body: &str| {
        SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">{body}</svg>"#
        ))
    };
    assert_eq!(
        parse(r#"<g id="inside"><rect width="4" height="4"/></g>"#).err(),
        Some(AssetError::ConventionElement {
            id: "inside",
            element: "g".to_owned(),
        })
    );
    assert_eq!(
        parse(r#"<rect id="front" width="4" height="4"/>"#).err(),
        Some(AssetError::ConventionElement {
            id: "front",
            element: "rect".to_owned(),
        })
    );
    let folded =
        parse(r#"<g transform="translate(2 3)"><rect id="inside" width="4" height="4"/></g>"#)
            .unwrap();
    let inside = folded.info().inside.as_ref().unwrap();
    assert_eq!(inside.get("id"), None);
    assert_eq!(inside.get("transform"), Some("matrix(1 0 0 1 2 3)"));
}

fn placed(params: Params) -> Result<StandardScene, BuildError> {
    let (registry, theme) = (registry(), theme());
    SceneBuilder::new("drop", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance("pebble", "pebble", [100.0, 200.0])
        .step("place-into", &["pebble", "jar"], 0.0, 1.0, params)
        .build()
        .map(|built| built.output)
}

#[test]
fn place_into_lifts_carries_and_drops_the_item_swapping_at_the_mouth() {
    let scene = placed(Params::new()).unwrap();
    let entry = &scene.entry_state().instances["pebble"];
    assert!(near(entry, 100.0, 200.0), "{entry:?}");
    assert_eq!(entry.inside, None);
    let exit = &scene.exit_state().instances["pebble"];
    assert!(near(exit, 200.0, 196.0), "{exit:?}");
    assert_eq!(exit.inside.as_deref(), Some("jar"));
    let tracks = &scene.timeline().tracks;
    let outside = &tracks["pebble--held1"];
    let lifted = outside.pose_at(0.3);
    assert!(lifted.translate_x.abs() < 1e-6 && (lifted.translate_y + 58.0).abs() < 1e-6);
    let over = outside.pose_at(0.6);
    assert!((over.translate_x - 100.0).abs() < 1e-6 && (over.translate_y + 58.0).abs() < 1e-6);
    let swap = 0.6 + 0.4 * 8.0 / 54.0;
    let inside = &tracks["pebble"];
    assert!(outside.pose_at(swap - 0.01).opacity > 0.99);
    assert!(outside.pose_at(swap + 0.01).opacity < 0.01);
    assert!(inside.pose_at(swap - 0.01).opacity < 0.01);
    assert!(inside.pose_at(swap + 0.01).opacity > 0.99);
    assert!((inside.pose_at(swap + 1e-3).translate_y + 46.0).abs() < 0.2);
    assert!(inside.pose_at(1.0).translate_y.abs() < 1e-6);
    let root = &scene.timeline().root;
    assert!(root.find("jar").unwrap().find("pebble").is_some());
    assert!(root.find("jar").unwrap().find("pebble--held1").is_none());
    let offset = placed(Params::new().with("at", [5.0, 0.0])).unwrap();
    let exit = &offset.exit_state().instances["pebble"];
    assert!(near(exit, 205.0, 196.0), "{exit:?}");
    let high = placed(Params::new().with("clearance", 20.0)).unwrap();
    let lifted = high.timeline().tracks["pebble--held1"].pose_at(0.3);
    assert!((lifted.translate_y + 70.0).abs() < 1e-6, "{lifted:?}");
}

#[test]
fn every_standard_container_takes_an_item_behind_its_front() {
    let (registry, theme) = (registry(), theme());
    for container in ["tube", "vial", "bottle", "beaker", "box"] {
        let scene = SceneBuilder::new("drop", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance("holder", container, [250.0, 250.0])
            .instance_spec(InstanceSpec::new("pebble", "pebble", [60.0, 250.0]).scale(0.3))
            .step("place-into", &["pebble", "holder"], 0.0, 1.0, Params::new())
            .build()
            .unwrap_or_else(|error| panic!("{container}: {error}"))
            .output;
        let exit = &scene.exit_state().instances["pebble"];
        assert_eq!(exit.inside.as_deref(), Some("holder"), "{container}");
        let root = &scene.timeline().root;
        assert!(root.find("pebble--clip").is_some(), "{container}");
        let text = root.to_string();
        assert!(
            position(&text, "pebble") < position(&text, "holder-front"),
            "{container}"
        );
    }
}

#[test]
fn place_into_needs_a_free_item_and_a_still_container() {
    let (registry, theme) = (registry(), theme());
    let moving = SceneBuilder::new("drop", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance("pebble", "pebble", [100.0, 200.0])
        .step("place-into", &["pebble", "jar"], 0.0, 1.0, Params::new())
        .step(
            "move",
            &["jar"],
            0.5,
            1.5,
            Params::new().with("to", [250.0, 200.0]),
        )
        .build();
    assert!(
        matches!(
            &moving,
            Err(BuildError::PlaceInto { error: PlaceError::Moving(element), .. }) if element == "jar"
        ),
        "{moving:?}"
    );
    let held = SceneBuilder::new("drop", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance("tray", "jar", [50.0, 200.0])
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).attach("tray", "top"))
        .step("place-into", &["pebble", "jar"], 0.0, 1.0, Params::new())
        .build();
    assert!(
        matches!(
            &held,
            Err(BuildError::PlaceInto {
                error: PlaceError::NotFree,
                ..
            })
        ),
        "{held:?}"
    );
    let count = SceneBuilder::new("drop", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .step("place-into", &["jar"], 0.0, 1.0, Params::new())
        .build();
    assert!(
        matches!(&count, Err(BuildError::TargetCount { got: 1, expected, .. }) if expected == "2"),
        "{count:?}"
    );
}

#[test]
fn place_into_needs_a_mouth_two_instances_and_typed_params() {
    let (registry, theme) = (registry(), theme());
    let place = |item: &str, container: &str, params: Params| {
        SceneBuilder::new("drop", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance("jar", "jar", [200.0, 200.0])
            .instance("tray", "tray", [300.0, 200.0])
            .instance("pebble", "pebble", [100.0, 200.0])
            .step("place-into", &[item, container], 0.0, 1.0, params)
            .build()
    };
    let no_mouth = place("pebble", "tray", Params::new());
    assert!(
        matches!(
            &no_mouth,
            Err(BuildError::MissingPart { kind: "anchor", name, .. }) if name == "mouth"
        ),
        "{no_mouth:?}"
    );
    let itself = place("jar", "jar", Params::new());
    assert!(
        matches!(&itself, Err(BuildError::AttachmentCycle { instance, .. }) if instance == "jar"),
        "{itself:?}"
    );
    let typed = place("pebble", "jar", Params::new().with("at", "left"));
    assert!(
        matches!(
            &typed,
            Err(BuildError::PlaceInto {
                error: PlaceError::Param("at"),
                ..
            })
        ),
        "{typed:?}"
    );
    let clearance = place("pebble", "jar", Params::new().with("clearance", "high"));
    assert!(
        matches!(
            &clearance,
            Err(BuildError::PlaceInto {
                error: PlaceError::Param("clearance"),
                ..
            })
        ),
        "{clearance:?}"
    );
    let flat = SceneBuilder::new("drop", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(InstanceSpec::new("jar", "jar", [200.0, 200.0]).scale(0.0))
        .instance("pebble", "pebble", [100.0, 200.0])
        .step("place-into", &["pebble", "jar"], 0.0, 1.0, Params::new())
        .build();
    assert!(
        matches!(
            &flat,
            Err(BuildError::PlaceInto {
                error: PlaceError::Flat,
                ..
            })
        ),
        "{flat:?}"
    );
}

#[test]
fn place_into_a_container_part_rides_that_part_and_needs_it_still() {
    let (registry, theme) = (registry(), theme());
    let build = |bin_moves: bool| {
        let builder = SceneBuilder::new("bin", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance("cart", "cart", [200.0, 250.0])
            .instance("pebble", "pebble", [100.0, 250.0])
            .step("place-into", &["pebble", "cart"], 0.0, 1.0, Params::new());
        let builder = if bin_moves {
            builder.step(
                "tween",
                &["cart"],
                0.5,
                1.5,
                Params::new()
                    .with("part", "bin")
                    .with("translate", [0.0, -10.0]),
            )
        } else {
            builder
        };
        builder.build()
    };
    let scene = build(false).unwrap().output;
    let exit = &scene.exit_state().instances["pebble"];
    assert!(near(exit, 200.0, 238.0), "{exit:?}");
    let bin = scene.timeline().root.find("cart--part-bin").unwrap();
    assert!(bin.find("pebble").is_some());
    let moving = build(true);
    assert!(
        matches!(
            &moving,
            Err(BuildError::PlaceInto { error: PlaceError::Moving(element), .. })
                if element == "cart--part-bin"
        ),
        "{moving:?}"
    );
}

#[test]
fn a_container_without_front_or_inside_shape_draws_its_contents_on_top_unclipped() {
    let (registry, theme) = (registry(), theme());
    let scene = SceneBuilder::new("open", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("tray", "tray", [200.0, 200.0])
        .instance_spec(InstanceSpec::new("tag", "pebble", [0.0, 0.0]).attach("tray", "inside"))
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("tray"))
        .build()
        .unwrap()
        .output;
    let root = &scene.timeline().root;
    assert!(root.find("pebble--clip").is_none());
    let text = root.to_string();
    assert!(position(&text, "tray-base") < position(&text, "pebble"));
    assert!(position(&text, "pebble") < position(&text, "tag"));
    let entry = &scene.entry_state().instances;
    assert!(entry["tray"].layer < entry["pebble"].layer);
    assert!(entry["pebble"].layer < entry["tag"].layer);
    let pebble = &scene.entry_state().instances["pebble"];
    assert!(near(pebble, 200.0, 195.0), "{pebble:?}");
}

#[test]
fn a_continued_scene_keeps_the_item_inside() {
    let (registry, theme) = (registry(), theme());
    let first = placed(Params::new()).unwrap();
    let second = SceneBuilder::new("after", VIEW, Duration::from_secs(1), &registry, &theme)
        .continues(&first)
        .build()
        .unwrap()
        .output;
    let entry = &second.entry_state().instances["pebble"];
    assert_eq!(entry.inside.as_deref(), Some("jar"));
    assert!(near(entry, 200.0, 196.0), "{entry:?}");
    let loose = SceneBuilder::new("loose", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance("pebble", "pebble", [200.0, 196.0])
        .build()
        .unwrap()
        .output;
    let kinds: Vec<DifferenceKind> = first
        .exit_state()
        .diff(loose.entry_state(), 0.5)
        .iter()
        .map(|difference| difference.kind)
        .collect();
    assert_eq!(kinds, [DifferenceKind::Inside]);
    SequenceBuilder::new("joined")
        .scene(Arc::new(first))
        .scene(Arc::new(second))
        .on_mismatch(MismatchPolicy::Error)
        .build()
        .unwrap();
}

#[test]
fn a_released_container_carries_its_contents() {
    let (registry, theme) = (registry(), theme());
    let scene = SceneBuilder::new("carry", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("tray", "jar", [100.0, 200.0])
        .instance_spec(InstanceSpec::new("jar", "jar", [0.0, 0.0]).attach("tray", "top"))
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).inside("jar"))
        .step("release", &["jar"], 0.5, 0.5, Params::new())
        .step(
            "move",
            &["jar"],
            0.5,
            1.5,
            Params::new().with("to", [300.0, 100.0]),
        )
        .build()
        .unwrap()
        .output;
    let exit = &scene.exit_state().instances;
    assert_eq!(exit["jar"].parent, None);
    assert_eq!(exit["pebble"].inside.as_deref(), Some("jar"));
    assert!(near(&exit["pebble"], 300.0, 96.0), "{:?}", exit["pebble"]);
}

#[test]
fn a_part_scaled_through_zero_swaps_for_a_copy_drawn_on_top() {
    let (registry, theme) = (registry(), theme());
    let scene = SceneBuilder::new("fold", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("panel", "panel", [100.0, 200.0])
        .step(
            "tween",
            &["panel"],
            0.0,
            1.0,
            Params::new()
                .with("part", "flap")
                .with("scale", [-1.0, 1.0])
                .with("easing", "linear"),
        )
        .build()
        .unwrap()
        .output;
    let tracks = &scene.timeline().tracks;
    let (copy, original) = (
        &tracks["panel--part-flap--flip"],
        &tracks["panel--part-flap--unflipped"],
    );
    assert!(copy.pose_at(0.45).opacity < 0.01);
    assert!(copy.pose_at(0.55).opacity > 0.99);
    assert!(original.pose_at(0.45).opacity > 0.99);
    assert!(original.pose_at(0.55).opacity < 0.01);
    assert!(
        (copy.pose_at(0.75).scale_x - tracks["panel--part-flap"].pose_at(0.75).scale_x).abs()
            < 1e-9
    );
    let text = scene.timeline().root.to_string();
    assert!(position(&text, "panel-body") < position(&text, "panel--part-flap--flip"));
    assert!((scene.exit_state().instances["panel"].parts["flap"].scale_x + 1.0).abs() < 1e-9);
    let folded = SceneBuilder::new("folded", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(InstanceSpec::new("panel", "panel", [100.0, 200.0]).part(
            "flap",
            PartState {
                scale_x: -1.0,
                ..PartState::default()
            },
        ))
        .build()
        .unwrap()
        .output;
    let tracks = &folded.timeline().tracks;
    assert!(tracks["panel--part-flap--flip"].pose_at(0.0).opacity > 0.99);
    assert!(tracks["panel--part-flap--unflipped"].pose_at(0.0).opacity < 0.01);
}

#[test]
fn contain_preserves_a_released_leaf_and_moves_it_in_container_units() {
    let (mut registry, theme) = (registry(), theme());
    registry.register_asset(
        "plant",
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
              <path d="M20 60V10" stroke="role:ink"/>
              <g id="part-leaf"><path d="M20 30Q40 10 35 35Z" fill="role:ink"/></g>
              <circle id="anchor-pivot-leaf" cx="20" cy="30" r="1"/>
            </svg>"#,
        )
        .unwrap(),
    );
    let build = |contained: bool, moved: bool| {
        let mut builder =
            SceneBuilder::new("leaf", VIEW, Duration::from_secs(4), &registry, &theme)
                .instance_spec(InstanceSpec::new("plant", "plant", [210.0, 170.0]).scale(1.5))
                .instance_spec(InstanceSpec::new("jar", "jar", [200.0, 220.0]).scale(2.0))
                .step(
                    "tween",
                    &["plant"],
                    0.0,
                    0.5,
                    Params::new().with("part", "leaf").with("rotate", 25.0),
                );
        if contained {
            builder = builder.step("contain", &["leaf", "jar"], 1.0, 1.0, Params::new());
        }
        builder = builder.step(
            "release",
            &["plant"],
            1.0,
            1.0,
            Params::new().with("part", "leaf").with("as", "leaf"),
        );
        if moved {
            builder = builder
                .step(
                    "move",
                    &["leaf"],
                    1.5,
                    2.0,
                    Params::new().with("by", [3.0, 4.0]),
                )
                .step(
                    "move",
                    &["jar"],
                    2.5,
                    3.0,
                    Params::new().with("by", [30.0, 10.0]),
                );
        }
        builder.build().unwrap().output
    };
    let released = build(false, false);
    let contained = build(true, false);
    let before = &released.exit_state().instances["leaf"];
    let after = &contained.exit_state().instances["leaf"];
    assert!(near(after, before.x, before.y), "{before:?} {after:?}");
    assert!((after.rotate - before.rotate).abs() < 1e-6);
    assert!((after.scale_x - before.scale_x).abs() < 1e-6);
    assert!((after.scale_y - before.scale_y).abs() < 1e-6);
    assert_eq!(after.inside.as_deref(), Some("jar"));
    let tracks = &contained.timeline().tracks;
    assert_eq!(tracks["leaf"].pose_at(1.0 - 1e-6).opacity, 0.0);
    assert_eq!(tracks["leaf"].pose_at(1.0).opacity, 1.0);
    assert!(!tracks.contains_key("leaf--held1"));
    let text = contained.timeline().root.to_string();
    assert!(position(&text, "jar-back") < position(&text, "leaf"));
    assert!(position(&text, "leaf") < position(&text, "jar-front"));
    let moved = build(true, true);
    let after_move = &moved.exit_state().instances["leaf"];
    assert!(
        near(after_move, before.x + 36.0, before.y + 18.0),
        "{after_move:?}"
    );
}

#[test]
fn contain_visibility_switches_at_the_authored_instant_in_frames_and_css() {
    let (registry, theme) = (registry(), theme());
    let contained = SceneBuilder::new("hold", VIEW, Duration::from_secs(4), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance("leaf", "pebble", [190.0, 180.0])
        .step("contain", &["leaf", "jar"], 1.0, 1.0, Params::new())
        .build()
        .unwrap()
        .output;
    let options = svgoat::RenderCtx::default();
    let svg = svgoat::compile::animated(contained.timeline(), &options);
    let drawing = svgoat::xml::Element::parse(svg.as_str()).unwrap();
    let class = drawing
        .find("svgoat-leaf")
        .unwrap()
        .get("class")
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .replacen("svgoat-a", "svgoat-k", 1);
    let keyframes = svg
        .as_str()
        .split(&format!("@keyframes {class}o{{"))
        .nth(1)
        .unwrap();
    let keyframes = &keyframes[..keyframes.find("}}").unwrap()];
    assert!(keyframes.contains("0%{opacity:0}"), "{keyframes}");
    assert!(
        keyframes.contains("24.975%{opacity:0;animation-timing-function:steps(1,end)}"),
        "{keyframes}"
    );
    assert!(keyframes.contains("25%{opacity:1}"), "{keyframes}");
    let offsets: Vec<_> = keyframes
        .split('}')
        .filter_map(|frame| frame.split_once("%{").map(|(offset, _)| offset))
        .collect();
    assert!(offsets.windows(2).all(|pair| pair[0] != pair[1]));
    for (time, expected) in [(1.0 - 1e-6, "0"), (1.0, "1")] {
        let frame = svgoat::compile::frame(contained.timeline(), time, &options);
        let drawing = svgoat::xml::Element::parse(frame.as_str()).unwrap();
        assert_eq!(
            drawing
                .find("svgoat-leaf")
                .unwrap()
                .get("opacity")
                .unwrap_or("1"),
            expected
        );
    }
}

#[test]
fn contain_requires_two_distinct_targets_a_free_item_and_an_inside_anchor() {
    let (registry, theme) = (registry(), theme());
    for targets in [&[][..], &["jar"][..], &["pebble", "jar", "tray"][..]] {
        let error = SceneBuilder::new("hold", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance("jar", "jar", [200.0, 200.0])
            .step("contain", targets, 1.0, 1.0, Params::new())
            .build()
            .unwrap_err();
        assert!(
            matches!(error, BuildError::TargetCount { animation, got, expected, .. }
            if animation == "contain" && got == targets.len() && expected == "2")
        );
    }
    for inside in [false, true] {
        let item = InstanceSpec::new("pebble", "pebble", [0.0, 0.0]);
        let item = if inside {
            item.inside("jar")
        } else {
            item.attach("jar", "top")
        };
        let error = SceneBuilder::new("hold", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance("jar", "jar", [200.0, 200.0])
            .instance_spec(item)
            .step("contain", &["pebble", "jar"], 1.0, 1.0, Params::new())
            .build()
            .unwrap_err();
        assert!(error.to_string().contains("cannot contain"), "{error}");
        assert!(
            error.to_string().contains("attached or already inside"),
            "{error}"
        );
    }
    let error = SceneBuilder::new("hold", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("jar", "pebble", [200.0, 200.0])
        .instance("pebble", "pebble", [100.0, 200.0])
        .step("contain", &["pebble", "jar"], 1.0, 1.0, Params::new())
        .build()
        .unwrap_err();
    assert!(
        matches!(error, BuildError::MissingPart { animation, kind: "anchor", name, .. }
        if animation == "contain" && name == "inside")
    );
    let error = SceneBuilder::new("hold", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .step("contain", &["jar", "jar"], 1.0, 1.0, Params::new())
        .build()
        .unwrap_err();
    assert!(matches!(error, BuildError::AttachmentCycle { .. }));
}

#[test]
fn contain_checks_container_and_carrier_motion_only_at_the_transfer_instant() {
    let (registry, theme) = (registry(), theme());
    for target in ["jar", "carrier"] {
        for (start, end, refused) in [(0.5, 1.5, true), (0.0, 0.5, false), (1.5, 2.0, false)] {
            let result = SceneBuilder::new("hold", VIEW, Duration::from_secs(3), &registry, &theme)
                .instance("carrier", "jar", [200.0, 200.0])
                .instance_spec(InstanceSpec::new("jar", "jar", [0.0, 0.0]).attach("carrier", "top"))
                .instance("pebble", "pebble", [190.0, 150.0])
                .step("contain", &["pebble", "jar"], 1.0, 2.5, Params::new())
                .step(
                    "move",
                    &[target],
                    start,
                    end,
                    Params::new().with("by", [10.0, 0.0]),
                )
                .build();
            if refused {
                let error = result.unwrap_err().to_string();
                assert!(
                    error.contains("cannot contain") && error.contains("moves during"),
                    "{error}"
                );
            } else {
                result.unwrap();
            }
        }
    }
}

#[test]
fn contain_needs_no_mouth_and_preserves_an_authored_move_endpoint() {
    let (registry, theme) = (registry(), theme());
    let scene = SceneBuilder::new("hold", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("tray", "tray", [200.0, 200.0])
        .instance("pebble", "pebble", [100.0, 180.0])
        .step(
            "move",
            &["pebble"],
            0.0,
            1.0,
            Params::new().with("to", [190.0, 195.0]),
        )
        .step("contain", &["pebble", "tray"], 1.0, 1.0, Params::new())
        .build()
        .unwrap()
        .output;
    let exit = &scene.exit_state().instances["pebble"];
    assert!(near(exit, 190.0, 195.0), "{exit:?}");
    assert_eq!(exit.inside.as_deref(), Some("tray"));
}

#[test]
fn contain_can_swap_a_release_at_the_scene_start() {
    let (registry, theme) = (registry(), theme());
    let scene = SceneBuilder::new("hold", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("jar", "jar", [200.0, 200.0])
        .instance_spec(InstanceSpec::new("pebble", "pebble", [0.0, 0.0]).attach("jar", "top"))
        .step("contain", &["pebble", "jar"], 0.0, 0.0, Params::new())
        .step("release", &["pebble"], 0.0, 0.0, Params::new())
        .build()
        .unwrap()
        .output;
    let entry = &scene.entry_state().instances["pebble"];
    assert!(near(entry, 200.0, 140.0), "{entry:?}");
    assert_eq!(entry.inside.as_deref(), Some("jar"));
    assert_eq!(scene.timeline().tracks["pebble"].pose_at(0.0).opacity, 1.0);
}

#[test]
fn contain_requires_the_inside_anchor_part_to_stand_still() {
    let (registry, theme) = (registry(), theme());
    let error = SceneBuilder::new("hold", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance("cart", "cart", [200.0, 200.0])
        .instance("pebble", "pebble", [190.0, 180.0])
        .step("contain", &["pebble", "cart"], 1.0, 1.0, Params::new())
        .step(
            "tween",
            &["cart"],
            0.5,
            1.5,
            Params::new()
                .with("part", "bin")
                .with("translate", [10.0, 0.0]),
        )
        .build()
        .unwrap_err();
    assert!(matches!(error, BuildError::PlaceInto {
        animation: "contain", error: PlaceError::Moving(element), ..
    } if element == "cart--part-bin"));
}

#[test]
fn contain_precedes_moves_starting_at_the_same_instant() {
    let (registry, theme) = (registry(), theme());
    for contain_first in [true, false] {
        let mut builder =
            SceneBuilder::new("hold", VIEW, Duration::from_secs(4), &registry, &theme)
                .instance("jar", "jar", [200.0, 200.0])
                .instance("pebble", "pebble", [190.0, 150.0]);
        for contain in [contain_first, !contain_first] {
            builder = if contain {
                builder.step("contain", &["pebble", "jar"], 1.0, 1.0, Params::new())
            } else {
                builder.step(
                    "move",
                    &["pebble"],
                    1.0,
                    2.0,
                    Params::new().with("by", [5.0, 0.0]),
                )
            };
        }
        let scene = builder.build().unwrap().output;
        assert!(near(&scene.exit_state().instances["pebble"], 195.0, 150.0));
    }
}

#[test]
fn transfers_preserve_opacity_inside_a_faded_container() {
    let (registry, theme) = (registry(), theme());
    for animation in ["contain", "place-into"] {
        for (holder_opacity, item_opacity) in
            [(0.5, 0.5), (0.5, 0.25), (0.0, 0.0), (0.5, 1.0), (0.0, 1.0)]
        {
            let result = SceneBuilder::new("hold", VIEW, Duration::from_secs(4), &registry, &theme)
                .instance("jar", "jar", [200.0, 200.0])
                .instance("pebble", "pebble", [190.0, 150.0])
                .step(
                    "fade",
                    &["jar"],
                    0.0,
                    0.5,
                    Params::new().with("from", 1.0).with("to", holder_opacity),
                )
                .step(
                    "fade",
                    &["pebble"],
                    0.0,
                    0.5,
                    Params::new().with("from", 1.0).with("to", item_opacity),
                )
                .step(animation, &["pebble", "jar"], 1.0, 2.0, Params::new())
                .build();
            if item_opacity > holder_opacity {
                let error = result.unwrap_err().to_string();
                assert!(
                    error.contains("container is more transparent than the item"),
                    "{error}"
                );
            } else {
                let scene = result.unwrap().output;
                let tracks = &scene.timeline().tracks;
                let opacity =
                    tracks["pebble"].pose_at(2.0).opacity * tracks["jar"].pose_at(2.0).opacity;
                assert!(
                    (opacity - item_opacity).abs() < 1e-9,
                    "{animation} {opacity}"
                );
                assert!(scene.timeline().tracks["pebble"].pose_at(2.0).opacity <= 1.0);
            }
        }
    }
}

#[test]
fn contain_rejects_running_item_and_part_tweens_but_accepts_their_endpoint() {
    let (registry, theme) = (registry(), theme());
    for part in ["", "flap"] {
        for (end, accepted) in [(1.0, true), (2.0, false)] {
            let result = SceneBuilder::new("hold", VIEW, Duration::from_secs(4), &registry, &theme)
                .instance("jar", "jar", [200.0, 200.0])
                .instance("panel", "panel", [190.0, 150.0])
                .step(
                    "tween",
                    &["panel"],
                    0.0,
                    end,
                    Params::new().with("part", part).with("rotate", 90.0),
                )
                .step("contain", &["panel", "jar"], 1.0, 1.0, Params::new())
                .build();
            if accepted {
                result.unwrap();
            } else {
                let error = result.unwrap_err();
                assert!(
                    matches!(&error, BuildError::PlaceInto {
                    animation: "contain", error: PlaceError::Moving(element), ..
                } if element.starts_with("panel") && (part.is_empty() || element.ends_with("--part-flap"))),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn contain_and_release_keep_a_preceding_fade_until_the_hard_swap() {
    let (registry, theme) = (registry(), theme());
    for animation in ["contain", "release"] {
        let item = InstanceSpec::new("pebble", "pebble", [190.0, 150.0]);
        let item = if animation == "release" {
            item.attach("jar", "top")
        } else {
            item
        };
        let targets = if animation == "release" {
            &["pebble"][..]
        } else {
            &["pebble", "jar"][..]
        };
        let scene = SceneBuilder::new("hold", VIEW, Duration::from_secs(4), &registry, &theme)
            .instance("jar", "jar", [200.0, 200.0])
            .instance_spec(item)
            .step(
                "fade",
                &["pebble"],
                0.0,
                1.0,
                Params::new().with("from", 0.0).with("to", 1.0),
            )
            .step(animation, targets, 1.0, 1.0, Params::new())
            .build()
            .unwrap()
            .output;
        let options = svgoat::RenderCtx::default();
        let svg = svgoat::compile::animated(scene.timeline(), &options);
        let drawing = svgoat::xml::Element::parse(svg.as_str()).unwrap();
        let original = scene
            .timeline()
            .tracks
            .keys()
            .find(|name| name.starts_with("pebble--held"))
            .unwrap();
        let class = drawing
            .find(&format!("svgoat-{original}"))
            .unwrap()
            .get("class")
            .unwrap()
            .rsplit(' ')
            .next()
            .unwrap()
            .replacen("svgoat-a", "svgoat-k", 1);
        let frames = svg
            .as_str()
            .split(&format!("@keyframes {class}o{{"))
            .nth(1)
            .unwrap();
        let frames = &frames[..frames.find("}}").unwrap()];
        assert!(
            frames.contains("24.975%{opacity:1}"),
            "{animation} {frames}"
        );
        assert!(frames.contains("25%{opacity:0}"), "{frames}");
        let time = 0.9833;
        let sampled = scene.timeline().tracks[original].pose_at(time).opacity;
        assert!(sampled > 0.99);
        let css_opacity = keyframe_opacity(frames, time / 4.0);
        assert!(
            (sampled - css_opacity).abs() < 1.0 / 256.0,
            "{animation} {sampled} {css_opacity}"
        );
    }
}

/// Opacity the keyframes `frames` give at `progress` through the animation, eased as a browser
/// eases each keyframe towards the next.
fn keyframe_opacity(frames: &str, progress: f64) -> f64 {
    let keys: Vec<(f64, f64, svgoat::Easing)> = frames
        .split('}')
        .filter_map(|frame| {
            let (percent, rest) = frame.split_once("%{opacity:")?;
            let (opacity, timing) = rest
                .split_once(";animation-timing-function:")
                .unwrap_or((rest, "linear"));
            let easing = if timing == "linear" {
                svgoat::Easing::Linear
            } else {
                let points: Vec<f32> = timing
                    .strip_prefix("cubic-bezier(")
                    .and_then(|points| points.strip_suffix(')'))
                    .unwrap()
                    .split(',')
                    .map(|point| point.parse().unwrap())
                    .collect();
                svgoat::Easing::CubicBezier(points[0], points[1], points[2], points[3])
            };
            Some((
                percent.parse::<f64>().ok()? / 100.0,
                opacity.parse().ok()?,
                easing,
            ))
        })
        .collect();
    let pair = keys
        .windows(2)
        .find(|pair| pair[0].0 <= progress && progress < pair[1].0)
        .unwrap();
    let eased = pair[0]
        .2
        .apply((progress - pair[0].0) / (pair[1].0 - pair[0].0));
    pair[0].1 + eased * (pair[1].1 - pair[0].1)
}

#[test]
fn simultaneous_release_and_contain_omit_only_the_empty_free_interval() {
    let (mut registry, theme) = (registry(), theme());
    registry.register_asset(
        "plant",
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
          <path d="M20 60V10" stroke="role:ink"/>
          <g id="part-leaf"><rect x="20" y="20" width="10" height="10" fill="role:ink"/>
            <circle id="anchor-tag" cx="25" cy="25" r="1"/></g>
          <circle id="anchor-pivot-leaf" cx="20" cy="30" r="1"/>
        </svg>"#,
        )
        .unwrap(),
    );
    for (delay, omitted) in [(0.0, true), (1.0 / 30.0, false)] {
        let built = SceneBuilder::new("leaf", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance("plant", "plant", [200.0, 170.0])
            .instance("jar", "jar", [200.0, 220.0])
            .instance_spec(InstanceSpec::new("tag", "pebble", [0.0, 0.0]).attach("plant", "tag"))
            .instance_spec(
                InstanceSpec::new("hidden", "pebble", [100.0, 100.0]).pose(PartState {
                    opacity: 0.0,
                    ..PartState::default()
                }),
            )
            .step(
                "release",
                &["plant"],
                0.5,
                0.5,
                Params::new().with("part", "leaf").with("as", "leaf"),
            )
            .step(
                "contain",
                &["leaf", "jar"],
                0.5 + delay,
                0.5 + delay,
                Params::new(),
            )
            .build()
            .unwrap();
        let invisible: Vec<_> = built
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == svgoat::DiagnosticCode::NeverVisible)
            .map(|diagnostic| diagnostic.location.instance.as_deref().unwrap())
            .collect();
        assert_eq!(invisible, ["hidden"], "{delay}");
        let scene = built.output;
        let tracks = &scene.timeline().tracks;
        assert_eq!(tracks.contains_key("leaf--held1"), !omitted);
        assert_eq!(tracks.contains_key("tag--held2"), !omitted);
        let options = svgoat::RenderCtx::default();
        let svg = svgoat::compile::animated(scene.timeline(), &options);
        assert_eq!(svg.as_str().contains("leaf--held"), !omitted);
        assert_eq!(svg.as_str().contains("tag--held2"), !omitted);
        if !omitted {
            assert!(tracks["leaf--held1"].pose_at(0.5 + delay / 2.0).opacity > 0.99);
        }
        let exit = scene.exit_state();
        assert_eq!(exit.instances["leaf"].inside.as_deref(), Some("jar"));
        assert_eq!(exit.instances["tag"].parent.as_deref(), Some("leaf"));
    }
}

struct TranslateAtStart {
    part: bool,
}

impl svgoat::animation::Animation for TranslateAtStart {
    fn requirements(&self, _: &Params) -> svgoat::animation::Requirements {
        svgoat::animation::Requirements::exactly(vec![svgoat::animation::TargetReq::new("holder")])
    }

    fn params(&self) -> Vec<svgoat::animation::ParamSpec> {
        Vec::new()
    }

    fn apply(
        &self,
        context: &mut svgoat::animation::AnimationContext<'_>,
    ) -> Result<(), svgoat::animation::AnimError> {
        let target = if self.part {
            svgoat::animation::TargetPath::Part(0, "bin".to_owned())
        } else {
            svgoat::animation::TargetPath::Root(0)
        };
        context.change(
            target,
            svgoat::timeline::Prop::TranslateX,
            vec![svgoat::timeline::Key::new(context.start(), 10.0)],
        );
        Ok(())
    }
}

#[test]
fn transfers_check_the_final_holder_frame_at_the_start() {
    let (mut registry, theme) = (registry(), theme());
    registry.register_animation("translate-root", TranslateAtStart { part: false });
    registry.register_animation("translate-part", TranslateAtStart { part: true });
    for animation in ["contain", "place-into"] {
        for transfer_first in [false, true] {
            for container in ["jar", "cart"] {
                for (motion, start, end, refused) in [
                    ("fade", 1.0, 2.0, true),
                    ("move", 1.0, 2.0, true),
                    ("fade", 0.0, 1.0, false),
                    ("move", 0.0, 1.0, false),
                ] {
                    let mut builder =
                        SceneBuilder::new("hold", VIEW, Duration::from_secs(4), &registry, &theme)
                            .instance(container, container, [200.0, 200.0])
                            .instance("pebble", "pebble", [190.0, 150.0]);
                    for transfer in [transfer_first, !transfer_first] {
                        builder = if transfer {
                            builder.step(animation, &["pebble", container], 1.0, 3.0, Params::new())
                        } else {
                            builder.step(
                                if motion == "fade" {
                                    motion
                                } else if container == "cart" {
                                    "translate-part"
                                } else {
                                    "translate-root"
                                },
                                &[container],
                                start,
                                end,
                                if motion == "fade" {
                                    Params::new().with("from", 0.0).with("to", 1.0)
                                } else {
                                    Params::new()
                                },
                            )
                        };
                    }
                    let result = builder.build();
                    if refused
                        && !(animation == "place-into" && motion == "move" && !transfer_first)
                    {
                        let error = result.unwrap_err();
                        assert!(
                            matches!(
                                &error,
                                BuildError::PlaceInto {
                                    error: PlaceError::TransparentContainer,
                                    ..
                                }
                            ) && motion == "fade"
                                || matches!(&error, BuildError::PlaceInto { error: PlaceError::Moving(element), .. } if element == container)
                                    && motion == "move",
                            "{animation} {container} {error}"
                        );
                    } else {
                        assert_eq!(
                            result.unwrap().output.exit_state().instances["pebble"]
                                .inside
                                .as_deref(),
                            Some(container)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn contain_refuses_running_subtree_state_changes_and_accepts_the_endpoint() {
    let (registry, theme) = (registry(), theme());
    for attached in [false, true] {
        for (end, accepted) in [(1.0, true), (2.0, false)] {
            let label = InstanceSpec::new("label", "qr-label", [190.0, 150.0]).state("blank");
            let label = if attached {
                label.attach("carrier", "top")
            } else {
                label
            };
            let result = SceneBuilder::new("hold", VIEW, Duration::from_secs(3), &registry, &theme)
                .instance("jar", "jar", [200.0, 200.0])
                .instance("carrier", "jar", [190.0, 150.0])
                .instance_spec(label)
                .step(
                    "set-state",
                    &["label"],
                    0.0,
                    end,
                    Params::new().with("to", "coded"),
                )
                .step(
                    "contain",
                    &[if attached { "carrier" } else { "label" }, "jar"],
                    1.0,
                    1.0,
                    Params::new(),
                )
                .build();
            if accepted {
                assert_eq!(
                    result.unwrap().output.exit_state().instances["label"]
                        .state
                        .as_deref(),
                    Some("coded")
                );
            } else {
                let error = result.unwrap_err();
                assert!(
                    matches!(&error, BuildError::PlaceInto { animation: "contain", error: PlaceError::Moving(element), .. }
                        if element.starts_with("label") && element.ends_with("--state-coded")),
                    "{error}"
                );
            }
        }
    }
}

const BAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 4">
  <rect width="100" height="4" fill="role:accent"/>
  <circle id="anchor-origin" cx="50" cy="4" r="1"/>
</svg>"#;

/// A scene with a jar at `at` holding a bar 100 wide lying across it past its mouth.
fn barred(at: [f64; 2]) -> svgoat::Built<StandardScene> {
    let mut registry = registry();
    registry.register_asset("bar", SvgAsset::parse(BAR).unwrap());
    SceneBuilder::new("barred", VIEW, Duration::from_secs(1), &registry, &theme())
        .instance("jar", "jar", at)
        .instance_spec(InstanceSpec::new("bar", "bar", [0.0, -50.0]).inside("jar"))
        .build()
        .unwrap()
}

#[test]
fn contents_show_whole_where_they_stick_out_past_the_mouth() {
    let scene = barred([200.0, 200.0]).output;
    let frame = svgoat::compile::frame(scene.timeline(), 0.0, &svgoat::RenderCtx::default());
    let pixels = svgoat::render::Renderer::new()
        .rasterise(&frame, 400)
        .unwrap();
    let accent: f64 = pixels
        .pixels()
        .iter()
        .filter_map(|pixel| {
            let color = pixel.demultiply();
            (color.red().abs_diff(0xC6) < 12
                && color.green().abs_diff(0x28) < 12
                && color.blue().abs_diff(0x28) < 12)
                .then(|| f64::from(color.alpha()) / 255.0)
        })
        .sum();
    assert!((accent - 400.0).abs() < 40.0, "{accent}");
}

#[test]
fn contents_sticking_out_of_the_view_past_the_mouth_warn() {
    let warned = |at: [f64; 2]| {
        barred(at)
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds)
            .map(|diagnostic| diagnostic.location.instance.clone().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(warned([200.0, 200.0]), Vec::<String>::new());
    assert_eq!(warned([370.0, 200.0]), ["bar"]);
}
