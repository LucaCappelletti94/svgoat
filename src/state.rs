//! What is on screen at a scene's first and last frame, and how two such states differ.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::geom::Rect;
use crate::grains::Heap;
use crate::light::LightState;
use crate::liquid::{Carried, Extract, Mixed, Sediment, Swing};
use crate::mechanics::Bodies;
use crate::timeline::{Basis, Channel, Pose, Prop};

const SCALE_TOLERANCE: f64 = 0.01;
const ANGLE_TOLERANCE: f64 = 0.5;
const OPACITY_TOLERANCE: f64 = 0.02;

/// Pose of an animated part, recorded only when it differs from the drawing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PartState {
    /// Horizontal offset in asset units.
    pub translate_x: f64,
    /// Vertical offset in asset units.
    pub translate_y: f64,
    /// Rotation in degrees.
    pub rotate: f64,
    /// Horizontal scale.
    pub scale_x: f64,
    /// Vertical scale.
    pub scale_y: f64,
    /// Horizontal skew in degrees.
    pub skew_x: f64,
    /// Opacity.
    pub opacity: f64,
    /// Drawn fraction of every stroke.
    pub draw: f64,
}

impl From<Pose> for PartState {
    fn from(pose: Pose) -> Self {
        Self {
            translate_x: pose.translate_x,
            translate_y: pose.translate_y,
            rotate: pose.rotate,
            scale_x: pose.scale_x,
            scale_y: pose.scale_y,
            skew_x: pose.skew_x,
            opacity: pose.opacity,
            draw: pose.draw,
        }
    }
}

impl Default for PartState {
    fn default() -> Self {
        Pose::default().into()
    }
}

impl PartState {
    /// Whether the transform differs from identity beyond the mechanics tolerance.
    pub(crate) fn is_transformed(&self) -> bool {
        [
            self.translate_x,
            self.translate_y,
            self.rotate,
            self.skew_x,
            self.scale_x - 1.0,
            self.scale_y - 1.0,
        ]
        .iter()
        .any(|value| value.abs() > 1e-9)
    }

    /// One constant absolute channel per property away from the drawing.
    pub(crate) fn channels(&self) -> impl Iterator<Item = Channel> {
        let identity = Self::default();
        [
            (Prop::TranslateX, self.translate_x, identity.translate_x),
            (Prop::TranslateY, self.translate_y, identity.translate_y),
            (Prop::Rotate, self.rotate, identity.rotate),
            (Prop::ScaleX, self.scale_x, identity.scale_x),
            (Prop::ScaleY, self.scale_y, identity.scale_y),
            (Prop::SkewX, self.skew_x, identity.skew_x),
            (Prop::Opacity, self.opacity, identity.opacity),
            (Prop::Draw, self.draw, identity.draw),
        ]
        .into_iter()
        .filter(|(_, value, drawn)| (value - drawn).abs() > 1e-9)
        .map(|(prop, value, _)| Channel::constant(prop, Basis::Absolute, value))
    }
}

fn one() -> f64 {
    1.0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_one(value: &f64) -> bool {
    value.total_cmp(&1.0).is_eq()
}

/// One visible instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceState {
    /// Registry name of the asset.
    pub asset: String,
    /// Instance it is attached to, absent when free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Container it is drawn inside, absent when it is in no container.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside: Option<String>,
    /// Drawn in the frame's own units over everything the camera moves, which its position and
    /// box are in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
    /// Depth it answers the camera from, its position and box being those it has while the camera
    /// frames the whole view.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub depth: f64,
    /// Scene position of the asset origin.
    pub x: f64,
    /// Scene position of the asset origin.
    pub y: f64,
    /// Horizontal scale of the asset as registered, placement and `fitted` included.
    pub scale_x: f64,
    /// Vertical scale of the asset as registered, placement and `fitted` included.
    pub scale_y: f64,
    /// How many times as large as registered its `fit` draws the asset. What it holds or carries
    /// does not take this factor, and all stated here in asset units is in those of the drawing
    /// at that size.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub fitted: f64,
    /// Rotation in degrees.
    pub rotate: f64,
    /// Horizontal skew in degrees.
    pub skew_x: f64,
    /// Opacity.
    pub opacity: f64,
    /// Drawing order among the scene's instances, bottom first.
    pub layer: usize,
    /// Scene-space box around the drawing.
    pub bounds: Rect,
    /// Visible state group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Colour slot bindings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slots: BTreeMap<String, String>,
    /// Role its `ink` takes, bound on it or where it rides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Part → role its `ink` takes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub part_roles: BTreeMap<String, String>,
    /// Parts posed away from the drawing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, PartState>,
    /// How the liquid of its `liquid` part moves, absent when it lies still.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing: Option<Swing>,
    /// Where the solids the liquid of its `liquid` part carries lie, absent when it carries none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sediment: Option<Sediment>,
    /// The solids the liquid of its `liquid` part carries, none for a clear liquid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carries: Vec<Carried>,
    /// The tints over the liquid of its `liquid` part, none while it is in its own paint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extracts: Vec<Extract>,
    /// Liquids of other paints than its container's the liquid of its `liquid` part holds, none
    /// when all of it is in its container's paint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mixed: Vec<Mixed>,
    /// How its bodies move, absent when it states no mechanics or rests in its drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bodies: Option<Bodies>,
    /// Where its grains lie and how they move, absent when it is no mass of grains.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap: Option<Heap>,
    /// Convex outline in asset units of the piece of its drawing it shows, absent when it shows
    /// the whole drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piece: Option<Vec<[f64; 2]>>,
}

/// An indicator, value display or other overlay on screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayState {
    /// Asset name, or the animation that drew it.
    pub source: String,
    /// Instance it follows; scene level when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Position in the parent's asset units, or scene units at scene level.
    pub x: f64,
    /// Position in the parent's asset units, or scene units at scene level.
    pub y: f64,
    /// Horizontal scale.
    pub scale_x: f64,
    /// Vertical scale.
    pub scale_y: f64,
    /// Rotation in degrees.
    pub rotate: f64,
    /// Horizontal skew in degrees.
    pub skew_x: f64,
    /// Opacity.
    pub opacity: f64,
    /// Shown value text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Fingerprint of the drawing, asset state, slot bindings and side of the parent it is drawn on.
    pub content: String,
    /// Drawing order among the scene's overlays, bottom first.
    pub layer: usize,
}

impl OverlayState {
    fn matches(&self, other: &Self, tolerance: f64) -> bool {
        self.source == other.source
            && self.content == other.content
            && self.parent == other.parent
            && self.text == other.text
            && close(self.x, other.x, tolerance)
            && close(self.y, other.y, tolerance)
            && close(self.scale_x, other.scale_x, SCALE_TOLERANCE)
            && close(self.scale_y, other.scale_y, SCALE_TOLERANCE)
            && close(self.rotate, other.rotate, ANGLE_TOLERANCE)
            && close(self.skew_x, other.skew_x, ANGLE_TOLERANCE)
            && close(self.opacity, other.opacity, OPACITY_TOLERANCE)
    }
}

impl fmt::Display for OverlayState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.source)?;
        if let Some(parent) = &self.parent {
            write!(formatter, " on {parent}")?;
        }
        write!(
            formatter,
            " at ({:.1}, {:.1}) scale {:.2}×{:.2} rot {:.1}° skew {:.1}° opacity {:.2} drawing {}",
            self.x,
            self.y,
            self.scale_x,
            self.scale_y,
            self.rotate,
            self.skew_x,
            self.opacity,
            self.content
        )?;
        if let Some(text) = &self.text {
            write!(formatter, " showing {text:?}")?;
        }
        Ok(())
    }
}

/// What is on screen at one moment of a scene.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SceneState {
    /// View shown when the camera is absent.
    #[serde(default)]
    pub view_box: Rect,
    /// Visible instances by id.
    pub instances: BTreeMap<String, InstanceState>,
    /// Visible overlays by name, such as `cold:flask:1` or `display:oven.temperature:1`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overlays: BTreeMap<String, OverlayState>,
    /// Framing, `None` when the frame shows the whole view box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraState>,
    /// Lights the scene states, by id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lights: BTreeMap<String, LightState>,
}

/// What the camera frames.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraState {
    /// Frame centre, horizontal, in scene units.
    pub x: f64,
    /// Frame centre, vertical, in scene units.
    pub y: f64,
    /// Magnification, 1 showing the whole view box.
    pub zoom: f64,
}

impl fmt::Display for CameraState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "({:.1}, {:.1}) ×{:.2}",
            self.x, self.y, self.zoom
        )
    }
}

/// Which aspect of an instance differs between two states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DifferenceKind {
    /// Visible before, absent after.
    Disappears,
    /// Absent before, visible after.
    Appears,
    /// Same id, different asset.
    Asset,
    /// Position.
    Position,
    /// Scale, rotation or skew.
    Transform,
    /// Opacity.
    Opacity,
    /// Visible state group.
    State,
    /// Instance it is attached to.
    Parent,
    /// Container it is drawn inside.
    Inside,
    /// Fixed to the frame on one side only.
    Fixed,
    /// Depth it answers the camera from.
    Depth,
    /// Slot bindings.
    Slots,
    /// Role bindings.
    Roles,
    /// A part's pose.
    Part,
    /// An overlay's drawing, parent, placement, opacity or text.
    Overlay,
    /// Two instances, or two overlays on one instance, swap drawing order.
    Order,
    /// The camera frames another centre or zoom.
    Camera,
    /// How the liquid in a container moves.
    Liquid,
    /// How the bodies of an instance move.
    Bodies,
    /// Where the grains of a mass lie and how they move.
    Grains,
    /// A light the scene states comes from elsewhere, shines differently, or is absent on one
    /// side.
    Light,
}

/// One difference between an exit state and the next entry state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StateDifference {
    /// Instance id or overlay name.
    pub instance: String,
    /// Aspect that differs.
    pub kind: DifferenceKind,
    /// Before and after, as text.
    pub detail: String,
}

fn close(before: f64, after: f64, tolerance: f64) -> bool {
    (before - after).abs() <= tolerance
}

fn part_close(before: &PartState, after: &PartState, tolerance: f64) -> bool {
    close(before.translate_x, after.translate_x, tolerance)
        && close(before.translate_y, after.translate_y, tolerance)
        && close(before.rotate, after.rotate, ANGLE_TOLERANCE)
        && close(before.scale_x, after.scale_x, SCALE_TOLERANCE)
        && close(before.scale_y, after.scale_y, SCALE_TOLERANCE)
        && close(before.skew_x, after.skew_x, ANGLE_TOLERANCE)
        && close(before.opacity, after.opacity, OPACITY_TOLERANCE)
        && close(before.draw, after.draw, 0.02)
}

/// How the bodies of `before` and of `after` move as text, when they move apart.
fn bodies_difference(
    before: &InstanceState,
    after: &InstanceState,
    tolerance: f64,
) -> Option<String> {
    let at_rest = Bodies::default();
    let (before, after) = (
        before.bodies.as_ref().unwrap_or(&at_rest),
        after.bodies.as_ref().unwrap_or(&at_rest),
    );
    (!before.close(after, tolerance)).then(|| "bodies move differently".to_owned())
}

/// How the grains of `before` and of `after` lie and move as text, when they lie or move apart.
fn grains_difference(
    before: &InstanceState,
    after: &InstanceState,
    tolerance: f64,
) -> Option<String> {
    let empty = Heap::default();
    let (before, after) = (
        before.heap.as_ref().unwrap_or(&empty),
        after.heap.as_ref().unwrap_or(&empty),
    );
    (!before.close(after, tolerance)).then(|| {
        if before.grains.len() == after.grains.len() {
            "grains lie or move differently".to_owned()
        } else {
            format!(
                "{} grains → {} grains",
                before.grains.len(),
                after.grains.len()
            )
        }
    })
}

/// How the liquid of `before` and of `after` move, what solid they carry and where it lies as
/// text, when they differ.
fn liquid_difference(
    before: &InstanceState,
    after: &InstanceState,
    tolerance: f64,
) -> Option<String> {
    let moves = match (&before.swing, &after.swing) {
        (None, None) => true,
        (Some(before), Some(after)) => before.close(after, tolerance),
        _ => false,
    };
    let lies = before.carries == after.carries
        && before.extracts == after.extracts
        && before.mixed.len() == after.mixed.len()
        && before
            .mixed
            .iter()
            .zip(&after.mixed)
            .all(|(before, after)| {
                before.paint == after.paint && (before.share - after.share).abs() <= 0.01
            })
        && match (&before.sediment, &after.sediment) {
            (None, None) => true,
            (Some(before), Some(after)) => before.close(after),
            _ => false,
        };
    let text = |state: &InstanceState| {
        let moving = state.swing.as_ref().map_or_else(
            || "at rest".to_owned(),
            |swing| format!("tilted {:.1}°", swing.tilt.to_degrees()),
        );
        let carrying = state
            .carries
            .iter()
            .fold(String::new(), |mut text, carried| {
                use std::fmt::Write as _;
                let _ = write!(
                    text,
                    " carrying {} of {} sinking at {}",
                    carried.share, carried.paint, carried.sedimentation
                );
                text
            });
        let tinted = state
            .extracts
            .iter()
            .fold(String::new(), |mut text, extract| {
                use std::fmt::Write as _;
                let _ = write!(text, " tinted {} of {}", extract.share, extract.paint);
                text
            });
        let mixing = state.mixed.iter().fold(String::new(), |mut text, mixed| {
            use std::fmt::Write as _;
            let _ = write!(text, " mixed with {:.2} of {}", mixed.share, mixed.paint);
            text
        });
        let layers = state
            .sediment
            .iter()
            .flat_map(|sediment| &sediment.layers)
            .fold(String::new(), |mut text, layer| {
                use std::fmt::Write as _;
                let _ = write!(
                    text,
                    " over a layer of {:.2} under {:.2} turbid",
                    layer.pellet, layer.afloat
                );
                text
            });
        format!("{moving}{layers}{carrying}{tinted}{mixing}")
    };
    (!(moves && lies)).then(|| format!("liquid {} → {}", text(before), text(after)))
}

/// State group, parent, slot and role bindings that differ, with before and after as text.
fn binding_differences(
    before: &InstanceState,
    after: &InstanceState,
) -> Vec<(DifferenceKind, String)> {
    let mut differences = Vec::new();
    if before.state != after.state {
        differences.push((
            DifferenceKind::State,
            format!("{:?} → {:?}", before.state, after.state),
        ));
    }
    if before.parent != after.parent {
        differences.push((
            DifferenceKind::Parent,
            format!("{:?} → {:?}", before.parent, after.parent),
        ));
    }
    if before.inside != after.inside {
        differences.push((
            DifferenceKind::Inside,
            format!("{:?} → {:?}", before.inside, after.inside),
        ));
    }
    if before.fixed != after.fixed {
        let text = |fixed: bool| {
            if fixed {
                "fixed to the frame"
            } else {
                "moved by the camera"
            }
        };
        differences.push((
            DifferenceKind::Fixed,
            format!("{} → {}", text(before.fixed), text(after.fixed)),
        ));
    }
    if before.depth.total_cmp(&after.depth).is_ne() {
        differences.push((
            DifferenceKind::Depth,
            format!("depth {} → {}", before.depth, after.depth),
        ));
    }
    if before.slots != after.slots {
        differences.push((
            DifferenceKind::Slots,
            format!("{:?} → {:?}", before.slots, after.slots),
        ));
    }
    if before.role != after.role || before.part_roles != after.part_roles {
        differences.push((
            DifferenceKind::Roles,
            format!(
                "{:?} {:?} → {:?} {:?}",
                before.role, before.part_roles, after.role, after.part_roles
            ),
        ));
    }
    differences
}

/// Scale, the part of it a fit gives, rotation and skew, as text.
fn transform_text(instance: &InstanceState) -> String {
    let fitted = if is_one(&instance.fitted) {
        String::new()
    } else {
        format!(" fitted {:.2}", instance.fitted)
    };
    format!(
        "scale {:.2}×{:.2}{fitted} rot {:.1}° skew {:.1}°",
        instance.scale_x, instance.scale_y, instance.rotate, instance.skew_x
    )
}

impl SceneState {
    /// Differences from `self` (an exit) to `next` (an entry); positions compare within `tolerance` units.
    #[must_use]
    pub fn diff(&self, next: &Self, tolerance: f64) -> Vec<StateDifference> {
        let mut differences = self.content_diff(next, tolerance);
        let before = self
            .camera
            .unwrap_or_else(|| crate::camera::whole(self.view_box));
        let after = next
            .camera
            .unwrap_or_else(|| crate::camera::whole(next.view_box));
        let close_camera = close(before.x, after.x, tolerance)
            && close(before.y, after.y, tolerance)
            && close(before.zoom, after.zoom, 1e-6);
        if !close_camera {
            let text = |camera: Option<CameraState>| {
                camera.map_or_else(|| "whole view".to_owned(), |camera| camera.to_string())
            };
            differences.push(StateDifference {
                instance: "camera".to_owned(),
                kind: DifferenceKind::Camera,
                detail: format!("{} → {}", text(self.camera), text(next.camera)),
            });
        }
        differences
    }

    /// [`Self::diff`] with the camera left out, for a join that moves the camera.
    #[must_use]
    pub fn content_diff(&self, next: &Self, tolerance: f64) -> Vec<StateDifference> {
        let mut differences = Vec::new();
        let mut push = |subject: &str, kind, detail: String| {
            differences.push(StateDifference {
                instance: subject.to_owned(),
                kind,
                detail,
            });
        };
        for (id, before) in &self.instances {
            let Some(after) = next.instances.get(id) else {
                push(
                    id,
                    DifferenceKind::Disappears,
                    format!("{} leaves", before.asset),
                );
                continue;
            };
            if before.asset != after.asset || before.piece != after.piece {
                let change = if before.asset == after.asset {
                    format!("another piece of {}", before.asset)
                } else {
                    format!("{} → {}", before.asset, after.asset)
                };
                push(id, DifferenceKind::Asset, change);
                continue;
            }
            if !close(before.x, after.x, tolerance) || !close(before.y, after.y, tolerance) {
                push(
                    id,
                    DifferenceKind::Position,
                    format!(
                        "({:.1}, {:.1}) → ({:.1}, {:.1})",
                        before.x, before.y, after.x, after.y
                    ),
                );
            }
            if !close(before.scale_x, after.scale_x, SCALE_TOLERANCE)
                || !close(before.scale_y, after.scale_y, SCALE_TOLERANCE)
                || !close(before.fitted, after.fitted, SCALE_TOLERANCE)
                || !close(before.rotate, after.rotate, ANGLE_TOLERANCE)
                || !close(before.skew_x, after.skew_x, ANGLE_TOLERANCE)
            {
                push(
                    id,
                    DifferenceKind::Transform,
                    format!("{} → {}", transform_text(before), transform_text(after)),
                );
            }
            if !close(before.opacity, after.opacity, OPACITY_TOLERANCE) {
                push(
                    id,
                    DifferenceKind::Opacity,
                    format!("{:.2} → {:.2}", before.opacity, after.opacity),
                );
            }
            for (kind, detail) in binding_differences(before, after) {
                push(id, kind, detail);
            }
            let neutral = PartState::from(Pose::default());
            for name in before.parts.keys().chain(after.parts.keys()) {
                let before_part = before.parts.get(name).unwrap_or(&neutral);
                let after_part = after.parts.get(name).unwrap_or(&neutral);
                if !part_close(before_part, after_part, tolerance) {
                    push(
                        id,
                        DifferenceKind::Part,
                        format!("part `{name}` posed differently"),
                    );
                    break;
                }
            }
            if let Some(detail) = liquid_difference(before, after, tolerance) {
                push(id, DifferenceKind::Liquid, detail);
            }
            if let Some(detail) = bodies_difference(before, after, tolerance) {
                push(id, DifferenceKind::Bodies, detail);
            }
            if let Some(detail) = grains_difference(before, after, tolerance) {
                push(id, DifferenceKind::Grains, detail);
            }
        }
        for (id, after) in &next.instances {
            if !self.instances.contains_key(id) {
                push(
                    id,
                    DifferenceKind::Appears,
                    format!("{} enters", after.asset),
                );
            }
        }
        self.overlay_differences(next, tolerance, &mut differences);
        self.order_differences(next, &mut differences);
        self.light_differences(next, tolerance, &mut differences);
        differences
    }

    /// Lights that go out, come on or change between `self` and `next`.
    fn light_differences(
        &self,
        next: &Self,
        tolerance: f64,
        differences: &mut Vec<StateDifference>,
    ) {
        let text = |light: Option<&LightState>| {
            light.map_or_else(|| "none".to_owned(), ToString::to_string)
        };
        for id in self.lights.keys().chain(
            next.lights
                .keys()
                .filter(|id| !self.lights.contains_key(*id)),
        ) {
            let (before, after) = (self.lights.get(id), next.lights.get(id));
            let same = matches!((before, after), (Some(before), Some(after)) if before.matches(after, tolerance));
            if !same {
                differences.push(StateDifference {
                    instance: id.clone(),
                    kind: DifferenceKind::Light,
                    detail: format!("light {} → {}", text(before), text(after)),
                });
            }
        }
    }

    /// Overlays that leave, enter or change between `self` and `next`.
    fn overlay_differences(
        &self,
        next: &Self,
        tolerance: f64,
        differences: &mut Vec<StateDifference>,
    ) {
        let mut push = |name: &str, kind, detail: String| {
            differences.push(StateDifference {
                instance: name.to_owned(),
                kind,
                detail,
            });
        };
        for (name, before) in &self.overlays {
            let Some(after) = next.overlays.get(name) else {
                push(
                    name,
                    DifferenceKind::Disappears,
                    format!("{} leaves", before.source),
                );
                continue;
            };
            if !before.matches(after, tolerance) {
                push(name, DifferenceKind::Overlay, format!("{before} → {after}"));
            }
        }
        for (name, after) in &next.overlays {
            if !self.overlays.contains_key(name) {
                push(
                    name,
                    DifferenceKind::Appears,
                    format!("{} enters", after.source),
                );
            }
        }
    }

    /// Pairs drawn in the opposite order: overlapping instances, and overlays sharing a parent instance.
    fn order_differences(&self, next: &Self, differences: &mut Vec<StateDifference>) {
        let shared_instances: Vec<(&String, &InstanceState, &InstanceState)> = self
            .instances
            .iter()
            .filter_map(|(id, before)| Some((id, before, next.instances.get(id)?)))
            .collect();
        for (index, (first, first_before, first_after)) in shared_instances.iter().enumerate() {
            for (second, second_before, second_after) in &shared_instances[index + 1..] {
                let overlapping = first_before.bounds.intersects(&second_before.bounds)
                    || first_after.bounds.intersects(&second_after.bounds);
                if overlapping
                    && (first_before.layer < second_before.layer)
                        != (first_after.layer < second_after.layer)
                {
                    differences.push(order_difference(
                        first,
                        second,
                        first_after.layer < second_after.layer,
                    ));
                }
            }
        }
        let shared_overlays: Vec<(&String, &OverlayState, &OverlayState)> = self
            .overlays
            .iter()
            .filter_map(|(name, before)| Some((name, before, next.overlays.get(name)?)))
            .filter(|(_, before, after)| before.parent.is_some() && before.parent == after.parent)
            .collect();
        for (index, (first, first_before, first_after)) in shared_overlays.iter().enumerate() {
            for (second, second_before, second_after) in &shared_overlays[index + 1..] {
                if first_before.parent == second_before.parent
                    && (first_before.layer < second_before.layer)
                        != (first_after.layer < second_after.layer)
                {
                    differences.push(order_difference(
                        first,
                        second,
                        first_after.layer < second_after.layer,
                    ));
                }
            }
        }
    }
}

fn order_difference(first: &str, second: &str, first_below_after: bool) -> StateDifference {
    let (below, above) = if first_below_after {
        (second, first)
    } else {
        (first, second)
    };
    StateDifference {
        instance: first.to_owned(),
        kind: DifferenceKind::Order,
        detail: format!("{above} over {below} → {below} over {above}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(x: f64, state: &str) -> InstanceState {
        InstanceState {
            asset: "jar".into(),
            parent: None,
            inside: None,
            fixed: false,
            depth: 1.0,
            x,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            fitted: 1.0,
            rotate: 0.0,
            skew_x: 0.0,
            opacity: 1.0,
            layer: 0,
            bounds: crate::geom::Rect::default(),
            state: Some(state.into()),
            slots: BTreeMap::new(),
            role: None,
            part_roles: BTreeMap::new(),
            parts: BTreeMap::new(),
            swing: None,
            sediment: None,
            carries: Vec::new(),
            extracts: Vec::new(),
            mixed: Vec::new(),
            bodies: None,
            heap: None,
            piece: None,
        }
    }

    fn state(entries: &[(&str, InstanceState)]) -> SceneState {
        SceneState {
            view_box: Rect::default(),
            instances: entries
                .iter()
                .map(|(id, instance)| ((*id).to_owned(), instance.clone()))
                .collect(),
            overlays: BTreeMap::new(),
            camera: None,
            lights: BTreeMap::new(),
        }
    }

    #[test]
    fn equal_states_within_tolerance_have_no_difference() {
        let exit = state(&[("jar", instance(10.0, "full"))]);
        let entry = state(&[("jar", instance(10.3, "full"))]);
        assert_eq!(exit.diff(&entry, 0.5), []);
    }

    #[test]
    fn every_kind_of_difference_is_reported() {
        let exit = state(&[
            ("jar", instance(10.0, "full")),
            ("box", instance(0.0, "open")),
        ]);
        let entry = state(&[
            ("jar", instance(50.0, "empty")),
            ("lid", instance(0.0, "open")),
        ]);
        let kinds: Vec<DifferenceKind> = exit
            .diff(&entry, 0.5)
            .into_iter()
            .map(|difference| difference.kind)
            .collect();
        assert_eq!(
            kinds,
            [
                DifferenceKind::Disappears,
                DifferenceKind::Position,
                DifferenceKind::State,
                DifferenceKind::Appears
            ]
        );
    }
}
