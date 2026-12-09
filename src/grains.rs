//! Matter made of many grains, stated as one instance whose asset draws one grain.
//!
//! The grains fall, heap at a slope their friction sets, give way to the bodies that meet them and
//! push those back, flow when their container turns or shakes, and lie asleep once still until
//! something moves them again.

use serde::{Deserialize, Serialize};

/// A mass of grains, each drawn as the asset of the instance stating it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grains {
    /// Number of grains the scene starts with.
    pub count: u32,
}

impl Grains {
    /// A mass of `count` grains.
    #[must_use]
    pub fn new(count: u32) -> Self {
        Self { count }
    }
}

/// Where the grains of a mass lie and how they move at one instant, as the scene it continues
/// leaves them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Heap {
    /// Each grain, in the asset units of the mass.
    pub grains: Vec<GrainState>,
}

/// One grain at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GrainState {
    /// Centre in the asset units of its mass.
    pub at: [f64; 2],
    /// Velocity in those units per second, relative to its container when it lies in one.
    pub velocity: [f64; 2],
    /// Whether it lies at rest, asleep until something moves it.
    pub resting: bool,
    /// Its size as a share of the grain its asset draws.
    pub size: f64,
}

impl Default for GrainState {
    fn default() -> Self {
        Self {
            at: [0.0; 2],
            velocity: [0.0; 2],
            resting: false,
            size: 1.0,
        }
    }
}

impl Heap {
    /// Whether `other` holds as many grains, each within `tolerance` units of where this one
    /// puts it, moving within `tolerance` units per second of its velocity here, resting as it
    /// rests here and of a size within 0.01 of its size here.
    #[must_use]
    pub fn close(&self, other: &Self, tolerance: f64) -> bool {
        let near = |first: [f64; 2], second: [f64; 2]| {
            (first[0] - second[0]).abs() <= tolerance && (first[1] - second[1]).abs() <= tolerance
        };
        self.grains.len() == other.grains.len()
            && self.grains.iter().zip(&other.grains).all(|(one, another)| {
                near(one.at, another.at)
                    && near(one.velocity, another.velocity)
                    && one.resting == another.resting
                    && (one.size - another.size).abs() <= 0.01
            })
    }
}
