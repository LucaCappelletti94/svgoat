//! The [`Animation`] trait and the context it writes keyframes through.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::asset::Asset;
use crate::connector::{Dashes, Width};
use crate::geom::{Affine, Point, ViewBox};
use crate::liquid::Liquid;
use crate::params::{ParamValue, Params, Values};
use crate::registry::Registry;
use crate::time::{Ease, Easing, Spring};
use crate::timeline::{Basis, Channel, Key, Pose, Prop};
use crate::xml::Element;

/// Whether an animation moves things or overlays a cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnimationKind {
    /// Changes the targets.
    Motion,
    /// Adds an overlay drawing that states what is happening.
    Indicator,
}

/// The type of a declared parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ParamKind {
    /// A number, possibly bound to a value.
    Number,
    /// A flag.
    Bool,
    /// A string.
    Text,
    /// A place in the units the first target is placed in, as `[x, y]` or as an
    /// [`AnchorPoint`](crate::params::AnchorPoint).
    Place,
    /// A shift of the first target from where its origin stands as the step starts, as `[x, y]` in
    /// the units it is placed in or as the [`AnchorPoint`](crate::params::AnchorPoint) it brings
    /// the origin to. A shift of a part is only an `[x, y]`.
    Offset,
    /// Two numbers that are neither, as `[x, y]`.
    Pair,
    /// An easing name such as `quad-in-out` or `steps-4`.
    Easing,
}

/// A declared parameter, listed in the manifest.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamSpec {
    /// Name used in scene steps.
    pub name: &'static str,
    /// Expected type.
    pub kind: ParamKind,
    /// Value used when the step omits it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<ParamValue>,
    /// One-line description.
    pub doc: &'static str,
}

impl ParamSpec {
    /// Declares a parameter.
    #[must_use]
    pub fn new(
        name: &'static str,
        kind: ParamKind,
        default: Option<ParamValue>,
        doc: &'static str,
    ) -> Self {
        Self {
            name,
            kind,
            default,
            doc,
        }
    }
}

/// Parts, anchors and states one target must have.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct TargetReq {
    /// Role of the target in the animation, such as `container` or `source`.
    pub role: &'static str,
    /// Required part names.
    pub parts: Vec<String>,
    /// Required anchor names.
    pub anchors: Vec<String>,
    /// Required state names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<String>,
}

impl TargetReq {
    /// A target of which nothing is required.
    #[must_use]
    pub fn new(role: &'static str) -> Self {
        Self {
            role,
            parts: Vec::new(),
            anchors: Vec::new(),
            states: Vec::new(),
        }
    }

    /// Adds a required part.
    #[must_use]
    pub fn part(mut self, name: impl Into<String>) -> Self {
        self.parts.push(name.into());
        self
    }

    /// Adds a required anchor.
    #[must_use]
    pub fn anchor(mut self, name: impl Into<String>) -> Self {
        self.anchors.push(name.into());
        self
    }

    /// Adds a required state.
    #[must_use]
    pub fn state(mut self, name: impl Into<String>) -> Self {
        self.states.push(name.into());
        self
    }
}

/// What an animation needs from its targets.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Requirements {
    /// One entry per target position.
    pub targets: Vec<TargetReq>,
    /// Whether the last entry repeats for any number of further targets.
    pub variadic: bool,
    /// How many trailing entries a step may leave out.
    #[serde(skip_serializing_if = "is_zero")]
    pub optional: usize,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes skipped fields by reference"
)]
fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl Requirements {
    /// Exactly these targets.
    #[must_use]
    pub fn exactly(targets: Vec<TargetReq>) -> Self {
        Self {
            targets,
            variadic: false,
            optional: 0,
        }
    }

    /// These targets, the last repeating.
    #[must_use]
    pub fn at_least(targets: Vec<TargetReq>) -> Self {
        Self {
            targets,
            variadic: true,
            optional: 0,
        }
    }

    /// Lets a step leave out the last `count` targets.
    #[must_use]
    pub fn optional(mut self, count: usize) -> Self {
        self.optional = count;
        self
    }

    /// Number of targets a step must pass.
    #[must_use]
    pub fn required(&self) -> usize {
        self.targets.len().saturating_sub(self.optional)
    }

    /// Requirement for target `index`, `None` when the step passes too many targets.
    #[must_use]
    pub fn for_target(&self, index: usize) -> Option<&TargetReq> {
        self.targets.get(index).or_else(|| {
            if self.variadic {
                self.targets.last()
            } else {
                None
            }
        })
    }
}

/// An animation could not be applied.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct AnimError(pub String);

/// Generates keyframes for its targets over a step's time span.
pub trait Animation: Send + Sync {
    /// Motion or indicator.
    fn kind(&self) -> AnimationKind {
        AnimationKind::Motion
    }

    /// Whether it reads a code, so what it draws crosses readable marks by design while it plays.
    fn reads(&self) -> bool {
        false
    }

    /// Parts, anchors and states needed, which may depend on the step's parameters.
    fn requirements(&self, params: &Params) -> Requirements;

    /// Declared parameters.
    fn params(&self) -> Vec<ParamSpec>;

    /// Writes channels, state changes and overlays for one step.
    ///
    /// # Errors
    /// [`AnimError`] when parameters are unusable.
    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError>;
}

/// Where an instance sits in the scene: its asset origin at `at`, scaled by `scale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Position of the asset origin in the units the instance is placed in, the scene's for a
    /// free instance and those of what carries it for an attached or contained one.
    pub at: Point,
    /// Uniform scale.
    pub scale: f64,
    /// Asset origin in asset units.
    pub origin: Point,
}

impl Placement {
    /// Asset units to scene units.
    #[must_use]
    pub fn affine(&self) -> Affine {
        Affine::translate(self.at.x, self.at.y)
            .then(&Affine::scale(self.scale, self.scale))
            .then(&Affine::translate(-self.origin.x, -self.origin.y))
    }

    /// Maps an asset point to the scene, before any animation.
    #[must_use]
    pub fn to_scene(&self, local: Point) -> Point {
        self.affine().apply(local)
    }
}

/// An instance an animation acts on.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    /// Instance id in the scene.
    pub instance: &'a str,
    /// Registry name of the asset.
    pub asset_name: &'a str,
    /// The asset at the size the instance's `fit` gives it.
    pub asset: &'a dyn Asset,
    /// Static placement.
    pub placement: Placement,
    /// Colour slot bindings of the instance.
    pub slots: &'a BTreeMap<String, String>,
    /// How the liquid of the instance moves, absent when it moves as [`Liquid::default`] does.
    pub liquid: Option<&'a Liquid>,
}

/// What an overlay draws.
#[derive(Debug, Clone, PartialEq)]
pub enum OverlaySource {
    /// A registry asset, in its default or given state.
    Asset {
        /// Registry name.
        name: String,
        /// State to show.
        state: Option<String>,
    },
    /// A computed drawing in the parent's units, colours as `role:` tokens.
    Drawing(Element),
    /// A curve through points of the step's targets, following them wherever they move.
    Connector {
        /// Points it starts at, bends towards and ends at, in order.
        points: Vec<TargetPoint>,
        /// Holten's β, from 0 for a straight line to 1 for a curve following its control polygon.
        bundling: f64,
        /// How wide it is drawn.
        width: Width,
        /// Dashes it is cut into from its start, `None` for an unbroken connector.
        dashes: Option<Dashes>,
        /// Role of its paint, such as `ink/40`.
        role: String,
    },
}

/// A point of a step's target.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetPoint {
    /// Index of the target.
    pub target: usize,
    /// Anchor of the target, its origin when absent.
    pub anchor: Option<String>,
    /// Shift in scene units.
    pub offset: Point,
}

/// Which renderings draw an overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Showing {
    /// The animation and the static poster frame.
    #[default]
    Both,
    /// The animation only, hidden in the static poster frame.
    Animation,
    /// The static poster frame only.
    Poster,
}

/// A drawing an animation adds next to or on its targets.
#[derive(Debug, Clone, PartialEq)]
pub struct Overlay {
    /// What to draw.
    pub source: OverlaySource,
    /// Target index whose motion it follows, `None` for scene level.
    pub parent: Option<usize>,
    /// Position in the parent's asset units, or scene units at scene level. Assets land by their origin.
    pub at: Point,
    /// Uniform scale relative to the parent.
    pub scale: f64,
    /// Slot bindings for asset overlays.
    pub slots: BTreeMap<String, String>,
    /// Pivot for the overlay's own animation, in the parent's units; defaults to `at`.
    pub pivot: Option<Point>,
    /// Draw under the parent's drawing instead of over it.
    pub behind: bool,
    /// Instance a scene-level overlay is drawn directly beneath as its step starts, over every
    /// instance the camera moves when absent or fixed to the frame. Beneath one that rides on or
    /// lies inside another is beneath the free instance that carries it.
    pub under: Option<String>,
    /// Renderings that draw it.
    pub showing: Showing,
}

impl Overlay {
    /// An overlay of a registry asset.
    #[must_use]
    pub fn asset(name: impl Into<String>, at: Point) -> Self {
        Self::new(
            OverlaySource::Asset {
                name: name.into(),
                state: None,
            },
            at,
        )
    }

    /// An overlay of a computed drawing.
    #[must_use]
    pub fn drawing(element: Element) -> Self {
        Self::new(OverlaySource::Drawing(element), Point::default())
    }

    fn new(source: OverlaySource, at: Point) -> Self {
        Self {
            source,
            parent: None,
            at,
            scale: 1.0,
            slots: BTreeMap::new(),
            pivot: None,
            behind: false,
            under: None,
            showing: Showing::Both,
        }
    }

    /// An overlay of a connector.
    #[must_use]
    pub fn connector(
        points: Vec<TargetPoint>,
        bundling: f64,
        width: Width,
        dashes: Option<Dashes>,
        role: impl Into<String>,
    ) -> Self {
        Self::new(
            OverlaySource::Connector {
                points,
                bundling,
                width,
                dashes,
                role: role.into(),
            },
            Point::default(),
        )
    }

    /// Follows target `index`, positioned in its asset units.
    #[must_use]
    pub fn on(mut self, index: usize) -> Self {
        self.parent = Some(index);
        self
    }

    /// Sets the scale.
    #[must_use]
    pub fn scaled(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }

    /// Shows an asset overlay in `state`.
    #[must_use]
    pub fn in_state(mut self, state: impl Into<String>) -> Self {
        if let OverlaySource::Asset { state: slot, .. } = &mut self.source {
            *slot = Some(state.into());
        }
        self
    }

    /// Binds a colour slot to a role token.
    #[must_use]
    pub fn slot(mut self, slot: impl Into<String>, role: impl Into<String>) -> Self {
        self.slots.insert(slot.into(), role.into());
        self
    }

    /// Sets the pivot for the overlay's own animation.
    #[must_use]
    pub fn pivot(mut self, pivot: Point) -> Self {
        self.pivot = Some(pivot);
        self
    }

    /// Draws below the parent.
    #[must_use]
    pub fn behind(mut self) -> Self {
        self.behind = true;
        self
    }

    /// Draws a scene-level overlay directly beneath `instance`, or beneath what carries that.
    #[must_use]
    pub fn under(mut self, instance: impl Into<String>) -> Self {
        self.under = Some(instance.into());
        self
    }

    /// Sets the renderings that draw it.
    #[must_use]
    pub fn showing(mut self, showing: Showing) -> Self {
        self.showing = showing;
        self
    }
}

/// An element an animation drives.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum TargetPath {
    /// The whole instance, in scene units.
    Root(usize),
    /// A part of the instance, in asset units.
    Part(usize, String),
    /// An overlay added in this step.
    Overlay(usize),
}

/// A switch of the visible state group.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StateChange {
    pub(crate) target: usize,
    pub(crate) time: f64,
    pub(crate) state: String,
    pub(crate) fade: f64,
}

/// Everything one step produced.
#[derive(Debug, Default)]
pub(crate) struct StepOutput {
    pub(crate) channels: Vec<(TargetPath, Channel)>,
    /// Turns in degrees about the upright axis through each path's pivot, out of the drawing.
    pub(crate) whirls: Vec<(TargetPath, Channel)>,
    pub(crate) states: Vec<StateChange>,
    pub(crate) overlays: Vec<Overlay>,
    pub(crate) warnings: Vec<String>,
    pub(crate) notes: Vec<String>,
}

/// Inputs and output sink of one step.
pub struct AnimationContext<'a> {
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) view_box: ViewBox,
    pub(crate) targets: &'a [Target<'a>],
    pub(crate) params: &'a Params,
    pub(crate) values: &'a Values,
    pub(crate) registry: &'a Registry,
    pub(crate) earlier: &'a dyn Fn(&TargetPath, f64) -> Pose,
    pub(crate) liquid: &'a dyn Fn(usize, f64) -> Option<f64>,
    pub(crate) placed_in: &'a dyn Fn(usize, f64) -> Affine,
    pub(crate) out: StepOutput,
}

impl<'a> AnimationContext<'a> {
    /// Step start in seconds.
    #[must_use]
    pub fn start(&self) -> f64 {
        self.start
    }

    /// The scene's visible area.
    #[must_use]
    pub fn view_box(&self) -> ViewBox {
        self.view_box
    }

    /// Step end in seconds.
    #[must_use]
    pub fn end(&self) -> f64 {
        self.end
    }

    /// Step length in seconds.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.end - self.start
    }

    /// Time at `fraction` of the step.
    #[must_use]
    pub fn at(&self, fraction: f64) -> f64 {
        self.start + self.length() * fraction
    }

    /// Keys at fractions of the step.
    pub(crate) fn keys_at(&self, values: &[(f64, f64)]) -> Vec<Key> {
        values
            .iter()
            .map(|&(fraction, value)| Key::new(self.at(fraction), value))
            .collect()
    }

    /// The step's targets.
    #[must_use]
    pub fn targets(&self) -> &'a [Target<'a>] {
        self.targets
    }

    /// Target `index`; the compositor checked the count against [`Animation::requirements`].
    ///
    /// # Errors
    /// [`AnimError`] when the step has fewer targets.
    pub fn target(&self, index: usize) -> Result<Target<'a>, AnimError> {
        self.targets
            .get(index)
            .copied()
            .ok_or_else(|| AnimError(format!("missing target #{index}")))
    }

    /// The registry, for looking up overlay assets.
    #[must_use]
    pub fn registry(&self) -> &'a Registry {
        self.registry
    }

    /// Raw parameter.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&'a ParamValue> {
        self.params.get(name)
    }

    /// Numeric parameter; a bound one is read from the scene's values.
    ///
    /// A missing value yields `default` and a warning.
    pub fn number(&mut self, name: &str, default: f64) -> f64 {
        match self.params.get(name) {
            Some(ParamValue::Number(number)) => *number,
            Some(ParamValue::Bind(binding)) => {
                let Some(crate::params::Value::Number(raw)) = self.values.get(&binding.value)
                else {
                    self.out.warnings.push(format!(
                        "parameter `{name}` is bound to `{}`, which has no numeric value",
                        binding.value
                    ));
                    return default;
                };
                match (binding.from, binding.to) {
                    (Some([a, b]), Some([c, d])) if (b - a).abs() > f64::EPSILON => {
                        c + (d - c) * ((raw - a) / (b - a)).clamp(0.0, 1.0)
                    }
                    _ => *raw,
                }
            }
            _ => default,
        }
    }

    /// Text parameter.
    #[must_use]
    pub fn text(&self, name: &str, default: &'a str) -> &'a str {
        match self.params.get(name) {
            Some(ParamValue::Text(text)) => text,
            _ => default,
        }
    }

    /// Flag parameter.
    #[must_use]
    pub fn flag(&self, name: &str, default: bool) -> bool {
        match self.params.get(name) {
            Some(ParamValue::Bool(flag)) => *flag,
            _ => default,
        }
    }

    /// Point parameter, an anchor given for a [`ParamKind::Place`] or a [`ParamKind::Offset`]
    /// already resolved to the numbers it stands for.
    #[must_use]
    pub fn point(&self, name: &str) -> Option<Point> {
        match self.params.get(name) {
            Some(ParamValue::Pair([x, y])) => Some(Point::new(*x, *y)),
            _ => None,
        }
    }

    /// Easing parameter, by name.
    ///
    /// # Errors
    /// [`AnimError`] for an unknown easing name.
    pub fn easing(&self, name: &str, default: Easing) -> Result<Easing, AnimError> {
        match self.params.get(name) {
            Some(ParamValue::Text(text)) => {
                parse_easing(text).ok_or_else(|| AnimError(format!("unknown easing `{text}`")))
            }
            _ => Ok(default),
        }
    }

    /// Composed pose of `path` at `time` from earlier steps only.
    #[must_use]
    pub fn pose_before(&self, path: &TargetPath, time: f64) -> Pose {
        (self.earlier)(path, time)
    }

    /// Area the liquid target `index` holds and the bodies lying in it take at `time` in the units
    /// of its `liquid` part, as earlier steps leave them once liquid has flowed in and out and the
    /// bodies have moved, absent when that part lies in no clip.
    #[must_use]
    pub fn liquid_before(&self, index: usize, time: f64) -> Option<f64> {
        (self.liquid)(index, time)
    }

    /// Scene frame of the units target `index` is placed in at `time`, from earlier steps, the
    /// scene's own for a free target and those of what carries it for an attached or contained
    /// one.
    ///
    /// # Errors
    /// [`AnimError`] when the target is missing.
    pub fn placed_in(&self, index: usize, time: f64) -> Result<Affine, AnimError> {
        self.target(index)?;
        Ok((self.placed_in)(index, time))
    }

    /// Position of target `index`'s origin at `time`, from earlier steps, in the units it is placed
    /// in, those [`AnimationContext::placed_in`] places in the scene.
    ///
    /// # Errors
    /// [`AnimError`] when the target is missing.
    pub fn position(&self, index: usize, time: f64) -> Result<Point, AnimError> {
        let target = self.target(index)?;
        let pose = self.pose_before(&TargetPath::Root(index), time);
        Ok(Point::new(
            target.placement.at.x + pose.translate_x,
            target.placement.at.y + pose.translate_y,
        ))
    }

    /// Adds a channel giving the values of `prop` itself. From its first key on it takes the place
    /// of the absolute channels of `prop` on `path` that start earlier, such as an earlier `set`.
    /// Before its first key those govern, and when none starts earlier its first value holds.
    pub fn set(&mut self, path: TargetPath, prop: Prop, keys: Vec<Key>) {
        self.out
            .channels
            .push((path, Channel::new(prop, Basis::Absolute, keys)));
    }

    /// Adds a channel moving `prop` from what the other channels give, adding offsets, turns and
    /// skews and multiplying sizes, opacities, drawn fractions and stroke factors, at every time.
    pub fn change(&mut self, path: TargetPath, prop: Prop, keys: Vec<Key>) {
        self.out
            .channels
            .push((path, Channel::new(prop, Basis::Relative, keys)));
    }

    /// Turns `path` by the degrees `keys` give about the axis through its pivot along its own
    /// upright, which lies in the drawing, as a rotor drawn in section turns. Nothing it draws
    /// moves, while every liquid it carries feels the pull away from that axis.
    pub fn whirl(&mut self, path: TargetPath, keys: Vec<Key>) {
        self.out
            .whirls
            .push((path, Channel::new(Prop::Rotate, Basis::Relative, keys)));
    }

    /// Switches target `index` to `state` at `time`, cross-fading over `fade` seconds.
    ///
    /// # Errors
    /// [`AnimError`] when the asset has no such state.
    pub fn set_state(
        &mut self,
        index: usize,
        time: f64,
        state: &str,
        fade: f64,
    ) -> Result<(), AnimError> {
        let target = self.target(index)?;
        if !target.asset.info().has_state(state) {
            return Err(AnimError(format!(
                "asset `{}` has no state `{state}`",
                target.asset_name
            )));
        }
        self.out.states.push(StateChange {
            target: index,
            time,
            state: state.to_owned(),
            fade: libm::fmaximum_num(fade, 0.0),
        });
        Ok(())
    }

    /// Adds an overlay and returns its path for animation.
    pub fn overlay(&mut self, overlay: Overlay) -> TargetPath {
        self.out.overlays.push(overlay);
        TargetPath::Overlay(self.out.overlays.len() - 1)
    }

    /// Shows `path` only from `from` to `to`, fading over `fade` seconds at each end.
    pub fn visible_during(&mut self, path: TargetPath, from: f64, to: f64, fade: f64) {
        let fade = libm::fmaximum_num(libm::fminimum_num(fade, (to - from) / 2.0), 0.0);
        let keys = if fade > 0.0 {
            vec![
                Key::new(from, 0.0),
                Key::new(from + fade, 1.0),
                Key::new(to - fade, 1.0),
                Key::new(to, 0.0),
            ]
        } else {
            let mut keys = Vec::with_capacity(4);
            if from > 1e-3 {
                keys.push(Key::new(from - 1e-3, 0.0).eased(Easing::Steps(1)));
            }
            keys.push(Key::new(from, 1.0).eased(Easing::Steps(1)));
            keys.push(Key::new(to, 1.0).eased(Easing::Steps(1)));
            keys.push(Key::new(to + 1e-3, 0.0));
            keys
        };
        self.set(path, Prop::Opacity, keys);
    }

    /// Records a warning for the scene's diagnostics.
    pub fn warn(&mut self, message: impl Into<String>) {
        self.out.warnings.push(message.into());
    }

    /// Records a note for the scene's diagnostics.
    pub fn note(&mut self, message: impl Into<String>) {
        self.out.notes.push(message.into());
    }
}

/// Parses `linear`, `quad-in`, `quad-out`, `quad-in-out`, `cubic-…`, `back-…`, `steps-N`,
/// `bezier(x1,y1,x2,y2)` or `spring(stiffness,damping)`.
#[must_use]
pub fn parse_easing(text: &str) -> Option<Easing> {
    let ease = |suffix: &str| match suffix {
        "in" => Some(Ease::In),
        "out" => Some(Ease::Out),
        "in-out" => Some(Ease::InOut),
        _ => None,
    };
    if text == "linear" {
        return Some(Easing::Linear);
    }
    if let Some(suffix) = text.strip_prefix("quad-") {
        return ease(suffix).map(Easing::Quadratic);
    }
    if let Some(suffix) = text.strip_prefix("cubic-") {
        return ease(suffix).map(Easing::Cubic);
    }
    if let Some(suffix) = text.strip_prefix("back-") {
        return ease(suffix).map(Easing::Back);
    }
    if let Some(count) = text.strip_prefix("steps-") {
        return count.parse().ok().map(Easing::Steps);
    }
    if let Some(inner) = text
        .strip_prefix("spring(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return match numbers::<f64>(inner)?.as_slice() {
            [stiffness, damping] => Spring::new(*stiffness, *damping).map(Easing::Spring),
            _ => None,
        };
    }
    let inner = text.strip_prefix("bezier(")?.strip_suffix(')')?;
    match numbers::<f32>(inner)?.as_slice() {
        [x1, y1, x2, y2]
            if (0.0..=1.0).contains(x1)
                && (0.0..=1.0).contains(x2)
                && y1.is_finite()
                && y2.is_finite() =>
        {
            Some(Easing::CubicBezier(*x1, *y1, *x2, *y2))
        }
        _ => None,
    }
}

/// Comma-separated numbers, `None` when any piece is not one.
fn numbers<T: std::str::FromStr>(text: &str) -> Option<Vec<T>> {
    text.split(',')
        .map(|piece| piece.trim().parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_names_parse() {
        assert_eq!(parse_easing("quad-in-out"), Some(Easing::SMOOTH));
        assert_eq!(parse_easing("steps-3"), Some(Easing::Steps(3)));
        assert_eq!(
            parse_easing("bezier(0.1, 0.2, 0.3, 0.4)"),
            Some(Easing::CubicBezier(0.1, 0.2, 0.3, 0.4))
        );
        assert_eq!(parse_easing("wobbly"), None);
    }
}
