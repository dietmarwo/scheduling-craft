//! Berth-vector branch-and-bound with exact yard assignment and a timing search.

use super::{
    check, loading, minimum_yard, timing, unloading, Budget, Placement, Problem, Solution,
};
use std::collections::HashSet;

const MAX_VESSELS: usize = 16;
const MAX_BERTHS: usize = 16;
const MAX_PROPOSALS: usize = 32_768;
/// Each reopened group may spend this many moves.
const REPAIR_GROUP_MOVES: u64 = 768;
/// The joint repair runs only when its work cap fits in a quarter of the
/// remaining moves and, at the cost per move so far, in a sixteenth of the
/// remaining time. Repair moves cost more than construction moves. The
/// repair is capped at a quarter of the remaining time and moves.
const REPAIR_MOVE_SHARE: u64 = 4;
const REPAIR_TIME_SHARE: u64 = 16;

#[derive(Clone, Copy)]
struct Proposal {
    start: usize,
    profile: usize,
    occupied: u128,
    penalty: f64,
}

struct BerthChoice {
    berth: usize,
    bound: f64,
    mandatory: u128,
}

struct Domain {
    timings: Vec<Proposal>,
    berths: Vec<BerthChoice>,
}

struct BerthBound {
    first: usize,
    second: usize,
    third: usize,
    vessels: u32,
    extra: f64,
}

fn berth_bounds(domains: &[Domain], budget: &mut Budget) -> Vec<BerthBound> {
    let mut bounds = Vec::new();
    for (i, a) in domains.iter().enumerate() {
        for (j, b) in domains.iter().enumerate().skip(i + 1) {
            if !budget.tick() {
                return bounds;
            }
            let floor = a.timings[0].penalty + b.timings[0].penalty;
            let mut best = f64::INFINITY;
            for x in &a.timings {
                if budget.interrupted() || x.penalty + b.timings[0].penalty >= best {
                    break;
                }
                if let Some(y) = b.timings.iter().find(|y| x.occupied & y.occupied == 0) {
                    best = best.min(x.penalty + y.penalty);
                    if best <= floor {
                        break;
                    }
                }
            }
            if budget.interrupted() {
                return bounds;
            }
            if best > floor {
                bounds.push(BerthBound {
                    first: i,
                    second: j,
                    third: j,
                    vessels: (1 << i) | (1 << j),
                    extra: best - floor,
                });
            }
            if a.timings.len() > 24 || b.timings.len() > 24 {
                continue;
            }
            for (k, c) in domains.iter().enumerate().skip(j + 1) {
                if c.timings.len() > 24 {
                    continue;
                }
                if !budget.tick() {
                    return bounds;
                }
                let floor = floor + c.timings[0].penalty;
                let mut best = f64::INFINITY;
                'pairs: for x in &a.timings {
                    for y in &b.timings {
                        if x.penalty + y.penalty + c.timings[0].penalty >= best {
                            break;
                        }
                        if x.occupied & y.occupied != 0 {
                            continue;
                        }
                        if let Some(z) = c
                            .timings
                            .iter()
                            .find(|z| (x.occupied | y.occupied) & z.occupied == 0)
                        {
                            best = best.min(x.penalty + y.penalty + z.penalty);
                            if best <= floor {
                                break 'pairs;
                            }
                        }
                    }
                }
                if best > floor {
                    bounds.push(BerthBound {
                        first: i,
                        second: j,
                        third: k,
                        vessels: (1 << i) | (1 << j) | (1 << k),
                        extra: best - floor,
                    });
                }
            }
        }
    }
    bounds.sort_by(|a, b| b.extra.total_cmp(&a.extra));
    bounds
}

fn domains(p: &Problem, prices: &[f64], budget: &mut Budget) -> Option<Vec<Domain>> {
    let horizon = p.crane_capacity.len();
    let mut rows = Vec::with_capacity(p.vessels.len());
    let mut count = 0;
    let mut blocks = Vec::with_capacity(p.loading_distances.len());
    for v in &p.vessels {
        let mut timings = Vec::new();
        for (profile, usage) in v.profiles.iter().enumerate() {
            if !budget.tick() {
                return None;
            }
            if usage.len() > v.feasible_window[1] {
                continue;
            }
            let start_limit = (v.feasible_window[1] - usage.len() + 1).min(horizon);
            for start in v.feasible_window[0]..start_limit {
                let mut occupied = 0;
                let fits = usage.iter().enumerate().all(|(offset, &demand)| {
                    let t = (start + offset) % horizon;
                    occupied |= 1_u128 << t;
                    demand <= p.crane_capacity[t]
                });
                if fits {
                    let penalty = timing(v, start, start + usage.len());
                    if !penalty.is_finite() || count == MAX_PROPOSALS {
                        return None;
                    }
                    count += 1;
                    timings.push(Proposal {
                        start,
                        profile,
                        occupied,
                        penalty,
                    });
                }
            }
        }
        timings.sort_by(|a, b| a.penalty.total_cmp(&b.penalty));
        let first = timings.first()?;
        let mandatory = timings.iter().fold(u128::MAX, |mask, a| mask & a.occupied);

        let mut berths = Vec::new();
        for berth in 0..p.unloading_distances.len() {
            blocks.clear();
            if v.yard_blocks > 0 {
                blocks.extend(
                    prices
                        .iter()
                        .enumerate()
                        .map(|(j, price)| loading(p, v, berth, j) - price),
                );
                blocks.sort_unstable_by(f64::total_cmp);
            }
            let bound = first.penalty
                + unloading(p, v, berth)
                + blocks.iter().take(v.yard_blocks).sum::<f64>();
            if !bound.is_finite() {
                return None;
            }
            berths.push(BerthChoice {
                berth,
                bound,
                mandatory,
            });
        }
        berths.sort_by(|a, b| a.bound.total_cmp(&b.bound));
        rows.push(Domain { timings, berths });
    }
    Some(rows)
}

struct Search<'a> {
    problem: &'a Problem,
    budget: &'a mut Budget,
    incumbent: &'a mut (f64, Solution),
    domains: Vec<Domain>,
    pairs: Vec<BerthBound>,
    conflicts: Vec<usize>,
    occupied: Vec<u128>,
    mandatory: Vec<u128>,
    center: Vec<usize>,
    phase_limit: u64,
    finished_vectors: HashSet<u64>,
    crane_left: Vec<usize>,
    placements: Vec<Placement>,
    yard: Vec<Vec<usize>>,
    price_sum: f64,
    error_factor: f64,
}

impl Search<'_> {
    fn tick(&mut self) -> bool {
        self.budget.moves() < self.phase_limit && self.budget.tick()
    }

    fn slack(&self, lower: f64, extra: f64) -> f64 {
        // Allow for rounding in the sums making up the bound. Ignore objective
        // differences below the repair loop's minimum material improvement.
        self.incumbent.0 - (lower + extra)
            + self.error_factor * (lower + extra.abs() + self.incumbent.0)
            - 1e-9
    }

    fn fits(&self, vessel: usize, option: Proposal) -> bool {
        let berth = self.placements[vessel].berth;
        option.occupied & self.occupied[berth] == 0
            && self.problem.vessels[vessel].profiles[option.profile]
                .iter()
                .enumerate()
                .all(|(offset, &demand)| {
                    demand <= self.crane_left[(option.start + offset) % self.crane_left.len()]
                })
    }

    fn reserve(&mut self, vessel: usize, option: Proposal, insert: bool) {
        self.occupied[self.placements[vessel].berth] ^= option.occupied;
        let horizon = self.crane_left.len();
        for (offset, &demand) in self.problem.vessels[vessel].profiles[option.profile]
            .iter()
            .enumerate()
        {
            let left = &mut self.crane_left[(option.start + offset) % horizon];
            if insert {
                *left -= demand;
            } else {
                *left += demand;
            }
        }
    }

    fn timings(&mut self, remaining: u32, penalty: f64, transport: f64) -> Result<(), String> {
        if !self.tick() {
            return Ok(());
        }
        if remaining == 0 {
            let candidate = Solution {
                placements: self.placements.clone(),
                yard: self.yard.clone(),
            };
            // A candidate that fails the check is dropped, never an error.
            let Ok(value) = check(self.problem, &candidate) else {
                return Ok(());
            };
            if value < self.incumbent.0 {
                self.budget.record(value);
                *self.incumbent = (value, candidate);
            }
            return Ok(());
        }

        let mut min = [0; MAX_VESSELS];
        let mut lower = penalty;
        let mut unplaced = remaining;
        while unplaced != 0 {
            let i = unplaced.trailing_zeros() as usize;
            unplaced &= unplaced - 1;
            let mut first = None;
            for (j, chunk) in self.domains[i].timings.chunks(256).enumerate() {
                if self.budget.interrupted() {
                    return Ok(());
                }
                if let Some(k) = chunk.iter().position(|&a| self.fits(i, a)) {
                    first = Some(j * 256 + k);
                    break;
                }
            }
            let Some(index) = first else {
                return Ok(());
            };
            min[i] = index;
            lower += self.domains[i].timings[index].penalty;
        }
        let slack = self.slack(lower, transport);
        if slack <= 0. {
            return Ok(());
        }

        let mut chosen = 0;
        let mut fewest = usize::MAX;
        let mut unplaced = remaining;
        while unplaced != 0 {
            let i = unplaced.trailing_zeros() as usize;
            unplaced &= unplaced - 1;
            let row = &self.domains[i].timings;
            let cheapest = row[min[i]].penalty;
            let count = row[min[i]..].partition_point(|a| a.penalty - cheapest < slack);
            if count < fewest {
                chosen = i;
                fewest = count;
            }
        }

        let cheapest = self.domains[chosen].timings[min[chosen]].penalty;
        for k in min[chosen]..min[chosen] + fewest {
            let a = self.domains[chosen].timings[k];
            if self.budget.stopped()
                || self.budget.moves() >= self.phase_limit
                || self.slack(lower + a.penalty - cheapest, transport) <= 0.
            {
                break;
            }
            if self.fits(chosen, a) {
                self.placements[chosen].start = a.start;
                self.placements[chosen].profile = a.profile;
                self.reserve(chosen, a, true);
                self.timings(remaining ^ (1 << chosen), penalty + a.penalty, transport)?;
                self.reserve(chosen, a, false);
            }
        }
        Ok(())
    }

    fn local_berths(
        &mut self,
        pending: u32,
        group: u32,
        bound: f64,
        fixed: f64,
    ) -> Result<(), String> {
        if !self.tick() || self.slack(bound, self.price_sum) <= 0. {
            return Ok(());
        }
        if pending == 0 {
            if let Some((yard, _)) = minimum_yard(
                self.problem,
                &self.placements,
                self.budget,
                self.phase_limit,
            ) {
                let transport = self
                    .problem
                    .vessels
                    .iter()
                    .zip(&self.placements)
                    .zip(&yard)
                    .map(|((v, a), blocks)| {
                        unloading(self.problem, v, a.berth)
                            + blocks
                                .iter()
                                .map(|&j| loading(self.problem, v, a.berth, j))
                                .sum::<f64>()
                    })
                    .sum();
                self.yard = yard;
                self.timings(group, fixed, transport)?;
            }
            return Ok(());
        }
        let i = pending.trailing_zeros() as usize;
        let base = bound - self.domains[i].berths[0].bound;
        for k in 0..self.domains[i].berths.len() {
            let choice = &self.domains[i].berths[k];
            let next = base + choice.bound;
            if self.slack(next, self.price_sum) <= 0.
                || self.budget.stopped()
                || self.budget.moves() >= self.phase_limit
            {
                break;
            }
            if choice.mandatory & self.mandatory[choice.berth] == 0 {
                let (berth, blocked) = (choice.berth, choice.mandatory);
                self.placements[i].berth = berth;
                self.mandatory[berth] ^= blocked;
                self.local_berths(pending ^ (1 << i), group, next, fixed)?;
                self.mandatory[berth] ^= blocked;
            }
        }
        Ok(())
    }

    fn coupled_repair(&mut self) -> Result<(), String> {
        let p = self.problem;
        let n = p.vessels.len();
        let horizon = p.crane_capacity.len();
        let limit = self.phase_limit;
        let mut seen = HashSet::new();
        let mut searched = 0;
        for attempt in 0..2 * horizon {
            if searched >= n.min(16) || self.budget.stopped() || self.budget.moves() >= limit {
                break;
            }
            self.phase_limit = limit.min(self.budget.moves().saturating_add(REPAIR_GROUP_MOVES));
            self.placements.clone_from(&self.incumbent.1.placements);
            let mut usage = vec![0; horizon];
            let current: Vec<_> = self
                .placements
                .iter()
                .zip(&p.vessels)
                .map(|(a, v)| {
                    let profile = &v.profiles[a.profile];
                    let mut occupied = 0;
                    for (offset, demand) in profile.iter().enumerate() {
                        let slot = (a.start + offset) % horizon;
                        usage[slot] += demand;
                        occupied |= 1_u128 << slot;
                    }
                    Proposal {
                        start: a.start,
                        profile: a.profile,
                        occupied,
                        penalty: timing(v, a.start, a.start + profile.len()),
                    }
                })
                .collect();
            let active = current.iter().fold(0, |mask, a| mask | a.occupied);
            let mut slots: Vec<_> = (0..horizon).filter(|&t| active & (1 << t) != 0).collect();
            slots.sort_by_key(|&t| {
                (
                    p.crane_capacity[t] - usage[t],
                    std::cmp::Reverse(usage[t]),
                    t,
                )
            });
            let Some(&slot) = slots.get(attempt / 2) else {
                break;
            };
            let mut anchors: Vec<_> = (0..n)
                .filter(|&i| current[i].occupied & (1 << slot) != 0)
                .collect();
            anchors.sort_by(|&i, &j| current[j].penalty.total_cmp(&current[i].penalty));
            let anchor = anchors[attempt % anchors.len()];
            let center = self.placements[anchor];
            let mut peers: Vec<_> = (0..n).filter(|&i| i != anchor).collect();
            peers.sort_by_key(|&i| {
                let a = self.placements[i];
                let delta = a.start.abs_diff(center.start);
                (a.berth != center.berth, delta.min(horizon - delta))
            });
            let mut group = 1 << anchor;
            for &i in peers.iter().take(1 + attempt % 2) {
                group |= 1 << i;
            }
            let vessel = &p.vessels[anchor];
            if vessel.yard_blocks > 0 {
                if let Some(i) = (0..n)
                    .filter(|&i| group & (1 << i) == 0 && !self.incumbent.1.yard[i].is_empty())
                    .min_by(|&i, &j| {
                        let cheapest = |k: usize| {
                            self.incumbent.1.yard[k]
                                .iter()
                                .map(|&block| loading(p, vessel, center.berth, block))
                                .fold(f64::INFINITY, f64::min)
                        };
                        cheapest(i).total_cmp(&cheapest(j))
                    })
                {
                    group |= 1 << i;
                }
            }
            if !seen.insert(group) {
                continue;
            }
            searched += 1;
            let previous_value = self.incumbent.0;
            let mut bound = 0.;
            let mut fixed = 0.;
            for (i, &a) in current.iter().enumerate() {
                if group & (1 << i) == 0 {
                    self.reserve(i, a, true);
                    fixed += a.penalty;
                    let berth = self.placements[i].berth;
                    self.mandatory[berth] |= a.occupied;
                    let row = &self.domains[i];
                    bound += a.penalty - row.timings[0].penalty
                        + row.berths.iter().find(|b| b.berth == berth).unwrap().bound;
                } else {
                    bound += self.domains[i].berths[0].bound;
                }
            }
            self.local_berths(group, group, bound, fixed)?;
            for (i, &a) in current.iter().enumerate() {
                if group & (1 << i) == 0 {
                    self.reserve(i, a, false);
                }
            }
            self.mandatory.fill(0);
            if self.incumbent.0 < previous_value {
                seen.clear();
            }
        }
        self.phase_limit = limit;
        Ok(())
    }

    fn complete_berths(&mut self, extra_penalty: f64) -> Result<(), String> {
        let berth_key = self
            .placements
            .iter()
            .enumerate()
            .fold(0, |key, (i, a)| key | ((a.berth as u64) << (4 * i)));
        if self.finished_vectors.contains(&berth_key) {
            return Ok(());
        }
        let Some((yard, _)) = minimum_yard(
            self.problem,
            &self.placements,
            self.budget,
            self.phase_limit,
        ) else {
            return Ok(());
        };
        let mut transport = 0.;
        let mut penalty = 0.;
        for (i, (v, a)) in self
            .problem
            .vessels
            .iter()
            .zip(&self.placements)
            .enumerate()
        {
            transport += unloading(self.problem, v, a.berth);
            transport += yard[i]
                .iter()
                .map(|&j| loading(self.problem, v, a.berth, j))
                .sum::<f64>();
            penalty += self.domains[i].timings[0].penalty;
        }
        if self.slack(penalty + extra_penalty, transport) > 0. {
            self.yard = yard;
            self.timings((1 << self.domains.len()) - 1, 0., transport)?;
        }
        if self.finished_vectors.len() < 65_536
            && self.budget.moves() < self.phase_limit
            && !self.budget.stopped()
        {
            self.finished_vectors.insert(berth_key);
        }
        Ok(())
    }

    fn berth_vectors(
        &mut self,
        mut remaining: u32,
        mut bound: f64,
        changes: usize,
    ) -> Result<(), String> {
        if !self.tick() {
            return Ok(());
        }
        if changes == 0 && remaining != 0 {
            // Every remaining vessel has a single allowed berth. Check that
            // suffix in one pass without altering the parent branch's masks.
            let mut mandatory = [0; MAX_BERTHS];
            mandatory[..self.mandatory.len()].copy_from_slice(&self.mandatory);
            while remaining != 0 {
                let i = remaining.trailing_zeros() as usize;
                remaining &= remaining - 1;
                let berth = self.center[i];
                let choice = self.domains[i]
                    .berths
                    .iter()
                    .find(|a| a.berth == berth)
                    .unwrap();
                if choice.mandatory & mandatory[berth] != 0 {
                    return Ok(());
                }
                mandatory[berth] |= choice.mandatory;
                self.placements[i].berth = berth;
                bound += choice.bound;
            }
        }
        // Sum disjoint pairs to avoid charging any vessel's timing twice.
        let mut paired = remaining;
        let mut lower = bound;
        for pair in &self.pairs {
            if paired & pair.vessels == 0
                && self.placements[pair.first].berth == self.placements[pair.second].berth
                && self.placements[pair.first].berth == self.placements[pair.third].berth
            {
                if !pair.extra.is_finite() {
                    return Ok(());
                }
                lower += pair.extra;
                paired |= pair.vessels;
            }
        }
        if remaining == 0 {
            if self.slack(lower, self.price_sum) > 0. {
                return self.complete_berths(lower - bound);
            }
            return Ok(());
        }

        let mut min = [0; MAX_VESSELS];
        let mut unplaced = remaining;
        while unplaced != 0 {
            let i = unplaced.trailing_zeros() as usize;
            unplaced &= unplaced - 1;
            let Some(index) = self.domains[i].berths.iter().position(|a| {
                (changes > 0 || a.berth == self.center[i])
                    && a.mandatory & self.mandatory[a.berth] == 0
            }) else {
                return Ok(());
            };
            min[i] = index;
            lower += self.domains[i].berths[index].bound;
        }
        let slack = self.slack(lower, self.price_sum);
        if slack <= 0. {
            return Ok(());
        }

        let mut chosen = 0;
        let mut fewest = usize::MAX;
        let mut regret = f64::NEG_INFINITY;
        let mut most_conflicts = 0;
        let mut unplaced = remaining;
        while unplaced != 0 {
            let i = unplaced.trailing_zeros() as usize;
            unplaced &= unplaced - 1;
            let row = &self.domains[i].berths;
            let cheapest = row[min[i]].bound;
            let count = row[min[i]..].partition_point(|a| a.bound - cheapest < slack);
            let gap = row
                .get(min[i] + 1)
                .map_or(f64::INFINITY, |a| a.bound - cheapest);
            let conflicts = self.conflicts[i];
            if count < fewest
                || (count == fewest
                    && (conflicts > most_conflicts
                        || (conflicts == most_conflicts && gap > regret)))
            {
                most_conflicts = conflicts;
                chosen = i;
                fewest = count;
                regret = gap;
            }
        }

        let cheapest = self.domains[chosen].berths[min[chosen]].bound;
        for k in min[chosen]..min[chosen] + fewest {
            let BerthChoice {
                berth,
                bound: cost,
                mandatory,
            } = self.domains[chosen].berths[k];
            if self.budget.stopped()
                || self.budget.moves() >= self.phase_limit
                || self.slack(lower + cost - cheapest, self.price_sum) <= 0.
            {
                break;
            }
            let differs = usize::from(berth != self.center[chosen]);
            if differs <= changes && mandatory & self.mandatory[berth] == 0 {
                self.mandatory[berth] ^= mandatory;
                self.placements[chosen].berth = berth;
                self.berth_vectors(remaining ^ (1 << chosen), bound + cost, changes - differs)?;
                self.mandatory[berth] ^= mandatory;
            }
        }
        Ok(())
    }
}

pub(super) fn improve(
    p: &Problem,
    incumbent: &mut (f64, Solution),
    budget: &mut Budget,
) -> Result<(), String> {
    if p.vessels.len() > MAX_VESSELS
        || p.crane_capacity.len() > u128::BITS as usize
        || p.unloading_distances.len() > MAX_BERTHS
        || p.loading_distances.len() > 128
        || !incumbent.0.is_finite()
        || budget.stopped()
    {
        return Ok(());
    }

    let Some((yard, potentials)) = minimum_yard(p, &incumbent.1.placements, budget, u64::MAX)
    else {
        return Ok(());
    };
    let candidate = Solution {
        placements: incumbent.1.placements.clone(),
        yard,
    };
    if let Ok(value) = check(p, &candidate) {
        if value < incumbent.0 {
            budget.record(value);
            *incumbent = (value, candidate);
        }
    }

    // Block potentials are non-positive. Prices of all blocks plus the sum of
    // each vessel's cheapest adjusted reservations lower bound the cost of
    // disjoint reservations, even before the berth vector is known.
    let prices = &potentials[1..];
    let price_sum = prices.iter().sum::<f64>();
    if !price_sum.is_finite() {
        return Ok(());
    }
    let Some(domains) = domains(p, prices, budget) else {
        return Ok(());
    };
    let phase_limit = budget.moves().saturating_add(80_000);
    let mut search = Search {
        problem: p,
        budget,
        occupied: vec![0; p.unloading_distances.len()],
        mandatory: vec![0; p.unloading_distances.len()],
        center: incumbent.1.placements.iter().map(|a| a.berth).collect(),
        phase_limit,
        finished_vectors: HashSet::new(),
        crane_left: p.crane_capacity.clone(),
        placements: incumbent.1.placements.clone(),
        yard: Vec::new(),
        incumbent,
        domains,
        pairs: Vec::new(),
        conflicts: Vec::new(),
        price_sum,
        error_factor: f64::EPSILON * (8 + 2 * p.vessels.len() + p.loading_distances.len()) as f64,
    };
    let remaining = (1 << p.vessels.len()) - 1;
    // Reopen groups only when the repair's work cap fits in a small share of
    // the remaining budget, so that small and short limits keep the default
    // trajectory.
    let repair_work = p.vessels.len().min(16) as u64 * REPAIR_GROUP_MOVES;
    if search
        .budget
        .share_fits(repair_work, REPAIR_MOVE_SHARE, REPAIR_TIME_SHARE)
    {
        let saved = search.budget.narrow(REPAIR_MOVE_SHARE);
        let repaired = search.coupled_repair();
        search.budget.restore(saved);
        repaired?;
    }
    search.pairs = berth_bounds(&search.domains, search.budget);
    search.conflicts = (0..p.vessels.len())
        .map(|i| {
            search
                .pairs
                .iter()
                .filter(|b| b.vessels & (1 << i) != 0)
                .count()
        })
        .collect();
    let original_center = search.center.clone();
    for (berth, a) in search.center.iter_mut().zip(&search.incumbent.1.placements) {
        *berth = a.berth;
    }
    search.phase_limit = search.budget.moves().saturating_add(80_000);
    search.berth_vectors(remaining, 0., 2)?;
    for (berth, a) in search.center.iter_mut().zip(&search.incumbent.1.placements) {
        *berth = a.berth;
    }
    search.phase_limit = search.budget.moves().saturating_add(270_000);
    search.berth_vectors(remaining, 0., 4)?;
    if original_center != search.center && !search.budget.stopped() {
        // Preserve the construction center as well as the newer center.
        // Completed berth vectors are already shared across both searches.
        search.center = original_center;
        let allowance = 20_000.min(search.budget.remaining_moves() / 8);
        search.phase_limit = search.budget.moves().saturating_add(allowance);
        search.berth_vectors(remaining, 0., 2)?;
    }
    search.phase_limit = u64::MAX;
    search.berth_vectors(remaining, 0., p.vessels.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{terminal::cyclic_berth::Vessel, Cancellation};

    fn case() -> (Problem, Solution) {
        let p = Problem {
            crane_capacity: vec![4; 4],
            loading_distances: vec![vec![6., 2.], vec![2., 6.], vec![1., 1.]],
            unloading_distances: vec![3., 1.],
            transport_weight: 0.5,
            vessels: vec![
                Vessel {
                    feasible_window: [3, 5],
                    expected_window: [3, 5],
                    profiles: vec![vec![1, 2], vec![5]],
                    yard_blocks: 2,
                    loading: 4.,
                    unloading: 4.,
                    time_weight: 4.,
                },
                Vessel {
                    feasible_window: [0, 3],
                    expected_window: [0, 2],
                    profiles: vec![vec![2, 1], vec![3]],
                    yard_blocks: 1,
                    loading: 2.,
                    unloading: 2.,
                    time_weight: 3.,
                },
                Vessel {
                    feasible_window: [1, 5],
                    expected_window: [1, 3],
                    profiles: vec![vec![1], vec![1, 1]],
                    yard_blocks: 0,
                    loading: 0.,
                    unloading: 4.,
                    time_weight: 5.,
                },
            ],
        };
        let s = Solution {
            placements: [0, 1, 1]
                .into_iter()
                .zip([3, 1, 3])
                .map(|(berth, start)| Placement {
                    berth,
                    start,
                    profile: 0,
                })
                .collect(),
            yard: vec![vec![0, 2], vec![1], vec![]],
        };
        (p, s)
    }

    fn brute_force(p: &Problem, candidate: &mut Solution, i: usize) -> f64 {
        if i == p.vessels.len() {
            return (0..3)
                .filter_map(|block| {
                    candidate.yard[1] = vec![block];
                    candidate.yard[0] = (0..3).filter(|&j| j != block).collect();
                    check(p, candidate).ok()
                })
                .fold(f64::INFINITY, f64::min);
        }
        let mut best = f64::INFINITY;
        for berth in 0..p.unloading_distances.len() {
            for start in 0..p.crane_capacity.len() {
                for profile in 0..p.vessels[i].profiles.len() {
                    candidate.placements[i] = Placement {
                        berth,
                        start,
                        profile,
                    };
                    best = best.min(brute_force(p, candidate, i + 1));
                }
            }
        }
        best
    }

    #[test]
    fn matches_exhaustive_wrapped_placement_and_yard_search() {
        let (p, warm) = case();
        let base = check(&p, &warm).unwrap();
        let expected = brute_force(&p, &mut warm.clone(), 0);
        assert!(expected < base);
        // Hold the timing side of share_fits nonbinding for this trace test.
        // Exercise both sides of the optional repair's move threshold.
        for limit in [2_000, 10_000] {
            let mut traces = Vec::new();
            for _ in 0..2 {
                let mut best = (base, warm.clone());
                let mut budget = Budget::new(86_400., limit, 41);
                improve(&p, &mut best, &mut budget).unwrap();
                assert_eq!(best.0, expected);
                assert_eq!(check(&p, &best.1).unwrap(), expected);
                assert!(budget.moves() < limit);
                traces.push((budget.trace_hash(), budget.moves()));
            }
            assert_eq!(traces[0], traces[1]);
        }
    }

    #[test]
    fn yard_assignment_respects_the_search_phase_move_cap() {
        let (p, warm) = case();
        let mut budget = Budget::new(5., 1_000, 41);
        assert!(minimum_yard(&p, &warm.placements, &mut budget, 2).is_none());
        assert_eq!(budget.moves(), 2);
        assert!(minimum_yard(&p, &warm.placements, &mut budget, 5).is_some());
        assert_eq!(budget.moves(), 5);
    }

    #[test]
    fn interruption_keeps_checked_warm_start() {
        let (p, warm) = case();
        let base = check(&p, &warm).unwrap();
        let cancellation = Cancellation::default();
        cancellation.cancel();
        for mut budget in [
            Budget::new(5., 0, 41),
            Budget::new(0., 10_000, 41),
            Budget::new(5., 10_000, 41).with_cancellation(cancellation),
        ] {
            let s = super::super::solve(&p, Some(&warm), &mut budget)
                .unwrap()
                .unwrap();
            assert_eq!(check(&p, &s).unwrap(), base);
            assert_eq!(budget.moves(), 0);
        }
    }
}
