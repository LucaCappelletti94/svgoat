//! Places given by the anchors of instances, those instances start at and those params name.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::bodies::{FRAGMENT, PULL, Run};
use super::grains::ADD_GRAINS;
use super::lights::LIGHT;
use super::{CAMERA, Compositor, InstanceSpec, Mount, PLACE_INTO, Slot, StepSpec};
use crate::animation::{Animation, ParamKind};
use crate::cast::{Cast, Drawn, Fit, FitError, Measured, Placeholder};
use crate::diagnostic::{BuildError, CameraError, PlacingError};
use crate::geom::{Affine, Point};
use crate::params::{AnchorPoint, ParamValue};
use crate::registry::Registry;
use crate::scene::SceneSpec;
use crate::timeline::Pose;

/// Where an instance starts, in a scene file `[x, y]` or an [`AnchorPoint`] table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    untagged,
    expecting = "a position is `[x, y]` or a table of `anchor`, written `INSTANCE/NAME`, and `by`"
)]
pub enum Position {
    /// Scene position, or for an instance attached to or inside another the offset in the parent's
    /// asset units from the anchor it is attached at or from the container's `inside` anchor.
    At([f64; 2]),
    /// The place of an anchor of another instance as the scene starts, shifted in the units the
    /// instance is placed in. The instance does not ride on it.
    Anchor(AnchorPoint),
}

impl From<[f64; 2]> for Position {
    fn from(at: [f64; 2]) -> Self {
        Self::At(at)
    }
}

impl From<AnchorPoint> for Position {
    fn from(point: AnchorPoint) -> Self {
        Self::Anchor(point)
    }
}

impl Position {
    /// Its numbers, zero for an anchor, whose place is known once the scene is composed.
    pub(super) fn numbers(&self) -> Point {
        match self {
            Self::At([x, y]) => Point::new(*x, *y),
            Self::Anchor(_) => Point::default(),
        }
    }
}

/// Anchors of an instance's own drawing its position places instead of the origin.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aligned {
    /// Anchor placed horizontally, the origin when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    /// Anchor placed vertically, the origin when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
}

impl Aligned {
    /// Whether the origin is placed on both axes.
    #[must_use]
    pub const fn is_origin(&self) -> bool {
        self.x.is_none() && self.y.is_none()
    }
}

/// Units a point of a step is read in.
enum Units {
    Scene,
    /// Those this instance is placed in.
    Placed(usize),
    /// Those this instance is placed in, from where its origin stands.
    FromOrigin(usize),
    /// Asset units of this instance, posed with the part when given.
    Asset(usize, Option<String>),
    /// Asset units of the parent of the mount, from its anchor.
    Inside(Mount),
}

impl Units {
    fn instance(&self) -> Option<usize> {
        match self {
            Self::Scene => None,
            Self::Placed(index) | Self::FromOrigin(index) | Self::Asset(index, _) => Some(*index),
            Self::Inside(mount) => Some(mount.parent),
        }
    }
}

/// Why a place at an anchor is not found.
enum Failure {
    Placing(PlacingError),
    /// The instance has no such anchor.
    Missing,
    Build(BuildError),
}

impl From<PlacingError> for Failure {
    fn from(error: PlacingError) -> Self {
        Self::Placing(error)
    }
}

impl From<BuildError> for Failure {
    fn from(error: BuildError) -> Self {
        Self::Build(error)
    }
}

impl SceneSpec {
    /// The spec, resolved with `cast`, with every `fit` turned into the scale it comes to.
    pub(super) fn sized(
        &self,
        cast: &Cast,
        registry: &Registry,
    ) -> Result<Cow<'_, Self>, BuildError> {
        if self.instances.iter().all(|instance| instance.fit.is_none()) {
            return Ok(Cow::Borrowed(self));
        }
        let mut spec = self.clone();
        for instance in &mut spec.instances {
            let Some(fit) = instance.fit.take() else {
                continue;
            };
            let fail = |error| BuildError::Fit {
                scene: self.id.clone(),
                instance: instance.id.clone(),
                error,
            };
            let Drawn::Placeholder(placeholder) = &instance.drawn else {
                return Err(fail(FitError::NotOpen));
            };
            let measured = fit.measures(placeholder);
            let asset = cast
                .get(&measured.key)
                .and_then(|fill| fill.seen(measured.view.as_deref()))
                .and_then(|drawing| registry.asset(drawing))
                .expect("the fills of a resolved scene hold every drawing it measures");
            instance.scale *= fit.ratio(asset.info().view_box).map_err(fail)?;
        }
        Ok(Cow::Owned(spec))
    }
}

impl Fit {
    /// The whole drawing whose size it states for an instance showing `placeholder`.
    pub(super) fn measures(&self, placeholder: &Placeholder) -> Placeholder {
        Placeholder {
            key: placeholder.key.clone(),
            view: match &self.measured {
                None => placeholder.view.clone(),
                Some(Measured::Main) => None,
                Some(Measured::View(view)) => Some(view.clone()),
            },
            part: None,
        }
    }
}

impl<'a> Compositor<'a> {
    /// Places the instances that start at anchors or by their own anchors.
    pub(super) fn settle(&mut self) -> Result<(), BuildError> {
        let given =
            |spec: &InstanceSpec| matches!(spec.at, Position::At(_)) && spec.aligned.is_origin();
        let mut settled: Vec<bool> = self
            .instances
            .iter()
            .map(|placed| given(&placed.spec) && placed.mount.is_none())
            .collect();
        if self.instances.iter().all(|placed| given(&placed.spec)) {
            return Ok(());
        }
        for index in 0..settled.len() {
            self.settle_from(index, &mut settled, &mut Vec::new())?;
        }
        Ok(())
    }

    /// Places instance `index` after what its place depends on, `trail` holding the instances
    /// waiting for it.
    fn settle_from(
        &mut self,
        index: usize,
        settled: &mut [bool],
        trail: &mut Vec<usize>,
    ) -> Result<(), BuildError> {
        if settled[index] {
            return Ok(());
        }
        trail.push(index);
        let placed = &self.instances[index];
        let owner = match &placed.spec.at {
            Position::At(_) => None,
            Position::Anchor(point) => Some(self.named(&point.instance, 0.0).ok_or_else(|| {
                self.start_error(index, PlacingError::Unknown(point.instance.clone()))
            })?),
        };
        let parent = placed.mount.as_ref().map(|mount| mount.parent);
        for needed in [parent, owner].into_iter().flatten() {
            if trail.contains(&needed) {
                let id = self.instances[needed].spec.id.clone();
                return Err(self.start_error(index, PlacingError::Cycle(id)));
            }
            self.settle_from(needed, settled, trail)?;
        }
        trail.pop();
        settled[index] = true;
        let at = self.start(index, owner)?;
        self.instances[index].placement.at = at;
        self.align(index)?;
        let placed = &mut self.instances[index];
        let (at, from) = (
            placed.placement.at,
            placed
                .mount
                .as_ref()
                .map_or_else(Point::default, |mount| mount.anchor),
        );
        if !matches!(placed.spec.at, Position::At(_)) || !placed.spec.aligned.is_origin() {
            placed.spec.at = Position::At([at.x - from.x, at.y - from.y]);
            placed.spec.aligned = Aligned::default();
        }
        Ok(())
    }

    /// Where `at` of instance `index` places it, `owner` being the instance whose anchor it names.
    fn start(&self, index: usize, owner: Option<usize>) -> Result<Point, BuildError> {
        let placed = &self.instances[index];
        let (Position::Anchor(point), Some(owner)) = (&placed.spec.at, owner) else {
            return Ok(placed.placement.at);
        };
        self.place(point, owner, &Units::Placed(index), 0.0)
            .map_err(|failure| self.unstarted(index, failure, ("at", owner, &point.anchor)))
    }

    /// Why instance `index` has no place to start at, the anchor `anchor` that
    /// `field` names being looked for on instance `owner`.
    fn unstarted(
        &self,
        index: usize,
        failure: Failure,
        (field, owner, anchor): (&str, usize, &str),
    ) -> BuildError {
        match failure {
            Failure::Placing(error) => self.start_error(index, error),
            Failure::Missing => self.missing_anchor(field, owner, anchor),
            Failure::Build(error) => error,
        }
    }

    /// Shifts instance `index` until the anchors it is aligned by lie where its origin was placed.
    fn align(&mut self, index: usize) -> Result<(), BuildError> {
        let placed = &self.instances[index];
        let aligned = &placed.spec.aligned;
        let mut at = placed.placement.at;
        for (name, across) in [(&aligned.x, true), (&aligned.y, false)] {
            let Some(name) = name else { continue };
            let own = AnchorPoint::new(placed.spec.id.as_str(), name.as_str());
            let lies = self
                .place(&own, index, &Units::Placed(index), 0.0)
                .map_err(|failure| self.unstarted(index, failure, ("aligned", index, name)))?;
            if across {
                at.x += placed.placement.at.x - lies.x;
            } else {
                at.y += placed.placement.at.y - lies.y;
            }
        }
        self.instances[index].placement.at = at;
        Ok(())
    }

    fn start_error(&self, index: usize, error: PlacingError) -> BuildError {
        BuildError::Start {
            scene: self.scene.clone(),
            instance: self.instances[index].spec.id.clone(),
            error,
        }
    }

    fn missing_anchor(&self, animation: &str, owner: usize, anchor: &str) -> BuildError {
        BuildError::MissingPart {
            scene: self.scene.clone(),
            animation: animation.to_owned(),
            instance: self.instances[owner].spec.id.clone(),
            kind: "anchor",
            name: anchor.to_owned(),
        }
    }

    /// The instance of id `name` drawn at `time`, else the latest of that id.
    fn named(&self, name: &str, time: f64) -> Option<usize> {
        let of_name = || {
            let latest_first = self.instances.iter().enumerate().rev();
            latest_first.filter_map(|(index, placed)| (placed.spec.id == name).then_some(index))
        };
        of_name()
            .find(|&index| {
                let present = self.present(index);
                present.start <= time + 1e-9 && time + 1e-9 < present.end
            })
            .or_else(|| of_name().next())
    }

    /// `step` with the anchors its params name replaced by the points they stand for as it
    /// starts. A `camera` step keeps its own until the bodies have moved.
    pub(super) fn placed_step<'s>(
        &self,
        index: usize,
        step: &'s StepSpec,
    ) -> Result<Cow<'s, StepSpec>, BuildError> {
        let named = |value: &ParamValue| !value.anchors().is_empty();
        if step.animation == CAMERA || !step.params.0.values().any(named) {
            return Ok(Cow::Borrowed(step));
        }
        let mut placed = step.clone();
        for (name, value) in &mut placed.params.0 {
            if !named(value) {
                continue;
            }
            let fail = |message: String| self.step_error(index, &step.animation, message);
            let refused = || fail(format!("`{name}` takes no anchor"));
            let ParamValue::Anchor(point) = value else {
                return Err(refused());
            };
            let units = self.units(index, step, name)?.ok_or_else(refused)?;
            let owner = self.named(&point.instance, step.start).ok_or_else(|| {
                let error = PlacingError::Unknown(point.instance.clone());
                fail(format!("`{name}` {error}"))
            })?;
            let at =
                self.place(point, owner, &units, step.start)
                    .map_err(|failure| match failure {
                        Failure::Placing(error) => fail(format!("`{name}` {error}")),
                        Failure::Missing => {
                            self.missing_anchor(&step.animation, owner, &point.anchor)
                        }
                        Failure::Build(error) => error,
                    })?;
            *value = ParamValue::Pair([at.x, at.y]);
        }
        Ok(Cow::Owned(placed))
    }

    /// Units param `name` of `step` is read in, absent when it takes no anchor.
    fn units(
        &self,
        index: usize,
        step: &StepSpec,
        name: &str,
    ) -> Result<Option<Units>, BuildError> {
        let part = match step.params.get("part") {
            Some(ParamValue::Text(part)) if !part.is_empty() => Some(part),
            _ => None,
        };
        let target = |position: usize| {
            step.targets
                .get(position)
                .map(|target| self.find_instance(index, target))
                .transpose()
        };
        Ok(match (step.animation.as_str(), name) {
            (PULL, "to") | (ADD_GRAINS | LIGHT, "at") => Some(Units::Scene),
            (FRAGMENT, "at") => Some(Units::Asset(self.sole_target(index, step)?, part.cloned())),
            (PLACE_INTO, "at") => target(1)?
                .map(|container| {
                    let info = self.instances[container].asset.info();
                    Mount::on(info, container, "inside", true)
                        .map(Units::Inside)
                        .ok_or_else(|| self.missing_anchor(PLACE_INTO, container, "inside"))
                })
                .transpose()?,
            (animation, _) => {
                let kind = self
                    .registry
                    .animation(animation)
                    .into_iter()
                    .flat_map(Animation::params)
                    .find(|param| param.name == name)
                    .map(|param| param.kind);
                match kind {
                    Some(ParamKind::Place) => target(0)?.map(Units::Placed),
                    Some(ParamKind::Offset) if part.is_none() => target(0)?.map(Units::FromOrigin),
                    _ => None,
                }
            }
        })
    }

    /// Place at `time` of `point`, an anchor of instance `owner`, in `units`.
    fn place(
        &self,
        point: &AnchorPoint,
        owner: usize,
        units: &Units,
        time: f64,
    ) -> Result<Point, Failure> {
        let id = |index: usize| self.instances[index].spec.id.clone();
        let mount = Mount::on(
            self.instances[owner].asset.info(),
            owner,
            &point.anchor,
            false,
        )
        .ok_or(Failure::Missing)?;
        let read = units.instance();
        if let Some(read) = read {
            let (one, other) = (&self.instances[owner].spec, &self.instances[read].spec);
            let deep = one.shown_depth().total_cmp(&other.shown_depth());
            if one.fixed != other.fixed || deep.is_ne() {
                return Err(PlacingError::Apart(id(owner)).into());
            }
        }
        let run = self.run_until(owner, read, time)?;
        let loose = |index, part| self.loose(index, part, run.as_ref(), time);
        let unknown = loose(owner, mount.part.as_deref()).or_else(|| match units {
            Units::Asset(index, part) => loose(*index, part.as_deref()),
            _ => None,
        });
        if let Some(index) = unknown {
            return Err(PlacingError::Loose(id(index)).into());
        }
        let moved: Option<&BTreeMap<Slot, Pose>> = run.as_ref().map(|run| &run.posed);
        let pose = |slot: &Slot, time: f64| {
            moved
                .and_then(|moved| moved.get(slot))
                .copied()
                .unwrap_or_else(|| Self::pose(&self.channels, slot, time))
        };
        let seen = self
            .part_frame(owner, mount.part.as_deref(), time, &pose)
            .affine
            .apply(mount.anchor);
        let within = |frame: Affine| {
            frame
                .inverse()
                .map(|inverse| inverse.apply(seen))
                .ok_or(PlacingError::Flat)
        };
        let at = match units {
            Units::Scene => seen,
            Units::Placed(index) => within(self.parent_frame(*index, time, &pose).affine)?,
            Units::FromOrigin(index) => {
                let at = within(self.parent_frame(*index, time, &pose).affine)?;
                let own = pose(&Slot::Root(*index), time);
                let origin = self.instances[*index].placement.at;
                Point::new(
                    at.x - origin.x - own.translate_x,
                    at.y - origin.y - own.translate_y,
                )
            }
            Units::Asset(index, part) => {
                within(self.part_frame(*index, part.as_deref(), time, &pose).affine)?
            }
            Units::Inside(inside) => {
                let part = inside.part.as_deref();
                let at = within(self.part_frame(inside.parent, part, time, &pose).affine)?;
                Point::new(at.x - inside.anchor.x, at.y - inside.anchor.y)
            }
        };
        Ok(Point::new(at.x + point.by[0], at.y + point.by[1]))
    }

    /// The bodies of the scene moved until `time`, when they move `owner`, `read` or what carries
    /// them.
    fn run_until(
        &self,
        owner: usize,
        read: Option<usize>,
        time: f64,
    ) -> Result<Option<Run<'a>>, BuildError> {
        let moved = |index: usize| {
            self.modelled(index) && (time > 0.0 || self.instances[index].spec.bodies.is_some())
        };
        let mut carriers = std::iter::once(owner).chain(read).flat_map(|index| {
            std::iter::successors(Some(index), |&index| {
                let mount = self.instances[index].mount.as_ref()?;
                Some(mount.parent)
            })
        });
        if carriers.any(moved) {
            self.stepped(self.model.entered, time)
        } else {
            Ok(None)
        }
    }

    /// The instance among `index` and what carries it whose drawing at `time` no longer holds
    /// `part` of `index` or the part its mount rides, or whose bodies `run` does not place.
    fn loose(
        &self,
        mut index: usize,
        part: Option<&str>,
        run: Option<&Run<'a>>,
        time: f64,
    ) -> Option<usize> {
        let mut part = part;
        loop {
            let chain = part.map_or_else(Vec::new, |part| self.part_chain(index, part));
            let broken = run.is_some_and(|run| {
                run.broken().any(|(owner, part)| {
                    owner == index && part.is_none_or(|part| chain.contains(part))
                })
            });
            let piece = self.modelled(index) && index >= self.model.entered;
            if self.mass(index) || broken || piece || self.came_off(index, &chain, time) {
                return Some(index);
            }
            let mount = self.instances[index].mount.as_ref()?;
            (index, part) = (mount.parent, mount.part.as_deref());
        }
    }

    /// Whether one of `parts` has left instance `index` by `time`.
    fn came_off(&self, index: usize, parts: &[String], time: f64) -> bool {
        parts.iter().any(|part| {
            self.instances[index].spec.released.contains(part)
                || self
                    .released
                    .iter()
                    .any(|(owner, gone, at)| *owner == index && gone == part && *at <= time + 1e-9)
        })
    }

    /// Centre of the framing that shows `point` of a `via` of camera step `step` in the middle of
    /// the frame, once the bodies have moved.
    pub(super) fn via_anchor(
        &self,
        index: usize,
        step: &StepSpec,
        point: &AnchorPoint,
    ) -> Result<Point, BuildError> {
        let fail = |error: PlacingError| self.step_error(index, CAMERA, format!("`via` {error}"));
        let owner = self
            .named(&point.instance, step.start)
            .ok_or_else(|| fail(PlacingError::Unknown(point.instance.clone())))?;
        let placed = &self.instances[owner];
        if placed.spec.fixed {
            return Err(BuildError::Camera {
                scene: self.scene.clone(),
                step: Some(index),
                error: CameraError::FixedTarget(point.instance.clone()),
            });
        }
        let mount = Mount::on(placed.asset.info(), owner, &point.anchor, false)
            .ok_or_else(|| self.missing_anchor(CAMERA, owner, &point.anchor))?;
        let part = mount.part.as_deref();
        let chain = part.map_or_else(Vec::new, |part| self.part_chain(owner, part));
        if self.mass(owner) || self.came_off(owner, &chain, step.start) {
            return Err(fail(PlacingError::Loose(point.instance.clone())));
        }
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        let frame = self.part_frame(owner, part, step.start, &pose);
        let at = self.centred(frame.affine.apply(mount.anchor), owner);
        Ok(Point::new(at.x + point.by[0], at.y + point.by[1]))
    }
}
