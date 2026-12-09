//! How finely the animated output writes its numbers, and which keyframes it can leave out because
//! a browser interpolating between their neighbours draws them within the tolerance.

use std::f64::consts::SQRT_2;

use crate::geom::{Affine, Point};
use crate::timeline::{Pose, Track};

/// Farthest an opacity, a drawn fraction or a stroke factor may stray, one step of an 8-bit channel.
const FRACTION: f64 = 1.0 / 256.0;

/// Decimals of every number when the output may not stray at all, and of keyframe percentages.
pub(super) const EXACT: usize = 4;

/// Most decimals any tolerance asks for.
const FINEST: usize = 6;

/// Decimals of each kind of number an element's keyframes write, and how far leaving out a
/// keyframe may move what it draws once rounding has taken its share.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Precision {
    /// Decimals of lengths.
    pub(super) length: usize,
    /// Decimals of angles in degrees.
    pub(super) angle: usize,
    /// Decimals of scale factors.
    pub(super) scale: usize,
    /// Decimals of opacities, drawn fractions and stroke factors.
    pub(super) fraction: usize,
    /// Farthest a left-out keyframe may move a point, in the element's units.
    slack: f64,
    /// Farthest a left-out keyframe may move a fraction.
    fraction_slack: f64,
    /// Half the side of the square about the pivot whose corners measure how far a pose strays.
    reach: f64,
}

impl Precision {
    /// Precision of an element whose units are at most `scale` of its parent's, such that a point
    /// within `reach` parent units of its pivot lands within `tolerance` parent units of where the
    /// timeline places it. A `tolerance` of zero writes every keyframe with four decimals.
    pub(super) fn new(tolerance: f64, reach: f64, scale: f64) -> Self {
        let scale = scale.max(f64::MIN_POSITIVE);
        let reach = reach / scale;
        if tolerance <= 0.0 {
            return Self {
                length: EXACT,
                angle: EXACT,
                scale: EXACT,
                fraction: EXACT,
                slack: 0.0,
                fraction_slack: 0.0,
                reach,
            };
        }
        let tolerance = tolerance / scale;
        let share = tolerance / 6.0;
        let corner = reach * SQRT_2;
        let (length, length_error) = decimals(SQRT_2, share);
        let (angle, angle_error) = decimals(corner.to_radians(), share);
        let (scale, scale_error) = decimals(corner, share);
        let (fraction, fraction_error) = decimals(1.0, FRACTION / 4.0);
        Self {
            length,
            angle,
            scale,
            fraction,
            slack: (tolerance - length_error - 2.0 * angle_error - scale_error).max(0.0),
            fraction_slack: FRACTION - fraction_error,
            reach,
        }
    }

    /// Whether `drawn` places every corner of the square about the pivot of `track` within the
    /// slack of where `expected` places it.
    pub(super) fn places(&self, track: &Track, drawn: &Pose, expected: &Pose) -> bool {
        let (drawn, expected) = (posed(drawn, track), posed(expected, track));
        let pivot = track.pivot;
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .into_iter()
            .all(|(x, y)| {
                let corner = Point::new(pivot.x + x * self.reach, pivot.y + y * self.reach);
                drawn.apply(corner).distance(expected.apply(corner)) <= self.slack + 1e-9
            })
    }

    /// Whether the fraction `drawn` is within the slack of `expected`.
    pub(super) fn matches(&self, drawn: f64, expected: f64) -> bool {
        (drawn - expected).abs() <= self.fraction_slack + 1e-9
    }

    /// Whether every corner of `drawn` is within the slack of its counterpart in `expected`.
    pub(super) fn traces(&self, drawn: impl Iterator<Item = Point>, expected: &[Point]) -> bool {
        drawn
            .zip(expected)
            .all(|(drawn, expected)| drawn.distance(*expected) <= self.slack + 1e-9)
    }
}

/// Fewest decimals, up to [`FINEST`], rounding to which moves a point by at most `share` when one
/// unit of the number moves it by `per_unit`, with that largest move.
fn decimals(per_unit: f64, share: f64) -> (usize, f64) {
    let mut step = 0.5 * per_unit;
    for count in 0..FINEST {
        if step <= share {
            return (count, step);
        }
        step /= 10.0;
    }
    (FINEST, step)
}

/// The transform `pose` gives an element of `track` in its own units, as the keyframes write it.
fn posed(pose: &Pose, track: &Track) -> Affine {
    let pivot = track.pivot;
    let stretch = Affine::rotate(track.axis)
        .then(&Affine::scale(pose.scale_x, pose.scale_y))
        .then(&Affine::rotate(-track.axis));
    Affine::translate(pose.translate_x + pivot.x, pose.translate_y + pivot.y)
        .then(&Affine::rotate(pose.rotate))
        .then(&Affine::skew_x(pose.skew_x))
        .then(&stretch)
        .then(&Affine::translate(-pivot.x, -pivot.y))
}

/// Largest factor by which the linear part of `transform` stretches a length.
pub(super) fn stretch(transform: &Affine) -> f64 {
    let [a, b, c, d, _, _] = transform.matrix();
    let sum = a * a + b * b + c * c + d * d;
    let determinant = a * d - b * c;
    f64::midpoint(
        sum,
        (sum * sum - 4.0 * determinant * determinant)
            .max(0.0)
            .sqrt(),
    )
    .sqrt()
}

/// `first` moved towards `last` by `progress`, field by field as CSS interpolates the functions
/// the keyframes write.
pub(super) fn between(first: &Pose, last: &Pose, progress: f64) -> Pose {
    let mix = |from: f64, to: f64| from + (to - from) * progress;
    Pose {
        translate_x: mix(first.translate_x, last.translate_x),
        translate_y: mix(first.translate_y, last.translate_y),
        rotate: mix(first.rotate, last.rotate),
        scale_x: mix(first.scale_x, last.scale_x),
        scale_y: mix(first.scale_y, last.scale_y),
        skew_x: mix(first.skew_x, last.skew_x),
        opacity: mix(first.opacity, last.opacity),
        draw: mix(first.draw, last.draw),
        stroke: mix(first.stroke, last.stroke),
    }
}

/// Indices of the keyframes to keep out of `count`. Each one left out lies between kept ones joined
/// by segments eased linearly, as `linear(index)` tells of the segment starting at `index`, and
/// `reproduces(first, index, last)` holds for it between them.
pub(super) fn kept(
    count: usize,
    linear: impl Fn(usize) -> bool,
    reproduces: impl Fn(usize, usize, usize) -> bool,
) -> Vec<usize> {
    let mut kept = Vec::with_capacity(count);
    if count == 0 {
        return kept;
    }
    kept.push(0);
    let mut anchor = 0;
    while anchor + 1 < count {
        let mut end = anchor + 1;
        if linear(anchor) {
            while end + 1 < count
                && linear(end)
                && (anchor + 1..=end).all(|index| reproduces(anchor, index, end + 1))
            {
                end += 1;
            }
        }
        kept.push(end);
        anchor = end;
    }
    kept
}

/// `value` with at most `decimals` decimals, without trailing zeros or a leading zero.
pub(super) fn number(value: f64, decimals: usize) -> String {
    let mut text = format!("{value:.decimals$}");
    if text.contains('.') {
        let trimmed = text.trim_end_matches('0').trim_end_matches('.').len();
        text.truncate(trimmed);
    }
    if text == "-0" {
        return "0".to_owned();
    }
    if let Some(rest) = text.strip_prefix("0.") {
        return format!(".{rest}");
    }
    if let Some(rest) = text.strip_prefix("-0.") {
        return format!("-.{rest}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{Precision, kept, number};

    #[test]
    fn numbers_drop_what_changes_no_value() {
        for (value, decimals, written) in [
            (0.5, 4, ".5"),
            (-0.25, 4, "-.25"),
            (-0.00001, 4, "0"),
            (100.0, 0, "100"),
            (12.34567, 2, "12.35"),
            (-3.0, 3, "-3"),
        ] {
            assert_eq!(number(value, decimals), written, "{value} to {decimals}");
        }
    }

    #[test]
    fn keyframes_eased_otherwise_stay() {
        assert_eq!(kept(5, |index| index != 1, |_, _, _| true), [0, 1, 2, 4]);
    }

    #[test]
    fn a_finer_tolerance_writes_more_decimals() {
        let coarse = Precision::new(0.05, 200.0, 1.0);
        let fine = Precision::new(0.0005, 200.0, 1.0);
        assert!(fine.length > coarse.length && fine.angle > coarse.angle);
    }
}
