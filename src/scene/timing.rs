//! How steps play against the steps before them, the step that could start with one it waits
//! for and the step that starts before the viewer took in the one before it.

use std::collections::BTreeSet;

use super::lights::LIGHT;
use super::pacing::{HOLD, Node, RATE, SLACK, UNSEEN};
use super::{CAMERA, Compositor, FLIPPED, Slot, StepSpec, UNFLIPPED, shown_bounds};
use crate::camera;
use crate::diagnostic::{DiagnosticCode, Severity};
use crate::geom::Rect;
use crate::scene::Allowances;
use crate::timeline::{Prop, Timeline};

/// Element ids and properties each of `count` steps, by position, drives in `timeline`.
pub(super) fn driven(timeline: &Timeline, count: usize) -> Vec<BTreeSet<(&str, Prop)>> {
    let mut driven = vec![BTreeSet::new(); count];
    for (id, track) in &timeline.tracks {
        for channel in &track.channels {
            if let Some(step) = channel.step {
                driven[step].insert((id.as_str(), channel.prop));
            }
        }
    }
    driven
}

/// Opacity node `index` of `nodes` shows at `time`, its own times that of every element around
/// it, a turnover leaving it as shown as before it turned.
fn shade(nodes: &[Node<'_>], mut index: usize, time: f64) -> f64 {
    let mut shade = 1.0;
    loop {
        let node = &nodes[index];
        shade *= match node.track {
            Some((id, _)) if id.ends_with(UNFLIPPED) => 1.0,
            Some((_, track)) => track.pose_at(time).opacity,
            None => node.opacity,
        };
        match node.parent {
            Some(parent) => index = parent,
            None => return shade,
        }
    }
}

/// Whether node `index` of `nodes` lies in the mirrored copy a turnover draws of a part.
fn flipped(nodes: &[Node<'_>], mut index: usize) -> bool {
    loop {
        let node = &nodes[index];
        if node.track.is_some_and(|(id, _)| id.ends_with(FLIPPED)) {
            return true;
        }
        match node.parent {
            Some(parent) => index = parent,
            None => return false,
        }
    }
}

impl Compositor<'_> {
    /// Box on screen that instance `index` sweeps from `start` to `end` seconds of `timeline`.
    fn swept(&self, timeline: &Timeline, index: usize, (start, end): (f64, f64)) -> Rect {
        let pose = |slot: &Slot, time: f64| {
            timeline
                .tracks
                .get(&self.slot_element(slot))
                .map(|track| track.pose_at(time))
                .unwrap_or_default()
        };
        let placed = &self.instances[index];
        let bounds = shown_bounds(&placed.spec, placed.asset.info());
        let at = |time: f64| {
            let place = self.frame(index, time, &pose).affine.apply_rect(&bounds);
            let drift = camera::drift(
                self.shots.at(time),
                self.view_box,
                placed.spec.shown_depth(),
            );
            Rect::new(
                place.x + drift.x,
                place.y + drift.y,
                place.width,
                place.height,
            )
        };
        self.sample_times(RATE)
            .into_iter()
            .filter(|time| (start..=end).contains(time))
            .chain([end])
            .fold(at(start), |swept, time| swept.union(&at(time)))
    }

    /// Whether instance `first` carries instance `second` or `second` carries `first`.
    fn rides(&self, first: usize, second: usize) -> bool {
        self.carriers(first).contains(&Slot::Root(second))
            || self.carriers(second).contains(&Slot::Root(first))
    }

    /// Instances `step` targets.
    fn targeted(&self, step: &StepSpec) -> Vec<usize> {
        step.targets
            .iter()
            .filter_map(|name| {
                self.instances
                    .iter()
                    .rposition(|placed| placed.spec.id == *name)
            })
            .collect()
    }

    /// Whether `second` moves what `first` moves, what carries that or what that carries, so
    /// either plays relative to what the other moves and the eye that follows `first` follows
    /// `second`.
    pub(super) fn followed(&self, first: &StepSpec, second: &StepSpec) -> bool {
        let theirs = self.targeted(second);
        self.targeted(first).into_iter().any(|one| {
            theirs
                .iter()
                .any(|&other| one == other || self.rides(one, other))
        })
    }

    /// Whether steps `first` and `second` of `steps`, by position, can play at once, which is
    /// when they hold one focus, as when either is aesthetic or the eye that follows one follows
    /// the other, when no property of an element is in both of what `driven` holds they drive, and
    /// when every two distinct instances they target carry one another or sweep boxes apart
    /// through their steps.
    fn compatible(
        &self,
        timeline: &Timeline,
        steps: &[(usize, StepSpec)],
        driven: &[BTreeSet<(&str, Prop)>],
        (first, second): (usize, usize),
    ) -> bool {
        let (one, other) = (&steps[first].1, &steps[second].1);
        if !(one.aesthetic || other.aesthetic || self.followed(one, other))
            || !driven[first].is_disjoint(&driven[second])
        {
            return false;
        }
        let theirs = self.targeted(other);
        self.targeted(one).into_iter().all(|mine| {
            theirs.iter().all(|&their| {
                mine == their
                    || self.rides(mine, their)
                    || !self
                        .swept(timeline, mine, (one.start, one.end))
                        .intersects(&self.swept(timeline, their, (other.start, other.end)))
            })
        })
    }

    /// Notes every step of `steps` that waits for the steps before it to end though it could
    /// start with them, each driving what `timeline` shows.
    pub(super) fn check_waiting(&mut self, timeline: &Timeline, steps: &[(usize, StepSpec)]) {
        let driven = driven(timeline, steps.len());
        let moves = |position: usize| {
            !matches!(steps[position].1.animation.as_str(), HOLD | CAMERA | LIGHT)
        };
        let mut found = Vec::new();
        for (waiting, (index, step)) in steps.iter().enumerate() {
            let alone = steps.iter().filter(|(other, _)| other == index).count() == 1;
            if driven[waiting].is_empty() || !alone {
                continue;
            }
            let awaited: Vec<usize> = (0..steps.len())
                .filter(|&other| {
                    other != waiting
                        && moves(other)
                        && (step.start - SLACK..=step.start + SLACK).contains(&steps[other].1.end)
                })
                .collect();
            let Some(&latest) = awaited
                .iter()
                .max_by(|&&one, &&other| steps[one].1.start.total_cmp(&steps[other].1.start))
            else {
                continue;
            };
            let from = steps[latest].1.start;
            let to = from + step.end - step.start;
            if from >= step.start - SLACK {
                continue;
            }
            let fits = (0..steps.len())
                .filter(|&other| {
                    other != waiting
                        && moves(other)
                        && steps[other].1.start < to - SLACK
                        && steps[other].1.end > from + SLACK
                })
                .chain(awaited.iter().copied())
                .all(|other| {
                    !driven[other].is_empty()
                        && self.compatible(timeline, steps, &driven, (waiting, other))
                });
            if fits {
                found.push((waiting, latest, from));
            }
        }
        for (waiting, latest, from) in found {
            let (index, step) = &steps[waiting];
            let location = self.location(
                step.targets.first().map(String::as_str),
                Some((step.start, step.end)),
            );
            self.diagnose(
                DiagnosticCode::Waiting,
                Severity::Note,
                format!(
                    "step {index} waits for step {} to end though it could start with it at {from:.2} s",
                    steps[latest].0
                ),
                location,
            );
        }
    }

    /// Characters of the text `step` brings into view on what it moves, among `nodes`.
    fn shown_characters(&self, nodes: &[Node<'_>], step: &StepSpec) -> usize {
        let targeted = self.targeted(step);
        let moved = |mut index: usize| loop {
            let node = &nodes[index];
            if let Some(instance) = node.instance
                && targeted
                    .iter()
                    .any(|&target| target == instance || self.rides(target, instance))
            {
                return true;
            }
            match node.parent {
                Some(parent) => index = parent,
                None => return false,
            }
        };
        (0..nodes.len())
            .filter(|&index| {
                nodes[index].characters > 0
                    && !flipped(nodes, index)
                    && shade(nodes, index, step.start) <= UNSEEN
                    && shade(nodes, index, step.end) > UNSEEN
                    && moved(index)
            })
            .map(|index| nodes[index].characters)
            .sum()
    }

    /// Warns of every step of `steps` that starts before the grace `allowances` grant after a
    /// step that tells something has passed, each driving what `timeline` shows.
    pub(super) fn check_rushed(
        &mut self,
        timeline: &Timeline,
        steps: &[(usize, StepSpec)],
        allowances: Allowances,
    ) {
        let driven = driven(timeline, steps.len());
        let (nodes, _) = self.tree(timeline);
        let tells = |position: usize| {
            let step = &steps[position].1;
            !step.aesthetic && step.animation != HOLD
        };
        let owes = |position: usize| {
            tells(position)
                && (!driven[position].is_empty() || steps[position].1.animation == CAMERA)
        };
        let reading = |characters: usize| {
            if characters == 0 {
                return 0.0;
            }
            let characters = u32::try_from(characters).map_or(f64::INFINITY, f64::from);
            libm::fmaximum_num(
                characters / allowances.reading_speed,
                allowances.least_reading.as_secs_f64(),
            )
        };
        let mut found = Vec::new();
        for (next, (index, step)) in steps.iter().enumerate() {
            if !owes(next) {
                continue;
            }
            let worst = (0..steps.len())
                .filter(|&before| {
                    before != next
                        && owes(before)
                        && steps[before].0 != *index
                        && steps[before].1.end <= step.start + SLACK
                })
                .filter_map(|before| {
                    let ended = &steps[before].1;
                    let reflex = if step.animation != CAMERA && self.followed(ended, step) {
                        allowances.followed_grace
                    } else {
                        allowances.grace
                    };
                    let characters = ended
                        .characters
                        .unwrap_or_else(|| self.shown_characters(&nodes, ended));
                    let grace = libm::fmaximum_num(reflex.as_secs_f64(), reading(characters));
                    let gap = libm::fmaximum_num(step.start - ended.end, 0.0);
                    (gap < grace - SLACK).then_some((before, gap, grace))
                })
                .max_by(|first, second| (first.2 - first.1).total_cmp(&(second.2 - second.1)));
            if let Some(rushed) = worst {
                found.push((next, rushed));
            }
        }
        for (next, (before, gap, grace)) in found {
            let (index, step) = &steps[next];
            let location = self.location(
                step.targets.first().map(String::as_str),
                Some((steps[before].1.end, step.start)),
            );
            self.diagnose(
                DiagnosticCode::Rushed,
                Severity::Warning,
                format!(
                    "step {index} starts {gap:.2} s after step {} ends, {:.2} s inside its grace of {grace:.2} s",
                    steps[before].0,
                    grace - gap
                ),
                location,
            );
        }
    }
}
