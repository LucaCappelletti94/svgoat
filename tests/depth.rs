//! Instances at a depth, which answer the camera by a share.

use core::time::Duration;
use std::sync::Arc;

use svgoat::compile;
use svgoat::render::Renderer;
use svgoat::state::{CameraState, DifferenceKind, PartState};
use svgoat::timeline::Timeline;
use svgoat::{
    BuildError, Built, CameraMove, DepthError, DiagnosticCode, Dissolve, InstanceSpec, MoveFade,
    Params, PlaceError, Rect, Reframe, Registry, RenderCtx, Scene, SceneBuilder, SequenceBuilder,
    StandardScene, SvgAsset, Theme,
};
use svgoat_test_support::theme::{MECHANICS, ThemeFixture};
use svgoat_test_support::vessels::{FLASK, TUB};

const TILE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-10 -10 20 20">
<rect x="-10" y="-10" width="20" height="20" fill="role:ink"/><circle id="anchor-origin" cx="0" cy="0" r="1"/>
<circle id="anchor-inside" cx="0" cy="0" r="1"/><circle id="anchor-mouth" cx="0" cy="-10" r="1"/></svg>"#;

const CODE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-10 -10 20 20">
<rect id="read-code" x="-10" y="-10" width="20" height="20" fill="role:ink"/><circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#;

const THEME: ThemeFixture = ThemeFixture {
    roles: &[("liquid", "#7039D0", None)],
    ..MECHANICS
};

const VIEW: Rect = Rect::new(0.0, 0.0, 240.0, 240.0);

/// Rows of the frame trees, plant and grass each have to themselves, whatever the zoom up to 1.
const ROWS: [(u32, u32); 3] = [(0, 80), (80, 160), (160, 240)];

fn registry() -> Registry {
    let mut registry = Registry::standard();
    for (name, drawing) in [
        ("tile", TILE),
        ("code", CODE),
        ("flask", FLASK),
        ("tub", TUB),
    ] {
        registry.register_asset(name, SvgAsset::parse(drawing).expect("The drawing parses."));
    }
    registry
}

fn tile(id: &str, at: [f64; 2]) -> InstanceSpec {
    InstanceSpec::scene(id, "tile", at)
}

fn stage<'a>(id: &str, registry: &'a Registry, theme: &'a Theme) -> SceneBuilder<'a> {
    SceneBuilder::new(id, VIEW, Duration::from_secs(2), registry, theme)
}

/// Trees at depth 4, a plant and grass at depth 0.5, one above the other.
fn layered<'a>(id: &str, registry: &'a Registry, theme: &'a Theme) -> SceneBuilder<'a> {
    stage(id, registry, theme)
        .instance_spec(tile("trees", [120.0, 40.0]).depth(4.0))
        .instance_spec(tile("plant", [180.0, 120.0]))
        .instance_spec(tile("grass", [200.0, 200.0]).depth(0.5))
}

/// Travel of the camera from the middle of the frame to `target` at one speed.
fn travelling<'a>(builder: SceneBuilder<'a>, target: &str) -> SceneBuilder<'a> {
    builder.step(
        "camera",
        &[target],
        0.0,
        2.0,
        Params::new().with("easing", "linear"),
    )
}

/// First and one past the last painted column among `rows` of the frame at `time`.
fn columns(timeline: &Timeline, time: f64, rows: (u32, u32)) -> (u32, u32) {
    let frame = compile::frame(timeline, time, &RenderCtx::default());
    let pixels = Renderer::new().rasterise(&frame, 240).unwrap();
    (0..pixels.width())
        .filter(|&column| {
            (rows.0..rows.1).any(|row| pixels.pixel(column, row).unwrap().alpha() > 127)
        })
        .fold((u32::MAX, 0), |(first, last), column| {
            (first.min(column), last.max(column + 1))
        })
}

/// Painted columns of trees, plant and grass.
fn shown(timeline: &Timeline, time: f64) -> [(u32, u32); 3] {
    ROWS.map(|rows| columns(timeline, time, rows))
}

fn raised(built: &Built<StandardScene>, code: DiagnosticCode) -> Vec<&str> {
    built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == code)
        .filter_map(|diagnostic| diagnostic.location.instance.as_deref())
        .collect()
}

#[test]
fn a_travelling_camera_shifts_each_depth_by_its_share() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = travelling(layered("pan", &registry, &theme), "plant")
        .build()
        .unwrap()
        .output;
    let timeline = scene.timeline();
    assert_eq!(shown(timeline, 0.0), [(110, 130), (170, 190), (190, 210)]);
    assert_eq!(shown(timeline, 1.0)[1..], [(140, 160), (130, 150)]);
    assert_eq!(shown(timeline, 2.0), [(95, 115), (110, 130), (70, 90)]);
}

#[test]
fn zoom_acts_on_every_depth_alike() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = layered("zoom", &registry, &theme)
        .step(
            "camera",
            &["plant"],
            0.0,
            2.0,
            Params::new().with("zoom", 0.5).with("easing", "linear"),
        )
        .build()
        .unwrap()
        .output;
    let rows = [(60, 100), (100, 140), (140, 180)];
    assert_eq!(
        rows.map(|rows| columns(scene.timeline(), 2.0, rows)),
        [(107, 118), (115, 125), (95, 105)]
    );
}

#[test]
fn a_camera_that_shows_the_whole_view_draws_every_depth_alike() {
    let (registry, theme) = (registry(), THEME.build());
    let build = |depth: Option<f64>| {
        let mut trees = tile("trees", [60.0, 40.0]);
        trees.depth = depth;
        let built = stage("still", &registry, &theme)
            .instance_spec(trees)
            .build()
            .unwrap();
        (
            compile::frame(built.output.timeline(), 1.0, &RenderCtx::default()).into_string(),
            columns(built.output.timeline(), 1.0, (0, 240)),
        )
    };
    let (plain, place) = build(None);
    assert_eq!(build(Some(1.0)).0, plain);
    assert!(!plain.contains("camera--depth"), "{plain}");
    for depth in [0.25, 9.0] {
        assert_eq!(build(Some(depth)).1, place);
    }
}

#[test]
fn neighbours_of_one_depth_share_a_group_and_keep_their_drawing_order() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = stage("order", &registry, &theme)
        .instance_spec(tile("a", [40.0, 40.0]).depth(4.0))
        .instance_spec(tile("b", [80.0, 40.0]).depth(4.0))
        .instance_spec(tile("c", [120.0, 40.0]))
        .instance_spec(tile("d", [160.0, 40.0]).depth(4.0))
        .instance_spec(tile("e", [200.0, 40.0]).depth(0.5))
        .build()
        .unwrap()
        .output;
    let mut order = Vec::new();
    scene.timeline().root.walk(&mut |element| {
        order.extend(
            element
                .id()
                .filter(|id| id.len() == 1 || id.starts_with("camera--depth"))
                .map(str::to_owned),
        );
    });
    assert_eq!(
        order,
        [
            "camera--depth-1",
            "a",
            "b",
            "c",
            "camera--depth-2",
            "d",
            "camera--depth-3",
            "e"
        ]
    );
}

#[test]
fn what_an_instance_carries_takes_its_depth() {
    let (registry, theme) = (registry(), THEME.build());
    let carrying = |tag: InstanceSpec| {
        stage("carry", &registry, &theme)
            .instance_spec(tile("trees", [100.0, 40.0]).depth(4.0))
            .instance_spec(tag)
            .build()
    };
    let tag = || tile("tag", [0.0, 0.0]).attach("trees", "origin");
    for tag in [tag(), tag().depth(4.0)] {
        let scene = carrying(tag).unwrap().output;
        let exit = &scene.exit_state().instances;
        assert_eq!((exit["trees"].depth, exit["tag"].depth), (4.0, 4.0));
    }
    assert_eq!(
        carrying(tag().depth(2.0)).err(),
        Some(BuildError::Depth {
            scene: "carry".to_owned(),
            instance: "tag".to_owned(),
            error: DepthError::Carried {
                depth: 2.0,
                carrier: "trees".to_owned(),
                carried: 4.0,
            },
        })
    );
    let released = stage("drop", &registry, &theme)
        .instance_spec(tile("trees", [100.0, 40.0]).depth(4.0))
        .instance_spec(tag())
        .step("release", &["tag"], 1.0, 1.0, Params::new())
        .build()
        .unwrap()
        .output;
    let tag = &released.exit_state().instances["tag"];
    assert_eq!((tag.parent.as_deref(), tag.depth), (None, 4.0));
}

#[test]
fn a_depth_that_cannot_hold_is_refused() {
    let (registry, theme) = (registry(), THEME.build());
    let error = |instances: Vec<InstanceSpec>| {
        let refused = instances
            .into_iter()
            .fold(stage("bad", &registry, &theme), SceneBuilder::instance_spec)
            .build()
            .err();
        match refused {
            Some(BuildError::Depth { error, .. }) => error,
            other => panic!("{other:?}"),
        }
    };
    let trees = || tile("trees", [60.0, 40.0]);
    for depth in [0.0, -1.0, f64::INFINITY] {
        assert_eq!(
            error(vec![trees().depth(depth)]),
            DepthError::NotPositive(depth)
        );
    }
    assert!(matches!(
        error(vec![trees().depth(f64::NAN)]),
        DepthError::NotPositive(_)
    ));
    for depth in [1.0, 4.0] {
        assert_eq!(error(vec![trees().fixed().depth(depth)]), DepthError::Fixed);
    }
    let tag = tile("tag", [0.0, 0.0]).attach("trees", "origin").depth(2.0);
    assert_eq!(error(vec![trees().fixed(), tag]), DepthError::Fixed);
}

#[test]
fn an_item_enters_no_container_at_another_depth() {
    let (registry, theme) = (registry(), THEME.build());
    let placed = |depth: f64| {
        stage("place", &registry, &theme)
            .instance_spec(tile("item", [60.0, 60.0]).scale(0.5).depth(4.0))
            .instance_spec(tile("tray", [120.0, 200.0]).depth(depth))
            .step("place-into", &["item", "tray"], 0.0, 1.0, Params::new())
            .build()
    };
    assert_eq!(
        placed(4.0).unwrap().output.exit_state().instances["item"].depth,
        4.0
    );
    assert!(matches!(
        placed(1.0).err(),
        Some(BuildError::PlaceInto {
            error: PlaceError::Depth,
            ..
        })
    ));
}

#[test]
fn a_scene_file_states_a_depth() {
    let spec: InstanceSpec =
        serde_json::from_str(r#"{"id":"trees","drawing":"tile","at":[60,184],"depth":4}"#).unwrap();
    assert_eq!(spec.depth, Some(4.0));
    assert!(
        !serde_json::to_string(&tile("trees", [0.0, 0.0]))
            .unwrap()
            .contains("depth")
    );
}

#[test]
fn the_camera_frames_and_follows_an_instance_where_it_shows() {
    let (registry, theme) = (registry(), THEME.build());
    for target in ["trees", "grass"] {
        let rows = (110, 130);
        let framed = layered("framed", &registry, &theme)
            .camera(target, 1.0)
            .build()
            .unwrap()
            .output;
        assert_eq!(
            columns(framed.timeline(), 0.0, rows),
            (110, 130),
            "{target}"
        );
        let moved = travelling(layered("moved", &registry, &theme), target)
            .build()
            .unwrap()
            .output;
        assert_eq!(columns(moved.timeline(), 2.0, rows), (110, 130), "{target}");
    }
    let followed = layered("followed", &registry, &theme)
        .step(
            "tween",
            &["trees"],
            0.0,
            2.0,
            Params::new().with("translate", [20.0, 0.0]),
        )
        .step(
            "camera",
            &["trees"],
            0.0,
            2.0,
            Params::new().with("follow", true),
        )
        .build()
        .unwrap()
        .output;
    for time in [0.0, 1.0, 2.0] {
        assert_eq!(
            columns(followed.timeline(), time, ROWS[0]),
            (110, 130),
            "{time}"
        );
    }
}

/// A scene of the three depths that ends having travelled to the plant, and the one after it,
/// framed on the grass.
fn joined(registry: &Registry, theme: &Theme) -> (Arc<StandardScene>, Arc<StandardScene>) {
    let first = travelling(layered("first", registry, theme), "plant")
        .build()
        .unwrap()
        .output;
    let second = stage("second", registry, theme)
        .continues(&first)
        .camera("grass", 1.0)
        .build()
        .unwrap()
        .output;
    (Arc::new(first), Arc::new(second))
}

#[test]
fn a_continued_scene_starts_as_the_one_before_ends() {
    let (registry, theme) = (registry(), THEME.build());
    let (first, _) = joined(&registry, &theme);
    let next = stage("next", &registry, &theme)
        .continues(&first)
        .build()
        .unwrap()
        .output;
    assert_eq!(first.exit_state().diff(next.entry_state(), 0.01), []);
    assert_eq!(shown(next.timeline(), 0.0), shown(first.timeline(), 2.0));
}

#[test]
fn a_join_that_moves_the_camera_moves_each_depth_by_its_share() {
    let (registry, theme) = (registry(), THEME.build());
    let (first, second) = joined(&registry, &theme);
    let sequence = SequenceBuilder::new("moved")
        .scene(first.clone())
        .camera(second.clone(), CameraMove::new(Duration::from_secs(1)))
        .deny_warnings()
        .build()
        .unwrap()
        .output;
    let timeline = sequence.timeline();
    assert_eq!(shown(timeline, 2.0), shown(first.timeline(), 2.0));
    let entry = compile::frame(second.timeline(), 0.0, &RenderCtx::default());
    let renderer = Renderer::new();
    let pixels = |timeline: &Timeline, time: f64| {
        renderer
            .rasterise(&compile::frame(timeline, time, &RenderCtx::default()), 240)
            .unwrap()
    };
    let landed = pixels(timeline, 2.999_999);
    let expected = renderer.rasterise(&entry, 240).unwrap();
    assert_eq!(landed.data(), expected.data());
    let nested = SequenceBuilder::new("outer")
        .scene(Arc::new(sequence))
        .build()
        .unwrap()
        .output;
    assert_eq!(pixels(nested.timeline(), 2.999_999).data(), expected.data());
}

/// A reframe of 1 second over the scene before and 1 over the next.
fn reframe(to: Option<CameraState>, from: Option<CameraState>) -> Reframe {
    Reframe {
        to,
        from,
        camera: CameraMove::new(Duration::from_secs(1)),
        fade_out: None,
        dissolve: Dissolve::default(),
    }
}

#[test]
fn a_reframe_moves_each_depth_by_its_share_on_both_sides() {
    let (registry, theme) = (registry(), THEME.build());
    let still: Arc<StandardScene> =
        Arc::new(layered("still", &registry, &theme).build().unwrap().output);
    let next: Arc<StandardScene> =
        Arc::new(layered("next", &registry, &theme).build().unwrap().output);
    let away = CameraState {
        x: 180.0,
        y: 120.0,
        zoom: 1.0,
    };
    let (whole, moved) = (
        [(110, 130), (170, 190), (190, 210)],
        [(95, 115), (110, 130), (70, 90)],
    );
    let joined = reframe(Some(away), Some(away));
    let sequence = SequenceBuilder::new("reframed")
        .scene(still.clone())
        .reframe(next.clone(), joined.clone())
        .build()
        .unwrap()
        .output;
    let timeline = sequence.timeline();
    for (time, expected) in [
        (2.0, whole),
        (2.999_999, moved),
        (3.000_001, moved),
        (4.0, whole),
    ] {
        assert_eq!(shown(timeline, time), expected, "{time}");
    }
    let outgoing = joined.outgoing(still.as_ref(), next.as_ref());
    assert_eq!(shown(&outgoing, 0.0), whole);
    assert_eq!(shown(&outgoing, 1.0), moved);
    let incoming = joined.incoming(next.as_ref());
    assert_eq!(shown(&incoming, 0.0), moved);
    assert_eq!(shown(&incoming, 1.0), whole);
}

#[test]
fn a_dissolve_warns_of_what_shows_when_its_move_ends() {
    let (registry, theme) = (registry(), THEME.build());
    let scene = |id: &str| -> Arc<StandardScene> {
        let built = stage(id, &registry, &theme)
            .instance_spec(tile("far", [40.0, 40.0]).depth(4.0))
            .instance_spec(tile("middle", [40.0, 120.0]))
            .instance_spec(tile("near", [100.0, 200.0]).depth(0.5))
            .build()
            .unwrap();
        Arc::new(built.output)
    };
    let joined = Reframe {
        dissolve: Dissolve {
            fade_in: Some(MoveFade {
                start: Duration::ZERO,
                end: Duration::from_millis(400),
                easing: svgoat::time::Easing::Linear,
            }),
            ..Dissolve::default()
        },
        ..reframe(
            Some(CameraState {
                x: 180.0,
                y: 120.0,
                zoom: 1.0,
            }),
            None,
        )
    };
    let built = SequenceBuilder::new("dissolved")
        .scene(scene("one"))
        .reframe(scene("two"), joined)
        .build()
        .unwrap();
    let left: Vec<_> = built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == DiagnosticCode::StillOnScreen)
        .filter_map(|diagnostic| diagnostic.location.instance.as_deref())
        .collect();
    assert_eq!(left, ["far"]);
}

#[test]
fn a_join_reports_an_instance_that_changes_depth() {
    let (registry, theme) = (registry(), THEME.build());
    let at = |depth: f64| {
        stage("depth", &registry, &theme)
            .instance_spec(tile("trees", [60.0, 40.0]).depth(depth))
            .build()
            .unwrap()
            .output
    };
    let differences = at(4.0)
        .exit_state()
        .content_diff(at(1.0).entry_state(), 0.5);
    assert_eq!(differences.len(), 1);
    assert_eq!(differences[0].kind, DifferenceKind::Depth);
    assert_eq!(differences[0].detail, "depth 4 → 1");
}

#[test]
fn a_near_instance_may_lie_past_the_view_box_where_the_travelling_camera_shows_it() {
    let (registry, theme) = (registry(), THEME.build());
    let beyond = |depth: f64, x: f64| {
        let built = travelling(
            stage("beyond", &registry, &theme)
                .instance_spec(tile("plant", [180.0, 120.0]))
                .instance_spec(tile("grass", [x, 200.0]).depth(depth)),
            "plant",
        )
        .build()
        .unwrap();
        (
            raised(&built, DiagnosticCode::OutOfBounds).len(),
            raised(&built, DiagnosticCode::NeverVisible).len(),
        )
    };
    assert_eq!(beyond(0.5, 285.0), (0, 0));
    assert_eq!(beyond(0.5, 295.0), (1, 0));
    assert_eq!(beyond(1.0, 285.0), (1, 1));
    assert_eq!(beyond(4.0, 285.0), (1, 1));
}

#[test]
fn a_near_instance_speeds_where_a_far_one_does_not() {
    let (registry, theme) = (registry(), THEME.build());
    let built = layered("fast", &registry, &theme)
        .step(
            "camera",
            &["plant"],
            0.0,
            0.4,
            Params::new().with("easing", "linear"),
        )
        .build()
        .unwrap();
    assert_eq!(raised(&built, DiagnosticCode::Speeding), ["grass"]);
}

#[test]
fn a_near_instance_covers_a_code_the_camera_brings_it_over() {
    let (registry, theme) = (registry(), THEME.build());
    let covered = |depth: f64| {
        let built = travelling(
            stage("covered", &registry, &theme)
                .instance_spec(InstanceSpec::scene("code", "code", [180.0, 120.0]))
                .instance_spec(tile("grass", [240.0, 120.0]).depth(depth)),
            "code",
        )
        .build()
        .unwrap();
        raised(&built, DiagnosticCode::Covered).len()
    };
    assert_eq!((covered(0.5), covered(1.0), covered(4.0)), (1, 0, 0));
}

#[test]
fn what_turns_off_the_frame_at_its_depth_ends_no_rest() {
    let (registry, theme) = (registry(), THEME.build());
    let rests = |depth: f64| {
        let built = stage("rest", &registry, &theme)
            .instance_spec(tile("plant", [180.0, 120.0]))
            .instance_spec(tile("wheel", [60.0, 200.0]).depth(depth))
            .camera("plant", 1.0)
            .step(
                "tween",
                &["wheel"],
                0.0,
                2.0,
                Params::new().with("rotate", 80.0),
            )
            .build()
            .unwrap();
        built
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::Resting)
            .count()
    };
    assert_eq!((rests(4.0), rests(0.5)), (0, 1));
}

#[test]
fn steps_wait_for_one_another_only_where_their_instances_meet_on_screen() {
    let (registry, theme) = (registry(), THEME.build());
    let waiting = |depth: f64, grass: [f64; 2], travels: bool| {
        let slide = || Params::new().with("translate", [0.0, 10.0]);
        let scene = stage("waiting", &registry, &theme)
            .instance_spec(tile("plant", [180.0, 120.0]))
            .instance_spec(tile("grass", grass).depth(depth))
            .instance_spec(tile("mark", [180.0, 40.0]));
        let scene = if travels {
            travelling(scene, "mark")
        } else {
            scene.camera("mark", 1.0)
        };
        let built = scene
            .aesthetic_step("tween", &["grass"], 0.2, 0.8, slide())
            .step("tween", &["plant"], 0.8, 1.6, slide())
            .build()
            .unwrap();
        built
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::Waiting)
            .count()
    };
    for (grass, travels) in [([225.0, 50.0], false), ([205.0, 100.0], true)] {
        assert_eq!(waiting(1.0, grass, travels), 1);
        assert_eq!(waiting(0.5, grass, travels), 0);
    }
}

#[test]
fn a_stream_and_a_connector_lie_at_the_depth_of_what_they_leave() {
    let (registry, theme) = (registry(), THEME.build());
    let full = |amount: f64| PartState {
        scale_y: amount,
        ..PartState::default()
    };
    let vessel = |name: &str, at: [f64; 2], amount: f64| {
        InstanceSpec::scene(name, name, at)
            .slot("liquid", "liquid")
            .part("liquid", full(amount))
            .depth(2.0)
    };
    let scene = stage("pour", &registry, &theme)
        .instance_spec(vessel("flask", [70.0, 120.0], 0.6))
        .instance_spec(vessel("tub", [140.0, 235.0], 0.0))
        .step(
            "tween",
            &["flask"],
            0.2,
            0.8,
            Params::new().with("rotate", 120.0),
        )
        .step("connect", &["flask", "tub"], 0.5, 1.5, Params::new())
        .build()
        .unwrap()
        .output;
    let root = &scene.timeline().root;
    let group = root.find("camera--depth-1").unwrap();
    for id in ["flask", "tub", "flask--stream-liquid", "ov0"] {
        assert!(group.find(id).is_some(), "{id}");
    }
    assert!(root.find("camera--depth-2").is_none());
}
