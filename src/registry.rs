//! Name → implementation maps that let data-driven scenes resolve assets and animations.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::animation::Animation;
use crate::asset::Asset;

/// Assets and animations by name. Holds code only, never storage access.
#[derive(Clone, Default)]
pub struct Registry {
    assets: BTreeMap<String, Arc<dyn Asset>>,
    animations: BTreeMap<String, Arc<dyn Animation>>,
}

impl Registry {
    /// A registry with nothing in it.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// A registry pre-filled with the standard library.
    #[must_use]
    pub fn standard() -> Self {
        let mut registry = Self::empty();
        crate::stdlib::register(&mut registry);
        registry
    }

    /// Adds or replaces an asset.
    pub fn register_asset(
        &mut self,
        name: impl Into<String>,
        asset: impl Asset + 'static,
    ) -> &mut Self {
        self.assets.insert(name.into(), Arc::new(asset));
        self
    }

    /// Adds or replaces an animation.
    pub fn register_animation(
        &mut self,
        name: impl Into<String>,
        animation: impl Animation + 'static,
    ) -> &mut Self {
        self.animations.insert(name.into(), Arc::new(animation));
        self
    }

    /// An asset by name.
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&dyn Asset> {
        self.assets.get(name).map(AsRef::as_ref)
    }

    /// An animation by name.
    #[must_use]
    pub fn animation(&self, name: &str) -> Option<&dyn Animation> {
        self.animations.get(name).map(AsRef::as_ref)
    }

    /// Every asset, by name.
    pub fn assets(&self) -> impl Iterator<Item = (&str, &dyn Asset)> {
        self.assets
            .iter()
            .map(|(name, asset)| (name.as_str(), asset.as_ref()))
    }

    /// Every animation, by name.
    pub fn animations(&self) -> impl Iterator<Item = (&str, &dyn Animation)> {
        self.animations
            .iter()
            .map(|(name, animation)| (name.as_str(), animation.as_ref()))
    }
}
