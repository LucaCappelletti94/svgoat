//! The data the browser player loads: rendered scenes with their entry and exit states.

use serde::{Deserialize, Serialize};

use crate::compile::{RenderCtx, Repeat};
use crate::scene::{Caption, Scene};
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
        let options = RenderCtx {
            repeat: Repeat::Once,
            ..RenderCtx::default()
        };
        Self {
            id: id.into(),
            scenes: scenes
                .iter()
                .map(|scene| PlaylistScene {
                    id: scene.id().to_owned(),
                    caption: scene.caption().cloned(),
                    duration: scene.duration().as_secs_f64(),
                    svg: scene.render(&options).into_string(),
                    entry: scene.entry_state().clone(),
                    exit: scene.exit_state().clone(),
                })
                .collect(),
        }
    }
}
