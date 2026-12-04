#![doc = include_str!("../README.md")]

pub mod asset;
pub mod color;
pub mod compile;
pub mod geom;
pub mod params;
pub mod theme;
pub mod time;
pub mod timeline;
pub mod xml;

pub use asset::{Asset, AssetInfo, SvgAsset};
pub use compile::{RenderCtx, Repeat};
pub use geom::{Point, Rect, ViewBox};
pub use params::{Binding, ParamValue, Params, Value, Values};
pub use theme::{Theme, ThemeSpec};
pub use time::{Ease, Easing, EasingFn};
pub use xml::Svg;
