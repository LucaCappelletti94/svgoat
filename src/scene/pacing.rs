//! Rests and recurrences, the stretches in which a scene shows nothing new.

use std::collections::BTreeMap;

use super::lights::LIGHT;
use super::{
    CAMERA, Compositor, Slot, StepSpec, extract_id, is_empty_params, mix_id, shown_bounds,
    surface_id,
};
use crate::camera::CAMERA_ID;
use crate::diagnostic::{BuildError, DiagnosticCode, Severity};
use crate::geom::Affine;
use crate::scene::Allowances;
use crate::timeline::{Channel, Pose, Timeline, Track};
use crate::xml::Element;

/// Step stating that the time it spans is meant to be read, so the scene may rest or recur there.
pub(super) const HOLD: &str = "hold";

/// Pictures read per second.
pub(super) const RATE: f64 = 30.0;

/// Fraction of the frame's width within which two places on screen are the same.
const PLACE: f64 = 1e-3;

/// Degrees within which two turns or skews are the same.
const TURN: f64 = 0.2;

/// Difference within which two scale factors are the same.
const SCALE: f64 = 2e-3;

/// Difference within which two opacities, drawn fractions or stroke factors are the same.
const SHADE: f64 = 1e-2;

/// Fraction of the frame's width within which what the model moves lies where it comes to rest.
const SETTLED_PLACE: f64 = 0.02;

/// Degrees within which what the model turns lies as it comes to rest.
const SETTLED_TURN: f64 = 2.0;

/// Difference within which what the model scales is as large as it comes to rest.
const SETTLED_SCALE: f64 = 0.02;

/// Difference within which what the model fades shows as it comes to rest.
const SETTLED_SHADE: f64 = 0.05;

/// Fraction of the amount a liquid comes to hold within which it holds that amount.
const SETTLED_AMOUNT: f64 = 0.02;

/// Opacity at or under which nothing shows.
pub(super) const UNSEEN: f64 = 0.01;

/// Number of measures of a pose, each in units of its tolerance.
const POSE_MEASURES: usize = 9;

/// Seconds within which two instants are the same.
pub(super) const SLACK: f64 = 1e-6;

/// The tolerance within which measure `measure` of a track lies as it comes to rest, in units
/// of its own tolerance.
fn settling(measure: usize) -> f64 {
    match measure {
        2 | 3 => SETTLED_TURN / TURN,
        4 | 5 => SETTLED_SCALE / SCALE,
        6..POSE_MEASURES => SETTLED_SHADE / SHADE,
        _ => SETTLED_PLACE / PLACE,
    }
}

/// Measures of `pose`, each in units of its tolerance, `outer` being the units of place in one of
/// the units it moves in.
fn pose_measures(pose: &Pose, outer: f64) -> [f64; POSE_MEASURES] {
    [
        pose.translate_x * outer,
        pose.translate_y * outer,
        pose.rotate / TURN,
        pose.skew_x / TURN,
        pose.scale_x / SCALE,
        pose.scale_y / SCALE,
        pose.opacity / SHADE,
        pose.draw / SHADE,
        pose.stroke / SHADE,
    ]
}

/// How far what the model makes of a track has got at each time.
#[derive(Debug, Clone, Copy)]
enum Clock<'s> {
    /// As far as the time, up to the instant it comes to rest.
    Until(f64),
    /// As far as the time inside the spans, sorted and apart, and as far as the end of the last
    /// span passed outside them.
    Within(&'s [(f64, f64)]),
}

impl Clock<'_> {
    fn at(self, time: f64) -> f64 {
        match self {
            Self::Until(rested) => libm::fminimum_num(time, rested),
            Self::Within(spans) => spans
                .iter()
                .take_while(|(start, _)| *start <= time)
                .last()
                .map_or(0.0, |&(_, end)| libm::fminimum_num(end, time)),
        }
    }
}

/// What of a timeline tells.
#[derive(Default)]
pub(super) struct Told<'s> {
    /// Whether each step, by position, only keeps the picture consistent and pleasant, so its
    /// channels tell nothing.
    aesthetic: Vec<bool>,
    /// Clocks of the model-made channels and of the outline of each track whose model-made
    /// motion stops telling at some instant.
    clocks: BTreeMap<&'s str, (Clock<'s>, Clock<'s>)>,
}

impl Told<'_> {
    /// Pose `track`, of id `id`, tells at `time`, and the time its outline tells.
    fn pose(&self, id: &str, track: &Track, time: f64) -> (Pose, f64) {
        let (made, outlined) = self
            .clocks
            .get(id)
            .map_or((time, time), |(made, outlined)| {
                (made.at(time), outlined.at(time))
            });
        let pose = track.pose_by(|channel: &Channel| match channel.step {
            Some(step) if self.aesthetic.get(step).copied().unwrap_or(false) => None,
            Some(_) => Some(time),
            None => Some(made),
        });
        (pose, outlined)
    }
}

/// The first of `count` instants, at least one, the time of each `time` gives, from which on
/// every one is `near`.
fn settled(count: usize, time: impl Fn(usize) -> f64, near: impl Fn(usize) -> bool) -> f64 {
    let first = (0..count)
        .rev()
        .find(|&sample| !near(sample))
        .map_or(0, |far| far + 1);
    time(first.min(count - 1))
}

/// Key of the instance whose liquid track `id`, of a layer of a liquid's surface, draws.
fn liquid_key(id: &str) -> Option<&str> {
    id.strip_suffix(surface_id("").as_str()).or_else(|| {
        [
            ("--mix-", mix_id as fn(&str, usize) -> String),
            ("--extract-", extract_id),
        ]
        .into_iter()
        .find_map(|(marker, layered)| {
            let (key, layer) = id.rsplit_once(marker)?;
            let layer = layer.split_once('-')?.0.parse().ok()?;
            (layered(key, layer) == id).then_some(key)
        })
    })
}

/// An element of the timeline's tree, after the element around it.
pub(super) struct Node<'t> {
    pub(super) parent: Option<usize>,
    /// The id and the track posing it, its own transform and opacity holding when none does.
    pub(super) track: Option<(&'t str, &'t Track)>,
    transform: Affine,
    pub(super) opacity: f64,
    /// Instance whose drawing holds it, for a node with a track.
    pub(super) instance: Option<usize>,
    /// Characters a `text` element shows, none for any other element.
    pub(super) characters: usize,
    /// The element itself.
    pub(super) element: &'t Element,
}

/// Places on screen and shades of `nodes` at `time` as `told` tells it, pushed to `worlds`, and
/// the pose and outline time `told` gives each tracked one, pushed to `posing`.
pub(super) fn pose_nodes(
    nodes: &[Node<'_>],
    told: &Told<'_>,
    time: f64,
    worlds: &mut Vec<(Affine, f64)>,
    posing: &mut Vec<Option<(Pose, f64)>>,
) {
    worlds.clear();
    posing.clear();
    for node in nodes {
        let (outer, shade) = node
            .parent
            .map_or((Affine::default(), 1.0), |parent| worlds[parent]);
        let posed = node.track.map(|(id, track)| told.pose(id, track, time));
        worlds.push(match (node.track, posed) {
            (Some((_, track)), Some((posed, _))) => (
                outer
                    .then(&track.to_parent)
                    .then(&posed.affine_along(track.pivot, track.axis)),
                shade * posed.opacity,
            ),
            _ => (outer.then(&node.transform), shade * node.opacity),
        });
        posing.push(posed);
    }
}

/// The tree of `element` appended to `nodes`, each element below `parent`.
fn flatten<'t>(
    element: &'t Element,
    parent: Option<usize>,
    tracks: &'t BTreeMap<String, Track>,
    nodes: &mut Vec<Node<'t>>,
) {
    let track = element
        .id()
        .and_then(|id| tracks.get(id).map(|track| (id, track)));
    let characters = if element.name == "text" {
        let text = element.text();
        let words = text.split_whitespace();
        words.clone().count().saturating_sub(1)
            + words.map(|word| word.chars().count()).sum::<usize>()
    } else {
        0
    };
    let index = nodes.len();
    nodes.push(Node {
        parent,
        track,
        transform: element
            .get("transform")
            .and_then(Affine::parse)
            .unwrap_or_default(),
        opacity: element
            .get("opacity")
            .and_then(|opacity| opacity.trim().parse().ok())
            .unwrap_or(1.0),
        instance: None,
        characters,
        element,
    });
    for child in element.elements() {
        flatten(child, Some(index), tracks, nodes);
    }
}

/// Whether `track`, of id `id`, moves a group as the camera does.
fn frames(id: &str, track: &Track) -> bool {
    id == CAMERA_ID || track.depth.is_some()
}

/// Measures a track gives each picture, its pose's and two for each corner of its outline.
fn measures(track: &Track) -> usize {
    POSE_MEASURES
        + 2 * track
            .outlines
            .first()
            .map_or(0, |outline| outline.corners.len())
}

/// Measures of every pose and outline a scene shows at each sample, a row a sample, `NaN` where
/// what a track poses does not show.
struct Pictures {
    times: Vec<f64>,
    width: usize,
    values: Vec<f64>,
    /// Whether each column is a turn, the same as itself a full turn on.
    turns: Vec<bool>,
}

impl Pictures {
    fn row(&self, sample: usize) -> &[f64] {
        &self.values[sample * self.width..(sample + 1) * self.width]
    }

    /// `to` less `from` in column `column`, the shortest way round for a turn.
    fn apart(&self, column: usize, from: f64, to: f64) -> f64 {
        let difference = to - from;
        if self.turns[column] {
            let full = 360.0 / TURN;
            difference - full * (difference / full).round()
        } else {
            difference
        }
    }

    /// Whether samples `first` and `second` show the same.
    fn alike(&self, first: usize, second: usize) -> bool {
        let (first, second) = (self.row(first), self.row(second));
        first
            .iter()
            .zip(second)
            .enumerate()
            .all(
                |(column, (&from, &to))| match (from.is_nan(), to.is_nan()) {
                    (true, true) => true,
                    (false, false) => self.apart(column, from, to).abs() <= 1.0,
                    _ => false,
                },
            )
    }

    /// Whether sample `sample` shows what the scene shows on its way from sample `start` to the
    /// next.
    fn passed(&self, sample: usize, start: usize) -> bool {
        let (point, from, to) = (self.row(sample), self.row(start), self.row(start + 1));
        let mut dot = 0.0;
        let mut norm = 0.0;
        for column in 0..self.width {
            let (shown, first, second) = (point[column], from[column], to[column]);
            if shown.is_nan() || first.is_nan() || second.is_nan() {
                if shown.is_nan() && first.is_nan() && second.is_nan() {
                    continue;
                }
                return self.alike(sample, start) || self.alike(sample, start + 1);
            }
            let way = self.apart(column, first, second);
            let off = self.apart(column, first, shown);
            if off < libm::fminimum_num(way, 0.0) - 1.0 || off > libm::fmaximum_num(way, 0.0) + 1.0
            {
                return false;
            }
            dot += off * way;
            norm += way * way;
        }
        let along = if norm > 0.0 {
            (dot / norm).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (0..self.width).all(|column| {
            let (shown, first, second) = (point[column], from[column], to[column]);
            shown.is_nan() || {
                let way = self.apart(column, first, second);
                let off = self.apart(column, first, shown);
                (off - along * way).abs() <= 1.0
            }
        })
    }

    /// Whether sample `sample` shows only what the scene showed before something else showed.
    fn stale(&self, sample: usize) -> bool {
        let Some(elsewhere) = (0..sample)
            .rev()
            .find(|&earlier| !self.alike(earlier, sample))
        else {
            return false;
        };
        (0..elsewhere).any(|start| self.passed(sample, start))
    }

    /// Whether sample `sample` lies as sample `last` does in columns `from` to `to` of the
    /// measures of one track, which start at column `first`, each within the tolerance in which
    /// it comes to rest.
    fn near(&self, sample: usize, last: usize, first: usize, (from, to): (usize, usize)) -> bool {
        let (shown, rested) = (self.row(sample), self.row(last));
        (from..to).all(|column| {
            let (value, rest) = (shown[column], rested[column]);
            match (value.is_nan(), rest.is_nan()) {
                (true, true) => true,
                (false, false) => self.apart(column, rest, value).abs() <= settling(column - first),
                _ => false,
            }
        })
    }

    /// Columns that never change dropped.
    fn varying(self) -> Self {
        let rows = self.times.len();
        let kept: Vec<usize> = (0..self.width)
            .filter(|&column| {
                let first = self.values[column];
                (1..rows).any(|row| {
                    let value = self.values[row * self.width + column];
                    !value.total_cmp(&first).is_eq()
                })
            })
            .collect();
        let values = (0..rows)
            .flat_map(|row| kept.iter().map(move |&column| (row, column)))
            .map(|(row, column)| self.values[row * self.width + column])
            .collect();
        Self {
            width: kept.len(),
            turns: kept.iter().map(|&column| self.turns[column]).collect(),
            values,
            times: self.times,
        }
    }
}

/// Seconds of the stretch from `from` to `to` that `holds`, sorted and apart, span.
fn held(holds: &[(f64, f64)], from: f64, to: f64) -> f64 {
    holds
        .iter()
        .map(|&(start, end)| {
            libm::fmaximum_num(
                libm::fminimum_num(end, to) - libm::fmaximum_num(start, from),
                0.0,
            )
        })
        .sum()
}

/// `spans` sorted and joined where they meet.
fn joined(mut spans: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    spans.sort_by(|first, second| first.0.total_cmp(&second.0));
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(spans.len());
    for (start, end) in spans {
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = libm::fmaximum_num(last.1, end),
            _ => out.push((start, end)),
        }
    }
    out
}

/// A stretch that shows nothing new, with its first and last seconds and how long it counts.
struct Stretch {
    from: f64,
    to: f64,
    length: f64,
}

impl Compositor<'_> {
    /// Records the span of a `hold` step.
    pub(super) fn hold(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        if !step.targets.is_empty() {
            return Err(self.step_error(index, HOLD, "it takes no instance".to_owned()));
        }
        if !is_empty_params(&step.params) {
            return Err(self.step_error(index, HOLD, "it takes no param".to_owned()));
        }
        self.holds.push((step.start, step.end));
        Ok(())
    }

    /// Instance whose drawing holds the element of track `id`, the one with the longest key when
    /// several keys lead it.
    fn track_instance(&self, id: &str) -> Option<usize> {
        self.instances
            .iter()
            .enumerate()
            .filter(|(_, placed)| {
                id.strip_prefix(placed.key.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with("--"))
            })
            .max_by_key(|(_, placed)| placed.key.len())
            .map(|(index, _)| index)
    }

    /// Whether track `id` draws a mark, the shine or the shade lights cast on an instance.
    fn marked(&self, id: &str) -> bool {
        self.track_instance(id).is_some_and(|instance| {
            let marks = &self.instances[instance].asset.info().marks;
            id.split("--")
                .any(|segment| marks.iter().any(|mark| mark.id == segment))
        })
    }

    /// The elements of `timeline`, its definitions below the camera, each tracked one with the
    /// instance whose drawing holds it, and, for each instance drawn under the camera, the place
    /// among them of the innermost group the camera moves that holds it.
    pub(super) fn tree<'t>(&self, timeline: &'t Timeline) -> (Vec<Node<'t>>, Vec<Option<usize>>) {
        let mut nodes = Vec::new();
        flatten(&timeline.root, None, &timeline.tracks, &mut nodes);
        let camera = nodes
            .iter()
            .position(|node| node.track.is_some_and(|(id, _)| id == CAMERA_ID));
        for definition in &timeline.defs {
            flatten(definition, camera, &timeline.tracks, &mut nodes);
        }
        let mut framing: Vec<Option<usize>> = Vec::with_capacity(nodes.len());
        let mut screens: Vec<Option<Option<usize>>> = vec![None; self.instances.len()];
        for (index, node) in nodes.iter_mut().enumerate() {
            let around = node.parent.and_then(|parent| framing[parent]);
            let frames = node.track.is_some_and(|(id, track)| frames(id, track));
            framing.push(if frames { Some(index) } else { around });
            if frames {
                continue;
            }
            node.instance = node.track.and_then(|(id, _)| self.track_instance(id));
            if let Some(instance) = node.instance {
                screens[instance].get_or_insert(around);
            }
        }
        (nodes, screens.into_iter().map(Option::flatten).collect())
    }

    /// What `timeline` shows at every sample as `told` tells it, and the first and the end
    /// column of each track.
    fn pictures<'t>(
        &self,
        timeline: &'t Timeline,
        told: &Told<'_>,
    ) -> (Pictures, Vec<(&'t str, usize, usize)>) {
        let (nodes, screens) = self.tree(timeline);
        let mut columns = Vec::new();
        let mut width = 0;
        let mut turns = Vec::new();
        for (id, track) in nodes.iter().filter_map(|node| node.track) {
            let count = measures(track);
            columns.push((id, width, width + count));
            width += count;
            turns.extend([false, false, true, true]);
            turns.extend(std::iter::repeat_n(false, count - 4));
        }
        let times = self.sample_times(RATE);
        let mut values = Vec::with_capacity(width * times.len());
        let mut worlds: Vec<(Affine, f64)> = Vec::with_capacity(nodes.len());
        let mut posing: Vec<Option<(Pose, f64)>> = Vec::with_capacity(nodes.len());
        let mut framed: Vec<Option<bool>> = vec![None; self.instances.len()];
        let pose = |slot: &Slot, time: f64| {
            timeline
                .tracks
                .get(&self.slot_element(slot))
                .map(|track| track.pose_at(time))
                .unwrap_or_default()
        };
        let view = self.view_box;
        let unit = view.width * PLACE;
        for &time in &times {
            framed.fill(None);
            pose_nodes(&nodes, told, time, &mut worlds, &mut posing);
            let mut in_frame = |instance: usize| {
                *framed[instance].get_or_insert_with(|| {
                    let placed = &self.instances[instance];
                    let screen =
                        screens[instance].map_or_else(Affine::default, |group| worlds[group].0);
                    let scene = self
                        .frame(instance, time, &pose)
                        .affine
                        .apply_rect(&shown_bounds(&placed.spec, placed.asset.info()));
                    screen.apply_rect(&scene).intersects(&view)
                })
            };
            for ((node, &(world, shade)), posed) in nodes.iter().zip(&worlds).zip(&posing) {
                let (Some((_, track)), Some((posed, made))) = (node.track, posed) else {
                    continue;
                };
                if shade <= UNSEEN || node.instance.is_some_and(|instance| !in_frame(instance)) {
                    values.extend(std::iter::repeat_n(f64::NAN, measures(track)));
                    continue;
                }
                let outer = node
                    .parent
                    .map_or_else(Affine::default, |parent| worlds[parent].0)
                    .then(&track.to_parent)
                    .length_scale()
                    / unit;
                values.extend(pose_measures(posed, outer));
                let inner = world.length_scale() / unit;
                if let Some(outline) = track.outline_at(*made) {
                    values.extend(
                        outline
                            .iter()
                            .flat_map(|corner| [corner.x * inner, corner.y * inner]),
                    );
                }
            }
        }
        let pictures = Pictures {
            times,
            width,
            values,
            turns,
        };
        (pictures, columns)
    }

    /// The span of every step of `steps` that tells something and the first columns, among
    /// `columns` of `timeline`, of the tracks it drives.
    fn telling(
        timeline: &Timeline,
        steps: &[(usize, StepSpec)],
        columns: &[(&str, usize, usize)],
    ) -> Vec<((f64, f64), Vec<usize>)> {
        let mut telling: Vec<((f64, f64), Vec<usize>)> = steps
            .iter()
            .map(|(_, step)| ((step.start, step.end), Vec::new()))
            .collect();
        for &(id, first, _) in columns {
            let track = &timeline.tracks[id];
            for channel in &track.channels {
                if let Some(step) = channel.step {
                    let firsts = &mut telling[step].1;
                    if firsts.last() != Some(&first) {
                        firsts.push(first);
                    }
                }
            }
            if id == CAMERA_ID {
                for (position, (_, step)) in steps.iter().enumerate() {
                    if step.animation == CAMERA {
                        telling[position].1.push(first);
                    }
                }
            }
        }
        steps
            .iter()
            .zip(telling)
            .filter(|((_, step), (_, firsts))| !step.aesthetic && !firsts.is_empty())
            .map(|(_, told)| told)
            .collect()
    }

    /// Clock of the surface of the liquid of instance `container`, as far as the time until the
    /// amount it holds stays within its settling tolerance of the amount it comes to hold.
    fn amount_settled(&self, container: usize) -> Clock<'static> {
        let Some(level) = self.liquids.levels.get(&container) else {
            return Clock::Until(0.0);
        };
        let amounts = &level.amounts;
        let most = amounts
            .iter()
            .map(|&(_, amount)| amount)
            .fold(0.0, libm::fmaximum_num);
        let rested = amounts.last().map_or(0.0, |&(_, amount)| amount);
        Clock::Until(settled(
            amounts.len(),
            |sample| amounts[sample].0,
            |sample| (amounts[sample].1 - rested).abs() <= SETTLED_AMOUNT * most,
        ))
    }

    /// What of `timeline` tells, which is the steps of `steps` that are not aesthetic, the camera
    /// and the lights inside the spans of those that move them, and what the model makes until it
    /// comes to rest, `shown` being all of it and `columns` the columns of each track in it.
    fn told<'t>(
        &self,
        timeline: &'t Timeline,
        steps: &[(usize, StepSpec)],
        shown: &Pictures,
        columns: &[(&'t str, usize, usize)],
        camera: &'t [(f64, f64)],
        lights: &'t [(f64, f64)],
    ) -> Told<'t> {
        let last = shown.times.len().saturating_sub(1);
        let coarse = |first: usize, columns: (usize, usize)| {
            Clock::Until(settled(
                shown.times.len(),
                |sample| shown.times[sample],
                |sample| shown.near(sample, last, first, columns),
            ))
        };
        let mut clocks = BTreeMap::new();
        for &(id, start, end) in columns {
            let track = &timeline.tracks[id];
            if track.outlines.is_empty()
                && track.channels.iter().all(|channel| channel.step.is_some())
            {
                continue;
            }
            let pair = if frames(id, track) {
                (Clock::Within(camera), Clock::Within(camera))
            } else if self.marked(id) {
                (Clock::Within(lights), Clock::Within(lights))
            } else {
                let outline = match liquid_key(id)
                    .and_then(|key| self.instances.iter().position(|placed| placed.key == key))
                {
                    Some(container) => self.amount_settled(container),
                    None => coarse(start, (start + POSE_MEASURES, end)),
                };
                (coarse(start, (start, start + POSE_MEASURES)), outline)
            };
            clocks.insert(id, pair);
        }
        Told {
            aesthetic: steps.iter().map(|(_, step)| step.aesthetic).collect(),
            clocks,
        }
    }

    /// Warns of every rest and recurrence of what tells of `timeline`, built from `steps`, lasting
    /// longer than `allowances` and the `hold` steps grant, and of everything it shows moving
    /// faster than they allow.
    pub(super) fn check_pacing(
        &mut self,
        timeline: &Timeline,
        steps: &[(usize, StepSpec)],
        allowances: Allowances,
    ) {
        let (shown, columns) = self.pictures(timeline, &Told::default());
        let spans = |animation: &str| {
            joined(
                steps
                    .iter()
                    .filter(|(_, step)| step.animation == animation && !step.aesthetic)
                    .map(|(_, step)| (step.start, step.end))
                    .collect(),
            )
        };
        let (camera, lights) = (spans(CAMERA), spans(LIGHT));
        let telling = self.told(timeline, steps, &shown, &columns, &camera, &lights);
        self.check_speeding(timeline, steps, &telling, allowances);
        let (told, _) = self.pictures(timeline, &telling);
        let playing = playing(&told, &Self::telling(timeline, steps, &columns));
        let pictures = told.varying();
        let holds = joined(std::mem::take(&mut self.holds));
        let (rests, recurrences) = stretches(&pictures, &playing, &holds);
        let reports = [
            (
                rests,
                allowances.rest,
                DiagnosticCode::Resting,
                "nothing on screen changes",
            ),
            (
                recurrences,
                allowances.recurrence,
                DiagnosticCode::Recurring,
                "the motion shows only pictures shown before",
            ),
        ];
        for (found, allowance, code, what) in reports {
            let allowance = allowance.as_secs_f64();
            for stretch in found {
                let over = stretch.length - allowance;
                if over > SLACK {
                    let location = self.location(None, Some((stretch.from, stretch.to)));
                    self.diagnose(
                        code,
                        Severity::Warning,
                        format!(
                            "{what} for {:.2} s, {over:.2} s over the allowance of {allowance:.2} s",
                            stretch.length
                        ),
                        location,
                    );
                }
            }
        }
    }
}

/// Whether a step of `telling`, each with its span and the first columns of the tracks it
/// drives, plays into each sample of `pictures` from the one before onto a track that shows
/// there.
fn playing(pictures: &Pictures, telling: &[((f64, f64), Vec<usize>)]) -> Vec<bool> {
    let times = &pictures.times;
    (0..times.len())
        .map(|sample| {
            sample > 0
                && telling.iter().any(|((start, end), firsts)| {
                    *start < times[sample]
                        && *end > times[sample - 1]
                        && firsts
                            .iter()
                            .any(|&first| !pictures.row(sample)[first].is_nan())
                })
        })
        .collect()
}

/// The rests and the recurrences of `pictures`, each counting the time `holds` leave of it, no
/// rest holding a sample a telling step plays into, as `playing` holds.
fn stretches(
    pictures: &Pictures,
    playing: &[bool],
    holds: &[(f64, f64)],
) -> (Vec<Stretch>, Vec<Stretch>) {
    let times = &pictures.times;
    let count = times.len();
    let mut rested: Vec<Option<usize>> = vec![None; count];
    let mut rests = Vec::new();
    let mut anchor = 0;
    for sample in 1..=count {
        if playing.get(sample) == Some(&false) && pictures.alike(anchor, sample) {
            continue;
        }
        let last = sample - 1;
        if last > anchor {
            let (from, to) = (times[anchor], times[last]);
            rested[anchor..=last].fill(Some(rests.len()));
            rests.push(Stretch {
                from,
                to,
                length: to - from - held(holds, from, to),
            });
        }
        anchor = sample;
    }
    let mut stale = vec![false; count];
    for sample in 0..count {
        stale[sample] = match rested[sample] {
            Some(rest) if sample > 0 && rested[sample - 1] == Some(rest) => stale[sample - 1],
            _ => pictures.stale(sample),
        };
    }
    let mut recurrences = Vec::new();
    let mut open: Option<Stretch> = None;
    for sample in 0..count.saturating_sub(1) {
        let next = sample + 1;
        let resting = rested[sample].is_some() && rested[sample] == rested[next];
        let both_stale = stale[sample] && stale[next];
        if !both_stale {
            recurrences.extend(open.take());
            continue;
        }
        if resting {
            continue;
        }
        let (from, to) = (times[sample], times[next]);
        let length = to - from - held(holds, from, to);
        match &mut open {
            Some(stretch) => {
                stretch.to = to;
                stretch.length += length;
            }
            None => open = Some(Stretch { from, to, length }),
        }
    }
    recurrences.extend(open);
    (rests, recurrences)
}
