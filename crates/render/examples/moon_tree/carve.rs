//! carve IN.f32 W H CELL OUT.f32 STEPS K M DIFF AREA0 [FROM FULL STEEPEST]: lets avalanches cut chutes
//! down the real slopes. They cut as streams do (Braun and Willett 2013, implicit) where it is steep;
//! creep rounds, and what stands too steep lets go.
use std::io::Write;
pub fn write(a: &[String]) {
    let g = |i: usize| a[i - 1].parse::<f32>().unwrap();
    let b = std::fs::read(&a[0]).unwrap();
    let (w, hh) = (a[1].parse::<usize>().unwrap(), a[2].parse::<usize>().unwrap());
    let c = g(4);
    let mut h: Vec<f32> =
        b.chunks(4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]])).collect();
    let n = w * hh;
    let (steps, k, m, dif, a0) = (a[5].parse::<usize>().unwrap(), g(7), g(8), g(9), g(10));
    let o = |i: usize, d: f32| a.get(i - 1).map(|v| v.parse::<f32>().unwrap()).unwrap_or(d);
    let (s0, s1, tal) = (o(11, 0.08), o(12, 0.32), o(13, 0.90)); // cutting starts at slope s0, full at s1; nothing stands steeper than tal
    let nb: [(isize, isize, f32); 8] = [
        (1, 0, 1.0),
        (-1, 0, 1.0),
        (0, 1, 1.0),
        (0, -1, 1.0),
        (1, 1, 1.41421),
        (-1, 1, 1.41421),
        (1, -1, 1.41421),
        (-1, -1, 1.41421),
    ];
    let mut seed = 88172645463325252u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / 16777216.0
    };
    let mut rec = vec![0u32; n];
    let mut dist = vec![1f32; n];
    let mut ord: Vec<u32> = Vec::with_capacity(n);
    for _ in 0..steps {
        for y in 0..hh {
            for x in 0..w {
                let i = y * w + x;
                rec[i] = i as u32;
                if x == 0 || y == 0 || x == w - 1 || y == hh - 1 {
                    continue;
                }
                let mut best = 0.0;
                for &(dx, dy, l) in &nb {
                    let j = (i as isize + dx + dy * w as isize) as usize;
                    let q = (h[i] - h[j]) / l;
                    if q > 0.0 {
                        let q = q * (0.55 + 0.9 * rnd());
                        if q > best {
                            best = q;
                            rec[i] = j as u32;
                            dist[i] = l * c;
                        }
                    }
                }
            }
        }
        // from the outlets up
        let mut cnt = vec![0u32; n + 1];
        for i in 0..n {
            if rec[i] != i as u32 {
                cnt[rec[i] as usize + 1] += 1;
            }
        }
        for i in 0..n {
            cnt[i + 1] += cnt[i];
        }
        let mut at = cnt.clone();
        let mut don = vec![0u32; n];
        for i in 0..n {
            let r = rec[i] as usize;
            if r != i {
                don[at[r] as usize] = i as u32;
                at[r] += 1;
            }
        }
        ord.clear();
        for i in 0..n {
            if rec[i] == i as u32 {
                ord.push(i as u32);
            }
        }
        let mut p = 0;
        while p < ord.len() {
            let i = ord[p] as usize;
            p += 1;
            for d in cnt[i]..cnt[i + 1] {
                ord.push(don[d as usize]);
            }
        }
        let mut ar = vec![c * c; n];
        for &i in ord.iter().rev() {
            let r = rec[i as usize] as usize;
            if r != i as usize {
                ar[r] += ar[i as usize];
            }
        }
        for &i in &ord {
            let i = i as usize;
            let r = rec[i] as usize;
            if r == i {
                continue;
            }
            let sl = (h[i] - h[r]) / dist[i];
            if sl <= 0.0 {
                continue;
            }
            let t = ((sl - s0) / (s1 - s0)).clamp(0.0, 1.0);
            let t = t * t * (3.0 - 2.0 * t);
            let q = (ar[i] / a0).min(60.0);
            let e = k * t * q.powf(m) * (q / (1.0 + q));
            let f = e * c / dist[i];
            h[i] = (h[i] + f * h[r]) / (1.0 + f);
        }
        // creep, and slopes that are too steep let go
        for _ in 0..2 {
            let o = h.clone();
            for y in 1..hh - 1 {
                for x in 1..w - 1 {
                    let i = y * w + x;
                    let mut d = 0.0;
                    for &(dx, dy, l) in &nb {
                        let j = (i as isize + dx + dy * w as isize) as usize;
                        let q = (o[j] - o[i]) / (l * c);
                        let qa = q.abs();
                        d += q
                            * (dif * (if qa > 0.25 { 1.0 } else { (qa / 0.25) * (qa / 0.25) })
                                + if qa > tal { 0.12 * c * (qa - tal) / qa } else { 0.0 })
                            / l;
                    }
                    h[i] = o[i] + d;
                }
            }
        }
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(&a[4]).unwrap());
    for v in h {
        f.write_all(&v.to_le_bytes()).unwrap();
    }
}
