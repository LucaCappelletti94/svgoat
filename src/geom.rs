//! Points, rectangles and affine transforms in SVG user units.

use serde::{Deserialize, Serialize};

/// A point in SVG user units.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f64,
    /// Vertical coordinate, growing downwards.
    pub y: f64,
}

impl Point {
    /// Builds a point.
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Euclidean distance to `other`.
    #[must_use]
    pub fn distance(self, other: Self) -> f64 {
        libm::hypot(self.x - other.x, self.y - other.y)
    }
}

/// An axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width, never negative.
    pub width: f64,
    /// Height, never negative.
    pub height: f64,
}

/// The visible area of a scene, in SVG `viewBox` order.
pub type ViewBox = Rect;

impl Rect {
    /// Builds a rectangle.
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Smallest rectangle containing every point, `None` for no points.
    #[must_use]
    pub fn from_points(points: impl IntoIterator<Item = Point>) -> Option<Self> {
        let mut iter = points.into_iter();
        let first = iter.next()?;
        let (mut min, mut max) = (first, first);
        for point in iter {
            min.x = libm::fminimum_num(min.x, point.x);
            min.y = libm::fminimum_num(min.y, point.y);
            max.x = libm::fmaximum_num(max.x, point.x);
            max.y = libm::fmaximum_num(max.y, point.y);
        }
        Some(Self::new(min.x, min.y, max.x - min.x, max.y - min.y))
    }

    /// Right edge.
    #[must_use]
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    /// Bottom edge.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    /// Centre point.
    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// The four corners, clockwise from top-left.
    #[must_use]
    pub fn corners(&self) -> [Point; 4] {
        [
            Point::new(self.x, self.y),
            Point::new(self.right(), self.y),
            Point::new(self.right(), self.bottom()),
            Point::new(self.x, self.bottom()),
        ]
    }

    /// Smallest rectangle containing both.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        Self::from_points(self.corners().into_iter().chain(other.corners())).unwrap_or(*self)
    }

    /// Furthest `other` reaches past any edge, zero when it lies inside.
    #[must_use]
    pub fn overhang(&self, other: &Self) -> f64 {
        libm::fmaximum_num(
            libm::fmaximum_num(
                libm::fmaximum_num(
                    libm::fmaximum_num(self.x - other.x, other.right() - self.right()),
                    self.y - other.y,
                ),
                other.bottom() - self.bottom(),
            ),
            0.0,
        )
    }

    /// Whether `point` lies inside or on an edge.
    pub(crate) fn contains(&self, point: Point) -> bool {
        self.x <= point.x
            && point.x <= self.right()
            && self.y <= point.y
            && point.y <= self.bottom()
    }

    /// Whether the two rectangles share any area.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// A 2D affine transform `[a b c d e f]` in SVG matrix order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    m: [f64; 6],
}

impl Default for Affine {
    fn default() -> Self {
        Self::from_matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])
    }
}

impl Affine {
    /// Builds a transform from SVG `matrix(a b c d e f)` components.
    #[must_use]
    pub const fn from_matrix(m: [f64; 6]) -> Self {
        Self { m }
    }

    /// SVG `matrix(a b c d e f)` components.
    #[must_use]
    pub const fn matrix(&self) -> [f64; 6] {
        self.m
    }

    /// Translation.
    #[must_use]
    pub const fn translate(x: f64, y: f64) -> Self {
        Self::from_matrix([1.0, 0.0, 0.0, 1.0, x, y])
    }

    /// Scaling about the origin.
    #[must_use]
    pub const fn scale(x: f64, y: f64) -> Self {
        Self::from_matrix([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    /// Rotation about the origin, in degrees, clockwise on screen.
    #[must_use]
    pub fn rotate(degrees: f64) -> Self {
        let (sin, cos) = libm::sincos(degrees.to_radians());
        Self::from_matrix([cos, sin, -sin, cos, 0.0, 0.0])
    }

    /// Horizontal skew, in degrees.
    #[must_use]
    pub fn skew_x(degrees: f64) -> Self {
        Self::from_matrix([1.0, 0.0, libm::tan(degrees.to_radians()), 1.0, 0.0, 0.0])
    }

    /// Vertical skew, in degrees.
    fn skew_y(degrees: f64) -> Self {
        Self::from_matrix([1.0, libm::tan(degrees.to_radians()), 0.0, 1.0, 0.0, 0.0])
    }

    /// `self` applied after `inner`, as SVG nests `transform="self inner"`.
    #[must_use]
    #[expect(clippy::many_single_char_names, reason = "SVG matrix component names")]
    pub fn then(&self, inner: &Self) -> Self {
        let [a, b, c, d, e, f] = self.m;
        let [a2, b2, c2, d2, e2, f2] = inner.m;
        Self::from_matrix([
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        ])
    }

    /// Signed factor by which this transform scales areas.
    pub(crate) fn determinant(&self) -> f64 {
        let [horizontal, vertical, cross_horizontal, cross_vertical, ..] = self.m;
        horizontal * cross_vertical - vertical * cross_horizontal
    }

    /// Largest factor by which this transform stretches a length.
    pub(crate) fn stretch(&self) -> f64 {
        let [horizontal, vertical, cross_horizontal, cross_vertical, ..] = self.m;
        let sum = horizontal * horizontal
            + vertical * vertical
            + cross_horizontal * cross_horizontal
            + cross_vertical * cross_vertical;
        let determinant = self.determinant();
        sum.midpoint(libm::fmaximum_num(sum * sum - 4.0 * determinant * determinant, 0.0).sqrt())
            .sqrt()
    }

    /// Factor by which this transform scales lengths, the square root of the factor by which it
    /// scales areas.
    #[must_use]
    pub fn length_scale(&self) -> f64 {
        self.determinant().abs().sqrt()
    }

    /// The transform undoing this one, absent when it flattens the plane.
    #[must_use]
    #[expect(clippy::many_single_char_names, reason = "SVG matrix component names")]
    pub fn inverse(&self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.m;
        let determinant = self.determinant();
        (determinant.abs() > 1e-12).then(|| {
            Self::from_matrix([
                d / determinant,
                -b / determinant,
                -c / determinant,
                a / determinant,
                (c * f - d * e) / determinant,
                (b * e - a * f) / determinant,
            ])
        })
    }

    /// Maps a point.
    #[must_use]
    #[expect(clippy::many_single_char_names, reason = "SVG matrix component names")]
    pub fn apply(&self, point: Point) -> Point {
        let [a, b, c, d, e, f] = self.m;
        Point::new(a * point.x + c * point.y + e, b * point.x + d * point.y + f)
    }

    /// Bounding box of a mapped rectangle.
    #[must_use]
    pub fn apply_rect(&self, rect: &Rect) -> Rect {
        Rect::from_points(rect.corners().map(|corner| self.apply(corner))).unwrap_or(*rect)
    }

    /// Parses an SVG `transform` attribute.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        use svgtypes::TransformListToken as Token;
        svgtypes::TransformListParser::from(text).try_fold(Self::default(), |transform, token| {
            let inner = match token.ok()? {
                Token::Matrix { a, b, c, d, e, f } => Self::from_matrix([a, b, c, d, e, f]),
                Token::Translate { tx, ty } => Self::translate(tx, ty),
                Token::Scale { sx, sy } => Self::scale(sx, sy),
                Token::Rotate { angle } => Self::rotate(angle),
                Token::SkewX { angle } => Self::skew_x(angle),
                Token::SkewY { angle } => Self::skew_y(angle),
            };
            Some(transform.then(&inner))
        })
    }
}

/// Ellipse centred on the origin, held as `M Mᵀ` for any linear map `M` taking the unit disk onto
/// it, so one shape compares equal however it was mapped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ellipse {
    horizontal: f64,
    cross: f64,
    vertical: f64,
}

impl Ellipse {
    pub(crate) const POINT: Self = Self::circle(0.0);

    /// The circle of `radius`.
    #[must_use]
    pub const fn circle(radius: f64) -> Self {
        let square = radius * radius;
        Self {
            horizontal: square,
            cross: 0.0,
            vertical: square,
        }
    }

    /// This ellipse mapped by the linear part of `transform`.
    #[must_use]
    pub fn mapped(self, transform: Affine) -> Self {
        let [horizontal, vertical, cross_horizontal, cross_vertical, _, _] = transform.matrix();
        Self {
            horizontal: horizontal * horizontal * self.horizontal
                + 2.0 * horizontal * cross_horizontal * self.cross
                + cross_horizontal * cross_horizontal * self.vertical,
            cross: horizontal * vertical * self.horizontal
                + (horizontal * cross_vertical + vertical * cross_horizontal) * self.cross
                + cross_horizontal * cross_vertical * self.vertical,
            vertical: vertical * vertical * self.horizontal
                + 2.0 * vertical * cross_vertical * self.cross
                + cross_vertical * cross_vertical * self.vertical,
        }
    }

    /// Distance from the centre to the tangent whose outward normal is the unit `direction`.
    #[must_use]
    pub fn reach(self, direction: Point) -> f64 {
        libm::fmaximum_num(
            direction.x * direction.x * self.horizontal
                + 2.0 * direction.x * direction.y * self.cross
                + direction.y * direction.y * self.vertical,
            0.0,
        )
        .sqrt()
    }

    /// Half the width and half the height of the box bounding this ellipse.
    #[must_use]
    pub fn half_extents(self) -> (f64, f64) {
        (
            libm::fmaximum_num(self.horizontal, 0.0).sqrt(),
            libm::fmaximum_num(self.vertical, 0.0).sqrt(),
        )
    }
}

/// Replaces `points` with the vertices of their convex hull in turning order.
pub(crate) fn convex_hull(points: &mut Vec<Point>) {
    points.sort_unstable_by(|first, second| {
        first
            .x
            .total_cmp(&second.x)
            .then(first.y.total_cmp(&second.y))
    });
    points.dedup();
    if points.len() <= 2 {
        return;
    }
    let mut hull: Vec<Point> = Vec::with_capacity(points.len() + 1);
    let mut minimum = 2;
    for (index, point) in points.iter().chain(points.iter().rev().skip(1)).enumerate() {
        if index == points.len() {
            minimum = hull.len() + 1;
        }
        while hull.len() >= minimum {
            let first = hull[hull.len() - 2];
            let second = hull[hull.len() - 1];
            if (second.x - first.x) * (point.y - first.y)
                - (second.y - first.y) * (point.x - first.x)
                > 0.0
            {
                break;
            }
            hull.pop();
        }
        hull.push(*point);
    }
    hull.pop();
    *points = hull;
}

/// The part of convex polygon `subject` inside convex polygon `window`, either winding.
///
/// A window without area holds its overlap inside the subject, so the region reaches no further
/// than the subject.
pub(crate) fn clip_convex(subject: &[Point], window: &[Point]) -> Vec<Point> {
    let mut region = Vec::with_capacity(subject.len() + window.len());
    clip_convex_into(subject, window, &mut region, &mut Vec::new());
    region
}

/// Replaces `region` with what [`clip_convex`] gives for `subject` and `window`, overwriting
/// `spare`.
pub(crate) fn clip_convex_into(
    subject: &[Point],
    window: &[Point],
    region: &mut Vec<Point>,
    spare: &mut Vec<Point>,
) {
    fn edges(polygon: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
        polygon
            .iter()
            .copied()
            .zip(polygon.iter().copied().cycle().skip(1))
    }
    fn area(polygon: &[Point]) -> f64 {
        edges(polygon)
            .map(|(start, end)| start.x * end.y - end.x * start.y)
            .sum()
    }
    /// Whether every point of `polygon` lies on one straight line, so it encloses no area.
    fn is_flat(polygon: &[Point]) -> bool {
        let Some(first) = polygon.first().copied() else {
            return true;
        };
        let second = polygon
            .iter()
            .copied()
            .find(|point| *point != first)
            .unwrap_or(first);
        polygon.iter().copied().all(|point| {
            let cross = (second.x - first.x) * (point.y - first.y)
                - (second.y - first.y) * (point.x - first.x);
            cross == 0.0
        })
    }
    region.clear();
    if is_flat(window) {
        // Clip the flat window by the subject, keeping a flat subject whole, so the region stays
        // inside it.
        if is_flat(subject) {
            region.extend_from_slice(subject);
        } else {
            clip_convex_into(window, subject, region, spare);
        }
        return;
    }
    let winding = area(window).signum();
    region.extend_from_slice(subject);
    for (start, end) in edges(window) {
        let side = |point: Point| {
            winding
                * ((end.x - start.x) * (point.y - start.y)
                    - (end.y - start.y) * (point.x - start.x))
        };
        std::mem::swap(region, spare);
        region.clear();
        let Some(&first) = spare.first() else {
            return;
        };
        let crossing = |current: Point, next: Point, here: f64, there: f64| {
            let fraction = here / (here - there);
            Point::new(
                current.x + fraction * (next.x - current.x),
                current.y + fraction * (next.y - current.y),
            )
        };
        let opening = side(first);
        // Where the corners lying inside since the last crossing start, and the corner before.
        let (mut from, mut current, mut here) = (0, first, opening);
        for (place, &next) in spare.iter().enumerate().skip(1) {
            let there = side(next);
            if (here >= 0.0) != (there >= 0.0) {
                if here >= 0.0 {
                    region.extend_from_slice(&spare[from..place]);
                }
                region.push(crossing(current, next, here, there));
                from = place;
            }
            (current, here) = (next, there);
        }
        if here >= 0.0 {
            region.extend_from_slice(&spare[from..]);
        }
        if (here >= 0.0) != (opening >= 0.0) {
            region.push(crossing(current, first, here, opening));
        }
    }
}

/// Whether convex polygons `polygon` and `window`, either winding, share no area.
pub(crate) fn misses(polygon: &(impl Iterator<Item = Point> + Clone), window: &[Point]) -> bool {
    fn edges(points: impl Iterator<Item = Point> + Clone) -> impl Iterator<Item = (Point, Point)> {
        points.clone().zip(points.cycle().skip(1))
    }
    let window_points = window.iter().copied();
    polygon.clone().next().is_none()
        || edges(polygon.clone())
            .chain(edges(window_points.clone()))
            .any(|(start, end)| {
                let normal = Point::new(start.y - end.y, end.x - start.x);
                if normal == Point::new(0.0, 0.0) {
                    return false;
                }
                let (low, high) = extent(polygon.clone(), normal);
                let (window_low, window_high) = extent(window_points.clone(), normal);
                high <= window_low || window_high <= low
            })
}

/// Area, centroid, and second moment about the centroid of the polygon `polygon`, absent when it
/// encloses no area.
pub(crate) fn moments(polygon: &[Point]) -> Option<(f64, Point, f64)> {
    let &origin = polygon.first()?;
    let (mut twice, mut x, mut y, mut spread) = (0.0, 0.0, 0.0, 0.0);
    for (&corner, &next) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
        let start = Point::new(corner.x - origin.x, corner.y - origin.y);
        let end = Point::new(next.x - origin.x, next.y - origin.y);
        let cross = start.x * end.y - end.x * start.y;
        twice += cross;
        x += (start.x + end.x) * cross;
        y += (start.y + end.y) * cross;
        spread += (start.x * start.x
            + start.x * end.x
            + end.x * end.x
            + start.y * start.y
            + start.y * end.y
            + end.y * end.y)
            * cross;
    }
    let area = twice / 2.0;
    (area.abs() > 1e-9).then(|| {
        let centre = Point::new(x / (6.0 * area), y / (6.0 * area));
        let about = spread / 12.0 - area * (centre.x * centre.x + centre.y * centre.y);
        (
            area.abs(),
            Point::new(origin.x + centre.x, origin.y + centre.y),
            about.abs(),
        )
    })
}

/// Sum of two vectors.
pub(crate) fn plus(first: Point, second: Point) -> Point {
    Point::new(first.x + second.x, first.y + second.y)
}

/// Difference of two vectors.
pub(crate) fn minus(first: Point, second: Point) -> Point {
    Point::new(first.x - second.x, first.y - second.y)
}

/// Vector multiplied by `factor`.
pub(crate) fn scaled(vector: Point, factor: f64) -> Point {
    Point::new(vector.x * factor, vector.y * factor)
}

/// Scalar product of two vectors.
pub(crate) fn dot(first: Point, second: Point) -> f64 {
    first.x * second.x + first.y * second.y
}

/// Least and greatest projection onto `axis`.
pub(crate) fn extent(points: impl IntoIterator<Item = Point>, axis: Point) -> (f64, f64) {
    points.into_iter().map(|point| dot(point, axis)).fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(low, high), value| {
            (
                libm::fminimum_num(low, value),
                libm::fmaximum_num(high, value),
            )
        },
    )
}

/// Share by which squares of two lengths differ when rounding cannot have swapped the lengths.
const SQUARE_SLACK: f64 = 1e-12;

/// Whether `first` and `second` lie at most `reach` apart, as [`Point::distance`] gives it, which
/// is only taken where their squares are too close to tell.
#[inline]
pub(crate) fn within(first: Point, second: Point, reach: f64) -> bool {
    let gap = minus(first, second);
    let (square, limit) = (dot(gap, gap), reach * reach);
    if reach >= 0.0 && square < limit * (1.0 - SQUARE_SLACK) {
        true
    } else if square > limit * (1.0 + SQUARE_SLACK) {
        false
    } else {
        first.distance(second) <= reach
    }
}

/// The first of `points` nearest `from`, with its distance as [`Point::distance`] gives it, which
/// is only taken of points whose squares are too close to tell apart.
pub(crate) fn nearest(
    from: Point,
    points: impl IntoIterator<Item = Point>,
) -> Option<(Point, f64)> {
    let mut best: Option<(Point, f64)> = None;
    for point in points {
        let gap = minus(point, from);
        let square = dot(gap, gap);
        let closer = best.is_none_or(|(held, least)| {
            square < least * (1.0 - SQUARE_SLACK)
                || (square <= least * (1.0 + SQUARE_SLACK)
                    && point.distance(from) < held.distance(from))
        });
        if closer {
            best = Some((point, square));
        }
    }
    best.map(|(point, _)| (point, point.distance(from)))
}

/// The point of the side from `start` to `end` nearest `point`.
pub(crate) fn nearest_on(point: Point, start: Point, end: Point) -> Point {
    let along = minus(end, start);
    let fraction = (dot(minus(point, start), along) / libm::fmaximum_num(dot(along, along), 1e-24))
        .clamp(0.0, 1.0);
    plus(start, scaled(along, fraction))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_has_its_area_middle_and_spread_whichever_way_it_winds() {
        let square = [
            Point::new(2.0, 2.0),
            Point::new(6.0, 2.0),
            Point::new(6.0, 6.0),
            Point::new(2.0, 6.0),
        ];
        let mut reversed = square;
        reversed.reverse();
        for polygon in [square, reversed] {
            let (area, centre, spread) = moments(&polygon).expect("A square encloses area.");
            assert!((area - 16.0).abs() < 1e-9, "{area}");
            assert!(centre.distance(Point::new(4.0, 4.0)) < 1e-9, "{centre:?}");
            assert!((spread - 16.0 * 32.0 / 12.0).abs() < 1e-9, "{spread}");
        }
    }

    /// A point and a circle of points about it, whose squares round apart while their distances
    /// may not.
    fn encircled() -> (Point, Vec<Point>) {
        let (third, tenth) = (1.0 / 3.0, 0.1);
        let from = Point::new(third, -tenth);
        let around = (0..720_u32)
            .map(|half| {
                let angle = f64::from(half).to_radians() / 2.0;
                Point::new(
                    from.x + 7.0 * tenth * libm::cos(angle),
                    from.y + 7.0 * tenth * libm::sin(angle),
                )
            })
            .collect();
        (from, around)
    }

    #[test]
    fn the_nearest_point_is_the_first_at_the_least_distance() {
        let (from, around) = encircled();
        for some in around.windows(100) {
            let points = || some.iter().copied().step_by(7);
            let expected = points()
                .map(|point| (point, point.distance(from)))
                .min_by(|(_, first), (_, second)| first.total_cmp(second));
            assert_eq!(nearest(from, points()), expected);
        }
        assert_eq!(nearest(from, []), None);
    }

    #[test]
    fn a_point_is_within_reach_where_its_distance_is() {
        let (from, around) = encircled();
        for point in around {
            let apart = from.distance(point);
            for reach in [0.0, 0.7, apart, apart.next_down(), apart.next_up(), 1.0] {
                assert_eq!(within(from, point, reach), apart <= reach, "{reach}");
            }
        }
        assert!(within(from, from, 0.0));
        assert!(!within(from, from, -1.0));
    }

    #[test]
    fn composition_matches_svg_nesting_order() {
        let outer = Affine::translate(10.0, 0.0);
        let inner = Affine::scale(2.0, 2.0);
        let point = outer.then(&inner).apply(Point::new(1.0, 1.0));
        assert_eq!(point, Point::new(12.0, 2.0));
    }

    #[test]
    fn parsed_transform_matches_composition() {
        let parsed = Affine::parse("translate(5 5) rotate(90)").unwrap();
        let point = parsed.apply(Point::new(1.0, 0.0));
        assert!((point.x - 5.0).abs() < 1e-9 && (point.y - 6.0).abs() < 1e-9);
    }

    #[test]
    fn convex_clipping_keeps_the_overlap_for_either_window_winding() {
        let square = |low: f64, high: f64| {
            vec![
                Point::new(low, low),
                Point::new(high, low),
                Point::new(high, high),
                Point::new(low, high),
            ]
        };
        let subject = square(0.0, 10.0);
        for window in [
            square(5.0, 20.0),
            square(5.0, 20.0).into_iter().rev().collect(),
        ] {
            let overlap = Rect::from_points(clip_convex(&subject, &window)).unwrap();
            assert_eq!(overlap, Rect::new(5.0, 5.0, 5.0, 5.0));
        }
        assert_eq!(clip_convex(&subject, &square(20.0, 30.0)), []);
        assert_eq!(clip_convex(&subject, &[]), []);
    }

    #[test]
    fn flat_windows_reach_no_further_than_their_subject() {
        let square = |low: f64, high: f64| {
            vec![
                Point::new(low, low),
                Point::new(high, low),
                Point::new(high, high),
                Point::new(low, high),
            ]
        };
        let subject = square(0.0, 10.0);
        let inside = [Point::new(5.0, 5.0), Point::new(8.0, 5.0)];
        assert_eq!(clip_convex(&subject, &inside), inside);
        let crossing = [Point::new(5.0, 5.0), Point::new(50.0, 5.0)];
        let overlap = Rect::from_points(clip_convex(&subject, &crossing)).unwrap();
        assert_eq!(overlap, Rect::new(5.0, 5.0, 5.0, 0.0));
        let away = [Point::new(5.0, 20.0), Point::new(50.0, 20.0)];
        assert_eq!(clip_convex(&subject, &away), []);
        let flat = [Point::new(0.0, 0.0), Point::new(10.0, 0.0)];
        let other = [Point::new(5.0, 0.0), Point::new(15.0, 0.0)];
        assert_eq!(clip_convex(&flat, &other), flat);
    }

    #[test]
    fn a_flat_subject_whose_rounded_area_is_not_zero_is_kept_whole() {
        // A flat outline whose shoelace sum does not cancel to exactly zero.
        let height = 108.92;
        let subject = [
            Point::new(43.84, height),
            Point::new(196.16, height),
            Point::new(149.12, height),
            Point::new(90.88, height),
        ];
        let window = [Point::new(-462.4, height), Point::new(433.6, height)];
        assert_eq!(clip_convex(&subject, &window), subject);
    }

    #[test]
    fn polygons_miss_a_window_only_when_separated() {
        let window = Rect::new(0.0, 0.0, 10.0, 10.0).corners();
        let diamond = |x: f64, y: f64| {
            [(0.0, -5.0), (5.0, 0.0), (0.0, 5.0), (-5.0, 0.0)]
                .map(|(dx, dy)| Point::new(x + dx, y + dy))
                .into_iter()
        };
        assert!(misses(&diamond(-3.0, -3.0), &window));
        assert!(!misses(&diamond(-2.0, -2.0), &window));
        assert!(!misses(&diamond(5.0, 5.0), &window));
        assert!(misses(&diamond(5.0, 16.0), &window));
        let segment = [Point::new(-5.0, 5.0), Point::new(15.0, 5.0)];
        assert!(!misses(&segment.into_iter(), &window));
        assert!(misses(
            &segment.into_iter(),
            &diamond(5.0, 16.0).collect::<Vec<_>>()
        ));
        assert!(!misses(&[Point::new(5.0, 5.0)].into_iter(), &window));
        assert!(misses(&std::iter::empty(), &window));
    }
}
