use super::*;

// Keep the enumeration and recursion bounded on instances with very wide domains.
const MAX_FLIGHTS: usize = 128;
const MAX_PROFILE_SPAN: usize = 2_048;
const MAX_DENSE_CELLS: usize = 16_384;
const MAX_THRESHOLDS: usize = 128;
const MAX_OPTIONS_PER_FLIGHT: usize = 4_096;
const MAX_LIVE_DOMAIN_INDICES: usize = 1_000_000;
const MAX_PROFILE_ROWS: usize = 250_000;
const WORK_BATCH: usize = 128;

struct OptionProfile {
    assignment: Assignment,
    rows: Vec<Load>,
    pressure: f64,
}

#[derive(Default)]
struct Work {
    evaluations: usize,
}

impl Work {
    fn charge(&mut self, budget: &mut Budget) -> bool {
        self.evaluations += 1;
        if self.evaluations.is_multiple_of(WORK_BATCH) {
            budget.tick()
        } else {
            !budget.interrupted()
        }
    }
}

struct PeakCosts {
    // Each level stores the original threshold index, or None for the free level.
    // Cost order turns even a nonmonotone penalty table into a monotone load cost.
    levels: Vec<(f64, f64, Option<usize>)>,
    peak_at: Vec<Option<usize>>,
}

impl PeakCosts {
    fn new(p: &Problem) -> Self {
        let mut peak_at = vec![None; p.periods];
        for (i, &[lo, hi]) in p.peaks.iter().enumerate() {
            peak_at[lo..=hi].fill(Some(i));
        }
        let mut levels = vec![(0.0, p.target + EPS, None)];
        levels.extend(
            p.thresholds
                .iter()
                .zip(&p.penalties)
                .enumerate()
                .map(|(i, (&slack, &cost))| (cost, p.target + slack + EPS, Some(i))),
        );
        levels.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self { levels, peak_at }
    }

    fn cost(&self, p: &Problem, carousel: usize, bags: i64) -> f64 {
        let utilization = bags as f64 / p.carousels[carousel].belt as f64;
        self.levels
            .iter()
            .find(|&&(_, cap, _)| utilization <= cap)
            .map_or(f64::INFINITY, |&(cost, _, _)| cost)
    }

    fn solution(&self, p: &Problem, usage: &Usage, assignments: &[Assignment]) -> Solution {
        let mut indicators = Vec::new();
        for (carousel, rows) in usage.carousel.iter().enumerate() {
            for (peak, &[lo, hi]) in p.peaks.iter().enumerate() {
                let maximum = rows[lo..=hi].iter().map(|r| r.bags).max().unwrap_or(0);
                let utilization = maximum as f64 / p.carousels[carousel].belt as f64;
                if let Some(&(_, _, Some(threshold))) =
                    self.levels.iter().find(|&&(_, cap, _)| utilization <= cap)
                {
                    indicators.push(Indicator {
                        carousel,
                        peak,
                        threshold,
                    });
                }
            }
        }
        Solution {
            assignments: assignments.to_vec(),
            indicators,
        }
    }
}

fn dominates(
    a: &OptionProfile,
    b: &OptionProfile,
    earliest: usize,
    peak_at: &[Option<usize>],
) -> bool {
    a.assignment.carousel == b.assignment.carousel
        && a.rows.iter().zip(&b.rows).enumerate().all(|(i, (a, b))| {
            a.stations <= b.stations
                && a.parking <= b.parking
                && a.storage <= b.storage
                && (peak_at[earliest + i].is_none() || a.bags <= b.bags)
        })
}

fn enumerate(
    p: &Problem,
    peaks: &PeakCosts,
    work: &mut Work,
    budget: &mut Budget,
) -> Option<Vec<Vec<OptionProfile>>> {
    let mut count = 0usize;
    p.flights
        .iter()
        .map(|f| {
            let mut options: Vec<OptionProfile> = Vec::new();
            let last = f.end - p.depletion_offset - 1;
            let span = f.end - f.earliest;
            for (carousel, c) in p.carousels.iter().enumerate() {
                let Some([lo, hi]) = f.station_bounds[carousel] else {
                    continue;
                };
                if f.containers > c.parking {
                    continue;
                }
                for stations in lo..=hi.min(c.stations) {
                    for start in f.earliest..=f.latest.min(last) {
                        for depletion in start..=if start == f.earliest { start } else { last } {
                            count = count.saturating_add(span);
                            if count > MAX_PROFILE_ROWS || !work.charge(budget) {
                                return None;
                            }
                            let assignment = Assignment {
                                carousel,
                                stations,
                                start,
                                depletion,
                            };
                            let rows: Vec<_> = profile(p, f, assignment).unwrap().collect();
                            let tail = rows.last().unwrap();
                            if tail.bags != 0 || tail.storage != 0 {
                                continue;
                            }
                            let mut pressure = 0.0;
                            let mut feasible = true;
                            for (t, row) in (f.earliest..f.end).zip(&rows) {
                                if row.storage > p.storage_capacity[t]
                                    || (peaks.peak_at[t].is_some()
                                        && !peaks.cost(p, carousel, row.bags).is_finite())
                                {
                                    feasible = false;
                                    break;
                                }
                                pressure += row.stations as f64 / c.stations as f64
                                    + row.parking as f64 / c.parking as f64
                                    + row.storage as f64 / p.storage_capacity[t].max(1) as f64;
                                if peaks.peak_at[t].is_some() {
                                    pressure += row.bags as f64 / c.belt as f64;
                                }
                            }
                            if feasible {
                                let option = OptionProfile {
                                    assignment,
                                    rows,
                                    pressure,
                                };
                                // Pairwise filtering is only used while the domain is small.
                                if options.len() < 128 {
                                    if options
                                        .iter()
                                        .any(|x| dominates(x, &option, f.earliest, &peaks.peak_at))
                                    {
                                        continue;
                                    }
                                    options.retain(|x| {
                                        !dominates(&option, x, f.earliest, &peaks.peak_at)
                                    });
                                }
                                if options.len() == MAX_OPTIONS_PER_FLIGHT {
                                    return None;
                                }
                                options.push(option);
                            }
                        }
                    }
                }
            }
            Some(options)
        })
        .collect()
}

struct Domain {
    flight: usize,
    options: Vec<usize>,
}

struct Search<'a> {
    problem: &'a Problem,
    peaks: PeakCosts,
    options: Vec<Vec<OptionProfile>>,
    usage: Usage,
    peak_loads: Vec<i64>,
    assignments: Vec<Assignment>,
    work: Work,
    budget: &'a mut Budget,
    best: &'a mut Option<Solution>,
    cutoff: f64,
}

impl Search<'_> {
    fn evaluate(&self, flight: usize, option: usize, peak_loads: &mut [i64]) -> f64 {
        peak_loads.copy_from_slice(&self.peak_loads);
        let p = self.problem;
        let choice = &self.options[flight][option];
        let c = choice.assignment.carousel;
        for (t, row) in (p.flights[flight].earliest..).zip(&choice.rows) {
            let used = self.usage.carousel[c][t];
            if used.stations + row.stations > p.carousels[c].stations
                || used.parking + row.parking > p.carousels[c].parking
                || self.usage.storage[t] + row.storage > p.storage_capacity[t]
            {
                return f64::INFINITY;
            }
            if let Some(peak) = self.peaks.peak_at[t] {
                let i = c * p.peaks.len() + peak;
                peak_loads[i] = peak_loads[i].max(used.bags + row.bags);
            }
        }
        let mut cost = 0.0;
        for (i, &bags) in peak_loads.iter().enumerate() {
            if i.is_multiple_of(WORK_BATCH) && self.budget.interrupted() {
                return f64::INFINITY;
            }
            cost += self.peaks.cost(p, i / p.peaks.len(), bags);
            if cost >= self.cutoff {
                break;
            }
        }
        cost
    }

    fn visit(&mut self, domains: &[Domain]) {
        if self.budget.interrupted() {
            return;
        }
        if domains.is_empty() {
            let candidate = self
                .peaks
                .solution(self.problem, &self.usage, &self.assignments);
            if let Ok(cost) = check(self.problem, &candidate) {
                if cost < self.cutoff {
                    self.cutoff = cost;
                    self.budget.record(cost);
                    *self.best = Some(candidate);
                }
            }
            return;
        }

        let mut child_domains = Vec::with_capacity(domains.len());
        let mut smallest = usize::MAX;
        let mut branch = 0;
        let mut ranked = Vec::new();
        let mut scratch = self.peak_loads.clone();
        for domain in domains {
            let mut feasible = Vec::new();
            for &option in &domain.options {
                if !self.work.charge(self.budget) {
                    return;
                }
                let cost = self.evaluate(domain.flight, option, &mut scratch);
                if cost < self.cutoff {
                    feasible.push((option, cost));
                }
            }
            if feasible.is_empty() {
                return;
            }
            let options = feasible.iter().map(|&(option, _)| option).collect();
            if feasible.len() < smallest {
                smallest = feasible.len();
                branch = child_domains.len();
                ranked = feasible;
            }
            child_domains.push(Domain {
                flight: domain.flight,
                options,
            });
        }
        let flight = child_domains.remove(branch).flight;
        ranked.sort_by(|&(a, x), &(b, y)| {
            x.total_cmp(&y).then_with(|| {
                self.options[flight][a]
                    .pressure
                    .total_cmp(&self.options[flight][b].pressure)
            })
        });
        let f = &self.problem.flights[flight];
        for (option, cost) in ranked {
            if self.budget.stopped() || self.cutoff == 0.0 {
                return;
            }
            if cost >= self.cutoff {
                break;
            }
            self.evaluate(flight, option, &mut scratch);
            std::mem::swap(&mut self.peak_loads, &mut scratch);
            let assignment = self.options[flight][option].assignment;
            self.assignments[flight] = assignment;
            self.usage.update(self.problem, f, assignment, 1).unwrap();
            self.visit(&child_domains);
            self.usage.update(self.problem, f, assignment, -1).unwrap();
            std::mem::swap(&mut self.peak_loads, &mut scratch);
        }
    }
}

fn within_search_limits(p: &Problem) -> bool {
    p.flights.len() <= MAX_FLIGHTS
        && p.thresholds.len() <= MAX_THRESHOLDS
        && p.periods <= MAX_DENSE_CELLS
        && p.periods.saturating_mul(p.carousels.len()) <= MAX_DENSE_CELLS
        && p.peaks.len().saturating_mul(p.carousels.len()) <= MAX_DENSE_CELLS
        && p.flights
            .iter()
            .all(|f| f.end - f.earliest <= MAX_PROFILE_SPAN)
}

pub(super) fn improve(p: &Problem, best: &mut Option<Solution>, value: f64, budget: &mut Budget) {
    if budget.construct_only() || value == 0.0 || !within_search_limits(p) || !budget.tick() {
        return;
    }
    let peaks = PeakCosts::new(p);
    let mut work = Work::default();
    let Some(options) = enumerate(p, &peaks, &mut work, budget) else {
        return;
    };
    let option_count: usize = options.iter().map(Vec::len).sum();
    // Every recursive frame can retain domains for the remaining flights.
    if option_count.saturating_mul(p.flights.len()) > MAX_LIVE_DOMAIN_INDICES {
        return;
    }
    let domains: Vec<_> = options
        .iter()
        .enumerate()
        .map(|(flight, options)| Domain {
            flight,
            options: (0..options.len()).collect(),
        })
        .collect();
    if domains.iter().any(|d| d.options.is_empty()) {
        return;
    }
    budget.decision(63, p.flights.len() as u64, option_count as u64);
    let assignments = options.iter().map(|o| o[0].assignment).collect();
    Search {
        problem: p,
        peaks,
        options,
        usage: Usage::new(p),
        peak_loads: vec![0; p.peaks.len() * p.carousels.len()],
        assignments,
        work,
        budget,
        best,
        cutoff: value,
    }
    .visit(&domains);
}
