//! The paints and materials a scene reads from the drawings of a cast, whether it draws them or not.

use std::borrow::Cow;

use super::{InstanceSpec, SceneSpec, StepSpec};
use crate::asset::AssetInfo;
use crate::cast::{Cast, Fill, Placeholder};
use crate::diagnostic::BuildError;
use crate::material::{Material, MaterialError};
use crate::mechanics::{Fracture, Mechanics};
use crate::params::ParamValue;
use crate::registry::Registry;
use crate::theme::{PaintError, Theme};

const PAINT: &str = "paint:";

/// The drawing and the name of its paint that `text`, a role or paint of `by` in scene `scene`,
/// asks for, absent when it names a role itself.
pub(super) fn reference<'t>(
    scene: &str,
    by: &str,
    text: &'t str,
) -> Result<Option<(Placeholder, &'t str)>, BuildError> {
    let Some(path) = text.trim().strip_prefix(PAINT) else {
        return Ok(None);
    };
    let mut pieces = path.split('/');
    let mut piece = || pieces.next().filter(|piece| !piece.is_empty());
    let read = match (piece(), piece(), piece(), piece()) {
        (Some(key), Some(name), None, None) => Some((Placeholder::new(key), name)),
        (Some(key), Some(view), Some(name), None) => Some((Placeholder::new(key).view(view), name)),
        _ => None,
    };
    read.filter(|_| !path.ends_with('/'))
        .map(Some)
        .ok_or_else(|| BuildError::Paint {
            scene: scene.to_owned(),
            instance: by.to_owned(),
            error: PaintError::BadReference(text.to_owned()),
        })
}

/// Every role and paint `instance` states.
pub(super) fn paints(instance: &InstanceSpec) -> impl Iterator<Item = &str> {
    let liquid = instance.liquid.iter().flat_map(|liquid| {
        let carried = liquid.carries.iter().flat_map(|carried| {
            let tint = carried.takes_up.as_ref().and_then(|up| up.tint.as_ref());
            std::iter::once(&carried.paint).chain(tint)
        });
        carried
            .chain(liquid.extracts.iter().map(|extract| &extract.paint))
            .chain(liquid.mixed.iter().map(|mixed| &mixed.paint))
    });
    instance
        .role
        .iter()
        .chain(instance.part_roles.values())
        .chain(instance.slots.values())
        .chain(liquid)
        .map(String::as_str)
}

/// The drawing of every material `instance` asks for.
pub(super) fn materials(instance: &InstanceSpec) -> impl Iterator<Item = &Placeholder> {
    let mechanics = instance.mechanics.iter().flat_map(|mechanics| {
        let parts = mechanics.parts.values().map(|part| &part.fracture);
        let fractures = std::iter::once(&mechanics.fracture).chain(parts).flatten();
        mechanics
            .material
            .iter()
            .chain(fractures.filter_map(|fracture| fracture.material.as_ref()))
    });
    let uptakes = instance
        .liquid
        .iter()
        .flat_map(|liquid| &liquid.carries)
        .filter_map(|carried| carried.takes_up.as_ref()?.material.as_ref());
    mechanics.chain(uptakes)
}

/// Registry name and description of the drawing of `fill` that speaks where the scene names the one
/// it shows as `seen`, that one where `states` holds of it and else the main drawing, absent when
/// the registry lacks the main drawing.
pub(super) fn speaking<'f>(
    fill: &'f Fill,
    seen: &'f str,
    registry: &'f Registry,
    states: impl Fn(&AssetInfo) -> bool,
) -> Option<(&'f str, &'f AssetInfo)> {
    let whole = |drawing: &'f str| Some((drawing, registry.whole(drawing)?.info()));
    whole(seen)
        .filter(|(_, info)| states(info))
        .or_else(|| whole(&fill.drawing))
}

/// Turns what a scene reads from the drawings of a cast, whose fills meet its needs, into the roles
/// and numbers they state.
#[derive(Clone, Copy)]
pub(super) struct Reader<'a> {
    pub(super) scene: &'a str,
    pub(super) cast: &'a Cast,
    pub(super) registry: &'a Registry,
    pub(super) theme: &'a Theme,
}

impl<'a> Reader<'a> {
    /// The drawing that speaks for what `by` asks of `placeholder`.
    fn drawing(
        &self,
        by: &str,
        placeholder: &Placeholder,
        states: impl Fn(&AssetInfo) -> bool,
    ) -> Result<(&'a str, &'a AssetInfo), BuildError> {
        let fill = self
            .cast
            .get(&placeholder.key)
            .ok_or_else(|| BuildError::Unfilled {
                scene: self.scene.to_owned(),
                instance: by.to_owned(),
                key: placeholder.key.clone(),
            })?;
        let spoken = fill
            .seen(placeholder.view.as_deref())
            .and_then(|seen| speaking(fill, seen, self.registry, states));
        Ok(spoken.expect("a fill meeting the needs of the scene has its drawings"))
    }

    /// Role of the paint `text`, stated by `by`, reads, absent when it reads none.
    fn role(&self, by: &str, text: &str) -> Result<Option<&'a str>, BuildError> {
        let Some((placeholder, name)) = reference(self.scene, by, text)? else {
            return Ok(None);
        };
        let (drawing, info) = self.drawing(by, &placeholder, |info| !info.paints.is_empty())?;
        let role = info
            .paints
            .get(name)
            .expect("a fill meeting the needs of the scene states its paints");
        if self.theme.role(role).is_none() {
            return Err(BuildError::UnknownPaintRole {
                scene: self.scene.to_owned(),
                drawing: drawing.to_owned(),
                paint: name.to_owned(),
                role: role.clone(),
            });
        }
        Ok(Some(role))
    }

    /// The material `by` asks of `placeholder`, with what makes the error of a value it lacks.
    fn material(
        &self,
        by: &str,
        placeholder: &Placeholder,
    ) -> Result<(Material, impl Fn(&'static str) -> BuildError), BuildError> {
        let (drawing, info) = self.drawing(by, placeholder, |info| info.material.is_some())?;
        let name = info
            .material
            .as_ref()
            .expect("a fill meeting the needs of the scene states its material");
        let scene = self.scene;
        let fail = move |error| BuildError::Material {
            scene: scene.to_owned(),
            drawing: drawing.to_owned(),
            material: name.clone(),
            error,
        };
        let material = self
            .registry
            .material(name)
            .ok_or_else(|| fail(MaterialError::Unregistered))?;
        material.check().map_err(fail)?;
        Ok((*material, move |value| fail(MaterialError::Unstated(value))))
    }

    /// `spec` with every paint and material its instances read replaced by what the drawings
    /// state.
    pub(super) fn read<'s>(
        &self,
        spec: Cow<'s, SceneSpec>,
    ) -> Result<Cow<'s, SceneSpec>, BuildError> {
        let reads = |instance: &InstanceSpec| {
            materials(instance).next().is_some()
                || paints(instance).any(|paint| paint.trim().starts_with(PAINT))
        };
        if !spec.instances.iter().any(reads) {
            return Ok(spec);
        }
        let mut spec = spec.into_owned();
        for instance in &mut spec.instances {
            self.read_instance(instance)?;
        }
        Ok(Cow::Owned(spec))
    }

    fn read_instance(&self, instance: &mut InstanceSpec) -> Result<(), BuildError> {
        let by = instance.id.as_str();
        let roles = instance
            .role
            .iter_mut()
            .chain(instance.part_roles.values_mut())
            .chain(instance.slots.values_mut());
        for text in roles {
            if let Some(role) = self.role(by, text)? {
                role.clone_into(text);
            }
        }
        if let Some(mechanics) = &mut instance.mechanics {
            self.read_mechanics(by, mechanics)?;
        }
        let Some(liquid) = &mut instance.liquid else {
            return Ok(());
        };
        let mut paints = Vec::new();
        for carried in &mut liquid.carries {
            paints.push(&mut carried.paint);
            let Some(uptake) = &mut carried.takes_up else {
                continue;
            };
            if let Some(placeholder) = uptake.material.take() {
                let (material, lacks) = self.material(by, &placeholder)?;
                let seconds = uptake.seconds.or(material.seconds);
                uptake.seconds = Some(seconds.ok_or_else(|| lacks("seconds"))?);
            }
            paints.extend(&mut uptake.tint);
        }
        paints.extend(liquid.extracts.iter_mut().map(|extract| &mut extract.paint));
        paints.extend(liquid.mixed.iter_mut().map(|mixed| &mut mixed.paint));
        for paint in paints {
            if let Some(role) = self.role(by, paint)? {
                *paint = format!("role:{role}");
            }
        }
        Ok(())
    }

    fn read_mechanics(&self, by: &str, mechanics: &mut Mechanics) -> Result<(), BuildError> {
        if let Some(placeholder) = mechanics.material.take() {
            let (material, _) = self.material(by, &placeholder)?;
            mechanics.density = mechanics.density.or(material.density);
        }
        let parts = mechanics.parts.values_mut().map(|part| &mut part.fracture);
        for fracture in std::iter::once(&mut mechanics.fracture)
            .chain(parts)
            .flatten()
        {
            self.read_fracture(by, fracture)?;
        }
        Ok(())
    }

    fn read_fracture(&self, by: &str, fracture: &mut Fracture) -> Result<(), BuildError> {
        if let Some(placeholder) = fracture.material.take() {
            let (material, lacks) = self.material(by, &placeholder)?;
            let toughness = fracture.toughness.or(material.toughness);
            fracture.toughness = Some(toughness.ok_or_else(|| lacks("toughness"))?);
            let smallest = fracture.smallest.or(material.smallest);
            fracture.smallest = Some(smallest.ok_or_else(|| lacks("smallest"))?);
        }
        Ok(())
    }

    /// Replaces every paint the params of `step` read by its role.
    pub(super) fn read_step(&self, step: &mut StepSpec) -> Result<(), BuildError> {
        let by = step.animation.as_str();
        for value in step.params.0.values_mut() {
            self.read_param(by, value)?;
        }
        Ok(())
    }

    fn read_param(&self, by: &str, value: &mut ParamValue) -> Result<(), BuildError> {
        match value {
            ParamValue::Text(text) => {
                if let Some(role) = self.role(by, text)? {
                    role.clone_into(text);
                }
            }
            ParamValue::List(values) => {
                for value in values {
                    self.read_param(by, value)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
