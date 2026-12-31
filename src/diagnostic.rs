//! Build results: hard failures in [`BuildError`], everything else as [`Diagnostic`]s.

use std::fmt;

use serde::Serialize;

use crate::cast::{FitError, RedrawError, Unmet};
use crate::material::MaterialError;
use crate::state::{CameraState, StateDifference};
use crate::theme::PaintError;

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    /// Likely a visible defect.
    Warning,
    /// Worth knowing, harmless.
    Note,
}

/// What a diagnostic is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiagnosticCode {
    /// Consecutive scenes do not join; a fade was inserted.
    StateMismatch,
    /// An instance leaves the view box.
    OutOfBounds,
    /// A key has no value and renders as `—`.
    MissingValue,
    /// Two steps drive the same property of the same element at once.
    PropertyConflict,
    /// The scene has more elements than its limit.
    ElementLimit,
    /// An instance whose asset paints something is never visible.
    NeverVisible,
    /// A colour slot has no role binding and falls back to a grey of ink.
    UnboundSlot,
    /// An instance of the outgoing scene of a dissolve is still on screen when its camera move ends.
    StillOnScreen,
    /// An animation reported something.
    Animation,
    /// A liquid still moves in its container when the scene ends.
    Sloshing,
    /// Most of the surface of a moving liquid stays behind what its container draws over it.
    HiddenSurface,
    /// Bodies or grains of the model still move when the scene ends.
    Settling,
    /// A joint of the model cannot hold what its drawing hangs on it and starts yielding.
    Overloaded,
    /// Liquid poured out of a container lands in no open mouth and falls out of view.
    Spilled,
    /// Liquid poured out of a container still falls when the scene ends.
    Pouring,
    /// A tool draws up or lets out less liquid than its steps state.
    ShortTransfer,
    /// Two bodies that follow their keys pass through each other.
    PassingThrough,
    /// Nothing the camera shows changes for longer than the scene allows.
    Resting,
    /// The scene moves but shows only pictures it showed before, for longer than it allows.
    Recurring,
    /// A step waits for others to end though it could start with them.
    Waiting,
    /// A step starts before the viewer took in what the step before it told.
    Rushed,
    /// A step that tells something is over before the eye can follow it.
    Brief,
    /// A drawing crosses the screen faster than the eye can track it.
    Speeding,
    /// Two steps that tell something on instances apart play at once, splitting the eye.
    Crowded,
    /// A drawing covers what the viewer must read of another.
    Covered,
}

/// Where a diagnostic points.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Location {
    /// Scene id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// Instance id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Asset registry name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// Time range in seconds within the scene.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<(f64, f64)>,
}

/// A non-fatal finding returned next to the build output.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagnostic {
    /// Category.
    pub code: DiagnosticCode,
    /// Seriousness.
    pub severity: Severity,
    /// Human-readable description.
    pub message: String,
    /// Where it applies.
    pub location: Location,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        write!(formatter, "{severity}[{:?}]", self.code)?;
        let location = &self.location;
        for part in [&location.scene, &location.instance, &location.asset]
            .into_iter()
            .flatten()
        {
            write!(formatter, " {part}")?;
        }
        if let Some((from, to)) = location.time {
            write!(formatter, " @{from:.2}–{to:.2}s")?;
        }
        write!(formatter, ": {}", self.message)
    }
}

/// A successful build and its diagnostics.
#[derive(Debug, Clone)]
pub struct Built<T> {
    /// The built value.
    pub output: T,
    /// Warnings and notes, never fatal.
    pub diagnostics: Vec<Diagnostic>,
}

impl<T> Built<T> {
    /// Diagnostics of one severity.
    pub fn with_severity(&self, severity: Severity) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(move |diagnostic| diagnostic.severity == severity)
    }
}

/// `unmet` in one line.
fn listed(unmet: &[Unmet]) -> String {
    let unmet: Vec<String> = unmet.iter().map(ToString::to_string).collect();
    unmet.join(", ")
}

/// A build that cannot produce output.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BuildError {
    /// A scene id cannot form an unambiguous CSS identifier.
    #[error("invalid scene id `{0}`")]
    InvalidSceneId(String),
    /// No asset is registered under the name.
    #[error("scene `{scene}`: unknown asset `{name}`")]
    UnknownAsset {
        /// Scene id.
        scene: String,
        /// Requested name.
        name: String,
    },
    /// The cast lacks a key an instance stands for, or whose paint or material something reads.
    #[error("scene `{scene}`: the cast fills no `{key}`, which `{instance}` needs")]
    Unfilled {
        /// Scene id.
        scene: String,
        /// Instance id, or the animation of the step that reads the key.
        instance: String,
        /// Key of the placeholder.
        key: String,
    },
    /// The fills of the placeholders lack something the scene needs of them.
    #[error("scene `{scene}`: {}", listed(unmet))]
    UnmetNeeds {
        /// Scene id.
        scene: String,
        /// Everything missing, over all placeholders.
        unmet: Vec<Unmet>,
    },
    /// A paint a scene reads from a drawing names a role the theme lacks.
    #[error(
        "scene `{scene}`: `{drawing}` states role `{role}` for its paint `{paint}`, which the theme lacks"
    )]
    UnknownPaintRole {
        /// Scene id.
        scene: String,
        /// Registry name of the drawing.
        drawing: String,
        /// Name of the paint.
        paint: String,
        /// Role it states.
        role: String,
    },
    /// The material a drawing names gives nothing to read.
    #[error("scene `{scene}`: material `{material}` of `{drawing}` {error}")]
    Material {
        /// Scene id.
        scene: String,
        /// Registry name of the drawing.
        drawing: String,
        /// Name of the material.
        material: String,
        /// Why.
        error: MaterialError,
    },
    /// A redraw stands for a placeholder whose fill it is no true picture of.
    #[error("scene `{scene}`: redraw `{instance}` does not fit `{drawing}`, which fills `{key}`")]
    UnfitRedraw {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
        /// Key of the placeholder.
        key: String,
        /// Registry name of its fill.
        drawing: String,
    },
    /// A redraw does not state what it must.
    #[error("scene `{scene}`: redraw `{instance}` {error}")]
    InvalidRedraw {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
        /// Why.
        error: RedrawError,
    },
    /// The size a placeholder is fitted to cannot be met.
    #[error("scene `{scene}`: `fit` of `{instance}` {error}")]
    Fit {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
        /// Why.
        error: FitError,
    },
    /// The anchor an instance starts at gives no place.
    #[error("scene `{scene}`: `at` of `{instance}` {error}")]
    Start {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
        /// Why.
        error: PlacingError,
    },
    /// No animation is registered under the name.
    #[error("scene `{scene}`: unknown animation `{name}`")]
    UnknownAnimation {
        /// Scene id.
        scene: String,
        /// Requested name.
        name: String,
    },
    /// A step names an instance the scene lacks.
    #[error("scene `{scene}`: step {step} targets unknown instance `{name}`")]
    UnknownInstance {
        /// Scene id.
        scene: String,
        /// Step index.
        step: usize,
        /// Requested instance.
        name: String,
    },
    /// An instance or step names a state its asset lacks.
    #[error("scene `{scene}`: asset of `{instance}` has no state `{state}`")]
    UnknownState {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
        /// Requested state.
        state: String,
    },
    /// An instance poses a part its asset lacks.
    #[error("scene `{scene}`: asset of `{instance}` has no part `{part}`")]
    UnknownPart {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
        /// Requested part.
        part: String,
    },
    /// A part's extracted drawing cannot form a valid asset.
    #[error("scene `{scene}` cannot cut part `{part}` from asset `{asset}`, {error}")]
    PartCut {
        /// Scene id.
        scene: String,
        /// Asset registry name.
        asset: String,
        /// Requested part.
        part: String,
        /// Extraction failure.
        #[source]
        error: crate::asset::AssetError,
    },
    /// Two instances share an id, or an id is not a lowercase identifier.
    #[error("scene `{scene}`: instance id `{id}` is duplicated or not [a-z][a-z0-9-]*")]
    InvalidInstanceId {
        /// Scene id.
        scene: String,
        /// Offending id.
        id: String,
    },
    /// A piece a body breaks into would take the id of another instance.
    #[error("scene `{scene}`: piece `{id}` of `{instance}` takes the id of another instance")]
    PieceId {
        /// Scene id.
        scene: String,
        /// Instance that broke.
        instance: String,
        /// Id of the piece, held already by another instance.
        id: String,
    },
    /// An instance shows a piece whose outline is no convex polygon of finite corners.
    #[error("scene `{scene}`: piece of `{instance}` is no convex polygon of finite corners")]
    InvalidPiece {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
    },
    /// A scene continues another that the build was not given.
    #[error("scene `{scene}` continues `{continues}`, which was not given")]
    MissingPredecessor {
        /// Scene id.
        scene: String,
        /// Id of the scene it continues.
        continues: String,
    },
    /// A scene removes an instance that is not visible at the end of the scene it continues.
    #[error("scene `{scene}` removes `{id}`, which the scene it continues does not end with")]
    UnknownRemoval {
        /// Scene id.
        scene: String,
        /// Instance id.
        id: String,
    },
    /// An instance may draw over the readable marks of an instance the scene lacks.
    #[error("scene `{scene}`: `{instance}` may cover unknown instance `{covered}`")]
    UnknownCovered {
        /// Scene id.
        scene: String,
        /// Instance that may cover.
        instance: String,
        /// Instance it names.
        covered: String,
    },
    /// A stream is to be drawn beneath an instance the scene lacks.
    #[error("scene `{scene}`: the stream of `{instance}` goes under unknown instance `{under}`")]
    UnknownStreamUnder {
        /// Scene id.
        scene: String,
        /// Instance the stream leaves.
        instance: String,
        /// Instance it names.
        under: String,
    },
    /// Instances attached to each other in a loop.
    #[error("scene `{scene}`: `{instance}` is attached, through its parents, to itself")]
    AttachmentCycle {
        /// Scene id.
        scene: String,
        /// An instance on the loop.
        instance: String,
    },
    /// An instance fixed to the frame rides on or lies inside an instance the camera moves.
    #[error(
        "scene `{scene}`: `{instance}` is fixed to the frame but rides on or lies inside `{carrier}`, which the camera moves"
    )]
    FixedCarried {
        /// Scene id.
        scene: String,
        /// Instance fixed to the frame.
        instance: String,
        /// Free instance that carries it.
        carrier: String,
    },
    /// An instance cannot lie at the depth it states.
    #[error("scene `{scene}`: `{instance}` {error}")]
    Depth {
        /// Scene id.
        scene: String,
        /// Instance that states the depth.
        instance: String,
        /// Why.
        error: DepthError,
    },
    /// A composite step cannot be expanded into scene steps.
    #[error("scene `{scene}`: step {step} cannot expand `{composite}`, {error}")]
    Composite {
        /// Scene id.
        scene: String,
        /// Index of the scene step it expands.
        step: usize,
        /// Composite name.
        composite: String,
        /// Why.
        error: CompositeError,
    },
    /// A framing or a `camera` step cannot be played.
    #[error("scene `{scene}`: {}camera {error}", step.map(|step| format!("step {step}: ")).unwrap_or_default())]
    Camera {
        /// Scene id.
        scene: String,
        /// Index of the `camera` step, `None` for the scene's entry framing.
        step: Option<usize>,
        /// Why.
        error: CameraError,
    },
    /// A light the scene states, or a `light` step, cannot be played.
    #[error("scene `{scene}`: {}light {error}", step.map(|step| format!("step {step}: ")).unwrap_or_default())]
    Light {
        /// Scene id.
        scene: String,
        /// Index of the `light` step, `None` for the lights the scene states.
        step: Option<usize>,
        /// Why.
        error: LightError,
    },
    /// A param names a mark the scene does not define.
    #[error("scene `{scene}`: step {step} names unknown mark `{mark}`")]
    UnknownMark {
        /// Scene id.
        scene: String,
        /// Index of the scene step naming it.
        step: usize,
        /// Mark name.
        mark: String,
    },
    /// An instance both attached to one instance and drawn inside another.
    #[error("scene `{scene}`: `{instance}` is both attached and inside a container")]
    TwoParents {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
    },
    /// A step cannot move its item into the container.
    #[error("scene `{scene}`: step {step} cannot {action} `{instance}`, {error}", action = if *animation == "place-into" { "place" } else { animation })]
    PlaceInto {
        /// Animation name.
        animation: &'static str,
        /// Scene id.
        scene: String,
        /// Step index.
        step: usize,
        /// Item id.
        instance: String,
        /// Why.
        error: PlaceError,
    },
    /// A `release` step cannot swap its target for a free instance.
    #[error("scene `{scene}`: step {step} cannot release `{instance}`, {error}")]
    Release {
        /// Scene id.
        scene: String,
        /// Step index.
        step: usize,
        /// Instance id.
        instance: String,
        /// Why.
        error: ReleaseError,
    },
    /// A `pull` step cannot pull a point of its target.
    #[error("scene `{scene}`: step {step} cannot pull `{instance}`, {error}")]
    Pull {
        /// Scene id.
        scene: String,
        /// Step index.
        step: usize,
        /// Instance id.
        instance: String,
        /// Why.
        error: PullError,
    },
    /// An instance cannot take the model of bodies or grains it states.
    #[error("scene `{scene}`: instance `{instance}` cannot take its mechanics, {error}")]
    Mechanics {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
        /// Why.
        error: MechanicsError,
    },
    /// An instance states a liquid it cannot take.
    #[error("scene `{scene}`: instance `{instance}` cannot take its liquid, {error}")]
    Liquid {
        /// Scene id.
        scene: String,
        /// Instance id.
        instance: String,
        /// Why.
        error: crate::liquid::LiquidError,
    },
    /// An animation needs a part or anchor the target lacks.
    #[error("scene `{scene}`: `{animation}` needs {kind} `{name}` on `{instance}`")]
    MissingPart {
        /// Scene id.
        scene: String,
        /// Animation name.
        animation: String,
        /// Instance id.
        instance: String,
        /// `part` or `anchor`.
        kind: &'static str,
        /// Missing name.
        name: String,
    },
    /// A step passes the wrong number of targets.
    #[error("scene `{scene}`: `{animation}` got {got} target(s), expects {expected}")]
    TargetCount {
        /// Scene id.
        scene: String,
        /// Animation name.
        animation: String,
        /// Number passed.
        got: usize,
        /// Accepted count, as text.
        expected: String,
    },
    /// A step lies outside the scene or ends before it starts.
    #[error(
        "scene `{scene}`: step {step} span {start}–{end}s is outside 0–{duration}s or reversed"
    )]
    InvalidSpan {
        /// Scene id.
        scene: String,
        /// Step index.
        step: usize,
        /// Start in seconds.
        start: f64,
        /// End in seconds.
        end: f64,
        /// Scene length in seconds.
        duration: f64,
    },
    /// A colour is outside the theme.
    #[error("scene `{scene}`, `{instance}`: {error}")]
    Paint {
        /// Scene id.
        scene: String,
        /// Instance, overlay or caption.
        instance: String,
        /// The colour problem.
        error: PaintError,
    },
    /// Contents cannot be placed above the back in their anchor coordinates.
    #[error("scene `{scene}` cannot insert contents into `{instance}` because {reason}")]
    Containment {
        /// Scene id.
        scene: String,
        /// Container instance.
        instance: String,
        /// An animated ancestor draws back ink, or the insertion transform is singular.
        reason: &'static str,
    },
    /// An animation rejected its input.
    #[error("scene `{scene}`: `{animation}` in step {step}: {message}")]
    Animation {
        /// Scene id.
        scene: String,
        /// Step index.
        step: usize,
        /// Animation name.
        animation: String,
        /// Its message.
        message: String,
    },
    /// Consecutive scenes differ and the policy forbids fading.
    #[error("`{from}` → `{to}`: exit and entry states differ ({} difference(s))", differences.len())]
    StateMismatch {
        /// Earlier scene.
        from: String,
        /// Later scene.
        to: String,
        /// What differs.
        differences: Vec<StateDifference>,
    },
    /// Scenes of a sequence use different view boxes.
    #[error("`{scene}` uses a different viewBox than `{first}`")]
    ViewBoxMismatch {
        /// First scene.
        first: String,
        /// Offending scene.
        scene: String,
    },
    /// A reframe join states a framing with a non-finite centre or a zoom that is not positive.
    #[error("`{from}` → `{to}`: framing {framing} needs a finite centre and a positive zoom")]
    ReframeFraming {
        /// Earlier scene.
        from: String,
        /// Later scene.
        to: String,
        /// Stated framing.
        framing: CameraState,
    },
    /// A reframe join states neither the framing it moves the earlier scene onto nor the one it
    /// moves the later scene from.
    #[error("`{from}` → `{to}`: a reframe needs a `to` or a `from` framing")]
    ReframeWithoutFraming {
        /// Earlier scene.
        from: String,
        /// Later scene.
        to: String,
    },
    /// A reframe join fades out an instance the earlier scene does not end with.
    #[error("`{from}` → `{to}`: fade-out names `{instance}`, which `{from}` does not end with")]
    UnknownFadeOut {
        /// Earlier scene.
        from: String,
        /// Later scene.
        to: String,
        /// Named instance.
        instance: String,
    },
    /// A reframe join fades out an instance it already fades out.
    #[error("`{from}` → `{to}`: `{instance}` is faded out more than once")]
    RepeatedFadeOut {
        /// Earlier scene.
        from: String,
        /// Later scene.
        to: String,
        /// Named instance.
        instance: String,
    },
    /// A reframe join dissolves without a framing to move the earlier scene onto.
    #[error("`{from}` → `{to}`: a dissolve needs a `to` framing")]
    DissolveWithoutTo {
        /// Earlier scene.
        from: String,
        /// Later scene.
        to: String,
    },
    /// A dissolve fade does not end after it starts or ends after the camera move.
    #[error(
        "`{from}` → `{to}`: a dissolve fade from {start} s to {end} s needs to end after it starts and within the {camera} s camera move"
    )]
    DissolveSpan {
        /// Earlier scene.
        from: String,
        /// Later scene.
        to: String,
        /// Seconds into the move the fade starts at.
        start: f64,
        /// Seconds into the move the fade ends at.
        end: f64,
        /// Seconds of the camera move.
        camera: f64,
    },
    /// A sequence with no scenes.
    #[error("sequence `{0}` has no scenes")]
    EmptySequence(String),
    /// Warnings were promoted to errors.
    #[error("{} warning(s) denied, first: {}", .0.len(), .0[0])]
    DeniedWarnings(Vec<Diagnostic>),
}

/// Why a light cannot be stated or changed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LightError {
    /// Two lights share an id, or an id is not a lowercase identifier.
    #[error("id `{0}` is duplicated or not [a-z][a-z0-9-]*")]
    InvalidId(String),
    /// A step targets a light the scene does not state.
    #[error("`{0}` is no light of the scene")]
    UnknownLight(String),
    /// A light far away points nowhere, or a coordinate is not finite.
    #[error("`{0}` comes from no direction or place")]
    Nowhere(String),
    /// A strength outside 0 to 1.
    #[error("strength {0} is not between 0 and 1")]
    Strength(f64),
    /// A step moves a light far away to a place, or a light at a place to a direction.
    #[error("`{0}` cannot change between a direction and a place")]
    KindChange(String),
    /// The step starts before the previous `light` step on the same light ends.
    #[error("`{0}` changes before the previous step changing it ends")]
    Overlap(String),
    /// A param has the wrong kind of value, `strength` taking a number, `from` and `at` a point
    /// and `easing` an easing name.
    #[error("param `{0}` has the wrong kind of value")]
    Param(String),
}

/// Why an instance cannot lie at the depth it states.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DepthError {
    /// The depth is not a positive finite number.
    #[error("states depth {0}, which is not a positive finite number")]
    NotPositive(f64),
    /// The instance is fixed to the frame, itself or through what carries it.
    #[error("states a depth but is fixed to the frame")]
    Fixed,
    /// The instance rides on or lies inside an instance at another depth.
    #[error("states depth {depth} but rides on or lies inside `{carrier}` at depth {carried}")]
    Carried {
        /// Depth it states.
        depth: f64,
        /// Free instance that carries it.
        carrier: String,
        /// Depth of that instance.
        carried: f64,
    },
}

/// Why the camera cannot frame or move.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CameraError {
    /// The step starts before the previous `camera` step ends.
    #[error("starts before the previous camera step ends")]
    Overlap,
    /// The step both follows its target and travels `via` points.
    #[error("cannot both follow and travel `via` points")]
    FollowVia,
    /// The zoom is not a positive number.
    #[error("zoom {0} is not positive")]
    Zoom(f64),
    /// A param has the wrong kind of value, `zoom` taking a number, `follow` a flag, `via` a list
    /// of points and `easing` an easing name.
    #[error("param `{0}` has the wrong kind of value")]
    Param(String),
    /// The framing names an instance the scene lacks.
    #[error("frames unknown instance `{0}`")]
    UnknownTarget(String),
    /// The framing names an instance fixed to the frame, which the camera cannot frame.
    #[error("frames `{0}`, which is fixed to the frame")]
    FixedTarget(String),
}

/// Why an anchor gives no place.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlacingError {
    /// The scene has no instance of this id.
    #[error("names an anchor of unknown instance `{0}`")]
    Unknown(String),
    /// Where this instance starts depends in turn on where the one placed by its anchor starts.
    #[error("depends on where `{0}` starts, which depends on it")]
    Cycle(String),
    /// The camera moves this instance otherwise, as it lies at another depth or only one of the
    /// two is fixed to the frame.
    #[error("names an anchor of `{0}`, which the camera moves otherwise")]
    Apart(String),
    /// What the place is read in is scaled to nothing.
    #[error("is read in units scaled to nothing")]
    Flat,
    /// This instance has broken, is cut from another one that moves as bodies or no longer has
    /// the part that draws the anchor.
    #[error("names an anchor of `{0}`, which has come loose")]
    Loose(String),
}

/// Why a composite step cannot be expanded.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CompositeError {
    /// The composite calls itself, directly or through other composites.
    #[error("it calls itself")]
    Cycle,
    /// The composite's length is not a positive number of beats.
    #[error("its length of {0} beats is not positive")]
    Beats(f64),
    /// An inner step does not lie within the composite's beats.
    #[error("an inner step spans beats {start} to {end}, outside its length")]
    Span {
        /// Start in beats.
        start: f64,
        /// End in beats.
        end: f64,
    },
    /// An inner step plays the act of a drawing whose root has no `data-act`.
    #[error("`{0}` names no act")]
    NoAct(String),
    /// An inner step names a role the composite does not declare.
    #[error("an inner step names unknown role `{0}`")]
    UnknownRole(String),
    /// An inner step takes a param the calling step does not give and the composite does not
    /// default.
    #[error("param `{0}` is neither given nor defaulted")]
    MissingParam(String),
}

/// Why an item cannot enter a container.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlaceError {
    /// The item is attached to or inside another instance.
    #[error("it is attached or already inside a container")]
    NotFree,
    /// A parameter has the wrong kind of value, `clearance` taking a number and `at` a point.
    #[error("parameter `{0}` has the wrong kind of value")]
    Param(&'static str),
    /// The container is drawn with no area.
    #[error("the container is drawn with no area")]
    Flat,
    /// The container cannot preserve the item's opacity.
    #[error("the container is more transparent than the item")]
    TransparentContainer,
    /// An element required to stand still moves during the transfer.
    #[error("`{0}` moves during the transfer")]
    Moving(String),
    /// One of the item and the container is fixed to the frame and the other is not.
    #[error("one of the item and the container is fixed to the frame and the other is not")]
    Fixed,
    /// The item and the container lie at different depths.
    #[error("the item and the container lie at different depths")]
    Depth,
}

/// Why a `release` step cannot swap.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReleaseError {
    /// The target is free and the step names no part.
    #[error("it is not attached and the step names no part")]
    Free,
    /// A parameter that must be an id or a part name is something else or absent.
    #[error("`{0}` needs a name")]
    NotAName(&'static str),
    /// An element of the carried pieces or of what carries them is moving at the release.
    #[error("`{0}` is moving at the release")]
    Moving(String),
}

/// Why a `pull` step cannot pull a point of its target.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PullError {
    /// The target states no mechanics.
    #[error("it states no mechanics")]
    Unmodelled,
    /// The target is a piece a `release` step cuts free in the same scene.
    #[error("it is cut free in this scene, so pull the point through the instance it is cut from")]
    Piece,
    /// The anchor lies in a part an earlier scene cut off.
    #[error("anchor `{point}` lies in part `{part}`, cut off in an earlier scene")]
    CutOff {
        /// Anchor name.
        point: String,
        /// Part cut off.
        part: String,
    },
    /// The step ends as it starts, so the pull never holds the point.
    #[error("it ends as it starts, so it never holds the point")]
    Instant,
    /// A parameter has the wrong kind of value or lies out of range, `point` taking a name, `to`
    /// and `by` a point, `easing` an easing, `ring` a positive number and `damping` one of at
    /// least 0.
    #[error("parameter `{0}` has the wrong kind of value or lies out of range")]
    Param(&'static str),
    /// The step names neither `to` nor `by`.
    #[error("it names neither `to` nor `by`")]
    NoPlace,
    /// The step damps a pull it states no `ring` for, which is rigid.
    #[error("`damping` needs a `ring`, without which the pull is rigid")]
    RigidDamping,
    /// Another pull holds the same point over part of the step.
    #[error("another pull holds the point from {start} s to {end} s")]
    Overlapping {
        /// When that pull starts, in seconds.
        start: f64,
        /// When it ends, in seconds.
        end: f64,
    },
}

/// Why an instance cannot take the model of bodies or grains it states.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MechanicsError {
    /// The instance rides another, which the model cannot push back.
    #[error("it is attached to or drawn inside another instance")]
    Mounted,
    /// A step or the instance keys how a part moves, which the model works out itself.
    #[error("part `{0}` is keyed, though the model moves it, so pull a point of it instead")]
    KeyedPart(String),
    /// The mechanics name a part the drawing lacks.
    #[error("its mechanics name part `{0}`, which its drawing lacks")]
    UnknownPart(String),
    /// The state it starts in names a joint its drawing lacks.
    #[error("the state it starts in names joint `{0}`, which its drawing lacks")]
    UnknownJoint(String),
    /// A setting that must be a positive finite number, or a finite one, is not.
    #[error("its `{0}` is out of range")]
    OutOfRange(&'static str),
    /// A setting is neither stated nor read from a material.
    #[error("it states neither `{0}` nor a material giving it")]
    Unstated(&'static str),
    /// A step puts it into a container, which the model does once it lies in one.
    #[error("a step puts it into a container, which the model does once it lies in one")]
    Transferred,
    /// A `release` step drops it once it is already free of its keys.
    #[error("it is already free of its keys")]
    Dropped,
    /// Its pose or a step scales it, which the model cannot weigh.
    #[error("its pose or a step scales it, which the model cannot weigh, so scale its placement")]
    Scaled,
    /// It states grains but its drawing paints nothing a grain could be.
    #[error("it states grains, though its drawing paints nothing a grain could be")]
    Grainless,
    /// It states grains and lies in a container that states no mechanics, whose walls the
    /// grains could not meet.
    #[error("its grains lie in a container that states no mechanics")]
    UnmodelledContainer,
    /// Its grains do not fit in its container below the mouth.
    #[error("its {0} grains do not fit in its container below the mouth")]
    Overfull(u32),
    /// The heap it starts with holds another number of grains than it states.
    #[error("the heap it starts with holds {0} grains, though it states {1}")]
    HeapCount(usize, u32),
    /// A step or its stated pose moves, turns, scales or releases a mass of grains, whose grains
    /// move on their own.
    #[error("a step or its pose moves it, though its grains move on their own")]
    MovedGrains,
    /// A mass of grains states a fracture, though its grains never break.
    #[error("it breaks, though it is a mass of grains, which never break")]
    FracturedGrains,
    /// Its fracture grinds pieces into an id that no mass of grains of the scene holds.
    #[error("its fracture grinds into `{0}`, which is no mass of grains of the scene")]
    UnknownMass(String),
    /// It breaks, though its drawing moves as more than one body, which no crack cuts alone.
    #[error("it breaks, though its drawing moves as more than one body, which no crack cuts alone")]
    FractureJointed,
    /// It breaks, though it holds an inside, which its pieces cannot share.
    #[error("it breaks, though it holds an inside, which its pieces cannot share")]
    FractureContainer,
    /// It breaks, though it paints no area.
    #[error("it breaks, though it paints no area")]
    FractureEmpty,
    /// A part breaks, though it bends, swings or holds a part moving on its own.
    #[error("part `{0}` breaks, though it bends, swings or holds a part moving on its own")]
    PartFractureJointed(String),
    /// A part breaks, though it lies within the instance's own inside, where it is never struck.
    #[error("part `{0}` breaks, though it lies within the inside of its own instance")]
    PartFractureInside(String),
    /// A part breaks, though it holds the instance's inside, which its pieces cannot share.
    #[error(
        "part `{0}` breaks, though it holds the inside of its instance, which its pieces cannot share"
    )]
    PartFractureContainer(String),
    /// A part states a fracture while painting no area.
    #[error("part `{0}` states a fracture but paints no area")]
    PartFractureEmpty(String),
    /// A `release` step cuts free a part that broke before.
    #[error("part `{0}` is released after it broke into pieces")]
    ReleasedBroken(String),
}
