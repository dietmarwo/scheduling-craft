//! Backward subset search for compact single-machine weighted tardiness.
use super::{wt, Budget, Problem, Solution};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, mem::size_of};

const MAX_JOBS: usize = u128::BITS as usize;
const WORKSPACE_BYTES: usize = 64 * 1024 * 1024;
const INITIAL_WIDTH: usize = 32;

#[derive(Debug, Clone, Copy, Default)]
pub enum BeamBound {
    Zero,
    #[default]
    EarliestCompletion,
}

#[derive(Debug, Default, Serialize)]
pub struct BeamStats {
    pub objective: Option<u128>,
    pub heuristic_objective: Option<u128>,
    pub optimal: bool,
    pub expanded: u64,
    pub passes: usize,
    pub max_width: usize,
    /// Stopped before a non-interruptible layer sort to leave time for output.
    pub time_guard: bool,
    /// Peak byte capacity of beam state and predecessor vectors.
    pub peak_bytes: usize,
    /// Time from creation of the budget to a beam leaf at least as good as the heuristic.
    pub seconds_to_match_heuristic: Option<f64>,
}

#[derive(Clone, Copy)]
struct Link {
    parent: u32,
    job: u8,
}

#[derive(Clone, Copy)]
struct State {
    remaining: u128,
    cost: u128,
    prefix_bound: u128,
    end: u64,
    link: Link,
}

impl State {
    fn bound(self) -> u128 {
        // The two terms concern disjoint jobs. Validation bounds their sum
        // by the total tardiness cost if every job finished at the horizon.
        self.cost.checked_add(self.prefix_bound).unwrap()
    }
}

fn members(mut mask: u128) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let i = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(i)
    })
}

struct Search<'a> {
    problem: &'a Problem,
    successors: Vec<u128>,
    earliest: Vec<u128>,
    root: State,
}

impl<'a> Search<'a> {
    fn new(p: &'a Problem, bound: BeamBound) -> Self {
        let n = p.jobs.len();
        // Swapping an inverted pair brings the intervening jobs forward.
        // The earlier due date and higher weight ensure that the first job's
        // tardiness reduction pays for any tardiness increase of the second.
        // Among tied optima, the lexicographically first order by the key
        // below respects every such pair.
        let mut successors = vec![0; n];
        for (i, a) in p.jobs.iter().enumerate() {
            for (j, b) in p.jobs.iter().enumerate() {
                if a.processing_time <= b.processing_time
                    && a.due_date <= b.due_date
                    && a.weight >= b.weight
                    && (a.processing_time, a.due_date, Reverse(a.weight), i)
                        < (b.processing_time, b.due_date, Reverse(b.weight), j)
                {
                    successors[i] |= 1 << j;
                }
            }
        }
        let earliest: Vec<_> = p
            .jobs
            .iter()
            .map(|job| match bound {
                BeamBound::Zero => 0,
                BeamBound::EarliestCompletion => wt::penalty(job, job.processing_time),
            })
            .collect();
        let root = State {
            remaining: u128::MAX >> (MAX_JOBS - n),
            cost: 0,
            prefix_bound: earliest.iter().sum(),
            end: p.horizon,
            link: Link { parent: 0, job: 0 },
        };
        Self {
            problem: p,
            successors,
            earliest,
            root,
        }
    }

    fn eligible(&self, state: State) -> u128 {
        let mut eligible = 0;
        for i in members(state.remaining) {
            if state.remaining & self.successors[i] != 0 {
                continue;
            }
            let bit = 1 << i;
            // Moving an on-time maximal job to the end preserves precedence
            // and advances every displaced job.
            let job = &self.problem.jobs[i];
            if job.weight == 0 || state.end as i128 <= job.due_date as i128 {
                return bit;
            }
            eligible |= bit;
        }
        eligible
    }

    fn pass(
        &self,
        width: usize,
        best: &mut Solution,
        stats: &mut BeamStats,
        budget: &mut Budget,
    ) -> Result<bool, String> {
        let n = self.problem.jobs.len();
        let mut layers: Vec<Vec<Link>> = Vec::with_capacity(n);
        let mut current = vec![self.root];
        let mut next = Vec::new();
        let mut predecessor_bytes = 0;
        let mut dropped_bound = u128::MAX;

        for depth in 0..n {
            let incumbent = stats.objective.unwrap();
            next.reserve(current.len() * (n - depth));
            stats.peak_bytes = stats.peak_bytes.max(
                (current.capacity() + next.capacity()) * size_of::<State>()
                    + predecessor_bytes
                    + layers.capacity() * size_of::<Vec<Link>>(),
            );
            for (parent, state) in current.iter().copied().enumerate() {
                if !budget.tick() {
                    return Ok(false);
                }
                stats.expanded += 1;
                if state.bound() >= incumbent && depth + 1 < n {
                    continue;
                }
                for job in members(self.eligible(state)) {
                    let data = &self.problem.jobs[job];
                    let child = State {
                        remaining: state.remaining ^ (1 << job),
                        cost: state
                            .cost
                            .checked_add(wt::penalty(data, state.end))
                            .unwrap(),
                        prefix_bound: state.prefix_bound - self.earliest[job],
                        end: state.end - data.processing_time,
                        link: Link {
                            parent: parent as u32,
                            job: job as u8,
                        },
                    };
                    if depth + 1 == n && child.cost <= stats.heuristic_objective.unwrap() {
                        stats
                            .seconds_to_match_heuristic
                            .get_or_insert_with(|| budget.elapsed());
                    }
                    if child.bound() < incumbent {
                        next.push(child);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            // Sorting the whole layer can take tens of milliseconds. Reserve
            // a small return margin plus a size-dependent sort allowance.
            // An unfinished layer cannot certify optimality.
            if budget.remaining() <= 0.003 + 0.000_000_25 * next.len() as f64 {
                stats.time_guard = true;
                return Ok(false);
            }
            // For a given remaining set the prefix cost and its lower bound
            // depend only on the set. Keep the cheapest accumulated suffix.
            next.sort_unstable_by_key(|s| (s.remaining, s.cost, s.link.parent));
            next.dedup_by_key(|s| s.remaining);
            if next.len() > width {
                let (_, first_dropped, _) =
                    next.select_nth_unstable_by_key(width, |s| (s.bound(), s.remaining));
                dropped_bound = dropped_bound.min(first_dropped.bound());
                next.truncate(width);
            }
            if depth + 1 == n {
                let leaf = next[0];
                let mut order = vec![usize::from(leaf.link.job)];
                let mut parent = leaf.link.parent;
                for layer in layers.iter().rev() {
                    let link = layer[parent as usize];
                    order.push(usize::from(link.job));
                    parent = link.parent;
                }
                let solution = wt::compact(self.problem, &[order]);
                super::check(self.problem, &solution)?;
                if wt::evaluate(self.problem, &solution)? != leaf.cost {
                    return Err("beam objective disagrees with the reconstructed schedule".into());
                }
                *best = solution;
                stats.objective = Some(leaf.cost);
                budget.record(leaf.cost as f64);
                break;
            }
            let links: Vec<_> = next.iter().map(|s| s.link).collect();
            predecessor_bytes += links.capacity() * size_of::<Link>();
            layers.push(links);
            std::mem::swap(&mut current, &mut next);
            next.clear();
        }
        Ok(dropped_bound >= stats.objective.unwrap())
    }
}

/// Runs the existing solver, then spends the remaining shared budget on
/// backward subset search. The experimental beam supports one machine and a
/// horizon equal to the total processing time. An infeasible shorter horizon
/// returns no schedule. Small cases use the existing dense subset solver.
pub fn solve_one_machine_beam(
    p: &Problem,
    initial: Option<&Solution>,
    bound: BeamBound,
    budget: &mut Budget,
) -> Result<(Option<Solution>, BeamStats), String> {
    if p.machines != 1 {
        return Err("tardiness beam requires one machine".into());
    }
    wt::validate(p)?;
    let total: u64 = p.jobs.iter().map(|j| j.processing_time).sum();
    if p.horizon > total {
        return Err("tardiness beam requires a horizon equal to the total processing time".into());
    }
    let mut stats = BeamStats::default();
    if let Some(solution) = initial {
        super::check(p, solution)?;
    }
    let mut dense_proof = false;
    let Some(mut best) = wt::solve_with_single_machine_proof(p, initial, budget, &mut dense_proof)?
    else {
        return Ok((None, stats));
    };
    let objective = wt::evaluate(p, &best)?;
    stats.objective = Some(objective);
    stats.heuristic_objective = Some(objective);
    // Returning a valid zero-cost schedule proves optimality without a pass.
    stats.optimal = objective == 0 || dense_proof || p.jobs.len() == 1;
    let n = p.jobs.len();
    if stats.optimal || budget.construct_only() || budget.stopped() || !(19..=MAX_JOBS).contains(&n)
    {
        return Ok((Some(best), stats));
    }
    let search = Search::new(p, bound);
    // Each side reserves up to width*n states. Vec::reserve can double an
    // existing capacity. There are at most n layers of width predecessor links.
    let max_width = (WORKSPACE_BYTES - n * size_of::<Vec<Link>>())
        / (n * (4 * size_of::<State>() + size_of::<Link>()));
    let mut width = INITIAL_WIDTH.min(max_width);
    while !budget.stopped() {
        stats.passes += 1;
        stats.max_width = width;
        stats.optimal = search.pass(width, &mut best, &mut stats, budget)?;
        if stats.optimal || stats.time_guard || width == max_width {
            break;
        }
        width = (2 * width).min(max_width);
    }
    Ok((Some(best), stats))
}

/// JSON adapter for the opt-in Python entry point.
pub fn run_one_machine_beam_json(
    request: &str,
    bound: BeamBound,
    mut budget: Budget,
) -> Result<String, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        problem: Problem,
        solution: Option<Solution>,
    }

    #[derive(Serialize)]
    struct Outcome {
        solution: Option<Solution>,
        stop_reason: &'static str,
        moves: u64,
        elapsed_seconds: f64,
        first_feasible_seconds: Option<f64>,
        improvements: u64,
        beam: BeamStats,
    }

    let Request { problem, solution } =
        serde_json::from_str(request).map_err(|e| format!("invalid request: {e}"))?;
    let (solution, beam) = solve_one_machine_beam(&problem, solution.as_ref(), bound, &mut budget)?;
    serde_json::to_string(&Outcome {
        solution,
        stop_reason: budget.stop_reason(),
        moves: budget.moves(),
        elapsed_seconds: budget.elapsed(),
        first_feasible_seconds: budget.first_feasible_seconds(),
        improvements: budget.improvements(),
        beam,
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parallel::compact_tardiness::{check, Job};
    use crate::Cancellation;

    fn instance(n: usize, mut seed: u64) -> Problem {
        let mut draw = |limit| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) % limit
        };
        let jobs: Vec<_> = (0..n)
            .map(|_| Job {
                processing_time: 1 + draw(9),
                weight: draw(11),
                due_date: draw(5 * n as u64) as i64 - 4,
            })
            .collect();
        let horizon = jobs.iter().map(|job| job.processing_time).sum();
        Problem {
            jobs,
            machines: 1,
            horizon,
        }
    }

    // Compute every remaining subset's optimum via forward enumeration.
    fn enumerate(p: &Problem, left: u128, start: u64) -> u128 {
        members(left)
            .map(|i| {
                let job = &p.jobs[i];
                let end = start + job.processing_time;
                job.weight as u128 * (end as i128 - job.due_date as i128).max(0) as u128
                    + enumerate(p, left ^ (1 << i), end)
            })
            .min()
            .unwrap_or(0)
    }

    #[test]
    fn bounds_and_dominance_preserve_every_tiny_subset_optimum() {
        for seed in 0..48 {
            let p = instance(7, seed);
            for bound in [BeamBound::Zero, BeamBound::EarliestCompletion] {
                let search = Search::new(&p, bound);
                for remaining in 1..=search.root.remaining {
                    let end = members(remaining).map(|i| p.jobs[i].processing_time).sum();
                    let prefix_bound = members(remaining).map(|i| search.earliest[i]).sum();
                    let state = State {
                        remaining,
                        end,
                        prefix_bound,
                        ..search.root
                    };
                    let optimum = enumerate(&p, remaining, 0);
                    assert!(state.bound() <= optimum, "{seed} {remaining}");
                    let restricted = members(search.eligible(state))
                        .map(|i| {
                            let j = &p.jobs[i];
                            (end as i128 - j.due_date as i128).max(0) as u128 * j.weight as u128
                                + enumerate(&p, remaining ^ (1 << i), 0)
                        })
                        .min();
                    assert_eq!(restricted, Some(optimum), "{seed} {remaining}");
                }
                let mut best = wt::compact(&p, &[(0..p.jobs.len()).collect()]);
                let mut stats = BeamStats {
                    objective: Some(wt::evaluate(&p, &best).unwrap()),
                    heuristic_objective: Some(wt::evaluate(&p, &best).unwrap()),
                    ..BeamStats::default()
                };
                assert!(search
                    .pass(
                        128,
                        &mut best,
                        &mut stats,
                        &mut Budget::new(1., 100_000, 41)
                    )
                    .unwrap());
                assert_eq!(
                    stats.objective,
                    Some(enumerate(&p, search.root.remaining, 0))
                );
                assert_eq!(check(&p, &best).unwrap(), stats.objective.unwrap() as f64);
            }
        }
    }

    #[test]
    fn width_pruning_cannot_claim_a_false_proof() {
        let mut saw_unproven = false;
        for seed in 0..32 {
            let p = instance(7, seed);
            let search = Search::new(&p, BeamBound::EarliestCompletion);
            let mut best = wt::compact(&p, &[(0..p.jobs.len()).collect()]);
            let mut stats = BeamStats {
                objective: Some(wt::evaluate(&p, &best).unwrap()),
                heuristic_objective: Some(wt::evaluate(&p, &best).unwrap()),
                ..BeamStats::default()
            };
            let proof = search
                .pass(1, &mut best, &mut stats, &mut Budget::new(1., 100_000, 41))
                .unwrap();
            let optimum = enumerate(&p, search.root.remaining, 0);
            if proof {
                assert_eq!(stats.objective, Some(optimum));
            } else {
                saw_unproven = true;
            }
        }
        assert!(saw_unproven);
    }

    #[test]
    fn limits_preserve_a_checked_incumbent() {
        let p = instance(28, 91);
        let mut incumbent = wt::compact(&p, &[(0..28).rev().collect()]);
        let cost = wt::evaluate(&p, &incumbent).unwrap();
        let cancellation = Cancellation::default();
        cancellation.cancel();
        let mut budget = Budget::new(1., 100_000, 41).with_cancellation(cancellation);
        let (solution, stats) = solve_one_machine_beam(
            &p,
            Some(&incumbent),
            BeamBound::EarliestCompletion,
            &mut budget,
        )
        .unwrap();
        assert_eq!(check(&p, &solution.unwrap()).unwrap(), cost as f64);
        assert_eq!(budget.stop_reason(), "cancelled");
        assert_eq!(stats.expanded, 0);
        assert!(!stats.optimal);

        incumbent.schedule[0][0].start_time = 1;
        assert!(
            solve_one_machine_beam(&p, Some(&incumbent), BeamBound::Zero, &mut budget,).is_err()
        );

        let (solution, stats) =
            solve_one_machine_beam(&p, None, BeamBound::Zero, &mut Budget::new(1., 5, 41)).unwrap();
        check(&p, &solution.unwrap()).unwrap();
        assert_eq!(stats.expanded, 0);
        assert!(!stats.optimal);

        let search = Search::new(&p, BeamBound::Zero);
        let mut best = wt::compact(&p, &[(0..28).collect()]);
        let initial = wt::evaluate(&p, &best).unwrap();
        let mut stats = BeamStats {
            objective: Some(initial),
            heuristic_objective: Some(initial),
            ..BeamStats::default()
        };
        let mut budget = Budget::new(1., 1, 41);
        assert!(!search.pass(32, &mut best, &mut stats, &mut budget).unwrap());
        assert_eq!(stats.expanded, 1);
        assert_eq!(check(&p, &best).unwrap(), initial as f64);
    }

    #[test]
    fn handles_thresholds_wide_masks_horizons_and_large_weights() {
        for n in [18, 19, 24, 40, 50, 100, 128, 129] {
            let p = Problem {
                jobs: vec![
                    Job {
                        processing_time: 1,
                        weight: u64::MAX,
                        due_date: 0
                    };
                    n
                ],
                machines: 1,
                horizon: n as u64,
            };
            let (solution, stats) = solve_one_machine_beam(
                &p,
                None,
                BeamBound::EarliestCompletion,
                &mut Budget::new(3., 1_000_000, 41),
            )
            .unwrap();
            let expected = u64::MAX as u128 * (n * (n + 1) / 2) as u128;
            assert_eq!(stats.objective, Some(expected), "{n}");
            assert_eq!(check(&p, &solution.unwrap()).unwrap(), expected as f64);
            assert_eq!(stats.optimal, n <= 128);
            assert!(stats.peak_bytes <= WORKSPACE_BYTES);
        }

        let mut p = instance(19, 11);
        p.horizon -= 1;
        let (solution, _) =
            solve_one_machine_beam(&p, None, BeamBound::Zero, &mut Budget::new(1., 1000, 41))
                .unwrap();
        assert!(solution.is_none());
        p.horizon += 1;
        for job in &mut p.jobs {
            job.due_date = i64::MAX;
        }
        let (_, stats) = solve_one_machine_beam(
            &p,
            None,
            BeamBound::EarliestCompletion,
            &mut Budget::new(1., 1000, 41),
        )
        .unwrap();
        assert_eq!(stats.objective, Some(0));
        assert!(stats.optimal);
        assert_eq!(stats.expanded, 0);
    }
}
