//! Shared flight slots with weather-dependent runway envelopes.
use crate::Budget;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Flight {
    pub origin: usize,
    pub destination: usize,
    pub requested: usize,
    pub duration: usize,
    pub shortest: usize,
    pub longest: usize,
    pub delays: [usize; 2],
    pub costs: [f64; 2],
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Weather {
    pub probability: f64,
    pub condition: Vec<Vec<usize>>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub flights: Vec<Flight>,
    pub displacement: usize,
    pub aircraft: Vec<[usize; 3]>,
    pub passengers: Vec<[usize; 3]>,
    pub envelopes: Vec<Vec<Vec<[f64; 3]>>>,
    pub scenarios: Vec<Weather>,
    pub rho: f64,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub departures: Vec<usize>,
    pub operated: Vec<Vec<[usize; 2]>>,
}
pub fn validate(p: &Problem) -> Result<(), String> {
    let h = p
        .scenarios
        .first()
        .and_then(|s| s.condition.first())
        .map_or(0, Vec::len);
    if h == 0 || p.flights.is_empty() || !(0.0..=1.0).contains(&p.rho) || p.displacement > h {
        return Err("empty or invalid horizon or weight".into());
    }
    for airport in &p.envelopes {
        for c in airport {
            if c.is_empty() || c.iter().flatten().any(|x| !x.is_finite() || *x < 0.) {
                return Err("invalid capacity".into());
            }
        }
    }
    for f in &p.flights {
        if f.origin.max(f.destination) >= p.envelopes.len()
            || f.shortest == 0
            || !(f.shortest..=f.longest).contains(&f.duration)
            || f.longest > h
            || f.requested >= h
            || f.requested + f.duration >= h
            || f.delays.iter().any(|d| *d > h)
            || f.costs.iter().any(|v| !v.is_finite() || *v < 0.)
        {
            return Err("invalid flight".into());
        }
    }
    for &[i, j, t] in p.aircraft.iter().chain(&p.passengers) {
        if i.max(j) >= p.flights.len() || i == j || t > h {
            return Err("invalid connection".into());
        }
    }
    for s in &p.scenarios {
        if !s.probability.is_finite()
            || s.probability < 0.
            || s.condition.len() != p.envelopes.len()
            || s.condition
                .iter()
                .enumerate()
                .any(|(k, v)| v.len() != h || v.iter().any(|x| *x >= p.envelopes[k].len()))
        {
            return Err("invalid weather".into());
        }
    }
    if (p.scenarios.iter().map(|s| s.probability).sum::<f64>() - 1.).abs() > 1e-5 {
        return Err("weather mass".into());
    }
    Ok(())
}
type Counts = Vec<Vec<[usize; 2]>>;
fn counts(s: &Weather) -> Counts {
    s.condition.iter().map(|c| vec![[0, 0]; c.len()]).collect()
}
fn ok(p: &Problem, s: &Weather, used: &Counts, k: usize, t: usize) -> bool {
    let [d, a] = used[k][t];
    p.envelopes[k][s.condition[k][t]]
        .iter()
        .all(|[x, y, z]| *x * d as f64 + *y * a as f64 <= *z + 1e-9)
}
pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    let n = p.flights.len();
    let h = p.scenarios[0].condition[0].len();
    let dep = &s.departures;
    if dep.len() != n || s.operated.len() != p.scenarios.len() {
        return Err("incomplete stages".into());
    }
    let mut cost = 0.;
    for (f, &t) in p.flights.iter().zip(dep) {
        if t >= h || t + f.duration >= h || t.abs_diff(f.requested) > p.displacement {
            return Err("slot displacement".into());
        }
        cost += p.rho * t.abs_diff(f.requested) as f64;
    }
    for &[i, j, lag] in p.aircraft.iter().chain(&p.passengers) {
        if dep[j] < dep[i] + p.flights[i].duration + lag {
            return Err("planned connection".into());
        }
    }
    for (sc, row) in p.scenarios.iter().zip(&s.operated) {
        if row.len() != n {
            return Err("missing operation".into());
        }
        let mut used = counts(sc);
        for (i, &[d, a]) in row.iter().enumerate() {
            let f = &p.flights[i];
            let t = dep[i];
            let u = t + f.duration;
            if d >= h
                || a >= h
                || d < t
                || d > t + f.delays[0]
                || a > u + f.delays[1]
                || a < d + f.shortest
                || a > d + f.longest
            {
                return Err("invalid timing".into());
            }
            used[f.origin][d][0] += 1;
            used[f.destination][a][1] += 1;
            if !ok(p, sc, &used, f.origin, d) || !ok(p, sc, &used, f.destination, a) {
                return Err("airport congestion".into());
            }
            cost += (1. - p.rho)
                * sc.probability
                * ((d - t) as f64 * f.costs[0] + a.saturating_sub(u) as f64 * f.costs[1]);
        }
        for &[i, j, t] in &p.aircraft {
            if row[j][0] < row[i][1] + t {
                return Err("aircraft connection".into());
            }
        }
    }
    if !cost.is_finite() {
        return Err("objective overflow".into());
    }
    Ok(cost)
}
fn construct(p: &Problem, offset: usize, b: &mut Budget) -> Option<Solution> {
    let h = p.scenarios[0].condition[0].len();
    let n = p.flights.len();
    let mut dep: Vec<_> = p
        .flights
        .iter()
        .map(|f| f.requested.saturating_sub(offset))
        .collect();
    for _ in 0..n {
        let mut changed = false;
        for &[i, j, t] in p.aircraft.iter().chain(&p.passengers) {
            let lower = dep[i] + p.flights[i].duration + t;
            if dep[j] < lower {
                if lower > p.flights[j].requested + p.displacement
                    || lower + p.flights[j].duration >= h
                {
                    return None;
                }
                dep[j] = lower;
                changed = true;
            }
        }
        if !changed {
            break;
        }
        if b.stopped() {
            return None;
        }
    }
    let mut pred = vec![vec![]; n];
    for &[i, j, t] in &p.aircraft {
        pred[j].push((i, t))
    }
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by_key(|&i| (dep[i], p.flights[i].delays[0]));
    let mut operated = Vec::new();
    for sc in &p.scenarios {
        let mut used = counts(sc);
        let mut row = vec![[0, 0]; n];
        for &i in &order {
            let f = &p.flights[i];
            let a0 = dep[i] + f.duration;
            let first = pred[i]
                .iter()
                .fold(dep[i], |d, &(j, t)| d.max(row[j][1] + t));
            let mut found = false;
            'slot: for d in first..=(dep[i] + f.delays[0]).min(h - 1) {
                let end = (d + f.longest).min(a0 + f.delays[1]).min(h - 1);
                let lo = d + f.shortest;
                for a in (a0.max(lo)..=end).chain((lo..=end.min(a0.saturating_sub(1))).rev()) {
                    if !b.tick() {
                        return None;
                    }
                    used[f.origin][d][0] += 1;
                    used[f.destination][a][1] += 1;
                    if ok(p, sc, &used, f.origin, d) && ok(p, sc, &used, f.destination, a) {
                        row[i] = [d, a];
                        found = true;
                        break 'slot;
                    }
                    used[f.origin][d][0] -= 1;
                    used[f.destination][a][1] -= 1;
                }
            }
            if !found {
                return None;
            }
        }
        operated.push(row)
    }
    Some(Solution {
        departures: dep,
        operated,
    })
}
pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    b: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = start.cloned();
    let mut cost = start
        .map(|s| check(p, s))
        .transpose()?
        .unwrap_or(f64::INFINITY);
    for shift in 0..=p.displacement {
        if b.stopped() || cost == 0. {
            break;
        }
        if let Some(s) = construct(p, shift, b) {
            let v = check(p, &s)?;
            if v < cost {
                b.record(v);
                best = Some(s);
                cost = v;
                if b.construct_only() {
                    break;
                }
            }
        }
    }
    Ok(best)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn congestion() {
        let p:Problem=serde_json::from_str(r#"{"flights":[{"origin":0,"destination":0,"requested":0,"duration":1,"shortest":1,"longest":1,"delays":[1,1],"costs":[1,1]},{"origin":0,"destination":0,"requested":0,"duration":1,"shortest":1,"longest":1,"delays":[1,1],"costs":[1,1]}],"aircraft":[],"passengers":[],"displacement":0,"rho":0.5,"envelopes":[[[[1,0,1]]]],"scenarios":[{"condition":[[0,0,0]],"probability":1}]}"#).unwrap();
        let mut s = solve(&p, None, &mut Budget::new(1., 100, 41))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s), Ok(1.));
        s.operated[0][1] = [0, 1];
        assert!(check(&p, &s).is_err());
    }
}
