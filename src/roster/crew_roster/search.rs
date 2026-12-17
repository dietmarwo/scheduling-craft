//! A bounded legal-roster master for improving the construction incumbent.
use super::{check, eligible, legal, Budget, CrewMember, Problem, Solution, DAY};

use std::cmp::Reverse;

const MAX_PAIRINGS: usize = u64::BITS as usize;
const MAX_CREW: usize = 64;
const MAX_COLUMNS: usize = 131_072;
// Prefixes are not pruned by legality, so bound the enumeration tree too.
const MAX_NODES: usize = 2 * MAX_COLUMNS;

#[derive(Clone, Copy)]
struct Column {
    mask: u64,
    coverage: u64,
}

struct MemberColumns {
    member: usize,
    columns: Vec<Column>,
    support: u64,
}

fn bits(mut mask: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let first = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(first)
    })
}

#[derive(Clone, Copy)]
struct Usage {
    end: u32,
    monthly: u64,
    rolling: u64,
    crosses: u32,
}

struct Enumerate<'a> {
    problem: &'a Problem,
    member: &'a CrewMember,
    chronological: &'a [usize],
    columns: &'a mut Vec<Column>,
    remaining_columns: &'a mut usize,
    remaining_nodes: &'a mut usize,
    budget: &'a mut Budget,
    ticks: u8,
}

impl Enumerate<'_> {
    fn routes(
        &mut self,
        route: &mut Vec<usize>,
        available: u64,
        column: Column,
        usage: Usage,
    ) -> bool {
        let p = self.problem;
        if *self.remaining_nodes == 0 {
            return false;
        }
        *self.remaining_nodes -= 1;
        if legal(p, self.member, route) {
            if *self.remaining_columns == 0 {
                return false;
            }
            *self.remaining_columns -= 1;
            self.columns.push(column);
        }
        // Reserve and spread rules can make an extension legal even when its
        // prefix fails the checker. Only prune by resources that cannot improve.
        let mut later = available;
        for j in bits(available) {
            let bit = 1 << j;
            later &= !bit;
            if !self.budget.tick_small(&mut self.ticks) {
                return false;
            }
            let pair = &p.pairings[self.chronological[j]];
            let next = Usage {
                end: pair.arrival,
                monthly: usage.monthly + u64::from(pair.flight_minutes),
                rolling: usage.rolling
                    + u64::from(pair.flight_minutes)
                        * u64::from(pair.departure < p.rules.rolling_days * DAY),
                crosses: usage.crosses + u32::from(pair.cross_base),
            };
            if pair.departure < usage.end
                || next.monthly > u64::from(p.rules.monthly_flight_limit)
                || next.rolling > u64::from(p.rules.rolling_flight_limit)
                || next.crosses > p.rules.max_cross_base
            {
                continue;
            }
            route.push(self.chronological[j]);
            let complete = self.routes(
                route,
                later,
                Column {
                    mask: column.mask | bit,
                    coverage: column.coverage + u64::from(pair.uncovered_minutes),
                },
                next,
            );
            route.pop();
            if !complete {
                return false;
            }
        }
        true
    }
}

fn make_columns(
    p: &Problem,
    chronological: &[usize],
    budget: &mut Budget,
) -> Option<Vec<MemberColumns>> {
    let mut rows = Vec::with_capacity(p.crew.len());
    let mut remaining_columns = MAX_COLUMNS;
    let mut remaining_nodes = MAX_NODES;
    for (member, crew) in p.crew.iter().enumerate() {
        if !budget.tick() {
            return None;
        }
        let available = chronological
            .iter()
            .enumerate()
            .filter(|&(_, &pair)| eligible(crew, &p.pairings[pair]))
            .fold(0, |mask, (j, _)| mask | (1 << j));
        let mut usage = Usage {
            end: 0,
            monthly: 0,
            rolling: u64::from(crew.prior_flight_minutes),
            crosses: 0,
        };
        for activity in &crew.fixed_activities {
            if activity.start < p.horizon_days * DAY {
                usage.monthly += u64::from(activity.flight_minutes);
            }
            if activity.start < p.rules.rolling_days * DAY {
                usage.rolling += u64::from(activity.flight_minutes);
            }
        }
        let mut columns = Vec::new();
        if !(Enumerate {
            problem: p,
            member: crew,
            chronological,
            columns: &mut columns,
            remaining_columns: &mut remaining_columns,
            remaining_nodes: &mut remaining_nodes,
            budget,
            ticks: 0,
        })
        .routes(
            &mut Vec::new(),
            available,
            Column {
                mask: 0,
                coverage: 0,
            },
            usage,
        ) || columns.is_empty()
        {
            return None;
        }
        let support = columns.iter().fold(0, |mask, option| mask | option.mask);
        columns.sort_unstable_by_key(|c| (Reverse(c.coverage), c.mask));
        rows.push(MemberColumns {
            member,
            columns,
            support,
        });
    }
    rows.sort_unstable_by_key(|r| (r.columns.len(), r.member));
    Some(rows)
}

struct Master<'a> {
    problem: &'a Problem,
    chronological: Vec<usize>,
    rows: Vec<MemberColumns>,
    weights: Vec<u64>,
    capacity: Vec<usize>,
    suffix_support: Vec<Vec<usize>>,
    suffix_coverage: Vec<u64>,
    selected: Vec<u64>,
    incumbent: Option<Solution>,
    incumbent_coverage: Option<u64>,
    incumbent_objective: Option<f64>,
    budget: &'a mut Budget,
    ticks: u8,
}

impl Master<'_> {
    fn search(&mut self, depth: usize, coverage: u64, saturated: u64) -> Result<(), String> {
        if depth == self.rows.len() {
            if self.incumbent_coverage.is_none_or(|old| coverage > old) {
                let mut rosters = vec![Vec::new(); self.rows.len()];
                for (row, &mask) in self.rows.iter().zip(&self.selected) {
                    rosters[row.member] = bits(mask).map(|j| self.chronological[j]).collect();
                }
                let solution = Solution { rosters };
                // A candidate that fails the check is dropped, never an error.
                let Ok(objective) = check(self.problem, &solution) else {
                    return Ok(());
                };
                self.incumbent_coverage = Some(coverage);
                if self.incumbent_objective.is_none_or(|old| objective < old) {
                    self.incumbent = Some(solution);
                    self.incumbent_objective = Some(objective);
                    self.budget.record(objective);
                }
            }
            return Ok(());
        }

        let support_bound = self.suffix_support[depth]
            .iter()
            .zip(&self.capacity)
            .zip(&self.weights)
            .map(|((&support, &capacity), &weight)| support.min(capacity) as u64 * weight)
            .sum::<u64>();
        let bound = coverage + support_bound.min(self.suffix_coverage[depth]);
        for index in 0..self.rows[depth].columns.len() {
            if !self.budget.tick_small(&mut self.ticks) {
                break;
            }
            let column = self.rows[depth].columns[index];
            let tail_bound = coverage + column.coverage + self.suffix_coverage[depth + 1];
            if self
                .incumbent_coverage
                .is_some_and(|best| bound.min(tail_bound) <= best)
            {
                break;
            }
            if saturated & column.mask != 0 {
                continue;
            }
            let mut next_saturated = saturated;
            for j in bits(column.mask) {
                self.capacity[j] -= 1;
                if self.capacity[j] == 0 {
                    next_saturated |= 1 << j;
                }
            }
            self.selected[depth] = column.mask;
            self.search(depth + 1, coverage + column.coverage, next_saturated)?;
            for j in bits(column.mask) {
                self.capacity[j] += 1;
            }
        }
        Ok(())
    }
}

pub(super) fn improve(
    p: &Problem,
    incumbent: Option<Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    if budget.construct_only() || budget.stopped() || p.crew.len() > MAX_CREW {
        return Ok(incumbent);
    }
    let incumbent_objective = incumbent.as_ref().map(|s| check(p, s)).transpose()?;
    if incumbent_objective == Some(0.0) {
        return Ok(incumbent);
    }
    let mut chronological: Vec<_> = p
        .pairings
        .iter()
        .enumerate()
        .filter_map(|(i, pair)| (pair.demand > 0).then_some(i))
        .take(MAX_PAIRINGS + 1)
        .collect();
    if chronological.len() > MAX_PAIRINGS {
        return Ok(incumbent);
    }
    chronological.sort_unstable_by_key(|&i| (p.pairings[i].departure, i));
    let Some(rows) = make_columns(p, &chronological, budget) else {
        return Ok(incumbent);
    };

    let mut suffix_support = vec![vec![0; chronological.len()]; rows.len() + 1];
    let mut suffix_coverage = vec![0; rows.len() + 1];
    for (depth, row) in rows.iter().enumerate().rev() {
        let (prefix, tail) = suffix_support.split_at_mut(depth + 1);
        prefix[depth].copy_from_slice(&tail[0]);
        for j in bits(row.support) {
            prefix[depth][j] += 1;
        }
        suffix_coverage[depth] = suffix_coverage[depth + 1] + row.columns[0].coverage;
    }
    let incumbent_coverage = incumbent.as_ref().map(|s| {
        s.rosters
            .iter()
            .flatten()
            .map(|&i| u64::from(p.pairings[i].uncovered_minutes))
            .sum()
    });
    let mut master = Master {
        problem: p,
        weights: chronological
            .iter()
            .map(|&i| u64::from(p.pairings[i].uncovered_minutes))
            .collect(),
        capacity: chronological
            .iter()
            .map(|&i| p.pairings[i].demand)
            .collect(),
        chronological,
        rows,
        suffix_support,
        suffix_coverage,
        selected: vec![0; p.crew.len()],
        incumbent,
        incumbent_objective,
        incumbent_coverage,
        budget,
        ticks: 0,
    };
    master.search(0, 0, 0)?;
    Ok(master.incumbent)
}
