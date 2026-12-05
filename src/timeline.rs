//! Keyframed channels on DOM elements: the common form behind CSS emission and frame sampling.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::geom::{Affine, Point, ViewBox};
use crate::time::Easing;
use crate::xml::Element;

/// An animatable property. Translations, rotation and skew add up across channels; scales and opacity multiply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Prop {
    /// Horizontal offset in the element's parent units.
    TranslateX,
    /// Vertical offset in the element's parent units.
    TranslateY,
    /// Rotation in degrees about the track pivot.
    Rotate,
    /// Horizontal scale about the track pivot, along the track axis.
    ScaleX,
    /// Vertical scale about the track pivot, across the track axis.
    ScaleY,
    /// Horizontal skew in degrees about the track pivot.
    SkewX,
    /// Opacity factor.
    Opacity,
    /// Drawn fraction of every stroke, from its start, from 0 to 1.
    Draw,
    /// Factor on every stroke width drawn inside, so a zoom leaves line weights alone.
    Stroke,
}

impl Prop {
    /// Value meaning "no change".
    #[must_use]
    pub fn neutral(self) -> f64 {
        match self {
            Self::ScaleX | Self::ScaleY | Self::Opacity | Self::Draw | Self::Stroke => 1.0,
            _ => 0.0,
        }
    }

    fn combine(self, accumulated: f64, value: f64) -> f64 {
        match self {
            Self::ScaleX | Self::ScaleY | Self::Opacity | Self::Draw | Self::Stroke => {
                accumulated * value
            }
            _ => accumulated + value,
        }
    }
}

/// A value at a time; `easing` shapes the way to the next key.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    /// Seconds from the start of the timeline.
    pub time: f64,
    /// Property value.
    pub value: f64,
    /// Curve towards the next key.
    pub easing: Easing,
}

impl Key {
    /// A key with linear easing.
    #[must_use]
    pub fn new(time: f64, value: f64) -> Self {
        Self {
            time,
            value,
            easing: Easing::Linear,
        }
    }

    /// Sets the curve towards the next key.
    #[must_use]
    pub fn eased(mut self, easing: Easing) -> Self {
        self.easing = easing;
        self
    }
}

/// Keys for one property, sorted by time. Before the first key the first value holds, after the last the last.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// Driven property.
    pub prop: Prop,
    /// Keys sorted by time.
    pub keys: Vec<Key>,
    /// Index of the scene step that produced it, used for conflict warnings.
    pub step: Option<usize>,
}

impl Channel {
    /// Builds a channel, sorting keys by time.
    #[must_use]
    pub fn new(prop: Prop, mut keys: Vec<Key>) -> Self {
        keys.sort_by(|first, second| first.time.total_cmp(&second.time));
        Self {
            prop,
            keys,
            step: None,
        }
    }

    /// A channel holding one value for all time.
    #[must_use]
    pub fn constant(prop: Prop, value: f64) -> Self {
        Self::new(prop, vec![Key::new(0.0, value)])
    }

    /// Value at `time`.
    #[must_use]
    pub fn value_at(&self, time: f64) -> f64 {
        let Some(first) = self.keys.first() else {
            return self.prop.neutral();
        };
        if time <= first.time {
            return first.value;
        }
        for pair in self.keys.windows(2) {
            let (from, to) = (&pair[0], &pair[1]);
            if time < to.time {
                let span = to.time - from.time;
                if span <= 0.0 {
                    return to.value;
                }
                let progress = from.easing.apply((time - from.time) / span);
                return from.value + (to.value - from.value) * progress;
            }
        }
        self.keys.last().map_or(first.value, |last| last.value)
    }

    /// Whether the value never changes.
    #[must_use]
    pub fn is_constant(&self) -> bool {
        self.keys
            .windows(2)
            .all(|pair| (pair[0].value - pair[1].value).abs() < 1e-9)
    }

    /// Times between which the value changes, `None` when constant.
    #[must_use]
    pub fn active_span(&self) -> Option<(f64, f64)> {
        let changing: Vec<&[Key]> = self
            .keys
            .windows(2)
            .filter(|pair| (pair[0].value - pair[1].value).abs() >= 1e-9)
            .collect();
        Some((changing.first()?[0].time, changing.last()?[1].time))
    }

    /// The key pair surrounding an interval, when that interval lies inside one segment.
    #[must_use]
    pub fn segment(&self, start: f64, end: f64) -> Option<(&Key, &Key)> {
        self.keys
            .windows(2)
            .find(|pair| pair[0].time <= start + 1e-9 && end <= pair[1].time + 1e-9)
            .map(|pair| (&pair[0], &pair[1]))
    }

    /// Shifts every key by `offset` seconds.
    pub fn shift(&mut self, offset: f64) {
        for key in &mut self.keys {
            key.time += offset;
        }
    }
}

/// The composed value of every property at one time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Horizontal offset.
    pub translate_x: f64,
    /// Vertical offset.
    pub translate_y: f64,
    /// Rotation in degrees.
    pub rotate: f64,
    /// Horizontal scale.
    pub scale_x: f64,
    /// Vertical scale.
    pub scale_y: f64,
    /// Horizontal skew in degrees.
    pub skew_x: f64,
    /// Opacity factor.
    pub opacity: f64,
    /// Drawn fraction of every stroke.
    pub draw: f64,
    /// Factor on the stroke widths drawn inside.
    pub stroke: f64,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            translate_x: 0.0,
            translate_y: 0.0,
            rotate: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            skew_x: 0.0,
            opacity: 1.0,
            draw: 1.0,
            stroke: 1.0,
        }
    }
}

impl Pose {
    fn field(&mut self, prop: Prop) -> &mut f64 {
        match prop {
            Prop::TranslateX => &mut self.translate_x,
            Prop::TranslateY => &mut self.translate_y,
            Prop::Rotate => &mut self.rotate,
            Prop::ScaleX => &mut self.scale_x,
            Prop::ScaleY => &mut self.scale_y,
            Prop::SkewX => &mut self.skew_x,
            Prop::Opacity => &mut self.opacity,
            Prop::Draw => &mut self.draw,
            Prop::Stroke => &mut self.stroke,
        }
    }

    /// The transform part as an affine map about `pivot`.
    #[must_use]
    pub fn affine(&self, pivot: Point) -> Affine {
        Affine::translate(self.translate_x + pivot.x, self.translate_y + pivot.y)
            .then(&Affine::rotate(self.rotate))
            .then(&Affine::skew_x(self.skew_x))
            .then(&Affine::scale(self.scale_x, self.scale_y))
            .then(&Affine::translate(-pivot.x, -pivot.y))
    }

    /// Whether the transform part is the identity.
    #[must_use]
    pub fn is_identity_transform(&self) -> bool {
        let neutral = Self::default();
        [
            (self.translate_x, neutral.translate_x),
            (self.translate_y, neutral.translate_y),
            (self.rotate, neutral.rotate),
            (self.scale_x, neutral.scale_x),
            (self.scale_y, neutral.scale_y),
            (self.skew_x, neutral.skew_x),
        ]
        .iter()
        .all(|(value, neutral)| (value - neutral).abs() < 1e-6)
    }
}

/// Channels driving one element, posed about a fixed pivot in the units `to_parent` maps to the
/// element's parent units.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Track {
    /// Centre for rotation, scale and skew.
    pub pivot: Point,
    /// Angle in degrees of the axis `ScaleX` stretches along, in the element's rotated frame.
    pub axis: f64,
    /// Map from the units the pose is taken in, which the element's content is drawn in, to the
    /// element's parent units.
    pub to_parent: Affine,
    /// Driving channels.
    pub channels: Vec<Channel>,
    /// Opacity channels the static poster frame composes in place of those in `channels`, empty when
    /// the poster is the animation's frame at the poster time.
    pub poster: Vec<Channel>,
}

impl Track {
    /// A track with no channels.
    #[must_use]
    pub fn new(pivot: Point) -> Self {
        Self {
            pivot,
            axis: 0.0,
            to_parent: Affine::default(),
            channels: Vec::new(),
            poster: Vec::new(),
        }
    }

    /// Opacity of the static poster frame shown at `time`, `None` when it is the animated one.
    #[must_use]
    pub fn poster_opacity(&self, time: f64) -> Option<f64> {
        (!self.poster.is_empty()).then(|| {
            self.poster
                .iter()
                .fold(1.0, |opacity, channel| opacity * channel.value_at(time))
        })
    }

    /// Composed pose at `time`.
    #[must_use]
    pub fn pose_at(&self, time: f64) -> Pose {
        let mut pose = Pose::default();
        for channel in &self.channels {
            let field = pose.field(channel.prop);
            *field = channel.prop.combine(*field, channel.value_at(time));
        }
        pose
    }

    /// Whether any channel changes over time.
    #[must_use]
    pub fn is_animated(&self) -> bool {
        self.channels.iter().any(|channel| !channel.is_constant())
    }
}

/// A composed scene or sequence: one SVG tree plus tracks keyed by element `id`.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    /// Visible area.
    pub view_box: ViewBox,
    /// Length in seconds.
    pub duration: f64,
    /// Shared definitions (patterns, gradients).
    pub defs: Vec<Element>,
    /// Drawable content, a `<g>`.
    pub root: Element,
    /// Tracks by element id.
    pub tracks: BTreeMap<String, Track>,
}

impl Timeline {
    /// Prefixes every element id and track key, for embedding next to other timelines.
    pub fn prefix_ids(&mut self, prefix: &str) {
        let mut holder = Element::new("g");
        holder.children = std::mem::take(&mut self.defs)
            .into_iter()
            .map(crate::xml::Node::Element)
            .collect();
        holder.push(std::mem::take(&mut self.root));
        holder.prefix_ids(prefix);
        let mut elements = holder.children.into_iter().filter_map(|node| match node {
            crate::xml::Node::Element(element) => Some(element),
            crate::xml::Node::Text(_) => None,
        });
        self.root = elements.next_back().unwrap_or_default();
        self.defs = elements.collect();
        self.tracks = std::mem::take(&mut self.tracks)
            .into_iter()
            .map(|(id, track)| (format!("{prefix}{id}"), track))
            .collect();
    }

    /// Delays every channel by `offset` seconds.
    pub fn shift(&mut self, offset: f64) {
        for track in self.tracks.values_mut() {
            for channel in track.channels.iter_mut().chain(&mut track.poster) {
                channel.shift(offset);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_hold_outside_their_keys_and_ease_inside() {
        let channel = Channel::new(
            Prop::TranslateX,
            vec![Key::new(1.0, 0.0), Key::new(3.0, 10.0)],
        );
        assert_eq!(channel.value_at(0.0), 0.0);
        assert_eq!(channel.value_at(2.0), 5.0);
        assert_eq!(channel.value_at(9.0), 10.0);
        assert_eq!(channel.active_span(), Some((1.0, 3.0)));
    }

    #[test]
    fn additive_and_multiplicative_composition() {
        let mut track = Track::new(Point::default());
        track
            .channels
            .push(Channel::constant(Prop::TranslateX, 2.0));
        track
            .channels
            .push(Channel::constant(Prop::TranslateX, 3.0));
        track.channels.push(Channel::constant(Prop::Opacity, 0.5));
        track.channels.push(Channel::constant(Prop::Opacity, 0.5));
        let pose = track.pose_at(0.0);
        assert_eq!(pose.translate_x, 5.0);
        assert_eq!(pose.opacity, 0.25);
    }

    #[test]
    fn rotation_turns_about_the_pivot() {
        let pose = Pose {
            rotate: 180.0,
            ..Pose::default()
        };
        let mapped = pose
            .affine(Point::new(5.0, 5.0))
            .apply(Point::new(10.0, 5.0));
        assert!((mapped.x - 0.0).abs() < 1e-9 && (mapped.y - 5.0).abs() < 1e-9);
    }
}
