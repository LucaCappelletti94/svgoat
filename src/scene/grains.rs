//! Masses of grains, each an instance whose asset draws one grain, stepped in the model of bodies
//! and drawn as one element for each grain following it.

use core::f64::consts::PI;
use core::ops::{Range, RangeInclusive};
use std::collections::BTreeMap;

use super::bodies::{AT_REST, transforms};
use super::{
    Compositor, GEOMETRY, Mount, Slot, StepSpec, clip_id, closed, painted_like, thinned,
    thinned_by, toggle_channel,
};
use crate::asset::{drawn_shapes, transform_scale};
use crate::diagnostic::{BuildError, DiagnosticCode, MechanicsError, Severity};
use crate::geom::{Affine, Point, convex_hull};
use crate::grains::{GrainState, Heap};
use crate::mechanics::Mechanics;
use crate::mechanics::fracture;
use crate::mechanics::rig::{Rig, carried, inside, real};
use crate::mechanics::world::{Body, Grain, Placing, World};
use crate::params::ParamValue;
use crate::time::fmt_num;
use crate::timeline::{Basis, Channel, Key, Outline, Prop, Track, path_data};
use crate::xml::{Element, Node};

/// Step that adds grains to a mass at an instant and a place.
pub(in crate::scene) const ADD_GRAINS: &str = "add-grains";

/// Share of the radius of a grain within which a dropped key is reproduced by the keys kept
/// around it.
const KEY_SHARE: f64 = 0.03;

/// Share of the size of the grain an asset draws by which the grains of its mass are larger or
/// smaller, so they heap as grains of a powder do.
const SIZE_SPREAD: f64 = 0.15;

/// Radius in scene units under which the grains of a mass lying in a container are drawn as one
/// powder with a surface while they lie in it.
const POWDER_RADIUS: f64 = 2.0;

/// Share of the area under the surface of a powder its grains cover.
const PACKING: f64 = 0.82;

/// Fewest and most columns across its container the surface of a powder is drawn with.
const COLUMNS: RangeInclusive<usize> = 12..=96;

/// Width of a column of the surface of a powder in diameters of its grain.
const COLUMN_GRAINS: f64 = 2.0;

/// Share of the radius of a grain within which a dropped outline of a powder is reproduced by
/// the outlines kept around it.
const SURFACE_SHARE: f64 = 0.25;

/// Grains an `add-grains` step adds to a mass.
struct Addition {
    mass: usize,
    time: f64,
    count: u32,
    /// Where their packing is centred, in the scene.
    at: Point,
}

/// What the steps ask of the masses of grains, and what the model gives back for drawing them.
#[derive(Default)]
pub(super) struct Masses {
    additions: Vec<Addition>,
    /// How each mass draws its grains.
    drawn: BTreeMap<usize, Scatter>,
    /// Where the grains of each mass lie at the start and at the end.
    pub(super) heaps: BTreeMap<usize, (Option<Heap>, Option<Heap>)>,
}

/// The grains of one mass as the elements drawing them.
struct Scatter {
    /// Centre of the grain as its asset draws it.
    centre: Point,
    /// Order, size as a share of the one its asset draws and channels of each grain drawn alone.
    grains: Vec<(usize, f64, Vec<Channel>)>,
    powder: Option<Powder>,
}

/// The grains a mass holds in its container, drawn as one shape.
struct Powder {
    /// Instance whose inside clips it.
    container: usize,
    /// Map from the asset units of the mass to its parent's.
    placement: Affine,
    /// Its outline in the asset units of the mass through the scene.
    outlines: Vec<Outline>,
}

/// A mass whose grains the world steps.
pub(super) struct Seeded {
    pub(super) mass: usize,
    /// Its grains among the grains of the world, in their order in the mass.
    grains: Vec<usize>,
    /// How its grains move.
    mechanics: Mechanics,
    /// Instance and body carrying the inside its grains lie in.
    holder: Option<(usize, usize)>,
    /// That inside among the containers of the world.
    container: Option<usize>,
    /// Columns across its container the surface of its powder is drawn with, when it is drawn as
    /// a powder.
    powder: Option<usize>,
    /// Map from its asset units to its parent's.
    placement: Affine,
    /// Centre of the grain as its asset draws it, with the radius it is given, in asset units.
    centre: Point,
    radius: f64,
    /// Scene units to one of its asset units.
    scale: f64,
    /// Size of each of its grains as a share of the one its asset draws.
    sizes: Vec<f64>,
    start: Heap,
}

/// Size of grain `order` of a mass as a share of the one its asset draws, spread evenly over
/// [`SIZE_SPREAD`] either side of it by an integer hash of `order`.
#[expect(
    clippy::cast_precision_loss,
    reason = "53 bits, which a float holds exactly"
)]
fn size_of(order: usize) -> f64 {
    let mut mixed = (order as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^= mixed >> 31;
    let share = (mixed >> 11) as f64 / (1_u64 << 53) as f64;
    1.0 + SIZE_SPREAD * (2.0 * share - 1.0)
}

/// Element id of the drawing of one grain of mass `key`, which each of its grains uses.
fn grain_id(key: &str) -> String {
    format!("{key}--grain")
}

/// Element id of grain `index` of mass `key`.
fn grain_element_id(key: &str, index: usize) -> String {
    format!("{key}--grain-{index}")
}

/// Centre and area of the convex hull of what `drawing` paints, in its units.
fn grain_shape(drawing: &Element) -> Option<(Point, f64)> {
    let mut points: Vec<Point> = drawn_shapes(drawing)
        .iter()
        .flat_map(|shape| {
            shape
                .runs
                .iter()
                .flat_map(|(run, _)| run.iter().map(|point| shape.transform.apply(*point)))
        })
        .collect();
    convex_hull(&mut points);
    let count = points.len();
    if count < 3 {
        return None;
    }
    let (mut twice, mut x, mut y) = (0.0, 0.0, 0.0);
    for index in 0..count {
        let (first, second) = (points[index], points[(index + 1) % count]);
        let cross = first.x * second.y - second.x * first.y;
        twice += cross;
        x += (first.x + second.x) * cross;
        y += (first.y + second.y) * cross;
    }
    (twice.abs() > 1e-12).then(|| {
        (
            Point::new(x / (3.0 * twice), y / (3.0 * twice)),
            twice.abs() / 2.0,
        )
    })
}

/// Centres of `count` discs of `radius` packed in rows, as tightly as a disc meets six others or,
/// where the polygon is too narrow for a shifted row, stacked straight, filling the polygon
/// `corners` from its lowest point up, clear of the discs `taken` and of the convex polygons
/// `hulls` and staying below the side `opening`, whose normal pointing inside is `inward`, each
/// row filled from its middle out.
fn packed_in(
    corners: &[Point],
    opening: usize,
    inward: Point,
    radius: f64,
    count: u32,
    taken: &[(Point, f64)],
    hulls: &[Vec<Point>],
) -> Option<Vec<Point>> {
    if count == 0 {
        return Some(Vec::new());
    }
    let mouth = corners[opening];
    let fits = |point: Point| {
        (point.x - mouth.x) * inward.x + (point.y - mouth.y) * inward.y >= radius
            && inside([corners], point)
            && (0..corners.len())
                .filter(|side| *side != opening)
                .all(|side| {
                    crate::mechanics::rig::distance_to(
                        point,
                        corners[side],
                        corners[(side + 1) % corners.len()],
                    ) >= radius * 0.999
                })
            && taken
                .iter()
                .all(|&(centre, other)| point.distance(centre) >= radius + other)
            && hulls.iter().all(|hull| clear_of(hull, point, radius))
    };
    let (mut left, mut right, mut top, mut bottom) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for corner in corners {
        left = left.min(corner.x);
        right = right.max(corner.x);
        top = top.min(corner.y);
        bottom = bottom.max(corner.y);
    }
    let middle = f64::midpoint(left, right);
    let rise = radius * 3.0_f64.sqrt();
    let shifted_fits = left + 3.0 * radius <= right;
    let mut sites = Vec::new();
    let (mut y, mut shifted) = (bottom - radius, false);
    loop {
        if y < top {
            return None;
        }
        let shift = if shifted { radius } else { 0.0 };
        let mut across = Vec::new();
        let mut x = left + radius + shift;
        while x <= right - radius {
            let point = Point::new(x, y);
            if fits(point) {
                across.push(point);
            }
            x += 2.0 * radius;
        }
        across.sort_by(|first, second| {
            (first.x - middle)
                .abs()
                .total_cmp(&(second.x - middle).abs())
        });
        for point in across {
            sites.push(point);
            if sites.len() == count as usize {
                return Some(sites);
            }
        }
        (y, shifted) = if shifted || shifted_fits {
            (y - rise, !shifted)
        } else {
            (y - 2.0 * radius, false)
        };
    }
}

/// Centres of `count` discs of `radius` packed in rows as tightly as a disc meets six others, as
/// many in each row as there are rows, the packing centred on `centre`.
fn packed_around(centre: Point, radius: f64, count: u32) -> Vec<Point> {
    let across = f64::from(count).sqrt().ceil().max(1.0);
    let rows = (f64::from(count) / across).ceil();
    let rise = radius * 3.0_f64.sqrt();
    let width = 2.0 * radius * (across - 1.0) + if rows > 1.0 { radius } else { 0.0 };
    let height = rise * (rows - 1.0);
    (0..count)
        .map(|index| {
            let (column, row) = (
                f64::from(index) % across,
                (f64::from(index) / across).floor(),
            );
            let shift = if row % 2.0 == 0.0 { 0.0 } else { radius };
            Point::new(
                centre.x - width / 2.0 + 2.0 * column * radius + shift,
                centre.y + height / 2.0 - row * rise,
            )
        })
        .collect()
}

/// Velocity at the point `point` of the scene of `body`.
fn carried_by(body: &Body, point: Point) -> Point {
    body.velocity_at(Point::new(
        point.x - body.placing.position.x,
        point.y - body.placing.position.y,
    ))
}

/// `vector` mapped by the linear part of `map`.
fn linear(map: &Affine, vector: Point) -> Point {
    let (moved, origin) = (map.apply(vector), map.apply(Point::default()));
    Point::new(moved.x - origin.x, moved.y - origin.y)
}

/// Places and velocities in the scene of the grains `heap` states for a mass of `count` grains
/// whose asset units `to_scene` maps to the scene, their velocities stated relative to `carrier`.
fn stated_places(
    heap: &Heap,
    count: u32,
    to_scene: &Affine,
    carrier: Option<&Body>,
) -> Result<(Vec<Point>, Vec<Point>), MechanicsError> {
    if heap.grains.len() != count as usize {
        return Err(MechanicsError::HeapCount(heap.grains.len(), count));
    }
    for grain in &heap.grains {
        for (name, holds) in [
            ("size", grain.size.is_finite() && grain.size > 0.0),
            ("at", grain.at.iter().all(|value| value.is_finite())),
            (
                "velocity",
                grain.velocity.iter().all(|value| value.is_finite()),
            ),
        ] {
            if !holds {
                return Err(MechanicsError::OutOfRange(name));
            }
        }
    }
    Ok(heap
        .grains
        .iter()
        .map(|grain| {
            let at = to_scene.apply(Point::new(grain.at[0], grain.at[1]));
            let relative = linear(to_scene, Point::new(grain.velocity[0], grain.velocity[1]));
            let moving = carrier.map_or(Point::default(), |body| carried_by(body, at));
            (at, Point::new(relative.x + moving.x, relative.y + moving.y))
        })
        .unzip())
}

/// Grains at rest at the points `sites` of the scene, each of its size, in the asset units
/// `to_scene`, which can be inverted, maps to the scene.
fn packed_heap(sites: &[Point], to_scene: &Affine) -> Heap {
    let back = to_scene.inverse().expect("a mass is placed at a scale");
    Heap {
        grains: sites
            .iter()
            .enumerate()
            .map(|(order, site)| {
                let at = back.apply(*site);
                GrainState {
                    at: [at.x, at.y],
                    size: size_of(order),
                    ..GrainState::default()
                }
            })
            .collect(),
    }
}

/// Adds to `start` each of `entries`, places, velocities and seconds of coming in, that is in the
/// world as the scene starts, of the size `sizes` gives it, in the asset units `to_scene`, which
/// can be inverted, maps to the scene.
fn add_starting(
    start: &mut Heap,
    entries: &[(Point, Point, f64)],
    sizes: &[f64],
    to_scene: &Affine,
) {
    let back = to_scene.inverse().expect("a mass is placed at a scale");
    start.grains.extend(
        entries
            .iter()
            .zip(sizes)
            .filter(|((_, _, time), _)| *time <= 1e-9)
            .map(|((position, ..), size)| {
                let at = back.apply(*position);
                GrainState {
                    at: [at.x, at.y],
                    size: *size,
                    ..GrainState::default()
                }
            }),
    );
}

/// Columns across the inside `corners` the surface of a powder of grains of `radius` is drawn with.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a positive whole number clamped to the range of columns"
)]
fn columns_across(corners: &[Point], radius: f64) -> usize {
    let reach = corners
        .iter()
        .flat_map(|one| corners.iter().map(move |other| one.distance(*other)))
        .fold(0.0, f64::max);
    ((reach / (2.0 * COLUMN_GRAINS * radius)).ceil() as usize)
        .clamp(*COLUMNS.start(), *COLUMNS.end())
}

/// Highest and lowest point of the polygon `inside` across each of `middles`, each lying strictly
/// between its leftmost and rightmost corners.
fn column_spans(inside: &[Point], middles: &[f64]) -> Vec<(f64, f64)> {
    middles
        .iter()
        .map(|&x| {
            let mut span = (f64::INFINITY, f64::NEG_INFINITY);
            for (index, start) in inside.iter().enumerate() {
                let end = inside[(index + 1) % inside.len()];
                if (start.x <= x) != (end.x <= x) {
                    let y = start.y + (end.y - start.y) * (x - start.x) / (end.x - start.x);
                    span = (span.0.min(y), span.1.max(y));
                }
            }
            span
        })
        .collect()
}

/// Top of the discs `grains` across each column of `width` about `middles`, averaged with its
/// neighbours', infinite across one no disc reaches.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "column counts and indices lie within the range of columns"
)]
fn surface_tops(grains: &[(Point, f64)], middles: &[f64], width: f64) -> Vec<f64> {
    let columns = middles.len();
    let left = middles[0] - width / 2.0;
    let mut tops = vec![f64::INFINITY; columns];
    for &(centre, radius) in grains {
        let reach = radius.max(width / 2.0);
        let first = ((centre.x - reach - left) / width - 0.5).ceil().max(0.0);
        let last = ((centre.x + reach - left) / width - 0.5)
            .floor()
            .min(columns as f64 - 1.0);
        for column in first as usize..=last as usize {
            let across = middles[column] - centre.x;
            let top = centre.y - (radius * radius - across * across).max(0.0).sqrt();
            tops[column] = tops[column].min(top);
        }
    }
    (0..columns)
        .map(|column| {
            if !tops[column].is_finite() {
                return f64::INFINITY;
            }
            let (sum, count) = tops[column.saturating_sub(1)..(column + 2).min(columns)]
                .iter()
                .filter(|top| top.is_finite())
                .fold((0.0, 0.0), |(sum, count), top| (sum + top, count + 1.0));
            sum / count
        })
        .collect()
}

/// Corners of the outline of a powder covering `area` of the polygon `inside`, as the surface the
/// discs `grains` give it, each column's height averaged with its neighbours' and the whole
/// lowered or raised as one, the column of the highest grain kept within its radius of its top,
/// across `columns` columns spanning the inside, each held at its middle and the outer two out to
/// the edges, then back along the bottom of the inside below them, gravity pointing down the
/// scene.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "column counts and indices lie within the range of columns"
)]
fn powder_outline(
    inside: &[Point],
    grains: &[(Point, f64)],
    area: f64,
    columns: usize,
) -> Vec<Point> {
    let (left, right) = inside.iter().fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(left, right), corner| (left.min(corner.x), right.max(corner.x)),
    );
    let width = (right - left) / columns as f64;
    let middles: Vec<f64> = (0..columns)
        .map(|column| left + (column as f64 + 0.5) * width)
        .collect();
    let spans = column_spans(inside, &middles);
    let tops = surface_tops(grains, &middles, width);
    let peak = grains
        .iter()
        .min_by(|(one, first), (other, second)| (one.y - first).total_cmp(&(other.y - second)))
        .map(|&(centre, _)| {
            let column = (((centre.x - left) / width).floor().max(0.0) as usize).min(columns - 1);
            (column, centre.y)
        });
    let surface = |shift: f64| {
        tops.iter()
            .zip(&spans)
            .enumerate()
            .map(move |(column, (top, &(high, low)))| {
                if !top.is_finite() {
                    return low;
                }
                let level = match peak {
                    Some((peaked, centre)) if peaked == column => (top + shift).min(centre),
                    _ => top + shift,
                };
                level.clamp(high, low)
            })
    };
    let covered = |shift: f64| -> f64 {
        let mut depths = surface(shift).zip(&spans).map(|(y, (_, low))| low - y);
        let first = depths.next().unwrap_or_default();
        let (between, last) = depths.fold((0.0, first), |(sum, previous), depth| {
            (sum + f64::midpoint(previous, depth) * width, depth)
        });
        between + (first + last) * width / 2.0
    };
    let (mut raised, mut lowered) = tops
        .iter()
        .zip(&spans)
        .filter(|(top, _)| top.is_finite())
        .fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(raised, lowered), (top, (high, low))| {
                (raised.min(high - top), lowered.max(low - top))
            },
        );
    let shift = if raised.is_finite() {
        for _ in 0..60 {
            let middle = f64::midpoint(raised, lowered);
            if covered(middle) > area {
                raised = middle;
            } else {
                lowered = middle;
            }
        }
        f64::midpoint(raised, lowered)
    } else {
        0.0
    };
    let surface_corners: Vec<Point> = middles
        .iter()
        .zip(surface(shift))
        .map(|(&x, y)| Point::new(x, y))
        .collect();
    let (first, last) = (
        surface_corners[0],
        surface_corners[surface_corners.len() - 1],
    );
    let (first_low, last_low) = (spans[0].1, spans[spans.len() - 1].1);
    let mut corners = Vec::with_capacity(2 * surface_corners.len() + 4);
    corners.push(Point::new(left, first.y));
    corners.extend_from_slice(&surface_corners);
    corners.push(Point::new(right, last.y));
    corners.push(Point::new(right, last_low));
    corners.extend(
        middles
            .iter()
            .zip(&spans)
            .rev()
            .map(|(&x, &(_, low))| Point::new(x, low)),
    );
    corners.push(Point::new(left, first_low));
    corners
}

/// Element id of the powder of mass `key`.
fn powder_id(key: &str) -> String {
    format!("{key}--powder")
}

/// The container among `containers` whose inside holds a mass mounted by `mount`, with the
/// instance and the body of `world` carrying it.
fn holder_of(
    mount: Option<&Mount>,
    containers: &[(usize, Mount)],
    world: &World,
) -> Result<Option<(usize, usize, usize)>, MechanicsError> {
    mount
        .map(|mount| {
            let container = containers
                .iter()
                .position(|(owner, _)| *owner == mount.parent)
                .ok_or(MechanicsError::UnmodelledContainer)?;
            Ok((container, mount.parent, world.containers[container].body))
        })
        .transpose()
}

/// Fails on the first setting of `mechanics` a mass of grains cannot take.
fn checked(mechanics: &Mechanics) -> Result<(), MechanicsError> {
    if mechanics.fracture_of(None).is_some()
        || mechanics.parts.values().any(|part| part.fracture.is_some())
    {
        return Err(MechanicsError::FracturedGrains);
    }
    crate::mechanics::rig::checked(mechanics.gravity, "gravity", |_| true)?;
    crate::mechanics::rig::checked(mechanics.density, "density", |value| value > 0.0)?;
    crate::mechanics::rig::checked(mechanics.friction, "friction", |value| value >= 0.0)
}

/// Puts into `world` grains of mass `mass` moving as `mechanics` says, each `radius` in the scene
/// times its size, at the place and velocity and from the second each of `entries` gives.
fn push_grains<'s>(
    world: &mut World,
    mass: usize,
    mechanics: &Mechanics,
    radius: f64,
    entries: impl Iterator<Item = ((Point, Point, f64), &'s f64)>,
) {
    for ((position, velocity, from), size) in entries {
        let grain_radius = radius * size;
        let area = PI * grain_radius * grain_radius;
        let mut grain = Grain::new(position, grain_radius, mechanics.density * area);
        grain.velocity = velocity;
        grain.gravity = mechanics.gravity;
        grain.friction = mechanics.friction;
        grain.area = area;
        grain.instance = mass;
        grain.from = from;
        world.granular.grains.push(grain);
    }
}

/// Channels of a grain in the world from `from` until it is `taken` up, drawn alone at the
/// instants `alone` marks among those of `course`, its centre in the asset units of its mass
/// through the scene, one hidden while it lies in the powder of its mass when `powder`, keys
/// dropped while the straight move between those kept reproduces them within `tolerance`.
fn grain_channels(
    course: &[(f64, Point)],
    alone: &[bool],
    powder: bool,
    (from, taken): (f64, Option<f64>),
    centre: Point,
    tolerance: f64,
) -> Vec<Channel> {
    // A grain of a powder is keyed only around the instants it is drawn alone.
    let keyed = course.iter().enumerate().filter(|(index, _)| {
        alone[index.saturating_sub(1)..(index + 2).min(alone.len())].contains(&true)
            && (powder || alone[*index])
    });
    let kept = thinned_by(keyed.map(|(_, place)| *place), |start, end, between| {
        between.iter().all(|(time, point)| {
            let progress = (time - start.0) / (end.0 - start.0);
            point.distance(Point::new(
                start.1.x + (end.1.x - start.1.x) * progress,
                start.1.y + (end.1.y - start.1.y) * progress,
            )) <= tolerance
        })
    });
    let channel = |prop, value: &dyn Fn(Point) -> f64| {
        Channel::new(
            prop,
            Basis::Absolute,
            kept.iter()
                .map(|(time, point)| Key::new(*time, value(*point)))
                .collect(),
        )
    };
    let mut channels = vec![
        channel(Prop::TranslateX, &|point| point.x - centre.x),
        channel(Prop::TranslateY, &|point| point.y - centre.y),
    ];
    if powder {
        let switches: Vec<f64> = alone
            .windows(2)
            .zip(&course[1..])
            .filter(|(pair, _)| pair[0] != pair[1])
            .map(|(_, (time, _))| *time)
            .collect();
        channels.push(toggle_channel(alone[0], &switches));
    } else {
        let switches: Vec<f64> = (from > 1e-9)
            .then_some(from)
            .into_iter()
            .chain(taken)
            .collect();
        if !switches.is_empty() {
            channels.push(toggle_channel(from <= 1e-9, &switches));
        }
    }
    channels
}

impl Seeded {
    /// How its grain `order`, grain `index` of `world`, ends the scene, in the asset units of
    /// this mass `back` maps the scene to.
    fn end_of(&self, world: &World, (order, index): (usize, usize), back: Affine) -> GrainState {
        let grain = &world.granular.grains[index];
        let carrier = self.holder.map(|(_, body)| &world.bodies[body]);
        let relative = carrier.map_or(grain.velocity, |body| {
            let moving = carried_by(body, grain.position);
            Point::new(grain.velocity.x - moving.x, grain.velocity.y - moving.y)
        });
        let (at, velocity) = (back.apply(grain.position), linear(&back, relative));
        GrainState {
            at: [at.x, at.y],
            velocity: if grain.sleeping() {
                [0.0; 2]
            } else {
                [velocity.x, velocity.y]
            },
            resting: grain.sleeping(),
            size: self.sizes[order],
        }
    }

    /// Radius in the scene of one of its grains of `size`.
    fn scene_radius(&self, size: f64) -> f64 {
        self.radius * self.scale * size
    }

    /// Radii in the scene of its grains of `orders`.
    pub(super) fn radii(&self, orders: Range<usize>) -> impl Iterator<Item = f64> + '_ {
        orders.map(|order| self.scene_radius(size_of(order)))
    }

    /// Orders of its next grains whose discs paint nearest `area` square scene units.
    pub(super) fn painting(&self, area: f64) -> Range<usize> {
        let first = self.sizes.len();
        let (mut end, mut painted) = (first, 0.0);
        loop {
            let radius = self.scene_radius(size_of(end));
            let next = painted + PI * radius * radius;
            if (next - area).abs() >= (area - painted).abs() {
                return first..end;
            }
            (end, painted) = (end + 1, next);
        }
    }

    /// Adds `count` fresh grains from `time` in the place of body `body` of `world` and moving as
    /// it moves there, at the sites [`ground_sites`] gives over its fills, those in another body
    /// or outside the inside holding `body` taken last.
    pub(super) fn grind(&mut self, world: &mut World, body: usize, count: usize, time: f64) {
        if count == 0 {
            return;
        }
        let start = self.sizes.len();
        let orders = start..start + count;
        let placed = |placing: &Placing, outlines: &[Vec<Point>]| -> Vec<Vec<Point>> {
            outlines
                .iter()
                .map(|outline| {
                    outline
                        .iter()
                        .map(|corner| placing.apply(*corner))
                        .collect()
                })
                .collect()
        };
        let ground = &world.bodies[body];
        let others: Vec<Vec<Point>> = world
            .bodies
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != body)
            .flat_map(|(_, other)| placed(&other.placing, &other.hulls))
            .collect();
        let holding = ground
            .contained
            .map(|container| world.containers[container].placed(&world.bodies).0);
        let blocked = |point: Point| {
            others.iter().any(|hull| inside([hull.as_slice()], point))
                || holding
                    .as_ref()
                    .is_some_and(|corners| !inside([corners.as_slice()], point))
        };
        let entries: Vec<(Point, Point, f64)> = ground_sites(
            &placed(&ground.placing, &ground.fills),
            orders.len(),
            blocked,
        )
        .into_iter()
        .map(|site| {
            let offset = Point::new(
                site.x - ground.placing.position.x,
                site.y - ground.placing.position.y,
            );
            (site, ground.velocity_at(offset), time)
        })
        .collect();
        let first = world.granular.grains.len();
        self.sizes.extend(orders.map(size_of));
        push_grains(
            world,
            self.mass,
            &self.mechanics,
            self.radius * self.scale,
            entries.into_iter().zip(&self.sizes[start..]),
        );
        self.grains.extend(first..world.granular.grains.len());
    }

    /// Whether grain `index` of `world` lies in the powder of this mass at `time`, the grains of
    /// the world then at `places`.
    fn powdered(
        &self,
        world: &World,
        index: usize,
        time: f64,
        places: &[(Point, Option<usize>)],
    ) -> bool {
        self.powder.is_some()
            && world.granular.grains[index].present(time)
            && places[index].1 == self.container
    }

    /// The powder of this mass, when it is drawn as one, through `snapshots` of the bodies of
    /// `world`, the maps `backs` from the scene to its asset units and `grains` of the places and
    /// containers of the grains of the world at the same instants.
    fn powder_of(
        &self,
        world: &World,
        snapshots: &[(f64, Vec<Placing>)],
        backs: &[Affine],
        grains: &[Vec<(Point, Option<usize>)>],
    ) -> Option<Powder> {
        let (columns, container, (owner, _)) = (self.powder?, self.container?, self.holder?);
        let container = &world.containers[container];
        let outlines =
            snapshots
                .iter()
                .zip(backs)
                .zip(grains)
                .map(|(((time, placings), back), places)| {
                    let inside: Vec<Point> = container
                        .corners
                        .iter()
                        .map(|corner| placings[container.body].apply(*corner))
                        .collect();
                    let lying: Vec<(Point, f64)> = self
                        .grains
                        .iter()
                        .copied()
                        .filter(|&index| self.powdered(world, index, *time, places))
                        .map(|index| (places[index].0, world.granular.grains[index].radius))
                        .collect();
                    let area = lying
                        .iter()
                        .map(|(_, radius)| PI * radius * radius)
                        .sum::<f64>()
                        / PACKING;
                    Outline {
                        time: *time,
                        corners: powder_outline(&inside, &lying, area, columns)
                            .into_iter()
                            .map(|corner| back.apply(corner))
                            .collect(),
                    }
                });
        Some(Powder {
            container: owner,
            placement: self.placement,
            outlines: thinned(outlines, SURFACE_SHARE * self.radius),
        })
    }
}

/// How far `point` lies outside the convex polygon `hull`, as the farthest it lies beyond the line
/// of one of its sides, below 0 inside it.
fn beyond(hull: &[Point], point: Point) -> f64 {
    let side = |index: usize| (hull[index], hull[(index + 1) % hull.len()]);
    let turning: f64 = (0..hull.len())
        .map(|index| {
            let (start, end) = side(index);
            start.x * end.y - end.x * start.y
        })
        .sum();
    (0..hull.len())
        .filter_map(|index| {
            let (start, end) = side(index);
            let (across, down) = (end.x - start.x, end.y - start.y);
            let length = across.hypot(down);
            (length > 1e-12).then(|| {
                turning.signum() * ((point.x - start.x) * down - (point.y - start.y) * across)
                    / length
            })
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

/// Centres in the scene of `count` grains taking the place of a body painting the convex `hulls`,
/// points of a hexagonal lattice whose cells each hold its area over `count`, centred on the
/// middle of the corners of the hulls, those lying deepest in the hulls first and those `blocked`
/// holds for last.
fn ground_sites(hulls: &[Vec<Point>], count: usize, blocked: impl Fn(Point) -> bool) -> Vec<Point> {
    let corners = hulls.iter().flatten();
    let sum = corners.clone().fold(Point::default(), |sum, corner| {
        Point::new(sum.x + corner.x, sum.y + corner.y)
    });
    let total = real(corners.clone().count());
    let centre = Point::new(sum.x / total, sum.y / total);
    let (wide, high) = corners.fold((0.0_f64, 0.0_f64), |(wide, high), corner| {
        (
            wide.max((corner.x - centre.x).abs()),
            high.max((corner.y - centre.y).abs()),
        )
    });
    let spacing = (2.0 * fracture::painted(hulls) / (3.0_f64.sqrt() * real(count))).sqrt();
    let rise = spacing * 3.0_f64.sqrt() / 2.0;
    let margin = spacing * (1.0 + real(count).sqrt());
    let mut candidates: Vec<(bool, f64, Point)> = Vec::new();
    let mut row = 0;
    while real(row) * rise <= high + margin {
        let lift = real(row) * rise;
        let shift = if row % 2 == 1 { spacing / 2.0 } else { 0.0 };
        for y in [centre.y + lift, centre.y - lift]
            .into_iter()
            .take(row.min(1) + 1)
        {
            let mut column = 0;
            while real(column) * spacing <= wide + margin {
                let across = real(column) * spacing;
                for x in [shift + across, shift - across - spacing] {
                    let point = Point::new(centre.x + x, y);
                    let depth = hulls
                        .iter()
                        .map(|hull| beyond(hull, point))
                        .fold(f64::INFINITY, f64::min);
                    candidates.push((blocked(point), depth, point));
                }
                column += 1;
            }
        }
        row += 1;
    }
    candidates.sort_by(|first, second| first.0.cmp(&second.0).then(first.1.total_cmp(&second.1)));
    candidates
        .into_iter()
        .take(count)
        .map(|(_, _, point)| point)
        .collect()
}

/// Whether a disc of `radius` about `point` lies clear of the convex polygon `hull`.
fn clear_of(hull: &[Point], point: Point, radius: f64) -> bool {
    !inside([hull], point)
        && (0..hull.len()).all(|side| {
            crate::mechanics::rig::distance_to(point, hull[side], hull[(side + 1) % hull.len()])
                >= radius
        })
}

/// Middles of `count` grains spaced `spaced` apart, packed at the bottom of the inside of
/// `container` of `world` clear of the grains and of the bodies of other instances there, or
/// about `around` when there is none.
fn packed_sites(
    world: &World,
    container: Option<usize>,
    around: Point,
    spaced: f64,
    count: u32,
) -> Result<Vec<Point>, MechanicsError> {
    let Some(container) = container else {
        return Ok(packed_around(around, spaced, count));
    };
    let (corners, (_, _, inward)) = world.containers[container].placed(&world.bodies);
    let taken: Vec<(Point, f64)> = world
        .granular
        .grains
        .iter()
        .map(|grain| (grain.position, grain.radius))
        .collect();
    let group = world.bodies[world.containers[container].body].group;
    let hulls: Vec<Vec<Point>> = world
        .bodies
        .iter()
        .filter(|body| body.group != group)
        .flat_map(|body| {
            body.hulls.iter().map(|hull| {
                hull.iter()
                    .map(|corner| body.placing.apply(*corner))
                    .collect()
            })
        })
        .collect();
    packed_in(
        &corners,
        world.containers[container].opening,
        inward,
        spaced,
        count,
        &taken,
        &hulls,
    )
    .ok_or(MechanicsError::Overfull(count))
}

impl Compositor<'_> {
    /// Whether instance `index` is a mass of grains.
    pub(super) fn mass(&self, index: usize) -> bool {
        self.instances[index].spec.grains.is_some()
    }

    /// Records the grains of an `add-grains` step.
    pub(super) fn add_grains(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        let fail = |message: String| BuildError::Animation {
            scene: self.scene.clone(),
            step: index,
            animation: ADD_GRAINS.to_owned(),
            message,
        };
        let [name] = step.targets.as_slice() else {
            return Err(BuildError::TargetCount {
                scene: self.scene.clone(),
                animation: ADD_GRAINS.to_owned(),
                got: step.targets.len(),
                expected: "1".to_owned(),
            });
        };
        let mass = self.find_instance(index, name)?;
        if !self.mass(mass) {
            return Err(fail(format!("`{name}` states no grains")));
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number within the range of u32"
        )]
        let count = match step.params.get("count") {
            Some(ParamValue::Number(count))
                if count.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(count) =>
            {
                *count as u32
            }
            _ => {
                return Err(fail(
                    "`count` needs a whole number of grains, at least 1".to_owned(),
                ));
            }
        };
        let at = match step.params.get("at") {
            Some(ParamValue::Pair([x, y])) if x.is_finite() && y.is_finite() => Point::new(*x, *y),
            _ => {
                return Err(fail(
                    "`at` needs the point of the scene the grains appear around".to_owned(),
                ));
            }
        };
        if step.start >= self.duration {
            return Err(fail("it starts outside the scene".to_owned()));
        }
        self.model.masses.additions.push(Addition {
            mass,
            time: step.start,
            count,
            at,
        });
        Ok(())
    }

    /// Fails when a step moves, turns or scales a mass of `masses`, or when one rides another
    /// instance it does not lie inside.
    pub(super) fn check_masses(&self, masses: &[usize]) -> Result<(), BuildError> {
        for &mass in masses {
            let placed = &self.instances[mass];
            if placed.mount.as_ref().is_some_and(|mount| !mount.contained) {
                return Err(self.mechanics_error(mass, MechanicsError::Mounted));
            }
            let pose = &placed.spec.pose;
            if [
                pose.translate_x,
                pose.translate_y,
                pose.rotate,
                pose.skew_x,
                pose.scale_x - 1.0,
                pose.scale_y - 1.0,
            ]
            .iter()
            .any(|value| value.abs() > 1e-9)
            {
                return Err(self.mechanics_error(mass, MechanicsError::MovedGrains));
            }
        }
        for (slot, channel) in &self.channels {
            if let Slot::Root(index) | Slot::Part(index, _) = slot
                && masses.contains(index)
                && channel.step.is_some()
                && transforms(channel.prop)
            {
                return Err(self.mechanics_error(*index, MechanicsError::MovedGrains));
            }
        }
        Ok(())
    }

    /// Fails when a fracture of `sources` grinds into an id that no mass of `masses` holds.
    pub(super) fn check_grinding(
        &self,
        sources: &[usize],
        masses: &[usize],
    ) -> Result<(), BuildError> {
        let stated = sources
            .iter()
            .filter_map(|&source| Some((source, self.instances[source].spec.mechanics.as_ref()?)));
        for (source, mechanics) in stated {
            let named = mechanics
                .fracture
                .iter()
                .chain(
                    mechanics
                        .parts
                        .values()
                        .filter_map(|part| part.fracture.as_ref()),
                )
                .filter_map(|fracture| fracture.grains.as_ref());
            for name in named {
                if !masses
                    .iter()
                    .any(|&mass| self.instances[mass].spec.id == *name)
                {
                    return Err(
                        self.mechanics_error(source, MechanicsError::UnknownMass(name.clone()))
                    );
                }
            }
        }
        Ok(())
    }

    /// Places, velocities and seconds of coming in of the grains the `add-grains` steps add to
    /// mass `mass`, whose grains are `radius` in the scene.
    fn added(&self, mass: usize, radius: f64) -> impl Iterator<Item = (Point, Point, f64)> + '_ {
        let spaced = radius * (1.0 + SIZE_SPREAD);
        self.model
            .masses
            .additions
            .iter()
            .filter(move |addition| addition.mass == mass)
            .flat_map(move |addition| {
                packed_around(addition.at, spaced, addition.count)
                    .into_iter()
                    .map(move |position| (position, Point::default(), addition.time))
            })
    }

    /// Puts the grains of each mass of `masses` into `world`, in the insides `containers` lists in
    /// the order of its containers, carried by the bodies of `rigs`.
    pub(super) fn seed_grains(
        &self,
        world: &mut World,
        containers: &[(usize, Mount)],
        rigs: &BTreeMap<usize, Rig>,
        masses: &[usize],
    ) -> Result<Vec<Seeded>, BuildError> {
        let mut seeded = Vec::with_capacity(masses.len());
        let mut resting = Vec::new();
        for &mass in masses {
            let placed = &self.instances[mass];
            let error = |error| self.mechanics_error(mass, error);
            let count = placed.spec.grains.expect("a mass states grains").count;
            let mechanics = placed.spec.mechanics.clone().unwrap_or_default();
            checked(&mechanics).map_err(error)?;
            let held = holder_of(placed.mount.as_ref(), containers, world).map_err(error)?;
            let placement = placed.placement.affine();
            let frame = held.map_or(Affine::default(), |(_, owner, body)| {
                carried(
                    world.bodies[body].drawn,
                    world.bodies[body].placing,
                    rigs[&owner].drawing,
                )
            });
            let to_scene = frame.then(&placement);
            let (centre, area) = grain_shape(&placed.asset.render())
                .ok_or_else(|| error(MechanicsError::Grainless))?;
            let radius = (area / PI).sqrt();
            let scale = transform_scale(to_scene);
            let scene_radius = radius * scale;
            if !(scene_radius.is_finite() && scene_radius > 0.0) {
                return Err(error(MechanicsError::OutOfRange("scale")));
            }
            let (positions, velocities, mut start) = if let Some(heap) = &placed.spec.heap {
                let carrier = held.map(|(_, _, body)| &world.bodies[body]);
                let (positions, velocities) =
                    stated_places(heap, count, &to_scene, carrier).map_err(error)?;
                (positions, velocities, heap.clone())
            } else {
                let sites = packed_sites(
                    world,
                    held.map(|(container, ..)| container),
                    to_scene.apply(placed.asset.info().origin),
                    scene_radius * (1.0 + SIZE_SPREAD),
                    count,
                )
                .map_err(error)?;
                let start = packed_heap(&sites, &to_scene);
                let still = vec![Point::default(); sites.len()];
                (sites, still, start)
            };
            let mut entries: Vec<(Point, Point, f64)> = positions
                .into_iter()
                .zip(velocities)
                .map(|(position, velocity)| (position, velocity, 0.0))
                .collect();
            let stated = entries.len();
            entries.extend(self.added(mass, scene_radius));
            let mut sizes: Vec<f64> = start.grains.iter().map(|grain| grain.size).collect();
            sizes.extend((sizes.len()..entries.len()).map(size_of));
            add_starting(&mut start, &entries[stated..], &sizes[stated..], &to_scene);
            let first = world.granular.grains.len();
            push_grains(
                world,
                mass,
                &mechanics,
                scene_radius,
                entries.into_iter().zip(&sizes),
            );
            if let Some(heap) = &placed.spec.heap {
                resting.extend(
                    heap.grains
                        .iter()
                        .enumerate()
                        .filter(|(_, grain)| grain.resting)
                        .map(|(order, _)| first + order),
                );
            }
            let powder = held
                .filter(|_| scene_radius < POWDER_RADIUS)
                .map(|(container, ..)| {
                    columns_across(&world.containers[container].corners, scene_radius)
                });
            seeded.push(Seeded {
                mass,
                grains: (first..world.granular.grains.len()).collect(),
                mechanics,
                holder: held.map(|(_, owner, body)| (owner, body)),
                container: held.map(|(container, ..)| container),
                powder,
                placement,
                centre,
                radius,
                scale,
                sizes,
                start,
            });
        }
        world.contain_grains();
        for index in resting {
            let carrier = world.granular.grains[index]
                .contained
                .map(|container| world.bodies[world.containers[container].body].placing);
            world.granular.grains[index].lay_asleep(carrier);
        }
        Ok(seeded)
    }

    /// Writes how the grains of each mass of `seeded` move through `snapshots` of the bodies and
    /// `grains` of the places and containers of the grains of `world` at the same instants, the
    /// outline of each powder, the heaps each starts and ends with, and a warning for each whose
    /// grains still move when the scene ends.
    pub(super) fn write_grains(
        &mut self,
        world: &World,
        rigs: &BTreeMap<usize, Rig>,
        seeded: Vec<Seeded>,
        snapshots: &[(f64, Vec<Placing>)],
        grains: &[Vec<(Point, Option<usize>)>],
    ) {
        let duration = self.duration;
        for mass in seeded {
            let frame = |placings: &[Placing]| {
                mass.holder
                    .map_or(Affine::default(), |(owner, body)| {
                        carried(
                            world.bodies[body].drawn,
                            placings[body],
                            rigs[&owner].drawing,
                        )
                    })
                    .then(&mass.placement)
                    .inverse()
                    .unwrap_or_default()
            };
            let backs: Vec<Affine> = snapshots
                .iter()
                .map(|(_, placings)| frame(placings))
                .collect();
            let tolerance = KEY_SHARE * mass.radius;
            let mut channels = Vec::new();
            let mut ends = Vec::with_capacity(mass.grains.len());
            let mut settling = false;
            for (order, &grain_index) in mass.grains.iter().enumerate() {
                let grain = &world.granular.grains[grain_index];
                let course: Vec<(f64, Point)> = snapshots
                    .iter()
                    .zip(&backs)
                    .zip(grains)
                    .map(|(((time, _), back), places)| (*time, back.apply(places[grain_index].0)))
                    .collect();
                let alone: Vec<bool> = snapshots
                    .iter()
                    .zip(grains)
                    .map(|((time, _), places)| {
                        grain.present(*time) && !mass.powdered(world, grain_index, *time, places)
                    })
                    .collect();
                let path = &course[course
                    .iter()
                    .position(|(time, _)| *time >= grain.from - 1e-9)
                    .unwrap_or(course.len())..];
                let size = mass.sizes[order];
                if alone.contains(&true) {
                    let own = grain_channels(
                        &course,
                        &alone,
                        mass.powder.is_some(),
                        (grain.from, grain.taken),
                        mass.centre,
                        tolerance,
                    );
                    channels.push((order, size, own));
                }
                if grain.taken.is_some() {
                    continue;
                }
                if let [.., (before, earlier), (after, later)] = path
                    && after > before
                    && !grain.sleeping()
                    && earlier.distance(*later) / (after - before) * mass.scale > AT_REST
                {
                    settling = true;
                }
                ends.push(mass.end_of(
                    world,
                    (order, grain_index),
                    backs.last().copied().unwrap_or_default(),
                ));
            }
            let powder = mass.powder_of(world, snapshots, &backs, grains);
            self.model.masses.drawn.insert(
                mass.mass,
                Scatter {
                    centre: mass.centre,
                    grains: channels,
                    powder,
                },
            );
            self.model
                .masses
                .heaps
                .insert(mass.mass, (Some(mass.start), Some(Heap { grains: ends })));
            if settling {
                let location = self.location(
                    Some(&self.instances[mass.mass].spec.id),
                    Some((duration, duration)),
                );
                self.diagnose(
                    DiagnosticCode::Settling,
                    Severity::Warning,
                    "its grains still move when the scene ends".to_owned(),
                    location,
                );
            }
        }
    }

    /// `drawing` of mass `index`, drawn as `key`, turned into its powder and one element for each
    /// of its grains drawn alone using it, with their tracks added to `tracks`, or left as it is
    /// when `index` is no mass.
    pub(super) fn scatter(
        &mut self,
        index: usize,
        key: &str,
        drawing: Element,
        tracks: &mut BTreeMap<String, Track>,
    ) -> Element {
        let Some(scatter) = self.model.masses.drawn.remove(&index) else {
            return drawing;
        };
        let mut group = Element::new("g");
        if let Some(powder) = scatter.powder {
            let id = powder_id(key);
            let mut surface = painted_like(&drawing, id.clone());
            for (name, value) in &drawing.attrs {
                if !GEOMETRY.contains(&name.as_str()) && surface.get(name).is_none() {
                    surface.set(name.as_str(), value.as_str());
                }
            }
            let first = &powder.outlines[0];
            surface.set("d", path_data(&[closed(first)], &first.corners));
            surface.set("stroke", "none");
            let clip = clip_id(&id);
            let clip_path = self
                .inside_clip(powder.container, &clip, powder.placement)
                .expect("a powder lies in a container with an inside, placed at a scale");
            group.push(
                Element::new("g")
                    .with("clip-path", format!("url(#{clip})"))
                    .child(clip_path)
                    .child(surface),
            );
            let mut track = Track::new(Point::default());
            track.contours = powder.outlines.first().map(closed).into_iter().collect();
            track.outlines = powder.outlines;
            tracks.insert(id, track);
        }
        if scatter.grains.is_empty() {
            return group;
        }
        group.push(
            Element::new("defs").child(Element::new("g").with("id", grain_id(key)).child(drawing)),
        );
        let centre = scatter.centre;
        let (x, y, back_x, back_y) = (
            fmt_num(centre.x),
            fmt_num(centre.y),
            fmt_num(-centre.x),
            fmt_num(-centre.y),
        );
        for (order, size, channels) in scatter.grains {
            let id = grain_element_id(key, order);
            let drawn = Element::new("use")
                .with("href", format!("#{}", grain_id(key)))
                .with(
                    "transform",
                    format!(
                        "translate({x} {y}) scale({}) translate({back_x} {back_y})",
                        fmt_num(size)
                    ),
                );
            group.children.push(Node::Element(
                Element::new("g").with("id", id.clone()).child(drawn),
            ));
            let mut track = Track::new(Point::default());
            track.channels = channels;
            tracks.insert(id, track);
        }
        group
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inside_too_narrow_for_two_grains_stacks_them_a_diameter_apart() {
        let corners = [
            Point::new(0.0, 0.0),
            Point::new(2.5, 0.0),
            Point::new(2.5, 20.0),
            Point::new(0.0, 20.0),
        ];
        let sites = packed_in(&corners, 0, Point::new(0.0, 1.0), 1.0, 9, &[], &[])
            .expect("Nine grains fit a column 20 high.");
        for (lower, upper) in sites.iter().zip(&sites[1..]) {
            assert!(
                (lower.distance(*upper) - 2.0).abs() < 1e-9,
                "{lower:?} and {upper:?}"
            );
        }
    }

    #[test]
    fn a_single_grain_lies_on_the_point_it_is_packed_around() {
        assert_eq!(
            packed_around(Point::new(3.0, 4.0), 1.0, 1),
            [Point::new(3.0, 4.0)]
        );
    }

    #[test]
    fn a_powder_surface_reaches_within_a_radius_of_a_grain_perched_on_it() {
        let inside = [
            Point::new(0.0, 0.0),
            Point::new(24.0, 0.0),
            Point::new(24.0, 20.0),
            Point::new(0.0, 20.0),
        ];
        let mut grains: Vec<(Point, f64)> = (0..6)
            .map(|index| (Point::new(2.0 + 4.0 * f64::from(index), 19.0), 1.0))
            .collect();
        grains.push((Point::new(10.0, 17.0), 1.0));
        let area = 7.0 * PI / PACKING;
        let outline = powder_outline(&inside, &grains, area, 12);
        let surface = outline[1..=12]
            .iter()
            .map(|corner| corner.y)
            .fold(f64::INFINITY, f64::min);
        assert!(surface <= 17.0 + 1e-9, "the surface lies at {surface}");
    }
}
