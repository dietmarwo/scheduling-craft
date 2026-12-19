//! Two-stage commitment with a shared fleet schedule and scenario dispatch.
use crate::Budget;
use serde::{Deserialize, Serialize};

const TOL: f64 = 1e-7;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    pub min_power: f64,
    pub max_power: f64,
    pub min_up: usize,
    pub min_down: usize,
    pub ramp_up: f64,
    pub ramp_down: f64,
    pub startup_ramp: f64,
    pub shutdown_ramp: f64,
    pub operating_cost: f64,
    pub variable_cost: f64,
    pub startup_costs: Vec<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub probability: f64,
    pub demand: Vec<f64>,
    pub reserve: Vec<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub units: Vec<Unit>,
    pub scenarios: Vec<Scenario>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    /// Indexed by unit and period.
    pub on: Vec<Vec<bool>>,
    /// Indexed by scenario, unit and period.
    pub production: Vec<Vec<Vec<f64>>>,
    /// Indexed by scenario, unit and period.
    pub capacity: Vec<Vec<Vec<f64>>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let periods = p.scenarios.first().map_or(0, |s| s.demand.len());
    if periods == 0 || p.units.is_empty() {
        return Err("a fleet and nonempty scenario horizon are required".into());
    }
    for (i, s) in p.scenarios.iter().enumerate() {
        if !(0.0..=1.0).contains(&s.probability)
            || s.demand.len() != periods
            || s.reserve.len() != periods
            || s.demand
                .iter()
                .chain(&s.reserve)
                .any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err(format!(
                "invalid demand, reserve, or probability in scenario {i}"
            ));
        }
    }
    if (p.scenarios.iter().map(|s| s.probability).sum::<f64>() - 1.0).abs() > TOL {
        return Err("scenario probabilities must sum to one".into());
    }
    for (i, u) in p.units.iter().enumerate() {
        if u.min_up == 0
            || u.min_down == 0
            || u.max_power < u.min_power
            || [
                u.min_power,
                u.max_power,
                u.ramp_up,
                u.ramp_down,
                u.startup_ramp,
                u.shutdown_ramp,
            ]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.0)
            || [u.operating_cost, u.variable_cost]
                .iter()
                .any(|v| !v.is_finite())
            || u.startup_costs.len() < periods.saturating_sub(1)
            || u.startup_costs.iter().any(|v| !v.is_finite() || *v < 0.0)
            || u.startup_costs.windows(2).any(|w| w[1] < w[0])
        {
            return Err(format!("invalid limits or costs for unit {i}"));
        }
    }
    Ok(())
}

fn fixed_cost(u: &Unit, path: &[bool]) -> Result<f64, String> {
    let mut cost = 0.0;
    let mut previous = false;
    let mut starts = vec![0; path.len() + 1];
    let mut stops = vec![0; path.len() + 1];
    let mut downtime = 0;
    for (t, on) in path.iter().copied().enumerate() {
        starts[t + 1] = starts[t] + usize::from(on && !previous);
        stops[t + 1] = stops[t] + usize::from(previous && !on);
        if on {
            cost += u.operating_cost;
            if !previous && downtime > 0 {
                cost += u.startup_costs[downtime - 1];
            }
            downtime = 0;
        } else {
            downtime += 1;
        }
        if t + 1 >= u.min_up && starts[t + 1] - starts[t + 1 - u.min_up] > usize::from(on) {
            return Err("minimum up time violated".into());
        }
        if t + 1 >= u.min_down && stops[t + 1] - stops[t + 1 - u.min_down] > usize::from(!on) {
            return Err("minimum down time violated".into());
        }
        previous = on;
    }
    Ok(cost)
}

pub fn check(p: &Problem, solution: &Solution) -> Result<f64, String> {
    let periods = p.scenarios[0].demand.len();
    let units = p.units.len();
    if solution.on.len() != units
        || solution.on.iter().any(|path| path.len() != periods)
        || solution.production.len() != p.scenarios.len()
        || solution.capacity.len() != p.scenarios.len()
    {
        return Err("schedule dimensions do not match problem".into());
    }
    let mut cost = 0.0;
    for (i, (u, path)) in p.units.iter().zip(&solution.on).enumerate() {
        cost += fixed_cost(u, path).map_err(|error| format!("unit {i}: {error}"))?;
    }
    for (s, scenario) in p.scenarios.iter().enumerate() {
        let production = &solution.production[s];
        let capacity = &solution.capacity[s];
        if production.len() != units
            || capacity.len() != units
            || production
                .iter()
                .chain(capacity)
                .any(|series| series.len() != periods)
        {
            return Err(format!("dispatch dimensions do not match scenario {s}"));
        }
        let mut delivered = vec![0.0; periods];
        let mut available = vec![0.0; periods];
        let mut operating = 0.0;
        for (i, u) in p.units.iter().enumerate() {
            let mut previous = false;
            let mut last = 0.0;
            for t in 0..periods {
                let on = solution.on[i][t];
                let power = production[i][t];
                let cap = capacity[i][t];
                let (min, max) = if on {
                    (u.min_power, u.max_power)
                } else {
                    (0.0, 0.0)
                };
                if !power.is_finite()
                    || !cap.is_finite()
                    || power < min - TOL
                    || cap < power - TOL
                    || cap > max + TOL
                {
                    return Err(format!(
                        "generation/capacity limits in scenario {s}, unit {i}, period {t}"
                    ));
                }
                let up = if previous {
                    u.ramp_up
                } else if on {
                    u.startup_ramp
                } else {
                    0.0
                };
                let down = if on {
                    u.ramp_down
                } else if previous {
                    u.shutdown_ramp
                } else {
                    0.0
                };
                if power - last > up + TOL || last - power > down + TOL {
                    return Err(format!(
                        "ramping limits in scenario {s}, unit {i}, period {t}"
                    ));
                }
                delivered[t] += power;
                available[t] += cap;
                operating += u.variable_cost * power;
                last = power;
                previous = on;
            }
        }
        for t in 0..periods {
            if delivered[t] < scenario.demand[t] - TOL {
                return Err(format!("demand deficit in scenario {s}, period {t}"));
            }
            if available[t] < scenario.demand[t] + scenario.reserve[t] - TOL {
                return Err(format!("reserve deficit in scenario {s}, period {t}"));
            }
        }
        cost += scenario.probability * operating;
    }
    if !cost.is_finite() {
        return Err("nonfinite expected cost".into());
    }
    Ok(cost)
}

// At fixed commitment each operating run is bounded by a cone from each
// constrained endpoint. Their pointwise minimum is itself ramp-feasible.
fn maximum_profile(u: &Unit, path: &[bool]) -> Option<Vec<f64>> {
    let mut power = vec![0.0; path.len()];
    for t in 0..path.len() {
        if path[t] {
            power[t] = if t > 0 && path[t - 1] {
                u.max_power.min(power[t - 1] + u.ramp_up)
            } else {
                u.max_power.min(u.startup_ramp)
            };
        }
    }
    for t in (0..path.len().saturating_sub(1)).rev() {
        if path[t] {
            power[t] = power[t].min(if path[t + 1] {
                power[t + 1] + u.ramp_down
            } else {
                u.shutdown_ramp
            });
        }
    }
    if path
        .iter()
        .zip(&power)
        .any(|(on, level)| *on && *level < u.min_power)
    {
        return None;
    }
    Some(power)
}

struct UnitProfiles {
    maximum: Vec<f64>,
    available: Vec<f64>,
    minimum: Vec<f64>,
}

impl UnitProfiles {
    fn build(unit: &Unit, on: &[bool]) -> Option<Self> {
        fixed_cost(unit, on).ok()?;
        Some(Self {
            maximum: maximum_profile(unit, on)?,
            available: on
                .iter()
                .map(|&on| if on { unit.max_power } else { 0.0 })
                .collect(),
            minimum: on
                .iter()
                .map(|&on| if on { unit.min_power } else { 0.0 })
                .collect(),
        })
    }
}

struct Commitment<'a> {
    problem: &'a Problem,
    merit: Vec<usize>,
    max_demand: Vec<f64>,
    max_requirement: Vec<f64>,
    period_orders: Vec<Vec<usize>>,
}

impl<'a> Commitment<'a> {
    fn new(problem: &'a Problem) -> Self {
        let mut merit = (0..problem.units.len()).collect::<Vec<_>>();
        merit.sort_unstable_by(|a, b| {
            problem.units[*a]
                .variable_cost
                .total_cmp(&problem.units[*b].variable_cost)
        });
        let periods = problem.scenarios[0].demand.len();
        let mut max_demand = vec![0.0_f64; periods];
        let mut max_requirement = vec![0.0_f64; periods];
        for s in &problem.scenarios {
            for t in 0..periods {
                max_demand[t] = max_demand[t].max(s.demand[t]);
                max_requirement[t] = max_requirement[t].max(s.demand[t] + s.reserve[t]);
            }
        }
        let period_orders = {
            problem
                .scenarios
                .iter()
                .map(|scenario| {
                    let mut order: Vec<_> = (0..periods).collect();
                    order.sort_by(|a, b| scenario.demand[*b].total_cmp(&scenario.demand[*a]));
                    order
                })
                .collect()
        };
        Self {
            period_orders,
            problem,
            merit,
            max_demand,
            max_requirement,
        }
    }

    fn profiles(&self, on: &[Vec<bool>]) -> Option<Vec<UnitProfiles>> {
        self.problem
            .units
            .iter()
            .zip(on)
            .map(|(u, path)| UnitProfiles::build(u, path))
            .collect()
    }

    fn dispatch(
        &self,
        on: &[Vec<bool>],
        budget: &Budget,
        allow_stop: bool,
        profiles: &[UnitProfiles],
    ) -> Option<Solution> {
        let periods = self.max_demand.len();
        let units = &self.problem.units;
        for t in 0..periods {
            if profiles.iter().map(|row| row.maximum[t]).sum::<f64>() < self.max_demand[t] - TOL
                || profiles.iter().map(|row| row.available[t]).sum::<f64>()
                    < self.max_requirement[t] - TOL
            {
                return None;
            }
        }

        let mut production = Vec::with_capacity(self.problem.scenarios.len());
        for (scenario_index, s) in self.problem.scenarios.iter().enumerate() {
            if allow_stop && budget.stopped() {
                return None;
            }
            let mut power: Vec<_> = profiles.iter().map(|row| row.minimum.clone()).collect();
            let mut delivered = vec![0.0; periods];
            for (i, u) in units.iter().enumerate() {
                if u.variable_cost < 0.0 {
                    power[i].clone_from(&profiles[i].maximum);
                }
                for (total, level) in delivered.iter_mut().zip(&power[i]) {
                    *total += level;
                }
            }
            for &t in &self.period_orders[scenario_index] {
                for &i in &self.merit {
                    let deficit = s.demand[t] - delivered[t];
                    if deficit <= TOL {
                        break;
                    }
                    let raise = (profiles[i].maximum[t] - power[i][t]).min(deficit);
                    if raise <= TOL {
                        continue;
                    }
                    shift_profile(&units[i], &on[i], &mut power[i], &mut delivered, t, raise);
                }
            }
            production.push(power);
        }
        Some(Solution {
            on: on.to_vec(),
            production,
            capacity: vec![
                profiles.iter().map(|row| row.available.clone()).collect();
                self.problem.scenarios.len()
            ],
        })
    }

    fn refine_dispatch(
        &self,
        best: &mut Solution,
        value: &mut f64,
        budget: &mut Budget,
        profiles: &[UnitProfiles],
    ) {
        let units = &self.problem.units;
        // A trial copies the scenario dispatch and audits a replacement
        // against the complete schedule. Keep these operations small.
        let entries = units
            .len()
            .saturating_mul(self.max_demand.len())
            .saturating_mul(self.problem.scenarios.len());
        if entries > 16_384 {
            return;
        }
        // Revisit accepted shifts once. Each trial can touch a complete
        // scenario, so bound candidate work independently of the caller cap.
        let mut trials = 0;
        for _ in 0..2 {
            let before = *value;
            for (scenario_index, scenario) in self.problem.scenarios.iter().enumerate() {
                if budget.stopped() {
                    return;
                }
                if scenario.probability == 0.0 {
                    continue;
                }
                let mut delivered = vec![0.0; self.max_demand.len()];
                for row in &best.production[scenario_index] {
                    for (total, power) in delivered.iter_mut().zip(row) {
                        *total += power;
                    }
                }
                for (t, &demand) in scenario.demand.iter().enumerate() {
                    if budget.stopped() {
                        return;
                    }
                    for &i in self.merit.iter().rev() {
                        let current = &best.production[scenario_index];
                        let reduce =
                            (delivered[t] - demand).min(current[i][t] - profiles[i].minimum[t]);
                        if reduce <= TOL || units[i].variable_cost <= 0.0 {
                            continue;
                        }
                        if trials == 128 || !budget.tick() {
                            return;
                        }
                        trials += 1;
                        let mut power = current.clone();
                        let mut supply = delivered.clone();
                        shift_profile(
                            &units[i],
                            &best.on[i],
                            &mut power[i],
                            &mut supply,
                            t,
                            -reduce,
                        );
                        for &j in &self.period_orders[scenario_index] {
                            if budget.interrupted() {
                                return;
                            }
                            for &k in &self.merit {
                                let deficit = scenario.demand[j] - supply[j];
                                if deficit <= TOL {
                                    break;
                                }
                                if k == i {
                                    continue;
                                }
                                let raise = (profiles[k].maximum[j] - power[k][j]).min(deficit);
                                if raise > TOL {
                                    shift_profile(
                                        &units[k],
                                        &best.on[k],
                                        &mut power[k],
                                        &mut supply,
                                        j,
                                        raise,
                                    );
                                }
                            }
                        }
                        if supply
                            .iter()
                            .zip(&scenario.demand)
                            .any(|(x, d)| *x < d - TOL)
                        {
                            continue;
                        }
                        let delta = units
                            .iter()
                            .zip(current.iter().zip(&power))
                            .map(|(unit, (old, new))| {
                                unit.variable_cost
                                    * old.iter().zip(new).map(|(a, b)| b - a).sum::<f64>()
                            })
                            .sum::<f64>();
                        if scenario.probability * delta >= -TOL || budget.interrupted() {
                            continue;
                        }
                        // Preserve the checked incumbent unless the whole
                        // replacement passes the original objective audit.
                        let saved = std::mem::replace(&mut best.production[scenario_index], power);
                        if let Ok(cost) = check(self.problem, best) {
                            if cost + TOL < *value {
                                *value = cost;
                                budget.record(cost);
                                delivered = supply;
                                continue;
                            }
                        }
                        best.production[scenario_index] = saved;
                    }
                }
            }
            if *value == before {
                break;
            }
        }
    }
}

// Project a signed change through the tight ramp edges on either side.
// A rise raises its neighbors as needed. A drop lowers its neighbors.
fn shift_profile(
    unit: &Unit,
    on: &[bool],
    power: &mut [f64],
    delivered: &mut [f64],
    t: usize,
    delta: f64,
) {
    let (before, after) = if delta > 0.0 {
        (unit.ramp_up, unit.ramp_down)
    } else {
        (-unit.ramp_down, -unit.ramp_up)
    };
    power[t] += delta;
    delivered[t] += delta;
    for j in (0..t).rev() {
        if !on[j] {
            break;
        }
        let adjustment = power[j + 1] - before - power[j];
        if (delta > 0.0 && adjustment <= TOL) || (delta < 0.0 && adjustment >= -TOL) {
            break;
        }
        power[j] += adjustment;
        delivered[j] += adjustment;
    }
    for j in t + 1..power.len() {
        if !on[j] {
            break;
        }
        let adjustment = power[j - 1] - after - power[j];
        if (delta > 0.0 && adjustment <= TOL) || (delta < 0.0 && adjustment >= -TOL) {
            break;
        }
        power[j] += adjustment;
        delivered[j] += adjustment;
    }
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let model = Commitment::new(p);
    let periods = model.max_demand.len();
    let mut on = p
        .units
        .iter()
        .map(|u| vec![u.startup_ramp >= u.min_power; periods])
        .collect::<Vec<_>>();
    let mut profiles = model.profiles(&on);
    let mut candidate = profiles
        .as_ref()
        .and_then(|rows| model.dispatch(&on, budget, false, rows));
    let mut value = candidate
        .as_ref()
        .map(|s| check(p, s))
        .transpose()?
        .unwrap_or(f64::INFINITY);
    if let Some(start) = start {
        let incumbent = check(p, start)?;
        if incumbent <= value {
            candidate = Some(start.clone());
            value = incumbent;
            if on != start.on {
                on.clone_from(&start.on);
                profiles = None;
            }
        }
    }
    let Some(mut best) = candidate else {
        return Ok(None);
    };
    budget.record(value);
    if budget.construct_only() {
        return Ok(Some(best));
    }

    if profiles.is_none() {
        profiles = model.profiles(&on);
    }
    let mut order = (0..p.units.len()).collect::<Vec<_>>();
    order.sort_unstable_by(|a, b| {
        let cost = |i: usize| {
            p.units[i].variable_cost + p.units[i].operating_cost / p.units[i].max_power.max(1.0)
        };
        cost(*b).total_cmp(&cost(*a))
    });
    for length in [periods, periods.div_ceil(2), periods.div_ceil(4)] {
        for &i in &order {
            for begin in (0..periods).step_by(length) {
                if !budget.tick() {
                    return Ok(Some(best));
                }
                let end = (begin + length).min(periods);
                let next_on = !on[i][begin..end].iter().any(|state| *state);
                on[i][begin..end].fill(next_on);
                let rebuilt;
                let mut saved = None;
                let next = if let Some(rows) = &mut profiles {
                    rebuilt = None;
                    if let Some(dirty) = UnitProfiles::build(&p.units[i], &on[i]) {
                        saved = Some(std::mem::replace(&mut rows[i], dirty));
                        model.dispatch(&on, budget, true, rows)
                    } else {
                        None
                    }
                } else {
                    // A checked warm start may pass audit within tolerance even
                    // when the exact dispatch profiles cannot represent it.
                    rebuilt = model.profiles(&on);
                    rebuilt
                        .as_ref()
                        .and_then(|rows| model.dispatch(&on, budget, true, rows))
                };
                if let Some(next) = next {
                    let cost = check(p, &next)?;
                    if cost + TOL < value {
                        budget.record(cost);
                        value = cost;
                        best = next;
                        if rebuilt.is_some() {
                            profiles = rebuilt;
                        }
                        continue;
                    }
                }
                if let Some(saved) = saved {
                    profiles.as_mut().unwrap()[i] = saved;
                }
                on[i][begin..end].copy_from_slice(&best.on[i][begin..end]);
            }
        }
    }
    if let Some(profiles) = profiles {
        model.refine_dispatch(&mut best, &mut value, budget, &profiles);
    }
    Ok(Some(best))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem() -> Problem {
        Problem {
            units: vec![Unit {
                min_power: 4.0,
                max_power: 10.0,
                min_up: 2,
                min_down: 2,
                ramp_up: 3.0,
                ramp_down: 2.0,
                startup_ramp: 5.0,
                shutdown_ramp: 4.0,
                operating_cost: 7.0,
                variable_cost: 2.0,
                startup_costs: vec![3.0, 10.0],
            }],
            scenarios: vec![
                Scenario {
                    probability: 0.25,
                    demand: vec![2.0, 8.0],
                    reserve: vec![0.0, 0.0],
                },
                Scenario {
                    probability: 0.75,
                    demand: vec![5.0, 4.0],
                    reserve: vec![5.0, 6.0],
                },
            ],
        }
    }

    #[test]
    fn scenario_order_keeps_equal_demand_in_period_order() {
        let mut p = problem();
        p.scenarios[0].demand = vec![2.0, 5.0, 2.0, 5.0];
        p.scenarios[0].reserve = vec![0.0; 4];
        p.scenarios[1].demand = vec![9.0, 3.0, 3.0, 9.0];
        p.scenarios[1].reserve = vec![0.0; 4];
        let model = Commitment::new(&p);
        assert_eq!(model.period_orders, [vec![1, 3, 0, 2], vec![0, 3, 1, 2]]);
    }

    #[test]
    fn fixed_commitment_uses_distinct_feasible_dispatches() {
        let p = problem();
        validate(&p).unwrap();
        let mut budget = Budget::new(3.0, 100, 41);
        let s = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(s.on, vec![vec![true, true]]);
        assert_eq!(s.production[0][0], vec![5.0, 8.0]);
        assert_eq!(s.production[1][0], vec![5.0, 4.0]);
        let expected = 14.0 + 2.0 * (0.25 * 13.0 + 0.75 * 9.0);
        assert!((check(&p, &s).unwrap() - expected).abs() < TOL);

        let mut reserve_violation = s.clone();
        reserve_violation.capacity[1][0][1] = 9.0;
        assert!(check(&p, &reserve_violation)
            .unwrap_err()
            .contains("reserve"));

        let mut ramp_violation = s.clone();
        ramp_violation.production[0][0][0] = 4.0;
        assert!(check(&p, &ramp_violation).unwrap_err().contains("ramping"));

        let mut reordered = p.clone();
        reordered.scenarios.reverse();
        let mut reordered_s = s.clone();
        reordered_s.production.reverse();
        reordered_s.capacity.reverse();
        assert!((check(&reordered, &reordered_s).unwrap() - expected).abs() < TOL);
    }

    #[test]
    fn dispatch_refinement_reduces_overproduction_without_losing_the_incumbent() {
        let mut p = problem();
        let mut flexible = p.units[0].clone();
        flexible.variable_cost = 3.0;
        flexible.min_power = 0.0;
        flexible.startup_ramp = 10.0;
        flexible.ramp_up = 10.0;
        p.units[0].min_power = 0.0;
        p.units[0].startup_ramp = 10.0;
        p.units.push(flexible);
        p.scenarios = vec![Scenario {
            probability: 1.0,
            demand: vec![2.0, 10.0],
            reserve: vec![0.0, 0.0],
        }];
        let model = Commitment::new(&p);
        let on = vec![vec![true, true]; 2];
        let profiles = model.profiles(&on).unwrap();
        let mut budget = Budget::new(3.0, 100, 41);
        let mut incumbent = model.dispatch(&on, &budget, false, &profiles).unwrap();
        let mut value = check(&p, &incumbent).unwrap();
        assert_eq!(value, 62.0);

        let mut exhausted = Budget::new(3.0, 0, 41);
        model.refine_dispatch(&mut incumbent, &mut value, &mut exhausted, &profiles);
        assert_eq!(value, 62.0);
        assert_eq!(incumbent.production[0][0], vec![7.0, 10.0]);

        budget.record(value);
        model.refine_dispatch(&mut incumbent, &mut value, &mut budget, &profiles);
        assert_eq!(value, 57.0);
        assert_eq!(check(&p, &incumbent).unwrap(), value);
        assert_eq!(
            incumbent.production[0],
            vec![vec![2.0, 5.0], vec![0.0, 5.0]]
        );
        assert_eq!(budget.improvements(), 1);
    }

    #[test]
    fn reconstructs_downtime_based_cost_and_exact_windows() {
        let mut u = problem().units.pop().unwrap();
        u.min_up = 1;
        u.startup_costs.extend([10.0, 12.0, 12.0]);
        assert_eq!(fixed_cost(&u, &[true, false, false, true]).unwrap(), 24.0);
        u.min_up = 4;
        u.min_down = 1;
        assert!(fixed_cost(&u, &[true, false, true, true])
            .unwrap_err()
            .contains("minimum up"));
    }

    #[test]
    fn checks_probability_mass_and_negative_cost() {
        let mut p = problem();
        p.scenarios[0].probability = 0.5;
        assert!(validate(&p).is_err());
        p.scenarios[0].probability = 0.25;
        p.units[0].variable_cost = -10.0;
        let mut budget = Budget::new(3.0, 100, 41);
        let s = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(s.production[0][0], vec![5.0, 8.0]);
        assert_eq!(check(&p, &s).unwrap(), -116.0);
    }
}
