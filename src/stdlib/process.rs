//! Parametric motions for generic objects and their contents.

use std::sync::Arc;

use crate::animation::{
    AnimError, Animation, AnimationContext, Overlay, ParamKind, ParamSpec, Requirements,
    TargetPath, TargetReq,
};
use crate::asset::{Asset, Part};
use crate::geom::{Affine, Point, Rect};
use crate::liquid::{
    LIQUID_PART, Liquid, Opening, Vessel, asked, asking, covered, covering, pouring_turn,
    spilling_rate, vessel_of,
};
use crate::params::{ParamValue, Params};
use crate::registry::Registry;
use crate::time::{Ease, Easing};
use crate::timeline::{Key, Pose, Prop};
use crate::xml::Element;

/// Registers the standard process motions.
pub fn register(registry: &mut Registry) {
    for (name, motion) in [
        ("settle", Motion::Settle),
        ("shake", Motion::Shake),
        ("spin", Motion::Spin),
        ("pour", Motion::Pour),
        ("draw", Motion::Draw),
        ("expel", Motion::Expel),
        ("fill", Motion::Fill),
        ("drain", Motion::Drain),
        ("wither", Motion::Wither),
        ("pulse", Motion::Pulse),
        ("scan", Motion::Scan),
        ("snap", Motion::Snap),
    ] {
        registry.register_animation(name, motion);
    }
}

#[derive(Clone, Copy)]
enum Motion {
    Settle,
    Shake,
    Spin,
    Pour,
    Draw,
    Expel,
    Fill,
    Drain,
    Wither,
    Pulse,
    Scan,
    Snap,
}

fn text_parameter(name: &'static str, default: &'static str, doc: &'static str) -> ParamSpec {
    ParamSpec::new(name, ParamKind::Text, Some(default.into()), doc)
}

fn number_parameter(name: &'static str, default: f64, doc: &'static str) -> ParamSpec {
    ParamSpec::new(name, ParamKind::Number, Some(default.into()), doc)
}

fn selected_part<'a>(params: &'a Params, default: &'a str) -> &'a str {
    match params.get("part") {
        Some(ParamValue::Text(part)) => part,
        _ => default,
    }
}

impl Animation for Motion {
    fn requirements(&self, params: &Params) -> Requirements {
        let requirement = match self {
            Self::Settle => TargetReq::new("subject").part(selected_part(params, "powder")),
            Self::Spin => TargetReq::new("subject").part(selected_part(params, "rotor")),
            Self::Fill | Self::Drain => {
                TargetReq::new("container").part(selected_part(params, "liquid"))
            }
            Self::Wither => TargetReq::new("subject").part("solid"),
            Self::Scan => {
                return Requirements::exactly(vec![
                    TargetReq::new("subject"),
                    TargetReq::new("label"),
                ])
                .optional(1);
            }
            Self::Shake if !selected_part(params, "").is_empty() => {
                TargetReq::new("subject").part(selected_part(params, ""))
            }
            Self::Pour => {
                return Requirements::exactly(vec![
                    TargetReq::new("source").anchor("mouth"),
                    TargetReq::new("destination").anchor("mouth"),
                ]);
            }
            Self::Draw | Self::Expel => TargetReq::new("tool").anchor("tip").part(LIQUID_PART),
            _ => TargetReq::new("subject"),
        };
        Requirements::exactly(vec![requirement])
    }

    fn params(&self) -> Vec<ParamSpec> {
        match self {
            Self::Settle => vec![
                text_parameter("part", "powder", "Contents part."),
                number_parameter("amplitude", 4.0, "Initial displacement in asset units."),
            ],
            Self::Shake => vec![
                text_parameter("part", "", "Part to shake or empty for the root."),
                number_parameter("frequency", 8.0, "Oscillations per second."),
                number_parameter("amplitude", 3.0, "Peak horizontal displacement."),
            ],
            Self::Spin => vec![
                text_parameter("part", "rotor", "Rotating part."),
                number_parameter("turns", 6.0, "Total revolutions."),
                text_parameter(
                    "axis",
                    "out",
                    "`out` of the drawing, or `upright` in it as a rotor drawn in section.",
                ),
            ],
            Self::Fill | Self::Drain => {
                let draining = matches!(self, Self::Drain);
                vec![
                    number_parameter(
                        "from",
                        if draining { 1.0 } else { 0.0 },
                        "Initial destination fraction.",
                    ),
                    number_parameter(
                        "to",
                        if draining { 0.0 } else { 1.0 },
                        "Final destination fraction.",
                    ),
                    text_parameter("part", "liquid", "Liquid part."),
                ]
            }
            Self::Pour => vec![ParamSpec::new(
                "keep",
                ParamKind::Number,
                None,
                "Share of its liquid part the source keeps, by default what the destination has no room for.",
            )],
            Self::Draw => vec![number_parameter(
                "amount",
                1.0,
                "Share of its liquid part the tool draws up.",
            )],
            Self::Expel => vec![number_parameter(
                "amount",
                1.0,
                "Share of its liquid part the tool lets out.",
            )],
            Self::Snap => vec![text_parameter(
                "corner",
                "bottom-right",
                "Thumbnail destination corner.",
            )],
            Self::Wither | Self::Pulse | Self::Scan => Vec::new(),
        }
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        match self {
            Self::Settle => {
                let part = context.text("part", "powder");
                let amplitude = finite(context, "amplitude", 4.0)?;
                for (property, multiplier) in [(Prop::TranslateY, 1.0), (Prop::SkewX, 1.5)] {
                    context.change(
                        TargetPath::Part(0, part.into()),
                        property,
                        keys(
                            context,
                            &[
                                (0.0, 0.0),
                                (0.15, -amplitude * multiplier),
                                (0.35, amplitude * multiplier * 0.5),
                                (0.55, -amplitude * multiplier * 0.25),
                                (0.75, amplitude * multiplier * 0.1),
                                (1.0, 0.0),
                            ],
                        ),
                    );
                }
                Ok(())
            }
            Self::Shake => shake(context),
            Self::Spin => spin(context),
            Self::Pour => pour(context),
            Self::Draw | Self::Expel => tool(context, matches!(self, Self::Draw)),
            Self::Fill | Self::Drain => {
                let draining = matches!(self, Self::Drain);
                let from =
                    finite(context, "from", if draining { 1.0 } else { 0.0 })?.clamp(0.0, 1.0);
                let to = finite(context, "to", if draining { 0.0 } else { 1.0 })?.clamp(0.0, 1.0);
                context.set(
                    TargetPath::Part(0, context.text("part", "liquid").into()),
                    Prop::ScaleY,
                    keys(context, &[(0.0, from), (1.0, to)]),
                );
                Ok(())
            }
            Self::Wither => wither(context),
            Self::Pulse => pulse(context),
            Self::Scan => scan(context),
            Self::Snap => snap(context),
        }
    }
}

fn finite(context: &mut AnimationContext<'_>, name: &str, default: f64) -> Result<f64, AnimError> {
    let value = context.number(name, default);
    if value.is_finite() {
        Ok(value)
    } else {
        Err(AnimError(format!("`{name}` must be finite")))
    }
}

/// Keys at fractions of the step.
fn keys(context: &AnimationContext<'_>, values: &[(f64, f64)]) -> Vec<Key> {
    values
        .iter()
        .map(|&(fraction, value)| Key::new(context.at(fraction), value))
        .collect()
}

fn window(context: &mut AnimationContext<'_>, path: TargetPath, from: f64, to: f64) {
    let edge = (to - from) * 0.15;
    context.set(
        path,
        Prop::Opacity,
        keys(
            context,
            &[(from, 0.0), (from + edge, 1.0), (to - edge, 1.0), (to, 0.0)],
        ),
    );
}

fn rectangle(bounds: Rect, fill: &str) -> Element {
    Element::new("rect")
        .with("x", bounds.x.to_string())
        .with("y", bounds.y.to_string())
        .with("width", bounds.width.to_string())
        .with("height", bounds.height.to_string())
        .with("fill", fill)
}

fn stroke(element: Element, width: f64) -> Element {
    element
        .with("fill", "none")
        .with("stroke", "role:ink")
        .with("stroke-width", width.to_string())
        .with("stroke-linecap", "round")
        .with("stroke-linejoin", "round")
}

fn bounded_count(value: f64, maximum: u32) -> u32 {
    let value = value.round().clamp(1.0, f64::from(maximum));
    debug_assert!(value.is_finite() && value >= 1.0 && value <= f64::from(maximum));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded count is bounded by the clamp"
    )]
    // The rounded count lies within the checked positive bounds.
    let count = value as u32;
    count
}

fn shake(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    let frequency = finite(context, "frequency", 8.0)?.clamp(0.0, 60.0);
    let amplitude = finite(context, "amplitude", 3.0)?;
    let count = bounded_count(context.length() * frequency * 8.0, 4096);
    let part = context.text("part", "");
    let path = if part.is_empty() {
        TargetPath::Root(0)
    } else {
        TargetPath::Part(0, part.into())
    };
    let keys = (0..=count)
        .map(|index| {
            let fraction = f64::from(index) / f64::from(count);
            let envelope = (fraction * 10.0).min(1.0) * ((1.0 - fraction) * 10.0).min(1.0);
            Key::new(
                context.at(fraction),
                amplitude
                    * envelope
                    * (std::f64::consts::TAU * frequency * context.length() * fraction).sin(),
            )
        })
        .collect();
    context.change(path, Prop::TranslateX, keys);
    Ok(())
}

fn spin(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    let part = context.text("part", "rotor");
    let angle = finite(context, "turns", 6.0)? * 360.0;
    let turns = vec![
        Key::new(context.start(), 0.0).eased(Easing::Quadratic(Ease::In)),
        Key::new(context.at(0.2), angle * 0.125),
        Key::new(context.at(0.8), angle * 0.875).eased(Easing::Quadratic(Ease::Out)),
        Key::new(context.end(), angle),
    ];
    match context.text("axis", "out") {
        "out" => context.change(TargetPath::Part(0, part.into()), Prop::Rotate, turns),
        "upright" => context.whirl(TargetPath::Part(0, part.into()), turns),
        axis => {
            return Err(AnimError(format!(
                "`axis` is `{axis}`, neither `out` nor `upright`"
            )));
        }
    }
    context.change(
        TargetPath::Part(0, part.into()),
        Prop::Opacity,
        keys(context, &[(0.0, 1.0), (0.2, 0.45), (0.8, 0.45), (1.0, 1.0)]),
    );
    Ok(())
}

/// Scene point of the mouth of target `index` at the start of the step.
fn mouth(context: &AnimationContext<'_>, index: usize) -> Result<Point, AnimError> {
    let local = context
        .target(index)?
        .asset
        .info()
        .anchors
        .get("mouth")
        .copied()
        .ok_or_else(|| AnimError("missing mouth anchor".into()))?;
    Ok(scene_frame(context, index)?.apply(local))
}

/// Scene frame of the asset units of target `index` at the start of the step.
fn scene_frame(context: &AnimationContext<'_>, index: usize) -> Result<Affine, AnimError> {
    let target = context.target(index)?;
    Ok(context
        .placed_in(index, context.start())?
        .then(
            &context
                .pose_before(&TargetPath::Root(index), context.start())
                .affine(target.placement.to_scene(target.asset.info().pivot)),
        )
        .then(&target.placement.affine()))
}

/// Inside, opening and `liquid` part of `asset`, the `role` of a pour, failing when no clip holds
/// its liquid or its mouth crosses none.
fn poured_container<'a>(
    asset: &'a dyn Asset,
    role: &str,
) -> Result<(Vessel, Opening, &'a Part), AnimError> {
    let info = asset.info();
    vessel_of(asset)
        .zip(info.part(LIQUID_PART))
        .and_then(|(vessel, part)| {
            let opening = Opening::new(&vessel, *info.anchors.get("mouth")?)?;
            Some((vessel, opening, part))
        })
        .ok_or_else(|| {
            AnimError(format!(
                "{role} has no liquid inside a clip its mouth crosses"
            ))
        })
}

/// Fraction of the destination's mouth, from its end nearer the source, over which the lip rests.
const LIP_INSET: f64 = 0.2;

/// Fraction of the destination's mouth, from its end nearer the source, inside which the stream
/// lands.
const LANDING: f64 = 0.8;

/// Fraction of its capacity a paced source can still take under its lip when it comes to rest
/// over the mouth, room for the liquid to swing on as it stops.
const CLEARANCE: f64 = 0.1;

/// Fraction of the flow landing inside the mouth at which a paced source pours, room for its
/// surges.
const SURGES: f64 = 0.5;

/// Fractions of the step at which the source comes to rest over the mouth, has tipped, starts
/// back and is back over the mouth.
const POUR_STAGES: [f64; 4] = [0.25, 0.5, 0.8, 0.9];

/// The `POUR_STAGES` of a paced source, slower to come to rest over the mouth and to leave it.
const PACED_STAGES: [f64; 4] = [0.3, 0.55, 0.78, 0.85];

/// Fraction of the tip of a paced source that brings the liquid up to the lip.
const DRY: f64 = 0.3;

/// Fraction of the rest of the tip spent speeding the flow up, and as much slowing it down.
const RAMP: f64 = 0.25;

/// Moves and turns the source towards the destination until its liquid reaches its lower lip,
/// with that lip over the side of the destination's mouth nearer the source, turns it about that
/// lip on to the angle at which it keeps no more than `keep` of its `liquid` part, or else what the
/// destination has no room for, holds it, turns it back about the lip and brings it back. A source
/// whose stream could fall past a mouth narrower than its own is paced, its lip held just over the
/// mouth, its liquid kept clear of the lip until it comes to rest there, and it keeps whatever
/// more the flow whose stream lands inside the mouth cannot let out in the step, letting the rest
/// out at that flow. Both hold what earlier steps leave them once liquid has flowed, and what
/// flows out of the source is left to the liquid.
fn pour(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    let keep = if context.param("keep").is_some() {
        Some(finite(context, "keep", 0.0)?.clamp(0.0, 1.0))
    } else {
        None
    };
    let source = context.target(0)?;
    let (vessel, opening, part) = poured_container(source.asset, "source")?;
    let held = context
        .liquid_before(0, context.start())
        .unwrap_or_default();
    let receiver = context.target(1)?;
    let (receiver_vessel, receiver_opening, _) = poured_container(receiver.asset, "destination")?;
    let receiver_frame = scene_frame(context, 1)?;
    let [first, last] = receiver_opening.ends().map(|end| receiver_frame.apply(end));
    let width = first.distance(last);
    let towards = if mouth(context, 1)?.x >= mouth(context, 0)?.x {
        1.0
    } else {
        -1.0
    };
    let turning = Turning::new(context, towards)?;
    let frame = move |turn: f64| turning.scene(turn);
    let scale = area_scale(&frame(0.0));
    let asked = if let Some(keep) = keep {
        covered(
            &vessel,
            part,
            &Pose {
                scale_y: keep,
                ..Pose::default()
            },
        )
    } else {
        let filled = context
            .liquid_before(1, context.start())
            .unwrap_or_default();
        let room = (receiver_vessel.capacity() - filled).max(0.0) * area_scale(&receiver_frame);
        (held - room / scale).max(0.0)
    };
    let [lower, upper] = opening.ends().map(|end| frame(0.0).apply(end));
    let catching = catching(width, lower.distance(upper));
    let narrow = catching.is_some();
    let stages = if narrow { PACED_STAGES } else { POUR_STAGES };
    let kept = catching.map_or(asked, |(landing, _)| {
        let gravity = source
            .liquid
            .map_or_else(|| Liquid::default().gravity, |liquid| liquid.gravity);
        let [readied, tipped, back, _] = stages;
        let pouring =
            (context.end() - context.start()) * ((tipped - readied) * (1.0 - DRY) + back - tipped);
        asked.max(held - SURGES * spilling_rate(gravity, landing) * pouring / scale)
    });
    let (turn, lip) = pouring_turn(&vessel, &opening, frame, kept);
    let brim = pouring_turn(&vessel, &opening, frame, held).0.min(turn);
    let clearance = if narrow { CLEARANCE } else { 0.0 };
    let ready = pouring_turn(
        &vessel,
        &opening,
        frame,
        held + clearance * vessel.capacity(),
    )
    .0
    .min(brim);
    let tipping = Arc::new(move |progress: f64| {
        if !narrow {
            return brim + (turn - brim) * in_out(progress);
        }
        if progress < DRY {
            return ready + (brim - ready) * in_out(progress / DRY);
        }
        let retained = held + (kept - held) * steady((progress - DRY) / (1.0 - DRY));
        pouring_turn(&vessel, &opening, frame, retained)
            .0
            .clamp(brim, turn)
    });
    let destination = mouth(context, 1)?;
    let target = turning.from_scene.apply(Point::new(
        destination.x - (0.5 - LIP_INSET) * width * towards,
        destination.y - catching.map_or((width / 4.0).max(4.0), |(_, fall)| fall),
    ));
    let offset = move |angle: f64| {
        let at = turning.carried(angle).apply(lip);
        [target.x - at.x, target.y - at.y]
    };
    key_pour(
        context,
        turning.side,
        stages,
        (ready, turn),
        &tipping,
        offset,
    );
    Ok(())
}

/// The source of a pour turning towards the destination, by `side` times the turn on top of `pose`
/// about `pivot`, drawn by `placed` in the units `carrier` places in the scene and `from_scene`
/// maps the scene back to.
#[derive(Clone, Copy)]
struct Turning {
    carrier: Affine,
    from_scene: Affine,
    side: f64,
    pose: Pose,
    pivot: Point,
    placed: Affine,
}

impl Turning {
    /// The source of the pour in `context` as the step starts, turning towards the side of the
    /// scene `towards` gives, failing while what carries it is flattened.
    fn new(context: &AnimationContext<'_>, towards: f64) -> Result<Self, AnimError> {
        let source = context.target(0)?;
        let carrier = context.placed_in(0, context.start())?;
        let from_scene = carrier
            .inverse()
            .ok_or_else(|| AnimError("what carries the source is flattened".into()))?;
        let [a, b, c, d, ..] = carrier.matrix();
        Ok(Self {
            carrier,
            from_scene,
            side: if a * d - b * c < 0.0 {
                -towards
            } else {
                towards
            },
            pose: context.pose_before(&TargetPath::Root(0), context.start()),
            pivot: source.placement.to_scene(source.asset.info().pivot),
            placed: source.placement.affine(),
        })
    }

    /// Frame of the source's asset units turned by `turn`, in the units its carrier places.
    fn carried(&self, turn: f64) -> Affine {
        Pose {
            rotate: self.pose.rotate + self.side * turn,
            ..self.pose
        }
        .affine(self.pivot)
        .then(&self.placed)
    }

    /// Scene frame of the source's asset units turned by `turn`.
    fn scene(&self, turn: f64) -> Affine {
        self.carrier.then(&self.carried(turn))
    }
}

/// Greatest head of liquid over the lip whose stream lands inside a mouth `width` across, and the
/// height over the mouth the lip is held at for it, when a source with a mouth `outlet` across
/// could let out more.
fn catching(width: f64, outlet: f64) -> Option<(f64, f64)> {
    let reach = width * (LANDING - LIP_INSET);
    let fall = (width / 10.0).clamp(0.5, 4.0);
    let landing = reach * reach / (4.0 * fall);
    (landing < outlet).then_some((landing, fall))
}

/// Progress through a stretch that speeds up from rest over its first `RAMP`, keeps its pace and
/// slows to rest over its last `RAMP`, at `progress` of its time.
fn steady(progress: f64) -> f64 {
    let top = 1.0 / (1.0 - RAMP);
    if progress < RAMP {
        top * progress * progress / (2.0 * RAMP)
    } else if progress > 1.0 - RAMP {
        1.0 - top * (1.0 - progress) * (1.0 - progress) / (2.0 * RAMP)
    } else {
        top * (RAMP / 2.0 + progress - RAMP)
    }
}

/// Keys the source of a pour from rest to the turn `ready`, about its lip on to `turn` as
/// `tipping` gives the turn at each progress, held, back about its lip to `ready` and back to
/// rest, at the fractions of the step in `stages`, turned towards `side` and moved by what
/// `offset` gives for each turn. Every stretch starts and ends at rest so the liquid feels no jolt.
fn key_pour(
    context: &mut AnimationContext<'_>,
    side: f64,
    stages: [f64; 4],
    (ready, turn): (f64, f64),
    tipping: &Arc<impl Fn(f64) -> f64 + Send + Sync + 'static>,
    offset: impl Fn(f64) -> [f64; 2] + Copy + Send + Sync + 'static,
) {
    let [readied, tipped, back, upright] = stages;
    for (index, property) in [Prop::Rotate, Prop::TranslateX, Prop::TranslateY]
        .into_iter()
        .enumerate()
    {
        let value = move |angle: f64| {
            if index == 0 {
                side * angle
            } else {
                offset(angle)[index - 1]
            }
        };
        let mut keyed =
            vec![Key::new(context.at(0.0), 0.0).eased(Easing::Custom(Arc::new(in_out)))];
        if (turn - ready).abs() <= 1e-9 {
            keyed.extend([
                Key::new(context.at(readied), value(ready)),
                Key::new(context.at(upright), value(ready)),
            ]);
        } else {
            let forth = Arc::clone(tipping);
            keyed.extend(about_lip(
                &|fraction| context.at(fraction),
                (readied, tipped),
                Arc::new(move |progress| value(forth(progress))),
            ));
            keyed.extend(about_lip(
                &|fraction| context.at(fraction),
                (back, upright),
                Arc::new(move |progress| value(turn + (ready - turn) * in_out(progress))),
            ));
        }
        let last = keyed
            .pop()
            .map(|key| key.eased(Easing::Custom(Arc::new(in_out))));
        keyed.extend(last);
        keyed.push(Key::new(context.at(1.0), 0.0));
        context.change(TargetPath::Root(0), property, keyed);
    }
}

/// Factor by which `frame` scales areas.
fn area_scale(frame: &Affine) -> f64 {
    let [a, b, c, d, ..] = frame.matrix();
    (a * d - b * c).abs()
}

/// Quadratic easing in and out of `progress`.
fn in_out(progress: f64) -> f64 {
    if progress < 0.5 {
        2.0 * progress * progress
    } else {
        1.0 - 2.0 * (1.0 - progress) * (1.0 - progress)
    }
}

/// Keys running a value through `curve` of the progress over the step's fractions `span`, `at`
/// giving the time of each fraction, its last value held to the end of `span`. A stretch whose
/// ends match is split so every key's easing reaches its next key.
fn about_lip(
    at: &dyn Fn(f64) -> f64,
    span: (f64, f64),
    curve: Arc<dyn Fn(f64) -> f64 + Send + Sync>,
) -> Vec<Key> {
    let (first, last) = (curve(0.0), curve(1.0));
    if (last - first).abs() > 1e-9 {
        let easing = Easing::Custom(Arc::new(move |progress: f64| {
            (curve(progress) - first) / (last - first)
        }));
        return vec![
            Key::new(at(span.0), first).eased(easing),
            Key::new(at(span.1), last),
        ];
    }
    let middle = f64::midpoint(span.0, span.1);
    if span.1 - span.0 < 1e-3 {
        return vec![Key::new(at(span.0), first), Key::new(at(span.1), last)];
    }
    let (early, late) = (Arc::clone(&curve), curve);
    let mut keys = about_lip(
        at,
        (span.0, middle),
        Arc::new(move |progress| early(progress / 2.0)),
    );
    keys.pop();
    keys.extend(about_lip(
        at,
        (middle, span.1),
        Arc::new(move |progress| late(0.5 + progress / 2.0)),
    ));
    keys
}

/// Keys the tool's `liquid` part to draw up `amount` more when it `draws`, else to let that much
/// out, from what it holds at the start once earlier steps have flowed. The liquid draws the rise
/// from what its intake lies in and lets the fall out at its tip. A `bulb` part squeezes in as the
/// tool empties and a `plunger` part goes down by the height of the `liquid` part, both swelling
/// or springing back as it fills.
fn tool(context: &mut AnimationContext<'_>, draws: bool) -> Result<(), AnimError> {
    let amount = finite(context, "amount", 1.0)?.max(0.0);
    let path = TargetPath::Part(0, LIQUID_PART.into());
    let before = context.pose_before(&path, context.start());
    let shifted = |from: f64| {
        if draws {
            (from + amount).min(1.0)
        } else {
            (from - amount).max(0.0)
        }
    };
    let asset = context.target(0)?.asset;
    let info = asset.info();
    let (from, to, end) = if let Some((vessel, part)) = vessel_of(asset).zip(info.part(LIQUID_PART))
    {
        let held = context
            .liquid_before(0, context.start())
            .unwrap_or_default();
        let from = covering(&vessel, part, &before, held).clamp(0.0, 1.0);
        let to = shifted(from);
        let moved = covered(
            &vessel,
            part,
            &Pose {
                scale_y: to,
                ..before
            },
        ) - held;
        let end = asking(
            &vessel,
            part,
            &before,
            asked(&vessel, part, &before) + moved,
        );
        (from, to, end)
    } else {
        let to = shifted(before.scale_y);
        (before.scale_y, to, to)
    };
    let easing = Easing::Quadratic(if draws { Ease::Out } else { Ease::InOut });
    let keyed = |pose: &dyn Fn(f64) -> f64, (from, to): (f64, f64)| {
        vec![
            Key::new(context.at(0.0), pose(from)).eased(easing.clone()),
            Key::new(context.at(1.0), pose(to)),
        ]
    };
    let travel = info
        .part(LIQUID_PART)
        .map_or(0.0, |part| part.bounds.height);
    let mut channels = vec![(
        path,
        Prop::ScaleY,
        keyed(&|full| full, (before.scale_y, end)),
    )];
    if info.part(BULB).is_some() {
        channels.push((
            TargetPath::Part(0, BULB.into()),
            Prop::ScaleX,
            keyed(&|full| 1.0 - SQUEEZE * (1.0 - full), (from, to)),
        ));
    }
    if info.part(PLUNGER).is_some() {
        channels.push((
            TargetPath::Part(0, PLUNGER.into()),
            Prop::TranslateY,
            keyed(&|full| travel * (1.0 - full), (from, to)),
        ));
    }
    for (path, property, keys) in channels {
        context.set(path, property, keys);
    }
    Ok(())
}

/// Part of a tool squeezed to let its liquid out.
const BULB: &str = "bulb";
/// Part of a tool pushed down to let its liquid out.
const PLUNGER: &str = "plunger";
/// Share of its width an empty tool's `bulb` loses.
const SQUEEZE: f64 = 0.55;

fn wither(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    for property in [Prop::ScaleX, Prop::ScaleY] {
        context.change(
            TargetPath::Part(0, "solid".into()),
            property,
            keys(context, &[(0.0, 1.0), (1.0, 0.85)]),
        );
    }
    if context.target(0)?.asset.info().has_state("dried") {
        context.set_state(0, context.at(0.7), "dried", context.length() * 0.3)?;
    } else {
        context.change(
            TargetPath::Part(0, "solid".into()),
            Prop::Opacity,
            keys(context, &[(0.0, 1.0), (1.0, 0.45)]),
        );
        let target = context.target(0)?;
        let mut drawing = target.asset.render();
        retain_solid(&mut drawing);
        drawing.walk_mut(&mut |element| {
            for (name, value) in &mut element.attrs {
                if crate::asset::paint_attributes().contains(&name.as_str())
                    && value != "none"
                    && !value.starts_with("url(")
                {
                    "role:ink/35".clone_into(value);
                }
            }
        });
        let pivot = target
            .asset
            .info()
            .part("solid")
            .map_or_else(Point::default, |part| part.pivot);
        let path = context.overlay(Overlay::drawing(drawing).on(0).pivot(pivot));
        let TargetPath::Overlay(index) = path else {
            unreachable!()
        };
        context.set(
            TargetPath::Overlay(index),
            Prop::Opacity,
            keys(context, &[(0.0, 0.0), (1.0, 0.55)]),
        );
        for property in [Prop::ScaleX, Prop::ScaleY] {
            context.change(
                TargetPath::Overlay(index),
                property,
                keys(context, &[(0.0, 1.0), (1.0, 0.85)]),
            );
        }
    }
    Ok(())
}

fn retain_solid(element: &mut Element) {
    if element.id() == Some("part-solid") || element.name == "defs" {
        return;
    }
    element.children.retain(|child| matches!(child, crate::xml::Node::Element(child) if child.name == "defs" || child.find("part-solid").is_some()));
    element.remove("id");
    for child in element.elements_mut() {
        retain_solid(child);
    }
}

fn pulse(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    for property in [Prop::ScaleX, Prop::ScaleY] {
        context.change(
            TargetPath::Root(0),
            property,
            keys(context, &[(0.0, 1.0), (0.5, 1.08), (1.0, 1.0)]),
        );
    }
    let outline = stroke(
        rectangle(context.target(0)?.asset.info().view_box, "none"),
        3.0,
    );
    let path = context.overlay(Overlay::drawing(outline).on(0));
    window(context, path, 0.0, 1.0);
    Ok(())
}

/// Sweeps a beam over the label, which is the second target when given, else the subject's
/// `label` anchor, else the subject itself when it is a code label with a `coded` state, then
/// ticks it and switches the scanned target to `coded`. A beam over a whole label runs between
/// the centrelines of its outline, one unit in from either side.
fn scan(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    let index = context.targets().len().min(2) - 1;
    let target = context.target(index)?;
    let information = target.asset.info();
    let bounds = information.view_box;
    let radius = bounds.width.min(bounds.height) * 0.25;
    let across = bounds.width / 2.0 - 1.0;
    let (center, reach) = if index == 1 {
        (bounds.center(), across)
    } else if let Some(anchor) = information.anchors.get("label") {
        (*anchor, radius)
    } else if information.has_state("coded") {
        (bounds.center(), across)
    } else {
        context.warn("target has no label anchor and no coded state");
        return Ok(());
    };
    let beam = stroke(
        Element::new("line")
            .with("x1", (center.x - reach).to_string())
            .with("x2", (center.x + reach).to_string())
            .with("y1", (center.y - radius).to_string())
            .with("y2", (center.y - radius).to_string()),
        2.0,
    );
    let path = context.overlay(Overlay::drawing(beam).on(index));
    let TargetPath::Overlay(beam) = path else {
        unreachable!()
    };
    context.change(
        TargetPath::Overlay(beam),
        Prop::TranslateY,
        keys(
            context,
            &[(0.0, 0.0), (0.65, radius * 2.0), (1.0, radius * 2.0)],
        ),
    );
    window(context, TargetPath::Overlay(beam), 0.0, 0.65);
    let check = if let Some(asset) = context.registry().asset("check-mark") {
        Overlay::asset("check-mark", center)
            .scaled(radius * 1.5 / asset.info().view_box.width)
            .on(index)
    } else {
        Overlay::drawing(stroke(
            Element::new("path").with(
                "d",
                format!(
                    "M{} {} l{} {} l{} {}",
                    center.x - radius,
                    center.y,
                    radius * 0.7,
                    radius * 0.6,
                    radius * 1.3,
                    -radius * 1.2
                ),
            ),
            2.0,
        ))
        .on(index)
    };
    let path = context.overlay(check);
    window(context, path, 0.65, 1.0);
    if information.has_state("coded") {
        context.set_state(index, context.at(0.7), "coded", context.length() * 0.2)?;
    }
    Ok(())
}

fn snap(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    let target = context.target(0)?;
    let bounds = target.asset.info().view_box;
    let frame = context.overlay(Overlay::drawing(stroke(rectangle(bounds, "none"), 2.0)).on(0));
    window(context, frame, 0.0, 0.55);
    if target.asset.info().has_state("viewfinder") {
        context.set_state(0, context.start(), "viewfinder", context.length() * 0.1)?;
    }
    let flash = context.overlay(Overlay::drawing(rectangle(bounds, "role:paper")).on(0));
    context.set(
        flash,
        Prop::Opacity,
        keys(
            context,
            &[
                (0.0, 0.0),
                (0.38, 0.0),
                (0.42, 0.95),
                (0.5, 0.0),
                (1.0, 0.0),
            ],
        ),
    );
    let view = context.view_box();
    let corner = context.text("corner", "bottom-right");
    let destination = match corner {
        "bottom-right" => Point::new(view.right() - 16.0, view.bottom() - 16.0),
        "bottom-left" => Point::new(view.x + 16.0, view.bottom() - 16.0),
        "top-right" => Point::new(view.right() - 16.0, view.y + 16.0),
        "top-left" => Point::new(view.x + 16.0, view.y + 16.0),
        _ => return Err(AnimError("unknown thumbnail corner".into())),
    };
    let source = context
        .placed_in(0, context.start())?
        .apply(context.position(0, context.start())?);
    let drawing = Element::new("g")
        .child(
            stroke(
                rectangle(
                    Rect::new(source.x - 12.0, source.y - 9.0, 24.0, 18.0),
                    "role:paper",
                ),
                2.0,
            )
            .with("fill", "role:paper"),
        )
        .child(
            Element::new("path")
                .with(
                    "d",
                    format!("M{} {} l6 -6 l6 6", source.x - 6.0, source.y + 3.0),
                )
                .with("stroke", "role:ink")
                .with("fill", "none"),
        );
    let path = context.overlay(Overlay::drawing(drawing).pivot(source));
    let TargetPath::Overlay(thumbnail) = path else {
        unreachable!()
    };
    context.change(
        TargetPath::Overlay(thumbnail),
        Prop::TranslateX,
        keys(
            context,
            &[
                (0.5, 0.0),
                (0.9, destination.x - source.x),
                (1.0, destination.x - source.x),
            ],
        ),
    );
    context.change(
        TargetPath::Overlay(thumbnail),
        Prop::TranslateY,
        keys(
            context,
            &[
                (0.5, 0.0),
                (0.9, destination.y - source.y),
                (1.0, destination.y - source.y),
            ],
        ),
    );
    window(context, TargetPath::Overlay(thumbnail), 0.5, 1.0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;
    use crate::timeline::{Basis, Channel};

    /// The value at each of 41 progresses over `span` of a channel keyed by [`about_lip`] running
    /// through `curve`, the step lasting ten seconds, with the value `curve` gives there.
    fn keyed_against(curve: fn(f64) -> f64, span: (f64, f64)) -> Vec<(f64, f64)> {
        let keys = about_lip(&|fraction| fraction * 10.0, span, Arc::new(curve));
        let channel = Channel::new(Prop::TranslateX, Basis::Absolute, keys);
        (0..=40_u32)
            .map(|step| {
                let progress = f64::from(step) / 40.0;
                let time = (span.0 + (span.1 - span.0) * progress) * 10.0;
                (channel.value_at(time), curve(progress))
            })
            .collect()
    }

    #[test]
    fn a_stretch_whose_ends_match_follows_its_curve_between_them() {
        for (keyed, wanted) in keyed_against(|progress| (progress * PI).sin(), (0.2, 0.8)) {
            assert!((keyed - wanted).abs() < 1e-9, "{keyed} against {wanted}");
        }
    }

    #[test]
    fn a_stretch_that_never_changes_holds_its_value() {
        for (keyed, wanted) in keyed_against(|_| 3.0, (0.2, 0.8)) {
            assert!((keyed - wanted).abs() < 1e-12, "{keyed} against {wanted}");
        }
    }
}
