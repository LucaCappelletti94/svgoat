//! sRGB colours, CIELAB, CIEDE2000 and colour-vision-deficiency simulation.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An opaque sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

/// A text that is not a `#rgb` or `#rrggbb` colour.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a #rrggbb colour")]
pub struct ParseColorError(pub String);

impl FromStr for Color {
    type Err = ParseColorError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || ParseColorError(text.to_owned());
        let hex = text.trim().strip_prefix('#').ok_or_else(error)?;
        let digits: Vec<u8> = hex
            .chars()
            .map(|digit| {
                digit
                    .to_digit(16)
                    .and_then(|value| u8::try_from(value).ok())
            })
            .collect::<Option<_>>()
            .ok_or_else(error)?;
        match digits.as_slice() {
            [r, g, b] => Ok(Self::new(r * 17, g * 17, b * 17)),
            [r1, r2, g1, g2, b1, b2] => Ok(Self::new(r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2)),
            _ => Err(error()),
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// A simulated colour vision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Vision {
    /// Typical trichromat.
    Normal,
    /// Missing long-wavelength cones.
    Protanopia,
    /// Missing medium-wavelength cones.
    Deuteranopia,
    /// Missing short-wavelength cones.
    Tritanopia,
}

impl Vision {
    /// Every vision the theme check compares under.
    pub const ALL: [Self; 4] = [
        Self::Normal,
        Self::Protanopia,
        Self::Deuteranopia,
        Self::Tritanopia,
    ];

    /// Machado, Oliveira and Fernandes (2009) matrices at full severity, on linear RGB.
    fn matrix(self) -> Option<[[f64; 3]; 3]> {
        Some(match self {
            Self::Normal => return None,
            Self::Protanopia => [
                [0.152_286, 1.052_583, -0.204_868],
                [0.114_503, 0.786_281, 0.099_216],
                [-0.003_882, -0.048_116, 1.051_998],
            ],
            Self::Deuteranopia => [
                [0.367_322, 0.860_646, -0.227_968],
                [0.280_085, 0.672_501, 0.047_413],
                [-0.011_820, 0.042_940, 0.968_881],
            ],
            Self::Tritanopia => [
                [1.255_528, -0.076_749, -0.178_779],
                [-0.078_411, 0.930_809, 0.147_602],
                [0.004_733, 0.691_367, 0.303_900],
            ],
        })
    }
}

/// A CIELAB colour under D65.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lab {
    /// Lightness.
    pub l: f64,
    /// Green–red axis.
    pub a: f64,
    /// Blue–yellow axis.
    pub b: f64,
}

fn to_linear(channel: u8) -> f64 {
    let unit = f64::from(channel) / 255.0;
    if unit <= 0.040_45 {
        unit / 12.92
    } else {
        libm::pow((unit + 0.055) / 1.055, 2.4)
    }
}

fn to_gamma(linear: f64) -> u8 {
    let linear = linear.clamp(0.0, 1.0);
    let unit = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * libm::pow(linear, 1.0 / 2.4) - 0.055
    };
    debug_assert!(unit.is_finite(), "clamped input keeps the channel finite");
    // Deliberate quantization of a unit float to a byte.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded and clamped to 0..=255"
    )]
    let channel = (unit * 255.0).round().clamp(0.0, 255.0) as u8;
    channel
}

impl Color {
    /// Builds a colour from channels.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Linear mix towards `other`, `amount` 0 giving `other` and 1 giving `self`.
    #[must_use]
    pub fn tint(self, other: Self, amount: f64) -> Self {
        let mix = |a: u8, b: u8| to_gamma(to_linear(a) * amount + to_linear(b) * (1.0 - amount));
        Self::new(
            mix(self.r, other.r),
            mix(self.g, other.g),
            mix(self.b, other.b),
        )
    }

    /// The colour as seen under `vision`.
    #[must_use]
    pub fn simulate(self, vision: Vision) -> Self {
        let Some(matrix) = vision.matrix() else {
            return self;
        };
        let rgb = [to_linear(self.r), to_linear(self.g), to_linear(self.b)];
        let row = |index: usize| {
            let coefficients: [f64; 3] = matrix[index];
            to_gamma(coefficients.iter().zip(rgb).map(|(c, v)| c * v).sum())
        };
        Self::new(row(0), row(1), row(2))
    }

    /// CIELAB coordinates under D65.
    #[must_use]
    #[expect(clippy::many_single_char_names, reason = "colour-science notation")]
    pub fn lab(self) -> Lab {
        let (r, g, b) = (to_linear(self.r), to_linear(self.g), to_linear(self.b));
        let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
        let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
        let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
        let delta: f64 = 6.0 / 29.0;
        let f = |t: f64| {
            if t > delta * delta * delta {
                libm::cbrt(t)
            } else {
                t / (3.0 * delta * delta) + 4.0 / 29.0
            }
        };
        let (fx, fy, fz) = (f(x), f(y), f(z));
        Lab {
            l: 116.0 * fy - 16.0,
            a: 500.0 * (fx - fy),
            b: 200.0 * (fy - fz),
        }
    }

    /// CIEDE2000 difference to `other`.
    #[must_use]
    pub fn delta_e(self, other: Self) -> f64 {
        ciede2000(self.lab(), other.lab())
    }
}

/// CIEDE2000 colour difference with unit weights (Sharma, Wu and Dalal, 2005).
#[must_use]
pub fn ciede2000(first: Lab, second: Lab) -> f64 {
    let pow7 = |value: f64| libm::pow(value, 7.0);
    let c_bar = f64::midpoint(
        libm::hypot(first.a, first.b),
        libm::hypot(second.a, second.b),
    );
    let g = 0.5 * (1.0 - (pow7(c_bar) / (pow7(c_bar) + pow7(25.0))).sqrt());
    let (a1, a2) = ((1.0 + g) * first.a, (1.0 + g) * second.a);
    let (c1, c2) = (libm::hypot(a1, first.b), libm::hypot(a2, second.b));
    let hue = |b: f64, a: f64| {
        if a == 0.0 && b == 0.0 {
            0.0
        } else {
            libm::atan2(b, a).to_degrees().rem_euclid(360.0)
        }
    };
    let (h1, h2) = (hue(first.b, a1), hue(second.b, a2));
    let delta_l = second.l - first.l;
    let delta_c = c2 - c1;
    let delta_h_angle = if c1 * c2 == 0.0 {
        0.0
    } else if (h2 - h1).abs() <= 180.0 {
        h2 - h1
    } else if h2 - h1 > 180.0 {
        h2 - h1 - 360.0
    } else {
        h2 - h1 + 360.0
    };
    let delta_h = 2.0 * (c1 * c2).sqrt() * libm::sin(delta_h_angle.to_radians() / 2.0);
    let l_bar = f64::midpoint(first.l, second.l);
    let c_bar_prime = f64::midpoint(c1, c2);
    let h_bar = if c1 * c2 == 0.0 {
        h1 + h2
    } else if (h1 - h2).abs() <= 180.0 {
        f64::midpoint(h1, h2)
    } else if h1 + h2 < 360.0 {
        (h1 + h2 + 360.0) / 2.0
    } else {
        (h1 + h2 - 360.0) / 2.0
    };
    let t = 1.0 - 0.17 * libm::cos((h_bar - 30.0).to_radians())
        + 0.24 * libm::cos((2.0 * h_bar).to_radians())
        + 0.32 * libm::cos((3.0 * h_bar + 6.0).to_radians())
        - 0.20 * libm::cos((4.0 * h_bar - 63.0).to_radians());
    let hue_distance = (h_bar - 275.0) / 25.0;
    let delta_theta = 30.0 * libm::exp(-(hue_distance * hue_distance));
    let r_c = 2.0 * (pow7(c_bar_prime) / (pow7(c_bar_prime) + pow7(25.0))).sqrt();
    let lightness_distance = l_bar - 50.0;
    let s_l = 1.0
        + 0.015 * (lightness_distance * lightness_distance)
            / (20.0 + lightness_distance * lightness_distance).sqrt();
    let s_c = 1.0 + 0.045 * c_bar_prime;
    let s_h = 1.0 + 0.015 * c_bar_prime * t;
    let r_t = -libm::sin((2.0 * delta_theta).to_radians()) * r_c;
    let (l_term, c_term, h_term) = (delta_l / s_l, delta_c / s_c, delta_h / s_h);
    (l_term * l_term + c_term * c_term + h_term * h_term + r_t * c_term * h_term).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_short_and_long_hex() {
        assert_eq!("#fff".parse::<Color>().unwrap(), Color::new(255, 255, 255));
        assert_eq!("#009E73".parse::<Color>().unwrap(), Color::new(0, 158, 115));
        assert!("009E73".parse::<Color>().is_err());
        assert!("#12345".parse::<Color>().is_err());
        assert_eq!(Color::new(0, 158, 115).to_string(), "#009E73");
    }

    /// Reference pairs from Sharma, Wu and Dalal's CIEDE2000 test data.
    #[test]
    fn ciede2000_matches_reference_data() {
        let cases = [
            ((50.0, 2.6772, -79.7751), (50.0, 0.0, -82.7485), 2.0425),
            ((50.0, -1.3802, -84.2814), (50.0, 0.0, -82.7485), 1.0),
            ((50.0, 2.5, 0.0), (73.0, 25.0, -18.0), 27.1492),
            (
                (60.2574, -34.0099, 36.2677),
                (60.4626, -34.1751, 39.4387),
                1.2644,
            ),
            ((2.0776, 0.0795, -1.135), (0.9033, -0.0636, -0.5514), 0.9082),
        ];
        for ((l1, a1, b1), (l2, a2, b2), expected) in cases {
            let got = ciede2000(
                Lab {
                    l: l1,
                    a: a1,
                    b: b1,
                },
                Lab {
                    l: l2,
                    a: a2,
                    b: b2,
                },
            );
            assert!((got - expected).abs() < 1e-3, "{got} != {expected}");
        }
    }

    #[test]
    fn red_and_green_collapse_under_deuteranopia() {
        let red = Color::new(200, 60, 40);
        let green = Color::new(90, 130, 40);
        let normal = red.delta_e(green);
        let deutan = red
            .simulate(Vision::Deuteranopia)
            .delta_e(green.simulate(Vision::Deuteranopia));
        assert!(deutan < normal / 2.0, "{deutan} vs {normal}");
    }
}
