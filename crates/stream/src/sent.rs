//! `trace::caustics`, many light paths at a time: from lamps, by way of metal
//! and glass, to what the camera sees.

use crate::eye::{wavelength, Eye, Seen};
use crate::lamps::{ball, choose, Lamps};
use crate::lanes::*;
use crate::{each, inverse_pdf, leave, power, Eight, Follow, Four, Stand, NOTHING, OTHER};
use spectra::*;
use trace::caustics::{lands, members, numbers, Arrival, Walk};
use trace::render::Crop;
use trace::split::Split;

/// Something to aim at.
pub(crate) struct Caster {
    object: u32,
    center: Vec3,
    radius2: f32,
    area: f32,
}

/// What following light from lamps needs to know.
pub(crate) struct Senders<'a> {
    casters: Vec<Caster>,
    split: Split<'a>,
    /** where every path meets the lens when densities are compared */
    middle: [F32; 2],
}

impl<'a> Senders<'a> {
    pub fn of(shot: &trace::render::Shot<'a>) -> Option<Senders<'a>> {
        let split = shot.split?;
        if shot.world.casters().len() > trace::pick::FEW {
            return None;
        }
        let casters = shot
            .world
            .casters()
            .iter()
            .map(|c| Caster {
                object: c.object,
                center: c.center,
                radius2: c.radius2 as f32,
                area: c.area as f32,
            })
            .collect();
        Some(Senders { casters, split, middle: Rng::new(0, 0, 0, 0).pair().map(|v| all(v as f32)) })
    }
}

/// Light paths, a column for every quantity.
struct Sent {
    beta: Four,
    l: Four,
    collapsed: Vec<bool>,
    /// `Split::sent` of the way it set out, once that is known.
    sent: Vec<f32>,
    /// What it met first.
    first: Vec<u32>,
    lamp: Vec<u32>,
    from: Vec<Vec3>,
    throws: Vec<Throw>,
    rays: Vec<Ray>,
    hits: Vec<Hit>,
    objects: Vec<u32>,
}

/// Light on its way to the lens.
struct Glint {
    arrival: Arrival,
    ray: Ray,
}

impl Follow<'_> {
    pub(crate) fn send(
        &self,
        eye: &Eye,
        lamps: &Lamps,
        to: &Senders,
        crop: Crop,
        batch: u64,
        out: &mut Vec<Arrival>,
    ) -> u64 {
        let (world, s) = (self.shot.world, self.shot.s);
        let range = members(s, batch);
        let n = (range.end - range.start) as usize;
        let mut count = 0;
        let (mut p, mut live) = self.begin(lamps, to, range.start, n);
        let (mut order, mut glints) = (Vec::new(), Vec::new());
        for depth in 0..s.max_depth {
            if live.is_empty() {
                break;
            }
            count += live.len() as u64;
            if depth == 0 {
                // Light counts only if it gets to the point it was aimed at.
                live.retain(|&i| !world.occluded(&p.rays[i as usize]));
            } else {
                live.retain(|&i| {
                    let i = i as usize;
                    let Some((h, o)) = world.hit(&p.rays[i]) else { return false };
                    (p.hits[i], p.objects[i]) = (h, o);
                    true
                });
            }
            order.clear();
            order.extend(live.iter().map(|&i| {
                (
                    self.kinds[p.objects[i as usize] as usize] << 1
                        | p.collapsed[i as usize] as u32,
                    i,
                )
            }));
            order.sort_unstable();
            live.clear();
            for group in order.chunk_by(|a, b| a.0 == b.0) {
                let (kind, alone) = (group[0].0 >> 1, group[0].0 & 1 == 1);
                let some: Vec<u32> = group.iter().map(|g| g.1).collect();
                if kind == OTHER {
                    some.iter().for_each(|&i| {
                        if self.sent_alone(lamps, to, crop, depth, i as usize, &mut p, &mut glints)
                        {
                            live.push(i)
                        }
                    });
                    continue;
                }
                for e in some.chunks(LANES).map(Eight::of) {
                    if alone {
                        self.pass::<1>(
                            eye,
                            lamps,
                            to,
                            crop,
                            kind,
                            depth,
                            &e,
                            &mut p,
                            &mut glints,
                            &mut live,
                        )
                    } else {
                        self.pass::<4>(
                            eye,
                            lamps,
                            to,
                            crop,
                            kind,
                            depth,
                            &e,
                            &mut p,
                            &mut glints,
                            &mut live,
                        )
                    }
                }
            }
            count += glints.len() as u64;
            out.extend(glints.drain(..).filter(|g| !world.occluded(&g.ray)).map(|g| g.arrival));
        }
        count
    }

    /// `World::start_light` for `n` paths from number `first` on, short of
    /// checking that they get where they are aimed.
    fn begin(&self, lamps: &Lamps, to: &Senders, first: u64, n: usize) -> (Sent, Vec<u32>) {
        let (world, s) = (self.shot.world, self.shot.s);
        let o = vec3(0.0, 0.0, 0.0);
        let four = || std::array::from_fn(|_| vec![0.0; n]);
        let mut p = Sent {
            beta: four(),
            l: four(),
            collapsed: vec![false; n],
            sent: vec![0.0; n],
            first: vec![NOTHING; n],
            lamp: vec![0; n],
            from: vec![o; n],
            throws: vec![Throw::default(); n],
            rays: vec![Ray { origin: o, dir: o, t_max: 0.0, time: 0.0 }; n],
            hits: vec![Hit { t: 0.0, p: o, ng: o, ns: o, uv: [0.0; 2], time: 0.0 }; n],
            objects: vec![NOTHING; n],
        };
        let mut live = Vec::with_capacity(n);
        let mut rng = numbers(s, first);
        for (i, t) in p.throws.iter_mut().enumerate() {
            let k = first + i as u64;
            if !s.stratified || k as u32 == 0 {
                rng = numbers(s, k)
            } else {
                rng.skip_to(k as u32)
            }
            *t = Throw::of(&rng);
        }
        let (open, shut) = self.shot.camera.shutter();
        let disperses = self.shot.camera.disperses();
        for e in (0..n as u32).collect::<Vec<_>>().chunks(LANES).map(Eight::of) {
            let mut dice = Dice::of(|i| p.throws[e.at[i]]);
            let hero = dice.one();
            let l: [F32; N_LAMBDA] = std::array::from_fn(|j| wavelength(hero, j));
            let time = dice.one().store().0.map(|u| open + (shut - open) * u as f64);
            let begun = lamps.begin(&mut dice);
            let (index, chance) = choose(
                to.casters.len(),
                |k| {
                    let c = &to.casters[k];
                    ball(c.center, c.radius2, 1.0, &begun.p)
                },
                dice.one(),
            );
            let mut throws = dice.store();
            let mut hits =
                [Hit { t: 0.0, p: o, ng: vec3(0.0, 0.0, 1.0), ns: o, uv: [0.0; 2], time: 0.0 };
                    LANES];
            let mut spot = [0.0; LANES];
            for i in each(e.on) {
                let mut rng = throws[i].rng();
                if let Some((h, pdf)) = world.objects[to.casters[index[i]].object as usize]
                    .shape
                    .sample_point(time[i], &mut rng)
                {
                    (hits[i], spot[i]) = (h, pdf as f32);
                }
                throws[i] = Throw::of(&rng);
            }
            let way = V3::of(|i| hits[i].p - begun.p[i]);
            let d2 = way.dot(way);
            let distance = d2.sqrt();
            let dir = way * (all(1.0) / distance);
            let cos = dir.dot(V3::of(|i| lamps.plane(begun.lamp[i])));
            let between = (cos * dir.dot(V3::of(|i| hits[i].ng))).abs() / d2;
            let spot = F32::of(|i| spot[i]);
            let on = M32::from_bits(e.on)
                & all(0.0).lt(spot)
                & all(0.0).lt(between)
                & lamps.sends(&begun.lamp, cos);
            if !on.any() {
                continue;
            }
            let k = between / (begun.pdf * chance * spot);
            let mut beta: [F32; N_LAMBDA] =
                std::array::from_fn(|j| lamps.color(&begun.lamp, &Waves::of(l[j])) * k);
            if disperses {
                beta = std::array::from_fn(|j| {
                    if j == 0 {
                        beta[0] * all(N_LAMBDA as f32)
                    } else {
                        all(0.0)
                    }
                });
            }
            for j in 0..N_LAMBDA {
                e.put(&mut p.beta[j], beta[j], on.bits());
                e.put(&mut p.l[j], if disperses { l[0] } else { l[j] }, on.bits());
            }
            // `World::start_density`, times the number of paths.
            let area = F32::of(|i| to.casters[index[i]].area);
            e.put(
                &mut p.sent,
                all(to.split.light_paths as f32) * begun.pdf * chance / (area * between),
                on.bits(),
            );
            let (dir, distance) = (dir.store(), distance.store().0);
            for i in each(on.bits()) {
                let at = e.at[i];
                (p.collapsed[at], p.lamp[at], p.from[at], p.throws[at], p.objects[at]) = (
                    disperses,
                    begun.lamp[i] as u32,
                    begun.p[i],
                    throws[i],
                    to.casters[index[i]].object,
                );
                p.first[at] = p.objects[at];
                p.hits[at] = Hit { t: distance[i] as f64, ..hits[i] };
                let plane = lamps.plane(begun.lamp[i]);
                let origin =
                    begun.p[i] + plane * trace::world::step(begun.p[i]).copysign(dir[i].dot(plane));
                // Full precision here, so that the ray ends where it should.
                let way = hits[i].p - origin;
                let length = way.length();
                p.rays[at] =
                    Ray { origin, dir: way / length, t_max: length * (1.0 - 1e-6), time: time[i] };
                live.push(at as u32);
            }
        }
        (p, live)
    }

    /// One surface with a kernel, as `Walk::bounce` has it.
    #[allow(clippy::too_many_arguments)]
    fn pass<const W: usize>(
        &self,
        eye: &Eye,
        lamps: &Lamps,
        to: &Senders,
        crop: Crop,
        kind: u32,
        depth: u32,
        e: &Eight,
        p: &mut Sent,
        glints: &mut Vec<Glint>,
        live: &mut Vec<u32>,
    ) {
        let (kernel, focuses) = &self.kernels[kind as usize];
        let (s, zero, one) = (self.shot.s, all(0.0), all(1.0));
        let wo = -V3::of(|i| p.rays[e.at[i]].dir);
        let hits = e.at.map(|at| p.hits[at]);
        let there = kernel.there(
            &self.matter(e, &p.objects),
            hits.each_ref(),
            || e.at.map(|at| Wavelengths(std::array::from_fn(|j| p.l[j][at] as f64))),
            e.on,
        );
        let (ng, ns) = (V3::of(|i| hits[i].ng), there.facing(|i| hits[i].ns));
        let nm: [F32; W] = std::array::from_fn(|j| e.get(&p.l[j]));
        let l = nm.map(Waves::of);
        let mut beta: [F32; W] = std::array::from_fn(|j| e.get(&p.beta[j]));
        let mut dice = Dice::of(|i| p.throws[e.at[i]]);
        let stand = Stand::on(wo, ng, ns);
        let o = stand.basis.local(wo);
        let mut on = M32::from_bits(e.on) & zero.lt(stand.g.abs());

        if !kernel.is_delta() && (!focuses || depth > 0) {
            let from: [Vec3; LANES] = std::array::from_fn(|i| p.hits[e.at[i]].p);
            let time: [f64; LANES] = std::array::from_fn(|i| p.rays[e.at[i]].time);
            let Seen { film, dir: w, distance, weight, ok } =
                eye.connect(&from, &time, dice.pair(), s);
            let i = stand.basis.local(w);
            let mut ok = ok & on & zero.lt(i.z) & stand.agree(w, i);
            if ok.any() {
                let (f, _) = kernel.eval(&there, o, i, &l, ok);
                // Shading normals act on light and on view differently.
                let tilt = (stand.h * w.dot(ng) / (stand.g * w.dot(ns))).abs();
                let mut k = tilt * weight / (distance * distance);
                if *focuses {
                    // What `Split::seen` says of the camera's way here.
                    let (seen, back) =
                        (Stand::on(w, ng, ns), eye.connect(&from, &time, to.middle, s));
                    let i = seen.basis.local(wo);
                    ok = ok & zero.lt(i.z) & seen.agree(wo, i);
                    let (f, pdf) = kernel.eval(&there, seen.basis.local(w), i, &[l[0]], ok);
                    let per_area = back.ok.pick(
                        back.weight * w.dot(ng).abs() / (back.distance * back.distance),
                        zero,
                    );
                    let theirs = all(to.split.samples as f32) * per_area * pdf / stand.g.abs();
                    let ours = e.get(&p.sent);
                    ok = ok & zero.lt(f[0]);
                    k = k * zero.lt(theirs).pick(power(ours, theirs), one);
                }
                let mut value = [zero; 3];
                for j in 0..W {
                    let v = beta[j] * f[j] * k * inverse_pdf(nm[j]) * all(1.0 / N_LAMBDA as f32);
                    for c in 0..3 {
                        value[c] = value[c] + v * self.response[c].at(&l[j]);
                    }
                }
                let (film, value, dir, distance, k) = (
                    film.map(|v| v.store().0),
                    value.map(|v| v.store().0),
                    w.store(),
                    distance.store().0,
                    (f.iter().fold(zero, |m, f| m.max(*f)) * k).store().0,
                );
                for i in each(ok.bits()) {
                    let at = film.map(|v| v[i]);
                    if !(k[i] > 0.0) || !lands(at, s, crop) {
                        continue;
                    }
                    let value = value.map(|v| v[i]);
                    if !value.iter().all(|v| v.is_finite()) {
                        continue;
                    }
                    if *focuses && depth == 1 && self.shot.world.has_glints() {
                        // `World::glint` has no need of these.
                        let (at, ray) = (e.at[i], &p.rays[e.at[i]]);
                        let lamp = p.lamp[at] as usize;
                        if self.shot.world.glint_pdf(
                            p.hits[at].p,
                            p.objects[at],
                            (p.first[at], ray.origin),
                            (lamps.object(lamp), p.from[at], lamps.plane(lamp)),
                            time[i],
                        ) > 0.0
                        {
                            continue;
                        }
                    }
                    glints.push(Glint {
                        arrival: Arrival { at, value },
                        ray: Ray {
                            t_max: distance[i] as f64 * (1.0 - 1e-6),
                            ..leave(&p.hits[e.at[i]], dir[i], time[i])
                        },
                    });
                }
            }
        }
        if !focuses {
            return;
        }

        let mut d = kernel.draw(&there, o, stand.outside, &l, &mut dice, on);
        if let crate::Kernel::Glass { index } = kernel {
            // `Material::squeeze`, taken back out.
            let through = d.i.z.lt(zero);
            for (w, l) in d.weight.iter_mut().zip(&l) {
                let n = index.at(l);
                *w = through.pick(*w * stand.outside.pick(n * n, one / (n * n)), *w);
            }
        }
        let w = stand.basis.world(d.i);
        on = on & d.ok & stand.agree(w, d.i);
        if depth == 0 && !kernel.is_delta() {
            // `Split::sent`: a blurry caster spreads light paths, and camera
            // paths know the lamp.
            let back = Stand::on(w, ng, ns);
            let i = back.basis.local(wo);
            let (_, pdf) = kernel.eval(&there, back.basis.local(w), i, &[l[0]], on & zero.lt(i.z));
            let ok = zero.lt(i.z) & back.agree(wo, i) & zero.lt(pdf);
            let lamp: [usize; LANES] = std::array::from_fn(|i| p.lamp[e.at[i]] as usize);
            let at: [Vec3; LANES] = std::array::from_fn(|i| p.hits[e.at[i]].p);
            let way = V3::of(|i| p.from[e.at[i]] - at[i]);
            let known =
                lamps.density(&lamp, &at, way.dot(way), wo.dot(V3::of(|i| lamps.plane(lamp[i]))));
            let sent = e.get(&p.sent) * ok.pick(pdf / (pdf + known), zero);
            e.put(&mut p.sent, sent, on.bits());
        }
        for j in 0..W {
            beta[j] = beta[j] * d.weight[j];
        }
        let alone = if W > 1 { on & d.split } else { M32::from_bits(0) };
        if alone.any() {
            beta[0] = alone.pick(beta[0] * all(N_LAMBDA as f32), beta[0]);
            for b in &mut beta[1..] {
                *b = alone.pick(zero, *b);
            }
        }
        on = on & zero.lt(beta.iter().fold(zero, |m, b| m.max(*b)));
        if depth >= 4 {
            // Glass can only lose light, so what the last bounce kept is a fair guide.
            let keep = d.weight.iter().fold(zero, |m, b| m.max(*b)).min(all(0.95));
            on = on & dice.one().lt(keep);
            for b in &mut beta {
                *b = *b / keep;
            }
        }
        for j in 0..W {
            e.put(&mut p.beta[j], beta[j], on.bits());
        }
        let (throws, dir) = (dice.store(), w.store());
        for i in each(on.bits()) {
            let at = e.at[i];
            if alone.bits() >> i & 1 == 1 {
                p.collapsed[at] = true;
                for j in 1..N_LAMBDA {
                    p.l[j][at] = p.l[0][at];
                }
            }
            p.throws[at] = throws[i];
            p.rays[at] = leave(&p.hits[at], dir[i], p.rays[at].time);
            live.push(at as u32);
        }
    }

    /// One surface without a kernel. True if the path goes on.
    fn sent_alone(
        &self,
        lamps: &Lamps,
        to: &Senders,
        crop: Crop,
        depth: u32,
        at: usize,
        p: &mut Sent,
        glints: &mut Vec<Glint>,
    ) -> bool {
        let lamp = p.lamp[at] as usize;
        let mut walk = Walk {
            ray: p.rays[at],
            beta: Spectrum(std::array::from_fn(|j| p.beta[j][at] as f64)),
            l: Wavelengths(std::array::from_fn(|j| p.l[j][at] as f64)),
            collapsed: p.collapsed[at],
            lamp: (lamps.object(lamp), p.from[at], lamps.plane(lamp)),
            caster: p.first[at],
            start: (depth > 0).then_some(p.sent[at] as f64),
        };
        let mut rng = p.throws[at].rng();
        let on = walk.bounce(
            self.shot.world,
            to.split,
            self.shot.s,
            crop,
            (p.hits[at], p.objects[at]),
            depth,
            &mut rng,
            &mut |arrival, ray| glints.push(Glint { arrival, ray }),
        );
        for j in 0..N_LAMBDA {
            (p.beta[j][at], p.l[j][at]) = (walk.beta.0[j] as f32, walk.l.0[j] as f32);
        }
        if let (0, Some(sent)) = (depth, walk.start) {
            p.sent[at] = sent as f32;
        }
        (p.rays[at], p.throws[at], p.collapsed[at]) = (walk.ray, Throw::of(&rng), walk.collapsed);
        on
    }
}
