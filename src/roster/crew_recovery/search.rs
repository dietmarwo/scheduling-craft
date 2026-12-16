mod meet;
use super::{
    check, connect, drive, finish, route_cost, Budget, Completion, Duty, Problem, Solution,
};

struct OptionRow {
    duty: usize,
    options: Vec<Route>,
}

struct Route {
    completion: Completion,
    cost: f64,
    reduced: f64,
}

impl Route {
    fn new(p: &Problem, d: &Duty, completion: Completion) -> Self {
        let cost = route_cost(p, d, &completion);
        let reward: f64 = completion
            .tasks
            .iter()
            .map(|&id| p.tasks[id].cancellation_cost)
            .sum();
        Self {
            completion,
            cost,
            reduced: cost - reward,
        }
    }
}

// Bound per-duty storage and graph traversal on dense timetables. The checked
// incumbent remains in every row even when only part of the graph is visited.
const MAX_ROUTES: usize = 2048;
const MAX_ARC_CHECKS: usize = 16384;

struct Storage {
    options_left: usize,
    ids_left: usize,
}

impl Storage {
    fn reserve(&mut self, ids: usize) -> Option<()> {
        if self.options_left == 0 || ids > self.ids_left {
            return None;
        }
        self.options_left -= 1;
        self.ids_left -= ids;
        Some(())
    }
}

struct Prefix {
    station: usize,
    ready: u32,
    uses_taxi: bool,
    next: usize,
}

fn routes(
    p: &Problem,
    d: &Duty,
    ordered: &[usize],
    incumbent: &Completion,
    budget: &mut Budget,
    storage: &mut Storage,
) -> Option<Vec<Route>> {
    storage.reserve(incumbent.tasks.len())?;
    let mut options = vec![Route::new(p, d, incumbent.clone())];
    let mut eligible = Vec::new();
    for &id in ordered {
        if !budget.tick() {
            return None;
        }
        let task = &p.tasks[id];
        if task.arrival <= d.latest_end && drive(d, task) {
            eligible.push(id);
        }
    }
    let mut path = Vec::new();
    let mut stack = vec![Prefix {
        station: d.current_station,
        ready: d.ready,
        uses_taxi: false,
        next: 0,
    }];
    let mut arc_checks = 0;
    while let Some(prefix) = stack.last_mut() {
        if let Some(&id) = eligible.get(prefix.next) {
            if arc_checks == MAX_ARC_CHECKS || options.len() == MAX_ROUTES || !budget.tick() {
                break;
            }
            arc_checks += 1;
            prefix.next += 1;
            let task = &p.tasks[id];
            let gap = if path.is_empty() {
                0
            } else {
                p.minimum_connection
            };
            let Some(taxi) = connect(p, prefix.station, prefix.ready, task, gap) else {
                continue;
            };
            let next = Prefix {
                station: task.arrival_station,
                ready: task.arrival,
                uses_taxi: prefix.uses_taxi || taxi,
                next: prefix.next,
            };
            path.push(id);
            if path != incumbent.tasks {
                if let Some((return_station, return_time, taxi, relief_release)) =
                    finish(p, d, next.station, next.ready)
                {
                    storage.reserve(path.len())?;
                    options.push(Route::new(
                        p,
                        d,
                        Completion {
                            tasks: path.clone(),
                            uses_taxi: next.uses_taxi || taxi,
                            relief_release,
                            return_station,
                            return_time,
                        },
                    ));
                }
            }
            stack.push(next);
        } else {
            stack.pop();
            path.pop();
        }
    }
    for tasks in [&[][..], &d.original_tasks] {
        if budget.stopped() {
            break;
        }
        let mut exists = false;
        for option in &options {
            if budget.interrupted() {
                return None;
            }
            if option.completion.tasks == tasks {
                exists = true;
                break;
            }
        }
        if !exists {
            if storage.options_left == 0 || tasks.len() > storage.ids_left {
                return None;
            }
            if let Some(route) = super::completion(p, d, tasks) {
                storage.reserve(route.tasks.len())?;
                options.push(Route::new(p, d, route));
            }
        }
    }
    options.sort_by(|a, b| a.reduced.total_cmp(&b.reduced));
    Some(options)
}

pub(super) fn improve(
    p: &Problem,
    ordered: &[usize],
    answer: &mut Solution,
    best: f64,
    budget: &mut Budget,
) {
    improve_with_storage(
        p,
        ordered,
        answer,
        best,
        budget,
        Storage {
            options_left: 32_768,
            ids_left: 262_144,
        },
    );
}

fn improve_with_storage(
    p: &Problem,
    ordered: &[usize],
    answer: &mut Solution,
    mut best: f64,
    budget: &mut Budget,
    mut storage: Storage,
) {
    if p.duties.is_empty()
        || p.duties.len() > storage.options_left
        || best == 0.0
        || budget.stopped()
    {
        return;
    }
    let mut rows = Vec::with_capacity(p.duties.len());
    for (duty, d) in p.duties.iter().enumerate() {
        if budget.stopped() {
            return;
        }
        let Some(options) = routes(
            p,
            d,
            ordered,
            &answer.completions[duty],
            budget,
            &mut storage,
        ) else {
            return;
        };
        rows.push(OptionRow { duty, options });
    }
    if budget.stopped() {
        return;
    }
    rows.sort_by_key(|row| row.options.len());
    if meet::join(p, &rows, answer, best, budget) {
        return;
    }

    let mut last_cover = vec![0; p.tasks.len()];
    let mut min_remaining = vec![0.0; rows.len() + 1];
    for (depth, row) in rows.iter().enumerate().rev() {
        if budget.stopped() {
            return;
        }
        let mut min_cost = f64::INFINITY;
        for route in &row.options {
            min_cost = min_cost.min(route.cost);
            for ids in route.completion.tasks.chunks(256) {
                if budget.interrupted() {
                    return;
                }
                for &id in ids {
                    last_cover[id] = last_cover[id].max(depth + 1);
                }
            }
        }
        min_remaining[depth] = min_remaining[depth + 1] + min_cost;
    }

    let mut coverage = vec![0usize; p.tasks.len()];
    let mut next = vec![0; rows.len() + 1];
    let mut prefix_cost = vec![0.0; rows.len() + 1];
    let mut depth = 0;
    while budget.tick() {
        if depth < rows.len() && next[depth] < rows[depth].options.len() {
            let option = &rows[depth].options[next[depth]];
            next[depth] += 1;
            for &id in &option.completion.tasks {
                coverage[id] += 1;
            }
            prefix_cost[depth + 1] = prefix_cost[depth] + option.cost;
            depth += 1;
            let mut cancellation = 0.0;
            for (id, task) in p.tasks.iter().enumerate() {
                if id.is_multiple_of(256) && budget.interrupted() {
                    return;
                }
                if coverage[id] == 0 && last_cover[id] <= depth {
                    cancellation += task.cancellation_cost;
                }
            }
            let bound = prefix_cost[depth] + min_remaining[depth] + cancellation;
            // The bound and checker can sum the same terms in different orders.
            let tolerance = f64::EPSILON * (rows.len() + p.tasks.len() + 4) as f64 * best.max(1.0);
            if bound <= best + tolerance {
                if depth < rows.len() {
                    continue;
                }
                let mut candidate = answer.clone();
                for (level, row) in rows.iter().enumerate() {
                    if budget.interrupted() {
                        return;
                    }
                    candidate.completions[row.duty] =
                        row.options[next[level] - 1].completion.clone();
                }
                if let Ok(value) = check(p, &candidate) {
                    if value < best {
                        *answer = candidate;
                        best = value;
                        budget.record(value);
                        if value == 0.0 {
                            return;
                        }
                    }
                }
            }
        }
        if depth == 0 {
            break;
        }
        next[depth] = 0;
        depth -= 1;
        for &id in &rows[depth].options[next[depth] - 1].completion.tasks {
            coverage[id] -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::crew_recovery::{completion, tests::micro, Task};

    #[test]
    fn join_and_general_search_charge_each_uncovered_task_once() {
        for extra in [0, 14] {
            let mut p = micro();
            p.duties.resize(4, p.duties[0].clone());
            for i in 0..5 + extra {
                p.tasks.push(Task {
                    departure_station: 0,
                    arrival_station: 0,
                    departure: 10,
                    arrival: 20,
                    required_license: Some(usize::from(i >= 5)),
                    cancellation_cost: if i < 5 {
                        [3., 13., 14., 15., 16.][i]
                    } else {
                        0.5
                    },
                });
            }
            let mut answer = Solution {
                completions: p
                    .duties
                    .iter()
                    .map(|d| completion(&p, d, &[]).unwrap())
                    .collect(),
            };
            let best = check(&p, &answer).unwrap();
            let mut budget = Budget::new(10., 100_000, 1);
            let order = (0..p.tasks.len()).collect::<Vec<_>>();
            improve(&p, &order, &mut answer, best, &mut budget);
            assert_eq!(check(&p, &answer), Ok(31. + extra as f64 * 0.5));
        }
    }

    #[test]
    fn aggregate_storage_caps_keep_the_incumbent() {
        let mut p = micro();
        p.tasks.push(Task {
            departure_station: 0,
            arrival_station: 0,
            departure: 10,
            arrival: 20,
            required_license: Some(0),
            cancellation_cost: 20.0,
        });
        p.duties.push(p.duties[0].clone());
        let incumbent = Solution {
            completions: p
                .duties
                .iter()
                .map(|d| completion(&p, d, &[]).unwrap())
                .collect(),
        };
        let best = check(&p, &incumbent).unwrap();
        for (options_left, ids_left, objective) in [(3, 2, 20.0), (4, 1, 20.0), (4, 2, 7.0)] {
            let mut answer = incumbent.clone();
            let mut budget = Budget::new(10.0, 100, 1);
            improve_with_storage(
                &p,
                &[0],
                &mut answer,
                best,
                &mut budget,
                Storage {
                    options_left,
                    ids_left,
                },
            );
            assert_eq!(check(&p, &answer), Ok(objective));
            if objective == best {
                assert_eq!(answer.completions, incumbent.completions);
            }
        }
    }
}
