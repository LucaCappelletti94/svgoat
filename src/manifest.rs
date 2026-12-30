//! A serialisable inventory of assets, animations, composites, scenes and playlists.

use serde::Serialize;

use crate::animation::{AnimationKind, ParamSpec, Requirements};
use crate::asset::AssetInfo;
use crate::cast::{Drawn, DrawnInstance, Fits};
use crate::composite::Composite;
use crate::geom::ViewBox;
use crate::params::Params;
use crate::registry::Registry;
use crate::scene::{Caption, Scene, StepSpec};
use crate::sequence::{Join, MoveFade, Sequence};
use crate::state::{CameraState, SceneState};

/// One registered asset.
#[derive(Debug, Clone, Serialize)]
pub struct AssetEntry {
    /// Registry name.
    pub id: String,
    /// Parts, states, anchors and slots.
    #[serde(flatten)]
    pub info: AssetInfo,
}

/// One registered animation.
#[derive(Debug, Clone, Serialize)]
pub struct AnimationEntry {
    /// Registry name.
    pub id: String,
    /// Motion or indicator.
    pub kind: AnimationKind,
    /// Declared parameters.
    pub params: Vec<ParamSpec>,
    /// Targets with default parameters.
    pub requirements: Requirements,
}

/// One registered composite.
#[derive(Debug, Clone, Serialize)]
pub struct CompositeEntry {
    /// Registry name.
    pub id: String,
    /// Roles, beats, param defaults and inner steps.
    #[serde(flatten)]
    pub composite: Composite,
}

/// One scene.
#[derive(Debug, Clone, Serialize)]
pub struct SceneEntry {
    /// Scene id.
    pub id: String,
    /// Visible area.
    pub view_box: ViewBox,
    /// Length in seconds.
    pub duration: f64,
    /// Caption.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<Caption>,
    /// First-frame state.
    pub entry: SceneState,
    /// Last-frame state.
    pub exit: SceneState,
    /// SVG element count.
    pub element_count: usize,
    /// Registry names of drawn assets.
    pub assets_used: Vec<String>,
    /// Instances with what each is drawn by.
    pub instances: Vec<InstanceEntry>,
    /// Steps with their parameters.
    pub steps: Vec<StepSpec>,
}

/// One instance of a scene.
#[derive(Debug, Clone, Serialize)]
pub struct InstanceEntry {
    /// Instance id.
    pub id: String,
    /// Registry name of the drawing shown.
    pub drawing: String,
    /// Why it shows that drawing.
    #[serde(flatten)]
    pub kind: InstanceKind,
}

/// The kind of an instance.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum InstanceKind {
    /// The drawing fills a placeholder.
    Placeholder {
        /// Key of the placeholder.
        key: String,
        /// View of the fill, `null` for its main drawing.
        view: Option<String>,
        /// Part shown alone, `null` for all of the drawing.
        part: Option<String>,
    },
    /// The drawing is the scene's own, in place of placeholders.
    Redraw {
        /// Keys of the placeholders.
        of: Vec<String>,
        /// Fills it is a true picture of.
        fits: Fits,
        /// Why the scene does not show the fills.
        reason: String,
    },
    /// The drawing stands for nothing recorded.
    Scene,
}

impl From<&DrawnInstance> for InstanceEntry {
    fn from(instance: &DrawnInstance) -> Self {
        Self {
            id: instance.id.clone(),
            drawing: instance.drawing.clone(),
            kind: match &instance.drawn {
                Drawn::Placeholder(placeholder) => InstanceKind::Placeholder {
                    key: placeholder.key.clone(),
                    view: placeholder.view.clone(),
                    part: placeholder.part.clone(),
                },
                Drawn::Redraw(redraw) => InstanceKind::Redraw {
                    of: redraw.of.clone(),
                    fits: redraw.fits.clone(),
                    reason: redraw.reason.clone(),
                },
                Drawn::Scene(_) => InstanceKind::Scene,
            },
        }
    }
}

/// One playlist.
#[derive(Debug, Clone, Serialize)]
pub struct PlaylistEntry {
    /// Playlist id.
    pub id: String,
    /// Scene ids in play order.
    pub scenes: Vec<String>,
    /// Inserted fade lengths in seconds after each scene but the last, `null` where scenes join or cut.
    pub fades: Vec<Option<f64>>,
    /// Whether each join after each scene but the last is a declared cut.
    pub cuts: Vec<bool>,
    /// Camera move lengths in seconds after each scene but the last, `null` where none.
    pub cameras: Vec<Option<f64>>,
    /// Reframes after each scene but the last, `null` where none.
    pub reframes: Vec<Option<ReframeEntry>>,
}

/// A switch between two scenes through stated framings.
#[derive(Debug, Clone, Serialize)]
pub struct ReframeEntry {
    /// Framing of the outgoing scene at the switch, `null` where the camera holds its exit framing.
    pub to: Option<CameraState>,
    /// Framing of the next scene at the switch, `null` where the camera holds its entry framing.
    pub from: Option<CameraState>,
    /// Seconds of each camera move.
    pub camera: f64,
    /// Instances faded out before the switch.
    pub fade_out: Vec<String>,
    /// Seconds of the fade-out.
    pub fade_out_seconds: f64,
    /// Fades while the camera moves onto `to`.
    pub dissolve: DissolveEntry,
}

/// Fades of a reframe while its camera moves over the outgoing scene, in seconds into the move.
#[derive(Debug, Clone, Serialize)]
pub struct DissolveEntry {
    /// The next scene fading in, `null` where it does not.
    pub fade_in: Option<SpanEntry>,
    /// Instances of the outgoing scene faded out.
    pub fade_out: Vec<DissolveOutEntry>,
}

/// Seconds into a camera move a fade starts and ends at.
#[derive(Debug, Clone, Serialize)]
pub struct SpanEntry {
    /// Start.
    pub start: f64,
    /// End.
    pub end: f64,
}

/// Instances faded out over seconds into a camera move.
#[derive(Debug, Clone, Serialize)]
pub struct DissolveOutEntry {
    /// Instance ids.
    pub instances: Vec<String>,
    /// Start.
    pub start: f64,
    /// End.
    pub end: f64,
}

impl From<&MoveFade> for SpanEntry {
    fn from(fade: &MoveFade) -> Self {
        Self {
            start: fade.start.as_secs_f64(),
            end: fade.end.as_secs_f64(),
        }
    }
}

/// The whole inventory, serialisable to `manifest.json`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Manifest {
    /// Assets.
    pub assets: Vec<AssetEntry>,
    /// Animations.
    pub animations: Vec<AnimationEntry>,
    /// Composites.
    pub composites: Vec<CompositeEntry>,
    /// Scenes.
    pub scenes: Vec<SceneEntry>,
    /// Playlists.
    pub playlists: Vec<PlaylistEntry>,
}

impl Manifest {
    /// Lists every asset, animation and composite in `registry`.
    #[must_use]
    pub fn new(registry: &Registry) -> Self {
        Self {
            assets: registry
                .assets()
                .map(|(id, asset)| AssetEntry {
                    id: id.to_owned(),
                    info: asset.info().clone(),
                })
                .collect(),
            animations: registry
                .animations()
                .map(|(id, animation)| AnimationEntry {
                    id: id.to_owned(),
                    kind: animation.kind(),
                    params: animation.params(),
                    requirements: animation.requirements(&Params::new()),
                })
                .collect(),
            composites: registry
                .composites()
                .map(|(id, composite)| CompositeEntry {
                    id: id.to_owned(),
                    composite: composite.clone(),
                })
                .collect(),
            scenes: Vec::new(),
            playlists: Vec::new(),
        }
    }

    /// Adds a scene.
    pub fn add_scene(&mut self, scene: &dyn Scene) -> &mut Self {
        self.scenes.push(SceneEntry {
            id: scene.id().to_owned(),
            view_box: scene.view_box(),
            duration: scene.duration().as_secs_f64(),
            caption: scene.caption().cloned(),
            entry: scene.entry_state().clone(),
            exit: scene.exit_state().clone(),
            element_count: scene.element_count(),
            assets_used: scene.assets_used().into_iter().map(str::to_owned).collect(),
            instances: scene.instances().iter().map(InstanceEntry::from).collect(),
            steps: scene.steps().to_vec(),
        });
        self
    }

    /// Adds a playlist.
    pub fn add_playlist(&mut self, sequence: &Sequence) -> &mut Self {
        self.playlists.push(PlaylistEntry {
            id: sequence.id().to_owned(),
            scenes: sequence
                .scenes()
                .iter()
                .map(|scene| scene.id().to_owned())
                .collect(),
            fades: sequence
                .joins()
                .iter()
                .map(|join| join.fade().map(|fade| fade.duration.as_secs_f64()))
                .collect(),
            cuts: sequence
                .joins()
                .iter()
                .map(|join| *join == Join::Cut)
                .collect(),
            cameras: sequence
                .joins()
                .iter()
                .map(|join| match join {
                    Join::Camera(camera) => Some(camera.duration.as_secs_f64()),
                    _ => None,
                })
                .collect(),
            reframes: sequence
                .joins()
                .iter()
                .map(|join| {
                    join.reframe().map(|reframe| ReframeEntry {
                        to: reframe.to,
                        from: reframe.from,
                        camera: reframe.camera.duration.as_secs_f64(),
                        fade_out: reframe
                            .fade_out
                            .as_ref()
                            .map(|fade_out| fade_out.instances.clone())
                            .unwrap_or_default(),
                        fade_out_seconds: reframe.fading(),
                        dissolve: DissolveEntry {
                            fade_in: reframe.dissolve.fade_in.as_ref().map(SpanEntry::from),
                            fade_out: reframe
                                .dissolve
                                .fade_out
                                .iter()
                                .map(|fade_out| {
                                    let SpanEntry { start, end } = (&fade_out.fade).into();
                                    DissolveOutEntry {
                                        instances: fade_out.instances.clone(),
                                        start,
                                        end,
                                    }
                                })
                                .collect(),
                        },
                    })
                })
                .collect(),
        });
        self
    }

    /// Pretty JSON.
    ///
    /// # Panics
    /// Never: every field serialises to JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("manifest types serialise to JSON")
    }
}
