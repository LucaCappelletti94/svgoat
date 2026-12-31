//! Bodies of a drawing moved by gravity, wind, contacts and the joints holding them.
//!
//! Each part with a spine bends along it as a chain of segments joined by rotational springs, each
//! hinged part swings on its pivot, and every other part is welded to the body it is drawn in. A
//! body weighs its drawn area times its density, a spine is as stiff as its drawn width cubed
//! times the modulus, and each joint is set so the drawing is the balance of its bodies under
//! their weights. A joint bent past its yield limit takes a new set and keeps it, stiffening by
//! the hardening of its material as the set grows. A body that states a [`Fracture`] breaks
//! into pieces under a blow whose energy pays for the cracks between them, and a piece too small
//! to halve turns into the grains of the mass its fracture names under a blow that pays for the
//! cracks between those grains.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cast::Placeholder;
use crate::diagnostic::MechanicsError;

pub(crate) mod fracture;
pub(crate) mod rig;
pub(crate) mod solid;
pub(crate) mod world;

/// How the bodies of an instance answer gravity, wind, contacts and the motion the scene keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mechanics {
    /// Downward pull in scene units per second squared.
    pub gravity: f64,
    /// Fraction of the damping that would stop the swing of a hinge, or the lowest swing of a
    /// spine, without overshoot.
    pub damping: f64,
    /// Mass per square scene unit of what is drawn, that of its `material` when absent, and 1 when
    /// that states none either.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    /// Fill of the cast whose material gives the density it does not state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<Placeholder>,
    /// Stiffness of the material of a spine, its bending stiffness being this times its drawn
    /// width cubed over 12.
    pub modulus: f64,
    /// Strain at the outer edge of a spine past which its joints take a new set.
    pub yield_strain: f64,
    /// Stiffness of a spine bent past its yield strain as a fraction of its stiffness before, from
    /// 0, where it bends on under the load it yielded at, up to but not including 1.
    pub hardening: f64,
    /// Ratio of the friction to the push between two bodies in contact.
    pub friction: f64,
    /// Share of the speed at which two bodies meet that they part at, from 0, where they stay
    /// together, to 1, where they part as fast as they met. Two bodies keep the larger share of
    /// the two.
    pub restitution: f64,
    /// Spring holding the instance to the pose the scene keys for it, rigid when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
    /// How the drawing outside its parts breaks under a blow, never when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fracture: Option<Fracture>,
    /// What differs for a part, by part name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, PartMechanics>,
}

impl Default for Mechanics {
    fn default() -> Self {
        Self {
            gravity: 4000.0,
            damping: 0.06,
            density: None,
            material: None,
            modulus: 2.0e10,
            yield_strain: 0.04,
            hardening: 0.1,
            friction: 0.6,
            restitution: 0.0,
            hold: None,
            fracture: None,
            parts: BTreeMap::new(),
        }
    }
}

impl Mechanics {
    /// Sets the downward pull in scene units per second squared.
    #[must_use]
    pub fn gravity(mut self, gravity: f64) -> Self {
        self.gravity = gravity;
        self
    }

    /// Sets the fraction of critical damping of the swing of every hinge and spine.
    #[must_use]
    pub fn damping(mut self, damping: f64) -> Self {
        self.damping = damping;
        self
    }

    /// Sets the mass per square scene unit of what is drawn.
    #[must_use]
    pub fn density(mut self, density: f64) -> Self {
        self.density = Some(density);
        self
    }

    /// Reads the density it does not state from the material of what fills `placeholder`.
    #[must_use]
    pub fn material(mut self, placeholder: impl Into<Placeholder>) -> Self {
        self.material = Some(placeholder.into());
        self
    }

    /// Sets the stiffness of the material of every spine.
    #[must_use]
    pub fn modulus(mut self, modulus: f64) -> Self {
        self.modulus = modulus;
        self
    }

    /// Sets the strain past which a spine's joints take a new set.
    #[must_use]
    pub fn yield_strain(mut self, strain: f64) -> Self {
        self.yield_strain = strain;
        self
    }

    /// Sets the stiffness of every spine bent past its yield strain as a fraction of its stiffness
    /// before.
    #[must_use]
    pub fn hardening(mut self, hardening: f64) -> Self {
        self.hardening = hardening;
        self
    }

    /// Sets the ratio of friction to push between bodies in contact.
    #[must_use]
    pub fn friction(mut self, friction: f64) -> Self {
        self.friction = friction;
        self
    }

    /// Sets the share of the speed at which bodies meet that they part at.
    #[must_use]
    pub fn restitution(mut self, restitution: f64) -> Self {
        self.restitution = restitution;
        self
    }

    /// Holds the instance to its keyed pose by a spring.
    #[must_use]
    pub fn hold(mut self, hold: Hold) -> Self {
        self.hold = Some(hold);
        self
    }

    /// Lets the drawing outside its parts break under a blow.
    #[must_use]
    pub fn fracture(mut self, fracture: Fracture) -> Self {
        self.fracture = Some(fracture);
        self
    }

    /// Sets the mass per square scene unit of what `part` draws outside its own parts.
    #[must_use]
    pub fn part_density(mut self, part: impl Into<String>, density: f64) -> Self {
        self.parts.entry(part.into()).or_default().density = Some(density);
        self
    }

    /// Sets the stiffness of the material of the spine of `part`.
    #[must_use]
    pub fn part_modulus(mut self, part: impl Into<String>, modulus: f64) -> Self {
        self.parts.entry(part.into()).or_default().modulus = Some(modulus);
        self
    }

    /// Sets the strain past which the joints of the spine of `part` take a new set.
    #[must_use]
    pub fn part_yield_strain(mut self, part: impl Into<String>, strain: f64) -> Self {
        self.parts.entry(part.into()).or_default().yield_strain = Some(strain);
        self
    }

    /// Sets the stiffness of the spine of `part` bent past its yield strain as a fraction of its
    /// stiffness before.
    #[must_use]
    pub fn part_hardening(mut self, part: impl Into<String>, hardening: f64) -> Self {
        self.parts.entry(part.into()).or_default().hardening = Some(hardening);
        self
    }

    /// Lets `part`, which draws no spine, swing on its pivot.
    #[must_use]
    pub fn hinge(mut self, part: impl Into<String>, hinge: Hinge) -> Self {
        self.parts.entry(part.into()).or_default().hinge = Some(hinge);
        self
    }

    /// Lets `part`, which draws no spine and swings on no hinge, break off under a blow.
    #[must_use]
    pub fn part_fracture(mut self, part: impl Into<String>, fracture: Fracture) -> Self {
        self.parts.entry(part.into()).or_default().fracture = Some(fracture);
        self
    }

    /// Mass per square scene unit of what `part` draws outside its own parts.
    pub(crate) fn density_of(&self, part: Option<&str>) -> f64 {
        self.part(part)
            .and_then(|own| own.density)
            .or(self.density)
            .unwrap_or(1.0)
    }

    /// Stiffness of the material of the spine of `part`.
    pub(crate) fn modulus_of(&self, part: Option<&str>) -> f64 {
        self.part(part)
            .and_then(|own| own.modulus)
            .unwrap_or(self.modulus)
    }

    /// Yield strain of the spine of `part`.
    pub(crate) fn yield_strain_of(&self, part: Option<&str>) -> f64 {
        self.part(part)
            .and_then(|own| own.yield_strain)
            .unwrap_or(self.yield_strain)
    }

    /// Hardening of the spine of `part`.
    pub(crate) fn hardening_of(&self, part: Option<&str>) -> f64 {
        self.part(part)
            .and_then(|own| own.hardening)
            .unwrap_or(self.hardening)
    }

    /// Hinge of `part`, absent when it is welded or bends.
    pub(crate) fn hinge_of(&self, part: &str) -> Option<Hinge> {
        self.parts.get(part).and_then(|own| own.hinge)
    }

    /// How `part` breaks, or the drawing outside parts when `part` is absent.
    pub(crate) fn fracture_of(&self, part: Option<&str>) -> Option<&Fracture> {
        match part {
            Some(name) => self.parts.get(name).and_then(|own| own.fracture.as_ref()),
            None => self.fracture.as_ref(),
        }
    }

    fn part(&self, part: Option<&str>) -> Option<&PartMechanics> {
        part.and_then(|name| self.parts.get(name))
    }
}

/// What differs for one part from the instance's [`Mechanics`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PartMechanics {
    /// Mass per square scene unit of what the part draws outside its own parts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    /// Stiffness of the material of its spine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modulus: Option<f64>,
    /// Strain past which the joints of its spine take a new set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yield_strain: Option<f64>,
    /// Stiffness of its spine bent past its yield strain as a fraction of its stiffness before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hardening: Option<f64>,
    /// Joint on its pivot, when it draws no spine and should swing rather than stay welded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hinge: Option<Hinge>,
    /// How it breaks off and apart under a blow, never when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fracture: Option<Fracture>,
}

/// How a body breaks under a blow, into pieces whose cracks the energy of the blow pays for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fracture {
    /// Energy one scene unit of crack takes, the blow's energy being half the reduced mass of the
    /// two bodies times the square of the speed at which they close, that of its `material` when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toughness: Option<f64>,
    /// Side in scene units of the square whose area is the least a piece paints, a body breaking
    /// only into pieces at least that large and a piece too small to halve so breaking no more,
    /// that of its `material` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smallest: Option<f64>,
    /// Fill of the cast whose material gives what it does not state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Placeholder>,
    /// Id of the mass of [`Grains`](crate::Grains) a piece too small to halve turns into, under a
    /// blow that pays for the cracks between as many of its grains as cover what the fills of the
    /// piece paint, staying a piece when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grains: Option<String>,
}

impl Fracture {
    /// A body taking `toughness` per scene unit of crack, its pieces painting at least `smallest`
    /// squared.
    #[must_use]
    pub fn new(toughness: f64, smallest: f64) -> Self {
        Self {
            toughness: Some(toughness),
            smallest: Some(smallest),
            material: None,
            grains: None,
        }
    }

    /// A body breaking as the material of what fills `placeholder` does.
    #[must_use]
    pub fn of(placeholder: impl Into<Placeholder>) -> Self {
        Self {
            toughness: None,
            smallest: None,
            material: Some(placeholder.into()),
            grains: None,
        }
    }

    /// Sets the energy one scene unit of crack takes, whatever its material states.
    #[must_use]
    pub fn toughness(mut self, toughness: f64) -> Self {
        self.toughness = Some(toughness);
        self
    }

    /// Sets the side of the square whose area is the least a piece paints, whatever its material
    /// states.
    #[must_use]
    pub fn smallest(mut self, smallest: f64) -> Self {
        self.smallest = Some(smallest);
        self
    }

    /// Its toughness and least side once its material is read.
    pub(crate) fn settled(&self) -> Result<(f64, f64), MechanicsError> {
        let toughness = self
            .toughness
            .ok_or(MechanicsError::Unstated("fracture.toughness"))?;
        let smallest = self
            .smallest
            .ok_or(MechanicsError::Unstated("fracture.smallest"))?;
        Ok((toughness, smallest))
    }

    /// Turns each piece too small to halve into grains of the mass `mass`.
    #[must_use]
    pub fn grinds_into(mut self, mass: impl Into<String>) -> Self {
        self.grains = Some(mass.into());
        self
    }
}

/// A joint on a part's pivot letting it swing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hinge {
    /// Swings per second of what the part carries about the pivot, its parent held still.
    pub ring: f64,
    /// Degrees past its set at which the joint takes a new set, never when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yield_angle: Option<f64>,
}

impl Hinge {
    /// A hinge swinging `ring` times a second that never takes a new set.
    #[must_use]
    pub fn new(ring: f64) -> Self {
        Self {
            ring,
            yield_angle: None,
        }
    }

    /// Lets the hinge take a new set past `degrees` from its set.
    #[must_use]
    pub fn yielding(mut self, degrees: f64) -> Self {
        self.yield_angle = Some(degrees);
        self
    }
}

/// A spring holding an instance to the pose the scene keys for it, such as a hand or a stand.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    /// Swings per second of the whole instance about its keyed pose.
    pub ring: f64,
    /// Fraction of the damping that would stop that swing without overshoot.
    pub damping: f64,
}

impl Hold {
    /// A hold swinging `ring` times a second, damped by `damping` of critical.
    #[must_use]
    pub fn new(ring: f64, damping: f64) -> Self {
        Self { ring, damping }
    }
}

/// How the bodies of an instance move at one instant, as the scene it continues leaves them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bodies {
    /// Each joint by name, `PART` for the joint of a part and `PART:N` or `:N` for the joints
    /// along a spine.
    pub joints: BTreeMap<String, JointState>,
    /// Velocity in scene units per second of the body the instance hangs from, when it is free
    /// or held.
    pub velocity: [f64; 2],
    /// Turning rate in degrees per second of that body.
    pub spin: f64,
    /// Scene units by which the pin of a held instance sits from where its keys hold it.
    pub offset: [f64; 2],
    /// Degrees by which a held instance is turned from its keys.
    pub turn: f64,
    /// Whether that body has left the keys, so it starts the scene free of them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
}

impl Bodies {
    /// Whether `other` sits within half a degree of every angle and set and moves within half a
    /// degree per second of every speed, its root within `tolerance` scene units and scene units
    /// per second and within half a degree, a joint one of them leaves out resting in the drawing
    /// at the set the other gives it.
    #[must_use]
    pub fn close(&self, other: &Self, tolerance: f64) -> bool {
        let near = |first: f64, second: f64, within: f64| (first - second).abs() <= within;
        let resting = |set: f64| JointState {
            set,
            ..JointState::default()
        };
        let matched = self.joints.keys().chain(other.joints.keys()).all(|name| {
            let (own, others) = (self.joints.get(name), other.joints.get(name));
            let set = own.or(others).map_or(0.0, |joint| joint.set);
            let joint = own.copied().unwrap_or_else(|| resting(set));
            let other_joint = others.copied().unwrap_or_else(|| resting(set));
            near(joint.angle, other_joint.angle, 0.5)
                && near(joint.speed, other_joint.speed, 0.5)
                && near(joint.set, other_joint.set, 0.5)
        });
        matched
            && self.free == other.free
            && near(self.velocity[0], other.velocity[0], tolerance)
            && near(self.velocity[1], other.velocity[1], tolerance)
            && near(self.spin, other.spin, 0.5)
            && near(self.offset[0], other.offset[0], tolerance)
            && near(self.offset[1], other.offset[1], tolerance)
            && near(self.turn, other.turn, 0.5)
    }
}

/// One joint at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JointState {
    /// Degrees the joint is turned from the drawing.
    pub angle: f64,
    /// Degrees per second it turns.
    pub speed: f64,
    /// Degrees it would rest at, unloaded, from the drawing.
    pub set: f64,
}
