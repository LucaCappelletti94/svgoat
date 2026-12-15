//! Drawings that cover what the viewer must read of another, such as a code.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::pacing::{Node, RATE, SLACK, Told, UNSEEN, pose_nodes};
use super::{Compositor, StepSpec, is_overlay_id};
use crate::animation::Animation;
use crate::asset::{FLATTENING, Paint, outline_points, property, shape_runs, skips_geometry};
use crate::connector::Connector;
use crate::diagnostic::{BuildError, DiagnosticCode, Severity};
use crate::geom::{Affine, Point, Rect, convex_hull};
use crate::mechanics::rig::{inside, near};
use crate::scene::Allowances;
use crate::timeline::{Pose, Timeline, Track};
use crate::xml::{Element, leading_local_url};

const SAMPLES_ACROSS: u32 = 20;

const HIDING_OPACITY: f64 = 0.5;

const CONNECTOR_CHORDS: u32 = 8;

/// Runs of corners, each with whether it closes.
type Runs = Vec<(Vec<Point>, bool)>;

/// What draws a covering shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Coverer {
    /// An instance, by index.
    Instance(usize),
    /// An overlay, by index among those the scene places.
    Overlay(usize),
}

/// A readable mark of an instance, the `read-NAME` group or shape of its drawing.
struct Readable<'t> {
    /// Node of the mark.
    node: usize,
    /// First node past the mark and what it holds, from which on every node is drawn over it.
    after: usize,
    /// Instance whose drawing holds it.
    owner: usize,
    name: &'t str,
    /// Box of its outline in its own units.
    reach: Rect,
    /// Points inside its outline, in its own units, at which what covers it is sampled.
    points: Vec<Point>,
}

/// A shape painted over what the nodes before it draw.
struct Layer<'t> {
    node: usize,
    coverer: Coverer,
    /// Its runs in its own units.
    runs: Runs,
    /// Track whose outlines its runs follow through the scene, absent when they hold still.
    reshaped: Option<&'t Track>,
    /// Connector its path draws, with the node each of its points is fixed in.
    joined: Option<(&'t Connector, Vec<usize>)>,
    /// Opacity of the paint of its inside, zero when it paints none.
    fill: f64,
    /// Half the width of the paint of its outline, in its own units.
    half: f64,
    /// Opacity of the paint of its outline, zero when it paints none.
    stroke: f64,
    /// Regions its paint is confined to, by index.
    clips: Rc<[usize]>,
    /// Spans of the steps that read a code and drive what draws it.
    reading: Rc<[(f64, f64)]>,
}

/// What the scene shows at one instant, its nodes posed as [`pose_nodes`] poses them.
struct Instant<'p> {
    time: f64,
    worlds: &'p [(Affine, f64)],
    posing: &'p [Option<(Pose, f64)>],
    /// Map from the screen to the units of each clip, absent where it flattens.
    clipping: &'p [Option<Affine>],
}

impl Layer<'_> {
    /// Scales the share of each of `points` on the screen that `clear` lets through under what
    /// draws it by the share its paint at `instant` lets through, `mark` boxing the points and
    /// `clips` holding the regions it confines paint to.
    fn hide(
        &self,
        instant: &Instant<'_>,
        clips: &[Clip],
        (points, mark): (&[Point], Rect),
        clear: &mut BTreeMap<Coverer, Vec<f64>>,
    ) {
        let time = instant.time;
        let (to_world, shade) = instant.worlds[self.node];
        let (fill, stroke) = (self.fill * shade, self.stroke * shade);
        if (fill <= UNSEEN && stroke <= UNSEEN)
            || self
                .reading
                .iter()
                .any(|&(start, end)| time >= start - SLACK && time <= end + SLACK)
        {
            return;
        }
        let Some(to_local) = to_world.inverse() else {
            return;
        };
        let reshaped = match &self.joined {
            Some((connector, nodes)) => {
                let places: Vec<Point> = connector
                    .points
                    .iter()
                    .zip(nodes)
                    .map(|(point, &node)| {
                        let place = to_local.apply(instant.worlds[node].0.apply(point.at));
                        Point::new(place.x + point.offset.x, place.y + point.offset.y)
                    })
                    .collect();
                let draw = instant.posing[self.node].map_or(1.0, |(pose, _)| pose.draw);
                let curves = connector.curves(&places, draw, 1.0, 0);
                Some(
                    curves
                        .flattened(CONNECTOR_CHORDS)
                        .into_iter()
                        .map(|run| (run, curves.closed))
                        .collect(),
                )
            }
            None => self.reshaped.and_then(|track| {
                let outlined = instant.posing[self.node].map_or(time, |(_, outlined)| outlined);
                Some(runs_of(track, track.outline_at(outlined)?))
            }),
        };
        let runs = reshaped.as_ref().unwrap_or(&self.runs);
        let Some(local) = reach(runs, self.half) else {
            return;
        };
        if !to_world.apply_rect(&local).intersects(&mark) {
            return;
        }
        let through = clear
            .entry(self.coverer)
            .or_insert_with(|| vec![1.0; points.len()]);
        for (&point, through) in points.iter().zip(through.iter_mut()) {
            let at = to_local.apply(point);
            if at.x < local.x
                || at.x > local.right()
                || at.y < local.y
                || at.y > local.bottom()
                || !self
                    .clips
                    .iter()
                    .all(|&clip| clips[clip].holds(instant.clipping[clip], point))
            {
                continue;
            }
            if fill > UNSEEN && inside(runs.iter().map(|(run, _)| run.as_slice()), at) {
                *through *= 1.0 - fill;
            }
            if stroke > UNSEEN && self.half > 0.0 && near(runs, at, self.half) {
                *through *= 1.0 - stroke;
            }
        }
    }
}

/// The region a `clip-path` confines the paint of a node to.
struct Clip {
    /// Node whose units the region lies in.
    node: usize,
    /// Each shape of the region, with the map from those units to its own and its runs.
    shapes: Vec<(Affine, Runs)>,
}

impl Clip {
    /// Whether `point`, in the units of node `self.node` as `from_world` maps the screen to them,
    /// lies inside, none doing so when that map flattens the region.
    fn holds(&self, from_world: Option<Affine>, point: Point) -> bool {
        from_world.is_some_and(|from_world| {
            let point = from_world.apply(point);
            self.shapes.iter().any(|(to_shape, runs)| {
                inside(
                    runs.iter().map(|(run, _)| run.as_slice()),
                    to_shape.apply(point),
                )
            })
        })
    }
}

/// Runs `corners` split into as `track` splits the corners of its outlines.
fn runs_of(track: &Track, mut corners: Vec<Point>) -> Runs {
    let mut runs = Vec::with_capacity(track.contours.len());
    for contour in &track.contours {
        let rest = corners.split_off(contour.corners.min(corners.len()));
        runs.push((core::mem::replace(&mut corners, rest), contour.closed));
    }
    runs
}

/// The connector `track` draws, with the node of `ids` each of its points is fixed in, absent when
/// it draws none or a point lies in an element `ids` lacks.
fn connector_nodes<'t>(
    track: &'t Track,
    ids: &BTreeMap<&str, usize>,
) -> Option<(&'t Connector, Vec<usize>)> {
    let connector = track.connector.as_ref()?;
    let nodes = connector
        .points
        .iter()
        .map(|point| ids.get(point.element.as_str()).copied())
        .collect::<Option<Vec<usize>>>()?;
    Some((connector, nodes))
}

/// Box of every corner of `runs`, widened by `half` on every side.
fn reach(runs: &Runs, half: f64) -> Option<Rect> {
    Rect::from_points(runs.iter().flat_map(|(run, _)| run.iter().copied())).map(|reach| {
        Rect::new(
            reach.x - half,
            reach.y - half,
            reach.width + 2.0 * half,
            reach.height + 2.0 * half,
        )
    })
}

/// Box of `hull` and the points of a grid across it that lie inside `hull`, absent when none
/// does.
fn sampled(hull: &[Point]) -> Option<(Rect, Vec<Point>)> {
    let reach = Rect::from_points(hull.iter().copied())?;
    let across = f64::from(SAMPLES_ACROSS);
    let points: Vec<Point> = (0..SAMPLES_ACROSS)
        .flat_map(|column| (0..SAMPLES_ACROSS).map(move |row| (column, row)))
        .map(|(column, row)| {
            Point::new(
                reach.x + reach.width * (f64::from(column) + 0.5) / across,
                reach.y + reach.height * (f64::from(row) + 0.5) / across,
            )
        })
        .filter(|&point| inside([hull], point))
        .collect();
    (!points.is_empty()).then_some((reach, points))
}

/// Share of `clear` that lets through less than what [`HIDING_OPACITY`] hides.
fn hidden_share(clear: &[f64]) -> f64 {
    let hidden = clear
        .iter()
        .filter(|&&through| 1.0 - through >= HIDING_OPACITY - 1e-9)
        .count();
    let count = |amount: usize| {
        f64::from(u32::try_from(amount).expect("a mark holds at most a grid of points"))
    };
    count(hidden) / count(clear.len())
}

impl Compositor<'_> {
    /// Fails when an instance may cover an instance the scene lacks.
    fn check_covers(&self) -> Result<(), BuildError> {
        for placed in &self.instances {
            if let Some(covered) = placed.spec.covers.iter().find(|covered| {
                self.instances
                    .iter()
                    .all(|other| other.spec.id != **covered)
            }) {
                return Err(BuildError::UnknownCovered {
                    scene: self.scene.clone(),
                    instance: placed.spec.id.clone(),
                    covered: covered.clone(),
                });
            }
        }
        Ok(())
    }

    /// The readable marks among `nodes`, each with the instance whose drawing holds it.
    fn readables<'t>(&self, nodes: &[Node<'t>], owners: &[Option<Coverer>]) -> Vec<Readable<'t>> {
        let mut readables = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            let element = node.element;
            let (Some(id), Some(Coverer::Instance(owner))) = (element.id(), owners[index]) else {
                continue;
            };
            let placed = &self.instances[owner];
            let Some(name) = id
                .strip_prefix(placed.key.as_str())
                .and_then(|rest| rest.strip_prefix("-read-"))
                .filter(|name| placed.asset.info().reads.iter().any(|read| read == name))
            else {
                continue;
            };
            let mut outline: Vec<Point> = shape_runs(element, FLATTENING)
                .into_iter()
                .flat_map(|(run, _)| run)
                .chain(
                    element
                        .elements()
                        .flat_map(|child| outline_points(child, Affine::default())),
                )
                .collect();
            convex_hull(&mut outline);
            let Some((reach, points)) = sampled(&outline) else {
                continue;
            };
            let after = (index + 1..nodes.len())
                .find(|&later| {
                    let mut above = nodes[later].parent;
                    while let Some(parent) = above {
                        if parent == index {
                            return false;
                        }
                        above = nodes[parent].parent;
                    }
                    true
                })
                .unwrap_or(nodes.len());
            readables.push(Readable {
                node: index,
                after,
                owner,
                name,
                reach,
                points,
            });
        }
        readables
    }

    /// What draws each of `nodes`, the overlay it is or else the instance whose drawing holds
    /// it, absent for what neither draws.
    fn coverers(&self, nodes: &[Node<'_>]) -> Vec<Option<Coverer>> {
        let mut coverers: Vec<Option<Coverer>> = Vec::with_capacity(nodes.len());
        for node in nodes {
            let around = node.parent.and_then(|parent| coverers[parent]);
            let overlay = node
                .element
                .id()
                .and_then(|id| id.rsplit("--").next())
                .filter(|last| is_overlay_id(last))
                .and_then(|last| last["ov".len()..].parse::<usize>().ok())
                .and_then(|layer| {
                    self.overlays
                        .iter()
                        .position(|overlay| overlay.layer == layer)
                })
                .map(Coverer::Overlay);
            coverers.push(overlay.or(node.instance.map(Coverer::Instance)).or(around));
        }
        coverers
    }

    /// The shapes `nodes` paint, each with what draws it as `coverers` gives it, and the regions
    /// their clips confine them to, the spans of the steps of `steps` that read a code and drive
    /// what draws a shape kept with it.
    fn layers<'t>(
        &self,
        nodes: &[Node<'t>],
        coverers: &[Option<Coverer>],
        steps: &[(usize, StepSpec)],
    ) -> (Vec<Layer<'t>>, Vec<Clip>) {
        let reads = |position: usize| {
            self.registry
                .animation(&steps[position].1.animation)
                .is_some_and(Animation::reads)
        };
        let clip_paths: BTreeMap<&str, &Node<'_>> = nodes
            .iter()
            .filter(|node| node.element.name == "clipPath")
            .filter_map(|node| Some((node.element.id()?, node)))
            .collect();
        let mut paints: Vec<Option<Paint>> = Vec::with_capacity(nodes.len());
        let mut confined: Vec<Rc<[usize]>> = Vec::with_capacity(nodes.len());
        let mut reading: Vec<Rc<[(f64, f64)]>> = Vec::with_capacity(nodes.len());
        let mut clips = Vec::new();
        let mut layers = Vec::new();
        let ids: BTreeMap<&str, usize> = nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| Some((node.element.id()?, index)))
            .collect();
        for (index, node) in nodes.iter().enumerate() {
            let element = node.element;
            let around = node
                .parent
                .map_or(Some(Paint::INITIAL), |parent| paints[parent]);
            let paint = around
                .filter(|_| {
                    !skips_geometry(element) && property(element, "display") != Some("none")
                })
                .map(|around| around.inherited(element));
            paints.push(paint);
            let mut regions = node
                .parent
                .map_or_else(|| Rc::from([]), |parent| Rc::clone(&confined[parent]));
            if let Some(source) = property(element, "clip-path")
                .and_then(leading_local_url)
                .and_then(|id| clip_paths.get(id))
                && let Some(clip) = Self::clip(index, source.element)
            {
                regions = regions.iter().copied().chain([clips.len()]).collect();
                clips.push(clip);
            }
            let mut spans = node
                .parent
                .map_or_else(|| Rc::from([]), |parent| Rc::clone(&reading[parent]));
            let own: Vec<(f64, f64)> = node
                .track
                .into_iter()
                .flat_map(|(_, track)| &track.channels)
                .filter_map(|channel| channel.step)
                .filter(|&position| reads(position))
                .map(|position| (steps[position].1.start, steps[position].1.end))
                .collect();
            if !own.is_empty() {
                spans = spans.iter().copied().chain(own).collect();
            }
            if let (Some(paint), Some(coverer)) = (paint, coverers[index])
                && paint.visible
            {
                let filled = paint.fill && element.name != "line";
                let fill = if filled { paint.fill_opacity } else { 0.0 };
                let stroke = if paint.stroke {
                    paint.stroke_opacity
                } else {
                    0.0
                };
                let runs = shape_runs(element, FLATTENING);
                let reshaped = node
                    .track
                    .map(|(_, track)| track)
                    .filter(|track| !track.outlines.is_empty());
                let joined = node
                    .track
                    .and_then(|(_, track)| connector_nodes(track, &ids));
                if (fill > UNSEEN || stroke > UNSEEN)
                    && (!runs.is_empty() || reshaped.is_some() || joined.is_some())
                {
                    layers.push(Layer {
                        node: index,
                        coverer,
                        runs,
                        reshaped,
                        joined,
                        fill,
                        half: libm::fmaximum_num(paint.width, 0.0) / 2.0,
                        stroke,
                        clips: Rc::clone(&regions),
                        reading: Rc::clone(&spans),
                    });
                }
            }
            confined.push(regions);
            reading.push(spans);
        }
        (layers, clips)
    }

    /// The region `clip_path` confines the paint of node `node` to, absent when it is sized to
    /// what it clips or holds what has no outline.
    fn clip(node: usize, clip_path: &Element) -> Option<Clip> {
        if clip_path.get("clipPathUnits") == Some("objectBoundingBox") {
            return None;
        }
        let own = clip_path
            .get("transform")
            .and_then(Affine::parse)
            .unwrap_or_default();
        let shapes = clip_path
            .elements()
            .map(|shape| {
                let to_clip = own.then(
                    &shape
                        .get("transform")
                        .and_then(Affine::parse)
                        .unwrap_or_default(),
                );
                let runs = shape_runs(shape, FLATTENING);
                (!runs.is_empty())
                    .then_some(())
                    .and(to_clip.inverse())
                    .map(|to_shape| (to_shape, runs))
            })
            .collect::<Option<Vec<_>>>()?;
        (!shapes.is_empty()).then_some(Clip { node, shapes })
    }

    /// Warns of every stretch longer than `allowances` grant in which a drawing `timeline` shows
    /// covers more of a readable mark of an instance than they grant, unless the instance drawing
    /// it may cover that one or a step of `steps` that reads a code draws it as it plays.
    ///
    /// # Errors
    ///
    /// [`BuildError::UnknownCovered`] when an instance may cover an instance the scene lacks.
    pub(super) fn check_covered(
        &mut self,
        timeline: &Timeline,
        steps: &[(usize, StepSpec)],
        allowances: Allowances,
    ) -> Result<(), BuildError> {
        self.check_covers()?;
        if self
            .instances
            .iter()
            .all(|placed| placed.asset.info().reads.is_empty())
        {
            return Ok(());
        }
        let (nodes, _) = self.tree(timeline);
        let coverers = self.coverers(&nodes);
        let readables = self.readables(&nodes, &coverers);
        if readables.is_empty() {
            return Ok(());
        }
        let (layers, clips) = self.layers(&nodes, &coverers, steps);
        let times = self.sample_times(RATE);
        let covering = self.covering(&nodes, &readables, (&layers, &clips), &times);
        self.report_covered(&readables, covering, &times, allowances);
        Ok(())
    }

    /// The share of each of `readables` each drawing that covers it hides at each of `times`
    /// by index, for the drawings `layers` paint confined to `clips`, those whose shapes may
    /// cover the instance holding it left out.
    fn covering(
        &self,
        nodes: &[Node<'_>],
        readables: &[Readable<'_>],
        (layers, clips): (&[Layer<'_>], &[Clip]),
        times: &[f64],
    ) -> BTreeMap<(usize, Coverer), Vec<(usize, f64)>> {
        let told = Told::default();
        let (mut worlds, mut posing) = (Vec::new(), Vec::new());
        let mut covering: BTreeMap<(usize, Coverer), Vec<(usize, f64)>> = BTreeMap::new();
        let mut clear: BTreeMap<Coverer, Vec<f64>> = BTreeMap::new();
        for (sample, &time) in times.iter().enumerate() {
            pose_nodes(nodes, &told, time, &mut worlds, &mut posing);
            let clipping: Vec<Option<Affine>> = clips
                .iter()
                .map(|clip| worlds[clip.node].0.inverse())
                .collect();
            let instant = Instant {
                time,
                worlds: &worlds,
                posing: &posing,
                clipping: &clipping,
            };
            for (marked, readable) in readables.iter().enumerate() {
                let (world, shade) = worlds[readable.node];
                if shade <= UNSEEN {
                    continue;
                }
                let points: Vec<Point> = readable
                    .points
                    .iter()
                    .map(|&point| world.apply(point))
                    .collect();
                let mark = world.apply_rect(&readable.reach);
                let covered_id = &self.instances[readable.owner].spec.id;
                clear.clear();
                for layer in layers.iter().filter(|layer| {
                    layer.node >= readable.after
                        && !matches!(layer.coverer, Coverer::Instance(instance)
                            if self.instances[instance].spec.covers.contains(covered_id))
                }) {
                    layer.hide(&instant, clips, (&points, mark), &mut clear);
                }
                for (&coverer, through) in &clear {
                    let hidden = hidden_share(through);
                    if hidden > 0.0 {
                        covering
                            .entry((marked, coverer))
                            .or_default()
                            .push((sample, hidden));
                    }
                }
            }
        }
        covering
    }

    /// Warns of every stretch of `times` longer than `allowances` grant in which a drawing hides
    /// more of one of `readables` than they grant, as `covering` gives the share it hides at
    /// each instant by index.
    fn report_covered(
        &mut self,
        readables: &[Readable<'_>],
        covering: BTreeMap<(usize, Coverer), Vec<(usize, f64)>>,
        times: &[f64],
        allowances: Allowances,
    ) {
        let (allowed_share, allowed_time) =
            (allowances.cover_share, allowances.cover_time.as_secs_f64());
        for ((marked, coverer), sampled) in covering {
            let readable = &readables[marked];
            let mut stretches: Vec<(usize, usize, f64)> = Vec::new();
            for (sample, hidden) in sampled
                .into_iter()
                .filter(|&(_, hidden)| hidden > allowed_share)
            {
                match stretches.last_mut() {
                    Some((_, end, most)) if *end + 1 == sample => {
                        *end = sample;
                        *most = libm::fmaximum_num(*most, hidden);
                    }
                    _ => stretches.push((sample, sample, hidden)),
                }
            }
            for (first, end, most) in stretches {
                let (from, to) = (times[first], times[end]);
                if to - from <= allowed_time + SLACK {
                    continue;
                }
                let describe = |drawing: &str| {
                    format!(
                        "{drawing} covers up to {:.0} % of read mark `{}` for {:.2} s, over the allowance of {:.0} % for {allowed_time:.2} s",
                        most * 100.0,
                        readable.name,
                        to - from,
                        allowed_share * 100.0,
                    )
                };
                let message = match coverer {
                    Coverer::Instance(instance) => describe(&self.instances[instance].spec.id),
                    Coverer::Overlay(index) => {
                        describe(&format!("overlay `{}`", self.overlays[index].name))
                    }
                };
                let location = self.location(
                    Some(&self.instances[readable.owner].spec.id),
                    Some((from, to)),
                );
                self.diagnose(
                    DiagnosticCode::Covered,
                    Severity::Warning,
                    message,
                    location,
                );
            }
        }
    }
}
