//! Capacitated vehicle path cover with depot-specific endpoint costs.
use crate::Budget;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Trip {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Depot {
    pub capacity: usize,
    pub pull_out: Vec<Option<f64>>,
    pub pull_in: Vec<Option<f64>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    pub from: usize,
    pub to: usize,
    pub cost: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub trips: Vec<Trip>,
    pub depots: Vec<Depot>,
    pub connections: Vec<Connection>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub depot: usize,
    pub return_depot: usize,
    pub trips: Vec<usize>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub routes: Vec<Route>,
}

type Graph = Vec<Vec<(usize, f64)>>;

pub fn validate(p: &Problem) -> Result<(), String> {
    let n = p.trips.len();
    if p.depots.is_empty() {
        return Err("at least one depot is required".into());
    }
    let cost_limit = f64::MAX / (32. * (n.max(1) as f64).powi(3));
    let valid_cost = |c: f64| c.is_finite() && c.abs() <= cost_limit;
    for (i, t) in p.trips.iter().enumerate() {
        if !t.start.is_finite() || !t.end.is_finite() || t.end < t.start {
            return Err(format!("invalid times for trip {i}"));
        }
    }
    for (i, d) in p.depots.iter().enumerate() {
        if d.pull_out.len() != n
            || d.pull_in.len() != n
            || !d
                .pull_out
                .iter()
                .chain(&d.pull_in)
                .flatten()
                .all(|&c| valid_cost(c))
        {
            return Err(format!("invalid endpoint costs for depot {i}"));
        }
    }
    for a in &p.connections {
        let i = p.trips.get(a.from).ok_or("invalid connection origin")?;
        let j = p.trips.get(a.to).ok_or("invalid connection destination")?;
        if i.end > j.start || (i.start, a.from) >= (j.start, a.to) || !valid_cost(a.cost) {
            return Err(format!("invalid connection {} -> {}", a.from, a.to));
        }
    }
    if graph(p)
        .iter()
        .any(|arcs| arcs.windows(2).any(|w| w[0].0 == w[1].0))
    {
        return Err("duplicate connection".into());
    }
    Ok(())
}

fn graph(p: &Problem) -> Graph {
    let mut adj = vec![Vec::new(); p.trips.len()];
    for a in &p.connections {
        adj[a.from].push((a.to, a.cost));
    }
    for arcs in &mut adj {
        arcs.sort_unstable_by_key(|a| a.0);
    }
    adj
}

fn link(adj: &Graph, from: usize, to: usize) -> Option<f64> {
    let arcs = adj.get(from)?;
    arcs.binary_search_by_key(&to, |a| a.0)
        .ok()
        .map(|i| arcs[i].1)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let adj = graph(p);
    let mut used = vec![false; p.trips.len()];
    let mut count = vec![0; p.depots.len()];
    let mut cost = 0.;
    for r in &s.routes {
        let depot = p.depots.get(r.depot).ok_or("unknown depot")?;
        if r.depot != r.return_depot {
            return Err("vehicle must return to its origin depot".into());
        }
        count[r.depot] += 1;
        if count[r.depot] > depot.capacity {
            return Err(format!("depot {} exceeds vehicle capacity", r.depot));
        }
        for &i in &r.trips {
            let covered = used.get_mut(i).ok_or("unknown trip in route")?;
            if std::mem::replace(covered, true) {
                return Err(format!("trip {i} is covered more than once"));
            }
        }
        let first = *r.trips.first().ok_or("empty vehicle route")?;
        let last = *r.trips.last().unwrap();
        cost += depot.pull_out[first].ok_or("missing depot pull-out")?;
        for w in r.trips.windows(2) {
            cost += link(&adj, w[0], w[1]).ok_or("incompatible consecutive trips")?;
        }
        cost += depot.pull_in[last].ok_or("missing depot pull-in")?;
    }
    if used.iter().any(|&v| !v) {
        return Err("uncovered trip".into());
    }
    Ok(cost)
}

/// Minimum-cost rectangular assignment. Infinite entries are disabled.
pub(super) fn assignment(
    rows: usize,
    cols: usize,
    cost: impl Fn(usize, usize) -> f64,
    budget: &mut Budget,
) -> Option<Vec<usize>> {
    if rows > cols {
        return None;
    }
    let mut row_price = vec![0.; rows + 1];
    let mut col_price = vec![0.; cols + 1];
    let mut matched = vec![0; cols + 1];
    let mut previous = vec![0; cols + 1];
    for row in 1..=rows {
        if !budget.tick() {
            return None;
        }
        matched[0] = row;
        let mut col = 0;
        let mut slack = vec![f64::INFINITY; cols + 1];
        let mut seen = vec![false; cols + 1];
        loop {
            if budget.stopped() {
                return None;
            }
            seen[col] = true;
            let current = matched[col];
            let mut step = f64::INFINITY;
            let mut next = 0;
            for k in 1..=cols {
                if seen[k] {
                    continue;
                }
                let reduced = cost(current - 1, k - 1) - row_price[current] - col_price[k];
                if reduced < slack[k] {
                    slack[k] = reduced;
                    previous[k] = col;
                }
                if slack[k] < step {
                    step = slack[k];
                    next = k;
                }
            }
            if !step.is_finite() {
                return None;
            }
            for k in 0..=cols {
                if seen[k] {
                    row_price[matched[k]] += step;
                    col_price[k] -= step;
                } else {
                    slack[k] -= step;
                }
            }
            col = next;
            if matched[col] == 0 {
                break;
            }
        }
        while col != 0 {
            let prior = previous[col];
            matched[col] = matched[prior];
            col = prior;
        }
    }
    let mut output = vec![0; rows];
    for (col, &row) in matched.iter().enumerate().skip(1) {
        if row != 0 {
            output[row - 1] = col - 1;
        }
    }
    Some(output)
}

/// Maximum-cardinality matching of predecessor and successor copies of a DAG.
pub(super) fn path_cover(adj: &[Vec<usize>], budget: &mut Budget) -> Option<Vec<Vec<usize>>> {
    fn augment(
        i: usize,
        adj: &[Vec<usize>],
        predecessor: &mut [Option<usize>],
        seen: &mut [bool],
    ) -> bool {
        for &j in &adj[i] {
            if !seen[j] && predecessor[j].is_none() {
                seen[j] = true;
                predecessor[j] = Some(i);
                return true;
            }
        }
        for &j in &adj[i] {
            if !std::mem::replace(&mut seen[j], true)
                && augment(predecessor[j].unwrap(), adj, predecessor, seen)
            {
                predecessor[j] = Some(i);
                return true;
            }
        }
        false
    }
    let n = adj.len();
    let mut predecessor = vec![None; n];
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by_key(|&i| adj[i].len());
    for i in order {
        if !budget.tick() {
            return None;
        }
        augment(i, adj, &mut predecessor, &mut vec![false; n]);
    }
    let mut successor = vec![None; n];
    for (j, &i) in predecessor.iter().enumerate() {
        if let Some(i) = i {
            successor[i] = Some(j);
        }
    }
    Some(paths(&successor))
}

fn paths(successor: &[Option<usize>]) -> Vec<Vec<usize>> {
    let mut has_predecessor = vec![false; successor.len()];
    for &j in successor.iter().flatten() {
        has_predecessor[j] = true;
    }
    let mut paths = Vec::new();
    for (i, has_pred) in has_predecessor.into_iter().enumerate() {
        if !has_pred {
            let mut path = vec![i];
            while let Some(j) = successor[*path.last().unwrap()] {
                path.push(j);
            }
            paths.push(path);
        }
    }
    paths
}

fn allocate(p: &Problem, paths: Vec<Vec<usize>>, budget: &mut Budget) -> Option<Solution> {
    let slots: Vec<_> = p
        .depots
        .iter()
        .enumerate()
        .flat_map(|(i, d)| std::iter::repeat_n(i, d.capacity.min(paths.len())))
        .collect();
    let endpoint_costs: Vec<Vec<_>> = paths
        .iter()
        .map(|path| {
            p.depots
                .iter()
                .map(|d| {
                    d.pull_out[path[0]]
                        .zip(d.pull_in[*path.last().unwrap()])
                        .map_or(f64::INFINITY, |(a, b)| a + b)
                })
                .collect()
        })
        .collect();
    let assigned = assignment(
        paths.len(),
        slots.len(),
        |i, j| endpoint_costs[i][slots[j]],
        budget,
    )?;
    Some(Solution {
        routes: paths
            .into_iter()
            .zip(assigned)
            .map(|(trips, j)| Route {
                depot: slots[j],
                return_depot: slots[j],
                trips,
            })
            .collect(),
    })
}

fn remember(p: &Problem, s: Solution, best: &mut Option<(f64, Solution)>, budget: &mut Budget) {
    if let Ok(cost) = check(p, &s) {
        if best.as_ref().is_none_or(|(old, _)| cost < *old) {
            budget.record(cost);
            *best = Some((cost, s));
        }
    }
}

fn exhaustive(p: &Problem, adj: &Graph, best: &mut Option<(f64, Solution)>, budget: &mut Budget) {
    struct Search<'a> {
        p: &'a Problem,
        adj: &'a Graph,
        order: Vec<usize>,
        capacity: Vec<usize>,
        routes: Vec<Route>,
        best: &'a mut Option<(f64, Solution)>,
        budget: &'a mut Budget,
    }
    impl Search<'_> {
        fn partition(&mut self, used: usize, cost: f64) {
            if !self.budget.tick() {
                return;
            }
            let Some(first) = self.order.iter().copied().find(|&i| used & (1 << i) == 0) else {
                if self.best.as_ref().is_none_or(|(old, _)| cost < *old) {
                    self.budget.record(cost);
                    *self.best = Some((
                        cost,
                        Solution {
                            routes: self.routes.clone(),
                        },
                    ));
                }
                return;
            };
            for depot in 0..self.capacity.len() {
                if self.capacity[depot] == 0 {
                    continue;
                }
                if let Some(out) = self.p.depots[depot].pull_out[first] {
                    self.capacity[depot] -= 1;
                    self.extend(depot, used | (1 << first), &mut vec![first], cost + out);
                    self.capacity[depot] += 1;
                }
            }
        }

        fn extend(&mut self, depot: usize, used: usize, path: &mut Vec<usize>, cost: f64) {
            if !self.budget.tick() {
                return;
            }
            let last = *path.last().unwrap();
            if let Some(end) = self.p.depots[depot].pull_in[last] {
                self.routes.push(Route {
                    depot,
                    return_depot: depot,
                    trips: path.clone(),
                });
                self.partition(used, cost + end);
                self.routes.pop();
            }
            for &(next, edge) in &self.adj[last] {
                if used & (1 << next) == 0 {
                    path.push(next);
                    self.extend(depot, used | (1 << next), path, cost + edge);
                    path.pop();
                }
            }
        }
    }
    let mut order: Vec<_> = (0..p.trips.len()).collect();
    order.sort_by(|&i, &j| {
        p.trips[i]
            .start
            .partial_cmp(&p.trips[j].start)
            .unwrap()
            .then(i.cmp(&j))
    });
    Search {
        p,
        adj,
        order,
        capacity: p.depots.iter().map(|d| d.capacity).collect(),
        routes: Vec::new(),
        best,
        budget,
    }
    .partition(0, 0.);
}

fn splice(p: &Problem, adj: &Graph, solution: &mut Solution, budget: &mut Budget) {
    for i in 0..solution.routes.len() {
        for j in i + 1..solution.routes.len() {
            if !budget.tick() {
                return;
            }
            let (left, right) = solution.routes.split_at_mut(j);
            let (a, b) = (&mut left[i], &mut right[0]);
            let da = &p.depots[a.depot];
            let db = &p.depots[b.depot];
            let last_a = *a.trips.last().unwrap();
            let last_b = *b.trips.last().unwrap();
            let (Some(in_a), Some(in_b)) = (da.pull_in[last_b], db.pull_in[last_a]) else {
                continue;
            };
            let endpoint_change =
                in_a + in_b - da.pull_in[last_a].unwrap() - db.pull_in[last_b].unwrap();
            let mut best = (0., 0, 0);
            for (x, ax) in a.trips.windows(2).enumerate() {
                for (y, by) in b.trips.windows(2).enumerate() {
                    if let (Some(ab), Some(ba)) = (link(adj, ax[0], by[1]), link(adj, by[0], ax[1]))
                    {
                        let delta = endpoint_change + ab + ba
                            - link(adj, ax[0], ax[1]).unwrap()
                            - link(adj, by[0], by[1]).unwrap();
                        if delta < best.0 {
                            best = (delta, x + 1, y + 1);
                        }
                    }
                }
            }
            if best.0 < -1e-9 {
                let mut tail = a.trips.split_off(best.1);
                a.trips.extend(b.trips.drain(best.2..));
                b.trips.append(&mut tail);
            }
        }
    }
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let n = p.trips.len();
    let adj = graph(p);
    let mut best = start
        .map(|s| check(p, s).map(|c| (c, s.clone())))
        .transpose()?;
    let cheapest = |trip, pull_out| {
        p.depots
            .iter()
            .filter(|d| d.capacity != 0)
            .filter_map(|d| {
                if pull_out {
                    d.pull_out[trip]
                } else {
                    d.pull_in[trip]
                }
            })
            .min_by(f64::total_cmp)
            .unwrap_or(f64::INFINITY)
    };
    let out: Vec<_> = (0..n).map(|i| cheapest(i, true)).collect();
    let incoming: Vec<_> = (0..n).map(|i| cheapest(i, false)).collect();
    let fleet = p.depots.iter().fold(0_usize, |sum, depot| {
        sum.saturating_add(depot.capacity).min(n)
    });
    let penalty = out
        .iter()
        .chain(&incoming)
        .copied()
        .chain(p.connections.iter().map(|a| a.cost))
        .filter(|c| c.is_finite())
        .fold(1_f64, |bound, c| bound.max(c.abs()))
        * (4. * n.max(1) as f64);
    let relaxed_cost = |i: usize, j: usize, cost| {
        let out_cost = if out[j].is_finite() { out[j] } else { penalty };
        let in_cost = if incoming[i].is_finite() {
            incoming[i]
        } else {
            penalty
        };
        cost - out_cost - in_cost
    };
    let mut arcs = Vec::with_capacity(n);
    for (i, edges) in adj.iter().enumerate() {
        if budget.stopped() {
            return Ok(best.map(|(_, s)| s));
        }
        let mut successors: Vec<_> = edges
            .iter()
            .map(|&(j, cost)| (j, relaxed_cost(i, j, cost)))
            .collect();
        successors.sort_by(|a, b| a.1.total_cmp(&b.1));
        arcs.push(successors.into_iter().map(|(j, _)| j).collect());
    }
    if let Some(s) = path_cover(&arcs, budget).and_then(|paths| allocate(p, paths, budget)) {
        remember(p, s, &mut best, budget);
    }
    if best.is_none() && fleet == n {
        if let Some(s) = allocate(p, (0..n).map(|i| vec![i]).collect(), budget) {
            remember(p, s, &mut best, budget);
        }
    }
    if budget.construct_only() && best.is_some() {
        return Ok(best.map(|(_, s)| s));
    }
    if n <= 8 {
        exhaustive(p, &adj, &mut best, budget);
    } else {
        // Independent pull-ins and pull-outs give a minimum-cost path cover
        // relaxation. Assign the actual paths to depot slots before accepting them.
        if let Some(matched) = assignment(
            n,
            n + fleet,
            |i, j| {
                if j >= n {
                    0.
                } else {
                    link(&adj, i, j).map_or(f64::INFINITY, |cost| relaxed_cost(i, j, cost))
                }
            },
            budget,
        ) {
            let successor: Vec<_> = matched.into_iter().map(|j| (j < n).then_some(j)).collect();
            if let Some(s) = allocate(p, paths(&successor), budget) {
                remember(p, s, &mut best, budget);
            }
        }
        for _ in 0..3 {
            if budget.stopped() || (budget.construct_only() && best.is_some()) {
                break;
            }
            let Some((_, mut s)) = best.clone() else {
                break;
            };
            let prior = best.as_ref().unwrap().0;
            splice(p, &adj, &mut s, budget);
            let routes = s.routes.iter().map(|r| r.trips.clone()).collect();
            remember(p, s, &mut best, budget);
            if let Some(s) = allocate(p, routes, budget) {
                remember(p, s, &mut best, budget);
            }
            if best.as_ref().unwrap().0 >= prior {
                break;
            }
        }
    }
    Ok(best.map(|(_, s)| s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(depot: usize, trips: &[usize]) -> Route {
        Route {
            depot,
            return_depot: depot,
            trips: trips.to_vec(),
        }
    }

    #[test]
    fn counts_directional_components_and_rejects_invalid_routes() {
        let p = Problem {
            trips: vec![Trip { start: 0., end: 2. }, Trip { start: 2., end: 4. }],
            depots: vec![
                Depot {
                    capacity: 1,
                    pull_out: vec![Some(2.), Some(3.)],
                    pull_in: vec![Some(4.), Some(5.)],
                },
                Depot {
                    capacity: 1,
                    pull_out: vec![Some(10.), Some(12.)],
                    pull_in: vec![Some(20.), Some(1.)],
                },
            ],
            connections: vec![Connection {
                from: 0,
                to: 1,
                cost: 2.5,
            }],
        };
        validate(&p).unwrap();
        let mut s = Solution {
            routes: vec![route(0, &[0, 1])],
        };
        assert_eq!(check(&p, &s), Ok(9.5));
        s.routes[0].return_depot = 1;
        assert!(check(&p, &s).unwrap_err().contains("origin depot"));
        s.routes = vec![route(0, &[0]), route(0, &[1])];
        assert!(check(&p, &s).unwrap_err().contains("capacity"));
        s.routes = vec![route(0, &[0]), route(1, &[0, 1])];
        assert!(check(&p, &s).unwrap_err().contains("more than once"));
        s.routes = vec![route(0, &[1, 0])];
        assert!(check(&p, &s).unwrap_err().contains("incompatible"));
        s.routes = vec![route(0, &[0])];
        assert!(check(&p, &s).unwrap_err().contains("uncovered"));
    }

    #[test]
    fn matches_exhaustive_permutation_and_cut_reference() {
        fn permute<F: FnMut(&[usize])>(a: &mut [usize], i: usize, visit: &mut F) {
            if i == a.len() {
                visit(a);
            }
            for j in i..a.len() {
                a.swap(i, j);
                permute(a, i + 1, visit);
                a.swap(i, j);
            }
        }
        for mask in 0..64 {
            let mut connections = Vec::new();
            let mut edge = 0;
            for i in 0..4 {
                for j in i + 1..4 {
                    if mask & (1 << edge) != 0 {
                        connections.push(Connection {
                            from: i,
                            to: j,
                            cost: (edge % 4) as f64 - 1.5,
                        });
                    }
                    edge += 1;
                }
            }
            let p = Problem {
                trips: (0..4)
                    .map(|i| Trip {
                        start: i as f64,
                        end: i as f64 + 1.,
                    })
                    .collect(),
                depots: vec![
                    Depot {
                        capacity: 1,
                        pull_out: vec![Some(2.), Some(3.), Some(5.), Some(-1.)],
                        pull_in: vec![Some(2.), None, Some(2.), Some(6.)],
                    },
                    Depot {
                        capacity: 2,
                        pull_out: vec![None, Some(2.), Some(1.), Some(4.)],
                        pull_in: vec![Some(5.), Some(6.), Some(3.), Some(2.)],
                    },
                ],
                connections,
            };
            validate(&p).unwrap();
            let mut reference = f64::INFINITY;
            permute(&mut [0, 1, 2, 3], 0, &mut |order| {
                for cuts in 0..8 {
                    let mut split = Vec::new();
                    let mut begin = 0;
                    for i in 1..=order.len() {
                        if i == order.len() || cuts & (1 << (i - 1)) != 0 {
                            split.push(&order[begin..i]);
                            begin = i;
                        }
                    }
                    for colors in 0..(1 << split.len()) {
                        let s = Solution {
                            routes: split
                                .iter()
                                .enumerate()
                                .map(|(i, trips)| route((colors >> i) & 1, trips))
                                .collect(),
                        };
                        if let Ok(cost) = check(&p, &s) {
                            reference = reference.min(cost);
                        }
                    }
                }
            });
            let s = solve(&p, None, &mut Budget::new(2., 100_000, 3)).unwrap();
            assert_eq!(
                s.map_or(f64::INFINITY, |s| check(&p, &s).unwrap()),
                reference,
                "mask {mask}"
            );
        }
    }
}
