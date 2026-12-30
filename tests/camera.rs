//! Camera entry framings, steps, frame-unit strokes and joins.

use std::sync::Arc;
use std::time::Duration;
use svgoat_test_support::theme::DEFAULT as THEME;

use svgoat::camera::{CAMERA_ID, FIXED_ID, FOLLOW_ID};
use svgoat::compile::{self, CAPTION_CLASS};
use svgoat::gallery::{Gallery, GalleryConfig};
use svgoat::manifest::Manifest;
use svgoat::playlist::{Entrance, Playlist};
use svgoat::state::{CameraState, DifferenceKind, PartState};
use svgoat::time::Easing;
use svgoat::timeline::Pose;
use svgoat::{
    BuildError, CameraError, CameraMove, DiagnosticCode, Dissolve, Fade, FadeOut, InstanceSpec,
    Join, MoveFade, MoveFadeOut, ParamValue, Params, Point, Rect, Reframe, Registry, RenderCtx,
    Scene, SceneBuilder, SequenceBuilder, StandardScene, SvgAsset, Theme,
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

const SQUARE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
  <rect width="10" height="10" fill="role:ink"/>
  <circle id="anchor-origin" cx="0" cy="0" r="1"/>
</svg>"#;

const OUTLINE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
  <rect width="10" height="10" fill="none" stroke="role:ink" stroke-width="2"/>
  <circle id="anchor-origin" cx="0" cy="0" r="1"/>
</svg>"#;

const TRAY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 10">
  <rect width="40" height="10" fill="role:paper" stroke="role:ink"/>
  <circle id="anchor-inside" cx="20" cy="5" r="1"/>
</svg>"#;

const RIG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 300">
  <circle id="anchor-origin" cx="0" cy="0" r="0"/>
  <circle id="anchor-focus" cx="200" cy="150" r="0"/>
</svg>"#;

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

/// Box centre of `item` placed at `[100, 200]`.
const ITEM: Point = Point::new(100.0, 190.0);

/// `anchor-focus` of `pin` placed at `[300, 100]`.
const FOCUS: Point = Point::new(295.0, 85.0);

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("box", SvgAsset::parse(BOX).unwrap());
    registry.register_asset("pin", SvgAsset::parse(PIN).unwrap());
    registry.register_asset("square", SvgAsset::parse(SQUARE).unwrap());
    registry.register_asset("outline", SvgAsset::parse(OUTLINE).unwrap());
    registry.register_asset("tray", SvgAsset::parse(TRAY).unwrap());
    registry.register_asset("rig", SvgAsset::parse(RIG).unwrap());
    registry
}

/// A 2 second scene holding `item` and `pin`.
fn builder<'a>(registry: &'a Registry, theme: &'a Theme) -> SceneBuilder<'a> {
    SceneBuilder::new("shot", VIEW, Duration::from_secs(2), registry, theme)
        .scene("item", "box", [100.0, 200.0])
        .scene("pin", "pin", [300.0, 100.0])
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
    let (registry, theme) = (registry(), THEME.build());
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
fn only_instances_that_paint_are_noted_as_never_visible() {
    let (registry, theme) = (registry(), THEME.build());
    let built = builder(&registry, &theme)
        .scene("rig", "rig", [0.0, 0.0])
        .instance_spec(
            InstanceSpec::scene("hidden", "box", [200.0, 200.0]).pose(PartState {
                opacity: 0.0,
                ..PartState::default()
            }),
        )
        .scene("far", "box", [1000.0, 1000.0])
        .camera("rig", 1.0)
        .build()
        .unwrap();
    let found: Vec<_> = built
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            matches!(
                diagnostic.code,
                DiagnosticCode::NeverVisible | DiagnosticCode::OutOfBounds
            )
        })
        .map(|diagnostic| (diagnostic.code, diagnostic.location.instance.as_deref()))
        .collect();
    assert_eq!(
        found,
        [
            (DiagnosticCode::NeverVisible, Some("hidden")),
            (DiagnosticCode::OutOfBounds, Some("far")),
            (DiagnosticCode::NeverVisible, Some("far")),
        ]
    );
}

#[test]
fn a_camera_step_travels_its_via_points_to_frame_its_target() {
    let (registry, theme) = (registry(), THEME.build());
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
        .map(|centre| libm::hypot(centre.x - 250.0, centre.y - 100.0))
        .fold(f64::INFINITY, libm::fminimum_num);
    assert!(closest < 0.5, "{closest}");
}

#[test]
fn a_follow_keeps_the_offset_its_target_starts_with() {
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
    let scene = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(svgoat::InstanceSpec::scene("item", "box", [100.0, 200.0]).scale(2.0))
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
    let (registry, theme) = (registry(), THEME.build());
    let scaled = |zoom: f64| {
        SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(svgoat::InstanceSpec::scene("item", "box", [100.0, 200.0]).scale(2.0))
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
    assert!(svg.contains("@property --"), "{svg}");
    assert!(svg.contains("var(--"), "{svg}");
    assert!(stroke_widths(&svg).contains(&0.5), "{svg}");
    let start = compile::frame(zooming.timeline(), 0.0, &RenderCtx::default()).into_string();
    assert!(stroke_widths(&start).contains(&2.0), "{start}");
    assert!(!start.contains("stroke-width:calc("), "{start}");
}

/// `stroke-width` of the first `<rect>` inside element `id` of `svg`, rendered with the default
/// prefix, and whether an animated stroke factor drives it.
fn rect_stroke(svg: &str, id: &str) -> (f64, bool) {
    let root = svgoat::xml::Element::parse(svg).unwrap();
    let mut found = None;
    let prefixed = format!("{}{id}", RenderCtx::default().prefix);
    root.find(&prefixed).unwrap().walk(&mut |element| {
        if element.name == "rect" && found.is_none() {
            found = Some((
                element.get("stroke-width").unwrap().parse().unwrap(),
                element
                    .get("style")
                    .is_some_and(|style| style.contains("stroke-width:calc(")),
            ));
        }
    });
    found.unwrap()
}

#[test]
fn strokes_that_follow_the_size_grow_with_the_instance_and_the_zoom() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(
            svgoat::InstanceSpec::scene("small", "box", [100.0, 200.0])
                .scale(0.5)
                .strokes_follow_size(),
        )
        .instance_spec(svgoat::InstanceSpec::scene("kept", "box", [140.0, 200.0]).scale(0.5))
        .camera("small", 2.0)
        .step(
            "camera",
            &["small"],
            0.0,
            2.0,
            Params::new().with("zoom", 4.0),
        )
        .build()
        .unwrap()
        .output;
    for time in [0.0, 1.0, 2.0] {
        let (_, zoom) = framing(&scene, time);
        let frame = compile::frame(scene.timeline(), time, &RenderCtx::default()).into_string();
        assert_eq!(rect_stroke(&frame, "small").0, 2.0, "{time}");
        let kept = rect_stroke(&frame, "kept").0 * 0.5 * zoom;
        assert!((kept - 2.0).abs() < 1e-3, "{time}: {kept}");
    }
    let svg = compile::animated(scene.timeline(), &RenderCtx::default()).into_string();
    assert_eq!(rect_stroke(&svg, "small"), (2.0, false));
    assert!(rect_stroke(&svg, "kept").1, "{svg}");
}

#[test]
fn what_rides_on_a_size_following_instance_keeps_its_own_strokes() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(
            svgoat::InstanceSpec::scene("pin", "pin", [100.0, 200.0])
                .scale(0.5)
                .strokes_follow_size(),
        )
        .instance_spec(
            svgoat::InstanceSpec::scene("kept", "box", [0.0, 0.0]).attach("pin", "focus"),
        )
        .instance_spec(
            svgoat::InstanceSpec::scene("sized", "box", [20.0, 0.0])
                .attach("pin", "focus")
                .strokes_follow_size(),
        )
        .camera("pin", 4.0)
        .build()
        .unwrap()
        .output;
    let frame = compile::frame(scene.timeline(), 0.0, &RenderCtx::default()).into_string();
    assert_eq!(rect_stroke(&frame, "kept").0 * 0.5 * 4.0, 2.0);
    assert_eq!(rect_stroke(&frame, "sized").0, 2.0);
    let pulsed = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
        .instance_spec(
            svgoat::InstanceSpec::scene("item", "box", [100.0, 200.0])
                .scale(2.0)
                .strokes_follow_size(),
        )
        .step("pulse", &["item"], 0.0, 2.0, Params::new())
        .camera("item", 2.0)
        .build()
        .unwrap()
        .output;
    let widths = stroke_widths(&pulsed.render(&RenderCtx::default()).into_string());
    assert!(widths.contains(&0.75), "{widths:?}");
    assert!(widths.contains(&2.0), "{widths:?}");
    assert!(!widths.contains(&1.5), "{widths:?}");
}

#[test]
fn the_caption_stays_still_while_the_camera_moves() {
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
        .scene("item", "box", [10.0, 200.0])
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
    let gone = builder(&registry, &theme)
        .step("fade", &["item"], 0.0, 2.0, Params::new().with("to", 0.0))
        .build()
        .unwrap()
        .output;
    let back = SceneBuilder::new("next", VIEW, Duration::from_secs(1), &registry, &theme)
        .continues(&gone)
        .camera("pin", 2.0)
        .scene("late", "box", [200.0, 200.0])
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
    let theme = THEME.build();
    let render = |width: &str| {
        let mut registry = registry();
        registry.register_asset(
            "box",
            SvgAsset::parse(&BOX.replace(r#"stroke-width="2""#, width)).unwrap(),
        );
        let scene = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
            .instance_spec(svgoat::InstanceSpec::scene("item", "box", [100.0, 200.0]).scale(2.0))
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

const DASHED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
  <rect width="20" height="20" fill="none" stroke="role:ink" stroke-width="2" DASHES/>
  <g id="part-tick" stroke-width="2"><path d="M0 10H20" fill="none" stroke="role:ink"/></g>
  <path id="part-cross" d="M10 0V20" fill="none" stroke="role:ink" stroke-width="2"/>
</svg>"#;

/// A scene of `item`, a [`DASHED`] box with its dash pattern written as `dashes`, under a camera
/// that holds a zoom of 2 or zooms from 1 to 4, while the tick and the cross draw on.
fn dashed(dashes: &str, zooming: bool) -> StandardScene {
    let theme = THEME.build();
    let mut registry = registry();
    registry.register_asset(
        "dashed",
        SvgAsset::parse(&DASHED.replace("DASHES", dashes)).unwrap(),
    );
    let builder = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
        .scene("item", "dashed", [100.0, 200.0])
        .step(
            "draw-on",
            &["item"],
            0.0,
            2.0,
            Params::new().with("part", "tick"),
        )
        .step(
            "draw-on",
            &["item"],
            0.0,
            2.0,
            Params::new().with("part", "cross"),
        );
    let builder = if zooming {
        builder.step(
            "camera",
            &["item"],
            0.0,
            2.0,
            Params::new().with("zoom", 4.0),
        )
    } else {
        builder.camera("item", 2.0)
    };
    builder.build().unwrap().output
}

fn animated(scene: &StandardScene) -> String {
    compile::animated(scene.timeline(), &RenderCtx::default()).into_string()
}

/// Element `id` of `root`, rendered with the default prefix.
fn element<'r>(root: &'r svgoat::xml::Element, id: &str) -> &'r svgoat::xml::Element {
    let prefixed = format!("{}{id}", RenderCtx::default().prefix);
    root.find(&prefixed)
        .unwrap_or_else(|| panic!("no {prefixed} in {root}"))
}

/// The first `<rect>` from `element` down.
fn first_rect(element: &svgoat::xml::Element) -> Option<&svgoat::xml::Element> {
    if element.name == "rect" {
        return Some(element);
    }
    element.elements().find_map(first_rect)
}

/// The first `<rect>` inside element `id` of `root`.
fn rect<'r>(root: &'r svgoat::xml::Element, id: &str) -> &'r svgoat::xml::Element {
    first_rect(element(root, id)).unwrap()
}

#[test]
fn dash_patterns_keep_their_length_on_screen_under_zoom() {
    let forms = [
        r#"stroke-dasharray="3 4" stroke-dashoffset="1""#,
        r#"style="stroke-dasharray:3px,4px;stroke-dashoffset:1px""#,
        r#"stroke-dasharray="9" style="stroke-dasharray:3px 4;stroke-dashoffset:1""#,
    ];
    for form in forms {
        let held = dashed(form, false);
        let still = compile::frame(held.timeline(), 1.0, &RenderCtx::default()).into_string();
        let still = svgoat::xml::Element::parse(&still).unwrap();
        let outline = rect(&still, "item");
        assert_eq!(outline.get("stroke-width"), Some("1"), "{form}");
        assert_eq!(outline.get("stroke-dasharray"), Some("1.5 2"), "{form}");
        assert_eq!(outline.get("stroke-dashoffset"), Some("0.5"), "{form}");
        let svg = svgoat::xml::Element::parse(&animated(&dashed(form, true))).unwrap();
        let style = rect(&svg, "item").get("style").unwrap_or_default();
        let factor = style
            .split("stroke-width:calc(")
            .nth(1)
            .and_then(|rest| rest.split(" * ").next())
            .unwrap_or_else(|| panic!("{form} {style}"));
        assert!(
            style.contains(&format!(
                "stroke-dasharray:calc({factor} * 3px) calc({factor} * 4px)"
            )) && style.contains(&format!("stroke-dashoffset:calc({factor} * 1px)")),
            "{form} {style}"
        );
    }
    let expected: Vec<String> = [false, true]
        .into_iter()
        .map(|zooming| animated(&dashed(forms[0], zooming)))
        .collect();
    for form in &forms[1..] {
        for (zooming, expected) in [false, true].into_iter().zip(&expected) {
            assert_eq!(&animated(&dashed(form, zooming)), expected, "{form}");
        }
    }
}

#[test]
fn dash_patterns_in_other_units_stay_as_written_under_zoom() {
    for dashes in ["none", "10% 5%", "1em 2", ""] {
        let held = dashed(&format!(r#"stroke-dasharray="{dashes}""#), false);
        let still = compile::frame(held.timeline(), 1.0, &RenderCtx::default()).into_string();
        let still = svgoat::xml::Element::parse(&still).unwrap();
        let outline = rect(&still, "item");
        assert_eq!(outline.get("stroke-width"), Some("1"), "{dashes}");
        assert_eq!(outline.get("stroke-dasharray"), Some(dashes), "{dashes}");
    }
}

#[test]
fn drawing_on_keeps_its_unit_dash_under_zoom() {
    let check = |svg: &str| {
        let root = svgoat::xml::Element::parse(svg).unwrap();
        for part in ["tick", "cross"] {
            let drawn = element(&root, &format!("item--part-{part}"));
            assert_eq!(drawn.get("stroke-dasharray"), Some("1"), "{part} {svg}");
            assert!(
                !drawn
                    .get("style")
                    .is_some_and(|style| style.contains("stroke-dash")),
                "{part} {svg}"
            );
        }
        root
    };
    let form = r#"stroke-dasharray="3 4""#;
    let held = dashed(form, false);
    let frame = check(&compile::frame(held.timeline(), 1.0, &RenderCtx::default()).into_string());
    assert_eq!(
        element(&frame, "item--part-tick").get("stroke-dashoffset"),
        Some("0.5")
    );
    check(&animated(&dashed(form, true)));
}

#[test]
fn nested_camera_joins_keep_the_outgoing_scene_visible() {
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
        .instance_spec(svgoat::InstanceSpec::scene("small", "box", [200.0, 150.0]).scale(0.5))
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
        dissolve: Dissolve::default(),
    }
}

#[test]
fn a_reframe_fades_out_switches_and_moves_from_its_framing() {
    let (registry, theme) = (registry(), THEME.build());
    let (wide, close) = reframed_pair(&registry, &theme);
    let joined = reframe(2.0, &["pin"]);
    let built = SequenceBuilder::new("closer")
        .scene(wide)
        .reframe(close, joined.clone())
        .deny_warnings()
        .build()
        .unwrap();
    let sequence = &built.output;
    assert_eq!(sequence.joins(), [Join::Reframe(Box::new(joined))]);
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
            "fade_out_seconds": 0.5,
            "dissolve": { "fade_in": null, "fade_out": [] }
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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
        .instance_spec(svgoat::InstanceSpec::scene("large", "box", [200.0, 170.0]).scale(2.0))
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
    let (registry, theme) = (registry(), THEME.build());
    let (wide, big) = closing_pair(&registry, &theme);
    let joined = closing(2.0, &["pin"]);
    let built = SequenceBuilder::new("closer")
        .scene(wide)
        .reframe(big, joined.clone())
        .deny_warnings()
        .build()
        .unwrap();
    let sequence = &built.output;
    assert_eq!(sequence.joins(), [Join::Reframe(Box::new(joined))]);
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
            "fade_out_seconds": 0.5,
            "dissolve": { "fade_in": null, "fade_out": [] }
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
    let (registry, theme) = (registry(), THEME.build());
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
    let (registry, theme) = (registry(), THEME.build());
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

/// A fade over `start` to `end` seconds of a camera move, on a linear curve.
fn span(start: f64, end: f64) -> MoveFade {
    MoveFade {
        start: Duration::from_secs_f64(start),
        end: Duration::from_secs_f64(end),
        easing: Easing::Linear,
    }
}

/// A reframe into `big` that closes in on a framing of `shot` at `zoom` centred on (100, 190),
/// fading `big` in over the first 0.4 s of the move and each instance of `fading` out over its
/// span.
fn dissolving(zoom: f64, fading: &[(&str, f64, f64)]) -> Reframe {
    Reframe {
        dissolve: Dissolve {
            fade_in: Some(span(0.0, 0.4)),
            fade_out: fading
                .iter()
                .map(|(instance, start, end)| MoveFadeOut {
                    instances: vec![(*instance).to_owned()],
                    fade: span(*start, *end),
                })
                .collect(),
        },
        ..closing(zoom, &[])
    }
}

/// Point of the frame where camera track `id` of `scene` shows scene point `point` at `time`.
fn on_screen(scene: &dyn Scene, id: &str, point: Point, time: f64) -> Point {
    let (centre, zoom, _) = shown(scene, id, time);
    let middle = VIEW.center();
    Point::new(
        middle.x + zoom * (point.x - centre.x),
        middle.y + zoom * (point.y - centre.y),
    )
}

#[test]
fn a_dissolve_fades_the_next_scene_in_where_the_closing_camera_shows_it() {
    let (registry, theme) = (registry(), THEME.build());
    let (wide, big) = closing_pair(&registry, &theme);
    let joined = dissolving(2.0, &[("pin", 0.0, 0.4), ("item", 0.6, 1.0)]);
    let built = SequenceBuilder::new("dissolve")
        .scene(wide)
        .reframe(big, joined.clone())
        .deny_warnings()
        .build()
        .unwrap();
    let sequence = &built.output;
    assert_eq!(sequence.joins(), [Join::Reframe(Box::new(joined))]);
    assert_eq!(sequence.offsets(), [0.0, 3.0]);
    let tracks = &sequence.timeline().tracks;
    let opacity = |id: &str, time: f64| tracks[id].pose_at(time).opacity;
    assert_eq!(opacity("s1", 1.99), 0.0);
    assert!((opacity("s1", 2.2) - 0.5).abs() < 1e-9);
    assert_eq!(opacity("s1", 2.4), 1.0);
    assert_eq!((opacity("s0", 2.99), opacity("s1", 2.99)), (1.0, 1.0));
    assert_eq!((opacity("s0", 3.01), opacity("s1", 3.01)), (0.0, 1.0));
    assert!((opacity("s0-pin", 2.2) - 0.5).abs() < 1e-9);
    assert_eq!(opacity("s0-pin", 2.4), 0.0);
    assert_eq!(opacity("s0-item", 2.6), 1.0);
    assert!((opacity("s0-item", 2.8) - 0.5).abs() < 1e-9);
    assert_eq!(opacity("s0-item", 3.0), 0.0);
    let (outgoing, entering, carrier) = (
        format!("s0-{CAMERA_ID}"),
        format!("s1-{CAMERA_ID}"),
        format!("s1-{FOLLOW_ID}"),
    );
    let middle = VIEW.center();
    let entering_on_screen = |point: Point, time: f64| {
        let framed = on_screen(sequence, &entering, point, time);
        let pose = tracks[&carrier].pose_at(time);
        Point::new(
            middle.x + pose.scale_x * (framed.x - middle.x) + pose.translate_x,
            middle.y + pose.scale_y * (framed.y - middle.y) + pose.translate_y,
        )
    };
    for time in [2.0, 2.5, 3.0] {
        let item = on_screen(sequence, &outgoing, ITEM, time);
        let large = entering_on_screen(middle, time);
        assert!(near(large, item, 1e-6), "{time}: {large:?} {item:?}");
    }
    let (_, zoom, _) = shown(sequence, &entering, 2.0);
    let scale = zoom * tracks[&carrier].pose_at(2.0).scale_x;
    assert!((scale - 0.5).abs() < 1e-9, "{scale}");
    for point in [ITEM, FOCUS, Point::new(0.0, 0.0)] {
        let placed = entering_on_screen(point, 3.0);
        assert!(near(placed, point, 1e-9), "{point:?} {placed:?}");
    }
    for time in [2.0, 2.5, 3.0] {
        let (_, zoom, stroke) = shown(sequence, &entering, time);
        let follower = tracks[&carrier].pose_at(time);
        let width = zoom * follower.scale_x * stroke * follower.stroke;
        assert!((width - 1.0).abs() < 1e-9, "{time}: {width}");
    }

    let mut manifest = Manifest::default();
    manifest.add_playlist(sequence);
    let value = serde_json::to_value(&manifest).unwrap();
    assert_eq!(
        value["playlists"][0]["reframes"][0]["dissolve"],
        serde_json::json!({
            "fade_in": { "start": 0.0, "end": 0.4 },
            "fade_out": [
                { "instances": ["pin"], "start": 0.0, "end": 0.4 },
                { "instances": ["item"], "start": 0.6, "end": 1.0 }
            ]
        })
    );
    let playlist = Playlist::from_sequence(sequence);
    let Entrance::Reframe(clip) = &playlist.scenes[1].entrance else {
        panic!("{:?}", playlist.scenes[1].entrance);
    };
    assert!((clip.duration - 1.0).abs() < 1e-9);
    for id in ["s0-pin", "s1-large", &entering] {
        assert!(
            clip.svg.contains(&format!(r#"id="big-move-{id}""#)),
            "{id} {}",
            clip.svg
        );
    }
    assert_eq!(
        gallery_item(&built, "shot"),
        "<li>shot · reframe to (100.0, 190.0) ×2.00 in 1 s, fading in over 0–0.4 s, fading out pin over 0–0.4 s, fading out item over 0.6–1 s</li>"
    );
}

#[test]
fn a_dissolve_leaves_strokes_that_follow_the_size_out_of_its_carrier() {
    let (registry, theme) = (registry(), THEME.build());
    let (wide, _) = closing_pair(&registry, &theme);
    let big = SceneBuilder::new("big", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(
            svgoat::InstanceSpec::scene("large", "box", [200.0, 170.0])
                .scale(2.0)
                .strokes_follow_size(),
        )
        .build()
        .unwrap()
        .output;
    let built = SequenceBuilder::new("dissolve")
        .scene(wide)
        .reframe(
            Arc::new(big),
            dissolving(2.0, &[("pin", 0.0, 0.4), ("item", 0.6, 1.0)]),
        )
        .deny_warnings()
        .build()
        .unwrap();
    let timeline = built.output.timeline();
    for time in [2.5, 3.0] {
        let frame = compile::frame(timeline, time, &RenderCtx::default()).into_string();
        assert_eq!(rect_stroke(&frame, "s1-large").0, 2.0, "{time}");
    }
    let svg = compile::animated(timeline, &RenderCtx::default()).into_string();
    assert_eq!(rect_stroke(&svg, "s1-large"), (2.0, false));
}

#[test]
fn a_dissolve_holds_the_caption_of_the_next_scene_until_the_switch() {
    let (registry, theme) = (registry(), THEME.build());
    let (wide, _) = closing_pair(&registry, &theme);
    let big = SceneBuilder::new("big", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(svgoat::InstanceSpec::scene("large", "box", [200.0, 170.0]).scale(2.0))
        .caption("S2", "Closer")
        .build()
        .unwrap()
        .output;
    let sequence = SequenceBuilder::new("dissolve")
        .scene(wide)
        .reframe(
            Arc::new(big),
            dissolving(2.0, &[("pin", 0.0, 0.4), ("item", 0.6, 1.0)]),
        )
        .build()
        .unwrap()
        .output;
    let tracks = &sequence.timeline().tracks;
    let held: Vec<&String> = tracks
        .keys()
        .filter(|id| id.starts_with("s1-") && id.contains("caption"))
        .collect();
    assert_eq!(held.len(), 1, "{held:?}");
    let opacity = |time: f64| tracks[held[0]].pose_at(time).opacity;
    assert_eq!(
        (opacity(2.5), opacity(2.99), opacity(3.01)),
        (0.0, 0.0, 1.0)
    );
    let mut caption = String::new();
    sequence
        .timeline()
        .root
        .find(held[0])
        .unwrap()
        .write(&mut caption);
    assert!(caption.contains("Closer"), "{caption}");
}

#[test]
fn a_dissolve_needs_a_to_framing_spans_inside_the_move_and_instances_faded_once() {
    let (registry, theme) = (registry(), THEME.build());
    let (wide, big) = closing_pair(&registry, &theme);
    let attempt = |reframe: Reframe| {
        SequenceBuilder::new("dissolve")
            .scene(wide.clone())
            .reframe(big.clone(), reframe)
            .build()
            .err()
    };
    let pair = || ("shot".to_owned(), "big".to_owned());
    let (from, to) = pair();
    assert_eq!(
        attempt(Reframe {
            to: None,
            from: Some(camera(200.0, 150.0, 1.0)),
            ..dissolving(2.0, &[])
        }),
        Some(BuildError::DissolveWithoutTo { from, to })
    );
    for (span_start, span_end) in [(0.5, 1.2), (0.5, 0.5), (0.6, 0.4)] {
        let (from, to) = pair();
        assert_eq!(
            attempt(dissolving(2.0, &[("pin", span_start, span_end)])),
            Some(BuildError::DissolveSpan {
                from,
                to,
                start: span_start,
                end: span_end,
                camera: 1.0,
            })
        );
    }
    let mut late = dissolving(2.0, &[]);
    late.dissolve.fade_in = Some(span(0.4, 1.5));
    assert!(matches!(
        attempt(late),
        Some(BuildError::DissolveSpan { end, .. }) if (end - 1.5).abs() < 1e-9
    ));
    let (from, to) = pair();
    assert_eq!(
        attempt(dissolving(2.0, &[("ghost", 0.0, 0.4)])),
        Some(BuildError::UnknownFadeOut {
            from,
            to,
            instance: "ghost".into(),
        })
    );
    let (from, to) = pair();
    assert_eq!(
        attempt(dissolving(2.0, &[("pin", 0.0, 0.4), ("pin", 0.5, 0.9)])),
        Some(BuildError::RepeatedFadeOut {
            from,
            to,
            instance: "pin".into(),
        })
    );
    let (from, to) = pair();
    assert_eq!(
        attempt(Reframe {
            fade_out: closing(2.0, &["pin"]).fade_out,
            ..dissolving(2.0, &[("pin", 0.0, 0.4)])
        }),
        Some(BuildError::RepeatedFadeOut {
            from,
            to,
            instance: "pin".into(),
        })
    );
}

#[test]
fn a_dissolve_warns_of_outgoing_instances_left_painting_in_the_closing_frame() {
    let (registry, theme) = (registry(), THEME.build());
    let (_, big) = closing_pair(&registry, &theme);
    let wide = builder(&registry, &theme)
        .scene("glint", "box", [120.0, 200.0])
        .step(
            "tween",
            &["glint"],
            0.0,
            0.5,
            Params::new().with("scale", ParamValue::Pair([0.001, 0.001])),
        )
        .build()
        .unwrap()
        .output;
    let wide = Arc::new(wide);
    let build = |reframe: Reframe| {
        SequenceBuilder::new("dissolve")
            .scene(wide.clone())
            .reframe(big.clone(), reframe)
    };
    let left = build(dissolving(2.0, &[])).build().unwrap();
    let found: Vec<(DiagnosticCode, Option<&str>)> = left
        .diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.location.instance.as_deref()))
        .collect();
    assert_eq!(found, [(DiagnosticCode::StillOnScreen, Some("item"))]);
    assert!(matches!(
        build(dissolving(2.0, &[])).deny_warnings().build().err(),
        Some(BuildError::DeniedWarnings(_))
    ));
    let faded = build(dissolving(2.0, &[("item", 0.6, 1.0)]))
        .build()
        .unwrap();
    assert!(faded.diagnostics.is_empty(), "{:?}", faded.diagnostics);
    let ahead = build(Reframe {
        fade_out: closing(2.0, &["item"]).fade_out,
        ..dissolving(2.0, &[])
    })
    .build()
    .unwrap();
    assert!(ahead.diagnostics.is_empty(), "{:?}", ahead.diagnostics);
    let unfaded = build(closing(2.0, &[])).build().unwrap();
    assert!(unfaded.diagnostics.is_empty(), "{:?}", unfaded.diagnostics);
}

#[cfg(feature = "render")]
#[test]
fn a_dissolve_seam_compares_the_next_scene_over_what_remains_of_the_outgoing_one() {
    let (registry, theme) = (registry(), THEME.build());
    let (wide, big) = closing_pair(&registry, &theme);
    let renderer = svgoat::render::Renderer::new();
    let difference = |reframe: Reframe| {
        renderer
            .reframe_difference(wide.as_ref(), big.as_ref(), &reframe, 400)
            .unwrap()
    };
    let faded = difference(dissolving(2.5, &[("pin", 0.0, 0.4), ("item", 0.6, 1.0)]));
    let left = difference(dissolving(2.5, &[("pin", 0.0, 0.4)]));
    assert!(faded < 1e-3, "{faded}");
    assert!(left > 1e-3, "{left}");
}

#[cfg(feature = "render")]
#[test]
fn a_dissolve_cuts_the_next_scene_at_its_frame_while_it_fades_in() {
    let (registry, theme) = (registry(), THEME.build());
    let (wide, big) = closing_pair(&registry, &theme);
    let parked = SceneBuilder::new("big", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(svgoat::InstanceSpec::scene("large", "box", [200.0, 170.0]).scale(2.0))
        .instance_spec(svgoat::InstanceSpec::scene("waiting", "pin", [470.0, 150.0]).scale(2.0))
        .build()
        .unwrap()
        .output;
    let parked = Arc::new(parked);
    let joined = dissolving(2.0, &[("pin", 0.0, 0.4), ("item", 0.6, 1.0)]);
    let renderer = svgoat::render::Renderer::new();
    let pixels = |timeline: &svgoat::timeline::Timeline, time: f64| {
        renderer
            .rasterise(&compile::frame(timeline, time, &RenderCtx::default()), 400)
            .unwrap()
    };
    let playlist = |next: Arc<StandardScene>| {
        SequenceBuilder::new("dissolve")
            .scene(wide.clone())
            .reframe(next, joined.clone())
            .build()
            .unwrap()
            .output
    };
    let (plain_clip, waiting_clip) = (
        joined.outgoing(wide.as_ref(), big.as_ref()),
        joined.outgoing(wide.as_ref(), parked.as_ref()),
    );
    let (plain, waiting) = (playlist(big), playlist(parked));
    for into in [0.1, 0.2, 0.3, 0.5] {
        let shown = svgoat::render::pixel_difference(
            &pixels(plain.timeline(), 2.0 + into),
            &pixels(waiting.timeline(), 2.0 + into),
        )
        .unwrap();
        assert!(shown < 1e-9, "playlist at {into} s into the move: {shown}");
        let shown = svgoat::render::pixel_difference(
            &pixels(&plain_clip, into),
            &pixels(&waiting_clip, into),
        )
        .unwrap();
        assert!(shown < 1e-9, "clip at {into} s into the move: {shown}");
    }
}

const SCREEN: Rect = Rect::new(0.0, 0.0, 200.0, 100.0);

/// A 2 second scene over `SCREEN` whose camera zooms linearly from 1 to 4 onto `subject`, with
/// `square` and `outline` fixed to the frame.
fn zooming_past_fixed<'a>(registry: &'a Registry, theme: &'a Theme) -> SceneBuilder<'a> {
    SceneBuilder::new("hud", SCREEN, Duration::from_secs(2), registry, theme)
        .instance_spec(svgoat::InstanceSpec::scene("square", "square", [20.0, 20.0]).fixed())
        .scene("subject", "box", [100.0, 60.0])
        .instance_spec(svgoat::InstanceSpec::scene("outline", "outline", [160.0, 20.0]).fixed())
        .step(
            "camera",
            &["subject"],
            0.0,
            2.0,
            Params::new().with("zoom", 4.0).with("easing", "linear"),
        )
}

/// First and one past the last column, then row, of the pixels among `columns` that frame `time`
/// of `timeline` paints at one pixel per unit of width.
#[cfg(feature = "render")]
fn painted(
    timeline: &svgoat::timeline::Timeline,
    time: f64,
    columns: std::ops::Range<u32>,
) -> [u32; 4] {
    let frame = compile::frame(timeline, time, &RenderCtx::default());
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "view box widths are small whole numbers"
    )]
    let width = timeline.view_box.width as u32;
    let pixels = svgoat::render::Renderer::new()
        .rasterise(&frame, width)
        .unwrap();
    let mut found = [u32::MAX, 0, u32::MAX, 0];
    for row in 0..pixels.height() {
        for column in columns.clone() {
            if pixels.pixel(column, row).unwrap().alpha() > 0 {
                found = [
                    found[0].min(column),
                    found[1].max(column + 1),
                    found[2].min(row),
                    found[3].max(row + 1),
                ];
            }
        }
    }
    found
}

#[cfg(feature = "render")]
#[test]
fn a_fixed_instance_holds_its_place_on_screen_while_the_camera_zooms() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = zooming_past_fixed(&registry, &theme)
        .build()
        .unwrap()
        .output;
    let pose = |time: f64| scene.timeline().tracks[CAMERA_ID].pose_at(time).scale_x;
    assert!((pose(1.0) - 2.5).abs() < 1e-9, "{}", pose(1.0));
    for time in [0.5, 1.0, 1.5] {
        assert_eq!(
            painted(scene.timeline(), time, 0..50),
            [20, 30, 20, 30],
            "{time}"
        );
    }
    let root = &scene.timeline().root;
    assert!(root.find(CAMERA_ID).unwrap().find("square").is_none());
    assert!(root.find(FIXED_ID).unwrap().find("square").is_some());
    let svg = svgoat::xml::Element::parse(
        compile::animated(scene.timeline(), &RenderCtx::default()).as_str(),
    )
    .unwrap();
    let prefix = RenderCtx::default().prefix;
    let camera = svg.find(&format!("{prefix}{CAMERA_ID}")).unwrap();
    assert!(camera.find(&format!("{prefix}square")).is_none());
    assert!(svg.find(&format!("{prefix}square")).is_some());
    let exit = &scene.exit_state().instances;
    assert!(exit["square"].fixed && !exit["subject"].fixed);
    assert!(exit["square"].layer > exit["subject"].layer);
}

#[test]
fn a_fixed_instance_keeps_its_stroke_width_while_the_camera_zooms() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = zooming_past_fixed(&registry, &theme)
        .build()
        .unwrap()
        .output;
    for time in [0.0, 2.0] {
        let frame = compile::frame(scene.timeline(), time, &RenderCtx::default()).into_string();
        assert_eq!(rect_stroke(&frame, "outline").0, 2.0, "{time}");
    }
    let svg = compile::animated(scene.timeline(), &RenderCtx::default()).into_string();
    assert_eq!(rect_stroke(&svg, "outline"), (2.0, false));
}

/// Shows a `square` overlay 20 units right of its subject, fading in over the first half of the
/// step and out over the second.
struct Badge;

impl svgoat::Animation for Badge {
    fn requirements(&self, _: &Params) -> svgoat::Requirements {
        svgoat::Requirements::exactly(vec![svgoat::TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<svgoat::ParamSpec> {
        Vec::new()
    }

    fn apply(&self, context: &mut svgoat::AnimationContext<'_>) -> Result<(), svgoat::AnimError> {
        let (start, end) = (context.start(), context.end());
        let path = context.overlay(svgoat::Overlay::asset("square", Point::new(20.0, 0.0)).on(0));
        context.visible_during(path, start, end, end - start);
        Ok(())
    }
}

#[cfg(feature = "render")]
#[test]
fn an_overlay_on_a_fixed_instance_fades_in_place_while_the_camera_moves() {
    let mut registry = registry();
    registry.register_animation("badge", Badge);
    let theme = THEME.build();
    let scene = zooming_past_fixed(&registry, &theme)
        .step("badge", &["square"], 0.0, 2.0, Params::new())
        .build()
        .unwrap()
        .output;
    for time in [0.5, 1.0] {
        assert_eq!(
            painted(scene.timeline(), time, 35..55),
            [40, 50, 20, 30],
            "{time}"
        );
    }
    let alpha = |time: f64| {
        let frame = compile::frame(scene.timeline(), time, &RenderCtx::default());
        svgoat::render::Renderer::new()
            .rasterise(&frame, 200)
            .unwrap()
            .pixel(45, 25)
            .unwrap()
            .alpha()
    };
    assert!(alpha(0.5) < alpha(1.0), "{} {}", alpha(0.5), alpha(1.0));
}

#[cfg(feature = "render")]
#[test]
fn a_dissolve_keeps_what_the_next_scene_fixes_to_the_frame_in_place() {
    let (registry, theme) = (registry(), THEME.build());
    let (wide, _) = closing_pair(&registry, &theme);
    let big = SceneBuilder::new("big", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(svgoat::InstanceSpec::scene("large", "box", [200.0, 170.0]).scale(2.0))
        .instance_spec(svgoat::InstanceSpec::scene("square", "square", [20.0, 20.0]).fixed())
        .build()
        .unwrap()
        .output;
    let big: Arc<dyn Scene> = Arc::new(big);
    let nested = SequenceBuilder::new("inner")
        .scene(big.clone())
        .build()
        .unwrap()
        .output;
    let joined = dissolving(2.0, &[("pin", 0.0, 0.4), ("item", 0.6, 1.0)]);
    for next in [big, Arc::new(nested)] {
        let sequence = SequenceBuilder::new("dissolve")
            .scene(wide.clone())
            .reframe(next.clone(), joined.clone())
            .deny_warnings()
            .build()
            .unwrap()
            .output;
        for time in [2.1, 2.5, 2.9, 3.5] {
            assert_eq!(
                painted(sequence.timeline(), time, 0..50),
                [20, 30, 20, 30],
                "{} playlist at {time} s",
                next.id()
            );
        }
        let clip = joined.outgoing(wide.as_ref(), next.as_ref());
        for into in [0.1, 0.5, 0.9] {
            assert_eq!(
                painted(&clip, into, 0..50),
                [20, 30, 20, 30],
                "{} clip at {into} s",
                next.id()
            );
        }
    }
}

#[test]
fn a_dissolve_warns_of_outgoing_fixed_instances_left_on_screen() {
    let (registry, theme) = (registry(), THEME.build());
    let (_, big) = closing_pair(&registry, &theme);
    let wide = builder(&registry, &theme)
        .instance_spec(svgoat::InstanceSpec::scene("clock", "square", [20.0, 20.0]).fixed())
        .build()
        .unwrap()
        .output;
    let left = SequenceBuilder::new("dissolve")
        .scene(Arc::new(wide))
        .reframe(big, dissolving(2.0, &[("item", 0.6, 1.0)]))
        .build()
        .unwrap();
    let found: Vec<(DiagnosticCode, Option<&str>)> = left
        .diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.location.instance.as_deref()))
        .collect();
    assert_eq!(found, [(DiagnosticCode::StillOnScreen, Some("clock"))]);
}

#[test]
fn what_rides_a_fixed_instance_is_fixed_and_the_camera_never_frames_one() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = |fixed: bool| {
        let pin = svgoat::InstanceSpec::scene("pin", "pin", [300.0, 100.0]);
        SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
            .scene("item", "box", [100.0, 200.0])
            .instance_spec(if fixed { pin.fixed() } else { pin })
            .instance_spec(
                svgoat::InstanceSpec::scene("tag", "box", [0.0, 0.0]).attach("pin", "focus"),
            )
    };
    let carried = scene(true).build().unwrap().output;
    let exit = &carried.exit_state().instances;
    assert!(exit["pin"].fixed && exit["tag"].fixed && !exit["item"].fixed);
    let moved = scene(false).build().unwrap().output;
    let kinds: Vec<DifferenceKind> = moved
        .exit_state()
        .diff(carried.entry_state(), 0.5)
        .iter()
        .map(|difference| difference.kind)
        .collect();
    assert_eq!(kinds, [DifferenceKind::Fixed, DifferenceKind::Fixed]);
    let riding = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
        .scene("pin", "pin", [300.0, 100.0])
        .instance_spec(
            svgoat::InstanceSpec::scene("tag", "box", [0.0, 0.0])
                .attach("pin", "focus")
                .fixed(),
        )
        .build()
        .err();
    assert_eq!(
        riding,
        Some(BuildError::FixedCarried {
            scene: "shot".to_owned(),
            instance: "tag".to_owned(),
            carrier: "pin".to_owned(),
        })
    );
    let camera_error = |step: Option<usize>| {
        Some(BuildError::Camera {
            scene: "shot".to_owned(),
            step,
            error: CameraError::FixedTarget("pin".to_owned()),
        })
    };
    assert_eq!(
        scene(true).camera("pin", 2.0).build().err(),
        camera_error(None)
    );
    assert_eq!(
        scene(true)
            .step("camera", &["pin"], 0.0, 1.0, Params::new())
            .build()
            .err(),
        camera_error(Some(0))
    );
    let placed = SceneBuilder::new("shot", VIEW, Duration::from_secs(2), &registry, &theme)
        .scene("item", "square", [100.0, 100.0])
        .instance_spec(svgoat::InstanceSpec::scene("tray", "tray", [200.0, 200.0]).fixed())
        .step("place-into", &["item", "tray"], 0.0, 1.0, Params::new())
        .build()
        .err();
    assert!(
        matches!(
            placed,
            Some(BuildError::PlaceInto {
                error: svgoat::PlaceError::Fixed,
                ..
            })
        ),
        "{placed:?}"
    );
}
