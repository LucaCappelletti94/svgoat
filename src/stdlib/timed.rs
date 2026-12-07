//! Motions whose beats lie a fixed number of seconds from the two ends of their step, one stretch
//! between them taking whatever the step leaves. A step shorter than the beats fails the build.

use crate::animation::{
    AnimError, Animation, AnimationContext, ParamKind, ParamSpec, Requirements, TargetPath,
    TargetReq,
};
use crate::asset::AssetInfo;
use crate::geom::Point;
use crate::params::{ParamValue, Params};
use crate::registry::Registry;
use crate::time::Easing;
use crate::timeline::{Key, Prop};

/// Registers `pop`, `drop-in`, `seat`, `read-code`, `cap-on` and `cap-off`.
pub fn register(registry: &mut Registry) {
    registry
        .register_animation("pop", Pop)
        .register_animation("drop-in", DropIn)
        .register_animation("seat", Seat)
        .register_animation("read-code", ReadCode)
        .register_animation("cap-on", Cap { closing: true })
        .register_animation("cap-off", Cap { closing: false });
}

const GLIDE: Easing = Easing::CubicBezier(0.65, 0.0, 0.35, 1.0);
const ARRIVE: Easing = Easing::CubicBezier(0.22, 1.0, 0.36, 1.0);
const SWAY: Easing = Easing::CubicBezier(0.37, 0.0, 0.63, 1.0);
const GRAVITY: Easing = Easing::CubicBezier(0.333, 0.0, 0.667, 0.333);
const TURNING: Easing = Easing::CubicBezier(0.45, 0.0, 0.25, 1.0);

const POP: f64 = 0.32;
const SWELL: f64 = 0.18;
const OVERSHOOT: f64 = 1.18;
const GIVE: f64 = 0.4;
const SINK: f64 = 0.08;
const TIP: f64 = 0.25;
const REVEAL: f64 = 0.1;
const HOVER: f64 = 0.1;
const LOWER: f64 = 0.2;
const LINE_IN: f64 = 0.25;
const SWEEP_IN: f64 = 0.6;
const SWEEP_OUT: f64 = 0.35;
const LINE_OUT: f64 = 0.15;
const BRACKETS_OUT: f64 = 0.25;
const MEET: f64 = 0.25;
const SAME_INSTANT: f64 = 1e-9;

const GIVE_DEPTH: f64 = 3.0;
const TIPPED: Point = Point::new(-6.0, -5.0);
const TILT: f64 = -8.0;
const OPEN: f64 = 3.0;
const LIFTED: f64 = 1.5;
const THREAD: f64 = 0.15;
const TURNS: f64 = 1.0;
const RIB_STEP: f64 = 6.0;
const ON_SEAT: f64 = 1e-6;

/// Size keys of a thing that is nothing until `start`, swells past its size and settles at it.
fn popped(start: f64) -> [Key; 3] {
    [
        Key::new(start, 0.0).eased(ARRIVE),
        Key::new(start + SWELL, OVERSHOOT).eased(SWAY),
        Key::new(start + POP, 1.0),
    ]
}

/// Size keys of a thing that pops at `start` and shrinks from `leaves` to nothing at `gone`.
fn shown(start: f64, leaves: f64, gone: f64) -> Vec<Key> {
    let [nothing, swollen, settled] = popped(start);
    vec![
        nothing,
        swollen,
        settled,
        Key::new(leaves, 1.0).eased(GLIDE),
        Key::new(gone, 0.0),
    ]
}

/// Offset keys down of a thing that gives by `depth` under what lands on it at `landing` and
/// comes back.
fn given(landing: f64, depth: f64) -> [Key; 3] {
    [
        Key::new(landing, 0.0).eased(ARRIVE),
        Key::new(landing + SINK, depth).eased(SWAY),
        Key::new(landing + GIVE, 0.0),
    ]
}

/// Sizes `path` by `keys` along both axes.
fn size(context: &mut AnimationContext<'_>, path: TargetPath, keys: Vec<Key>) {
    context.animate(path.clone(), Prop::ScaleX, keys.clone());
    context.animate(path, Prop::ScaleY, keys);
}

/// Refuses a step shorter than `beats` seconds.
fn long_enough(context: &AnimationContext<'_>, beats: f64) -> Result<(), AnimError> {
    if context.length() + SAME_INSTANT < beats {
        return Err(AnimError(format!("needs a step of at least {beats:.2} s")));
    }
    Ok(())
}

/// The number parameter `name`, which a step must give.
fn required_number(context: &mut AnimationContext<'_>, name: &str) -> Result<f64, AnimError> {
    match context.param(name) {
        Some(ParamValue::Number(_) | ParamValue::Bind(_)) => Ok(context.number(name, 0.0)),
        _ => Err(AnimError(format!("needs the number `{name}`"))),
    }
}

/// The point parameter `name`, which a step must give.
fn required_point(context: &AnimationContext<'_>, name: &str) -> Result<Point, AnimError> {
    context
        .point(name)
        .ok_or_else(|| AnimError(format!("needs the point `{name}`")))
}

/// A target `role` and a container, holding the part named by the `part` parameter when there is
/// one.
fn with_container(role: &'static str, params: &Params) -> Requirements {
    let container = TargetReq::new("container");
    let container = match params.get("part") {
        Some(ParamValue::Text(part)) if !part.is_empty() => container.part(part.as_str()),
        _ => container,
    };
    Requirements::exactly(vec![TargetReq::new(role), container])
}

/// The container, second target, or the part of it the `part` parameter names.
fn giving(context: &AnimationContext<'_>) -> TargetPath {
    match context.text("part", "") {
        "" => TargetPath::Root(1),
        part => TargetPath::Part(1, part.to_owned()),
    }
}

fn part_param() -> ParamSpec {
    ParamSpec::new(
        "part",
        ParamKind::Text,
        Some("".into()),
        "Part of the container that gives, the whole of it when empty.",
    )
}

fn give_param() -> ParamSpec {
    ParamSpec::new(
        "give",
        ParamKind::Number,
        Some(GIVE_DEPTH.into()),
        "Units the container gives by when the load lands.",
    )
}

/// Makes every target appear from nothing, swelling past its size before it settles. Each target
/// is hidden until the step.
pub struct Pop;

impl Animation for Pop {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        long_enough(context, POP)?;
        let start = context.start();
        for index in 0..context.targets().len() {
            size(context, TargetPath::Root(index), popped(start).into());
        }
        Ok(())
    }
}

/// Drops a load into a container. The load tips and lifts, falls by `fall` while it levels, and
/// lands in the container, which gives under it until the end of the step. The fall stretches with
/// the step.
pub struct DropIn;

impl Animation for DropIn {
    fn requirements(&self, params: &Params) -> Requirements {
        with_container("load", params)
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "fall",
                ParamKind::Number,
                None,
                "Units from where the load waits down to where it rests.",
            ),
            ParamSpec::new(
                "tip",
                ParamKind::Point,
                Some(TIPPED.into()),
                "Offset the load tips to before it falls.",
            ),
            ParamSpec::new(
                "tilt",
                ParamKind::Number,
                Some(TILT.into()),
                "Degrees the load turns by as it tips.",
            ),
            give_param(),
            part_param(),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        long_enough(context, 2.0 * TIP + GIVE)?;
        let fall = required_number(context, "fall")?;
        let tip = context.point("tip").unwrap_or(TIPPED);
        let tilt = context.number("tilt", TILT);
        let depth = context.number("give", GIVE_DEPTH);
        let (start, landed) = (context.start(), context.end() - GIVE);
        for (prop, tipped) in [(Prop::TranslateX, tip.x), (Prop::Rotate, tilt)] {
            context.animate(
                TargetPath::Root(0),
                prop,
                vec![
                    Key::new(start, 0.0).eased(SWAY),
                    Key::new(start + TIP, tipped).eased(SWAY),
                    Key::new(start + 2.0 * TIP, 0.0),
                ],
            );
        }
        context.animate(
            TargetPath::Root(0),
            Prop::TranslateY,
            vec![
                Key::new(start, 0.0).eased(SWAY),
                Key::new(start + TIP, tip.y).eased(GRAVITY),
                Key::new(landed, fall),
            ],
        );
        let container = giving(context);
        context.animate(container, Prop::TranslateY, given(landed, depth).into());
        Ok(())
    }
}

/// Seats a lid on a container. The lid stands on its seat in the scene and waits hidden at the
/// offset `from`, turned by `turn`. It shows, swings to the offset `hover`, comes down level onto
/// its seat, and lid and container give together at the end of the step. The swing stretches with
/// the step.
pub struct Seat;

impl Animation for Seat {
    fn requirements(&self, params: &Params) -> Requirements {
        with_container("lid", params)
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "from",
                ParamKind::Point,
                None,
                "Offset from its seat at which the lid waits.",
            ),
            ParamSpec::new(
                "hover",
                ParamKind::Point,
                None,
                "Offset from its seat at which the lid hovers.",
            ),
            ParamSpec::new(
                "turn",
                ParamKind::Number,
                Some(0.0.into()),
                "Degrees the lid is turned by until it comes down.",
            ),
            give_param(),
            part_param(),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        long_enough(context, REVEAL + HOVER + LOWER + GIVE)?;
        let from = required_point(context, "from")?;
        let hover = required_point(context, "hover")?;
        let turn = context.number("turn", 0.0);
        let depth = context.number("give", GIVE_DEPTH);
        let (start, seated) = (context.start(), context.end() - GIVE);
        let (shows, lowers) = (start + REVEAL, seated - LOWER);
        let hovers = lowers - HOVER;
        let lid = TargetPath::Root(0);
        context.animate(
            lid.clone(),
            Prop::Opacity,
            vec![Key::new(start, 0.0), Key::new(shows, 1.0)],
        );
        context.animate(
            lid.clone(),
            Prop::TranslateX,
            vec![
                Key::new(shows, from.x).eased(GLIDE),
                Key::new(hovers, hover.x),
                Key::new(lowers, hover.x).eased(GLIDE),
                Key::new(seated, 0.0),
            ],
        );
        let [landed, sunk, back] = given(seated, depth);
        context.animate(
            lid.clone(),
            Prop::TranslateY,
            vec![
                Key::new(shows, from.y).eased(ARRIVE),
                Key::new(hovers, hover.y),
                Key::new(lowers, hover.y).eased(GRAVITY),
                landed,
                sunk,
                back,
            ],
        );
        if turn.abs() > f64::EPSILON {
            context.animate(
                lid,
                Prop::Rotate,
                vec![Key::new(lowers, turn).eased(GLIDE), Key::new(seated, 0.0)],
            );
        }
        let container = giving(context);
        context.animate(container, Prop::TranslateY, given(seated, depth).into());
        Ok(())
    }
}

/// Reads a code with a scanner line and its brackets, each bracket drawn as a north-west corner.
/// The brackets pop while each closes on its place from `open` units outside it, turned to its
/// corner of the box around their places. The line pops, goes down the code by `travel` and
/// shrinks away, and the brackets after it. The way down stretches with the step.
pub struct ReadCode;

impl Animation for ReadCode {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("line"), TargetReq::new("bracket")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "travel",
                ParamKind::Number,
                None,
                "Units the line goes down the code.",
            ),
            ParamSpec::new(
                "open",
                ParamKind::Number,
                Some(OPEN.into()),
                "Units outside its place, along both axes, a bracket closes from.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        long_enough(context, SWEEP_IN + SWEEP_OUT)?;
        let travel = required_number(context, "travel")?;
        let open = context.number("open", OPEN);
        let (start, end) = (context.start(), context.end());
        let crossed = end - SWEEP_OUT;
        size(
            context,
            TargetPath::Root(0),
            shown(start + LINE_IN, crossed, crossed + LINE_OUT),
        );
        context.animate(
            TargetPath::Root(0),
            Prop::TranslateY,
            vec![
                Key::new(start + SWEEP_IN, 0.0).eased(GLIDE),
                Key::new(crossed, travel),
            ],
        );
        let places: Vec<Point> = (1..)
            .zip(&context.targets()[1..])
            .map(|(index, bracket)| {
                let pose = context.pose_before(&TargetPath::Root(index), start);
                Point::new(
                    bracket.placement.at.x + pose.translate_x,
                    bracket.placement.at.y + pose.translate_y,
                )
            })
            .collect();
        let (low, high) = places.iter().fold(
            (
                Point::new(f64::INFINITY, f64::INFINITY),
                Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
            ),
            |(low, high), place| {
                (
                    Point::new(low.x.min(place.x), low.y.min(place.y)),
                    Point::new(high.x.max(place.x), high.y.max(place.y)),
                )
            },
        );
        let middle = Point::new(f64::midpoint(low.x, high.x), f64::midpoint(low.y, high.y));
        for (index, place) in (1..).zip(places) {
            let bracket = TargetPath::Root(index);
            let (east, south) = (place.x > middle.x, place.y > middle.y);
            let quarters = match (east, south) {
                (false, false) => 0.0,
                (true, false) => 1.0,
                (true, true) => 2.0,
                (false, true) => 3.0,
            };
            if quarters > 0.0 {
                context.animate(
                    bracket.clone(),
                    Prop::Rotate,
                    vec![Key::new(start, 90.0 * quarters)],
                );
            }
            for (prop, outward) in [(Prop::TranslateX, east), (Prop::TranslateY, south)] {
                context.animate(
                    bracket.clone(),
                    prop,
                    vec![
                        Key::new(start, if outward { open } else { -open }).eased(ARRIVE),
                        Key::new(start + POP, 0.0),
                    ],
                );
            }
            size(context, bracket, shown(start, end - BRACKETS_OUT, end));
        }
        Ok(())
    }
}

/// Screws a closure onto its container or off it. A closure on its seat when `cap-on` starts waits
/// lifted by one and a half times its height. It comes over its seat, `thread` of its height above
/// it, in the first 0.25 s, and turns `turns` times about the axis of its `grip` part while it
/// comes down onto the seat. `cap-off` turns it the other way while it rises by `thread` and in the
/// last 0.25 s lifts it to one and a half times its height above the seat. Each part drawn inside
/// `grip` goes round a cylinder as wide as the grip, crossing the face, thinning to nothing at the
/// edge it leaves by and coming in at the other. A closure with no such part fails the build unless
/// `data-closure="plug"` marks it a plug, which travels straight over the whole step and does not
/// turn.
pub struct Cap {
    closing: bool,
}

impl Animation for Cap {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("closure")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "turns",
                ParamKind::Number,
                Some(TURNS.into()),
                "Turns a threaded closure makes on its thread.",
            ),
            ParamSpec::new(
                "thread",
                ParamKind::Number,
                Some(THREAD.into()),
                "Share of its height a threaded closure travels while it turns.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let info = context.target(0)?.asset.info();
        let lift = info.view_box.height * LIFTED;
        let root = TargetPath::Root(0);
        let (start, end) = (context.start(), context.end());
        let before = context.pose_before(&root, start);
        let away = Point::new(before.translate_x, before.translate_y);
        let seated = away.x.hypot(away.y) < ON_SEAT;
        if info.plug {
            let (from, to) = match (self.closing, seated) {
                (false, _) => (Point::default(), Point::new(0.0, -lift)),
                (true, true) => (Point::new(0.0, -lift), Point::default()),
                (true, false) => (Point::default(), Point::new(-away.x, -away.y)),
            };
            for (prop, from, to) in [
                (Prop::TranslateX, from.x, to.x),
                (Prop::TranslateY, from.y, to.y),
            ] {
                if (to - from).abs() > ON_SEAT {
                    context.animate(
                        root.clone(),
                        prop,
                        vec![Key::new(start, from), Key::new(end, to)],
                    );
                }
            }
            return Ok(());
        }
        long_enough(context, 2.0 * MEET)?;
        let face = Face::of(info)?;
        let turns = context.number("turns", TURNS);
        let thread = context.number("thread", THREAD) * info.view_box.height;
        let (from, to) = if self.closing {
            (start + MEET, end)
        } else {
            (start, end - MEET)
        };
        if self.closing {
            if away.x.abs() > ON_SEAT {
                context.animate(
                    root.clone(),
                    Prop::TranslateX,
                    vec![Key::new(start, 0.0).eased(GLIDE), Key::new(from, -away.x)],
                );
            }
            context.animate(
                root,
                Prop::TranslateY,
                vec![
                    Key::new(start, if seated { -lift } else { 0.0 }).eased(ARRIVE),
                    Key::new(from, -away.y - thread).eased(TURNING),
                    Key::new(to, -away.y),
                ],
            );
        } else {
            context.animate(
                root,
                Prop::TranslateY,
                vec![
                    Key::new(from, 0.0).eased(TURNING),
                    Key::new(to, -thread).eased(GLIDE),
                    Key::new(end, -lift),
                ],
            );
        }
        let sweep = turns * if self.closing { -360.0 } else { 360.0 };
        face.turn(context, sweep, from, to);
        Ok(())
    }
}

/// The parts a closure's `grip` holds, each at its angle in degrees round a cylinder as wide as the
/// grip, seen from its front, where 0 faces the viewer and 90 is the right edge.
struct Face<'a> {
    radius: f64,
    ribs: Vec<(&'a str, f64)>,
}

impl<'a> Face<'a> {
    fn of(info: &'a AssetInfo) -> Result<Self, AnimError> {
        let grip = info
            .part("grip")
            .ok_or_else(|| {
                AnimError(
                    "needs a `grip` part holding the parts that turn, or `data-closure=\"plug\"`"
                        .to_owned(),
                )
            })?
            .bounds;
        let (axis, radius) = (grip.center().x, grip.width / 2.0);
        let ribs: Vec<_> = info
            .parts
            .iter()
            .filter(|part| part.within.as_deref() == Some("grip"))
            .map(|part| {
                let across = ((part.bounds.center().x - axis) / radius).clamp(-1.0, 1.0);
                (part.name.as_str(), across.asin().to_degrees())
            })
            .collect();
        if ribs.is_empty() || radius <= 0.0 {
            return Err(AnimError(
                "needs a `grip` part with a width, holding the parts that turn".to_owned(),
            ));
        }
        Ok(Self { radius, ribs })
    }

    /// Carries every part round the face while the closure turns by `sweep` degrees from `from` to
    /// `to`, each from where earlier steps left it. A part keeps its drawn width up to the angle of
    /// the outermost part and thins to nothing at the edge.
    fn turn(&self, context: &mut AnimationContext<'_>, sweep: f64, from: f64, to: f64) {
        let outermost = self
            .ribs
            .iter()
            .fold(0.0_f64, |most, &(_, rest)| most.max(rest.abs()))
            .to_radians()
            .cos();
        let samples = (sweep.abs() / RIB_STEP).ceil().max(1.0);
        let lap = |angle: f64| ((angle + 90.0) / 180.0).floor();
        for &(name, rest) in &self.ribs {
            let path = TargetPath::Part(0, name.to_owned());
            let before = context.pose_before(&path, from);
            let across = (self.radius * rest.to_radians().sin() + before.translate_x)
                .clamp(-self.radius, self.radius);
            let first = (across / self.radius).asin().to_degrees();
            let width_before = if before.scale_x.abs() > f64::EPSILON {
                before.scale_x
            } else {
                1.0
            };
            let angle = |progress: f64| first + sweep * TURNING.apply(progress);
            let crossed =
                |earlier: f64, later: f64| (lap(angle(later)) - lap(angle(earlier))).abs() > 0.5;
            let (mut along, mut width) = (Vec::new(), Vec::new());
            let mut previous = 0.0;
            for index in (0_u32..)
                .map(f64::from)
                .take_while(|index| *index <= samples)
            {
                let progress = index / samples;
                let turned = angle(progress);
                if crossed(previous, progress) {
                    let (mut low, mut high) = (previous, progress);
                    while (high - low) * (to - from) > SAME_INSTANT {
                        let middle = f64::midpoint(low, high);
                        if crossed(previous, middle) {
                            high = middle;
                        } else {
                            low = middle;
                        }
                    }
                    let edge = if sweep > 0.0 {
                        self.radius
                    } else {
                        -self.radius
                    };
                    for (progress, place) in [(low, edge), (high, -edge)] {
                        let time = from + (to - from) * progress;
                        along.push(Key::new(time, place - across));
                        width.push(Key::new(time, 0.0));
                    }
                }
                let facing = (turned - lap(turned) * 180.0).to_radians();
                let time = from + (to - from) * progress;
                along.push(Key::new(time, self.radius * facing.sin() - across));
                width.push(Key::new(
                    time,
                    (facing.cos() / outermost).min(1.0) / width_before,
                ));
                previous = progress;
            }
            context.animate(path.clone(), Prop::TranslateX, along);
            context.animate(path, Prop::ScaleX, width);
        }
    }
}
