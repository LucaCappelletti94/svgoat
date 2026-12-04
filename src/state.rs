//! What is on screen at a scene's first and last frame, and how two such states differ.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::timeline::{Channel, Pose, Prop};

/// Pose of an animated part, recorded only when it differs from the drawing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
        }
    }
}

impl Default for PartState {
    fn default() -> Self {
        Pose::default().into()
    }
}

impl PartState {
    /// One constant channel per property away from the drawing.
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
        ]
        .into_iter()
        .filter(|(_, value, drawn)| (value - drawn).abs() > 1e-9)
        .map(|(prop, value, _)| Channel::constant(prop, value))
    }
}

/// One visible instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceState {
    /// Registry name of the asset.
    pub asset: String,
    /// Scene position of the asset origin.
    pub x: f64,
    /// Scene position of the asset origin.
    pub y: f64,
    /// Horizontal scale, placement included.
    pub scale_x: f64,
    /// Vertical scale, placement included.
    pub scale_y: f64,
    /// Rotation in degrees.
    pub rotate: f64,
    /// Opacity.
    pub opacity: f64,
    /// Visible state group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Colour slot bindings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slots: BTreeMap<String, String>,
    /// Parts posed away from the drawing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, PartState>,
}

/// Every visible instance by id.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SceneState {
    /// Instances by id.
    pub instances: BTreeMap<String, InstanceState>,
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
    /// Scale or rotation.
    Transform,
    /// Opacity.
    Opacity,
    /// Visible state group.
    State,
    /// Slot bindings.
    Slots,
    /// A part's pose.
    Part,
}

/// One difference between an exit state and the next entry state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StateDifference {
    /// Instance id.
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
        && close(before.rotate, after.rotate, 0.5)
        && close(before.scale_x, after.scale_x, 0.01)
        && close(before.scale_y, after.scale_y, 0.01)
        && close(before.skew_x, after.skew_x, 0.5)
        && close(before.opacity, after.opacity, 0.02)
}

impl SceneState {
    /// Differences from `self` (an exit) to `next` (an entry); positions compare within `tolerance` units.
    #[must_use]
    pub fn diff(&self, next: &Self, tolerance: f64) -> Vec<StateDifference> {
        let mut differences = Vec::new();
        let mut push = |instance: &str, kind, detail: String| {
            differences.push(StateDifference {
                instance: instance.to_owned(),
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
            if before.asset != after.asset {
                push(
                    id,
                    DifferenceKind::Asset,
                    format!("{} → {}", before.asset, after.asset),
                );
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
            if !close(before.scale_x, after.scale_x, 0.01)
                || !close(before.scale_y, after.scale_y, 0.01)
                || !close(before.rotate, after.rotate, 0.5)
            {
                push(
                    id,
                    DifferenceKind::Transform,
                    format!(
                        "scale {:.2}×{:.2} rot {:.1}° → scale {:.2}×{:.2} rot {:.1}°",
                        before.scale_x,
                        before.scale_y,
                        before.rotate,
                        after.scale_x,
                        after.scale_y,
                        after.rotate
                    ),
                );
            }
            if !close(before.opacity, after.opacity, 0.02) {
                push(
                    id,
                    DifferenceKind::Opacity,
                    format!("{:.2} → {:.2}", before.opacity, after.opacity),
                );
            }
            if before.state != after.state {
                push(
                    id,
                    DifferenceKind::State,
                    format!("{:?} → {:?}", before.state, after.state),
                );
            }
            if before.slots != after.slots {
                push(
                    id,
                    DifferenceKind::Slots,
                    format!("{:?} → {:?}", before.slots, after.slots),
                );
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
        differences
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(x: f64, state: &str) -> InstanceState {
        InstanceState {
            asset: "jar".into(),
            x,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate: 0.0,
            opacity: 1.0,
            state: Some(state.into()),
            slots: BTreeMap::new(),
            parts: BTreeMap::new(),
        }
    }

    fn state(entries: &[(&str, InstanceState)]) -> SceneState {
        SceneState {
            instances: entries
                .iter()
                .map(|(id, instance)| ((*id).to_owned(), instance.clone()))
                .collect(),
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
