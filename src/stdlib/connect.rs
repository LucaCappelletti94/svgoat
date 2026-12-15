//! A curve joining instances that follows them as they move.

use crate::animation::{
    AnimError, Animation, AnimationContext, AnimationKind, Overlay, ParamKind, ParamSpec,
    Requirements, TargetPoint, TargetReq,
};
use crate::connector::{Taper, Width};
use crate::params::{ParamValue, Params};
use crate::registry::Registry;
use crate::time::Easing;
use crate::timeline::{Key, Prop};

const DRAW_EASING: Easing = Easing::CubicBezier(0.2, 0.0, 0.0, 1.0);
const FADE_EASING: Easing = Easing::CubicBezier(0.3, 0.0, 1.0, 1.0);

/// Registers the `connect` indicator.
pub fn register(registry: &mut Registry) {
    registry.register_animation("connect", Connect);
}

struct Connect;

/// Numbers `N` of the `anchor-N` parameters of `params`, from 1 for the first target.
fn anchored(params: &Params) -> impl Iterator<Item = usize> + '_ {
    params.0.keys().filter_map(|name| {
        name.strip_prefix("anchor-")?
            .parse::<usize>()
            .ok()
            .filter(|&number| number > 0)
    })
}

impl Animation for Connect {
    fn kind(&self) -> AnimationKind {
        AnimationKind::Indicator
    }

    fn requirements(&self, params: &Params) -> Requirements {
        let last = anchored(params).max().unwrap_or(0).max(1);
        let mut targets: Vec<TargetReq> = (1..=last)
            .map(|number| {
                let requirement = TargetReq::new(if number == 1 { "start" } else { "point" });
                match params.get(&format!("anchor-{number}")) {
                    Some(ParamValue::Text(anchor)) if !anchor.is_empty() => {
                        requirement.anchor(anchor)
                    }
                    _ => requirement,
                }
            })
            .collect();
        targets.push(TargetReq::new("point"));
        let optional = targets.len() - 2;
        Requirements::at_least(targets).optional(optional)
    }

    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::new(
                "anchor-N",
                ParamKind::Text,
                None,
                "Anchor of target N, counted from 1, its origin when absent.",
            ),
            ParamSpec::new(
                "offset-N",
                ParamKind::Point,
                None,
                "Shift of the point on target N in scene units.",
            ),
            ParamSpec::new(
                "bundling",
                ParamKind::Number,
                Some(0.85.into()),
                "Holten's β, from 0 for a straight line to 1 for a curve following its points.",
            ),
            ParamSpec::new(
                "width",
                ParamKind::Number,
                Some(2.0.into()),
                "Stroke width in scene units.",
            ),
            ParamSpec::new(
                "start-width",
                ParamKind::Number,
                None,
                "Width at the start of a filled outline tapering to `end-width`, `width` when only that one is set.",
            ),
            ParamSpec::new(
                "end-width",
                ParamKind::Number,
                None,
                "Width at the end of a filled outline tapering from `start-width`, `width` when only that one is set.",
            ),
            ParamSpec::new(
                "dash",
                ParamKind::Number,
                None,
                "Length of each dash of a dashed stroke, `gap` when only that one is set.",
            ),
            ParamSpec::new(
                "gap",
                ParamKind::Number,
                None,
                "Length of each gap of a dashed stroke, `dash` when only that one is set.",
            ),
            ParamSpec::new(
                "role",
                ParamKind::Text,
                Some("ink/35".into()),
                "Colour role.",
            ),
            ParamSpec::new(
                "draw",
                ParamKind::Number,
                Some(0.4.into()),
                "Seconds it takes to draw on from its start, zero to show it whole at once.",
            ),
            ParamSpec::new(
                "draw-easing",
                ParamKind::Easing,
                Some("bezier(0.2,0,0,1)".into()),
                "Pace of drawing on.",
            ),
            ParamSpec::new(
                "fade",
                ParamKind::Number,
                Some(0.2.into()),
                "Seconds it fades out over at the end of the step, zero to show it to the step's last instant.",
            ),
            ParamSpec::new(
                "fade-easing",
                ParamKind::Easing,
                Some("bezier(0.3,0,1,1)".into()),
                "Pace of fading out.",
            ),
            ParamSpec::new(
                "under",
                ParamKind::Text,
                None,
                "Free instance it is drawn directly beneath, over every instance when absent.",
            ),
        ]
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let points = (0..context.targets().len())
            .map(|target| {
                let number = target + 1;
                TargetPoint {
                    target,
                    anchor: match context.text(&format!("anchor-{number}"), "") {
                        "" => None,
                        anchor => Some(anchor.to_owned()),
                    },
                    offset: context
                        .point(&format!("offset-{number}"))
                        .unwrap_or_default(),
                }
            })
            .collect();
        let bundling = context.number("bundling", 0.85).clamp(0.0, 1.0);
        let stroke = libm::fmaximum_num(context.number("width", 2.0), 0.0);
        let tapered = [context.param("start-width"), context.param("end-width")]
            .iter()
            .any(Option::is_some);
        let mut length = |name: &str| {
            context
                .param(name)
                .is_some()
                .then(|| libm::fmaximum_num(context.number(name, 0.0), 0.0))
        };
        let (dash, gap) = (length("dash"), length("gap"));
        let width = match (tapered, dash.or(gap)) {
            (true, Some(_)) => {
                return Err(AnimError(
                    "a dashed connector takes no `start-width` or `end-width`".to_owned(),
                ));
            }
            (true, None) => Width::Taper(Taper {
                start: libm::fmaximum_num(context.number("start-width", stroke), 0.0),
                end: libm::fmaximum_num(context.number("end-width", stroke), 0.0),
            }),
            (false, Some(either)) => Width::Dashed {
                width: stroke,
                dash: dash.unwrap_or(either),
                gap: gap.unwrap_or(either),
            },
            (false, None) => Width::Stroke(stroke),
        };
        let draw = libm::fmaximum_num(context.number("draw", 0.4), 0.0);
        let draw_easing = context.easing("draw-easing", DRAW_EASING)?;
        let fade = libm::fmaximum_num(context.number("fade", 0.2), 0.0);
        let fade_easing = context.easing("fade-easing", FADE_EASING)?;
        let mut overlay =
            Overlay::connector(points, bundling, width, context.text("role", "ink/35"));
        let under = context.text("under", "");
        if !under.is_empty() {
            overlay = overlay.under(under);
        }
        let path = context.overlay(overlay);
        let (start, end) = (context.start(), context.end());
        let shown = libm::fminimum_num(fade, end - start);
        let mut opacity = Vec::with_capacity(4);
        if start > 1e-3 {
            opacity.push(Key::new(start - 1e-3, 0.0).eased(Easing::Steps(1)));
        }
        opacity.push(Key::new(start, 1.0).eased(Easing::Steps(1)));
        if shown > 0.0 {
            opacity.push(Key::new(end - shown, 1.0).eased(fade_easing));
            opacity.push(Key::new(end, 0.0));
        } else {
            opacity.push(Key::new(end, 1.0).eased(Easing::Steps(1)));
            opacity.push(Key::new(end + 1e-3, 0.0));
        }
        context.set(path.clone(), Prop::Opacity, opacity);
        let drawn = libm::fminimum_num(draw, end - start);
        if drawn > 0.0 {
            context.set(
                path,
                Prop::Draw,
                vec![
                    Key::new(start, 0.0).eased(draw_easing),
                    Key::new(start + drawn, 1.0),
                ],
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_require_their_targets_and_two_points_stay_enough() {
        let mut params = Params::default();
        params
            .0
            .insert("anchor-3".into(), ParamValue::Text("east".into()));
        let requirements = Connect.requirements(&params);
        assert_eq!(requirements.required(), 2);
        assert_eq!(
            requirements
                .for_target(2)
                .map(|target| target.anchors.clone()),
            Some(vec!["east".to_owned()])
        );
        assert!(
            requirements
                .for_target(7)
                .is_some_and(|target| target.anchors.is_empty())
        );
    }
}
