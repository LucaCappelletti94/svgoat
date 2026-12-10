#![doc = include_str!("../README.md")]

use svgoat::playlist::{Entrance, Playlist};
use wasm_bindgen::prelude::*;

/// A validated playlist with browser-side join checks.
#[wasm_bindgen]
pub struct Player {
    playlist: Playlist,
}

#[wasm_bindgen]
impl Player {
    /// Loads rendered scenes from playlist JSON.
    ///
    /// # Errors
    /// Returns an error for invalid JSON, empty playlists or invalid durations.
    #[wasm_bindgen(constructor)]
    pub fn new(source: &str) -> Result<Self, JsValue> {
        let playlist: Playlist =
            serde_json::from_str(source).map_err(|error| JsValue::from_str(&error.to_string()))?;
        if playlist.scenes.is_empty()
            || playlist
                .scenes
                .iter()
                .any(|scene| !scene.duration.is_finite() || scene.duration <= 0.0)
        {
            return Err(JsValue::from_str(
                "The playlist needs scenes with positive finite durations.",
            ));
        }
        Ok(Self { playlist })
    }

    /// Returns the validated playlist as JSON.
    ///
    /// # Errors
    /// Returns an error when serialization fails.
    pub fn scenes(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.playlist).map_err(|error| JsValue::from_str(&error.to_string()))
    }

    /// Lists differences between the outgoing exit and incoming entry, none when the incoming scene
    /// follows the outgoing one through a cut or a reframe, and the camera left out when through a
    /// camera move.
    ///
    /// # Errors
    /// Returns an error for an invalid scene index.
    pub fn differences(&self, previous: usize, next: usize) -> Result<String, JsValue> {
        let scenes = &self.playlist.scenes;
        let outgoing = scenes
            .get(previous)
            .ok_or_else(|| JsValue::from_str("Invalid outgoing scene."))?;
        let incoming = scenes
            .get(next)
            .ok_or_else(|| JsValue::from_str("Invalid incoming scene."))?;
        let entrance = if next == previous + 1 {
            &incoming.entrance
        } else {
            &Entrance::Compared
        };
        let differences = match entrance {
            Entrance::Cut | Entrance::Reframe(_) => return Ok(String::new()),
            Entrance::Camera(_) => outgoing
                .exit
                .content_diff(&incoming.entry, self.playlist.tolerance),
            Entrance::Compared => outgoing.exit.diff(&incoming.entry, self.playlist.tolerance),
        };
        Ok(differences
            .iter()
            .map(|difference| {
                format!(
                    "{} — {:?} — {}",
                    difference.instance, difference.kind, difference.detail
                )
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }
}
