//! Parametric motions for generic objects and their contents.

use crate::animation::{
    AnimError, Animation, AnimationContext, Overlay, ParamKind, ParamSpec, Requirements,
    TargetPath, TargetReq,
};
use crate::geom::{Point, Rect};
use crate::params::{ParamValue, Params};
use crate::registry::Registry;
use crate::time::{Ease, Easing};
use crate::timeline::{Key, Prop};
use crate::xml::Element;

/// Registers the standard process motions.
pub fn register(registry: &mut Registry) {
    for (name, motion) in [
        ("settle", Motion::Settle),
        ("shake", Motion::Shake),
        ("spin", Motion::Spin),
        ("separate", Motion::Separate),
        ("pour", Motion::Pour),
        ("dispense", Motion::Dispense),
        ("fill", Motion::Fill),
        ("drain", Motion::Drain),
        ("fragment", Motion::Fragment),
        ("wither", Motion::Wither),
        ("pulse", Motion::Pulse),
        ("scan", Motion::Scan),
        ("snap", Motion::Snap),
        ("cap-on", Motion::CapOn),
        ("cap-off", Motion::CapOff),
    ] {
        registry.register_animation(name, motion);
    }
}

#[derive(Clone, Copy)]
enum Motion {
    Settle,
    Shake,
    Spin,
    Separate,
    Pour,
    Dispense,
    Fill,
    Drain,
    Fragment,
    Wither,
    Pulse,
    Scan,
    Snap,
    CapOn,
    CapOff,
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
            Self::Separate => TargetReq::new("container").part("liquid"),
            Self::Fragment | Self::Wither => TargetReq::new("subject").part("solid"),
            Self::CapOn | Self::CapOff => TargetReq::new("closure"),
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
            Self::Pour | Self::Dispense => {
                return Requirements::exactly(vec![
                    TargetReq::new("source").anchor("mouth"),
                    TargetReq::new("destination").anchor("mouth"),
                ]);
            }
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
                text_parameter("contents", "liquid", "Optional contents part."),
                number_parameter("frequency", 8.0, "Oscillations per second."),
                number_parameter("amplitude", 3.0, "Peak horizontal displacement."),
            ],
            Self::Spin => vec![
                text_parameter("part", "rotor", "Rotating part."),
                number_parameter("turns", 6.0, "Total revolutions."),
            ],
            Self::Separate => vec![
                text_parameter("pellet", "role:ink/60", "Bottom layer paint token."),
                text_parameter("supernatant", "role:ink/15", "Upper layer paint token."),
            ],
            Self::Pour | Self::Dispense | Self::Fill | Self::Drain => {
                let draining = matches!(self, Self::Drain);
                let mut params = vec![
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
                ];
                if matches!(self, Self::Fill | Self::Drain) {
                    params.push(text_parameter("part", "liquid", "Liquid part."));
                }
                if matches!(self, Self::Dispense) {
                    params.push(number_parameter("drops", 5.0, "Number of falling drops."));
                }
                params
            }
            Self::Snap => vec![text_parameter(
                "corner",
                "bottom-right",
                "Thumbnail destination corner.",
            )],
            Self::Fragment
            | Self::Wither
            | Self::Pulse
            | Self::Scan
            | Self::CapOn
            | Self::CapOff => Vec::new(),
        }
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        match self {
            Self::Settle => {
                let part = context.text("part", "powder");
                let amplitude = finite(context, "amplitude", 4.0)?;
                for (property, multiplier) in [(Prop::TranslateY, 1.0), (Prop::SkewX, 1.5)] {
                    keys(
                        context,
                        TargetPath::Part(0, part.into()),
                        property,
                        &[
                            (0.0, 0.0),
                            (0.15, -amplitude * multiplier),
                            (0.35, amplitude * multiplier * 0.5),
                            (0.55, -amplitude * multiplier * 0.25),
                            (0.75, amplitude * multiplier * 0.1),
                            (1.0, 0.0),
                        ],
                    );
                }
                Ok(())
            }
            Self::Shake => shake(context),
            Self::Spin => spin(context),
            Self::Separate => separate(context),
            Self::Pour | Self::Dispense => transfer(context, matches!(self, Self::Dispense)),
            Self::Fill | Self::Drain => {
                let draining = matches!(self, Self::Drain);
                let from =
                    finite(context, "from", if draining { 1.0 } else { 0.0 })?.clamp(0.0, 1.0);
                let to = finite(context, "to", if draining { 0.0 } else { 1.0 })?.clamp(0.0, 1.0);
                keys(
                    context,
                    TargetPath::Part(0, context.text("part", "liquid").into()),
                    Prop::ScaleY,
                    &[(0.0, from), (1.0, to)],
                );
                Ok(())
            }
            Self::Fragment => fragment(context),
            Self::Wither => wither(context),
            Self::Pulse => pulse(context),
            Self::Scan => scan(context),
            Self::Snap => snap(context),
            Self::CapOn | Self::CapOff => cap(context, matches!(self, Self::CapOn)),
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

fn keys(
    context: &mut AnimationContext<'_>,
    path: TargetPath,
    property: Prop,
    values: &[(f64, f64)],
) {
    let frames = values
        .iter()
        .map(|&(fraction, value)| Key::new(context.at(fraction), value))
        .collect();
    context.animate(path, property, frames);
}

fn window(context: &mut AnimationContext<'_>, path: TargetPath, from: f64, to: f64) {
    let edge = (to - from) * 0.15;
    keys(
        context,
        path,
        Prop::Opacity,
        &[(from, 0.0), (from + edge, 1.0), (to - edge, 1.0), (to, 0.0)],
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
    let samples = |phase: f64, factor: f64| {
        (0..=count)
            .map(|index| {
                let fraction = f64::from(index) / f64::from(count);
                let envelope = (fraction * 10.0).min(1.0) * ((1.0 - fraction) * 10.0).min(1.0);
                Key::new(
                    context.at(fraction),
                    amplitude
                        * factor
                        * envelope
                        * (std::f64::consts::TAU * frequency * context.length() * fraction - phase)
                            .sin(),
                )
            })
            .collect::<Vec<_>>()
    };
    let root_keys = samples(0.0, 1.0);
    let contents_keys = samples(0.7, 0.4);
    context.animate(path, Prop::TranslateX, root_keys);
    let contents = context.text("contents", "liquid");
    if !contents.is_empty() {
        if context.target(0)?.asset.info().part(contents).is_some() {
            context.animate(
                TargetPath::Part(0, contents.into()),
                Prop::TranslateX,
                contents_keys,
            );
            keys(
                context,
                TargetPath::Part(0, contents.into()),
                Prop::Opacity,
                &[(0.0, 1.0), (0.15, 0.65), (0.85, 0.65), (1.0, 1.0)],
            );
        } else {
            context.warn(format!("optional contents part `{contents}` is absent"));
        }
    }
    Ok(())
}

fn spin(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    let part = context.text("part", "rotor");
    let angle = finite(context, "turns", 6.0)? * 360.0;
    context.animate(
        TargetPath::Part(0, part.into()),
        Prop::Rotate,
        vec![
            Key::new(context.start(), 0.0).eased(Easing::Quadratic(Ease::In)),
            Key::new(context.at(0.2), angle * 0.125),
            Key::new(context.at(0.8), angle * 0.875).eased(Easing::Quadratic(Ease::Out)),
            Key::new(context.end(), angle),
        ],
    );
    keys(
        context,
        TargetPath::Part(0, part.into()),
        Prop::Opacity,
        &[(0.0, 1.0), (0.2, 0.45), (0.8, 0.45), (1.0, 1.0)],
    );
    Ok(())
}

fn part_bounds(context: &AnimationContext<'_>, part: &str) -> Result<Rect, AnimError> {
    context
        .target(0)?
        .asset
        .info()
        .part(part)
        .map(|part| part.bounds)
        .ok_or_else(|| AnimError(format!("missing part `{part}`")))
}

fn separate(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    let bounds = part_bounds(context, "liquid")?;
    for (name, default, top, height) in [
        ("pellet", "role:ink/60", 0.8, 0.2),
        ("supernatant", "role:ink/15", 0.0, 0.8),
    ] {
        let layer = Rect::new(
            bounds.x,
            bounds.y + bounds.height * top,
            bounds.width,
            bounds.height * height,
        );
        let mut overlay = Overlay::drawing(rectangle(layer, context.text(name, default))).on(0);
        overlay.slots.clone_from(context.target(0)?.slots);
        let path = context.overlay(overlay);
        keys(context, path, Prop::Opacity, &[(0.0, 0.0), (1.0, 1.0)]);
    }
    keys(
        context,
        TargetPath::Part(0, "liquid".into()),
        Prop::Opacity,
        &[(0.0, 1.0), (1.0, 0.0)],
    );
    Ok(())
}

fn mouth(context: &AnimationContext<'_>, index: usize, rotation: f64) -> Result<Point, AnimError> {
    let target = context.target(index)?;
    let local = target
        .asset
        .info()
        .anchors
        .get("mouth")
        .copied()
        .ok_or_else(|| AnimError("missing mouth anchor".into()))?;
    let placed = target.placement.to_scene(local);
    let mut pose = context.pose_before(&TargetPath::Root(index), context.start());
    pose.rotate += rotation;
    Ok(pose
        .affine(target.placement.to_scene(target.asset.info().pivot))
        .apply(placed))
}

fn transfer(context: &mut AnimationContext<'_>, drops: bool) -> Result<(), AnimError> {
    let source = mouth(context, 0, 0.0)?;
    let destination = mouth(context, 1, 0.0)?;
    let from = finite(context, "from", 0.0)?.clamp(0.0, 1.0);
    let to = finite(context, "to", 1.0)?.clamp(0.0, 1.0);
    if context.target(1)?.asset.info().part("liquid").is_some() {
        keys(
            context,
            TargetPath::Part(1, "liquid".into()),
            Prop::ScaleY,
            &[(0.0, from), (0.2, from), (0.85, to), (1.0, to)],
        );
    } else {
        context.warn("destination has no liquid part");
    }
    if context.target(0)?.asset.info().part("liquid").is_some() {
        keys(
            context,
            TargetPath::Part(0, "liquid".into()),
            Prop::ScaleY,
            &[
                (0.0, 1.0),
                (0.2, 1.0),
                (0.85, (1.0 - (to - from)).clamp(0.0, 1.0)),
                (1.0, (1.0 - (to - from)).clamp(0.0, 1.0)),
            ],
        );
    }
    if drops {
        let count = bounded_count(finite(context, "drops", 5.0)?, 64);
        for index in 0..count {
            let start = 0.15 + 0.5 * f64::from(index) / f64::from(count);
            let finish = start + 0.2;
            let drawing = Element::new("circle")
                .with("cx", source.x.to_string())
                .with("cy", source.y.to_string())
                .with("r", "2.5")
                .with("fill", "role:ink/60");
            let path = context.overlay(Overlay::drawing(drawing));
            let TargetPath::Overlay(index) = path else {
                unreachable!()
            };
            keys(
                context,
                TargetPath::Overlay(index),
                Prop::TranslateX,
                &[(start, 0.0), (finish, destination.x - source.x)],
            );
            keys(
                context,
                TargetPath::Overlay(index),
                Prop::TranslateY,
                &[(start, 0.0), (finish, destination.y - source.y)],
            );
            window(context, TargetPath::Overlay(index), start, finish);
        }
    } else {
        let angle = if destination.x >= source.x {
            55.0
        } else {
            -55.0
        };
        keys(
            context,
            TargetPath::Root(0),
            Prop::Rotate,
            &[(0.0, 0.0), (0.2, angle), (0.8, angle), (1.0, 0.0)],
        );
        let tilted = mouth(context, 0, angle)?;
        let drawing = stroke(
            Element::new("path").with(
                "d",
                format!(
                    "M{} {} Q{} {} {} {}",
                    tilted.x, tilted.y, destination.x, tilted.y, destination.x, destination.y
                ),
            ),
            2.0,
        );
        let path = context.overlay(Overlay::drawing(drawing));
        window(context, path, 0.2, 0.8);
    }
    Ok(())
}

fn fragment(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    let bounds = part_bounds(context, "solid")?;
    keys(
        context,
        TargetPath::Part(0, "solid".into()),
        Prop::Opacity,
        &[(0.0, 1.0), (0.25, 0.0), (1.0, 0.0)],
    );
    let powder = context.target(0)?.asset.info().part("powder");
    if powder.is_some() {
        keys(
            context,
            TargetPath::Part(0, "powder".into()),
            Prop::Opacity,
            &[(0.0, 0.0), (0.4, 0.0), (1.0, 1.0)],
        );
    }
    for index in 0..12 {
        let horizontal = bounds.x + bounds.width * (f64::from(index % 4) + 0.5) / 4.0;
        let vertical = bounds.y + bounds.height * (f64::from(index / 4) + 0.5) / 3.0;
        let radius = bounds.width.min(bounds.height) / 8.0;
        let drawing = Element::new("polygon")
            .with(
                "points",
                format!(
                    "{},{} {},{} {},{}",
                    horizontal - radius,
                    vertical + radius,
                    horizontal,
                    vertical - radius,
                    horizontal + radius,
                    vertical + radius
                ),
            )
            .with("fill", "role:ink/60");
        let path = context.overlay(
            Overlay::drawing(drawing)
                .on(0)
                .pivot(Point::new(horizontal, vertical)),
        );
        let TargetPath::Overlay(overlay) = path else {
            unreachable!()
        };
        for property in [Prop::ScaleX, Prop::ScaleY] {
            keys(
                context,
                TargetPath::Overlay(overlay),
                property,
                &[(0.0, 1.0), (0.2, 1.0), (1.0, 0.15)],
            );
        }
        keys(
            context,
            TargetPath::Overlay(overlay),
            Prop::TranslateY,
            &[(0.0, 0.0), (1.0, bounds.bottom() - vertical)],
        );
        keys(
            context,
            TargetPath::Overlay(overlay),
            Prop::TranslateX,
            &[(0.0, 0.0), (1.0, (horizontal - bounds.center().x) * 0.25)],
        );
        if powder.is_some() {
            window(context, TargetPath::Overlay(overlay), 0.1, 1.0);
        } else {
            keys(
                context,
                TargetPath::Overlay(overlay),
                Prop::Opacity,
                &[(0.0, 0.0), (0.2, 1.0), (1.0, 1.0)],
            );
        }
    }
    Ok(())
}

fn wither(context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
    for property in [Prop::ScaleX, Prop::ScaleY] {
        keys(
            context,
            TargetPath::Part(0, "solid".into()),
            property,
            &[(0.0, 1.0), (1.0, 0.85)],
        );
    }
    if context.target(0)?.asset.info().has_state("dried") {
        context.set_state(0, context.at(0.7), "dried", context.length() * 0.3)?;
    } else {
        keys(
            context,
            TargetPath::Part(0, "solid".into()),
            Prop::Opacity,
            &[(0.0, 1.0), (1.0, 0.45)],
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
        keys(
            context,
            TargetPath::Overlay(index),
            Prop::Opacity,
            &[(0.0, 0.0), (1.0, 0.55)],
        );
        for property in [Prop::ScaleX, Prop::ScaleY] {
            keys(
                context,
                TargetPath::Overlay(index),
                property,
                &[(0.0, 1.0), (1.0, 0.85)],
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
        keys(
            context,
            TargetPath::Root(0),
            property,
            &[(0.0, 1.0), (0.5, 1.08), (1.0, 1.0)],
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
    keys(
        context,
        TargetPath::Overlay(beam),
        Prop::TranslateY,
        &[(0.0, 0.0), (0.65, radius * 2.0), (1.0, radius * 2.0)],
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
    keys(
        context,
        flash,
        Prop::Opacity,
        &[
            (0.0, 0.0),
            (0.38, 0.0),
            (0.42, 0.95),
            (0.5, 0.0),
            (1.0, 0.0),
        ],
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
    let source = context.position(0, context.start())?;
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
    keys(
        context,
        TargetPath::Overlay(thumbnail),
        Prop::TranslateX,
        &[
            (0.5, 0.0),
            (0.9, destination.x - source.x),
            (1.0, destination.x - source.x),
        ],
    );
    keys(
        context,
        TargetPath::Overlay(thumbnail),
        Prop::TranslateY,
        &[
            (0.5, 0.0),
            (0.9, destination.y - source.y),
            (1.0, destination.y - source.y),
        ],
    );
    window(context, TargetPath::Overlay(thumbnail), 0.5, 1.0);
    Ok(())
}

/// Seats closure target 0 on its parent's mouth or lifts it off, turning it unless its asset is a
/// plug. A closure already on its seat when `closing` starts lifted above it.
fn cap(context: &mut AnimationContext<'_>, closing: bool) -> Result<(), AnimError> {
    let info = context.target(0)?.asset.info();
    let lift = info.view_box.height * 1.5;
    let before = context.pose_before(&TargetPath::Root(0), context.start());
    let (from, to) = if !closing {
        (Point::default(), Point::new(0.0, -lift))
    } else if before.translate_x.hypot(before.translate_y) < 1e-6 {
        (Point::new(0.0, -lift), Point::default())
    } else {
        (
            Point::default(),
            Point::new(-before.translate_x, -before.translate_y),
        )
    };
    let (moving, still) = match (info.plug, closing) {
        (true, _) => (0.0, 1.0),
        (false, true) => (0.0, 0.3),
        (false, false) => (0.7, 1.0),
    };
    for (prop, from, to) in [
        (Prop::TranslateX, from.x, to.x),
        (Prop::TranslateY, from.y, to.y),
    ] {
        if (to - from).abs() > 1e-9 {
            keys(
                context,
                TargetPath::Root(0),
                prop,
                &[(moving, from), (still, to)],
            );
        }
    }
    if !info.plug {
        keys(
            context,
            TargetPath::Root(0),
            Prop::Rotate,
            &[
                (0.0, 0.0),
                (0.25, 12.0),
                (0.4, -10.0),
                (0.55, 10.0),
                (0.7, -8.0),
                (1.0, 0.0),
            ],
        );
    }
    Ok(())
}
