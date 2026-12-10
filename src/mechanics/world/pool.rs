//! A liquid held in a container of the world, which lifts and holds back the bodies lying in it,
//! rises by what of them lies under its surface, and swings as they push through it.

use crate::geom::{Affine, Point, clip_convex, moments};
use crate::liquid::{
    Bed, Carried, Instant, Liquid, Moment, Motion, Packing, Pull, Push, Sediment, Shape, Sloshing,
    Surface, Swing, Vessel, determinant,
};
use crate::mechanics::rig::carried;

use super::{Body, World, length, scaled, sub, turned};

/// Share of the pull of gravity by which a container speeding up shakes the liquid in it.
const SHAKEN: f64 = 0.25;

/// Where a liquid sits in the world.
#[derive(Debug, Clone)]
pub(crate) struct Holder {
    /// Container whose inside holds the bodies lying in the liquid, among the world's.
    pub(crate) container: usize,
    /// Body the vessel is drawn on.
    pub(crate) body: usize,
    /// Map from the vessel's units to the scene as the drawing is placed, before any motion.
    pub(crate) drawing: Affine,
    /// Point of the vessel, in its units, whose speeding up pulls on the liquid.
    pub(crate) pivot: Point,
    /// Instance of the mass of grains the liquid takes up, absent when it takes up none.
    pub(crate) mass: Option<usize>,
}

/// What a liquid is at the frame boundary last readied.
#[derive(Debug, Clone)]
struct Readied {
    pull: Pull,
    /// Map from the vessel's units to the scene.
    frame: Affine,
    /// Area the liquid takes in the vessel's units.
    amount: f64,
    /// Absent while the frame of the vessel flattens the plane.
    shape: Option<Shape>,
    /// The same liquid with its surface turned on to where the swing measures its inertia,
    /// absent likewise.
    ahead: Option<Shape>,
    surface: Option<Surface>,
    /// Where the solid the liquid carries lies under `surface`, absent when it carries none.
    bed: Option<Bed>,
    /// Corners of a polygon whose overlap with the vessel is the liquid, as offsets from the
    /// centre of mass of the body carrying it turned back by that body's turn.
    region: Vec<Point>,
    /// Push per square scene unit lying under the surface, turned back likewise.
    lift: Point,
    /// Whether the container speeds up, other than by whirling, by more than [`SHAKEN`] of the
    /// pull of gravity.
    shaken: bool,
}

/// A liquid in a container of the world.
#[derive(Debug, Clone)]
pub(crate) struct Pool {
    liquid: Liquid,
    vessel: Vessel,
    holder: Holder,
    /// Area the liquid takes in the vessel's units at each frame boundary, and the pull in the
    /// scene the turning of what carries the vessel out of the drawing adds there.
    boundaries: Vec<(f64, Point)>,
    /// Area the vessel holds when full.
    full: f64,
    /// Where the solid the liquid carries lies at the first frame boundary, absent when it
    /// carries none or, until that boundary is readied, when it starts afloat in all of it.
    sediment: Option<Sediment>,
    /// The solid the liquid carries, from the first frame boundary readied on.
    packing: Option<Packing>,
    motion: Motion,
    readied: Option<Readied>,
    /// Where the pivot lay at the two frame boundaries before the one last readied, the older
    /// first, while the carrying body moves free of keys.
    trail: Option<[Point; 2]>,
    /// Impulses the bodies put on the liquid over this frame, each with the point it acts at and
    /// the width across the surface of what it acts on.
    impulses: Vec<(Point, Point, f64)>,
}

impl Pool {
    /// `liquid` taking the area of `vessel` the first of `boundaries` gives at each frame
    /// boundary where `holder` says, pulled by the second besides gravity and the motion of the
    /// vessel, `full` when full, moving as `swing` says and its solid lying as `sediment` says at
    /// the first, else at rest and with its solid afloat in all of it.
    pub(crate) fn new(
        liquid: Liquid,
        vessel: Vessel,
        holder: Holder,
        boundaries: Vec<(f64, Point)>,
        full: f64,
        (swing, sediment): (Option<&Swing>, Option<&Sediment>),
    ) -> Self {
        Self {
            motion: Motion::new(&liquid, swing),
            liquid,
            vessel,
            holder,
            boundaries,
            full,
            sediment: sediment.cloned(),
            packing: None,
            readied: None,
            trail: None,
            impulses: Vec::new(),
        }
    }

    /// Works out the liquid at boundary `frame` from where `bodies` lie.
    pub(crate) fn ready(&mut self, bodies: &[Body], frame: usize) {
        let carrier = &bodies[self.holder.body];
        let map = |placing| carried(carrier.drawn, placing, self.holder.drawing);
        let at = |placing| map(placing).apply(self.holder.pivot);
        let squared = World::FRAME * World::FRAME;
        let bent = |before: Point, now: Point, after: Point| {
            Point::new(
                (after.x - 2.0 * now.x + before.x) / squared,
                (after.y - 2.0 * now.y + before.y) / squared,
            )
        };
        let (acceleration, turn) = if let Some(keyed) = &carrier.keyed {
            debug_assert!(keyed.len() >= 2, "a placing per frame boundary");
            let keyed_at = |index: usize| keyed[index.min(keyed.len() - 1)];
            let (first, last) = (frame.saturating_sub(1), (frame + 1).min(keyed.len() - 1));
            let (before, now, after) = (keyed_at(first), keyed_at(frame), keyed_at(last));
            let span = World::FRAME * f64::from(u32::try_from(last - first).unwrap_or(u32::MAX));
            (
                bent(at(before), at(now), at(after)),
                (after.angle - before.angle) / span,
            )
        } else {
            let now = at(carrier.placing);
            let [older, old] = self.trail.unwrap_or_else(|| {
                let speed = carrier.velocity_at(sub(now, carrier.placing.position));
                [
                    sub(now, scaled(speed, 2.0 * World::FRAME)),
                    sub(now, scaled(speed, World::FRAME)),
                ]
            });
            self.trail = Some([old, now]);
            (bent(older, old, now), carrier.spin)
        };
        let whirled = self.boundaries[frame.min(self.boundaries.len() - 1)].1;
        let speeding = sub(acceleration, whirled);
        let pull = Pull::new(self.liquid.gravity, speeding, turn);
        let frame_map = map(carrier.placing);
        let amount = self.boundaries[frame.min(self.boundaries.len() - 1)].0;
        self.pack(amount, &frame_map, &pull);
        let (over, liquid) = self
            .packing
            .as_ref()
            .map_or((&self.vessel, amount), |packing| {
                packing.over(&self.vessel, amount)
            });
        let displaced: Vec<Vec<Point>> = frame_map.inverse().map_or_else(Vec::new, |inverse| {
            bodies
                .iter()
                .filter(|body| body.contained == Some(self.holder.container))
                .flat_map(Body::placed_hulls)
                .map(|hull| {
                    let local: Vec<Point> =
                        hull.into_iter().map(|point| inverse.apply(point)).collect();
                    over.within(&local)
                })
                .filter(|piece| piece.len() >= 3)
                .collect()
        });
        let tension = self.liquid.tension();
        let solve = |angle| Shape::new(over, &frame_map, angle, liquid, &displaced, tension);
        let (shape, ahead) = (solve(self.motion.angle()), solve(self.motion.ahead()));
        let surface = shape.as_ref().map(|shape| {
            self.motion
                .surface(shape, &self.liquid, &pull, &self.vessel)
        });
        let bed = self
            .packing
            .as_ref()
            .zip(surface.as_ref())
            .map(|(packing, surface)| packing.bed(&self.vessel, surface, &displaced));
        let placing = carrier.placing;
        let local = |point: Point| turned(sub(point, placing.position), -placing.angle);
        let region = surface
            .as_ref()
            .map(|surface| {
                surface
                    .outline(&self.vessel)
                    .into_iter()
                    .map(|corner| local(frame_map.apply(corner)))
                    .collect()
            })
            .unwrap_or_default();
        let (sin, cos) = self.motion.angle().sin_cos();
        let inward = Point::new(cos, sin);
        let lift = turned(
            scaled(inward, -self.liquid.density * pull.along(inward)),
            -placing.angle,
        );
        self.readied = Some(Readied {
            pull,
            frame: frame_map,
            amount,
            shape,
            ahead,
            surface,
            bed,
            region,
            lift,
            shaken: length(speeding) > SHAKEN * self.liquid.gravity,
        });
    }

    /// Has the solid the liquid carries hold `amount`, starting it at the first boundary readied
    /// as `frame` maps the vessel's units to the scene there and `pull` pulls on the liquid.
    fn pack(&mut self, amount: f64, frame: &Affine, pull: &Pull) {
        if self.packing.is_none()
            && let Some(carried) = &self.liquid.carries
        {
            let packing = Packing::new(
                carried,
                &self.vessel,
                self.full,
                self.sediment.as_ref(),
                amount,
                (frame, pull),
            );
            self.sediment = Some(self.sediment.take().unwrap_or_else(|| packing.sediment()));
            self.packing = Some(packing);
        }
        if let Some(packing) = &mut self.packing {
            packing.hold(&self.vessel, amount);
        }
    }

    /// The surface at the frame boundary last readied, in the vessel's units, with where the
    /// solid the liquid carries lies under it.
    pub(crate) fn instant(&self) -> Option<Instant> {
        let readied = self.readied.as_ref()?;
        Some((readied.surface.clone()?, readied.bed.clone()))
    }

    /// How the liquid moves at the frame boundary last readied and what it holds.
    pub(crate) fn state(&self) -> Moment {
        Moment {
            swing: self.swing(),
            sediment: self.packing.as_ref().map(Packing::sediment),
            carries: self.carried(),
            extract: self.liquid.extract.clone(),
        }
    }

    /// How the liquid moves at the frame boundary last readied, absent when it lies still.
    fn swing(&self) -> Option<Swing> {
        self.readied
            .as_ref()
            .and_then(|readied| self.motion.swing(&readied.pull, readied.shape.as_ref()))
    }

    /// The solid the liquid carries now, absent when it carries none.
    fn carried(&self) -> Option<Carried> {
        let carried = self.liquid.carries.as_ref()?;
        Some(Carried {
            share: self.packing.as_ref().map_or(carried.share, Packing::share),
            ..carried.clone()
        })
    }

    /// The liquid at each of `instants` of what [`Self::instant`] gave, its extract taking the
    /// share of `tints` there, moving after the last as at the frame boundary last readied.
    pub(crate) fn sloshing(&self, instants: Vec<Option<Instant>>, tints: Vec<f64>) -> Sloshing {
        let Moment {
            swing,
            sediment,
            carries,
            extract,
        } = self.state();
        Sloshing {
            tints: if extract.is_some() { tints } else { Vec::new() },
            ..Sloshing::new(
                instants,
                swing,
                (carries, extract),
                self.sediment.clone().zip(sediment).unzip(),
            )
        }
    }

    /// Container holding the liquid among the world's, with the instance of the mass of grains
    /// it takes up and the seconds a grain of it is stirred before it goes in, absent when it
    /// takes up none.
    pub(crate) fn uptake(&self) -> Option<(usize, usize, f64)> {
        Some((
            self.holder.container,
            self.holder.mass?,
            self.liquid.takes_up.as_ref()?.seconds,
        ))
    }

    /// Whether the liquid is stirred at the frame boundary last readied, swinging as bodies
    /// pushing through it or its container moving stir it, or shaken.
    pub(crate) fn stirred(&self) -> bool {
        self.readied.as_ref().is_some_and(|readied| readied.shaken) || self.swing().is_some()
    }

    /// Unit vector in the scene from the straight surface of the liquid into it.
    pub(crate) fn down(&self) -> Point {
        let (sin, cos) = self.motion.angle().sin_cos();
        Point::new(cos, sin)
    }

    /// Corners in the scene of a polygon whose overlap with the inside is the liquid at the frame
    /// boundary last readied, as `bodies` lie.
    pub(crate) fn covering(&self, bodies: &[Body]) -> Vec<Point> {
        let placing = bodies[self.holder.body].placing;
        self.readied
            .as_ref()
            .map(|readied| {
                readied
                    .region
                    .iter()
                    .map(|corner| placing.apply(*corner))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Stirs `area` in the scene of a solid into the liquid as the frame boundary last readied
    /// leaves it, deepening its extract, unless the solid or the extract would then take all of
    /// the liquid over the pellet, giving whether the solid went in.
    pub(crate) fn take_in(&mut self, area: f64) -> bool {
        let readied = self
            .readied
            .as_ref()
            .expect("a liquid takes up grains at a boundary readied");
        self.packing
            .as_mut()
            .expect("a liquid that takes up grains carries a solid")
            .take_in(
                readied.amount,
                area / determinant(&readied.frame),
                self.liquid.extract.as_mut(),
            )
    }

    /// Lifts and holds back each body lying in the liquid over a substep of `step` seconds, by
    /// what of it lies under the surface, and pushes the body carrying the liquid back.
    pub(crate) fn press(&mut self, bodies: &mut [Body], step: f64) {
        let readied = self
            .readied
            .as_ref()
            .expect("the world readies its pools before it steps");
        let carrier = self.holder.body;
        let placing = bodies[carrier].placing;
        let region: Vec<Point> = readied
            .region
            .iter()
            .map(|corner| placing.apply(*corner))
            .collect();
        let lift = turned(readied.lift, placing.angle);
        let drag = self.liquid.drag;
        for index in 0..bodies.len() {
            if index == carrier
                || bodies[index].keyed.is_some()
                || bodies[index].contained != Some(self.holder.container)
            {
                continue;
            }
            for hull in bodies[index].placed_hulls() {
                let under = clip_convex(&region, &hull);
                let Some((area, centre, spread)) = moments(&under) else {
                    continue;
                };
                let offset = sub(centre, bodies[index].placing.position);
                let held = sub(centre, bodies[carrier].placing.position);
                let lifted = scaled(lift, area * step);
                bodies[index].kick(offset, lifted);
                bodies[carrier].kick(held, scaled(lifted, -1.0));
                let relative = sub(
                    bodies[index].velocity_at(offset),
                    bodies[carrier].velocity_at(held),
                );
                let speed = length(relative);
                let direction = scaled(relative, 1.0 / speed.max(f64::MIN_POSITIVE));
                let weight = bodies[index].weight(offset, direction)
                    + bodies[carrier].weight(held, direction);
                debug_assert!(weight > 0.0, "a body lying in a liquid moves free");
                let impulse = speed * -(-drag * area * weight * step).exp_m1() / weight;
                let slowed = scaled(direction, impulse);
                bodies[index].kick(offset, scaled(slowed, -1.0));
                bodies[carrier].kick(held, slowed);
                let width = readied
                    .shape
                    .as_ref()
                    .map_or(0.0, |shape| shape.breadth(under.iter().copied()));
                self.impulses.push((centre, slowed, width));
                let turning = bodies[index].spin - bodies[carrier].spin;
                let inverse = bodies[index].inverse_inertia() + bodies[carrier].inverse_inertia();
                debug_assert!(inverse > 0.0, "a body lying in a liquid turns free");
                let held_back = turning * -(-drag * spread * inverse * step).exp_m1() / inverse;
                bodies[index].spin -= held_back * bodies[index].inverse_inertia();
                bodies[carrier].spin += held_back * bodies[carrier].inverse_inertia();
            }
        }
    }

    /// Moves the swing on over a frame of `length` seconds under the pushes of the bodies.
    pub(crate) fn advance(&mut self, length: f64) {
        let readied = self
            .readied
            .as_ref()
            .expect("the world readies its pools before it steps");
        let pushes: Vec<Push> = self
            .impulses
            .drain(..)
            .map(|(at, impulse, width)| Push {
                at,
                force: scaled(impulse, 1.0 / length),
                width,
                plunge: 0.0,
                lasting: true,
            })
            .collect();
        self.motion.advance(
            &self.liquid,
            &readied.pull,
            (readied.shape.as_ref(), readied.ahead.as_ref()),
            &pushes,
            length,
        );
        if let (Some(packing), Some(shape)) = (&mut self.packing, readied.shape.as_ref()) {
            packing.sink(&self.vessel, (&readied.frame, &readied.pull), shape, length);
        }
    }
}
