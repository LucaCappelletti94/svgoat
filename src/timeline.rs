//! Keyframed channels on DOM elements: the common form behind CSS emission and frame sampling.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::connector::Connector;
use crate::geom::{Affine, Point, ViewBox};
use crate::time::Easing;
use crate::xml::Element;

/// An animatable property. Across relative channels, translations, rotation and skew add up while
/// scales and opacity multiply.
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
    const COUNT: usize = 9;

    /// Place below [`Self::COUNT`], distinct for each property.
    fn index(self) -> usize {
        match self {
            Self::TranslateX => 0,
            Self::TranslateY => 1,
            Self::Rotate => 2,
            Self::ScaleX => 3,
            Self::ScaleY => 4,
            Self::SkewX => 5,
            Self::Opacity => 6,
            Self::Draw => 7,
            Self::Stroke => 8,
        }
    }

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

/// How the values of a channel join the other channels of its property on one track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Basis {
    /// The values are the property's own. From its first key on, the channel takes the place of
    /// every absolute channel of its property that starts before it. Before its first key it
    /// holds its first value only when no absolute channel of its property starts earlier.
    Absolute,
    /// The values add to or multiply what the other channels give, at every time.
    Relative,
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
    /// How the values join the other channels of the property.
    pub basis: Basis,
    /// Keys sorted by time.
    pub keys: Vec<Key>,
    /// Index of the scene step that produced it, used for conflict warnings.
    pub step: Option<usize>,
}

impl Channel {
    /// Builds a channel, sorting keys by time.
    #[must_use]
    pub fn new(prop: Prop, basis: Basis, mut keys: Vec<Key>) -> Self {
        keys.sort_by(|first, second| first.time.total_cmp(&second.time));
        Self {
            prop,
            basis,
            keys,
            step: None,
        }
    }

    /// A channel holding one value for all time.
    #[must_use]
    pub fn constant(prop: Prop, basis: Basis, value: f64) -> Self {
        Self::new(prop, basis, vec![Key::new(0.0, value)])
    }

    /// Time of the first key, `None` without keys.
    #[must_use]
    pub fn start(&self) -> Option<f64> {
        self.keys.first().map(|key| key.time)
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
        let changing = |pair: &[Key]| (pair[0].value - pair[1].value).abs() >= 1e-9;
        let first = self.keys.windows(2).position(changing)?;
        let last = self.keys.windows(2).rposition(changing)?;
        Some((self.keys[first].time, self.keys[last + 1].time))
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
    pub(crate) fn field(&mut self, prop: Prop) -> &mut f64 {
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

    /// The transform part as an affine map about `pivot`, scaling along the axis at `axis`
    /// degrees.
    #[must_use]
    pub(crate) fn affine_along(&self, pivot: Point, axis: f64) -> Affine {
        if axis.abs() > 1e-6 {
            Affine::translate(self.translate_x + pivot.x, self.translate_y + pivot.y)
                .then(&Affine::rotate(self.rotate))
                .then(&Affine::skew_x(self.skew_x))
                .then(&Affine::rotate(axis))
                .then(&Affine::scale(self.scale_x, self.scale_y))
                .then(&Affine::rotate(-axis))
                .then(&Affine::translate(-pivot.x, -pivot.y))
        } else {
            self.affine(pivot)
        }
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

/// Corners of the outline of a `<path>` at one time.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    /// Seconds from the start of the timeline.
    pub time: f64,
    /// Corners in the element's units, as many at every outline of a track.
    pub corners: Vec<Point>,
}

/// A run of consecutive corners of an outline, drawn from a move to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contour {
    /// Number of corners in the run.
    pub corners: usize,
    /// Whether the run closes back to its first corner.
    pub closed: bool,
}

/// SVG path data through `corners`, split into the runs `contours` gives in order.
#[must_use]
pub fn path_data(contours: &[Contour], corners: &[Point]) -> String {
    written_path(contours, corners, crate::time::fmt_num)
}

/// [`path_data`] with every coordinate written by `number`.
pub(crate) fn written_path(
    contours: &[Contour],
    corners: &[Point],
    number: impl Fn(f64) -> String,
) -> String {
    use std::fmt::Write as _;
    let mut data = String::new();
    let mut remaining = corners;
    for contour in contours {
        let (run, rest) = remaining.split_at(contour.corners.min(remaining.len()));
        remaining = rest;
        for (index, corner) in run.iter().enumerate() {
            let command = if index == 0 { 'M' } else { 'L' };
            let _ = write!(data, "{command}{} {}", number(corner.x), number(corner.y));
        }
        if contour.closed && !run.is_empty() {
            data.push('Z');
        }
    }
    data
}

/// Corners at `time` of the outline moving through `outlines`, sorted by time, the first holding
/// before it and the last after it, `None` without outlines.
pub(crate) fn outline_at(outlines: &[Outline], time: f64) -> Option<Vec<Point>> {
    let first = outlines.first()?;
    if time <= first.time {
        return Some(first.corners.clone());
    }
    for pair in outlines.windows(2) {
        let (from, to) = (&pair[0], &pair[1]);
        if time < to.time {
            let progress = (time - from.time) / (to.time - from.time);
            return Some(
                from.corners
                    .iter()
                    .zip(&to.corners)
                    .map(|(start, end)| {
                        Point::new(
                            start.x + (end.x - start.x) * progress,
                            start.y + (end.y - start.y) * progress,
                        )
                    })
                    .collect(),
            );
        }
    }
    outlines.last().map(|last| last.corners.clone())
}

/// Which stroke factors of the elements around an element the stroke widths drawn inside it take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Strokes {
    /// Those the element around it takes.
    #[default]
    Inherited,
    /// Every one, so a zoom around it leaves its strokes at their width on the screen.
    Kept,
    /// None, so its strokes follow the size it is shown at.
    Sized,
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
    /// Outlines the element, a `<path>`, takes over time, sorted by time, its drawn outline
    /// holding when empty. Before the first the first holds, after the last the last, and between
    /// two each corner moves straight from one to the other.
    pub outlines: Vec<Outline>,
    /// How the corners of every outline split into runs, in order.
    pub contours: Vec<Contour>,
    /// Which stroke factors of the elements around it the stroke widths drawn inside take, its
    /// own taken whatever it holds.
    pub strokes: Strokes,
    /// Curve the element, a `<path>`, draws through points of other elements wherever they are.
    pub connector: Option<Connector>,
    /// Depth of the instances the element holds, when it is a group that gives them their share
    /// of the camera's motion inside the group the camera moves.
    pub depth: Option<f64>,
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
            outlines: Vec::new(),
            contours: Vec::new(),
            strokes: Strokes::Inherited,
            connector: None,
            depth: None,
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

    /// Corners of the outline at `time`, `None` when the element keeps its drawn outline.
    #[must_use]
    pub fn outline_at(&self, time: f64) -> Option<Vec<Point>> {
        outline_at(&self.outlines, time)
    }

    /// Whether the outline changes over time.
    #[must_use]
    pub fn reshapes(&self) -> bool {
        self.outlines
            .windows(2)
            .any(|pair| pair[0].corners != pair[1].corners)
    }

    /// Composed pose at `time`: for each property, every relative channel combined with the
    /// absolute one in force, the last to start by then, the later one on a tie, else the first to
    /// start.
    #[must_use]
    pub fn pose_at(&self, time: f64) -> Pose {
        self.pose_by(|_| Some(time))
    }

    /// Composed pose as [`Track::pose_at`] composes it, each channel read at the time `time_of`
    /// gives it and left out where that is `None`.
    #[must_use]
    pub fn pose_by(&self, time_of: impl Fn(&Channel) -> Option<f64>) -> Pose {
        let mut pose = Pose::default();
        let mut started: [Option<(f64, &Channel, f64)>; Prop::COUNT] = [None; Prop::COUNT];
        let mut first: [Option<(f64, &Channel, f64)>; Prop::COUNT] = [None; Prop::COUNT];
        for channel in &self.channels {
            let Some(time) = time_of(channel) else {
                continue;
            };
            if channel.basis == Basis::Relative {
                let field = pose.field(channel.prop);
                *field = channel.prop.combine(*field, channel.value_at(time));
            } else if let Some(start) = channel.start() {
                let index = channel.prop.index();
                if start <= time && started[index].is_none_or(|(latest, ..)| start >= latest) {
                    started[index] = Some((start, channel, time));
                }
                if first[index].is_none_or(|(earliest, ..)| start < earliest) {
                    first[index] = Some((start, channel, time));
                }
            }
        }
        for (started, first) in started.into_iter().zip(first) {
            if let Some((_, channel, time)) = started.or(first) {
                let field = pose.field(channel.prop);
                *field = channel.prop.combine(*field, channel.value_at(time));
            }
        }
        pose
    }

    /// Channels that can change the composed pose over time: those whose value changes, and
    /// absolute ones that take over from another absolute channel of their property.
    pub fn moving(&self) -> impl Iterator<Item = &Channel> {
        self.channels.iter().filter(|channel| {
            !channel.is_constant()
                || (channel.basis == Basis::Absolute
                    && self.channels.iter().any(|other| {
                        !std::ptr::eq(other, *channel)
                            && other.prop == channel.prop
                            && other.basis == Basis::Absolute
                    }))
        })
    }

    /// Whether the composed pose or the outline changes over time.
    #[must_use]
    pub fn is_animated(&self) -> bool {
        self.moving().next().is_some() || self.reshapes()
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
            .map(|(id, mut track)| {
                for point in track
                    .connector
                    .iter_mut()
                    .flat_map(|connector| &mut connector.points)
                {
                    point.element.insert_str(0, prefix);
                }
                (format!("{prefix}{id}"), track)
            })
            .collect();
    }

    /// Delays every channel and outline by `offset` seconds.
    pub fn shift(&mut self, offset: f64) {
        for track in self.tracks.values_mut() {
            for channel in track.channels.iter_mut().chain(&mut track.poster) {
                channel.shift(offset);
            }
            for outline in &mut track.outlines {
                outline.time += offset;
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
            Basis::Relative,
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
            .push(Channel::constant(Prop::TranslateX, Basis::Relative, 2.0));
        track
            .channels
            .push(Channel::constant(Prop::TranslateX, Basis::Relative, 3.0));
        track
            .channels
            .push(Channel::constant(Prop::Opacity, Basis::Relative, 0.5));
        track
            .channels
            .push(Channel::constant(Prop::Opacity, Basis::Relative, 0.5));
        let pose = track.pose_at(0.0);
        assert_eq!(pose.translate_x, 5.0);
        assert_eq!(pose.opacity, 0.25);
    }

    #[test]
    fn a_constant_absolute_channel_animates_its_property_from_its_key() {
        for prop in [
            Prop::TranslateX,
            Prop::TranslateY,
            Prop::Rotate,
            Prop::ScaleX,
            Prop::ScaleY,
            Prop::SkewX,
            Prop::Opacity,
            Prop::Draw,
            Prop::Stroke,
        ] {
            let mut track = Track::new(Point::default());
            track
                .channels
                .push(Channel::constant(prop, Basis::Absolute, 0.5));
            track.channels.push(Channel::new(
                prop,
                Basis::Absolute,
                vec![Key::new(2.0, 0.25)],
            ));
            assert!(track.is_animated(), "{prop:?}");
            for (time, value) in [(1.0, 0.5), (2.0, 0.25)] {
                assert_eq!(
                    *track.pose_at(time).field(prop),
                    value,
                    "{prop:?} at {time} s"
                );
            }
        }
    }

    #[test]
    fn a_later_absolute_channel_takes_over_while_relative_ones_still_combine() {
        let mut track = Track::new(Point::default());
        for start in [1.0, 3.0] {
            track.channels.push(Channel::new(
                Prop::ScaleY,
                Basis::Absolute,
                vec![
                    Key::new(start, 0.0),
                    Key::new(start + 0.25, 1.0),
                    Key::new(start + 0.5, 0.0),
                ],
            ));
        }
        track
            .channels
            .push(Channel::constant(Prop::ScaleY, Basis::Relative, 2.0));
        for (time, scale) in [(0.0, 0.0), (1.25, 2.0), (2.0, 0.0), (3.25, 2.0), (4.0, 0.0)] {
            assert_eq!(track.pose_at(time).scale_y, scale, "at {time} s");
        }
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
