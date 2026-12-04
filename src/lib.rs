#![doc = include_str!("../README.md")]

pub mod color;
pub mod geom;
pub mod params;
pub mod theme;
pub mod time;
pub mod xml;

pub use geom::{Point, Rect, ViewBox};
pub use params::{Binding, ParamValue, Params, Value, Values};
pub use theme::{Theme, ThemeSpec};
pub use time::{Ease, Easing, EasingFn};
pub use xml::Svg;
