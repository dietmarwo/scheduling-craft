use super::{check, coverage_cost, feasible_row, Budget, Problem, Solution};
use std::collections::HashMap;

const MAX_CELLS: usize = 64;
const MAX_PATTERNS: usize = 65_536;
const PRICE_TRIALS: usize = 48;
const PRICE_BOUNDS: usize = 4;

struct Pattern {
    row: Vec<Option<usize>>,
    cells: Vec<usize>,
    mask: u64,
    cost: f64,
}

struct Bound {
    prices: Vec<f64>,
    suffix: Vec<f64>,
    value: f64,
}

/// Enumerate complete rows only when the unpruned row domains fit the work cap.
fn enumerate(
    p: &Problem,
    requests: &[Vec<Vec<f64>>],
    budget: &mut Budget,
) -> Option<Vec<(usize, Vec<Pattern>)>> {
    let shifts = p.shift_minutes.len();
    let days = p.coverage.len();
    if days * shifts > MAX_CELLS || p.nurses.len() > 24 {
        return None;
    }
    let mut domains = Vec::new();
    let mut remaining = MAX_PATTERNS;
    for n in &p.nurses {
        let mut options = vec![None];
        options.extend((0..shifts).filter(|&s| n.max_shifts[s] > 0).map(Some));
        let available: Vec<_> = (0..days).filter(|d| !n.unavailable.contains(d)).collect();
        let size = usize::checked_pow(options.len(), available.len() as u32)?;
        remaining = remaining.checked_sub(size)?;
        domains.push((options, available, size));
    }
    let mut result = Vec::new();
    for (i, (options, days_available, size)) in domains.into_iter().enumerate() {
        let mut row = vec![None; days];
        let mut patterns = Vec::new();
        for encoded in 0..size {
            if encoded % 32 == 0 && !budget.tick() {
                return None;
            }
            let mut code = encoded;
            for &day in &days_available {
                row[day] = options[code % options.len()];
                code /= options.len();
            }
            if feasible_row(p, i, &row) {
                let cells: Vec<_> = row
                    .iter()
                    .enumerate()
                    .filter_map(|(d, s)| s.map(|s| d * shifts + s))
                    .collect();
                let mask = cells.iter().fold(0, |mask, &cell| mask | (1 << cell));
                let cost = row
                    .iter()
                    .enumerate()
                    .map(|(d, s)| requests[i][d][s.unwrap_or(shifts)])
                    .sum();
                patterns.push(Pattern {
                    row: row.clone(),
                    cells,
                    mask,
                    cost,
                });
            }
        }
        if patterns.is_empty() {
            return None;
        }
        result.push((i, patterns));
    }
    result.sort_by_key(|(_, patterns)| patterns.len());
    Some(result)
}

fn linear_cost(pattern: &Pattern, prices: &[f64]) -> f64 {
    pattern.cost + pattern.cells.iter().map(|&c| prices[c]).sum::<f64>()
}

/// Every slope in [-under, over] defines an affine lower bound on deviation cost.
/// Projected subgradient steps look for slopes that account for row competition.
fn price_bounds(
    patterns: &[(usize, Vec<Pattern>)],
    coverage: &[super::Coverage],
    budget: &mut Budget,
) -> Vec<Bound> {
    let mut prices = vec![0.; coverage.len()];
    let mut bounds = Vec::<Bound>::new();
    for trial in 0..PRICE_TRIALS {
        if !budget.tick() {
            break;
        }
        let mut staffing = vec![0_usize; coverage.len()];
        let mut suffix = vec![0.; patterns.len() + 1];
        for (i, (_, options)) in patterns.iter().enumerate().rev() {
            let mut best = (&options[0], f64::INFINITY);
            for option in options {
                let value = linear_cost(option, &prices);
                if value < best.1 {
                    best = (option, value);
                }
            }
            for &cell in &best.0.cells {
                staffing[cell] += 1;
            }
            suffix[i] = suffix[i + 1] + best.1;
        }
        let intercept = coverage
            .iter()
            .zip(&prices)
            .map(|(c, price)| -price * c.preferred as f64)
            .sum::<f64>();
        for value in &mut suffix {
            *value += intercept;
        }
        let value = suffix[0];
        if bounds.last().is_none_or(|b| value > b.value) || bounds.len() < PRICE_BOUNDS {
            bounds.push(Bound {
                prices: prices.clone(),
                suffix,
                value,
            });
            bounds.sort_by(|a, b| b.value.total_cmp(&a.value));
            bounds.truncate(PRICE_BOUNDS);
        }
        for ((price, c), actual) in prices.iter_mut().zip(coverage).zip(staffing) {
            let imbalance = actual as f64 - c.preferred as f64;
            let scale = (c.under + c.over) / (1. + trial as f64).sqrt();
            *price = (*price + scale * imbalance / patterns.len() as f64).clamp(-c.under, c.over);
        }
    }
    bounds
}

struct Search<'a> {
    p: &'a Problem,
    patterns: Vec<(usize, Vec<Pattern>)>,
    bounds: Vec<Bound>,
    suffix_min: Vec<Vec<usize>>,
    suffix_max: Vec<Vec<usize>>,
    coverage_values: Vec<Vec<f64>>,
    seen: Vec<HashMap<u128, f64>>,
    staffing: Vec<usize>,
    selected: Vec<usize>,
    best: Option<Solution>,
    value: f64,
    tolerance: f64,
    count_bits: u32,
}

impl Search<'_> {
    fn visit(
        &mut self,
        depth: usize,
        cost: f64,
        loads: [f64; PRICE_BOUNDS],
        key: u128,
        budget: &mut Budget,
    ) {
        if !budget.tick() {
            return;
        }
        if self
            .bounds
            .iter()
            .zip(loads)
            .any(|(b, load)| cost + b.suffix[depth] + load > self.value + self.tolerance)
        {
            return;
        }
        if self.count_bits > 0 {
            if self.seen[depth]
                .get(&key)
                .is_some_and(|&prior| prior <= cost)
            {
                return;
            }
            if self.seen[depth].len() < 32_768 {
                self.seen[depth].insert(key, cost);
            }
        }
        let mut optimistic = cost;
        for (cell, coverage) in self.p.coverage.iter().flatten().enumerate() {
            let lo = self.staffing[cell] + self.suffix_min[depth][cell];
            let hi = self.staffing[cell] + self.suffix_max[depth][cell];
            optimistic += self.coverage_values[cell][coverage.preferred.clamp(lo, hi)];
        }
        if optimistic > self.value + self.tolerance {
            return;
        }
        if depth == self.patterns.len() {
            if optimistic < self.value {
                let mut assignments = vec![Vec::new(); depth];
                for ((i, options), &choice) in self.patterns.iter().zip(&self.selected) {
                    assignments[*i] = options[choice].row.clone();
                }
                let candidate = Solution { assignments };
                if let Ok(value) = check(self.p, &candidate) {
                    if value < self.value {
                        self.value = value;
                        self.best = Some(candidate);
                        budget.record(value);
                    }
                }
            }
            return;
        }
        for index in 0..self.patterns[depth].1.len() {
            if self.value == 0. || budget.stopped() {
                break;
            }
            let pattern = &self.patterns[depth].1[index];
            let mut child_loads = loads;
            let mut child_key = key;
            for &cell in &pattern.cells {
                self.staffing[cell] += 1;
                if self.count_bits > 0 {
                    child_key += 1_u128 << (cell * self.count_bits as usize);
                }
                for (load, bound) in child_loads.iter_mut().zip(&self.bounds) {
                    *load += bound.prices[cell];
                }
            }
            let child_cost = cost + pattern.cost;
            self.selected[depth] = index;
            self.visit(depth + 1, child_cost, child_loads, child_key, budget);
            for &cell in &self.patterns[depth].1[index].cells {
                self.staffing[cell] -= 1;
            }
        }
    }
}

pub(super) fn improve(
    p: &Problem,
    requests: &[Vec<Vec<f64>>],
    incumbent: Option<&Solution>,
    budget: &mut Budget,
) -> Option<Solution> {
    let value = incumbent
        .and_then(|solution| check(p, solution).ok())
        .unwrap_or(f64::INFINITY);
    if value == 0. {
        return None;
    }
    let mut patterns = enumerate(p, requests, budget)?;
    let coverage: Vec<_> = p.coverage.iter().flatten().copied().collect();
    let bounds = price_bounds(&patterns, &coverage, budget);
    // Sum the absolute magnitudes conservatively before pruning with floating-point bounds.
    let tolerance = 1e-11
        * (1.
            + p.requests.iter().map(|r| r.penalty).sum::<f64>()
            + coverage
                .iter()
                .map(|c| (c.under + c.over) * (c.preferred as f64 + patterns.len() as f64))
                .sum::<f64>());
    let nurses = patterns.len();
    let cells = coverage.len();
    let mut suffix_min = vec![vec![0; cells]; nurses + 1];
    let mut suffix_max = suffix_min.clone();
    for (depth, (_, options)) in patterns.iter_mut().enumerate().rev() {
        let mandatory = options
            .iter()
            .fold(u64::MAX, |acc, option| acc & option.mask);
        let possible = options.iter().fold(0, |acc, option| acc | option.mask);
        for cell in 0..cells {
            suffix_min[depth][cell] =
                suffix_min[depth + 1][cell] + ((mandatory >> cell) & 1) as usize;
            suffix_max[depth][cell] =
                suffix_max[depth + 1][cell] + ((possible >> cell) & 1) as usize;
        }
        if let Some(bound) = bounds.first() {
            let mut ranked: Vec<_> = std::mem::take(options)
                .into_iter()
                .map(|option| (linear_cost(&option, &bound.prices), option))
                .collect();
            ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
            options.extend(ranked.into_iter().map(|(_, option)| option));
        }
    }
    let coverage_values = coverage
        .iter()
        .map(|&c| (0..=nurses).map(|count| coverage_cost(c, count)).collect())
        .collect();
    let count_bits = usize::BITS - nurses.leading_zeros();
    let mut search = Search {
        p,
        patterns,
        bounds,
        suffix_min,
        suffix_max,
        coverage_values,
        seen: (0..=nurses).map(|_| HashMap::new()).collect(),
        staffing: vec![0; cells],
        selected: vec![0; nurses],
        best: None,
        value,
        tolerance,
        count_bits: if cells * count_bits as usize <= 128 {
            count_bits
        } else {
            0
        },
    };
    search.visit(0, 0., [0.; PRICE_BOUNDS], 0, budget);
    search.best
}
