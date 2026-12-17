use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "baggage-search")]
mod search;

const EPS: f64 = 1e-9;
const CAP_LIMIT: i64 = 1_000_000_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carousel {
    pub stations: i64,
    pub parking: i64,
    pub belt: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flight {
    pub earliest: usize,
    pub latest: usize,
    pub end: usize,
    pub containers: i64,
    pub arrivals: Vec<i64>,
    pub station_bounds: Vec<Option<[i64; 2]>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub periods: usize,
    pub carousels: Vec<Carousel>,
    pub flights: Vec<Flight>,
    pub storage_capacity: Vec<i64>,
    pub depletion_rate: i64,
    pub depletion_offset: usize,
    pub working_rate: i64,
    pub peaks: Vec<[usize; 2]>,
    pub target: f64,
    pub thresholds: Vec<f64>,
    pub penalties: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub carousel: usize,
    pub stations: i64,
    pub start: usize,
    pub depletion: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Indicator {
    pub carousel: usize,
    pub peak: usize,
    pub threshold: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub assignments: Vec<Assignment>,
    pub indicators: Vec<Indicator>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let quantity = |x: i64| (0..=CAP_LIMIT).contains(&x);
    let positive = |x: i64| x > 0 && quantity(x);
    if p.periods == 0
        || p.storage_capacity.len() != p.periods
        || p.storage_capacity.iter().any(|&x| !quantity(x))
        || !positive(p.depletion_rate)
        || !positive(p.working_rate)
        || !p.target.is_finite()
        || !(0.0..1.0).contains(&p.target)
        || p.thresholds.len() != p.penalties.len()
        || p.thresholds.iter().any(|x| !x.is_finite() || *x <= 0.0)
        || p.thresholds.windows(2).any(|x| x[0] >= x[1])
        || p.penalties.iter().any(|x| !x.is_finite() || *x < 0.0)
        || p.peaks.iter().any(|r| r[0] > r[1] || r[1] >= p.periods)
        || p.peaks
            .iter()
            .enumerate()
            .any(|(i, a)| p.peaks[..i].iter().any(|b| a[0] <= b[1] && b[0] <= a[1]))
        || p.carousels
            .iter()
            .any(|c| !positive(c.belt) || !positive(c.stations) || !positive(c.parking))
        || p.flights.iter().any(|f| {
            f.earliest > f.latest
                || f.earliest >= f.end.saturating_sub(p.depletion_offset)
                || f.latest >= f.end
                || f.end > p.periods
                || !quantity(f.containers)
                || f.arrivals.len() > f.end.saturating_sub(f.earliest)
                || f.arrivals.iter().any(|&x| !quantity(x))
                || f.station_bounds.len() != p.carousels.len()
                || f.station_bounds
                    .iter()
                    .flatten()
                    .any(|&[min, max]| !positive(min) || !positive(max) || min > max)
        })
    {
        return Err("invalid baggage windows, capacities or penalty table".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Load {
    stations: i64,
    parking: i64,
    bags: i64,
    storage: i64,
}

fn profile<'a>(
    p: &'a Problem,
    f: &'a Flight,
    a: Assignment,
) -> Option<impl Iterator<Item = Load> + 'a> {
    let bounds = f.station_bounds.get(a.carousel).copied().flatten()?;
    if a.stations < bounds[0]
        || a.stations > bounds[1]
        || a.start < f.earliest
        || a.start > f.latest
        || a.depletion < a.start
        || a.depletion >= f.end.saturating_sub(p.depletion_offset)
    {
        return None;
    }
    let mut belt = 0;
    let mut stored = 0;
    Some((f.earliest..f.end).map(move |t| {
        let arrivals = f.arrivals.get(t - f.earliest).copied().unwrap_or(0);
        if t < a.start {
            stored += arrivals;
            Load {
                storage: stored,
                ..Load::default()
            }
        } else {
            let release = if t >= a.depletion {
                stored.min(p.depletion_rate)
            } else {
                0
            };
            stored -= release;
            belt = (belt + arrivals + release - a.stations * p.working_rate).max(0);
            Load {
                stations: a.stations,
                parking: f.containers,
                bags: belt,
                storage: stored,
            }
        }
    }))
}

struct Usage {
    carousel: Vec<Vec<Load>>,
    storage: Vec<i64>,
}

impl Usage {
    fn new(p: &Problem) -> Self {
        Self {
            carousel: vec![vec![Load::default(); p.periods]; p.carousels.len()],
            storage: vec![0; p.periods],
        }
    }

    fn update(&mut self, p: &Problem, f: &Flight, a: Assignment, sign: i64) -> Option<Load> {
        let mut final_load = Load::default();
        for (t, row) in (f.earliest..f.end).zip(profile(p, f, a)?) {
            let load = &mut self.carousel[a.carousel][t];
            load.stations += sign * row.stations;
            load.parking += sign * row.parking;
            load.bags += sign * row.bags;
            self.storage[t] += sign * row.storage;
            final_load = row;
        }
        Some(final_load)
    }

    fn indicators(&self, p: &Problem) -> Option<(f64, Vec<Indicator>)> {
        let mut cost = 0.0;
        let mut indicators = Vec::new();
        for (carousel, rows) in self.carousel.iter().enumerate() {
            for (peak, &[start, end]) in p.peaks.iter().enumerate() {
                let maximum = rows[start..=end].iter().map(|r| r.bags).max().unwrap_or(0);
                let excess = maximum as f64 / p.carousels[carousel].belt as f64 - p.target;
                if excess > EPS {
                    let threshold = p
                        .thresholds
                        .iter()
                        .enumerate()
                        .filter(|&(_, &slack)| excess <= slack + EPS)
                        .min_by(|(a, _), (b, _)| p.penalties[*a].total_cmp(&p.penalties[*b]))?
                        .0;
                    cost += p.penalties[threshold];
                    indicators.push(Indicator {
                        carousel,
                        peak,
                        threshold,
                    });
                }
            }
        }
        Some((cost, indicators))
    }
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if p.flights.len() != s.assignments.len() {
        return Err("one assignment is required per flight".into());
    }
    let mut usage = Usage::new(p);
    for (f, &a) in p.flights.iter().zip(&s.assignments) {
        let final_load = usage
            .update(p, f, a, 1)
            .ok_or("invalid carousel, station count or start tuple")?;
        if final_load.bags > 0 || final_load.storage > 0 {
            return Err("baggage remains after the flight handling window".into());
        }
    }
    if usage
        .storage
        .iter()
        .zip(&p.storage_capacity)
        .any(|(x, cap)| x > cap)
        || usage.carousel.iter().zip(&p.carousels).any(|(rows, c)| {
            rows.iter()
                .any(|l| l.stations > c.stations || l.parking > c.parking)
        })
    {
        return Err("storage, station or parking capacity exceeded".into());
    }
    let mut chosen = vec![vec![None; p.peaks.len()]; p.carousels.len()];
    let mut value = 0.0;
    for &Indicator {
        carousel,
        peak,
        threshold,
    } in &s.indicators
    {
        let slot = chosen
            .get_mut(carousel)
            .and_then(|r| r.get_mut(peak))
            .ok_or("unknown carousel or peak")?;
        if slot.is_some() || threshold >= p.thresholds.len() {
            return Err("invalid or repeated threshold indicator".into());
        }
        *slot = Some(threshold);
        value += p.penalties[threshold];
    }
    for (c, rows) in usage.carousel.iter().enumerate() {
        for (m, &[start, end]) in p.peaks.iter().enumerate() {
            let slack = chosen[c][m].map_or(0.0, |k| p.thresholds[k]);
            if rows[start..=end]
                .iter()
                .any(|l| l.bags as f64 / p.carousels[c].belt as f64 > p.target + slack + EPS)
            {
                return Err("reported threshold does not cover peak utilization".into());
            }
        }
    }
    if !value.is_finite() {
        return Err("penalty sum is not representable".into());
    }
    Ok(value)
}

fn advance(random: &mut u64) -> u64 {
    *random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
    *random >> 32
}

fn choose(
    p: &Problem,
    f: &Flight,
    usage: &Usage,
    peak: &[bool],
    round: usize,
    random: &mut u64,
    budget: &Budget,
) -> Option<Assignment> {
    let mut best = None;
    let mut best_score = f64::INFINITY;
    let last = f.end - p.depletion_offset - 1;
    let total = f.end - f.earliest;
    let belt_weight = [20.0, 5.0, 45.0, 12.0][round % 4];
    let station_weight = [1.5, 5.0, 1.0, 2.0][round % 4];
    for (k, c) in p.carousels.iter().enumerate() {
        let Some([min, max]) = f.station_bounds[k] else {
            continue;
        };
        if f.containers > c.parking || min > c.stations {
            continue;
        }
        let stations = max.min(c.stations);
        let upper = f.latest.min(last);
        let jitter = if round == 0 {
            0.0
        } else {
            (advance(random) % 128) as f64 * 0.001
        };
        let mut free_stations = stations;
        let mut free_parking = c.parking;
        let mut suffix_start = f.end;
        for start in (f.earliest..=upper).rev() {
            if budget.stopped() {
                return None;
            }
            for row in &usage.carousel[k][start..suffix_start] {
                free_stations = free_stations.min(c.stations - row.stations);
                free_parking = free_parking.min(c.parking - row.parking);
            }
            suffix_start = start;
            if free_stations < min || free_parking < f.containers {
                break;
            }
            let alternative = if round == 0 {
                start
            } else {
                start + (advance(random) as usize % (last - start + 1))
            };
            for (index, depletion) in [start, alternative].into_iter().enumerate() {
                if index == 1 && depletion == start {
                    continue;
                }
                for w in min..=free_stations {
                    if w % 32 == 0 && budget.stopped() {
                        return None;
                    }
                    let a = Assignment {
                        carousel: k,
                        stations: w,
                        start,
                        depletion,
                    };
                    let mut score = jitter;
                    let mut overshoot: f64 = 0.0;
                    let mut feasible = true;
                    for (t, current) in (f.earliest..f.end).zip(profile(p, f, a).unwrap()) {
                        let prior = usage.carousel[k][t];
                        let op = prior.parking + current.parking;
                        let ws = prior.stations + current.stations;
                        let storage = usage.storage[t] + current.storage;
                        let utilization = (prior.bags + current.bags) as f64 / c.belt as f64;
                        let old = prior.bags as f64 / c.belt as f64;
                        if op > c.parking
                            || ws > c.stations
                            || storage > p.storage_capacity[t]
                            || (peak[t]
                                && utilization
                                    > p.target + p.thresholds.last().copied().unwrap_or(0.0) + EPS)
                        {
                            feasible = false;
                            break;
                        }
                        let exceed = (utilization - p.target).max(0.0);
                        if peak[t] {
                            let old_excess = (old - p.target).max(0.0);
                            overshoot = overshoot.max(exceed - old_excess);
                            score += belt_weight * (exceed * exceed - old_excess * old_excess);
                        }
                        score +=
                            station_weight * current.stations as f64 * (ws + prior.stations) as f64
                                / (c.stations as f64).powi(2);
                        score += current.parking as f64 * (op + prior.parking) as f64
                            / (c.parking as f64).powi(2);
                        score += 0.3 * (utilization - old);
                        score += 0.005 * current.storage as f64;
                        if score >= best_score * total as f64 {
                            feasible = false;
                            break;
                        }
                        if t + 1 == f.end && (current.bags > 0 || current.storage > 0) {
                            feasible = false;
                        }
                    }
                    let value = score / total as f64 + 4.0 * overshoot;
                    if feasible && value < best_score {
                        best_score = value;
                        best = Some(a);
                    }
                }
                if free_stations < stations
                    && free_stations.div_euclid(32) < stations.div_euclid(32)
                    && budget.stopped()
                {
                    return None;
                }
            }
        }
    }
    best
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = initial.cloned();
    let mut value = initial
        .map(|s| check(p, s))
        .transpose()?
        .unwrap_or(f64::INFINITY);
    let peak: Vec<_> = (0..p.periods)
        .map(|t| p.peaks.iter().any(|x| (x[0]..=x[1]).contains(&t)))
        .collect();
    let eligibility: Vec<_> = p
        .flights
        .iter()
        .map(|f| {
            f.station_bounds
                .iter()
                .zip(&p.carousels)
                .filter(|&(v, c)| {
                    v.is_some_and(|x| x[0] <= c.stations && f.containers <= c.parking)
                })
                .count()
        })
        .collect();
    let mut random = budget.seed().wrapping_add(1);
    let empty = Assignment {
        carousel: 0,
        stations: 0,
        start: 0,
        depletion: 0,
    };
    for round in 0..40 {
        if !budget.tick() || value == 0.0 {
            break;
        }
        let mut usage = Usage::new(p);
        let mut assignments = vec![empty; p.flights.len()];
        let repair = best.is_some() && round % 3 != 0;
        let mut ids: Vec<_>;
        if repair {
            let solution = best.as_ref().unwrap();
            assignments.clone_from(&solution.assignments);
            let mut remove = vec![false; p.flights.len()];
            if let Some(indicator) = solution
                .indicators
                .iter()
                .max_by(|a, b| p.penalties[a.threshold].total_cmp(&p.penalties[b.threshold]))
            {
                let [start, end] = p.peaks[indicator.peak];
                for (i, f) in p.flights.iter().enumerate() {
                    let a = assignments[i];
                    if a.start <= end && f.end > start {
                        remove[i] = a.carousel == indicator.carousel
                            || advance(&mut random).is_multiple_of(4);
                    }
                }
            }
            ids = (0..p.flights.len()).filter(|&i| remove[i]).collect();
            for (i, &a) in assignments.iter().enumerate().filter(|(i, _)| !remove[*i]) {
                usage
                    .update(p, &p.flights[i], a, 1)
                    .ok_or("invalid incumbent assignment")?;
            }
        } else {
            ids = (0..p.flights.len()).collect();
        }
        let noise: Vec<_> = p
            .flights
            .iter()
            .map(|_| (advance(&mut random) % 31) as usize)
            .collect();
        ids.sort_by_key(|&i| {
            let f = &p.flights[i];
            let time = match round % 4 {
                0 => f.latest,
                1 => f.earliest,
                2 => usize::MAX - f.end,
                _ => noise[i],
            };
            (eligibility[i], time, noise[i])
        });
        budget.decision(62, round as u64, ids.len() as u64);
        let mut complete = true;
        for &i in &ids {
            if budget.stopped() {
                complete = false;
                break;
            }
            let f = &p.flights[i];
            let Some(a) = choose(p, f, &usage, &peak, round, &mut random, budget) else {
                complete = false;
                break;
            };
            usage.update(p, f, a, 1).unwrap();
            assignments[i] = a;
        }
        if complete {
            if let Some((cost, indicators)) = usage.indicators(p) {
                let candidate = Solution {
                    assignments,
                    indicators,
                };
                if cost < value && check(p, &candidate).is_ok() {
                    value = cost;
                    budget.record(cost);
                    best = Some(candidate);
                    if budget.construct_only() {
                        break;
                    }
                }
            }
        }
    }
    #[cfg(feature = "baggage-search")]
    search::improve(p, &mut best, value, budget);
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_threshold_witness_is_required() {
        let p = Problem {
            periods: 3,
            carousels: vec![Carousel {
                stations: 1,
                parking: 1,
                belt: 5,
            }],
            flights: vec![Flight {
                earliest: 0,
                latest: 0,
                end: 3,
                containers: 1,
                arrivals: vec![3, 0, 0],
                station_bounds: vec![Some([1, 1])],
            }],
            storage_capacity: vec![2; 3],
            depletion_rate: 2,
            depletion_offset: 0,
            working_rate: 2,
            peaks: vec![[0, 0]],
            target: 0.1,
            thresholds: vec![0.1, 0.2],
            penalties: vec![1.0, 4.0],
        };
        let mut s = solve(&p, None, &mut Budget::new(1.0, 50, 0))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 1.0);
        assert_eq!(s.indicators[0].threshold, 0);
        s.indicators.clear();
        assert!(check(&p, &s).is_err());
    }

    #[cfg(feature = "baggage-search")]
    #[test]
    fn bounded_search_improves_checked_incumbent_and_keeps_it_on_timeout() {
        let p = Problem {
            periods: 3,
            carousels: vec![Carousel {
                stations: 2,
                parking: 1,
                belt: 10,
            }],
            flights: vec![Flight {
                earliest: 0,
                latest: 0,
                end: 3,
                containers: 1,
                arrivals: vec![8],
                station_bounds: vec![Some([1, 2])],
            }],
            storage_capacity: vec![0; 3],
            depletion_rate: 1,
            depletion_offset: 0,
            working_rate: 3,
            peaks: vec![[0, 2]],
            target: 0.1,
            thresholds: vec![0.1, 0.4, 0.5],
            penalties: vec![5.0, 7.0, 2.0],
        };
        let incumbent = Solution {
            assignments: vec![Assignment {
                carousel: 0,
                stations: 1,
                start: 0,
                depletion: 0,
            }],
            indicators: vec![Indicator {
                carousel: 0,
                peak: 0,
                threshold: 1,
            }],
        };
        let cost = check(&p, &incumbent).unwrap();
        assert_eq!(cost, 7.0);
        let mut best = Some(incumbent);
        search::improve(&p, &mut best, cost, &mut Budget::new(0.0, 100, 41));
        assert_eq!(check(&p, best.as_ref().unwrap()).unwrap(), cost);
        search::improve(
            &p,
            &mut best,
            cost,
            &mut Budget::new(1.0, 100, 41).construction(),
        );
        assert_eq!(check(&p, best.as_ref().unwrap()).unwrap(), cost);
        let mut wide = p.clone();
        wide.thresholds.extend((1..=129).map(f64::from));
        wide.penalties.extend([1.0; 129]);
        let mut budget = Budget::new(1.0, 100, 41);
        search::improve(&wide, &mut best, cost, &mut budget);
        assert_eq!(budget.moves(), 0);
        assert_eq!(check(&wide, best.as_ref().unwrap()).unwrap(), cost);
        search::improve(&p, &mut best, cost, &mut Budget::new(1.0, 100, 41));
        let improved = best.unwrap();
        assert_eq!(improved.indicators[0].threshold, 2);
        assert_eq!(check(&p, &improved).unwrap(), 2.0);
    }

    #[cfg(feature = "baggage-search")]
    #[test]
    fn search_can_swap_flights_between_full_carousels() {
        let p = Problem {
            periods: 3,
            carousels: [5, 10]
                .into_iter()
                .map(|belt| Carousel {
                    stations: 1,
                    parking: 1,
                    belt,
                })
                .collect(),
            flights: [7, 5]
                .into_iter()
                .map(|bags| Flight {
                    earliest: 0,
                    latest: 0,
                    end: 3,
                    containers: 1,
                    arrivals: vec![bags],
                    station_bounds: vec![Some([1, 1]); 2],
                })
                .collect(),
            storage_capacity: vec![0; 3],
            depletion_rate: 1,
            depletion_offset: 0,
            working_rate: 3,
            peaks: vec![[0, 2]],
            target: 0.4,
            thresholds: vec![0.4],
            penalties: vec![2.0],
        };
        let incumbent = Solution {
            assignments: (0..2)
                .map(|carousel| Assignment {
                    carousel,
                    stations: 1,
                    start: 0,
                    depletion: 0,
                })
                .collect(),
            indicators: vec![Indicator {
                carousel: 0,
                peak: 0,
                threshold: 0,
            }],
        };
        let cost = check(&p, &incumbent).unwrap();
        let mut best = Some(incumbent);
        search::improve(&p, &mut best, cost, &mut Budget::new(1.0, 100, 41));
        let improved = best.unwrap();
        assert_eq!(improved.assignments[0].carousel, 1);
        assert_eq!(improved.assignments[1].carousel, 0);
        assert_eq!(check(&p, &improved).unwrap(), 0.0);
    }

    #[test]
    fn zero_penalty_and_storage_witness() {
        let mut p = Problem {
            periods: 4,
            carousels: vec![Carousel {
                stations: 1,
                parking: 1,
                belt: 5,
            }],
            flights: vec![Flight {
                earliest: 0,
                latest: 1,
                end: 4,
                containers: 1,
                arrivals: vec![1, 2],
                station_bounds: vec![Some([1, 1])],
            }],
            storage_capacity: vec![2; 4],
            depletion_rate: 2,
            depletion_offset: 0,
            working_rate: 2,
            peaks: vec![[0, 3]],
            target: 0.2,
            thresholds: vec![0.2],
            penalties: vec![1.0],
        };
        let s = solve(&p, None, &mut Budget::new(1.0, 50, 0))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 0.0);
        let delayed = Solution {
            assignments: vec![Assignment {
                carousel: 0,
                stations: 1,
                start: 1,
                depletion: 2,
            }],
            indicators: vec![],
        };
        p.storage_capacity[0] = 0;
        assert!(check(&p, &delayed).is_err());
    }
}
