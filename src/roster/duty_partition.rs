//! Selecting a minimum-cost exact partition from a supplied pool of duties.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Duty {
    pub trips: Vec<usize>,
    pub cost: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub trip_count: usize,
    pub duties: Vec<Duty>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub selected_duties: Vec<usize>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.trip_count > 1_000_000 || p.duties.len() > 1_000_000 {
        return Err("at most 1,000,000 trips and 1,000,000 duties are supported".into());
    }
    let mut last_seen = vec![usize::MAX; p.trip_count];
    let mut memberships = 0;
    for (id, duty) in p.duties.iter().enumerate() {
        if duty.trips.is_empty() {
            return Err(format!("duty {id} is empty"));
        }
        if !duty.cost.is_finite() || duty.cost < 0.0 {
            return Err(format!("duty {id} requires a finite nonnegative cost"));
        }
        memberships += duty.trips.len().min(8_000_001);
        if memberships > 8_000_000 {
            return Err("at most 8,000,000 trip memberships are supported".into());
        }
        for &trip in &duty.trips {
            let owner = last_seen
                .get_mut(trip)
                .ok_or_else(|| format!("duty {id} contains out-of-range trip {trip}"))?;
            if *owner == id {
                return Err(format!("duty {id} contains trip {trip} twice"));
            }
            *owner = id;
        }
    }
    Ok(())
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    check_selection(p, &s.selected_duties)
}

fn check_selection(p: &Problem, ids: &[usize]) -> Result<f64, String> {
    if ids.len() > p.trip_count {
        return Err("too many selected duties for exact coverage".into());
    }
    let mut covered = vec![false; p.trip_count];
    let mut objective = 0.0;
    for &id in ids {
        let duty = p
            .duties
            .get(id)
            .ok_or_else(|| format!("selected duty {id} is out of range"))?;
        for &trip in &duty.trips {
            if std::mem::replace(&mut covered[trip], true) {
                return Err(format!("trip {trip} is covered more than once"));
            }
        }
        objective += duty.cost;
    }
    if let Some(trip) = covered.iter().position(|&present| !present) {
        return Err(format!("trip {trip} is uncovered"));
    }
    if !objective.is_finite() {
        return Err("selected cost exceeds the finite objective range".into());
    }
    Ok(objective)
}

type Incumbent = Option<(f64, Solution)>;

fn consider(p: &Problem, mut ids: Vec<usize>, best: &mut Incumbent, budget: &mut Budget) -> bool {
    ids.sort_unstable();
    if let Ok(value) = check_selection(p, &ids) {
        if best
            .as_ref()
            .is_none_or(|(objective, _)| value < *objective)
        {
            budget.record(value);
            *best = Some((
                value,
                Solution {
                    selected_duties: ids,
                },
            ));
            return true;
        }
    }
    false
}

fn cheapest_singletons(p: &Problem) -> Vec<Option<usize>> {
    let mut singletons: Vec<Option<usize>> = vec![None; p.trip_count];
    for (id, duty) in p.duties.iter().enumerate() {
        if let &[trip] = duty.trips.as_slice() {
            if singletons[trip].is_none_or(|incumbent| duty.cost < p.duties[incumbent].cost) {
                singletons[trip] = Some(id);
            }
        }
    }
    singletons
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        value ^ (value >> 31)
    }

    fn index(&mut self, length: usize) -> usize {
        (self.next() % length as u64) as usize
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

fn duty_order(
    p: &Problem,
    trip_weights: Option<&[f64]>,
    mut random: Option<&mut Random>,
    budget: &mut Budget,
) -> Option<Vec<usize>> {
    let mut ranked = Vec::with_capacity(p.duties.len());
    for (id, duty) in p.duties.iter().enumerate() {
        if id % 512 == 0 && !budget.tick() {
            return None;
        }
        let weight = match trip_weights {
            Some(weights) => duty.trips.iter().map(|&trip| weights[trip]).sum(),
            None => duty.trips.len() as f64,
        };
        let mut score = if weight > 0.0 {
            duty.cost / weight
        } else {
            duty.cost
        };
        if let Some(random) = random.as_deref_mut() {
            score *= 0.65 + 0.7 * random.unit();
        }
        ranked.push((id, score));
    }
    ranked.sort_unstable_by(|&(a, x), &(b, y)| x.total_cmp(&y).then_with(|| a.cmp(&b)));
    Some(ranked.into_iter().map(|(id, _)| id).collect())
}

fn greedy(p: &Problem, order: &[usize], singletons: &[usize], budget: &mut Budget) -> Vec<usize> {
    let mut covered = vec![false; p.trip_count];
    let mut selected = Vec::new();
    for (position, &id) in order.iter().enumerate() {
        if position % 128 == 0 && !budget.tick() {
            break;
        }
        let duty = &p.duties[id];
        if duty.trips.len() < 2 || duty.trips.iter().any(|&trip| covered[trip]) {
            continue;
        }
        let separate: f64 = duty
            .trips
            .iter()
            .map(|&trip| p.duties[singletons[trip]].cost)
            .sum();
        if duty.cost < separate {
            for &trip in &duty.trips {
                covered[trip] = true;
            }
            selected.push(id);
        }
    }
    for (trip, &id) in singletons.iter().enumerate() {
        if !covered[trip] {
            selected.push(id);
        }
    }
    selected
}

fn trip_index(p: &Problem, order: &[usize], budget: &mut Budget) -> Option<Vec<Vec<usize>>> {
    let mut by_trip = vec![Vec::new(); p.trip_count];
    for (position, &id) in order.iter().enumerate() {
        if position % 512 == 0 && !budget.tick() {
            return None;
        }
        for &trip in &p.duties[id].trips {
            by_trip[trip].push(id);
        }
    }
    Some(by_trip)
}

/// Iterative backtracking for large pools without a complete singleton fallback.
/// Fix the least-supported remaining trip first in the static row order.
fn find_partition(p: &Problem, by_trip: &[Vec<usize>], budget: &mut Budget) -> Option<Vec<usize>> {
    let mut order: Vec<_> = (0..p.trip_count).collect();
    order.sort_unstable_by_key(|&trip| (by_trip[trip].len(), trip));
    let mut covered = vec![false; p.trip_count];
    let mut selected = Vec::new();
    let mut next_candidate = vec![0; p.trip_count];
    let mut row = 0;
    loop {
        while row < order.len() && covered[order[row]] {
            row += 1;
        }
        if row == order.len() {
            return Some(selected.into_iter().map(|(_, id)| id).collect());
        }
        if !budget.tick() {
            return None;
        }
        let candidates = &by_trip[order[row]];
        let mut id = None;
        while let Some(&candidate) = candidates.get(next_candidate[row]) {
            next_candidate[row] += 1;
            if p.duties[candidate].trips.iter().all(|&trip| !covered[trip]) {
                id = Some(candidate);
                break;
            }
            if !budget.tick() {
                return None;
            }
        }
        if let Some(id) = id {
            for &trip in &p.duties[id].trips {
                covered[trip] = true;
            }
            selected.push((row, id));
            row += 1;
        } else {
            next_candidate[row] = 0;
            let (previous, id) = selected.pop()?;
            for &trip in &p.duties[id].trips {
                covered[trip] = false;
            }
            row = previous;
        }
    }
}

#[derive(Clone, Copy)]
struct Column {
    id: usize,
    rows: u64,
}

struct Subproblem<'a> {
    problem: &'a Problem,
    columns: Vec<Column>,
    by_row: Vec<Vec<usize>>,
    uniform_cost: Option<f64>,
}

// Each column is reachable via its first trip. A cheap second trip probe
// rejects most nonlocal columns before chasing their heap-allocated trip lists.
struct AnchorIndex(Vec<Vec<(usize, usize)>>);
impl AnchorIndex {
    fn new(p: &Problem, budget: &mut Budget) -> Option<Self> {
        let mut groups = vec![Vec::new(); p.trip_count];
        for (id, duty) in p.duties.iter().enumerate() {
            if id % 1024 == 0 && budget.stopped() {
                return None;
            }
            if duty.trips.len() <= 64 {
                groups[duty.trips[0]].push((duty.trips[duty.trips.len() - 1], id));
            }
        }
        Some(Self(groups))
    }
}

impl<'a> Subproblem<'a> {
    fn build(
        p: &'a Problem,
        anchors: &AnchorIndex,
        free_trips: &[usize],
        row_bits: &mut [u64],
        budget: &mut Budget,
    ) -> Option<Self> {
        let mut scanned = 0;
        let mut cheapest = HashMap::<u64, usize>::new();
        for (row, &trip) in free_trips.iter().enumerate() {
            row_bits[trip] = 1 << row;
        }
        for &trip in free_trips {
            for &(last, id) in &anchors.0[trip] {
                scanned += 1;
                if scanned % 512 == 0 && !budget.tick() {
                    for &trip in free_trips {
                        row_bits[trip] = 0;
                    }
                    return None;
                }
                if row_bits[last] == 0 {
                    continue;
                }
                let duty = &p.duties[id];
                let mut mask = 0;
                for &member in &duty.trips {
                    if row_bits[member] == 0 {
                        mask = 0;
                        break;
                    }
                    mask |= row_bits[member];
                }
                if mask != 0 {
                    cheapest
                        .entry(mask)
                        .and_modify(|old| {
                            let old_cost = p.duties[*old].cost;
                            if duty.cost < old_cost || (duty.cost == old_cost && id < *old) {
                                *old = id;
                            }
                        })
                        .or_insert(id);
                }
            }
        }
        for &trip in free_trips {
            row_bits[trip] = 0;
        }

        let mut columns: Vec<_> = cheapest
            .into_iter()
            .map(|(rows, id)| Column { id, rows })
            .collect();
        columns.sort_unstable_by(|a, b| {
            let a_cost = p.duties[a.id].cost / a.rows.count_ones() as f64;
            let b_cost = p.duties[b.id].cost / b.rows.count_ones() as f64;
            a_cost.total_cmp(&b_cost).then_with(|| a.id.cmp(&b.id))
        });
        let mut by_row = vec![Vec::new(); free_trips.len()];
        for (position, column) in columns.iter().enumerate() {
            let mut bits = column.rows;
            while bits != 0 {
                by_row[bits.trailing_zeros() as usize].push(position);
                bits &= bits - 1;
            }
        }
        let uniform_cost = columns
            .first()
            .map(|c| p.duties[c.id].cost)
            .filter(|&cost| cost > 0.0 && columns.iter().all(|c| p.duties[c.id].cost == cost));
        Some(Self {
            problem: p,
            columns,
            by_row,
            uniform_cost,
        })
    }

    fn search(
        &self,
        cutoff: f64,
        max_nodes: u64,
        first_only: bool,
        budget: &mut Budget,
    ) -> Option<Vec<usize>> {
        let mut state = Search {
            subproblem: self,
            selected: Vec::new(),
            memo: HashMap::new(),
            best_cost: cutoff,
            best: None,
            max_nodes,
            first_only,
            budget,
        };
        let all_rows = u64::MAX >> (64 - self.by_row.len());
        state.visit(all_rows, 0.0);
        state.best
    }
}

struct Search<'a, 'b> {
    subproblem: &'a Subproblem<'a>,
    selected: Vec<usize>,
    memo: HashMap<u64, f64>,
    best_cost: f64,
    best: Option<Vec<usize>>,
    max_nodes: u64,
    first_only: bool,
    budget: &'b mut Budget,
}

impl Search<'_, '_> {
    fn visit(&mut self, remaining: u64, spent: f64) {
        if remaining == 0 {
            if spent < self.best_cost {
                self.best_cost = spent;
                self.best = Some(self.selected.clone());
            }
            return;
        }
        if self.max_nodes == 0
            || spent >= self.best_cost
            || (self.first_only && self.best.is_some())
            || !self.budget.tick()
        {
            return;
        }
        self.max_nodes -= 1;
        if self.memo.get(&remaining).is_some_and(|&old| old <= spent) {
            return;
        }
        if self.memo.len() < 100_000 {
            self.memo.insert(remaining, spent);
        }
        let sub = self.subproblem;
        let mut branch_row = 0;
        let mut branch_count = usize::MAX;
        let mut row_bits = remaining;
        let mut individual_bound = 0.0_f64;
        let mut allocated_bound = 0.0;
        let mut scanned = 0;
        while row_bits != 0 {
            let row = row_bits.trailing_zeros() as usize;
            row_bits &= row_bits - 1;
            let mut count = 0;
            let mut min_cost = f64::INFINITY;
            let mut min_share = f64::INFINITY;
            for &pos in &sub.by_row[row] {
                scanned += 1;
                if scanned % 512 == 0 && self.budget.stopped() {
                    return;
                }
                let col = sub.columns[pos];
                if col.rows & remaining == col.rows {
                    let cost = sub.problem.duties[col.id].cost;
                    min_cost = min_cost.min(cost);
                    min_share = min_share.min(cost / col.rows.count_ones() as f64);
                    count += 1;
                }
            }
            if count == 0 {
                return;
            }
            if count < branch_count {
                branch_row = row;
                branch_count = count;
            }
            individual_bound = individual_bound.max(min_cost);
            allocated_bound += min_share;
        }
        // Every admissible duty can pay all the minimum cost shares of its trips.
        // Leave roundoff slack on the bound, including on decimal objectives.
        let residual_bound = individual_bound.max(allocated_bound);
        if self.best_cost.is_finite() {
            if let Some(unit) = sub.uniform_cost {
                let available_duties = (self.best_cost - spent) / unit;
                let required_duties = (residual_bound / unit - 1e-10).ceil();
                if required_duties >= available_duties {
                    return;
                }
            } else if spent + residual_bound > self.best_cost + 1e-12 * self.best_cost.abs() {
                return;
            }
        }
        for &pos in &sub.by_row[branch_row] {
            if self.max_nodes == 0
                || self.budget.stopped()
                || (self.first_only && self.best.is_some())
            {
                break;
            }
            let col = sub.columns[pos];
            if col.rows & remaining == col.rows {
                self.selected.push(col.id);
                self.visit(
                    remaining ^ col.rows,
                    spent + sub.problem.duties[col.id].cost,
                );
                self.selected.pop();
            }
        }
    }
}

fn owners(p: &Problem, selection: &[usize]) -> Vec<usize> {
    let mut owner = vec![0; p.trip_count];
    for (position, &id) in selection.iter().enumerate() {
        for &trip in &p.duties[id].trips {
            owner[trip] = position;
        }
    }
    owner
}

/// Relax the incumbent duties touched by an alternative duty and a few extra
/// duties. Every remaining duty retains all its trips.
fn neighborhood(
    p: &Problem,
    by_trip: &[Vec<usize>],
    selection: &[usize],
    owner: &[usize],
    random: &mut Random,
) -> (Vec<usize>, Vec<usize>, f64) {
    let mut free = Vec::new();
    let mut removed = Vec::new();
    let mut remaining_cost = 0.0;
    let mut release = |position| {
        let id: usize = selection[position];
        let trips = &p.duties[id].trips;
        if free.len() + trips.len() <= 64 && !removed.contains(&position) {
            free.extend_from_slice(trips);
            removed.push(position);
            remaining_cost += p.duties[id].cost;
        }
    };

    let mut trip = random.index(p.trip_count);
    let relative_cost = |trip: usize| {
        let incumbent = &p.duties[selection[owner[trip]]];
        let alternative = &p.duties[by_trip[trip][0]];
        incumbent.cost / incumbent.trips.len() as f64
            - alternative.cost / alternative.trips.len() as f64
    };
    for _ in 0..3 {
        let candidate = random.index(p.trip_count);
        if relative_cost(candidate) > relative_cost(trip) {
            trip = candidate;
        }
    }
    let row = &by_trip[trip];
    let top = row.len().min(48);
    let anchor = row[random.index(top)];
    let anchor_trips = &p.duties[anchor].trips;
    if anchor_trips.len() <= 64 {
        for &member in anchor_trips {
            release(owner[member]);
        }
    } else {
        release(owner[trip]);
    }

    let extra = 2 + random.index(8);
    for _ in 0..extra {
        release(random.index(selection.len()));
    }

    let fixed = selection
        .iter()
        .enumerate()
        .filter(|(position, _)| !removed.contains(position))
        .map(|(_, &id)| id)
        .collect();
    (free, fixed, remaining_cost)
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = if let Some(solution) = initial {
        let objective = check_selection(p, &solution.selected_duties)?;
        budget.record(objective);
        Some((objective, solution.clone()))
    } else {
        None
    };
    if p.trip_count == 0 {
        consider(p, Vec::new(), &mut best, budget);
    }
    let finished = |best: &Incumbent, budget: &Budget| {
        budget.stopped()
            || best
                .as_ref()
                .is_some_and(|(objective, _)| *objective == 0.0 || budget.construct_only())
    };
    if finished(&best, budget) {
        return Ok(best.map(|(_, solution)| solution));
    }
    let singletons: Option<Vec<_>> = cheapest_singletons(p).into_iter().collect();
    let Some(order) = duty_order(p, None, None, budget) else {
        if let Some(ids) = singletons {
            consider(p, ids, &mut best, budget);
        }
        return Ok(best.map(|(_, solution)| solution));
    };
    if let Some(ids) = &singletons {
        consider(p, greedy(p, &order, ids, budget), &mut best, budget);
    }
    if finished(&best, budget) {
        return Ok(best.map(|(_, solution)| solution));
    }
    let Some(by_trip) = trip_index(p, &order, budget) else {
        return Ok(best.map(|(_, solution)| solution));
    };
    if by_trip.iter().any(Vec::is_empty) {
        return Ok(None);
    }
    let Some(anchors) = AnchorIndex::new(p, budget) else {
        return Ok(best.map(|(_, s)| s));
    };
    let mut row_bits = vec![0; p.trip_count];
    if p.trip_count <= 48 {
        let all_trips: Vec<_> = (0..p.trip_count).collect();
        let cutoff = best.as_ref().map_or(f64::INFINITY, |(value, _)| *value);
        if let Some(search) = Subproblem::build(p, &anchors, &all_trips, &mut row_bits, budget) {
            if let Some(ids) = search.search(cutoff, u64::MAX, budget.construct_only(), budget) {
                consider(p, ids, &mut best, budget);
            }
        }
        return Ok(best.map(|(_, solution)| solution));
    }
    if best.is_none() {
        if let Some(ids) = find_partition(p, &by_trip, budget) {
            consider(p, ids, &mut best, budget);
        }
    }
    if best.is_none() || finished(&best, budget) {
        return Ok(best.map(|(_, solution)| solution));
    }

    let mut owner = owners(p, &best.as_ref().unwrap().1.selected_duties);
    let mut random = Random(budget.seed());
    let weights: Vec<_> = by_trip
        .iter()
        .map(|duties| 1.0 / (duties.len() as f64).cbrt())
        .collect();
    let mut attempts = 0_u64;
    while budget.tick() {
        attempts += 1;
        if attempts % 32 == 1 {
            if let Some(ids) = &singletons {
                let perturb = (attempts != 1).then_some(&mut random);
                if let Some(restart) = duty_order(p, Some(&weights), perturb, budget) {
                    if consider(p, greedy(p, &restart, ids, budget), &mut best, budget) {
                        owner = owners(p, &best.as_ref().unwrap().1.selected_duties);
                    }
                }
            }
        }
        let incumbent = &best.as_ref().unwrap().1.selected_duties;
        let (free, mut fixed, cutoff) = neighborhood(p, &by_trip, incumbent, &owner, &mut random);
        if free.is_empty() || cutoff == 0.0 {
            continue;
        }
        let Some(search) = Subproblem::build(p, &anchors, &free, &mut row_bits, budget) else {
            break;
        };
        if let Some(repair) = search.search(cutoff, 1_000, true, budget) {
            fixed.extend(repair);
            if consider(p, fixed, &mut best, budget) {
                owner = owners(p, &best.as_ref().unwrap().1.selected_duties);
            }
        }
        if finished(&best, budget) {
            break;
        }
    }
    Ok(best.map(|(_, solution)| solution))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duty(trips: &[usize], cost: f64) -> Duty {
        Duty {
            trips: trips.to_vec(),
            cost,
        }
    }

    fn exhaustive(p: &Problem) -> Option<f64> {
        let mut optimum = f64::INFINITY;
        for subset in 0..(1_u64 << p.duties.len()) {
            let mut counts = vec![0; p.trip_count];
            let mut cost = 0.0;
            for (column, duty) in p.duties.iter().enumerate() {
                if subset & (1 << column) != 0 {
                    for &trip in &duty.trips {
                        counts[trip] += 1;
                    }
                    cost += duty.cost;
                }
            }
            if counts.iter().all(|&count| count == 1) {
                optimum = optimum.min(cost);
            }
        }
        optimum.is_finite().then_some(optimum)
    }

    #[test]
    fn sparse_exact_search_agrees_with_small_oracle() {
        let mut rng = Random(72);
        for _ in 0..32 {
            let duties = (0..10)
                .map(|_| {
                    let mask = 1 + rng.index(31);
                    Duty {
                        trips: (0..5).filter(|trip| mask & (1 << trip) != 0).collect(),
                        cost: rng.index(20) as f64 / 10.0,
                    }
                })
                .collect();
            let p = Problem {
                trip_count: 5,
                duties,
            };
            let answer = solve(&p, None, &mut Budget::new(2.0, 50_000, 41)).unwrap();
            let observed = answer.as_ref().map(|s| check(&p, s).unwrap());
            match (exhaustive(&p), observed) {
                (Some(expected), Some(actual)) => assert!((expected - actual).abs() < 1e-10),
                (None, None) => {}
                pair => panic!("oracle and search disagree: {pair:?}"),
            }
        }
    }

    #[test]
    fn handles_rows_with_no_singletons_and_late_backtracking() {
        let mut p = Problem {
            trip_count: 51,
            duties: vec![
                duty(&[0, 1], 0.1),
                duty(&[0, 2], 0.3),
                duty(&[1], 0.3),
                duty(&[1, 2], 0.4),
                duty(&[0, 1, 2], 1.5),
            ],
        };
        p.duties.extend((3..51).map(|i| duty(&[i], 0.0)));
        let answer = solve(&p, None, &mut Budget::new(1.0, 10_000, 41).construction())
            .unwrap()
            .unwrap();
        assert!(check(&p, &answer).unwrap().is_finite());
    }

    #[test]
    fn repairs_a_greedy_trap_on_a_large_pool() {
        let mut p = Problem {
            trip_count: 52,
            duties: vec![duty(&[0, 1], 0.1), duty(&[0, 2], 0.2), duty(&[1, 3], 0.2)],
        };
        p.duties
            .extend((0..52).map(|i| duty(&[i], f64::from(u8::from(i < 4)))));
        let answer = solve(&p, None, &mut Budget::new(1.0, 20_000, 41))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &answer).unwrap(), 0.4);
    }

    #[test]
    fn validates_witnesses_and_preserves_a_start_when_stopped() {
        let p = Problem {
            trip_count: 2,
            duties: vec![duty(&[0], 0.2), duty(&[1], 0.8), duty(&[0, 1], 0.5)],
        };
        let selected = |ids: &[usize]| Solution {
            selected_duties: ids.to_vec(),
        };
        assert!(check(&p, &selected(&[0, 2])).is_err());
        assert!(check(&p, &selected(&[0, 0])).is_err());
        assert!(check(&p, &selected(&[2, 42])).is_err());
        assert!(check(&p, &selected(&[1])).is_err());
        let start = selected(&[1, 0]);
        let mut stopped = Budget::new(1.0, 0, 41);
        let answer = solve(&p, Some(&start), &mut stopped).unwrap().unwrap();
        assert_eq!(answer.selected_duties, start.selected_duties);
        assert!(solve(&p, Some(&selected(&[2, 2])), &mut stopped).is_err());
        for malformed in [
            duty(&[0, 0], 1.0),
            duty(&[2], 1.0),
            duty(&[1], f64::NAN),
            duty(&[0], -0.1),
            duty(&[], 0.0),
        ] {
            let mut bad = p.clone();
            bad.duties.push(malformed);
            assert!(validate(&bad).is_err());
        }
        let empty = Problem {
            trip_count: 0,
            duties: Vec::new(),
        };
        assert_eq!(check(&empty, &selected(&[])).unwrap(), 0.0);
    }
}
