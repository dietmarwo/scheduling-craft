//! Integrated headway selection and fixed-timetable vehicle path cover.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trip {
    pub line: usize,
    pub origin: usize,
    pub destination: usize,
    pub depart: u32,
    pub arrive: u32,
    pub stop: u32,
    pub initial: bool,
    pub terminal: bool,
    pub ideal: f64,
    pub min_gap: f64,
    pub max_gap: f64,
    pub min_dwell: u32,
    pub max_dwell: u32,
    pub depot_dwell: u32,
    pub pull_in: u32,
    pub pull_out: u32,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub trips: Vec<Trip>,
    pub lines: usize,
    pub vehicle_cost: u32,
    pub weight: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub routes: Vec<Vec<usize>>,
}
pub fn validate(p: &Problem) -> Result<(), String> {
    if p.lines == 0 || p.lines > p.trips.len() || !p.weight.is_finite() || p.weight < 0. {
        return Err("invalid patterns or weight".into());
    }
    for t in &p.trips {
        if t.line >= p.lines
            || t.depart >= t.arrive
            || t.stop < t.depart
            || t.stop > t.arrive
            || t.max_dwell < t.min_dwell
            || t.min_gap > t.max_gap
            || ![t.ideal, t.min_gap, t.max_gap]
                .iter()
                .all(|v| v.is_finite() && *v >= 0.)
        {
            return Err("invalid trip or connection bounds".into());
        }
    }
    Ok(())
}
fn link(a: &Trip, b: &Trip) -> Option<i64> {
    let gap = (b.depart as i64) - (a.arrive as i64);
    if a.destination == b.origin {
        return (gap >= a.min_dwell as i64 && gap <= a.max_dwell as i64)
            .then_some(gap - a.min_dwell as i64);
    }
    let drive = a.pull_in as i64 + b.pull_out as i64;
    (gap >= drive + a.depot_dwell as i64).then_some(drive)
}
fn penalty(a: &Trip, b: &Trip) -> Option<f64> {
    let h = b.stop as f64 - a.stop as f64;
    (h > 0. && h >= a.min_gap && h <= a.max_gap).then_some((h - a.ideal).powi(2))
}
fn lines(p: &Problem, ids: impl Iterator<Item = usize>) -> Vec<Vec<usize>> {
    let mut out = vec![vec![]; p.lines];
    for i in ids {
        out[p.trips[i].line].push(i)
    }
    for row in &mut out {
        row.sort_unstable_by_key(|&i| (p.trips[i].stop, i))
    }
    out
}
pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    let mut used = vec![false; p.trips.len()];
    let mut fleet = 0.;
    for r in &s.routes {
        if r.is_empty() {
            return Err("empty route".into());
        }
        for &i in r {
            if i >= used.len() || used[i] {
                return Err("trip index or multiplicity".into());
            }
            used[i] = true
        }
        fleet += p.vehicle_cost as f64
            + p.trips[r[0]].pull_out as f64
            + p.trips[*r.last().unwrap()].pull_in as f64;
        for w in r.windows(2) {
            fleet +=
                link(&p.trips[w[0]], &p.trips[w[1]]).ok_or("illegal vehicle connection")? as f64
        }
    }
    let mut obj = fleet * p.weight;
    for row in lines(p, s.routes.iter().flatten().copied()) {
        if row.is_empty() || !p.trips[row[0]].initial || !p.trips[*row.last().unwrap()].terminal {
            return Err("endpoint window".into());
        }
        for pair in row.windows(2) {
            obj += penalty(&p.trips[pair[0]], &p.trips[pair[1]]).ok_or("headway")?
        }
    }
    Ok(obj)
}
// A shortest path for each line trades timetable penalties against a proxy
// price per operated trip. The true fleet objective is evaluated separately.
fn paths(
    p: &Problem,
    groups: &[Vec<usize>],
    price: f64,
    b: &mut Budget,
) -> Option<Vec<Vec<usize>>> {
    let mut rows = vec![];
    for g in groups {
        let mut v = vec![f64::INFINITY; g.len()];
        let mut parent = vec![usize::MAX; g.len()];
        for (i, &a) in g.iter().enumerate() {
            if !b.tick() {
                return None;
            }
            let t = &p.trips[a];
            if t.initial && v[i] > price {
                v[i] = price;
                parent[i] = usize::MAX
            }
            if !v[i].is_finite() {
                continue;
            }
            for j in i + 1..g.len() {
                let u = &p.trips[g[j]];
                if u.stop as f64 - t.stop as f64 > t.max_gap {
                    break;
                }
                if let Some(c) = penalty(t, u) {
                    let val = v[i] + price + c;
                    if val < v[j] {
                        v[j] = val;
                        parent[j] = i
                    }
                }
            }
        }
        let mut i = (0..g.len())
            .filter(|&i| p.trips[g[i]].terminal && v[i].is_finite())
            .min_by(|&i, &j| v[i].total_cmp(&v[j]))?;
        let mut row = vec![];
        while i != usize::MAX {
            row.push(g[i]);
            i = parent[i]
        }
        row.reverse();
        rows.push(row)
    }
    Some(rows)
}
// A matched link replaces a pull-in, a pull-out and a deployment. Insert
// one left vertex at a time and find the best alternating exchange, which
// can also finish by leaving a previously matched left vertex unmatched.
fn cover(p: &Problem, rows: &[Vec<usize>], b: &mut Budget) -> Option<Solution> {
    let mut ids: Vec<_> = rows.iter().flatten().copied().collect();
    ids.sort_unstable_by_key(|&i| (p.trips[i].depart, i));
    let n = ids.len();
    let mut left = vec![n; n];
    let mut right = vec![n; n];
    let mut value = vec![0i64; n];
    let mut adj = Vec::<Vec<(usize, i64)>>::new();
    let mut edge_count = 0usize;
    for (i, &id) in ids.iter().enumerate() {
        if !b.tick() {
            return None;
        }
        let a = &p.trips[id];
        let mut edges = vec![];
        for (j, &id2) in ids.iter().enumerate().skip(i + 1) {
            let u = &p.trips[id2];
            if let Some(c) = link(a, u) {
                let save = p.vehicle_cost as i64 + a.pull_in as i64 + u.pull_out as i64 - c;
                if save > 0 {
                    edges.push((j, save));
                    edge_count += 1;
                    if edge_count > 4_000_000 {
                        return None;
                    }
                }
            }
        }
        adj.push(edges);
        let mut pred = vec![(n, 0i64); n];
        let mut dist = vec![i64::MIN; n];
        dist[i] = 0;
        let mut queue = VecDeque::from([i]);
        let mut queued = vec![false; n];
        let (mut gain, mut end, mut release) = (0, n, n);
        while let Some(u) = queue.pop_front() {
            if !b.tick() {
                return None;
            }
            queued[u] = false;
            for &(v, w) in &adj[u] {
                let z = right[v];
                let proposal = dist[u] + w;
                if z == n {
                    if proposal > gain {
                        pred[v] = (u, w);
                        gain = proposal;
                        end = v;
                        release = n
                    }
                } else if proposal - value[z] > dist[z] {
                    dist[z] = proposal - value[z];
                    pred[v] = (u, w);
                    if dist[z] > gain {
                        gain = dist[z];
                        end = v;
                        release = z
                    }
                    if !queued[z] {
                        queue.push_back(z);
                        queued[z] = true
                    }
                }
            }
        }
        if release != n {
            left[release] = n;
            value[release] = 0
        }
        while end != n {
            let (u, w) = pred[end];
            let old = left[u];
            left[u] = end;
            right[end] = u;
            value[u] = w;
            end = old;
        }
    }
    let mut routes = vec![];
    for (i, &r) in right.iter().enumerate() {
        if r == n {
            let mut chain = vec![];
            let mut j = i;
            while j != n {
                chain.push(ids[j]);
                j = left[j]
            }
            routes.push(chain)
        }
    }
    Some(Solution { routes })
}
// For a pair of opposing lines, synchronize departures and alternate two
// vehicles across terminals. A DP step must respect both headways and both
// turnarounds. The full cover routine may subsequently choose cheaper links.
fn synchronized(p: &Problem, groups: &[Vec<usize>], b: &mut Budget) -> Option<Vec<Vec<usize>>> {
    let mut out = vec![Vec::new(); p.lines];
    for i in 0..p.lines {
        if !out[i].is_empty() {
            continue;
        }
        let a = &p.trips[*groups[i].first()?];
        let j = (i + 1..p.lines).find(|&j| {
            out[j].is_empty()
                && groups[j].first().is_some_and(|&idx| {
                    let c = &p.trips[idx];
                    c.origin == a.destination && c.destination == a.origin
                })
        })?;
        let mut ids = vec![];
        let mut k = 0;
        for &x in &groups[i] {
            let t = &p.trips[x];
            while k < groups[j].len() && p.trips[groups[j][k]].depart < t.depart {
                k += 1
            }
            if k < groups[j].len() && p.trips[groups[j][k]].depart == t.depart {
                ids.push((x, groups[j][k]))
            }
        }
        let n = ids.len();
        let mut dp = vec![f64::INFINITY; n];
        let mut pred = vec![n; n];
        let mut least = f64::INFINITY;
        let mut end = n;
        for (r, &(x, y)) in ids.iter().enumerate() {
            if !b.tick() {
                return None;
            }
            let (a, c) = (&p.trips[x], &p.trips[y]);
            if a.initial && c.initial {
                let cost = p.weight * (a.pull_out as f64 + c.pull_out as f64);
                if cost < dp[r] {
                    dp[r] = cost;
                    pred[r] = n
                }
            }
            if !dp[r].is_finite() {
                continue;
            }
            if a.terminal && c.terminal {
                let cost = dp[r] + p.weight * (a.pull_in as f64 + c.pull_in as f64);
                if cost < least {
                    least = cost;
                    end = r
                }
            }
            for z in r + 1..n {
                let (u, v) = (&p.trips[ids[z].0], &p.trips[ids[z].1]);
                if u.stop as f64 - a.stop as f64 > a.max_gap {
                    break;
                }
                if let (Some(h1), Some(h2), Some(w1), Some(w2)) =
                    (penalty(a, u), penalty(c, v), link(a, v), link(c, u))
                {
                    let cost = dp[r] + h1 + h2 + p.weight * (w1 + w2) as f64;
                    if cost < dp[z] {
                        dp[z] = cost;
                        pred[z] = r
                    }
                }
            }
        }
        if end == n {
            return None;
        }
        while end != n {
            out[i].push(ids[end].0);
            out[j].push(ids[end].1);
            end = pred[end]
        }
        out[i].reverse();
        out[j].reverse();
    }
    Some(out)
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    b: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let groups = lines(p, 0..p.trips.len());
    let mut best = start.cloned();
    let mut score = if let Some(s) = start {
        check(p, s)?
    } else {
        f64::INFINITY
    };
    let mut rows = vec![];
    if let Some(s) = start {
        rows = lines(p, s.routes.iter().flatten().copied())
    }
    let mut seen = std::collections::HashSet::new();
    for price in [60., 0., 250., 800., 1600., 25., 110., 450., 3200., 6400.] {
        let Some(g) = paths(p, &groups, price * p.weight, b) else {
            break;
        };
        if !seen.insert(g.clone()) {
            continue;
        }
        if best.is_none() {
            let sol = Solution {
                routes: g.iter().flatten().map(|&i| vec![i]).collect(),
            };
            score = check(p, &sol)?;
            b.record(score);
            best = Some(sol);
            rows = g.clone();
        }
        if let Some(sol) = cover(p, &g, b) {
            let v = check(p, &sol)?;
            if v < score {
                b.record(v);
                score = v;
                rows = g;
                best = Some(sol)
            }
        }
        if b.construct_only() {
            return Ok(best);
        }
    }
    if let Some(pair) = synchronized(p, &groups, b) {
        if let Some(sol) = cover(p, &pair, b) {
            let v = check(p, &sol)?;
            if v < score {
                score = v;
                best = Some(sol);
                rows = pair;
                b.record(score)
            }
        }
    }
    if rows.is_empty() {
        return Ok(best);
    }
    // Replacement, removal and insertion. Test the earlier trip's headway
    // on both sides of each splice before rebuilding the vehicle assignment.
    let mut state = b.seed();
    let mut rnd = |n: usize| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((state >> 32) as usize) % n
    };
    for _ in 0..8000 {
        if !b.tick() {
            break;
        }
        let k = rnd(p.lines);
        let r = &rows[k];
        let i = rnd(r.len());
        let kind = rnd(5);
        let hi = if kind == 0 { i } else { i + 1 };
        let prev = i.checked_sub(1).map(|j| &p.trips[r[j]]);
        let next = r.get(hi).map(|&j| &p.trips[j]);
        let mut trial = rows.clone();
        if kind == 1 {
            let ok = match (prev, next) {
                (Some(a), Some(z)) => penalty(a, z).is_some(),
                (None, Some(z)) => z.initial,
                (Some(a), None) => a.terminal,
                _ => false,
            };
            if !ok {
                continue;
            }
            trial[k].remove(i);
        } else {
            let choices: Vec<_> = groups[k]
                .iter()
                .filter(|&&id| {
                    let t = &p.trips[id];
                    id != r[i]
                        && prev.map_or(t.initial, |a| penalty(a, t).is_some())
                        && next.map_or(t.terminal, |z| penalty(t, z).is_some())
                })
                .copied()
                .collect();
            if choices.is_empty() {
                continue;
            }
            trial[k].splice(i..hi, [choices[rnd(choices.len())]]);
        }
        let Some(sol) = cover(p, &trial, b) else {
            break;
        };
        let v = check(p, &sol)?;
        if v < score {
            score = v;
            best = Some(sol);
            rows = trial;
            b.record(score)
        }
    }
    Ok(best)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Problem {
        Problem {
            weight: 1.,
            vehicle_cost: 100,
            lines: 1,
            trips: (0..4)
                .map(|i| Trip {
                    line: 0,
                    origin: i as usize % 2,
                    destination: (i as usize + 1) % 2,
                    depart: 10 * i,
                    arrive: 10 * i + 8,
                    stop: 10 * i + 4,
                    initial: i == 0,
                    terminal: i == 3,
                    ideal: 10.,
                    min_gap: 9.,
                    max_gap: 12.,
                    min_dwell: 2,
                    max_dwell: 3,
                    depot_dwell: 1,
                    pull_in: 2,
                    pull_out: 2,
                })
                .collect(),
        }
    }
    #[test]
    fn turnaround() {
        let mut p = fixture();
        let s = Solution {
            routes: vec![vec![0, 1, 2, 3]],
        };
        assert_eq!(check(&p, &s).unwrap(), 104.);
        p.trips[0].min_dwell = 3;
        assert!(check(&p, &s).is_err());
        p.trips[0].min_dwell = 2;
        p.trips[1].initial = true;
        assert!(check(
            &p,
            &Solution {
                routes: vec![vec![0, 1, 2]]
            }
        )
        .is_err());
        p.trips[0].max_gap = 9.;
        assert!(check(&p, &s).is_err());
    }
    #[test]
    fn enumerate() {
        let mut p = fixture();
        for mask in 0..16 {
            for i in 0..4 {
                p.trips[i].origin = (mask >> i) & 1
            }
            let sol = cover(&p, &[vec![0, 1, 2, 3]], &mut Budget::new(2., 1000, 1)).unwrap();
            let mut min = f64::INFINITY;
            for a in 0..4 {
                for b in 0..4 {
                    for c in 0..4 {
                        let mut routes = vec![vec![0], vec![], vec![], vec![]];
                        for (i, j) in [a, b, c].into_iter().enumerate() {
                            routes[j].push(i + 1)
                        }
                        routes.retain(|r| !r.is_empty());
                        if let Ok(v) = check(&p, &Solution { routes }) {
                            min = min.min(v)
                        }
                    }
                }
            }
            assert_eq!(check(&p, &sol).unwrap(), min)
        }
    }
}
