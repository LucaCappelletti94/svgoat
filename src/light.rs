//! Lights of a scene, and the shine and shade a drawing marks, which the engine turns to face
//! the lights however the body under them turns.

use core::f64::consts::TAU;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::asset::stretch_strokes;
use crate::geom::{Affine, Point, convex_hull};
use crate::time::fmt_num;
use crate::timeline::{Contour, written_path};
use crate::xml::{Element, Node};

/// Where a light comes from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// A light so far away that it comes from the same direction everywhere, the direction
    /// pointing from what it lights towards it, in scene units where `y` grows downwards.
    From([f64; 2]),
    /// A light at a point of the scene.
    At([f64; 2]),
}

impl Source {
    /// The direction in scene units from `centre` towards the light, `None` when the light
    /// stands on `centre` or names no direction.
    #[must_use]
    pub fn towards(self, centre: Point) -> Option<Point> {
        let (x, y) = match self {
            Self::From([x, y]) => (x, y),
            Self::At([x, y]) => (x - centre.x, y - centre.y),
        };
        let length = libm::hypot(x, y);
        (length > 1e-9).then(|| Point::new(x / length, y / length))
    }
}

/// A light a scene states.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "LightData")]
pub struct Light {
    /// Name, `[a-z][a-z0-9-]*`, that `light` steps target.
    pub id: String,
    /// Where it comes from.
    #[serde(flatten)]
    pub source: Source,
    /// How strongly it shines, from 0 to 1, a shine drawn at that opacity.
    #[serde(skip_serializing_if = "is_full")]
    pub strength: f64,
}

/// [`Light`] as a scene file writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LightData {
    id: String,
    from: Option<[f64; 2]>,
    at: Option<[f64; 2]>,
    #[serde(default = "full")]
    strength: f64,
}

impl TryFrom<LightData> for Light {
    type Error = &'static str;

    fn try_from(data: LightData) -> Result<Self, Self::Error> {
        let source = match (data.from, data.at) {
            (Some(towards), None) => Source::From(towards),
            (None, Some(at)) => Source::At(at),
            _ => return Err("a light needs exactly one of `from` and `at`"),
        };
        Ok(Self {
            id: data.id,
            source,
            strength: data.strength,
        })
    }
}

fn full() -> f64 {
    1.0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes skipped fields by reference"
)]
fn is_full(strength: &f64) -> bool {
    (strength - 1.0).abs() < f64::EPSILON
}

impl Light {
    /// A light far away, in direction `towards` from what it lights, at full strength.
    #[must_use]
    pub fn distant(id: impl Into<String>, towards: [f64; 2]) -> Self {
        Self {
            id: id.into(),
            source: Source::From(towards),
            strength: 1.0,
        }
    }

    /// A light at scene point `at`, at full strength.
    #[must_use]
    pub fn at(id: impl Into<String>, at: [f64; 2]) -> Self {
        Self {
            id: id.into(),
            source: Source::At(at),
            strength: 1.0,
        }
    }

    /// Sets how strongly it shines.
    #[must_use]
    pub fn strength(mut self, strength: f64) -> Self {
        self.strength = strength;
        self
    }
}

/// A light of a scene at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LightState {
    /// Where it comes from, a direction as a unit vector.
    #[serde(flatten)]
    pub source: Source,
    /// How strongly it shines.
    pub strength: f64,
}

impl LightState {
    /// Whether `other` comes from the same place or direction and shines as strongly, places
    /// within `tolerance` scene units.
    #[must_use]
    pub fn matches(&self, other: &Self, tolerance: f64) -> bool {
        let source = match (self.source, other.source) {
            (Source::From([x, y]), Source::From([other_x, other_y])) => {
                let turn = libm::atan2(y, x) - libm::atan2(other_y, other_x);
                ((turn + TAU / 2.0).rem_euclid(TAU) - TAU / 2.0).abs() <= 0.5_f64.to_radians()
            }
            (Source::At(at), Source::At(other_at)) => {
                Point::new(at[0], at[1]).distance(Point::new(other_at[0], other_at[1])) <= tolerance
            }
            _ => false,
        };
        source && (self.strength - other.strength).abs() <= 0.02
    }
}

impl core::fmt::Display for LightState {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.source {
            Source::From([x, y]) => write!(formatter, "from ({x:.2}, {y:.2})")?,
            Source::At([x, y]) => write!(formatter, "at ({x:.1}, {y:.1})")?,
        }
        write!(formatter, " strength {:.2}", self.strength)
    }
}

/// Whether a mark is the reflection of the lights on a body or the side they leave dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkKind {
    Shine,
    Shade,
}

/// The shapes of a drawing marked `shine`, `shine-NAME`, `shade` or `shade-NAME`, kept apart
/// from the drawing, which holds an empty group with the mark's id in their place.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mark {
    pub(crate) id: String,
    pub(crate) kind: MarkKind,
    /// Innermost part holding it, whose painted outline is the body it lies on, the drawing
    /// outside parts when absent.
    pub(crate) part: Option<String>,
    /// State group holding it, absent when it shows in every state.
    pub(crate) state: Option<String>,
    /// Map from the units inside the group to asset units.
    pub(crate) to_asset: Affine,
    pub(crate) shapes: Vec<MarkShape>,
    /// How it lies on its body in each state that body paints something in.
    lying: Vec<Lying>,
}

/// How a mark lies on the outline its body paints in one state.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Lying {
    /// The state, absent when the body paints the same in every state.
    state: Option<String>,
    /// Convex outline in asset units of the body.
    pub(crate) hull: Hull,
    /// For each corner of each shape of the mark, how far along the outline it lies from the
    /// stretch the mark faces, and how deep inside the outline.
    slid: Vec<Vec<(f64, f64)>>,
}

/// One shape of a mark.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MarkShape {
    /// A `path` painted as the shape, without geometry.
    pub(crate) paint: Element,
    pub(crate) contours: Vec<Contour>,
    /// Corners in the units inside the mark's group.
    pub(crate) corners: Vec<Point>,
}

impl Lying {
    /// Corners in asset units of each shape of the mark facing the point `along` the outline
    /// `hull` gives.
    pub(crate) fn placed<'mark>(
        &'mark self,
        hull: &'mark Hull,
        along: f64,
    ) -> impl Iterator<Item = Vec<Point>> + 'mark {
        self.slid.iter().map(move |corners| {
            corners
                .iter()
                .map(|&(offset, inset)| {
                    let (point, normal) = hull.at(along + offset);
                    Point::new(point.x - normal.x * inset, point.y - normal.y * inset)
                })
                .collect()
        })
    }
}

impl Mark {
    /// How it lies on its body while the drawing shows `state`, `None` when the body then paints
    /// nothing.
    pub(crate) fn lying(&self, state: &str) -> Option<&Lying> {
        self.lying
            .iter()
            .find(|lying| lying.state.as_deref().is_none_or(|own| own == state))
    }

    /// The mark as taken out of a drawing `ratio` times as large, its strokes included.
    pub(crate) fn sized(&self, ratio: f64) -> Taken {
        let shapes = self.shapes.iter().map(|shape| {
            let mut corners = shape.corners.iter().copied();
            let runs = shape
                .contours
                .iter()
                .map(|contour| {
                    let run = corners.by_ref().take(contour.corners).collect();
                    (run, contour.closed)
                })
                .collect();
            (shape.paint.clone(), runs)
        });
        Taken {
            id: self.id.clone(),
            kind: self.kind,
            part: self.part.clone(),
            state: self.state.clone(),
            to_asset: Affine::scale(ratio, ratio).then(&self.to_asset),
            shapes: shapes.collect(),
        }
    }

    /// The mark painted in asset units in place of those inside its group, where strokes that
    /// state no width take `around`.
    pub(crate) fn lifted(&self, around: f64) -> Self {
        let mut lifted = self.clone();
        let factor = self.to_asset.length_scale();
        for shape in &mut lifted.shapes {
            stretch_strokes(&mut shape.paint, around, factor);
        }
        lifted
    }
}

/// A light a drawing carries at an `anchor-light` or `anchor-light-NAME` marker.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Lamp {
    /// Anchor name, `light` or `light-NAME`.
    pub(crate) name: String,
    pub(crate) at: Point,
    /// Innermost part carrying it.
    pub(crate) part: Option<String>,
    /// State group it shines in, in every state when absent.
    pub(crate) state: Option<String>,
}

/// Whether `id` marks a shine or a shade.
pub(crate) fn mark_kind(id: &str) -> Option<MarkKind> {
    let kind = |name: &str, kind| {
        (id == name
            || id
                .strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('-')))
        .then_some(kind)
    };
    kind("shine", MarkKind::Shine).or_else(|| kind("shade", MarkKind::Shade))
}

/// Whether anchor `name` carries a light.
pub(crate) fn is_lamp(name: &str) -> bool {
    name == "light" || name.starts_with("light-")
}

/// State group each `anchor-light` or `anchor-light-NAME` marker of `root` sits in, by anchor
/// name.
pub(crate) fn lamp_states(root: &Element) -> BTreeMap<String, String> {
    fn visit(element: &Element, state: Option<&str>, found: &mut BTreeMap<String, String>) {
        let state = element
            .id()
            .and_then(|id| id.strip_prefix("state-"))
            .or(state);
        for child in element.elements() {
            if let (Some(name), Some(state)) =
                (child.id().and_then(|id| id.strip_prefix("anchor-")), state)
                && is_lamp(name)
            {
                found.insert(name.to_owned(), state.to_owned());
            }
            visit(child, state, found);
        }
    }
    let mut found = BTreeMap::new();
    visit(root, None, &mut found);
    found
}

/// The paint of a shape and its runs of corners, each closed or open.
pub(crate) type Painted = (Element, Vec<(Vec<Point>, bool)>);

/// A mark taken out of a drawing, before its body is known.
pub(crate) struct Taken {
    pub(crate) id: String,
    pub(crate) kind: MarkKind,
    pub(crate) part: Option<String>,
    /// State group holding it, absent when it shows in every state.
    pub(crate) state: Option<String>,
    pub(crate) to_asset: Affine,
    /// Each shape in the units inside the group.
    pub(crate) shapes: Vec<Painted>,
}

impl Taken {
    /// The mark lying on the body whose painted outline holds each of `outlines` in the state it
    /// comes with, or in every state, `None` when no outline encloses an area.
    pub(crate) fn on(self, outlines: Vec<(Option<String>, Vec<Point>)>) -> Option<Mark> {
        let mapped: Vec<Vec<Point>> = self
            .shapes
            .iter()
            .map(|(_, runs)| {
                runs.iter()
                    .flat_map(|(corners, _)| {
                        corners.iter().map(|&corner| self.to_asset.apply(corner))
                    })
                    .collect()
            })
            .collect();
        let count = mapped.iter().map(Vec::len).sum::<usize>().max(1);
        #[expect(clippy::cast_precision_loss, reason = "corner counts are small")]
        let count = count as f64;
        let centre = mapped
            .iter()
            .flatten()
            .fold(Point::default(), |sum, point| {
                Point::new(sum.x + point.x / count, sum.y + point.y / count)
            });
        let lying: Vec<Lying> = outlines
            .into_iter()
            .filter_map(|(state, outline)| {
                let hull = Hull::new(outline)?;
                let reference = hull.locate(centre).0;
                let half = hull.length() / 2.0;
                let slid = mapped
                    .iter()
                    .map(|corners| {
                        corners
                            .iter()
                            .map(|&point| {
                                let (along, inset) = hull.locate(point);
                                (
                                    (along - reference + half).rem_euclid(2.0 * half) - half,
                                    inset,
                                )
                            })
                            .collect()
                    })
                    .collect();
                Some(Lying { state, hull, slid })
            })
            .collect();
        if lying.is_empty() {
            return None;
        }
        let shapes = self
            .shapes
            .into_iter()
            .map(|(paint, runs)| MarkShape {
                paint,
                contours: runs
                    .iter()
                    .map(|(corners, closed)| Contour {
                        corners: corners.len(),
                        closed: *closed,
                    })
                    .collect(),
                corners: runs.into_iter().flat_map(|(corners, _)| corners).collect(),
            })
            .collect();
        Some(Mark {
            id: self.id,
            kind: self.kind,
            part: self.part,
            state: self.state,
            to_asset: self.to_asset,
            shapes,
            lying,
        })
    }
}

/// Fills the group of each of `marks` in `drawing` with the shapes it was drawn with, as
/// `path`s.
pub(crate) fn restore(drawing: &mut Element, marks: &[Mark]) {
    for mark in marks {
        if let Some(group) = drawing.find_mut(&mark.id) {
            for shape in &mark.shapes {
                let mut path = shape.paint.clone();
                path.set("d", written_path(&shape.contours, &shape.corners, fmt_num));
                group.children.push(Node::Element(path));
            }
        }
    }
}

/// A convex outline, walked along its length from its first corner with its outward normal
/// turning smoothly from one side to the next.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hull {
    corners: Vec<Point>,
    /// Length from the first corner to each corner, and the whole length last.
    along: Vec<f64>,
    /// Length along the outline and angle in radians of the outward normal there, the angle
    /// growing through one turn, between which the normal turns at an even pace.
    knots: Vec<(f64, f64)>,
}

impl Hull {
    /// The convex hull of `points`, `None` when it encloses no area.
    ///
    /// [`convex_hull`] turns counterclockwise from the lowest of the leftmost corners, which
    /// stays first, so the angles of the outward normals of the sides grow from above -π to at
    /// most π. A corner within `1e-9` of a neighbour is dropped.
    pub(crate) fn new(mut points: Vec<Point>) -> Option<Self> {
        convex_hull(&mut points);
        for index in (1..points.len()).rev() {
            let next = points[(index + 1) % points.len()];
            if libm::fminimum_num(
                points[index].distance(points[index - 1]),
                points[index].distance(next),
            ) < 1e-9
            {
                points.remove(index);
            }
        }
        let count = points.len();
        let area: f64 = (0..count)
            .map(|index| {
                let (from, to) = (points[index], points[(index + 1) % count]);
                from.x * to.y - to.x * from.y
            })
            .sum();
        if count < 3 || area < 1e-9 {
            return None;
        }
        let mut along = vec![0.0];
        let mut sides = Vec::with_capacity(count);
        for index in 0..count {
            let (from, to) = (points[index], points[(index + 1) % count]);
            along.push(along[index] + from.distance(to));
            sides.push(libm::atan2(from.x - to.x, to.y - from.y));
        }
        let mut knots = Vec::with_capacity(2 * count + 1);
        let first = f64::midpoint(sides[count - 1] - TAU, sides[0]);
        for index in 0..count {
            let corner = if index == 0 {
                first
            } else {
                f64::midpoint(sides[index - 1], sides[index])
            };
            knots.push((along[index], corner));
            knots.push((f64::midpoint(along[index], along[index + 1]), sides[index]));
        }
        knots.push((along[count], first + TAU));
        Some(Self {
            corners: points,
            along,
            knots,
        })
    }

    /// Length of the outline.
    pub(crate) fn length(&self) -> f64 {
        self.along[self.corners.len()]
    }

    /// Mean of the corners.
    pub(crate) fn centre(&self) -> Point {
        #[expect(clippy::cast_precision_loss, reason = "corner counts are small")]
        let count = self.corners.len() as f64;
        self.corners.iter().fold(Point::default(), |sum, point| {
            Point::new(sum.x + point.x / count, sum.y + point.y / count)
        })
    }

    /// Angle of the outward normal `along` the outline, wrapped into its length.
    fn angle(&self, along: f64) -> f64 {
        let along = along.rem_euclid(self.length());
        let index = self
            .knots
            .partition_point(|&(knot, _)| knot <= along)
            .clamp(1, self.knots.len() - 1);
        let ((start, from), (end, to)) = (self.knots[index - 1], self.knots[index]);
        from + (to - from) * (along - start) / (end - start)
    }

    /// The point `along` the outline, wrapped into its length, and the outward normal there.
    pub(crate) fn at(&self, along: f64) -> (Point, Point) {
        let length = self.length();
        let along = along.rem_euclid(length);
        let count = self.corners.len();
        let index = self.along[..count]
            .partition_point(|&start| start <= along)
            .saturating_sub(1);
        let (from, to) = (self.corners[index], self.corners[(index + 1) % count]);
        let progress = (along - self.along[index]) / (self.along[index + 1] - self.along[index]);
        let point = Point::new(
            from.x + (to.x - from.x) * progress,
            from.y + (to.y - from.y) * progress,
        );
        let (sin, cos) = libm::sincos(self.angle(along));
        (point, Point::new(cos, sin))
    }

    /// How far along the outline its outward normal points in `direction`.
    pub(crate) fn facing(&self, direction: Point) -> f64 {
        let start = self.knots[0].1;
        let angle = start + (libm::atan2(direction.y, direction.x) - start).rem_euclid(TAU);
        let index = self
            .knots
            .partition_point(|&(_, knot)| knot < angle)
            .clamp(1, self.knots.len() - 1);
        let ((from, low), (to, high)) = (self.knots[index - 1], self.knots[index]);
        if high - low <= 1e-12 {
            return f64::midpoint(from, to);
        }
        from + (to - from) * (angle - low) / (high - low)
    }

    /// How far along the outline `point` lies, as [`Self::at`] reaches it going in along the
    /// normal, and how deep inside it lies, negative outside, the shallowest when several
    /// normals pass through it.
    ///
    /// One always passes, because the tangent offsets of `point` from the middles of the sides,
    /// weighted by their lengths, sum to zero, so the middles see it on both sides or on the
    /// normal.
    pub(crate) fn locate(&self, point: Point) -> (f64, f64) {
        const STEPS: u32 = 4;
        let across = |along: f64| {
            let (foot, normal) = self.at(along);
            normal.x * (point.y - foot.y) - normal.y * (point.x - foot.x)
        };
        let length = self.length();
        let tolerance = 1e-9 * length;
        let mut best = ((true, f64::INFINITY), 0.0, 0.0);
        let mut consider = |along: f64, across: f64| {
            let (foot, normal) = self.at(along);
            let inset = normal.x * (foot.x - point.x) + normal.y * (foot.y - point.y);
            let rank = (across.abs() > tolerance, inset.abs());
            if rank < best.0 {
                best = (rank, along, inset);
            }
        };
        let mut previous = (0.0, across(0.0));
        for pair in self.knots.windows(2) {
            let (start, end) = (pair[0].0, pair[1].0);
            for step in 1..=STEPS {
                let along = start + (end - start) * f64::from(step) / f64::from(STEPS);
                let value = across(along);
                consider(along, value);
                if (previous.1 < 0.0) != (value < 0.0) {
                    let rising = previous.1 < 0.0;
                    let (mut low, mut high) = (previous.0, along);
                    for _ in 0..60 {
                        let middle = f64::midpoint(low, high);
                        if (across(middle) < 0.0) == rising {
                            low = middle;
                        } else {
                            high = middle;
                        }
                    }
                    let root = f64::midpoint(low, high);
                    consider(root, across(root));
                }
                previous = (along, value);
            }
        }
        (best.1.rem_euclid(length), best.2)
    }
}

/// The direction in a body's units its outline faces to meet a light coming from `towards` in
/// scene units, for the body `world` maps to the scene.
pub(crate) fn seen_from(world: &Affine, towards: Point) -> Point {
    let [a, b, c, d, ..] = world.matrix();
    Point::new(a * towards.x + b * towards.y, c * towards.x + d * towards.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle(radius: f64, corners: u32) -> Vec<Point> {
        (0..corners)
            .map(|corner| {
                let angle = TAU * f64::from(corner) / f64::from(corners);
                Point::new(radius * libm::cos(angle), radius * libm::sin(angle))
            })
            .collect()
    }

    #[test]
    fn a_point_located_on_a_hull_is_placed_back_where_it_lies() {
        let hull = Hull::new(circle(6.0, 48)).expect("A circle encloses an area.");
        for point in [
            Point::new(-1.8, -2.6),
            Point::new(-3.0, -0.9),
            Point::new(0.0, -3.3),
            Point::new(4.0, 4.0),
            Point::new(0.0, 6.5),
        ] {
            let (along, inset) = hull.locate(point);
            let (foot, normal) = hull.at(along);
            let back = Point::new(foot.x - normal.x * inset, foot.y - normal.y * inset);
            assert!(
                back.distance(point) < 1e-6,
                "{point:?} came back as {back:?}"
            );
        }
    }

    #[test]
    fn a_hull_faces_each_direction_at_the_point_of_its_outline_furthest_that_way() {
        let hull = Hull::new(circle(6.0, 48)).expect("A circle encloses an area.");
        for degrees in [-135.0_f64, -90.0, 0.0, 45.0, 170.0] {
            let (sin, cos) = libm::sincos(degrees.to_radians());
            let (point, normal) = hull.at(hull.facing(Point::new(cos, sin)));
            let angle = libm::atan2(point.y, point.x).to_degrees();
            assert!(
                ((angle - degrees + 180.0).rem_euclid(360.0) - 180.0).abs() < 4.0,
                "facing {degrees} lands at {angle}"
            );
            assert!((normal.x - cos).abs() < 1e-9 && (normal.y - sin).abs() < 1e-9);
        }
    }

    #[test]
    fn a_square_faces_a_light_square_on_at_the_middle_of_its_side() {
        let square = vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 10.0),
            Point::new(0.0, 10.0),
        ];
        let hull = Hull::new(square).expect("A square encloses an area.");
        let (point, _) = hull.at(hull.facing(Point::new(0.0, -1.0)));
        assert!(point.distance(Point::new(5.0, 0.0)) < 1e-9, "{point:?}");
    }

    #[test]
    fn a_mirrored_body_faces_a_light_on_its_other_side_in_its_own_units() {
        let mirrored = Affine::scale(-1.0, 1.0);
        let seen = seen_from(&mirrored, Point::new(-1.0, 0.0));
        assert!(
            (seen.x - 1.0).abs() < 1e-12 && seen.y.abs() < 1e-12,
            "{seen:?}"
        );
    }

    #[test]
    fn every_point_in_and_around_a_body_and_its_centre_is_placed_back_where_it_lies() {
        let mut rounded = circle(6.0, 48);
        rounded.extend([Point::new(6.0, -1e-15), Point::new(-6.0, 1e-12)]);
        let bar = vec![
            Point::new(0.0, 0.0),
            Point::new(40.0, 0.0),
            Point::new(40.0, 4.0),
            Point::new(0.0, 4.0),
        ];
        let triangle = vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(0.0, 10.0),
        ];
        for shape in [bar, triangle, circle(6.0, 4), rounded] {
            let hull = Hull::new(shape).expect("The shape encloses an area.");
            let grid = (-10..=50).flat_map(|x| {
                (-10..=14).map(move |y| Point::new(f64::from(x) * 0.9, f64::from(y) * 0.9))
            });
            for point in grid.chain([hull.centre()]) {
                let (along, inset) = hull.locate(point);
                let (foot, normal) = hull.at(along);
                let back = Point::new(foot.x - normal.x * inset, foot.y - normal.y * inset);
                assert!(
                    back.distance(point) < 1e-6,
                    "{point:?} came back as {back:?}"
                );
            }
        }
    }
}
