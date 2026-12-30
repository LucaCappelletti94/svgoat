//! Animated output kept within the tolerance of the timeline it draws.

use std::{collections::BTreeMap, f64::consts::PI, sync::Arc};

use svgoat::{
    Ease, Easing, Point, Rect, RenderCtx, compile,
    geom::Affine,
    timeline::{Basis, Channel, Contour, Key, Outline, Prop, Strokes, Timeline, Track},
    xml::Element,
};
use svgoat_test_support::css::{Keyframes, keyframes, transform_rule};

#[test]
fn referenced_shapes_preserve_explicit_inherited_widths() {
    for shape in [
        r##"<path id="dot" stroke="#000" stroke-width="3" d="M0 0L1 0"/>"##,
        r##"<g id="dot"><path stroke="#000" stroke-width="3" d="M0 0L1 0"/></g>"##,
    ] {
        let mut root = Element::parse(&format!(r##"<svg xmlns="http://www.w3.org/2000/svg"><g stroke-width="3">{shape}</g><g stroke-width="1"><use href="#dot" y="5"/></g></svg>"##)).unwrap();
        root.name = "g".into();
        let timeline = Timeline {
            view_box: Rect::new(0.0, 0.0, 10.0, 10.0),
            duration: 0.0,
            defs: Vec::new(),
            root,
            tracks: BTreeMap::new(),
        };
        let rendered = compile::frame(&timeline, 0.0, &RenderCtx::default());
        let root = Element::parse(rendered.as_str()).unwrap();
        let referenced = root.find("svgoat-dot").unwrap();
        let shape = if referenced.name == "g" {
            referenced.elements().next().unwrap()
        } else {
            referenced
        };
        assert_eq!(shape.get("stroke-width"), Some("3"));
    }
}

/// Seconds the fixture plays.
const DURATION: f64 = 2.0;

/// A channel of `prop` from `from` to `to` over the whole fixture along `curve`.
fn sampled(prop: Prop, from: f64, to: f64, curve: fn(f64) -> f64) -> Channel {
    Channel::new(
        prop,
        Basis::Relative,
        vec![
            Key::new(0.0, from).eased(Easing::Custom(Arc::new(curve))),
            Key::new(DURATION, to),
        ],
    )
}

/// Corners of a wavy surface over a rectangle at `time`.
fn surface(time: f64) -> Vec<Point> {
    let mut corners: Vec<Point> = (0..=24)
        .map(|index| {
            let x = f64::from(index) * 5.0;
            Point::new(
                x,
                40.0 + 3.0 * libm::sin(x / 20.0 + 3.0 * time) * libm::exp(-time),
            )
        })
        .collect();
    corners.extend([Point::new(120.0, 90.0), Point::new(0.0, 90.0)]);
    corners
}

/// A rectangle that slides, turns, swells and fades along curves CSS cannot ease, a rectangle that
/// only slides, and a path whose surface waves.
fn timeline() -> Timeline {
    let item = Track {
        pivot: Point::new(60.0, 50.0),
        axis: 0.0,
        to_parent: Affine::default(),
        channels: vec![
            sampled(Prop::TranslateX, 0.0, 80.0, |progress| progress * progress),
            sampled(Prop::TranslateY, 0.0, 10.0, |progress| {
                libm::sin(progress * 3.0 * PI) * (1.0 - progress)
            }),
            sampled(Prop::Rotate, 0.0, 30.0, |progress| {
                progress * progress * progress
            }),
            sampled(Prop::ScaleX, 1.0, 1.5, f64::sqrt),
            sampled(Prop::Opacity, 1.0, 0.2, |progress| progress * progress),
        ],
        poster: Vec::new(),
        outlines: Vec::new(),
        contours: Vec::new(),
        strokes: Strokes::Inherited,
        connector: None,
        depth: None,
    };
    let slide = Track {
        pivot: Point::new(10.0, 10.0),
        channels: vec![Channel::new(
            Prop::TranslateX,
            Basis::Relative,
            vec![Key::new(0.0, 0.0), Key::new(0.5, 0.0), Key::new(1.0, 40.0)],
        )],
        ..Track::default()
    };
    let surface = Track {
        outlines: (0..=60)
            .map(|frame| {
                let time = f64::from(frame) / 30.0;
                Outline {
                    time,
                    corners: surface(time),
                }
            })
            .collect(),
        contours: vec![Contour {
            corners: 27,
            closed: true,
        }],
        ..Track::default()
    };
    Timeline {
        view_box: Rect::new(0.0, 0.0, 200.0, 100.0),
        duration: DURATION,
        defs: Vec::new(),
        root: Element::new("g")
            .child(Element::new("rect").with("id", "item").with("width", "40"))
            .child(Element::new("rect").with("id", "slide").with("width", "20"))
            .child(Element::new("path").with("id", "surface")),
        tracks: BTreeMap::from([
            ("item".into(), item),
            ("slide".into(), slide),
            ("surface".into(), surface),
        ]),
    }
}

/// Render options keeping the fixture's ids, writing numbers within `tolerance`.
fn options(tolerance: f64) -> RenderCtx {
    RenderCtx {
        prefix: String::new(),
        tolerance,
        ..RenderCtx::default()
    }
}

/// The transform `rule` draws at `time`, each custom property it reads animated by `animations`.
fn transform_at(animations: &BTreeMap<String, Keyframes>, rule: &str, time: f64) -> Affine {
    let mut value = rule.to_owned();
    for (property, frames) in animations {
        value = value.replace(
            &format!("var({property})"),
            &value_at(frames, property, time),
        );
    }
    Affine::parse(&value.replace("px", "").replace("deg", "")).unwrap()
}

/// Numbers of a CSS value in order, with the function names and units between them.
fn split_numbers(value: &str) -> (String, Vec<f64>) {
    let mut shape = String::new();
    let mut numbers = Vec::new();
    let mut number = String::new();
    for character in value.chars() {
        if character == '.' || character.is_ascii_digit() || (character == '-' && number.is_empty())
        {
            number.push(character);
            continue;
        }
        if !number.is_empty() {
            numbers.push(number.parse().unwrap());
            number.clear();
            shape.push('#');
        }
        if character == '-' {
            number.push(character);
        } else {
            shape.push(character);
        }
    }
    if !number.is_empty() {
        numbers.push(number.parse().unwrap());
        shape.push('#');
    }
    (shape, numbers)
}

/// Progress `timing`, a CSS timing function, gives `progress`, as a browser computes it.
fn eased(timing: &str, progress: f64) -> f64 {
    let easing = if timing == "linear" {
        Easing::Linear
    } else if let Some(count) = timing
        .strip_prefix("steps(")
        .and_then(|rest| rest.strip_suffix(",end)"))
    {
        Easing::Steps(count.parse().unwrap())
    } else {
        let points: Vec<f32> = timing
            .strip_prefix("cubic-bezier(")
            .and_then(|rest| rest.strip_suffix(')'))
            .unwrap()
            .split(',')
            .map(|point| point.parse().unwrap())
            .collect();
        Easing::CubicBezier(points[0], points[1], points[2], points[3])
    };
    easing.apply(progress)
}

/// The value `frames` give `property` at `time`, interpolated number by number as a browser does
/// between keyframes listing the same functions.
fn value_at(frames: &Keyframes, property: &str, time: f64) -> String {
    let percent = time / DURATION * 100.0;
    let after = frames
        .iter()
        .position(|(at, _)| *at >= percent - 1e-9)
        .unwrap();
    let (end, to) = &frames[after];
    if after == 0 || (*end - percent).abs() < 1e-9 {
        return to[property].clone();
    }
    let (start, from) = &frames[after - 1];
    let timing = from
        .get("animation-timing-function")
        .map_or("linear", String::as_str);
    let ((shape, first), (other, last)) =
        (split_numbers(&from[property]), split_numbers(&to[property]));
    assert_eq!(
        shape, other,
        "keyframes of one animation list the same functions"
    );
    let progress = eased(timing, (percent - start) / (end - start));
    let mut numbers = first
        .iter()
        .zip(&last)
        .map(|(first, last)| first + (last - first) * progress);
    shape
        .chars()
        .map(|character| {
            if character == '#' {
                numbers.next().unwrap().to_string()
            } else {
                character.to_string()
            }
        })
        .collect()
}

/// What the fixture draws at one time.
struct Drawn {
    item: Affine,
    slide: Affine,
    opacity: f64,
    surface: Vec<Point>,
}

/// The keyframes of an animated render of the fixture, with the transform rules of the elements
/// that move.
struct Animation {
    item: (BTreeMap<String, Keyframes>, String),
    slide: (BTreeMap<String, Keyframes>, String),
    surface: BTreeMap<String, Keyframes>,
}

impl Animation {
    /// The keyframes of the fixture rendered within `tolerance`.
    fn new(tolerance: f64) -> Self {
        let svg = compile::animated(&timeline(), &options(tolerance));
        let svg = svg.as_str();
        let moving = |id: &str| (keyframes(svg, id), transform_rule(svg, id));
        Self {
            item: moving("item"),
            slide: moving("slide"),
            surface: keyframes(svg, "surface"),
        }
    }

    /// What a browser draws at `time`.
    fn at(&self, time: f64) -> Drawn {
        let (_, corners) = split_numbers(&value_at(&self.surface["d"], "d", time));
        Drawn {
            item: transform_at(&self.item.0, &self.item.1, time),
            slide: transform_at(&self.slide.0, &self.slide.1, time),
            opacity: value_at(&self.item.0["opacity"], "opacity", time)
                .parse()
                .unwrap(),
            surface: corners
                .chunks(2)
                .map(|pair| Point::new(pair[0], pair[1]))
                .collect(),
        }
    }
}

/// What the timeline places at `time`.
fn placed(timeline: &Timeline, time: f64) -> Drawn {
    let frame = compile::frame_element(timeline, time, &options(0.0));
    let transform = |id: &str| {
        frame
            .find(id)
            .unwrap()
            .get("transform")
            .map_or_else(Affine::default, |transform| {
                Affine::parse(transform).unwrap()
            })
    };
    Drawn {
        item: transform("item"),
        slide: transform("slide"),
        opacity: timeline.tracks["item"].pose_at(time).opacity,
        surface: timeline.tracks["surface"].outline_at(time).unwrap(),
    }
}

/// Farthest any corner of the view box lands from where `expected` takes it under `drawn`.
fn displacement(drawn: &Affine, expected: &Affine) -> f64 {
    Rect::new(0.0, 0.0, 200.0, 100.0)
        .corners()
        .iter()
        .map(|&corner| drawn.apply(corner).distance(expected.apply(corner)))
        .fold(0.0, libm::fmaximum_num)
}

/// Farthest `drawn` strays from `expected` at any of `times`, as view-box displacement of the
/// transforms and of the surface corners, and as opacity difference.
fn largest_errors(
    drawn: impl Fn(f64) -> Drawn,
    expected: impl Fn(f64) -> Drawn,
    times: impl Iterator<Item = f64>,
) -> (f64, f64, f64) {
    let (mut moved, mut bent, mut faded) = (0.0_f64, 0.0_f64, 0.0_f64);
    for time in times {
        let (drawn, expected) = (drawn(time), expected(time));
        moved = libm::fmaximum_num(
            libm::fmaximum_num(moved, displacement(&drawn.item, &expected.item)),
            displacement(&drawn.slide, &expected.slide),
        );
        faded = libm::fmaximum_num(faded, (drawn.opacity - expected.opacity).abs());
        assert_eq!(drawn.surface.len(), expected.surface.len());
        for (drawn, expected) in drawn.surface.iter().zip(&expected.surface) {
            bent = libm::fmaximum_num(bent, drawn.distance(*expected));
        }
    }
    (moved, bent, faded)
}

#[test]
fn the_default_tolerance_keeps_motion_within_it_of_the_exact_animation() {
    let tolerance = RenderCtx::default().tolerance;
    let (minimized, exact) = (Animation::new(tolerance), Animation::new(0.0));
    let (moved, bent, faded) = largest_errors(
        |time| minimized.at(time),
        |time| exact.at(time),
        (0..=960).map(|step| DURATION * f64::from(step) / 960.0),
    );
    assert!(moved <= tolerance, "a transform strays {moved}");
    assert!(bent <= tolerance, "a surface corner strays {bent}");
    assert!(faded <= 1.0 / 256.0, "the opacity strays {faded}");
}

#[test]
fn a_tolerance_of_zero_keeps_every_sampled_value() {
    let (exact, timeline) = (Animation::new(0.0), timeline());
    let (moved, bent, faded) = largest_errors(
        |time| exact.at(time),
        |time| placed(&timeline, time),
        (0..=60).map(|step| f64::from(step) / 30.0),
    );
    assert!(moved <= 1e-3, "a transform strays {moved}");
    assert!(bent <= 1e-4, "a surface corner strays {bent}");
    assert!(faded <= 1e-4, "the opacity strays {faded}");
}

#[test]
fn parts_moving_along_their_own_curves_keep_them() {
    let along = |prop: Prop, end: f64, to: f64, curve: Easing| {
        Channel::new(
            prop,
            Basis::Relative,
            vec![Key::new(0.0, 0.0).eased(curve), Key::new(end, to)],
        )
    };
    let swell = Channel::new(
        Prop::ScaleX,
        Basis::Relative,
        vec![
            Key::new(0.0, 1.0),
            Key::new(1.5, 1.0),
            Key::new(DURATION, 1.5),
        ],
    );
    let timeline = Timeline {
        view_box: Rect::new(0.0, 0.0, 200.0, 100.0),
        duration: DURATION,
        defs: Vec::new(),
        root: Element::new("g").child(Element::new("rect").with("id", "eased").with("width", "40")),
        tracks: BTreeMap::from([(
            "eased".into(),
            Track {
                pivot: Point::new(20.0, 20.0),
                channels: vec![
                    along(
                        Prop::TranslateX,
                        DURATION,
                        120.0,
                        Easing::CubicBezier(0.37, 0.0, 0.63, 1.0),
                    ),
                    along(Prop::Rotate, 1.2, 90.0, Easing::Cubic(Ease::Out)),
                    along(Prop::SkewX, DURATION, 20.0, Easing::SMOOTH),
                    swell,
                ],
                ..Track::default()
            },
        )]),
    };
    let tolerance = RenderCtx::default().tolerance;
    let svg = compile::animated(&timeline, &options(tolerance));
    let animations = keyframes(svg.as_str(), "eased");
    let rule = transform_rule(svg.as_str(), "eased");
    for (property, frames) in &animations {
        assert!(
            frames
                .iter()
                .all(|(percent, _)| [0.0, 60.0, 75.0, 100.0].contains(percent)),
            "{property} is written at its keys alone"
        );
    }
    let frame = |time: f64| compile::frame_element(&timeline, time, &options(0.0));
    for step in 0..=960 {
        let time = DURATION * f64::from(step) / 960.0;
        let expected = frame(time)
            .find("eased")
            .unwrap()
            .get("transform")
            .map_or_else(Affine::default, |transform| {
                Affine::parse(transform).unwrap()
            });
        let strays = displacement(&transform_at(&animations, &rule, time), &expected);
        assert!(strays <= tolerance, "the motion strays {strays} at {time}");
    }
}

#[test]
fn the_default_tolerance_writes_a_much_smaller_animation() {
    let timeline = timeline();
    let exact = compile::animated(&timeline, &options(0.0)).as_str().len();
    let minimized = compile::animated(&timeline, &RenderCtx::default())
        .as_str()
        .len();
    assert!(
        minimized * 2 < exact,
        "{minimized} bytes within the default tolerance and {exact} exact"
    );
}

/// The keyframes of the `jump` track sliding through `values`, at the default tolerance.
fn jump_keyframes(values: Vec<Key>) -> Keyframes {
    let timeline = Timeline {
        view_box: Rect::new(0.0, 0.0, 200.0, 100.0),
        duration: DURATION,
        defs: Vec::new(),
        root: Element::new("g").child(Element::new("rect").with("id", "jump").with("width", "40")),
        tracks: BTreeMap::from([(
            "jump".into(),
            Track {
                pivot: Point::new(0.0, 0.0),
                channels: vec![Channel::new(Prop::TranslateX, Basis::Relative, values)],
                ..Track::default()
            },
        )]),
    };
    let svg = compile::animated(&timeline, &options(RenderCtx::default().tolerance));
    keyframes(svg.as_str(), "jump")
        .into_values()
        .next()
        .unwrap()
}

#[test]
fn keys_an_instant_apart_with_two_values_keep_both_keyframes() {
    let frames = jump_keyframes(vec![
        Key::new(0.0, 0.0),
        Key::new(1.0, 30.0),
        Key::new(1.0 + 1e-9, -30.0),
        Key::new(1.5, 1.0),
        Key::new(DURATION, 1.0),
    ]);
    let leave = frames
        .windows(2)
        .position(|pair| {
            pair[0].1.values().any(|value| value == "30px")
                && pair[1].1.values().any(|value| value == "-30px")
        })
        .expect("the keyframes of the jump are written beside each other");
    let span = frames[leave + 1].0 - frames[leave].0;
    assert!(
        span > 0.0,
        "the two keyframes of the jump state distinct instants"
    );
    assert!(
        span / 100.0 * DURATION < 1e-6,
        "the jump lasts {span} percent of the scene"
    );
}

#[test]
fn keys_an_instant_apart_with_one_value_keep_one_keyframe() {
    let frames = jump_keyframes(vec![
        Key::new(0.0, 0.0),
        Key::new(1.0, 5.0),
        Key::new(1.0 + 1e-9, 5.0),
        Key::new(DURATION, 20.0),
    ]);
    let instants: Vec<f64> = frames.iter().map(|(percent, _)| *percent).collect();
    assert_eq!(instants, vec![0.0, 50.0, 100.0]);
    assert!(frames[1].1.values().any(|value| value == "5px"));
}
