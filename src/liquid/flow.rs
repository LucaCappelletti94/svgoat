//! Liquid leaving a vessel through its opening, falling, and landing in the opening of another.

use super::{
    Bed, Carried, Instant, Mix, Mixed, Moment, Motion, Opening, Packing, Pull, Push, Repaint, STEP,
    Sediment, Shape, Sloshed, Sloshing, Surface, Uptake, Vessel, area, between, clip, dot,
    encloses, minus, plus, scaled, tinting, unit,
};
use core::f64::consts::TAU;

use crate::geom::{Affine, Point, Rect, convex_hull, moments};

const DISCHARGE: f64 = 0.6;

/// Area a second, in the units of the scene, that leaves over the lower end of an opening at least
/// `head` across lying `head` under the surface of a liquid pulled by `gravity`.
pub(crate) fn spilling_rate(gravity: f64, head: f64) -> f64 {
    DISCHARGE * 2.0 / 3.0 * (2.0 * gravity).sqrt() * libm::pow(libm::fmaximum_num(head, 0.0), 1.5)
}

const OPENING_SAMPLES: u32 = 16;

const STREAM_POINTS: u32 = 24;

/// How many times the way a parcel moves in a step it may lie from the one that left right before
/// it for the stream to run between them.
const JUMP: f64 = 4.0;

/// Share of an opening that has to lie under the surface for liquid to flow through it, the
/// liquid over less of it being held at the lip.
const HELD: f64 = 1.0 / 32.0;

/// Share of the momentum of liquid landing in a liquid that moves its surface, the rest spent in
/// splashing and churning under it.
const STIRRING: f64 = 0.25;

/// Share by which the push of liquid landing in a liquid strays from its mean as the jet churns
/// under the surface.
const CHURN: f64 = 0.5;

/// Smooth wobble between -1 and 1 at `time`, of tones apart enough never to repeat in a scene.
fn churning(time: f64) -> f64 {
    (libm::sin(TAU * 2.3 * time)
        + libm::sin(TAU * 3.7 * time + 1.0)
        + libm::sin(TAU * 5.9 * time + 2.0))
        / 3.0
}

/// A shape solved, with what it was solved for.
#[derive(Clone)]
struct Solved {
    angle: f64,
    amount: f64,
    frame: Affine,
    /// Area and top of the pellet of what the liquid carries.
    packed: Option<(f64, f64)>,
    /// Where the tools dipped in the liquid lay in the vessel's units.
    displaced: Vec<Vec<Point>>,
    shape: Option<Shape>,
}

/// One vessel's liquid while the simulation runs.
#[derive(Clone)]
struct Held {
    motion: Motion,
    /// Area the liquid holds beyond what its keyed amount gives, in the vessel's units. Liquid
    /// coming in and what a tool could not let out raise it, and liquid leaving and what a tool
    /// could not draw up lower it.
    flowed: f64,
    /// Whether liquid came in or left or a tool's amount asked to move any, the liquid then
    /// being drawn from what it holds.
    moved: bool,
    /// The last shape solved at the angle of the surface.
    solved: Option<Solved>,
    /// The last shape solved with the surface turned on to where the swing measures its inertia.
    ahead: Option<Solved>,
    /// Pushes on the liquid the next step moves it under.
    pushes: Vec<Push>,
    /// Each tool dipped in the liquid at the instant last noted, with where its inside overlaps
    /// the vessel's inside in the vessel's units.
    dipped: Vec<(usize, Vec<Point>)>,
    /// Where the bodies lying in the liquid's vessel overlap the inside over the pellet, in the
    /// vessel's units, each with the body it is of, as last noted.
    sunk: Vec<(usize, Vec<Point>)>,
    /// The grains lying in the liquid's vessel, each with its centre and radius in the scene, as
    /// last noted.
    grains: Vec<(usize, Point, f64)>,
    /// What the liquid carries as it sinks, absent when it carries nothing.
    packing: Option<Packing>,
    /// Share of the liquid over the pellet each extract of the flow takes.
    tinted: Mix,
    tints: Vec<Mix>,
    /// Area of the liquid in each paint of the flow, in the vessel's units.
    paints: Vec<f64>,
    /// Share of each paint of the flow in the liquid, kept from when it last held any.
    mix: Mix,
    /// Index among the paints of the flow of the paint the vessel gives its liquid now.
    paint: usize,
    /// Each change of that paint, in order.
    turnings: Vec<Turning>,
    /// Time up to which the liquid has turned as `turnings` tell.
    turned: f64,
    /// Opacity the vessel draws its liquid with now.
    opacity: f64,
    opacities: Vec<f64>,
    mixes: Vec<Mix>,
    /// Where what the liquid carries lies when it starts, absent when it carries nothing then.
    initial: Option<Sediment>,
    instants: Vec<Option<Instant>>,
    amounts: Vec<f64>,
    streams: Vec<Option<Vec<(Point, f64)>>>,
    spilled: Option<(f64, f64)>,
    /// When a tool first and last moved less than its amount asks.
    short: Option<(f64, f64)>,
}

impl Held {
    /// The liquid of `sloshed` as it starts at `first`, with room for `instants` instants, in
    /// the shares of `paints` it starts with and the shares of the extracts in `tinted` it holds.
    fn new(
        sloshed: &Sloshed<'_>,
        first: f64,
        instants: usize,
        (paints, tinted): (&[String], &[String]),
    ) -> Self {
        let index = |paint: &str| {
            paints
                .iter()
                .position(|known| known == paint)
                .expect("the paints of the flow hold every paint of its vessels")
        };
        let tint = tinted
            .iter()
            .map(|paint| {
                sloshed
                    .liquid
                    .extracts
                    .iter()
                    .find(|extract| &extract.paint == paint)
                    .map_or(0.0, |extract| extract.share)
            })
            .collect();
        let paint = index(sloshed.paint);
        let turnings = Turning::all(
            paint,
            sloshed
                .repaints
                .iter()
                .map(|repaint| (repaint, index(&repaint.paint))),
        );
        let mut mix = vec![0.0; paints.len()];
        for mixed in &sloshed.liquid.mixed {
            mix[index(&mixed.paint)] += mixed.share;
        }
        mix[paint] += libm::fmaximum_num(
            1.0 - sloshed
                .liquid
                .mixed
                .iter()
                .map(|mixed| mixed.share)
                .sum::<f64>(),
            0.0,
        );
        let amount = (sloshed.amount)(first);
        let packing = (!sloshed.liquid.carries.is_empty()).then(|| {
            Packing::new(
                &sloshed.liquid.carries,
                sloshed.vessel,
                sloshed.full,
                sloshed.sediment,
                amount,
                (&(sloshed.frame)(first), &sloshed.pull(first)),
            )
        });
        Self {
            motion: Motion::new(sloshed.liquid, sloshed.start),
            flowed: 0.0,
            moved: false,
            solved: None,
            ahead: None,
            pushes: Vec::new(),
            dipped: Vec::new(),
            sunk: Vec::new(),
            grains: Vec::new(),
            initial: packing.as_ref().map(|packing| {
                sloshed
                    .sediment
                    .cloned()
                    .unwrap_or_else(|| packing.sediment())
            }),
            packing,
            tinted: tint,
            tints: Vec::with_capacity(instants),
            paints: mix.iter().map(|share| share * amount).collect(),
            mix: mix.into(),
            paint,
            turnings,
            turned: f64::NEG_INFINITY,
            opacity: sloshed.opacity,
            opacities: Vec::with_capacity(instants),
            mixes: Vec::with_capacity(instants),
            instants: Vec::with_capacity(instants),
            amounts: Vec::with_capacity(instants),
            streams: Vec::with_capacity(instants),
            spilled: None,
            short: None,
        }
    }

    /// The solids carried at their current shares and sedimentations.
    fn carried(&self) -> Vec<Carried> {
        self.packing
            .iter()
            .flat_map(Packing::carried)
            .cloned()
            .collect()
    }

    /// The liquids of other paints among `paints` than the vessel's last it holds as last
    /// recorded, a change of paint it is in the middle of made whole, none when it holds no liquid.
    fn mixed(&mut self, paints: &[String]) -> Vec<Mixed> {
        if let Some(turning) = Turning::unfinished(&self.turnings, self.turned) {
            turning.apply(1.0, &mut self.paints, &mut self.mix);
        }
        if self.amounts.last().is_none_or(|&amount| amount <= 0.0)
            || self.mix[self.paint] >= 1.0 - 1e-9
        {
            return Vec::new();
        }
        paints
            .iter()
            .zip(self.mix.iter())
            .enumerate()
            .filter(|&(paint, (_, &share))| paint != self.paint && share > 0.0)
            .map(|(_, (paint, &share))| Mixed {
                paint: paint.clone(),
                share,
            })
            .collect()
    }

    /// The motion and contents at `time`, its extracts in the paints `tinted`.
    fn state(&mut self, sloshed: &Sloshed<'_>, time: f64, tinted: &[String]) -> Moment {
        let amount = self.amount(sloshed, time);
        let shape = self.shape(sloshed, time, amount);
        Moment {
            swing: self.motion.swing(&sloshed.pull(time), shape.as_ref()),
            sediment: self.packing.as_ref().map(Packing::sediment),
            carries: self.carried(),
            extracts: tinting(tinted, &self.tinted),
        }
    }

    /// Moves the liquid of `sloshed` under `shape`, the same liquid `ahead` with its surface
    /// turned on to where the swing measures its inertia, on by `step` from `time` under `pull`
    /// and `pushes`, in slices short enough to keep it stable, and sinks what it carries.
    fn advance(
        &mut self,
        sloshed: &Sloshed<'_>,
        (shape, ahead): (Option<&Shape>, Option<&Shape>),
        pull: &Pull,
        pushes: &[Push],
        time: f64,
        step: f64,
    ) {
        let slices = shape.map_or(1, |shape| sloshed.slices(shape, pull, step));
        for _ in 0..slices {
            self.motion.advance(
                sloshed.liquid,
                pull,
                (shape, ahead),
                pushes,
                step / f64::from(slices),
            );
        }
        if let (Some(packing), Some(shape)) = (self.packing.as_mut(), shape) {
            packing.sink(sloshed.vessel, (&(sloshed.frame)(time), pull), shape, step);
        }
    }

    /// Adds `area` in the vessel's units of liquid in the shares `mix` of the paints of the flow
    /// and tinted by the shares `tinted` of its extracts to the liquid of `sloshed`, holding
    /// `amount` with it.
    fn gain(
        &mut self,
        sloshed: &Sloshed<'_>,
        area: f64,
        (mix, tinted): (&[f64], &[f64]),
        amount: f64,
    ) {
        self.settle(sloshed, amount - area);
        for (held, share) in self.paints.iter_mut().zip(mix) {
            *held += area * share;
        }
        self.remix();
        if tinted
            .iter()
            .chain(self.tinted.iter())
            .any(|&share| share > 0.0)
        {
            let free = self.free(sloshed, amount - area);
            reshare(&mut self.tinted, |tint, held| {
                (held * free + tinted[tint] * area) / (free + area)
            });
        }
    }

    /// Area of the liquid of `sloshed` over the pellet of what it carries while it holds
    /// `amount`.
    fn free(&self, sloshed: &Sloshed<'_>, amount: f64) -> f64 {
        self.packing.as_ref().map_or_else(
            || libm::fmaximum_num(amount, 0.0),
            |packing| packing.over(sloshed.vessel, amount).1,
        )
    }

    /// Matches the paints of the liquid of `sloshed` to `amount` it holds, what its keyed amount
    /// adds coming in its own paint and thinning its extracts and what leaves taking every paint
    /// in its share.
    fn settle(&mut self, sloshed: &Sloshed<'_>, amount: f64) {
        let held: f64 = self.paints.iter().sum();
        if amount > held + sloshed.vessel.capacity() * 1e-9 {
            self.paints[self.paint] += amount - held;
            self.remix();
            let free = self.free(sloshed, amount);
            if free > 0.0 && self.tinted.iter().any(|&share| share > 0.0) {
                let thinned = self.free(sloshed, held) / free;
                reshare(&mut self.tinted, |_, share| share * thinned);
            }
        } else if held > 0.0 {
            let kept = libm::fmaximum_num(amount, 0.0) / held;
            for area in &mut self.paints {
                *area *= kept;
            }
        }
    }

    /// Takes the share of each paint from the areas held, of which it holds some.
    fn remix(&mut self) {
        let held: f64 = self.paints.iter().sum();
        let paints = &self.paints;
        reshare(&mut self.mix, |paint, _| paints[paint] / held);
    }

    /// Turns the liquid to the paints and opacities the vessel gives it up to `time`.
    fn turn(&mut self, time: f64) {
        for turning in &self.turnings {
            if turning.start > time {
                break;
            }
            self.paint = turning.to;
            let (before, now) = (turning.done(self.turned), turning.done(time));
            if now > before {
                let part = (now - before) / (1.0 - before);
                turning.apply(part, &mut self.paints, &mut self.mix);
                self.opacity += (turning.opacity - self.opacity) * part;
            }
        }
        self.turned = time;
    }

    /// Area of the liquid at `time` in the vessel's units, more than the vessel holds while what it
    /// cannot take waits to leave.
    fn amount(&self, sloshed: &Sloshed<'_>, time: f64) -> f64 {
        self.holds((sloshed.amount)(time))
    }

    /// Area of the liquid in the vessel's units while its keyed amount is `keyed`.
    fn holds(&self, keyed: f64) -> f64 {
        libm::fmaximum_num(keyed + self.flowed, 0.0)
    }

    /// The liquid holding `amount` in `sloshed` at `time` over the pellet of what it carries,
    /// beside the tools and bodies last noted lying in it.
    fn shape(&mut self, sloshed: &Sloshed<'_>, time: f64, amount: f64) -> Option<Shape> {
        let angle = self.motion.angle();
        Self::solve(
            &mut self.solved,
            self.packing.as_ref(),
            Self::displacing(&self.dipped, &self.sunk),
            sloshed,
            (time, angle),
            amount,
        )
    }

    /// [`Self::shape`] with the surface turned on to where the swing measures its inertia.
    fn ahead(&mut self, sloshed: &Sloshed<'_>, time: f64, amount: f64) -> Option<Shape> {
        let angle = self.motion.ahead();
        Self::solve(
            &mut self.ahead,
            self.packing.as_ref(),
            Self::displacing(&self.dipped, &self.sunk),
            sloshed,
            (time, angle),
            amount,
        )
    }

    /// The liquid holding `amount` in `sloshed` at `time` under a surface whose normal points at
    /// `angle` in the scene, over the pellet `packing` holds and beside the pieces `displacing`
    /// of the tools and bodies, taken from `solved` when it was solved for the same and kept there.
    fn solve<'p>(
        solved: &mut Option<Solved>,
        packing: Option<&Packing>,
        displacing: impl Iterator<Item = &'p [Point]> + Clone,
        sloshed: &Sloshed<'_>,
        (time, angle): (f64, f64),
        amount: f64,
    ) -> Option<Shape> {
        let frame = (sloshed.frame)(time);
        let packed = packing.map(|packing| (packing.pellet, packing.level));
        if let Some(solved) = solved.as_ref()
            && solved.angle.to_bits() == angle.to_bits()
            && solved.amount.to_bits() == amount.to_bits()
            && solved.frame == frame
            && solved.packed == packed
            && solved.displaced.iter().eq(displacing.clone())
        {
            return solved.shape;
        }
        let displaced: Vec<Vec<Point>> = displacing.map(<[Point]>::to_vec).collect();
        let shape = sloshed.shape(packing, &frame, angle, amount, &displaced);
        *solved = Some(Solved {
            angle,
            amount,
            frame,
            packed,
            displaced,
            shape,
        });
        shape
    }

    /// Where the tools `dipped` and the bodies `sunk` lying in the liquid overlap the inside.
    fn displacing<'h>(
        dipped: &'h [(usize, Vec<Point>)],
        sunk: &'h [(usize, Vec<Point>)],
    ) -> impl Iterator<Item = &'h [Point]> + Clone {
        dipped
            .iter()
            .map(|(_, piece)| piece.as_slice())
            .chain(sunk.iter().map(|(_, piece)| piece.as_slice()))
    }

    /// The body or grain last noted lying in the vessel that the scene point `at` lies in,
    /// `local` being that point in the vessel's units when its frame keeps the plane.
    fn standing(&self, local: Option<Point>, at: Point) -> Option<Landing> {
        local
            .and_then(|local| {
                self.sunk
                    .iter()
                    .find(|(_, piece)| encloses(piece, local))
                    .map(|&(body, _)| Landing::Body(body))
            })
            .or_else(|| {
                self.grains
                    .iter()
                    .find(|&&(_, centre, radius)| {
                        let apart = minus(at, centre);
                        libm::hypot(apart.x, apart.y) <= radius
                    })
                    .map(|&(grain, ..)| Landing::Grain(grain))
            })
    }

    /// The surface the liquid of `sloshed` under `shape` has at `time`, with where what it
    /// carries lies under it beside the tools last dipped in it.
    fn instant(&self, sloshed: &Sloshed<'_>, shape: &Shape, time: f64) -> Instant {
        let vessel = sloshed.vessel;
        let surface = self
            .motion
            .surface(shape, sloshed.liquid, &sloshed.pull(time), vessel);
        let displaced = self
            .solved
            .as_ref()
            .map_or(&[][..], |solved| solved.displaced.as_slice());
        let bed = self
            .packing
            .as_ref()
            .map(|packing| packing.bed(vessel, &surface, displaced));
        (surface, bed)
    }

    /// Takes `taken` of the liquid holding `amount` in `vessel` out through `at`, giving the
    /// area of the liquid turbid with each solid it carries taken, absent when it carries none.
    /// Of each it takes the turbid liquid first when `at` lies in it as last solved and else the
    /// clear liquid first.
    fn take(&mut self, vessel: &Vessel, amount: f64, taken: f64, at: Point) -> Option<Mix> {
        let solved = self.solved.as_ref();
        let packing = self.packing.as_mut()?;
        Some(packing.take((amount, taken), |packing, solid| {
            solved.is_some_and(|solved| {
                solved.shape.is_some_and(|shape| {
                    packing.turbid_at(vessel, (shape.normal, at), &solved.displaced, solid)
                })
            })
        }))
    }

    /// Takes up `packing`, every instant stored before it lying over a bed holding each of its
    /// solids with nothing of it packed and nothing afloat.
    fn take_up(&mut self, vessel: &Vessel, packing: Packing) {
        self.packing = Some(packing);
        self.pad(vessel);
    }

    /// Lays each instant stored over a bed holding every solid the liquid carries in `vessel`,
    /// those it did not hold then with nothing packed and nothing afloat.
    fn pad(&mut self, vessel: &Vessel) {
        let solids = self
            .packing
            .as_ref()
            .map_or(0, |packing| packing.carried().count());
        for (surface, bed) in self.instants.iter_mut().flatten() {
            let bed = bed.get_or_insert_with(|| Bed::clear(vessel, surface));
            while bed.strata.len() < solids {
                bed.clear_stratum(vessel, surface);
            }
        }
    }

    /// Adds the liquid turbid with each solid `giver` carries that came into the liquid of
    /// `sloshed`, now holding `amount`, at `time`, each by its share `turbid` gives times `scale`
    /// in the vessel's units. A liquid that carried nothing of the paint of one takes up that
    /// solid.
    fn join(
        &mut self,
        sloshed: &Sloshed<'_>,
        (giver, turbid, scale): (Option<&Packing>, Option<&Mix>, f64),
        (time, amount): (f64, f64),
    ) {
        for (carried, turbid) in clouded(giver, turbid, scale).filter(|&(_, turbid)| turbid > 0.0) {
            let packing = self.packing.get_or_insert_with(|| {
                Packing::new(
                    &[],
                    sloshed.vessel,
                    sloshed.full,
                    None,
                    0.0,
                    (&(sloshed.frame)(time), &sloshed.pull(time)),
                )
            });
            if packing.join(carried, turbid, amount) {
                self.pad(sloshed.vessel);
            }
        }
    }
}

/// Each solid `packing` holds with the area of the liquid turbid with it, its share `turbid`
/// gives times `area`, none when either is absent.
fn clouded<'p>(
    packing: Option<&'p Packing>,
    turbid: Option<&'p Mix>,
    area: f64,
) -> impl Iterator<Item = (&'p Carried, f64)> {
    packing
        .into_iter()
        .flat_map(Packing::carried)
        .zip(turbid.into_iter().flat_map(|shares| shares.iter()))
        .map(move |(carried, &share)| (carried, share * area))
}

/// `areas` as shares of `whole`, absent when `areas` is.
fn shares(areas: Option<Mix>, whole: f64) -> Option<Mix> {
    areas.map(|mut areas| {
        reshare(&mut areas, |_, area| area / whole);
        areas
    })
}

/// A change of the paint a vessel gives its liquid, paints being indices among those of the flow.
#[derive(Clone)]
struct Turning {
    start: f64,
    fade: f64,
    /// When the next change cuts it short, infinite for the last.
    cut: f64,
    /// Every paint the liquid may still hold of what the vessel gave it before.
    from: Vec<usize>,
    to: usize,
    opacity: f64,
}

impl Turning {
    /// The changes `changes` gives in order of a liquid first in `paint`, each with the paint it
    /// turns to.
    fn all<'r>(paint: usize, changes: impl Iterator<Item = (&'r Repaint, usize)>) -> Vec<Self> {
        let mut turnings: Vec<Self> = Vec::new();
        for (repaint, to) in changes {
            let start = repaint.time;
            let mut from = vec![turnings.last().map_or(paint, |last| last.to)];
            if let Some(last) = turnings.last_mut() {
                last.cut = start;
                if last.done(start) < 1.0 {
                    from.extend(&last.from);
                }
            }
            from.retain(|&paint| paint != to);
            turnings.push(Self {
                start,
                fade: repaint.fade,
                cut: f64::INFINITY,
                from,
                to,
                opacity: repaint.opacity,
            });
        }
        turnings
    }

    /// The change among `turnings` in the middle at `time`, absent when none is.
    fn unfinished(turnings: &[Self], time: f64) -> Option<&Self> {
        turnings
            .iter()
            .rfind(|turning| turning.start <= time)
            .filter(|turning| turning.done(time) < 1.0)
    }

    /// Share of the change made by `time`.
    fn done(&self, time: f64) -> f64 {
        let since = libm::fmin(time, self.cut) - self.start;
        if since < 0.0 {
            0.0
        } else if since >= self.fade {
            1.0
        } else {
            since / self.fade
        }
    }

    /// Turns the share `part` of what `paints` and `mix` hold of the paints before it.
    fn apply(&self, part: f64, paints: &mut [f64], mix: &mut Mix) {
        let turned = |held: &[f64]| part * self.from.iter().map(|&paint| held[paint]).sum::<f64>();
        let kept = |paint: usize, value: f64, gained: f64| {
            if paint == self.to {
                value + gained
            } else if self.from.contains(&paint) {
                value * (1.0 - part)
            } else {
                value
            }
        };
        let gained = turned(paints);
        for (paint, area) in paints.iter_mut().enumerate() {
            *area = kept(paint, *area, gained);
        }
        let gained = turned(mix);
        reshare(mix, |paint, share| kept(paint, share, gained));
    }
}

/// Sets each share of `mix` to what `share` gives for its index and itself, in place unless
/// another holds `mix`.
fn reshare(mix: &mut Mix, share: impl Fn(usize, f64) -> f64) {
    match Mix::get_mut(mix) {
        Some(held) => {
            for (index, value) in held.iter_mut().enumerate() {
                *value = share(index, *value);
            }
        }
        None => {
            *mix = mix
                .iter()
                .enumerate()
                .map(|(index, &value)| share(index, value))
                .collect();
        }
    }
}

/// The liquids of the distinct vessels `first` and `second`.
fn both(held: &mut [Held], first: usize, second: usize) -> (&mut Held, &mut Held) {
    if first < second {
        let (low, high) = held.split_at_mut(second);
        (&mut low[first], &mut high[0])
    } else {
        let (low, high) = held.split_at_mut(first);
        (&mut high[0], &mut low[second])
    }
}

/// Notes the tools dipped in the liquid of each of `vessels` at `time`.
fn dip(vessels: &[Sloshed<'_>], held: &mut [Held], time: f64) {
    for (index, (sloshed, held)) in vessels.iter().zip(held).enumerate() {
        held.dipped.clear();
        held.dipped
            .extend(dipped(vessels, index, &(sloshed.frame)(time), time));
    }
}

/// Each tool other than `vessels[index]` lying in its inside at `time`, with where its inside
/// overlaps that inside in the units `frame` maps to the scene.
fn dipped<'v>(
    vessels: &'v [Sloshed<'_>],
    index: usize,
    frame: &Affine,
    time: f64,
) -> impl Iterator<Item = (usize, Vec<Point>)> + 'v {
    let inverse = frame.inverse();
    vessels
        .iter()
        .enumerate()
        .filter(move |&(tool, sloshed)| {
            tool != index
                && sloshed.tool.is_some()
                && sloshed.present.contains(&time)
                && vessels[index].present.contains(&time)
        })
        .filter_map(move |(tool, sloshed)| {
            let local = inverse?.then(&(sloshed.frame)(time));
            let mut hull: Vec<Point> = sloshed
                .vessel
                .outline
                .iter()
                .map(|&corner| local.apply(corner))
                .collect();
            convex_hull(&mut hull);
            let piece = vessels[index].vessel.within(&hull);
            (piece.len() >= 3).then_some((tool, piece))
        })
}

/// Pushes on the liquid of `vessels[index]` under the surface of `shape` at `time` by the tools
/// `dipped` in it moving through it, each the drag of its part under the surface at the speed it
/// moves there.
fn stirring<'a>(
    vessels: &'a [Sloshed<'_>],
    index: usize,
    dipped: &'a [(usize, Vec<Point>)],
    shape: &'a Shape,
    time: f64,
) -> impl Iterator<Item = Push> + 'a {
    let sloshed = &vessels[index];
    let frame = (sloshed.frame)(time);
    dipped.iter().filter_map(move |(tool, piece)| {
        let under = clip(piece, shape.normal, shape.level);
        let (area, centre, _) = moments(&under)?;
        let at = frame.apply(centre);
        let relative = minus(
            vessels[*tool].velocity(at, time),
            sloshed.velocity(at, time),
        );
        Some(Push {
            at,
            force: scaled(
                relative,
                sloshed.liquid.drag * area * frame.determinant().abs(),
            ),
            width: shape.breadth(under.iter().map(|&corner| frame.apply(corner))),
            plunge: 0.0,
            lasting: true,
        })
    })
}

/// What liquid falling into a vessel lands on over its surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Landing {
    /// A body, by its index among the bodies noted.
    Body(usize),
    /// A grain, by its index among the grains noted.
    Grain(usize),
}

/// Liquid that left a vessel and has not landed.
#[derive(Clone)]
struct Parcel {
    /// Index of the vessel it left.
    source: usize,
    /// Step of the simulation it left in.
    tick: u64,
    released: f64,
    position: Point,
    velocity: Point,
    /// Area in scene units.
    amount: f64,
    /// Share of it turbid with each solid the vessel it left carries, absent when that carries
    /// none.
    turbid: Option<Mix>,
    /// Share of each paint of the flow in it.
    mix: Mix,
    /// Share of it each extract of the flow takes.
    tinted: Mix,
    /// Vessel whose opening it fell in through, which it joins once it reaches the liquid or a
    /// wall.
    inside: Option<usize>,
}

impl Parcel {
    /// Push the parcel, of `mass`, gives a liquid under `gravity` as it lands in it moving at
    /// `relative` to it over a step of `step` at `time`, plunging no deeper than `depth`.
    fn splash(
        &self,
        (mass, gravity): (f64, f64),
        relative: Point,
        depth: f64,
        (time, step): (f64, f64),
    ) -> Push {
        let speed = libm::hypot(relative.x, relative.y);
        Push {
            at: self.position,
            force: scaled(
                relative,
                STIRRING * mass / step * (1.0 + CHURN * churning(time)),
            ),
            width: self.amount / libm::fmaximum_num(speed * step, 1e-9),
            plunge: libm::fminimum_num(speed * speed / (2.0 * gravity), depth),
            lasting: false,
        }
    }
}

/// Liquid leaving through an opening over one step.
struct Outflow {
    position: Point,
    velocity: Point,
    /// Area in scene units.
    amount: f64,
    /// Area in the vessel's units.
    taken: f64,
    /// Point it leaves from in the vessel's units.
    at: Point,
}

/// An opening as it lies in the scene at one instant.
#[derive(Clone)]
struct Mouth {
    first: Point,
    /// From the first end of the chord to the last.
    across: Point,
    /// Unit vector across the chord out of the vessel.
    outward: Point,
    determinant: f64,
}

impl Mouth {
    /// `opening` as `frame` places it, absent while the frame flattens the plane.
    fn placed(opening: &Opening, frame: &Affine) -> Option<Self> {
        let determinant = frame.determinant().abs();
        if determinant <= 1e-9 {
            return None;
        }
        let [first, last] = opening.ends.map(|end| frame.apply(end));
        let across = minus(last, first);
        let [a, b, c, d, ..] = frame.matrix();
        let pointing = Point::new(
            a * opening.outward.x + c * opening.outward.y,
            b * opening.outward.x + d * opening.outward.y,
        );
        let normal = unit(Point::new(-across.y, across.x));
        Some(Self {
            first,
            across,
            outward: if dot(normal, pointing) < 0.0 {
                scaled(normal, -1.0)
            } else {
                normal
            },
            determinant,
        })
    }

    /// Fraction of the way from `from` to `to` where that move crosses the chord inwards.
    fn crossing(&self, from: Point, to: Point) -> Option<f64> {
        let before = dot(minus(from, self.first), self.outward);
        let after = dot(minus(to, self.first), self.outward);
        if before <= 0.0 || after > 0.0 {
            return None;
        }
        let fraction = before / (before - after);
        let along = dot(minus(between(from, to, fraction), self.first), self.across)
            / dot(self.across, self.across);
        (0.0..=1.0).contains(&along).then_some(fraction)
    }
}

impl Sloshed<'_> {
    /// Velocity in the scene of the point `local` of the vessel's units at `time`.
    fn moving(&self, local: Point, time: f64) -> Point {
        scaled(
            minus(
                (self.frame)(time + STEP).apply(local),
                (self.frame)(time - STEP).apply(local),
            ),
            0.5 / STEP,
        )
    }

    /// Velocity in the scene of the point of the vessel lying at the scene point `at` at `time`,
    /// none while its frame flattens the plane.
    fn velocity(&self, at: Point, time: f64) -> Point {
        (self.frame)(time)
            .inverse()
            .map_or_else(Point::default, |inverse| {
                self.moving(inverse.apply(at), time)
            })
    }

    /// The opening at `time`, absent while it is closed or missing or the vessel is.
    fn open(&self, time: f64) -> Option<&Opening> {
        self.opening
            .filter(|_| self.present.contains(&time) && !(self.closed)(time))
    }

    /// The opening as it lies in the scene at `time`, absent while it is not open.
    fn mouth(&self, time: f64) -> Option<Mouth> {
        Mouth::placed(self.open(time)?, &(self.frame)(time))
    }

    /// The tip of the tool as it lies in the scene at `time`, absent while the vessel is no tool
    /// or is not present.
    fn tip(&self, time: f64) -> Option<Point> {
        let tool = self.tool.filter(|_| self.present.contains(&time))?;
        Some((self.frame)(time).apply(tool.tip))
    }

    /// Liquid leaving through the opening over `step` from `time`, the vessel holding `amount`
    /// under the straight surface of `shape` while `pull` pulls it. Every point of the opening
    /// under the surface lets liquid out at the speed of a fall from the surface, the samples
    /// spread over the stretch under it so the flow changes smoothly as the surface moves. What the
    /// vessel cannot hold stands over the opening as a layer as deep as it spreads over it, and
    /// what lies past the opening and under all of it drains out the same way once nothing else
    /// flows. The jet leaves across the opening, turned over its lower end as far as the opening
    /// faces up.
    fn outflow(
        &self,
        shape: &Shape,
        pull: &Pull,
        time: f64,
        step: f64,
        amount: f64,
    ) -> Option<Outflow> {
        let opening = self.open(time)?;
        let frame = (self.frame)(time);
        let mouth = Mouth::placed(opening, &frame)?;
        let [first, last] = opening.ends;
        let widest = libm::hypot(mouth.across.x, mouth.across.y);
        let capacity = self.vessel.capacity();
        let excess = libm::fmaximum_num(amount - capacity, 0.0);
        let head = excess * mouth.determinant / widest;
        let [near, far] =
            [first, last].map(|end| shape.across * (dot(end, shape.normal) - shape.level) + head);
        let (wet_from, wet_to) = if near > 0.0 && far > 0.0 {
            (0.0, 1.0)
        } else if near > 0.0 {
            (0.0, near / (near - far))
        } else if far > 0.0 {
            (near / (near - far), 1.0)
        } else {
            (0.0, 0.0)
        };
        let (mut rate, mut moment, mut pace) = (0.0, Point::default(), 0.0);
        let wet = wet_to - wet_from;
        if wet > HELD {
            for sample in 0..OPENING_SAMPLES {
                let along = wet_from + wet * (f64::from(sample) + 0.5) / f64::from(OPENING_SAMPLES);
                let speed = (2.0 * pull.strength * (near + (far - near) * along)).sqrt();
                let flux = DISCHARGE * speed * widest * wet / f64::from(OPENING_SAMPLES);
                rate += flux;
                moment = plus(moment, scaled(between(first, last, along), flux));
                pace += speed * flux;
            }
        }
        let deepest = if dot(first, shape.normal) >= dot(last, shape.normal) {
            first
        } else {
            last
        };
        let above = libm::fmaximum_num(
            libm::fminimum_num(amount, capacity)
                - self
                    .vessel
                    .area_beyond(shape.normal, dot(deepest, shape.normal)),
            0.0,
        );
        let (rate, centre, speed, available) = if rate > 0.0 {
            (
                rate,
                scaled(moment, 1.0 / rate),
                pace / rate,
                above + excess,
            )
        } else {
            let trapped = self.vessel.area_beyond_both(
                (
                    shape.normal,
                    libm::fmaximum_num(shape.level, dot(deepest, shape.normal)),
                ),
                (opening.outward, dot(first, opening.outward)),
            );
            let speed = (2.0 * pull.strength * trapped * mouth.determinant / widest).sqrt();
            (DISCHARGE * speed * widest, deepest, speed, trapped)
        };
        let taken = libm::fminimum_num(rate * step / mouth.determinant, available);
        if taken <= capacity * 1e-9 {
            return None;
        }
        let down = Point::new(libm::cos(pull.angle), libm::sin(pull.angle));
        let upward = libm::fmaximum_num(-dot(mouth.outward, down), 0.0);
        let over = unit(minus(
            frame.apply(deepest),
            frame.apply(between(first, last, 0.5)),
        ));
        let from = between(centre, deepest, upward);
        let direction = unit(plus(mouth.outward, scaled(over, upward)));
        Some(Outflow {
            position: frame.apply(from),
            velocity: plus(scaled(direction, speed), self.moving(from, time)),
            amount: taken * mouth.determinant,
            taken,
            at: from,
        })
    }
}

/// The liquids of some vessels and the liquid falling between them, stepped on together.
#[derive(Clone)]
pub(crate) struct Flow {
    /// Each paint a liquid stepped on holds at the start or turns to, each once.
    paints: Vec<String>,
    /// Each paint of an extract a liquid stepped on holds at the start or its grains deepen,
    /// each once.
    tinted: Vec<String>,
    held: Vec<Held>,
    parcels: Vec<Parcel>,
    falling: Falling,
    /// Whether any vessel is a tool, whose dipping into the others is noted at every step.
    tools: bool,
    tick: u64,
    time: f64,
    /// Time up to which each vessel first present has been handed the liquid it succeeds to.
    last: f64,
}

impl Flow {
    /// The liquids of `vessels` as they start at `first`, with room for `instants` instants.
    pub(crate) fn new(vessels: &[Sloshed<'_>], first: f64, instants: usize) -> Self {
        let mut paints: Vec<String> = Vec::new();
        for paint in vessels.iter().flat_map(|sloshed| {
            core::iter::once(sloshed.paint)
                .chain(
                    sloshed
                        .repaints
                        .iter()
                        .map(|repaint| repaint.paint.as_str()),
                )
                .chain(
                    sloshed
                        .liquid
                        .mixed
                        .iter()
                        .map(|mixed| mixed.paint.as_str()),
                )
        }) {
            if !paints.iter().any(|known| known == paint) {
                paints.push(paint.to_owned());
            }
        }
        let mut tinted: Vec<String> = Vec::new();
        for paint in vessels.iter().flat_map(|sloshed| {
            let liquid = sloshed.liquid;
            liquid
                .extracts
                .iter()
                .map(|extract| extract.paint.as_str())
                .chain(
                    liquid
                        .carries
                        .iter()
                        .filter_map(|carried| carried.takes_up.as_ref()?.tint.as_deref()),
                )
        }) {
            if !tinted.iter().any(|known| known == paint) {
                tinted.push(paint.to_owned());
            }
        }
        let mut held: Vec<Held> = vessels
            .iter()
            .map(|sloshed| Held::new(sloshed, first, instants, (&paints, &tinted)))
            .collect();
        let mut parcels = Vec::new();
        succeed(vessels, &mut held, &mut parcels, (f64::NEG_INFINITY, first));
        let tools = vessels.iter().any(|sloshed| sloshed.tool.is_some());
        if tools {
            dip(vessels, &mut held, first);
        }
        Self {
            paints,
            tinted,
            held,
            parcels,
            falling: Falling::default(),
            tools,
            tick: 0,
            time: first,
            last: first,
        }
    }

    /// Time the liquids have been stepped to.
    pub(crate) fn time(&self) -> f64 {
        self.time
    }

    /// Notes the bodies whose hulls in the scene `hulls` gives, each with the body it is of, and
    /// the grains `grains` gives, each with its centre and radius in the scene, lying in the
    /// vessel `vessels[index]` now, and gives its liquid as it lies then, absent while it has no
    /// surface. The bodies displace the liquid where they overlap the inside over its pellet, and
    /// liquid falling in lands on what stands over its surface. Gives the corners in the scene of
    /// a polygon whose overlap with the inside is the liquid, the push per square scene unit lying
    /// under its surface and the unit vector in the scene along it.
    pub(crate) fn sink(
        &mut self,
        vessels: &[Sloshed<'_>],
        index: usize,
        hulls: impl IntoIterator<Item = (usize, Vec<Point>)>,
        grains: impl IntoIterator<Item = (usize, Point, f64)>,
    ) -> Option<(Vec<Point>, Point, Point)> {
        let (sloshed, held, time) = (&vessels[index], &mut self.held[index], self.time);
        held.sunk.clear();
        held.grains.clear();
        held.grains.extend(grains);
        let frame = (sloshed.frame)(time);
        let inverse = frame.inverse()?;
        let amount = held.amount(sloshed, time);
        if let Some(packing) = held.packing.as_mut() {
            packing.hold(sloshed.vessel, amount);
        }
        let over = held.packing.as_ref().map_or(sloshed.vessel, |packing| {
            packing.over(sloshed.vessel, amount).0
        });
        held.sunk.extend(
            hulls
                .into_iter()
                .map(|(body, hull)| {
                    let local: Vec<Point> =
                        hull.into_iter().map(|point| inverse.apply(point)).collect();
                    (body, over.within(&local))
                })
                .filter(|(_, piece)| piece.len() >= 3),
        );
        let shape = held.shape(sloshed, time, amount)?;
        let region = held
            .motion
            .surface(&shape, sloshed.liquid, &sloshed.pull(time), sloshed.vessel)
            .outline(sloshed.vessel)
            .into_iter()
            .map(|corner| frame.apply(corner))
            .collect();
        let (sin, cos) = libm::sincos(held.motion.angle());
        let inward = Point::new(cos, sin);
        let lift = scaled(
            inward,
            -sloshed.liquid.density * sloshed.pull(time).along(inward),
        );
        Some((region, lift, shape.along()))
    }

    /// How the liquid of `vessels[index]` moves and what it holds at `time`.
    pub(crate) fn state(&mut self, vessels: &[Sloshed<'_>], index: usize, time: f64) -> Moment {
        self.held[index].state(&vessels[index], time, &self.tinted)
    }

    /// Corners in the scene of a polygon whose overlap with the inside is the liquid of
    /// `vessels[index]` now, with the unit vector in the scene from its straight surface into it,
    /// absent unless its container speeds up, other than by whirling, by more than the share of
    /// the pull of gravity `uptake` states, or one of the centres `moving` in the scene of the
    /// bodies moving through it faster than that uptake states lies in it.
    pub(crate) fn uptake(
        &mut self,
        vessels: &[Sloshed<'_>],
        index: usize,
        uptake: &Uptake,
        moving: &[Point],
    ) -> Option<(Vec<Point>, Point)> {
        let (sloshed, held, time) = (&vessels[index], &mut self.held[index], self.time);
        if !sloshed.present.contains(&time) {
            return None;
        }
        let speeding = sloshed.speeding(time);
        let shaken = libm::hypot(speeding.x, speeding.y) > uptake.shaking * sloshed.liquid.gravity;
        if !shaken && moving.is_empty() {
            return None;
        }
        let amount = held.amount(sloshed, time);
        let shape = held.shape(sloshed, time, amount)?;
        let frame = (sloshed.frame)(time);
        let covering = held
            .motion
            .surface(&shape, sloshed.liquid, &sloshed.pull(time), sloshed.vessel)
            .outline(sloshed.vessel)
            .into_iter()
            .map(|corner| frame.apply(corner))
            .collect::<Vec<Point>>();
        if !shaken && !moving.iter().any(|&centre| encloses(&covering, centre)) {
            return None;
        }
        let (sin, cos) = libm::sincos(held.motion.angle());
        Some((covering, Point::new(cos, sin)))
    }

    /// Stirs `area` in the scene of its `solid`th solid into the liquid of `vessels[index]` now,
    /// deepening the extract that solid's uptake tints, unless the solid or the extract would
    /// then take all of the liquid over the pellet, giving whether the solid went in.
    pub(crate) fn take_in(
        &mut self,
        vessels: &[Sloshed<'_>],
        (index, solid): (usize, usize),
        area: f64,
    ) -> bool {
        let (sloshed, held) = (&vessels[index], &mut self.held[index]);
        let amount = held.amount(sloshed, self.time);
        let tint = sloshed.liquid.carries[solid]
            .takes_up
            .as_ref()
            .and_then(|uptake| uptake.tint.as_ref())
            .map(|paint| {
                self.tinted
                    .iter()
                    .position(|known| known == paint)
                    .expect("the extracts of the flow hold the tint of every uptake")
            });
        let mut share = tint.map(|tint| held.tinted[tint]);
        let took = held
            .packing
            .as_mut()
            .expect("a liquid that takes up grains carries a solid")
            .take_in(
                amount,
                (solid, area / (sloshed.frame)(self.time).determinant().abs()),
                share.as_mut(),
            );
        if let (true, Some(tint), Some(share)) = (took, tint, share) {
            reshare(
                &mut held.tinted,
                |index, held| {
                    if index == tint { share } else { held }
                },
            );
        }
        took
    }

    /// Area the liquid of `vessels[index]` and the bodies last noted lying in it take now, in
    /// the vessel's units.
    pub(crate) fn occupied(&self, vessels: &[Sloshed<'_>], index: usize) -> f64 {
        let (sloshed, held) = (&vessels[index], &self.held[index]);
        libm::fminimum_num(held.amount(sloshed, self.time), sloshed.vessel.capacity())
            + held.sunk.iter().map(|(_, piece)| area(piece)).sum::<f64>()
    }

    /// What the liquid falling since last asked struck over the liquid it joined, each with the
    /// point in the scene it struck and the impulse it gave there.
    pub(crate) fn struck(&mut self) -> impl Iterator<Item = (Landing, Point, Point)> + '_ {
        self.falling.struck.drain(..)
    }

    /// Has `pushes` act on the liquid of the vessel `index` over the next step.
    pub(crate) fn stir(&mut self, index: usize, pushes: impl IntoIterator<Item = Push>) {
        self.held[index].pushes.extend(pushes);
    }

    /// Moves the liquid each tool's amount asks for over `step` and moves each liquid on by
    /// `step`, what leaves through an opening starting to fall. The time stays until
    /// [`Self::fall`].
    pub(crate) fn pour(&mut self, vessels: &[Sloshed<'_>], step: f64) {
        let (time, tick) = (self.time, self.tick);
        exchange(vessels, &mut self.held, &mut self.parcels, time, step, tick);
        slosh(
            vessels,
            &mut self.held,
            &mut self.parcels,
            (time, step),
            tick,
        );
    }

    /// Moves the time on by `step`, hands on the liquid of each vessel first present by then,
    /// notes the tools dipped in each liquid then and moves the falling liquid on to it, what
    /// can no longer land and leaves `view` gone for good.
    pub(crate) fn fall(&mut self, vessels: &[Sloshed<'_>], step: f64, view: Rect) {
        self.time += step;
        self.tick += 1;
        let time = self.time;
        succeed(
            vessels,
            &mut self.held,
            &mut self.parcels,
            (self.last, time),
        );
        self.last = time;
        if self.tools {
            dip(vessels, &mut self.held, time);
        }
        fall(
            vessels,
            &mut self.held,
            &mut self.parcels,
            &mut self.falling,
            (time, step),
            view,
        );
        for (sloshed, held) in vessels.iter().zip(&mut self.held) {
            held.flowed = libm::fmaximum_num(held.flowed, -(sloshed.amount)(time));
            let amount = held.amount(sloshed, time);
            held.settle(sloshed, amount);
            held.turn(time);
        }
    }

    /// Hands on the liquid of each vessel first present by the instant `until` and keeps each
    /// liquid's surface, amount and stream as they are then.
    pub(crate) fn record(&mut self, vessels: &[Sloshed<'_>], until: f64) {
        succeed(
            vessels,
            &mut self.held,
            &mut self.parcels,
            (self.last, until),
        );
        self.last = libm::fmaximum_num(self.last, until);
        for (source, (sloshed, held)) in vessels.iter().zip(&mut self.held).enumerate() {
            let amount = held.amount(sloshed, until);
            if let Some(packing) = held.packing.as_mut() {
                packing.hold(sloshed.vessel, amount);
            }
            let shape = held.shape(sloshed, until, amount);
            held.instants
                .push(shape.map(|shape| held.instant(sloshed, &shape, until)));
            held.amounts
                .push(libm::fminimum_num(amount, sloshed.vessel.capacity()));
            held.tints.push(held.tinted.clone());
            held.settle(sloshed, amount);
            held.turn(until);
            held.mixes.push(held.mix.clone());
            held.opacities.push(held.opacity);
            held.streams.push(spine(
                self.parcels
                    .iter()
                    .rev()
                    .filter(|parcel| parcel.source == source),
            ));
        }
    }

    /// What the liquid of each of `vessels` did at the instants recorded, with how it moves
    /// once stepping ends.
    pub(crate) fn finish(self, vessels: &[Sloshed<'_>]) -> Vec<Sloshing> {
        let Self {
            paints,
            tinted,
            held,
            parcels,
            time,
            ..
        } = self;
        let paints: std::rc::Rc<[String]> = paints.into();
        let tinted: std::rc::Rc<[String]> = tinted.into();
        vessels
            .iter()
            .zip(held)
            .enumerate()
            .map(|(source, (sloshed, mut held))| {
                let amount = held.amount(sloshed, time);
                let shape = held.shape(sloshed, time, amount);
                let end = held
                    .motion
                    .swing(&sloshed.pull(time), shape.as_ref())
                    .filter(|_| sloshed.present.contains(&time));
                let sediment = held.packing.as_ref().map(Packing::sediment);
                let carried = held.carried();
                let paint = paints
                    .iter()
                    .position(|known| known == sloshed.paint)
                    .expect("the paints of the flow hold every paint of its vessels");
                let mixed = held.mixed(&paints);
                Sloshing {
                    amounts: held.amounts,
                    flowed: held.moved,
                    stream: outlined(held.streams),
                    spilled: held.spilled,
                    falling: parcels.iter().any(|parcel| parcel.source == source),
                    short: held.short,
                    tints: if held
                        .tints
                        .iter()
                        .flat_map(|tint| tint.iter())
                        .any(|&share| share > 0.0)
                    {
                        held.tints
                    } else {
                        Vec::new()
                    },
                    tinted: std::rc::Rc::clone(&tinted),
                    paints: std::rc::Rc::clone(&paints),
                    paint,
                    mixed,
                    opacities: held.opacities,
                    mixes: if held.mixes.iter().any(|mix| mix[paint] < 1.0 - 1e-9) {
                        held.mixes
                    } else {
                        Vec::new()
                    },
                    ..Sloshing::new(held.instants, end, carried, (held.initial, sediment))
                }
            })
            .collect()
    }
}

/// What the liquid of each of `vessels` does at every instant of `times`, ascending and at least
/// one. Liquid leaving one falls under its own gravity until it crosses an open opening inwards,
/// joining the liquid behind it, or can no longer land and leaves `view` for good.
#[cfg(test)]
pub(crate) fn flow(vessels: &[Sloshed<'_>], times: &[f64], view: Rect) -> Vec<Sloshing> {
    let mut flow = Flow::new(vessels, times[0], times.len());
    for &until in times {
        while flow.time < until - 1e-9 {
            let step = libm::fminimum_num(STEP, until - flow.time);
            flow.pour(vessels, step);
            flow.fall(vessels, step, view);
        }
        flow.record(vessels, until);
    }
    flow.finish(vessels)
}

/// Moves the liquid of each vessel present at `time` on by `step`, what flows out of its opening
/// falling as a parcel of step `tick`.
fn slosh(
    vessels: &[Sloshed<'_>],
    held: &mut [Held],
    parcels: &mut Vec<Parcel>,
    (time, step): (f64, f64),
    tick: u64,
) {
    for (source, (sloshed, held)) in vessels.iter().zip(held).enumerate() {
        if !sloshed.present.contains(&time) {
            held.pushes.clear();
            continue;
        }
        let pull = sloshed.pull(time);
        let amount = held.amount(sloshed, time);
        if let Some(packing) = held.packing.as_mut() {
            packing.hold(sloshed.vessel, amount);
        }
        let shape = held.shape(sloshed, time, amount);
        if let Some(outflow) = shape
            .as_ref()
            .and_then(|shape| sloshed.outflow(shape, &pull, time, step, amount))
        {
            let turbid = held.take(sloshed.vessel, amount, outflow.taken, outflow.at);
            held.flowed -= outflow.taken;
            held.moved = true;
            parcels.push(Parcel {
                source,
                tick,
                released: time,
                position: outflow.position,
                velocity: outflow.velocity,
                amount: outflow.amount,
                turbid: shares(turbid, outflow.taken),
                mix: held.mix.clone(),
                tinted: held.tinted.clone(),
                inside: None,
            });
        }
        let mut pushes = std::mem::take(&mut held.pushes);
        if let Some(shape) = &shape {
            pushes.extend(stirring(vessels, source, &held.dipped, shape, time));
        }
        let ahead = shape
            .as_ref()
            .filter(|shape| shape.swings())
            .and_then(|_| held.ahead(sloshed, time, amount));
        held.advance(
            sloshed,
            (shape.as_ref(), ahead.as_ref()),
            &pull,
            &pushes,
            time,
            step,
        );
        pushes.clear();
        held.pushes = pushes;
    }
}

/// Hands each vessel first present at `time`, absent at the step before at `last`, the liquid of
/// the vessel it succeeds, with the parcels that left it or fall into it and what it carries.
fn succeed(
    vessels: &[Sloshed<'_>],
    held: &mut [Held],
    parcels: &mut [Parcel],
    (last, time): (f64, f64),
) {
    for (index, sloshed) in vessels.iter().enumerate() {
        let Some(previous) = sloshed
            .succeeds
            .filter(|_| last < sloshed.present.start && sloshed.present.start <= time)
        else {
            continue;
        };
        let (earlier, later) = both(held, previous, index);
        later.motion = earlier.motion.clone();
        later.flowed = earlier.amount(&vessels[previous], time) - (sloshed.amount)(time);
        later.moved |= earlier.moved;
        later.tinted = earlier.tinted.clone();
        later.paints.clone_from(&earlier.paints);
        later.mix = earlier.mix.clone();
        if let Some(turning) = Turning::unfinished(&earlier.turnings, earlier.turned) {
            turning.apply(1.0, &mut later.paints, &mut later.mix);
        }
        if let Some(packing) = &earlier.packing {
            later.initial = Some(packing.sediment());
            later.take_up(sloshed.vessel, packing.clone());
        }
        for parcel in parcels.iter_mut() {
            if parcel.source == previous {
                parcel.source = index;
            }
            if parcel.inside == Some(previous) {
                parcel.inside = Some(index);
            }
        }
    }
}

/// Moves the liquid each tool's amount asks for over `step` from `time`. A rise comes from the
/// liquid its intake lies in, and a fall leaves at its tip into the vessel holding the tip, else
/// as a parcel of step `tick` falling from it. Each takes the turbid liquid first where it
/// leaves through that liquid, and the clear liquid first elsewhere.
fn exchange(
    vessels: &[Sloshed<'_>],
    held: &mut [Held],
    parcels: &mut Vec<Parcel>,
    time: f64,
    step: f64,
    tick: u64,
) {
    for (index, sloshed) in vessels.iter().enumerate() {
        let Some(tool) = sloshed.tool.filter(|_| sloshed.present.contains(&time)) else {
            continue;
        };
        let capacity = sloshed.vessel.capacity();
        let demand = (sloshed.amount)(time + step) - (sloshed.amount)(time);
        let frame = (sloshed.frame)(time);
        let scale = frame.determinant().abs();
        if demand.abs() <= capacity * 1e-12 || scale <= 1e-9 {
            continue;
        }
        let missing = if demand > 0.0 {
            let want = demand * scale;
            let got = if let Some((source, source_scale, at)) =
                holding(vessels, held, index, frame.apply(tool.intake), time, true)
            {
                let (giver, taker) = both(held, source, index);
                let available = giver.amount(&vessels[source], time);
                let got = libm::fminimum_num(want, available * source_scale);
                let turbid = giver.take(vessels[source].vessel, available, got / source_scale, at);
                giver.flowed -= got / source_scale;
                giver.moved = true;
                taker.flowed -= (want - got) / scale;
                let amount = taker.amount(sloshed, time + step);
                taker.gain(sloshed, got / scale, (&giver.mix, &giver.tinted), amount);
                let came = (
                    giver.packing.as_ref(),
                    turbid.as_ref(),
                    source_scale / scale,
                );
                taker.join(sloshed, came, (time, amount));
                got
            } else {
                held[index].flowed -= want / scale;
                0.0
            };
            want - got
        } else {
            let actual = held[index].amount(sloshed, time);
            let out = libm::fminimum_num(-demand, actual);
            held[index].flowed += -demand - out;
            let tip = frame.apply(tool.tip);
            if out > 0.0 {
                let turbid = held[index].take(sloshed.vessel, actual, out, tool.tip);
                if let Some((target, target_scale, _)) =
                    holding(vessels, held, index, tip, time, false)
                {
                    let (giver, taker) = both(held, index, target);
                    taker.flowed += out * scale / target_scale;
                    taker.moved = true;
                    let amount = taker.amount(&vessels[target], time);
                    taker.gain(
                        &vessels[target],
                        out * scale / target_scale,
                        (&giver.mix, &giver.tinted),
                        amount,
                    );
                    let came = (
                        giver.packing.as_ref(),
                        turbid.as_ref(),
                        scale / target_scale,
                    );
                    taker.join(&vessels[target], came, (time, amount));
                } else {
                    let depth = held[index]
                        .shape(sloshed, time, actual)
                        .map_or(1.0, |shape| libm::fmaximum_num(shape.depth, 1.0));
                    let [_, _, c, d, ..] = frame.matrix();
                    parcels.push(Parcel {
                        source: index,
                        tick,
                        released: time,
                        position: tip,
                        velocity: plus(
                            scaled(
                                unit(Point::new(c, d)),
                                (2.0 * sloshed.liquid.gravity * depth).sqrt(),
                            ),
                            sloshed.moving(tool.tip, time),
                        ),
                        amount: out * scale,
                        turbid: shares(turbid, out),
                        mix: held[index].mix.clone(),
                        tinted: held[index].tinted.clone(),
                        inside: None,
                    });
                }
            }
            (-demand - out) * scale
        };
        held[index].moved = true;
        if missing > capacity * scale * 1e-9 {
            let short = &mut held[index].short;
            *short = Some(short.map_or((time, time + step), |(first, _)| (first, time + step)));
        }
    }
}

/// A vessel other than `tool` whose inside holds the scene point `point` at `time`, below the
/// surface of its liquid when `wet`, with the factor by which its frame scales areas and the
/// point in its units.
fn holding(
    vessels: &[Sloshed<'_>],
    held: &mut [Held],
    tool: usize,
    point: Point,
    time: f64,
    wet: bool,
) -> Option<(usize, f64, Point)> {
    vessels
        .iter()
        .enumerate()
        .filter(|&(index, sloshed)| index != tool && sloshed.present.contains(&time))
        .find_map(|(index, sloshed)| {
            let frame = (sloshed.frame)(time);
            let local = frame.inverse()?.apply(point);
            if !sloshed.vessel.contains(local) {
                return None;
            }
            if wet {
                let amount = held[index].amount(sloshed, time);
                let shape = held[index].shape(sloshed, time, amount)?;
                if dot(local, shape.normal) < shape.level {
                    return None;
                }
            }
            Some((index, frame.determinant().abs(), local))
        })
}

/// A vessel liquid falls into, as it lies over one step.
#[derive(Clone)]
struct Receiving {
    /// Its units from the scene, absent while its frame flattens the plane.
    inverse: Option<Affine>,
    /// Factor by which its frame scales areas.
    scale: f64,
    /// Its keyed amount.
    keyed: f64,
    /// The shape and surface of its liquid, absent while it holds none.
    surface: Option<(Shape, Surface)>,
}

impl Receiving {
    /// How `sloshed`, holding `liquid`, lies at `time`.
    fn new(sloshed: &Sloshed<'_>, liquid: &mut Held, time: f64) -> Self {
        let frame = (sloshed.frame)(time);
        let keyed = (sloshed.amount)(time);
        let amount = liquid.holds(keyed);
        Self {
            inverse: frame.inverse(),
            scale: frame.determinant().abs(),
            keyed,
            surface: liquid.shape(sloshed, time, amount).map(|shape| {
                let surface = liquid.motion.surface(
                    &shape,
                    sloshed.liquid,
                    &sloshed.pull(time),
                    sloshed.vessel,
                );
                (shape, surface)
            }),
        }
    }

    /// How deep its liquid stands, none while it holds none.
    fn depth(&self) -> f64 {
        self.surface.as_ref().map_or(0.0, |(shape, _)| shape.depth)
    }
}

/// What the parcels falling over a step read of the vessels, kept from step to step.
#[derive(Clone, Default)]
struct Falling {
    /// The opening of each vessel as it lies in the scene, absent while it is not open.
    mouths: Vec<Option<Mouth>>,
    /// Each vessel a parcel fell into, absent until one does.
    receiving: Vec<Option<Receiving>>,
    /// What the parcels landed on over the liquid they joined, with the point in the scene each
    /// struck and the impulse it gave there.
    struck: Vec<(Landing, Point, Point)>,
}

/// Moves every parcel on by `step` to `time`. One crossing inwards an open opening of a vessel
/// other than the one it left falls on inside it and joins its liquid once under the surface or
/// past a wall. One outside the smallest box holding `view` and every open opening and tool tip,
/// moving away from it along an axis where nothing turns it back, is gone for good. Nothing
/// turns it back across, and its gravity turns it back down or up unless it pulls the way the
/// parcel moves or not at all.
fn fall(
    vessels: &[Sloshed<'_>],
    held: &mut [Held],
    parcels: &mut Vec<Parcel>,
    falling: &mut Falling,
    (time, step): (f64, f64),
    view: Rect,
) {
    if parcels.is_empty() {
        return;
    }
    let Falling {
        mouths,
        receiving,
        struck,
    } = falling;
    mouths.clear();
    mouths.extend(vessels.iter().map(|sloshed| sloshed.mouth(time)));
    let reach = Rect::from_points(
        view.corners()
            .into_iter()
            .chain(
                mouths
                    .iter()
                    .flatten()
                    .flat_map(|mouth| [mouth.first, plus(mouth.first, mouth.across)]),
            )
            .chain(vessels.iter().filter_map(|sloshed| sloshed.tip(time))),
    )
    .unwrap_or(view);
    receiving.clear();
    receiving.resize_with(vessels.len(), || None);
    parcels.retain_mut(|parcel| {
        let from = parcel.position;
        let gravity = vessels[parcel.source].liquid.gravity;
        parcel.velocity.y += gravity * step;
        parcel.position = plus(from, scaled(parcel.velocity, step));
        if parcel.inside.is_none() {
            parcel.inside = mouths
                .iter()
                .enumerate()
                .filter(|&(index, _)| index != parcel.source)
                .filter_map(|(index, mouth)| {
                    Some((index, mouth.as_ref()?.crossing(from, parcel.position)?))
                })
                .min_by(|first, second| first.1.total_cmp(&second.1))
                .map(|(index, _)| index);
        }
        if let Some(index) = parcel.inside {
            let sloshed = &vessels[index];
            let receiver = receiving[index]
                .get_or_insert_with(|| Receiving::new(sloshed, &mut held[index], time));
            let local = receiver
                .inverse
                .map(|inverse| inverse.apply(parcel.position));
            let surfaced = local.is_none_or(|local| {
                !sloshed.vessel.contains(local)
                    || receiver.surface.as_ref().is_some_and(|(shape, surface)| {
                        dot(local, shape.normal) >= surface.level_at(local)
                    })
            });
            let landed = if surfaced {
                None
            } else {
                held[index].standing(local, parcel.position)
            };
            let reached = surfaced || landed.is_some();
            if reached {
                let moving = local.map_or_else(Point::default, |local| sloshed.moving(local, time));
                land(
                    (vessels, held),
                    parcel,
                    (index, receiver, minus(parcel.velocity, moving)),
                    (landed, struck),
                    (time, step),
                );
            }
            return !reached;
        }
        let (Point { x, y }, Point { x: across, y: down }) = (parcel.position, parcel.velocity);
        let gone = (x < reach.x && across <= 0.0)
            || (x > reach.right() && across >= 0.0)
            || (y > reach.bottom() && down >= 0.0 && gravity >= 0.0)
            || (y < reach.y && down <= 0.0 && gravity <= 0.0);
        if gone {
            let spilled = &mut held[parcel.source].spilled;
            *spilled = Some(spilled.map_or((parcel.released, time), |(first, _)| {
                (libm::fminimum_num(first, parcel.released), time)
            }));
        }
        !gone
    });
}

/// Joins `parcel`, moving at `relative` to the liquid of the `index`th of `vessels` it reached
/// through `receiver`, to that liquid at `time` after `step`. Landing on what `landed` names
/// there, it strikes it into `struck`, and otherwise it splashes the liquid.
fn land(
    (vessels, held): (&[Sloshed<'_>], &mut [Held]),
    parcel: &Parcel,
    (index, receiver, relative): (usize, &Receiving, Point),
    (landed, struck): (Option<Landing>, &mut Vec<(Landing, Point, Point)>),
    (time, step): (f64, f64),
) {
    let sloshed = &vessels[index];
    let (giver, taker) = both(held, parcel.source, index);
    let mass = vessels[parcel.source].liquid.density * parcel.amount;
    if let Some(landed) = landed {
        struck.push((landed, parcel.position, scaled(relative, STIRRING * mass)));
    } else {
        taker.pushes.push(parcel.splash(
            (mass, sloshed.liquid.gravity),
            relative,
            receiver.depth(),
            (time, step),
        ));
    }
    taker.flowed += parcel.amount / receiver.scale;
    taker.moved = true;
    let amount = taker.holds(receiver.keyed);
    taker.gain(
        sloshed,
        parcel.amount / receiver.scale,
        (&parcel.mix, &parcel.tinted),
        amount,
    );
    taker.join(
        sloshed,
        (
            giver.packing.as_ref(),
            parcel.turbid.as_ref(),
            parcel.amount / receiver.scale,
        ),
        (time, amount),
    );
}

/// Whether `newer` left right after `older` and lies near enough to it for the stream to run
/// between them, no further than `JUMP` times the way the faster of them moves in a step.
fn joined(newer: &Parcel, older: &Parcel) -> bool {
    let speed = libm::fmaximum_num(
        libm::hypot(newer.velocity.x, newer.velocity.y),
        libm::hypot(older.velocity.x, older.velocity.y),
    );
    newer.tick == older.tick + 1 && newer.position.distance(older.position) <= JUMP * speed * STEP
}

/// Centre and width of the stream through `chain`, newest first, at `STREAM_POINTS` points spread
/// evenly along it, absent when it is empty. Every point within a stretch of a break between
/// parcels that are not joined is broken and has no width, so nothing shows across the break and
/// the stream tapers to it from each side. The others share the one width at which the band holds
/// the area in flight, and the centre is smoothed along the stream.
fn spine<'p>(chain: impl Iterator<Item = &'p Parcel>) -> Option<Vec<(Point, f64)>> {
    let chain: Vec<&Parcel> = chain.collect();
    let last = chain.len().checked_sub(1)?;
    let mut lengths = Vec::with_capacity(chain.len());
    let mut length = 0.0;
    lengths.push(length);
    for pair in chain.windows(2) {
        length += pair[0].position.distance(pair[1].position);
        lengths.push(length);
    }
    let spacing = length / f64::from(STREAM_POINTS - 1);
    let broken: Vec<bool> = (0..STREAM_POINTS)
        .map(|index| {
            let at = spacing * f64::from(index);
            chain.windows(2).enumerate().any(|(newer, pair)| {
                lengths[newer] < at + spacing
                    && lengths[newer + 1] > at - spacing
                    && !joined(pair[0], pair[1])
            })
        })
        .collect();
    let mut segment = 0;
    let centres: Vec<Point> = (0..STREAM_POINTS)
        .map(|index| {
            if last == 0 {
                return chain[0].position;
            }
            let at = spacing * f64::from(index);
            while segment + 1 < last && lengths[segment + 1] < at {
                segment += 1;
            }
            let span = lengths[segment + 1] - lengths[segment];
            let fraction = ((at - lengths[segment]) / libm::fmaximum_num(span, f64::MIN_POSITIVE))
                .clamp(0.0, 1.0);
            between(
                chain[segment].position,
                chain[segment + 1].position,
                fraction,
            )
        })
        .collect();
    let end = centres.len() - 1;
    let shown: f64 = broken
        .iter()
        .enumerate()
        .filter(|&(_, &broken)| !broken)
        .map(|(index, _)| {
            if index == 0 || index == end {
                spacing / 2.0
            } else {
                spacing
            }
        })
        .sum();
    let width = if shown > 0.0 {
        chain.iter().map(|parcel| parcel.amount).sum::<f64>() / shown
    } else {
        0.0
    };
    Some(
        smoothed(&centres, &broken)
            .into_iter()
            .zip(broken)
            .map(|(centre, broken)| (centre, if broken { 0.0 } else { width }))
            .collect(),
    )
}

/// `centres` evenly spread along a spine, each inner one pulled towards its neighbours. A `broken`
/// one pulls on none.
fn smoothed(centres: &[Point], broken: &[bool]) -> Vec<Point> {
    let last = centres.len() - 1;
    (0..=last)
        .map(|index| {
            if index == 0 || index == last || broken[index - 1] || broken[index + 1] {
                centres[index]
            } else {
                scaled(
                    plus(
                        plus(centres[index - 1], centres[index + 1]),
                        scaled(centres[index], 2.0),
                    ),
                    0.25,
                )
            }
        })
        .collect()
}

/// Corners of the stream at each instant through the spine `streams` gives it, an instant with
/// none taking the spine of the nearest instant before it with one, or else after it, with no
/// width. Empty when no instant has a spine.
fn outlined(streams: Vec<Option<Vec<(Point, f64)>>>) -> Vec<Vec<Point>> {
    let Some(mut last) = streams.iter().flatten().next().cloned() else {
        return Vec::new();
    };
    streams
        .into_iter()
        .map(|spine| {
            match spine {
                Some(spine) => last = spine,
                None => last.iter_mut().for_each(|(_, width)| *width = 0.0),
            }
            band(&last)
        })
        .collect()
}

/// Corners of a band `spine` runs down the middle of, as wide as it says at each point.
fn band(spine: &[(Point, f64)]) -> Vec<Point> {
    let last = spine.len() - 1;
    let side = |index: usize| {
        let along = minus(
            spine[(index + 1).min(last)].0,
            spine[index.saturating_sub(1)].0,
        );
        let length = libm::hypot(along.x, along.y);
        if length > 1e-9 {
            scaled(
                Point::new(-along.y, along.x),
                spine[index].1 / (2.0 * length),
            )
        } else {
            Point::default()
        }
    };
    (0..=last)
        .map(|index| plus(spine[index].0, side(index)))
        .chain(
            (0..=last)
                .rev()
                .map(|index| minus(spine[index].0, side(index))),
        )
        .collect()
}
