//! Liquid moved by the motion of the container holding it and by the bodies lying in it.
//!
//! The surface swings as a pendulum towards the level the pull of gravity and of the container's
//! acceleration sets, at the pace of the first sloshing mode of the container's width and the
//! liquid's depth, and higher odd modes bend it. Bodies moving through the liquid push it, which
//! leans the swing, bends the odd modes and rings the even ones. The amount of liquid is kept, as
//! the level of the surface is solved for it beside the bodies under it at every instant.

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use serde::{Deserialize, Serialize};

use crate::geom::{Affine, Point, clip_convex};

/// Name of the part a container draws its liquid in.
pub const LIQUID_PART: &str = "liquid";

/// How a liquid answers the motion of its container and of the bodies in it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Liquid {
    /// Downward pull in scene units per second squared. A weaker pull swings the liquid further
    /// and slower.
    pub gravity: f64,
    /// Fraction of the damping that would stop a swing without overshoot.
    pub damping: f64,
    /// Waves bending the surface besides its swing, none for a straight surface. Each is an odd
    /// mode the container's motion stirs and an even mode only bodies stir.
    pub waves: u8,
    /// Mass per square scene unit, against which a body as dense neither sinks nor floats.
    pub density: f64,
    /// Push against a body moving through the liquid, per square scene unit of it under the
    /// surface and per scene unit per second it moves.
    pub drag: f64,
}

impl Default for Liquid {
    fn default() -> Self {
        Self {
            gravity: 4000.0,
            damping: 0.1,
            waves: 3,
            density: 1.0,
            drag: 10.0,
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

    /// Level of a surface across `normal` holding `amount` beyond it beside the polygons
    /// `displaced`, which lie inside it and apart.
    fn level(&self, normal: Point, amount: f64, displaced: &[Vec<Point>]) -> f64 {
        let (mut low, mut high) = extent(&self.outline, normal);
        for _ in 0..60 {
            let middle = f64::midpoint(low, high);
            let taken: f64 = displaced
                .iter()
                .map(|piece| area(&clip(piece, normal, middle)))
                .sum();
            if self.area_beyond(normal, middle) - taken > amount {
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

    /// The inside lying within the convex polygon `region`.
    pub(crate) fn within(&self, region: &[Point]) -> Vec<Point> {
        clip_convex(&self.outline, region)
    }

    /// Area of the inside lying within the convex polygon `region`.
    pub(crate) fn area_within(&self, region: &[Point]) -> f64 {
        area(&self.within(region))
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
    /// Height of each even sloshing mode above the straight surface, from the second on.
    ripples: Vec<f64>,
}

impl Surface {
    /// Point of the surface at `across`, from 0 where it first meets the inside to 1 where it
    /// last does.
    fn at(&self, across: f64) -> Point {
        let (start, width) = self.chord;
        let bend = |heights: &[f64], half_waves: fn(u32) -> f64| -> f64 {
            (0..)
                .zip(heights)
                .map(|(index, height)| height * (half_waves(index) * PI * across).cos())
                .sum()
        };
        let height = bend(&self.waves, mode) + bend(&self.ripples, ripple);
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

/// Number of half waves across the surface of the even mode at `index`, from the second on.
fn ripple(index: u32) -> f64 {
    f64::from(2 * index + 2)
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
    /// Height in scene units and its rate per second of each even mode bending the surface, from
    /// the second on.
    pub ripples: Vec<[f64; 2]>,
}

impl Swing {
    /// Whether `other` moves within half a degree of its tilt, half a degree per second of its
    /// spin, and `tolerance` scene units, or scene units per second, of every wave and ripple.
    #[must_use]
    pub fn close(&self, other: &Self, tolerance: f64) -> bool {
        let near = |first: f64, second: f64, within: f64| (first - second).abs() <= within;
        let turning = 0.5_f64.to_radians();
        let alike = |mine: &[[f64; 2]], theirs: &[[f64; 2]]| {
            mine.len() == theirs.len()
                && mine
                    .iter()
                    .zip(theirs)
                    .all(|([height, rate], [other_height, other_rate])| {
                        near(*height, *other_height, tolerance)
                            && near(*rate, *other_rate, tolerance)
                    })
        };
        near(self.tilt, other.tilt, turning)
            && near(self.spin, other.spin, turning)
            && alike(&self.waves, &other.waves)
            && alike(&self.ripples, &other.ripples)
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

impl Sloshing {
    /// The surfaces of `surfaces`, each instant without one taking the one before, or the first
    /// present, and how the liquid moves after the last, `end`.
    pub(crate) fn new(surfaces: Vec<Option<Surface>>, end: Option<Swing>) -> Self {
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
        Self { surfaces, end }
    }
}

/// What the container does to its liquid at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pull {
    /// Angle in the scene of the pull of gravity and of the acceleration.
    angle: f64,
    /// Strength of that pull.
    strength: f64,
    /// Rate at which the container turns, in radians per second.
    turn: f64,
}

impl Pull {
    /// The pull of `gravity` on a liquid whose container speeds up by `acceleration` in the scene
    /// at its pivot while turning at `turn` radians per second.
    pub(crate) fn new(gravity: f64, acceleration: Point, turn: f64) -> Self {
        let pull = Point::new(-acceleration.x, gravity - acceleration.y);
        Self {
            angle: pull.y.atan2(pull.x),
            strength: pull.x.hypot(pull.y).max(1e-6),
            turn,
        }
    }

    /// Strength of the pull in scene units per second squared.
    pub(crate) fn strength(&self) -> f64 {
        self.strength
    }
}

/// A force in the scene a body puts on the liquid, and the point of the scene it acts at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Push {
    pub(crate) at: Point,
    pub(crate) force: Point,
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
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shape {
    normal: Point,
    level: f64,
    chord: (f64, f64),
    /// Width of the surface in scene units.
    width: f64,
    /// Mean depth in scene units.
    depth: f64,
    /// Area of the liquid in square scene units.
    area: f64,
    /// Scene units per vessel unit across the surface.
    across: f64,
    /// Whether the vessel's units run along the surface the other way than the scene's.
    mirrored: bool,
    /// Middle of the straight surface in the scene.
    middle: Point,
    /// Unit vector in the scene from the surface into the liquid.
    inward: Point,
}

impl Shape {
    /// The liquid holding `amount` in `vessel` beside the polygons `displaced`, all in the units
    /// `frame` maps to the scene, under a straight surface whose normal points at `angle` in the
    /// scene, absent while `frame` flattens the plane.
    pub(crate) fn new(
        vessel: &Vessel,
        frame: &Affine,
        angle: f64,
        amount: f64,
        displaced: &[Vec<Point>],
    ) -> Option<Self> {
        if flattens(frame) {
            return None;
        }
        let [a, b, c, d, ..] = frame.matrix();
        let inward = Point::new(angle.cos(), angle.sin());
        let pulled = Point::new(a * inward.x + b * inward.y, c * inward.x + d * inward.y);
        let stretch = pulled.x.hypot(pulled.y);
        let normal = unit(pulled);
        let level = vessel.level(normal, amount, displaced);
        let along = Point::new(normal.y, -normal.x);
        let (low, high) = vessel.chord(normal, level).unwrap_or_default();
        let mapped = Point::new(a * along.x + c * along.y, b * along.x + d * along.y);
        let scale = mapped.x.hypot(mapped.y);
        let width = (high - low) * scale;
        let area = amount * (a * d - b * c).abs();
        Some(Self {
            normal,
            level,
            chord: (low, high - low),
            width,
            depth: if width > 1e-9 { area / width } else { 0.0 },
            area,
            across: stretch,
            mirrored: dot(mapped, Point::new(inward.y, -inward.x)) < 0.0,
            middle: frame.apply(placed(normal, f64::midpoint(low, high), level)),
            inward,
        })
    }

    /// Whether there is liquid enough to swing.
    fn swings(&self) -> bool {
        self.depth > 1e-6
    }

    /// Angular frequency of the mode of `half_waves` under a pull of `strength`.
    fn frequency(&self, strength: f64, half_waves: f64) -> f64 {
        let number = half_waves * PI / self.width;
        (strength * number * (number * self.depth).tanh()).sqrt()
    }

    /// Unit vector in the scene along the surface, the way its modes count across it.
    fn along(&self) -> Point {
        Point::new(self.inward.y, -self.inward.x)
    }

    /// Share of a push `depth` scene units under the surface that reaches the mode of
    /// `half_waves`, whose flow fades with depth as `cosh(k (h - depth)) / cosh(k h)`.
    fn reach(&self, half_waves: f64, depth: f64) -> f64 {
        let number = half_waves * PI / self.width;
        let depth = depth.clamp(0.0, self.depth);
        (-number * depth).exp() * (1.0 + (-2.0 * number * (self.depth - depth)).exp())
            / (1.0 + (-2.0 * number * self.depth).exp())
    }
}

/// How a liquid swings at one instant.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Motion {
    /// Angle in the scene of the normal from its straight surface into it.
    angle: f64,
    /// Rate of that angle in radians per second.
    spin: f64,
    /// Height in scene units and rate of each odd mode, counted across the way the scene runs.
    waves: Vec<(f64, f64)>,
    /// Height in scene units and rate of each even mode.
    ripples: Vec<(f64, f64)>,
}

impl Motion {
    /// A liquid moving as `start` says, else lying still under a downward pull.
    pub(crate) fn new(liquid: &Liquid, start: Option<&Swing>) -> Self {
        let modes = |stated: Option<&[[f64; 2]]>| -> Vec<(f64, f64)> {
            (0..usize::from(liquid.waves))
                .map(|index| {
                    stated
                        .and_then(|modes| modes.get(index))
                        .map_or((0.0, 0.0), |&[height, rate]| (height, rate))
                })
                .collect()
        };
        Self {
            angle: FRAC_PI_2 + start.map_or(0.0, |swing| swing.tilt),
            spin: start.map_or(0.0, |swing| swing.spin),
            waves: modes(start.map(|swing| swing.waves.as_slice())),
            ripples: modes(start.map(|swing| swing.ripples.as_slice())),
        }
    }

    /// Angle in the scene of the normal from its straight surface into it.
    pub(crate) fn angle(&self) -> f64 {
        self.angle
    }

    /// Moves it on by `step` seconds under `pull` and the `pushes` of bodies, in the liquid
    /// `shape` gives, absent while the frame flattens the plane.
    ///
    /// A push along the surface moves the liquid as the container speeding up the other way
    /// would. A push into the liquid leans the swing by its moment over the stiffness of a tilt,
    /// and sets each mode towards the height its share of the push holds it at.
    pub(crate) fn advance(
        &mut self,
        liquid: &Liquid,
        pull: &Pull,
        shape: Option<&Shape>,
        pushes: &[Push],
        step: f64,
    ) {
        let Some(shape) = shape.filter(|shape| shape.swings()) else {
            self.angle = pull.angle;
            self.spin = pull.turn;
            if shape.is_some() {
                self.waves.fill((0.0, 0.0));
                self.ripples.fill((0.0, 0.0));
            }
            return;
        };
        let along = shape.along();
        let stiffness = liquid.density * pull.strength * shape.width;
        let (mut sideways, mut moment) = (0.0, 0.0);
        let mut wave_heights = vec![0.0; self.waves.len()];
        let mut ripple_heights = vec![0.0; self.ripples.len()];
        for push in pushes {
            let offset = Point::new(push.at.x - shape.middle.x, push.at.y - shape.middle.y);
            let (across, depth) = (dot(offset, along), dot(offset, shape.inward));
            let down = dot(push.force, shape.inward);
            let position = (across / shape.width + 0.5).clamp(0.0, 1.0);
            sideways += dot(push.force, along);
            moment += across * down * shape.reach(1.0, depth);
            let held = |heights: &mut [f64], half_waves: fn(u32) -> f64| {
                for (index, height) in (0..).zip(heights.iter_mut()) {
                    let half_waves = half_waves(index);
                    *height -= 2.0
                        * down
                        * (half_waves * PI * position).cos()
                        * shape.reach(half_waves, depth)
                        / stiffness;
                }
            };
            held(&mut wave_heights, mode);
            held(&mut ripple_heights, ripple);
        }
        let shove = sideways / (liquid.density * shape.area);
        let felt = Point::new(
            pull.strength * pull.angle.cos() + shove * along.x,
            pull.strength * pull.angle.sin() + shove * along.y,
        );
        let (aim, strength) = (felt.y.atan2(felt.x), felt.x.hypot(felt.y).max(1e-6));
        let lean = 12.0 * moment / (stiffness * shape.width * shape.width);
        let damping = liquid.damping;
        let swing = shape.frequency(strength, 1.0);
        let offset = wrapped(self.angle - aim);
        let swinging = -swing * swing * (offset - lean).sin()
            - 2.0 * damping * swing * (self.spin - pull.turn);
        for ((index, (height, rate)), held) in (0..).zip(&mut self.waves).zip(&wave_heights) {
            let half_waves = mode(index);
            let own = shape.frequency(strength, half_waves);
            let coupling = 4.0 * shape.width / (half_waves * half_waves * PI * PI);
            let bending = -own * own * (*height - held)
                - 2.0 * damping * own * *rate
                - coupling * (own * own * offset.sin() + swinging);
            *rate += bending * step;
            *height += *rate * step;
        }
        for ((index, (height, rate)), held) in (0..).zip(&mut self.ripples).zip(&ripple_heights) {
            let own = shape.frequency(strength, ripple(index));
            let bending = -own * own * (*height - held) - 2.0 * damping * own * *rate;
            *rate += bending * step;
            *height += *rate * step;
        }
        self.spin += swinging * step;
        self.angle += self.spin * step;
        let overturned = wrapped(self.angle - aim);
        if overturned.abs() > FRAC_PI_2 {
            self.angle = aim + FRAC_PI_2.copysign(overturned);
            self.spin = pull.turn;
        }
    }

    /// The surface it gives the liquid `shape` gives.
    pub(crate) fn surface(&self, shape: &Shape) -> Surface {
        let sign = if shape.mirrored { -1.0 } else { 1.0 };
        Surface {
            normal: shape.normal,
            level: shape.level,
            chord: shape.chord,
            waves: self
                .waves
                .iter()
                .map(|(height, _)| sign * height / shape.across)
                .collect(),
            ripples: self
                .ripples
                .iter()
                .map(|(height, _)| height / shape.across)
                .collect(),
        }
    }

    /// How it moves, absent unless it still swings by [`SETTLED`] or more in the liquid `shape`
    /// gives under `pull`.
    pub(crate) fn swing(&self, pull: &Pull, shape: Option<&Shape>) -> Option<Swing> {
        let moving = shape.filter(|shape| shape.swings()).is_some_and(|shape| {
            let swing = shape.frequency(pull.strength, 1.0);
            let reach = |modes: &[(f64, f64)], half_waves: fn(u32) -> f64| {
                (0..)
                    .zip(modes)
                    .map(|(index, (height, rate))| {
                        height.abs()
                            + (rate / shape.frequency(pull.strength, half_waves(index))).abs()
                    })
                    .sum::<f64>()
            };
            (wrapped(self.angle - pull.angle).sin().abs() + ((self.spin - pull.turn) / swing).abs())
                * shape.width
                / 2.0
                + reach(&self.waves, mode)
                + reach(&self.ripples, ripple)
                >= SETTLED
        });
        let pairs = |modes: &[(f64, f64)]| -> Vec<[f64; 2]> {
            modes.iter().map(|&(height, rate)| [height, rate]).collect()
        };
        moving.then(|| Swing {
            tilt: wrapped(self.angle - FRAC_PI_2),
            spin: self.spin,
            waves: pairs(&self.waves),
            ripples: pairs(&self.ripples),
        })
    }
}

impl Sloshed<'_> {
    fn pull(&self, time: f64) -> Pull {
        let at = |time: f64| (self.frame)(time).apply(self.pivot);
        let (before, now, after) = (at(time - STEP), at(time), at(time + STEP));
        let acceleration =
            |before: f64, now: f64, after: f64| (after - 2.0 * now + before) / (STEP * STEP);
        let turn = heading(&(self.frame)(time - STEP))
            .zip(heading(&(self.frame)(time + STEP)))
            .map_or(0.0, |(earlier, later)| {
                let change = later - earlier;
                (change - PI * (change / PI).round()) / (2.0 * STEP)
            });
        Pull::new(
            self.liquid.gravity,
            Point::new(
                acceleration(before.x, now.x, after.x),
                acceleration(before.y, now.y, after.y),
            ),
            turn,
        )
    }

    /// The liquid under a straight surface whose normal points at `angle` in the scene, `None`
    /// while the frame flattens the plane.
    fn shape(&self, angle: f64, time: f64) -> Option<Shape> {
        Shape::new(
            self.vessel,
            &(self.frame)(time),
            angle,
            (self.amount)(time),
            &[],
        )
    }

    /// Surfaces at every instant of `times`, ascending and at least one.
    pub(crate) fn run(&self, times: &[f64]) -> Sloshing {
        let mut motion = Motion::new(&self.liquid, self.start);
        let mut surfaces = Vec::with_capacity(times.len());
        let mut time = times[0];
        for &until in times {
            while time < until - 1e-9 {
                let step = STEP.min(until - time);
                let shape = self.shape(motion.angle, time);
                motion.advance(&self.liquid, &self.pull(time), shape.as_ref(), &[], step);
                time += step;
            }
            surfaces.push(
                self.shape(motion.angle, until)
                    .map(|shape| motion.surface(&shape)),
            );
        }
        let end = motion.swing(&self.pull(time), self.shape(motion.angle, time).as_ref());
        Sloshing::new(surfaces, end)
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
