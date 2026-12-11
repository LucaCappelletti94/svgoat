//! Easing curves shared by the CSS emitter and the frame sampler.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Which end of a standard curve is eased.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ease {
    /// Slow start.
    In,
    /// Slow end.
    Out,
    /// Slow start and end.
    InOut,
}

/// A user-defined progress curve, sampled into keyframes on emission.
pub trait EasingFn: Send + Sync {
    /// Maps progress in `0..=1` to eased progress, `0 → 0` and `1 → 1`.
    fn ease(&self, progress: f64) -> f64;
}

impl<F: Fn(f64) -> f64 + Send + Sync> EasingFn for F {
    fn ease(&self, progress: f64) -> f64 {
        self(progress)
    }
}

/// Timing curve between two keyframes.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Easing {
    /// Constant speed.
    #[default]
    Linear,
    /// Quadratic curve.
    Quadratic(Ease),
    /// Cubic curve.
    Cubic(Ease),
    /// CSS `cubic-bezier(x1, y1, x2, y2)`.
    CubicBezier(f32, f32, f32, f32),
    /// CSS `steps(n, end)`.
    Steps(u32),
    /// Overshooting curve, CSS `cubic-bezier` with control points outside `0..=1`.
    Back(Ease),
    /// Damped spring that passes its target and settles back, sampled into keyframes.
    Spring(Spring),
    /// A curve with no CSS equivalent.
    #[serde(skip)]
    Custom(Arc<dyn EasingFn>),
}

/// An underdamped spring of unit mass, written `[stiffness, damping]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "(f64, f64)", into = "(f64, f64)")]
pub struct Spring {
    stiffness: f64,
    damping: f64,
}

impl Spring {
    /// A spring that overshoots, `None` for a non-positive stiffness or a damping that stops it
    /// from passing its target.
    #[must_use]
    pub fn new(stiffness: f64, damping: f64) -> Option<Self> {
        let ratio = damping / (2.0 * stiffness.sqrt());
        (stiffness > 0.0 && stiffness.is_finite() && ratio > 0.0 && ratio < 1.0)
            .then_some(Self { stiffness, damping })
    }

    /// Displacement towards the target, stretched so the swing has decayed to a thousandth at
    /// `progress` 1, where it lands exactly.
    fn progress(self, progress: f64) -> f64 {
        if progress >= 1.0 {
            return 1.0;
        }
        let natural = self.stiffness.sqrt();
        let decay = self.damping / 2.0;
        let damped = (natural * natural - decay * decay).sqrt();
        let time = progress * libm::log(1000_f64) / decay;
        1.0 - libm::exp(-decay * time)
            * (libm::cos(damped * time) + decay / damped * libm::sin(damped * time))
    }
}

impl TryFrom<(f64, f64)> for Spring {
    type Error = String;

    fn try_from((stiffness, damping): (f64, f64)) -> Result<Self, Self::Error> {
        Self::new(stiffness, damping)
            .ok_or_else(|| format!("spring({stiffness}, {damping}) does not overshoot its target"))
    }
}

impl From<Spring> for (f64, f64) {
    fn from(spring: Spring) -> Self {
        (spring.stiffness, spring.damping)
    }
}

impl fmt::Debug for Easing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Linear => formatter.write_str("Linear"),
            Self::Quadratic(ease) => write!(formatter, "Quadratic({ease:?})"),
            Self::Cubic(ease) => write!(formatter, "Cubic({ease:?})"),
            Self::CubicBezier(x1, y1, x2, y2) => {
                write!(formatter, "CubicBezier({x1}, {y1}, {x2}, {y2})")
            }
            Self::Steps(count) => write!(formatter, "Steps({count})"),
            Self::Back(ease) => write!(formatter, "Back({ease:?})"),
            Self::Spring(spring) => write!(formatter, "{spring:?}"),
            Self::Custom(_) => formatter.write_str("Custom(..)"),
        }
    }
}

impl PartialEq for Easing {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Linear, Self::Linear) => true,
            (Self::Quadratic(a), Self::Quadratic(b))
            | (Self::Cubic(a), Self::Cubic(b))
            | (Self::Back(a), Self::Back(b)) => a == b,
            (Self::CubicBezier(x1, y1, x2, y2), Self::CubicBezier(u1, v1, u2, v2)) => {
                (x1, y1, x2, y2) == (u1, v1, u2, v2)
            }
            (Self::Steps(a), Self::Steps(b)) => a == b,
            (Self::Spring(a), Self::Spring(b)) => a == b,
            (Self::Custom(a), Self::Custom(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Easing {
    /// Default curve for moves.
    pub const SMOOTH: Self = Self::Quadratic(Ease::InOut);

    /// Control points of the Bézier this curve is emitted as, `None` for steps, springs and custom
    /// curves.
    fn bezier(&self) -> Option<[f64; 4]> {
        Some(match self {
            Self::Linear => [0.0, 0.0, 1.0, 1.0],
            Self::Quadratic(Ease::In) => [0.55, 0.085, 0.68, 0.53],
            Self::Quadratic(Ease::Out) => [0.25, 0.46, 0.45, 0.94],
            Self::Quadratic(Ease::InOut) => [0.455, 0.03, 0.515, 0.955],
            Self::Cubic(Ease::In) => [0.55, 0.055, 0.675, 0.19],
            Self::Cubic(Ease::Out) => [0.215, 0.61, 0.355, 1.0],
            Self::Cubic(Ease::InOut) => [0.645, 0.045, 0.355, 1.0],
            Self::CubicBezier(x1, y1, x2, y2) => [
                f64::from(*x1),
                f64::from(*y1),
                f64::from(*x2),
                f64::from(*y2),
            ],
            Self::Back(Ease::In) => [0.6, -0.28, 0.735, 0.045],
            Self::Back(Ease::Out) => [0.175, 0.885, 0.32, 1.275],
            Self::Back(Ease::InOut) => [0.68, -0.55, 0.265, 1.55],
            Self::Steps(_) | Self::Spring(_) | Self::Custom(_) => return None,
        })
    }

    /// Eased progress for `progress` in `0..=1`, matching what a browser computes for [`Self::css`].
    #[must_use]
    pub fn apply(&self, progress: f64) -> f64 {
        let progress = progress.clamp(0.0, 1.0);
        match self {
            Self::Linear => progress,
            Self::Steps(count) => {
                let count = f64::from((*count).max(1));
                if progress >= 1.0 {
                    1.0
                } else {
                    (progress * count).floor() / count
                }
            }
            Self::Spring(spring) => spring.progress(progress),
            Self::Custom(curve) => curve.ease(progress),
            other => {
                let [x1, y1, x2, y2] = other.bezier().unwrap_or([0.0, 0.0, 1.0, 1.0]);
                cubic_bezier(x1, y1, x2, y2, progress)
            }
        }
    }

    /// CSS `animation-timing-function` value, `None` when the curve must be sampled.
    #[must_use]
    pub fn css(&self) -> Option<String> {
        match self {
            Self::Linear => Some("linear".to_owned()),
            Self::Steps(count) => Some(format!("steps({},end)", (*count).max(1))),
            Self::Custom(_) => None,
            other => other.bezier().map(|[x1, y1, x2, y2]| {
                format!(
                    "cubic-bezier({},{},{},{})",
                    fmt_num(x1),
                    fmt_num(y1),
                    fmt_num(x2),
                    fmt_num(y2)
                )
            }),
        }
    }

    /// The curve this one follows from progress `start` to `end`, rescaled to run from 0 to 1,
    /// `None` when no CSS timing function draws it.
    pub(crate) fn section(&self, start: f64, end: f64) -> Option<Self> {
        if start <= 1e-6 && end >= 1.0 - 1e-6 {
            return Some(self.clone());
        }
        match self {
            Self::Linear => Some(Self::Linear),
            Self::Steps(count) => {
                let count = f64::from((*count).max(1));
                let (from, to) = (start * count, end * count);
                let aligned = |step: f64| (step - step.round()).abs() < 1e-6;
                let jumps = to.round()
                    - if aligned(from) {
                        from.round()
                    } else {
                        from.floor()
                    };
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a whole number of steps, at least one"
                )]
                let jumps_written = jumps as u32;
                (aligned(to) && (aligned(from) || jumps_written == 1))
                    .then_some(Self::Steps(jumps_written))
            }
            other => {
                let [x1, y1, x2, y2] = other.bezier()?;
                let (early, late) = (parameter(x1, x2, start), parameter(x1, x2, end));
                let point = |first: f64, second: f64, third: f64| {
                    (
                        polar(x1, x2, first, second, third),
                        polar(y1, y2, first, second, third),
                    )
                };
                let (origin, target) = (point(early, early, early), point(late, late, late));
                let (width, height) = (target.0 - origin.0, target.1 - origin.1);
                if width <= 0.0 || height.abs() < 1e-9 {
                    return None;
                }
                let scaled = |(x, y): (f64, f64)| ((x - origin.0) / width, (y - origin.1) / height);
                let (near, far) = (
                    scaled(point(early, early, late)),
                    scaled(point(early, late, late)),
                );
                let inside = |x: f64| (-1e-9..=1.0 + 1e-9).contains(&x);
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "control points are written to four decimals"
                )]
                let points = [
                    near.0.clamp(0.0, 1.0) as f32,
                    near.1 as f32,
                    far.0.clamp(0.0, 1.0) as f32,
                    far.1 as f32,
                ];
                (inside(near.0) && inside(far.0)).then_some(Self::CubicBezier(
                    points[0], points[1], points[2], points[3],
                ))
            }
        }
    }

    /// Whether eased progress stays put from progress `start` to `end`.
    pub(crate) fn holds(&self, start: f64, end: f64) -> bool {
        self.is_monotone() && (self.apply(end) - self.apply(start)).abs() < 1e-12
    }

    /// Whether eased progress never moves back, so equal progress at two points holds between them.
    fn is_monotone(&self) -> bool {
        match self.bezier() {
            Some([_, y1, _, y2]) => 0.0 <= y1 && y1 <= y2 && y2 <= 1.0,
            None => matches!(self, Self::Steps(_)),
        }
    }
}

/// Solves the CSS cubic Bézier timing function for `x`.
fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    sample(y1, y2, parameter(x1, x2, x))
}

/// One coordinate at `t` of a cubic Bézier from 0 to 1 with control values `a` and `b`.
fn sample(a: f64, b: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
}

/// Parameter at which a timing curve with horizontal control points `x1` and `x2` reaches `x`.
fn parameter(x1: f64, x2: f64, x: f64) -> f64 {
    let slope = |t: f64| {
        let u = 1.0 - t;
        3.0 * u * u * x1 + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2)
    };
    let mut t = x;
    for _ in 0..8 {
        let error = sample(x1, x2, t) - x;
        if error.abs() < 1e-7 {
            return t;
        }
        let derivative = slope(t);
        if derivative.abs() < 1e-6 {
            break;
        }
        t -= error / derivative;
    }
    let (mut low, mut high) = (0.0, 1.0);
    t = x;
    for _ in 0..50 {
        let value = sample(x1, x2, t);
        if (value - x).abs() < 1e-7 {
            break;
        }
        if value < x {
            low = t;
        } else {
            high = t;
        }
        t = f64::midpoint(low, high);
    }
    t
}

/// Polar form at `first`, `second` and `third` of one coordinate of a cubic Bézier from 0 to 1
/// with control values `a` and `b`, its point at `t` when all three are `t`.
fn polar(a: f64, b: f64, first: f64, second: f64, third: f64) -> f64 {
    let mix = |from: f64, to: f64, weight: f64| from + (to - from) * weight;
    let (start, middle, end) = (first * a, mix(a, b, first), mix(b, 1.0, first));
    mix(mix(start, middle, second), mix(middle, end, second), third)
}

/// Formats a number for SVG and CSS output: at most four decimals, no trailing zeros.
#[must_use]
pub fn fmt_num(value: f64) -> String {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    let mut text = format!("{rounded:.4}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

/// Serde adapter that reads and writes a [`std::time::Duration`] as fractional seconds.
pub mod seconds {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer};

    /// Writes seconds.
    ///
    /// # Errors
    /// Propagates the serializer's error.
    pub fn serialize<S: Serializer>(value: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(value.as_secs_f64())
    }

    /// Reads seconds.
    ///
    /// # Errors
    /// Fails on negative or non-finite numbers.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        let seconds = f64::deserialize(deserializer)?;
        Duration::try_from_secs_f64(seconds).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_curves_hit_endpoints_and_midpoint_symmetry() {
        for easing in [Easing::Linear, Easing::SMOOTH, Easing::Cubic(Ease::InOut)] {
            assert!(easing.apply(0.0).abs() < 1e-6);
            assert!((easing.apply(1.0) - 1.0).abs() < 1e-6);
            assert!((easing.apply(0.5) - 0.5).abs() < 0.05, "{easing:?}");
        }
        assert!(Easing::Quadratic(Ease::In).apply(0.25) < 0.25);
        assert!(Easing::Quadratic(Ease::Out).apply(0.25) > 0.25);
    }

    #[test]
    fn steps_hold_until_the_next_step() {
        let steps = Easing::Steps(4);
        assert_eq!(steps.apply(0.24), 0.0);
        assert_eq!(steps.apply(0.26), 0.25);
        assert_eq!(steps.css().unwrap(), "steps(4,end)");
    }

    #[test]
    fn custom_curve_has_no_css() {
        let custom = Easing::Custom(Arc::new(|x: f64| x * x));
        assert!(custom.css().is_none());
        assert!((custom.apply(0.5) - 0.25).abs() < 1e-12);
    }

    #[test]
    fn a_section_follows_the_curve_it_is_cut_from() {
        for (easing, start, end) in [
            (Easing::Linear, 0.3, 0.6),
            (Easing::SMOOTH, 0.2, 0.7),
            (Easing::Cubic(Ease::Out), 0.0, 0.4),
            (Easing::CubicBezier(0.37, 0.0, 0.63, 1.0), 0.75, 1.0),
            (Easing::Steps(4), 0.375, 0.5),
            (Easing::Steps(4), 0.25, 0.75),
        ] {
            let section = easing.section(start, end).unwrap();
            let (low, high) = (easing.apply(start), easing.apply(end));
            for step in 0..=100 {
                let progress = f64::from(step) / 100.0;
                let expected =
                    (easing.apply(start + (end - start) * progress) - low) / (high - low);
                assert!(
                    (section.apply(progress) - expected).abs() < 1e-4,
                    "{easing:?} from {start} to {end} at {progress}"
                );
            }
        }
    }

    #[test]
    fn a_section_along_which_progress_barely_moves_has_no_timing_function() {
        let flat_start = Easing::CubicBezier(0.3, 0.0, 0.7, 0.0);
        assert!(flat_start.section(0.0, 1e-4).is_none());
        assert!(flat_start.section(0.0, 0.1).is_some());
    }

    #[test]
    fn numbers_are_trimmed() {
        assert_eq!(fmt_num(1.0), "1");
        assert_eq!(fmt_num(-0.000_01), "0");
        assert_eq!(fmt_num(2.345_678), "2.3457");
    }
}
