//! Fixed-size departure timetable for a fluid queue with piecewise constant arrivals.
use crate::Budget;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub rates: Vec<f64>,
    pub period: f64,
    pub services: usize,
    pub capacity: f64,
    pub min_gap: f64,
    pub max_gap: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub departures: Vec<f64>,
}
pub fn validate(p: &Problem) -> Result<(), String> {
    let h = p.period * p.rates.len() as f64;
    if p.rates.is_empty()
        || !(1..=100_000).contains(&p.services)
        || !h.is_finite()
        || ![p.period, p.capacity, p.min_gap, p.max_gap]
            .iter()
            .all(|v| v.is_finite() && *v > 0.)
        || p.max_gap < p.min_gap
        || p.rates.iter().any(|&v| !v.is_finite() || v < 0.)
        || !(h * p.rates.iter().sum::<f64>() * p.period).is_finite()
    {
        return Err("invalid demand, capacity or headway".into());
    }
    Ok(())
}
struct Demand<'a> {
    p: &'a Problem,
    prefix: Vec<f64>,
    end: f64,
}
impl<'a> Demand<'a> {
    fn new(p: &'a Problem) -> Self {
        let mut prefix = vec![0.];
        for r in &p.rates {
            prefix.push(prefix.last().unwrap() + p.period * r)
        }
        Self {
            p,
            prefix,
            end: p.period * p.rates.len() as f64,
        }
    }
    fn integral(&self, t: f64) -> f64 {
        let i = ((t / self.p.period) as usize).min(self.p.rates.len() - 1);
        self.prefix[i] + (t - i as f64 * self.p.period) * self.p.rates[i]
    }
}
pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.departures.len() != p.services {
        return Err("service count".into());
    }
    let d = Demand::new(p);
    let (mut last, mut wait, mut total, mut prev) = (0., 0., 0., 0.);
    for (i, &t) in s.departures.iter().chain([&d.end]).enumerate() {
        let gap = t - last;
        if !t.is_finite()
            || t < last
            || (i < p.services && t >= d.end)
            || (i > 0 && i < p.services && (gap < p.min_gap - 1e-9 || gap > p.max_gap + 1e-9))
        {
            return Err("invalid departure or headway".into());
        }
        let now = d.integral(t);
        let new = now - prev;
        total += gap * (wait + 0.5 * new);
        wait = (wait + new - p.capacity).max(0.);
        prev = now;
        last = t;
    }
    Ok(total)
}
#[derive(Clone, Copy)]
struct Label {
    t: f64,
    arr: f64,
    q: f64,
    cost: f64,
    parent: usize,
}
// Labels at an identical departure time can be pruned only if BOTH accumulated
// waiting and residual queue are no larger. The queue transition is monotone.
fn grid(d: &Demand, center: Option<&[f64]>, step: f64, b: &mut Budget) -> Option<Solution> {
    let p = d.p;
    let mut arena = vec![Label {
        t: 0.,
        arr: 0.,
        q: 0.,
        cost: 0.,
        parent: 0,
    }];
    let mut layer = 0..1;
    for i in 0..p.services {
        let begin = arena.len();
        let lo = i as f64 * p.min_gap;
        let hi = d.end - (p.services - i - 1) as f64 * p.min_gap;
        let mut times = if let Some(c) = center {
            let mut points = vec![lo.max(c[i] - 6. * step), hi.min(c[i] + 6. * step)];
            points.extend((-5..=5).map(|j| c[i] + j as f64 * step));
            let edge = (c[i] / p.period).round() * p.period;
            if (edge - c[i]).abs() <= 6. * step {
                points.push(edge)
            }
            points
        } else {
            (0..=((hi - lo) / step).floor() as usize)
                .map(|j| lo + j as f64 * step)
                .collect()
        };
        times.retain(|&v| v >= 0. && v < d.end && v >= lo - 1e-9 && v <= hi + 1e-9);
        times.sort_unstable_by(f64::total_cmp);
        times.dedup();
        let mut start = layer.start;
        for t in times {
            if !b.tick() || arena.len() > 1_000_000 {
                return None;
            }
            let arr = d.integral(t);
            while i > 0 && start < layer.end && arena[start].t < t - p.max_gap - 1e-10 {
                start += 1
            }
            let mut front: Vec<Label> = Vec::new();
            for (j, &old) in arena.iter().enumerate().take(layer.end).skip(start) {
                let gap = t - old.t;
                if i > 0 && gap < p.min_gap - 1e-10 {
                    break;
                }
                let delta = arr - old.arr;
                let q = (old.q + delta - p.capacity).max(0.);
                let cost = old.cost + gap * (old.q + 0.5 * delta);
                if front.iter().any(|l| l.q <= q && l.cost <= cost) {
                    continue;
                }
                front.retain(|l| l.q < q || l.cost < cost);
                front.push(Label {
                    t,
                    arr,
                    q,
                    cost,
                    parent: j,
                });
                if front.len() > 64 {
                    front.sort_unstable_by(|u, v| {
                        (u.cost + (d.end - t) * u.q).total_cmp(&(v.cost + (d.end - t) * v.q))
                    });
                    front.truncate(48)
                }
            }
            arena.extend(front);
        }
        layer = begin..arena.len();
        if layer.is_empty() {
            return None;
        }
    }
    let score = |j: usize| {
        let l = arena[j];
        l.cost + (d.end - l.t) * (l.q + 0.5 * (d.integral(d.end) - l.arr))
    };
    let mut k = layer.min_by(|&u, &v| score(u).total_cmp(&score(v)))?;
    let mut departures = Vec::new();
    while k != 0 {
        departures.push(arena[k].t);
        k = arena[k].parent
    }
    departures.reverse();
    Some(Solution { departures })
}
pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    b: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let d = Demand::new(p);
    let n = p.services as f64;
    if (n - 1.) * p.min_gap >= d.end || !b.tick() {
        return Ok(None);
    }
    let g = (d.end / (n + 1.)).clamp(p.min_gap, p.max_gap);
    let off = (d.end - g * (n - 1.)) * 0.5;
    let mut best = Solution {
        departures: (0..p.services)
            .map(|i| (off + i as f64 * g).min(d.end))
            .collect(),
    };
    let mut cost = check(p, &best)?;
    if let Some(s) = start {
        let v = check(p, s)?;
        if v < cost {
            cost = v;
            best = s.clone()
        }
    }
    b.record(cost);
    if !b.construct_only() {
        let mut step = (d.end / 1500.).max(1.).min(p.period);
        if d.end / step > 2000. {
            step = d.end / 2000.
        }
        for round in 0..18 {
            if b.stopped() {
                break;
            }
            let center = if round == 0 {
                None
            } else {
                Some(best.departures.as_slice())
            };
            if let Some(sol) = grid(&d, center, step, b) {
                let v = check(p, &sol)?;
                if v < cost {
                    cost = v;
                    best = sol;
                    b.record(cost)
                }
            }
            step *= 0.4;
        }
    }
    Ok(Some(best))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn p() -> Problem {
        Problem {
            rates: vec![4., 2.],
            period: 5.,
            capacity: 6.,
            services: 2,
            min_gap: 2.,
            max_gap: 6.,
        }
    }
    #[test]
    fn carry_and_endpoints() {
        let p = p();
        let s = Solution {
            departures: vec![3., 7.],
        };
        // 12 before train one, 12 between trains, 6 after train two.
        assert_eq!(check(&p, &s).unwrap(), 18. + 48. + 45.);
        assert!(check(
            &p,
            &Solution {
                departures: vec![0., 7.]
            }
        )
        .is_err());
        assert!(check(
            &p,
            &Solution {
                departures: vec![0., 2.]
            }
        )
        .is_ok());
    }
    #[test]
    fn enumeration() {
        let p = p();
        let mut min = f64::INFINITY;
        for i in 0..=10 {
            for j in i..=10 {
                if let Ok(v) = check(
                    &p,
                    &Solution {
                        departures: vec![i as f64, j as f64],
                    },
                ) {
                    min = min.min(v)
                }
            }
        }
        let s = grid(&Demand::new(&p), None, 1., &mut Budget::new(1., 500, 0)).unwrap();
        assert_eq!(check(&p, &s).unwrap(), min);
    }
}
