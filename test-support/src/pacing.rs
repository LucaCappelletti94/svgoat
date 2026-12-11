//! Allowances for scenes whose pacing a test leaves aside.

use core::time::Duration;

use svgoat::Allowances;

/// Allowances no test scene outlasts or falls short of, so its build raises none of `Resting`,
/// `Recurring`, `Rushed`, `Brief`, `Speeding` and `Crowded`.
pub const UNPACED: Allowances = Allowances {
    rest: Duration::from_secs(3600),
    recurrence: Duration::from_secs(3600),
    grace: Duration::ZERO,
    followed_grace: Duration::ZERO,
    reading_speed: f64::INFINITY,
    least_reading: Duration::ZERO,
    least_step: Duration::ZERO,
    top_speed: f64::INFINITY,
    handoff: Duration::from_secs(3600),
    cover_share: 0.05,
    cover_time: Duration::from_millis(100),
};
