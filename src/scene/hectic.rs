//! Scenes too hectic to follow, a step too short to see, a drawing too fast to track and two
//! steps on instances apart playing at once.

use std::collections::BTreeMap;

use super::lights::LIGHT;
use super::pacing::{HOLD, Node, RATE, SLACK, Told, UNSEEN, pose_nodes};
use super::timing::driven;
use super::{CAMERA, Compositor, StepSpec, is_overlay_id};
use crate::animation::AnimationKind;
use crate::asset::outline_points;
use crate::diagnostic::{DiagnosticCode, Severity};
use crate::geom::{Affine, Point, Rect, convex_hull};
use crate::scene::Allowances;
use crate::timeline::{Prop, Timeline};

/// Seconds over which the eye takes in how fast something moves.
const GLANCE: f64 = 0.1;

/// Properties whose change in no time makes what they pose jump on screen.
const JUMPS: [Prop; 6] = [
    Prop::TranslateX,
    Prop::TranslateY,
    Prop::Rotate,
    Prop::ScaleX,
    Prop::ScaleY,
    Prop::SkewX,
];

/// Whether `step` tells something, so the eye has to follow it.
fn tells(step: &StepSpec) -> bool {
    !step.aesthetic && step.animation != HOLD
}

impl Compositor<'_> {
    /// Warns of every step of `steps` that tells something in less time than `allowances` let
    /// the eye follow, a step taking no time only when it makes something jump, each driving
    /// what `timeline` shows, once for each step of the scene.
    pub(super) fn check_brief(
        &mut self,
        timeline: &Timeline,
        steps: &[(usize, StepSpec)],
        allowances: Allowances,
    ) {
        let driven = driven(timeline, steps.len());
        let least = allowances.least_step.as_secs_f64();
        let mut found: BTreeMap<usize, usize> = BTreeMap::new();
        for (position, (index, step)) in steps.iter().enumerate() {
            let length = step.end - step.start;
            let camera = step.animation == CAMERA;
            let shows = if length > SLACK {
                camera || !driven[position].is_empty()
            } else {
                camera
                    || driven[position]
                        .iter()
                        .any(|(_, prop)| JUMPS.contains(prop))
            };
            if !tells(step) || !shows || length >= least - SLACK {
                continue;
            }
            let shortest = found.entry(*index).or_insert(position);
            let kept = &steps[*shortest].1;
            if length < kept.end - kept.start {
                *shortest = position;
            }
        }
        for (index, position) in found {
            let step = &steps[position].1;
            let length = step.end - step.start;
            let location = self.location(
                step.targets.first().map(String::as_str),
                Some((step.start, step.end)),
            );
            self.diagnose(
                DiagnosticCode::Brief,
                Severity::Warning,
                format!(
                    "step {index} lasts {length:.2} s, {:.2} s under the least of {least:.2} s",
                    least - length
                ),
                location,
            );
        }
    }

    /// Warns of every two steps of `steps` that tell something on instances holding no focus in
    /// common and play at once for longer than the handoff `allowances` grant, each driving what
    /// `timeline` shows, once for each two steps of the scene.
    pub(super) fn check_crowded(
        &mut self,
        timeline: &Timeline,
        steps: &[(usize, StepSpec)],
        allowances: Allowances,
    ) {
        let driven = driven(timeline, steps.len());
        let handoff = allowances.handoff.as_secs_f64();
        let focus = |position: usize| {
            let step = &steps[position].1;
            tells(step)
                && !driven[position].is_empty()
                && !matches!(step.animation.as_str(), CAMERA | LIGHT)
        };
        let mut found: BTreeMap<(usize, usize), (f64, usize, usize)> = BTreeMap::new();
        for (first, (one_index, one)) in steps.iter().enumerate() {
            if !focus(first) {
                continue;
            }
            for (second, (other_index, other)) in steps.iter().enumerate().skip(first + 1) {
                let overlap = libm::fminimum_num(one.end, other.end)
                    - libm::fmaximum_num(one.start, other.start);
                if !focus(second)
                    || one_index == other_index
                    || overlap <= handoff + SLACK
                    || self.followed(one, other)
                {
                    continue;
                }
                let pair = (*one_index.min(other_index), *one_index.max(other_index));
                let longest = found.entry(pair).or_insert((overlap, first, second));
                if overlap > longest.0 {
                    *longest = (overlap, first, second);
                }
            }
        }
        for ((one_index, other_index), (overlap, first, second)) in found {
            let (one, other) = (&steps[first].1, &steps[second].1);
            let location = self.location(
                one.targets.first().map(String::as_str),
                Some((
                    libm::fmaximum_num(one.start, other.start),
                    libm::fminimum_num(one.end, other.end),
                )),
            );
            self.diagnose(
                DiagnosticCode::Crowded,
                Severity::Warning,
                format!(
                    "steps {one_index} and {other_index} play at once on instances apart for {overlap:.2} s, {:.2} s past the handoff of {handoff:.2} s",
                    overlap - handoff
                ),
                location,
            );
        }
    }

    /// The instance and the hull, in its own units, of what every node of `nodes` draws, for the
    /// nodes of an instance outside the overlays steps of `steps` that indicate draw, since those
    /// tell by being there.
    fn drawings(
        &self,
        nodes: &[Node<'_>],
        steps: &[(usize, StepSpec)],
    ) -> Vec<Option<(usize, Vec<Point>)>> {
        let indicates = |position: usize| {
            self.registry
                .animation(&steps[position].1.animation)
                .is_some_and(|animation| animation.kind() == AnimationKind::Indicator)
        };
        let mut particle = vec![false; nodes.len()];
        for (index, node) in nodes.iter().enumerate() {
            particle[index] = node.parent.is_some_and(|parent| particle[parent])
                || node.track.is_some_and(|(id, track)| {
                    id.rsplit("--").next().is_some_and(is_overlay_id)
                        && track
                            .channels
                            .iter()
                            .any(|channel| channel.step.is_some_and(indicates))
                });
        }
        nodes
            .iter()
            .zip(&particle)
            .map(|(node, &particle)| {
                let instance = node.instance.filter(|_| !particle)?;
                let mut hull: Vec<Point> = node
                    .element
                    .elements()
                    .flat_map(|child| outline_points(child, Affine::default()))
                    .collect();
                convex_hull(&mut hull);
                (!hull.is_empty()).then_some((instance, hull))
            })
            .collect()
    }

    /// Warns of every instance a drawing of which `timeline` shows crossing the screen faster,
    /// over any glance, than `allowances` let the eye track, moved as `told` tells it, the
    /// glances holding the instant of a step of `steps` taking no time left to `Brief` and the
    /// overlays indicator steps draw left out.
    pub(super) fn check_speeding(
        &mut self,
        timeline: &Timeline,
        steps: &[(usize, StepSpec)],
        told: &Told<'_>,
        allowances: Allowances,
    ) {
        let top = allowances.top_speed;
        if top.is_infinite() {
            return;
        }
        let (nodes, _) = self.tree(timeline);
        let drawn = self.drawings(&nodes, steps);
        let times = self.sample_times(RATE);
        let instants: Vec<f64> = steps
            .iter()
            .filter(|(_, step)| step.end - step.start <= SLACK)
            .map(|(_, step)| step.start)
            .collect();
        let (mut worlds, mut posing) = (Vec::new(), Vec::new());
        let placed: Vec<Vec<Option<Affine>>> = times
            .iter()
            .map(|&time| {
                pose_nodes(&nodes, told, time, &mut worlds, &mut posing);
                worlds
                    .iter()
                    .map(|&(world, shade)| (shade > UNSEEN).then_some(world))
                    .collect()
            })
            .collect();
        let view = self.view_box;
        let shown = |world: &Affine, hull: &[Point]| {
            Rect::from_points(hull.iter().map(|&point| world.apply(point)))
                .is_some_and(|reach| reach.intersects(&view))
        };
        let mut worst: BTreeMap<usize, (f64, f64, f64)> = BTreeMap::new();
        for (start, &from) in times.iter().enumerate() {
            let Some(end) = times[start + 1..]
                .iter()
                .position(|&time| time - from >= GLANCE - SLACK)
                .map(|ahead| start + 1 + ahead)
            else {
                break;
            };
            let to = times[end];
            if instants
                .iter()
                .any(|&instant| instant > from - SLACK && instant < to + SLACK)
            {
                continue;
            }
            for (node, drawn) in drawn.iter().enumerate() {
                let (Some((instance, hull)), Some(before), Some(after)) =
                    (drawn, placed[start][node], placed[end][node])
                else {
                    continue;
                };
                if !shown(&before, hull) && !shown(&after, hull) {
                    continue;
                }
                let travel = hull
                    .iter()
                    .map(|&point| before.apply(point).distance(after.apply(point)))
                    .fold(0.0, libm::fmaximum_num);
                let speed = travel / (to - from) / view.width;
                if speed <= top + SLACK {
                    continue;
                }
                let span = worst.entry(*instance).or_insert((speed, from, to));
                *span = (
                    libm::fmaximum_num(span.0, speed),
                    libm::fminimum_num(span.1, from),
                    libm::fmaximum_num(span.2, to),
                );
            }
        }
        for (instance, (peak, from, to)) in worst {
            let id = self.instances[instance].spec.id.clone();
            let location = self.location(Some(&id), Some((from, to)));
            self.diagnose(
                DiagnosticCode::Speeding,
                Severity::Warning,
                format!(
                    "{id} crosses the screen at {peak:.2} view widths a second, over the allowance of {top:.2}"
                ),
                location,
            );
        }
    }
}
