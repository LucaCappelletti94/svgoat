//! Name → implementation maps that let data-driven scenes resolve assets and animations.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use crate::animation::Animation;
use crate::asset::{Asset, AssetError, cut};
use crate::composite::Composite;
use crate::mechanics::rig::nested;

type CutPart = OnceLock<Result<Option<Arc<dyn Asset>>, AssetError>>;

/// Assets, animations and composites by name. Holds code only, never storage access.
#[derive(Clone, Default)]
pub struct Registry {
    assets: BTreeMap<String, Arc<dyn Asset>>,
    animations: BTreeMap<String, Arc<dyn Animation>>,
    composites: BTreeMap<String, Arc<Composite>>,
    /// Part results cached independently by `ASSET/PART`.
    parts: OnceLock<BTreeMap<String, CutPart>>,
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

    /// Adds or replaces an animation, dropping a composite of the same name.
    pub fn register_animation(
        &mut self,
        name: impl Into<String>,
        animation: impl Animation + 'static,
    ) -> &mut Self {
        let name = name.into();
        self.composites.remove(&name);
        self.animations.insert(name, Arc::new(animation));
        self
    }

    /// Adds or replaces a composite, dropping an animation of the same name.
    pub fn register_composite(
        &mut self,
        name: impl Into<String>,
        composite: Composite,
    ) -> &mut Self {
        let name = name.into();
        self.animations.remove(&name);
        self.composites.insert(name, Arc::new(composite));
        self
    }

    /// An asset by name, `ASSET/PART` naming part `PART` cut out of asset `ASSET` with its pivot as
    /// origin.
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&dyn Asset> {
        self.try_asset(name).ok().flatten()
    }

    /// Registry name of part `part` of the drawing named `drawing`, itself an asset or a part of
    /// one. No asset has that name when the drawing holds no such part.
    pub(crate) fn part_name(&self, drawing: &str, part: &str) -> String {
        let whole = drawing.rsplit_once('/').filter(|(name, outer)| {
            !self.assets.contains_key(drawing)
                && part != *outer
                && self
                    .assets
                    .get(*name)
                    .is_some_and(|asset| nested(asset.info(), part, outer))
        });
        format!("{}/{part}", whole.map_or(drawing, |(name, _)| name))
    }

    pub(crate) fn try_asset(&self, name: &str) -> Result<Option<&dyn Asset>, AssetError> {
        if let Some(asset) = self.assets.get(name) {
            return Ok(Some(asset.as_ref()));
        }
        let Some((asset_name, part_name)) = name.rsplit_once('/') else {
            return Ok(None);
        };
        let Some(asset) = self.assets.get(asset_name) else {
            return Ok(None);
        };
        let parts = self.parts.get_or_init(|| {
            self.assets
                .iter()
                .flat_map(|(name, asset)| {
                    asset
                        .info()
                        .parts
                        .iter()
                        .map(move |part| (format!("{name}/{}", part.name), OnceLock::new()))
                })
                .collect()
        });
        let Some(part) = parts.get(name) else {
            return Ok(None);
        };
        part.get_or_init(|| {
            cut(asset.as_ref(), part_name)
                .map(|piece| piece.map(|piece| Arc::new(piece) as Arc<dyn Asset>))
        })
        .as_ref()
        .map(|piece| piece.as_deref())
        .map_err(Clone::clone)
    }

    /// An animation by name.
    #[must_use]
    pub fn animation(&self, name: &str) -> Option<&dyn Animation> {
        self.animations.get(name).map(AsRef::as_ref)
    }

    /// A composite by name.
    #[must_use]
    pub fn composite(&self, name: &str) -> Option<&Composite> {
        self.composites.get(name).map(AsRef::as_ref)
    }

    /// Every composite, by name.
    pub fn composites(&self) -> impl Iterator<Item = (&str, &Composite)> {
        self.composites
            .iter()
            .map(|(name, composite)| (name.as_str(), composite.as_ref()))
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
