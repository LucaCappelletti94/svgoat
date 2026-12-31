//! What drawings say they are made of, by the name `data-material` gives.

use serde::{Deserialize, Serialize};

/// How a material weighs, breaks and is taken up, each value stated once for every scene that reads
/// it from the drawing of a fill.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
    /// Mass per square scene unit, as [`Mechanics::density`](crate::Mechanics::density).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    /// Energy one scene unit of crack takes, as
    /// [`Fracture::toughness`](crate::Fracture::toughness).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toughness: Option<f64>,
    /// Side of the square whose area is the least a piece paints, as
    /// [`Fracture::smallest`](crate::Fracture::smallest).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smallest: Option<f64>,
    /// Seconds of stirring before a liquid takes up a grain, as
    /// [`Uptake::seconds`](crate::liquid::Uptake::seconds).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

impl Material {
    /// A material stating nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the mass per square scene unit.
    #[must_use]
    pub fn density(mut self, density: f64) -> Self {
        self.density = Some(density);
        self
    }

    /// Sets the energy one scene unit of crack takes.
    #[must_use]
    pub fn toughness(mut self, toughness: f64) -> Self {
        self.toughness = Some(toughness);
        self
    }

    /// Sets the side of the square whose area is the least a piece paints.
    #[must_use]
    pub fn smallest(mut self, smallest: f64) -> Self {
        self.smallest = Some(smallest);
        self
    }

    /// Sets the seconds of stirring before a liquid takes up a grain.
    #[must_use]
    pub fn seconds(mut self, seconds: f64) -> Self {
        self.seconds = Some(seconds);
        self
    }

    /// Fails on the first value it states that is not positive and finite.
    pub(crate) fn check(&self) -> Result<(), MaterialError> {
        for (setting, value) in [
            ("density", self.density),
            ("toughness", self.toughness),
            ("smallest", self.smallest),
            ("seconds", self.seconds),
        ] {
            if let Some(value) = value
                && !(value.is_finite() && value > 0.0)
            {
                return Err(MaterialError::OutOfRange { setting, value });
            }
        }
        Ok(())
    }
}

/// Why the material a drawing names gives a scene nothing to read.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum MaterialError {
    /// The registry holds none of its name.
    #[error("is not registered")]
    Unregistered,
    /// It leaves out a value the scene reads and does not state itself.
    #[error("states no {0}")]
    Unstated(&'static str),
    /// A value is not a positive finite number.
    #[error("states a {setting} of {value}, which is not positive and finite")]
    OutOfRange {
        /// Name of the value.
        setting: &'static str,
        /// Rejected value.
        value: f64,
    },
}
