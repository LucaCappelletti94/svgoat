//! Connector contracts.

use core::time::Duration;
use svgoat::connector::Width;
use svgoat::geom::Point;
use svgoat::render::Renderer;
use svgoat::scene::StandardScene;
use svgoat::theme::Theme;
use svgoat::xml::{Element, Node, Svg};
use svgoat::{
    AnimError, Animation, AnimationContext, AnimationKind, BuildError, InstanceSpec, Overlay,
    ParamSpec, Params, Rect, Registry, RenderCtx, Repeat, Requirements, Scene, SceneBuilder,
    SvgAsset, TargetPoint, TargetReq,
};
use svgoat_test_support::pacing::UNPACED;
use svgoat_test_support::theme::DEFAULT;

const BOX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><rect x="1" y="1" width="38" height="38" fill="none" stroke="role:ink"/><circle id="anchor-origin" cx="20" cy="20" r="1"/><circle id="anchor-east" cx="40" cy="20" r="1"/><circle id="anchor-west" cx="0" cy="20" r="1"/></svg>"#;
const ARM: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><g id="part-arm"><rect x="18" y="0" width="4" height="20" fill="role:ink"/><circle id="anchor-tip" cx="20" cy="0" r="1"/></g><circle id="anchor-origin" cx="20" cy="20" r="1"/><circle id="anchor-pivot-arm" cx="20" cy="20" r="1"/></svg>"#;
const PATH: &str = "svgoat-ov0";
const VIEW_WIDTH: f64 = 240.0;
const PIXELS: u32 = 480;
const WIDTH: f64 = 4.0;
const DURATION: f64 = 4.0;
const START: Point = Point::new(80.0, 100.0);
const DASH: f64 = 8.0;
const GAP: f64 = 10.0;

fn stroked() -> Params {
    Params::new()
        .with("anchor-1", "east")
        .with("anchor-2", "west")
        .with("width", WIDTH)
        .with("draw", 0.0)
        .with("fade", 0.0)
}

fn tapered() -> Params {
    stroked().with("start-width", WIDTH).with("end-width", 1.0)
}

fn dashed() -> Params {
    stroked().with("dash", DASH).with("gap", GAP)
}

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("box", SvgAsset::parse(BOX).unwrap());
    registry.register_asset("arm", SvgAsset::parse(ARM).unwrap());
    registry
}

/// A scene of [`DURATION`] seconds with a box `a` and an instance `b` of `second` to its right.
fn builder<'a>(registry: &'a Registry, theme: &'a Theme, second: &str) -> SceneBuilder<'a> {
    SceneBuilder::new(
        "connector",
        Rect::new(0.0, 0.0, VIEW_WIDTH, 200.0),
        Duration::from_secs(4),
        registry,
        theme,
    )
    .allowances(UNPACED)
    .instance("a", "box", [60.0, 100.0])
    .instance("b", second, [180.0, 100.0])
}

fn scene(moving: bool, params: Params) -> StandardScene {
    let (registry, theme) = (registry(), DEFAULT.build());
    let mut builder =
        builder(&registry, &theme, "box").step("connect", &["a", "b"], 0.0, DURATION, params);
    if moving {
        builder = builder.step(
            "move",
            &["b"],
            1.0,
            3.0,
            Params::new().with("by", [0.0, 60.0]),
        );
    }
    builder.build().unwrap().output
}

/// Where the connector ends at `time`, the west anchor of `b` wherever its moves take it.
fn end(scene: &StandardScene, time: f64) -> Point {
    let pose = scene.timeline().tracks["b"].pose_at(time);
    Point::new(160.0 + pose.translate_x, 100.0 + pose.translate_y)
}

fn distance_to_segment(point: Point, from: Point, to: Point) -> f64 {
    let (along_x, along_y) = (to.x - from.x, to.y - from.y);
    let share = (((point.x - from.x) * along_x + (point.y - from.y) * along_y)
        / (along_x * along_x + along_y * along_y))
        .clamp(0.0, 1.0);
    libm::hypot(
        point.x - from.x - along_x * share,
        point.y - from.y - along_y * share,
    )
}

fn without(element: &mut Element, id: &str) {
    element
        .children
        .retain(|child| !matches!(child, Node::Element(inner) if inner.id() == Some(id)));
    for child in element.elements_mut() {
        without(child, id);
    }
}

/// Centres, in scene units, of the pixels the connector of element `id` changes in the PNG frame
/// at `time`.
fn painted(scene: &StandardScene, time: f64, id: &str) -> Vec<Point> {
    let full = svgoat::compile::frame_element(scene.timeline(), time, &RenderCtx::default());
    let mut bare = full.clone();
    without(&mut bare, id);
    let renderer = Renderer::new();
    let with = renderer.rasterise(&Svg::from_root(full), PIXELS).unwrap();
    let without = renderer.rasterise(&Svg::from_root(bare), PIXELS).unwrap();
    let per = f64::from(PIXELS) / VIEW_WIDTH;
    with.pixels()
        .iter()
        .zip(without.pixels())
        .zip(0_u32..)
        .filter(|((drawn, bare), _)| drawn != bare)
        .map(|(_, index)| {
            Point::new(
                (f64::from(index % PIXELS) + 0.5) / per,
                (f64::from(index / PIXELS) + 0.5) / per,
            )
        })
        .collect()
}

/// Command letters and numbers of path data.
fn commands(data: &str) -> (String, Vec<f64>) {
    let mut letters = String::new();
    let mut numbers = Vec::new();
    let spaced: String = data
        .chars()
        .flat_map(|character| {
            if character.is_ascii_alphabetic() {
                vec![' ', character, ' ']
            } else {
                vec![character]
            }
        })
        .collect();
    for token in spaced.split_whitespace() {
        match token.parse::<f64>() {
            Ok(number) => numbers.push(number),
            Err(_) => letters.push_str(token),
        }
    }
    (letters, numbers)
}

/// Whether some of `painted` lies within a unit of `share` of the way from `from` to `to`.
fn reaches(painted: &[Point], (from, to): (Point, Point), share: f64) -> bool {
    let on = Point::new(
        from.x + (to.x - from.x) * share,
        from.y + (to.y - from.y) * share,
    );
    painted
        .iter()
        .any(|point| libm::hypot(point.x - on.x, point.y - on.y) < 1.0)
}

/// Whether `painted` lies along the segment from `from` to `to`, as a stroke [`WIDTH`] wide.
fn traces(painted: &[Point], (from, to): (Point, Point)) -> bool {
    painted
        .iter()
        .all(|point| distance_to_segment(*point, from, to) <= WIDTH / 2.0 + 1.0)
        && (1..10).all(|step| reaches(painted, (from, to), f64::from(step) / 10.0))
}

/// Whether `painted` covers the middle of every dash and leaves the middle of every gap clear,
/// the pattern laid from `from` towards `to` and drawn along its first `drawn` scene units, with
/// nothing past the round cap of its tip.
fn dashes(painted: &[Point], (from, to): (Point, Point), drawn: f64) -> bool {
    let length = from.distance(to);
    let along = |point: &Point| {
        ((point.x - from.x) * (to.x - from.x) + (point.y - from.y) * (to.y - from.y)) / length
    };
    let mut start = 0.0;
    let mut laid = true;
    while start < length {
        let (dash, gap) = (start + DASH / 2.0, start + DASH + GAP / 2.0);
        if dash + 1.0 < drawn {
            laid &= reaches(painted, (from, to), dash / length);
        }
        if gap < length {
            laid &= !reaches(painted, (from, to), gap / length);
        }
        start += DASH + GAP;
    }
    laid && painted
        .iter()
        .all(|point| along(point) <= drawn + WIDTH / 2.0 + 1.0)
}

/// Last point of path data.
fn last_point(data: &str) -> Point {
    let (_, numbers) = commands(data);
    Point::new(numbers[numbers.len() - 2], numbers[numbers.len() - 1])
}

fn frame_data(scene: &StandardScene, time: f64) -> String {
    svgoat::compile::frame_element(scene.timeline(), time, &RenderCtx::default())
        .find(PATH)
        .and_then(|path| path.get("d"))
        .unwrap()
        .to_owned()
}

fn animated(scene: &StandardScene) -> Element {
    Element::parse(svgoat::compile::animated(scene.timeline(), &RenderCtx::default()).as_str())
        .unwrap()
}

fn smil(root: &Element) -> (Vec<f64>, Vec<String>) {
    let animate = root
        .find(PATH)
        .and_then(|path| path.elements().find(|child| child.name == "animate"))
        .unwrap();
    (
        animate
            .get("keyTimes")
            .unwrap()
            .split(';')
            .map(|time| time.parse().unwrap())
            .collect(),
        animate
            .get("values")
            .unwrap()
            .split(';')
            .map(str::to_owned)
            .collect(),
    )
}

/// An indicator joining the east anchor of its first target to `anchor` of target number
/// `target`, drawn beneath `under` or on the first target.
struct Joiner {
    target: usize,
    anchor: Option<&'static str>,
    under: Option<&'static str>,
    on: bool,
}

impl Animation for Joiner {
    fn kind(&self) -> AnimationKind {
        AnimationKind::Indicator
    }

    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("start"), TargetReq::new("end")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let mut overlay = Overlay::connector(
            vec![
                TargetPoint {
                    target: 0,
                    anchor: Some("east".to_owned()),
                    offset: Point::default(),
                },
                TargetPoint {
                    target: self.target,
                    anchor: self.anchor.map(str::to_owned),
                    offset: Point::default(),
                },
            ],
            1.0,
            Width::Stroke(WIDTH),
            "ink",
        );
        if let Some(under) = self.under {
            overlay = overlay.under(under);
        }
        if self.on {
            overlay = overlay.on(0);
        }
        context.overlay(overlay);
        Ok(())
    }
}

fn joined(joiner: Joiner) -> Result<StandardScene, BuildError> {
    let mut registry = registry();
    registry.register_animation("join", joiner);
    let theme = DEFAULT.build();
    SceneBuilder::new(
        "joined",
        Rect::new(0.0, 0.0, VIEW_WIDTH, 200.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .allowances(UNPACED)
    .instance_spec(InstanceSpec::new("a", "box", [60.0, 100.0]).strokes_follow_size())
    .instance("b", "box", [180.0, 100.0])
    .step("join", &["a", "b"], 0.0, DURATION, Params::new())
    .build()
    .map(|built| built.output)
}

#[test]
fn the_connect_step_draws_the_connector_on_from_its_start_and_fades_it_out() {
    let (registry, theme) = (registry(), DEFAULT.build());
    let scene = builder(&registry, &theme, "box")
        .step(
            "connect",
            &["a", "b"],
            1.0,
            DURATION,
            Params::new()
                .with("anchor-1", "east")
                .with("anchor-2", "west")
                .with("width", WIDTH),
        )
        .build()
        .unwrap()
        .output;
    let ends = (START, Point::new(160.0, 100.0));
    assert_eq!(painted(&scene, 0.5, PATH), []);
    let early = painted(&scene, 1.05, PATH);
    assert!(reaches(&early, ends, 0.02) && !reaches(&early, ends, 0.95));
    assert!(traces(&painted(&scene, 2.0, PATH), ends));
    let opacity = |time| scene.timeline().tracks["ov0"].pose_at(time).opacity;
    assert!((opacity(2.0) - 1.0).abs() < 1e-9);
    assert!(opacity(3.9) > 0.0 && opacity(3.9) < 1.0);
    let (_, values) = smil(&animated(&scene));
    let (_, held) = commands(&values[0]);
    assert!(
        held.chunks(2)
            .all(|pair| (pair[0] - START.x).abs() < 1e-3 && (pair[1] - START.y).abs() < 1e-3),
        "hidden before it starts, it holds its first drawn shape: {}",
        values[0]
    );
}

#[test]
fn an_anchor_on_a_turning_part_carries_the_connector_end() {
    let (registry, theme) = (registry(), DEFAULT.build());
    let scene = builder(&registry, &theme, "arm")
        .step(
            "connect",
            &["a", "b"],
            0.0,
            DURATION,
            Params::new()
                .with("anchor-2", "tip")
                .with("draw", 0.0)
                .with("fade", 0.0),
        )
        .step(
            "tween",
            &["b"],
            1.0,
            2.0,
            Params::new().with("part", "arm").with("rotate", 90.0),
        )
        .build()
        .unwrap()
        .output;
    let data = |time| frame_data(&scene, time);
    assert_eq!(commands(&data(0.5)).1[..2], [60.0, 100.0]);
    for (time, tip) in [
        (0.5, Point::new(180.0, 80.0)),
        (3.0, Point::new(200.0, 100.0)),
    ] {
        let end = last_point(&data(time));
        assert!(end.distance(tip) < 1e-3, "at {time}s the end is at {end:?}");
    }
}

#[test]
fn a_jump_of_an_end_stays_a_jump_and_a_single_play_freezes() {
    let (registry, theme) = (registry(), DEFAULT.build());
    let scene = builder(&registry, &theme, "box")
        .step("connect", &["a", "b"], 0.0, DURATION, stroked())
        .step(
            "move",
            &["b"],
            1.0,
            3.0,
            Params::new()
                .with("by", [0.0, 60.0])
                .with("easing", "steps-1"),
        )
        .build()
        .unwrap()
        .output;
    let (key_times, values) = smil(&animated(&scene));
    assert!(
        key_times
            .windows(2)
            .zip(values.windows(2))
            .any(|(times, values)| times[1] - times[0] < 1e-5 && values[0] != values[1]),
        "{key_times:?}"
    );
    let once = RenderCtx {
        repeat: Repeat::Once,
        ..RenderCtx::default()
    };
    let root = Element::parse(svgoat::compile::animated(scene.timeline(), &once).as_str()).unwrap();
    let animate = root
        .find(PATH)
        .and_then(|path| path.elements().find(|child| child.name == "animate"))
        .unwrap();
    assert_eq!(
        (animate.get("fill"), animate.get("repeatCount")),
        (Some("freeze"), None)
    );
}

#[test]
fn connector_points_must_name_targets_anchors_and_instances_that_exist() {
    let joiner = |target, anchor, under| Joiner {
        target,
        anchor,
        under,
        on: false,
    };
    assert!(matches!(
        joined(joiner(5, None, None)),
        Err(BuildError::Animation { .. })
    ));
    assert!(matches!(
        joined(joiner(1, Some("nowhere"), None)),
        Err(BuildError::MissingPart { kind: "anchor", name, .. }) if name == "nowhere"
    ));
    assert!(matches!(
        joined(joiner(1, Some("west"), Some("ghost"))),
        Err(BuildError::UnknownInstance { name, .. }) if name == "ghost"
    ));
}

#[test]
fn a_connector_on_an_instance_is_drawn_between_the_same_points() {
    let scene = joined(Joiner {
        target: 1,
        anchor: Some("west"),
        under: None,
        on: true,
    })
    .unwrap();
    assert!(traces(
        &painted(&scene, 1.0, "svgoat-a--ov0"),
        (START, Point::new(160.0, 100.0))
    ));
}

#[test]
fn a_connector_through_a_missing_element_draws_nothing() {
    let mut timeline = scene(true, stroked()).timeline().clone();
    timeline
        .tracks
        .get_mut("ov0")
        .and_then(|track| track.connector.as_mut())
        .expect("The overlay draws a connector.")
        .points[1]
        .element = "nowhere".to_owned();
    let frame = svgoat::compile::frame_element(&timeline, 2.0, &RenderCtx::default());
    assert_eq!(frame.find(PATH).and_then(|path| path.get("d")), None);
    let svg = svgoat::compile::animated(&timeline, &RenderCtx::default());
    assert!(!svg.as_str().contains("<animate"));
}

#[test]
fn prefixed_timelines_keep_their_connectors() {
    let scene = scene(true, stroked());
    let mut prefixed = scene.timeline().clone();
    prefixed.prefix_ids("x-");
    let frame = svgoat::compile::frame_element(&prefixed, 2.0, &RenderCtx::default());
    assert_eq!(
        frame.find("svgoat-x-ov0").and_then(|path| path.get("d")),
        Some(frame_data(&scene, 2.0).as_str())
    );
}

#[test]
fn png_frames_draw_the_connector_between_the_anchors_where_they_are() {
    for params in [stroked(), tapered()] {
        let scene = scene(true, params);
        for time in [0.5, 1.6, 2.0, 2.4, 3.5] {
            let end = end(&scene, time);
            let painted = painted(&scene, time, PATH);
            let stray = painted
                .iter()
                .find(|point| distance_to_segment(**point, START, end) > WIDTH / 2.0 + 1.0);
            assert_eq!(stray, None, "at {time}s, connector to {end:?}");
            for step in 1..10 {
                let share = f64::from(step) / 10.0;
                let on = Point::new(
                    START.x + (end.x - START.x) * share,
                    START.y + (end.y - START.y) * share,
                );
                assert!(
                    painted
                        .iter()
                        .any(|point| libm::hypot(point.x - on.x, point.y - on.y) < 1.0),
                    "at {time}s nothing is drawn at {on:?}"
                );
            }
        }
    }
}

#[test]
fn a_dashed_connector_keeps_its_dashes_in_place_as_it_reshapes_and_draws_on() {
    let moving = scene(true, dashed());
    for time in [0.5, 2.0, 3.5] {
        let end = end(&moving, time);
        assert!(
            dashes(
                &painted(&moving, time, PATH),
                (START, end),
                START.distance(end)
            ),
            "at {time}s, connector to {end:?}"
        );
    }
    let (registry, theme) = (registry(), DEFAULT.build());
    let drawing = builder(&registry, &theme, "box")
        .step(
            "connect",
            &["a", "b"],
            0.0,
            DURATION,
            dashed().with("draw", 2.0).with("draw-easing", "linear"),
        )
        .build()
        .unwrap()
        .output;
    let ends = (START, Point::new(160.0, 100.0));
    for time in [0.6, 1.0, 1.4] {
        let drawn = drawing.timeline().tracks["ov0"].pose_at(time).draw * START.distance(ends.1);
        assert!(drawn > DASH + GAP && drawn < START.distance(ends.1) - GAP);
        assert!(
            dashes(&painted(&drawing, time, PATH), ends, drawn),
            "at {time}s, drawn along {drawn}"
        );
    }
}

#[test]
fn every_output_writes_the_dash_pattern_in_scene_units() {
    let scene = scene(true, dashed());
    let check = |path: &Element| {
        assert_eq!(path.get("stroke-dasharray"), Some("8 10"), "{path:?}");
        assert_eq!(path.get("pathLength"), None, "{path:?}");
        assert_eq!(path.get("stroke-dashoffset"), None, "{path:?}");
    };
    let frame = svgoat::compile::frame_element(scene.timeline(), 2.0, &RenderCtx::default());
    check(frame.find(PATH).unwrap());
    let root = animated(&scene);
    check(root.find(PATH).unwrap());
    let mut stills = 0;
    root.walk(&mut |element| {
        if element.get("class") == Some("svgoat-r") {
            check(element);
            stills += 1;
        }
    });
    assert_eq!(stills, 1);
}

#[test]
fn a_dash_or_a_gap_alone_sets_both_and_a_dashed_connector_cannot_taper() {
    let pattern = |params| {
        svgoat::compile::frame_element(scene(false, params).timeline(), 1.0, &RenderCtx::default())
            .find(PATH)
            .unwrap()
            .get("stroke-dasharray")
            .map(str::to_owned)
    };
    assert_eq!(pattern(stroked().with("gap", 5.0)).as_deref(), Some("5 5"));
    assert_eq!(pattern(stroked().with("dash", 3.0)).as_deref(), Some("3 3"));
    assert_eq!(pattern(stroked()), None);
    assert_eq!(pattern(tapered()), None);
    let (registry, theme) = (registry(), DEFAULT.build());
    for tapering in ["start-width", "end-width"] {
        let built = builder(&registry, &theme, "box")
            .step(
                "connect",
                &["a", "b"],
                0.0,
                DURATION,
                dashed().with(tapering, 1.0),
            )
            .build();
        assert!(
            matches!(built, Err(BuildError::Animation { .. })),
            "{tapering}"
        );
    }
}

#[test]
fn smil_path_data_takes_the_frames_at_its_key_times() {
    for params in [stroked(), tapered(), dashed()] {
        let scene = scene(true, params);
        let root = animated(&scene);
        let animate = root
            .find(PATH)
            .and_then(|path| path.elements().find(|child| child.name == "animate"))
            .unwrap();
        assert_eq!(animate.get("attributeName"), Some("d"));
        assert_eq!(animate.get("calcMode"), Some("linear"));
        assert_eq!(animate.get("dur"), Some("4s"));
        assert_eq!(animate.get("repeatCount"), Some("indefinite"));
        let key_times: Vec<f64> = animate
            .get("keyTimes")
            .unwrap()
            .split(';')
            .map(|time| time.parse().unwrap())
            .collect();
        let values: Vec<&str> = animate.get("values").unwrap().split(';').collect();
        assert_eq!(key_times.len(), values.len());
        assert_eq!(key_times.first(), Some(&0.0));
        assert_eq!(key_times.last(), Some(&1.0));
        assert!(key_times.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            key_times
                .iter()
                .all(|&time| !(1e-9..0.24).contains(&time) && !(0.76..1.0).contains(&time)),
            "the ends stand still outside 1s to 3s, so no key falls there: {key_times:?}"
        );
        let sampled_while_moving = 2.0 * RenderCtx::default().sample_rate;
        assert!(
            f64::from(u32::try_from(values.len()).unwrap()) < sampled_while_moving,
            "{} values, one per sample or more",
            values.len()
        );
        let structure = commands(values[0]).0;
        for (time, value) in key_times.iter().zip(&values) {
            let (letters, numbers) = commands(value);
            assert_eq!(letters, structure);
            let (_, framed) = commands(&frame_data(&scene, time * DURATION));
            assert_eq!(numbers.len(), framed.len());
            for (written, drawn) in numbers.iter().zip(&framed) {
                assert!(
                    (written - drawn).abs() < 0.1,
                    "at {}s: {value} against {framed:?}",
                    time * DURATION
                );
            }
        }
    }
}

#[test]
fn still_connectors_write_no_animation() {
    for params in [stroked(), tapered(), dashed()] {
        let svg = svgoat::compile::animated(scene(false, params).timeline(), &RenderCtx::default());
        assert!(!svg.as_str().contains("<animate"));
    }
    let mut instant = scene(true, stroked()).timeline().clone();
    instant.duration = 0.0;
    let svg = svgoat::compile::animated(&instant, &RenderCtx::default());
    assert!(!svg.as_str().contains("<animate"));
}

#[test]
fn reduced_motion_swaps_in_the_poster_path() {
    let (registry, theme) = (registry(), DEFAULT.build());
    let scene = builder(&registry, &theme, "box")
        .caption("1", "Joined")
        .step("connect", &["a", "b"], 0.0, DURATION, stroked())
        .step(
            "move",
            &["b"],
            1.0,
            3.0,
            Params::new().with("by", [0.0, 60.0]),
        )
        .build()
        .unwrap()
        .output;
    let root = animated(&scene);
    let moving = root.find(PATH).unwrap();
    assert!(
        moving
            .get("class")
            .is_some_and(|class| class.split(' ').any(|name| name == "svgoat-m"))
    );
    let mut stills = Vec::new();
    root.walk(&mut |element| {
        if element.get("class") == Some("svgoat-r") {
            stills.push(element.clone());
        }
    });
    let [still] = stills.as_slice() else {
        panic!("one still copy, found {stills:?}");
    };
    assert_eq!(still.id(), None);
    assert_eq!(still.children, Vec::<Node>::new());
    let poster = frame_data(&scene, DURATION);
    assert_eq!(still.get("d"), Some(poster.as_str()));
    assert_eq!(moving.get("d"), Some(poster.as_str()));
    let mut css = String::new();
    root.walk(&mut |element| {
        if element.name == "style" {
            css.push_str(&element.text());
        }
    });
    assert!(css.contains(
        ".svgoat-r{display:none}@media (prefers-reduced-motion:reduce){.svgoat-m{display:none}.svgoat-r{display:inline}}"
    ));
}

#[test]
fn under_draws_the_connector_directly_beneath_the_instance() {
    let order = |params: Params| {
        let frame = svgoat::compile::frame_element(
            scene(false, params).timeline(),
            1.0,
            &RenderCtx::default(),
        );
        let mut ids = Vec::new();
        frame.walk(&mut |element| ids.extend(element.id().map(str::to_owned)));
        let position = |id: &str| ids.iter().position(|seen| seen == id).unwrap();
        (position("svgoat-a"), position(PATH), position("svgoat-b"))
    };
    let (first, path, second) = order(stroked().with("under", "b"));
    assert!(first < path && path < second);
    let (_, path, second) = order(stroked());
    assert!(path > second);
}
