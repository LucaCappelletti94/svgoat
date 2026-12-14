//! Connector contracts.

use core::time::Duration;
use svgoat::geom::Point;
use svgoat::render::Renderer;
use svgoat::scene::StandardScene;
use svgoat::xml::{Element, Node, Svg};
use svgoat::{Params, Rect, Registry, RenderCtx, Scene, SceneBuilder, SvgAsset};
use svgoat_test_support::pacing::UNPACED;
use svgoat_test_support::theme::DEFAULT;

const BOX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><rect x="1" y="1" width="38" height="38" fill="none" stroke="role:ink"/><circle id="anchor-origin" cx="20" cy="20" r="1"/><circle id="anchor-east" cx="40" cy="20" r="1"/><circle id="anchor-west" cx="0" cy="20" r="1"/></svg>"#;
const PATH: &str = "svgoat-ov0";
const VIEW_WIDTH: f64 = 240.0;
const PIXELS: u32 = 480;
const WIDTH: f64 = 4.0;
const DURATION: f64 = 4.0;
const START: Point = Point::new(80.0, 100.0);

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

fn scene(moving: bool, params: Params) -> StandardScene {
    let mut registry = Registry::standard();
    registry.register_asset("box", SvgAsset::parse(BOX).unwrap());
    let theme = DEFAULT.build();
    let mut builder = SceneBuilder::new(
        "connector",
        Rect::new(0.0, 0.0, VIEW_WIDTH, 200.0),
        Duration::from_secs(4),
        &registry,
        &theme,
    )
    .allowances(UNPACED)
    .instance("a", "box", [60.0, 100.0])
    .instance("b", "box", [180.0, 100.0])
    .step("connect", &["a", "b"], 0.0, DURATION, params);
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

/// Centres, in scene units, of the pixels the connector changes in the PNG frame at `time`.
fn painted(scene: &StandardScene, time: f64) -> Vec<Point> {
    let full = svgoat::compile::frame_element(scene.timeline(), time, &RenderCtx::default());
    let mut bare = full.clone();
    without(&mut bare, PATH);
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

#[test]
fn png_frames_draw_the_connector_between_the_anchors_where_they_are() {
    for params in [stroked(), tapered()] {
        let scene = scene(true, params);
        for time in [0.5, 1.6, 2.0, 2.4, 3.5] {
            let end = end(&scene, time);
            let painted = painted(&scene, time);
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
fn smil_path_data_takes_the_frames_at_its_key_times() {
    for params in [stroked(), tapered()] {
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
    for params in [stroked(), tapered()] {
        let svg = svgoat::compile::animated(scene(false, params).timeline(), &RenderCtx::default());
        assert!(!svg.as_str().contains("<animate"));
    }
}

#[test]
fn reduced_motion_swaps_in_the_poster_path() {
    let scene = scene(true, stroked());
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
