use crate::Budget;
use serde::{Deserialize, Serialize};

/// A closed interval of counts. Values outside it incur a unit penalty.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub minimum: usize,
    pub maximum: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    pub consecutive: Bounds,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nurse {
    pub skills: Vec<usize>,
    pub total_work: Bounds,
    pub consecutive_work: Bounds,
    pub consecutive_rest: Bounds,
    pub max_worked_weekends: usize,
    #[serde(default)]
    pub preferred_off: Vec<[usize; 2]>,
    /// Most recent shift last. Null denotes a day off.
    #[serde(default)]
    pub history: Vec<Option<usize>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Demand {
    pub minimum: usize,
    pub optimal: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weights {
    pub coverage: u32,
    pub consecutive_work: u32,
    pub consecutive_shift: u32,
    pub consecutive_rest: u32,
    pub preference: u32,
    pub incomplete_weekend: u32,
    pub total_work: u32,
    pub worked_weekends: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub skill_count: usize,
    pub shifts: Vec<Shift>,
    pub nurses: Vec<Nurse>,
    /// Indexed by day, shift, then skill.
    pub demand: Vec<Vec<Vec<Demand>>>,
    #[serde(default)]
    pub forbidden_successions: Vec<[usize; 2]>,
    pub weights: Weights,
    /// Weekday of day zero, Monday = 0.
    #[serde(default)]
    pub first_weekday: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub shift: usize,
    pub skill: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    /// Indexed by nurse and day. Null denotes a day off.
    pub assignments: Vec<Vec<Option<Assignment>>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let days = p.demand.len();
    let shifts = p.shifts.len();
    let nurses = p.nurses.len();
    if !(1..=366).contains(&days)
        || !(1..=32).contains(&shifts)
        || !(1..=64).contains(&p.skill_count)
        || !(1..=2048).contains(&nurses)
        || p.first_weekday > 6
        || days * shifts * p.skill_count > 1_000_000
        || nurses * shifts * p.skill_count > 1_000_000
    {
        return Err("invalid or unsupported roster dimensions".into());
    }
    let bounds_ok = |b: Bounds| b.minimum <= b.maximum && b.maximum <= 1_000_000;
    if p.shifts.iter().any(|s| !bounds_ok(s.consecutive))
        || p.forbidden_successions
            .iter()
            .any(|&[a, b]| a >= shifts || b >= shifts)
    {
        return Err("invalid shift bounds or forbidden succession".into());
    }
    for (i, nurse) in p.nurses.iter().enumerate() {
        if nurse.skills.len() > p.skill_count
            || nurse.skills.iter().any(|&skill| skill >= p.skill_count)
            || nurse
                .skills
                .iter()
                .enumerate()
                .any(|(j, skill)| nurse.skills[..j].contains(skill))
            || !bounds_ok(nurse.total_work)
            || !bounds_ok(nurse.consecutive_work)
            || !bounds_ok(nurse.consecutive_rest)
            || nurse.max_worked_weekends > 1_000_000
            || nurse.preferred_off.len() > days * shifts
            || nurse
                .preferred_off
                .iter()
                .any(|&[d, s]| d >= days || s >= shifts)
            || nurse.history.len() > 366
            || nurse.history.iter().flatten().any(|&s| s >= shifts)
        {
            return Err(format!("invalid nurse record at index {i}"));
        }
    }
    for (day, row) in p.demand.iter().enumerate() {
        if row.len() != shifts
            || row.iter().any(|skills| {
                skills.len() != p.skill_count
                    || skills
                        .iter()
                        .any(|d| d.minimum > d.optimal || d.optimal > 1_000_000)
            })
        {
            return Err(format!("invalid demand on day {day}"));
        }
    }
    let weight = &p.weights;
    let mut upper_bound = p
        .demand
        .iter()
        .flatten()
        .flatten()
        .map(|d| d.optimal as i128 * i128::from(weight.coverage))
        .sum::<i128>();
    let max_shift_minimum = p
        .shifts
        .iter()
        .map(|s| s.consecutive.minimum)
        .max()
        .unwrap_or(0);
    for nurse in &p.nurses {
        let sequence_bound = |minimum: usize| {
            // Across all shift states there is at most one new shift start per day.
            days as i128 * (1 + minimum.min(days + nurse.history.len())) as i128
        };
        upper_bound += sequence_bound(nurse.consecutive_work.minimum)
            * i128::from(weight.consecutive_work)
            + sequence_bound(nurse.consecutive_rest.minimum) * i128::from(weight.consecutive_rest)
            + sequence_bound(max_shift_minimum) * i128::from(weight.consecutive_shift)
            + nurse.preferred_off.len() as i128 * i128::from(weight.preference)
            + (days / 7 + 1) as i128
                * (i128::from(weight.incomplete_weekend) + i128::from(weight.worked_weekends))
            + days.max(nurse.total_work.minimum) as i128 * i128::from(weight.total_work);
    }
    if upper_bound > (1_i128 << 53) {
        return Err("roster penalties exceed the exact objective range".into());
    }
    Ok(())
}

struct Model<'a> {
    problem: &'a Problem,
    demand: Vec<Demand>,
    forbidden: Vec<Vec<bool>>,
    weekends: Vec<usize>,
    preferred_off: Vec<Vec<u32>>,
}

impl<'a> Model<'a> {
    fn new(problem: &'a Problem) -> Self {
        let shifts = problem.shifts.len();
        let days = problem.demand.len();
        let mut forbidden = vec![vec![false; shifts]; shifts];
        for &[a, b] in &problem.forbidden_successions {
            forbidden[a][b] = true;
        }
        let weekends = (0..days.saturating_sub(1))
            .filter(|d| (problem.first_weekday + d) % 7 == 5)
            .collect();
        let preferred_off = problem
            .nurses
            .iter()
            .map(|nurse| {
                let mut preferences = vec![0; days * shifts];
                for &[d, s] in &nurse.preferred_off {
                    preferences[d * shifts + s] += 1;
                }
                preferences
            })
            .collect();
        Self {
            problem,
            demand: problem.demand.iter().flatten().flatten().copied().collect(),
            forbidden,
            weekends,
            preferred_off,
        }
    }

    fn cells_per_day(&self) -> usize {
        self.problem.shifts.len() * self.problem.skill_count
    }

    fn cell(&self, d: usize, a: Assignment) -> usize {
        d * self.cells_per_day() + a.shift * self.problem.skill_count + a.skill
    }

    fn allowed_after(&self, previous: Option<usize>, current: Option<usize>) -> bool {
        match (previous, current) {
            (Some(a), Some(b)) => !self.forbidden[a][b],
            _ => true,
        }
    }

    fn row_cost(&self, i: usize, row: &[Option<Assignment>]) -> i64 {
        let p = self.problem;
        let nurse = &p.nurses[i];
        let weight = &p.weights;
        let shifts = row.iter().map(|a| a.map(|a| a.shift));
        let horizon = nurse.history.iter().copied().chain(shifts);
        let history_len = nurse.history.len();
        let mut cost = 0;
        if weight.consecutive_work != 0 {
            cost += i64::from(weight.consecutive_work)
                * sequence_cost(
                    horizon.clone().map(|s| s.is_some()),
                    history_len,
                    nurse.consecutive_work,
                );
        }
        if weight.consecutive_rest != 0 {
            cost += i64::from(weight.consecutive_rest)
                * sequence_cost(
                    horizon.clone().map(|s| s.is_none()),
                    history_len,
                    nurse.consecutive_rest,
                );
        }
        if weight.consecutive_shift != 0 {
            for (s, shift) in p.shifts.iter().enumerate() {
                cost += i64::from(weight.consecutive_shift)
                    * sequence_cost(
                        horizon.clone().map(|x| x == Some(s)),
                        history_len,
                        shift.consecutive,
                    );
            }
        }
        let mut worked = 0;
        for (d, a) in row.iter().enumerate() {
            if let Some(a) = a {
                worked += 1;
                cost += i64::from(weight.preference)
                    * i64::from(self.preferred_off[i][d * p.shifts.len() + a.shift]);
            }
        }
        let mut worked_weekends = 0;
        for &sat in &self.weekends {
            let first = row[sat].is_some();
            let second = row[sat + 1].is_some();
            worked_weekends += usize::from(first || second);
            cost += i64::from(weight.incomplete_weekend) * i64::from(first != second);
        }
        cost += i64::from(weight.total_work) * deviation(worked, nurse.total_work) as i64;
        cost + i64::from(weight.worked_weekends)
            * worked_weekends.saturating_sub(nurse.max_worked_weekends) as i64
    }

    fn shortage(&self, cell: usize, staffed: usize) -> i64 {
        i64::from(self.problem.weights.coverage)
            * self.demand[cell].optimal.saturating_sub(staffed) as i64
    }
}

fn deviation(value: usize, bounds: Bounds) -> usize {
    bounds.minimum.saturating_sub(value) + value.saturating_sub(bounds.maximum)
}

// Count overlong windows and the missing days after every observed start.
// For each start, the shortfall window expires after the minimum length.
fn sequence_cost(
    sequence: impl Iterator<Item = bool> + Clone,
    history_len: usize,
    bounds: Bounds,
) -> i64 {
    let mut expirations = sequence.clone().scan(false, |previous, active| {
        let start = active && !*previous;
        *previous = active;
        Some(start)
    });
    let mut current_run = 0;
    let mut starts = 0;
    let mut cost = 0;
    for (day, active) in sequence.enumerate() {
        if bounds.minimum > 0 && day >= bounds.minimum {
            starts -= i64::from(expirations.next().unwrap_or(false));
        }
        if active {
            if current_run == 0 && bounds.minimum > 0 {
                starts += 1;
            }
            current_run += 1;
            if day >= history_len && current_run > bounds.maximum {
                cost += 1;
            }
        } else {
            current_run = 0;
            if day >= history_len {
                cost += starts;
            }
        }
    }
    cost
}

pub fn check(p: &Problem, solution: &Solution) -> Result<f64, String> {
    validate(p)?;
    let model = Model::new(p);
    let (staffed, row_costs) = evaluate(&model, solution)?;
    Ok(total_cost(&model, &staffed, &row_costs) as f64)
}

fn evaluate(model: &Model<'_>, solution: &Solution) -> Result<(Vec<usize>, Vec<i64>), String> {
    let p = model.problem;
    if solution.assignments.len() != p.nurses.len() {
        return Err("one assignment row is required per nurse".into());
    }
    let mut staffed = vec![0; model.demand.len()];
    let mut row_costs = Vec::with_capacity(p.nurses.len());
    for (i, row) in solution.assignments.iter().enumerate() {
        if row.len() != p.demand.len() {
            return Err(format!("wrong number of days for nurse {i}"));
        }
        let mut previous = p.nurses[i].history.last().copied().flatten();
        for (d, assignment) in row.iter().enumerate() {
            if let Some(a) = assignment {
                if a.shift >= p.shifts.len() || !p.nurses[i].skills.contains(&a.skill) {
                    return Err(format!("invalid shift or skill for nurse {i} on day {d}"));
                }
                if !model.allowed_after(previous, Some(a.shift)) {
                    return Err(format!(
                        "forbidden shift succession for nurse {i} on day {d}"
                    ));
                }
                staffed[model.cell(d, *a)] += 1;
            }
            previous = assignment.map(|a| a.shift);
        }
        row_costs.push(model.row_cost(i, row));
    }
    for (cell, &count) in staffed.iter().enumerate() {
        if count < model.demand[cell].minimum {
            let day = cell / model.cells_per_day();
            let shift = cell / p.skill_count % p.shifts.len();
            let skill = cell % p.skill_count;
            return Err(format!(
                "minimum demand is unmet on day {day}, shift {shift}, skill {skill}"
            ));
        }
    }
    Ok((staffed, row_costs))
}

fn total_cost(model: &Model<'_>, staffed: &[usize], row_costs: &[i64]) -> i64 {
    row_costs.iter().sum::<i64>()
        + staffed
            .iter()
            .enumerate()
            .map(|(c, &n)| model.shortage(c, n))
            .sum::<i64>()
}

struct Rng(u64);

impl Rng {
    fn index(&mut self, len: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((value ^ (value >> 31)) % len as u64) as usize
    }
}

#[derive(Default)]
struct Tail {
    previous: Option<usize>,
    run: usize,
    same_shift: usize,
    worked: usize,
}

impl Tail {
    fn extend(&mut self, next: Option<usize>) {
        self.run = if self.previous.is_some() == next.is_some() {
            self.run + 1
        } else {
            1
        };
        self.same_shift = if self.previous == next {
            self.same_shift + 1
        } else {
            1
        };
        self.previous = next;
        self.worked += usize::from(next.is_some());
    }

    fn work_cost(&self, nurse: &Nurse, weight: &Weights, span: usize, horizon: usize) -> i64 {
        let mut cost = if self.previous.is_some() {
            i64::from(weight.consecutive_work)
                * i64::from(self.run >= nurse.consecutive_work.maximum)
                - i64::from(weight.consecutive_work)
                    * i64::from(self.run < nurse.consecutive_work.minimum)
        } else {
            i64::from(weight.consecutive_rest)
                * i64::from(self.run > 0 && self.run < nurse.consecutive_rest.minimum)
                - i64::from(weight.consecutive_rest)
                    * i64::from(self.run >= nurse.consecutive_rest.maximum)
        };
        if self.worked * horizon < nurse.total_work.minimum.min(horizon) * span {
            cost -= i64::from(weight.total_work);
        }
        if self.worked * horizon >= nurse.total_work.maximum.min(horizon) * span {
            cost += i64::from(weight.total_work);
        }
        cost
    }
}

// Standard capacitated matching, expressed as an alternating path between demand cells.
fn augment(
    target: usize,
    candidates: &[Vec<(i64, usize)>],
    assignment: &mut [Option<usize>],
    budget: &mut Budget,
    scanned: &mut usize,
) -> bool {
    let mut pending = vec![target];
    let mut previous = vec![None; candidates.len()];
    previous[target] = Some((target, 0));
    let mut next = 0;
    while next < pending.len() {
        let cell = pending[next];
        next += 1;
        *scanned += candidates[cell].len();
        if *scanned >= 16_384 {
            *scanned = 0;
            if !budget.tick() {
                return false;
            }
        }
        for &(_, nurse) in &candidates[cell] {
            if assignment[nurse].is_none() {
                assignment[nurse] = Some(cell);
                let mut filled = cell;
                while filled != target {
                    let (parent, moved) =
                        previous[filled].expect("cell was reached by an alternating edge");
                    assignment[moved] = Some(parent);
                    filled = parent;
                }
                return true;
            }
        }
        for &(_, nurse) in &candidates[cell] {
            let held = assignment[nurse].expect("a free nurse would complete the path");
            if previous[held].is_none() {
                previous[held] = Some((cell, nurse));
                pending.push(held);
            }
        }
    }
    false
}

fn construct(
    model: &Model<'_>,
    budget: &mut Budget,
    rng: &mut Rng,
    attempt: usize,
) -> Option<Solution> {
    let p = model.problem;
    let num_days = p.demand.len();
    let num_nurses = p.nurses.len();
    let width = model.cells_per_day();
    let mut rows = vec![vec![None; num_days]; num_nurses];
    let mut tails: Vec<Tail> = (0..num_nurses).map(|_| Tail::default()).collect();
    let reverse = attempt % 2 == 1;
    let extras = attempt % 4 < 2;
    if !reverse {
        for (tail, nurse) in tails.iter_mut().zip(&p.nurses) {
            for &shift in &nurse.history {
                tail.extend(shift);
            }
            tail.worked = 0;
        }
    }
    for index in 0..num_days {
        if !budget.tick() {
            return None;
        }
        let day = if reverse { num_days - index - 1 } else { index };
        let demands = &model.demand[day * width..(day + 1) * width];
        let mut candidates = vec![Vec::new(); width];
        let paired_weekend =
            (p.first_weekday + day) % 7 == if reverse { 5 } else { 6 } && index > 0;
        for (i, nurse) in p.nurses.iter().enumerate() {
            let tail = &tails[i];
            let weight = &p.weights;
            let mut base = tail.work_cost(nurse, weight, index + 1, num_days);
            if paired_weekend {
                base += if tail.previous.is_some() {
                    -i64::from(weight.incomplete_weekend)
                } else {
                    i64::from(weight.incomplete_weekend)
                };
            }
            for (s, shift) in p.shifts.iter().enumerate() {
                let allowed = if reverse {
                    model.allowed_after(Some(s), tail.previous)
                        && (day != 0
                            || model
                                .allowed_after(nurse.history.last().copied().flatten(), Some(s)))
                } else {
                    model.allowed_after(tail.previous, Some(s))
                };
                if !allowed {
                    continue;
                }
                let mut price = base
                    + i64::from(weight.preference)
                        * i64::from(model.preferred_off[i][day * p.shifts.len() + s]);
                price += if tail.previous == Some(s) {
                    i64::from(weight.consecutive_shift)
                        * i64::from(tail.same_shift >= shift.consecutive.maximum)
                        - i64::from(weight.consecutive_shift)
                            * i64::from(tail.same_shift < shift.consecutive.minimum)
                } else {
                    i64::from(weight.consecutive_shift)
                        * i64::from(
                            tail.previous
                                .is_some_and(|x| tail.same_shift < p.shifts[x].consecutive.minimum),
                        )
                };
                let blocked = if reverse {
                    model.forbidden.iter().filter(|row| row[s]).count()
                } else {
                    model.forbidden[s]
                        .iter()
                        .filter(|&&blocked| blocked)
                        .count()
                };
                let last_day = index + 1 == num_days;
                if !last_day {
                    // Keep some staff available for restrictive shifts on the next pass.
                    price += 3 * blocked as i64;
                }
                let noise = rng.index(11 + (attempt % 5) * 4) as i64;
                for &skill in &nurse.skills {
                    let cell = s * p.skill_count + skill;
                    if demands[cell].minimum > 0 || (extras && demands[cell].optimal > 0) {
                        candidates[cell].push((price * 16 + noise, i));
                    }
                }
            }
        }
        for edges in &mut candidates {
            edges.sort_unstable();
        }
        let mut ordered: Vec<usize> = (0..width).filter(|&c| demands[c].minimum > 0).collect();
        ordered.sort_unstable_by_key(|&c| candidates[c].len().saturating_sub(demands[c].minimum));
        let mut assignment = vec![None; num_nurses];
        let mut filled = vec![0; width];
        let mut scanned = 0;
        for cell in ordered {
            for _ in 0..demands[cell].minimum {
                if !augment(cell, &candidates, &mut assignment, budget, &mut scanned) {
                    return None;
                }
                filled[cell] += 1;
            }
        }
        if extras {
            let limit = i64::from(p.weights.coverage) * 16;
            let mut edges = Vec::new();
            for (cell, options) in candidates.iter().enumerate() {
                if filled[cell] < demands[cell].optimal {
                    edges.extend(
                        options
                            .iter()
                            .take_while(|(price, _)| *price < limit)
                            .map(|&(price, nurse)| (price, nurse, cell)),
                    );
                }
            }
            edges.sort_unstable();
            for (_, nurse, cell) in edges {
                if assignment[nurse].is_none() && filled[cell] < demands[cell].optimal {
                    assignment[nurse] = Some(cell);
                    filled[cell] += 1;
                }
            }
        }
        for (i, cell) in assignment.into_iter().enumerate() {
            rows[i][day] = cell.map(|c| Assignment {
                shift: c / p.skill_count,
                skill: c % p.skill_count,
            });
            tails[i].extend(rows[i][day].map(|a| a.shift));
        }
    }
    Some(Solution { assignments: rows })
}

fn interval_is_legal(
    model: &Model<'_>,
    nurse: usize,
    row: &[Option<Assignment>],
    lo: usize,
    hi: usize,
) -> bool {
    let mut previous = if lo == 0 {
        model.problem.nurses[nurse]
            .history
            .last()
            .copied()
            .flatten()
    } else {
        row[lo - 1].map(|a| a.shift)
    };
    for assignment in &row[lo..(hi + 1).min(row.len())] {
        let current = assignment.map(|a| a.shift);
        if !model.allowed_after(previous, current) {
            return false;
        }
        previous = current;
    }
    true
}

struct Search<'a> {
    model: &'a Model<'a>,
    roster: Solution,
    staffed: Vec<usize>,
    row_costs: Vec<i64>,
    cost: i64,
}

impl<'a> Search<'a> {
    fn new(model: &'a Model<'a>, roster: Solution) -> Result<Self, String> {
        let (staffed, row_costs) = evaluate(model, &roster)?;
        let cost = total_cost(model, &staffed, &row_costs);
        Ok(Self {
            model,
            roster,
            staffed,
            row_costs,
            cost,
        })
    }

    fn change_rotation(
        &mut self,
        nurse: usize,
        lo: usize,
        hi: usize,
        assignment: Option<Assignment>,
        ceiling: i64,
    ) -> bool {
        let row = &mut self.roster.assignments[nurse];
        let mut change = 0;
        let mut coverage_delta = 0;
        for (day, &old) in row[lo..hi].iter().enumerate() {
            if old == assignment {
                continue;
            }
            let day = day + lo;
            if let Some(old) = old {
                let cell = self.model.cell(day, old);
                if self.staffed[cell] == self.model.demand[cell].minimum {
                    return false;
                }
                coverage_delta += self.model.shortage(cell, self.staffed[cell] - 1)
                    - self.model.shortage(cell, self.staffed[cell]);
            }
            if let Some(new) = assignment {
                let cell = self.model.cell(day, new);
                coverage_delta += self.model.shortage(cell, self.staffed[cell] + 1)
                    - self.model.shortage(cell, self.staffed[cell]);
            }
            change += 1;
        }
        if change == 0 {
            return false;
        }
        let mut old = [None; 7];
        let old = &mut old[..hi - lo];
        old.copy_from_slice(&row[lo..hi]);
        row[lo..hi].fill(assignment);
        if interval_is_legal(self.model, nurse, row, lo, hi) {
            let new_cost = self.model.row_cost(nurse, row);
            let total = self.cost + coverage_delta + new_cost - self.row_costs[nurse];
            if total <= ceiling {
                for (day, &before) in old.iter().enumerate() {
                    if let Some(a) = before {
                        self.staffed[self.model.cell(lo + day, a)] -= 1;
                    }
                    if let Some(a) = assignment {
                        self.staffed[self.model.cell(lo + day, a)] += 1;
                    }
                }
                self.cost = total;
                self.row_costs[nurse] = new_cost;
                return true;
            }
        }
        row[lo..hi].copy_from_slice(old);
        false
    }

    fn exchange_rotations(
        &mut self,
        a: usize,
        b: usize,
        lo: usize,
        hi: usize,
        ceiling: i64,
    ) -> bool {
        let (a, b) = (a.min(b), a.max(b));
        let (left, right) = self.roster.assignments.split_at_mut(b);
        let (first, second) = (&mut left[a], &mut right[0]);
        if first[lo..hi] == second[lo..hi] {
            return false;
        }
        let nurses = &self.model.problem.nurses;
        if first[lo..hi]
            .iter()
            .flatten()
            .any(|x| !nurses[b].skills.contains(&x.skill))
            || second[lo..hi]
                .iter()
                .flatten()
                .any(|x| !nurses[a].skills.contains(&x.skill))
        {
            return false;
        }
        first[lo..hi].swap_with_slice(&mut second[lo..hi]);
        if interval_is_legal(self.model, a, first, lo, hi)
            && interval_is_legal(self.model, b, second, lo, hi)
        {
            let first_cost = self.model.row_cost(a, first);
            let second_cost = self.model.row_cost(b, second);
            let total =
                self.cost + first_cost + second_cost - self.row_costs[a] - self.row_costs[b];
            if total <= ceiling {
                self.cost = total;
                self.row_costs[a] = first_cost;
                self.row_costs[b] = second_cost;
                return true;
            }
        }
        first[lo..hi].swap_with_slice(&mut second[lo..hi]);
        false
    }
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let model = Model::new(p);
    let mut rng = Rng(budget.seed());
    let mut search = if let Some(solution) = initial {
        Search::new(&model, solution.clone())?
    } else {
        // Daily matching is exact for fixed boundary assignments. Reversing and restarting
        // allows the search to revisit boundary conditions that block a later day.
        if p.demand
            .iter()
            .any(|d| d.iter().flatten().map(|cell| cell.minimum).sum::<usize>() > p.nurses.len())
        {
            return Ok(None);
        }
        let mut found = None;
        for attempt in 0..64 {
            if budget.stopped() {
                break;
            }
            if let Some(solution) = construct(&model, budget, &mut rng, attempt) {
                found = Some(Search::new(&model, solution)?);
                break;
            }
        }
        let Some(search) = found else {
            return Ok(None);
        };
        search
    };

    let mut best = search.roster.clone();
    let mut best_cost = search.cost;
    budget.record(best_cost as f64);
    if budget.construct_only() {
        return Ok(Some(best));
    }

    // Compare candidate costs with the current score and a bounded history of past scores.
    // The latter permits uphill moves without sacrificing the best checked incumbent.
    let days = p.demand.len();
    let nurses = p.nurses.len();
    let mut past_scores = vec![best_cost; (days * nurses / 4).clamp(64, 2048)];
    let mut cursor = 0;
    while best_cost > 0 && budget.tick() {
        let nurse = rng.index(nurses);
        let start = rng.index(days);
        let length = match rng.index(8) {
            0 => 7,
            1..=3 => 2 + rng.index(3),
            _ => 1,
        };
        let end = (start + length).min(days);
        let ceiling = search.cost.max(past_scores[cursor]);
        let accepted = if nurses > 1 && rng.index(5) < 3 {
            let other = (nurse + 1 + rng.index(nurses - 1)) % nurses;
            search.exchange_rotations(nurse, other, start, end, ceiling)
        } else {
            let skills = &p.nurses[nurse].skills;
            let shift = rng.index(p.shifts.len() + 1);
            let assignment = if shift == p.shifts.len() || skills.is_empty() {
                None
            } else {
                let skill = skills[rng.index(skills.len())];
                Some(Assignment { shift, skill })
            };
            search.change_rotation(nurse, start, end, assignment, ceiling)
        };
        if accepted && search.cost < best_cost {
            best_cost = search.cost;
            best = search.roster.clone();
            budget.record(best_cost as f64);
        }
        if search.cost <= past_scores[cursor] {
            past_scores[cursor] = search.cost;
        }
        cursor = (cursor + 1) % past_scores.len();
    }
    Ok(Some(best))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Problem {
        let one = Bounds {
            minimum: 1,
            maximum: 1,
        };
        let any = Bounds {
            minimum: 0,
            maximum: 3,
        };
        Problem {
            skill_count: 1,
            shifts: vec![Shift { consecutive: any }; 2],
            nurses: vec![
                Nurse {
                    skills: vec![0],
                    total_work: one,
                    consecutive_work: any,
                    consecutive_rest: any,
                    max_worked_weekends: 1,
                    preferred_off: vec![],
                    history: vec![],
                };
                2
            ],
            demand: vec![
                vec![
                    vec![Demand {
                        minimum: 1,
                        optimal: 1
                    }],
                    vec![Demand {
                        minimum: 0,
                        optimal: 0
                    }],
                ];
                2
            ],
            forbidden_successions: vec![[1, 0]],
            weights: Weights {
                coverage: 7,
                consecutive_work: 5,
                consecutive_shift: 3,
                consecutive_rest: 2,
                preference: 11,
                incomplete_weekend: 0,
                total_work: 13,
                worked_weekends: 0,
            },
            first_weekday: 0,
        }
    }

    #[test]
    fn shortfall_windows_match_direct_enumeration_at_boundaries() {
        for bits in 0..128 {
            let sequence: Vec<bool> = (0..7).map(|day| bits & (1 << day) != 0).collect();
            for history in 0..=5 {
                for minimum in 0..=4 {
                    for maximum in minimum..=4 {
                        let mut expected = 0;
                        for day in history..sequence.len() {
                            if day >= maximum && sequence[day - maximum..=day].iter().all(|&a| a) {
                                expected += 1;
                            }
                            for start in day.saturating_sub(minimum.saturating_sub(1))..day {
                                if sequence[start]
                                    && (start == 0 || !sequence[start - 1])
                                    && !sequence[day]
                                {
                                    expected += 1;
                                }
                            }
                        }
                        assert_eq!(
                            sequence_cost(
                                sequence.iter().copied(),
                                history,
                                Bounds { minimum, maximum }
                            ),
                            expected
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn exact_tiny_optimum_and_checked_warm_start() {
        let p = tiny();
        let early = Some(Assignment { shift: 0, skill: 0 });
        let mut oracle = i64::MAX;
        let mut worst = None;
        for a in 0_u32..4 {
            for b in 0_u32..4 {
                if a | b != 3 {
                    continue;
                }
                // Both days need an early nurse. With sequence bounds inactive and no
                // late demand, only deviation from one day per nurse can contribute.
                let expected =
                    13 * (a.count_ones().abs_diff(1) + b.count_ones().abs_diff(1)) as i64;
                let row = |mask: u32| {
                    (0..2)
                        .map(|d| if mask & (1 << d) != 0 { early } else { None })
                        .collect()
                };
                let solution = Solution {
                    assignments: vec![row(a), row(b)],
                };
                assert_eq!(check(&p, &solution).unwrap(), expected as f64);
                oracle = oracle.min(expected);
                if expected == 26 {
                    worst = Some(solution);
                }
            }
        }
        let worst = worst.unwrap();
        let kept = solve(&p, Some(&worst), &mut Budget::new(0.0, 0, 21))
            .unwrap()
            .unwrap();
        assert_eq!(worst, kept);
        let improved = solve(&p, Some(&worst), &mut Budget::new(1.0, 2000, 21))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &improved).unwrap(), oracle as f64);
        let constructed = solve(&p, None, &mut Budget::new(1.0, 1000, 21))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &constructed).unwrap(), oracle as f64);
    }

    #[test]
    fn checks_history_demand_and_skills() {
        let mut p = tiny();
        let early = Some(Assignment { shift: 0, skill: 0 });
        let mut s = Solution {
            assignments: vec![vec![early, None], vec![None, early]],
        };
        assert_eq!(check(&p, &s).unwrap(), 0.0);
        p.nurses[0].history.push(Some(1));
        assert!(check(&p, &s).unwrap_err().contains("succession"));
        assert!(solve(&p, Some(&s), &mut Budget::new(0.0, 0, 1)).is_err());
        p.nurses[0].history.clear();
        s.assignments[0][0] = Some(Assignment { shift: 0, skill: 1 });
        assert!(check(&p, &s).unwrap_err().contains("skill"));
        s.assignments[0][0] = None;
        assert!(check(&p, &s).unwrap_err().contains("minimum demand"));
        p.demand[0][0].clear();
        assert!(validate(&p).is_err());
    }

    #[test]
    fn weekend_boundaries_and_preference_cost() {
        let mut p = tiny();
        let early = Some(Assignment { shift: 0, skill: 0 });
        let s = Solution {
            assignments: vec![vec![early, None], vec![None, early]],
        };
        p.first_weekday = 5;
        p.weights.incomplete_weekend = 17;
        p.weights.worked_weekends = 19;
        p.nurses[0].max_worked_weekends = 0;
        p.nurses[0].preferred_off.push([0, 0]);
        assert_eq!(check(&p, &s).unwrap(), 64.0);
        p.first_weekday = 6;
        assert_eq!(check(&p, &s).unwrap(), 11.0);
    }

    #[test]
    fn checked_matching_reassigns_multiskilled_staff() {
        let mut p = tiny();
        p.skill_count = 2;
        p.nurses[0].skills.push(1);
        for day in &mut p.demand {
            day[0].push(Demand {
                minimum: 0,
                optimal: 0,
            });
            day[1].push(Demand {
                minimum: 1,
                optimal: 1,
            });
        }
        p.forbidden_successions.clear();
        let s = solve(&p, None, &mut Budget::new(1.0, 2, 1).construction())
            .unwrap()
            .unwrap();
        assert_eq!(s.assignments[0][0], Some(Assignment { shift: 1, skill: 1 }));
        assert_eq!(s.assignments[1][0], Some(Assignment { shift: 0, skill: 0 }));
        assert!(check(&p, &s).is_ok());
    }

    #[test]
    fn rotation_moves_agree_with_full_cost_recount() {
        let mut p = tiny();
        p.nurses[0].preferred_off.push([1, 1]);
        p.nurses[0].consecutive_rest.minimum = 2;
        p.nurses[1].consecutive_work.minimum = 2;
        p.demand[0][1][0].optimal = 2;
        p.demand[1][1][0].optimal = 1;
        let model = Model::new(&p);
        let initial = solve(&p, None, &mut Budget::new(1.0, 2, 4).construction())
            .unwrap()
            .unwrap();
        let mut search = Search::new(&model, initial).unwrap();
        let mut rng = Rng(9);
        let mut changed = 0;
        for _ in 0..120 {
            let day = rng.index(2);
            let accepted = if rng.index(2) == 0 {
                search.exchange_rotations(0, 1, day, 2, i64::MAX)
            } else {
                let nurse = rng.index(2);
                let shift = rng.index(3);
                let assignment = (shift < 2).then_some(Assignment { shift, skill: 0 });
                search.change_rotation(nurse, day, 2, assignment, i64::MAX)
            };
            changed += usize::from(accepted);
            let (staffed, row_costs) = evaluate(&model, &search.roster).unwrap();
            assert_eq!(search.staffed, staffed);
            assert_eq!(search.row_costs, row_costs);
            assert_eq!(search.cost, total_cost(&model, &staffed, &row_costs));
        }
        assert!(changed > 0);
    }
}
