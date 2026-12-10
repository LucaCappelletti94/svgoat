//! Configurable theme fixtures.

use svgoat::Theme;
use svgoat::theme::{Pattern, Role, ThemeSpec};

/// Supplies base paints and optional additional roles.
#[derive(Clone, Copy)]
pub struct ThemeFixture {
    /// Colour assigned to the ink role.
    pub ink: &'static str,
    /// Minimum perceptual distance between role colours.
    pub min_delta_e: f64,
    /// Additional role names, colours and patterns.
    pub roles: &'static [(&'static str, &'static str, Option<Pattern>)],
}

/// Base fixture for compositing tests.
pub const DEFAULT: ThemeFixture = ThemeFixture {
    ink: "#1A1A1A",
    min_delta_e: 10.0,
    roles: &[],
};

/// Base fixture for mechanical scenes.
pub const MECHANICS: ThemeFixture = ThemeFixture {
    ink: "#0F172B",
    min_delta_e: 8.0,
    ..DEFAULT
};

impl ThemeFixture {
    /// Constructs the configured theme.
    ///
    /// # Panics
    /// Panics if a colour or theme specification is invalid.
    #[must_use]
    pub fn build(self) -> Theme {
        let roles = [("ink", self.ink, None), ("paper", "#FFFFFF", None)]
            .into_iter()
            .chain(self.roles.iter().copied())
            .map(|(name, color, pattern)| {
                (
                    name.to_owned(),
                    Role {
                        color: color.parse().expect("The fixture colour parses."),
                        pattern,
                    },
                )
            })
            .collect();
        Theme::new(ThemeSpec {
            min_delta_e: self.min_delta_e,
            roles,
        })
        .expect("The fixture theme is valid.")
    }
}
