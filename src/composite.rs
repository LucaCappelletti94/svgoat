//! Animations written as data, inner steps over named roles timed in beats, which the compositor
//! expands into scene steps.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::diagnostic::{BuildError, CompositeError};
use crate::params::{AnchorPoint, ParamValue, Params};
use crate::registry::Registry;
use crate::scene::StepSpec;

/// Prefix of a param value standing for the calling step's param of that name.
const PARAM: &str = "param:";

/// Prefix of an inner step's animation standing for the act of the drawing in that role.
const ACT: &str = "act:";

/// Prefix of a param value standing for the scene's mark of that name.
const MARK: &str = "mark:";

/// An animation written as inner steps over named roles. A scene step naming it binds its targets
/// to the roles in order and shares its span evenly among the beats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composite {
    /// Role names, bound in order to the calling step's targets.
    pub roles: Vec<String>,
    /// Length in beats, so a trailing hold with no inner step keeps its share of the span.
    pub beats: f64,
    /// Defaults of the params inner steps take through `param:NAME`.
    #[serde(default, skip_serializing_if = "is_empty")]
    pub params: Params,
    /// Inner steps.
    pub steps: Vec<CompositeStep>,
}

impl Composite {
    /// The one of `targets`, as many as its roles, that `role` stands for.
    fn target<'t>(&self, targets: &'t [String], role: &str) -> Option<&'t String> {
        self.roles
            .iter()
            .zip(targets)
            .find_map(|(declared, target)| (declared == role).then_some(target))
    }
}

/// One step of a [`Composite`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositeStep {
    /// Registry name of an animation or another composite.
    pub animation: String,
    /// Roles it acts on, in the order the animation expects.
    pub roles: Vec<String>,
    /// Parameters, a `param:NAME` value taking the calling step's `NAME` and an
    /// [`AnchorPoint`] naming a role in place of an instance.
    #[serde(default, skip_serializing_if = "is_empty")]
    pub params: Params,
    /// Start in beats.
    pub start: f64,
    /// End in beats.
    pub end: f64,
}

fn is_empty(params: &Params) -> bool {
    params.0.is_empty()
}

/// The act of the drawing of an instance.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Act<'a> {
    /// The animation of this name.
    Named(&'a str),
    /// The drawing names none.
    Absent,
    /// No drawing is known yet.
    Open,
}

/// What the steps of a scene stand for.
pub(crate) struct Expanded {
    /// Scene steps, each with the index of the scene step it comes from.
    pub(crate) steps: Vec<(usize, StepSpec)>,
    /// Instances whose open act a composite plays.
    pub(crate) open: BTreeSet<String>,
}

/// Scene steps that `steps` of scene `scene` stand for, each with the index of the scene step it
/// comes from, every composite expanded, every `act:ROLE` animation replaced by the act `acts`
/// gives the instance bound to `ROLE`, the step left out where that act is open, and every
/// `mark:NAME` value replaced by mark `NAME`.
///
/// # Errors
/// Returns [`BuildError::Composite`] for a composite that calls itself, has no positive length,
/// places an inner step outside its beats, names an unknown role, lacks a param or plays the act
/// of a drawing naming none, [`BuildError::TargetCount`] for a call whose targets do not match the
/// roles, [`BuildError::UnknownInstance`] for an unknown composite target,
/// [`BuildError::InvalidSpan`] for a step outside the scene, and [`BuildError::UnknownMark`]
/// for a mark the scene lacks.
pub(crate) fn expand(
    scene: &str,
    duration: f64,
    steps: &[StepSpec],
    registry: &Registry,
    marks: &BTreeMap<String, [f64; 2]>,
    acts: &BTreeMap<&str, Act<'_>>,
) -> Result<Expanded, BuildError> {
    let mut expansion = Expansion {
        scene,
        duration,
        index: 0,
        registry,
        marks,
        acts,
        out: Expanded {
            steps: Vec::with_capacity(steps.len()),
            open: BTreeSet::new(),
        },
    };
    for (index, step) in steps.iter().enumerate() {
        expansion.index = index;
        expansion.unfold(step.clone(), &mut Vec::new())?;
    }
    Ok(expansion.out)
}

/// Expansion of one scene's steps.
struct Expansion<'a> {
    scene: &'a str,
    duration: f64,
    /// Index of the scene step being expanded.
    index: usize,
    registry: &'a Registry,
    marks: &'a BTreeMap<String, [f64; 2]>,
    /// Act each instance's drawing names, by instance id.
    acts: &'a BTreeMap<&'a str, Act<'a>>,
    out: Expanded,
}

impl Expansion<'_> {
    fn fail(&self, composite: &str, error: CompositeError) -> BuildError {
        BuildError::Composite {
            scene: self.scene.to_owned(),
            step: self.index,
            composite: composite.to_owned(),
            error,
        }
    }

    /// Adds `step`, or the steps it expands to when it names a composite, `within` holding the
    /// composites being expanded around it.
    fn unfold(&mut self, step: StepSpec, within: &mut Vec<String>) -> Result<(), BuildError> {
        if !(step.start >= -1e-9 && step.start <= step.end && step.end <= self.duration + 1e-9) {
            return Err(BuildError::InvalidSpan {
                scene: self.scene.to_owned(),
                step: self.index,
                start: step.start,
                end: step.end,
                duration: self.duration,
            });
        }
        let Some(composite) = self.registry.composite(&step.animation) else {
            let params = self.marked(&step.params)?;
            self.out
                .steps
                .push((self.index, StepSpec { params, ..step }));
            return Ok(());
        };
        let name = step.animation.as_str();
        if within.iter().any(|outer| outer == name) {
            return Err(self.fail(name, CompositeError::Cycle));
        }
        if step.targets.len() != composite.roles.len() {
            return Err(BuildError::TargetCount {
                scene: self.scene.to_owned(),
                animation: name.to_owned(),
                got: step.targets.len(),
                expected: composite.roles.len().to_string(),
            });
        }
        for target in &step.targets {
            if !self.acts.contains_key(target.as_str()) {
                return Err(BuildError::UnknownInstance {
                    scene: self.scene.to_owned(),
                    step: self.index,
                    name: target.clone(),
                });
            }
        }
        if !(composite.beats.is_finite() && composite.beats > 0.0) {
            return Err(self.fail(name, CompositeError::Beats(composite.beats)));
        }
        let beat = (step.end - step.start) / composite.beats;
        within.push(name.to_owned());
        for inner in &composite.steps {
            if !(inner.start >= 0.0 && inner.start <= inner.end && inner.end <= composite.beats) {
                let (start, end) = (inner.start, inner.end);
                return Err(self.fail(name, CompositeError::Span { start, end }));
            }
            let mut targets = Vec::with_capacity(inner.roles.len());
            for role in &inner.roles {
                targets.push(self.bound(name, composite, &step.targets, role)?.clone());
            }
            let mut params = Params::new();
            let bind = |point: &AnchorPoint| {
                composite
                    .target(&step.targets, &point.instance)
                    .map(|target| {
                        AnchorPoint::new(target.as_str(), point.anchor.as_str()).by(point.by)
                    })
                    .ok_or_else(|| CompositeError::UnknownRole(point.instance.clone()))
            };
            for (key, value) in &inner.params.0 {
                let value = given(value, &step.params, &composite.params, &bind)
                    .map_err(|error| self.fail(name, error))?;
                params.0.insert(key.clone(), value);
            }
            let animation = match inner.animation.strip_prefix(ACT) {
                Some(role) => {
                    let instance = self.bound(name, composite, &step.targets, role)?;
                    let Some(act) = self.act(name, instance)? else {
                        self.out.open.insert(instance.clone());
                        continue;
                    };
                    act
                }
                None => inner.animation.clone(),
            };
            let inner = StepSpec {
                animation,
                targets,
                params,
                start: step.start + inner.start * beat,
                end: step.start + inner.end * beat,
                aesthetic: step.aesthetic,
                characters: step.characters.map(|characters| {
                    if inner.end >= composite.beats {
                        characters
                    } else {
                        0
                    }
                }),
            };
            self.unfold(inner, within)?;
        }
        within.pop();
        Ok(())
    }

    /// The target of `targets`, given to composite `name`, that `role` stands for.
    fn bound<'t>(
        &self,
        name: &str,
        composite: &Composite,
        targets: &'t [String],
        role: &str,
    ) -> Result<&'t String, BuildError> {
        composite
            .target(targets, role)
            .ok_or_else(|| self.fail(name, CompositeError::UnknownRole(role.to_owned())))
    }

    /// The act the drawing of `instance`, bound in composite `name`, names, `None` where it is
    /// open.
    fn act(&self, name: &str, instance: &str) -> Result<Option<String>, BuildError> {
        match self.acts.get(instance) {
            Some(Act::Named(act)) => Ok(Some((*act).to_owned())),
            Some(Act::Open) => Ok(None),
            Some(Act::Absent) | None => {
                Err(self.fail(name, CompositeError::NoAct(instance.to_owned())))
            }
        }
    }

    /// `params` with every `mark:NAME` value replaced by the point of mark `NAME`.
    fn marked(&self, params: &Params) -> Result<Params, BuildError> {
        let mut marked = Params::new();
        for (key, value) in &params.0 {
            marked.0.insert(key.clone(), self.mark(value)?);
        }
        Ok(marked)
    }

    fn mark(&self, value: &ParamValue) -> Result<ParamValue, BuildError> {
        match value {
            ParamValue::Text(text) => match text.strip_prefix(MARK) {
                Some(mark) => self
                    .marks
                    .get(mark)
                    .map(|point| ParamValue::Pair(*point))
                    .ok_or_else(|| BuildError::UnknownMark {
                        scene: self.scene.to_owned(),
                        step: self.index,
                        mark: mark.to_owned(),
                    }),
                None => Ok(value.clone()),
            },
            ParamValue::List(values) => values
                .iter()
                .map(|value| self.mark(value))
                .collect::<Result<_, _>>()
                .map(ParamValue::List),
            _ => Ok(value.clone()),
        }
    }
}

/// Finds the instance the role an anchor names stands for.
type Bind<'a> = &'a dyn Fn(&AnchorPoint) -> Result<AnchorPoint, CompositeError>;

/// `value` of a composite with every `param:NAME` replaced by `NAME` of the calling step's `params`,
/// or else of the composite's `defaults`, and every anchor the composite itself writes bound by
/// `bind`.
fn given(
    value: &ParamValue,
    params: &Params,
    defaults: &Params,
    bind: Bind<'_>,
) -> Result<ParamValue, CompositeError> {
    match value {
        ParamValue::Text(text) => match text.strip_prefix(PARAM) {
            Some(name) => match (params.get(name), defaults.get(name)) {
                (Some(passed), _) => Ok(passed.clone()),
                (None, Some(default)) => bound_anchors(default, bind),
                (None, None) => Err(CompositeError::MissingParam(name.to_owned())),
            },
            None => Ok(value.clone()),
        },
        ParamValue::List(values) => values
            .iter()
            .map(|value| given(value, params, defaults, bind))
            .collect::<Result<_, _>>()
            .map(ParamValue::List),
        _ => bound_anchors(value, bind),
    }
}

/// `value` with every anchor it names bound by `bind`.
fn bound_anchors(value: &ParamValue, bind: Bind<'_>) -> Result<ParamValue, CompositeError> {
    match value {
        ParamValue::Anchor(point) => bind(point).map(ParamValue::Anchor),
        ParamValue::List(values) => values
            .iter()
            .map(|value| bound_anchors(value, bind))
            .collect::<Result<_, _>>()
            .map(ParamValue::List),
        _ => Ok(value.clone()),
    }
}
