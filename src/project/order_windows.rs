use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const EPS: f64 = 1e-9;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub capacities: Vec<f64>,
    pub overtime_cost: f64,
    pub orders: Vec<Order>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub work: f64,
    pub release: usize,
    pub due: usize,
    pub tardiness_cost: f64,
    pub min_intensity: f64,
    pub max_intensity: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub start: usize,
    pub intensities: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub windows: Vec<Window>,
}

fn lengths(order: &Order, horizon: usize) -> (usize, usize) {
    let first = ((1.0 - EPS) / order.max_intensity).ceil() as usize;
    let last = ((1.0 + EPS) / order.min_intensity).floor() as usize;
    (
        first.max(1),
        last.min(horizon.saturating_sub(order.release)),
    )
}

fn nonnegative(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let horizon = p.capacities.len();
    if horizon == 0 || horizon > 2_000 || p.orders.len() > 10_000 {
        return Err("expected 1–2,000 periods and at most 10,000 orders".into());
    }
    if !nonnegative(p.overtime_cost) || p.capacities.iter().any(|&c| !nonnegative(c)) {
        return Err("overtime cost and capacities must be finite and nonnegative".into());
    }
    let mut max_entries = 0usize;
    for (i, order) in p.orders.iter().enumerate() {
        if !order.work.is_finite()
            || order.work <= 0.0
            || !nonnegative(order.tardiness_cost)
            || !order.min_intensity.is_finite()
            || order.min_intensity <= 0.0
            || !(order.min_intensity..=1.0).contains(&order.max_intensity)
        {
            return Err(format!("invalid numerical data for order {i}"));
        }
        let (min, max) = lengths(order, horizon);
        if min > max {
            return Err(format!("order {i} has no feasible window"));
        }
        max_entries += max;
    }
    let total_work: f64 = p.orders.iter().map(|o| o.work).sum();
    let maximum_tardiness: f64 = p
        .orders
        .iter()
        .map(|o| o.tardiness_cost * horizon as f64)
        .sum();
    if max_entries > 1_000_000 || !(total_work * p.overtime_cost + maximum_tardiness).is_finite() {
        return Err("order windows or total costs exceed supported limits".into());
    }
    Ok(())
}

fn tardiness(order: &Order, start: usize, length: usize) -> f64 {
    (start + length - 1).saturating_sub(order.due) as f64 * order.tardiness_cost
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    if s.windows.len() != p.orders.len() {
        return Err("expected one window per order".into());
    }
    let mut load = vec![0.0; p.capacities.len()];
    let mut cost = 0.0;
    for (i, (order, window)) in p.orders.iter().zip(&s.windows).enumerate() {
        let (min, max) = lengths(order, load.len());
        let len = window.intensities.len();
        if !(min..=max).contains(&len)
            || window.start < order.release
            || window.start > load.len() - len
        {
            return Err(format!("order {i} has an invalid execution window"));
        }
        let mut sum = 0.0;
        for (&fraction, usage) in window
            .intensities
            .iter()
            .zip(&mut load[window.start..window.start + len])
        {
            if !fraction.is_finite()
                || fraction <= 0.0
                || fraction < order.min_intensity - EPS
                || fraction > order.max_intensity + EPS
            {
                return Err(format!("order {i} has an intensity outside its bounds"));
            }
            sum += fraction;
            *usage += order.work * fraction;
        }
        if (sum - 1.0).abs() > EPS {
            return Err(format!("order {i} has total intensity {sum}"));
        }
        cost += tardiness(order, window.start, len);
    }
    cost += p.overtime_cost
        * load
            .iter()
            .zip(&p.capacities)
            .map(|(&usage, &capacity)| (usage - capacity).max(0.0))
            .sum::<f64>();
    cost.is_finite()
        .then_some(cost)
        .ok_or("objective overflow".into())
}

#[derive(Clone, Copy)]
struct Edge {
    to: usize,
    reverse: usize,
    residual: f64,
}

struct Network(Vec<Vec<Edge>>);

impl Network {
    fn edge(&mut self, from: usize, to: usize, capacity: f64) -> usize {
        let index = self.0[from].len();
        let reverse = self.0[to].len();
        self.0[from].push(Edge {
            to,
            reverse,
            residual: capacity,
        });
        self.0[to].push(Edge {
            to: from,
            reverse: index,
            residual: 0.0,
        });
        index
    }

    fn augment(
        &mut self,
        node: usize,
        sink: usize,
        amount: f64,
        level: &[usize],
        cursor: &mut [usize],
    ) -> f64 {
        if node == sink {
            return amount;
        }
        while let Some(&edge) = self.0[node].get(cursor[node]) {
            if edge.residual > 0.0 && level[edge.to] == level[node] + 1 {
                let flow = self.augment(edge.to, sink, amount.min(edge.residual), level, cursor);
                if flow > 0.0 {
                    self.0[node][cursor[node]].residual -= flow;
                    self.0[edge.to][edge.reverse].residual += flow;
                    return flow;
                }
            }
            cursor[node] += 1;
        }
        0.0
    }

    // Before any flow is sent, the positive arcs are layered.
    fn augment_initial(&mut self, source: usize, sink: usize, cursor: &mut [usize]) -> bool {
        while let Some(&supply) = self.0[source].get(cursor[source]) {
            let order = supply.to;
            if supply.residual > 0.0 {
                while let Some(&assignment) = self.0[order].get(cursor[order]) {
                    let period = assignment.to;
                    if assignment.residual > 0.0 && period < source {
                        // Period-to-sink is the last arc. Other positive arcs now
                        // lead back to orders and were inadmissible in the first BFS.
                        let sink_arc = self.0[period].len() - 1;
                        let outlet = self.0[period][sink_arc];
                        if outlet.to == sink && outlet.residual > 0.0 {
                            let flow = supply
                                .residual
                                .min(assignment.residual)
                                .min(outlet.residual);
                            self.0[period][sink_arc].residual -= flow;
                            self.0[sink][outlet.reverse].residual += flow;
                            self.0[order][cursor[order]].residual -= flow;
                            self.0[period][assignment.reverse].residual += flow;
                            self.0[source][cursor[source]].residual -= flow;
                            self.0[order][supply.reverse].residual += flow;
                            return true;
                        }
                    }
                    cursor[order] += 1;
                }
            }
            cursor[source] += 1;
        }
        false
    }

    fn maximize(
        &mut self,
        source: usize,
        sink: usize,
        budget: &Budget,
        scratch: &mut FlowScratch,
    ) -> bool {
        let FlowScratch {
            level,
            cursor,
            queue,
        } = scratch;
        level.resize(self.0.len(), usize::MAX);
        cursor.resize(self.0.len(), 0);
        queue.clear();
        if budget.stopped() {
            return false;
        }
        cursor.fill(0);
        while self.augment_initial(source, sink, cursor) {
            if budget.stopped() {
                return false;
            }
        }
        loop {
            if budget.stopped() {
                return false;
            }
            level.fill(usize::MAX);
            level[source] = 0;
            queue.push_back(source);
            while let Some(at) = queue.pop_front() {
                for edge in &self.0[at] {
                    if edge.residual > 0.0 && level[edge.to] == usize::MAX {
                        level[edge.to] = level[at] + 1;
                        queue.push_back(edge.to);
                    }
                }
            }
            if level[sink] == usize::MAX {
                return true;
            }
            cursor.fill(0);
            while self.augment(source, sink, f64::MAX, level, cursor) > 0.0 {
                if budget.stopped() {
                    return false;
                }
            }
        }
    }
}

#[derive(Default)]
struct FlowScratch {
    level: Vec<usize>,
    cursor: Vec<usize>,
    queue: VecDeque<usize>,
}

struct RegularizeScratch {
    net: Network,
    flow: FlowScratch,
    spare: Vec<f64>,
    arcs: Vec<Vec<usize>>,
}

impl Default for RegularizeScratch {
    fn default() -> Self {
        Self {
            net: Network(Vec::new()),
            flow: FlowScratch::default(),
            spare: Vec::new(),
            arcs: Vec::new(),
        }
    }
}

fn regularize(
    p: &Problem,
    candidate: &mut Solution,
    budget: &Budget,
    scratch: &mut RegularizeScratch,
) {
    if p.overtime_cost == 0.0 || budget.stopped() {
        return;
    }
    let periods = p.capacities.len();
    let orders = p.orders.len();
    let source = orders + periods;
    let sink = source + 1;
    let RegularizeScratch {
        net,
        flow,
        spare,
        arcs,
    } = scratch;
    net.0.resize_with(sink + 1, Vec::new);
    net.0.iter_mut().for_each(Vec::clear);
    spare.clone_from(&p.capacities);
    arcs.resize_with(orders, Vec::new);

    for (order, window) in p.orders.iter().zip(&candidate.windows) {
        let lower = order.min_intensity * order.work;
        for capacity in &mut spare[window.start..window.start + window.intensities.len()] {
            *capacity -= lower;
        }
    }
    // The mandatory lower intensities are fixed. Every extra unit routed
    // into regular capacity avoids exactly one unit of overtime.
    for (i, (order, window)) in p.orders.iter().zip(&candidate.windows).enumerate() {
        let len = window.intensities.len();
        let extra = (1.0 - len as f64 * order.min_intensity).max(0.0) * order.work;
        let limit = (order.max_intensity - order.min_intensity) * order.work;
        if extra > 0.0 {
            net.edge(source, i, extra);
        }
        let order_arcs = &mut arcs[i];
        order_arcs.clear();
        order_arcs.reserve(len);
        for (t, &capacity) in spare.iter().enumerate().skip(window.start).take(len) {
            let arc = if extra > 0.0 && limit > 0.0 && capacity > 0.0 {
                net.edge(i, orders + t, limit)
            } else {
                usize::MAX
            };
            order_arcs.push(arc);
        }
    }
    for (t, &cap) in spare.iter().enumerate() {
        if cap > 0.0 {
            net.edge(orders + t, sink, cap.max(0.0));
        }
    }
    if !net.maximize(source, sink, budget, flow) {
        return;
    }
    for (i, (order, window)) in p.orders.iter().zip(&mut candidate.windows).enumerate() {
        let mut total = 0.0;
        for (&arc, fraction) in arcs[i].iter().zip(&mut window.intensities) {
            let flow = if arc == usize::MAX {
                0.0
            } else {
                let edge = net.0[i][arc];
                net.0[edge.to][edge.reverse].residual
            };
            *fraction = order.min_intensity + flow / order.work;
            total += *fraction;
        }
        let mut unassigned = (1.0 - total).max(0.0);
        // Any unassigned feasible extra capacity now draws overtime.
        for fraction in &mut window.intensities {
            let addition = unassigned.min((order.max_intensity - *fraction).max(0.0));
            *fraction += addition;
            unassigned -= addition;
        }
    }
}

fn reserve(order: &Order, window: &Window, spare: &mut [f64], sign: f64) {
    for (t, &fraction) in window.intensities.iter().enumerate() {
        spare[window.start + t] -= sign * order.work * fraction;
    }
}

fn mixed(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

fn place(p: &Problem, order: &Order, spare: &[f64], key: u64) -> Window {
    let mut lower_prefix = vec![0.0; spare.len() + 1];
    let mut extra_prefix = vec![0.0; spare.len() + 1];
    let (min, max) = lengths(order, spare.len());
    let lower = order.work * order.min_intensity;
    let extra = order.work * (order.max_intensity - order.min_intensity);
    for (t, &capacity) in spare.iter().enumerate().skip(order.release) {
        lower_prefix[t + 1] = lower_prefix[t] + capacity.clamp(0.0, lower);
        extra_prefix[t + 1] = extra_prefix[t] + (capacity - lower).clamp(0.0, extra);
    }
    let mut best = (f64::INFINITY, u64::MAX, order.release, min);
    let mut best_key_ready = true;
    for len in min..=max {
        let needed = (order.work - len as f64 * lower).max(0.0);
        for start in order.release..=spare.len() - len {
            let end = start + len;
            let served = lower_prefix[end] - lower_prefix[start]
                + needed.min(extra_prefix[end] - extra_prefix[start]);
            let cost =
                p.overtime_cost * (order.work - served).max(0.0) + tardiness(order, start, len);
            if cost + EPS < best.0 {
                best = (cost, 0, start, len);
                best_key_ready = false;
            } else if (cost - best.0).abs() <= EPS {
                if !best_key_ready {
                    best.1 = mixed(key ^ ((best.2 as u64) << 32) ^ best.3 as u64);
                    best_key_ready = true;
                }
                let tie = mixed(key ^ ((start as u64) << 32) ^ len as u64);
                if tie < best.1 {
                    best = (cost, tie, start, len);
                }
            }
        }
    }
    let (_, _, start, len) = best;
    let mut periods: Vec<_> = (0..len).collect();
    periods.sort_unstable_by(|&a, &b| spare[start + b].total_cmp(&spare[start + a]));
    let mut intensities = vec![order.min_intensity; len];
    let mut left = (1.0 - len as f64 * order.min_intensity).max(0.0);
    for &t in &periods {
        let free = (spare[start + t] / order.work - order.min_intensity).clamp(0.0, 1.0);
        let add = left
            .min(free)
            .min(order.max_intensity - order.min_intensity);
        intensities[t] += add;
        left -= add;
    }
    for t in periods {
        let add = left.min(order.max_intensity - intensities[t]);
        intensities[t] += add;
        left -= add;
    }
    Window { start, intensities }
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    if !budget.tick() {
        return Ok(None);
    }
    // Unlimited overtime makes the shortest window at release a feasible
    // starting point regardless of the current regular capacity.
    let mut best = start.cloned().unwrap_or_else(|| Solution {
        windows: p
            .orders
            .iter()
            .map(|order| {
                let (length, _) = lengths(order, p.capacities.len());
                Window {
                    start: order.release,
                    intensities: vec![1.0 / length as f64; length],
                }
            })
            .collect(),
    });
    let mut best_cost = check(p, &best)?;
    budget.record(best_cost);
    if budget.construct_only() || p.orders.is_empty() || best_cost <= EPS {
        return Ok(Some(best));
    }

    let mut flow = RegularizeScratch::default();
    let mut index: Vec<_> = (0..p.orders.len()).collect();
    let mut keys = Vec::new();
    let mut candidate = best.clone();
    let mut round = 0u64;
    let mut stale = 0u64;
    while !budget.stopped() && best_cost > EPS {
        let key = mixed(budget.seed().wrapping_add(round));
        if stale >= 5 {
            candidate = best.clone();
        }
        keys.clear();
        keys.extend(p.orders.iter().enumerate().map(|(i, order)| {
            if round == 0 {
                let (len, _) = lengths(order, p.capacities.len());
                let slack = order
                    .due
                    .saturating_add(1)
                    .saturating_sub(order.release + len);
                (slack as u64, i as u64)
            } else {
                (0, mixed(key ^ i as u64))
            }
        }));
        index.sort_unstable_by_key(|&i| keys[i]);
        let mut spare = p.capacities.clone();
        let drop = if round == 0 {
            index.len()
        } else if stale >= 5 {
            1 + (stale as usize % (index.len() / 3 + 1))
        } else {
            0
        };
        let mut fixed = vec![true; index.len()];
        for &i in index.iter().take(drop) {
            fixed[i] = false;
        }
        for (i, (order, window)) in p.orders.iter().zip(&candidate.windows).enumerate() {
            if fixed[i] {
                reserve(order, window, &mut spare, 1.0);
            }
        }
        // Reinsert the removed jobs first so interruption leaves a coherent
        // incumbent. Then move each remaining window once.
        for &i in &index {
            if !budget.tick() {
                break;
            }
            let order = &p.orders[i];
            if fixed[i] {
                reserve(order, &candidate.windows[i], &mut spare, -1.0);
            }
            candidate.windows[i] = place(p, order, &spare, key ^ i as u64);
            reserve(order, &candidate.windows[i], &mut spare, 1.0);
        }
        regularize(p, &mut candidate, budget, &mut flow);
        let cost = check(p, &candidate)?;
        if cost + EPS < best_cost {
            best_cost = cost;
            best = candidate.clone();
            budget.record(cost);
            stale = 0;
        } else {
            stale += 1;
        }
        round += 1;
    }
    Ok(Some(best))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_blocking_flow_leaves_reverse_paths_for_rerouting() {
        let mut net = Network(vec![Vec::new(); 6]);
        let source = 4;
        let sink = 5;
        net.edge(source, 0, 0.75);
        let first = net.edge(0, 2, 0.75);
        let alternate = net.edge(0, 3, 0.5);
        net.edge(source, 1, 0.5);
        let second = net.edge(1, 2, 0.5);
        net.edge(2, sink, 0.75);
        net.edge(3, sink, 0.5);

        assert!(net.maximize(
            source,
            sink,
            &Budget::new(1.0, 100, 17),
            &mut FlowScratch::default(),
        ));
        let flow = |order: usize, arc: usize| {
            let edge = net.0[order][arc];
            net.0[edge.to][edge.reverse].residual
        };
        assert_eq!(flow(0, first), 0.25);
        assert_eq!(flow(0, alternate), 0.5);
        assert_eq!(flow(1, second), 0.5);
    }

    fn example() -> Problem {
        Problem {
            capacities: vec![2.0, 6.0, 3.0],
            overtime_cost: 1.0,
            orders: vec![Order {
                work: 8.0,
                release: 0,
                due: 1,
                tardiness_cost: 5.0,
                min_intensity: 0.25,
                max_intensity: 0.75,
            }],
        }
    }

    #[test]
    fn flow_reuse_discards_previous_arc_order_and_residuals() {
        let mut p = example();
        p.capacities = vec![1.0, 6.0, 1.0, 4.0];
        p.orders.push(p.orders[0].clone());
        let mut scratch = RegularizeScratch::default();
        for round in 0..15 {
            p.overtime_cost = if round % 3 == 2 { 0.0 } else { 1.0 };
            let windows = vec![
                Window {
                    start: round % 3,
                    intensities: vec![0.5, 0.5],
                },
                Window {
                    start: round % 2,
                    intensities: vec![0.25, 0.5, 0.25],
                },
            ];
            let mut candidate = Solution { windows };
            let mut expected = candidate.clone();
            let budget = Budget::new(1.0, (round % 4 != 3) as u64, 41);
            regularize(
                &p,
                &mut expected,
                &budget,
                &mut RegularizeScratch::default(),
            );
            regularize(&p, &mut candidate, &budget, &mut scratch);
            assert_eq!(
                serde_json::to_string(&candidate).unwrap(),
                serde_json::to_string(&expected).unwrap()
            );
            assert_eq!(check(&p, &candidate), check(&p, &expected));
        }
    }

    #[test]
    fn residual_assigns_fractional_intensities() {
        let p = example();
        validate(&p).unwrap();
        let mut budget = Budget::new(1.0, 30, 42);
        let result = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(result.windows[0].start, 0);
        assert!(check(&p, &result).unwrap() < EPS);
    }

    #[test]
    fn rejects_gap_and_wrong_finish() {
        let p = example();
        let mut s = Solution {
            windows: vec![Window {
                start: 0,
                intensities: vec![0.5, 0.0, 0.5],
            }],
        };
        assert!(check(&p, &s).is_err());
        s.windows[0].intensities = vec![0.25, 0.5, 0.25];
        assert_eq!(check(&p, &s).unwrap(), 5.0);
        s.windows[0].start = 1;
        assert!(check(&p, &s).is_err());
    }

    #[test]
    fn exhausted_regular_capacity_preserves_overtime_fill() {
        let mut p = example();
        p.capacities.fill(0.);
        let mut s = Solution {
            windows: vec![Window {
                start: 0,
                intensities: vec![0.5, 0.5],
            }],
        };
        let budget = Budget::new(1.0, 100, 1);
        let mut scratch = RegularizeScratch::default();
        regularize(&p, &mut s, &budget, &mut scratch);
        assert_eq!(s.windows[0].intensities, vec![0.75, 0.25]);
        assert_eq!(check(&p, &s), Ok(8.0));
        p.capacities[1] = 6.0;
        regularize(&p, &mut s, &budget, &mut scratch);
        assert_eq!(s.windows[0].intensities, vec![0.25, 0.75]);
        assert_eq!(check(&p, &s), Ok(2.0));
    }
}
