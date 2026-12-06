//! Camera entry framings, steps, frame-unit strokes and joins.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use svgoat::camera::CAMERA_ID;
use svgoat::compile::{self, CAPTION_CLASS};
use svgoat::gallery::{Gallery, GalleryConfig};
use svgoat::manifest::Manifest;
use svgoat::playlist::{Entrance, Playlist};
use svgoat::state::{CameraState, DifferenceKind};
use svgoat::theme::{Role, ThemeSpec};
use svgoat::time::Easing;
use svgoat::timeline::Pose;
use svgoat::{
    BuildError, CameraError, CameraMove, Fade, FadeOut, Join, ParamValue, Params, Point, Rect,
    Reframe, Registry, RenderCtx, Scene, SceneBuilder, SequenceBuilder, StandardScene, SvgAsset,
    Theme,
};

/// A box whose origin is its bottom centre, so its box centre sits 10 units above it.
const BOX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
  <rect width="20" height="20" fill="role:paper" stroke="role:ink" stroke-width="2"/>
</svg>"#;

/// A box whose `anchor-focus` sits at its top left quarter.
const PIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
  <rect width="20" height="20" fill="role:ink"/>
  <circle id="anchor-focus" cx="5" cy="5" r="1"/>
</svg>"#;

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

/// Box centre of `item` placed at `[100, 200]`.
const ITEM: Point = Point::new(100.0, 190.0);

/// `anchor-focus` of `pin` placed at `[300, 100]`.
const FOCUS: Point = Point::new(295.0, 85.0);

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
    registry.register_asset("box", SvgAsset::parse(BOX).unwrap());
    registry.register_asset("pin", SvgAsset::parse(PIN).unwrap());
    registry
}

/// A 2 second scene holding `item` and `pin`.
fn builder<'a>(registry: &'a Registry, theme: &'a Theme) -> SceneBuilder<'a> {
    SceneBuilder::new("shot", VIEW, Duration::from_secs(2), registry, theme)
        .instance("item", "box", [100.0, 200.0])
        .instance("pin", "pin", [300.0, 100.0])
        .mark("dock", [250.0, 100.0])
}

fn camera_pose(scene: &dyn Scene, time: f64) -> Pose {
    scene.timeline().tracks[CAMERA_ID].pose_at(time)
}

/// Frame centre and zoom the camera track shows at `time`.
fn framing(scene: &dyn Scene, time: f64) -> (Point, f64) {
    let pose = camera_pose(scene, time);
    let zoom = pose.scale_x;
    let centre = VIEW.center();
    (
        Point::new(
            centre.x - pose.translate_x / zoom,
            centre.y - pose.translate_y / zoom,
        ),
        zoom,
    )
}

fn near(point: Point, expected: Point, tolerance: f64) -> bool {
    (point.x - expected.x).abs() < tolerance && (point.y - expected.y).abs() < tolerance
}

fn camera(x: f64, y: f64, zoom: f64) -> CameraState {
    CameraState { x, y, zoom }
}

#[test]
fn a_scene_opens_on_its_framing_and_clips_its_content_to_the_frame() {
    let (registry, theme) = (registry(), theme());
    let framed = builder(&registry, &theme)
        .camera("item", 2.0)
        .build()
        .unwrap()
        .output;
    assert_eq!(framed.entry_state().camera, Some(camera(100.0, 190.0, 2.0)));
    assert_eq!(framed.exit_state().camera, framed.entry_state().camera);
    let pose = camera_pose(&framed, 0.0);
    assert!((pose.scale_y - 2.0).abs() < 1e-9, "{pose:?}");
    let (centre, zoom) = framing(&framed, 1.0);
    assert!(near(centre, ITEM, 1e-9) && (zoom - 2.0).abs() < 1e-9);
    let svg = framed.render(&RenderCtx::default()).into_string();
    assert!(svg.contains("<clipPath"), "{svg}");
    assert!(svg.contains("clip-path=\"url(#"), "{svg}");
    let focused = builder(&registry, &theme)
        .camera("pin", 1.0)
        .build()
        .unwrap()
        .output;
    assert_eq!(
        focused.entry_state().camera,
        Some(camera(FOCUS.x, FOCUS.y, 1.0))
    );
    let whole = builder(&registry, &theme).build().unwrap().output;
    assert_eq!(whole.entry_state().camera, None);
    let json = serde_json::to_value(whole.entry_state()).unwrap();
    assert!(json.get("camera").is_none(), "{json}");
}

#[test]
fn a_camera_step_travels_its_via_points_to_frame_its_target() {
    let (registry, theme) = (registry(), theme());
    let moved = builder(&registry, &theme)
        .step(
            "camera",
            &["pin"],
            0.0,
            2.0,
            Params::new()
                .with("zoom", 2.0)
                .with("via", ParamValue::List(vec!["mark:dock".into()]))
                .with("easing", "linear"),
        )
        .build()
        .unwrap()
        .output;
    assert_eq!(moved.entry_state().camera, None);
    let exit = moved.exit_state().camera.unwrap();
    assert!(near(Point::new(exit.x, exit.y), FOCUS, 1e-6) && (exit.zoom - 2.0).abs() < 1e-9);
    let (start, _) = framing(&moved, 0.0);
    assert!(near(start, VIEW.center(), 1e-6), "{start:?}");
    let (_, halfway) = framing(&moved, 1.0);
    assert!((halfway - 1.5).abs() < 1e-6, "{halfway}");
    let closest = (0..=200)
        .map(|index| framing(&moved, f64::from(index) / 100.0).0)
        .map(|centre| (centre.x - 250.0).hypot(centre.y - 100.0))
        .fold(f64::INFINITY, f64::min);
    assert!(closest < 0.5, "{closest}");
}

#[test]
fn a_follow_keeps_the_offset_its_target_starts_with() {
    let (registry, theme) = (registry(), theme());
    for (framed, offset) in [
        ("item", Point::new(0.0, 0.0)),
        ("pin", Point::new(195.0, -105.0)),
    ] {
        let following = builder(&registry, &theme)
            .camera(framed, 2.0)
            .step(
                "move",
                &["item"],
                0.0,
                2.0,
                Params::new().with("to", [150.0, 250.0]),
            )
            .step(
                "camera",
                &["item"],
                0.0,
                2.0,
                Params::new().with("follow", true),
            )
            .build()
            .unwrap()
            .output;
        let item = &following.timeline().tracks["item"];
        for time in [0.0, 0.5, 1.0, 1.5, 2.0] {
            let moved = item.pose_at(time);
            let target = Point::new(
                ITEM.x + moved.translate_x + offset.x,
                ITEM.y + moved.translate_y + offset.y,
            );
            let (centre, zoom) = framing(&following, time);
            assert!(
                near(centre, target, 0.5),
                "{framed} {time} {centre:?} {target:?}"
            );
            assert!((zoom - 2.0).abs() < 1e-9);
        }
    }
}

/// Every `stroke-width` value in `svg`.
fn stroke_widths(svg: &str) -> Vec<f64> {
    svg.split("stroke-width=\"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn scaled_instance_overlays_keep_scene_stroke_widths() {
    let (registry, theme) = (registry(), theme());
    let scene = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(svgoat::InstanceSpec::new("item", "box", [100.0, 200.0]).scale(2.0))
        .step("pulse", &["item"], 0.0, 2.0, Params::new())
        .build()
        .unwrap()
        .output;
    let svg = scene.render(&RenderCtx::default()).into_string();
    assert!(stroke_widths(&svg).contains(&1.5), "{svg}");
    assert!(!stroke_widths(&svg).contains(&3.0), "{svg}");
}

#[test]
fn strokes_keep_their_scene_width_under_instance_scale_and_zoom() {
    let (registry, theme) = (registry(), theme());
    let scaled = |zoom: f64| {
        SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(svgoat::InstanceSpec::new("item", "box", [100.0, 200.0]).scale(2.0))
            .camera("item", zoom)
            .build()
            .unwrap()
            .output
    };
    let still = compile::frame(scaled(2.0).timeline(), 0.0, &RenderCtx::default()).into_string();
    let widths = stroke_widths(&still);
    assert!(widths.contains(&0.5), "{widths:?}");
    assert!(!widths.contains(&2.0), "{widths:?}");
    assert!(widths.contains(&0.25), "{widths:?}");
    let unzoomed = compile::frame(scaled(1.0).timeline(), 0.0, &RenderCtx::default()).into_string();
    assert!(stroke_widths(&unzoomed).contains(&1.0), "{unzoomed}");
    let zooming = builder(&registry, &theme)
        .step(
            "camera",
            &["item"],
            0.0,
            2.0,
            Params::new().with("zoom", 4.0),
        )
        .build()
        .unwrap()
        .output;
    let svg = zooming.render(&RenderCtx::default()).into_string();
    assert!(svg.contains("@property --svgoat-stroke"), "{svg}");
    assert!(svg.contains("var(--svgoat-stroke)"), "{svg}");
    assert!(stroke_widths(&svg).contains(&0.5), "{svg}");
    let start = compile::frame(zooming.timeline(), 0.0, &RenderCtx::default()).into_string();
    assert!(stroke_widths(&start).contains(&2.0), "{start}");
    assert!(!start.contains("var(--svgoat-stroke)"), "{start}");
}

#[test]
fn the_caption_stays_still_while_the_camera_moves() {
    let (registry, theme) = (registry(), theme());
    let scene = builder(&registry, &theme)
        .caption("S1", "Framed")
        .step(
            "camera",
            &["pin"],
            0.0,
            1.0,
            Params::new().with("zoom", 3.0),
        )
        .build()
        .unwrap()
        .output;
    let root = &scene.timeline().root;
    let mut inside = String::new();
    root.find(CAMERA_ID).unwrap().write(&mut inside);
    let mut whole = String::new();
    root.write(&mut whole);
    assert!(whole.contains(CAPTION_CLASS));
    assert!(!inside.contains(CAPTION_CLASS), "{inside}");
}

#[test]
fn a_continued_scene_keeps_the_framing_unless_it_names_its_own() {
    let (registry, theme) = (registry(), theme());
    let previous = builder(&registry, &theme)
        .step(
            "camera",
            &["pin"],
            0.0,
            1.0,
            Params::new().with("zoom", 2.0),
        )
        .seam(Duration::from_millis(200), Duration::from_millis(100))
        .build()
        .unwrap()
        .output;
    assert!(previous.seam().is_some());
    let differences = previous.entry_state().diff(previous.exit_state(), 0.5);
    assert_eq!(
        differences
            .iter()
            .map(|difference| difference.kind)
            .collect::<Vec<_>>(),
        [DifferenceKind::Camera]
    );
    let kept = SceneBuilder::new("next", VIEW, Duration::from_secs(1), &registry, &theme)
        .continues(&previous)
        .build()
        .unwrap()
        .output;
    assert_eq!(kept.entry_state().camera, previous.exit_state().camera);
    assert_eq!(previous.exit_state().diff(kept.entry_state(), 1e-6), []);
    let reframed = SceneBuilder::new("next", VIEW, Duration::from_secs(1), &registry, &theme)
        .continues(&previous)
        .camera("item", 1.5)
        .build()
        .unwrap()
        .output;
    assert_eq!(
        reframed.entry_state().camera,
        Some(camera(ITEM.x, ITEM.y, 1.5))
    );
}

#[test]
fn camera_steps_need_one_target_a_positive_zoom_and_no_overlap() {
    let (registry, theme) = (registry(), theme());
    let failure = |steps: &[(&[&str], f64, f64, Params)]| {
        let mut scene = builder(&registry, &theme);
        for (targets, start, end, params) in steps {
            scene = scene.step("camera", targets, *start, *end, params.clone());
        }
        scene.build().unwrap_err()
    };
    let camera_error = |step: Option<usize>, error: CameraError| BuildError::Camera {
        scene: "shot".to_owned(),
        step,
        error,
    };
    assert_eq!(
        failure(&[
            (&["pin"], 0.0, 1.0, Params::new()),
            (&["item"], 0.5, 1.5, Params::new()),
        ]),
        camera_error(Some(1), CameraError::Overlap)
    );
    assert_eq!(
        failure(&[(
            &["item"],
            0.0,
            1.0,
            Params::new()
                .with("follow", true)
                .with("via", ParamValue::List(vec![[1.0, 2.0].into()]))
        )]),
        camera_error(Some(0), CameraError::FollowVia)
    );
    for zoom in [0.0, -1.0] {
        assert_eq!(
            failure(&[(&["item"], 0.0, 1.0, Params::new().with("zoom", zoom))]),
            camera_error(Some(0), CameraError::Zoom(zoom))
        );
    }
    for (name, value) in [
        ("zoom", ParamValue::from("near")),
        ("follow", ParamValue::from(1.0)),
        ("via", ParamValue::from(1.0)),
        ("via", ParamValue::List(vec!["here".into()])),
        ("easing", ParamValue::from("wobbly")),
        ("easing", ParamValue::from(1.0)),
    ] {
        assert_eq!(
            failure(&[(&["item"], 0.0, 1.0, Params::new().with(name, value))]),
            camera_error(Some(0), CameraError::Param(name.to_owned()))
        );
    }
    assert!(matches!(
        failure(&[(&["item", "pin"], 0.0, 1.0, Params::new())]),
        BuildError::TargetCount { got: 2, .. }
    ));
    assert!(matches!(
        failure(&[(&["crane"], 0.0, 1.0, Params::new())]),
        BuildError::UnknownInstance { .. }
    ));
    assert_eq!(
        builder(&registry, &theme)
            .camera("crane", 1.0)
            .build()
            .unwrap_err(),
        camera_error(None, CameraError::UnknownTarget("crane".to_owned()))
    );
    assert_eq!(
        builder(&registry, &theme)
            .camera("item", 0.0)
            .build()
            .unwrap_err(),
        camera_error(None, CameraError::Zoom(0.0))
    );
}

/// `shot` then `next`, which continues it framing `item` at `zoom`.
fn pair(registry: &Registry, theme: &Theme, zoom: f64) -> (Arc<StandardScene>, Arc<StandardScene>) {
    let first = builder(registry, theme).build().unwrap().output;
    let second = SceneBuilder::new("next", VIEW, Duration::from_secs(1), registry, theme)
        .continues(&first)
        .camera("item", zoom)
        .build()
        .unwrap()
        .output;
    (Arc::new(first), Arc::new(second))
}

#[test]
fn a_camera_join_moves_the_framing_between_scenes() {
    let (registry, theme) = (registry(), theme());
    let (first, second) = pair(&registry, &theme, 2.0);
    let built = SequenceBuilder::new("loop")
        .scene(first.clone())
        .camera(second.clone(), CameraMove::new(Duration::from_secs(1)))
        .deny_warnings()
        .build()
        .unwrap();
    let sequence = built.output;
    assert_eq!(
        sequence.joins(),
        [Join::Camera(CameraMove::new(Duration::from_secs(1)))]
    );
    assert_eq!(sequence.offsets(), [0.0, 3.0]);
    let track = &sequence.timeline().tracks[&format!("s0-{CAMERA_ID}")];
    assert!((track.pose_at(2.0).scale_x - 1.0).abs() < 1e-9);
    let (end, entry) = (track.pose_at(3.0), camera_pose(second.as_ref(), 0.0));
    assert!((end.scale_x - 2.0).abs() < 1e-9, "{end:?}");
    assert!(
        (end.translate_x - entry.translate_x).abs() < 1e-9,
        "{end:?} {entry:?}"
    );
    assert!(
        (end.translate_y - entry.translate_y).abs() < 1e-9,
        "{end:?} {entry:?}"
    );
    let mut manifest = Manifest::default();
    manifest.add_playlist(&sequence);
    let value = serde_json::to_value(&manifest).unwrap();
    assert_eq!(value["playlists"][0]["cameras"], serde_json::json!([1.0]));
    let playlist = Playlist::from_sequence(&sequence);
    assert!(playlist.scenes[0].entrance.is_compared());
    let Entrance::Camera(clip) = &playlist.scenes[1].entrance else {
        panic!("{:?}", playlist.scenes[1].entrance);
    };
    assert!((clip.duration - 1.0).abs() < 1e-9);
    assert!(clip.svg.contains("@keyframes"), "{}", clip.svg);
    assert!(clip.svg.contains(CAMERA_ID), "{}", clip.svg);
    let plain = SequenceBuilder::new("loop")
        .scene(first.clone())
        .scene(second)
        .build()
        .unwrap();
    assert!(matches!(plain.output.joins(), [Join::Fade(_)]));
    assert!(
        plain.diagnostics[0].message.contains("Camera"),
        "{:?}",
        plain.diagnostics
    );
    let elsewhere = SceneBuilder::new("next", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance("item", "box", [10.0, 200.0])
        .camera("item", 2.0)
        .build()
        .unwrap()
        .output;
    let moved = SequenceBuilder::new("loop")
        .scene(first)
        .camera(Arc::new(elsewhere), CameraMove::new(Duration::from_secs(1)))
        .build()
        .unwrap();
    assert!(matches!(moved.output.joins(), [Join::Fade(_)]));
}

#[test]
fn a_late_camera_step_holds_the_framing_until_it_starts() {
    let (registry, theme) = (registry(), theme());
    let late = builder(&registry, &theme)
        .step(
            "camera",
            &["pin"],
            1.0,
            2.0,
            Params::new().with("zoom", 2.0),
        )
        .build()
        .unwrap()
        .output;
    let (held, zoom) = framing(&late, 0.9);
    assert!(
        near(held, VIEW.center(), 1e-6) && (zoom - 1.0).abs() < 1e-9,
        "{held:?} {zoom}"
    );
    let (end, zoom) = framing(&late, 2.0);
    assert!(
        near(end, FOCUS, 1e-6) && (zoom - 2.0).abs() < 1e-9,
        "{end:?} {zoom}"
    );
}

#[test]
fn a_camera_step_to_the_framing_it_holds_stays_put() {
    let (registry, theme) = (registry(), theme());
    let still = builder(&registry, &theme)
        .camera("item", 2.0)
        .step("camera", &["item"], 0.0, 1.0, Params::new())
        .build()
        .unwrap()
        .output;
    for index in 0..=20 {
        let (centre, zoom) = framing(&still, f64::from(index) / 10.0);
        assert!(
            near(centre, ITEM, 1e-9) && (zoom - 2.0).abs() < 1e-12,
            "{centre:?} {zoom}"
        );
    }
}

#[test]
fn a_camera_join_clip_holds_the_first_frame_of_the_next_scene() {
    let (registry, theme) = (registry(), theme());
    let gone = builder(&registry, &theme)
        .step("fade", &["item"], 0.0, 2.0, Params::new().with("to", 0.0))
        .build()
        .unwrap()
        .output;
    let back = SceneBuilder::new("next", VIEW, Duration::from_secs(1), &registry, &theme)
        .continues(&gone)
        .camera("pin", 2.0)
        .instance("late", "box", [200.0, 200.0])
        .step("fade", &["late"], 0.0, 1.0, Params::new().with("to", 1.0))
        .build()
        .unwrap()
        .output;
    let built = SequenceBuilder::new("return")
        .scene(Arc::new(gone))
        .camera(Arc::new(back), CameraMove::new(Duration::from_secs(1)))
        .deny_warnings()
        .build()
        .unwrap();
    let playlist = Playlist::from_sequence(&built.output);
    let clip = &playlist.scenes[1].entrance.lead().unwrap().svg;
    assert!(
        clip.contains(r#"<g id="next-move-late" opacity="0">"#),
        "{clip}"
    );
    let mut gallery = Gallery::new(GalleryConfig {
        title: "Camera".into(),
        issue_url: None,
        issue_template: None,
        player_url: None,
    });
    gallery.playlist(&built.output, &built.diagnostics).unwrap();
    let site = gallery.build();
    let index = site
        .files
        .iter()
        .find(|file| file.path == "index.html")
        .unwrap();
    let html = std::str::from_utf8(&index.contents).unwrap();
    assert!(html.contains("<li>shot · camera 1 s</li>"), "{html}");
}

#[test]
fn styled_and_pixel_strokes_match_numeric_strokes_during_zoom() {
    let theme = theme();
    let render = |width: &str| {
        let mut registry = registry();
        registry.register_asset(
            "box",
            SvgAsset::parse(&BOX.replace(r#"stroke-width="2""#, width)).unwrap(),
        );
        let scene = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(svgoat::InstanceSpec::new("item", "box", [100.0, 200.0]).scale(2.0))
            .camera("item", 2.0)
            .step(
                "camera",
                &["item"],
                0.0,
                2.0,
                Params::new().with("zoom", 4.0),
            )
            .build()
            .unwrap()
            .output;
        [
            compile::frame(scene.timeline(), 0.0, &RenderCtx::default()).into_string(),
            compile::frame(scene.timeline(), 1.0, &RenderCtx::default()).into_string(),
            scene.render(&RenderCtx::default()).into_string(),
        ]
    };
    let expected = render(r#"stroke-width="2""#);
    for width in [
        r#"style="stroke-width:2""#,
        r#"stroke-width="2px""#,
        r#"stroke-width="9" style="stroke-width:3;stroke-width:2px""#,
        r#"style="stroke-width:2px !important;stroke-width:9""#,
        r#"style="stroke-width:9!important;stroke-width:2px!important""#,
    ] {
        assert_eq!(render(width), expected, "{width}");
    }
}

#[test]
fn nested_camera_joins_keep_the_outgoing_scene_visible() {
    let (registry, theme) = (registry(), theme());
    let (first, second) = pair(&registry, &theme, 2.0);
    let inner = SequenceBuilder::new("inner")
        .scene(first)
        .build()
        .unwrap()
        .output;
    let outer = SequenceBuilder::new("outer")
        .scene(Arc::new(inner))
        .camera(second, CameraMove::new(Duration::from_secs(1)))
        .build()
        .unwrap()
        .output;
    assert_eq!(outer.offsets(), [0.0, 3.0]);
    let tracks = &outer.timeline().tracks;
    assert_eq!(tracks["s0"].pose_at(2.5).opacity, 1.0);
    assert_eq!(tracks["s0-s0"].pose_at(2.5).opacity, 1.0);
    assert_eq!(tracks["s1"].pose_at(2.5).opacity, 0.0);
    let zoom = tracks["s0-s0-camera--frame"].pose_at(2.5).scale_x;
    assert!(zoom > 1.0 && zoom < 2.0, "{zoom}");
}

#[test]
fn playlist_camera_clips_move_into_nested_sequences() {
    let (registry, theme) = (registry(), theme());
    let (first, second) = pair(&registry, &theme, 2.0);
    let inner = SequenceBuilder::new("inner")
        .scene(second)
        .build()
        .unwrap()
        .output;
    let outer = SequenceBuilder::new("outer")
        .scene(first)
        .camera(Arc::new(inner), CameraMove::new(Duration::from_secs(1)))
        .build()
        .unwrap()
        .output;
    let playlist = Playlist::from_sequence(&outer);
    let clip = &playlist.scenes[1].entrance.lead().unwrap().svg;
    assert!(clip.contains("@keyframes"), "{clip}");
    assert!(clip.contains("s0-camera--frame"), "{clip}");
}

#[test]
fn stroke_normalisation_preserves_other_units_and_style_properties() {
    for width in ["20%", "2em"] {
        let asset = SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" stroke-width="{width}"><rect width="20" height="20" stroke-width="9" style="fill:none;stroke-width:{width};stroke:black"/></svg>"#
        )).unwrap();
        let root = svgoat::Asset::render(&asset);
        assert_eq!(root.get("stroke-width"), Some(width));
        let shape = root.elements().next().unwrap();
        assert_eq!(shape.get("stroke-width"), Some(width));
        assert_eq!(shape.get("style"), Some("fill:none;stroke:black"));
    }
}

#[test]
fn a_camera_join_moves_on_its_easing() {
    let (registry, theme) = (registry(), theme());
    let (first, second) = pair(&registry, &theme, 2.0);
    let closing = Easing::CubicBezier(0.65, 0.0, 0.35, 1.0);
    let joined = |easing: &Easing| {
        SequenceBuilder::new("loop")
            .scene(first.clone())
            .camera(
                second.clone(),
                CameraMove {
                    duration: Duration::from_millis(800),
                    easing: easing.clone(),
                },
            )
            .build()
            .unwrap()
            .output
    };
    for easing in [&Easing::SMOOTH, &closing] {
        let sequence = joined(easing);
        let track = &sequence.timeline().tracks[&format!("s0-{CAMERA_ID}")];
        let zoom = track.pose_at(2.2).scale_x;
        let expected = 1.0 + easing.apply(0.25);
        assert!(
            (zoom - expected).abs() < 1e-6,
            "{easing:?} {zoom} {expected}"
        );
    }
    let clip = |easing: &Easing| {
        Playlist::from_sequence(&joined(easing)).scenes[1]
            .entrance
            .lead()
            .unwrap()
            .svg
            .clone()
    };
    assert_ne!(clip(&Easing::SMOOTH), clip(&closing));
}

/// `shot`, then `close`, which draws a box at half size where a framing at zoom 2 centred on
/// (250, 125) shows it over the `item` of `shot`.
fn reframed_pair(registry: &Registry, theme: &Theme) -> (Arc<StandardScene>, Arc<StandardScene>) {
    let wide = builder(registry, theme).build().unwrap().output;
    let close = SceneBuilder::new("close", VIEW, Duration::from_secs(1), registry, theme)
        .instance_spec(svgoat::InstanceSpec::new("small", "box", [200.0, 150.0]).scale(0.5))
        .build()
        .unwrap()
        .output;
    (Arc::new(wide), Arc::new(close))
}

/// A reframe into `close` through a framing at `zoom` centred on (250, 125), fading out `fading`
/// over half a second.
fn reframe(zoom: f64, fading: &[&str]) -> Reframe {
    Reframe {
        to: None,
        from: Some(camera(250.0, 125.0, zoom)),
        camera: CameraMove::new(Duration::from_secs(1)),
        fade_out: (!fading.is_empty()).then(|| FadeOut {
            instances: fading
                .iter()
                .map(|instance| (*instance).to_owned())
                .collect(),
            fade: Fade {
                duration: Duration::from_millis(500),
                easing: Easing::Linear,
            },
        }),
    }
}

#[test]
fn a_reframe_fades_out_switches_and_moves_from_its_framing() {
    let (registry, theme) = (registry(), theme());
    let (wide, close) = reframed_pair(&registry, &theme);
    let joined = reframe(2.0, &["pin"]);
    let built = SequenceBuilder::new("closer")
        .scene(wide)
        .reframe(close, joined.clone())
        .deny_warnings()
        .build()
        .unwrap();
    let sequence = &built.output;
    assert_eq!(sequence.joins(), [Join::Reframe(joined)]);
    assert_eq!(sequence.offsets(), [0.0, 3.5]);
    let tracks = &sequence.timeline().tracks;
    let opacity = |id: &str, time: f64| tracks[id].pose_at(time).opacity;
    assert_eq!(opacity("s0-pin", 2.0), 1.0);
    assert!((opacity("s0-pin", 2.25) - 0.5).abs() < 1e-9);
    assert_eq!(opacity("s0-pin", 2.5), 0.0);
    assert_eq!(opacity("s0-item", 2.5), 1.0);
    assert_eq!((opacity("s0", 2.49), opacity("s1", 2.49)), (1.0, 0.0));
    assert_eq!((opacity("s0", 2.51), opacity("s1", 2.51)), (0.0, 1.0));
    let entering = &tracks[&format!("s1-{CAMERA_ID}")];
    let framed = |time: f64| {
        let pose = entering.pose_at(time);
        let centre = VIEW.center();
        (
            Point::new(
                centre.x - pose.translate_x / pose.scale_x,
                centre.y - pose.translate_y / pose.scale_x,
            ),
            pose.scale_x,
            pose.stroke,
        )
    };
    let (centre, zoom, stroke) = framed(2.5);
    assert!(
        near(centre, Point::new(250.0, 125.0), 1e-9) && (zoom - 2.0).abs() < 1e-9,
        "{centre:?} {zoom}"
    );
    assert!((stroke - 0.5).abs() < 1e-9, "{stroke}");
    let (_, zoom, _) = framed(3.0);
    let expected = 2.0 - Easing::SMOOTH.apply(0.5);
    assert!((zoom - expected).abs() < 1e-9, "{zoom} {expected}");
    let (centre, zoom, _) = framed(3.5);
    assert!(
        near(centre, VIEW.center(), 1e-9) && (zoom - 1.0).abs() < 1e-9,
        "{centre:?} {zoom}"
    );

    let mut manifest = Manifest::default();
    manifest.add_playlist(sequence);
    let value = serde_json::to_value(&manifest).unwrap();
    assert_eq!(
        value["playlists"][0]["reframes"],
        serde_json::json!([{
            "to": null,
            "from": { "x": 250.0, "y": 125.0, "zoom": 2.0 },
            "camera": 1.0,
            "fade_out": ["pin"],
            "fade_out_seconds": 0.5
        }])
    );
    let playlist = Playlist::from_sequence(sequence);
    let Entrance::Reframe(clip) = &playlist.scenes[1].entrance else {
        panic!("{:?}", playlist.scenes[1].entrance);
    };
    assert!((clip.duration - 1.5).abs() < 1e-9);
    assert!(clip.svg.contains("@keyframes"), "{}", clip.svg);
    assert!(
        clip.svg.contains(r#"id="close-move-s0-pin""#),
        "{}",
        clip.svg
    );
    assert!(
        clip.svg
            .contains(&format!(r#"id="close-move-s1-{CAMERA_ID}""#)),
        "{}",
        clip.svg
    );
    assert_eq!(
        serde_json::to_value(&playlist).unwrap()["scenes"][1]["entrance"]["kind"],
        "reframe"
    );
    assert_eq!(
        gallery_item(&built, "shot"),
        "<li>shot · reframe from (250.0, 125.0) ×2.00 in 1 s after fading out pin in 0.5 s</li>"
    );
}

#[test]
fn a_reframe_without_fade_out_switches_when_the_outgoing_scene_ends() {
    let (registry, theme) = (registry(), theme());
    let (wide, close) = reframed_pair(&registry, &theme);
    let unfaded = SequenceBuilder::new("cut-in")
        .scene(wide)
        .reframe(close, reframe(2.0, &[]))
        .build()
        .unwrap();
    assert_eq!(unfaded.output.offsets(), [0.0, 3.0]);
    let playlist = Playlist::from_sequence(&unfaded.output);
    assert!(playlist.scenes[0].entrance.lead().is_none());
    assert!((playlist.scenes[1].entrance.lead().unwrap().duration - 1.0).abs() < 1e-9);
    assert_eq!(
        gallery_item(&unfaded, "shot"),
        "<li>shot · reframe from (250.0, 125.0) ×2.00 in 1 s</li>"
    );
}

#[test]
fn a_reframe_fades_out_instances_of_a_nested_outgoing_sequence() {
    let (registry, theme) = (registry(), theme());
    let (_, close) = reframed_pair(&registry, &theme);
    let wide = builder(&registry, &theme)
        .step("fade", &["pin"], 0.0, 2.0, Params::new().with("to", 0.5))
        .build()
        .unwrap()
        .output;
    let inner = SequenceBuilder::new("inner")
        .scene(Arc::new(wide))
        .build()
        .unwrap()
        .output;
    let outer = SequenceBuilder::new("outer")
        .scene(Arc::new(inner))
        .reframe(close, reframe(2.0, &["pin"]))
        .build()
        .unwrap()
        .output;
    let tracks = &outer.timeline().tracks;
    assert!((tracks["s0-s0-pin"].pose_at(2.25).opacity - 0.25).abs() < 1e-9);
    assert_eq!(tracks["s0-s0-pin"].pose_at(2.5).opacity, 0.0);
    assert_eq!(tracks["s0-s0-item"].pose_at(2.5).opacity, 1.0);
}

#[test]
fn a_reframe_needs_a_drawable_framing_and_instances_the_outgoing_scene_ends_with() {
    let (registry, theme) = (registry(), theme());
    let (wide, close) = reframed_pair(&registry, &theme);
    let attempt = |reframe: Reframe| {
        SequenceBuilder::new("closer")
            .scene(wide.clone())
            .reframe(close.clone(), reframe)
            .build()
            .err()
    };
    assert_eq!(
        attempt(reframe(0.0, &[])),
        Some(BuildError::ReframeFraming {
            from: "shot".into(),
            to: "close".into(),
            framing: camera(250.0, 125.0, 0.0),
        })
    );
    let mut unbounded = reframe(2.0, &[]);
    unbounded.from = Some(camera(f64::INFINITY, 125.0, 2.0));
    assert!(matches!(
        attempt(unbounded),
        Some(BuildError::ReframeFraming { .. })
    ));
    let flat = camera(100.0, 190.0, -1.0);
    assert_eq!(
        attempt(Reframe {
            to: Some(flat),
            ..reframe(2.0, &[])
        }),
        Some(BuildError::ReframeFraming {
            from: "shot".into(),
            to: "close".into(),
            framing: flat,
        })
    );
    assert_eq!(
        attempt(Reframe {
            from: None,
            ..reframe(2.0, &[])
        }),
        Some(BuildError::ReframeWithoutFraming {
            from: "shot".into(),
            to: "close".into(),
        })
    );
    assert_eq!(
        attempt(reframe(2.0, &["pin", "small"])),
        Some(BuildError::UnknownFadeOut {
            from: "shot".into(),
            to: "close".into(),
            instance: "small".into(),
        })
    );
}

#[cfg(feature = "render")]
#[test]
fn a_reframe_seam_compares_the_faded_last_frame_with_the_stated_framing() {
    let (registry, theme) = (registry(), theme());
    let (wide, close) = reframed_pair(&registry, &theme);
    let renderer = svgoat::render::Renderer::new();
    let difference = |reframe: Reframe| {
        renderer
            .reframe_difference(wide.as_ref(), close.as_ref(), &reframe, 400)
            .unwrap()
    };
    let matched = difference(reframe(2.0, &["pin"]));
    let unfaded = difference(reframe(2.0, &[]));
    let off = difference(reframe(2.1, &["pin"]));
    assert!(matched < 1e-3, "{matched}");
    assert!(unfaded > 1e-3, "{unfaded}");
    assert!(off > 1e-3, "{off}");
}

/// `shot`, then `big`, which draws a box at twice the size where a framing at zoom 2 centred on
/// (100, 190) shows the `item` of `shot`.
fn closing_pair(registry: &Registry, theme: &Theme) -> (Arc<StandardScene>, Arc<StandardScene>) {
    let wide = builder(registry, theme).build().unwrap().output;
    let big = SceneBuilder::new("big", VIEW, Duration::from_secs(1), registry, theme)
        .instance_spec(svgoat::InstanceSpec::new("large", "box", [200.0, 170.0]).scale(2.0))
        .build()
        .unwrap()
        .output;
    (Arc::new(wide), Arc::new(big))
}

/// A reframe into `big` that closes in on a framing of `shot` at `zoom` centred on (100, 190),
/// fading out `fading` over half a second.
fn closing(zoom: f64, fading: &[&str]) -> Reframe {
    Reframe {
        to: Some(camera(100.0, 190.0, zoom)),
        from: None,
        ..reframe(zoom, fading)
    }
}

/// Frame centre, zoom and stroke scale camera track `id` of `scene` shows at `time`.
fn shown(scene: &dyn Scene, id: &str, time: f64) -> (Point, f64, f64) {
    let pose = scene.timeline().tracks[id].pose_at(time);
    let centre = VIEW.center();
    (
        Point::new(
            centre.x - pose.translate_x / pose.scale_x,
            centre.y - pose.translate_y / pose.scale_x,
        ),
        pose.scale_x,
        pose.stroke,
    )
}

/// The `index.html` list item naming `scene` in the gallery of `built`.
fn gallery_item(built: &svgoat::Built<svgoat::Sequence>, scene: &str) -> String {
    let mut gallery = Gallery::new(GalleryConfig {
        title: "Camera".into(),
        issue_url: None,
        issue_template: None,
        player_url: None,
    });
    gallery.playlist(&built.output, &built.diagnostics).unwrap();
    let site = gallery.build();
    let index = site
        .files
        .iter()
        .find(|file| file.path == "index.html")
        .unwrap();
    let html = std::str::from_utf8(&index.contents).unwrap();
    let start = html.find(&format!("<li>{scene}")).unwrap();
    let end = start + html[start..].find("</li>").unwrap();
    html[start..end + "</li>".len()].to_owned()
}

#[test]
fn a_closing_reframe_fades_out_moves_over_the_outgoing_scene_and_switches() {
    let (registry, theme) = (registry(), theme());
    let (wide, big) = closing_pair(&registry, &theme);
    let joined = closing(2.0, &["pin"]);
    let built = SequenceBuilder::new("closer")
        .scene(wide)
        .reframe(big, joined.clone())
        .deny_warnings()
        .build()
        .unwrap();
    let sequence = &built.output;
    assert_eq!(sequence.joins(), [Join::Reframe(joined)]);
    assert_eq!(sequence.offsets(), [0.0, 3.5]);
    let tracks = &sequence.timeline().tracks;
    let opacity = |id: &str, time: f64| tracks[id].pose_at(time).opacity;
    assert!((opacity("s0-pin", 2.25) - 0.5).abs() < 1e-9);
    assert_eq!(opacity("s0-pin", 2.5), 0.0);
    assert_eq!((opacity("s0", 3.49), opacity("s1", 3.49)), (1.0, 0.0));
    assert_eq!((opacity("s0", 3.51), opacity("s1", 3.51)), (0.0, 1.0));
    let outgoing = format!("s0-{CAMERA_ID}");
    let (centre, zoom, _) = shown(sequence, &outgoing, 2.5);
    assert!(
        near(centre, VIEW.center(), 1e-9) && (zoom - 1.0).abs() < 1e-9,
        "{centre:?} {zoom}"
    );
    let (_, zoom, _) = shown(sequence, &outgoing, 3.0);
    let expected = 1.0 + Easing::SMOOTH.apply(0.5);
    assert!((zoom - expected).abs() < 1e-9, "{zoom} {expected}");
    let (centre, zoom, stroke) = shown(sequence, &outgoing, 3.5);
    assert!(
        near(centre, Point::new(100.0, 190.0), 1e-9) && (zoom - 2.0).abs() < 1e-9,
        "{centre:?} {zoom}"
    );
    assert!((stroke - 0.5).abs() < 1e-9, "{stroke}");
    let (centre, zoom, _) = shown(sequence, &format!("s1-{CAMERA_ID}"), 3.5);
    assert!(
        near(centre, VIEW.center(), 1e-9) && (zoom - 1.0).abs() < 1e-9,
        "{centre:?} {zoom}"
    );

    let mut manifest = Manifest::default();
    manifest.add_playlist(sequence);
    let value = serde_json::to_value(&manifest).unwrap();
    assert_eq!(
        value["playlists"][0]["reframes"],
        serde_json::json!([{
            "to": { "x": 100.0, "y": 190.0, "zoom": 2.0 },
            "from": null,
            "camera": 1.0,
            "fade_out": ["pin"],
            "fade_out_seconds": 0.5
        }])
    );
    let playlist = Playlist::from_sequence(sequence);
    let Entrance::Reframe(clip) = &playlist.scenes[1].entrance else {
        panic!("{:?}", playlist.scenes[1].entrance);
    };
    assert!((clip.duration - 1.5).abs() < 1e-9);
    assert!(clip.svg.contains(r#"id="big-move-pin""#), "{}", clip.svg);
    assert!(
        clip.svg.contains(&format!(r#"id="big-move-{CAMERA_ID}""#)),
        "{}",
        clip.svg
    );
    assert_eq!(
        gallery_item(&built, "shot"),
        "<li>shot · reframe to (100.0, 190.0) ×2.00 in 1 s after fading out pin in 0.5 s</li>"
    );
}

#[test]
fn a_reframe_with_both_framings_moves_over_each_scene_around_the_switch() {
    let (registry, theme) = (registry(), theme());
    let (wide, close) = reframed_pair(&registry, &theme);
    let joined = Reframe {
        to: Some(camera(100.0, 190.0, 2.0)),
        ..reframe(2.0, &[])
    };
    let built = SequenceBuilder::new("through")
        .scene(wide)
        .reframe(close, joined)
        .build()
        .unwrap();
    let sequence = &built.output;
    assert_eq!(sequence.offsets(), [0.0, 4.0]);
    let opacity = |id: &str, time: f64| sequence.timeline().tracks[id].pose_at(time).opacity;
    assert_eq!((opacity("s0", 2.99), opacity("s1", 2.99)), (1.0, 0.0));
    assert_eq!((opacity("s0", 3.01), opacity("s1", 3.01)), (0.0, 1.0));
    let (centre, zoom, _) = shown(sequence, &format!("s0-{CAMERA_ID}"), 3.0);
    assert!(
        near(centre, Point::new(100.0, 190.0), 1e-9) && (zoom - 2.0).abs() < 1e-9,
        "{centre:?} {zoom}"
    );
    let entering = format!("s1-{CAMERA_ID}");
    let (centre, zoom, _) = shown(sequence, &entering, 3.0);
    assert!(
        near(centre, Point::new(250.0, 125.0), 1e-9) && (zoom - 2.0).abs() < 1e-9,
        "{centre:?} {zoom}"
    );
    let (centre, zoom, _) = shown(sequence, &entering, 4.0);
    assert!(
        near(centre, VIEW.center(), 1e-9) && (zoom - 1.0).abs() < 1e-9,
        "{centre:?} {zoom}"
    );
    let playlist = Playlist::from_sequence(sequence);
    let clip = playlist.scenes[1].entrance.lead().unwrap();
    assert!((clip.duration - 2.0).abs() < 1e-9);
    assert!(
        clip.svg
            .contains(&format!(r#"id="close-move-s0-{CAMERA_ID}""#)),
        "{}",
        clip.svg
    );
    assert!(
        clip.svg
            .contains(&format!(r#"id="close-move-s1-{CAMERA_ID}""#)),
        "{}",
        clip.svg
    );
    assert_eq!(
        gallery_item(&built, "shot"),
        "<li>shot · reframe to (100.0, 190.0) ×2.00 in 1 s, from (250.0, 125.0) ×2.00 in 1 s</li>"
    );
}

#[cfg(feature = "render")]
#[test]
fn a_closing_reframe_seam_compares_the_closed_in_last_frame_with_the_next_first_frame() {
    let (registry, theme) = (registry(), theme());
    let (wide, big) = closing_pair(&registry, &theme);
    let renderer = svgoat::render::Renderer::new();
    let difference = |zoom: f64| {
        renderer
            .reframe_difference(wide.as_ref(), big.as_ref(), &closing(zoom, &["pin"]), 400)
            .unwrap()
    };
    let matched = difference(2.0);
    let off = difference(2.1);
    let wide_open = difference(1.0);
    assert!(matched < 1e-3, "{matched}");
    assert!(off > 1e-3, "{off}");
    assert!(wide_open > 1e-3, "{wide_open}");
}
