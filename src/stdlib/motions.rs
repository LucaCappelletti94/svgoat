//! Motions that move, show, hide and switch whole instances.

use crate::animation::{
    AnimError, Animation, AnimationContext, ParamKind, ParamSpec, Requirements, TargetPath,
    TargetReq,
};
use crate::geom::Point;
use crate::params::{ParamValue, Params};
use crate::registry::Registry;
use crate::time::{Ease, Easing};
use crate::timeline::{Key, Prop};

/// Registers the motions of this module.
pub fn register(registry: &mut Registry) {
    registry
        .register_animation("move", Move)
        .register_animation("slosh", Slosh)
        .register_animation("fade", Fade)
        .register_animation("cross-fade", CrossFade)
        .register_animation("set-state", SetState);
}

/// Name of the liquid part `move` sloshes and `slosh` targets by default.
pub const LIQUID_PART: &str = "liquid";

/// Writes slosh keys on `part` of target `index`: the surface tilts against the travel direction,
/// overshoots when the move stops, and settles by `end`.
pub fn slosh_keys(
    context: &mut AnimationContext<'_>,
    index: usize,
    part: &str,
    direction: f64,
    intensity: f64,
) {
    let (start, length) = (context.start(), context.length());
    let tilt = -direction.signum() * intensity;
    let at = |fraction: f64| start + length * fraction;
    context.animate(
        TargetPath::Part(index, part.to_owned()),
        Prop::SkewX,
        vec![
            Key::new(start, 0.0).eased(Easing::Quadratic(Ease::Out)),
            Key::new(at(0.2), tilt).eased(Easing::SMOOTH),
            Key::new(at(0.55), tilt * 0.3).eased(Easing::SMOOTH),
            Key::new(at(0.8), -tilt * 0.9).eased(Easing::SMOOTH),
            Key::new(at(0.92), tilt * 0.35).eased(Easing::SMOOTH),
            Key::new(start + length, 0.0),
        ],
    );
}

/// Path move of one instance with ease-in/out; contents with a `liquid` part slosh.
pub struct Move;

impl Animation for Move {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "to",
                ParamKind::Point,
                None,
                "Scene position for the asset origin.",
            ),
            ParamSpec::new(
                "by",
                ParamKind::Point,
                None,
                "Offset, used when `to` is absent.",
            ),
            ParamSpec::new(
                "lift",
                ParamKind::Number,
                Some(ParamValue::Number(0.0)),
                "Height of an arc over the path.",
            ),
            ParamSpec::new(
                "easing",
                ParamKind::Easing,
                Some("quad-in-out".into()),
                "Progress curve.",
            ),
            ParamSpec::new(
                "slosh",
                ParamKind::Bool,
                Some(true.into()),
                "Slosh a `liquid` part, when present.",
            ),
            ParamSpec::new(
                "intensity",
                ParamKind::Number,
                Some(ParamValue::Number(14.0)),
                "Slosh tilt in degrees.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let from = context.position(0, context.start())?;
        let to = match (context.point("to"), context.point("by")) {
            (Some(to), _) => to,
            (None, Some(by)) => Point::new(from.x + by.x, from.y + by.y),
            (None, None) => return Err(AnimError("needs `to` or `by`".to_owned())),
        };
        let easing = context.easing("easing", Easing::SMOOTH)?;
        let (start, end) = (context.start(), context.end());
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        context.animate(
            TargetPath::Root(0),
            Prop::TranslateX,
            vec![
                Key::new(start, 0.0).eased(easing.clone()),
                Key::new(end, dx),
            ],
        );
        context.animate(
            TargetPath::Root(0),
            Prop::TranslateY,
            vec![Key::new(start, 0.0).eased(easing), Key::new(end, dy)],
        );
        let lift = context.number("lift", 0.0);
        if lift.abs() > f64::EPSILON {
            context.animate(
                TargetPath::Root(0),
                Prop::TranslateY,
                vec![
                    Key::new(start, 0.0).eased(Easing::Quadratic(Ease::Out)),
                    Key::new(f64::midpoint(start, end), -lift).eased(Easing::Quadratic(Ease::In)),
                    Key::new(end, 0.0),
                ],
            );
        }
        let has_liquid = context.target(0)?.asset.info().part(LIQUID_PART).is_some();
        if context.flag("slosh", true) && has_liquid && dx.abs() > 0.5 {
            let intensity = context.number("intensity", 14.0) * (dx.abs() / 60.0).min(1.0);
            slosh_keys(context, 0, LIQUID_PART, dx, intensity);
        }
        Ok(())
    }
}

/// Liquid surface tilts, overshoots and settles, without moving the container.
pub struct Slosh;

impl Animation for Slosh {
    fn requirements(&self, params: &Params) -> Requirements {
        let part = match params.get("part") {
            Some(ParamValue::Text(part)) => part.clone(),
            _ => LIQUID_PART.to_owned(),
        };
        Requirements::exactly(vec![TargetReq::new("container").part(part)])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "part",
                ParamKind::Text,
                Some(LIQUID_PART.into()),
                "Part holding the liquid.",
            ),
            ParamSpec::new(
                "direction",
                ParamKind::Text,
                Some("right".into()),
                "Travel direction the liquid reacts to: left or right.",
            ),
            ParamSpec::new(
                "intensity",
                ParamKind::Number,
                Some(ParamValue::Number(14.0)),
                "Peak tilt in degrees.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let part = context.text("part", LIQUID_PART);
        let direction = match context.text("direction", "right") {
            "right" => 1.0,
            "left" => -1.0,
            other => {
                return Err(AnimError(format!(
                    "direction must be left or right, got `{other}`"
                )));
            }
        };
        let intensity = context.number("intensity", 14.0);
        slosh_keys(context, 0, part, direction, intensity);
        Ok(())
    }
}

/// Opacity ramp; before the step the starting opacity holds, so a fade-in hides its target until then.
pub struct Fade;

impl Animation for Fade {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "to",
                ParamKind::Number,
                Some(ParamValue::Number(1.0)),
                "Final opacity.",
            ),
            ParamSpec::new(
                "from",
                ParamKind::Number,
                None,
                "Starting opacity; defaults to 1 − to.",
            ),
            ParamSpec::new(
                "easing",
                ParamKind::Easing,
                Some("quad-in-out".into()),
                "Opacity curve.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let to = context.number("to", 1.0).clamp(0.0, 1.0);
        let from = context.number("from", 1.0 - to).clamp(0.0, 1.0);
        let easing = context.easing("easing", Easing::SMOOTH)?;
        let (start, end) = (context.start(), context.end());
        for index in 0..context.targets().len() {
            context.animate(
                TargetPath::Root(index),
                Prop::Opacity,
                vec![
                    Key::new(start, from).eased(easing.clone()),
                    Key::new(end, to),
                ],
            );
        }
        Ok(())
    }
}

/// The first target fades out while the second fades in.
pub struct CrossFade;

impl Animation for CrossFade {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("outgoing"), TargetReq::new("incoming")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![ParamSpec::new(
            "easing",
            ParamKind::Easing,
            Some("quad-in-out".into()),
            "Opacity curve.",
        )]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let easing = context.easing("easing", Easing::SMOOTH)?;
        let (start, end) = (context.start(), context.end());
        context.animate(
            TargetPath::Root(0),
            Prop::Opacity,
            vec![
                Key::new(start, 1.0).eased(easing.clone()),
                Key::new(end, 0.0),
            ],
        );
        context.animate(
            TargetPath::Root(1),
            Prop::Opacity,
            vec![Key::new(start, 0.0).eased(easing), Key::new(end, 1.0)],
        );
        Ok(())
    }
}

/// Switches the visible `state-*` group, cross-fading over the step.
pub struct SetState;

impl Animation for SetState {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::at_least(vec![TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![ParamSpec::new(
            "to",
            ParamKind::Text,
            None,
            "State to show.",
        )]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let Some(ParamValue::Text(state)) = context.param("to") else {
            return Err(AnimError("needs `to`".to_owned()));
        };
        let (start, length) = (context.start(), context.length());
        for index in 0..context.targets().len() {
            context.set_state(index, start, state, length)?;
        }
        Ok(())
    }
}
