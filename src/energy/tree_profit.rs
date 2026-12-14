//! Profit maximization on a node-indexed price tree.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const TOL: f64 = 1e-7;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub parent: Option<usize>,
    pub probability: f64,
    pub price: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FuelSegment {
    pub slope: f64,
    pub intercept: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub nodes: Vec<Node>,
    pub min_power: f64,
    pub max_power: f64,
    pub ramp_up: f64,
    pub ramp_down: f64,
    pub min_up: usize,
    pub min_down: usize,
    pub startup_cost: f64,
    pub shutdown_cost: f64,
    pub operating_cost: f64,
    pub variable_cost: f64,
    #[serde(default)]
    pub fuel_segments: Vec<FuelSegment>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    #[serde(default)]
    pub power: f64,
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub startup: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    #[serde(default)]
    pub power: BTreeMap<usize, f64>,
    #[serde(default)]
    pub on: BTreeMap<usize, bool>,
    #[serde(default)]
    pub startup: BTreeMap<usize, bool>,
    #[serde(default)]
    pub defaults: Defaults,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.nodes.is_empty()
        || p.min_up == 0
        || p.min_down == 0
        || p.max_power < p.min_power
        || [
            p.min_power,
            p.max_power,
            p.ramp_up,
            p.ramp_down,
            p.variable_cost,
        ]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.0)
        || [p.startup_cost, p.shutdown_cost, p.operating_cost]
            .iter()
            .any(|v| !v.is_finite())
        || p.fuel_segments
            .iter()
            .any(|s| !s.slope.is_finite() || s.slope < 0.0 || !s.intercept.is_finite())
    {
        return Err("invalid generator parameters or empty tree".into());
    }
    if p.nodes[0].parent.is_some() || (p.nodes[0].probability - 1.0).abs() > TOL {
        return Err("node zero must be the root with probability one".into());
    }

    let mut child_mass = vec![None::<f64>; p.nodes.len()];
    for (i, n) in p.nodes.iter().enumerate() {
        if !n.price.is_finite() || !(0.0..=1.0).contains(&n.probability) {
            return Err(format!("invalid price or probability at node {i}"));
        }
        if i > 0 {
            let parent = n
                .parent
                .filter(|parent| *parent < i)
                .ok_or_else(|| format!("parent must precede node {i}"))?;
            *child_mass[parent].get_or_insert(0.0) += n.probability;
        }
    }
    for (i, mass) in child_mass.into_iter().enumerate() {
        if mass.is_some_and(|v| {
            (v - p.nodes[i].probability).abs() > TOL * p.nodes[i].probability.max(f64::MIN_POSITIVE)
        }) {
            return Err(format!(
                "child probabilities do not sum to node {i}'s probability"
            ));
        }
    }
    Ok(())
}

fn margin(p: &Problem, price: f64, power: f64) -> f64 {
    let fuel = p
        .fuel_segments
        .iter()
        .fold(p.variable_cost * power, |fuel, segment| {
            fuel.max(segment.slope * power + segment.intercept)
        });
    price * power - fuel - p.operating_cost
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let count = p.nodes.len();
    if !s.defaults.power.is_finite()
        || s.power.keys().any(|i| *i >= count)
        || s.on.keys().any(|i| *i >= count)
        || s.startup.keys().any(|i| *i == 0 || *i >= count)
    {
        return Err("invalid sparse defaults or node index".into());
    }
    let mut state = Vec::<(bool, f64, usize)>::with_capacity(count);
    let mut profit = 0.0;
    for (i, n) in p.nodes.iter().enumerate() {
        let on = s.on.get(&i).copied().unwrap_or(s.defaults.on);
        let power = s.power.get(&i).copied().unwrap_or(s.defaults.power);
        let (min, max) = if on {
            (p.min_power, p.max_power)
        } else {
            (0.0, 0.0)
        };
        if !power.is_finite() || power < min - TOL || power > max + TOL {
            return Err(format!("generation bounds violated at node {i}"));
        }
        let mut lock = 0;
        let mut value = if on { margin(p, n.price, power) } else { 0.0 };
        if let Some(parent) = n.parent {
            let (previous_on, previous_power, previous_lock) = state[parent];
            let up = on && !previous_on;
            let down = previous_on && !on;
            if s.startup.get(&i).copied().unwrap_or(s.defaults.startup) != up {
                return Err(format!("startup does not match transition at node {i}"));
            }
            if previous_lock > 0 && previous_on != on {
                return Err(format!("minimum up/down time violated at node {i}"));
            }
            if previous_on
                && on
                && (power - previous_power > p.ramp_up + TOL
                    || previous_power - power > p.ramp_down + TOL)
            {
                return Err(format!("ramp violated on edge {parent} to {i}"));
            }
            lock = if up {
                p.min_up - 1
            } else if down {
                p.min_down - 1
            } else {
                previous_lock.saturating_sub(1)
            };
            value -= if up {
                p.startup_cost
            } else if down {
                p.shutdown_cost
            } else {
                0.0
            };
        }
        state.push((on, power, lock));
        profit += n.probability * value;
    }
    if !profit.is_finite() {
        return Err("nonfinite expected profit".into());
    }
    Ok(profit)
}

fn generation_levels(p: &Problem, divisions: usize) -> Vec<f64> {
    let mut levels = (0..=divisions)
        .map(|i| p.min_power + (p.max_power - p.min_power) * i as f64 / divisions as f64)
        .collect::<Vec<_>>();
    let fuel = std::iter::once((p.variable_cost, 0.0))
        .chain(p.fuel_segments.iter().map(|s| (s.slope, s.intercept)))
        .collect::<Vec<_>>();
    for (i, (a, b)) in fuel.iter().copied().enumerate() {
        for (c, d) in fuel[..i].iter().copied() {
            let point = (d - b) / (a - c);
            if point > p.min_power && point < p.max_power {
                levels.push(point);
            }
        }
    }
    for ramp in [p.ramp_up, p.ramp_down] {
        if ramp > TOL {
            for step in 1..=divisions {
                let d = ramp * step as f64;
                if d < p.max_power - p.min_power {
                    levels.push(p.min_power + d);
                    levels.push(p.max_power - d);
                }
            }
        }
    }
    levels.sort_unstable_by(f64::total_cmp);
    levels.dedup_by(|a, b| (*a - *b).abs() < TOL);
    levels
}

struct States {
    levels: Vec<f64>,
    up: usize,
    down: usize,
    ramp_ranges: Vec<std::ops::Range<usize>>,
}

impl States {
    fn new(p: &Problem, levels: Vec<f64>, depth: usize) -> Self {
        let ramp_ranges = levels
            .iter()
            .map(|power| {
                let first = levels.partition_point(|x| *x < power - p.ramp_down - TOL);
                let end = levels.partition_point(|x| *x <= power + p.ramp_up + TOL);
                first..end
            })
            .collect();
        Self {
            levels,
            up: p.min_up.min(depth),
            down: p.min_down.min(depth),
            ramp_ranges,
        }
    }

    fn count(&self) -> usize {
        self.down + self.up * self.levels.len()
    }

    fn on(&self, level: usize, lock: usize) -> usize {
        self.down + lock * self.levels.len() + level
    }

    fn decode(&self, state: usize) -> (bool, f64, usize) {
        if state < self.down {
            (false, 0.0, state)
        } else {
            let index = state - self.down;
            (
                true,
                self.levels[index % self.levels.len()],
                index / self.levels.len(),
            )
        }
    }
}

#[derive(Default)]
struct Branches {
    children: Vec<usize>,
    offsets: Vec<usize>,
    depth: usize,
}

impl Branches {
    fn build(p: &Problem) -> Self {
        let mut offsets = vec![0; p.nodes.len() + 1];
        let mut depths = vec![1; p.nodes.len()];
        let mut max_depth = 1;
        for (i, n) in p.nodes.iter().enumerate().skip(1) {
            let parent = n.parent.unwrap();
            offsets[parent + 1] += 1;
            depths[i] = depths[parent] + 1;
            max_depth = max_depth.max(depths[i]);
        }
        for i in 1..offsets.len() {
            offsets[i] += offsets[i - 1];
        }
        let mut positions = offsets.clone();
        let mut children = vec![0; p.nodes.len() - 1];
        for (i, n) in p.nodes.iter().enumerate().skip(1) {
            let parent = n.parent.unwrap();
            children[positions[parent]] = i;
            positions[parent] += 1;
        }
        Self {
            children,
            offsets,
            depth: max_depth,
        }
    }
}

// Solve on the generation grid, accumulating child values along the depth-first
// stack and retaining only the selected transitions for reconstruction.
fn tree_policy(
    p: &Problem,
    branches: &Branches,
    states: &States,
    budget: &mut Budget,
) -> Option<Solution> {
    let width = states.count();
    let cells = p.nodes.len().checked_mul(width)?;
    if width > u16::MAX as usize || cells > 65_000_000 {
        return None;
    }

    let mut choices = vec![0u16; cells];
    let mut stack = vec![(0, branches.offsets[0])];
    let mut totals = vec![0.0; width];
    let mut rewards = vec![0.0; states.levels.len()];
    let root_state;
    loop {
        let &(i, child) = stack.last().unwrap();
        if child < branches.offsets[i + 1] {
            stack.last_mut()?.1 += 1;
            let next = branches.children[child];
            stack.push((next, branches.offsets[next]));
            totals.resize(totals.len() + width, 0.0);
            continue;
        }
        if !budget.tick() {
            return None;
        }
        let base = (stack.len() - 1) * width;
        let (ancestor, descendants) = totals.split_at_mut(base);
        let n = &p.nodes[i];
        for (reward, power) in rewards.iter_mut().zip(&states.levels) {
            *reward = n.probability * margin(p, n.price, *power);
        }
        let best_on = |options: std::ops::Range<usize>, lock, mut best: (f64, usize)| {
            for level in options {
                let next = states.on(level, lock);
                let value = rewards[level] + descendants[next];
                if value > best.0 {
                    best = (value, next);
                }
            }
            best
        };
        if i == 0 {
            root_state = best_on(0..states.levels.len(), 0, (descendants[0], 0)).1;
            break;
        }
        let next_choices = &mut choices[i * width..(i + 1) * width];
        let parent = &mut ancestor[base - width..];
        let startup = best_on(
            0..states.levels.len(),
            states.up - 1,
            (f64::NEG_INFINITY, 0),
        );
        for (incoming, answer) in next_choices.iter_mut().enumerate() {
            let best = if incoming < states.down {
                let next = incoming.saturating_sub(1);
                let start_value = startup.0 - n.probability * p.startup_cost;
                if incoming == 0 && start_value > descendants[next] {
                    (start_value, startup.1)
                } else {
                    (descendants[next], next)
                }
            } else {
                let index = incoming - states.down;
                let lock = index / states.levels.len();
                let level = index % states.levels.len();
                let shutdown = if lock == 0 {
                    (
                        descendants[states.down - 1] - n.probability * p.shutdown_cost,
                        states.down - 1,
                    )
                } else {
                    (f64::NEG_INFINITY, 0)
                };
                best_on(
                    states.ramp_ranges[level].clone(),
                    lock.saturating_sub(1),
                    shutdown,
                )
            };
            parent[incoming] += best.0;
            *answer = best.1 as u16;
        }
        totals.truncate(base);
        stack.pop();
    }
    // Recover one decision per node using its parent's selected state.
    let (root_on, root_power, _) = states.decode(root_state);
    let mut result = Solution {
        defaults: Defaults {
            on: root_on,
            power: root_power,
            startup: false,
        },
        ..Solution::default()
    };
    let mut selected = vec![root_state; p.nodes.len()];
    for (i, n) in p.nodes.iter().enumerate().skip(1) {
        let incoming = selected[n.parent.unwrap()];
        let next = choices[i * width + incoming] as usize;
        selected[i] = next;
        let (on, power, _) = states.decode(next);
        if on != root_on {
            result.on.insert(i, on);
        }
        if power != root_power {
            result.power.insert(i, power);
        }
        if on && incoming < states.down {
            result.startup.insert(i, true);
        }
    }
    Some(result)
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let mut best = start.cloned().unwrap_or_default();
    let mut profit = check(p, &best)?;
    let divisions = if p.nodes.len() > 100_000 { 9 } else { 20 };
    let levels = generation_levels(p, divisions);

    // Stationary policies provide a compact feasible witness before grid search.
    let mass: f64 = p.nodes.iter().map(|node| node.probability).sum();
    let revenue: f64 = p
        .nodes
        .iter()
        .map(|node| node.probability * node.price)
        .sum();
    for power in levels.iter().copied() {
        let value = margin(p, revenue / mass, power) * mass;
        if value > profit {
            best = Solution {
                defaults: Defaults {
                    power,
                    on: true,
                    startup: false,
                },
                ..Solution::default()
            };
            profit = value;
        }
    }
    budget.record(-profit);
    if budget.construct_only() || budget.stopped() {
        return Ok(Some(best));
    }
    let branches = Branches::build(p);
    let states = States::new(p, levels, branches.depth);
    if let Some(candidate) = tree_policy(p, &branches, &states, budget) {
        let value = check(p, &candidate)?;
        if value > profit {
            budget.record(-value);
            best = candidate;
        }
    }
    Ok(Some(best))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem() -> Problem {
        Problem {
            nodes: vec![
                Node {
                    parent: None,
                    probability: 1.0,
                    price: 0.0,
                },
                Node {
                    parent: Some(0),
                    probability: 0.25,
                    price: 20.0,
                },
                Node {
                    parent: Some(0),
                    probability: 0.75,
                    price: -20.0,
                },
                Node {
                    parent: Some(1),
                    probability: 0.25,
                    price: 20.0,
                },
                Node {
                    parent: Some(2),
                    probability: 0.75,
                    price: -20.0,
                },
            ],
            min_power: 4.0,
            max_power: 10.0,
            ramp_up: 2.0,
            ramp_down: 2.0,
            min_up: 2,
            min_down: 2,
            startup_cost: 5.0,
            shutdown_cost: 2.0,
            operating_cost: 1.0,
            variable_cost: 3.0,
            fuel_segments: vec![],
        }
    }

    #[test]
    fn optimizes_profit_on_each_branch_and_charges_weighted_startup() {
        let p = problem();
        validate(&p).unwrap();
        let mut budget = Budget::new(3.0, 100, 41);
        let s = solve(&p, None, &mut budget).unwrap().unwrap();
        let expected = (169.0 + 169.0 - 5.0) * 0.25;
        assert!((check(&p, &s).unwrap() - expected).abs() < TOL);
        assert!(s.startup[&1]);
        assert!(!s.on.get(&2).copied().unwrap_or(s.defaults.on));
        let mut illegal = s.clone();
        illegal.on.insert(3, false);
        illegal.power.insert(3, 0.0);
        assert!(check(&p, &illegal).unwrap_err().contains("minimum"));
    }

    #[test]
    fn rejects_unbalanced_tree_and_checks_negative_profit() {
        let mut p = problem();
        let on = Solution {
            defaults: Defaults {
                power: 4.0,
                on: true,
                startup: false,
            },
            ..Solution::default()
        };
        assert!(check(&p, &on).unwrap() < 0.0);
        let mut ramp = on.clone();
        ramp.power.insert(1, 9.0);
        assert!(check(&p, &ramp).unwrap_err().contains("ramp"));
        p.nodes[4].probability -= 0.01;
        assert!(validate(&p).unwrap_err().contains("probabilities"));
    }

    #[test]
    fn charges_shutdown_at_child_probability() {
        let p = problem();
        let mut s = Solution::default();
        s.on.insert(0, true);
        s.power.insert(0, 4.0);
        assert!((check(&p, &s).unwrap() + 15.0).abs() < TOL);
        s.startup.insert(0, true);
        assert!(check(&p, &s).is_err());
    }
}
