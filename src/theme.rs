//! Semantic colour roles, the colour-blind check, and colour token resolution.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::color::{Color, Vision};
use crate::time::fmt_num;
use crate::xml::Element;

/// The two roles every theme must define.
pub const INK: &str = "ink";
/// Background and equipment fill role.
pub const PAPER: &str = "paper";

/// A texture layered over a role's fill so it reads without colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pattern {
    /// Scattered dots.
    Dots,
    /// Diagonal lines.
    Hatch,
    /// Crossed diagonal lines.
    CrossHatch,
    /// Horizontal wavy lines.
    Waves,
}

/// One semantic colour.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Role {
    /// The colour.
    pub color: Color,
    /// Optional texture cue for fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<Pattern>,
}

/// Theme input, as loaded by the caller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeSpec {
    /// Minimum CIEDE2000 difference between any two roles under every simulated vision.
    pub min_delta_e: f64,
    /// Roles by name; must include `ink` and `paper`.
    pub roles: BTreeMap<String, Role>,
}

/// Two roles too close to tell apart under one vision.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IndistinctPair {
    /// First role.
    pub first: String,
    /// Second role.
    pub second: String,
    /// Vision under which they collapse.
    pub vision: Vision,
    /// Measured CIEDE2000 difference.
    pub delta_e: f64,
}

/// A theme that cannot be used.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ThemeError {
    /// `ink` or `paper` is missing.
    #[error("theme lacks the `{0}` role")]
    MissingRole(&'static str),
    /// The threshold is negative or not finite.
    #[error("min_delta_e must be a finite non-negative number, got {0}")]
    InvalidThreshold(f64),
    /// A role name is not a lowercase identifier.
    #[error("role name `{0}` must match [a-z][a-z0-9_-]*")]
    InvalidName(String),
    /// Pairs below the threshold.
    #[error("{} role pair(s) fail the colour-blind check, first: {} vs {} under {:?} (ΔE00 {:.1})", .0.len(), .0[0].first, .0[0].second, .0[0].vision, .0[0].delta_e)]
    Indistinct(Vec<IndistinctPair>),
}

/// A validated set of colour roles.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    spec: ThemeSpec,
}

/// A colour attribute value after resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Paint {
    /// Left as written (`none`, `url(#…)`, `inherit`).
    Keep,
    /// Replaced by this value.
    Value(Resolved),
}

/// The theme's colour for a paint, with the CSS value that follows the page's role variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The theme's colour, or a pattern reference.
    pub literal: String,
    /// `var(--svgoat-ROLE, #HEX)`, a `color-mix` of two for a tint, or `None` for a pattern.
    pub themed: Option<String>,
}

/// Prefix of the CSS custom property a page sets to recolour a role.
pub const VARIABLE_PREFIX: &str = "--svgoat-";

/// `var(--svgoat-ROLE, #HEX)`.
fn variable(role: &str, color: Color) -> String {
    format!("var({VARIABLE_PREFIX}{role}, {color})")
}

/// A colour value the theme does not allow.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PaintError {
    /// A literal colour that is no role's colour.
    #[error("colour `{0}` is not in the theme")]
    NotInTheme(String),
    /// A `role:` token naming no role.
    #[error("unknown role `{0}`")]
    UnknownRole(String),
    /// A malformed tint percentage.
    #[error("bad tint in `{0}`, expected role:NAME/0..100")]
    BadTint(String),
    /// A `paint:` token that is not of its form.
    #[error("paint `{0}` is not written `paint:KEY/NAME` or `paint:KEY/VIEW/NAME`")]
    BadReference(String),
}

/// Whether `name` can name a role.
pub(crate) fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '_'
                || character == '-'
        })
}

impl Theme {
    /// Validates roles and runs the colour-blind check.
    ///
    /// # Errors
    /// [`ThemeError`] when a base role is missing, a name or the threshold is invalid,
    /// or two roles fall below `min_delta_e` under any [`Vision`].
    pub fn new(spec: ThemeSpec) -> Result<Self, ThemeError> {
        for required in [INK, PAPER] {
            if !spec.roles.contains_key(required) {
                return Err(ThemeError::MissingRole(required));
            }
        }
        if !spec.min_delta_e.is_finite() || spec.min_delta_e < 0.0 {
            return Err(ThemeError::InvalidThreshold(spec.min_delta_e));
        }
        if let Some(name) = spec.roles.keys().find(|name| !valid_name(name)) {
            return Err(ThemeError::InvalidName(name.clone()));
        }
        let failures = Self::check(&spec);
        if failures.is_empty() {
            Ok(Self { spec })
        } else {
            Err(ThemeError::Indistinct(failures))
        }
    }

    /// Every role pair below the threshold, under every vision.
    fn check(spec: &ThemeSpec) -> Vec<IndistinctPair> {
        let roles: Vec<(&String, &Role)> = spec.roles.iter().collect();
        let mut failures = Vec::new();
        for (index, (first, first_role)) in roles.iter().enumerate() {
            for (second, second_role) in &roles[index + 1..] {
                for vision in Vision::ALL {
                    let delta_e = first_role
                        .color
                        .simulate(vision)
                        .delta_e(second_role.color.simulate(vision));
                    if delta_e < spec.min_delta_e {
                        failures.push(IndistinctPair {
                            first: (*first).clone(),
                            second: (*second).clone(),
                            vision,
                            delta_e,
                        });
                    }
                }
            }
        }
        failures
    }

    /// The validated input.
    #[must_use]
    pub fn spec(&self) -> &ThemeSpec {
        &self.spec
    }

    /// A role by name.
    #[must_use]
    pub fn role(&self, name: &str) -> Option<&Role> {
        self.spec.roles.get(name)
    }

    /// The `ink` colour.
    #[must_use]
    pub fn ink(&self) -> Color {
        self.spec.roles[INK].color
    }

    /// The `paper` colour.
    #[must_use]
    pub fn paper(&self) -> Color {
        self.spec.roles[PAPER].color
    }

    /// DOM id of a role's fill pattern.
    #[must_use]
    pub fn pattern_id(role: &str) -> String {
        format!("svgoat-pattern-{role}")
    }

    /// Resolves a `role:NAME[/PCT]` token, `fill` permitting a pattern.
    ///
    /// # Errors
    /// [`PaintError`] for unknown roles or bad tints.
    pub fn resolve_role(&self, token: &str, fill: bool) -> Result<Resolved, PaintError> {
        let (name, tint) = match token.split_once('/') {
            Some((name, tint)) => {
                let percent: f64 = tint
                    .parse()
                    .map_err(|_| PaintError::BadTint(token.to_owned()))?;
                if !(0.0..=100.0).contains(&percent) {
                    return Err(PaintError::BadTint(token.to_owned()));
                }
                (name, Some(percent))
            }
            None => (token, None),
        };
        let role = self
            .role(name)
            .ok_or_else(|| PaintError::UnknownRole(name.to_owned()))?;
        Ok(match (tint, role.pattern) {
            (Some(percent), _) => Resolved {
                literal: role.color.tint(self.paper(), percent / 100.0).to_string(),
                themed: Some(format!(
                    "color-mix(in srgb-linear, {} {}%, {})",
                    variable(name, role.color),
                    fmt_num(percent),
                    variable(PAPER, self.paper())
                )),
            },
            (None, Some(_)) if fill => Resolved {
                literal: format!("url(#{})", Self::pattern_id(name)),
                themed: None,
            },
            (None, _) => Resolved {
                literal: role.color.to_string(),
                themed: Some(variable(name, role.color)),
            },
        })
    }

    /// Resolves any colour value an asset may contain; `slots` maps `slot:NAME` to role tokens.
    ///
    /// # Errors
    /// [`PaintError`] for colours outside the theme and unknown roles.
    pub fn resolve(
        &self,
        value: &str,
        fill: bool,
        slot: &dyn Fn(&str) -> String,
    ) -> Result<Paint, PaintError> {
        let value = value.trim();
        if let Some(token) = value.strip_prefix("role:") {
            return self.resolve_role(token, fill).map(Paint::Value);
        }
        if let Some(name) = value.strip_prefix("slot:") {
            return self.resolve_role(&slot(name), fill).map(Paint::Value);
        }
        if matches!(value, "none" | "inherit" | "transparent") || value.starts_with("url(") {
            return Ok(Paint::Keep);
        }
        if value.eq_ignore_ascii_case("currentcolor") {
            return self.resolve_role(INK, false).map(Paint::Value);
        }
        let parsed: svgtypes::Color = value
            .parse()
            .map_err(|_| PaintError::NotInTheme(value.to_owned()))?;
        if parsed.alpha != 255 {
            return Err(PaintError::NotInTheme(value.to_owned()));
        }
        let color = Color::new(parsed.red, parsed.green, parsed.blue);
        let (name, _) = self
            .spec
            .roles
            .iter()
            .find(|(_, role)| role.color == color)
            .ok_or_else(|| PaintError::NotInTheme(value.to_owned()))?;
        Ok(Paint::Value(Resolved {
            literal: color.to_string(),
            themed: Some(variable(name, color)),
        }))
    }

    /// `<pattern>` definitions for roles that have one.
    #[must_use]
    pub fn pattern_defs(&self) -> Vec<Element> {
        let ink = self.ink().to_string();
        let themed_ink = variable(INK, self.ink());
        self.spec
            .roles
            .iter()
            .filter_map(|(name, role)| role.pattern.map(|pattern| (name, role, pattern)))
            .map(|(name, role, pattern)| {
                let size = 6.0;
                let mut element = Element::new("pattern")
                    .with("id", Self::pattern_id(name))
                    .with("patternUnits", "userSpaceOnUse")
                    .with("width", fmt_num(size))
                    .with("height", fmt_num(size))
                    .child(
                        Element::new("rect")
                            .with("width", fmt_num(size))
                            .with("height", fmt_num(size))
                            .with("fill", role.color.to_string())
                            .with("style", format!("fill:{}", variable(name, role.color))),
                    );
                let texture = |d: &str| {
                    Element::new("path")
                        .with("d", d)
                        .with("stroke", ink.clone())
                        .with("style", format!("stroke:{themed_ink}"))
                        .with("stroke-opacity", "0.35")
                        .with("stroke-width", "0.75")
                        .with("fill", "none")
                };
                match pattern {
                    Pattern::Dots => element.push(
                        Element::new("circle")
                            .with("cx", "3")
                            .with("cy", "3")
                            .with("r", "0.9")
                            .with("fill", ink.clone())
                            .with("style", format!("fill:{themed_ink}"))
                            .with("fill-opacity", "0.35"),
                    ),
                    Pattern::Hatch => element.push(texture("M-1 1L1 -1M0 6L6 0M5 7L7 5")),
                    Pattern::CrossHatch => {
                        element.push(texture(
                            "M-1 1L1 -1M0 6L6 0M5 7L7 5M-1 5L1 7M0 0L6 6M5 -1L7 1",
                        ));
                    }
                    Pattern::Waves => element.push(texture("M0 3Q1.5 1.5 3 3T6 3")),
                }
                element
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(hex: &str) -> Role {
        Role {
            color: hex.parse().unwrap(),
            pattern: None,
        }
    }

    fn spec(extra: &[(&str, &str)], min_delta_e: f64) -> ThemeSpec {
        let mut roles: BTreeMap<String, Role> = [("ink", "#1A1A1A"), ("paper", "#FFFFFF")]
            .iter()
            .map(|(k, v)| ((*k).to_owned(), role(v)))
            .collect();
        roles.extend(extra.iter().map(|(k, v)| ((*k).to_owned(), role(v))));
        ThemeSpec { min_delta_e, roles }
    }

    #[test]
    fn okabe_ito_subset_passes_at_ten() {
        let theme = Theme::new(spec(
            &[
                ("sample", "#009E73"),
                ("solvent", "#56B4E9"),
                ("extract", "#CC79A7"),
                ("danger", "#D55E00"),
            ],
            10.0,
        ));
        assert!(theme.is_ok(), "{theme:?}");
    }

    #[test]
    fn red_green_pair_fails_under_deuteranopia() {
        let Err(ThemeError::Indistinct(failures)) =
            Theme::new(spec(&[("stop", "#D62728"), ("go", "#7F7F00")], 10.0))
        else {
            panic!("expected a colour-blind failure");
        };
        assert!(failures.iter().any(|pair| pair.vision != Vision::Normal));
    }

    #[test]
    fn missing_base_role_is_rejected() {
        let mut theme = spec(&[], 5.0);
        theme.roles.remove("paper");
        assert_eq!(Theme::new(theme), Err(ThemeError::MissingRole("paper")));
    }

    #[test]
    fn literal_colours_must_be_role_colours() {
        let theme = Theme::new(spec(&[("fluid", "#56B4E9")], 5.0)).unwrap();
        let no_slots = |_: &str| String::from("ink");
        let fluid = Paint::Value(Resolved {
            literal: "#56B4E9".into(),
            themed: Some("var(--svgoat-fluid, #56B4E9)".into()),
        });
        assert_eq!(theme.resolve("#56b4e9", true, &no_slots), Ok(fluid.clone()));
        assert_eq!(
            theme.resolve("red", true, &no_slots),
            Err(PaintError::NotInTheme("red".into()))
        );
        assert_eq!(theme.resolve("role:fluid", true, &no_slots), Ok(fluid));
        assert_eq!(
            theme.resolve("slot:x", true, &no_slots),
            Ok(Paint::Value(Resolved {
                literal: "#1A1A1A".into(),
                themed: Some("var(--svgoat-ink, #1A1A1A)".into()),
            }))
        );
        assert_eq!(theme.resolve("url(#a)", true, &no_slots), Ok(Paint::Keep));
        assert!(matches!(
            theme.resolve("role:nope", true, &no_slots),
            Err(PaintError::UnknownRole(_))
        ));
    }
}
