//! Liquid moved by the motion of the container holding it.
//!
//! The surface swings as a pendulum towards the level the pull of gravity and of the container's
//! acceleration sets, at the pace of the first sloshing mode of the container's width and the
//! liquid's depth, and higher odd modes bend it. The amount of liquid is kept, as the level of the
//! surface is solved for it at every instant.

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use serde::{Deserialize, Serialize};

use crate::geom::{Affine, Point, clip_convex};

/// Name of the part a container draws its liquid in.
pub const LIQUID_PART: &str = "liquid";

/// How a liquid answers the motion of its container.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Liquid {
    /// Downward pull in scene units per second squared. A weaker pull swings the liquid further
    /// and slower.
    pub gravity: f64,
    /// Fraction of the damping that would stop a swing without overshoot.
    pub damping: f64,
    /// Waves bending the surface besides its swing, none for a straight surface.
    pub waves: u8,
}

impl Default for Liquid {
    fn default() -> Self {
        Self {
            gravity: 4000.0,
            damping: 0.1,
            waves: 3,
        }
    }
}

const STEP: f64 = 1.0 / 600.0;

const WAVE_COLUMNS: u32 = 24;

const SETTLED: f64 = 0.5;

fn dot(first: Point, second: Point) -> f64 {
    first.x * second.x + first.y * second.y
}

fn unit(vector: Point) -> Point {
    let length = vector.x.hypot(vector.y);
    Point::new(vector.x / length, vector.y / length)
}

/// Angle in `(-π, π]` turning by `angle`.
fn wrapped(angle: f64) -> f64 {
    let turned = angle.rem_euclid(TAU);
    if turned > PI { turned - TAU } else { turned }
}

/// Each side of `polygon` as its two ends in order, the closing side first.
fn sides(polygon: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    polygon
        .last()
        .into_iter()
        .chain(polygon)
        .copied()
        .zip(polygon.iter().copied())
}

/// Area enclosed by `polygon`, whichever way it winds.
fn area(polygon: &[Point]) -> f64 {
    sides(polygon)
        .map(|(previous, point)| previous.x * point.y - point.x * previous.y)
        .sum::<f64>()
        .abs()
        / 2.0
}

/// The part of `polygon` where `point · normal` is at least `level`.
fn clip(polygon: &[Point], normal: Point, level: f64) -> Vec<Point> {
    let mut kept = Vec::with_capacity(polygon.len() + 2);
    for (previous, point) in sides(polygon) {
        let (previous_side, side) = (dot(previous, normal) - level, dot(point, normal) - level);
        if (previous_side >= 0.0) != (side >= 0.0) {
            let fraction = previous_side / (previous_side - side);
            kept.push(Point::new(
                previous.x + (point.x - previous.x) * fraction,
                previous.y + (point.y - previous.y) * fraction,
            ));
        }
        if side >= 0.0 {
            kept.push(point);
        }
    }
    kept
}

/// Least and greatest `point · axis` over `points`.
fn extent(points: &[Point], axis: Point) -> (f64, f64) {
    points
        .iter()
        .map(|&point| dot(point, axis))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
            (low.min(value), high.max(value))
        })
}

/// The inside of a container, a polygon in the units of the liquid drawn in it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Vessel {
    outline: Vec<Point>,
}

impl Vessel {
    /// A vessel bounded by `outline`, absent when it encloses no area.
    pub(crate) fn new(outline: Vec<Point>) -> Option<Self> {
        (area(&outline) > 1e-9).then_some(Self { outline })
    }

    /// Area of the inside lying where `point · normal` is at least `level`.
    fn area_beyond(&self, normal: Point, level: f64) -> f64 {
        area(&clip(&self.outline, normal, level))
    }

    /// Level of a surface across `normal` holding `amount` beyond it.
    fn level(&self, normal: Point, amount: f64) -> f64 {
        let (mut low, mut high) = extent(&self.outline, normal);
        for _ in 0..60 {
            let middle = f64::midpoint(low, high);
            if self.area_beyond(normal, middle) > amount {
                low = middle;
            } else {
                high = middle;
            }
        }
        f64::midpoint(low, high)
    }

    /// Least and greatest position along the surface across `normal` at `level` where it meets
    /// the outline, absent when it misses the inside.
    fn chord(&self, normal: Point, level: f64) -> Option<(f64, f64)> {
        let along = Point::new(normal.y, -normal.x);
        let &last = self.outline.last()?;
        let (mut previous, mut previous_side) = (last, dot(last, normal) - level);
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for &point in &self.outline {
            let side = dot(point, normal) - level;
            if (previous_side >= 0.0) != (side >= 0.0) {
                let fraction = previous_side / (previous_side - side);
                let crossing = Point::new(
                    previous.x + (point.x - previous.x) * fraction,
                    previous.y + (point.y - previous.y) * fraction,
                );
                let position = dot(crossing, along);
                low = low.min(position);
                high = high.max(position);
            }
            (previous, previous_side) = (point, side);
        }
        (high > low).then_some((low, high))
    }

    /// Area of the inside lying within the convex polygon `region`.
    pub(crate) fn area_within(&self, region: &[Point]) -> f64 {
        area(&clip_convex(&self.outline, region))
    }
}

/// The surface of a liquid at one instant, in the units of its vessel.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Surface {
    /// Unit vector from the surface into the liquid.
    normal: Point,
    /// `point · normal` of the straight surface the waves bend.
    level: f64,
    /// Position along the surface where it meets the inside first, and its width there.
    chord: (f64, f64),
    /// Height of each odd sloshing mode above the straight surface, from the third on.
    waves: Vec<f64>,
}

impl Surface {
    /// Point of the surface at `across`, from 0 where it first meets the inside to 1 where it
    /// last does.
    fn at(&self, across: f64) -> Point {
        let (start, width) = self.chord;
        let height: f64 = (0..)
            .zip(&self.waves)
            .map(|(index, height)| height * (mode(index) * PI * across).cos())
            .sum();
        placed(self.normal, start + width * across, self.level - height)
    }

    /// Corners of a polygon whose overlap with `vessel` is the liquid, the surface drawn through
    /// as many of them as `waves` asks for, the same count at every instant.
    pub(crate) fn outline(&self, vessel: &Vessel) -> Vec<Point> {
        let normal = self.normal;
        let along = Point::new(normal.y, -normal.x);
        let (first, last) = extent(&vessel.outline, along);
        let (_, deepest) = extent(&vessel.outline, normal);
        let pad = 1.0 + (last - first) * 0.05;
        let (left, right) = (self.at(0.0), self.at(1.0));
        let mut corners = vec![placed(normal, first - pad, dot(left, normal))];
        if !self.waves.is_empty() {
            corners.extend(
                (0..=WAVE_COLUMNS)
                    .map(|column| self.at(f64::from(column) / f64::from(WAVE_COLUMNS))),
            );
        }
        corners.extend([
            placed(normal, last + pad, dot(right, normal)),
            placed(normal, last + pad, deepest + pad),
            placed(normal, first - pad, deepest + pad),
        ]);
        corners
    }

    /// Share of the surface lying outside every polygon of `covers`.
    pub(crate) fn shown(&self, covers: &[Vec<Point>]) -> f64 {
        let shown = (0..=WAVE_COLUMNS)
            .filter(|&column| {
                let point = self.at(f64::from(column) / f64::from(WAVE_COLUMNS));
                !covers.iter().any(|cover| encloses(cover, point))
            })
            .count();
        let shown = u32::try_from(shown).expect("at most WAVE_COLUMNS + 1 points are counted");
        f64::from(shown) / f64::from(WAVE_COLUMNS + 1)
    }
}

/// Point at `position` along a surface across `normal` and at `depth` along `normal`.
fn placed(normal: Point, position: f64, depth: f64) -> Point {
    Point::new(
        normal.y * position + normal.x * depth,
        -normal.x * position + normal.y * depth,
    )
}

/// Whether `point` lies inside `polygon` by the even-odd rule.
fn encloses(polygon: &[Point], point: Point) -> bool {
    sides(polygon)
        .filter(|&(previous, corner)| {
            (corner.y > point.y) != (previous.y > point.y)
                && point.x
                    < corner.x
                        + (previous.x - corner.x) * (point.y - corner.y) / (previous.y - corner.y)
        })
        .count()
        % 2
        == 1
}

/// Number of half waves across the surface of the odd mode at `index`, from the third on.
fn mode(index: u32) -> f64 {
    f64::from(2 * index + 3)
}

/// How the liquid in a container moves at one instant, when it moves.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Swing {
    /// Angle in radians the straight surface turns from level, clockwise on screen.
    pub tilt: f64,
    /// Rate of that angle in radians per second.
    pub spin: f64,
    /// Height in scene units and its rate per second of each odd mode bending the surface, from
    /// the third on.
    pub waves: Vec<[f64; 2]>,
}

impl Swing {
    /// Whether `other` moves within half a degree of its tilt, half a degree per second of its
    /// spin, and `tolerance` scene units, or scene units per second, of every wave.
    #[must_use]
    pub fn close(&self, other: &Self, tolerance: f64) -> bool {
        let near = |first: f64, second: f64, within: f64| (first - second).abs() <= within;
        let turning = 0.5_f64.to_radians();
        near(self.tilt, other.tilt, turning)
            && near(self.spin, other.spin, turning)
            && self.waves.len() == other.waves.len()
            && self.waves.iter().zip(&other.waves).all(
                |([height, rate], [other_height, other_rate])| {
                    near(*height, *other_height, tolerance) && near(*rate, *other_rate, tolerance)
                },
            )
    }
}

/// The surfaces of a liquid at the instants asked for, and how it moves after the last.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sloshing {
    /// One surface per instant, an instant whose frame leaves the vessel no area taking the
    /// surface of the one before, or of the first with an area, none when no instant has one.
    pub(crate) surfaces: Vec<Surface>,
    /// How the liquid moves after the last instant, absent when it lies still.
    pub(crate) end: Option<Swing>,
}

/// What the container does to its liquid at one instant.
struct Pull {
    /// Angle in the scene of the pull of gravity and of the acceleration.
    angle: f64,
    /// Strength of that pull.
    strength: f64,
    /// Rate at which the container turns, in radians per second.
    turn: f64,
}

/// Whether `frame` flattens the plane onto a line or a point.
fn flattens(frame: &Affine) -> bool {
    let [a, b, c, d, ..] = frame.matrix();
    (a * d - b * c).abs() <= 1e-9
}

/// Angle in the scene of the first axis of `frame`, `None` while `frame` flattens the plane.
fn heading(frame: &Affine) -> Option<f64> {
    let [a, b, ..] = frame.matrix();
    (!flattens(frame)).then(|| b.atan2(a))
}

/// A liquid in a vessel whose units `frame` maps to the scene at every instant, holding the area
/// `amount` gives in those units at every instant, pushed by the motion of the vessel's `pivot`
/// and its turning, and moving as `start` says at the first instant, else at rest.
pub(crate) struct Sloshed<'a> {
    pub(crate) liquid: Liquid,
    pub(crate) vessel: &'a Vessel,
    pub(crate) frame: &'a dyn Fn(f64) -> Affine,
    pub(crate) amount: &'a dyn Fn(f64) -> f64,
    pub(crate) pivot: Point,
    pub(crate) start: Option<&'a Swing>,
}

/// Geometry of the liquid under a surface across one direction.
struct Shape {
    normal: Point,
    level: f64,
    chord: (f64, f64),
    /// Width of the surface in scene units.
    width: f64,
    /// Mean depth in scene units.
    depth: f64,
    /// Scene units per vessel unit across the surface.
    across: f64,
    /// Whether the vessel's units run along the surface the other way than the scene's.
    mirrored: bool,
}

impl Shape {
    /// Whether there is liquid enough to swing.
    fn swings(&self) -> bool {
        self.depth > 1e-6
    }

    /// Angular frequency of the odd mode of `half_waves` under a pull of `strength`.
    fn frequency(&self, strength: f64, half_waves: f64) -> f64 {
        let number = half_waves * PI / self.width;
        (strength * number * (number * self.depth).tanh()).sqrt()
    }
}

impl Sloshed<'_> {
    fn pull(&self, time: f64) -> Pull {
        let at = |time: f64| (self.frame)(time).apply(self.pivot);
        let (before, now, after) = (at(time - STEP), at(time), at(time + STEP));
        let acceleration =
            |before: f64, now: f64, after: f64| (after - 2.0 * now + before) / (STEP * STEP);
        let pull = Point::new(
            -acceleration(before.x, now.x, after.x),
            self.liquid.gravity - acceleration(before.y, now.y, after.y),
        );
        let turn = heading(&(self.frame)(time - STEP))
            .zip(heading(&(self.frame)(time + STEP)))
            .map_or(0.0, |(earlier, later)| {
                let change = later - earlier;
                (change - PI * (change / PI).round()) / (2.0 * STEP)
            });
        Pull {
            angle: pull.y.atan2(pull.x),
            strength: pull.x.hypot(pull.y).max(1e-6),
            turn,
        }
    }

    /// The liquid under a straight surface whose normal points at `angle` in the scene, `None`
    /// while the frame flattens the plane.
    fn shape(&self, angle: f64, time: f64) -> Option<Shape> {
        let frame = (self.frame)(time);
        if flattens(&frame) {
            return None;
        }
        let [a, b, c, d, ..] = frame.matrix();
        let scene_normal = Point::new(angle.cos(), angle.sin());
        let pulled = Point::new(
            a * scene_normal.x + b * scene_normal.y,
            c * scene_normal.x + d * scene_normal.y,
        );
        let stretch = pulled.x.hypot(pulled.y);
        let normal = unit(pulled);
        let amount = (self.amount)(time);
        let level = self.vessel.level(normal, amount);
        let along = Point::new(normal.y, -normal.x);
        let (low, high) = self.vessel.chord(normal, level).unwrap_or_default();
        let mapped = Point::new(a * along.x + c * along.y, b * along.x + d * along.y);
        let scale = mapped.x.hypot(mapped.y);
        let width = (high - low) * scale;
        let area = amount * (a * d - b * c).abs();
        Some(Shape {
            normal,
            level,
            chord: (low, high - low),
            width,
            depth: if width > 1e-9 { area / width } else { 0.0 },
            across: stretch,
            mirrored: dot(mapped, Point::new(scene_normal.y, -scene_normal.x)) < 0.0,
        })
    }

    /// Surfaces at every instant of `times`, ascending and at least one.
    pub(crate) fn run(&self, times: &[f64]) -> Sloshing {
        let first = times[0];
        let (mut angle, mut spin) = self.start.map_or((FRAC_PI_2, 0.0), |swing| {
            (FRAC_PI_2 + swing.tilt, swing.spin)
        });
        let mut waves: Vec<(f64, f64)> = (0..usize::from(self.liquid.waves))
            .map(|index| {
                self.start
                    .and_then(|swing| swing.waves.get(index))
                    .map_or((0.0, 0.0), |&[height, rate]| (height, rate))
            })
            .collect();
        let damping = self.liquid.damping;
        let mut surfaces = Vec::with_capacity(times.len());
        let mut time = first;
        for &until in times {
            while time < until - 1e-9 {
                let step = STEP.min(until - time);
                let pull = self.pull(time);
                let shape = self.shape(angle, time);
                if let Some(shape) = shape.as_ref().filter(|shape| shape.swings()) {
                    let swing = shape.frequency(pull.strength, 1.0);
                    let offset = wrapped(angle - pull.angle);
                    let swinging =
                        -swing * swing * offset.sin() - 2.0 * damping * swing * (spin - pull.turn);
                    for (index, (height, rate)) in (0..).zip(&mut waves) {
                        let half_waves = mode(index);
                        let own = shape.frequency(pull.strength, half_waves);
                        let coupling = 4.0 * shape.width / (half_waves * half_waves * PI * PI);
                        let bending = -own * own * *height
                            - 2.0 * damping * own * *rate
                            - coupling * (own * own * offset.sin() + swinging);
                        *rate += bending * step;
                        *height += *rate * step;
                    }
                    spin += swinging * step;
                    angle += spin * step;
                    let overturned = wrapped(angle - pull.angle);
                    if overturned.abs() > FRAC_PI_2 {
                        angle = pull.angle + FRAC_PI_2.copysign(overturned);
                        spin = pull.turn;
                    }
                } else {
                    angle = pull.angle;
                    spin = pull.turn;
                    if shape.is_some() {
                        waves.fill((0.0, 0.0));
                    }
                }
                time += step;
            }
            surfaces.push(self.shape(angle, until).map(|shape| {
                let sign = if shape.mirrored { -1.0 } else { 1.0 };
                Surface {
                    normal: shape.normal,
                    level: shape.level,
                    chord: shape.chord,
                    waves: waves
                        .iter()
                        .map(|(height, _)| sign * height / shape.across)
                        .collect(),
                }
            }));
        }
        let moving = self.moving(angle, spin, &waves, time);
        let mut held = surfaces.iter().flatten().next().cloned();
        let surfaces = surfaces
            .into_iter()
            .map(|surface| match surface {
                Some(surface) => {
                    held = Some(surface.clone());
                    Some(surface)
                }
                None => held.clone(),
            })
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        Sloshing {
            surfaces,
            end: moving.then(|| Swing {
                tilt: wrapped(angle - FRAC_PI_2),
                spin,
                waves: waves.iter().map(|&(height, rate)| [height, rate]).collect(),
            }),
        }
    }

    /// Whether a liquid whose surface points at `angle`, turns at `spin` and bends by `waves` at
    /// `time` still swings by `SETTLED` or more.
    fn moving(&self, angle: f64, spin: f64, waves: &[(f64, f64)], time: f64) -> bool {
        self.shape(angle, time)
            .filter(Shape::swings)
            .is_some_and(|shape| {
                let pull = self.pull(time);
                let swing = shape.frequency(pull.strength, 1.0);
                let reach = (wrapped(angle - pull.angle).sin().abs()
                    + ((spin - pull.turn) / swing).abs())
                    * shape.width
                    / 2.0
                    + (0..)
                        .zip(waves)
                        .map(|(index, (height, rate))| {
                            height.abs()
                                + (rate / shape.frequency(pull.strength, mode(index))).abs()
                        })
                        .sum::<f64>();
                reach >= SETTLED
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: f64 = 40.0;
    const HEIGHT: f64 = 100.0;
    const HALF: f64 = WIDTH * HEIGHT / 2.0;

    fn tank() -> Vessel {
        Vessel::new(vec![
            Point::new(0.0, 0.0),
            Point::new(WIDTH, 0.0),
            Point::new(WIDTH, HEIGHT),
            Point::new(0.0, HEIGHT),
        ])
        .expect("The tank holds an area.")
    }

    fn instants(until: f64) -> Vec<f64> {
        (0..=600_u32)
            .map(|step| until * f64::from(step) / 600.0)
            .collect()
    }

    fn run(liquid: Liquid, frame: &dyn Fn(f64) -> Affine, until: f64) -> Sloshing {
        Sloshed {
            liquid,
            vessel: &tank(),
            frame,
            amount: &|_| HALF,
            pivot: Point::new(WIDTH / 2.0, HEIGHT),
            start: None,
        }
        .run(&instants(until))
    }

    /// A jolt of `distance` to the right over the first 50 milliseconds.
    fn jolted(distance: f64) -> impl Fn(f64) -> Affine {
        move |time: f64| {
            let progress = (time / 0.05).clamp(0.0, 1.0);
            Affine::translate(distance * progress * progress * (3.0 - 2.0 * progress), 0.0)
        }
    }

    fn jolt(time: f64) -> Affine {
        jolted(5.0)(time)
    }

    fn straight() -> Liquid {
        Liquid {
            waves: 0,
            ..Liquid::default()
        }
    }

    /// Angle in radians of the straight surface from level, its right end raised when positive.
    fn tilt(surface: &Surface) -> f64 {
        surface.normal.x.atan2(surface.normal.y)
    }

    #[test]
    fn the_amount_of_liquid_is_kept() {
        let vessel = tank();
        for surface in run(Liquid::default(), &jolt, 2.0).surfaces {
            let liquid = area(&clip_convex(&surface.outline(&vessel), &vessel.outline));
            assert!((liquid - HALF).abs() < HALF * 0.01, "{liquid}");
        }
    }

    #[test]
    fn a_container_speeding_up_piles_its_liquid_against_the_wall_behind() {
        let acceleration = 1000.0;
        let pushed = |time: f64| Affine::translate(acceleration * time * time / 2.0, 0.0);
        let sloshing = run(straight(), &pushed, 2.0);
        let mean = sloshing.surfaces.iter().map(tilt).sum::<f64>()
            / f64::from(u32::try_from(sloshing.surfaces.len()).expect("601 surfaces"));
        let steady = -(acceleration / Liquid::default().gravity).atan();
        assert!(
            (mean - steady).abs() < steady.abs() * 0.1,
            "{mean} {steady}"
        );
    }

    #[test]
    fn a_turned_container_keeps_its_surface_level() {
        let turned = |time: f64| {
            let progress = (time / 0.5).min(1.0);
            Affine::rotate(90.0 * progress * progress * (3.0 - 2.0 * progress))
        };
        let sloshing = run(Liquid::default(), &turned, 10.0);
        assert!(sloshing.end.is_none());
        let last = sloshing
            .surfaces
            .last()
            .expect("Every instant has a surface.");
        let [a, b, c, d, ..] = turned(10.0).matrix();
        let normal = last.normal;
        let scene = Point::new(a * normal.x + c * normal.y, b * normal.x + d * normal.y);
        assert!(scene.x.abs() < 0.01 && scene.y > 0.99, "{scene:?}");
    }

    #[test]
    fn the_swing_keeps_the_pace_of_the_width_and_the_depth() {
        let liquid = Liquid {
            damping: 0.0,
            ..straight()
        };
        let until = 2.0;
        let sloshing = run(liquid, &jolted(0.2), until);
        let crossings: Vec<f64> = instants(until)
            .windows(2)
            .zip(sloshing.surfaces.windows(2))
            .filter(|(times, _)| times[0] >= 0.05)
            .filter_map(|(times, surfaces)| {
                let (before, after) = (tilt(&surfaces[0]), tilt(&surfaces[1]));
                ((before < 0.0) != (after < 0.0))
                    .then(|| times[0] + (times[1] - times[0]) * before / (before - after))
            })
            .collect();
        let (&first, &last) = (crossings.first().unwrap(), crossings.last().unwrap());
        let halves = f64::from(u32::try_from(crossings.len() - 1).expect("few crossings"));
        let period = 2.0 * (last - first) / halves;
        let number = PI / WIDTH;
        let depth = HALF / WIDTH;
        let expected = TAU / (liquid.gravity * number * (number * depth).tanh()).sqrt();
        assert!(
            (period - expected).abs() < expected * 0.03,
            "{period} {expected}"
        );
    }

    #[test]
    fn a_jolted_liquid_settles_given_time() {
        assert!(run(Liquid::default(), &jolt, 0.5).end.is_some());
        assert!(run(Liquid::default(), &jolt, 6.0).end.is_none());
    }

    #[test]
    fn every_instant_has_as_many_corners() {
        let vessel = tank();
        for (liquid, corners) in [(straight(), 4), (Liquid::default(), 29)] {
            for surface in run(liquid, &jolt, 1.0).surfaces {
                assert_eq!(surface.outline(&vessel).len(), corners);
            }
        }
    }

    #[test]
    fn a_liquid_moving_on_from_its_end_moves_as_one_never_stopped() {
        let vessel = tank();
        let sloshed = |start: Option<&Swing>, times: &[f64]| {
            Sloshed {
                liquid: Liquid::default(),
                vessel: &vessel,
                frame: &jolt,
                amount: &|_| HALF,
                pivot: Point::new(WIDTH / 2.0, HEIGHT),
                start,
            }
            .run(times)
        };
        let whole = sloshed(None, &[0.0, 0.4, 0.8]);
        let before = sloshed(None, &[0.0, 0.4]);
        let end = before
            .end
            .clone()
            .expect("A jolted liquid moves after 0.4 seconds.");
        let after = sloshed(Some(&end), &[0.4, 0.8]);
        let corners = |sloshing: &Sloshing, at: usize| sloshing.surfaces[at].outline(&vessel);
        for (first, second) in [
            (corners(&before, 1), corners(&after, 0)),
            (corners(&whole, 2), corners(&after, 1)),
        ] {
            for (one, other) in first.iter().zip(&second) {
                assert!(one.distance(*other) < 1e-6, "{one:?} {other:?}");
            }
        }
    }

    #[test]
    fn the_shown_share_leaves_out_the_covered_surface() {
        let surface = &run(straight(), &jolt, 0.0).surfaces[0];
        let cover = vec![
            Point::new(-10.0, -10.0),
            Point::new(20.5, -10.0),
            Point::new(20.5, HEIGHT + 10.0),
            Point::new(-10.0, HEIGHT + 10.0),
        ];
        assert!((surface.shown(&[cover]) - 12.0 / 25.0).abs() < 1e-9);
        assert!((surface.shown(&[]) - 1.0).abs() < 1e-9);
    }
}
