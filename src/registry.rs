//! Name → implementation maps that let data-driven scenes resolve assets and animations.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use crate::animation::Animation;
use crate::asset::{Asset, AssetError, Widths, cut, sized};
use crate::composite::Composite;
use crate::material::Material;
use crate::mechanics::rig::nested;

type CutPart = OnceLock<Result<Option<Arc<dyn Asset>>, AssetError>>;

/// Assets, animations, composites and materials by name. Holds code only, never storage access.
#[derive(Clone, Default)]
pub struct Registry {
    assets: BTreeMap<String, Arc<dyn Asset>>,
    animations: BTreeMap<String, Arc<dyn Animation>>,
    composites: BTreeMap<String, Arc<Composite>>,
    materials: BTreeMap<String, Material>,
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

    /// Adds or replaces what drawings mean by `data-material="NAME"`.
    pub fn register_material(&mut self, name: impl Into<String>, material: Material) -> &mut Self {
        self.materials.insert(name.into(), material);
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

    /// The asset named `drawing`, or the one a part so named is cut from.
    pub(crate) fn whole(&self, drawing: &str) -> Option<&dyn Asset> {
        let (_, asset) = self.named_whole(drawing)?;
        Some(asset)
    }

    /// [`Self::whole`] after its own name.
    pub(crate) fn named_whole<'n>(&self, drawing: &'n str) -> Option<(&'n str, &dyn Asset)> {
        if let Some(asset) = self.assets.get(drawing) {
            return Some((drawing, asset.as_ref()));
        }
        let (name, part) = drawing.rsplit_once('/')?;
        let asset = self.assets.get(name)?;
        let cut = asset.info().part(part).is_some();
        cut.then(|| (name, asset.as_ref()))
    }

    /// A registry of the asset `name` alone, under that name, `ratio` times as large as `asset`
    /// draws it, so parts are cut out of it at that size.
    pub(crate) fn of_sized(name: &str, asset: &dyn Asset, ratio: f64, widths: Widths) -> Self {
        let mut registry = Self::empty();
        registry.register_asset(name, sized(asset, ratio, widths));
        registry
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

    /// A material by name.
    #[must_use]
    pub fn material(&self, name: &str) -> Option<&Material> {
        self.materials.get(name)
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
