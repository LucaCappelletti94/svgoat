//! Masses of grains, each an instance whose asset draws one grain, stepped in the model of bodies
//! and drawn as one element for each grain following it.

use core::f64::consts::PI;
use core::ops::{Range, RangeInclusive};
use std::collections::BTreeMap;

use super::bodies::{AT_REST, transforms};
use super::{
    Compositor, GEOMETRY, Mount, Slot, StepSpec, clip_id, closed, painted_like, state_id, thinned,
    thinned_by, toggle_channel,
};
use crate::asset::drawn_shapes;
use crate::diagnostic::{BuildError, DiagnosticCode, MechanicsError, Severity};
use crate::geom::{Affine, Point, convex_hull, nearest_on};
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

/// Share of the sum of their radii two grains of a powder may lie apart and still touch, and of
/// its radius a grain may lie from the inside of its container and still rest on it.
const TOUCHING_SHARE: f64 = 0.25;

/// Least share of the distance from a grain to the inside of its container by which the point it
/// touches lies below it for the inside to bear it.
const BEARING_SLOPE: f64 = 0.1;

/// Fewest grains of a powder touching one another, none borne by the inside of their container
/// or lying over other grains it bears, that are drawn as powder in flight rather than each
/// alone.
const CLUMP_GRAINS: usize = 6;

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

/// The grains a mass holds in its container, drawn as a band lying on its inside and a band
/// flying over that one or clear of the inside.
struct Powder {
    /// Instance whose inside clips it.
    container: usize,
    /// Map from the asset units of the mass to its parent's.
    placement: Affine,
    /// The outline of its lying band in the asset units of the mass through the scene.
    lying: Vec<Outline>,
    /// That of its flying band, absent when none of its grains fly.
    flying: Option<Vec<Outline>>,
}

/// How a grain of a powder is drawn at an instant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Held {
    /// Alone, out of the powder.
    Alone,
    /// In the band of the powder lying on the inside of its container.
    Lying,
    /// In the band of the powder flying over the lying band or clear of that inside.
    Flying,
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
    // The grain order supplies the low 64 bits of the hash seed.
    let mixed = fracture::splitmix64(&mut (order as u64));
    let share = (mixed >> 11) as f64 / (1_u64 << 53) as f64;
    1.0 + SIZE_SPREAD * (2.0 * share - 1.0)
}

/// Element id of the drawing of one grain of mass `key`, which each of its grains uses.
fn grain_id(key: &str) -> String {
    format!("{key}--grain")
}

/// Element id of grain `index` of mass `key`.
pub(super) fn grain_element_id(key: &str, index: usize) -> String {
    format!("{key}--grain-{index}")
}

/// Centre and area of the convex hull of what `drawing` paints while it shows `state`, in its
/// units.
fn grain_shape(drawing: &Element, state: &str) -> Option<(Point, f64)> {
    let mut points: Vec<Point> = drawn_shapes(drawing)
        .iter()
        .filter(|shape| shape.shows_in(state))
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
        left = libm::fminimum_num(left, corner.x);
        right = libm::fmaximum_num(right, corner.x);
        top = libm::fminimum_num(top, corner.y);
        bottom = libm::fmaximum_num(bottom, corner.y);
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
    let across = libm::fmaximum_num(f64::from(count).sqrt().ceil(), 1.0);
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
        .fold(0.0, libm::fmaximum_num);
    ((reach / (2.0 * COLUMN_GRAINS * radius)).ceil() as usize)
        .clamp(*COLUMNS.start(), *COLUMNS.end())
}

/// Leftmost and rightmost point of the polygon `inside` across, the width of each of `columns`
/// columns spanning it and the middle of each.
#[expect(
    clippy::cast_precision_loss,
    reason = "column counts lie within the range of columns"
)]
fn columns_of(inside: &[Point], columns: usize) -> ((f64, f64), f64, Vec<f64>) {
    let (left, right) = inside.iter().fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(left, right), corner| {
            (
                libm::fminimum_num(left, corner.x),
                libm::fmaximum_num(right, corner.x),
            )
        },
    );
    let width = (right - left) / columns as f64;
    let middles = (0..columns)
        .map(|column| left + (column as f64 + 0.5) * width)
        .collect();
    ((left, right), width, middles)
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
                    span = (libm::fminimum_num(span.0, y), libm::fmaximum_num(span.1, y));
                }
            }
            span
        })
        .collect()
}

/// Columns of `width` about `middles` a disc of `radius` about `centre` reaches, each with half
/// the height of the disc across its middle.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "column counts and indices lie within the range of columns"
)]
fn chords(
    centre: Point,
    radius: f64,
    middles: &[f64],
    width: f64,
) -> impl Iterator<Item = (usize, f64)> {
    debug_assert!(centre.x.is_finite(), "a grain lies at {centre:?}");
    let left = middles[0] - width / 2.0;
    let reach = libm::fmaximum_num(radius, width / 2.0);
    let first = libm::fmaximum_num(((centre.x - reach - left) / width - 0.5).ceil(), 0.0);
    let last = libm::fminimum_num(
        ((centre.x + reach - left) / width - 0.5).floor(),
        middles.len() as f64 - 1.0,
    );
    (first as usize..=last as usize).map(move |column| {
        let across = middles[column] - centre.x;
        (
            column,
            libm::fmaximum_num(radius * radius - across * across, 0.0).sqrt(),
        )
    })
}

/// Top, or bottom when `bottom`, of the discs `grains` across each column of `width` about
/// `middles`, with the disc reaching it, absent across a column no disc reaches.
fn reaches(
    grains: &[(Point, f64)],
    middles: &[f64],
    width: f64,
    bottom: bool,
) -> Vec<Option<(f64, usize)>> {
    let mut edges: Vec<Option<(f64, usize)>> = vec![None; middles.len()];
    for (disc, &(centre, radius)) in grains.iter().enumerate() {
        for (column, half) in chords(centre, radius, middles, width) {
            let edge = if bottom {
                centre.y + half
            } else {
                centre.y - half
            };
            if edges[column].is_none_or(|(kept, _)| (edge > kept) == bottom) {
                edges[column] = Some((edge, disc));
            }
        }
    }
    edges
}

/// Each of `edges` averaged with its neighbours, absent where it is.
fn smoothed(edges: &[Option<(f64, usize)>]) -> Vec<Option<f64>> {
    (0..edges.len())
        .map(|column| {
            edges[column]?;
            let (sum, count) = edges[column.saturating_sub(1)..(column + 2).min(edges.len())]
                .iter()
                .flatten()
                .fold((0.0, 0.0), |(sum, count), (edge, _)| {
                    (sum + edge, count + 1.0)
                });
            Some(sum / count)
        })
        .collect()
}

/// Bottom of a band of powder across each column of `spans` of the polygon `inside`, whose side
/// `opening` things enter through: that of the inside where it bears the lowest of the discs
/// `grains` across the column, which `lowest` gives, the bottom of the discs averaged with its
/// neighbours' elsewhere, that of the nearest column they reach across one they miss, within the
/// span of the column, and the bottom of the inside across every column when they reach none.
fn floors(
    (inside, opening): (&[Point], usize),
    grains: &[(Point, f64)],
    lowest: &[Option<(f64, usize)>],
    spans: &[(f64, f64)],
) -> Vec<f64> {
    let reached: Vec<(usize, f64)> = lowest
        .iter()
        .zip(smoothed(lowest))
        .zip(spans)
        .enumerate()
        .filter_map(|(column, ((lowest, bottom), &(_, low)))| {
            let (_, disc) = (*lowest)?;
            let (centre, radius) = grains[disc];
            let floor = if borne(inside, opening, centre, radius) {
                low
            } else {
                bottom?
            };
            Some((column, floor))
        })
        .collect();
    spans
        .iter()
        .enumerate()
        .map(|(column, &(high, low))| {
            reached
                .iter()
                .min_by_key(|(other, _)| other.abs_diff(column))
                .map_or(low, |&(_, floor)| floor.clamp(high, low))
        })
        .collect()
}

/// Corners of the outline of a band of powder covering `area` of the polygon `inside`, whose
/// side `opening` things enter through, as the surface the discs `grains` give it, each column's
/// height averaged with its neighbours' and the whole lowered or raised as one, the column of the
/// highest grain kept within its radius of its top, across `columns` columns spanning the inside,
/// each held at its middle and the outer two out to the edges, then back along the bottom
/// [`floors`] gives it, gravity pointing down the scene.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the column of the highest grain is clamped to the range of columns"
)]
fn powder_outline(
    (inside, opening): (&[Point], usize),
    grains: &[(Point, f64)],
    area: f64,
    columns: usize,
) -> Vec<Point> {
    let ((left, right), width, middles) = columns_of(inside, columns);
    let spans = column_spans(inside, &middles);
    let tops: Vec<f64> = smoothed(&reaches(grains, &middles, width, false))
        .into_iter()
        .map(|top| top.unwrap_or(f64::INFINITY))
        .collect();
    let bottom_reaches = reaches(grains, &middles, width, true);
    let floors = floors((inside, opening), grains, &bottom_reaches, &spans);
    let peak = grains
        .iter()
        .min_by(|(one, first), (other, second)| (one.y - first).total_cmp(&(other.y - second)))
        .map(|&(centre, _)| {
            debug_assert!(centre.x.is_finite(), "a grain lies at {centre:?}");
            let column = (libm::fmaximum_num(((centre.x - left) / width).floor(), 0.0) as usize)
                .min(columns - 1);
            (column, centre.y)
        });
    let surface = |shift: f64| {
        tops.iter().zip(spans.iter().zip(&floors)).enumerate().map(
            move |(column, (top, (&(high, _), &floor)))| match peak {
                _ if !top.is_finite() => floor,
                Some((peaked, centre)) if peaked == column => {
                    libm::fminimum_num(top + shift, centre).clamp(high, floor)
                }
                _ => (top + shift).clamp(high, floor),
            },
        )
    };
    let covered = |shift: f64| -> f64 {
        let mut depths = surface(shift).zip(&floors).map(|(y, floor)| floor - y);
        let first = depths.next().unwrap_or_default();
        let (between, last) = depths.fold((0.0, first), |(sum, previous), depth| {
            (sum + f64::midpoint(previous, depth) * width, depth)
        });
        between + (first + last) * width / 2.0
    };
    let (mut raised, mut lowered) = tops
        .iter()
        .zip(spans.iter().zip(&floors))
        .filter(|(top, _)| top.is_finite())
        .fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(raised, lowered), (top, (&(high, _), floor))| {
                (
                    libm::fminimum_num(raised, high - top),
                    libm::fmaximum_num(lowered, floor - top),
                )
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
    let mut corners = Vec::with_capacity(2 * surface_corners.len() + 4);
    corners.push(Point::new(left, surface_corners[0].y));
    corners.extend_from_slice(&surface_corners);
    corners.push(Point::new(
        right,
        surface_corners[surface_corners.len() - 1].y,
    ));
    corners.push(Point::new(right, floors[floors.len() - 1]));
    corners.extend(
        middles
            .iter()
            .zip(&floors)
            .rev()
            .map(|(&x, &floor)| Point::new(x, floor)),
    );
    corners.push(Point::new(left, floors[0]));
    corners
}

/// Whether the polygon `inside`, but its side `opening`, bears from below a disc of `radius`
/// about `centre`, gravity pointing down the scene.
fn borne(inside: &[Point], opening: usize, centre: Point, radius: f64) -> bool {
    (0..inside.len())
        .filter(|side| *side != opening)
        .any(|side| {
            let wall = nearest_on(centre, inside[side], inside[(side + 1) % inside.len()]);
            let distance = centre.distance(wall);
            distance <= radius * (1.0 + TOUCHING_SHARE)
                && wall.y - centre.y >= BEARING_SLOPE * distance
        })
}

/// How each of the discs `grains` in the polygon `inside`, whose side `opening` things enter
/// through, is drawn across `columns` columns spanning it, gravity pointing down the scene.
/// Discs touching one another form a clump, which lies in the powder when the inside bears one
/// of its discs and, across every column it shares with another clump the inside bears, it does
/// not lie wholly above that one. Otherwise it flies in the powder when it holds at least
/// [`CLUMP_GRAINS`] discs, and is drawn disc by disc when it holds fewer.
fn held(inside: &[Point], opening: usize, grains: &[(Point, f64)], columns: usize) -> Vec<Held> {
    let root = |parents: &mut Vec<usize>, mut index: usize| {
        while parents[index] != index {
            parents[index] = parents[parents[index]];
            index = parents[index];
        }
        index
    };
    let mut parents: Vec<usize> = (0..grains.len()).collect();
    let mut across: Vec<usize> = (0..grains.len()).collect();
    across.sort_by(|one, other| grains[*one].0.x.total_cmp(&grains[*other].0.x));
    let widest = grains
        .iter()
        .map(|(_, radius)| *radius)
        .fold(0.0, libm::fmaximum_num);
    for (place, &one) in across.iter().enumerate() {
        let (centre, radius) = grains[one];
        for &other in &across[place + 1..] {
            let (next, other_radius) = grains[other];
            if next.x - centre.x > (radius + widest) * (1.0 + TOUCHING_SHARE) {
                break;
            }
            if centre.distance(next) <= (radius + other_radius) * (1.0 + TOUCHING_SHARE) {
                let (first, second) = (root(&mut parents, one), root(&mut parents, other));
                parents[first] = second;
            }
        }
    }
    let mut clumps = vec![(0_usize, false); grains.len()];
    for (index, &(centre, radius)) in grains.iter().enumerate() {
        let clump = &mut clumps[root(&mut parents, index)];
        clump.0 += 1;
        clump.1 |= borne(inside, opening, centre, radius);
    }
    let (_, width, middles) = columns_of(inside, columns);
    let mut reached: Vec<Vec<(usize, f64, f64)>> = vec![Vec::new(); columns];
    for (index, &(centre, radius)) in grains.iter().enumerate() {
        let clump = root(&mut parents, index);
        if !clumps[clump].1 {
            continue;
        }
        for (column, half) in chords(centre, radius, &middles, width) {
            let (top, bottom) = (centre.y - half, centre.y + half);
            match reached[column]
                .iter_mut()
                .find(|(other, ..)| *other == clump)
            {
                Some((_, high, low)) => {
                    *high = libm::fminimum_num(*high, top);
                    *low = libm::fmaximum_num(*low, bottom);
                }
                None => reached[column].push((clump, top, bottom)),
            }
        }
    }
    for column in &reached {
        for &(clump, _, low) in column {
            if column.iter().any(|&(_, high, _)| low < high) {
                clumps[clump].1 = false;
            }
        }
    }
    (0..grains.len())
        .map(|index| match clumps[root(&mut parents, index)] {
            (_, true) => Held::Lying,
            (count, false) if count >= CLUMP_GRAINS => Held::Flying,
            _ => Held::Alone,
        })
        .collect()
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
    crate::mechanics::rig::checked(mechanics.density_of(None), "density", |value| value > 0.0)?;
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
        let mut grain = Grain::new(position, grain_radius, mechanics.density_of(None) * area);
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
        let ground = &world.bodies[body];
        let others: Vec<Vec<Point>> = world
            .bodies
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != body)
            .flat_map(|(_, other)| other.placed_hulls())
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
            &ground.placing.outlines(&ground.fills),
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

    /// The inside of its container placed as `placings` place the bodies of `world`.
    fn inside(&self, world: &World, placings: &[Placing]) -> Option<(Vec<Point>, usize)> {
        let container = &world.containers[self.container?];
        let inside = container
            .corners
            .iter()
            .map(|corner| placings[container.body].apply(*corner))
            .collect();
        Some((inside, container.opening))
    }

    /// How each of its grains is drawn at each of `snapshots` of the bodies of `world`, the
    /// grains of the world then at `grains`, a grain out of the inside of its container alone,
    /// and none when this mass is drawn as no powder.
    fn holds(
        &self,
        world: &World,
        snapshots: &[(f64, Vec<Placing>)],
        grains: &[Vec<(Point, Option<usize>)>],
    ) -> Vec<Vec<Held>> {
        let Some(columns) = self.powder else {
            return Vec::new();
        };
        snapshots
            .iter()
            .zip(grains)
            .filter_map(|((time, placings), places)| {
                let (inside, opening) = self.inside(world, placings)?;
                let contained: Vec<usize> = (0..self.grains.len())
                    .filter(|&order| {
                        let index = self.grains[order];
                        world.granular.grains[index].present(*time)
                            && places[index].1 == self.container
                    })
                    .collect();
                let discs: Vec<(Point, f64)> = contained
                    .iter()
                    .map(|&order| {
                        let index = self.grains[order];
                        (places[index].0, world.granular.grains[index].radius)
                    })
                    .collect();
                let mut holds = vec![Held::Alone; self.grains.len()];
                for (order, hold) in contained
                    .into_iter()
                    .zip(held(&inside, opening, &discs, columns))
                {
                    holds[order] = hold;
                }
                Some(holds)
            })
            .collect()
    }

    /// The powder of this mass, when it is drawn as one, through `snapshots` of the bodies of
    /// `world`, the maps `backs` from the scene to its asset units, `grains` of the places and
    /// containers of the grains of the world and `holds` of how each of its grains is drawn at
    /// the same instants.
    fn powder_of(
        &self,
        world: &World,
        snapshots: &[(f64, Vec<Placing>)],
        backs: &[Affine],
        grains: &[Vec<(Point, Option<usize>)>],
        holds: &[Vec<Held>],
    ) -> Option<Powder> {
        let (columns, (owner, _)) = (self.powder?, self.holder?);
        let mut bands: [Vec<Outline>; 2] = Default::default();
        for ((((time, placings), back), places), holds) in
            snapshots.iter().zip(backs).zip(grains).zip(holds)
        {
            let (inside, opening) = self.inside(world, placings)?;
            for (band, outlines) in [Held::Lying, Held::Flying].into_iter().zip(&mut bands) {
                let discs: Vec<(Point, f64)> = self
                    .grains
                    .iter()
                    .zip(holds)
                    .filter(|(_, hold)| **hold == band)
                    .map(|(&index, _)| (places[index].0, world.granular.grains[index].radius))
                    .collect();
                let area = discs
                    .iter()
                    .map(|(_, radius)| PI * radius * radius)
                    .sum::<f64>()
                    / PACKING;
                outlines.push(Outline {
                    time: *time,
                    corners: powder_outline((&inside, opening), &discs, area, columns)
                        .into_iter()
                        .map(|corner| back.apply(corner))
                        .collect(),
                });
            }
        }
        let flown = holds.iter().flatten().any(|hold| *hold == Held::Flying);
        let [lying, flying] = bands.map(|outlines| thinned(outlines, SURFACE_SHARE * self.radius));
        Some(Powder {
            container: owner,
            placement: self.placement,
            lying,
            flying: flown.then_some(flying),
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
            let length = libm::hypot(across, down);
            (length > 1e-12).then(|| {
                turning.signum() * ((point.x - start.x) * down - (point.y - start.y) * across)
                    / length
            })
        })
        .fold(f64::NEG_INFINITY, libm::fmaximum_num)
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
            libm::fmaximum_num(wide, (corner.x - centre.x).abs()),
            libm::fmaximum_num(high, (corner.y - centre.y).abs()),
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
                        .fold(f64::INFINITY, libm::fminimum_num);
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
        .flat_map(Body::placed_hulls)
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
        let fail = |message| self.step_error(index, ADD_GRAINS, message);
        let mass = self.sole_target(index, step)?;
        let name = &self.instances[mass].spec.id;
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
            if placed.spec.pose.is_transformed() {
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
            let (centre, area) = grain_shape(&placed.asset.render(), self.shown_state(mass, 0.0))
                .ok_or_else(|| error(MechanicsError::Grainless))?;
            let radius = (area / PI).sqrt();
            let scale = to_scene.stretch();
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
            let holds = mass.holds(world, snapshots, grains);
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
                    .enumerate()
                    .map(|(instant, (time, _))| {
                        grain.present(*time)
                            && holds
                                .get(instant)
                                .is_none_or(|held| held[order] == Held::Alone)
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
            let powder = mass.powder_of(world, snapshots, &backs, grains, &holds);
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
    /// of its grains drawn alone using it with the shines its drawing marks, with their tracks
    /// added to `tracks`, or left as it is when `index` is no mass.
    ///
    /// # Errors
    /// [`BuildError::Paint`] when a mark paints a colour outside the theme.
    pub(super) fn scatter(
        &mut self,
        index: usize,
        key: &str,
        drawing: Element,
        tracks: &mut BTreeMap<String, Track>,
    ) -> Result<Element, BuildError> {
        let Some(scatter) = self.model.masses.drawn.remove(&index) else {
            return Ok(drawing);
        };
        let mut group = Element::new("g");
        if let Some(powder) = scatter.powder {
            let id = powder_id(key);
            let clip = clip_id(&id);
            let clip_path = self
                .inside_clip(powder.container, &clip, powder.placement)
                .expect("a powder lies in a container with an inside, placed at a scale");
            let mut clipped = Element::new("g")
                .with("clip-path", format!("url(#{clip})"))
                .child(clip_path);
            let flying = powder
                .flying
                .map(|outlines| (format!("{id}-flying"), outlines));
            let shown = self.shown_state(index, 0.0);
            let hidden: Vec<String> = self.instances[index]
                .asset
                .info()
                .states
                .iter()
                .filter(|state| *state != shown)
                .map(|state| state_id(key, state))
                .collect();
            for (id, outlines) in core::iter::once((id, powder.lying)).chain(flying) {
                let mut surface = painted_like(&drawing, id.clone(), &hidden);
                for (name, value) in &drawing.attrs {
                    if !GEOMETRY.contains(&name.as_str()) && surface.get(name).is_none() {
                        surface.set(name.as_str(), value.as_str());
                    }
                }
                let first = &outlines[0];
                surface.set("d", path_data(&[closed(first)], &first.corners));
                surface.set("stroke", "none");
                clipped.push(surface);
                let mut track = Track::new(Point::default());
                track.contours = vec![closed(first)];
                track.outlines = outlines;
                tracks.insert(id, track);
            }
            group.push(clipped);
        }
        if scatter.grains.is_empty() {
            return Ok(group);
        }
        let mut shines = self.grain_shines(index, key, scatter.centre, &scatter.grains, tracks)?;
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
            let mut holder = Element::new("g").with("id", id.clone()).child(drawn);
            if let Some(shine) = shines.remove(&order) {
                holder.push(shine);
            }
            group.children.push(Node::Element(holder));
            let mut track = Track::new(Point::default());
            track.channels = channels;
            tracks.insert(id, track);
        }
        Ok(group)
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
        let outline = powder_outline((&inside, 0), &grains, area, 12);
        let surface = outline[1..=12]
            .iter()
            .map(|corner| corner.y)
            .fold(f64::INFINITY, libm::fminimum_num);
        assert!(surface <= 17.0 + 1e-9, "the surface lies at {surface}");
    }

    /// A box 24 wide and 20 deep entered through its top side.
    const BOX: [Point; 4] = [
        Point::new(0.0, 0.0),
        Point::new(24.0, 0.0),
        Point::new(24.0, 20.0),
        Point::new(0.0, 20.0),
    ];

    /// Seven grains of radius 1, one about `centre` and six around it touching it.
    fn clump(centre: Point) -> Vec<(Point, f64)> {
        core::iter::once((centre, 1.0))
            .chain((0..6).map(|turn| {
                let angle = f64::from(turn) * PI / 3.0;
                (
                    Point::new(
                        centre.x + 2.0 * libm::cos(angle),
                        centre.y + 2.0 * libm::sin(angle),
                    ),
                    1.0,
                )
            }))
            .collect()
    }

    #[test]
    fn a_grain_falling_over_a_heap_is_drawn_alone_and_the_heap_lies() {
        let mut grains: Vec<(Point, f64)> = (0..12)
            .map(|index| (Point::new(1.0 + 2.0 * f64::from(index), 19.0), 1.0))
            .collect();
        grains.push((Point::new(12.0, 5.0), 1.0));
        let holds = held(&BOX, 0, &grains, 12);
        assert_eq!(holds[12], Held::Alone);
        assert!(
            holds[..12].iter().all(|hold| *hold == Held::Lying),
            "{holds:?}"
        );
    }

    #[test]
    fn a_grain_touching_only_a_side_wall_is_drawn_alone() {
        assert_eq!(
            held(&BOX, 0, &[(Point::new(1.0, 10.0), 1.0)], 12),
            [Held::Alone]
        );
    }

    #[test]
    fn a_clump_clear_of_the_floor_flies_where_it_is() {
        let grains = clump(Point::new(12.0, 8.0));
        assert!(
            held(&BOX, 0, &grains, 12)
                .iter()
                .all(|hold| *hold == Held::Flying)
        );
        let area = 7.0 * PI / PACKING;
        let outline = powder_outline((&BOX, 0), &grains, area, 12);
        let (surface, bottom) = outline.split_at(outline.len() / 2);
        let lowest = bottom
            .iter()
            .map(|corner| corner.y)
            .fold(0.0, libm::fmaximum_num);
        let highest = surface
            .iter()
            .map(|corner| corner.y)
            .fold(20.0, libm::fminimum_num);
        assert!(
            lowest < 12.0 && highest > 3.0,
            "the band spans {highest} to {lowest} about grains from 5.3 to 10.7"
        );
    }

    #[test]
    fn a_clump_wedged_between_sloping_walls_is_drawn_where_it_is() {
        let funnel = [
            Point::new(0.0, 0.0),
            Point::new(24.0, 0.0),
            Point::new(12.0, 24.0),
        ];
        let grains: Vec<(Point, f64)> = (0..7)
            .map(|index| (Point::new(5.2 + 13.6 * f64::from(index) / 6.0, 8.0), 1.0))
            .collect();
        assert!(
            held(&funnel, 0, &grains, 12)
                .iter()
                .all(|hold| *hold == Held::Lying)
        );
        let outline = powder_outline((&funnel, 0), &grains, 7.0 * PI / PACKING, 12);
        let lowest = outline
            .iter()
            .map(|corner| corner.y)
            .fold(0.0, libm::fmaximum_num);
        assert!(
            lowest < 14.0,
            "the band reaches {lowest} under grains at 8 in a funnel 24 deep"
        );
    }

    const VESSEL: [Point; 5] = [
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        Point::new(40.0, 10.0),
        Point::new(30.0, 40.0),
        Point::new(0.0, 40.0),
    ];

    /// Grains of radius 1 packed in six rows on the floor of [`VESSEL`], each row clear of its
    /// sloping wall, then [`clump`] about `centre`.
    fn heap_under(centre: Point) -> Vec<(Point, f64)> {
        let mut grains = Vec::new();
        for row in 0..6_u32 {
            let y = 39.0 - f64::from(row) * 3.0_f64.sqrt();
            let mut x = 1.0 + f64::from(row % 2);
            while x <= 40.0 - (y - 10.0) / 3.0 - 1.3 {
                grains.push((Point::new(x, y), 1.0));
                x += 2.0;
            }
        }
        grains.extend(clump(centre));
        grains
    }

    #[test]
    fn a_clump_a_sloping_wall_bears_over_a_heap_is_held_as_one_clear_of_the_wall() {
        let touching = heap_under(Point::new((104.0 - 10.0_f64.sqrt()) / 3.0, 20.0));
        let (heap, wall_clump) = touching.split_at(touching.len() - 7);
        assert!(
            wall_clump
                .iter()
                .any(|&(centre, radius)| borne(&VESSEL, 0, centre, radius)),
            "the wall bears the clump"
        );
        let holds = held(&VESSEL, 0, &touching, 12);
        assert!(
            holds[..heap.len()].iter().all(|hold| *hold == Held::Lying),
            "{holds:?}"
        );
        assert!(
            holds[heap.len()..].iter().all(|hold| *hold == Held::Flying),
            "{holds:?}"
        );
        assert_eq!(
            holds,
            held(&VESSEL, 0, &heap_under(Point::new(29.6, 20.0)), 12)
        );
    }
}
