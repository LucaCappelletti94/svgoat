//! Chains scenes, checking each exit state against the next entry state.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use crate::camera;
use crate::diagnostic::{BuildError, Built, Diagnostic, DiagnosticCode, Location, Severity};
use crate::geom::{Point, ViewBox};
use crate::scene::{Scene, valid_id};
use crate::state::{CameraState, SceneState, StateDifference};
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

/// Instances of the outgoing scene faded out before a [`Reframe`] moves the camera and switches.
#[derive(Debug, Clone, PartialEq)]
pub struct FadeOut {
    /// Instance ids the outgoing scene ends with.
    pub instances: Vec<String>,
    /// Length and opacity curve.
    pub fade: Fade,
}

/// A switch in one frame between two scenes drawn through stated framings, onto which the camera
/// moves over the held last frame of the outgoing scene and from which it moves over the held first
/// frame of the next scene, their states left uncompared.
#[derive(Debug, Clone, PartialEq)]
pub struct Reframe {
    /// Framing of the outgoing scene at the switch, in its own units, onto which the camera moves
    /// from the framing that scene ends on.
    pub to: Option<CameraState>,
    /// Framing of the next scene at the switch, in its own units, from which the camera moves onto
    /// the framing that scene opens on.
    pub from: Option<CameraState>,
    /// Length and curve of each move.
    pub camera: CameraMove,
    /// Instances faded out before the outgoing scene moves and switches.
    pub fade_out: Option<FadeOut>,
}

impl Reframe {
    /// Checks that the reframe states a framing, that each can be drawn, and that `from` ends with
    /// every instance faded out.
    fn check(&self, from: &dyn Scene, to: &dyn Scene) -> Result<(), BuildError> {
        if self.to.is_none() && self.from.is_none() {
            return Err(BuildError::ReframeWithoutFraming {
                from: from.id().to_owned(),
                to: to.id().to_owned(),
            });
        }
        if let Some(framing) = self.to.into_iter().chain(self.from).find(|framing| {
            !(framing.x.is_finite()
                && framing.y.is_finite()
                && framing.zoom.is_finite()
                && framing.zoom > 0.0)
        }) {
            return Err(BuildError::ReframeFraming {
                from: from.id().to_owned(),
                to: to.id().to_owned(),
                framing,
            });
        }
        let exit = &from.exit_state().instances;
        match self
            .fade_out
            .iter()
            .flat_map(|fade_out| &fade_out.instances)
            .find(|instance| !exit.contains_key(*instance))
        {
            Some(instance) => Err(BuildError::UnknownFadeOut {
                from: from.id().to_owned(),
                to: to.id().to_owned(),
                instance: instance.clone(),
            }),
            None => Ok(()),
        }
    }

    /// Seconds the fade-out takes before the camera moves over the outgoing scene.
    #[must_use]
    pub fn fading(&self) -> f64 {
        self.fade_out
            .as_ref()
            .map_or(0.0, |fade_out| fade_out.fade.duration.as_secs_f64())
    }

    /// Seconds the camera moves over the outgoing scene onto [`Self::to`].
    #[must_use]
    pub fn closing(&self) -> f64 {
        self.to.map_or(0.0, |_| self.camera.duration.as_secs_f64())
    }

    /// Seconds the camera moves over the next scene from [`Self::from`].
    #[must_use]
    pub fn opening(&self) -> f64 {
        self.from
            .map_or(0.0, |_| self.camera.duration.as_secs_f64())
    }

    /// Seconds from the end of the outgoing scene to the switch.
    #[must_use]
    pub fn switch(&self) -> f64 {
        self.fading() + self.closing()
    }

    /// Seconds from the end of the outgoing scene to the start of the next one.
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.switch() + self.opening()
    }

    /// The last frame of `outgoing` held until [`Self::switch`] while the named instances fade out
    /// and the camera then moves onto [`Self::to`].
    #[must_use]
    pub fn outgoing(&self, outgoing: &dyn Scene) -> Timeline {
        let end = outgoing.duration().as_secs_f64();
        let mut clip = camera::hold(
            outgoing,
            (end, self.switch()),
            &outgoing.exit_camera_track(),
            |framing| match self.to {
                Some(to) => camera::moving((framing, to), (self.fading(), &self.camera)),
                None => camera::Shots::new(framing),
            },
        );
        self.fade_instances(outgoing, &mut clip.tracks, "", 0.0);
        clip
    }

    /// The first frame of `incoming` held while the camera moves from [`Self::from`] onto its
    /// entry framing, or its own timeline without [`Self::from`].
    #[must_use]
    pub fn incoming<'scene>(&self, incoming: &'scene dyn Scene) -> Cow<'scene, Timeline> {
        match self.from {
            Some(from) => Cow::Owned(camera::clip(incoming, from, &self.camera)),
            None => Cow::Borrowed(incoming.timeline()),
        }
    }

    /// The clip played between `outgoing` and `incoming`, [`Self::outgoing`] while it lasts and then,
    /// after a switch in one frame, [`Self::incoming`] while the camera moves from [`Self::from`].
    #[must_use]
    pub fn lead(&self, outgoing: &dyn Scene, incoming: &dyn Scene) -> Timeline {
        let entered = self
            .from
            .map(|from| camera::clip(incoming, from, &self.camera));
        match entered {
            Some(entered) if self.switch() <= 0.0 => entered,
            Some(entered) => switched(self.outgoing(outgoing), entered),
            None => self.outgoing(outgoing),
        }
    }

    /// Fades out the named instances of `outgoing` among `tracks`, whose ids carry `prefix`, from
    /// `start`.
    fn fade_instances(
        &self,
        outgoing: &dyn Scene,
        tracks: &mut BTreeMap<String, Track>,
        prefix: &str,
        start: f64,
    ) {
        let Some(fade_out) = &self.fade_out else {
            return;
        };
        let end = start + fade_out.fade.duration.as_secs_f64();
        let keys = |held: f64| {
            [
                Key::new(start, held).eased(fade_out.fade.easing.clone()),
                Key::new(end, 0.0),
            ]
        };
        let ids: Vec<String> = fade_out
            .instances
            .iter()
            .map(|instance| format!("{prefix}{}", outgoing.exit_instance_track(instance)))
            .collect();
        for (_, track) in tracks.iter_mut().filter(|(id, _)| ids.contains(id)) {
            match track
                .channels
                .iter_mut()
                .find(|channel| channel.prop == Prop::Opacity)
            {
                Some(channel) => {
                    let held = channel.value_at(start);
                    channel.keys.extend(keys(held));
                }
                None => track
                    .channels
                    .push(Channel::new(Prop::Opacity, keys(1.0).into())),
            }
        }
    }
}

/// `first` then `second`, switched in one frame when `first` ends.
fn switched(mut first: Timeline, mut second: Timeline) -> Timeline {
    let switch = first.duration;
    let (view_box, duration) = (second.view_box, switch + second.duration);
    let mut stack = Stack::new();
    first.prefix_ids("s0-");
    stack.push(0, first, vec![step_key(0.0, 1.0), Key::new(switch, 0.0)]);
    second.prefix_ids("s1-");
    second.shift(switch);
    stack.push(1, second, vec![step_key(0.0, 0.0), step_key(switch, 1.0)]);
    stack.finish(view_box, duration)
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
    /// A switch through stated framings of either scene, compared on the pixels alone.
    Reframe(Reframe),
}

impl Join {
    /// The fade, when there is one.
    #[must_use]
    pub fn fade(&self) -> Option<&Fade> {
        match self {
            Self::Fade(fade) => Some(fade),
            Self::Matched | Self::Cut | Self::Camera(_) | Self::Reframe(_) => None,
        }
    }

    /// The reframe, when there is one.
    #[must_use]
    pub fn reframe(&self) -> Option<&Reframe> {
        match self {
            Self::Reframe(reframe) => Some(reframe),
            Self::Matched | Self::Cut | Self::Fade(_) | Self::Camera(_) => None,
        }
    }
}

/// How the scene of the same index is entered.
#[derive(Clone)]
enum Entrance {
    Compared,
    Cut,
    Camera(CameraMove),
    Reframe(Reframe),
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

    /// Appends a scene entered by `reframe`, so its join is checked on the pixels alone.
    #[must_use]
    pub fn reframe(mut self, scene: Arc<dyn Scene>, reframe: Reframe) -> Self {
        self.scenes.push(scene);
        self.entrances.push(Entrance::Reframe(reframe));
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
    /// [`BuildError`] for an invalid id, an empty sequence, differing view boxes, a reframe that
    /// states no framing, whose framing cannot be drawn or that fades out an instance its outgoing
    /// scene does not end with, a mismatch under [`MismatchPolicy::Error`], or any warning after
    /// [`Self::deny_warnings`].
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
        for (pair, entrance) in self
            .scenes
            .windows(2)
            .zip(self.entrances.into_iter().skip(1))
        {
            let (from, to) = (&pair[0], &pair[1]);
            let (differences, join) = match entrance {
                Entrance::Cut => {
                    joins.push(Join::Cut);
                    continue;
                }
                Entrance::Reframe(reframe) => {
                    reframe.check(from.as_ref(), to.as_ref())?;
                    joins.push(Join::Reframe(reframe));
                    continue;
                }
                Entrance::Compared => (
                    from.exit_state().diff(to.entry_state(), self.tolerance),
                    Join::Matched,
                ),
                Entrance::Camera(camera) => (
                    from.exit_state()
                        .content_diff(to.entry_state(), self.tolerance),
                    Join::Camera(camera),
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
                    diagnostics.push(mismatch(from.as_ref(), to.as_ref(), &differences));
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

/// The warning that `from` and `to` do not join for `differences`, and a fade was inserted.
fn mismatch(from: &dyn Scene, to: &dyn Scene, differences: &[StateDifference]) -> Diagnostic {
    let detail: Vec<String> = differences
        .iter()
        .map(|difference| {
            format!(
                "{} {:?}: {}",
                difference.instance, difference.kind, difference.detail
            )
        })
        .collect();
    Diagnostic {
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

/// Moves the camera and fades out instances of scene `index`, whose `timeline` plays from `start`
/// to `end`, through the joins on either side, and returns when the scene is first and last shown.
fn hand_over(
    scenes: &[Arc<dyn Scene>],
    joins: &[Join],
    index: usize,
    timeline: &mut Timeline,
    (start, end): (f64, f64),
    view_box: ViewBox,
) -> (f64, f64) {
    let scene = scenes[index].as_ref();
    let prefix = format!("s{index}-");
    let mut shown_until = end;
    if let Some(Join::Camera(camera)) = joins.get(index)
        && let Some(track) = timeline
            .tracks
            .get_mut(&format!("{prefix}{}", scene.exit_camera_track()))
    {
        let framing = |scene: &dyn Scene, state: &SceneState| {
            state
                .camera
                .unwrap_or_else(|| camera::whole(scene.view_box()))
        };
        let next = scenes[index + 1].as_ref();
        let moved = (
            framing(scene, scene.exit_state()),
            framing(next, next.entry_state()),
        );
        camera::extend(track, view_box, moved, (end, camera));
        shown_until += camera.duration.as_secs_f64();
    }
    if let Some(Join::Reframe(reframe)) = joins.get(index) {
        reframe.fade_instances(scene, &mut timeline.tracks, &prefix, end);
        if let Some(to) = reframe.to
            && let Some(track) = timeline
                .tracks
                .get_mut(&format!("{prefix}{}", scene.exit_camera_track()))
        {
            camera::onto(
                track,
                view_box,
                to,
                (end + reframe.fading(), &reframe.camera),
            );
        }
        shown_until += reframe.switch();
    }
    let entered = index
        .checked_sub(1)
        .and_then(|previous| joins[previous].reframe());
    let shown_from = start - entered.map_or(0.0, Reframe::opening);
    if let Some(reframe) = entered
        && let Some(from) = reframe.from
        && let Some(track) = timeline
            .tracks
            .get_mut(&format!("{prefix}{}", scene.entry_camera_track()))
    {
        camera::lead(track, view_box, from, (shown_from, &reframe.camera));
    }
    (shown_from, shown_until)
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
            Some(Join::Reframe(reframe)) => clock += reframe.duration(),
            _ => {}
        }
    }
    let total = clock;
    let mut stack = Stack::new();
    for (index, scene) in scenes.iter().enumerate() {
        let start = offsets[index];
        let end = start + scene.duration().as_secs_f64();
        let mut timeline = scene.timeline().clone();
        timeline.prefix_ids(&format!("s{index}-"));
        timeline.shift(start);
        let (shown_from, shown_until) =
            hand_over(scenes, joins, index, &mut timeline, (start, end), view_box);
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
                keys.push(step_key(shown_from, 1.0));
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
        stack.push(index, timeline, keys);
    }
    (stack.finish(view_box, total), offsets)
}

/// Timelines embedded side by side, each in a group whose opacity shows it.
struct Stack {
    root: Element,
    defs: Vec<Element>,
    tracks: BTreeMap<String, Track>,
}

impl Stack {
    fn new() -> Self {
        Self {
            root: Element::new("g"),
            defs: Vec::new(),
            tracks: BTreeMap::new(),
        }
    }

    /// Embeds `timeline`, its ids prefixed with `s{index}-`, in group `s{index}` shown by `keys`.
    fn push(&mut self, index: usize, timeline: Timeline, keys: Vec<Key>) {
        for def in timeline.defs {
            if !self.defs.iter().any(|existing| existing.id() == def.id()) {
                self.defs.push(def);
            }
        }
        self.tracks.extend(timeline.tracks);
        let id = format!("s{index}");
        let mut track = Track::new(Point::default());
        track.channels.push(Channel::new(Prop::Opacity, keys));
        self.tracks.insert(id.clone(), track);
        let mut group = Element::new("g").with("id", id);
        group.children.push(Node::Element(timeline.root));
        self.root.push(group);
    }

    /// The embedded timelines as one of `duration` seconds.
    fn finish(self, view_box: ViewBox, duration: f64) -> Timeline {
        Timeline {
            view_box,
            duration,
            defs: self.defs,
            root: self.root,
            tracks: self.tracks,
        }
    }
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

    fn exit_instance_track<'name>(&self, instance: &'name str) -> Cow<'name, str> {
        let index = self.scenes.len() - 1;
        Cow::Owned(format!(
            "s{index}-{}",
            self.scenes[index].exit_instance_track(instance)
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
