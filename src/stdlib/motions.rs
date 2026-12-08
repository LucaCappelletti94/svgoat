//! Motions that move, show, hide and switch whole instances.

use super::timed::{SWAY, required_number};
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
        .register_animation("fade", Fade)
        .register_animation("cross-fade", CrossFade)
        .register_animation("set-state", SetState)
        .register_animation("tween", Tween)
        .register_animation("sway", Sway)
        .register_animation("copy-pose", CopyPose)
        .register_animation("draw-on", DrawOn);
}

/// Path move of one instance with ease-in/out.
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
        context.change(
            TargetPath::Root(0),
            Prop::TranslateX,
            vec![
                Key::new(start, 0.0).eased(easing.clone()),
                Key::new(end, dx),
            ],
        );
        context.change(
            TargetPath::Root(0),
            Prop::TranslateY,
            vec![Key::new(start, 0.0).eased(easing), Key::new(end, dy)],
        );
        let lift = context.number("lift", 0.0);
        if lift.abs() > f64::EPSILON {
            context.change(
                TargetPath::Root(0),
                Prop::TranslateY,
                vec![
                    Key::new(start, 0.0).eased(Easing::Quadratic(Ease::Out)),
                    Key::new(f64::midpoint(start, end), -lift).eased(Easing::Quadratic(Ease::In)),
                    Key::new(end, 0.0),
                ],
            );
        }
        Ok(())
    }
}

/// Opacity ramp stating the opacity of its targets. Before the step an earlier stated opacity
/// holds, else the starting one, so a first fade-in hides its target until then.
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
            context.set(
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
        context.set(
            TargetPath::Root(0),
            Prop::Opacity,
            vec![
                Key::new(start, 1.0).eased(easing.clone()),
                Key::new(end, 0.0),
            ],
        );
        context.set(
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

/// Requirement of one subject, holding the part named by the `part` parameter when there is one.
pub(super) fn subject_with_part(params: &Params) -> Requirements {
    let subject = TargetReq::new("subject");
    Requirements::exactly(vec![match params.get("part") {
        Some(ParamValue::Text(part)) if !part.is_empty() => subject.part(part.clone()),
        _ => subject,
    }])
}

/// The part of the first target the `part` parameter names, the whole of it when empty.
pub(super) fn part_or_root(context: &AnimationContext<'_>) -> TargetPath {
    match context.text("part", "") {
        "" => TargetPath::Root(0),
        part => TargetPath::Part(0, part.to_owned()),
    }
}

/// Turns, scales and moves an instance or one of its parts, relative to its pose before the step.
pub struct Tween;

impl Animation for Tween {
    fn requirements(&self, params: &Params) -> Requirements {
        subject_with_part(params)
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "part",
                ParamKind::Text,
                Some("".into()),
                "Part to move about its `anchor-pivot-NAME`, the whole instance when empty.",
            ),
            ParamSpec::new(
                "rotate",
                ParamKind::Number,
                Some(ParamValue::Number(0.0)),
                "Turn in degrees.",
            ),
            ParamSpec::new(
                "scale",
                ParamKind::Point,
                Some(ParamValue::Pair([1.0, 1.0])),
                "Scale factors along and across a part's `anchor-axis-NAME`, with negative factors flipping.",
            ),
            ParamSpec::new(
                "translate",
                ParamKind::Point,
                Some(ParamValue::Pair([0.0, 0.0])),
                "Offset.",
            ),
            ParamSpec::new(
                "easing",
                ParamKind::Easing,
                Some("quad-in-out".into()),
                "Progress curve.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let easing = context.easing("easing", Easing::SMOOTH)?;
        let path = part_or_root(context);
        let rotate = context.number("rotate", 0.0);
        let scale = context.point("scale").unwrap_or(Point::new(1.0, 1.0));
        let translate = context.point("translate").unwrap_or_default();
        let (start, end) = (context.start(), context.end());
        for (prop, value) in [
            (Prop::Rotate, rotate),
            (Prop::ScaleX, scale.x),
            (Prop::ScaleY, scale.y),
            (Prop::TranslateX, translate.x),
            (Prop::TranslateY, translate.y),
        ] {
            if (value - prop.neutral()).abs() > f64::EPSILON {
                context.change(
                    path.clone(),
                    prop,
                    vec![
                        Key::new(start, prop.neutral()).eased(easing.clone()),
                        Key::new(end, value),
                    ],
                );
            }
        }
        Ok(())
    }
}

/// Leans an instance or one of its parts by `lean` degrees at the middle of the step and back
/// upright at its end.
pub struct Sway;

impl Animation for Sway {
    fn requirements(&self, params: &Params) -> Requirements {
        subject_with_part(params)
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "lean",
                ParamKind::Number,
                None,
                "Degrees the subject leans by at the middle of the step.",
            ),
            ParamSpec::new(
                "part",
                ParamKind::Text,
                Some("".into()),
                "Part that leans about its `anchor-pivot-NAME`, the whole instance when empty.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let lean = required_number(context, "lean")?;
        let path = part_or_root(context);
        let (start, end) = (context.start(), context.end());
        context.change(
            path,
            Prop::Rotate,
            vec![
                Key::new(start, 0.0).eased(SWAY),
                Key::new(f64::midpoint(start, end), lean).eased(SWAY),
                Key::new(end, 0.0),
            ],
        );
        Ok(())
    }
}

/// Gives every part of the copy, first target, the offsets, turn, sizes and skew the same part of
/// the subject has at the start of the step from earlier steps, held through the whole scene. The
/// length of the step plays no part.
pub struct CopyPose;

impl Animation for CopyPose {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("copy"), TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let (copy, subject) = (context.target(0)?, context.target(1)?);
        let time = context.start();
        for part in &subject.asset.info().parts {
            if copy.asset.info().part(&part.name).is_none() {
                return Err(AnimError(format!(
                    "copy `{}` has no part `{}` of its subject `{}`",
                    copy.instance, part.name, subject.instance
                )));
            }
            let pose = context.pose_before(&TargetPath::Part(1, part.name.clone()), time);
            for (prop, held) in [
                (Prop::TranslateX, pose.translate_x),
                (Prop::TranslateY, pose.translate_y),
                (Prop::Rotate, pose.rotate),
                (Prop::ScaleX, pose.scale_x),
                (Prop::ScaleY, pose.scale_y),
                (Prop::SkewX, pose.skew_x),
            ] {
                if (held - prop.neutral()).abs() > f64::EPSILON {
                    context.change(
                        TargetPath::Part(0, part.name.clone()),
                        prop,
                        vec![Key::new(time, held)],
                    );
                }
            }
        }
        Ok(())
    }
}

/// Draws a part's strokes from their start, hidden before the step.
pub struct DrawOn;

impl Animation for DrawOn {
    fn requirements(&self, params: &Params) -> Requirements {
        subject_with_part(params)
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new("part", ParamKind::Text, None, "Part whose strokes appear."),
            ParamSpec::new(
                "easing",
                ParamKind::Easing,
                Some("linear".into()),
                "Drawing pace.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let part = match context.text("part", "") {
            "" => return Err(AnimError("needs `part`".to_owned())),
            part => part.to_owned(),
        };
        let easing = context.easing("easing", Easing::Linear)?;
        let (start, end) = (context.start(), context.end());
        context.set(
            TargetPath::Part(0, part),
            Prop::Draw,
            vec![Key::new(start, 0.0).eased(easing), Key::new(end, 1.0)],
        );
        Ok(())
    }
}
