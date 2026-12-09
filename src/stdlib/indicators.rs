//! Attached visual cues for scene steps.

use crate::animation::{
    AnimError, Animation, AnimationContext, AnimationKind, Overlay, ParamKind, ParamSpec,
    Requirements, Showing, TargetPath, TargetReq,
};
use crate::asset::SvgAsset;
use crate::geom::{Point, Rect};
use crate::params::Params;
use crate::registry::Registry;
use crate::time::{Easing, fmt_num};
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
        if matches!(self, Self::Cold) {
            return cold(context, name, &asset.info().slots, intensity, fade);
        }
        let count = match self {
            Self::Hot | Self::Drying => (1_u32..=24)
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
                context.change(path, Prop::TranslateX, keys);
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
            Self::Cold | Self::Timer => {}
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
    context.change(path.clone(), property, keys);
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

/// Seconds between two lives of the same flake.
const FLURRY_PERIOD: f64 = 4.8;
const SWAY: Easing = Easing::CubicBezier(0.37, 0.0, 0.63, 1.0);
const ARRIVE: Easing = Easing::CubicBezier(0.22, 1.0, 0.36, 1.0);
const GLIDE: Easing = Easing::CubicBezier(0.65, 0.0, 0.35, 1.0);

#[derive(Clone, Copy)]
enum Edge {
    Left,
    Centre,
    Right,
}

impl Edge {
    fn x(self, bounds: Rect) -> f64 {
        match self {
            Self::Left => bounds.x,
            Self::Centre => bounds.center().x,
            Self::Right => bounds.right(),
        }
    }
}

/// One snowflake's life, in frame units from its edge and the target's top.
struct Flake {
    edge: Edge,
    start: f64,
    radius: f64,
    turn: f64,
    across: &'static [(f64, f64)],
    down: &'static [(f64, f64)],
}

const FLAKES: [Flake; 6] = [
    Flake {
        edge: Edge::Left,
        start: 0.0,
        radius: 13.0,
        turn: -80.0,
        across: &[
            (0.0, 38.0),
            (0.6, 20.0),
            (1.3, -16.0),
            (1.9, -28.0),
            (2.6, -18.0),
            (3.4, -30.0),
        ],
        down: &[
            (0.0, -16.0),
            (0.7, -38.0),
            (1.9, 10.0),
            (2.7, 50.0),
            (3.4, 86.0),
        ],
    },
    Flake {
        edge: Edge::Centre,
        start: 0.7,
        radius: 17.0,
        turn: 45.0,
        across: &[(0.0, 12.0), (0.8, -8.0), (1.6, 10.0), (2.6, 0.0)],
        down: &[(0.0, -68.0), (0.9, -46.0), (1.7, -32.0), (2.6, -22.0)],
    },
    Flake {
        edge: Edge::Right,
        start: 0.9,
        radius: 13.0,
        turn: -60.0,
        across: &[(0.0, 18.0), (0.7, 28.0), (1.5, 16.0), (2.4, 26.0)],
        down: &[(0.0, 2.0), (0.9, 36.0), (1.5, 60.0), (2.4, 96.0)],
    },
    Flake {
        edge: Edge::Right,
        start: 2.2,
        radius: 13.0,
        turn: 70.0,
        across: &[
            (0.0, -24.0),
            (0.6, -6.0),
            (1.2, 20.0),
            (1.7, 30.0),
            (2.4, 18.0),
            (3.1, 28.0),
        ],
        down: &[
            (0.0, -14.0),
            (0.6, -34.0),
            (1.7, 14.0),
            (2.5, 56.0),
            (3.1, 90.0),
        ],
    },
    Flake {
        edge: Edge::Left,
        start: 2.9,
        radius: 13.0,
        turn: 90.0,
        across: &[(0.0, -20.0), (0.9, -32.0), (1.9, -20.0), (2.8, -30.0)],
        down: &[(0.0, 10.0), (0.7, 32.0), (1.8, 70.0), (2.8, 102.0)],
    },
    Flake {
        edge: Edge::Centre,
        start: 3.5,
        radius: 15.0,
        turn: -50.0,
        across: &[(0.0, -2.0), (0.8, 14.0), (1.7, -2.0), (2.5, 8.0)],
        down: &[(0.0, -72.0), (0.9, -54.0), (1.8, -36.0), (2.5, -24.0)],
    },
];

/// Fixed flakes of the static poster frame, as edge, offset and radius in frame units.
const STILL_FLAKES: [(Edge, f64, f64, f64); 3] = [
    (Edge::Left, -12.0, -28.0, 15.0),
    (Edge::Centre, 8.0, -42.0, 17.0),
    (Edge::Right, 20.0, 42.0, 13.0),
];

/// Snowflakes that drift down around the target in a steady loop, already falling at the step start.
fn cold(
    context: &mut AnimationContext<'_>,
    name: &str,
    slots: &[String],
    intensity: f64,
    fade: f64,
) -> Result<(), AnimError> {
    let target = context.target(0)?;
    let bounds = target.asset.info().view_box;
    let frame_scale =
        target.placement.scale * context.placed_in(0, context.start())?.length_scale();
    let role = context.text("role", "ink/35");
    let flake = |at: Point, radius: f64| {
        let mut overlay = Overlay::asset(name, at)
            .on(0)
            .scaled(radius / 15.0 / frame_scale);
        for slot in slots {
            overlay = overlay.slot(slot, role);
        }
        overlay
    };
    let count = (intensity * 3.0).ceil().min(6.0);
    let (start, end) = (context.start(), context.end());
    for (index, &(edge, x, y, radius)) in STILL_FLAKES.iter().enumerate() {
        if count <= f64::from(u8::try_from(index).expect("three fixed flakes")) {
            break;
        }
        let at = Point::new(edge.x(bounds) + x / frame_scale, bounds.y + y / frame_scale);
        let path = context.overlay(flake(at, radius).showing(Showing::Poster));
        context.visible_during(path, start, end, fade);
    }
    for (index, life) in FLAKES.iter().enumerate() {
        if count <= f64::from(u8::try_from(index).expect("six flakes")) {
            break;
        }
        let path = context.overlay(
            flake(Point::new(life.edge.x(bounds), bounds.y), life.radius)
                .showing(Showing::Animation),
        );
        context.visible_during(path.clone(), start, end, fade);
        let length = life.down.last().map_or(0.0, |(time, _)| *time);
        let mut births = Vec::new();
        let mut birth = start + life.start - FLURRY_PERIOD;
        while birth < end {
            births.push(birth);
            birth += FLURRY_PERIOD;
        }
        let across: Vec<(f64, f64, Easing)> = life
            .across
            .iter()
            .map(|&(time, x)| (time, x / frame_scale, SWAY))
            .collect();
        let falling =
            |pairs: &[(f64, f64)], value: &dyn Fn(f64, f64) -> f64| -> Vec<(f64, f64, Easing)> {
                pairs
                    .iter()
                    .enumerate()
                    .map(|(key, &(time, y))| {
                        let rising = pairs.get(key + 1).is_some_and(|next| next.1 < y);
                        (time, value(time, y), if rising { ARRIVE } else { SWAY })
                    })
                    .collect()
            };
        let down = falling(life.down, &|_, y| y / frame_scale);
        let turn = falling(life.down, &|time, _| life.turn * time / length);
        let bloom = [
            (0.0, 0.0, ARRIVE),
            (0.5, 1.0, Easing::Linear),
            (length - 1.0, 1.0, GLIDE),
            (length, 0.0, Easing::Linear),
        ];
        for (prop, samples) in [
            (Prop::TranslateX, across.as_slice()),
            (Prop::TranslateY, down.as_slice()),
            (Prop::Rotate, turn.as_slice()),
            (Prop::ScaleX, bloom.as_slice()),
            (Prop::ScaleY, bloom.as_slice()),
        ] {
            let keys = births
                .iter()
                .flat_map(|birth| {
                    let last = samples.len() - 1;
                    samples
                        .iter()
                        .enumerate()
                        .map(move |(key, (time, value, easing))| {
                            Key::new(birth + time, *value).eased(if key == last {
                                Easing::Steps(1)
                            } else {
                                easing.clone()
                            })
                        })
                })
                .collect();
            context.change(path.clone(), prop, keys);
        }
    }
    Ok(())
}
