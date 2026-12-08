//! Motions whose beats lie a fixed number of seconds from the two ends of their step, one stretch
//! between them taking whatever the step leaves. A step shorter than the beats fails the build.

use super::motions::{part_or_root, subject_with_part};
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

/// Registers `pop`, `drop-in`, `seat`, `read-code`, `cap-on`, `cap-off`, `frame`, `focus`,
/// `shutter`, `print`, `nod`, `wet`, `fold`, `wipe`, `toss`, `twinkle`, `slice`, `recoil` and
/// `catch`.
pub fn register(registry: &mut Registry) {
    registry
        .register_animation("pop", Pop)
        .register_animation("drop-in", DropIn)
        .register_animation("seat", Seat)
        .register_animation("read-code", ReadCode)
        .register_animation("cap-on", Cap { closing: true })
        .register_animation("cap-off", Cap { closing: false })
        .register_animation("frame", Frame)
        .register_animation("focus", Focus)
        .register_animation("shutter", Shutter)
        .register_animation("print", Print)
        .register_animation("nod", Nod)
        .register_animation("wet", Wet)
        .register_animation("fold", Fold)
        .register_animation("wipe", Wipe)
        .register_animation("toss", Toss)
        .register_animation("twinkle", Twinkle)
        .register_animation("slice", Slice)
        .register_animation("recoil", Recoil)
        .register_animation("catch", Catch);
}

const GLIDE: Easing = Easing::CubicBezier(0.65, 0.0, 0.35, 1.0);
const ARRIVE: Easing = Easing::CubicBezier(0.22, 1.0, 0.36, 1.0);
pub(super) const SWAY: Easing = Easing::CubicBezier(0.37, 0.0, 0.63, 1.0);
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
const ARRIVAL: f64 = 0.6;
const LEAVING: f64 = 0.6;
const WIDEN: f64 = 0.2;
const SHUT: f64 = 0.12;
const SETTLE: f64 = 0.3;
const GLINT_OUT: f64 = 0.18;
const REST: f64 = 0.4;
const DIP_AT: f64 = 0.1;
const SWING_AT: f64 = 0.22;
const STRIKE: f64 = 0.12;
const OPENING: f64 = 0.26;
const GAPE: f64 = 0.12;
const REACH: f64 = 0.35;
const PAUSE: f64 = 0.1;
const PRESS: f64 = 0.08;
const RELEASE: f64 = 0.22;
const BEAD: f64 = 0.1;
const DRIP: f64 = 0.2;
const RISE: f64 = 0.22;
const HOP: f64 = 0.3;
const RECOVER: f64 = 0.2;
const WINDUP: f64 = 0.12;
const STAGGER: f64 = 0.14;
const BLINK: f64 = 0.3;
const APPROACH: f64 = 0.65;
const BITE: f64 = 0.2;
const DRAW_THROUGH: f64 = 0.29;
const WITHDRAW: f64 = 0.16;
const KICK: f64 = 0.12;
const CUSHION: f64 = 0.1;
const SAME_INSTANT: f64 = 1e-9;

/// Seconds from the start of a `slice` step to the end of its cut.
pub const SLICE_CUT: f64 = APPROACH + BITE + DRAW_THROUGH;

const GIVE_DEPTH: f64 = 3.0;
const TIPPED: Point = Point::new(-6.0, -5.0);
const TILT: f64 = -8.0;
const OPEN: f64 = 3.0;
const LIFTED: f64 = 1.5;
const THREAD: f64 = 0.15;
const TURNS: f64 = 1.0;
const RIB_STEP: f64 = 6.0;
const ON_SEAT: f64 = 1e-6;
const MARGIN: f64 = 10.0;
const CLEARANCE: f64 = 1.0;
const PINCH: f64 = 2.0;
const CARD_TURN: f64 = -14.0;
const CARD_TILT: f64 = -6.0;
const CARD_SWING: f64 = 2.0;
const CARD_DIP: f64 = 3.0;
const BULGE: f64 = 1.15;
const SQUEEZE: f64 = 0.88;
const SOFT_GIVE: f64 = 2.0;
const STROKES: f64 = 2.0;
const HOP_LIFT: f64 = 30.0;
const DIM: f64 = 0.5;
const SWINGS: [f64; 4] = [-0.64, 0.36, -0.16, 0.0];
const ROCK: f64 = 5.0;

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
/// comes back `back` seconds later.
fn given(landing: f64, depth: f64, back: f64) -> [Key; 3] {
    [
        Key::new(landing, 0.0).eased(ARRIVE),
        Key::new(landing + SINK, depth).eased(SWAY),
        Key::new(landing + back, 0.0),
    ]
}

/// States the size of `path` along both axes by `keys`.
fn size(context: &mut AnimationContext<'_>, path: TargetPath, keys: Vec<Key>) {
    context.set(path.clone(), Prop::ScaleX, keys.clone());
    context.set(path, Prop::ScaleY, keys);
}

/// Refuses a step shorter than `beats` seconds.
fn long_enough(context: &AnimationContext<'_>, beats: f64) -> Result<(), AnimError> {
    if context.length() + SAME_INSTANT < beats {
        return Err(AnimError(format!("needs a step of at least {beats:.2} s")));
    }
    Ok(())
}

/// Refuses a step that leaves no time after its `beats` seconds.
fn longer_than(context: &AnimationContext<'_>, beats: f64) -> Result<(), AnimError> {
    if context.length() < beats + SAME_INSTANT {
        return Err(AnimError(format!("needs a step longer than {beats:.2} s")));
    }
    Ok(())
}

/// The number parameter `name`, which a step must give.
pub(super) fn required_number(
    context: &mut AnimationContext<'_>,
    name: &str,
) -> Result<f64, AnimError> {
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

/// A bracket drawn as a north-west corner, at its corner of the box around the places of the
/// brackets of its step.
struct Bracket {
    path: TargetPath,
    place: Point,
    east: bool,
    south: bool,
}

impl Bracket {
    /// `reach` away from the box along both axes, on the side the bracket stands at.
    fn outward(&self, reach: f64) -> Point {
        Point::new(
            if self.east { reach } else { -reach },
            if self.south { reach } else { -reach },
        )
    }

    /// Turns the north-west corner to the corner the bracket stands at, from `time` on.
    fn turn(&self, context: &mut AnimationContext<'_>, time: f64) {
        let quarters = match (self.east, self.south) {
            (false, false) => return,
            (true, false) => 1.0,
            (true, true) => 2.0,
            (false, true) => 3.0,
        };
        context.change(
            self.path.clone(),
            Prop::Rotate,
            vec![Key::new(time, 90.0 * quarters)],
        );
    }
}

/// The targets from `first` on as brackets, each at its place at `time` from earlier steps.
fn brackets(context: &AnimationContext<'_>, first: usize, time: f64) -> Vec<Bracket> {
    let places: Vec<Point> = (first..)
        .zip(context.targets().iter().skip(first))
        .map(|(index, bracket)| {
            let pose = context.pose_before(&TargetPath::Root(index), time);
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
    (first..)
        .zip(places)
        .map(|(index, place)| Bracket {
            path: TargetPath::Root(index),
            place,
            east: place.x > middle.x,
            south: place.y > middle.y,
        })
        .collect()
}

/// Pops `brackets` at the start of the step while each closes on its place from `open` units
/// outside it over `closing` seconds, turned to its corner, and shrinks them away at its end.
fn close_in(context: &mut AnimationContext<'_>, brackets: Vec<Bracket>, open: f64, closing: f64) {
    let (start, end) = (context.start(), context.end());
    for bracket in brackets {
        bracket.turn(context, start);
        let away = bracket.outward(open);
        for (prop, away) in [(Prop::TranslateX, away.x), (Prop::TranslateY, away.y)] {
            context.change(
                bracket.path.clone(),
                prop,
                vec![
                    Key::new(start, away).eased(ARRIVE),
                    Key::new(start + closing, 0.0),
                ],
            );
        }
        size(context, bracket.path, shown(start, end - BRACKETS_OUT, end));
    }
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
            context.change(
                TargetPath::Root(0),
                prop,
                vec![
                    Key::new(start, 0.0).eased(SWAY),
                    Key::new(start + TIP, tipped).eased(SWAY),
                    Key::new(start + 2.0 * TIP, 0.0),
                ],
            );
        }
        context.change(
            TargetPath::Root(0),
            Prop::TranslateY,
            vec![
                Key::new(start, 0.0).eased(SWAY),
                Key::new(start + TIP, tip.y).eased(GRAVITY),
                Key::new(landed, fall),
            ],
        );
        let container = giving(context);
        context.change(
            container,
            Prop::TranslateY,
            given(landed, depth, GIVE).into(),
        );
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
        context.set(
            lid.clone(),
            Prop::Opacity,
            vec![Key::new(start, 0.0), Key::new(shows, 1.0)],
        );
        context.change(
            lid.clone(),
            Prop::TranslateX,
            vec![
                Key::new(shows, from.x).eased(GLIDE),
                Key::new(hovers, hover.x),
                Key::new(lowers, hover.x).eased(GLIDE),
                Key::new(seated, 0.0),
            ],
        );
        let [landed, sunk, back] = given(seated, depth, GIVE);
        context.change(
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
            context.change(
                lid,
                Prop::Rotate,
                vec![Key::new(lowers, turn).eased(GLIDE), Key::new(seated, 0.0)],
            );
        }
        let container = giving(context);
        context.change(
            container,
            Prop::TranslateY,
            given(seated, depth, GIVE).into(),
        );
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
        context.change(
            TargetPath::Root(0),
            Prop::TranslateY,
            vec![
                Key::new(start + SWEEP_IN, 0.0).eased(GLIDE),
                Key::new(crossed, travel),
            ],
        );
        let brackets = brackets(context, 1, start);
        close_in(context, brackets, open, POP);
        Ok(())
    }
}

/// Frames a subject with brackets that come from outside the scene, each drawn as a north-west
/// corner and turned to its corner of the box around their places. Each bracket waits `margin`
/// units outside the corner of the scene on its side, closes on its place in 0.6 s and, in the last
/// 0.6 s of the step, leaves the scene upwards or downwards with the side it stands at. The time
/// the brackets stay closed stretches with the step.
pub struct Frame;

impl Animation for Frame {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("bracket")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![ParamSpec::new(
            "margin",
            ParamKind::Number,
            Some(MARGIN.into()),
            "Units outside the scene at which the brackets wait.",
        )]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        long_enough(context, ARRIVAL + LEAVING)?;
        let margin = context.number("margin", MARGIN);
        let view = context.view_box();
        let (start, end) = (context.start(), context.end());
        let brackets = brackets(context, 0, start);
        let lowest = brackets
            .iter()
            .map(|bracket| bracket.place.y)
            .fold(f64::NEG_INFINITY, f64::max);
        for (bracket, target) in brackets.into_iter().zip(context.targets()) {
            let drawing = target.asset.info();
            let reach = target.placement.scale
                * (drawing.view_box.right() - drawing.origin.x)
                    .max(drawing.view_box.bottom() - drawing.origin.y);
            let away = Point::new(
                if bracket.east {
                    view.right() + margin
                } else {
                    view.x - margin
                },
                if bracket.south {
                    view.bottom() + margin
                } else {
                    view.y - margin
                },
            );
            let leave = bracket
                .outward(view.bottom() + CLEARANCE + reach - lowest)
                .y;
            bracket.turn(context, start);
            for (prop, far, place) in [
                (Prop::TranslateX, away.x, bracket.place.x),
                (Prop::TranslateY, away.y, bracket.place.y),
            ] {
                context.change(
                    bracket.path.clone(),
                    prop,
                    vec![
                        Key::new(start, far - place).eased(ARRIVE),
                        Key::new(start + ARRIVAL, 0.0),
                    ],
                );
            }
            context.change(
                bracket.path,
                Prop::TranslateY,
                vec![
                    Key::new(end - LEAVING, 0.0).eased(GLIDE),
                    Key::new(end, leave),
                ],
            );
        }
        Ok(())
    }
}

/// Focuses on a detail with brackets, each drawn as a north-west corner. The brackets pop while
/// each closes on its place from `open` units outside it in 0.6 s, turned to its corner of the box
/// around their places, and shrink away in the last 0.25 s of the step. The time they stay closed
/// stretches with the step.
pub struct Focus;

impl Animation for Focus {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("bracket")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![ParamSpec::new(
            "open",
            ParamKind::Number,
            Some(OPEN.into()),
            "Units outside its place, along both axes, a bracket closes from.",
        )]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        long_enough(context, ARRIVAL + BRACKETS_OUT)?;
        let open = context.number("open", OPEN);
        let brackets = brackets(context, 0, context.start());
        close_in(context, brackets, open, ARRIVAL);
        Ok(())
    }
}

/// Shoots a photograph with a glint and brackets closed on the subject, each bracket drawn as a
/// north-west corner. The brackets open by `pinch` units, shut past their places by as much at the
/// shot, 0.32 s into the step, and come back in 0.3 s. The glint pops at the shot and shrinks away
/// in the last 0.18 s of the step. The time the glint shows stretches with the step.
pub struct Shutter;

impl Animation for Shutter {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("glint"), TargetReq::new("bracket")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![ParamSpec::new(
            "pinch",
            ParamKind::Number,
            Some(PINCH.into()),
            "Units the brackets open by, and shut past their places by.",
        )]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        long_enough(context, WIDEN + SHUT + POP + GLINT_OUT)?;
        let pinch = context.number("pinch", PINCH);
        let (start, end) = (context.start(), context.end());
        let shot = start + WIDEN + SHUT;
        size(
            context,
            TargetPath::Root(0),
            shown(shot, end - GLINT_OUT, end),
        );
        for bracket in brackets(context, 1, start) {
            let out = bracket.outward(pinch);
            for (prop, out) in [(Prop::TranslateX, out.x), (Prop::TranslateY, out.y)] {
                context.change(
                    bracket.path.clone(),
                    prop,
                    vec![
                        Key::new(start, 0.0).eased(SWAY),
                        Key::new(start + WIDEN, out).eased(GRAVITY),
                        Key::new(shot, -out).eased(SWAY),
                        Key::new(shot + SETTLE, 0.0),
                    ],
                );
            }
        }
        Ok(())
    }
}

/// Prints a photograph onto a card that stands at its place of rest. The card grows from nothing
/// at the offset `from`, turned by `turn`, while it falls along an arc to its place, which it
/// reaches turned by `tilt` 0.4 s before the end of the step. There it dips by `dip`, swings to
/// `swing` and rests level. The fall stretches with the step.
pub struct Print;

impl Animation for Print {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("card")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "from",
                ParamKind::Point,
                None,
                "Offset from its place at which the card appears.",
            ),
            ParamSpec::new(
                "turn",
                ParamKind::Number,
                Some(CARD_TURN.into()),
                "Degrees the card is turned by as it appears.",
            ),
            ParamSpec::new(
                "tilt",
                ParamKind::Number,
                Some(CARD_TILT.into()),
                "Degrees the card is turned by as it lands.",
            ),
            ParamSpec::new(
                "swing",
                ParamKind::Number,
                Some(CARD_SWING.into()),
                "Degrees the card swings to after it lands.",
            ),
            ParamSpec::new(
                "dip",
                ParamKind::Number,
                Some(CARD_DIP.into()),
                "Units the card dips by as it lands.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        longer_than(context, REST)?;
        let from = required_point(context, "from")?;
        let turn = context.number("turn", CARD_TURN);
        let tilt = context.number("tilt", CARD_TILT);
        let swing = context.number("swing", CARD_SWING);
        let dip = context.number("dip", CARD_DIP);
        let (start, end) = (context.start(), context.end());
        let landed = end - REST;
        let card = TargetPath::Root(0);
        size(
            context,
            card.clone(),
            vec![Key::new(start, 0.0).eased(GLIDE), Key::new(landed, 1.0)],
        );
        context.change(
            card.clone(),
            Prop::TranslateX,
            vec![Key::new(start, from.x).eased(GLIDE), Key::new(landed, 0.0)],
        );
        context.change(
            card.clone(),
            Prop::TranslateY,
            vec![
                Key::new(start, from.y).eased(GRAVITY),
                Key::new(landed, 0.0).eased(ARRIVE),
                Key::new(landed + DIP_AT, dip).eased(SWAY),
                Key::new(end, 0.0),
            ],
        );
        context.change(
            card,
            Prop::Rotate,
            vec![
                Key::new(start, turn).eased(GLIDE),
                Key::new(landed, tilt).eased(SWAY),
                Key::new(landed + SWING_AT, swing).eased(SWAY),
                Key::new(end, 0.0),
            ],
        );
        Ok(())
    }
}

/// Nods a subject, or its part `part`, onto what it strikes. It turns by `dip` degrees in 0.12 s,
/// the way a thing falls, and comes back over the rest of the step. The part `mark`, hidden until
/// the nod lands, opens past its size as it lands and settles 0.26 s later. The way back stretches
/// with the step.
pub struct Nod;

impl Animation for Nod {
    fn requirements(&self, params: &Params) -> Requirements {
        let subject = ["part", "mark"]
            .into_iter()
            .filter_map(|name| match params.get(name) {
                Some(ParamValue::Text(part)) if !part.is_empty() => Some(part.as_str()),
                _ => None,
            })
            .fold(TargetReq::new("subject"), TargetReq::part);
        Requirements::exactly(vec![subject])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "dip",
                ParamKind::Number,
                None,
                "Degrees the subject turns by as it lands.",
            ),
            ParamSpec::new(
                "part",
                ParamKind::Text,
                Some("".into()),
                "Part that nods about its `anchor-pivot-NAME`, the whole instance when empty.",
            ),
            ParamSpec::new(
                "mark",
                ParamKind::Text,
                Some("".into()),
                "Part that opens as the nod lands, none when empty.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let mark = context.text("mark", "");
        long_enough(
            context,
            if mark.is_empty() {
                STRIKE
            } else {
                STRIKE + OPENING
            },
        )?;
        let dip = required_number(context, "dip")?;
        let (start, end) = (context.start(), context.end());
        let landed = start + STRIKE;
        context.change(
            part_or_root(context),
            Prop::Rotate,
            vec![
                Key::new(start, 0.0).eased(GRAVITY),
                Key::new(landed, dip).eased(SWAY),
                Key::new(end, 0.0),
            ],
        );
        if !mark.is_empty() {
            size(
                context,
                TargetPath::Part(0, mark.to_owned()),
                vec![
                    Key::new(landed, 0.0).eased(ARRIVE),
                    Key::new(landed + GAPE, BULGE).eased(SWAY),
                    Key::new(landed + OPENING, 1.0),
                ],
            );
        }
        Ok(())
    }
}

/// Wets a subject with drops squeezed from a bottle. The bottle stands over the subject in the
/// scene and waits at the offset `from`, upright. It comes over the subject turned by `tilt`
/// degrees in 0.35 s and is squeezed once for each drop, 0.4 s apart, narrowing to `squeeze` of its
/// width. A drop, hidden until its squeeze, grows where it stands, falls by `fall` and soaks into
/// the subject, which gives by `give` under it. The bottle goes back to where it waited in the
/// last 0.35 s of the step. The time it stays after its last squeeze stretches with the step.
pub struct Wet;

impl Animation for Wet {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![
            TargetReq::new("bottle"),
            TargetReq::new("subject"),
            TargetReq::new("drop"),
        ])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "from",
                ParamKind::Point,
                None,
                "Offset from its place at which the bottle waits.",
            ),
            ParamSpec::new(
                "tilt",
                ParamKind::Number,
                None,
                "Degrees the bottle is turned by over the subject.",
            ),
            ParamSpec::new("fall", ParamKind::Number, None, "Units a drop falls by."),
            ParamSpec::new(
                "squeeze",
                ParamKind::Number,
                Some(SQUEEZE.into()),
                "Size across of the bottle at the height of a squeeze.",
            ),
            ParamSpec::new(
                "give",
                ParamKind::Number,
                Some(SOFT_GIVE.into()),
                "Units the subject gives by under a drop.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let (start, end) = (context.start(), context.end());
        let over = start + REACH;
        let squeezes: Vec<(TargetPath, f64)> = (0_u32..)
            .zip(2..context.targets().len())
            .map(|(turn, index)| {
                let squeezed = over + PAUSE + f64::from(turn) * (PRESS + RELEASE + PAUSE);
                (TargetPath::Root(index), squeezed)
            })
            .collect();
        let last = squeezes.last().map_or(over, |&(_, squeezed)| squeezed);
        long_enough(context, last + PRESS + RELEASE + REACH - start)?;
        let from = required_point(context, "from")?;
        let tilt = required_number(context, "tilt")?;
        let fall = required_number(context, "fall")?;
        let squeeze = context.number("squeeze", SQUEEZE);
        let depth = context.number("give", SOFT_GIVE);
        let (bottle, subject) = (TargetPath::Root(0), TargetPath::Root(1));
        for (prop, waiting, pouring, curve) in [
            (Prop::TranslateX, from.x, 0.0, GLIDE),
            (Prop::TranslateY, from.y, 0.0, ARRIVE),
            (Prop::Rotate, 0.0, tilt, GLIDE),
        ] {
            context.change(
                bottle.clone(),
                prop,
                vec![
                    Key::new(start, waiting).eased(curve),
                    Key::new(over, pouring),
                ],
            );
            context.change(
                bottle.clone(),
                prop,
                vec![
                    Key::new(end - REACH, 0.0).eased(GLIDE),
                    Key::new(end, waiting - pouring),
                ],
            );
        }
        for (drop, squeezed) in squeezes {
            let (beaded, landed) = (squeezed + BEAD, squeezed + BEAD + DRIP);
            context.change(
                bottle.clone(),
                Prop::ScaleX,
                vec![
                    Key::new(squeezed, 1.0).eased(ARRIVE),
                    Key::new(squeezed + PRESS, squeeze).eased(SWAY),
                    Key::new(squeezed + PRESS + RELEASE, 1.0),
                ],
            );
            size(
                context,
                drop.clone(),
                vec![Key::new(squeezed, 0.0).eased(ARRIVE), Key::new(beaded, 1.0)],
            );
            size(
                context,
                drop.clone(),
                vec![
                    Key::new(landed, 1.0).eased(GLIDE),
                    Key::new(landed + SINK, 0.0),
                ],
            );
            context.change(
                drop,
                Prop::TranslateY,
                vec![Key::new(beaded, 0.0).eased(GRAVITY), Key::new(landed, fall)],
            );
            context.change(
                subject.clone(),
                Prop::TranslateY,
                given(landed, depth, SINK + RISE).into(),
            );
        }
        Ok(())
    }
}

/// Folds the part `part` of a subject flat onto the line across its `anchor-pivot-NAME`, its size
/// down going to nothing over the whole step the way a thing falls.
pub struct Fold;

impl Animation for Fold {
    fn requirements(&self, params: &Params) -> Requirements {
        let subject = TargetReq::new("subject");
        Requirements::exactly(vec![match params.get("part") {
            Some(ParamValue::Text(part)) if !part.is_empty() => subject.part(part.as_str()),
            _ => subject,
        }])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![ParamSpec::new(
            "part",
            ParamKind::Text,
            None,
            "Part that folds about its `anchor-pivot-NAME`.",
        )]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let part = context.text("part", "");
        if part.is_empty() {
            return Err(AnimError("needs the text `part`".to_owned()));
        }
        context.change(
            TargetPath::Part(0, part.to_owned()),
            Prop::ScaleY,
            vec![
                Key::new(context.start(), 1.0).eased(GRAVITY),
                Key::new(context.end(), 0.0),
            ],
        );
        Ok(())
    }
}

/// Wipes a subject with a cloth. The cloth goes along the subject by the offset `stroke`,
/// `strokes` times, and the subject gives by `give` units the way of the stroke under each. Between
/// two strokes the cloth hops back in 0.3 s, rising by `lift` on its way. The subject comes back
/// from the last stroke in the last 0.2 s of the step, and the cloth stays where that stroke ends.
/// The strokes stretch with the step.
pub struct Wipe;

impl Animation for Wipe {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("cloth"), TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "stroke",
                ParamKind::Point,
                None,
                "Offset the cloth goes by in a stroke.",
            ),
            ParamSpec::new(
                "strokes",
                ParamKind::Number,
                Some(STROKES.into()),
                "Strokes of the cloth, a whole number from one up.",
            ),
            ParamSpec::new(
                "lift",
                ParamKind::Number,
                Some(HOP_LIFT.into()),
                "Units the cloth rises by as it hops back.",
            ),
            ParamSpec::new(
                "give",
                ParamKind::Number,
                Some(SOFT_GIVE.into()),
                "Units the subject gives by under a stroke.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let stroke = required_point(context, "stroke")?;
        let reach = stroke.x.hypot(stroke.y);
        if reach <= 0.0 {
            return Err(AnimError(
                "needs a `stroke` that leads somewhere".to_owned(),
            ));
        }
        let strokes = context.number("strokes", STROKES);
        if strokes < 1.0 || strokes.fract() > 0.0 {
            return Err(AnimError(
                "needs a whole number of `strokes`, one or more".to_owned(),
            ));
        }
        let hops = HOP * (strokes - 1.0);
        longer_than(context, hops + RECOVER)?;
        let lift = context.number("lift", HOP_LIFT);
        let give = context.number("give", SOFT_GIVE) / reach;
        let length = (context.length() - hops - RECOVER) / strokes;
        let (cloth, subject) = (TargetPath::Root(0), TargetPath::Root(1));
        for index in (0_u32..)
            .map(f64::from)
            .take_while(|&index| index < strokes)
        {
            let begins = context.start() + index * (length + HOP);
            let ends = begins + length;
            let returns = index + 1.0 < strokes;
            for (prop, along) in [(Prop::TranslateX, stroke.x), (Prop::TranslateY, stroke.y)]
                .into_iter()
                .filter(|&(_, along)| along != 0.0)
            {
                context.change(
                    cloth.clone(),
                    prop,
                    vec![Key::new(begins, 0.0).eased(GLIDE), Key::new(ends, along)],
                );
                if returns {
                    context.change(
                        cloth.clone(),
                        prop,
                        vec![
                            Key::new(ends, 0.0).eased(SWAY),
                            Key::new(ends + HOP, -along),
                        ],
                    );
                }
                context.change(
                    subject.clone(),
                    prop,
                    vec![
                        Key::new(begins, 0.0).eased(GLIDE),
                        Key::new(ends, give * along).eased(SWAY),
                        Key::new(ends + RECOVER, 0.0),
                    ],
                );
            }
            if returns {
                context.change(
                    cloth.clone(),
                    Prop::TranslateY,
                    vec![
                        Key::new(ends, 0.0).eased(SWAY),
                        Key::new(ends + HOP / 2.0, -lift).eased(SWAY),
                        Key::new(ends + HOP, 0.0),
                    ],
                );
            }
        }
        Ok(())
    }
}

/// Throws a subject away. It draws back by the offset `back`, turning by `cock` degrees, in
/// 0.12 s, and flies the way a thing falls to the offset `to` from where it stood, which it reaches
/// turned by `turn` degrees at the end of the step. The flight stretches with the step.
pub struct Toss;

impl Animation for Toss {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "back",
                ParamKind::Point,
                None,
                "Offset the subject draws back by before it is thrown.",
            ),
            ParamSpec::new(
                "cock",
                ParamKind::Number,
                Some(0.0.into()),
                "Degrees the subject turns by as it draws back.",
            ),
            ParamSpec::new(
                "to",
                ParamKind::Point,
                None,
                "Offset from where it stood at which the subject ends.",
            ),
            ParamSpec::new(
                "turn",
                ParamKind::Number,
                Some(0.0.into()),
                "Degrees the subject is turned by where it ends.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        longer_than(context, WINDUP)?;
        let back = required_point(context, "back")?;
        let to = required_point(context, "to")?;
        let cock = context.number("cock", 0.0);
        let turn = context.number("turn", 0.0);
        let (start, end) = (context.start(), context.end());
        for (prop, drawn, landed) in [
            (Prop::TranslateX, back.x, to.x),
            (Prop::TranslateY, back.y, to.y),
            (Prop::Rotate, cock, turn),
        ] {
            context.change(
                TargetPath::Root(0),
                prop,
                vec![
                    Key::new(start, 0.0).eased(SWAY),
                    Key::new(start + WINDUP, drawn).eased(GRAVITY),
                    Key::new(end, landed),
                ],
            );
        }
        Ok(())
    }
}

/// Makes glints twinkle one after another. Each glint, hidden until then, pops `stagger` seconds
/// after the one before it. Later each dims to `dim` of its size and shines again in 0.3 s, the
/// last glint by the end of the step. The time between the pop of a glint and its dimming
/// stretches with the step.
pub struct Twinkle;

impl Animation for Twinkle {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("glint")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "stagger",
                ParamKind::Number,
                Some(STAGGER.into()),
                "Seconds between the pops of two glints.",
            ),
            ParamSpec::new(
                "dim",
                ParamKind::Number,
                Some(DIM.into()),
                "Size of a glint when it is dimmest.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let stagger = context.number("stagger", STAGGER);
        if stagger < 0.0 {
            return Err(AnimError("needs a `stagger` of 0 s or more".to_owned()));
        }
        let dim = context.number("dim", DIM);
        let (start, end) = (context.start(), context.end());
        let glints: Vec<(TargetPath, f64)> = (0_u32..)
            .zip(0..context.targets().len())
            .map(|(turn, index)| (TargetPath::Root(index), start + f64::from(turn) * stagger))
            .collect();
        let last = glints.last().map_or(start, |&(_, popping)| popping);
        long_enough(context, last + POP + BLINK - start)?;
        let lit = end - BLINK - last;
        for (glint, popping) in glints {
            size(context, glint.clone(), popped(popping).into());
            let dims = popping + lit;
            let blink = vec![
                Key::new(dims, 1.0).eased(SWAY),
                Key::new(dims + BLINK / 2.0, dim).eased(SWAY),
                Key::new(dims + BLINK, 1.0),
            ];
            context.change(glint.clone(), Prop::ScaleX, blink.clone());
            context.change(glint, Prop::ScaleY, blink);
        }
        Ok(())
    }
}

/// Cuts with a blade, the one target. The blade goes from where it waits by the offset `reach`,
/// turning by `lean` degrees, in 0.65 s. It presses in by the offset `press`, turning by `dig`
/// degrees, in 0.2 s, and draws through by the offset `draw` in 0.29 s, which ends the cut
/// [`SLICE_CUT`] seconds into the step. It lifts off by the offset `lift`, turning by `roll`
/// degrees, in 0.16 s, and goes back to where it waited by the end of the step. The way back
/// stretches with the step.
pub struct Slice;

impl Animation for Slice {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("blade")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "reach",
                ParamKind::Point,
                None,
                "Offset the blade goes by to what it cuts.",
            ),
            ParamSpec::new(
                "lean",
                ParamKind::Number,
                Some(0.0.into()),
                "Degrees the blade turns by on its way.",
            ),
            ParamSpec::new(
                "press",
                ParamKind::Point,
                None,
                "Offset the blade presses in by.",
            ),
            ParamSpec::new(
                "dig",
                ParamKind::Number,
                Some(0.0.into()),
                "Degrees the blade turns by as it presses in.",
            ),
            ParamSpec::new(
                "draw",
                ParamKind::Point,
                None,
                "Offset the blade draws through by.",
            ),
            ParamSpec::new(
                "lift",
                ParamKind::Point,
                None,
                "Offset the blade lifts off by.",
            ),
            ParamSpec::new(
                "roll",
                ParamKind::Number,
                Some(0.0.into()),
                "Degrees the blade turns by as it lifts off.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        longer_than(context, SLICE_CUT + WITHDRAW)?;
        let reach = required_point(context, "reach")?;
        let press = required_point(context, "press")?;
        let draw = required_point(context, "draw")?;
        let lift = required_point(context, "lift")?;
        let lean = context.number("lean", 0.0);
        let dig = context.number("dig", 0.0);
        let roll = context.number("roll", 0.0);
        let (start, end) = (context.start(), context.end());
        let (met, pressed, cut) = (start + APPROACH, start + APPROACH + BITE, start + SLICE_CUT);
        for (prop, [reached, pressing, drawn, lifted]) in [
            (Prop::TranslateX, [reach.x, press.x, draw.x, lift.x]),
            (Prop::TranslateY, [reach.y, press.y, draw.y, lift.y]),
            (Prop::Rotate, [lean, dig, 0.0, roll]),
        ] {
            context.change(
                TargetPath::Root(0),
                prop,
                vec![
                    Key::new(start, 0.0).eased(ARRIVE),
                    Key::new(met, reached).eased(SWAY),
                    Key::new(pressed, reached + pressing).eased(GRAVITY),
                    Key::new(cut, reached + pressing + drawn).eased(ARRIVE),
                    Key::new(cut + WITHDRAW, reached + pressing + drawn + lifted).eased(GLIDE),
                    Key::new(end, 0.0),
                ],
            );
        }
        Ok(())
    }
}

/// Lets a subject spring back from what held it. The part `part` of the subject, or the whole of
/// it when the name is empty, turns by `kick` degrees in 0.12 s and swings back four times, to
/// 0.64 of the kick the other way, to 0.36 of it, to 0.16 of it the other way and to rest at the
/// end of the step. The swings share what the step leaves after the kick.
pub struct Recoil;

impl Animation for Recoil {
    fn requirements(&self, params: &Params) -> Requirements {
        subject_with_part(params)
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "kick",
                ParamKind::Number,
                None,
                "Degrees the subject turns by as it is let go.",
            ),
            ParamSpec::new(
                "part",
                ParamKind::Text,
                Some("".into()),
                "Part that springs back about its `anchor-pivot-NAME`, the whole instance when empty.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        longer_than(context, KICK)?;
        let kick = required_number(context, "kick")?;
        let kicked = context.start() + KICK;
        let swing = (context.end() - kicked) / 4.0;
        let keys = [
            Key::new(context.start(), 0.0).eased(ARRIVE),
            Key::new(kicked, kick).eased(SWAY),
        ]
        .into_iter()
        .chain((1_u32..).zip(SWINGS).map(|(count, share)| {
            Key::new(kicked + f64::from(count) * swing, share * kick).eased(SWAY)
        }))
        .collect();
        context.change(part_or_root(context), Prop::Rotate, keys);
        Ok(())
    }
}

/// Catches a falling load. The load falls the way a thing falls by the offset `by`, turning by
/// `turn` degrees, and lands 0.4 s before the end of the step. It rocks `rock` degrees past `turn`
/// in 0.1 s and back in 0.3 s, while the catcher gives by `give` and comes back. The load stays
/// where it landed, turned by `turn`. The fall stretches with the step.
pub struct Catch;

impl Animation for Catch {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("load"), TargetReq::new("catcher")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new("by", ParamKind::Point, None, "Offset the load falls by."),
            ParamSpec::new(
                "turn",
                ParamKind::Number,
                Some(0.0.into()),
                "Degrees the load turns by as it falls.",
            ),
            ParamSpec::new(
                "rock",
                ParamKind::Number,
                Some(ROCK.into()),
                "Degrees the load rocks by past its turn as it lands.",
            ),
            ParamSpec::new(
                "give",
                ParamKind::Number,
                Some(GIVE_DEPTH.into()),
                "Units the catcher gives by under the load.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        longer_than(context, CUSHION + SETTLE)?;
        let by = required_point(context, "by")?;
        let turn = context.number("turn", 0.0);
        let rock = context.number("rock", ROCK);
        let give = context.number("give", GIVE_DEPTH);
        let (start, end) = (context.start(), context.end());
        let (landed, sunk) = (end - CUSHION - SETTLE, end - SETTLE);
        for (prop, fallen) in [(Prop::TranslateX, by.x), (Prop::TranslateY, by.y)] {
            context.change(
                TargetPath::Root(0),
                prop,
                vec![
                    Key::new(start, 0.0).eased(GRAVITY),
                    Key::new(landed, fallen),
                ],
            );
        }
        context.change(
            TargetPath::Root(0),
            Prop::Rotate,
            vec![
                Key::new(start, 0.0).eased(GRAVITY),
                Key::new(landed, turn).eased(ARRIVE),
                Key::new(sunk, turn + rock).eased(SWAY),
                Key::new(end, turn),
            ],
        );
        context.change(
            TargetPath::Root(1),
            Prop::TranslateY,
            vec![
                Key::new(landed, 0.0).eased(ARRIVE),
                Key::new(sunk, give).eased(SWAY),
                Key::new(end, 0.0),
            ],
        );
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
                    context.change(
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
                context.change(
                    root.clone(),
                    Prop::TranslateX,
                    vec![Key::new(start, 0.0).eased(GLIDE), Key::new(from, -away.x)],
                );
            }
            context.change(
                root,
                Prop::TranslateY,
                vec![
                    Key::new(start, if seated { -lift } else { 0.0 }).eased(ARRIVE),
                    Key::new(from, -away.y - thread).eased(TURNING),
                    Key::new(to, -away.y),
                ],
            );
        } else {
            context.change(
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
            context.change(path.clone(), Prop::TranslateX, along);
            context.change(path, Prop::ScaleX, width);
        }
    }
}
