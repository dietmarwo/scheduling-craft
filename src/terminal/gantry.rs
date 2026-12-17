use crate::Budget;
use serde::{Deserialize, Serialize};
#[cfg(feature = "gantry-search")]
mod search;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandsideJob {
    pub source: usize,
    pub earliest_finish: usize,
    pub deadline: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub end_slot: usize,
    pub service: usize,
    pub initial: [usize; 2],
    pub targets: Vec<usize>,
    pub landside: Vec<LandsideJob>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    pub lift: usize,
    pub drop: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeasideEvent {
    pub lift: usize,
    pub drop: usize,
    pub slot: usize,
    pub transfer: Option<Transfer>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub positions: Vec<[usize; 2]>,
    pub seaside: Vec<SeasideEvent>,
    pub landside: Vec<Option<Transfer>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.end_slot < 2
        || p.end_slot > 1_000_000
        || p.service == 0
        || p.service > 1_000_000
        || p.initial[0] >= p.initial[1]
        || p.initial[1] > p.end_slot
        || p.targets.iter().any(|&x| x == 0 || x > p.end_slot)
        || p.landside.iter().any(|j| {
            j.source == 0
                || j.source >= p.end_slot
                || j.deadline < j.earliest_finish
                || j.deadline > 10_000_000
        })
    {
        return Err("invalid rail, service duration or container window".into());
    }
    Ok(())
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.positions.first() != Some(&p.initial)
        || s.seaside.len() != p.targets.len()
        || s.landside.len() != p.landside.len()
    {
        return Err("missing or inconsistent crane witness".into());
    }
    if s.positions
        .iter()
        .any(|x| x[0] >= x[1] || x[1] > p.end_slot)
        || s.positions
            .windows(2)
            .any(|x| (0..2).any(|c| x[0][c].abs_diff(x[1][c]) > 1))
    {
        return Err("crane paths violate speed, separation or rail bounds".into());
    }
    let service_end = |time: usize, crane: usize, slot: usize| -> Result<usize, String> {
        let end = time.checked_add(p.service).ok_or("service end overflow")?;
        let segment = s
            .positions
            .get(time..=end)
            .ok_or("service outside crane path")?;
        if segment.iter().any(|x| x[crane] != slot) {
            return Err("crane moves during service or serves at the wrong slot".into());
        }
        Ok(end)
    };
    let mut left_end = 0;
    let mut makespan = 0;
    let mut right_work = Vec::new();
    for (job, event) in s.seaside.iter().enumerate() {
        if event.lift < left_end
            || event.slot == 0
            || event.slot >= p.end_slot
            || service_end(event.lift, 0, 0)? > event.drop
        {
            return Err("seaside service order, pickup or drop slot is invalid".into());
        }
        left_end = service_end(event.drop, 0, event.slot)?;
        let finish = if let Some(transfer) = &event.transfer {
            if transfer.lift < left_end
                || event.slot >= p.targets[job]
                || service_end(transfer.lift, 1, event.slot)? > transfer.drop
            {
                return Err("invalid container transfer".into());
            }
            let end = service_end(transfer.drop, 1, p.targets[job])?;
            right_work.push((transfer.lift, end));
            end
        } else {
            if event.slot != p.targets[job] {
                return Err("seaside container missed its target".into());
            }
            left_end
        };
        makespan = makespan.max(finish);
    }
    let next_due = p
        .landside
        .iter()
        .map(|j| j.deadline)
        .filter(|&d| d > makespan)
        .min();
    let mut served_next = next_due.is_none();
    for (job, event) in p.landside.iter().zip(&s.landside) {
        if let Some(event) = event {
            if service_end(event.lift, 1, job.source)? > event.drop {
                return Err("landside drop starts before its lift finishes".into());
            }
            let end = service_end(event.drop, 1, p.end_slot)?;
            if end < job.earliest_finish || end > job.deadline {
                return Err("landside finish is outside its window".into());
            }
            right_work.push((event.lift, end));
            served_next |= next_due == Some(job.deadline);
        } else if job.deadline <= makespan {
            return Err("landside container due by seaside completion is missing".into());
        }
    }
    if !served_next {
        return Err("next-deadline landside group has no serviced container".into());
    }
    right_work.sort_unstable();
    if right_work.windows(2).any(|x| x[0].1 > x[1].0) {
        return Err("overlapping landside container service".into());
    }
    Ok(makespan as f64)
}

fn approach(value: usize, target: usize) -> usize {
    match value.cmp(&target) {
        std::cmp::Ordering::Less => value + 1,
        std::cmp::Ordering::Greater => value - 1,
        std::cmp::Ordering::Equal => value,
    }
}

fn service(
    positions: &mut Vec<[usize; 2]>,
    crane: usize,
    slot: usize,
    duration: usize,
    release: usize,
) -> usize {
    let mut current = *positions.last().unwrap();
    let mut goal = current;
    goal[crane] = slot;
    if crane == 0 {
        goal[1] = goal[1].max(slot + 1);
    } else {
        goal[0] = goal[0].min(slot - 1);
    }
    while current != goal {
        current = [approach(current[0], goal[0]), approach(current[1], goal[1])];
        positions.push(current);
    }
    let start = (positions.len() - 1).max(release);
    positions.resize(start + duration + 1, goal);
    start
}

fn construct(
    p: &Problem,
    before: &[Vec<usize>],
    handovers: &[Option<usize>],
    last_group: &[usize],
) -> Option<Solution> {
    let mut s = Solution {
        positions: vec![p.initial],
        seaside: Vec::with_capacity(p.targets.len()),
        landside: vec![None; p.landside.len()],
    };
    let place_land = |s: &mut Solution, i: usize| {
        let j = &p.landside[i];
        let lift = service(&mut s.positions, 1, j.source, p.service, 0);
        let drop = service(
            &mut s.positions,
            1,
            p.end_slot,
            p.service,
            j.earliest_finish.saturating_sub(p.service),
        );
        s.landside[i] = Some(Transfer { lift, drop });
    };
    for (i, batch) in before.iter().enumerate() {
        for &j in batch {
            place_land(&mut s, j);
        }
        if i == p.targets.len() {
            break;
        }
        let target = p.targets[i];
        let slot = handovers[i]
            .or_else(|| (target == p.end_slot).then_some(target - 1))
            .unwrap_or(target);
        let lift = service(&mut s.positions, 0, 0, p.service, 0);
        let drop = service(&mut s.positions, 0, slot, p.service, 0);
        let transfer = if slot < target {
            let lift = service(&mut s.positions, 1, slot, p.service, 0);
            let drop = service(&mut s.positions, 1, target, p.service, 0);
            Some(Transfer { lift, drop })
        } else {
            None
        };
        s.seaside.push(SeasideEvent {
            lift,
            drop,
            slot,
            transfer,
        });
    }
    let makespan = s.seaside.last().map_or(0, |e| {
        e.transfer.as_ref().map_or(e.drop, |t| t.drop) + p.service
    });
    if p.landside
        .iter()
        .enumerate()
        .any(|(i, j)| j.deadline <= makespan && s.landside[i].is_none())
    {
        return None;
    }
    if let Some(next) = p
        .landside
        .iter()
        .map(|j| j.deadline)
        .filter(|&d| d > makespan)
        .min()
    {
        if !p
            .landside
            .iter()
            .enumerate()
            .any(|(i, j)| j.deadline == next && s.landside[i].is_some())
        {
            let index = last_group
                .iter()
                .copied()
                .find(|&i| p.landside[i].deadline == next)?;
            place_land(&mut s, index);
        }
    }
    Some(s)
}

// Retiming the two fixed paths is a DAG search over pairs of path cursors.
fn compact(p: &Problem, plan: &Solution, budget: &Budget) -> Option<Solution> {
    let mut in_service = vec![[false; 2]; plan.positions.len()];
    let mut mark = |crane: usize, start: usize| {
        for tick in &mut in_service[start + 1..=start + p.service] {
            tick[crane] = true;
        }
    };
    for event in &plan.seaside {
        mark(0, event.lift);
        mark(0, event.drop);
        if let Some(t) = &event.transfer {
            mark(1, t.lift);
            mark(1, t.drop);
        }
    }
    for t in plan.landside.iter().flatten() {
        mark(1, t.lift);
        mark(1, t.drop);
    }
    let mut paths = [vec![p.initial[0]], vec![p.initial[1]]];
    let mut index = vec![[0; 2]; plan.positions.len()];
    for t in 1..plan.positions.len() {
        for (c, path) in paths.iter_mut().enumerate() {
            let x = plan.positions[t][c];
            if in_service[t][c] || x != plan.positions[t - 1][c] {
                path.push(x);
            }
            index[t][c] = path.len() - 1;
        }
    }
    let [left, right] = paths.each_ref().map(Vec::len);
    let states = left.checked_mul(right)?;
    if states > 500_000 || budget.stopped() {
        return None;
    }
    let mut release = vec![0; right];
    let mut deadline = vec![usize::MAX; right];
    let mut ready = vec![0; right];
    for (job, event) in p.landside.iter().zip(&plan.landside) {
        if let Some(event) = event {
            let j = index[event.drop + p.service][1];
            release[j] = job.earliest_finish;
            deadline[j] = job.deadline;
        }
    }
    let mut seaside_end = [0, 0];
    for e in &plan.seaside {
        if let Some(t) = &e.transfer {
            ready[index[t.lift + 1][1]] = index[e.drop + p.service][0];
            seaside_end[1] = seaside_end[1].max(index[t.drop + p.service][1]);
        } else {
            seaside_end[0] = seaside_end[0].max(index[e.drop + p.service][0]);
        }
    }
    let mut time = vec![usize::MAX; states];
    let mut objective = vec![usize::MAX; states];
    let mut parent = vec![0_u8; states];
    time[0] = 0;
    objective[0] = 0;
    for i in 0..left {
        if budget.stopped() {
            return None;
        }
        for j in 0..right {
            if i == 0 && j == 0 || paths[0][i] >= paths[1][j] {
                continue;
            }
            let cell = i * right + j;
            for (di, dj, step) in [(1, 1, 3), (1, 0, 1), (0, 1, 2)] {
                if di > i || dj > j || (dj == 1 && i - di < ready[j]) {
                    continue;
                }
                let prior = (i - di) * right + j - dj;
                let Some(mut finish) = time[prior].checked_add(1) else {
                    continue;
                };
                if dj == 1 {
                    finish = finish.max(release[j]);
                    if finish > deadline[j] {
                        continue;
                    }
                }
                let mut makespan = objective[prior];
                if (di == 1 && i == seaside_end[0]) || (dj == 1 && j == seaside_end[1]) {
                    makespan = makespan.max(finish);
                }
                if (finish, makespan) < (time[cell], objective[cell]) {
                    time[cell] = finish;
                    objective[cell] = makespan;
                    parent[cell] = step;
                }
            }
        }
    }
    let (mut i, mut j) = (left - 1, right - 1);
    let end = time[states - 1];
    if end == usize::MAX || end >= plan.positions.len() {
        return None;
    }
    let mut finished = [vec![0; left], vec![0; right]];
    let mut positions = vec![p.initial; end + 1];
    while i > 0 || j > 0 {
        let cell = i * right + j;
        let stamp = time[cell];
        positions[stamp] = [paths[0][i], paths[1][j]];
        let step = parent[cell];
        if step & 1 != 0 {
            finished[0][i] = stamp;
            i -= 1;
        }
        if step & 2 != 0 {
            finished[1][j] = stamp;
            j -= 1;
        }
        let prior = time[i * right + j];
        positions[prior + 1..stamp].fill([paths[0][i], paths[1][j]]);
    }
    let start = |c: usize, old: usize| finished[c][index[old + p.service][c]] - p.service;
    let mut s = plan.clone();
    for e in &mut s.seaside {
        e.lift = start(0, e.lift);
        e.drop = start(0, e.drop);
        if let Some(t) = &mut e.transfer {
            t.lift = start(1, t.lift);
            t.drop = start(1, t.drop);
        }
    }
    for e in s.landside.iter_mut().flatten() {
        e.lift = start(1, e.lift);
        e.drop = start(1, e.drop);
    }
    s.positions = positions;
    Some(s)
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = initial.cloned();
    let mut score = initial
        .map(|s| check(p, s))
        .transpose()?
        .unwrap_or(f64::INFINITY);
    let mut order: Vec<_> = (0..p.landside.len()).collect();
    order.sort_by_key(|&i| p.landside[i].deadline);
    let mut handovers = vec![None; p.targets.len()];
    let n = p.targets.len();
    let rounds = 300 + n.saturating_mul(p.end_slot).min(700);
    let mut random = budget.seed().wrapping_add(1);
    let mut routes = std::collections::HashSet::new();
    for attempt in 0..rounds {
        if !budget.tick() {
            break;
        }
        let mut before = vec![Vec::new(); n + 1];
        if attempt > 0 && attempt <= n + 1 {
            before[attempt - 1].extend(order.iter().copied());
        } else if attempt > n + 1 {
            for &i in &order {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
                let at = (random >> 32) as usize % (n + 2);
                if at <= n {
                    before[at].push(i);
                }
            }
            for (slot, &target) in handovers.iter_mut().zip(&p.targets) {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
                let x = (random >> 32) as usize % target;
                *slot = (x > 0 && x % 3 == 1).then_some(x);
            }
            if attempt % 2 == 0 {
                order.reverse();
            }
        }
        budget.decision(
            61,
            attempt as u64,
            before.iter().map(Vec::len).sum::<usize>() as u64,
        );
        if !routes.insert((before.clone(), handovers.clone(), order.clone())) {
            continue;
        }
        if let Some(candidate) = construct(p, &before, &handovers, &order) {
            if let Ok(value) = check(p, &candidate) {
                if value < score {
                    score = value;
                    budget.record(value);
                    best = Some(candidate.clone());
                    if budget.construct_only() {
                        break;
                    }
                }
            }
            if let Some(candidate) = compact(p, &candidate, budget) {
                if let Ok(value) = check(p, &candidate) {
                    if value < score {
                        score = value;
                        budget.record(value);
                        best = Some(candidate);
                    }
                }
            }
        }
    }
    #[cfg(feature = "gantry-search")]
    if !budget.construct_only() && !budget.stopped() {
        if let Some(candidate) = search::improve(p, budget, score) {
            best = Some(candidate);
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retiming_overlaps_independent_work() {
        let p = Problem {
            end_slot: 9,
            service: 2,
            initial: [0, 7],
            targets: vec![3],
            landside: vec![LandsideJob {
                source: 7,
                earliest_finish: 0,
                deadline: 100,
            }],
        };
        let plan = construct(&p, &[vec![0], vec![]], &[None], &[0]).unwrap();
        let compacted = compact(&p, &plan, &Budget::new(1.0, 100, 1)).unwrap();
        assert!(check(&p, &compacted).unwrap() < check(&p, &plan).unwrap());
        assert!(compacted.seaside[0].lift < compacted.landside[0].as_ref().unwrap().drop);
    }

    #[test]
    fn checks_handover_speed_and_next_deadline() {
        let p = Problem {
            end_slot: 5,
            service: 1,
            initial: [0, 2],
            targets: vec![5],
            landside: vec![LandsideJob {
                source: 3,
                earliest_finish: 12,
                deadline: 30,
            }],
        };
        let mut s = solve(&p, None, &mut Budget::new(1.0, 100, 3))
            .unwrap()
            .unwrap();
        assert!(s.seaside[0].transfer.is_some());
        assert!(check(&p, &s).is_ok());
        let land = s.landside[0].take();
        assert!(check(&p, &s).is_err());
        s.landside[0] = land;
        s.positions[1] = [2, 2];
        assert!(check(&p, &s).is_err());
    }
}
