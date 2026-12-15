//! Back-to-back identical-machine schedules with exact two-block reordering.
use super::weighted_tardiness::{self as wt, Subsets};
use crate::Budget;
mod beam;
#[doc(hidden)]
pub use beam::run_one_machine_beam_json;
pub use beam::{solve_one_machine_beam, BeamBound, BeamStats};
pub use wt::{validate, Job, Problem, ScheduledJob, Solution};

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let cost = wt::check(p, s)?;
    for row in &s.schedule {
        let mut t = 0;
        for item in row {
            if item.start_time != t {
                return Err(
                    "each machine must process its jobs without idle time from zero".into(),
                );
            }
            t += p.jobs[item.job].processing_time;
        }
    }
    Ok(cost)
}

fn duration(p: &Problem, row: &[usize]) -> u64 {
    row.iter().map(|&i| p.jobs[i].processing_time).sum()
}

struct Window<'a> {
    row: &'a [usize],
    start: usize,
    end: usize,
}

impl Window<'_> {
    fn jobs(&self) -> &[usize] {
        &self.row[self.start..self.end]
    }
    fn replace(&self, middle: Vec<usize>) -> Vec<usize> {
        let mut result = self.row[..self.start].to_vec();
        result.extend(middle);
        result.extend_from_slice(&self.row[self.end..]);
        result
    }
    fn prices(&self, p: &Problem, jobs: &[usize], budget: &mut Budget) -> Option<Subsets> {
        let offset = duration(p, &self.row[..self.start]);
        let tail = &self.row[self.end..];
        let slack = p.horizon - duration(p, tail);
        let mut table = Subsets::build_at(p, jobs, offset, budget)?;
        let mut times = vec![offset; table.costs.len()];
        for mask in 0..table.costs.len() {
            if mask != 0 {
                times[mask] = times[mask & (mask - 1)]
                    + p.jobs[jobs[mask.trailing_zeros() as usize]].processing_time;
            }
            let mut t = times[mask];
            if t > slack {
                table.costs[mask] = u128::MAX;
                continue;
            }
            if !budget.tick() {
                return None;
            }
            for &i in tail {
                let j = &p.jobs[i];
                t += j.processing_time;
                table.costs[mask] +=
                    j.weight as u128 * (t as i128 - j.due_date as i128).max(0) as u128;
            }
        }
        Some(table)
    }
}

fn repartition(
    p: &Problem,
    a: Window,
    b: Window,
    budget: &mut Budget,
) -> Option<(Vec<usize>, Vec<usize>)> {
    let ids: Vec<_> = a.jobs().iter().chain(b.jobs()).copied().collect();
    let x = a.prices(p, &ids, budget)?;
    let y = b.prices(p, &ids, budget)?;
    let full = x.costs.len() - 1;
    let mask = (0..=full)
        .filter(|&m| x.costs[m] != u128::MAX && y.costs[full ^ m] != u128::MAX)
        .min_by_key(|&m| x.costs[m] + y.costs[full ^ m])?;
    Some((
        a.replace(x.sequence(&ids, mask)),
        b.replace(y.sequence(&ids, full ^ mask)),
    ))
}

struct Random(u64);
impl Random {
    fn index(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 24) as usize % n
    }
    fn window<'a>(&mut self, row: &'a [usize]) -> Window<'a> {
        let len = row.len().min(3 + self.index(4));
        let start = self.index(row.len() - len + 1);
        Window {
            row,
            start,
            end: start + len,
        }
    }
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    if let Some(s) = initial {
        check(p, s)?;
    }
    let Some(mut best) = wt::solve(p, initial, budget)? else {
        return Ok(None);
    };
    if budget.construct_only()
        || p.machines < 2
        || p.jobs.len() <= 10
        || p.jobs.len() > 512
        || p.machines >= p.jobs.len()
    {
        return Ok(Some(best));
    }
    let mut score = wt::evaluate(p, &best)?;
    let mut rows: Vec<Vec<_>> = best
        .schedule
        .iter()
        .map(|row| row.iter().map(|x| x.job).collect())
        .collect();
    let mut random = Random(budget.seed());
    for trial in 0..2048 {
        if score == 0 || !budget.tick() {
            break;
        }
        let a = random.index(rows.len());
        let b = (a + 1 + random.index(rows.len() - 1)) % rows.len();
        let Some((u, v)) = repartition(p, random.window(&rows[a]), random.window(&rows[b]), budget)
        else {
            break;
        };
        rows[a] = u;
        rows[b] = v;
        if trial % 8 == 0 {
            for _ in 0..12 {
                if !wt::improve_local(p, &mut rows, budget) {
                    break;
                }
            }
        }
        let candidate = wt::compact(p, &rows);
        let value = wt::evaluate(p, &candidate)?;
        // Equal-cost alternatives are kept in the walk, so another block can improve.
        if value < score {
            score = value;
            budget.record(value as f64);
            best = candidate;
        }
    }
    Ok(Some(best))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Problem {
        Problem {
            jobs: (0..6)
                .map(|i| Job {
                    processing_time: 1 + i % 3,
                    weight: 1 + i,
                    due_date: i as i64,
                })
                .collect(),
            machines: 2,
            horizon: 12,
        }
    }
    #[test]
    fn separates_gap_conventions() {
        let p = sample();
        let mut s = wt::compact(&p, &[vec![0, 1, 2], vec![3, 4, 5]]);
        s.schedule[1][2].start_time += 1;
        assert!(wt::check(&p, &s).is_ok());
        assert!(check(&p, &s).is_err());
        assert!(solve(&p, Some(&s), &mut Budget::new(0., 1, 1)).is_err());
    }
    #[test]
    fn exact_block_and_boundary() {
        let p = sample();
        let (x, y) = repartition(
            &p,
            Window {
                row: &[0, 1, 2],
                start: 1,
                end: 2,
            },
            Window {
                row: &[3, 4, 5],
                start: 1,
                end: 2,
            },
            &mut Budget::new(2., 1000, 1),
        )
        .unwrap();
        let value = check(&p, &wt::compact(&p, &[x, y])).unwrap();
        let mut oracle = f64::INFINITY;
        for (i, j) in [(1, 4), (4, 1)] {
            for k in 0..=2 {
                let pair = [i, j];
                let a = [&[0][..], &pair[..k], &[2]].concat();
                let b = [&[3][..], &pair[k..], &[5]].concat();
                oracle = oracle.min(check(&p, &wt::compact(&p, &[a, b])).unwrap());
            }
        }
        assert_eq!(value, oracle);
    }
}
