//! The data the browser player loads: rendered scenes with their entry and exit states.

use serde::{Deserialize, Serialize};

use crate::camera;
use crate::compile::{self, RenderCtx, Repeat};
use crate::scene::{Caption, Scene};
use crate::sequence::{Join, Sequence};
use crate::state::SceneState;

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
    /// Entered from the scene before it by a declared cut, so that join is not compared.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// Camera move played before it when entered from the scene before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraClip>,
}

/// The first frame of a scene held still while the camera moves onto it from the framing the
/// scene before it ends on.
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
    /// Scenes in play order.
    pub scenes: Vec<PlaylistScene>,
}

impl Playlist {
    /// Renders each scene once, with captions, for the player.
    #[must_use]
    pub fn from_scenes(id: impl Into<String>, scenes: &[&dyn Scene]) -> Self {
        Self::rendered(id.into(), scenes.iter().map(|scene| (*scene, None)))
    }

    /// Renders each scene of `sequence` once, with captions, its cuts and its camera moves, for
    /// the player.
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
        )
    }

    /// Scenes rendered once, each with the join into it and the scene that join leaves.
    fn rendered<'a>(
        id: String,
        scenes: impl Iterator<Item = (&'a dyn Scene, Option<(&'a Join, &'a dyn Scene)>)>,
    ) -> Self {
        let options = RenderCtx {
            repeat: Repeat::Once,
            ..RenderCtx::default()
        };
        Self {
            id,
            scenes: scenes
                .map(|(scene, entered)| PlaylistScene {
                    id: scene.id().to_owned(),
                    caption: scene.caption().cloned(),
                    duration: scene.duration().as_secs_f64(),
                    svg: scene.render(&options).into_string(),
                    entry: scene.entry_state().clone(),
                    exit: scene.exit_state().clone(),
                    cut: matches!(entered, Some((Join::Cut, _))),
                    camera: match entered {
                        Some((Join::Camera(duration), previous)) => {
                            let from = previous
                                .exit_state()
                                .camera
                                .unwrap_or_else(|| camera::whole(previous.view_box()));
                            let clip = camera::clip(scene.timeline(), from, duration.as_secs_f64());
                            let options = RenderCtx {
                                prefix: format!("{}-move-", scene.id()),
                                ..options.clone()
                            };
                            Some(CameraClip {
                                duration: duration.as_secs_f64(),
                                svg: compile::animated(&clip, &options).into_string(),
                            })
                        }
                        _ => None,
                    },
                })
                .collect(),
        }
    }
}
