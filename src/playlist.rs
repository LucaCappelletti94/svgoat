//! The data the browser player loads: rendered scenes with their entry and exit states.

use serde::{Deserialize, Serialize};

use crate::camera;
use crate::compile::{self, RenderCtx, Repeat};
use crate::scene::{Caption, Scene};
use crate::sequence::{Join, STATE_TOLERANCE, Sequence};
use crate::state::SceneState;
use crate::timeline::Timeline;

/// One scene, rendered to play once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaylistScene {
    /// Scene id.
    pub id: String,
    /// Step id and description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<Caption>,
    /// Length in seconds.
    pub duration: f64,
    /// Animated SVG text.
    pub svg: String,
    /// First-frame state.
    pub entry: SceneState,
    /// Last-frame state.
    pub exit: SceneState,
    /// How the scene before it hands over to it.
    #[serde(default, skip_serializing_if = "Entrance::is_compared")]
    pub entrance: Entrance,
}

/// How a scene is entered from the scene before it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Entrance {
    /// States compared, a fade where they differ.
    #[default]
    Compared,
    /// A declared cut, not compared.
    Cut,
    /// The camera moves from the framing the scene before ends on, states compared but for the
    /// camera.
    Camera(CameraClip),
    /// A switch through stated framings, compared on the pixels when the playlist was built.
    Reframe(CameraClip),
}

impl Entrance {
    /// Whether the join is compared on the states, camera included.
    #[must_use]
    pub fn is_compared(&self) -> bool {
        *self == Self::Compared
    }

    /// The clip played before the scene.
    #[must_use]
    pub fn lead(&self) -> Option<&CameraClip> {
        match self {
            Self::Camera(clip) | Self::Reframe(clip) => Some(clip),
            Self::Compared | Self::Cut => None,
        }
    }
}

/// A clip played before a scene that ends on the frame the scene opens on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraClip {
    /// Length in seconds.
    pub duration: f64,
    /// Animated SVG text, played once.
    pub svg: String,
}

/// Scenes in default play order; the player checks joins itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    /// Playlist id.
    pub id: String,
    /// Position tolerance in scene units when comparing states.
    #[serde(default = "default_tolerance")]
    pub tolerance: f64,
    /// Scenes in play order.
    pub scenes: Vec<PlaylistScene>,
}

fn default_tolerance() -> f64 {
    STATE_TOLERANCE
}

impl Playlist {
    /// Renders each scene once, with captions, for the player.
    #[must_use]
    pub fn from_scenes(id: impl Into<String>, scenes: &[&dyn Scene]) -> Self {
        Self::rendered(
            id.into(),
            scenes.iter().map(|scene| (*scene, None)),
            STATE_TOLERANCE,
        )
    }

    /// Renders each scene of `sequence` once, with captions and the entrance into it, for the
    /// player.
    #[must_use]
    pub fn from_sequence(sequence: &Sequence) -> Self {
        let scenes = sequence.scenes();
        let joins = std::iter::once(None).chain(sequence.joins().iter().map(Some));
        Self::rendered(
            sequence.id().to_owned(),
            scenes
                .iter()
                .enumerate()
                .zip(joins)
                .map(|((index, scene), join)| {
                    let entered = join.map(|join| (join, scenes[index - 1].as_ref()));
                    (scene.as_ref(), entered)
                }),
            sequence.tolerance(),
        )
    }

    /// Scenes rendered once, each with the join into it and the scene that join leaves.
    fn rendered<'a>(
        id: String,
        scenes: impl Iterator<Item = (&'a dyn Scene, Option<(&'a Join, &'a dyn Scene)>)>,
        tolerance: f64,
    ) -> Self {
        let options = RenderCtx {
            repeat: Repeat::Once,
            ..RenderCtx::default()
        };
        Self {
            id,
            tolerance,
            scenes: scenes
                .map(|(scene, entered)| PlaylistScene {
                    id: scene.id().to_owned(),
                    caption: scene.caption().cloned(),
                    duration: scene.duration().as_secs_f64(),
                    svg: scene.render(&options).into_string(),
                    entry: scene.entry_state().clone(),
                    exit: scene.exit_state().clone(),
                    entrance: match entered {
                        None | Some((Join::Matched | Join::Fade(_), _)) => Entrance::Compared,
                        Some((Join::Cut, _)) => Entrance::Cut,
                        Some((Join::Camera(moved), previous)) => {
                            let from = previous
                                .exit_state()
                                .camera
                                .unwrap_or_else(|| camera::whole(previous.view_box()));
                            Entrance::Camera(lead(
                                scene,
                                &camera::clip(scene, from, moved),
                                &options,
                            ))
                        }
                        Some((Join::Reframe(reframe), previous)) => {
                            Entrance::Reframe(lead(scene, &reframe.lead(previous, scene), &options))
                        }
                    },
                })
                .collect(),
        }
    }
}

/// `clip` rendered to play once before `scene`, its names apart from those of `scene`.
fn lead(scene: &dyn Scene, clip: &Timeline, options: &RenderCtx) -> CameraClip {
    let options = RenderCtx {
        prefix: format!("{}-move-", scene.id()),
        ..options.clone()
    };
    CameraClip {
        duration: clip.duration,
        svg: compile::animated(clip, &options).into_string(),
    }
}
