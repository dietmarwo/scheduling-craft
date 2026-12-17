//! Deterministic thermal commitment, economic dispatch and independent checking.

use crate::Budget;
use serde::{Deserialize, Serialize};

const TOLERANCE: f64 = 1e-6;
const MAX_VALUE: f64 = 1e12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub generators: Vec<Generator>,
    pub demand: Vec<f64>,
    pub reserve: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Generator {
    pub minimum_output: f64,
    pub maximum_output: f64,
    pub ramp_up: f64,
    pub ramp_down: f64,
    pub startup_limit: f64,
    pub shutdown_limit: f64,
    pub minimum_up: usize,
    pub minimum_down: usize,
    pub initial_duration: i64,
    pub initial_output: f64,
    pub no_load_cost: f64,
    pub production_cost: Vec<ProductionSegment>,
    pub startup_cost: Vec<StartupTier>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductionSegment {
    pub width: f64,
    pub marginal_cost: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartupTier {
    pub maximum_downtime: Option<usize>,
    pub cost: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub online: Vec<Vec<bool>>,
    pub output: Vec<Vec<f64>>,
    pub available: Vec<Vec<f64>>,
}

fn physical(value: f64) -> bool {
    value.is_finite() && (0.0..=MAX_VALUE).contains(&value)
}

fn price(value: f64) -> bool {
    value.is_finite() && value.abs() <= MAX_VALUE
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let periods = p.demand.len();
    if periods == 0 || p.generators.is_empty() || p.reserve.len() != periods {
        return Err(
            "Demand and reserve must describe the same nonempty horizon with a nonempty fleet"
                .into(),
        );
    }
    if p.generators.len().saturating_mul(periods) > 2_000_000 {
        return Err("Unit commitment supports up to two million generator-period pairs".into());
    }
    if !p.demand.iter().chain(&p.reserve).copied().all(physical) {
        return Err("Demand and reserve must be finite nonnegative quantities".into());
    }
    for (i, g) in p.generators.iter().enumerate() {
        if ![
            g.minimum_output,
            g.maximum_output,
            g.ramp_up,
            g.ramp_down,
            g.startup_limit,
            g.shutdown_limit,
            g.initial_output,
        ]
        .into_iter()
        .all(physical)
            || g.minimum_output > g.maximum_output
            || g.initial_duration == 0
            || (g.initial_duration > 0
                && !(g.minimum_output..=g.maximum_output).contains(&g.initial_output))
            || (g.initial_duration < 0 && g.initial_output != 0.0)
            || !price(g.no_load_cost)
        {
            return Err(format!(
                "Generator {i} has invalid operating bounds, costs, or history"
            ));
        }
        if g.production_cost.len() > 128 || g.startup_cost.len() > 128 {
            return Err(format!(
                "Generator {i} exceeds 128 production segments or startup tiers"
            ));
        }
        let mut width = 0.0;
        let mut slope = f64::NEG_INFINITY;
        for segment in &g.production_cost {
            if !physical(segment.width)
                || segment.width == 0.0
                || !price(segment.marginal_cost)
                || segment.marginal_cost < slope
            {
                return Err(format!(
                    "Generator {i} needs positive segment widths and nondecreasing finite slopes"
                ));
            }
            width += segment.width;
            slope = segment.marginal_cost;
        }
        if (width - (g.maximum_output - g.minimum_output)).abs() > TOLERANCE {
            return Err(format!(
                "Generator {i} production widths must cover the complete range above minimum output"
            ));
        }
        let mut previous = 0;
        for (index, tier) in g.startup_cost.iter().enumerate() {
            if !price(tier.cost) {
                return Err(format!("Generator {i} has an invalid startup cost"));
            }
            match tier.maximum_downtime {
                Some(downtime) if downtime > previous && index + 1 < g.startup_cost.len() => {
                    previous = downtime;
                }
                None if index + 1 == g.startup_cost.len() => {}
                _ => {
                    return Err(format!(
                        "Generator {i} needs increasing startup thresholds followed by an unbounded tier"
                    ));
                }
            }
        }
    }
    Ok(())
}

fn startup(g: &Generator, downtime: u64) -> f64 {
    g.startup_cost
        .iter()
        .find(|tier| {
            tier.maximum_downtime
                .is_none_or(|limit| downtime <= limit as u64)
        })
        .map_or(0.0, |tier| tier.cost)
}

fn production(g: &Generator, output: f64) -> f64 {
    let mut remaining = (output - g.minimum_output).max(0.0);
    let mut cost = 0.0;
    for segment in &g.production_cost {
        let amount = remaining.min(segment.width);
        cost += amount * segment.marginal_cost;
        remaining -= amount;
        if remaining == 0.0 {
            break;
        }
    }
    cost
}

fn can_switch(g: &Generator, online: bool, duration: u64) -> bool {
    let minimum = if online { g.minimum_up } else { g.minimum_down };
    duration >= minimum as u64
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    let periods = p.demand.len();
    let fleet = p.generators.len();
    if s.online.len() != fleet || s.output.len() != fleet || s.available.len() != fleet {
        return Err("The witness must have one row per generator".into());
    }
    let mut total_output = vec![0.0; periods];
    let mut total_available = vec![0.0; periods];
    let mut objective = 0.0;
    for (i, g) in p.generators.iter().enumerate() {
        let online = &s.online[i];
        let output = &s.output[i];
        let available = &s.available[i];
        if online.len() != periods || output.len() != periods || available.len() != periods {
            return Err(format!("Generator {i} witness must cover the horizon"));
        }
        let mut last_on = g.initial_duration > 0;
        let mut duration = g.initial_duration.unsigned_abs();
        let mut last_output = g.initial_output;
        for t in 0..periods {
            let on = online[t];
            let actual = output[t];
            let offered = available[t];
            let min = if on { g.minimum_output } else { 0.0 };
            let max = if on { g.maximum_output } else { 0.0 };
            if !actual.is_finite()
                || !offered.is_finite()
                || actual < min - TOLERANCE
                || offered < -TOLERANCE
                || offered > max + TOLERANCE
                || actual > offered + TOLERANCE
            {
                return Err(format!(
                    "Generator {i}, period {t} violates its output or reserve bounds"
                ));
            }
            if last_on != on && !can_switch(g, last_on, duration) {
                return Err(format!(
                    "Generator {i}, period {t} violates its minimum state duration"
                ));
            }
            let ramp_ok = match (last_on, on) {
                (true, true) => {
                    actual - last_output <= g.ramp_up + TOLERANCE
                        && last_output - actual <= g.ramp_down + TOLERANCE
                }
                (false, true) => actual <= g.startup_limit + TOLERANCE,
                (true, false) => last_output <= g.shutdown_limit + TOLERANCE,
                (false, false) => true,
            };
            if !ramp_ok {
                return Err(format!("Generator {i}, period {t} violates a ramp limit"));
            }
            if on {
                objective += g.no_load_cost + production(g, actual);
                if !last_on {
                    objective += startup(g, duration);
                }
            }
            total_output[t] += actual;
            total_available[t] += offered;
            duration = if last_on == on {
                duration.saturating_add(1)
            } else {
                1
            };
            last_on = on;
            last_output = actual;
        }
    }
    for t in 0..periods {
        if (total_output[t] - p.demand[t]).abs() > TOLERANCE {
            return Err(format!("Period {t} violates demand balance"));
        }
        if total_available[t] + TOLERANCE < p.demand[t] + p.reserve[t] {
            return Err(format!("Period {t} violates the reserve requirement"));
        }
    }
    Ok(objective)
}

#[derive(Clone, Copy)]
struct State {
    on: bool,
    duration: u64,
    output: f64,
}

#[derive(Clone, Copy, Default)]
struct Limits {
    lower: f64,
    upper: f64,
}

fn bounds(g: &Generator, state: State) -> Limits {
    if state.on {
        Limits {
            lower: g.minimum_output.max(state.output - g.ramp_down),
            upper: g.maximum_output.min(state.output + g.ramp_up),
        }
    } else {
        Limits {
            lower: g.minimum_output,
            upper: g.maximum_output.min(g.startup_limit),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Aggregate {
    lower: f64,
    upper: f64,
    reserve: f64,
}

impl Aggregate {
    fn add(&mut self, g: &Generator, limits: Limits, sign: f64) {
        self.lower += sign * limits.lower;
        self.upper += sign * limits.upper;
        self.reserve += sign * g.maximum_output;
    }

    fn covers(self, output: f64, reserve: f64) -> bool {
        self.upper + TOLERANCE >= output && self.reserve + TOLERANCE >= reserve
    }
}

#[derive(Clone, Copy)]
struct Strategy {
    margin: f64,
    ordered_dispatch: f64,
    drop_weight: f64,
    ramp_weight: f64,
    lookahead: usize,
    prune: bool,
    protect_ramps: bool,
    shutdown_cost_weight: f64,
    ramp_penalty: f64,
    long_run_merit: bool,
}

fn commitment_score(g: &Generator, state: State, limits: Limits, strategy: Strategy) -> f64 {
    let anticipated = if strategy.long_run_merit {
        g.minimum_output + 0.90 * (g.maximum_output - g.minimum_output)
    } else {
        limits.lower + 0.65 * (limits.upper - limits.lower)
    };
    let fixed_cost = g.no_load_cost
        + if state.on {
            0.0
        } else {
            startup(g, state.duration) / g.minimum_up.max(3) as f64
        };
    (fixed_cost + production(g, anticipated)) / anticipated.max(1.0)
        + strategy.drop_weight * limits.lower / g.maximum_output.max(1.0)
        - strategy.ramp_weight * (g.ramp_up + g.ramp_down) / g.maximum_output.max(1.0)
}

fn next_drop(p: &Problem, t: usize, strategy: Strategy) -> f64 {
    p.demand[t + 1..]
        .iter()
        .take(strategy.lookahead)
        .enumerate()
        .map(|(offset, demand)| ((p.demand[t] - demand) / (offset + 1) as f64).max(0.0))
        .fold(0.0, f64::max)
}

#[derive(Clone, Copy)]
struct DemandAhead {
    maximum: f64,
    drop: f64,
    drop_offset: usize,
    rise: bool,
}

fn demand_ahead(p: &Problem, t: usize, lookahead: usize) -> DemandAhead {
    let demand = p.demand[t];
    let mut result = DemandAhead {
        maximum: demand,
        drop: 0.0,
        drop_offset: 1,
        rise: p.demand.get(t + 1).is_some_and(|&next| next > demand),
    };
    for (i, &next) in p.demand[t + 1..].iter().take(lookahead).enumerate() {
        result.maximum = result.maximum.max(next);
        if next < demand {
            let offset = i + 1;
            let slope = (demand - next) / offset as f64;
            if slope >= result.drop {
                result.drop = slope;
                result.drop_offset = offset;
            }
        }
    }
    result
}

fn demand_table<'a>(
    p: &Problem,
    lookahead: usize,
    cache: &'a mut [Vec<DemandAhead>; 9],
) -> Option<&'a [DemandAhead]> {
    if p.demand.len() > 16_384 {
        return None;
    }
    // A lookahead beyond the cache falls back to the uncached path.
    let table = cache.get_mut(lookahead)?;
    if table.is_empty() {
        table.extend((0..p.demand.len()).map(|t| demand_ahead(p, t, lookahead)));
    }
    Some(table)
}

#[derive(Clone, Copy)]
struct Increment {
    score: f64,
    generator: usize,
    amount: f64,
}

#[allow(clippy::too_many_arguments)]
fn dispatch(
    p: &Problem,
    t: usize,
    states: &[State],
    limits: &[Limits],
    online: &[bool],
    aggregate: Aggregate,
    strategy: Strategy,
    ahead: Option<DemandAhead>,
) -> Vec<f64> {
    let mut output: Vec<_> = limits
        .iter()
        .zip(online)
        .map(|(bounds, &on)| if on { bounds.lower } else { 0.0 })
        .collect();
    let mut missing = (p.demand[t] - aggregate.lower).max(0.0);
    let mut increments = Vec::new();
    let (drop, rise, drop_offset) = if let Some(ahead) = ahead {
        (ahead.drop, ahead.rise, ahead.drop_offset)
    } else {
        let drop = next_drop(p, t, strategy);
        let rise = p
            .demand
            .get(t + 1)
            .is_some_and(|demand| *demand > p.demand[t]);
        let drop_offset = (1..=strategy.lookahead.min(p.demand.len() - t - 1))
            .filter(|&offset| p.demand[t + offset] < p.demand[t])
            .max_by(|&a, &b| {
                ((p.demand[t] - p.demand[t + a]) / a as f64)
                    .total_cmp(&((p.demand[t] - p.demand[t + b]) / b as f64))
            })
            .unwrap_or(1);
        (drop, rise, drop_offset)
    };
    let fraction = if strategy.protect_ramps {
        1.0
    } else {
        strategy.ordered_dispatch * (1.0 - (drop / p.demand[t].max(1.0) * 2.0).min(0.95))
    };
    let share = (1.0 - fraction) * missing / (aggregate.upper - aggregate.lower).max(TOLERANCE);
    for (i, g) in p.generators.iter().enumerate().filter(|(i, _)| online[*i]) {
        let limits = limits[i];
        let pro_rata = ((limits.upper - limits.lower) * share).min(missing);
        output[i] += pro_rata;
        missing -= pro_rata;
        let mut start = g.minimum_output;
        let duration = if states[i].on {
            states[i].duration.saturating_add(1)
        } else {
            1
        };
        let can_stop = can_switch(g, true, duration);
        let safe_until = if strategy.protect_ramps && rise && drop == 0.0 {
            g.maximum_output - g.ramp_up
        } else if strategy.protect_ramps && drop > 0.0 {
            let floor = if duration.saturating_add(drop_offset as u64 - 1) >= g.minimum_up as u64 {
                g.shutdown_limit
            } else {
                g.minimum_output + g.ramp_down
            };
            floor + (drop_offset as f64 - 1.0) * g.ramp_down
        } else if can_stop {
            (g.minimum_output + g.ramp_down).max(g.shutdown_limit)
        } else {
            g.minimum_output + g.ramp_down
        };
        for segment in &g.production_cost {
            let end = start + segment.width;
            let lower = start.max(output[i]);
            let upper = end.min(limits.upper);
            if upper > lower {
                let flexible = (upper.min(safe_until) - lower).max(0.0);
                let penalty = if strategy.protect_ramps && (rise || drop > 0.0) {
                    strategy.ramp_penalty
                } else if drop > 0.0 {
                    strategy.drop_weight * (1.0 + 5.0 * drop / p.demand[t].max(1.0))
                } else {
                    0.0
                };
                if flexible > 0.0 {
                    increments.push(Increment {
                        score: segment.marginal_cost,
                        generator: i,
                        amount: flexible,
                    });
                }
                if upper - lower > flexible {
                    increments.push(Increment {
                        score: segment.marginal_cost + penalty,
                        generator: i,
                        amount: upper - lower - flexible,
                    });
                }
            }
            start = end;
        }
    }
    increments.sort_unstable_by(|a, b| {
        a.score
            .total_cmp(&b.score)
            .then(a.generator.cmp(&b.generator))
    });
    for increment in increments {
        let amount = missing.min(increment.amount);
        output[increment.generator] += amount;
        missing -= amount;
        if missing <= TOLERANCE / 10.0 {
            break;
        }
    }
    if missing > 0.0 {
        for (i, limits) in limits.iter().enumerate().filter(|(i, _)| online[*i]) {
            let amount = (limits.upper - output[i]).max(0.0).min(missing);
            output[i] += amount;
            missing -= amount;
            if missing <= TOLERANCE / 10.0 {
                break;
            }
        }
    }
    output
}

fn construct(
    p: &Problem,
    strategy: Strategy,
    budget: &Budget,
    table: Option<&[DemandAhead]>,
) -> Option<Solution> {
    let fleet = p.generators.len();
    let periods = p.demand.len();
    let mut solution = Solution {
        online: vec![vec![false; periods]; fleet],
        output: vec![vec![0.0; periods]; fleet],
        available: vec![vec![0.0; periods]; fleet],
    };
    let mut states: Vec<_> = p
        .generators
        .iter()
        .map(|g| State {
            on: g.initial_duration > 0,
            duration: g.initial_duration.unsigned_abs(),
            output: g.initial_output,
        })
        .collect();
    let mut online = vec![false; fleet];
    let mut limits = vec![Limits::default(); fleet];
    let mut restarts = Vec::with_capacity(fleet);
    let mut shutdowns = Vec::with_capacity(fleet);
    for t in 0..periods {
        if budget.stopped() {
            return None;
        }
        restarts.clear();
        shutdowns.clear();
        let mut aggregate = Aggregate::default();
        let demand = p.demand[t];
        let need_reserve = demand + p.reserve[t];
        for (i, (g, &state)) in p.generators.iter().zip(&states).enumerate() {
            limits[i] = bounds(g, state);
            online[i] = state.on;
            let can_switch = can_switch(g, state.on, state.duration);
            let score = commitment_score(g, state, limits[i], strategy);
            if state.on {
                let can_stop = can_switch && state.output <= g.shutdown_limit + TOLERANCE;
                if limits[i].upper + TOLERANCE < limits[i].lower {
                    if !can_stop {
                        return None;
                    }
                    online[i] = false;
                } else {
                    aggregate.add(g, limits[i], 1.0);
                    if can_stop {
                        shutdowns.push((i, score));
                    }
                }
            } else if can_switch && limits[i].upper >= limits[i].lower {
                restarts.push((i, score));
            }
        }
        // Shut down enough eligible generators to meet the current minimum load.
        if aggregate.lower > demand + TOLERANCE {
            shutdowns.sort_unstable_by(|&(a, score_a), &(b, score_b)| {
                let rank = |i: usize, score: f64| {
                    limits[i].lower / limits[i].upper.max(1.0)
                        + strategy.shutdown_cost_weight * score
                };
                rank(b, score_b)
                    .total_cmp(&rank(a, score_a))
                    .then(a.cmp(&b))
            });
            for &(i, _) in &shutdowns {
                online[i] = false;
                aggregate.add(&p.generators[i], limits[i], -1.0);
                if aggregate.lower <= demand + TOLERANCE {
                    break;
                }
            }
        }
        if aggregate.lower > demand + TOLERANCE {
            return None;
        }
        let ahead = table.map(|table| table[t]);
        let soon = ahead.map_or_else(
            || {
                p.demand[t + 1..]
                    .iter()
                    .take(strategy.lookahead)
                    .copied()
                    .fold(demand, |maximum, demand| maximum.max(demand))
            },
            |entry| entry.maximum,
        );
        let target =
            demand + (soon - demand).min(demand * strategy.margin) + demand * strategy.margin;
        let target_reserve = need_reserve.max(target);
        if !aggregate.covers(target, target_reserve) {
            restarts.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            for &(i, _) in &restarts {
                if aggregate.lower + limits[i].lower <= demand + TOLERANCE {
                    online[i] = true;
                    aggregate.add(&p.generators[i], limits[i], 1.0);
                    if aggregate.covers(target, target_reserve) {
                        break;
                    }
                }
            }
            // The original dwell time still applies to a unit kept online.
            if !aggregate.covers(demand, need_reserve) {
                for &(i, _) in shutdowns.iter().rev() {
                    if !online[i] && aggregate.lower + limits[i].lower <= demand + TOLERANCE {
                        online[i] = true;
                        aggregate.add(&p.generators[i], limits[i], 1.0);
                        if aggregate.covers(demand, need_reserve) {
                            break;
                        }
                    }
                }
            }
        } else if strategy.prune {
            shutdowns.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            for &(i, _) in &shutdowns {
                if !online[i] {
                    continue;
                }
                let mut reduced = aggregate;
                reduced.add(&p.generators[i], limits[i], -1.0);
                let future_low = (demand
                    - ahead.map_or_else(|| next_drop(p, t, strategy), |entry| entry.drop))
                .max(0.0);
                if reduced.covers(target, target_reserve)
                    && (aggregate.lower > future_low || p.generators[i].no_load_cost > 0.0)
                {
                    aggregate = reduced;
                    online[i] = false;
                }
            }
        }
        if !aggregate.covers(demand, need_reserve) {
            return None;
        }
        let output = dispatch(p, t, &states, &limits, &online, aggregate, strategy, ahead);
        for i in 0..fleet {
            let previous = states[i];
            let on = online[i];
            states[i] = State {
                on,
                duration: if on == previous.on {
                    previous.duration.saturating_add(1)
                } else {
                    1
                },
                output: output[i],
            };
            solution.online[i][t] = on;
            solution.output[i][t] = output[i];
            if on {
                solution.available[i][t] = p.generators[i].maximum_output;
            }
        }
    }
    Some(solution)
}

fn strategy(attempt: usize, seed: u64) -> Strategy {
    // Try stable high-headroom dispatch early, then trade headroom against cost.
    let margins = [0.08, 0.04, 0.12, 0.0, 0.02, 0.06, 0.18, 0.26];
    let variant = (attempt / margins.len() + seed as usize % 4) % 8;
    Strategy {
        margin: if attempt == 0 {
            0.04
        } else {
            margins[attempt % margins.len()]
        },
        ordered_dispatch: [0.2, 0.0, 0.7, 0.45, 0.9, 1.0, 0.55, 0.0][variant],
        drop_weight: [25.0, 70.0, 100.0, 60.0, 15.0, 0.0, 120.0, 5.0][variant],
        ramp_weight: [35.0, 60.0, 5.0, 25.0, 0.0, 0.0, 80.0, 65.0][variant],
        lookahead: [2, 3, 3, 2, 1, 0, 4, 3][variant],
        prune: variant != 7,
        protect_ramps: !(12..48).contains(&attempt),
        shutdown_cost_weight: 0.001,
        ramp_penalty: 1e6,
        long_run_merit: false,
    }
}

fn economic_strategy(attempt: usize, seed: u64) -> Strategy {
    let mut generator = seed.wrapping_add((attempt as u64).wrapping_mul(0x9e3779b97f4a7c15));
    generator = (generator ^ generator >> 30).wrapping_mul(0xbf58476d1ce4e5b9);
    generator = (generator ^ generator >> 27).wrapping_mul(0x94d049bb133111eb);
    generator ^= generator >> 31;
    let pick = |shift: u32| ((generator >> shift) & 7) as usize;
    // One policy budgets headroom explicitly. The other spreads dispatch
    // across online units when forecast load is falling sharply.
    let protect_ramps = attempt.is_multiple_of(2);
    let margin = if protect_ramps {
        [0.08, 0.12, 0.15, 0.15, 0.17, 0.17, 0.20, 0.24][pick(0)]
    } else {
        [0.05, 0.07, 0.08, 0.08, 0.09, 0.10, 0.10, 0.12][pick(0)]
    };
    let drop_weight = if protect_ramps {
        [0.0, 1.0, 3.0, 5.0, 8.0, 12.0, 18.0, 25.0][pick(6)]
    } else {
        [14.0, 18.0, 22.0, 26.0, 29.0, 32.0, 35.0, 40.0][pick(6)]
    };
    Strategy {
        margin,
        ordered_dispatch: [0.55, 0.65, 0.72, 0.79, 0.84, 0.90, 0.95, 1.0][pick(3)],
        drop_weight,
        ramp_weight: [0.0, 0.0, 2.0, 4.0, 7.0, 10.0, 16.0, 28.0][pick(9)],
        lookahead: [3, 4, 5, 5, 6, 7, 8, 8][pick(12)],
        prune: true,
        protect_ramps,
        shutdown_cost_weight: [0.014, 0.020, 0.027, 0.035, 0.05, 0.065, 0.08, 0.11][pick(18)],
        ramp_penalty: [16.0, 19.0, 22.0, 24.0, 26.0, 30.0, 35.0, 45.0][pick(21)],
        long_run_merit: pick(24) > 0,
    }
}

fn redispatch(p: &Problem, solution: &mut Solution, reverse: bool, budget: &Budget) {
    let fleet = p.generators.len();
    let periods = p.demand.len();
    let mut states = vec![
        State {
            on: false,
            duration: 1,
            output: 0.0
        };
        fleet
    ];
    let mut limits = vec![Limits::default(); fleet];
    let mut online = vec![false; fleet];
    let mut merit = strategy(0, 0);
    merit.ordered_dispatch = 1.0;
    merit.lookahead = 0;
    merit.protect_ramps = false;
    for step in 0..periods {
        if budget.stopped() {
            break;
        }
        let t = if reverse { periods - 1 - step } else { step };
        let mut aggregate = Aggregate::default();
        for (i, g) in p.generators.iter().enumerate() {
            online[i] = solution.online[i][t];
            if !online[i] {
                continue;
            }
            states[i].on = if t == 0 {
                g.initial_duration > 0
            } else {
                solution.online[i][t - 1]
            };
            states[i].output = if t == 0 {
                g.initial_output
            } else {
                solution.output[i][t - 1]
            };
            limits[i] = bounds(g, states[i]);
            limits[i].upper = limits[i].upper.min(solution.available[i][t]);
            if t + 1 < periods {
                if solution.online[i][t + 1] {
                    let next = solution.output[i][t + 1];
                    limits[i].lower = limits[i].lower.max(next - g.ramp_up);
                    limits[i].upper = limits[i].upper.min(next + g.ramp_down);
                } else {
                    limits[i].upper = limits[i].upper.min(g.shutdown_limit);
                }
            }
            // Retain the existing point when its rounded value lies on a bound.
            limits[i].lower = limits[i].lower.min(solution.output[i][t]);
            limits[i].upper = limits[i].upper.max(solution.output[i][t]);
            aggregate.add(g, limits[i], 1.0);
        }
        let output = dispatch(p, t, &states, &limits, &online, aggregate, merit, None);
        for (i, power) in output.into_iter().enumerate() {
            solution.output[i][t] = power;
        }
    }
}

#[derive(Clone, Copy)]
struct MeritSegment {
    generator: usize,
    lower: f64,
    upper: f64,
    price: f64,
}

struct Transfer {
    generator: usize,
    period: usize,
    amount: f64,
}

// Give each end of an online-to-online ramp half of its slack. Independently
// redispatched neighbors can then move at the same time without using it twice.
fn transfer_limits(g: &Generator, solution: &Solution, i: usize, t: usize) -> Limits {
    if !solution.online[i][t] {
        return Limits::default();
    }
    let power = solution.output[i][t];
    let mut result = Limits {
        lower: g.minimum_output,
        upper: g.maximum_output,
    };
    if t == 0 && g.initial_duration > 0 {
        result.lower = result.lower.max(g.initial_output - g.ramp_down);
        result.upper = result.upper.min(g.initial_output + g.ramp_up);
    } else if t == 0 || !solution.online[i][t - 1] {
        result.upper = result.upper.min(g.startup_limit);
    } else {
        let previous = solution.output[i][t - 1];
        result.lower = result
            .lower
            .max(power - (g.ramp_down + power - previous) * 0.5);
        result.upper = result
            .upper
            .min(power + (g.ramp_up + previous - power) * 0.5);
    }
    if t + 1 < solution.online[i].len() {
        if solution.online[i][t + 1] {
            let next = solution.output[i][t + 1];
            result.lower = result.lower.max(power - (g.ramp_up + power - next) * 0.5);
            result.upper = result.upper.min(power + (g.ramp_down + next - power) * 0.5);
        } else {
            result.upper = result.upper.min(g.shutdown_limit);
        }
    }
    // A checked starting point may lie within tolerance of a bound.
    result.lower = result.lower.min(power);
    result.upper = result.upper.max(power);
    result
}

fn commitment_cost(g: &Generator, online: &[bool]) -> Option<f64> {
    let mut previous = g.initial_duration > 0;
    let mut duration = g.initial_duration.unsigned_abs();
    let mut cost = 0.0;
    for &on in online {
        if on != previous {
            if !can_switch(g, previous, duration) {
                return None;
            }
            if on {
                cost += startup(g, duration);
            }
            duration = 0;
            previous = on;
        }
        if on {
            cost += g.no_load_cost;
        }
        duration = duration.saturating_add(1);
    }
    Some(cost)
}

// Find a ramp-feasible trajectory within the proposed runs. Each online
// sample starts at its desired output and the two sweeps lower it as needed.
fn project_trajectory(
    g: &Generator,
    online: &[bool],
    original: &[bool],
    old_output: &[f64],
    loading: f64,
    output: &mut [f64],
) -> bool {
    let mut previous_on = g.initial_duration > 0;
    let mut previous = g.initial_output;
    for (t, &on) in online.iter().enumerate() {
        let desired = if original[t] {
            old_output[t]
        } else {
            g.minimum_output + loading * (g.maximum_output - g.minimum_output)
        };
        output[t] = if on {
            desired.min(if previous_on {
                previous + g.ramp_up
            } else {
                g.startup_limit
            })
        } else {
            0.0
        };
        previous_on = on;
        previous = output[t];
    }
    for t in (0..online.len() - 1).rev() {
        if online[t] {
            let upper = if online[t + 1] {
                output[t + 1] + g.ramp_down
            } else {
                g.shutdown_limit
            };
            output[t] = output[t].min(upper);
        }
    }
    let initial_upper = if online[0] {
        output[0] + g.ramp_down
    } else {
        g.shutdown_limit
    };
    g.initial_output <= initial_upper + TOLERANCE
        && output
            .iter()
            .zip(online)
            .all(|(&power, &on)| !on || power + TOLERANCE >= g.minimum_output)
}

struct CommitmentMove {
    generator: usize,
    start: usize,
    end: usize,
    loading: f64,
    old_cost: f64,
}

struct CommitmentSearch {
    merit: Vec<MeritSegment>,
    reserve_slack: Vec<f64>,
    online: Vec<bool>,
    output: Vec<f64>,
    transfers: Vec<Transfer>,
}

impl CommitmentSearch {
    fn new(p: &Problem, solution: &Solution) -> Self {
        let periods = p.demand.len();
        let mut reserve_slack: Vec<_> = p
            .demand
            .iter()
            .zip(&p.reserve)
            .map(|(demand, reserve)| -demand - reserve)
            .collect();
        let mut merit = Vec::new();
        for (i, g) in p.generators.iter().enumerate() {
            for (slack, &on) in reserve_slack.iter_mut().zip(&solution.online[i]) {
                if on {
                    *slack += g.maximum_output;
                }
            }
            let mut lower = g.minimum_output;
            for segment in &g.production_cost {
                let upper = lower + segment.width;
                merit.push(MeritSegment {
                    generator: i,
                    lower,
                    upper,
                    price: segment.marginal_cost,
                });
                lower = upper;
            }
        }
        merit.sort_unstable_by(|a, b| {
            a.price
                .total_cmp(&b.price)
                .then(a.generator.cmp(&b.generator))
        });
        Self {
            merit,
            reserve_slack,
            online: vec![false; periods],
            output: vec![0.0; periods],
            transfers: Vec::new(),
        }
    }

    fn balance(
        &mut self,
        p: &Problem,
        solution: &Solution,
        generator: usize,
        period: usize,
        change: f64,
    ) -> Option<f64> {
        let mut remaining = change.abs();
        let increase = change < 0.0;
        let mut cost = 0.0;
        for slot in 0..self.merit.len() {
            let segment = if increase {
                self.merit[slot]
            } else {
                self.merit[self.merit.len() - 1 - slot]
            };
            let i = segment.generator;
            if i == generator || !solution.online[i][period] {
                continue;
            }
            let power = solution.output[i][period];
            if (increase && power >= segment.upper) || (!increase && power <= segment.lower) {
                continue;
            }
            let bounds = transfer_limits(&p.generators[i], solution, i, period);
            let space = if increase {
                bounds.upper.min(segment.upper) - power.max(segment.lower)
            } else {
                power.min(segment.upper) - bounds.lower.max(segment.lower)
            };
            if space > 0.0 {
                let amount = remaining.min(space);
                let signed = if increase { amount } else { -amount };
                self.transfers.push(Transfer {
                    generator: i,
                    period,
                    amount: signed,
                });
                cost += signed * segment.price;
                remaining -= amount;
                if remaining == 0.0 {
                    return Some(cost);
                }
            }
        }
        (remaining <= TOLERANCE / 100_000.0).then_some(cost)
    }

    fn try_interval(
        &mut self,
        p: &Problem,
        solution: &mut Solution,
        move_: CommitmentMove,
        budget: &mut Budget,
    ) -> bool {
        let CommitmentMove {
            generator: i,
            start,
            end,
            loading,
            old_cost,
        } = move_;
        if !budget.tick() {
            return false;
        }
        let g = &p.generators[i];
        let original = &solution.online[i];
        let enable = !original[start];
        if !enable
            && self.reserve_slack[start..end]
                .iter()
                .any(|&v| v + TOLERANCE < g.maximum_output)
        {
            return false;
        }
        self.online.copy_from_slice(original);
        self.online[start..end].fill(enable);
        let Some(new_cost) = commitment_cost(g, &self.online) else {
            return false;
        };
        let old_output = &solution.output[i];
        if !project_trajectory(
            g,
            &self.online,
            original,
            old_output,
            loading,
            &mut self.output,
        ) {
            return false;
        }
        let mut delta = new_cost - old_cost;
        self.transfers.clear();
        for t in 0..old_output.len() {
            let change = self.output[t] - solution.output[i][t];
            if change.abs() <= TOLERANCE / 100.0 {
                self.output[t] = solution.output[i][t];
                continue;
            }
            if budget.stopped() {
                return false;
            }
            let Some(cost) = self.balance(p, solution, i, t, change) else {
                return false;
            };
            let generation_cost = |on, power| if on { production(g, power) } else { 0.0 };
            delta += cost + generation_cost(self.online[t], self.output[t])
                - generation_cost(solution.online[i][t], solution.output[i][t]);
        }
        if delta >= -TOLERANCE {
            return false;
        }
        for entry in &self.transfers {
            solution.output[entry.generator][entry.period] += entry.amount;
        }
        let reserve_change = if enable {
            g.maximum_output
        } else {
            -g.maximum_output
        };
        for slack in &mut self.reserve_slack[start..end] {
            *slack += reserve_change;
        }
        solution.online[i].copy_from_slice(&self.online);
        solution.output[i].copy_from_slice(&self.output);
        solution.available[i][start..end].fill(if enable { g.maximum_output } else { 0.0 });
        true
    }

    fn improve_generator(
        &mut self,
        p: &Problem,
        solution: &mut Solution,
        i: usize,
        enable: bool,
        budget: &mut Budget,
    ) -> bool {
        let g = &p.generators[i];
        let periods = p.demand.len();
        let Some(old_cost) = commitment_cost(g, &solution.online[i]) else {
            return false;
        };
        let mut first = 0;
        while first < periods && !budget.stopped() {
            let on = solution.online[i][first];
            let mut end = first + 1;
            while end < periods && solution.online[i][end] == on {
                end += 1;
            }
            let mut start = first;
            if first == 0 && on == (g.initial_duration > 0) {
                let duration = if on { g.minimum_up } else { g.minimum_down };
                let forced = duration.saturating_sub(g.initial_duration.unsigned_abs() as usize);
                start = start.max(forced);
            }
            first = end;
            if on == enable
                || start >= end
                || (start == 0 && !enable && g.initial_output > g.shutdown_limit)
            {
                continue;
            }
            let width = end - start;
            let minimum = if enable { g.minimum_up } else { g.minimum_down }.max(1);
            let ratios = if enable {
                &[1.0, 0.4, 0.0][..]
            } else {
                &[0.0][..]
            };
            let mut previous = 0;
            for length in [
                width,
                width * 3 / 4,
                width / 2,
                width / 4,
                minimum.min(width),
            ] {
                if length == 0 || length == previous {
                    continue;
                }
                previous = length;
                for offset in [0, (width - length) / 2, width - length] {
                    if length < minimum && start + offset + length != periods {
                        continue;
                    }
                    for &loading in ratios {
                        let move_ = CommitmentMove {
                            generator: i,
                            start: start + offset,
                            end: start + offset + length,
                            loading,
                            old_cost,
                        };
                        if self.try_interval(p, solution, move_, budget) {
                            return true;
                        }
                    }
                    if length == width || budget.stopped() {
                        break;
                    }
                }
            }
        }
        false
    }
}

fn improve_commitment(
    p: &Problem,
    best: &mut Option<Solution>,
    incumbent: &mut f64,
    budget: &mut Budget,
) {
    if budget.stopped()
        || p.generators
            .iter()
            .map(|g| g.production_cost.len())
            .sum::<usize>()
            > 500_000
    {
        return;
    }
    let Some(mut candidate) = best.clone() else {
        return;
    };
    for (i, g) in p.generators.iter().enumerate() {
        for (available, &on) in candidate.available[i].iter_mut().zip(&candidate.online[i]) {
            *available = if on { g.maximum_output } else { 0.0 };
        }
    }
    let mut search = CommitmentSearch::new(p, &candidate);
    let mut order: Vec<_> = p
        .generators
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let average_cost =
                (g.no_load_cost + production(g, g.maximum_output)) / g.maximum_output.max(1.0);
            (i, average_cost)
        })
        .collect();
    order.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    for pass in 0..24 {
        let mut changed = false;
        for enable in [false, true] {
            for j in 0..order.len() {
                if budget.stopped() {
                    break;
                }
                let index = if enable { order.len() - j - 1 } else { j };
                changed |=
                    search.improve_generator(p, &mut candidate, order[index].0, enable, budget);
            }
            if changed {
                retain(p, candidate.clone(), best, incumbent, budget);
            }
        }
        if budget.stopped() || (!changed && pass > 0) {
            break;
        }
        redispatch(p, &mut candidate, pass % 2 == 0, budget);
        retain(p, candidate.clone(), best, incumbent, budget);
    }
}

fn retain(
    p: &Problem,
    candidate: Solution,
    best: &mut Option<Solution>,
    incumbent: &mut f64,
    budget: &mut Budget,
) {
    if let Ok(value) = check(p, &candidate) {
        if value + TOLERANCE < *incumbent {
            *incumbent = value;
            budget.record(value);
            *best = Some(candidate);
        }
    }
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = None;
    let mut incumbent = f64::INFINITY;
    if let Some(initial) = initial {
        incumbent = check(p, initial)?;
        budget.record(incumbent);
        best = Some(initial.clone());
        if budget.construct_only() {
            return Ok(best);
        }
    }
    let mut demand_cache = std::array::from_fn(|_| Vec::new());
    for attempt in 0..64 {
        if budget.stopped() {
            break;
        }
        let plan = strategy(attempt, budget.seed());
        let table = demand_table(p, plan.lookahead, &mut demand_cache);
        let candidate = construct(p, plan, budget, table);
        budget.tick();
        if let Some(candidate) = candidate {
            retain(p, candidate, &mut best, &mut incumbent, budget);
            if budget.construct_only() && best.is_some() {
                return Ok(best);
            }
        }
        if attempt.is_multiple_of(8) && !budget.stopped() {
            if let Some(mut candidate) = best.clone() {
                redispatch(p, &mut candidate, !attempt.is_multiple_of(16), budget);
                retain(p, candidate, &mut best, &mut incumbent, budget);
            }
        }
    }
    for attempt in 0..256 {
        if !budget.tick() {
            break;
        }
        let plan = economic_strategy(attempt, budget.seed());
        let table = demand_table(p, plan.lookahead, &mut demand_cache);
        if let Some(candidate) = construct(p, plan, budget, table) {
            retain(p, candidate, &mut best, &mut incumbent, budget);
        }
    }
    improve_commitment(p, &mut best, &mut incumbent, budget);
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generator() -> Generator {
        Generator {
            minimum_output: 1.0,
            maximum_output: 3.0,
            ramp_up: 1.0,
            ramp_down: 1.0,
            startup_limit: 2.0,
            shutdown_limit: 2.0,
            minimum_up: 2,
            minimum_down: 1,
            initial_duration: -2,
            initial_output: 0.0,
            no_load_cost: 4.0,
            production_cost: vec![
                ProductionSegment {
                    width: 1.0,
                    marginal_cost: 2.0,
                },
                ProductionSegment {
                    width: 1.0,
                    marginal_cost: 3.0,
                },
            ],
            startup_cost: vec![
                StartupTier {
                    maximum_downtime: Some(1),
                    cost: 3.0,
                },
                StartupTier {
                    maximum_downtime: None,
                    cost: 8.0,
                },
            ],
        }
    }

    #[test]
    fn unit_commitment_matches_tiny_enumeration() {
        let mut expensive = generator();
        expensive.no_load_cost = 9.0;
        let p = Problem {
            generators: vec![generator(), expensive],
            demand: vec![2.0, 3.0, 2.0],
            reserve: vec![1.0, 0.0, 1.0],
        };
        fn unit_cost(row: [i32; 3], online_cost: i32) -> Option<i32> {
            let mut previous: i32 = 0;
            let mut cost = 0;
            for (t, output) in row.into_iter().enumerate() {
                match (previous, output) {
                    (0, 0) => {}
                    (0, power) => {
                        if power > 2 || row.get(t + 1) == Some(&0) {
                            return None;
                        }
                        cost += 8;
                    }
                    (power, 0) if power > 2 => return None,
                    (power, next) if next > 0 && (power - next).abs() > 1 => return None,
                    _ => {}
                }
                if output > 0 {
                    cost += online_cost + 2 * (output - 1).min(1) + 3 * (output - 2).max(0);
                }
                previous = output;
            }
            Some(cost)
        }
        let mut exact = f64::INFINITY;
        for first in 0..=2 {
            for second in 0..=3 {
                for last in 0..=2 {
                    if let (Some(a), Some(b)) = (
                        unit_cost([first, second, last], 4),
                        unit_cost([2 - first, 3 - second, 2 - last], 9),
                    ) {
                        // Positive demand ensures at least one 3 MW unit provides the 3 MW total requirement.
                        exact = exact.min(f64::from(a + b));
                    }
                }
            }
        }
        let witness = solve(&p, None, &mut Budget::new(1.0, 64, 41))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &witness).unwrap(), exact);
        assert_eq!(witness.available, vec![vec![3.0; 3], vec![0.0; 3]]);
    }

    #[test]
    fn unit_commitment_can_start_a_cheaper_generator_and_retire_an_expensive_run() {
        let mut cheap = generator();
        cheap.initial_duration = -3;
        cheap.no_load_cost = 1.0;
        cheap.ramp_up = 3.0;
        cheap.ramp_down = 3.0;
        cheap.startup_limit = 3.0;
        cheap.production_cost[0].marginal_cost = 1.0;
        let mut expensive = cheap.clone();
        expensive.no_load_cost = 12.0;
        expensive.production_cost[0].marginal_cost = 10.0;
        expensive.production_cost[1].marginal_cost = 20.0;
        let p = Problem {
            generators: vec![cheap, expensive],
            demand: vec![2.0; 4],
            reserve: vec![1.0; 4],
        };
        let initial = Solution {
            online: vec![vec![false; 4], vec![true; 4]],
            output: vec![vec![0.0; 4], vec![2.0; 4]],
            available: vec![vec![0.0; 4], vec![3.0; 4]],
        };
        let start_cost = check(&p, &initial).unwrap();
        let mut incumbent = start_cost;
        let mut best = Some(initial);
        improve_commitment(
            &p,
            &mut best,
            &mut incumbent,
            &mut Budget::new(1.0, 500, 41),
        );
        let best = best.unwrap();
        assert_eq!(best.online, vec![vec![true; 4], vec![false; 4]]);
        assert_eq!(best.output, vec![vec![2.0; 4], vec![0.0; 4]]);
        assert_eq!(check(&p, &best).unwrap(), incumbent);
        assert!(incumbent < start_cost);
    }

    #[test]
    fn unit_commitment_redispatch_shares_ramp_slack_at_both_ends() {
        let g = generator();
        let s = Solution {
            online: vec![vec![true, true, true, true]],
            output: vec![vec![1.0, 2.0, 2.0, 1.0]],
            available: vec![vec![3.0; 4]],
        };
        let left = transfer_limits(&g, &s, 0, 1);
        let right = transfer_limits(&g, &s, 0, 2);
        assert_eq!(left.upper, 2.0);
        assert_eq!(right.upper, 2.0);
        assert_eq!(left.lower, 1.5);
        assert_eq!(right.lower, 1.5);
        assert!(right.upper - left.lower <= g.ramp_up);
        assert!(left.upper - right.lower <= g.ramp_down);
    }

    #[test]
    fn unit_commitment_checker_checks_both_horizon_boundaries() {
        let mut g = generator();
        g.initial_duration = 1;
        g.initial_output = 3.0;
        let p = Problem {
            generators: vec![g],
            demand: vec![2.0, 0.0, 2.0],
            reserve: vec![1.0, 0.0, 1.0],
        };
        let witness = Solution {
            online: vec![vec![true, false, true]],
            output: vec![vec![2.0, 0.0, 2.0]],
            available: vec![vec![3.0, 0.0, 3.0]],
        };
        assert_eq!(check(&p, &witness).unwrap(), 15.0);
        let mut invalid = witness.clone();
        invalid.online[0][0] = false;
        invalid.output[0][0] = 0.0;
        invalid.available[0][0] = 0.0;
        assert!(check(&p, &invalid)
            .unwrap_err()
            .contains("minimum state duration"));
        let mut invalid = witness.clone();
        invalid.output[0][0] = 3.0;
        assert!(check(&p, &invalid).unwrap_err().contains("ramp limit"));
        let mut invalid = witness.clone();
        invalid.available[0][2] = 2.0;
        assert!(check(&p, &invalid).unwrap_err().contains("reserve"));
        let mut invalid = witness;
        invalid.output[0][0] = f64::NAN;
        assert!(check(&p, &invalid).is_err());
    }

    #[test]
    fn unit_commitment_rejects_malformed_models_and_keeps_a_checked_start() {
        let mut p = Problem {
            generators: vec![generator()],
            demand: vec![1.0],
            reserve: vec![0.0],
        };
        let checked = Solution {
            online: vec![vec![true]],
            output: vec![vec![1.0]],
            available: vec![vec![3.0]],
        };
        let retained = solve(&p, Some(&checked), &mut Budget::new(0.0, 0, 41))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &retained).unwrap(), 12.0);
        assert!(solve(
            &p,
            Some(&Solution {
                online: vec![],
                ..checked
            }),
            &mut Budget::new(0.0, 0, 41)
        )
        .is_err());
        p.generators[0].initial_duration = 0;
        assert!(validate(&p).is_err());
        p.generators[0].initial_duration = -1;
        p.generators[0].production_cost[1].marginal_cost = 1.0;
        assert!(validate(&p).is_err());
    }
}
