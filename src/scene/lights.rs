//! The lights of a scene, and the shines and shades they draw on the bodies whose drawings mark
//! them.

use std::borrow::Cow;
use std::collections::BTreeMap;

use super::{
    Compositor, OUTLINE_TOLERANCE, Poured, Slot, StepSpec, divide_strokes, state_channel, thinned,
    thinned_by, valid_id,
};
use crate::animation::parse_easing;
use crate::asset::{drawn_shapes, width_within};
use crate::diagnostic::{BuildError, LightError};
use crate::geom::{Affine, Point};
use crate::light::{Hull, Light, LightState, Mark, MarkKind, Source, seen_from};
use crate::liquid::LIQUID_PART;
use crate::params::ParamValue;
use crate::scene::SceneSpec;
use crate::time::{Easing, fmt_num};
use crate::timeline::{Basis, Channel, Key, Outline, Prop, Track, outline_at, path_data};
use crate::xml::{Element, Node};

/// Step that fades or moves lights of the scene.
pub(super) const LIGHT: &str = "light";

/// Samples per second of a shine or shade.
const RATE: f64 = 30.0;

/// A light of the scene through it.
pub(super) struct SceneLight {
    id: String,
    point: bool,
    /// Angle in degrees of the direction towards a light far away, or the horizontal place of a
    /// light at a place.
    first: Channel,
    /// Vertical place of a light at a place.
    second: Channel,
    strength: Channel,
    /// End of the last step changing it.
    changed: f64,
}

impl SceneLight {
    fn of(light: &Light) -> Result<Self, LightError> {
        if !(light.strength.is_finite() && (0.0..=1.0).contains(&light.strength)) {
            return Err(LightError::Strength(light.strength));
        }
        let (point, first, second) = match light.source {
            Source::From([x, y]) if x.is_finite() && y.is_finite() && libm::hypot(x, y) > 1e-9 => {
                (false, libm::atan2(y, x).to_degrees(), 0.0)
            }
            Source::At([x, y]) if x.is_finite() && y.is_finite() => (true, x, y),
            _ => return Err(LightError::Nowhere(light.id.clone())),
        };
        let channel = |prop, value| Channel::constant(prop, Basis::Absolute, value);
        Ok(Self {
            id: light.id.clone(),
            point,
            first: channel(Prop::TranslateX, first),
            second: channel(Prop::TranslateY, second),
            strength: channel(Prop::Opacity, light.strength),
            changed: 0.0,
        })
    }

    /// Where it comes from and how strongly it shines at `time`.
    pub(super) fn at(&self, time: f64) -> LightState {
        let first = self.first.value_at(time);
        let source = if self.point {
            Source::At([first, self.second.value_at(time)])
        } else {
            let (sin, cos) = libm::sincos(first.to_radians());
            Source::From([cos, sin])
        };
        LightState {
            source,
            strength: self.strength.value_at(time),
        }
    }

    /// The light the scene states, as it shines at `time`.
    pub(super) fn stated(&self, time: f64) -> (String, LightState) {
        (self.id.clone(), self.at(time))
    }

    fn times(&self) -> impl Iterator<Item = f64> + '_ {
        [&self.first, &self.second, &self.strength]
            .into_iter()
            .flat_map(|channel| channel.keys.iter().map(|key| key.time))
    }
}

/// The lights `spec` states, checked.
pub(super) fn scene_lights(spec: &SceneSpec) -> Result<Vec<SceneLight>, BuildError> {
    let fail = |error| BuildError::Light {
        scene: spec.id.clone(),
        step: None,
        error,
    };
    let mut lights: Vec<SceneLight> = Vec::new();
    for light in spec.lights.iter().flatten() {
        if !valid_id(&light.id) || lights.iter().any(|other| other.id == light.id) {
            return Err(fail(LightError::InvalidId(light.id.clone())));
        }
        lights.push(SceneLight::of(light).map_err(fail)?);
    }
    Ok(lights)
}

/// The lights `states` holds, as a scene states them.
pub(super) fn stated(states: &BTreeMap<String, LightState>) -> Vec<Light> {
    states
        .iter()
        .map(|(id, state)| Light {
            id: id.clone(),
            source: state.source,
            strength: state.strength,
        })
        .collect()
}

/// A light some instance carries.
struct Lamp<'a> {
    name: String,
    instance: usize,
    part: Option<&'a str>,
    at: Point,
    /// How much of the state group it shines in shows through the scene, absent when it shines
    /// in every state.
    shown: Option<Channel>,
}

/// One light as it shines at one moment.
struct Lit<'a> {
    name: Cow<'a, str>,
    source: Source,
    strength: f64,
}

/// Where the outline a mark lies on comes from through the scene.
enum Body<'s> {
    /// The painted outline of its body.
    Drawn,
    /// The outline of the liquid a container's `liquid` part pours.
    Poured(&'s [Outline]),
    /// The outlines of its body's shapes as they bend.
    Bent(Vec<Bending<'s>>),
}

/// The outlines of one shape as it bends.
struct Bending<'s> {
    /// State group it is drawn in, absent when it shows in every state.
    state: Option<String>,
    /// Map from its own units to asset units.
    transform: Affine,
    outlines: &'s [Outline],
}

impl Body<'_> {
    /// The convex outline at `time` while the drawing shows `state`, `drawn` when the drawing's
    /// holds, `None` when the outline then encloses nothing.
    fn at<'h>(&self, drawn: &'h Hull, state: &str, time: f64) -> Option<Cow<'h, Hull>> {
        match self {
            Self::Drawn => Some(Cow::Borrowed(drawn)),
            Self::Poured(outlines) => {
                Hull::new(outline_at(outlines, time).unwrap_or_default()).map(Cow::Owned)
            }
            Self::Bent(shapes) => Hull::new(
                shapes
                    .iter()
                    .filter(|bending| bending.state.as_deref().is_none_or(|own| own == state))
                    .flat_map(|bending| {
                        outline_at(bending.outlines, time)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|corner| bending.transform.apply(corner))
                    })
                    .collect(),
            )
            .map(Cow::Owned),
        }
    }
}

/// How a mark is drawn through the scene for one light, or for the shade.
struct Drawn {
    /// Corners in asset units of each shape at each sample, absent where nothing shows.
    corners: Vec<Option<Vec<Vec<Point>>>>,
    opacity: Vec<f64>,
}

impl Drawn {
    fn new(samples: usize) -> Self {
        Self {
            corners: Vec::with_capacity(samples),
            opacity: Vec::with_capacity(samples),
        }
    }

    fn push(&mut self, corners: Option<Vec<Vec<Point>>>, opacity: f64) {
        let opacity = if corners.is_some() { opacity } else { 0.0 };
        self.corners.push(corners);
        self.opacity.push(opacity);
    }
}

impl<'a> Compositor<'a> {
    /// Fades or moves the lights a `light` step targets.
    pub(super) fn light_step(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        let fail = |error| BuildError::Light {
            scene: self.scene.clone(),
            step: Some(index),
            error,
        };
        let param = |name: &str| fail(LightError::Param(name.to_owned()));
        let strength = match step.params.get("strength") {
            None => None,
            Some(ParamValue::Number(value)) if value.is_finite() && (0.0..=1.0).contains(value) => {
                Some(*value)
            }
            Some(ParamValue::Number(value)) => return Err(fail(LightError::Strength(*value))),
            Some(_) => return Err(param("strength")),
        };
        let point = |name: &str| match step.params.get(name) {
            None => Ok(None),
            Some(ParamValue::Pair(pair)) if pair.iter().all(|value| value.is_finite()) => {
                Ok(Some(*pair))
            }
            Some(_) => Err(param(name)),
        };
        let (from, at) = (point("from")?, point("at")?);
        let easing = match step.params.get("easing") {
            None => Easing::SMOOTH,
            Some(ParamValue::Text(text)) => parse_easing(text).ok_or_else(|| param("easing"))?,
            Some(_) => return Err(param("easing")),
        };
        if step.targets.is_empty() {
            return Err(BuildError::TargetCount {
                scene: self.scene.clone(),
                animation: LIGHT.to_owned(),
                got: 0,
                expected: "at least 1".to_owned(),
            });
        }
        for name in &step.targets {
            let light = self
                .lights
                .iter_mut()
                .find(|light| &light.id == name)
                .ok_or_else(|| fail(LightError::UnknownLight(name.clone())))?;
            if step.start < light.changed - 1e-9 {
                return Err(fail(LightError::Overlap(name.clone())));
            }
            let change = |channel: &mut Channel, target: f64| {
                let current = channel.value_at(step.start);
                channel
                    .keys
                    .push(Key::new(step.start, current).eased(easing.clone()));
                channel.keys.push(Key::new(step.end, target));
            };
            match (from, at, light.point) {
                (Some(_), _, true) | (_, Some(_), false) => {
                    return Err(fail(LightError::KindChange(name.clone())));
                }
                (Some([x, y]), _, false) => {
                    if libm::hypot(x, y) <= 1e-9 {
                        return Err(fail(LightError::Nowhere(name.clone())));
                    }
                    let current = light.first.value_at(step.start);
                    let turn = (libm::atan2(y, x).to_degrees() - current + 180.0).rem_euclid(360.0)
                        - 180.0;
                    change(&mut light.first, current + turn);
                }
                (_, Some([x, y]), true) => {
                    change(&mut light.first, x);
                    change(&mut light.second, y);
                }
                _ => {}
            }
            if let Some(strength) = strength {
                change(&mut light.strength, strength);
            }
            light.changed = step.end;
        }
        Ok(())
    }

    /// The lights instances carry.
    fn lamps(&self) -> Vec<Lamp<'a>> {
        let mut lamps = Vec::new();
        for (index, placed) in self.instances.iter().enumerate() {
            if self.undrawn(index) {
                continue;
            }
            let info = placed.asset.info();
            let (initial, changes) = self.shown_states(index);
            for lamp in &info.lamps {
                lamps.push(Lamp {
                    name: format!("{}--{}", placed.key, lamp.name),
                    instance: index,
                    part: lamp.part.as_deref(),
                    at: lamp.at,
                    shown: lamp
                        .state
                        .as_deref()
                        .map(|state| state_channel(state, initial, &changes)),
                });
            }
        }
        lamps
    }

    /// Every light at `time`, the scene's first, but those instance `except` carries.
    fn lit<'l>(&self, lamps: &'l [Lamp<'a>], except: usize, time: f64) -> Vec<Lit<'l>>
    where
        'a: 'l,
    {
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        let stated = self.lights.iter().map(|light| {
            let state = light.at(time);
            Lit {
                name: Cow::Owned(light.id.clone()),
                source: state.source,
                strength: state.strength,
            }
        });
        let carried = lamps
            .iter()
            .filter(|lamp| lamp.instance != except)
            .map(|lamp| {
                let frame = self.part_frame(lamp.instance, lamp.part, time, &pose);
                let at = frame.affine.apply(lamp.at);
                Lit {
                    name: Cow::Borrowed(lamp.name.as_str()),
                    source: Source::At([at.x, at.y]),
                    strength: frame.opacity.clamp(0.0, 1.0)
                        * lamp
                            .shown
                            .as_ref()
                            .map_or(1.0, |shown| shown.value_at(time)),
                }
            });
        stated.chain(carried).collect()
    }

    /// Times a mark of instance `index` is drawn at, `extra` times added, from the start to the
    /// end of the scene.
    fn shine_times(&self, index: usize, extra: impl Iterator<Item = f64>) -> Vec<f64> {
        let mut chain = vec![index];
        let mut current = index;
        while let Some(mount) = &self.instances[current].mount {
            current = mount.parent;
            chain.push(current);
        }
        let steps = libm::fmaximum_num((self.duration * RATE).ceil(), 1.0);
        let mut times: Vec<f64> = (0..=u32::MAX)
            .map(f64::from)
            .take_while(|&sample| sample <= steps)
            .map(|sample| self.duration * sample / steps)
            .chain(
                self.channels
                    .iter()
                    .filter(|(slot, _)| {
                        matches!(slot, Slot::Root(owner) | Slot::Part(owner, _) if chain.contains(owner))
                    })
                    .flat_map(|(_, channel)| channel.keys.iter().map(|key| key.time)),
            )
            .chain(self.lights.iter().flat_map(SceneLight::times))
            .chain(
                self.states_through(index)
                    .flat_map(|(from, _)| [from - 1e-3, from]),
            )
            .chain(extra)
            .filter(|time| (0.0..=self.duration).contains(time))
            .collect();
        times.sort_by(f64::total_cmp);
        times.dedup_by(|later, earlier| *later - *earlier < 1e-6);
        times
    }

    /// Map from the units of the body mark `part` names of instance `index` to the scene at
    /// `time`, the liquid a container pours drawn in the units of what holds the `liquid` part.
    fn body_world(&self, index: usize, part: Option<&str>, poured: bool, time: f64) -> Affine {
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        let holder = if poured {
            self.instances[index]
                .asset
                .info()
                .part(LIQUID_PART)
                .and_then(|liquid| liquid.within.as_deref())
        } else {
            part
        };
        self.part_frame(index, holder, time, &pose).affine
    }

    /// The outline the marks on `part` of instance `index` lie on through the scene.
    fn body<'s>(
        &'s self,
        index: usize,
        part: Option<&str>,
        poured: Option<&'s [Outline]>,
    ) -> Body<'s> {
        if part == Some(LIQUID_PART)
            && let Some(outlines) = poured
        {
            return Body::Poured(outlines);
        }
        let Some(bends) = self.model.bends.get(&index) else {
            return Body::Drawn;
        };
        let shapes: Vec<_> = drawn_shapes(&self.instances[index].asset.render())
            .into_iter()
            .filter(|shape| shape.part.as_deref() == part)
            .filter_map(|shape| {
                bends
                    .iter()
                    .find(|bend| bend.order == shape.order)
                    .map(|bend| Bending {
                        state: shape.state,
                        transform: shape.transform,
                        outlines: bend.outlines.as_slice(),
                    })
            })
            .collect();
        if shapes.is_empty() {
            Body::Drawn
        } else {
            Body::Bent(shapes)
        }
    }

    /// How `mark` of instance `index` is drawn at each of `times` for each light, and for the
    /// shade, its body mapped to the scene by `world`, lights the instance carries left out.
    fn drawn(
        &self,
        mark: &Mark,
        times: &[f64],
        lamps: &[Lamp<'a>],
        index: usize,
        world: &dyn Fn(f64) -> Affine,
        body: &Body<'_>,
    ) -> Vec<(Option<String>, Drawn)> {
        let mut drawn: Vec<(Option<String>, Drawn)> = Vec::new();
        for (sample, &time) in times.iter().enumerate() {
            let lights = self.lit(lamps, index, time);
            let state = self.shown_state(index, time);
            let lying = mark.lying(state);
            let hull = lying.and_then(|lying| body.at(&lying.hull, state, time));
            let hull = hull.as_deref();
            let world = world(time);
            let centre = hull.map(|hull| world.apply(hull.centre()));
            let facing = |towards: Point, hull: &Hull| {
                let along = hull.facing(seen_from(&world, towards));
                lying
                    .into_iter()
                    .flat_map(|lying| lying.placed(hull, along))
                    .collect::<Vec<_>>()
            };
            match mark.kind {
                MarkKind::Shine => {
                    if sample == 0 {
                        drawn = lights
                            .iter()
                            .map(|light| (Some(light.name.to_string()), Drawn::new(times.len())))
                            .collect();
                    }
                    for ((_, light_drawn), light) in drawn.iter_mut().zip(&lights) {
                        let towards = centre.and_then(|centre| light.source.towards(centre));
                        let corners = hull
                            .zip(towards)
                            .map(|(hull, towards)| facing(towards, hull));
                        light_drawn.push(corners, light.strength);
                    }
                }
                MarkKind::Shade => {
                    if sample == 0 {
                        drawn = vec![(None, Drawn::new(times.len()))];
                    }
                    let sum = centre.map_or(Point::default(), |centre| {
                        lights.iter().fold(Point::default(), |sum, light| {
                            light.source.towards(centre).map_or(sum, |towards| {
                                Point::new(
                                    sum.x + towards.x * light.strength,
                                    sum.y + towards.y * light.strength,
                                )
                            })
                        })
                    });
                    let length = libm::hypot(sum.x, sum.y);
                    let corners = hull
                        .filter(|_| length > 1e-9)
                        .map(|hull| facing(Point::new(-sum.x, -sum.y), hull));
                    drawn[0].1.push(corners, libm::fminimum_num(length, 1.0));
                }
            }
        }
        drawn
    }

    /// Groups drawing `mark` for each light and for the shade, ids starting with `id`, corners
    /// mapped from asset units by `output`, their tracks added to `tracks`.
    fn copies(
        mark: &Mark,
        id: &str,
        times: &[f64],
        drawn: Vec<(Option<String>, Drawn)>,
        output: Affine,
        tracks: &mut BTreeMap<String, Track>,
    ) -> Vec<Element> {
        let mut copies = Vec::new();
        for (light, Drawn { corners, opacity }) in drawn {
            let (false, Some(mut last)) = (
                opacity.iter().all(|opacity| *opacity < 1e-3),
                corners.iter().flatten().next().map(Vec::as_slice),
            ) else {
                continue;
            };
            let filled: Vec<&[Vec<Point>]> = corners
                .iter()
                .map(|sample| {
                    if let Some(sample) = sample {
                        last = sample;
                    }
                    last
                })
                .collect();
            let group_id = match &light {
                Some(light) => format!("{id}--{light}"),
                None => id.to_owned(),
            };
            let mut group = Element::new("g").with("id", group_id.as_str());
            for (order, shape) in mark.shapes.iter().enumerate() {
                let outlines = thinned(
                    times.iter().zip(&filled).map(|(&time, corners)| Outline {
                        time,
                        corners: corners[order]
                            .iter()
                            .map(|&corner| output.apply(corner))
                            .collect(),
                    }),
                    OUTLINE_TOLERANCE,
                );
                let path_id = format!("{group_id}--{order}");
                let mut path = shape.paint.clone();
                let drawn = path.remove("opacity");
                path.set("id", path_id.as_str());
                path.set("d", path_data(&shape.contours, &outlines[0].corners));
                group.push(match drawn {
                    Some(opacity) => Element::new("g").with("opacity", opacity).child(path),
                    None => path,
                });
                let mut track = Track::new(Point::default());
                track.contours.clone_from(&shape.contours);
                track.outlines = outlines;
                tracks.insert(path_id, track);
            }
            let keys = thinned_by(
                times
                    .iter()
                    .zip(&opacity)
                    .map(|(&time, &opacity)| Key::new(time, opacity)),
                |from, to, between| {
                    between.iter().all(|key| {
                        let progress = (key.time - from.time) / (to.time - from.time);
                        (from.value + (to.value - from.value) * progress - key.value).abs() <= 0.01
                    })
                },
            );
            let mut track = Track::new(Point::default());
            if keys.iter().any(|key| (key.value - 1.0).abs() > 1e-3) {
                track
                    .channels
                    .push(Channel::new(Prop::Opacity, Basis::Relative, keys));
            }
            tracks.insert(group_id, track);
            copies.push(group);
        }
        copies
    }

    /// Fills the group of each mark of instance `index`, drawn as `key`, with its shine for each
    /// light and its shade, the liquid of its `liquid` part `poured` through the scene.
    pub(super) fn add_shines(
        &self,
        index: usize,
        key: &str,
        drawing: &mut Element,
        poured: Option<&Poured>,
        tracks: &mut BTreeMap<String, Track>,
    ) {
        let info = self.instances[index].asset.info();
        if info.marks.is_empty() || self.mass(index) {
            return;
        }
        let surface = poured.map(|poured| poured.surface.as_slice());
        let lamps = self.lamps();
        let times = self.shine_times(
            index,
            surface.into_iter().flatten().map(|outline| outline.time),
        );
        for mark in &info.marks {
            let body = self.body(index, mark.part.as_deref(), surface);
            let on_liquid = matches!(body, Body::Poured(_));
            let (holder, output) = if on_liquid {
                (super::part_id(key, LIQUID_PART), Some(Affine::default()))
            } else {
                (format!("{key}-{}", mark.id), mark.to_asset.inverse())
            };
            let (Some(group), Some(output)) = (drawing.find_mut(&holder), output) else {
                continue;
            };
            let world = |time| self.body_world(index, mark.part.as_deref(), on_liquid, time);
            let mark = if on_liquid {
                // The poured liquid has taken the place of the group the mark was drawn in.
                let around = width_within(&self.instances[index].asset.render(), &mark.id);
                Cow::Owned(mark.lifted(around))
            } else {
                Cow::Borrowed(mark)
            };
            let drawn = self.drawn(&mark, &times, &lamps, index, &world, &body);
            let id = format!("{key}--{}", mark.id);
            let copies = Self::copies(&mark, &id, &times, drawn, output, tracks);
            group.children.extend(copies.into_iter().map(Node::Element));
        }
    }

    /// The marks of mass `index`, drawn as `key`, drawn on each of its `grains` about `centre`,
    /// by grain order, their tracks added to `tracks`.
    ///
    /// # Errors
    /// [`BuildError::Paint`] when a mark paints a colour outside the theme.
    pub(super) fn grain_shines(
        &mut self,
        index: usize,
        key: &str,
        centre: Point,
        grains: &[(usize, f64, Vec<Channel>)],
        tracks: &mut BTreeMap<String, Track>,
    ) -> Result<BTreeMap<usize, Element>, BuildError> {
        let asset = self.instances[index].asset;
        let mut shines = BTreeMap::new();
        if asset.info().marks.is_empty() {
            return Ok(shines);
        }
        let grain_drawing = asset.render();
        let marks: Vec<Mark> = asset
            .info()
            .marks
            .iter()
            .map(|mark| mark.lifted(width_within(&grain_drawing, &mark.id)))
            .collect();
        let lamps = self.lamps();
        let times = self.shine_times(index, core::iter::empty());
        let slots = self.instances[index].spec.slots.clone();
        let scale = self.stroke_scale(index);
        for (order, size, channels) in grains {
            let drawn_at = Affine::translate(centre.x, centre.y)
                .then(&Affine::scale(*size, *size))
                .then(&Affine::translate(-centre.x, -centre.y));
            let mut track = Track::new(Point::default());
            track.channels.clone_from(channels);
            let grain = super::grains::grain_element_id(key, *order);
            let mut group = Element::new("g").with(
                "transform",
                format!("matrix({})", drawn_at.matrix().map(fmt_num).join(" ")),
            );
            for mark in &marks {
                let world = |time| {
                    let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
                    self.frame(index, time, &pose)
                        .affine
                        .then(&track.pose_at(time).affine(Point::default()))
                        .then(&drawn_at)
                };
                let drawn = self.drawn(mark, &times, &lamps, index, &world, &Body::Drawn);
                let id = format!("{grain}--{}", mark.id);
                for copy in Self::copies(mark, &id, &times, drawn, Affine::default(), tracks) {
                    group.push(copy);
                }
            }
            if group.children.is_empty() {
                continue;
            }
            self.finish_drawing(&mut group, key, &slots)?;
            divide_strokes(&mut group, scale);
            shines.insert(*order, group);
        }
        Ok(shines)
    }
}
