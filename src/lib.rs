#![doc = include_str!("../README.md")]

pub mod animation;
pub mod asset;
pub mod camera;
pub mod cast;
pub mod color;
pub mod compile;
pub mod composite;
pub mod connector;
pub mod diagnostic;
pub mod font;
pub mod gallery;
pub mod geom;
pub mod grains;
pub mod light;
pub mod liquid;
pub mod manifest;
pub mod material;
pub mod mechanics;
pub mod params;
mod path;
pub mod playlist;
pub mod registry;
#[cfg(feature = "render")]
pub mod render;
mod sanitise;
pub mod scene;
pub mod sequence;
pub mod state;
pub mod stdlib;
pub mod storyboard;
pub mod theme;
pub mod time;
pub mod timeline;
pub mod xml;

pub use animation::{
    AnimError, Animation, AnimationContext, AnimationKind, Overlay, ParamKind, ParamSpec,
    Requirements, Showing, TargetPath, TargetPoint, TargetReq,
};
pub use asset::{Asset, AssetInfo, SvgAsset};
pub use cast::{
    Cast, DrawingNeeds, Drawn, DrawnInstance, Fill, Fit, FitError, Fits, Lack, Measured, Needs,
    Placeholder, Redraw, RedrawError, Unmet,
};
pub use compile::{RenderCtx, Repeat};
pub use composite::{Composite, CompositeStep};
pub use diagnostic::{
    BuildError, Built, CameraError, CompositeError, DepthError, Diagnostic, DiagnosticCode,
    LightError, MechanicsError, PlaceError, PlacingError, PullError, ReleaseError, Severity,
};
pub use font::{Font, FontError};
pub use geom::{Point, Rect, ViewBox};
pub use grains::{GrainState, Grains, Heap};
pub use light::{Light, LightState, Source};
pub use material::{Material, MaterialError};
pub use mechanics::{Bodies, Fracture, Hinge, Hold, JointState, Mechanics, PartMechanics};
pub use params::{AnchorPoint, Binding, ParamValue, Params, Value, Values};
pub use registry::Registry;
pub use scene::{
    Aligned, Allowances, Caption, DisplaySpec, InstanceSpec, Position, Scene, SceneBuilder,
    SceneSpec, Seam, StandardScene, StepSpec,
};
pub use sequence::{
    CameraMove, Dissolve, Fade, FadeOut, Join, MismatchPolicy, MoveFade, MoveFadeOut, Reframe,
    Sequence, SequenceBuilder,
};
pub use state::SceneState;
pub use theme::{Theme, ThemeSpec};
pub use time::{Ease, Easing, EasingFn};
pub use xml::Svg;
