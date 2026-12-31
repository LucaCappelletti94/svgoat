//! What a scene needs of the drawings it leaves open, and the drawings a cast resolves it to.

use std::collections::BTreeMap;

use super::bodies::{FRAGMENT, PULL, WIND};
use super::grains::ADD_GRAINS;
use super::lights::LIGHT;
use super::pacing::HOLD;
use super::stated;
use super::{
    CAMERA, CONTAIN, InstanceSpec, MOUTH, PLACE_INTO, Position, RELEASE, SceneSpec, StepSpec,
};
use crate::asset::AssetInfo;
use crate::cast::{
    Cast, DrawingNeeds, Drawn, Fill, Lack, Needs, Placeholder, Redraw, RedrawError, Unmet,
};
use crate::composite::{self, Act};
use crate::diagnostic::BuildError;
use crate::params::{AnchorPoint, ParamValue};
use crate::registry::Registry;

const INSIDE: &str = "inside";

impl SceneSpec {
    /// What the scene uses of each drawing it leaves open, worked out from its instances, their
    /// attachments, its displays, the paints and materials it reads and its steps with composites
    /// expanded.
    ///
    /// A scene that continues another lists none of the instances it takes over, so what it needs
    /// of those is absent and the ids it names them by are in [`Needs::unresolved`]. The spec of a
    /// built scene, [`StandardScene::spec`](super::StandardScene::spec), lists them all.
    ///
    /// What the act of a drawing needs is known once something fills the placeholder, so it is
    /// absent here and part of what [`SceneSpec::unmet`] checks.
    ///
    /// # Errors
    /// [`BuildError`] for a composite that cannot be expanded, a step outside the scene, an
    /// unknown mark, an unknown animation and a malformed `paint:` token.
    pub fn needs(&self, registry: &Registry) -> Result<Needs, BuildError> {
        self.survey(registry, &Cast::new())
    }

    /// Everything the scene needs that the fills of `cast` lack, without building it. Placeholders
    /// `cast` does not fill are left out, and so are the instances [`SceneSpec::needs`] leaves out.
    ///
    /// # Errors
    /// Those of [`SceneSpec::needs`].
    pub fn unmet(&self, cast: &Cast, registry: &Registry) -> Result<Vec<Unmet>, BuildError> {
        let mut unmet = Vec::new();
        for (placeholder, needs) in &self.survey(registry, cast)?.placeholders {
            let Some(fill) = cast.get(&placeholder.key) else {
                continue;
            };
            let whole = placeholder.part.is_none();
            let mut lacks = |drawing: &str, lack| {
                unmet.push(Unmet {
                    placeholder: placeholder.clone(),
                    drawing: drawing.to_owned(),
                    lack,
                });
            };
            let Some(seen) = fill.seen(placeholder.view.as_deref()) else {
                if let (true, Some(view)) = (whole, &placeholder.view) {
                    lacks(&fill.drawing, Lack::View(view.clone()));
                }
                continue;
            };
            let drawing = drawing_of(placeholder, seen, registry);
            let Some(asset) = registry.asset(&drawing) else {
                if whole {
                    lacks(&drawing, Lack::Asset);
                }
                continue;
            };
            for lack in lacking(needs, asset.info()) {
                lacks(&drawing, lack);
            }
            for (drawing, lack) in silent(needs, fill, seen, registry) {
                lacks(drawing, lack);
            }
        }
        Ok(unmet)
    }

    /// Registry name of the drawing of each instance, in their order.
    ///
    /// # Errors
    /// [`BuildError`] for a redraw stating too little or fitting no fill it stands for, a key
    /// `cast` does not fill, fills lacking what the scene needs, and those of
    /// [`SceneSpec::needs`].
    pub(super) fn resolve(
        &self,
        cast: &Cast,
        registry: &Registry,
    ) -> Result<Vec<String>, BuildError> {
        for instance in &self.instances {
            self.check_redraw(instance, cast)?;
        }
        if !cast.is_empty() {
            let unmet = self.unmet(cast, registry)?;
            if !unmet.is_empty() {
                return Err(BuildError::UnmetNeeds {
                    scene: self.id.clone(),
                    unmet,
                });
            }
        }
        self.instances
            .iter()
            .map(|instance| match &instance.drawn {
                Drawn::Scene(drawing) | Drawn::Redraw(Redraw { drawing, .. }) => {
                    Ok(drawing.clone())
                }
                Drawn::Placeholder(placeholder) => cast
                    .get(&placeholder.key)
                    .and_then(|fill| fill.seen(placeholder.view.as_deref()))
                    .map(|seen| drawing_of(placeholder, seen, registry))
                    .ok_or_else(|| self.unfilled(instance, &placeholder.key)),
            })
            .collect()
    }

    /// Fails when `instance` is a redraw stating no key or no reason, standing for a key `cast`
    /// lacks or not fitting its fill.
    fn check_redraw(&self, instance: &InstanceSpec, cast: &Cast) -> Result<(), BuildError> {
        let Drawn::Redraw(redraw) = &instance.drawn else {
            return Ok(());
        };
        let invalid = |error| BuildError::InvalidRedraw {
            scene: self.id.clone(),
            instance: instance.id.clone(),
            error,
        };
        if redraw.of.is_empty() {
            return Err(invalid(RedrawError::NoKeys));
        }
        if redraw.reason.trim().is_empty() {
            return Err(invalid(RedrawError::NoReason));
        }
        for key in &redraw.of {
            let fill = cast.get(key).ok_or_else(|| self.unfilled(instance, key))?;
            if !redraw.fits.allows(&fill.drawing) {
                return Err(BuildError::UnfitRedraw {
                    scene: self.id.clone(),
                    instance: instance.id.clone(),
                    key: key.clone(),
                    drawing: fill.drawing.clone(),
                });
            }
        }
        Ok(())
    }

    fn unfilled(&self, instance: &InstanceSpec, key: &str) -> BuildError {
        BuildError::Unfilled {
            scene: self.id.clone(),
            instance: instance.id.clone(),
            key: key.to_owned(),
        }
    }

    /// What the scene uses of its placeholders, those `cast` fills playing the acts of their
    /// drawings.
    fn survey(&self, registry: &Registry, cast: &Cast) -> Result<Needs, BuildError> {
        let mut survey = Survey::default();
        for instance in &self.instances {
            let placeholder = instance.drawn.placeholder();
            if let (Some(fit), Some(shown)) = (&instance.fit, &placeholder) {
                let measured = fit.measures(shown);
                survey.needs.placeholders.entry(measured).or_default();
            }
            survey.list(&instance.id, placeholder);
        }
        let expanded = composite::expand(
            &self.id,
            self.duration.as_secs_f64(),
            &self.steps,
            registry,
            &self.marks,
            &self.open_acts(registry, cast),
        )?;
        survey.list_pieces(expanded.steps.iter().map(|(_, step)| step));
        for instance in &self.instances {
            survey.instance(instance);
            for paint in stated::paints(instance) {
                survey.paint(&self.id, &instance.id, paint)?;
            }
            for placeholder in stated::materials(instance) {
                survey.whole(placeholder).material = true;
            }
        }
        for (_, step) in &expanded.steps {
            survey.step(&self.id, step, registry)?;
        }
        for id in &expanded.open {
            survey.of(id, |needs| needs.act = true);
        }
        for display in &self.displays {
            if let Some(instance) = &display.instance {
                survey.of(instance, |needs| {
                    needs.anchors.insert(display.anchor().to_owned());
                });
            }
        }
        if let Some(camera) = &self.camera {
            survey.of(&camera.target, |_| ());
        }
        Ok(survey.needs)
    }

    /// Act of the drawing of every instance the steps can name, open where nothing says which.
    fn open_acts<'s>(
        &'s self,
        registry: &'s Registry,
        cast: &'s Cast,
    ) -> BTreeMap<&'s str, Act<'s>> {
        let named = |drawing: &str| {
            registry
                .asset(drawing)
                .and_then(|asset| asset.info().act.as_deref())
        };
        let mut acts: BTreeMap<&str, Act<'_>> = self
            .instances
            .iter()
            .map(|instance| {
                let act = match &instance.drawn {
                    Drawn::Scene(drawing) | Drawn::Redraw(Redraw { drawing, .. }) => {
                        named(drawing).map_or(Act::Absent, Act::Named)
                    }
                    Drawn::Placeholder(placeholder) => cast
                        .get(&placeholder.key)
                        .and_then(|fill| fill.seen(placeholder.view.as_deref()))
                        .map(|seen| drawing_of(placeholder, seen, registry))
                        .and_then(|drawing| named(&drawing))
                        .map_or(Act::Open, Act::Named),
                };
                (instance.id.as_str(), act)
            })
            .collect();
        for target in self.steps.iter().flat_map(|step| &step.targets) {
            acts.entry(target).or_insert(Act::Open);
        }
        acts
    }
}

/// Registry name of what `placeholder` shows of `seen`, the drawing in the view it asks for.
fn drawing_of(placeholder: &Placeholder, seen: &str, registry: &Registry) -> String {
    match &placeholder.part {
        None => seen.to_owned(),
        Some(part) => registry.part_name(seen, part),
    }
}

/// What `needs` asks that the drawing `info` describes lacks.
fn lacking(needs: &DrawingNeeds, info: &AssetInfo) -> Vec<Lack> {
    let parts = needs.parts.iter().filter(|part| info.part(part).is_none());
    let anchors = needs
        .anchors
        .iter()
        .filter(|anchor| !info.anchors.contains_key(*anchor));
    let states = needs.states.iter().filter(|state| !info.has_state(state));
    parts
        .cloned()
        .map(Lack::Part)
        .chain(anchors.cloned().map(Lack::Anchor))
        .chain(states.cloned().map(Lack::State))
        .chain((needs.act && info.act.is_none()).then_some(Lack::Act))
        .chain((needs.inside && !info.anchors.contains_key(INSIDE)).then_some(Lack::Inside))
        .collect()
}

/// The paints and the material `needs` asks of the drawing `seen` of `fill` that the drawings
/// speaking for it lack, each with that drawing.
fn silent<'f>(
    needs: &DrawingNeeds,
    fill: &'f Fill,
    seen: &'f str,
    registry: &'f Registry,
) -> Vec<(&'f str, Lack)> {
    let mut silent = Vec::new();
    let lost = (fill.drawing.as_str(), Lack::Asset);
    if !needs.paints.is_empty() {
        match stated::speaking(fill, seen, registry, |info| !info.paints.is_empty()) {
            Some((drawing, info)) => silent.extend(
                needs
                    .paints
                    .iter()
                    .filter(|paint| !info.paints.contains_key(*paint))
                    .map(|paint| (drawing, Lack::Paint(paint.clone()))),
            ),
            None => silent.push(lost.clone()),
        }
    }
    if needs.material {
        match stated::speaking(fill, seen, registry, |info| info.material.is_some()) {
            Some((_, info)) if info.material.is_some() => {}
            Some((drawing, _)) => silent.push((drawing, Lack::Material)),
            None if silent.contains(&lost) => {}
            None => silent.push(lost),
        }
    }
    silent
}

/// Needs gathered over a scene, by the ids it names its instances with.
#[derive(Default)]
struct Survey<'s> {
    /// Placeholder of each instance, `None` for one drawn otherwise.
    listed: BTreeMap<&'s str, Option<Placeholder>>,
    needs: Needs,
}

impl<'s> Survey<'s> {
    fn list(&mut self, id: &'s str, placeholder: Option<Placeholder>) {
        if let Some(shown) = &placeholder {
            self.needs.placeholders.entry(shown.clone()).or_default();
            if let Some(part) = &shown.part {
                self.whole(shown).parts.insert(part.clone());
            }
        }
        self.listed.insert(id, placeholder);
    }

    /// Lists the instances the `release` steps of `steps` cut out of others.
    fn list_pieces(&mut self, steps: impl Iterator<Item = &'s StepSpec>) {
        let mut cuts: Vec<(&StepSpec, &str, &str)> = steps
            .filter(|step| step.animation == RELEASE)
            .filter_map(|step| Some((step, text(step, "part")?, text(step, "as")?)))
            .collect();
        cuts.sort_by(|(first, ..), (second, ..)| first.start.total_cmp(&second.start));
        for (step, part, piece) in cuts {
            let source = step.targets.first().map(String::as_str).unwrap_or_default();
            let placeholder = self.listed.get(source).cloned().flatten();
            self.list(piece, placeholder.map(|shown| shown.part(part)));
        }
    }

    /// Records what `record` says the scene uses of instance `id`.
    fn of(&mut self, id: &str, record: impl FnOnce(&mut DrawingNeeds)) {
        match self.listed.get(id) {
            Some(Some(placeholder)) => {
                let placeholders = &mut self.needs.placeholders;
                record(placeholders.entry(placeholder.clone()).or_default());
            }
            Some(None) => {}
            None => {
                self.needs.unresolved.insert(id.to_owned());
            }
        }
    }

    /// What the scene uses of the whole drawing `placeholder` shows or is a part of.
    fn whole(&mut self, placeholder: &Placeholder) -> &mut DrawingNeeds {
        let whole = Placeholder {
            part: None,
            ..placeholder.clone()
        };
        self.needs.placeholders.entry(whole).or_default()
    }

    /// Records the paint `text`, stated by `by` of scene `scene`, reads, if any.
    fn paint(&mut self, scene: &str, by: &str, text: &str) -> Result<(), BuildError> {
        if let Some((placeholder, name)) = stated::reference(scene, by, text)? {
            self.whole(&placeholder).paints.insert(name.to_owned());
        }
        Ok(())
    }

    /// Records that the scene places something at `point`.
    fn anchor(&mut self, point: &AnchorPoint) {
        self.of(&point.instance, |needs| {
            needs.anchors.insert(point.anchor.clone());
        });
    }

    /// Records what `instance` states of its own drawing and of what carries it.
    fn instance(&mut self, instance: &InstanceSpec) {
        self.of(&instance.id, |needs| {
            let modelled = instance
                .mechanics
                .iter()
                .flat_map(|mechanics| mechanics.parts.keys());
            needs.parts.extend(
                instance
                    .parts
                    .keys()
                    .chain(instance.part_roles.keys())
                    .chain(&instance.released)
                    .chain(modelled)
                    .cloned(),
            );
            needs.states.extend(instance.state.clone());
            needs.slots.extend(instance.slots.keys().cloned());
            let aligned = instance.aligned.x.iter().chain(&instance.aligned.y);
            needs.anchors.extend(aligned.cloned());
        });
        if let Position::Anchor(point) = &instance.at {
            self.anchor(point);
        }
        if let Some(attach) = &instance.attach {
            self.of(&attach.to, |needs| {
                needs.anchors.insert(attach.anchor.clone());
            });
        }
        if let Some(container) = &instance.inside {
            self.of(container, |needs| needs.inside = true);
        }
    }

    /// Records what `step` of scene `scene` uses of its targets.
    fn step(
        &mut self,
        scene: &str,
        step: &StepSpec,
        registry: &Registry,
    ) -> Result<(), BuildError> {
        for target in &step.targets {
            if step.animation != LIGHT {
                self.of(target, |_| ());
            }
        }
        for point in step.params.0.values().flat_map(ParamValue::anchors) {
            self.anchor(point);
        }
        for text in step.params.0.values().flat_map(ParamValue::texts) {
            self.paint(scene, &step.animation, text)?;
        }
        match step.animation.as_str() {
            WIND | ADD_GRAINS | LIGHT | HOLD | CAMERA => {}
            PULL => {
                for (target, point) in step.targets.iter().zip(text(step, "point")) {
                    self.of(target, |needs| {
                        needs.anchors.insert(point.to_owned());
                    });
                }
            }
            RELEASE | FRAGMENT => {
                if let Some(part) = text(step, "part") {
                    for target in &step.targets {
                        self.of(target, |needs| {
                            needs.parts.insert(part.to_owned());
                        });
                    }
                }
            }
            PLACE_INTO | CONTAIN => {
                if let Some(container) = step.targets.get(1) {
                    self.of(container, |needs| {
                        needs.inside = true;
                        if step.animation == PLACE_INTO {
                            needs.anchors.insert(MOUTH.to_owned());
                        }
                    });
                }
            }
            name => {
                let animation =
                    registry
                        .animation(name)
                        .ok_or_else(|| BuildError::UnknownAnimation {
                            scene: scene.to_owned(),
                            name: name.to_owned(),
                        })?;
                let requirements = animation.requirements(&step.params);
                for (position, target) in step.targets.iter().enumerate() {
                    if let Some(requirement) = requirements.for_target(position) {
                        self.of(target, |needs| {
                            needs.parts.extend(requirement.parts.iter().cloned());
                            needs.anchors.extend(requirement.anchors.iter().cloned());
                            needs.states.extend(requirement.states.iter().cloned());
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

/// Text param `name` of `step`.
fn text<'s>(step: &'s StepSpec, name: &str) -> Option<&'s str> {
    match step.params.get(name) {
        Some(ParamValue::Text(text)) => Some(text),
        _ => None,
    }
}
