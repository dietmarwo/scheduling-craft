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
    limit: u64,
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
        if *self.remaining_nodes == 0 || self.budget.moves() >= self.limit {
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
    limit: u64,
) -> Option<Vec<MemberColumns>> {
    let mut rows = Vec::with_capacity(p.crew.len());
    let mut remaining_columns = MAX_COLUMNS;
    let mut remaining_nodes = MAX_NODES;
    for (member, crew) in p.crew.iter().enumerate() {
        if budget.moves() >= limit || !budget.tick() {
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
            limit,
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
    limit: u64,
    last_gain: u64,
    repairs: usize,
}

/// Reoptimize a small set of crew members against demand left by the fixed rosters.
fn reopen(
    p: &Problem,
    incumbent: &Solution,
    budget: &mut Budget,
    attempt: usize,
) -> Option<Solution> {
    let mut residual: Vec<_> = p.pairings.iter().map(|pair| pair.demand).collect();
    for &j in incumbent.rosters.iter().flatten() {
        residual[j] -= 1;
    }
    let mut targets = Vec::new();
    for (j, (&left, pair)) in residual.iter().zip(&p.pairings).enumerate() {
        if left == 0 || pair.uncovered_minutes == 0 {
            continue;
        }
        if !budget.tick() {
            return None;
        }
        let support = p
            .crew
            .iter()
            .enumerate()
            .filter(|&(i, c)| eligible(c, pair) && !incumbent.rosters[i].contains(&j))
            .count();
        if support > 0 {
            targets.push((support, Reverse(pair.uncovered_minutes), j));
        }
    }
    targets.sort_unstable();
    let &(_, _, target) = targets.get(attempt % targets.len().max(1))?;
    let mut anchors = p
        .crew
        .iter()
        .enumerate()
        .filter(|&(i, c)| {
            eligible(c, &p.pairings[target]) && !incumbent.rosters[i].contains(&target)
        })
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    anchors.sort_unstable_by_key(|&i| (incumbent.rosters[i].len(), i));
    let anchor = anchors[(attempt / targets.len()) % anchors.len()];
    let mut peers: Vec<_> = (0..p.crew.len()).filter(|&i| i != anchor).collect();
    peers.sort_by_cached_key(|&i| {
        let shared = incumbent.rosters[anchor]
            .iter()
            .filter(|&&j| {
                eligible(&p.crew[i], &p.pairings[j]) && !incumbent.rosters[i].contains(&j)
            })
            .count();
        (
            Reverse(shared),
            !eligible(&p.crew[i], &p.pairings[target]),
            i,
        )
    });
    let selected: Vec<_> = std::iter::once(anchor)
        .chain(peers.into_iter().take(2))
        .collect();
    let mut pairings: Vec<_> = selected
        .iter()
        .flat_map(|&i| incumbent.rosters[i].iter().copied())
        .collect();
    pairings.sort_unstable();
    pairings.dedup();
    if pairings.len() >= 12 {
        return None;
    }
    for &i in &selected {
        for &j in &incumbent.rosters[i] {
            residual[j] += 1;
        }
    }
    pairings.push(target);
    pairings.sort_unstable();
    pairings.dedup();
    for (_, _, j) in targets {
        if pairings.len() >= 12 {
            break;
        }
        if !pairings.contains(&j)
            && selected
                .iter()
                .any(|&i| eligible(&p.crew[i], &p.pairings[j]))
        {
            pairings.push(j);
        }
    }
    let local = Problem {
        crew: selected.iter().map(|&i| p.crew[i].clone()).collect(),
        pairings: pairings
            .iter()
            .map(|&j| {
                let mut pair = p.pairings[j].clone();
                pair.demand = residual[j];
                pair
            })
            .collect(),
        rules: p.rules.clone(),
        horizon_days: p.horizon_days,
        rest_tail_minutes: p.rest_tail_minutes,
    };
    let start = Solution {
        rosters: selected
            .iter()
            .map(|&i| {
                incumbent.rosters[i]
                    .iter()
                    .map(|j| pairings.iter().position(|k| j == k).unwrap())
                    .collect()
            })
            .collect(),
    };
    let initial = check(&local, &start).ok()?;
    let limit = budget.moves().saturating_add(2048);
    let result = optimize(&local, Some(start), budget, limit).ok()??;
    if check(&local, &result).ok()? >= initial {
        return None;
    }
    let mut candidate = incumbent.clone();
    for (i, route) in selected.into_iter().zip(result.rosters) {
        candidate.rosters[i] = route.into_iter().map(|j| pairings[j]).collect();
    }
    Some(candidate)
}

impl Master<'_> {
    fn accept(&mut self, solution: Solution) {
        let Ok(objective) = check(self.problem, &solution) else {
            return;
        };
        if self.incumbent_objective.is_none_or(|old| objective < old) {
            self.incumbent_coverage = Some(covered(self.problem, &solution));
            self.incumbent = Some(solution);
            self.incumbent_objective = Some(objective);
            self.last_gain = self.budget.moves();
            if self.limit == u64::MAX {
                self.budget.record(objective);
            }
        }
    }

    fn reopen_on_plateau(&mut self) {
        if self.limit == u64::MAX
            && self.repairs < 12
            && self.budget.moves().saturating_sub(self.last_gain)
                >= 16_384 * (self.repairs + 1) as u64
            && !self.budget.stopped()
        {
            if let Some(current) = &self.incumbent {
                if let Some(candidate) = reopen(self.problem, current, self.budget, self.repairs) {
                    self.accept(candidate);
                }
            }
            self.repairs += 1;
        }
    }

    fn search(&mut self, depth: usize, coverage: u64, saturated: u64) -> Result<(), String> {
        if depth == self.rows.len() {
            if self.incumbent_coverage.is_none_or(|old| coverage > old) {
                let mut rosters = vec![Vec::new(); self.rows.len()];
                for (row, &mask) in self.rows.iter().zip(&self.selected) {
                    rosters[row.member] = bits(mask).map(|j| self.chronological[j]).collect();
                }
                let solution = Solution { rosters };
                self.accept(solution);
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
            self.reopen_on_plateau();
            if self.budget.moves() >= self.limit || !self.budget.tick_small(&mut self.ticks) {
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

fn covered(p: &Problem, solution: &Solution) -> u64 {
    solution
        .rosters
        .iter()
        .flatten()
        .map(|&i| u64::from(p.pairings[i].uncovered_minutes))
        .sum()
}

pub(super) fn improve(
    p: &Problem,
    mut incumbent: Option<Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    if !budget.construct_only() {
        for attempt in 0..4 {
            if budget.stopped() {
                break;
            }
            let Some(current) = &incumbent else {
                break;
            };
            let current_cost = check(p, current)?;
            if current_cost == 0. {
                break;
            }
            if let Some(candidate) = reopen(p, current, budget, attempt) {
                if let Ok(cost) = check(p, &candidate) {
                    if cost < current_cost {
                        budget.record(cost);
                        incumbent = Some(candidate);
                    }
                }
            }
        }
    }
    optimize(p, incumbent, budget, u64::MAX)
}

fn optimize(
    p: &Problem,
    incumbent: Option<Solution>,
    budget: &mut Budget,
    limit: u64,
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
    let last_gain = budget.moves();
    let Some(rows) = make_columns(p, &chronological, budget, limit) else {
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
    let incumbent_coverage = incumbent.as_ref().map(|s| covered(p, s));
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
        limit,
        last_gain,
        repairs: 0,
    };
    master.search(0, 0, 0)?;
    Ok(master.incumbent)
}
