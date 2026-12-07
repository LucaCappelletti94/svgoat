//! Generic assets and animations every registry starts with.

pub mod assets;
pub mod composites;
pub mod indicators;
pub mod motions;
pub mod process;
pub mod timed;

use crate::registry::Registry;

/// Registers the standard library.
pub fn register(registry: &mut Registry) {
    assets::register(registry);
    motions::register(registry);
    process::register(registry);
    timed::register(registry);
    indicators::register(registry);
    composites::register(registry);
}
