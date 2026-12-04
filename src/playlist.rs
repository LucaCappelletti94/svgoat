//! The data the browser player loads: rendered scenes with their entry and exit states.

use serde::{Deserialize, Serialize};

use crate::compile::{RenderCtx, Repeat};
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
        Self::rendered(id.into(), scenes.iter().map(|scene| (*scene, false)))
    }

    /// Renders each scene of `sequence` once, with captions and its cuts, for the player.
    #[must_use]
    pub fn from_sequence(sequence: &Sequence) -> Self {
        let cuts =
            std::iter::once(false).chain(sequence.joins().iter().map(|join| *join == Join::Cut));
        Self::rendered(
            sequence.id().to_owned(),
            sequence.scenes().iter().map(AsRef::as_ref).zip(cuts),
        )
    }

    fn rendered<'a>(id: String, scenes: impl Iterator<Item = (&'a dyn Scene, bool)>) -> Self {
        let options = RenderCtx {
            repeat: Repeat::Once,
            ..RenderCtx::default()
        };
        Self {
            id,
            scenes: scenes
                .map(|(scene, cut)| PlaylistScene {
                    id: scene.id().to_owned(),
                    caption: scene.caption().cloned(),
                    duration: scene.duration().as_secs_f64(),
                    svg: scene.render(&options).into_string(),
                    entry: scene.entry_state().clone(),
                    exit: scene.exit_state().clone(),
                    cut,
                })
                .collect(),
        }
    }
}
