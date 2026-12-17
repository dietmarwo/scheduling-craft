//! Monthly crew rosters with fixed activities and optional uncovered demand.
use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "crew-roster-search")]
mod search;

const DAY: u32 = 24 * 60;
const WEEK: u32 = 7 * DAY;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pairing {
    pub departure: u32,
    pub arrival: u32,
    pub flight_minutes: u32,
    pub uncovered_minutes: u32,
    pub aircraft: usize,
    pub required_visa: Option<usize>,
    #[serde(default)]
    pub cross_base: bool,
    pub demand: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Work,
    Leave,
    Reserve,
    Flight,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    pub start: u32,
    pub end: u32,
    pub kind: ActivityKind,
    #[serde(default)]
    pub flight_minutes: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrewMember {
    pub qualifications: Vec<usize>,
    #[serde(default)]
    pub visas: Vec<usize>,
    #[serde(default)]
    pub fixed_activities: Vec<Activity>,
    pub prior_flight_minutes: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub weekly_rest_minutes: u32,
    pub monthly_extra_rest_minutes: u32,
    pub weekly_latest_start: u32,
    pub maximum_break_gap_minutes: u32,
    pub reserve_extra_gap_minutes: u32,
    pub monthly_flight_limit: u32,
    pub rolling_flight_limit: u32,
    pub rolling_days: u32,
    pub max_early_departure_days: u32,
    pub early_departure_before: u32,
    pub max_cross_base: u32,
    pub reserve_departure_from: u32,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            weekly_rest_minutes: 48 * 60,
            monthly_extra_rest_minutes: 48 * 60,
            weekly_latest_start: 6 * DAY + 6 * 60,
            maximum_break_gap_minutes: 8 * DAY,
            reserve_extra_gap_minutes: DAY,
            monthly_flight_limit: 77 * 60,
            rolling_flight_limit: 85 * 60,
            rolling_days: 15,
            max_early_departure_days: 2,
            early_departure_before: 8 * 60,
            max_cross_base: 1,
            reserve_departure_from: 12 * 60,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub horizon_days: u32,
    #[serde(default)]
    pub rest_tail_minutes: u32,
    #[serde(default)]
    pub rules: Rules,
    pub pairings: Vec<Pairing>,
    pub crew: Vec<CrewMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub rosters: Vec<Vec<usize>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let Some(horizon) = p.horizon_days.checked_mul(DAY) else {
        return Err("crew horizon too large".into());
    };
    if horizon == 0
        || horizon.checked_add(p.rest_tail_minutes).is_none()
        || p.crew.is_empty()
        || p.rules.weekly_latest_start >= WEEK
        || p.rules.early_departure_before > DAY
        || p.rules.reserve_departure_from > DAY
        || p.rules.rolling_days.checked_mul(DAY).is_none()
        || p.rules
            .weekly_rest_minutes
            .checked_add(p.rules.monthly_extra_rest_minutes)
            .is_none()
    {
        return Err("invalid crew horizon, roster rules or empty crew".into());
    }
    for (j, pair) in p.pairings.iter().enumerate() {
        if pair.departure >= pair.arrival || pair.arrival > horizon {
            return Err(format!("invalid timing or flight duration for pairing {j}"));
        }
    }
    for (i, crew) in p.crew.iter().enumerate() {
        let mut fixed: Vec<_> = crew.fixed_activities.iter().collect();
        fixed.sort_by_key(|a| a.start);
        if fixed.iter().any(|a| {
            a.start >= a.end
                || a.start >= horizon + p.rest_tail_minutes
                || (a.flight_minutes > 0
                    && (a.kind != ActivityKind::Flight
                        || a.flight_minutes > a.end.saturating_sub(a.start)))
        }) || fixed.windows(2).any(|a| a[0].end > a[1].start)
        {
            return Err(format!(
                "invalid or overlapping fixed activity for member {i}"
            ));
        }
    }
    Ok(())
}

fn eligible(c: &CrewMember, pair: &Pairing) -> bool {
    c.qualifications.contains(&pair.aircraft)
        && pair
            .required_visa
            .is_none_or(|visa| c.visas.contains(&visa))
        && !c
            .fixed_activities
            .iter()
            .any(|a| a.start < pair.arrival && pair.departure < a.end)
}

#[derive(Clone, Copy)]
struct Busy {
    start: u32,
    end: u32,
    kind: ActivityKind,
    pairing: bool,
}

fn weekly_rests(p: &Problem, gaps: &[(u32, u32)], monthly_extra: u32) -> bool {
    let rules = &p.rules;
    if rules.weekly_rest_minutes == 0 && monthly_extra == 0 {
        return true;
    }
    let horizon = p.horizon_days * DAY;
    let weekly_start = (0..horizon).step_by(WEEK as usize).take_while(|&start| {
        u64::from(start) + u64::from(rules.weekly_latest_start) < u64::from(horizon)
    });
    let mut ends = [Some(0u32), None];
    let mut has_week = false;
    for week in weekly_start {
        has_week = true;
        let cutoff = week + rules.weekly_latest_start;
        let mut next = [None::<u32>; 2];
        for (used, previous_end) in ends.into_iter().enumerate() {
            let Some(previous_end) = previous_end else {
                continue;
            };
            for monthly in 0..=1 - used {
                let duration = rules.weekly_rest_minutes + monthly_extra * monthly as u32;
                // The earliest end can always substitute for a later end at the next week.
                for &(gap_start, gap_end) in gaps {
                    let start = gap_start.max(week).max(previous_end);
                    if start > cutoff {
                        break;
                    }
                    if let Some(end) = start.checked_add(duration).filter(|&end| end <= gap_end) {
                        let cell = &mut next[used + monthly];
                        if cell.is_none_or(|old| end < old) {
                            *cell = Some(end);
                        }
                        break;
                    }
                }
            }
        }
        ends = next;
        if ends.iter().all(Option::is_none) {
            return false;
        }
    }
    !has_week || ends[1].is_some()
}

fn rest_rules(p: &Problem, c: &CrewMember, busy: &[Busy]) -> bool {
    let r = &p.rules;
    let horizon = p.horizon_days * DAY;
    let rest_end = horizon + p.rest_tail_minutes;
    let mut idle = Vec::with_capacity(busy.len() + 1);
    let mut previous_end = 0;
    let mut reserve_end = None;
    let mut spread_start = None;
    let mut spread_has_reserve = false;
    let spread_ok = |since: Option<u32>, until: u32, reserve: bool| {
        since.is_none_or(|start| {
            until.saturating_sub(start)
                <= r.maximum_break_gap_minutes.saturating_add(if reserve {
                    r.reserve_extra_gap_minutes
                } else {
                    0
                })
        })
    };
    for block in busy {
        if block.start > previous_end {
            idle.push((previous_end, block.start));
            if block.start - previous_end >= r.weekly_rest_minutes {
                if !spread_ok(spread_start, previous_end, spread_has_reserve) {
                    return false;
                }
                spread_start = Some(block.start);
                spread_has_reserve = false;
                reserve_end = None;
            }
        }
        if block.kind == ActivityKind::Leave {
            if !spread_ok(spread_start, block.start, spread_has_reserve) {
                return false;
            }
            spread_start = Some(block.end);
            spread_has_reserve = false;
            reserve_end = None;
        }
        if block.kind == ActivityKind::Reserve {
            reserve_end = Some(block.end);
            spread_has_reserve = true;
        }
        if block.pairing
            && reserve_end.take().is_some()
            && block.start % DAY < r.reserve_departure_from
        {
            return false;
        }
        previous_end = block.end;
    }
    if rest_end > previous_end {
        idle.push((previous_end, rest_end));
        if rest_end - previous_end >= r.weekly_rest_minutes
            && !spread_ok(spread_start, previous_end, spread_has_reserve)
        {
            return false;
        }
    }
    let inactive: u32 = c
        .fixed_activities
        .iter()
        .filter(|a| a.kind != ActivityKind::Flight)
        .map(|a| a.end.min(horizon).saturating_sub(a.start))
        .sum();
    let monthly_extra = r
        .monthly_extra_rest_minutes
        .saturating_sub((inactive / WEEK) * (12 * 60));
    weekly_rests(p, &idle, monthly_extra)
}

fn legal(p: &Problem, c: &CrewMember, route: &[usize]) -> bool {
    let rules = &p.rules;
    let mut busy = Vec::with_capacity(route.len() + c.fixed_activities.len());
    busy.extend(c.fixed_activities.iter().map(|a| Busy {
        start: a.start,
        end: a.end,
        kind: a.kind,
        pairing: false,
    }));
    let (mut monthly, mut rolling) = (0u64, u64::from(c.prior_flight_minutes));
    for activity in &c.fixed_activities {
        if activity.start < p.horizon_days * DAY {
            monthly += u64::from(activity.flight_minutes);
        }
        if activity.start < rules.rolling_days * DAY {
            rolling += u64::from(activity.flight_minutes);
        }
    }
    let (mut early_days, mut last_early) = (0, None::<u32>);
    let mut crosses = 0;
    let mut end = 0;
    for &j in route {
        let Some(pair) = p.pairings.get(j) else {
            return false;
        };
        if pair.departure < end || !eligible(c, pair) {
            return false;
        }
        end = pair.arrival;
        monthly += u64::from(pair.flight_minutes);
        if pair.departure < rules.rolling_days * DAY {
            rolling += u64::from(pair.flight_minutes);
        }
        crosses += u32::from(pair.cross_base);
        if pair.departure % DAY < rules.early_departure_before {
            let day = pair.departure / DAY;
            if last_early != Some(day) {
                early_days = if last_early.is_some_and(|old| old + 1 == day) {
                    early_days + 1
                } else {
                    1
                };
                last_early = Some(day);
            }
            if early_days > rules.max_early_departure_days {
                return false;
            }
        }
        busy.push(Busy {
            start: pair.departure,
            end: pair.arrival,
            kind: ActivityKind::Flight,
            pairing: true,
        });
    }
    if monthly > u64::from(rules.monthly_flight_limit)
        || rolling > u64::from(rules.rolling_flight_limit)
        || crosses > rules.max_cross_base
    {
        return false;
    }
    busy.sort_by_key(|a| a.start);
    rest_rules(p, c, &busy)
}

fn objective(p: &Problem, counts: &[usize]) -> f64 {
    p.pairings
        .iter()
        .zip(counts)
        .map(|(pair, count)| (pair.demand - count) as f64 * f64::from(pair.uncovered_minutes))
        .sum()
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    if s.rosters.len() != p.crew.len() {
        return Err("expected one roster per crew member".into());
    }
    let mut counts = vec![0; p.pairings.len()];
    for (i, (crew, route)) in p.crew.iter().zip(&s.rosters).enumerate() {
        if !legal(p, crew, route) {
            return Err(format!("illegal personal roster {i}"));
        }
        for &pair in route {
            counts[pair] += 1;
            if counts[pair] > p.pairings[pair].demand {
                return Err(format!("pairing {pair} is overcovered"));
            }
        }
    }
    Ok(objective(p, &counts))
}

fn insert(p: &Problem, route: &[usize], pair: usize) -> Vec<usize> {
    let mut next = route.to_vec();
    let position =
        next.partition_point(|&old| p.pairings[old].departure < p.pairings[pair].departure);
    next.insert(position, pair);
    next
}

// Move an existing assignment to another qualified member so the target can
// be covered without sacrificing any of the pairings already covered.
fn exchange(
    p: &Problem,
    solution: &mut Solution,
    target: usize,
    candidates: &[Vec<usize>],
    budget: &mut Budget,
) -> bool {
    for &i in &candidates[target] {
        let current = &solution.rosters[i];
        if current.contains(&target) {
            continue;
        }
        for &old in current {
            if !budget.tick() {
                return false;
            }
            let remainder: Vec<_> = current.iter().copied().filter(|&k| k != old).collect();
            let next = insert(p, &remainder, target);
            if !legal(p, &p.crew[i], &next) {
                continue;
            }
            for &peer in &candidates[old] {
                if !budget.tick() {
                    return false;
                }
                if peer == i || solution.rosters[peer].contains(&old) {
                    continue;
                }
                let peer_next = insert(p, &solution.rosters[peer], old);
                if legal(p, &p.crew[peer], &peer_next) {
                    solution.rosters[i] = next;
                    solution.rosters[peer] = peer_next;
                    return true;
                }
            }
        }
    }
    false
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let mut answer = initial.cloned().unwrap_or_else(|| Solution {
        rosters: vec![Vec::new(); p.crew.len()],
    });
    if initial.is_none() && p.crew.iter().any(|c| !legal(p, c, &[])) {
        #[cfg(feature = "crew-roster-search")]
        return search::improve(p, None, budget);
        #[cfg(not(feature = "crew-roster-search"))]
        return Ok(None);
    }
    let mut counts = vec![0; p.pairings.len()];
    for route in &answer.rosters {
        for &pair in route {
            counts[pair] += 1;
        }
    }
    budget.record(objective(p, &counts));
    let candidates: Vec<Vec<usize>> = p
        .pairings
        .iter()
        .map(|pair| {
            p.crew
                .iter()
                .enumerate()
                .filter_map(|(i, c)| eligible(c, pair).then_some(i))
                .collect()
        })
        .collect();
    let mut order: Vec<_> = (0..p.pairings.len()).collect();
    order.sort_by_key(|&i| {
        (
            std::cmp::Reverse(p.pairings[i].uncovered_minutes),
            candidates[i].len(),
            i,
        )
    });
    let mut repair = false;
    while !budget.stopped() {
        let mut changed = false;
        for &j in &order {
            let pair = &p.pairings[j];
            while counts[j] < pair.demand && pair.uncovered_minutes > 0 {
                let mut best = None;
                let mut key = (0u64, usize::MAX);
                for &i in &candidates[j] {
                    if !budget.tick() {
                        break;
                    }
                    let roster = &answer.rosters[i];
                    if roster.contains(&j) {
                        continue;
                    }
                    let mut next = insert(p, roster, j);
                    let mut available = u64::from(pair.uncovered_minutes);
                    if !legal(p, &p.crew[i], &next) {
                        if !repair {
                            continue;
                        }
                        let mut choices: Vec<_> = roster
                            .iter()
                            .copied()
                            .filter(|&old| {
                                p.pairings[old].uncovered_minutes < pair.uncovered_minutes
                            })
                            .collect();
                        choices.sort_by_key(|&old| p.pairings[old].uncovered_minutes);
                        let mut replaced = None;
                        for old in choices {
                            if !budget.tick() {
                                break;
                            }
                            let trial: Vec<_> =
                                next.iter().copied().filter(|&k| k != old).collect();
                            if legal(p, &p.crew[i], &trial) {
                                replaced = Some((old, trial));
                                break;
                            }
                        }
                        let Some((old, trial)) = replaced else {
                            continue;
                        };
                        available -= u64::from(p.pairings[old].uncovered_minutes);
                        next = trial;
                    }
                    if available > key.0 || (available == key.0 && roster.len() < key.1) {
                        key = (available, roster.len());
                        best = Some((i, next));
                    }
                }
                let Some((i, next)) = best else {
                    break;
                };
                for &old in &answer.rosters[i] {
                    counts[old] -= 1;
                }
                for &assigned in &next {
                    counts[assigned] += 1;
                }
                answer.rosters[i] = next;
                changed = true;
                budget.record(objective(p, &counts));
            }
        }
        if budget.construct_only() {
            break;
        }
        if repair && !changed {
            for &j in &order {
                while counts[j] < p.pairings[j].demand && p.pairings[j].uncovered_minutes > 0 {
                    if !exchange(p, &mut answer, j, &candidates, budget) {
                        break;
                    }
                    counts[j] += 1;
                    changed = true;
                    budget.record(objective(p, &counts));
                }
                if budget.stopped() {
                    break;
                }
            }
            if !changed {
                break;
            }
        }
        repair = true;
    }
    #[cfg(feature = "crew-roster-search")]
    return search::improve(p, Some(answer), budget);
    #[cfg(not(feature = "crew-roster-search"))]
    Ok(Some(answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem() -> Problem {
        Problem {
            horizon_days: 7,
            rest_tail_minutes: 0,
            rules: Rules {
                monthly_extra_rest_minutes: 0,
                ..Rules::default()
            },
            pairings: vec![Pairing {
                departure: DAY + 9 * 60,
                arrival: DAY + 11 * 60,
                flight_minutes: 120,
                uncovered_minutes: 120,
                aircraft: 0,
                required_visa: Some(0),
                cross_base: false,
                demand: 1,
            }],
            crew: vec![
                CrewMember {
                    qualifications: vec![0],
                    visas: vec![0],
                    fixed_activities: vec![],
                    prior_flight_minutes: 0
                };
                2
            ],
        }
    }

    #[test]
    fn checks_coverage_carry_in_and_fixed_activities() {
        let mut p = problem();
        assert!(validate(&p).is_ok());
        let solution = Solution {
            rosters: vec![vec![0], vec![]],
        };
        assert_eq!(check(&p, &solution), Ok(0.0));
        assert!(check(
            &p,
            &Solution {
                rosters: vec![vec![0], vec![0]]
            }
        )
        .is_err());
        p.crew[0].prior_flight_minutes = p.rules.rolling_flight_limit - 119;
        assert!(check(&p, &solution).is_err());
        p.crew[0].prior_flight_minutes -= 1;
        assert!(check(&p, &solution).is_ok());
        p.crew[0].fixed_activities.push(Activity {
            start: DAY,
            end: DAY * 2,
            kind: ActivityKind::Work,
            flight_minutes: 0,
        });
        assert!(check(&p, &solution).is_err());
        p.crew[0].fixed_activities.clear();
        p.crew[0].visas.clear();
        assert!(check(&p, &solution).is_err());
        let mut budget = Budget::new(1.0, 200, 42);
        let repaired = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(repaired.rosters, vec![vec![], vec![0]]);
    }

    #[cfg(feature = "crew-roster-search")]
    #[test]
    fn searches_beyond_one_exchange_and_retains_checked_incumbents() {
        let mut p = problem();
        let pairing = p.pairings[0].clone();
        p.pairings = [300, 250, 200]
            .into_iter()
            .enumerate()
            .map(|(aircraft, uncovered_minutes)| Pairing {
                uncovered_minutes,
                aircraft,
                required_visa: None,
                ..pairing.clone()
            })
            .collect();
        let crew = p.crew[0].clone();
        p.crew = [vec![0, 2], vec![0, 1], vec![1]]
            .into_iter()
            .map(|qualifications| CrewMember {
                qualifications,
                ..crew.clone()
            })
            .collect();

        let mut construction = Budget::new(1.0, 1000, 41).construction();
        let warm = solve(&p, None, &mut construction).unwrap().unwrap();
        assert_eq!(warm.rosters, vec![vec![0], vec![1], vec![]]);
        assert_eq!(check(&p, &warm), Ok(200.0));

        let mut first_budget = Budget::new(1.0, 1000, 41);
        let mut second_budget = Budget::new(1.0, 1000, 41);
        let first = solve(&p, Some(&warm), &mut first_budget).unwrap().unwrap();
        let second = solve(&p, Some(&warm), &mut second_budget).unwrap().unwrap();
        assert_eq!(check(&p, &first), Ok(0.0));
        assert_eq!(first.rosters, vec![vec![2], vec![0], vec![1]]);
        assert_eq!(first.rosters, second.rosters);
        assert_eq!(first_budget.moves(), second_budget.moves());
        assert_eq!(first_budget.trace_hash(), second_budget.trace_hash());

        let cancellation = crate::Cancellation::default();
        cancellation.cancel();
        let mut cancelled = Budget::new(1.0, 1000, 41).with_cancellation(cancellation);
        let mut capped = Budget::new(1.0, 1, 41);
        let mut expired = Budget::new(0.0, 1000, 41);
        for budget in [&mut cancelled, &mut capped, &mut expired] {
            let incumbent = solve(&p, Some(&warm), budget).unwrap().unwrap();
            assert_eq!(incumbent.rosters, warm.rosters);
        }
        assert_eq!(cancelled.stop_reason(), "cancelled");
        assert_eq!(capped.moves(), 1);
        assert_eq!(expired.moves(), 0);

        // This roster exceeds the global master’s pairing mask, but the same
        // coverage bottleneck remains repairable in the restricted master.
        p.pairings.extend((0..64).map(|_| Pairing {
            aircraft: 99,
            uncovered_minutes: 1,
            ..pairing.clone()
        }));
        let mut large_budget = Budget::new(1.0, 1000, 41);
        let repaired = solve(&p, Some(&warm), &mut large_budget).unwrap().unwrap();
        assert_eq!(repaired.rosters, first.rosters);
        assert_eq!(check(&p, &repaired), Ok(64.0));
    }

    #[cfg(feature = "crew-roster-search")]
    #[test]
    fn keeps_zero_penalty_pairings_that_enable_other_assignments() {
        let mut p = problem();
        let reserve = DAY + 9 * 60;
        p.crew.truncate(1);
        p.crew[0].fixed_activities.push(Activity {
            start: reserve,
            end: reserve + 60,
            kind: ActivityKind::Reserve,
            flight_minutes: 0,
        });
        p.pairings[0].departure = 2 * DAY + 7 * 60;
        p.pairings[0].arrival = 2 * DAY + 9 * 60;
        p.pairings[0].demand = 2;
        p.pairings.push(Pairing {
            departure: DAY + 13 * 60,
            arrival: DAY + 15 * 60,
            uncovered_minutes: 0,
            demand: 1,
            ..p.pairings[0].clone()
        });
        assert!(!legal(&p, &p.crew[0], &[0]));
        assert!(legal(&p, &p.crew[0], &[1, 0]));
        let mut budget = Budget::new(1.0, 1000, 41);
        let answer = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(answer.rosters, vec![vec![1, 0]]);
        assert_eq!(check(&p, &answer), Ok(120.0));
    }

    #[test]
    fn weekly_monthly_and_latest_start_boundaries() {
        let mut p = problem();
        p.horizon_days = 14;
        p.rules.monthly_extra_rest_minutes = 2 * DAY;
        let cutoff = p.rules.weekly_latest_start;
        for offset in 0..100 {
            let start = cutoff - offset;
            let gaps = [(start, start + 2 * DAY), (WEEK + 2 * DAY, 2 * WEEK)];
            assert!(weekly_rests(&p, &gaps, 2 * DAY));
            assert!(!weekly_rests(
                &p,
                &[(start + offset + 1, start + offset + 1 + 2 * DAY), gaps[1]],
                2 * DAY
            ));
        }
        assert!(!weekly_rests(
            &p,
            &[(0, 2 * DAY), (WEEK, WEEK + 2 * DAY)],
            2 * DAY
        ));
    }
}
