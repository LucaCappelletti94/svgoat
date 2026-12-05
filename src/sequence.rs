//! Chains scenes, checking each exit state against the next entry state.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use crate::camera;
use crate::diagnostic::{BuildError, Built, Diagnostic, DiagnosticCode, Location, Severity};
use crate::geom::{Point, ViewBox};
use crate::scene::{Scene, valid_id};
use crate::state::SceneState;
use crate::time::Easing;
use crate::timeline::{Channel, Key, Prop, Timeline, Track};
use crate::xml::{Element, Node};

/// A cross-fade inserted between two scenes.
#[derive(Debug, Clone, PartialEq)]
pub struct Fade {
    /// Length.
    pub duration: Duration,
    /// Opacity curve.
    pub easing: Easing,
}

impl Default for Fade {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(500),
            easing: Easing::SMOOTH,
        }
    }
}

/// A camera move inserted between two scenes.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraMove {
    /// Length.
    pub duration: Duration,
    /// Progress curve from one framing to the next.
    pub easing: Easing,
}

impl CameraMove {
    /// A move of `duration` on [`Easing::SMOOTH`].
    #[must_use]
    pub const fn new(duration: Duration) -> Self {
        Self {
            duration,
            easing: Easing::SMOOTH,
        }
    }
}

/// What to do when consecutive scenes do not join.
#[derive(Debug, Clone, PartialEq)]
pub enum MismatchPolicy {
    /// Insert a fade and emit a warning.
    Fade(Fade),
    /// Stop with [`BuildError::StateMismatch`].
    Error,
}

impl Default for MismatchPolicy {
    fn default() -> Self {
        Self::Fade(Fade::default())
    }
}

/// How one scene hands over to the next.
#[derive(Debug, Clone, PartialEq)]
pub enum Join {
    /// The exit state meets the next entry state, so the scenes switch in one frame.
    Matched,
    /// A declared cut, switched in one frame without comparing states.
    Cut,
    /// The states differ and a fade bridges them.
    Fade(Fade),
    /// The states meet but for the framing, and the camera moves between them.
    Camera(CameraMove),
}

impl Join {
    /// The fade, when there is one.
    #[must_use]
    pub fn fade(&self) -> Option<&Fade> {
        match self {
            Self::Fade(fade) => Some(fade),
            Self::Matched | Self::Cut | Self::Camera(_) => None,
        }
    }
}

/// How the scene of the same index is entered.
#[derive(Clone)]
enum Entrance {
    Compared,
    Cut,
    Camera(CameraMove),
}

/// Builds a [`Sequence`]; the caller decides the order.
pub struct SequenceBuilder {
    id: String,
    scenes: Vec<Arc<dyn Scene>>,
    entrances: Vec<Entrance>,
    policy: MismatchPolicy,
    deny_warnings: bool,
    tolerance: f64,
}

impl SequenceBuilder {
    /// An empty sequence.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            scenes: Vec::new(),
            entrances: Vec::new(),
            policy: MismatchPolicy::default(),
            deny_warnings: false,
            tolerance: 0.5,
        }
    }

    /// Appends a scene.
    #[must_use]
    pub fn scene(mut self, scene: Arc<dyn Scene>) -> Self {
        self.scenes.push(scene);
        self.entrances.push(Entrance::Compared);
        self
    }

    /// Appends a scene entered by a cut, so its join is neither compared nor faded.
    #[must_use]
    pub fn cut(mut self, scene: Arc<dyn Scene>) -> Self {
        self.scenes.push(scene);
        self.entrances.push(Entrance::Cut);
        self
    }

    /// Appends a scene entered by `camera` moving from the framing the previous scene ends on, its
    /// states compared with the camera left out.
    #[must_use]
    pub fn camera(mut self, scene: Arc<dyn Scene>, camera: CameraMove) -> Self {
        self.scenes.push(scene);
        self.entrances.push(Entrance::Camera(camera));
        self
    }

    /// Sets the mismatch policy.
    #[must_use]
    pub fn on_mismatch(mut self, policy: MismatchPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Turns every warning into [`BuildError::DeniedWarnings`].
    #[must_use]
    pub fn deny_warnings(mut self) -> Self {
        self.deny_warnings = true;
        self
    }

    /// Position tolerance in scene units when comparing states.
    #[must_use]
    pub fn tolerance(mut self, tolerance: f64) -> Self {
        self.tolerance = tolerance;
        self
    }

    /// Checks joins and composes one timeline.
    ///
    /// # Errors
    /// [`BuildError`] for an invalid id, an empty sequence, differing view boxes, a mismatch under
    /// [`MismatchPolicy::Error`], or any warning after [`Self::deny_warnings`].
    pub fn build(self) -> Result<Built<Sequence>, BuildError> {
        if !valid_id(&self.id) {
            return Err(BuildError::InvalidSceneId(self.id));
        }
        let Some(first) = self.scenes.first() else {
            return Err(BuildError::EmptySequence(self.id));
        };
        let view_box = first.view_box();
        if let Some(other) = self
            .scenes
            .iter()
            .find(|scene| scene.view_box() != view_box)
        {
            return Err(BuildError::ViewBoxMismatch {
                first: first.id().to_owned(),
                scene: other.id().to_owned(),
            });
        }
        let mut diagnostics = Vec::new();
        let mut joins = Vec::with_capacity(self.scenes.len().saturating_sub(1));
        for (pair, entrance) in self.scenes.windows(2).zip(&self.entrances[1..]) {
            let (from, to) = (&pair[0], &pair[1]);
            let (differences, join) = match entrance {
                Entrance::Cut => {
                    joins.push(Join::Cut);
                    continue;
                }
                Entrance::Compared => (
                    from.exit_state().diff(to.entry_state(), self.tolerance),
                    Join::Matched,
                ),
                Entrance::Camera(camera) => (
                    from.exit_state()
                        .content_diff(to.entry_state(), self.tolerance),
                    Join::Camera(camera.clone()),
                ),
            };
            if differences.is_empty() {
                joins.push(join);
                continue;
            }
            match &self.policy {
                MismatchPolicy::Error => {
                    return Err(BuildError::StateMismatch {
                        from: from.id().to_owned(),
                        to: to.id().to_owned(),
                        differences,
                    });
                }
                MismatchPolicy::Fade(fade) => {
                    let detail: Vec<String> = differences
                        .iter()
                        .map(|difference| {
                            format!(
                                "{} {:?}: {}",
                                difference.instance, difference.kind, difference.detail
                            )
                        })
                        .collect();
                    diagnostics.push(Diagnostic {
                        code: DiagnosticCode::StateMismatch,
                        severity: Severity::Warning,
                        message: format!(
                            "`{}` → `{}` do not join, fade inserted: {}",
                            from.id(),
                            to.id(),
                            detail.join("; ")
                        ),
                        location: Location {
                            scene: Some(format!("{}→{}", from.id(), to.id())),
                            ..Location::default()
                        },
                    });
                    joins.push(Join::Fade(fade.clone()));
                }
            }
        }
        if self.deny_warnings
            && diagnostics
                .iter()
                .any(|diagnostic| diagnostic.severity == Severity::Warning)
        {
            return Err(BuildError::DeniedWarnings(diagnostics));
        }
        let (timeline, offsets) = compose(&self.scenes, &joins, view_box);
        Ok(Built {
            output: Sequence {
                id: self.id,
                scenes: self.scenes,
                joins,
                offsets,
                timeline,
            },
            diagnostics,
        })
    }
}

/// Chained scenes as one timeline.
pub struct Sequence {
    id: String,
    scenes: Vec<Arc<dyn Scene>>,
    joins: Vec<Join>,
    offsets: Vec<f64>,
    timeline: Timeline,
}

impl Sequence {
    /// The scenes in play order.
    #[must_use]
    pub fn scenes(&self) -> &[Arc<dyn Scene>] {
        &self.scenes
    }

    /// How each scene but the last hands over to the next.
    #[must_use]
    pub fn joins(&self) -> &[Join] {
        &self.joins
    }

    /// Start of each scene's own motion, in seconds.
    #[must_use]
    pub fn offsets(&self) -> &[f64] {
        &self.offsets
    }
}

fn step_key(time: f64, value: f64) -> Key {
    Key::new(time, value).eased(Easing::Steps(1))
}

fn compose(scenes: &[Arc<dyn Scene>], joins: &[Join], view_box: ViewBox) -> (Timeline, Vec<f64>) {
    let mut offsets = Vec::with_capacity(scenes.len());
    let mut clock = 0.0;
    for (index, scene) in scenes.iter().enumerate() {
        offsets.push(clock);
        clock += scene.duration().as_secs_f64();
        match joins.get(index) {
            Some(Join::Fade(fade)) => clock += fade.duration.as_secs_f64(),
            Some(Join::Camera(camera)) => clock += camera.duration.as_secs_f64(),
            _ => {}
        }
    }
    let total = clock;
    let mut root = Element::new("g");
    let mut defs: Vec<Element> = Vec::new();
    let mut tracks = std::collections::BTreeMap::new();
    for (index, scene) in scenes.iter().enumerate() {
        let start = offsets[index];
        let end = start + scene.duration().as_secs_f64();
        let mut timeline = scene.timeline().clone();
        timeline.prefix_ids(&format!("s{index}-"));
        timeline.shift(start);
        let mut shown_until = end;
        if let Some(Join::Camera(camera)) = joins.get(index)
            && let Some(track) = timeline
                .tracks
                .get_mut(&format!("s{index}-{}", scene.exit_camera_track()))
        {
            let framing = |scene: &dyn Scene, state: &SceneState| {
                state
                    .camera
                    .unwrap_or_else(|| camera::whole(scene.view_box()))
            };
            let next = scenes[index + 1].as_ref();
            let moved = (
                framing(scene.as_ref(), scene.exit_state()),
                framing(next, next.entry_state()),
            );
            camera::extend(track, view_box, moved, (end, camera));
            shown_until += camera.duration.as_secs_f64();
        }
        for def in timeline.defs {
            if !defs.iter().any(|existing| existing.id() == def.id()) {
                defs.push(def);
            }
        }
        tracks.extend(timeline.tracks);
        let fade_in = index
            .checked_sub(1)
            .and_then(|previous| joins[previous].fade());
        let fade_out = joins.get(index).and_then(Join::fade);
        let mut keys = Vec::new();
        match fade_in {
            _ if index == 0 => keys.push(step_key(0.0, 1.0)),
            Some(fade) => {
                keys.push(
                    Key::new(start - fade.duration.as_secs_f64(), 0.0).eased(fade.easing.clone()),
                );
                keys.push(Key::new(start, 1.0));
            }
            None => {
                keys.push(step_key(0.0, 0.0));
                keys.push(step_key(start, 1.0));
            }
        }
        if index + 1 < scenes.len() {
            match fade_out {
                Some(fade) => {
                    if let Some(last) = keys.last_mut() {
                        last.easing = Easing::Linear;
                    }
                    keys.push(Key::new(end, 1.0).eased(fade.easing.clone()));
                    keys.push(Key::new(end + fade.duration.as_secs_f64(), 0.0));
                }
                None => keys.push(Key::new(shown_until, 0.0)),
            }
        }
        let id = format!("s{index}");
        let mut track = Track::new(Point::default());
        track.channels.push(Channel::new(Prop::Opacity, keys));
        tracks.insert(id.clone(), track);
        let mut group = Element::new("g").with("id", id);
        group.children.push(Node::Element(timeline.root));
        root.push(group);
    }
    (
        Timeline {
            view_box,
            duration: total,
            defs,
            root,
            tracks,
        },
        offsets,
    )
}

impl Scene for Sequence {
    fn id(&self) -> &str {
        &self.id
    }

    fn view_box(&self) -> ViewBox {
        self.timeline.view_box
    }

    fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.timeline.duration)
    }

    fn entry_state(&self) -> &SceneState {
        self.scenes[0].entry_state()
    }

    fn exit_state(&self) -> &SceneState {
        self.scenes[self.scenes.len() - 1].exit_state()
    }

    fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    fn entry_camera_track(&self) -> Cow<'_, str> {
        Cow::Owned(format!("s0-{}", self.scenes[0].entry_camera_track()))
    }

    fn exit_camera_track(&self) -> Cow<'_, str> {
        let index = self.scenes.len() - 1;
        Cow::Owned(format!(
            "s{index}-{}",
            self.scenes[index].exit_camera_track()
        ))
    }

    fn assets_used(&self) -> Vec<&str> {
        let mut used: Vec<&str> = self
            .scenes
            .iter()
            .flat_map(|scene| scene.assets_used())
            .collect();
        used.sort_unstable();
        used.dedup();
        used
    }
}
