//! Connectors placed through the tree of a timeline at any time, and the SMIL animation of their
//! path data.

use std::collections::BTreeMap;

use super::Repeat;
use super::minimize::{EXACT, PERCENT_DECIMALS, Precision, kept, number};
use crate::connector::{Connector, Curves, path_data};
use crate::geom::{Affine, Point};
use crate::time::fmt_num;
use crate::timeline::{Prop, Strokes, Timeline, Track};
use crate::xml::Element;

/// Seconds before a key at which the shape it starts from is sampled, so a jump stays a jump.
const BEFORE_KEY: f64 = 1e-6;

/// What maps an element's content units to those of the element around it.
enum Local<'t> {
    Tracked(&'t Track),
    Fixed(Affine),
}

struct Node<'t> {
    parent: Option<usize>,
    local: Local<'t>,
}

/// The elements of a timeline that carry an id, a transform or a track, each below the nearest
/// such element around it.
pub(super) struct Placing<'t> {
    nodes: Vec<Node<'t>>,
    ids: BTreeMap<&'t str, usize>,
}

impl<'t> Placing<'t> {
    /// The tree of `timeline`, `None` when no track of it draws a connector.
    pub(super) fn of(timeline: &'t Timeline) -> Option<Self> {
        timeline
            .tracks
            .values()
            .any(|track| track.connector.is_some())
            .then(|| {
                let mut placing = Self {
                    nodes: Vec::new(),
                    ids: BTreeMap::new(),
                };
                placing.add(&timeline.root, None, &timeline.tracks);
                placing
            })
    }

    fn add(
        &mut self,
        element: &'t Element,
        parent: Option<usize>,
        tracks: &'t BTreeMap<String, Track>,
    ) {
        let id = element.id();
        let local = match id.and_then(|id| tracks.get(id)) {
            Some(track) => Some(Local::Tracked(track)),
            None => element
                .get("transform")
                .and_then(Affine::parse)
                .filter(|transform| *transform != Affine::default())
                .map(Local::Fixed),
        };
        let here = match local {
            Some(local) => {
                self.nodes.push(Node { parent, local });
                Some(self.nodes.len() - 1)
            }
            None if parent.is_none() || id.is_some() => {
                self.nodes.push(Node {
                    parent,
                    local: Local::Fixed(Affine::default()),
                });
                Some(self.nodes.len() - 1)
            }
            None => parent,
        };
        if let (Some(id), Some(here)) = (id, here) {
            self.ids.insert(id, here);
        }
        for child in element.elements() {
            self.add(child, here, tracks);
        }
    }

    /// Nodes from the root down to `node`.
    fn path(&self, node: usize) -> Vec<usize> {
        let mut path = vec![node];
        let mut current = node;
        while let Some(parent) = self.nodes[current].parent {
            path.push(parent);
            current = parent;
        }
        path.reverse();
        path
    }

    fn local(&self, node: usize, time: f64) -> Affine {
        match &self.nodes[node].local {
            Local::Tracked(track) => track
                .to_parent
                .then(&track.pose_at(time).affine_along(track.pivot, track.axis)),
            Local::Fixed(transform) => *transform,
        }
    }

    fn fold(&self, nodes: &[usize], time: f64) -> Affine {
        nodes.iter().fold(Affine::default(), |outer, &node| {
            outer.then(&self.local(node, time))
        })
    }

    /// The connector track `track` gives element `id`, placed in the tree, `None` when it has none
    /// or the tree lacks an element it reaches.
    pub(super) fn join(&self, id: &str, track: &'t Track) -> Option<Joined<'t>> {
        let connector = track.connector.as_ref()?;
        let path = self.path(*self.ids.get(id)?);
        let points = connector
            .points
            .iter()
            .map(|point| {
                let reached = self.path(*self.ids.get(point.element.as_str())?);
                let shared = path
                    .iter()
                    .zip(&reached)
                    .take_while(|(first, second)| first == second)
                    .count();
                Some((reached[shared..].to_vec(), shared))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Joined {
            connector,
            track,
            path,
            points,
        })
    }
}

/// A connector placed in the tree of its timeline.
pub(super) struct Joined<'t> {
    connector: &'t Connector,
    track: &'t Track,
    /// Nodes from the root down to the connector's element.
    path: Vec<usize>,
    /// For each control point, the nodes from below the last one it shares with [`Self::path`]
    /// down to its element, and how many it shares.
    points: Vec<(Vec<usize>, usize)>,
}

impl Joined<'_> {
    /// Control points at `time` in the units the connector is drawn in, `None` when its element
    /// flattens them.
    fn places(&self, placing: &Placing<'_>, time: f64) -> Option<Vec<Point>> {
        let mut outers: BTreeMap<usize, Affine> = BTreeMap::new();
        self.connector
            .points
            .iter()
            .zip(&self.points)
            .map(|(point, (reached, shared))| {
                let outer = if let Some(outer) = outers.get(shared) {
                    *outer
                } else {
                    let outer = placing.fold(&self.path[*shared..], time).inverse()?;
                    outers.insert(*shared, outer);
                    outer
                };
                let place = outer.then(&placing.fold(reached, time)).apply(point.at);
                Some(Point::new(
                    place.x + point.offset.x,
                    place.y + point.offset.y,
                ))
            })
            .collect()
    }

    /// Factor its widths take at `time`, as stroke widths inside its element take it.
    fn stroke(&self, placing: &Placing<'_>, time: f64) -> f64 {
        let (mut around, mut taken) = (1.0, 1.0);
        for &node in &self.path {
            let Local::Tracked(track) = &placing.nodes[node].local else {
                continue;
            };
            match track.strokes {
                Strokes::Inherited => {}
                Strokes::Kept => taken = around,
                Strokes::Sized => taken = 1.0,
            }
            if track
                .channels
                .iter()
                .any(|channel| channel.prop == Prop::Stroke)
            {
                let factor = track.pose_at(time).stroke;
                around *= factor;
                taken *= factor;
            }
        }
        taken
    }

    /// Its shape at `time`, `None` when its element flattens it.
    pub(super) fn curves(&self, placing: &Placing<'_>, time: f64) -> Option<Curves> {
        self.cut(placing, time, 0)
    }

    /// Its shape at `time` in at least `dashes` dashes when it is dashed, `None` when its element
    /// flattens it.
    fn cut(&self, placing: &Placing<'_>, time: f64, dashes: usize) -> Option<Curves> {
        let places = self.places(placing, time)?;
        Some(self.connector.curves(
            &places,
            self.track.pose_at(time).draw,
            self.stroke(placing, time),
            dashes,
        ))
    }

    /// Times of the keys of every track its shape follows.
    fn key_times<'p>(&'p self, placing: &'p Placing<'_>) -> impl Iterator<Item = f64> + 'p {
        self.path
            .iter()
            .chain(self.points.iter().flat_map(|(reached, _)| reached))
            .filter_map(|&node| match &placing.nodes[node].local {
                Local::Tracked(track) => Some(*track),
                Local::Fixed(_) => None,
            })
            .chain([self.track])
            .flat_map(Track::moving)
            .flat_map(|channel| channel.keys.iter().map(|key| key.time))
    }

    /// `<animate>` of its path data over `duration` seconds, sampled `sample_rate` times a second
    /// and at every key it follows, leaving out what the samples around reproduce within
    /// `precision` and what it holds while hidden, `None` when it keeps one shape while shown.
    pub(super) fn animation(
        &self,
        placing: &Placing<'_>,
        (duration, sample_rate): (f64, f64),
        precision: &Precision,
        repeat: Repeat,
    ) -> Option<Element> {
        if duration <= 0.0 {
            return None;
        }
        let steps = (duration * sample_rate).ceil().clamp(1.0, 1e6);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number clamped to 1..=1e6"
        )]
        let count = steps as u32;
        let mut times: Vec<f64> = (0..=count)
            .map(|step| duration * f64::from(step) / f64::from(count))
            .collect();
        for time in self.key_times(placing) {
            if time > 0.0 && time < duration {
                times.extend([time - BEFORE_KEY, time]);
            }
        }
        times.sort_by(f64::total_cmp);
        times.dedup_by(|later, earlier| *later - *earlier < 1e-9);
        let mut sampled: Vec<Option<Curves>> = times
            .iter()
            .map(|&time| {
                (self.track.pose_at(time).opacity > 0.0)
                    .then(|| self.curves(placing, time))
                    .flatten()
            })
            .collect();
        let paths = sampled.iter().flatten().map(|curves| curves.paths).max()?;
        for (sample, &time) in sampled.iter_mut().zip(&times) {
            if sample.as_ref().is_some_and(|curves| curves.paths < paths) {
                *sample = self.cut(placing, time, paths);
            }
        }
        let sampled: Vec<Option<Vec<Point>>> = sampled
            .into_iter()
            .map(|curves| curves.map(|curves| curves.points))
            .collect();
        let shapes = shown(&sampled)?;
        let last = shapes.len() - 1;
        let changing: Vec<usize> = (0..shapes.len())
            .filter(|&index| {
                index == 0
                    || index == last
                    || shapes[index] != shapes[index - 1]
                    || shapes[index] != shapes[index + 1]
            })
            .collect();
        let written: Vec<(f64, String)> = kept(
            changing.len(),
            |_| true,
            |first, index, last| {
                let (first, index, last) = (changing[first], changing[index], changing[last]);
                let progress = (times[index] - times[first]) / (times[last] - times[first]);
                let drawn = shapes[first].iter().zip(shapes[last]).map(|(from, to)| {
                    Point::new(
                        from.x + (to.x - from.x) * progress,
                        from.y + (to.y - from.y) * progress,
                    )
                });
                precision.traces(drawn, shapes[index])
            },
        )
        .into_iter()
        .map(|index| {
            let index = changing[index];
            (
                times[index] / duration,
                path_data(
                    shapes[index],
                    paths,
                    self.connector.fill.is_some(),
                    |value| number(value, precision.length),
                ),
            )
        })
        .collect();
        if written.windows(2).all(|pair| pair[0].1 == pair[1].1) {
            return None;
        }
        Some(animate(&written, duration, repeat))
    }
}

/// The shape each sample shows, a hidden one taking that of the next shown sample, or else of the
/// last, so a browser that starts showing it a frame early or late draws the right shape. `None`
/// when no sample is shown.
fn shown(sampled: &[Option<Vec<Point>>]) -> Option<Vec<&[Point]>> {
    let mut shown_at: Vec<Option<usize>> = vec![None; sampled.len()];
    let mut next = None;
    for (index, sample) in sampled.iter().enumerate().rev() {
        if sample.is_some() {
            next = Some(index);
        }
        shown_at[index] = next;
    }
    let mut previous = None;
    for (index, sample) in sampled.iter().enumerate() {
        if sample.is_some() {
            previous = Some(index);
        }
        shown_at[index] = shown_at[index].or(previous);
    }
    shown_at
        .iter()
        .map(|shown| sampled[(*shown)?].as_deref())
        .collect()
}

/// `<animate>` of path data taking each of `written` at its share of `duration` seconds, with as
/// many decimals in its key times as keep them apart.
fn animate(written: &[(f64, String)], duration: f64, repeat: Repeat) -> Element {
    let mut decimals = EXACT + 2;
    while decimals < PERCENT_DECIMALS + 2
        && written
            .windows(2)
            .any(|pair| number(pair[0].0, decimals) == number(pair[1].0, decimals))
    {
        decimals += 1;
    }
    let key_times: Vec<String> = written
        .iter()
        .map(|(time, _)| number(*time, decimals))
        .collect();
    let values: Vec<&str> = written.iter().map(|(_, data)| data.as_str()).collect();
    let animate = Element::new("animate")
        .with("attributeName", "d")
        .with("values", values.join(";"))
        .with("keyTimes", key_times.join(";"))
        .with("dur", format!("{}s", fmt_num(duration)))
        .with("calcMode", "linear");
    match repeat {
        Repeat::Infinite => animate.with("repeatCount", "indefinite"),
        Repeat::Once => animate.with("fill", "freeze"),
    }
}
