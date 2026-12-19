use super::{
    check, solve_quantities, Budget, Lot, MachineSchedule, Problem, Solution, StartFailure, EPS,
};

const BEAM_WIDTH: usize = 16;
// Search a limited subset of visit orders. Beam exhaustion proves nothing.
const MAX_VISITS: usize = 3;
const MAX_NEW_PREFIXES: usize = 256;
const EXTRA_FINAL_PATHS: usize = 8;

#[derive(Clone)]
struct Prefix {
    route: Solution,
    states: Vec<usize>,
    upper: Vec<f64>,
    setup_cost: f64,
    score: f64,
}

struct PeriodPath {
    opening: usize,
    closing: usize,
    visits: Vec<Lot>,
    upper: Vec<f64>,
    cost: f64,
}

pub(in crate::project::lot_sizing) fn recover(
    p: &Problem,
    budget: &mut Budget,
) -> Result<Solution, StartFailure> {
    if p.machines.len() > 2 || p.demands.len() > 6 || p.demands[0].len() > 12 {
        return Err(StartFailure::SizeGuard);
    }
    // Recovery runs only after earlier construction failed. Give it more room
    // before feasibility, then bound the number of alternatives after a witness.
    budget.within_share(4, |budget| beam(p, budget))
}

fn beam(p: &Problem, budget: &mut Budget) -> Result<Solution, StartFailure> {
    let horizon = p.demands[0].len();
    // Future supply is bounded even if all machines and visits are available.
    // Pull requirements forward only when postponing them would miss that bound.
    let mut due = p.demands.clone();
    let mut cumulative = p.demands.clone();
    for (item, (deadlines, original)) in due.iter_mut().zip(&p.demands).enumerate() {
        let mut before = 0.0;
        let total = original.iter().sum::<f64>();
        let mut future_capacity = p.production_limits[item].iter().sum::<f64>();
        let mut required = 0.0;
        for (t, deadline) in deadlines.iter_mut().enumerate() {
            before += original[t];
            future_capacity -= p.production_limits[item][t];
            let next = before.max(total - future_capacity).max(required);
            *deadline = next - required;
            required = next;
            cumulative[item][t] = required;
        }
    }
    let initial = Prefix {
        route: Solution {
            machines: vec![
                MachineSchedule {
                    initial_item: 0,
                    periods: Vec::new()
                };
                p.machines.len()
            ],
        },
        states: vec![0; p.machines.len()],
        upper: vec![0.0; p.demands.len()],
        setup_cost: 0.0,
        score: 0.0,
    };
    let mut prefixes = vec![initial];
    for t in 0..horizon {
        let options: Vec<Vec<Vec<PeriodPath>>> = (0..p.machines.len())
            .map(|k| {
                (0..p.demands.len())
                    .map(|opening| period_paths(p, k, t, opening))
                    .collect()
            })
            .collect();
        let mut pool = Vec::new();
        for prefix in &prefixes {
            let mut extension = Extension {
                p,
                options: &options,
                cumulative: &cumulative,
                budget,
                pool: &mut pool,
                t,
            };
            extension.append(prefix, 0, &mut Vec::new())?;
        }
        pool.sort_by(|a, b| a.score.total_cmp(&b.score));
        prefixes.clear();
        let mut best = None;
        let mut best_cost = f64::INFINITY;
        let mut extra = 0;
        for prefix in pool.into_iter().take(MAX_NEW_PREFIXES) {
            if best.is_some() {
                if extra == EXTRA_FINAL_PATHS || best_cost <= EPS || budget.stopped() {
                    break;
                }
                if prefix.setup_cost >= best_cost {
                    continue;
                }
                extra += 1;
            }
            let relaxed = (t + 1 < horizon).then_some(due.as_slice());
            let result = solve_quantities(p, &prefix.route, t + 1, relaxed, budget);
            budget.decision(
                23,
                result.as_ref().err().map_or(0, |reason| *reason as u64),
                0,
            );
            match result {
                Ok(solution) if t + 1 == horizon => {
                    // Never let a rejected alternative discard an earlier witness.
                    let Ok(cost) = check(p, &solution) else {
                        continue;
                    };
                    if budget.construct_only() {
                        return Ok(solution);
                    }
                    if cost + EPS < best_cost {
                        budget.record(cost);
                        best_cost = cost;
                        best = Some(solution);
                    }
                }
                Ok(_) => {
                    prefixes.push(prefix);
                    if prefixes.len() == BEAM_WIDTH {
                        break;
                    }
                }
                Err(
                    StartFailure::QuantityInfeasible
                    | StartFailure::SetupPathsExhausted
                    | StartFailure::Numerical,
                ) => {}
                Err(reason) => return best.ok_or(reason),
            }
        }
        if let Some(solution) = best {
            return Ok(solution);
        }
        if prefixes.is_empty() {
            break;
        }
    }
    Err(StartFailure::SetupPathsExhausted)
}

fn period_paths(p: &Problem, k: usize, t: usize, opening: usize) -> Vec<PeriodPath> {
    let machine = &p.machines[k];
    let period = &machine.periods[t];
    let mut paths = Vec::new();
    if period.setup_limits[opening] == 0 {
        return paths;
    }
    let mut generator = PeriodPaths {
        p,
        k,
        t,
        opening,
        paths: &mut paths,
    };
    let mut counts = vec![0; p.demands.len()];
    counts[opening] = 1;
    generator.visit(opening, period.capacity, 0.0, &mut counts, &mut Vec::new());
    paths
}

struct PeriodPaths<'a> {
    p: &'a Problem,
    k: usize,
    t: usize,
    opening: usize,
    paths: &'a mut Vec<PeriodPath>,
}

impl PeriodPaths<'_> {
    fn visit(
        &mut self,
        state: usize,
        time: f64,
        cost: f64,
        counts: &mut [usize],
        visits: &mut Vec<Lot>,
    ) {
        let machine = &self.p.machines[self.k];
        let period = &machine.periods[self.t];
        if machine
            .periods
            .get(self.t + 1)
            .is_none_or(|next| next.setup_limits[state] > 0)
        {
            let upper = counts
                .iter()
                .enumerate()
                .map(|(item, &count)| {
                    let rate = period.processing_times[item];
                    let limit = self.p.production_limits[item][self.t];
                    if count == 0 {
                        0.0
                    } else if rate == 0.0 {
                        limit
                    } else {
                        limit.min((time.max(0.0) + EPS) / rate)
                    }
                })
                .collect();
            self.paths.push(PeriodPath {
                opening: self.opening,
                closing: state,
                visits: visits.clone(),
                upper,
                cost,
            });
        }
        if visits.len() == MAX_VISITS {
            return;
        }
        for item in 0..counts.len() {
            let remaining = time - machine.setup_times[state][item];
            if item == state || counts[item] >= period.setup_limits[item] || remaining < -EPS {
                continue;
            }
            counts[item] += 1;
            visits.push(Lot {
                item,
                quantity: 0.0,
            });
            self.visit(
                item,
                remaining,
                cost + machine.setup_costs[state][item],
                counts,
                visits,
            );
            visits.pop();
            counts[item] -= 1;
        }
    }
}

struct Extension<'a> {
    p: &'a Problem,
    options: &'a [Vec<Vec<PeriodPath>>],
    cumulative: &'a [Vec<f64>],
    budget: &'a mut Budget,
    pool: &'a mut Vec<Prefix>,
    t: usize,
}

impl<'a> Extension<'a> {
    fn append(
        &mut self,
        prefix: &Prefix,
        k: usize,
        choices: &mut Vec<&'a PeriodPath>,
    ) -> Result<(), StartFailure> {
        if k < self.options.len() {
            let groups = &self.options[k];
            let openings = if self.t == 0 {
                0..groups.len()
            } else {
                prefix.states[k]..prefix.states[k] + 1
            };
            for opening in openings {
                for option in &groups[opening] {
                    choices.push(option);
                    self.append(prefix, k + 1, choices)?;
                    choices.pop();
                }
            }
            return Ok(());
        }
        if !self.budget.tick() {
            return Err(StartFailure::limit(self.budget).unwrap_or(StartFailure::Interrupted));
        }
        let mut upper = prefix.upper.clone();
        let mut slack = 0.0;
        for (item, total) in upper.iter_mut().enumerate() {
            let period_upper = choices
                .iter()
                .map(|path| path.upper[item])
                .sum::<f64>()
                .min(self.p.production_limits[item][self.t]);
            *total += period_upper;
            let remaining = *total - self.cumulative[item][self.t];
            if remaining < -EPS {
                return Ok(());
            }
            slack += remaining.min(self.p.minimum_lots[item]);
        }
        let setup_cost = prefix.setup_cost + choices.iter().map(|path| path.cost).sum::<f64>();
        let mut next = prefix.clone();
        next.upper = upper;
        next.setup_cost = setup_cost;
        next.score = setup_cost - slack;
        for (k, option) in choices.iter().enumerate() {
            next.states[k] = option.closing;
            if self.t == 0 {
                next.route.machines[k].initial_item = option.opening;
            }
            next.route.machines[k].periods.push(option.visits.clone());
        }
        self.pool.push(next);
        if self.pool.len() == 2 * MAX_NEW_PREFIXES {
            self.pool.sort_by(|a, b| a.score.total_cmp(&b.score));
            self.pool.truncate(MAX_NEW_PREFIXES);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::lot_sizing::{check, Machine, Period};

    #[test]
    fn recovery_can_compare_setup_and_inventory_costs_after_first_witness() {
        let p = Problem {
            demands: vec![vec![0.0, 1.0], vec![1.0, 0.0]],
            holding_costs: vec![10.0, 0.0],
            minimum_lots: vec![0.0, 0.0],
            production_limits: vec![vec![1.0, 1.0], vec![1.0, 0.0]],
            machines: vec![Machine {
                periods: vec![
                    Period {
                        capacity: 2.0,
                        processing_times: vec![1.0; 2],
                        setup_limits: vec![1; 2],
                    };
                    2
                ],
                setup_times: vec![vec![0.0; 2]; 2],
                setup_costs: vec![vec![0.0, 1.0], vec![3.0, 0.0]],
            }],
        };
        let mut construction = Budget::new(5.0, 4096, 41).construction();
        let first = recover(&p, &mut construction).unwrap();
        assert_eq!(check(&p, &first).unwrap(), 11.0);
        let mut search = Budget::new(5.0, 4096, 41);
        let best = recover(&p, &mut search).unwrap();
        assert_eq!(check(&p, &best).unwrap(), 3.0);
        assert!(search.moves() <= 4096 / 4);
    }

    #[test]
    fn beam_carries_an_unfinished_minimum_into_the_next_period() {
        let p = Problem {
            demands: vec![vec![1.0, 0.0], vec![0.0, 1.0]],
            holding_costs: vec![1.0, 1.0],
            minimum_lots: vec![0.0, 1.0],
            production_limits: vec![vec![1.0, 0.0], vec![0.0, 1.0]],
            machines: vec![Machine {
                periods: vec![
                    Period {
                        capacity: 1.5,
                        processing_times: vec![1.0; 2],
                        setup_limits: vec![1, 1],
                    },
                    Period {
                        capacity: 1.0,
                        processing_times: vec![1.0; 2],
                        setup_limits: vec![0, 1],
                    },
                ],
                setup_times: vec![vec![0.0, 0.5], vec![0.5, 0.0]],
                setup_costs: vec![vec![0.0, 2.0], vec![2.0, 0.0]],
            }],
        };
        let mut budget = Budget::new(5.0, 1024, 41);
        let answer = recover(&p, &mut budget).unwrap();
        assert_eq!(check(&p, &answer).unwrap(), 2.0);
        assert_eq!(answer.machines[0].periods[0].last().unwrap().item, 1);
        assert!(budget.moves() <= 1024 / 8);

        let cancellation = crate::budget::Cancellation::default();
        cancellation.cancel();
        let mut budget = Budget::new(5.0, 1024, 41).with_cancellation(cancellation);
        assert!(matches!(
            recover(&p, &mut budget),
            Err(StartFailure::Cancelled)
        ));
        assert_eq!(budget.moves(), 0);
    }
}
