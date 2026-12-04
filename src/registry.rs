//! Name → implementation maps that let data-driven scenes resolve assets and animations.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use crate::animation::Animation;
use crate::asset::{Asset, cut};

/// Assets and animations by name. Holds code only, never storage access.
#[derive(Clone, Default)]
pub struct Registry {
    assets: BTreeMap<String, Arc<dyn Asset>>,
    animations: BTreeMap<String, Arc<dyn Animation>>,
    /// Every part cut out of its asset, by `ASSET/PART`, made on first use.
    parts: OnceLock<BTreeMap<String, Arc<dyn Asset>>>,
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
        self.parts.take();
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

    /// An asset by name, `ASSET/PART` naming part `PART` cut out of asset `ASSET` with its pivot as
    /// origin.
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&dyn Asset> {
        match self.assets.get(name) {
            Some(asset) => Some(asset.as_ref()),
            None if name.contains('/') => self.parts().get(name).map(AsRef::as_ref),
            None => None,
        }
    }

    fn parts(&self) -> &BTreeMap<String, Arc<dyn Asset>> {
        self.parts.get_or_init(|| {
            self.assets
                .iter()
                .flat_map(|(name, asset)| {
                    asset.info().parts.iter().filter_map(move |part| {
                        let piece: Arc<dyn Asset> = Arc::new(cut(asset.as_ref(), &part.name)?);
                        Some((format!("{name}/{}", part.name), piece))
                    })
                })
                .collect()
        })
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
