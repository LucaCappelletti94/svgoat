//! Attached visual cues for scene steps.

use crate::animation::{
    AnimError, Animation, AnimationContext, AnimationKind, Overlay, ParamKind, ParamSpec,
    Requirements, TargetPath, TargetReq,
};
use crate::asset::SvgAsset;
use crate::geom::Point;
use crate::params::Params;
use crate::registry::Registry;
use crate::time::fmt_num;
use crate::timeline::{Key, Prop};
use crate::xml::Element;

/// Registers indicator drawings and animations.
///
/// # Panics
/// Panics if a bundled drawing is invalid.
pub fn register(registry: &mut Registry) {
    for (name, source) in [
        (
            "snowflake",
            include_str!("../../assets/indicators/snowflake.svg"),
        ),
        (
            "heat-lines",
            include_str!("../../assets/indicators/heat-lines.svg"),
        ),
        (
            "motion-lines",
            include_str!("../../assets/indicators/motion-lines.svg"),
        ),
        (
            "rotation-arrow",
            include_str!("../../assets/indicators/rotation-arrow.svg"),
        ),
        ("vapour", include_str!("../../assets/indicators/vapour.svg")),
        (
            "vacuum-arrows",
            include_str!("../../assets/indicators/vacuum-arrows.svg"),
        ),
        ("timer", include_str!("../../assets/indicators/timer.svg")),
        (
            "check-mark",
            include_str!("../../assets/indicators/check-mark.svg"),
        ),
        (
            "hazard-triangle",
            include_str!("../../assets/indicators/hazard-triangle.svg"),
        ),
    ] {
        registry.register_asset(
            name,
            SvgAsset::parse(source).expect("valid bundled indicator"),
        );
    }
    for (name, indicator) in [
        ("cold", Indicator::Cold),
        ("hot", Indicator::Hot),
        ("shaking", Indicator::Shaking),
        ("spinning", Indicator::Spinning),
        ("vacuum", Indicator::Vacuum),
        ("drying", Indicator::Drying),
        ("timer", Indicator::Timer),
        ("done", Indicator::Done),
        ("hazard", Indicator::Hazard),
    ] {
        registry.register_animation(name, indicator);
    }
}

#[derive(Clone, Copy)]
enum Indicator {
    Cold,
    Hot,
    Shaking,
    Spinning,
    Vacuum,
    Drying,
    Timer,
    Done,
    Hazard,
}

impl Indicator {
    fn asset(self) -> &'static str {
        match self {
            Self::Cold => "snowflake",
            Self::Hot => "heat-lines",
            Self::Shaking => "motion-lines",
            Self::Spinning => "rotation-arrow",
            Self::Vacuum => "vacuum-arrows",
            Self::Drying => "vapour",
            Self::Timer => "timer",
            Self::Done => "check-mark",
            Self::Hazard => "hazard-triangle",
        }
    }
}

impl Animation for Indicator {
    fn kind(&self) -> AnimationKind {
        AnimationKind::Indicator
    }

    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        let mut params = vec![
            ParamSpec::new(
                "intensity",
                ParamKind::Number,
                Some(1.0.into()),
                "Strength from zero to eight.",
            ),
            ParamSpec::new(
                "asset",
                ParamKind::Text,
                Some(self.asset().into()),
                "Drawing registry name.",
            ),
            ParamSpec::new(
                "fade",
                ParamKind::Number,
                Some(0.15.into()),
                "Fade duration in seconds; zero shows it from the first to the last instant of its span.",
            ),
            ParamSpec::new(
                "role",
                ParamKind::Text,
                Some("ink/35".into()),
                "Colour role for drawing slots.",
            ),
        ];
        if matches!(self, Self::Timer) {
            params.push(ParamSpec::new(
                "label",
                ParamKind::Text,
                Some("".into()),
                "Clock label with optional placeholders.",
            ));
        }
        params
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let intensity = context.number("intensity", 1.0).clamp(0.0, 8.0);
        let fade = context.number("fade", 0.15).max(0.0);
        let name = context.text("asset", self.asset());
        let asset = context
            .registry()
            .asset(name)
            .ok_or_else(|| AnimError(format!("unknown indicator asset `{name}`")))?;
        let bounds = context.target(0)?.asset.info().view_box;
        let center = bounds.center();
        let role = context.text("role", "ink/35");
        if matches!(self, Self::Timer) {
            return timer(
                context,
                name,
                Point::new(bounds.right() + 22.0, center.y),
                fade,
            );
        }
        let count = match self {
            Self::Cold | Self::Hot | Self::Drying => (1_u32..=24)
                .take_while(|count| f64::from(*count) <= (intensity * 3.0).ceil())
                .count(),
            Self::Shaking => 2,
            Self::Vacuum => 4,
            _ => 1,
        };
        for index in 0..count {
            let fraction = f64::from(u32::try_from(index).expect("bounded indicator count"))
                / f64::from(u32::try_from(count).expect("bounded indicator count"));
            let angle = fraction * core::f64::consts::TAU;
            let position = match self {
                Self::Cold => Point::new(
                    center.x + (bounds.width / 2.0 + 10.0) * angle.cos(),
                    center.y + (bounds.height / 2.0 + 8.0) * angle.sin(),
                ),
                Self::Hot => Point::new(
                    bounds.x
                        + bounds.width
                            * (fraction
                                + 0.5
                                    / f64::from(
                                        u32::try_from(count).expect("bounded indicator count"),
                                    )),
                    bounds.y - 14.0,
                ),
                Self::Drying => {
                    let mouth = context
                        .target(0)?
                        .asset
                        .info()
                        .anchors
                        .get("mouth")
                        .copied()
                        .unwrap_or(Point::new(center.x, bounds.y));
                    Point::new(mouth.x + (fraction - 0.5) * 24.0, mouth.y - 14.0)
                }
                Self::Shaking => Point::new(
                    if index == 0 {
                        bounds.x - 9.0
                    } else {
                        bounds.right() + 9.0
                    },
                    center.y,
                ),
                Self::Vacuum => Point::new(
                    center.x + (bounds.width / 2.0 + 12.0) * angle.cos(),
                    center.y + (bounds.height / 2.0 + 12.0) * angle.sin(),
                ),
                Self::Spinning => context.target(0)?.asset.info().pivot,
                Self::Done => Point::new(bounds.right() + 8.0, bounds.y - 8.0),
                _ => Point::new(bounds.right() + 18.0, center.y),
            };
            let mut overlay = Overlay::asset(name, position).on(0);
            for slot in &asset.info().slots {
                overlay = overlay.slot(slot, role);
            }
            if matches!(self, Self::Spinning) {
                overlay = overlay.scaled(
                    (bounds.width.max(bounds.height) + 18.0) / asset.info().view_box.width.max(1.0),
                );
            }
            let path = context.overlay(overlay);
            context.visible_during(path.clone(), context.start(), context.end(), fade);
            self.animate(context, path, intensity, angle);
        }
        Ok(())
    }
}

impl Indicator {
    fn animate(
        self,
        context: &mut AnimationContext<'_>,
        path: TargetPath,
        intensity: f64,
        angle: f64,
    ) {
        match self {
            Self::Cold => {
                channel(
                    context,
                    &path,
                    Prop::TranslateX,
                    &[
                        (0.0, 0.0),
                        (0.5, 3.0 * angle.cos()),
                        (1.0, -2.0 * angle.cos()),
                    ],
                );
                channel(context, &path, Prop::TranslateY, &[(0.0, 0.0), (1.0, 8.0)]);
                channel(context, &path, Prop::Rotate, &[(0.0, 0.0), (1.0, 45.0)]);
            }
            Self::Hot | Self::Drying => {
                channel(
                    context,
                    &path,
                    Prop::TranslateY,
                    &[(0.0, 0.0), (1.0, -10.0 - intensity * 2.0)],
                );
                let shimmer = if matches!(self, Self::Hot) { 0.45 } else { 0.2 };
                channel(
                    context,
                    &path,
                    Prop::Opacity,
                    &[
                        (0.0, 1.0),
                        (0.25, shimmer),
                        (0.5, 0.9),
                        (0.75, shimmer),
                        (1.0, 0.1),
                    ],
                );
            }
            Self::Shaking => {
                let keys = (0..=24)
                    .map(|index| {
                        Key::new(
                            context.at(f64::from(index) / 24.0),
                            if index % 2 == 0 {
                                -intensity
                            } else {
                                intensity
                            },
                        )
                    })
                    .collect();
                context.animate(path, Prop::TranslateX, keys);
            }
            Self::Spinning => channel(
                context,
                &path,
                Prop::Rotate,
                &[(0.0, 0.0), (1.0, 360.0 * intensity)],
            ),
            Self::Vacuum => {
                channel(
                    context,
                    &path,
                    Prop::Rotate,
                    &[(0.0, angle.to_degrees() + 180.0)],
                );
                for (property, direction) in [
                    (Prop::TranslateX, angle.cos()),
                    (Prop::TranslateY, angle.sin()),
                ] {
                    channel(
                        context,
                        &path,
                        property,
                        &[
                            (0.0, 0.0),
                            (0.3, -6.0 * intensity * direction),
                            (0.5, 0.0),
                            (0.8, -6.0 * intensity * direction),
                            (1.0, 0.0),
                        ],
                    );
                }
            }
            Self::Done | Self::Hazard => {
                for property in [Prop::ScaleX, Prop::ScaleY] {
                    channel(
                        context,
                        &path,
                        property,
                        &[
                            (0.0, 0.2),
                            (0.15, 1.0 + 0.2 * intensity),
                            (0.3, 1.0),
                            (1.0, 1.0),
                        ],
                    );
                }
            }
            Self::Timer => {}
        }
    }
}

fn channel(
    context: &mut AnimationContext<'_>,
    path: &TargetPath,
    property: Prop,
    samples: &[(f64, f64)],
) {
    let keys = samples
        .iter()
        .map(|(fraction, value)| Key::new(context.at(*fraction), *value))
        .collect();
    context.animate(path.clone(), property, keys);
}

fn timer(
    context: &mut AnimationContext<'_>,
    name: &str,
    position: Point,
    fade: f64,
) -> Result<(), AnimError> {
    let asset = context
        .registry()
        .asset(name)
        .ok_or_else(|| AnimError(format!("unknown indicator asset `{name}`")))?;
    let origin = asset.info().origin;
    let hand = asset.info().part("hand");
    let mut clock_drawing = asset.render();
    clock_drawing
        .walk_text_mut(&mut |text| *text = text.replace("{label}", context.text("label", "")));
    let mut hand_drawing = hand.map(|_| clock_drawing.clone());
    if let Some(drawing) = &mut hand_drawing {
        retain_hand(drawing);
        clock_drawing.walk_mut(&mut |element| {
            if element.id() == Some("part-hand") {
                element.set("display", "none");
            }
        });
    }
    let place = |drawing| {
        Element::new("g")
            .with(
                "transform",
                format!(
                    "translate({} {})",
                    fmt_num(position.x - origin.x),
                    fmt_num(position.y - origin.y)
                ),
            )
            .child(drawing)
    };
    let mut face_overlay = Overlay::drawing(place(clock_drawing)).on(0);
    for slot in &asset.info().slots {
        face_overlay = face_overlay.slot(slot, context.text("role", "ink/35"));
    }
    let path = context.overlay(face_overlay);
    context.visible_during(path, context.start(), context.end(), fade);
    if let (Some(drawing), Some(hand)) = (hand_drawing, hand) {
        let pivot = Point::new(
            position.x - origin.x + hand.pivot.x,
            position.y - origin.y + hand.pivot.y,
        );
        let mut overlay = Overlay::drawing(place(drawing)).on(0).pivot(pivot);
        for slot in &asset.info().slots {
            overlay = overlay.slot(slot, context.text("role", "ink/35"));
        }
        let path = context.overlay(overlay);
        context.visible_during(path.clone(), context.start(), context.end(), fade);
        channel(context, &path, Prop::Rotate, &[(0.0, 0.0), (1.0, 360.0)]);
    }
    Ok(())
}

fn retain_hand(element: &mut Element) {
    if element.id() == Some("part-hand") {
        return;
    }
    element.children.retain(|node| match node {
        crate::xml::Node::Element(child) => {
            child.find("part-hand").is_some() || child.name == "defs"
        }
        crate::xml::Node::Text(_) => false,
    });
    for child in element.elements_mut().filter(|child| child.name != "defs") {
        retain_hand(child);
    }
}
