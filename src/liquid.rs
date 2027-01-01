//! Liquid moved by the motion of the container holding it and by the bodies lying in it.
//!
//! The surface swings as a pendulum towards the level the pull of gravity and of the container's
//! acceleration sets, at the pace of the first sloshing mode of the container's width and the
//! liquid's depth, and higher odd modes bend it. Bodies moving through the liquid push it, which
//! leans the swing, bends the odd modes and rings the even ones. The amount of liquid is kept, as
//! the level of the surface is solved for it beside the bodies under it at every instant. A pull
//! turned against gravity leaves the liquid where it lies, held there by the air over it.
//!
//! A solid the liquid carries sinks along the pull at a speed in proportion to it, clearing the
//! liquid from the surface down and packing into a pellet against the wall the pull points to.

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use serde::{Deserialize, Serialize};

use crate::asset::{Asset, Part, confining_outline};
use crate::cast::Placeholder;
use crate::geom::{Affine, Point, clip_convex, dot, extent, minus, plus, scaled};
use crate::timeline::Pose;

mod flow;
mod meniscus;

#[cfg(test)]
use flow::flow;
pub(crate) use flow::{Flow, Landing, spilling_rate};

/// Name of the part a container draws its liquid in.
pub const LIQUID_PART: &str = "liquid";

/// How a liquid answers the motion of its container and of the bodies in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Liquid {
    /// Downward pull in scene units per second squared. A weaker pull swings the liquid further
    /// and slower.
    pub gravity: f64,
    /// Fraction of the damping that would stop a swing without overshoot.
    pub damping: f64,
    /// Kinematic viscosity in square scene units per second, which takes height off a wave the
    /// faster the shorter it is.
    pub viscosity: f64,
    /// Waves bending the surface besides its swing, none for a straight surface. Each is an odd
    /// mode the container's motion stirs and an even mode only bodies stir.
    pub waves: u8,
    /// Mass per square scene unit, against which a body as dense neither sinks nor floats.
    pub density: f64,
    /// Push against a body moving through the liquid, per square scene unit of it under the
    /// surface and per scene unit per second it moves.
    pub drag: f64,
    /// Capillary length in scene units, over which the tension of the surface curves it along the
    /// walls it meets and stiffens its shorter waves, none when 0.
    pub capillary: f64,
    /// Angle in radians through the liquid, from 0 up to a half turn, at which its surface meets
    /// the walls. At 0 it climbs them as water does clean glass, and past a quarter turn it dips
    /// at them as mercury does.
    pub contact: f64,
    /// Solids it carries afloat, each in its own paint, none for a clear liquid.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub carries: Vec<Carried>,
    /// Tints over all of it, each in its own paint, given by the solids it or the liquids poured
    /// into it took up, none for a liquid in its own paint.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extracts: Vec<Extract>,
    /// Liquids of other paints than its container's it holds when the scene starts, none when
    /// all of it is in its container's paint.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mixed: Vec<Mixed>,
}

impl Default for Liquid {
    fn default() -> Self {
        Self {
            gravity: 4000.0,
            damping: 0.1,
            viscosity: 30.0,
            waves: 3,
            density: 1.0,
            drag: 10.0,
            capillary: 0.0,
            contact: 0.0,
            carries: Vec::new(),
            extracts: Vec::new(),
            mixed: Vec::new(),
        }
    }
}

impl Liquid {
    /// Checks the liquid's settings, the solids it carries, what they take up and its extracts.
    ///
    /// # Errors
    ///
    /// Returns [`LiquidError`] for a nonfinite or out-of-range setting, a share of a solid
    /// outside 0 up to but not including 1, a negative or nonfinite sedimentation coefficient,
    /// two solids in one paint, a negative, nonfinite or missing setting of what a solid takes up, two
    /// solids taking up one mass, a share of an extract outside 0 up to but not including 1, two
    /// extracts in one paint, or a share of a liquid mixed in outside 0 to 1 or shares of those
    /// adding up to more than 1.
    pub fn check(&self) -> Result<(), LiquidError> {
        for (setting, value, in_range) in [
            ("gravity", self.gravity, true),
            ("damping", self.damping, self.damping >= 0.0),
            ("viscosity", self.viscosity, self.viscosity >= 0.0),
            ("density", self.density, self.density > 0.0),
            ("drag", self.drag, self.drag >= 0.0),
            ("capillary", self.capillary, self.capillary >= 0.0),
            ("contact", self.contact, (0.0..=PI).contains(&self.contact)),
        ] {
            if !value.is_finite() || !in_range {
                return Err(LiquidError::OutOfRange { setting, value });
            }
        }
        for (index, carried) in self.carries.iter().enumerate() {
            if !(0.0..1.0).contains(&carried.share) {
                return Err(LiquidError::Share(carried.share));
            }
            if !carried.sedimentation.is_finite() || carried.sedimentation < 0.0 {
                return Err(LiquidError::Sedimentation(carried.sedimentation));
            }
            let earlier = &self.carries[..index];
            if earlier.iter().any(|earlier| earlier.paint == carried.paint) {
                return Err(LiquidError::Solids(carried.paint.clone()));
            }
            let Some(uptake) = &carried.takes_up else {
                continue;
            };
            if earlier
                .iter()
                .filter_map(|earlier| earlier.takes_up.as_ref())
                .any(|earlier| earlier.mass == uptake.mass)
            {
                return Err(LiquidError::Masses(uptake.mass.clone()));
            }
            if uptake.seconds.is_none() && uptake.material.is_none() {
                return Err(LiquidError::Unstated(uptake.mass.clone()));
            }
            for (setting, value) in [
                ("seconds", uptake.seconds.unwrap_or_default()),
                ("shaking", uptake.shaking),
                ("stirring", uptake.stirring),
            ] {
                if !value.is_finite() || value < 0.0 {
                    return Err(LiquidError::Uptake { setting, value });
                }
            }
        }
        for (index, extract) in self.extracts.iter().enumerate() {
            if !(0.0..1.0).contains(&extract.share) {
                return Err(LiquidError::Extract(extract.share));
            }
            if self.extracts[..index]
                .iter()
                .any(|earlier| earlier.paint == extract.paint)
            {
                return Err(LiquidError::Extracts(extract.paint.clone()));
            }
        }
        let mut total = 0.0;
        for mixed in &self.mixed {
            if !(0.0..=1.0).contains(&mixed.share) {
                return Err(LiquidError::Mixed(mixed.share));
            }
            total += mixed.share;
        }
        if total > 1.0 + 1e-9 {
            return Err(LiquidError::Mixes(total));
        }
        Ok(())
    }

    /// Tension of its surface over its density, in cubic scene units per second squared.
    pub(crate) fn tension(&self) -> f64 {
        self.gravity * self.capillary * self.capillary
    }
}

/// Opacity of a layer of a paint over a liquid of which a solid in that paint takes `share`,
/// rising steeply from 0 for no solid to 1 for nothing but solid.
pub(crate) fn veil(share: f64) -> f64 {
    share.sqrt()
}

/// A solid a liquid carries afloat, sinking through it under the pull into its layer of the
/// pellet, which lies under the layers of the solids sinking slower.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carried {
    /// Share of the liquid it is afloat in the solid takes, from 0 up to but not including 1.
    pub share: f64,
    /// Speed it sinks at in scene units per second under a pull of one scene unit per second
    /// squared, in seconds as a sedimentation coefficient is.
    pub sedimentation: f64,
    /// Paint of the solid, such as `slot:powder`. It packs in this paint and veils the liquid
    /// it is afloat in.
    pub paint: String,
    /// Mass of grains in the liquid's container it takes up while stirred, none when it takes up
    /// nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takes_up: Option<Uptake>,
}

/// A mass of grains a solid a liquid carries takes up, grain by grain from the top of the heap
/// down while the liquid is stirred, by its container shaken or by bodies moving through it as
/// hard as it states. A grain counts its stirring only while no grain of the mass under the
/// liquid lies over it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Uptake {
    /// Id of the instance of the mass, lying inside the container of the liquid.
    pub mass: String,
    /// Seconds a grain of the mean area of the mass moves under the stirred liquid with no grain
    /// over it before the liquid takes it up, a grain of another area taking them in proportion,
    /// those of its `material` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// Fill of the cast whose material gives the seconds it does not state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Placeholder>,
    /// Share of the liquid's gravity its container speeds up by, other than by whirling, past
    /// which the container stirs it.
    pub shaking: f64,
    /// Speed in scene units per second past which a body whose centre lies under the surface,
    /// moving through the liquid against its container, stirs it.
    pub stirring: f64,
    /// Paint of the extract each grain taken up deepens, which the liquid gains at share 0 when
    /// it holds none in that paint, none when the grains tint nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<String>,
}

/// What a solid a liquid took up gave it, tinting all of it in one paint. Liquid coming in
/// thins it and brings its own, each by its amount.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extract {
    /// Paint of the tint, such as `role:extract`.
    pub paint: String,
    /// Share of the liquid over the pellet the solid that gave it took when taken up, from 0 up
    /// to but not including 1, whose tint deepens as the veil of a solid afloat does.
    pub share: f64,
}

/// A liquid of another paint than its container's, mixed into the liquid it holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mixed {
    /// Paint of that liquid, such as `role:solvent`.
    pub paint: String,
    /// Share of all of the liquid it takes, from 0 to 1.
    pub share: f64,
}

/// Why a liquid's settings are invalid, or it cannot carry its solid, take up its mass or take
/// its tint.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LiquidError {
    /// A setting is nonfinite or outside its supported range.
    #[error("its liquid has an out-of-range {setting} of {value}")]
    OutOfRange {
        /// Name of the setting.
        setting: &'static str,
        /// Rejected value.
        value: f64,
    },
    /// The solid takes a share outside 0 up to but not including 1.
    #[error("its liquid carries a share {0} outside 0 up to but not including 1")]
    Share(f64),
    /// The solid sinks at a negative or unbounded speed.
    #[error("its liquid carries a solid of sedimentation coefficient {0}, negative or not finite")]
    Sedimentation(f64),
    /// Two solids are in the paint it names.
    #[error("its liquid carries two solids painted `{0}`")]
    Solids(String),
    /// Two solids take up the mass it names.
    #[error("its liquid carries two solids taking up `{0}`")]
    Masses(String),
    /// A setting of what the liquid takes up is negative or unbounded.
    #[error("its liquid takes up grains at a {setting} of {value}, negative or not finite")]
    Uptake {
        /// Name of the setting.
        setting: &'static str,
        /// Rejected value.
        value: f64,
    },
    /// It states neither how long it takes to take up the mass it names nor a material giving it.
    #[error("its liquid takes up `{0}` in no stated `seconds`, nor in those of a material")]
    Unstated(String),
    /// The liquid takes up what is no mass of grains lying inside its container.
    #[error("its liquid takes up `{0}`, which is no mass of grains lying inside it")]
    Mass(String),
    /// The extract takes a share outside 0 up to but not including 1.
    #[error("its liquid holds an extract of share {0} outside 0 up to but not including 1")]
    Extract(f64),
    /// Two extracts are in the paint it names.
    #[error("its liquid holds two extracts painted `{0}`")]
    Extracts(String),
    /// A liquid mixed in takes a share outside 0 to 1.
    #[error("its liquid mixes in a share {0} outside 0 to 1")]
    Mixed(f64),
    /// The liquids mixed in take shares adding up to more than all of it.
    #[error("its liquid mixes in shares adding up to {0}, more than 1")]
    Mixes(f64),
}

/// Where the solids a liquid carries lie at one instant, by default packing towards the floor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sediment {
    /// Where each solid lies, in the order the liquid carries them, one stated nowhere afloat in
    /// all of the liquid with none of it packed.
    pub layers: Vec<Deposit>,
    /// Angle in radians, in the container's units, of the direction from the liquid into the
    /// pellet.
    pub towards: f64,
}

impl Default for Sediment {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            towards: FRAC_PI_2,
        }
    }
}

impl Sediment {
    /// Whether `other` holds as much of each solid packed and as much turbid liquid of each
    /// within a hundredth of the full liquid, its pellet packed the same way within half a
    /// degree.
    #[must_use]
    pub fn close(&self, other: &Self) -> bool {
        let near = |first: f64, second: f64| (first - second).abs() <= 0.01;
        let packed = |sediment: &Self| sediment.layers.iter().map(|layer| layer.pellet).sum();
        self.layers.len() == other.layers.len()
            && self.layers.iter().zip(&other.layers).all(|(mine, theirs)| {
                near(mine.pellet, theirs.pellet) && near(mine.afloat, theirs.afloat)
            })
            && (libm::fmaximum_num(packed(self), packed(other)) < 0.01
                || wrapped(self.towards - other.towards).abs() <= 0.5_f64.to_radians())
    }
}

/// Where one solid a liquid carries lies at one instant, by default none of it packed or afloat.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Deposit {
    /// Area of its layer of the pellet, as a share of the liquid its container holds when full.
    pub pellet: f64,
    /// Area of the liquid it is still afloat in, as the same share.
    pub afloat: f64,
}

const STEP: f64 = 1.0 / 600.0;

/// Largest turn in radians of the fastest swing or wave within one slice of a step, small enough
/// for a strong pull to keep the stepping stable.
const STABLE_TURN: f64 = 0.5;

const NUDGE: f64 = 0.01;

const WAVE_COLUMNS: u32 = 24;

const SETTLED: f64 = 0.5;

/// Share of the shallowest depth under a surface the waves and ripples reach together at most,
/// past which they break.
const BREAKING: f64 = 0.5;

/// Seconds over which the bottom takes up a push that does not last.
const SETTLING: f64 = 0.25;

fn unit(vector: Point) -> Point {
    let length = libm::hypot(vector.x, vector.y);
    Point::new(vector.x / length, vector.y / length)
}

/// Point `fraction` of the way from `from` to `to`.
fn between(from: Point, to: Point, fraction: f64) -> Point {
    plus(from, scaled(minus(to, from), fraction))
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
pub(crate) fn area(polygon: &[Point]) -> f64 {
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

/// Twice the signed area of the triangle the origin spans with the side from `previous` to
/// `point`.
fn cross(previous: Point, point: Point) -> f64 {
    previous.x * point.y - point.x * previous.y
}

/// A polygon with the depth of its corners along a normal, for its areas beyond many levels.
struct Sounded {
    corners: Vec<Sounding>,
}

/// A corner of a sounded polygon, with the side that ends at it.
struct Sounding {
    corner: Point,
    depth: f64,
    cross: f64,
}

impl Sounded {
    fn new(polygon: &[Point], normal: Point) -> Self {
        Self {
            corners: sides(polygon)
                .map(|(previous, corner)| Sounding {
                    corner,
                    depth: dot(corner, normal),
                    cross: cross(previous, corner),
                })
                .collect(),
        }
    }

    /// Area where the depth is at least `level`, bit for bit that of the polygon `clip` keeps.
    fn beyond(&self, level: f64) -> f64 {
        let crossing = |from: &Sounding, to: &Sounding| {
            let (from_side, to_side) = (from.depth - level, to.depth - level);
            between(from.corner, to.corner, from_side / (from_side - to_side))
        };
        let Some(deep) = self
            .corners
            .iter()
            .rposition(|sounding| sounding.depth >= level)
        else {
            return 0.0;
        };
        let mut kept = self
            .corners
            .get(deep + 1)
            .map_or(self.corners[deep].corner, |next| {
                crossing(&self.corners[deep], next)
            });
        let mut previous = &self.corners[self.corners.len() - 1];
        let mut twice = 0.0;
        for sounding in &self.corners {
            match (previous.depth >= level, sounding.depth >= level) {
                (true, true) => {
                    twice += sounding.cross;
                    kept = sounding.corner;
                }
                (true, false) => {
                    let out = crossing(previous, sounding);
                    twice += cross(kept, out);
                    kept = out;
                }
                (false, true) => {
                    let into = crossing(previous, sounding);
                    twice += cross(kept, into);
                    twice += cross(into, sounding.corner);
                    kept = sounding.corner;
                }
                (false, false) => {}
            }
            previous = sounding;
        }
        twice.abs() / 2.0
    }
}

/// The inside of a container, a polygon in the units of the liquid drawn in it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Vessel {
    outline: Vec<Point>,
    capacity: f64,
}

impl Vessel {
    /// A vessel bounded by `outline`, absent when it encloses no area.
    pub(crate) fn new(outline: Vec<Point>) -> Option<Self> {
        let capacity = area(&outline);
        (capacity > 1e-9).then_some(Self { outline, capacity })
    }

    /// Area of the whole inside.
    pub(crate) fn capacity(&self) -> f64 {
        self.capacity
    }

    /// Area of the inside lying where `point · normal` is at least `level`.
    fn area_beyond(&self, normal: Point, level: f64) -> f64 {
        Sounded::new(&self.outline, normal).beyond(level)
    }

    /// Area of the inside lying where `point · normal` is at least `level` for both pairs.
    fn area_beyond_both(&self, first: (Point, f64), second: (Point, f64)) -> f64 {
        area(&clip(
            &clip(&self.outline, first.0, first.1),
            second.0,
            second.1,
        ))
    }

    /// Area of the inside on the liquid's side of a surface across `normal` drawn through
    /// `curve`, each point of it its position along the surface and its depth across it, and
    /// beyond either end on the liquid's side of the depth of that end. Where the curve folds
    /// back along the surface, the area under the stretch running back counts against it.
    fn area_under(&self, normal: Point, curve: &[(f64, f64)]) -> f64 {
        let along = Point::new(normal.y, -normal.x);
        let back = scaled(along, -1.0);
        let strips: f64 = curve
            .windows(2)
            .map(|pair| {
                let (from, to, sign) = if pair[0].0 <= pair[1].0 {
                    (pair[0], pair[1], 1.0)
                } else {
                    (pair[1], pair[0], -1.0)
                };
                if to.0 - from.0 <= 1e-12 {
                    return 0.0;
                }
                let slope = (to.1 - from.1) / (to.0 - from.0);
                sign * area(&clip(
                    &clip(&clip(&self.outline, along, from.0), back, -to.0),
                    minus(normal, scaled(along, slope)),
                    from.1 - slope * from.0,
                ))
            })
            .sum();
        strips
            + curve.first().map_or(0.0, |&(first, depth)| {
                self.area_beyond_both((back, -first), (normal, depth))
            })
            + curve.last().map_or(0.0, |&(last, depth)| {
                self.area_beyond_both((along, last), (normal, depth))
            })
    }

    /// Level of a surface across `normal` holding `amount` beyond it beside the polygons
    /// `displaced`, which lie inside it and apart.
    fn level(&self, normal: Point, amount: f64, displaced: &[Vec<Point>]) -> f64 {
        let (mut low, mut high) = extent(self.outline.iter().copied(), normal);
        let outline = Sounded::new(&self.outline, normal);
        let displaced: Vec<Sounded> = displaced
            .iter()
            .map(|piece| Sounded::new(piece, normal))
            .collect();
        for _ in 0..60 {
            let middle = f64::midpoint(low, high);
            let last = middle <= low || middle >= high;
            let taken: f64 = displaced.iter().map(|piece| piece.beyond(middle)).sum();
            if outline.beyond(middle) - taken > amount {
                low = middle;
            } else {
                high = middle;
            }
            if last {
                break;
            }
        }
        f64::midpoint(low, high)
    }

    /// Least and greatest position along the surface across `normal` at `level` where it meets
    /// the outline, absent when it misses the inside.
    fn chord(&self, normal: Point, level: f64) -> Option<(f64, f64)> {
        self.ends(normal, level)
            .map(|((low, _), (high, _))| (low, high))
    }

    /// Least and greatest position along the surface across `normal` at `level` where it meets
    /// the outline, each with the unit direction of the side it meets there pointing out of the
    /// liquid, absent when it misses the inside.
    fn ends(&self, normal: Point, level: f64) -> Option<((f64, Point), (f64, Point))> {
        let along = Point::new(normal.y, -normal.x);
        let mut ends: Option<((f64, Point), (f64, Point))> = None;
        for (previous, point) in sides(&self.outline) {
            let (previous_side, side) = (dot(previous, normal) - level, dot(point, normal) - level);
            if (previous_side >= 0.0) != (side >= 0.0) {
                let crossing = between(previous, point, previous_side / (previous_side - side));
                let outwards = if side >= 0.0 {
                    minus(previous, point)
                } else {
                    minus(point, previous)
                };
                let end = (dot(crossing, along), unit(outwards));
                ends = Some(ends.map_or((end, end), |(low, high)| {
                    (
                        if end.0 < low.0 { end } else { low },
                        if end.0 > high.0 { end } else { high },
                    )
                }));
            }
        }
        ends.filter(|((low, _), (high, _))| high > low)
    }

    /// Whether `amount` leaves no room in it beside the polygons `displaced`, which lie inside it
    /// and apart.
    fn filled(&self, amount: f64, displaced: &[Vec<Point>]) -> bool {
        let least = self.capacity * 1e-9;
        let taken: f64 = displaced.iter().map(|piece| area(piece)).sum();
        amount > least && self.capacity - taken - amount <= least
    }

    /// Level across `normal` of the inside's furthest reach against it, with the least and
    /// greatest position along the surface of the corners there.
    fn brim(&self, normal: Point) -> (f64, (f64, f64)) {
        let (top, bottom) = extent(self.outline.iter().copied(), normal);
        let reached = top + (bottom - top) * 1e-9;
        let corners = self
            .outline
            .iter()
            .copied()
            .filter(|&corner| dot(corner, normal) <= reached);
        (top, extent(corners, Point::new(normal.y, -normal.x)))
    }

    /// The inside lying within the convex polygon `region`.
    pub(crate) fn within(&self, region: &[Point]) -> Vec<Point> {
        clip_convex(&self.outline, region)
    }

    /// Area of the inside lying within the convex polygon `region`.
    pub(crate) fn area_within(&self, region: &[Point]) -> f64 {
        area(&self.within(region))
    }

    /// The inside short of what lies where `point · towards` exceeds `level`, absent when that
    /// leaves no area.
    fn short_of(&self, towards: Point, level: f64) -> Option<Self> {
        Self::new(clip(
            &self.outline,
            Point::new(-towards.x, -towards.y),
            -level,
        ))
    }

    /// Whether `point` lies inside.
    fn contains(&self, point: Point) -> bool {
        encloses(&self.outline, point)
    }
}

/// Inside of the clip confining the `liquid` part of `asset`, absent when no clip confines it.
pub(crate) fn vessel_of(asset: &dyn Asset) -> Option<Vessel> {
    Vessel::new(confining_outline(
        &asset.render(),
        LIQUID_PART,
        asset.info().view_box,
    )?)
}

/// Corners of the `liquid` part `part` drawn in `pose`, in the units it is posed in.
pub(crate) fn liquid_corners(part: &Part, pose: &Pose) -> [Point; 4] {
    let posed = pose.affine_along(part.pivot, part.axis);
    part.bounds.corners().map(|corner| posed.apply(corner))
}

/// Area of `vessel` that its `liquid` part `part` covers drawn in `pose`.
pub(crate) fn covered(vessel: &Vessel, part: &Part, pose: &Pose) -> f64 {
    vessel.area_within(&liquid_corners(part, pose))
}

/// The least scale down at which the `liquid` part `part`, drawn otherwise in `pose`, covers
/// `amount` of `vessel`, `pose`'s own scale when it covers that already.
pub(crate) fn covering(vessel: &Vessel, part: &Part, pose: &Pose, amount: f64) -> f64 {
    let covered = |scale_y: f64| covered(vessel, part, &Pose { scale_y, ..*pose });
    if (covered(pose.scale_y) - amount).abs() <= 1e-9 * vessel.capacity() {
        return pose.scale_y;
    }
    let (mut low, mut high) = (0.0, libm::fmaximum_num(pose.scale_y, 1.0));
    while covered(high) < amount && high < 1e6 {
        high *= 2.0;
    }
    for _ in 0..60 {
        let middle = f64::midpoint(low, high);
        if covered(middle) < amount {
            low = middle;
        } else {
            high = middle;
        }
    }
    high
}

/// Area the `liquid` part `part` of a tool asks of `vessel` drawn in `pose`. It is what the part
/// covers while its scale down lies between none and one, growing on past either end by what it
/// covers at one for each unit of scale.
pub(crate) fn asked(vessel: &Vessel, part: &Part, pose: &Pose) -> f64 {
    if (0.0..=1.0).contains(&pose.scale_y) {
        return covered(vessel, part, pose);
    }
    let within = pose.scale_y.clamp(0.0, 1.0);
    covered(
        vessel,
        part,
        &Pose {
            scale_y: within,
            ..*pose
        },
    ) + (pose.scale_y - within)
        * covered(
            vessel,
            part,
            &Pose {
                scale_y: 1.0,
                ..*pose
            },
        )
}

/// Scale down at which the `liquid` part `part` of a tool, drawn otherwise in `pose`, asks
/// `amount` of `vessel` as [`asked`] measures it.
pub(crate) fn asking(vessel: &Vessel, part: &Part, pose: &Pose, amount: f64) -> f64 {
    let full = covered(
        vessel,
        part,
        &Pose {
            scale_y: 1.0,
            ..*pose
        },
    );
    if full <= 1e-12 {
        return pose.scale_y;
    }
    if amount <= 0.0 {
        amount / full
    } else if amount >= full {
        1.0 + (amount - full) / full
    } else {
        covering(
            vessel,
            part,
            &Pose {
                scale_y: 0.5,
                ..*pose
            },
            amount,
        )
    }
}

/// Turn in degrees, from none to a half turn, after which `vessel` holds no more than `keep`
/// under the lower end of `opening` while `frame` gives the scene frame of its units turned by
/// that much, with that lower end in the vessel's units. Gravity pulls down the scene.
pub(crate) fn pouring_turn(
    vessel: &Vessel,
    opening: &Opening,
    frame: impl Fn(f64) -> Affine,
    keep: f64,
) -> (f64, Point) {
    let lip = |turn: f64| {
        let [_, b, _, d, ..] = frame(turn).matrix();
        let normal = unit(Point::new(b, d));
        let [first, last] = opening.ends;
        let lower = if dot(first, normal) >= dot(last, normal) {
            first
        } else {
            last
        };
        (vessel.area_beyond(normal, dot(lower, normal)), lower)
    };
    let (mut low, mut high) = (0.0, 180.0);
    if lip(high).0 > keep {
        return (high, lip(high).1);
    }
    for _ in 0..50 {
        let middle = f64::midpoint(low, high);
        if lip(middle).0 > keep {
            low = middle;
        } else {
            high = middle;
        }
    }
    (high, lip(high).1)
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
    /// Position along the surface and height above the straight surface of each point the
    /// tension curves it through from one wall to the other, none for a liquid of no tension.
    meniscus: Vec<(f64, f64)>,
    /// Whether the liquid is too shallow to swing, every corner of its outline then lying on one
    /// point, so a straight move between two such outlines encloses nothing.
    dry: bool,
}

impl Surface {
    /// Height the waves and ripples raise the surface by at `across`, from 0 where it first
    /// meets the inside to 1 where it last does.
    fn bend(&self, across: f64) -> f64 {
        let bend = |heights: &[f64], half_waves: fn(u32) -> f64| -> f64 {
            (0..)
                .zip(heights)
                .map(|(index, height)| height * libm::cos(half_waves(index) * PI * across))
                .sum()
        };
        bend(&self.waves, mode) + bend(&self.ripples, ripple)
    }

    /// Point of the surface at `across`, from 0 where it first meets the inside to 1 where it
    /// last does, moved `sunk` further into the liquid.
    fn at(&self, across: f64, sunk: f64) -> Point {
        let (start, width) = self.chord;
        placed(
            self.normal,
            start + width * across,
            self.level - self.bend(across) + sunk,
        )
    }

    /// Share of the chord, from 0 where the surface first meets the inside to 1 where it last
    /// does, at `position` along it, the nearer end beyond the chord.
    fn across(&self, position: f64) -> f64 {
        let (start, width) = self.chord;
        if width > 1e-9 {
            ((position - start) / width).clamp(0.0, 1.0)
        } else {
            0.5
        }
    }

    /// Level across its normal of the surface where it passes `point`, the level of the nearer
    /// end beyond the chord.
    fn level_at(&self, point: Point) -> f64 {
        let along = Point::new(self.normal.y, -self.normal.x);
        dot(self.at(self.across(dot(point, along)), 0.0), self.normal)
    }

    /// Position along the surface and depth across it of each point of the curve its tension
    /// bends it into, the waves and ripples bending it further, moved `sunk` further into the
    /// liquid.
    fn depths(&self, sunk: f64) -> Vec<(f64, f64)> {
        self.meniscus
            .iter()
            .map(|&(position, height)| {
                (
                    position,
                    self.level - height - self.bend(self.across(position)) + sunk,
                )
            })
            .collect()
    }

    /// It with the curve its tension bends it into raised or lowered as one to draw in `vessel`
    /// as much as its straight surface does.
    fn holding(mut self, vessel: &Vessel) -> Self {
        let width = self.chord.1;
        if self.meniscus.is_empty() || width <= 1e-9 {
            return self;
        }
        let depths = self.depths(0.0);
        let straight = vessel.area_beyond(self.normal, self.level);
        let missed = |raised: f64| {
            let raised: Vec<(f64, f64)> = depths
                .iter()
                .map(|&(position, depth)| (position, depth - raised))
                .collect();
            vessel.area_under(self.normal, &raised) - straight
        };
        let mut tried = (0.0, missed(0.0));
        let mut raised = -tried.1 / width;
        for _ in 0..8 {
            let missing = missed(raised);
            if missing.abs() <= 1e-9 * straight || (missing - tried.1).abs() <= 1e-15 {
                break;
            }
            let next = raised - missing * (raised - tried.0) / (missing - tried.1);
            tried = (raised, missing);
            raised = next;
        }
        for (_, height) in &mut self.meniscus {
            *height += raised;
        }
        self
    }

    /// Corners of a polygon whose overlap with `vessel` is the liquid, the surface drawn through
    /// as many of them as `waves` asks for, the same count at every instant, all on the corner of
    /// `vessel` deepest along the normal while the liquid is too shallow to swing.
    pub(crate) fn outline(&self, vessel: &Vessel) -> Vec<Point> {
        self.sunk(vessel, 0.0)
    }

    /// Corners of a polygon whose overlap with `vessel` is the liquid turbid with the solid
    /// `stratum` of `bed` describes, as many as [`Self::outline`] gives. Its top takes the same
    /// share of the depth of every column between the surface and the floor of the liquid over
    /// the pellet, so it is the surface while none of the solid has cleared and lies flat on the
    /// floor while none is afloat.
    pub(crate) fn turbid(&self, vessel: &Vessel, bed: &Bed, stratum: &Stratum) -> Vec<Point> {
        let depth = bed.floor - self.level;
        let kept = if depth > f64::EPSILON {
            (1.0 - stratum.front / depth).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let lowered = |heights: &[f64]| heights.iter().map(|height| height * kept).collect();
        Self {
            normal: self.normal,
            level: self.level,
            chord: self.chord,
            waves: lowered(&self.waves),
            ripples: lowered(&self.ripples),
            meniscus: self
                .meniscus
                .iter()
                .map(|&(position, height)| (position, height * kept))
                .collect(),
            dry: self.dry,
        }
        .sunk(vessel, stratum.front)
    }

    /// [`Self::outline`] with the surface moved `sunk` further into the liquid.
    fn sunk(&self, vessel: &Vessel, sunk: f64) -> Vec<Point> {
        let normal = self.normal;
        let along = Point::new(normal.y, -normal.x);
        let (first, last) = extent(vessel.outline.iter().copied(), along);
        let (_, deepest) = extent(vessel.outline.iter().copied(), normal);
        let pad = 1.0 + (last - first) * 0.05;
        let through: Vec<Point> = if !self.meniscus.is_empty() {
            self.depths(sunk)
                .into_iter()
                .map(|(position, depth)| placed(normal, position, depth))
                .collect()
        } else if self.waves.is_empty() {
            Vec::new()
        } else {
            (0..=WAVE_COLUMNS)
                .map(|column| self.at(f64::from(column) / f64::from(WAVE_COLUMNS), sunk))
                .collect()
        };
        let (left, right) = match (through.first(), through.last()) {
            (Some(&left), Some(&right)) => (left, right),
            _ => (self.at(0.0, sunk), self.at(1.0, sunk)),
        };
        let mut corners = Vec::with_capacity(through.len() + 4);
        corners.push(placed(normal, first - pad, dot(left, normal)));
        corners.extend(through);
        corners.extend([
            placed(normal, last + pad, dot(right, normal)),
            placed(normal, last + pad, deepest + pad),
            placed(normal, first - pad, deepest + pad),
        ]);
        if self.dry
            && let Some(&bottom) = vessel
                .outline
                .iter()
                .max_by(|one, other| dot(**one, normal).total_cmp(&dot(**other, normal)))
        {
            corners.fill(bottom);
        }
        corners
    }

    /// Share of the surface lying outside every polygon of `covers`.
    pub(crate) fn shown(&self, covers: &[&[Point]]) -> f64 {
        let shown = (0..=WAVE_COLUMNS)
            .filter(|&column| {
                let point = self.at(f64::from(column) / f64::from(WAVE_COLUMNS), 0.0);
                !covers.iter().any(|cover| encloses(cover, point))
            })
            .count();
        let shown = u32::try_from(shown).expect("at most WAVE_COLUMNS + 1 points are counted");
        f64::from(shown) / f64::from(WAVE_COLUMNS + 1)
    }
}

/// Where the solids a liquid carries lie at one instant, in the units of its vessel.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Bed {
    /// Unit vector from the liquid into the pellet.
    towards: Point,
    /// `point · normal` of the deepest point of the liquid over the pellet, along the normal of
    /// the surface.
    floor: f64,
    /// Where each solid lies, in the order the liquid carries them.
    pub(crate) strata: Vec<Stratum>,
}

/// Where one solid a liquid carries lies at one instant, in the units of its vessel.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stratum {
    /// `point · towards` of the top of its layer of the pellet.
    top: f64,
    /// `point · towards` of the bottom of its layer of the pellet, absent for the lowest, which
    /// reaches past the vessel.
    bottom: Option<f64>,
    /// Distance below the straight surface of the line between the liquid clear of it and the
    /// liquid it is afloat in.
    front: f64,
    /// Share of the liquid it is afloat in the solid takes.
    share: f64,
}

impl Bed {
    /// Corners of a polygon whose overlap with `vessel` is the layer of the pellet `stratum`
    /// gives, four at every instant.
    pub(crate) fn pellet(&self, vessel: &Vessel, stratum: &Stratum) -> Vec<Point> {
        let towards = self.towards;
        let along = Point::new(towards.y, -towards.x);
        let (first, last) = extent(vessel.outline.iter().copied(), along);
        let pad = 1.0 + (last - first) * 0.05;
        let bottom = stratum
            .bottom
            .unwrap_or_else(|| extent(vessel.outline.iter().copied(), towards).1 + pad);
        vec![
            placed(towards, first - pad, stratum.top),
            placed(towards, last + pad, stratum.top),
            placed(towards, last + pad, bottom),
            placed(towards, first - pad, bottom),
        ]
    }

    /// Where no solid lies under `surface` in `vessel`.
    pub(crate) fn clear(vessel: &Vessel, surface: &Surface) -> Self {
        Self {
            towards: surface.normal,
            floor: extent(vessel.outline.iter().copied(), surface.normal).1,
            strata: Vec::new(),
        }
    }

    /// Adds a solid lying under `surface` in `vessel` with nothing of it packed and nothing
    /// afloat, on top of the pellet.
    pub(crate) fn clear_stratum(&mut self, vessel: &Vessel, surface: &Surface) {
        let top = self
            .strata
            .iter()
            .map(|stratum| stratum.top)
            .reduce(libm::fminimum_num)
            .unwrap_or_else(|| extent(vessel.outline.iter().copied(), self.towards).1);
        self.strata.push(Stratum {
            top,
            bottom: Some(top),
            front: libm::fmaximum_num(self.floor - surface.level, 0.0),
            share: 0.0,
        });
    }
}

impl Stratum {
    /// Opacity of the veil of the solid's paint over the liquid it is afloat in.
    pub(crate) fn veil(&self) -> f64 {
        veil(self.share)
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

/// The surface of a liquid at one instant, and where the solids it carries lie under it, absent
/// when it carries none.
pub(crate) type Instant = (Surface, Option<Bed>);

/// How a liquid moves and what it holds at one instant, as a scene starting there takes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Moment {
    /// How it moves, absent when it lies still.
    pub(crate) swing: Option<Swing>,
    /// Where the solids it carries lie, absent when it carries none.
    pub(crate) sediment: Option<Sediment>,
    /// The solids it carries, none for a clear liquid.
    pub(crate) carries: Vec<Carried>,
    /// The tints over it, none while it is in its own paint.
    pub(crate) extracts: Vec<Extract>,
}

/// What the liquid of one vessel does at the instants asked for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sloshing {
    /// One surface per instant, an instant whose frame leaves the vessel no area taking the
    /// surface of the one before, or of the first with an area, none when no instant has one.
    pub(crate) surfaces: Vec<Surface>,
    /// Where the solids the liquid carries lie at the instant of each of `surfaces`, each bed
    /// holding as many as it carries after the last instant, none when it never carries one.
    pub(crate) beds: Vec<Bed>,
    /// The solids the liquid carries after the last instant.
    pub(crate) carried: Vec<Carried>,
    /// How the liquid moves after the last instant, absent when it lies still.
    pub(crate) end: Option<Swing>,
    /// Where the solids the liquid carries lie at the first instant, absent when it carries none
    /// then.
    pub(crate) initial: Option<Sediment>,
    /// Where the solids the liquid carries lie after the last instant, absent when it carries
    /// none.
    pub(crate) sediment: Option<Sediment>,
    /// Area of the liquid at each instant, in the vessel's units.
    pub(crate) amounts: Vec<f64>,
    /// Whether liquid left the vessel or came into it.
    pub(crate) flowed: bool,
    /// Corners of the stream leaving the vessel at each instant in scene units, as many at every
    /// instant, none when nothing leaves it.
    pub(crate) stream: Vec<Vec<Point>>,
    /// When liquid that falls out of view left the vessel first and when such liquid left the
    /// view last, absent when all of it lands.
    pub(crate) spilled: Option<(f64, f64)>,
    /// Whether liquid that left the vessel still falls at the last instant.
    pub(crate) falling: bool,
    /// When the tool first and last drew up or let out less than its amount asks, absent when
    /// it never did or is no tool.
    pub(crate) short: Option<(f64, f64)>,
    /// Paints of the extracts of the liquids moved at once.
    pub(crate) tinted: std::rc::Rc<[String]>,
    /// Share of each of `tinted` in the liquid at the instant of each of `surfaces`, none when
    /// it is in no tint throughout.
    pub(crate) tints: Vec<Mix>,
    /// Paints of the liquids moved at once.
    pub(crate) paints: std::rc::Rc<[String]>,
    /// Index among `paints` of the paint its container starts in.
    pub(crate) paint: usize,
    /// Share of each of `paints` in the liquid at the instant of each of `surfaces`, none when
    /// it is all in the paint its container starts in throughout.
    pub(crate) mixes: Vec<Mix>,
    /// Opacity of the liquid at the instant of each of `surfaces`.
    pub(crate) opacities: Vec<f64>,
    /// The liquids of other paints than the one its container ends in that the liquid holds after
    /// the last instant, none when it holds no liquid.
    pub(crate) mixed: Vec<Mixed>,
}

/// Share of each paint of the liquids moved at once in one liquid.
pub(crate) type Mix = std::rc::Rc<[f64]>;

impl Sloshing {
    /// The surface and where the solids lie at each instant of `instants`, each instant without
    /// them taking the one before, or the first present, with how the liquid moves after the
    /// last, `end`, the solids it `carried` and where those lie at the first instant and after
    /// the last, with nothing coming in or leaving and no tint.
    pub(crate) fn new(
        instants: Vec<Option<Instant>>,
        end: Option<Swing>,
        carried: Vec<Carried>,
        (initial, sediment): (Option<Sediment>, Option<Sediment>),
    ) -> Self {
        let mut held = instants.iter().flatten().next().cloned();
        let (surfaces, beds): (Vec<Surface>, Vec<Option<Bed>>) = instants
            .into_iter()
            .map(|instant| match instant {
                Some(instant) => {
                    held = Some(instant.clone());
                    Some(instant)
                }
                None => held.clone(),
            })
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
            .into_iter()
            .unzip();
        Self {
            surfaces,
            beds: beds.into_iter().flatten().collect(),
            carried,
            end,
            initial,
            sediment,
            amounts: Vec::new(),
            flowed: false,
            stream: Vec::new(),
            spilled: None,
            falling: false,
            short: None,
            tinted: std::rc::Rc::new([]),
            tints: Vec::new(),
            paints: std::rc::Rc::new([]),
            paint: 0,
            mixes: Vec::new(),
            opacities: Vec::new(),
            mixed: Vec::new(),
        }
    }

    /// The tints over the liquid at the instant `at` of `surfaces`, none while it holds no
    /// liquid.
    pub(crate) fn extracts(&self, at: usize) -> Vec<Extract> {
        let (Some(shares), Some(&amount)) = (self.tints.get(at), self.amounts.get(at)) else {
            return Vec::new();
        };
        if amount <= 0.0 {
            return Vec::new();
        }
        tinting(&self.tinted, shares)
    }
}

/// An extract in each of `paints` that `shares` gives a share above 0.
pub(crate) fn tinting(paints: &[String], shares: &[f64]) -> Vec<Extract> {
    paints
        .iter()
        .zip(shares)
        .filter(|&(_, &share)| share > 0.0)
        .map(|(paint, &share)| Extract {
            paint: paint.clone(),
            share,
        })
        .collect()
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
            angle: libm::atan2(pull.y, pull.x),
            strength: libm::fmaximum_num(libm::hypot(pull.x, pull.y), 1e-6),
            turn,
        }
    }

    /// Strength of the pull along the unit vector `direction` in the scene, negative where it
    /// pulls the other way.
    pub(crate) fn along(&self, direction: Point) -> f64 {
        self.strength * (direction.x * libm::cos(self.angle) + direction.y * libm::sin(self.angle))
    }
}

/// A force in the scene a body puts on the liquid, the point of the scene it acts at, the width
/// across the surface and the depth under that point it spreads over evenly, none at a point.
/// Liquid holds against a `lasting` push for as long as it lasts, and the bottom takes what stays
/// of one that does not, as of liquid falling in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Push {
    pub(crate) at: Point,
    pub(crate) force: Point,
    pub(crate) width: f64,
    pub(crate) plunge: f64,
    pub(crate) lasting: bool,
}

/// Whether `frame` flattens the plane onto a line or a point.
fn flattens(frame: &Affine) -> bool {
    frame.determinant().abs() <= 1e-9
}

/// Angle in the scene of the first axis of `frame`, `None` while `frame` flattens the plane.
fn heading(frame: &Affine) -> Option<f64> {
    let [a, b, ..] = frame.matrix();
    (!flattens(frame)).then(|| libm::atan2(b, a))
}

/// Unit vector in the units `frame` maps to the scene across the lines the scene's direction at
/// `angle` crosses at right angles, and the scene units per such unit along it, `None` while
/// `frame` flattens the plane.
fn inward(frame: &Affine, angle: f64) -> Option<(Point, f64)> {
    if flattens(frame) {
        return None;
    }
    let [a, b, c, d, ..] = frame.matrix();
    let pulled = Point::new(
        a * libm::cos(angle) + b * libm::sin(angle),
        c * libm::cos(angle) + d * libm::sin(angle),
    );
    Some((unit(pulled), libm::hypot(pulled.x, pulled.y)))
}

/// Where liquid leaves a vessel and comes into it, in the units of the vessel.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Opening {
    /// Ends of the chord across the inside.
    ends: [Point; 2],
    /// Unit vector across the chord out of the vessel.
    outward: Point,
}

impl Opening {
    /// The chord across `vessel` at the height of `mouth`, facing the side of it holding less of
    /// the inside, absent when that height misses the inside or only touches it.
    pub(crate) fn new(vessel: &Vessel, mouth: Point) -> Option<Self> {
        let down = Point::new(0.0, 1.0);
        let (left, right) = vessel
            .chord(down, mouth.y)
            .filter(|(left, right)| (right - left).abs() > 1e-9)?;
        let below = vessel.area_beyond(down, mouth.y);
        Some(Self {
            ends: [Point::new(left, mouth.y), Point::new(right, mouth.y)],
            outward: if 2.0 * below >= vessel.capacity() {
                Point::new(0.0, -1.0)
            } else {
                down
            },
        })
    }

    /// Ends of the chord across the inside.
    pub(crate) fn ends(&self) -> [Point; 2] {
        self.ends
    }
}

/// A tool drawing liquid up at its intake and letting it out at its tip, in the units of the
/// vessel it holds the liquid in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tool {
    pub(crate) tip: Point,
    pub(crate) intake: Point,
}

/// A liquid in a vessel whose units `frame` maps to the scene at every instant, holding the area
/// `amount` gives in those units at every instant and what came in through `opening` less what
/// left through it, pushed by the motion of the vessel's `pivot` and its turning, and moving as
/// `start` says at the first instant, else at rest. What it carries lies as `sediment` says at
/// the first instant, else afloat in all of it. Nothing passes the opening while `closed`
/// holds. A vessel that is a `tool` holds `amount` by drawing the rise of it from the liquid its
/// intake lies in and letting the fall of it out at its tip. Outside `present` the vessel is not
/// drawn and nothing passes in or out of it or stands in it. Once present, it carries on with the
/// liquid of the vessel it `succeeds` among those moved at once.
pub(crate) struct Sloshed<'a> {
    pub(crate) liquid: &'a Liquid,
    pub(crate) vessel: &'a Vessel,
    pub(crate) frame: &'a dyn Fn(f64) -> Affine,
    pub(crate) amount: &'a dyn Fn(f64) -> f64,
    /// Pull in the scene that the turning out of the drawing of what carries the vessel adds at
    /// every instant.
    pub(crate) whirled: &'a dyn Fn(f64) -> Point,
    /// Area the vessel holds when full, the unit of every [`Sediment`].
    pub(crate) full: f64,
    pub(crate) pivot: Point,
    pub(crate) start: Option<&'a Swing>,
    pub(crate) sediment: Option<&'a Sediment>,
    pub(crate) opening: Option<&'a Opening>,
    pub(crate) closed: &'a dyn Fn(f64) -> bool,
    pub(crate) tool: Option<&'a Tool>,
    pub(crate) present: core::ops::Range<f64>,
    pub(crate) succeeds: Option<usize>,
    /// Paint its liquid starts in, and of what its keyed amount adds until the first of
    /// `repaints`.
    pub(crate) paint: &'a str,
    /// Opacity its container draws its liquid with until the first of `repaints`, from 0 to 1.
    pub(crate) opacity: f64,
    /// The changes of that paint and opacity, in order.
    pub(crate) repaints: &'a [Repaint],
}

/// A change of the paint and opacity a container gives its liquid.
pub(crate) struct Repaint {
    pub(crate) time: f64,
    /// Seconds the liquid takes to turn to `paint` and `opacity`, evenly.
    pub(crate) fade: f64,
    pub(crate) paint: String,
    pub(crate) opacity: f64,
}

/// Geometry of the liquid under a surface across one direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shape {
    normal: Point,
    level: f64,
    chord: (f64, f64),
    /// Width of the surface in scene units.
    width: f64,
    /// Mean depth in scene units.
    depth: f64,
    /// Least depth in scene units under the surface away from where it meets the inside.
    shallowest: f64,
    /// Area of the liquid in square scene units.
    area: f64,
    /// Scene units per vessel unit across the surface.
    across: f64,
    /// Scene units per vessel unit along the surface.
    lengthwise: f64,
    /// Whether the liquid leaves no room over it, so it has no free surface.
    full: bool,
    /// Scene area per vessel area.
    scale: f64,
    /// Whether the vessel's units run along the surface the other way than the scene's.
    mirrored: bool,
    /// Middle of the straight surface in the scene.
    middle: Point,
    /// Unit vector in the scene from the surface into the liquid.
    inward: Point,
    /// Tension of the surface over the density of the liquid, in cubic scene units per second
    /// squared.
    tension: f64,
    /// Unit direction out of the liquid of the side the surface meets at its first end and at its
    /// last, along the surface the way the vessel's units run and away from the liquid, each
    /// scaled to the scene.
    walls: (Point, Point),
}

impl Shape {
    /// The liquid holding `amount` in `vessel` beside the polygons `displaced`, all in the units
    /// `frame` maps to the scene, under a straight surface whose normal points at `angle` in the
    /// scene and whose `tension` over its density is in cubic scene units per second squared,
    /// absent while `frame` flattens the plane.
    pub(crate) fn new(
        vessel: &Vessel,
        frame: &Affine,
        angle: f64,
        amount: f64,
        displaced: &[Vec<Point>],
        tension: f64,
    ) -> Option<Self> {
        let (normal, stretch) = inward(frame, angle)?;
        let [a, b, c, d, ..] = frame.matrix();
        let inward = Point::new(libm::cos(angle), libm::sin(angle));
        let along = Point::new(normal.y, -normal.x);
        let away = scaled(normal, -1.0);
        let full = vessel.filled(amount, displaced);
        let (level, ((low, first), (high, last))) = if full {
            let (level, (low, high)) = vessel.brim(normal);
            (level, ((low, away), (high, away)))
        } else {
            let level = vessel.level(normal, amount, displaced);
            let ends = vessel.ends(normal, level);
            (level, ends.unwrap_or(((0.0, away), (0.0, away))))
        };
        let mapped = Point::new(a * along.x + c * along.y, b * along.x + d * along.y);
        let lengthwise = libm::hypot(mapped.x, mapped.y);
        let wall = |direction: Point| {
            unit(Point::new(
                dot(direction, along) * lengthwise,
                -dot(direction, normal) * stretch,
            ))
        };
        let width = (high - low) * lengthwise;
        let shallowest = (1..WAVE_COLUMNS)
            .filter_map(|column| {
                let position = low + (high - low) * f64::from(column) / f64::from(WAVE_COLUMNS);
                vessel
                    .chord(along, position)
                    .map(|(beyond, _)| -beyond - level)
            })
            .fold(f64::INFINITY, libm::fminimum_num);
        let scale = frame.determinant().abs();
        let area = amount * scale;
        Some(Self {
            normal,
            level,
            chord: (low, high - low),
            width,
            depth: if width > 1e-9 { area / width } else { 0.0 },
            shallowest: if shallowest.is_finite() {
                libm::fmaximum_num(shallowest, 0.0) * stretch
            } else {
                0.0
            },
            area,
            across: stretch,
            lengthwise,
            full,
            scale,
            mirrored: dot(mapped, Point::new(inward.y, -inward.x)) < 0.0,
            middle: frame.apply(placed(normal, f64::midpoint(low, high), level)),
            inward,
            tension,
            walls: (wall(first), wall(last)),
        })
    }

    /// Whether the liquid is deep enough to swing and has a free surface to swing with.
    fn swings(&self) -> bool {
        !self.full && self.depth > 1e-6
    }

    /// Whether the liquid is too shallow to swing.
    fn dry(&self) -> bool {
        !self.full && self.depth <= 1e-6
    }

    /// Rate per radian at which the inertia of a swing grows, relative to itself, as the surface
    /// turns on to the same liquid `ahead`, [`NUDGE`] further.
    fn growth(&self, ahead: &Self) -> f64 {
        let inertia = |shape: &Self| {
            let frequency = shape.frequency_under(1.0, 0.0, 1.0);
            shape.width * shape.width * shape.width / (shape.area * (frequency * frequency))
        };
        if ahead.swings() {
            libm::log(inertia(ahead) / inertia(self)) / NUDGE
        } else {
            0.0
        }
    }

    /// Wavenumber in the scene of the mode of `half_waves`.
    fn number(&self, half_waves: f64) -> f64 {
        half_waves * PI / self.width
    }

    /// Angular frequency of the mode of `half_waves` under a pull of `strength`, the tension of
    /// the surface stiffening it the more the shorter it is.
    fn frequency(&self, strength: f64, half_waves: f64) -> f64 {
        self.frequency_under(strength, self.tension, half_waves)
    }

    /// Angular frequency of the mode of `half_waves` under a pull of `strength` and a tension of
    /// the surface over the density of `tension`.
    fn frequency_under(&self, strength: f64, tension: f64, half_waves: f64) -> f64 {
        let number = self.number(half_waves);
        ((strength + tension * number * number) * number * libm::tanh(number * self.depth)).sqrt()
    }

    /// Resistance of `liquid` to the rate of the mode of `half_waves` under a pull of
    /// `strength`, its viscosity taking off height the faster the shorter the wave.
    fn damping(&self, liquid: &Liquid, strength: f64, half_waves: f64) -> f64 {
        let number = self.number(half_waves);
        2.0 * liquid.damping * self.frequency(strength, half_waves)
            + 4.0 * liquid.viscosity * number * number
    }

    /// Unit vector in the scene along the surface, the way its modes count across it.
    fn along(&self) -> Point {
        Point::new(self.inward.y, -self.inward.x)
    }

    /// Width across the surface of the scene points `corners`.
    pub(crate) fn breadth(&self, corners: impl IntoIterator<Item = Point>) -> f64 {
        let (low, high) = extent(corners, self.along());
        libm::fmaximum_num(high - low, 0.0)
    }

    /// Position along the surface and height above it of each point of the curve its tension
    /// bends it into from one wall to the other, meeting each at `contact` under a pull of
    /// `strength`, all in the vessel's units, none without tension and straight along the brim of
    /// a full vessel.
    fn meniscus(&self, contact: f64, strength: f64) -> Vec<(f64, f64)> {
        if self.tension <= 0.0 {
            return Vec::new();
        }
        if self.full {
            let (start, width) = self.chord;
            let last = 2 * WAVE_COLUMNS;
            return (0..=last)
                .map(|point| (start + width * f64::from(point) / f64::from(last), 0.0))
                .collect();
        }
        meniscus::curve(
            self.width,
            self.walls,
            (self.tension / strength).sqrt(),
            contact,
            2 * WAVE_COLUMNS + 1,
        )
        .into_iter()
        .map(|point| {
            (
                self.chord.0 + point.x / self.lengthwise,
                point.y / self.across,
            )
        })
        .collect()
    }

    /// Share of a push spread evenly from `from` to `to` scene units under the surface that
    /// reaches the mode of `half_waves`, whose flow fades with depth as
    /// `cosh(k (h - depth)) / cosh(k h)`.
    fn reach(&self, half_waves: f64, from: f64, to: f64) -> f64 {
        let number = self.number(half_waves);
        let (from, to) = (from.clamp(0.0, self.depth), to.clamp(0.0, self.depth));
        let bottom = libm::exp(-2.0 * number * self.depth);
        if to - from > 1e-9 && number > 1e-12 {
            let rising = |depth: f64| {
                (libm::exp(-number * depth) - libm::exp(-number * (2.0 * self.depth - depth)))
                    / (1.0 + bottom)
            };
            (rising(from) - rising(to)) / (number * (to - from))
        } else {
            libm::exp(-number * from) * (1.0 + libm::exp(-2.0 * number * (self.depth - from)))
                / (1.0 + bottom)
        }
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
    /// Push into the liquid the pushes that do not last have made of late, absent before the
    /// first step.
    pressed: Option<f64>,
}

/// What the pushes on a liquid hold it at.
#[derive(Debug, Clone, PartialEq)]
struct Hold {
    /// Push along the surface.
    sideways: f64,
    /// Moment of the push into the liquid about the middle of its surface.
    moment: f64,
    /// Height each odd mode is held at.
    waves: Vec<f64>,
    /// Height each even mode is held at.
    ripples: Vec<f64>,
}

impl Hold {
    /// Holding nothing over `waves` odd and `ripples` even modes.
    fn new(waves: usize, ripples: usize) -> Self {
        Self {
            sideways: 0.0,
            moment: 0.0,
            waves: vec![0.0; waves],
            ripples: vec![0.0; ripples],
        }
    }

    /// Adds what `push` holds the liquid `shape` gives at, against a tilt as stiff as
    /// `stiffness`.
    fn add(&mut self, push: &Push, shape: &Shape, stiffness: f64) {
        let along = shape.along();
        let offset = Point::new(push.at.x - shape.middle.x, push.at.y - shape.middle.y);
        let (across, depth) = (dot(offset, along), dot(offset, shape.inward));
        let down = dot(push.force, shape.inward);
        let position = (across / shape.width + 0.5).clamp(0.0, 1.0);
        let bottom = depth + push.plunge;
        self.sideways += dot(push.force, along);
        self.moment += across * down * shape.reach(1.0, depth, bottom);
        let spread = push.width / shape.width;
        let held = |heights: &mut [f64], half_waves: fn(u32) -> f64| {
            for (index, height) in (0..).zip(heights.iter_mut()) {
                let half_waves = half_waves(index);
                let half_spread = half_waves * PI * spread / 2.0;
                let averaged = if half_spread > 1e-9 {
                    libm::sin(half_spread) / half_spread
                } else {
                    1.0
                };
                *height -= 2.0
                    * down
                    * libm::cos(half_waves * PI * position)
                    * averaged
                    * shape.reach(half_waves, depth, bottom)
                    / stiffness;
            }
        };
        held(&mut self.waves, mode);
        held(&mut self.ripples, ripple);
    }

    /// Adds `share` of `other`.
    fn add_share(&mut self, other: &Self, share: f64) {
        self.sideways += other.sideways * share;
        self.moment += other.moment * share;
        for (own, added) in self
            .waves
            .iter_mut()
            .zip(&other.waves)
            .chain(self.ripples.iter_mut().zip(&other.ripples))
        {
            *own += added * share;
        }
    }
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
            pressed: None,
        }
    }

    /// Angle in the scene of the normal from its straight surface into it.
    pub(crate) fn angle(&self) -> f64 {
        self.angle
    }

    /// [`Self::angle`] turned [`NUDGE`] further, where the swing measures its inertia growing.
    pub(crate) fn ahead(&self) -> f64 {
        self.angle + NUDGE
    }

    /// Moves it on by `step` seconds under `pull` and the `pushes` of bodies, in the liquid
    /// `shape` gives and the same liquid `ahead` under a surface turned [`NUDGE`] further, both
    /// absent while the frame flattens the plane.
    ///
    /// The swing turns back at the frequency of the liquid under its surface, and slows as its
    /// inertia grows towards `ahead` by as much as keeping its energy asks, so a surface thrown up
    /// a wall climbs only as high as the speed of the liquid carries it. The waves together reach
    /// at most half the shallowest depth under the surface.
    ///
    /// A push along the surface moves the liquid as the container speeding up the other way
    /// would. A push into the liquid leans the swing by its moment over the stiffness of a tilt,
    /// and sets each mode towards the height its share of the push holds it at. A push that does
    /// not last holds the liquid only by the share of its strength that strays from what such
    /// pushes made over the last `SETTLING` seconds.
    ///
    /// While a pull turned against gravity points more than a quarter turn off the normal, the air
    /// over the liquid holds it where it lies, and the pull neither turns nor flattens it.
    pub(crate) fn advance(
        &mut self,
        liquid: &Liquid,
        pull: &Pull,
        (shape, ahead): (Option<&Shape>, Option<&Shape>),
        pushes: &[Push],
        step: f64,
    ) {
        let Some(shape) = shape.filter(|shape| shape.swings()) else {
            if self.lifted(pull.angle, pull) {
                self.angle += self.spin * step;
            } else {
                self.angle = pull.angle;
                self.spin = pull.turn;
            }
            if shape.is_some() {
                self.waves.fill((0.0, 0.0));
                self.ripples.fill((0.0, 0.0));
            }
            return;
        };
        let along = shape.along();
        let stiffness = liquid.density * pull.strength * shape.width;
        let mut held = Hold::new(self.waves.len(), self.ripples.len());
        let mut passing: Option<Hold> = None;
        let mut pressing = 0.0;
        for push in pushes {
            if push.lasting {
                held.add(push, shape, stiffness);
            } else {
                passing
                    .get_or_insert_with(|| Hold::new(self.waves.len(), self.ripples.len()))
                    .add(push, shape, stiffness);
                pressing += dot(push.force, shape.inward);
            }
        }
        let settled = self.pressed.get_or_insert(pressing);
        *settled += (pressing - *settled) * -libm::expm1(-step / SETTLING);
        if let Some(passing) = &passing
            && pressing.abs() > 1e-12
        {
            held.add_share(passing, (pressing - *settled) / pressing);
        }
        let shove = held.sideways / (liquid.density * shape.area);
        let felt = Point::new(
            pull.strength * libm::cos(pull.angle) + shove * along.x,
            pull.strength * libm::sin(pull.angle) + shove * along.y,
        );
        let (aim, strength) = (
            libm::atan2(felt.y, felt.x),
            libm::fmaximum_num(libm::hypot(felt.x, felt.y), 1e-6),
        );
        let lean = 12.0 * held.moment / (stiffness * shape.width * shape.width);
        let swing = shape.frequency(strength, 1.0);
        let offset = wrapped(self.angle - aim);
        let lifted = self.lifted(aim, pull);
        let bearing = if lifted { 0.0 } else { strength };
        let spun = if lifted {
            self.spin
        } else {
            let growth = ahead.map_or(0.0, |ahead| shape.growth(ahead));
            let slowing = libm::fmaximum_num(growth * (0.5 * self.spin - pull.turn), 0.0);
            let kept = self.spin * libm::exp(-slowing * step);
            pull.turn
                + (kept - pull.turn - swing * swing * libm::sin(offset - lean) * step)
                    / (1.0 + shape.damping(liquid, strength, 1.0) * step)
        };
        let swinging = (spun - self.spin) / step;
        let settle =
            |modes: &mut [(f64, f64)], heights: &[f64], half_waves: fn(u32) -> f64, swung: bool| {
                for ((index, (height, rate)), held) in (0..).zip(modes).zip(heights) {
                    let half_waves = half_waves(index);
                    let own = shape.frequency(strength, half_waves);
                    let mut bending = -own * own * (if lifted { 0.0 } else { *height } - held);
                    if swung && !lifted {
                        let coupling = 4.0 * shape.width / (half_waves * half_waves * PI * PI);
                        bending -= coupling * (own * own * libm::sin(offset) + swinging);
                    }
                    *rate = (*rate + bending * step)
                        / (1.0 + shape.damping(liquid, bearing, half_waves) * step);
                    *height += *rate * step;
                }
            };
        settle(&mut self.waves, &held.waves, mode, true);
        settle(&mut self.ripples, &held.ripples, ripple, false);
        let reach: f64 = self
            .waves
            .iter()
            .chain(&self.ripples)
            .map(|(height, _)| height.abs())
            .sum();
        let most = BREAKING * shape.shallowest;
        if reach > most {
            let kept = most / reach;
            for (height, rate) in self.waves.iter_mut().chain(&mut self.ripples) {
                *height *= kept;
                *rate *= kept;
            }
        }
        self.spin = spun;
        self.angle += self.spin * step;
        let overturned = wrapped(self.angle - aim);
        if !lifted && overturned.abs() > FRAC_PI_2 {
            self.angle = aim + FRAC_PI_2.copysign(overturned);
            self.spin = pull.turn;
        }
    }

    /// Whether the air over it holds it where it lies, `pull` turned against gravity and the
    /// liquid's normal more than a quarter turn off `aim`.
    fn lifted(&self, aim: f64, pull: &Pull) -> bool {
        wrapped(self.angle - aim).abs() > FRAC_PI_2 && libm::sin(pull.angle) < 0.0
    }

    /// The surface it gives `liquid` under `pull` where `shape` gives it in `vessel`, straight
    /// along the brim of a full one.
    pub(crate) fn surface(
        &self,
        shape: &Shape,
        liquid: &Liquid,
        pull: &Pull,
        vessel: &Vessel,
    ) -> Surface {
        let sign = if shape.mirrored { -1.0 } else { 1.0 };
        let bent = |height: f64| {
            if shape.full {
                0.0
            } else {
                height / shape.across
            }
        };
        Surface {
            normal: shape.normal,
            level: shape.level,
            chord: shape.chord,
            waves: self
                .waves
                .iter()
                .map(|(height, _)| bent(sign * height))
                .collect(),
            ripples: self
                .ripples
                .iter()
                .map(|&(height, _)| bent(height))
                .collect(),
            meniscus: shape.meniscus(liquid.contact, pull.strength),
            dry: shape.dry(),
        }
        .holding(vessel)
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
            (libm::sin(wrapped(self.angle - pull.angle)).abs()
                + ((self.spin - pull.turn) / swing).abs())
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

/// The solids a liquid carries as they sink, their areas in the units of the vessel.
#[derive(Debug, Clone)]
pub(crate) struct Packing {
    /// Each solid, in the order the liquid carries them, those it took up last.
    solids: Vec<Settling>,
    /// Area the vessel holds when full, the unit of every [`Sediment`].
    full: f64,
    /// Area packed into the pellet by all of them.
    pellet: f64,
    /// Sum of each area packed times the unit vector it packed towards.
    packed: Point,
    /// Direction from the liquid into the pellet while nothing has packed.
    unpacked: Point,
    /// `point · towards` of the top of the pellet.
    level: f64,
    /// The inside short of the pellet, absent while the pellet leaves all of it.
    rest: Option<Vessel>,
}

/// One solid a liquid carries as it sinks, its areas in the units of the vessel.
#[derive(Debug, Clone)]
struct Settling {
    /// The solid at its current share and sedimentation.
    carried: Carried,
    /// Area of its layer of the pellet.
    pellet: f64,
    /// Area of the liquid it is still afloat in.
    afloat: f64,
}

impl Packing {
    /// `carried` lying in `vessel` as `start` says in shares of `full`, each it says nothing of
    /// afloat in all of `amount`, set to pack along `pull` in the units `frame` maps to the
    /// scene when `start` says nothing.
    pub(crate) fn new(
        carried: &[Carried],
        vessel: &Vessel,
        full: f64,
        start: Option<&Sediment>,
        amount: f64,
        (frame, pull): (&Affine, &Pull),
    ) -> Self {
        let unpacked = start.map_or_else(
            || inward(frame, pull.angle).map_or(Point::new(0.0, 1.0), |(towards, _)| towards),
            |sediment| Point::new(libm::cos(sediment.towards), libm::sin(sediment.towards)),
        );
        let solids: Vec<Settling> = carried
            .iter()
            .enumerate()
            .map(|(index, carried)| {
                let deposit = start.and_then(|sediment| sediment.layers.get(index));
                Settling {
                    carried: carried.clone(),
                    pellet: deposit.map_or(0.0, |deposit| deposit.pellet * full),
                    afloat: deposit.map_or(amount, |deposit| deposit.afloat * full),
                }
            })
            .collect();
        let pellet: f64 = solids.iter().map(|solid| solid.pellet).sum();
        let mut packing = Self {
            solids,
            full,
            pellet,
            packed: scaled(unpacked, pellet),
            unpacked,
            level: 0.0,
            rest: None,
        };
        packing.repack(vessel);
        packing
    }

    /// Direction from the liquid into the pellet.
    fn towards(&self) -> Point {
        if libm::hypot(self.packed.x, self.packed.y) > 1e-12 {
            unit(self.packed)
        } else {
            self.unpacked
        }
    }

    /// Indices of the solids from the lowest layer of the pellet up, the faster each sinks the
    /// lower and of two as fast the one carried first.
    fn stacked(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.solids.len()).collect();
        order.sort_by(|&first, &second| {
            self.solids[second]
                .carried
                .sedimentation
                .total_cmp(&self.solids[first].carried.sedimentation)
        });
        order
    }

    /// The solids at their current shares and sedimentations.
    pub(crate) fn carried(&self) -> impl Iterator<Item = &Carried> {
        self.solids.iter().map(|solid| &solid.carried)
    }

    /// The inside over the pellet, `vessel` while the pellet leaves all of it, and the area of
    /// the liquid over the pellet when the container holds `amount`.
    pub(crate) fn over<'v>(&'v self, vessel: &'v Vessel, amount: f64) -> (&'v Vessel, f64) {
        (
            self.rest.as_ref().unwrap_or(vessel),
            libm::fmaximum_num(amount - self.pellet, 0.0),
        )
    }

    /// Takes what `amount` falls short of the pellet and the turbid liquid of each solid from
    /// that turbid liquid, then from the pellet from its top layer down, the clear liquid having
    /// gone first.
    pub(crate) fn hold(&mut self, vessel: &Vessel, amount: f64) {
        let free = libm::fmaximum_num(amount - self.pellet, 0.0);
        for solid in &mut self.solids {
            solid.afloat = libm::fminimum_num(solid.afloat, free);
        }
        let mut lacking = self.pellet - amount;
        if lacking <= 0.0 {
            return;
        }
        for index in self.stacked().into_iter().rev() {
            let layer = &mut self.solids[index].pellet;
            let taken = libm::fminimum_num(lacking, *layer);
            *layer -= taken;
            lacking -= taken;
        }
        self.repack(vessel);
    }

    /// Whether `at` lies in the liquid of `vessel` turbid with the `solid`th solid under a
    /// straight surface across `normal`, beside the polygons `displaced`.
    pub(crate) fn turbid_at(
        &self,
        vessel: &Vessel,
        (normal, at): (Point, Point),
        displaced: &[Vec<Point>],
        solid: usize,
    ) -> bool {
        let afloat = self.solids[solid].afloat;
        afloat > 0.0
            && dot(at, normal)
                >= self
                    .rest
                    .as_ref()
                    .unwrap_or(vessel)
                    .level(normal, afloat, displaced)
    }

    /// Takes `taken` of the liquid holding `amount`, giving the area of the liquid turbid with
    /// each solid taken. Of each it takes the turbid liquid first when `turbid` says the liquid
    /// leaves through it and else the clear liquid first.
    pub(crate) fn take(
        &mut self,
        (amount, taken): (f64, f64),
        turbid: impl Fn(&Self, usize) -> bool,
    ) -> Mix {
        (0..self.solids.len())
            .map(|index| {
                let through = turbid(self, index);
                let solid = &mut self.solids[index];
                let clear = libm::fmaximum_num(amount - self.pellet - solid.afloat, 0.0);
                let cloudy = if through { taken } else { taken - clear }.clamp(0.0, solid.afloat);
                solid.afloat -= cloudy;
                cloudy
            })
            .collect()
    }

    /// Adds `turbid` of liquid turbid with `carried` that came into the liquid now holding
    /// `amount`, giving whether it carried no solid of that paint before. One of that paint
    /// takes its share in the turbid liquid it adds and its sedimentation by the solid it adds,
    /// and one of another paint joins the solids, taking up nothing.
    pub(crate) fn join(&mut self, carried: &Carried, turbid: f64, amount: f64) -> bool {
        let free = libm::fmaximum_num(amount - self.pellet, 0.0);
        let Some(solid) = self
            .solids
            .iter_mut()
            .find(|solid| solid.carried.paint == carried.paint)
        else {
            self.solids.push(Settling {
                carried: Carried {
                    takes_up: None,
                    ..carried.clone()
                },
                pellet: 0.0,
                afloat: libm::fminimum_num(turbid, free),
            });
            return true;
        };
        let held = solid.carried.share * solid.afloat;
        let came = carried.share * turbid;
        if held + came > 0.0 {
            solid.carried.sedimentation +=
                (carried.sedimentation - solid.carried.sedimentation) * came / (held + came);
        }
        solid.carried.share +=
            (carried.share - solid.carried.share) * turbid / (solid.afloat + turbid);
        solid.afloat = libm::fminimum_num(solid.afloat + turbid, free);
        false
    }

    /// Stirs `area` of the `solid`th solid into the liquid holding `amount`, turning all of it
    /// over the pellet turbid with that and deepening the share `tint` of an extract by the share
    /// the solid takes of that, unless the solid or the extract would then take all of it,
    /// giving whether the solid went in.
    pub(crate) fn take_in(
        &mut self,
        amount: f64,
        (solid, area): (usize, f64),
        tint: Option<&mut f64>,
    ) -> bool {
        let turbid = amount - self.pellet;
        let solid = &mut self.solids[solid];
        let share = (solid.carried.share * solid.afloat + area) / turbid;
        let tinted = tint.as_ref().map_or(0.0, |tint| **tint + area / turbid);
        if !(turbid > 0.0 && share < 1.0 && tinted < 1.0) {
            return false;
        }
        if let Some(tint) = tint {
            *tint = tinted;
        }
        solid.carried.share = share;
        solid.afloat = turbid;
        true
    }

    /// Sinks the solids for `step` seconds under `pull` through the liquid under `shape` in the
    /// units `frame` maps to the scene, the front of each clearing at the width of the inside
    /// there, or of the surface where the inside gives none, and packing into the pellet. A pull
    /// pointing out of the liquid through its surface sinks nothing.
    pub(crate) fn sink(
        &mut self,
        vessel: &Vessel,
        (frame, pull): (&Affine, &Pull),
        shape: &Shape,
        step: f64,
    ) {
        if pull.along(shape.inward) <= 0.0 {
            return;
        }
        let (towards, _) = inward(frame, pull.angle)
            .expect("a frame that gives the liquid a shape keeps the plane");
        let rest = self.rest.as_ref().unwrap_or(vessel);
        let mut packed = 0.0;
        for solid in &mut self.solids {
            let top = rest.level(shape.normal, solid.afloat, &[]);
            let speed = solid.carried.sedimentation * pull.strength;
            let clearing = if let Some((low, high)) = rest.chord(shape.normal, top) {
                let front = (high - low) * shape.lengthwise;
                speed * front / shape.scale * step / (1.0 - solid.carried.share)
            } else {
                // A brim may have no width to clear by, so this takes the area sunk past.
                let sunk = speed * step / (1.0 - solid.carried.share) / shape.across;
                rest.capacity() - rest.area_beyond(shape.normal, top + sunk)
            };
            let cleared = libm::fminimum_num(clearing, solid.afloat);
            if cleared <= 0.0 {
                continue;
            }
            solid.afloat -= cleared;
            let layer = solid.carried.share * cleared;
            solid.pellet += layer;
            packed += layer;
        }
        if packed > 0.0 {
            self.packed = plus(self.packed, scaled(towards, packed));
            self.repack(vessel);
        }
    }

    /// Solves the area and top of the pellet and the inside it leaves.
    fn repack(&mut self, vessel: &Vessel) {
        self.pellet = self.solids.iter().map(|solid| solid.pellet).sum();
        let towards = self.towards();
        if self.pellet > 0.0 {
            self.level = vessel.level(towards, self.pellet, &[]);
            self.rest = vessel.short_of(towards, self.level);
        } else {
            self.level = extent(vessel.outline.iter().copied(), towards).1;
            self.rest = None;
        }
    }

    /// Where the solids lie under `surface` in `vessel`, beside the polygons `displaced`.
    pub(crate) fn bed(&self, vessel: &Vessel, surface: &Surface, displaced: &[Vec<Point>]) -> Bed {
        let towards = self.towards();
        let rest = self.rest.as_ref().unwrap_or(vessel);
        let mut strata: Vec<Stratum> = self
            .solids
            .iter()
            .map(|solid| Stratum {
                top: self.level,
                bottom: None,
                front: libm::fmaximum_num(
                    rest.level(surface.normal, solid.afloat, displaced) - surface.level,
                    0.0,
                ),
                share: solid.carried.share,
            })
            .collect();
        let order = self.stacked();
        let deepest = extent(vessel.outline.iter().copied(), towards).1;
        let (mut stacked, mut below) = (0.0, None);
        for (rank, &index) in order.iter().enumerate() {
            stacked += self.solids[index].pellet;
            let top = if rank + 1 == order.len() {
                self.level
            } else if stacked > 0.0 {
                vessel.level(towards, stacked, &[])
            } else {
                deepest
            };
            strata[index].top = top;
            strata[index].bottom = below;
            below = Some(top);
        }
        Bed {
            towards,
            floor: extent(rest.outline.iter().copied(), surface.normal).1,
            strata,
        }
    }

    /// Where the solids lie, in shares of the liquid the vessel holds when full.
    pub(crate) fn sediment(&self) -> Sediment {
        let towards = self.towards();
        let full = libm::fmaximum_num(self.full, f64::MIN_POSITIVE);
        Sediment {
            layers: self
                .solids
                .iter()
                .map(|solid| Deposit {
                    pellet: solid.pellet / full,
                    afloat: solid.afloat / full,
                })
                .collect(),
            towards: libm::atan2(towards.y, towards.x),
        }
    }
}

impl Sloshed<'_> {
    fn speeding(&self, time: f64) -> Point {
        let at = |time: f64| (self.frame)(time).apply(self.pivot);
        let (before, now, after) = (at(time - STEP), at(time), at(time + STEP));
        let acceleration =
            |before: f64, now: f64, after: f64| (after - 2.0 * now + before) / (STEP * STEP);
        let whirled = (self.whirled)(time);
        Point::new(
            acceleration(before.x, now.x, after.x) - whirled.x,
            acceleration(before.y, now.y, after.y) - whirled.y,
        )
    }

    fn pull(&self, time: f64) -> Pull {
        let turn = heading(&(self.frame)(time - STEP))
            .zip(heading(&(self.frame)(time + STEP)))
            .map_or(0.0, |(earlier, later)| {
                let change = later - earlier;
                (change - PI * (change / PI).round()) / (2.0 * STEP)
            });
        Pull::new(self.liquid.gravity, self.speeding(time), turn)
    }

    /// Number of slices of `step` short enough for the fastest swing or wave of the liquid under
    /// `shape` to turn by [`STABLE_TURN`] at most in each under `pull`.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number clamped to 1..=1e6"
    )]
    fn slices(&self, shape: &Shape, pull: &Pull, step: f64) -> u32 {
        if shape.full {
            return 1;
        }
        let half_waves = self
            .liquid
            .waves
            .checked_sub(1)
            .map_or(1.0, |last| mode(u32::from(last)));
        let turn = shape.frequency(pull.strength, half_waves) * step / STABLE_TURN;
        turn.ceil().clamp(1.0, 1e6) as u32
    }

    /// The liquid over the pellet `packing` holds, or the whole liquid when it holds none,
    /// holding `amount` beside the polygons `displaced` under a straight surface whose normal
    /// points at `angle` in the scene while the vessel sits in `frame`, `None` while the frame
    /// flattens the plane.
    fn shape(
        &self,
        packing: Option<&Packing>,
        frame: &Affine,
        angle: f64,
        amount: f64,
        displaced: &[Vec<Point>],
    ) -> Option<Shape> {
        let (vessel, amount) = packing.map_or((self.vessel, amount), |packing| {
            packing.over(self.vessel, amount)
        });
        Shape::new(
            vessel,
            frame,
            angle,
            amount,
            displaced,
            self.liquid.tension(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_beyond_a_level_keeps_shoelace_bits() {
        let mut polygon = [
            Point::new(-7.3, -2.1),
            Point::new(31.7, -2.1),
            Point::new(31.7, 23.9),
            Point::new(-7.3, 23.9),
        ];
        for _ in 0..2 {
            for count in 0..=polygon.len() {
                for normal in [Point::new(0.0, 1.0), Point::new(-0.31, 0.73)] {
                    let points = &polygon[..count];
                    let sounded = Sounded::new(points, normal);
                    let corners = points.iter().map(|&corner| dot(corner, normal));
                    for level in (-100..100).map(|step| f64::from(step) / 3.7).chain(corners) {
                        assert_eq!(
                            sounded.beyond(level).to_bits(),
                            area(&clip(points, normal, level)).to_bits(),
                        );
                    }
                }
            }
            polygon.reverse();
        }
    }

    /// A liquid of the default kind, for vessels the tests keep past one call.
    static STILL: std::sync::LazyLock<Liquid> = std::sync::LazyLock::new(Liquid::default);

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

    /// What a liquid in a vessel with no opening does at every instant of `times`.
    fn alone(sloshed: &Sloshed<'_>, times: &[f64]) -> Sloshing {
        let everywhere = crate::geom::Rect::new(-1e9, -1e9, 2e9, 2e9);
        flow(std::slice::from_ref(sloshed), times, everywhere)
            .pop()
            .expect("One vessel gives one sloshing.")
    }

    fn run(liquid: &Liquid, frame: &dyn Fn(f64) -> Affine, until: f64) -> Sloshing {
        holding(liquid, frame, until, HALF)
    }

    /// What `amount` of `liquid` in the tank moved by `frame` does until `until`.
    fn holding(
        liquid: &Liquid,
        frame: &dyn Fn(f64) -> Affine,
        until: f64,
        amount: f64,
    ) -> Sloshing {
        alone(
            &Sloshed {
                liquid,
                vessel: &tank(),
                frame,
                amount: &|_| amount,
                whirled: &|_| Point::default(),
                full: HALF * 2.0,
                sediment: None,
                pivot: Point::new(WIDTH / 2.0, HEIGHT),
                start: None,
                opening: None,
                closed: &|_| false,
                present: f64::NEG_INFINITY..f64::INFINITY,
                succeeds: None,
                paint: "role:liquid",
                opacity: 1.0,
                repaints: &[],
                tool: None,
            },
            &instants(until),
        )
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
        libm::atan2(surface.normal.x, surface.normal.y)
    }

    #[test]
    fn a_swing_turning_on_to_too_little_liquid_to_swing_gains_no_inertia() {
        let liquid = straight();
        let angle = Motion::new(&liquid, None).angle;
        let shape = |amount| {
            Shape::new(
                &tank(),
                &Affine::default(),
                angle,
                amount,
                &[],
                liquid.tension(),
            )
            .expect("The tank holds its liquid.")
        };
        let (half, trace) = (shape(HALF), shape(1e-9));
        assert!(half.swings() && !trace.swings());
        assert!(half.growth(&trace).abs() < f64::EPSILON);
    }

    #[test]
    fn the_amount_of_liquid_is_kept() {
        let vessel = tank();
        for surface in run(&Liquid::default(), &jolt, 2.0).surfaces {
            let liquid = area(&clip_convex(&surface.outline(&vessel), &vessel.outline));
            assert!((liquid - HALF).abs() < HALF * 0.01, "{liquid}");
        }
    }

    #[test]
    fn a_container_speeding_up_piles_its_liquid_against_the_wall_behind() {
        let acceleration = 1000.0;
        let pushed = |time: f64| Affine::translate(acceleration * time * time / 2.0, 0.0);
        let sloshing = run(&straight(), &pushed, 2.0);
        let mean = sloshing.surfaces.iter().map(tilt).sum::<f64>()
            / f64::from(u32::try_from(sloshing.surfaces.len()).expect("601 surfaces"));
        let steady = -libm::atan(acceleration / Liquid::default().gravity);
        assert!(
            (mean - steady).abs() < steady.abs() * 0.1,
            "{mean} {steady}"
        );
    }

    /// Asserts the half full tank moved by `frame` keeps its liquid level on its floor throughout.
    fn lies_level(frame: &dyn Fn(f64) -> Affine) {
        for surface in run(&Liquid::default(), frame, 2.0).surfaces {
            assert!(surface.normal.x.abs() < 1e-9, "{:?}", surface.normal);
            assert!(surface.normal.y > 0.0, "{:?}", surface.normal);
            assert!(
                (surface.level - HEIGHT / 2.0).abs() < 1e-6,
                "{}",
                surface.level
            );
            assert!(surface.waves.iter().all(|height| height.abs() < 1e-9));
        }
    }

    /// A shake of 5 units up and down 8 times a second for the first second, speeding the
    /// container down faster than gravity.
    fn shaken(time: f64) -> Affine {
        Affine::translate(
            0.0,
            5.0 * libm::sin(TAU * 8.0 * libm::fminimum_num(time, 1.0)),
        )
    }

    #[test]
    fn a_container_shaken_along_gravity_keeps_its_liquid_level() {
        lies_level(&shaken);
    }

    #[test]
    fn an_empty_container_shaken_along_gravity_keeps_its_outline_under_its_floor() {
        let vessel = tank();
        let surfaces = holding(&Liquid::default(), &shaken, 2.0, 0.0).surfaces;
        assert_eq!(surfaces.len(), instants(2.0).len());
        for surface in surfaces {
            for corner in surface.outline(&vessel) {
                assert!(corner.y >= HEIGHT - 1e-9, "{corner:?}");
            }
        }
    }

    #[test]
    fn an_empty_container_shaken_across_draws_nothing_between_instants() {
        let vessel = tank();
        let across = |time: f64| {
            Affine::translate(
                5.0 * libm::sin(TAU * 8.0 * libm::fminimum_num(time, 1.0)),
                0.0,
            )
        };
        let outlines: Vec<Vec<Point>> = holding(&Liquid::default(), &across, 2.0, 0.0)
            .surfaces
            .iter()
            .step_by(10)
            .map(|surface| surface.outline(&vessel))
            .collect();
        for pair in outlines.windows(2) {
            for progress in [0.25, 0.5, 0.75] {
                let between: Vec<Point> = pair[0]
                    .iter()
                    .zip(&pair[1])
                    .map(|(from, to)| {
                        Point::new(
                            from.x + (to.x - from.x) * progress,
                            from.y + (to.y - from.y) * progress,
                        )
                    })
                    .collect();
                let drawn = area(&clip_convex(&between, &vessel.outline));
                assert!(drawn < 1e-9, "{drawn}");
            }
        }
    }

    #[test]
    fn a_container_falling_faster_than_gravity_keeps_its_liquid_on_its_floor() {
        let falling = 2.0 * Liquid::default().gravity;
        lies_level(&|time: f64| {
            let speeding = libm::fminimum_num(time, 0.5);
            Affine::translate(
                0.0,
                falling * speeding * (speeding / 2.0 + libm::fmaximum_num(time - 0.5, 0.0)),
            )
        });
    }

    /// What a fresh suspension half filling the tank moved by `frame` does over 2 s.
    fn suspended(frame: &dyn Fn(f64) -> Affine) -> Sloshing {
        let liquid = Liquid {
            carries: vec![Carried {
                share: 0.2,
                sedimentation: 1e-3,
                paint: "slot:debris".to_owned(),
                takes_up: None,
            }],
            ..Liquid::default()
        };
        alone(
            &Sloshed {
                liquid: &liquid,
                vessel: &tank(),
                frame,
                amount: &|_| HALF,
                whirled: &|_| Point::default(),
                full: HALF * 2.0,
                sediment: None,
                pivot: Point::new(WIDTH / 2.0, HEIGHT),
                start: None,
                opening: None,
                closed: &|_| false,
                present: f64::NEG_INFINITY..f64::INFINITY,
                succeeds: None,
                paint: "role:liquid",
                opacity: 1.0,
                repaints: &[],
                tool: None,
            },
            &instants(2.0),
        )
    }

    #[test]
    fn a_solid_of_no_share_joining_its_paint_of_no_share_keeps_its_sedimentation() {
        let carried = Carried {
            share: 0.0,
            sedimentation: 2.0,
            paint: "role:solid".into(),
            takes_up: None,
        };
        let pull = Pull::new(STILL.gravity, Point::default(), 0.0);
        let mut packing = Packing::new(
            core::slice::from_ref(&carried),
            &tank(),
            HALF * 2.0,
            None,
            HALF,
            (&Affine::default(), &pull),
        );
        let came = Carried {
            sedimentation: 5.0,
            ..carried
        };
        assert!(!packing.join(&came, HALF / 2.0, HALF * 1.5));
        assert_eq!(packing.solids.len(), 1, "{:?}", packing.solids);
        assert_eq!(
            packing.solids[0].carried.sedimentation.to_bits(),
            2.0_f64.to_bits()
        );
    }

    #[test]
    fn a_suspension_held_on_the_floor_of_a_container_falling_faster_than_gravity_packs_nothing() {
        let falling = 2.0 * Liquid::default().gravity;
        let sediment = suspended(&|time: f64| Affine::translate(0.0, falling * time * time / 2.0))
            .sediment
            .expect("The liquid carries a solid.");
        assert_eq!(sediment.layers.len(), 1, "{sediment:?}");
        let layer = &sediment.layers[0];
        assert!(layer.pellet.abs() < 1e-9, "{sediment:?}");
        assert!((layer.afloat - 0.5).abs() < 1e-9, "{sediment:?}");
        let rested = suspended(&|time: f64| {
            let speeding = (time - 0.5).clamp(0.0, 1.0);
            Affine::translate(
                0.0,
                falling * speeding * (speeding / 2.0 + libm::fmaximum_num(time - 1.5, 0.0)),
            )
        });
        for bed in rested.beds {
            assert!(bed.towards.y > 0.0, "{:?}", bed.towards);
        }
    }

    /// A tube 48 wide, its foot a V whose point lies at `(120, 204)`.
    fn tube() -> Vessel {
        Vessel::new(vec![
            Point::new(96.0, 72.0),
            Point::new(96.0, 137.0),
            Point::new(115.0, 198.0),
            Point::new(120.0, 204.0),
            Point::new(125.0, 198.0),
            Point::new(144.0, 137.0),
            Point::new(144.0, 72.0),
        ])
        .expect("The tube holds an area.")
    }

    /// What `amount` of `liquid` in `vessel`, pivoting at `pivot`, does over 1 s moved by
    /// `frame`, at each of `times`.
    fn sloshed_in(
        liquid: &Liquid,
        vessel: &Vessel,
        amount: f64,
        pivot: Point,
        frame: &dyn Fn(f64) -> Affine,
        times: &[f64],
    ) -> Sloshing {
        alone(
            &Sloshed {
                liquid,
                vessel,
                frame,
                amount: &|_| amount,
                whirled: &|_| Point::default(),
                full: vessel.capacity(),
                sediment: None,
                pivot,
                start: None,
                opening: None,
                closed: &|_| false,
                present: f64::NEG_INFINITY..f64::INFINITY,
                succeeds: None,
                paint: "role:liquid",
                opacity: 1.0,
                repaints: &[],
                tool: None,
            },
            times,
        )
    }

    /// A jolt of 20 units to the right over the first 50 milliseconds, at most 600 units a
    /// second.
    fn hard_jolt(time: f64) -> Affine {
        jolted(20.0)(time)
    }

    #[test]
    fn a_little_liquid_jolted_hard_climbs_no_higher_than_its_speed_carries_it() {
        let vessel = tube();
        let amount = vessel.area_beyond(Point::new(0.0, 1.0), 190.8);
        let times = instants(1.0);
        let sloshing = sloshed_in(
            &STILL,
            &vessel,
            amount,
            Point::new(120.0, 204.0),
            &hard_jolt,
            &times,
        );
        let gravity = STILL.gravity;
        let carried = 600.0 * 600.0 / (2.0 * gravity);
        for (surface, &time) in sloshing.surfaces.iter().zip(&times) {
            let drawn = clip_convex(&surface.outline(&vessel), &vessel.outline);
            let highest = drawn
                .iter()
                .map(|point| point.y)
                .fold(f64::MAX, libm::fminimum_num);
            assert!(
                time < 0.05 || highest > 190.8 - carried,
                "at {time} s the liquid reaches {highest}"
            );
            if time >= 0.2 {
                assert!(
                    encloses(&drawn, Point::new(120.0, 203.0)),
                    "at {time} s the point of the foot is dry"
                );
            }
        }
    }

    #[test]
    fn a_jolted_liquid_draws_the_area_it_holds() {
        let tank = tank();
        let tube = tube();
        let times = instants(1.0);
        let tense = |capillary: f64, contact: f64| Liquid {
            capillary,
            contact,
            ..Liquid::default()
        };
        for liquid in [
            Liquid::default(),
            tense(13.0, 0.0),
            tense(13.0, 2.44),
            tense(2.0, 0.0),
        ] {
            for (vessel, amount, pivot) in [
                (&tank, HALF / 5.0, Point::new(WIDTH / 2.0, HEIGHT)),
                (
                    &tube,
                    tube.area_beyond(Point::new(0.0, 1.0), 190.8),
                    Point::new(120.0, 204.0),
                ),
                (&tube, tube.capacity() / 10.0, Point::new(120.0, 204.0)),
            ] {
                let sloshing = sloshed_in(&liquid, vessel, amount, pivot, &hard_jolt, &times);
                for (surface, &time) in sloshing.surfaces.iter().zip(&times) {
                    let drawn = area(&clip_convex(&surface.outline(vessel), &vessel.outline));
                    assert!(
                        (drawn - amount).abs() < amount * 0.01,
                        "{} {}: at {time} s {drawn} drawn of {amount}",
                        liquid.capillary,
                        liquid.contact
                    );
                }
            }
        }
    }

    /// Vessels topped by a flat edge, a point and a curve of short sides, which are convex, and
    /// one topped by two peaks of one height.
    fn topped() -> [Vessel; 4] {
        let vessel = |outline: &[(f64, f64)]| {
            Vessel::new(outline.iter().map(|&(x, y)| Point::new(x, y)).collect())
                .expect("The vessel holds an area.")
        };
        let round: Vec<(f64, f64)> = (0..=32_u32)
            .map(|side| {
                let turn = PI * f64::from(side) / 32.0;
                (
                    120.0 - 20.0 * libm::cos(turn),
                    60.0 - 20.0 * libm::sin(turn),
                )
            })
            .chain([(140.0, 100.0), (100.0, 100.0)])
            .collect();
        [
            tank(),
            vessel(&[
                (120.0, 20.0),
                (140.0, 60.0),
                (140.0, 100.0),
                (100.0, 100.0),
                (100.0, 60.0),
            ]),
            vessel(&round),
            vessel(&[
                (110.0, 20.0),
                (120.0, 40.0),
                (130.0, 20.0),
                (140.0, 60.0),
                (140.0, 100.0),
                (100.0, 100.0),
                (100.0, 60.0),
            ]),
        ]
    }

    /// Liquids of a straight surface, of waves, and of a surface its tension curves.
    fn surfaced() -> [Liquid; 3] {
        [
            straight(),
            Liquid::default(),
            Liquid {
                capillary: 13.0,
                ..Liquid::default()
            },
        ]
    }

    #[test]
    fn a_full_vessel_is_painted_whole_however_it_moves() {
        let times: Vec<f64> = (0..=60_u32).map(|step| f64::from(step) / 60.0).collect();
        let frames: [&dyn Fn(f64) -> Affine; 3] =
            [&hard_jolt, &|_| Affine::rotate(30.0), &|time| {
                Affine::rotate(180.0 * time)
            }];
        for liquid in surfaced() {
            for (index, vessel) in topped().iter().enumerate() {
                let capacity = vessel.capacity();
                for (moved, frame) in frames.iter().enumerate() {
                    for amount in [capacity, capacity * 1.5] {
                        let pivot = vessel.outline[0];
                        let sloshing = sloshed_in(&liquid, vessel, amount, pivot, frame, &times);
                        assert_eq!(sloshing.surfaces.len(), times.len());
                        for (surface, &time) in sloshing.surfaces.iter().zip(&times) {
                            let drawn =
                                area(&clip_convex(&vessel.outline, &surface.outline(vessel)));
                            assert!(
                                (drawn - capacity).abs() < capacity * 1e-6,
                                "vessel {index} moved {moved} at {time} s: {drawn} of {capacity}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_vessel_full_beside_a_body_is_painted_whole() {
        let body = vec![
            Point::new(10.0, 40.0),
            Point::new(30.0, 40.0),
            Point::new(30.0, 60.0),
            Point::new(10.0, 60.0),
        ];
        let (vessel, liquid, pull) = (tank(), straight(), Pull::new(4000.0, Point::default(), 0.0));
        let motion = Motion::new(&liquid, None);
        let drawn = |amount: f64| {
            let displaced = core::slice::from_ref(&body);
            let frame = Affine::rotate(20.0);
            let shape = Shape::new(&vessel, &frame, motion.angle, amount, displaced, 0.0)
                .expect("The frame keeps the plane.");
            let surface = motion.surface(&shape, &liquid, &pull, &vessel);
            area(&clip_convex(&vessel.outline, &surface.outline(&vessel)))
        };
        let (capacity, room) = (vessel.capacity(), vessel.capacity() - area(&body));
        assert!((drawn(room) - capacity).abs() < 1e-6, "{}", drawn(room));
        assert!((drawn(room - 100.0) - capacity + 100.0).abs() < 1e-6);
        assert!(drawn(0.0) < 1e-6, "{}", drawn(0.0));
    }

    #[test]
    fn a_full_vessel_stays_painted_whole_while_its_suspension_packs() {
        let liquid = Liquid {
            carries: vec![Carried {
                share: 0.2,
                sedimentation: 1e-2,
                paint: "slot:debris".to_owned(),
                takes_up: None,
            }],
            ..Liquid::default()
        };
        let still = |_: f64| Affine::default();
        for (index, vessel) in topped().iter().enumerate() {
            let capacity = vessel.capacity();
            let pivot = vessel.outline[0];
            let sloshing = sloshed_in(&liquid, vessel, capacity, pivot, &still, &instants(1.0));
            for surface in &sloshing.surfaces {
                let drawn = area(&clip_convex(&vessel.outline, &surface.outline(vessel)));
                assert!(
                    (drawn - capacity).abs() < capacity * 1e-6,
                    "vessel {index}: {drawn} of {capacity}"
                );
            }
            let layer = &sloshing
                .sediment
                .expect("The liquid carries a solid.")
                .layers[0];
            assert!(layer.pellet > 0.05, "vessel {index}: {layer:?}");
        }
    }

    #[test]
    fn a_vessel_filling_to_its_brim_is_painted_whole_between_instants() {
        let still = |_: f64| Affine::default();
        for liquid in surfaced() {
            for (index, vessel) in topped()[..3].iter().enumerate() {
                let capacity = vessel.capacity();
                let outline = |share: f64| {
                    let amount = capacity * share;
                    sloshed_in(&liquid, vessel, amount, vessel.outline[0], &still, &[0.0]).surfaces
                        [0]
                    .outline(vessel)
                };
                let (nearly, full) = (outline(0.999), outline(1.0));
                assert_eq!(nearly.len(), full.len());
                for progress in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let between: Vec<Point> = nearly
                        .iter()
                        .zip(&full)
                        .map(|(&from, &to)| between(from, to, progress))
                        .collect();
                    let drawn = area(&clip_convex(&between, &vessel.outline));
                    assert!(
                        drawn > capacity * 0.99,
                        "vessel {index} at {progress}: {drawn} of {capacity}"
                    );
                }
            }
        }
    }

    /// Height above where a straight surface would lie, at the left wall and in the middle, of
    /// the surface of the tank half full of a still liquid of capillary length `capillary` meeting
    /// its walls at `contact`, with the angle from level at which it leaves the left wall.
    fn meniscus_in_tank(capillary: f64, contact: f64) -> (f64, f64, f64) {
        let liquid = Liquid {
            capillary,
            contact,
            ..straight()
        };
        let pull = Pull::new(liquid.gravity, Point::default(), 0.0);
        let motion = Motion::new(&liquid, None);
        let shape = Shape::new(
            &tank(),
            &Affine::default(),
            motion.angle,
            HALF,
            &[],
            liquid.tension(),
        )
        .expect("The tank holds its liquid.");
        let outline = motion
            .surface(&shape, &liquid, &pull, &tank())
            .outline(&tank());
        let flat = HEIGHT - HALF / WIDTH;
        let wall = outline
            .iter()
            .position(|corner| corner.x.abs() < 1e-9)
            .expect("The surface meets the left wall.");
        let leaving = minus(outline[wall + 1], outline[wall]);
        let middle = outline
            .windows(2)
            .find(|pair| pair[0].x <= WIDTH / 2.0 && WIDTH / 2.0 <= pair[1].x)
            .map(|pair| {
                let fraction = (WIDTH / 2.0 - pair[0].x) / (pair[1].x - pair[0].x);
                between(pair[0], pair[1], fraction).y
            })
            .expect("The surface crosses the middle.");
        (
            flat - outline[wall].y,
            flat - middle,
            libm::atan2(-leaving.y, leaving.x),
        )
    }

    #[test]
    fn a_still_surface_meets_its_walls_at_its_contact_angle_on_the_young_laplace_curve() {
        for capillary in [2.0, WIDTH] {
            for contact in [0.0, 140_f64.to_radians()] {
                let (wall, middle, leaving) = meniscus_in_tank(capillary, contact);
                let squared = capillary * capillary;
                let bottom = -2.0 * squared * libm::cos(contact) / WIDTH;
                let wall_height = wall - bottom;
                let middle_height = middle - bottom;
                let rise = wall_height * wall_height - middle_height * middle_height;
                let expected = 2.0 * squared * (1.0 - libm::sin(contact));
                assert!(
                    (rise - expected).abs() < 0.01 * squared,
                    "{capillary} {contact}: {wall} {middle} {rise} {expected}"
                );
                assert!(
                    (leaving - (contact - FRAC_PI_2)).abs() < 0.05,
                    "{capillary} {contact}: leaves at {leaving}"
                );
            }
        }
    }

    #[test]
    fn a_still_surface_in_a_narrow_foot_leaves_its_slanted_wall_at_its_contact_angle() {
        let tube = tube();
        let up = libm::atan2(61.0_f64, -19.0);
        for contact in [0.0, 2.44] {
            let liquid = Liquid {
                capillary: 13.0,
                contact,
                ..straight()
            };
            let pull = Pull::new(liquid.gravity, Point::default(), 0.0);
            let motion = Motion::new(&liquid, None);
            let shape = Shape::new(
                &tube,
                &Affine::default(),
                motion.angle,
                tube.area_beyond(Point::new(0.0, 1.0), 150.0),
                &[],
                liquid.tension(),
            )
            .expect("The tube holds its liquid.");
            let outline = motion.surface(&shape, &liquid, &pull, &tube).outline(&tube);
            let wall = outline
                .iter()
                .position(|corner| {
                    (19.0 * (corner.y - 137.0) - 61.0 * (corner.x - 96.0)).abs() < 1.0
                })
                .expect("The surface meets the left wall.");
            let leaving = minus(outline[wall + 1], outline[wall]);
            let leaving = libm::atan2(-leaving.y, leaving.x);
            assert!(
                (leaving - (up + contact - PI)).abs() < 0.05,
                "{contact}: leaves at {leaving}"
            );
        }
    }

    #[test]
    fn a_surface_stepping_straight_down_holds_the_area_under_either_side() {
        let step = [(0.0, 50.0), (10.0, 50.0), (10.0, 70.0), (WIDTH, 70.0)];
        let held = tank().area_under(Point::new(0.0, 1.0), &step);
        let expected = 10.0 * (HEIGHT - 50.0) + (WIDTH - 10.0) * (HEIGHT - 70.0);
        assert!((held - expected).abs() < 1e-9, "{held} {expected}");
    }

    #[test]
    fn a_liquid_of_negative_capillary_length_or_meeting_its_walls_past_a_half_turn_is_refused() {
        let refused = |capillary: f64, contact: f64| {
            Liquid {
                capillary,
                contact,
                ..Liquid::default()
            }
            .check()
        };
        let out_of_range =
            |setting: &'static str, value: f64| Err(LiquidError::OutOfRange { setting, value });
        assert_eq!(refused(-1.0, 0.0), out_of_range("capillary", -1.0));
        assert_eq!(refused(1.0, 4.0), out_of_range("contact", 4.0));
        assert_eq!(refused(1.0, PI), Ok(()));
    }

    #[test]
    fn a_turned_container_keeps_its_surface_level() {
        let turned = |time: f64| {
            let progress = libm::fminimum_num(time / 0.5, 1.0);
            Affine::rotate(90.0 * progress * progress * (3.0 - 2.0 * progress))
        };
        let sloshing = run(&Liquid::default(), &turned, 10.0);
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
    fn the_swing_keeps_the_pace_of_the_width_the_depth_and_the_tension() {
        for capillary in [0.0, 10.0] {
            let liquid = Liquid {
                damping: 0.0,
                capillary,
                ..straight()
            };
            let until = 2.0;
            let sloshing = run(&liquid, &jolted(0.2), until);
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
            let stiffness = liquid.gravity * number + liquid.tension() * (number * number * number);
            let expected = TAU / (stiffness * libm::tanh(number * depth)).sqrt();
            assert!(
                (period - expected).abs() < expected * 0.01,
                "{capillary}: {period} {expected}"
            );
        }
    }

    #[test]
    fn a_jolted_liquid_settles_given_time() {
        assert!(run(&Liquid::default(), &jolt, 0.5).end.is_some());
        assert!(run(&Liquid::default(), &jolt, 6.0).end.is_none());
    }

    #[test]
    fn every_instant_has_as_many_corners() {
        let vessel = tank();
        for (liquid, corners) in [(straight(), 4), (Liquid::default(), 29)] {
            for surface in run(&liquid, &jolt, 1.0).surfaces {
                assert_eq!(surface.outline(&vessel).len(), corners);
            }
        }
    }

    #[test]
    fn a_liquid_moving_on_from_its_end_moves_as_one_never_stopped() {
        let vessel = tank();
        let sloshed = |start: Option<&Swing>, times: &[f64]| {
            alone(
                &Sloshed {
                    liquid: &Liquid::default(),
                    vessel: &vessel,
                    frame: &jolt,
                    amount: &|_| HALF,
                    whirled: &|_| Point::default(),
                    full: HALF * 2.0,
                    sediment: None,
                    pivot: Point::new(WIDTH / 2.0, HEIGHT),
                    start,
                    opening: None,
                    closed: &|_| false,
                    present: f64::NEG_INFINITY..f64::INFINITY,
                    succeeds: None,
                    paint: "role:liquid",
                    opacity: 1.0,
                    repaints: &[],
                    tool: None,
                },
                times,
            )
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
        let surface = &run(&straight(), &jolt, 0.0).surfaces[0];
        let cover = vec![
            Point::new(-10.0, -10.0),
            Point::new(20.5, -10.0),
            Point::new(20.5, HEIGHT + 10.0),
            Point::new(-10.0, HEIGHT + 10.0),
        ];
        assert!((surface.shown(&[&cover]) - 12.0 / 25.0).abs() < 1e-9);
        assert!((surface.shown(&[]) - 1.0).abs() < 1e-9);
    }

    /// A dropper 6 wide and 80 tall with its tip at the middle of its lower side.
    fn dropper() -> (Vessel, Tool) {
        let vessel = Vessel::new(vec![
            Point::new(0.0, 0.0),
            Point::new(6.0, 0.0),
            Point::new(6.0, 80.0),
            Point::new(0.0, 80.0),
        ])
        .expect("The dropper holds an area.");
        let tip = Point::new(3.0, 80.0);
        (vessel, Tool { tip, intake: tip })
    }

    /// The tank in the scene at rest, half full, open at its top when `opening` is given.
    fn resting<'a>(vessel: &'a Vessel, opening: Option<&'a Opening>) -> Sloshed<'a> {
        Sloshed {
            liquid: &STILL,
            vessel,
            whirled: &|_| Point::default(),
            full: vessel.capacity(),
            sediment: None,
            frame: &|_| Affine::default(),
            amount: &|_| HALF,
            pivot: Point::new(WIDTH / 2.0, HEIGHT),
            start: None,
            opening,
            closed: &|_| false,
            present: f64::NEG_INFINITY..f64::INFINITY,
            succeeds: None,
            paint: "role:liquid",
            opacity: 1.0,
            repaints: &[],
            tool: None,
        }
    }

    /// Furthest the surfaces of `sloshing` from instant `from` on stray from a straight level one.
    fn stirred(sloshing: &Sloshing, from: usize) -> f64 {
        sloshing.surfaces[from..]
            .iter()
            .map(|surface| {
                libm::sin(tilt(surface)).abs() * surface.chord.1 / 2.0
                    + surface
                        .waves
                        .iter()
                        .chain(&surface.ripples)
                        .map(|height| height.abs())
                        .sum::<f64>()
            })
            .fold(0.0, libm::fmaximum_num)
    }

    #[test]
    fn a_dipped_tool_raises_the_level_and_stirs_the_liquid_as_it_leaves() {
        let vessel = tank();
        let (tool_vessel, tool) = dropper();
        let lifted = |time: f64| {
            let progress = ((time - 0.5) / 0.3).clamp(0.0, 1.0);
            Affine::translate(
                17.0,
                10.0 - 150.0 * progress * progress * (3.0 - 2.0 * progress),
            )
        };
        let times = instants(2.0);
        let sloshings = flow(
            &[
                resting(&vessel, None),
                Sloshed {
                    liquid: &STILL,
                    vessel: &tool_vessel,
                    whirled: &|_| Point::default(),
                    full: tool_vessel.capacity(),
                    sediment: None,
                    frame: &lifted,
                    amount: &|_| 0.0,
                    pivot: tool.tip,
                    start: None,
                    opening: None,
                    closed: &|_| false,
                    present: f64::NEG_INFINITY..f64::INFINITY,
                    succeeds: None,
                    paint: "role:liquid",
                    opacity: 1.0,
                    repaints: &[],
                    tool: Some(&tool),
                },
            ],
            &times,
            crate::geom::Rect::new(-1e9, -1e9, 2e9, 2e9),
        );
        let surfaces = &sloshings[0].surfaces;
        let fall = surfaces.last().expect("Every instant has a surface.").level - surfaces[0].level;
        let displaced = 6.0 * 40.0 / (WIDTH - 6.0);
        assert!((fall - displaced).abs() < displaced * 0.05, "{fall}");
        let leaving = times
            .iter()
            .position(|&time| time >= 0.5)
            .expect("The scene lasts 2 s.");
        assert!(
            stirred(&sloshings[0], leaving) > 1.0,
            "{}",
            stirred(&sloshings[0], leaving)
        );
        assert!(stirred(&sloshings[0], 0) - stirred(&sloshings[0], leaving) < 1e-9);
    }

    /// How far the liquid of the tank strays from a straight level surface when a dropper `height`
    /// over its top lets 300 square units fall into it.
    fn splashed(height: f64) -> f64 {
        let vessel = tank();
        let opening =
            Opening::new(&vessel, Point::new(WIDTH / 2.0, 0.5)).expect("The top is open.");
        let (tool_vessel, tool) = dropper();
        let sloshings = flow(
            &[
                resting(&vessel, Some(&opening)),
                Sloshed {
                    liquid: &STILL,
                    vessel: &tool_vessel,
                    whirled: &|_| Point::default(),
                    full: tool_vessel.capacity(),
                    sediment: None,
                    frame: &|_| Affine::translate(17.0, -80.0 - height),
                    amount: &|time| 300.0 * (1.0 - ((time - 0.2) / 0.4).clamp(0.0, 1.0)),
                    pivot: tool.tip,
                    start: None,
                    opening: None,
                    closed: &|_| false,
                    present: f64::NEG_INFINITY..f64::INFINITY,
                    succeeds: None,
                    paint: "role:liquid",
                    opacity: 1.0,
                    repaints: &[],
                    tool: Some(&tool),
                },
            ],
            &instants(2.0),
            crate::geom::Rect::new(-1e9, -1e9, 2e9, 2e9),
        );
        assert!(!sloshings[1].falling && sloshings[1].spilled.is_none());
        stirred(&sloshings[0], 0)
    }

    #[test]
    fn liquid_falling_into_a_tank_stirs_it_the_more_the_further_it_falls() {
        let (near, far) = (splashed(5.0), splashed(300.0));
        assert!(near > 0.2, "{near}");
        assert!(far > 1.3 * near, "{near} {far}");
    }

    #[test]
    fn liquid_rising_out_of_view_with_no_gravity_is_spilled() {
        let (tool_vessel, tool) = dropper();
        let weightless = Liquid {
            gravity: 0.0,
            ..Liquid::default()
        };
        let lifted = |time: f64| Affine::translate(17.0, -200.0 * libm::fminimum_num(time, 0.5));
        let sloshings = flow(
            &[Sloshed {
                liquid: &weightless,
                vessel: &tool_vessel,
                whirled: &|_| Point::default(),
                full: tool_vessel.capacity(),
                sediment: None,
                frame: &lifted,
                amount: &|time| 300.0 * (1.0 - ((time - 0.1) / 0.3).clamp(0.0, 1.0)),
                pivot: tool.tip,
                start: None,
                opening: None,
                closed: &|_| false,
                present: f64::NEG_INFINITY..f64::INFINITY,
                succeeds: None,
                paint: "role:liquid",
                opacity: 1.0,
                repaints: &[],
                tool: Some(&tool),
            }],
            &instants(2.0),
            crate::geom::Rect::new(0.0, 0.0, WIDTH, HEIGHT),
        );
        assert!(!sloshings[0].falling && sloshings[0].spilled.is_some());
    }

    #[test]
    fn a_narrow_tube_jolted_keeps_its_short_waves_small() {
        let (vessel, tool) = dropper();
        let sloshing = alone(
            &Sloshed {
                liquid: &STILL,
                vessel: &vessel,
                whirled: &|_| Point::default(),
                full: vessel.capacity(),
                sediment: None,
                frame: &jolt,
                amount: &|_| 240.0,
                pivot: tool.tip,
                start: None,
                opening: None,
                closed: &|_| false,
                present: f64::NEG_INFINITY..f64::INFINITY,
                succeeds: None,
                paint: "role:liquid",
                opacity: 1.0,
                repaints: &[],
                tool: None,
            },
            &(0..=30_u32)
                .map(|key| f64::from(key) / 30.0)
                .collect::<Vec<_>>(),
        );
        let tallest = sloshing
            .surfaces
            .iter()
            .flat_map(|surface| surface.waves.iter().chain(&surface.ripples))
            .fold(0.0, |tallest: f64, height| {
                libm::fmaximum_num(tallest, height.abs())
            });
        assert!(tallest < 0.5, "{tallest}");
    }

    #[test]
    fn a_vessel_succeeding_another_carries_on_with_its_swing() {
        let vessel = tank();
        let tilted = Swing {
            tilt: 0.3,
            ..Swing::default()
        };
        let vessels = [
            Sloshed {
                start: Some(&tilted),
                present: f64::NEG_INFINITY..0.25,
                ..resting(&vessel, None)
            },
            Sloshed {
                present: 0.25..f64::INFINITY,
                succeeds: Some(0),
                paint: "role:liquid",
                ..resting(&vessel, None)
            },
        ];
        let times = instants(0.5);
        let sloshings = flow(
            &vessels,
            &times,
            crate::geom::Rect::new(-1e9, -1e9, 2e9, 2e9),
        );
        let handed = times
            .iter()
            .position(|&time| time >= 0.25)
            .expect("The scene lasts 0.5 s.");
        let (before, after) = (
            tilt(&sloshings[0].surfaces[handed - 1]),
            tilt(&sloshings[1].surfaces[handed]),
        );
        assert!(before.abs() > 0.02, "{before}");
        assert!(
            (after - before).abs() < before.abs() * 0.2,
            "{before} {after}"
        );
        assert!(sloshings[0].end.is_none());
    }

    #[test]
    fn a_liquid_turning_twice_keeps_the_paint_mixed_into_it() {
        let vessel = tank();
        let liquid = Liquid {
            mixed: vec![Mixed {
                paint: "role:ink".to_owned(),
                share: 0.25,
            }],
            ..Liquid::default()
        };
        let repaints = [(0.1, "role:blue"), (0.3, "role:red")].map(|(time, paint)| Repaint {
            time,
            fade: 0.1,
            paint: paint.to_owned(),
            opacity: 1.0,
        });
        let sloshings = flow(
            &[Sloshed {
                liquid: &liquid,
                repaints: &repaints,
                ..resting(&vessel, None)
            }],
            &[0.0, 0.25, 0.5],
            crate::geom::Rect::new(-1e9, -1e9, 2e9, 2e9),
        );
        let sloshing = &sloshings[0];
        for (mix, turned) in sloshing
            .mixes
            .iter()
            .zip(["role:liquid", "role:blue", "role:red"])
        {
            for (paint, share) in sloshing.paints.iter().zip(mix.iter()) {
                let held = match paint.as_str() {
                    "role:ink" => 0.25,
                    paint if paint == turned => 0.75,
                    _ => 0.0,
                };
                assert!((share - held).abs() < 1e-9, "{paint} {share} {turned}");
            }
        }
        assert_eq!(sloshing.mixes.len(), 3);
        assert_eq!(sloshing.mixed.len(), 1, "{:?}", sloshing.mixed);
        assert_eq!(sloshing.mixed[0].paint, "role:ink");
    }

    #[test]
    fn a_vessel_succeeding_another_as_it_turns_holds_only_the_new_paint() {
        let vessel = tank();
        let repaints = [Repaint {
            time: 0.0,
            fade: 1.0,
            paint: "role:blue".to_owned(),
            opacity: 1.0,
        }];
        let vessels = [
            Sloshed {
                present: f64::NEG_INFINITY..0.25,
                repaints: &repaints,
                ..resting(&vessel, None)
            },
            Sloshed {
                present: 0.25..f64::INFINITY,
                succeeds: Some(0),
                paint: "role:blue",
                ..resting(&vessel, None)
            },
        ];
        let sloshings = flow(
            &vessels,
            &[0.0, 0.25, 0.5],
            crate::geom::Rect::new(-1e9, -1e9, 2e9, 2e9),
        );
        assert_eq!(sloshings[1].mixed, []);
        assert!((sloshings[1].mixes.last().map_or(1.0, |mix| mix[1]) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn successor_holds_swing_at_first_and_final_recordings() {
        let vessel = tank();
        let tilted = Swing {
            tilt: 0.3,
            ..Swing::default()
        };
        for (start, times) in [
            (0.0, [0.0, STEP]),
            (STEP / 2.0, [0.0, STEP]),
            (STEP, [0.0, STEP]),
            (1e-10, [0.0, 1e-10]),
        ] {
            let vessels = [
                Sloshed {
                    start: Some(&tilted),
                    present: f64::NEG_INFINITY..start,
                    ..resting(&vessel, None)
                },
                Sloshed {
                    present: start..f64::INFINITY,
                    succeeds: Some(0),
                    paint: "role:liquid",
                    ..resting(&vessel, None)
                },
            ];
            let sloshings = flow(
                &vessels,
                &times,
                crate::geom::Rect::new(-1e9, -1e9, 2e9, 2e9),
            );
            let handed = usize::from(start > 0.0);
            assert!(
                (tilt(&sloshings[1].surfaces[handed]) + tilted.tilt).abs() < 0.01,
                "{start}"
            );
        }
    }

    #[test]
    fn liquid_without_density_is_rejected() {
        let weightless = Liquid {
            density: 0.0,
            ..Liquid::default()
        };
        assert!(weightless.check().is_err());
    }

    #[test]
    fn liquid_rejects_invalid_motion_settings() {
        for value in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for liquid in [
                Liquid {
                    damping: value,
                    ..Liquid::default()
                },
                Liquid {
                    viscosity: value,
                    ..Liquid::default()
                },
                Liquid {
                    density: value,
                    ..Liquid::default()
                },
                Liquid {
                    drag: value,
                    ..Liquid::default()
                },
            ] {
                assert!(liquid.check().is_err(), "{liquid:?}");
            }
            if !value.is_finite() {
                assert!(
                    Liquid {
                        gravity: value,
                        ..Liquid::default()
                    }
                    .check()
                    .is_err()
                );
            }
        }
        assert!(
            Liquid {
                gravity: -1.0,
                damping: 0.0,
                viscosity: 0.0,
                drag: 0.0,
                ..Liquid::default()
            }
            .check()
            .is_ok()
        );
    }

    /// The tank half full under `liquid` moving as `start` says, the pull it lies under and the
    /// shape of its liquid.
    fn settled(liquid: &Liquid, start: &Swing) -> (Motion, Pull, Shape) {
        let pull = Pull::new(liquid.gravity, Point::default(), 0.0);
        let motion = Motion::new(liquid, Some(start));
        let shape = Shape::new(
            &tank(),
            &Affine::default(),
            motion.angle,
            HALF,
            &[],
            liquid.tension(),
        )
        .expect("The tank holds its liquid.");
        (motion, pull, shape)
    }

    #[test]
    fn short_waves_lose_height_by_the_square_of_their_wavenumber() {
        let liquid = Liquid {
            damping: 0.0,
            ..Liquid::default()
        };
        let start = Swing {
            waves: vec![[1.0, 0.0], [0.0, 0.0], [1.0, 0.0]],
            ..Swing::default()
        };
        let (mut motion, pull, shape) = settled(&liquid, &start);
        for _ in 0..300 {
            motion.advance(&liquid, &pull, (Some(&shape), None), &[], STEP);
        }
        let lost = |index: usize| {
            let (height, rate) = motion.waves[index];
            let own = shape.frequency(pull.strength, mode(u32::try_from(index).expect("few")));
            -libm::log(libm::hypot(height, rate / own))
        };
        let (long, short) = (lost(0), lost(2));
        assert!(long > 0.5, "{long}");
        assert!(
            (short / long / (49.0 / 9.0) - 1.0).abs() < 0.1,
            "{long} {short}"
        );
    }

    #[test]
    fn a_push_spread_over_the_whole_surface_bends_it_nowhere() {
        let liquid = Liquid::default();
        let bent = |width: f64| {
            let (mut motion, pull, shape) = settled(&liquid, &Swing::default());
            let push = Push {
                at: shape.middle,
                force: Point::new(0.0, 1e5),
                width,
                plunge: 0.0,
                lasting: true,
            };
            for _ in 0..30 {
                motion.advance(&liquid, &pull, (Some(&shape), None), &[push], STEP);
            }
            motion
                .waves
                .iter()
                .chain(&motion.ripples)
                .map(|(height, _)| height.abs())
                .sum::<f64>()
        };
        assert!(bent(0.0) > 0.1, "{}", bent(0.0));
        assert!(bent(WIDTH) < bent(0.0) * 1e-6, "{}", bent(WIDTH));
    }

    /// A part covering the rectangle from `x` across the tank's full height, scaled down about
    /// its bottom.
    fn part_from(x: f64) -> Part {
        Part {
            name: LIQUID_PART.to_owned(),
            bounds: crate::geom::Rect::new(x, 0.0, WIDTH, HEIGHT),
            pivot: Point::new(x + WIDTH / 2.0, HEIGHT),
            axis: 0.0,
            anchors: Vec::new(),
            within: None,
            spine: None,
            closure: None,
            frame: Affine::default(),
        }
    }

    #[test]
    fn a_part_beside_its_vessel_keeps_its_scale_whatever_it_is_asked() {
        let pose = Pose {
            scale_y: 0.3,
            ..Pose::default()
        };
        for amount in [-10.0, 0.0, 100.0, 1e6] {
            let scale = asking(&tank(), &part_from(2.0 * WIDTH), &pose, amount);
            assert!((scale - 0.3).abs() < 1e-12, "{scale} asked {amount}");
        }
        let scale = asking(&tank(), &part_from(0.0), &pose, HALF);
        assert!((scale - 0.5).abs() < 1e-6, "{scale}");
    }

    /// What the tank half full holds after two seconds upright, open at the height `mouth`.
    fn opened(mouth: f64) -> f64 {
        let vessel = tank();
        let opening =
            Opening::new(&vessel, Point::new(WIDTH / 2.0, mouth)).expect("The mouth is open.");
        *alone(&resting(&vessel, Some(&opening)), &instants(2.0))
            .amounts
            .last()
            .expect("The flow lasts some instants.")
    }

    #[test]
    fn a_tank_open_near_its_bottom_drains_and_one_open_at_its_top_does_not() {
        let bottom = opened(HEIGHT - 0.5);
        assert!(bottom < HALF * 0.1, "{bottom}");
        let top = opened(0.5);
        assert!((top - HALF).abs() < 1e-6, "{top}");
    }

    #[test]
    fn a_mouth_meeting_the_inside_at_a_point_is_no_opening() {
        let funnel = Vessel::new(vec![
            Point::new(0.0, 0.0),
            Point::new(WIDTH, 0.0),
            Point::new(WIDTH / 2.0, HEIGHT),
        ])
        .expect("The funnel holds an area.");
        assert_eq!(Opening::new(&funnel, Point::new(WIDTH / 2.0, HEIGHT)), None);
        assert!(Opening::new(&funnel, Point::new(WIDTH / 2.0, HEIGHT - 1.0)).is_some());
    }

    /// What the tank half full and a cup inside it drawn in `cup_frame` end holding when a dropper
    /// 300 over the tank asks for `asked` at every instant from 300 at first.
    fn dropped_into(cup_frame: &dyn Fn(f64) -> Affine, asked: &dyn Fn(f64) -> f64) -> (f64, f64) {
        let vessel = tank();
        let opening =
            Opening::new(&vessel, Point::new(WIDTH / 2.0, 0.5)).expect("The top is open.");
        let cup_vessel = Vessel::new(vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 30.0),
            Point::new(0.0, 30.0),
        ])
        .expect("The cup holds an area.");
        let cup_opening =
            Opening::new(&cup_vessel, Point::new(5.0, 0.5)).expect("The cup is open.");
        let (tool_vessel, tool) = dropper();
        let sloshings = flow(
            &[
                resting(&vessel, Some(&opening)),
                Sloshed {
                    frame: cup_frame,
                    amount: &|_| 0.0,
                    pivot: Point::new(5.0, 30.0),
                    ..resting(&cup_vessel, Some(&cup_opening))
                },
                Sloshed {
                    liquid: &STILL,
                    vessel: &tool_vessel,
                    whirled: &|_| Point::default(),
                    full: tool_vessel.capacity(),
                    sediment: None,
                    frame: &|_| Affine::translate(17.0, -380.0),
                    amount: asked,
                    pivot: tool.tip,
                    start: None,
                    opening: None,
                    closed: &|_| false,
                    present: f64::NEG_INFINITY..f64::INFINITY,
                    succeeds: None,
                    paint: "role:liquid",
                    opacity: 1.0,
                    repaints: &[],
                    tool: Some(&tool),
                },
            ],
            &instants(2.0),
            crate::geom::Rect::new(-1e9, -1e9, 2e9, 2e9),
        );
        let last = |index: usize| {
            *sloshings[index]
                .amounts
                .last()
                .expect("The flow lasts some instants.")
        };
        (last(0), last(1))
    }

    #[test]
    fn liquid_falling_through_two_mouths_at_once_lands_in_the_first() {
        let emptied = |time: f64| 300.0 * (1.0 - ((time - 0.2) / 0.4).clamp(0.0, 1.0));
        let (tank, cup) = dropped_into(&|_| Affine::translate(15.0, 0.01), &emptied);
        assert!((tank - HALF - 300.0).abs() < 1.0, "{tank}");
        assert!(cup.abs() < 1e-9, "{cup}");
    }

    #[test]
    fn liquid_falling_onto_a_cup_flattened_to_a_line_passes_it_by() {
        let emptied = |time: f64| 300.0 * (1.0 - ((time - 0.2) / 0.4).clamp(0.0, 1.0));
        let flattened = |_: f64| Affine::translate(15.0, 0.01).then(&Affine::scale(1.0, 0.0));
        let (tank, cup) = dropped_into(&flattened, &emptied);
        assert!((tank - HALF - 300.0).abs() < 1.0, "{tank}");
        assert!(cup.abs() < 1e-9, "{cup}");
    }

    #[test]
    fn a_tool_asked_for_more_than_it_holds_lets_out_only_what_it_holds() {
        let overdrawn = |time: f64| 300.0 - 400.0 * ((time - 0.2) / 0.4).clamp(0.0, 1.0);
        let (tank, cup) = dropped_into(&|_| Affine::translate(15.0, 40.0), &overdrawn);
        assert!((tank + cup - HALF - 300.0).abs() < 1.0, "{tank} {cup}");
    }
}
