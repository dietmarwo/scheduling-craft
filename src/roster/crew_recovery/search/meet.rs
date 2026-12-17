//! Join groups of duties by the union of tasks they cover. Coverage may overlap.
use super::{check, Budget, OptionRow, Problem, Solution};

const MAX_TASKS: usize = 18;
const MAX_DUTIES: usize = 16;
const MAX_COMBINATIONS: usize = 2_000_000;
const BATCH: usize = 32;

#[derive(Clone, Copy)]
struct Entry {
    cost: f64,
    index: usize,
}

struct Group<'a> {
    rows: Vec<(&'a OptionRow, Vec<usize>)>,
    count: usize,
}

impl Group<'_> {
    // Mixed-radix indices also let us recover a witness without keeping paths
    // for every state of the transform.
    fn score(&self, mut index: usize) -> (usize, f64) {
        let mut mask = 0;
        let mut cost = 0.;
        for (row, masks) in &self.rows {
            let digit = index % masks.len();
            index /= masks.len();
            mask |= masks[digit];
            cost += row.options[digit].cost;
        }
        (mask, cost)
    }

    fn fill(&self, mut index: usize, candidate: &mut Solution) {
        for (row, masks) in &self.rows {
            let route = &row.options[index % masks.len()];
            index /= masks.len();
            candidate.completions[row.duty] = route.completion.clone();
        }
    }
}

// False selects the general search. Only complete combinations are reported.
pub(super) fn join(
    p: &Problem,
    rows: &[OptionRow],
    answer: &mut Solution,
    mut best: f64,
    budget: &mut Budget,
) -> bool {
    if p.tasks.len() > MAX_TASKS || rows.len() > MAX_DUTIES || rows.len() < 2 {
        return false;
    }
    let mut groups = [0, 1].map(|_| Group {
        rows: Vec::new(),
        count: 1,
    });
    for row in rows.iter().rev() {
        let i = usize::from(groups[0].count > groups[1].count);
        let group = &mut groups[i];
        group.count = group.count.saturating_mul(row.options.len());
        if group.count > MAX_COMBINATIONS {
            return false;
        }
        let mut masks = Vec::with_capacity(row.options.len());
        for (k, route) in row.options.iter().enumerate() {
            if k.is_multiple_of(BATCH) && !budget.tick() {
                return true;
            }
            masks.push(
                route
                    .completion
                    .tasks
                    .iter()
                    .fold(0, |mask, &t| mask | (1 << t)),
            );
        }
        group.rows.push((row, masks));
    }
    let [left, right] = groups;
    let size = 1 << p.tasks.len();
    let mut table = vec![
        Entry {
            cost: f64::INFINITY,
            index: 0
        };
        size
    ];
    for index in 0..right.count {
        if index.is_multiple_of(BATCH) && !budget.tick() {
            return true;
        }
        let (mask, cost) = right.score(index);
        if cost < table[mask].cost {
            table[mask] = Entry { cost, index };
        }
    }
    // Transform exact coverage into the minimum cost to satisfy each request.
    // An extra covered task is free. A missing task incurs one cancellation.
    for (bit, task) in p.tasks.iter().enumerate() {
        let flag = 1 << bit;
        for i in 0..size / 2 {
            if i.is_multiple_of(BATCH) && !budget.tick() {
                return true;
            }
            let lo = i + (i & !(flag - 1));
            let hi = lo + flag;
            let (a, b) = (table[lo], table[hi]);
            if b.cost < a.cost {
                table[lo] = b;
            } else if a.cost + task.cancellation_cost < b.cost {
                table[hi] = Entry {
                    cost: a.cost + task.cancellation_cost,
                    index: a.index,
                };
            }
        }
    }
    for index in 0..left.count {
        if index.is_multiple_of(BATCH) && !budget.tick() {
            return true;
        }
        let (mask, cost) = left.score(index);
        let partner = table[(size - 1) ^ mask];
        if cost + partner.cost < best {
            let mut candidate = answer.clone();
            left.fill(index, &mut candidate);
            right.fill(partner.index, &mut candidate);
            if let Ok(value) = check(p, &candidate) {
                if value < best {
                    *answer = candidate;
                    best = value;
                    budget.record(value);
                    if value == 0. {
                        break;
                    }
                }
            }
        }
    }
    true
}
