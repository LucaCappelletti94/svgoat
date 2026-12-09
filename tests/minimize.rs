//! Animated output kept within the tolerance of the timeline it draws.

use std::{collections::BTreeMap, f64::consts::PI, sync::Arc};

use svgoat::{
    Easing, Point, Rect, RenderCtx, compile,
    geom::Affine,
    timeline::{Basis, Channel, Contour, Key, Outline, Prop, Timeline, Track},
    xml::Element,
};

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
                40.0 + 3.0 * (x / 20.0 + 3.0 * time).sin() * (-time).exp(),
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
                (progress * 3.0 * PI).sin() * (1.0 - progress)
            }),
            sampled(Prop::Rotate, 0.0, 30.0, |progress| progress.powi(3)),
            sampled(Prop::ScaleX, 1.0, 1.5, f64::sqrt),
            sampled(Prop::Opacity, 1.0, 0.2, |progress| progress * progress),
        ],
        poster: Vec::new(),
        outlines: Vec::new(),
        contours: Vec::new(),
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

/// Keyframes of one animation, each a percentage, declarations and timing function.
type Keyframes = Vec<(f64, BTreeMap<String, String>)>;

/// Keyframes of every animation driving the element `id` in `svg`, by property.
fn keyframes(svg: &str, id: &str) -> BTreeMap<String, Keyframes> {
    let root = Element::parse(svg).unwrap();
    let class = root
        .find(id)
        .unwrap()
        .get("class")
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap()
        .to_owned();
    let css = svg[svg.find("<style>").unwrap() + 7..svg.find("</style>").unwrap()].to_owned();
    let rule = format!(".{class}{{animation-name:");
    let names = &css[css.find(&rule).unwrap() + rule.len()..];
    let names = &names[..names.find('}').unwrap()];
    let mut animations = BTreeMap::new();
    for name in names.split(',') {
        let start = format!("@keyframes {name}{{");
        let body = &css[css.find(&start).unwrap() + start.len()..];
        let mut frames = Keyframes::new();
        let mut rest = body;
        while let Some(open) = rest.find('{') {
            if rest.starts_with('}') {
                break;
            }
            let percent: f64 = rest[..open].trim_end_matches('%').parse().unwrap();
            let close = rest.find('}').unwrap();
            let declarations = rest[open + 1..close]
                .split(';')
                .map(|declaration| {
                    let (property, value) = declaration.split_once(':').unwrap();
                    (property.to_owned(), value.to_owned())
                })
                .collect();
            frames.push((percent, declarations));
            rest = &rest[close + 1..];
        }
        let property = frames[0]
            .1
            .keys()
            .find(|key| *key != "animation-timing-function");
        animations.insert(property.unwrap().clone(), frames);
    }
    animations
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

/// The value `frames` give `property` at `time`, interpolated number by number as a browser does
/// between keyframes listing the same functions, every one of them eased linearly.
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
    assert_eq!(
        from.get("animation-timing-function")
            .map_or("linear", String::as_str),
        "linear",
        "the fixture eases nothing CSS could"
    );
    let ((shape, first), (other, last)) =
        (split_numbers(&from[property]), split_numbers(&to[property]));
    assert_eq!(
        shape, other,
        "keyframes of one animation list the same functions"
    );
    let progress = (percent - start) / (end - start);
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

/// The keyframes of an animated render of the fixture.
struct Animation {
    item: BTreeMap<String, Keyframes>,
    slide: BTreeMap<String, Keyframes>,
    surface: BTreeMap<String, Keyframes>,
}

impl Animation {
    /// The keyframes of the fixture rendered within `tolerance`.
    fn new(tolerance: f64) -> Self {
        let svg = compile::animated(&timeline(), &options(tolerance));
        let svg = svg.as_str();
        Self {
            item: keyframes(svg, "item"),
            slide: keyframes(svg, "slide"),
            surface: keyframes(svg, "surface"),
        }
    }

    /// What a browser draws at `time`.
    fn at(&self, time: f64) -> Drawn {
        let transform = |animation: &BTreeMap<String, Keyframes>| {
            let value = value_at(&animation["transform"], "transform", time);
            Affine::parse(&value.replace("px", "").replace("deg", "")).unwrap()
        };
        let (_, corners) = split_numbers(&value_at(&self.surface["d"], "d", time));
        Drawn {
            item: transform(&self.item),
            slide: transform(&self.slide),
            opacity: value_at(&self.item["opacity"], "opacity", time)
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
        .fold(0.0, f64::max)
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
        moved = moved
            .max(displacement(&drawn.item, &expected.item))
            .max(displacement(&drawn.slide, &expected.slide));
        faded = faded.max((drawn.opacity - expected.opacity).abs());
        assert_eq!(drawn.surface.len(), expected.surface.len());
        for (drawn, expected) in drawn.surface.iter().zip(&expected.surface) {
            bent = bent.max(drawn.distance(*expected));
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
