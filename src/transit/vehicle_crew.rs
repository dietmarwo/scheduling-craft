//! Vehicle blocks coupled to depot-to-depot pieces of crew work.
use super::depot_routes::{path_cover, Route};
use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "vehicle-crew-search")]
mod search;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Trip {
    pub start: f64,
    pub end: f64,
    pub origin: usize,
    pub destination: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DutyType {
    pub piece_count: usize,
    pub piece_min: f64,
    pub piece_max: f64,
    pub break_min: Option<f64>,
    pub duty_max: Option<f64>,
    pub work_max: Option<f64>,
    pub start_min: Option<f64>,
    pub start_max: Option<f64>,
    pub end_max: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub trips: Vec<Trip>,
    pub depots: Vec<usize>,
    pub travel_times: Vec<Vec<f64>>,
    pub duty_types: Vec<DutyType>,
    pub sign_on: f64,
    pub sign_off: f64,
    pub changeovers: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Duty {
    pub depot: usize,
    pub duty_type: usize,
    pub pieces: Vec<Vec<usize>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub routes: Vec<Route>,
    pub duties: Vec<Duty>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let locations = p.travel_times.len();
    let time = |t: f64| t.is_finite() && t.abs() <= f64::MAX / 32.;
    let duration = |d: f64| time(d) && d >= 0.;
    if locations == 0
        || !p
            .travel_times
            .iter()
            .all(|row| row.len() == locations && row.iter().copied().all(duration))
    {
        return Err("invalid travel-time matrix".into());
    }
    if p.depots.is_empty() || p.depots.iter().any(|&d| d >= locations) {
        return Err("invalid depot locations".into());
    }
    if !duration(p.sign_on) || !duration(p.sign_off) {
        return Err("invalid sign-on or sign-off time".into());
    }
    if p.duty_types.is_empty() {
        return Err("at least one duty type is required".into());
    }
    for (i, ty) in p.duty_types.iter().enumerate() {
        if !(1..=2).contains(&ty.piece_count)
            || !duration(ty.piece_min)
            || !duration(ty.piece_max)
            || ty.piece_max < ty.piece_min
            || ![ty.break_min, ty.duty_max, ty.work_max]
                .into_iter()
                .flatten()
                .all(duration)
            || ![ty.start_min, ty.start_max, ty.end_max]
                .into_iter()
                .flatten()
                .all(time)
            || ty.start_min.zip(ty.start_max).is_some_and(|(a, b)| a > b)
        {
            return Err(format!("invalid duty type {i}"));
        }
    }
    for (i, t) in p.trips.iter().enumerate() {
        if !time(t.start)
            || !time(t.end)
            || t.end < t.start
            || t.origin >= locations
            || t.destination >= locations
        {
            return Err(format!("invalid trip {i}"));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arc {
    Short,
    Long,
}

fn arc(p: &Problem, depot: usize, from: usize, to: usize) -> Option<Arc> {
    let a = &p.trips[from];
    let b = &p.trips[to];
    if (a.start, from) >= (b.start, to) || a.end + p.travel_times[a.destination][b.origin] > b.start
    {
        return None;
    }
    let location = p.depots[depot];
    let via = p.travel_times[a.destination][location] + p.travel_times[location][b.origin];
    Some(if b.start - a.end >= via {
        Arc::Long
    } else {
        Arc::Short
    })
}

#[derive(Clone)]
struct Piece {
    depot: usize,
    vehicle: usize,
    trips: Vec<usize>,
    start: f64,
    end: f64,
}

fn piece(p: &Problem, depot: usize, vehicle: usize, trips: Vec<usize>) -> Piece {
    let first = &p.trips[trips[0]];
    let last = &p.trips[*trips.last().unwrap()];
    let loc = p.depots[depot];
    Piece {
        depot,
        vehicle,
        start: first.start - p.travel_times[loc][first.origin],
        end: last.end + p.travel_times[last.destination][loc],
        trips,
    }
}

fn legal_piece(ty: &DutyType, piece: &Piece) -> bool {
    let span = piece.end - piece.start;
    ty.piece_min <= span && span <= ty.piece_max
}

fn legal_duty(p: &Problem, ty: &DutyType, first: &Piece, second: Option<&Piece>) -> bool {
    if ty.piece_count != 1 + usize::from(second.is_some()) || !legal_piece(ty, first) {
        return false;
    }
    let mut work = first.end - first.start + p.sign_on + p.sign_off;
    let mut end = first.end + p.sign_off;
    if let Some(b) = second {
        if first.depot != b.depot
            || (!p.changeovers && first.vehicle != b.vehicle)
            || (first.start, first.trips[0]) >= (b.start, b.trips[0])
            || b.start - first.end < ty.break_min.unwrap_or(0.)
            || !legal_piece(ty, b)
        {
            return false;
        }
        end = b.end + p.sign_off;
        work += b.end - b.start;
    }
    let start = first.start - p.sign_on;
    ty.duty_max.is_none_or(|limit| end - start <= limit)
        && ty.work_max.is_none_or(|limit| work <= limit)
        && ty.start_min.is_none_or(|limit| start >= limit)
        && ty.start_max.is_none_or(|limit| start <= limit)
        && ty.end_max.is_none_or(|limit| end <= limit)
}

fn vehicle_pieces(p: &Problem, routes: &[Route]) -> Result<Vec<Piece>, String> {
    let mut used = vec![false; p.trips.len()];
    let mut pieces = Vec::new();
    for (vehicle, route) in routes.iter().enumerate() {
        if route.depot >= p.depots.len() || route.depot != route.return_depot {
            return Err("vehicle must depart from and return to the same valid depot".into());
        }
        if route.trips.is_empty() {
            return Err("empty vehicle block".into());
        }
        for &i in &route.trips {
            let covered = used.get_mut(i).ok_or("unknown vehicle trip")?;
            if std::mem::replace(covered, true) {
                return Err("vehicle trip covered more than once".into());
            }
        }
        let mut begin = 0;
        for (i, w) in route.trips.windows(2).enumerate() {
            if arc(p, route.depot, w[0], w[1]).ok_or("incompatible vehicle connection")?
                == Arc::Long
            {
                pieces.push(piece(
                    p,
                    route.depot,
                    vehicle,
                    route.trips[begin..=i].to_vec(),
                ));
                begin = i + 1;
            }
        }
        pieces.push(piece(
            p,
            route.depot,
            vehicle,
            route.trips[begin..].to_vec(),
        ));
    }
    if used.iter().any(|&v| !v) {
        return Err("vehicle schedule leaves a trip uncovered".into());
    }
    Ok(pieces)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let pieces = vehicle_pieces(p, &s.routes)?;
    let mut starts = vec![None; p.trips.len()];
    for (k, part) in pieces.iter().enumerate() {
        starts[part.trips[0]] = Some(k);
    }
    let mut covered = vec![false; pieces.len()];
    for d in &s.duties {
        let ty = p.duty_types.get(d.duty_type).ok_or("unknown duty type")?;
        if d.pieces.len() != ty.piece_count {
            return Err("incorrect number of pieces for duty type".into());
        }
        let mut assigned = Vec::with_capacity(d.pieces.len());
        for chain in &d.pieces {
            let first = *chain.first().ok_or("empty crew piece")?;
            let k = starts
                .get(first)
                .copied()
                .flatten()
                .ok_or("crew misses vehicle relief")?;
            let part = &pieces[k];
            if part.depot != d.depot || part.trips != *chain {
                return Err("crew piece does not cover the selected vehicle tasks".into());
            }
            if std::mem::replace(&mut covered[k], true) {
                return Err("crew piece covered more than once".into());
            }
            assigned.push(part);
        }
        if !legal_duty(p, ty, assigned[0], assigned.get(1).copied()) {
            return Err("crew duty violates depot, break, span, or work rules".into());
        }
    }
    if covered.iter().any(|&v| !v) {
        return Err("vehicle piece has no crew coverage".into());
    }
    Ok((s.routes.len() + s.duties.len()) as f64)
}

fn single_type(p: &Problem, part: &Piece) -> Option<usize> {
    p.duty_types
        .iter()
        .position(|ty| legal_duty(p, ty, part, None))
}

fn pair_type(p: &Problem, first: &Piece, second: &Piece) -> Option<usize> {
    p.duty_types
        .iter()
        .position(|ty| legal_duty(p, ty, first, Some(second)))
}

fn make_duty(parts: &[Piece], i: usize, j: Option<usize>, duty_type: usize) -> Duty {
    let pieces = std::iter::once(i)
        .chain(j)
        .map(|k| parts[k].trips.clone())
        .collect();
    Duty {
        depot: parts[i].depot,
        duty_type,
        pieces,
    }
}

fn duties(p: &Problem, parts: &[Piece], budget: &mut Budget) -> Option<Vec<Duty>> {
    let n = parts.len();
    let singles: Vec<_> = parts.iter().map(|pt| single_type(p, pt)).collect();
    let mut pair = vec![vec![None; n]; n];
    let mut options = vec![Vec::new(); n];
    for i in 0..n {
        if budget.stopped() {
            return None;
        }
        for j in i + 1..n {
            let candidate = pair_type(p, &parts[i], &parts[j])
                .map(|ty| (i, j, ty))
                .or_else(|| pair_type(p, &parts[j], &parts[i]).map(|ty| (j, i, ty)));
            if let Some(entry) = candidate {
                pair[i][j] = Some(entry);
                pair[j][i] = Some(entry);
                options[i].push(j);
                options[j].push(i);
            }
        }
    }
    if n <= 10 {
        type Pair = Option<(usize, usize, usize)>;
        fn count(
            mask: usize,
            singles: &[Option<usize>],
            pair: &[Vec<Pair>],
            memo: &mut [Option<(usize, Option<usize>)>],
            budget: &mut Budget,
        ) -> usize {
            const IMPOSSIBLE: usize = usize::MAX / 2;
            if mask == 0 {
                return 0;
            }
            if let Some((cost, _)) = memo[mask] {
                return cost;
            }
            if !budget.tick() {
                return IMPOSSIBLE;
            }
            let i = mask.trailing_zeros() as usize;
            let rest = mask ^ (1 << i);
            let mut best = (IMPOSSIBLE, None);
            if singles[i].is_some() {
                best.0 = best.0.min(1 + count(rest, singles, pair, memo, budget));
            }
            for (j, edge) in pair[i].iter().enumerate() {
                if edge.is_some() && rest & (1 << j) != 0 {
                    let cost = 1 + count(rest ^ (1 << j), singles, pair, memo, budget);
                    if cost < best.0 {
                        best = (cost, Some(j));
                    }
                }
            }
            memo[mask] = Some(best);
            best.0
        }
        let mut memo = vec![None; 1 << n];
        let mut mask = memo.len() - 1;
        if count(mask, &singles, &pair, &mut memo, budget) > n {
            return None;
        }
        let mut result = Vec::new();
        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            let (_, j) = memo[mask]?;
            mask ^= 1 << i;
            if let Some(j) = j {
                let (a, b, ty) = pair[i][j]?;
                result.push(make_duty(parts, a, Some(b), ty));
                mask ^= 1 << j;
            } else {
                result.push(make_duty(parts, i, None, singles[i]?));
            }
        }
        return Some(result);
    }

    let mut assigned = vec![None; n];
    loop {
        if !budget.tick() {
            return None;
        }
        let degree = |i: usize| {
            options[i]
                .iter()
                .filter(|&&j| assigned[j].is_none())
                .count()
        };
        let next = (0..n)
            .filter(|&i| assigned[i].is_none() && degree(i) != 0)
            .min_by_key(|&i| (singles[i].is_some(), degree(i), i));
        let Some(i) = next else {
            break;
        };
        let j = options[i]
            .iter()
            .copied()
            .filter(|&j| assigned[j].is_none())
            .min_by_key(|&j| (singles[j].is_some(), degree(j), j))?;
        assigned[i] = Some(j);
        assigned[j] = Some(i);
    }
    // Reassign one existing pair if it connects two unpaired pieces.
    for i in 0..n {
        if assigned[i].is_some() {
            continue;
        }
        for &j in &options[i] {
            let Some(k) = assigned[j] else {
                continue;
            };
            if let Some(l) = options[k]
                .iter()
                .copied()
                .find(|&l| l != i && assigned[l].is_none())
            {
                assigned[i] = Some(j);
                assigned[j] = Some(i);
                assigned[k] = Some(l);
                assigned[l] = Some(k);
                break;
            }
        }
    }
    let mut result = Vec::new();
    for (i, &partner) in assigned.iter().enumerate() {
        match partner {
            Some(j) if i < j => {
                let (a, b, ty) = pair[i][j]?;
                result.push(make_duty(parts, a, Some(b), ty));
            }
            Some(_) => {}
            None => result.push(make_duty(parts, i, None, singles[i]?)),
        }
    }
    Some(result)
}

fn remember(
    p: &Problem,
    routes: Vec<Route>,
    best: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
) {
    if let Ok(parts) = vehicle_pieces(p, &routes) {
        if let Some(duties) = duties(p, &parts, budget) {
            let s = Solution { routes, duties };
            if let Ok(cost) = check(p, &s) {
                if best.as_ref().is_none_or(|(old, _)| cost < *old) {
                    budget.record(cost);
                    *best = Some((cost, s));
                }
            }
        }
    }
}

fn connect_pieces(p: &Problem, parts: &[Piece], budget: &mut Budget) -> Option<Vec<Route>> {
    let mut adj = vec![Vec::new(); parts.len()];
    for (i, part) in parts.iter().enumerate() {
        let last = *part.trips.last().unwrap();
        for (j, next) in parts.iter().enumerate() {
            if part.depot == next.depot
                && arc(p, part.depot, last, next.trips[0]) == Some(Arc::Long)
            {
                adj[i].push(j);
            }
        }
    }
    let chains = path_cover(&adj, budget)?;
    Some(
        chains
            .into_iter()
            .map(|chain| {
                let depot = parts[chain[0]].depot;
                let trips = chain
                    .into_iter()
                    .flat_map(|i| parts[i].trips.iter().copied())
                    .collect();
                Route {
                    depot,
                    return_depot: depot,
                    trips,
                }
            })
            .collect(),
    )
}

fn pieces_for_depots(
    p: &Problem,
    choices: &[usize],
    variant: usize,
    budget: &mut Budget,
) -> Vec<Piece> {
    let mut parts: Vec<_> = choices
        .iter()
        .enumerate()
        .map(|(i, &d)| piece(p, d, i, vec![i]))
        .collect();
    if variant == 0 {
        return parts;
    }
    loop {
        if !budget.tick() {
            break;
        }
        let mut best: Option<(f64, usize, usize, Piece)> = None;
        for (i, a) in parts.iter().enumerate() {
            let last = *a.trips.last().unwrap();
            for (j, b) in parts.iter().enumerate() {
                if a.depot != b.depot || arc(p, a.depot, last, b.trips[0]) != Some(Arc::Short) {
                    continue;
                }
                let span = b.end - a.start;
                if !p
                    .duty_types
                    .iter()
                    .any(|ty| ty.piece_min <= span && span <= ty.piece_max)
                {
                    continue;
                }
                let merged = Piece {
                    depot: a.depot,
                    vehicle: a.vehicle,
                    start: a.start,
                    end: b.end,
                    trips: a.trips.iter().chain(&b.trips).copied().collect(),
                };
                if single_type(p, &merged).is_none() {
                    continue;
                }
                let score = match variant {
                    1 => span,
                    2 => p.trips[b.trips[0]].start - p.trips[last].end,
                    3 => a.end - b.start,
                    _ => -span,
                };
                if best.as_ref().is_none_or(|(value, ..)| score < *value) {
                    best = Some((score, i, j, merged));
                }
            }
        }
        let Some((_, i, j, merged)) = best else {
            break;
        };
        parts[i] = merged;
        parts.remove(j);
    }
    parts
}

fn exhaustive(p: &Problem, best: &mut Option<(f64, Solution)>, budget: &mut Budget) {
    struct Search<'a> {
        p: &'a Problem,
        next: Vec<usize>,
        routes: Vec<Route>,
        best: &'a mut Option<(f64, Solution)>,
        budget: &'a mut Budget,
    }
    impl Search<'_> {
        fn partition(&mut self, used: usize) {
            if !self.budget.tick() {
                return;
            }
            let Some(first) = self.next.iter().copied().find(|&i| used & (1 << i) == 0) else {
                remember(self.p, self.routes.clone(), self.best, self.budget);
                return;
            };
            for depot in 0..self.p.depots.len() {
                self.extend(depot, used | (1 << first), &mut vec![first]);
            }
        }

        fn extend(&mut self, depot: usize, used: usize, path: &mut Vec<usize>) {
            if !self.budget.tick() {
                return;
            }
            self.routes.push(Route {
                depot,
                return_depot: depot,
                trips: path.clone(),
            });
            self.partition(used);
            self.routes.pop();
            let last = *path.last().unwrap();
            for j in 0..self.p.trips.len() {
                if used & (1 << j) == 0 && arc(self.p, depot, last, j).is_some() {
                    path.push(j);
                    self.extend(depot, used | (1 << j), path);
                    path.pop();
                }
            }
        }
    }
    let mut next: Vec<_> = (0..p.trips.len()).collect();
    next.sort_by(|&i, &j| {
        p.trips[i]
            .start
            .partial_cmp(&p.trips[j].start)
            .unwrap()
            .then(i.cmp(&j))
    });
    Search {
        p,
        next,
        routes: Vec::new(),
        best,
        budget,
    }
    .partition(0);
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let mut best = start
        .map(|s| check(p, s).map(|v| (v, s.clone())))
        .transpose()?;
    let closest: Vec<_> = (0..p.trips.len())
        .map(|i| {
            (0..p.depots.len())
                .map(|d| {
                    let part = piece(p, d, i, vec![i]);
                    (d, single_type(p, &part).is_none(), part.end - part.start)
                })
                .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
                .unwrap()
                .0
        })
        .collect();
    let choices =
        std::iter::once(closest).chain((0..p.depots.len()).map(|d| vec![d; p.trips.len()]));
    for assignment in choices {
        for variant in 0..=4 {
            if budget.stopped() || (budget.construct_only() && best.is_some()) {
                return Ok(best.map(|(_, s)| s));
            }
            let parts = pieces_for_depots(p, &assignment, variant, budget);
            if let Some(routes) = connect_pieces(p, &parts, budget) {
                remember(p, routes, &mut best, budget);
            }
        }
    }
    #[cfg(feature = "vehicle-crew-search")]
    if !budget.construct_only()
        && !budget.stopped()
        && p.changeovers
        && (1..=u128::BITS as usize).contains(&p.trips.len())
        && search::improve(p, &mut best, budget).is_some()
    {
        return Ok(best.map(|(_, s)| s));
    }
    if p.trips.len() <= 6 {
        exhaustive(p, &mut best, budget);
    }
    Ok(best.map(|(_, s)| s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Problem {
        Problem {
            trips: vec![
                Trip {
                    start: 60.,
                    end: 75.,
                    origin: 1,
                    destination: 2,
                },
                Trip {
                    start: 75.,
                    end: 90.,
                    origin: 2,
                    destination: 1,
                },
                Trip {
                    start: 130.,
                    end: 148.,
                    origin: 1,
                    destination: 1,
                },
            ],
            depots: vec![0],
            travel_times: vec![vec![0., 6., 8.], vec![6., 0., 4.], vec![8., 4., 0.]],
            duty_types: vec![
                DutyType {
                    piece_count: 1,
                    piece_min: 15.,
                    piece_max: 55.,
                    break_min: None,
                    duty_max: None,
                    work_max: None,
                    start_min: None,
                    start_max: None,
                    end_max: None,
                },
                DutyType {
                    piece_count: 2,
                    piece_min: 15.,
                    piece_max: 55.,
                    break_min: Some(20.),
                    duty_max: Some(115.),
                    work_max: Some(85.),
                    start_min: Some(49.),
                    start_max: Some(49.),
                    end_max: Some(158.),
                },
            ],
            sign_on: 5.,
            sign_off: 4.,
            changeovers: true,
        }
    }

    fn route(trips: Vec<usize>) -> Route {
        Route {
            depot: 0,
            return_depot: 0,
            trips,
        }
    }

    fn duty(duty_type: usize, pieces: Vec<Vec<usize>>) -> Duty {
        Duty {
            depot: 0,
            duty_type,
            pieces,
        }
    }

    #[test]
    fn checks_vehicle_relief_and_duty_constraints_jointly() {
        let mut p = sample();
        validate(&p).unwrap();
        let valid = Solution {
            routes: vec![route(vec![0, 1, 2])],
            duties: vec![duty(1, vec![vec![0, 1], vec![2]])],
        };
        assert_eq!(check(&p, &valid), Ok(2.));
        let mut missed = valid.clone();
        missed.duties = vec![duty(0, vec![vec![0]]), duty(1, vec![vec![1], vec![2]])];
        assert!(check(&p, &missed).is_err());
        let mut changeover = valid.clone();
        changeover.routes = vec![route(vec![0, 1]), route(vec![2])];
        assert_eq!(check(&p, &changeover), Ok(3.));
        p.changeovers = false;
        assert!(check(&p, &changeover).unwrap_err().contains("work rules"));
        p.duty_types[1].break_min = Some(29.);
        assert!(check(&p, &valid).unwrap_err().contains("work rules"));
    }

    #[cfg(feature = "vehicle-crew-search")]
    fn paired_pieces() -> (Problem, Solution) {
        let mut p = sample();
        p.trips.clear();
        p.sign_on = 0.;
        p.sign_off = 0.;
        p.duty_types = vec![DutyType {
            piece_count: 2,
            piece_min: 40.,
            piece_max: 45.,
            break_min: Some(12.),
            duty_max: Some(100.),
            work_max: Some(90.),
            start_min: None,
            start_max: None,
            end_max: None,
        }];
        for k in 0..4 {
            let start = 60. + 55. * k as f64;
            p.trips.extend([
                Trip {
                    start,
                    end: start + 15.,
                    origin: 1,
                    destination: 2,
                },
                Trip {
                    start: start + 15.,
                    end: start + 30.,
                    origin: 2,
                    destination: 1,
                },
            ]);
        }
        let warm = Solution {
            routes: vec![route(vec![0, 1, 2, 3]), route(vec![4, 5, 6, 7])],
            duties: vec![
                duty(0, vec![vec![0, 1], vec![2, 3]]),
                duty(0, vec![vec![4, 5], vec![6, 7]]),
            ],
        };
        (p, warm)
    }

    #[cfg(feature = "vehicle-crew-search")]
    #[test]
    fn joint_search_covers_pieces_that_are_legal_only_in_pairs() {
        let (p, warm) = paired_pieces();
        assert_eq!(check(&p, &warm), Ok(4.));
        let mut fingerprints = Vec::new();
        for start in [None, None, Some(&warm)] {
            let mut budget = Budget::new(5., 50_000, 17);
            let solution = solve(&p, start, &mut budget).unwrap().unwrap();
            // Four forced pieces require two duties and can share one vehicle.
            assert_eq!(check(&p, &solution), Ok(3.));
            fingerprints.push((budget.moves(), budget.trace_hash()));
        }
        assert_eq!(fingerprints[0], fingerprints[1]);
    }

    #[cfg(feature = "vehicle-crew-search")]
    #[test]
    fn joint_search_matches_vehicle_enumeration_with_multiple_depots() {
        for spacing in [14., 18., 26.] {
            for break_min in [0., 13., 25.] {
                let mut p = sample();
                p.depots.push(2);
                p.duty_types[1].break_min = Some(break_min);
                p.duty_types[1].start_min = None;
                p.duty_types[1].start_max = None;
                p.duty_types[1].end_max = None;
                p.trips = (0..6)
                    .map(|i| {
                        let start = 60. + spacing * i as f64 + (i % 3) as f64;
                        Trip {
                            start,
                            end: start + 12. + (i % 2) as f64,
                            origin: 1 + i % 2,
                            destination: 2 - i % 2,
                        }
                    })
                    .collect();
                p.trips.rotate_left(2);
                let mut reference = None;
                exhaustive(&p, &mut reference, &mut Budget::new(5., 250_000, 17));
                let mut best = None;
                search::improve(&p, &mut best, &mut Budget::new(5., 250_000, 17)).unwrap();
                assert_eq!(best.map(|(cost, _)| cost), reference.map(|(cost, _)| cost));
            }
        }
    }

    #[cfg(feature = "vehicle-crew-search")]
    #[test]
    fn joint_search_respects_construction_and_budget_limits() {
        let (p, warm) = paired_pieces();
        let mut construct = Budget::new(5., 50_000, 17).construction();
        assert!(solve(&p, None, &mut construct).unwrap().is_none());
        let invalid = Solution {
            routes: Vec::new(),
            duties: Vec::new(),
        };
        assert!(solve(&p, Some(&invalid), &mut Budget::new(0., 0, 17)).is_err());
        let cancellation = crate::budget::Cancellation::default();
        cancellation.cancel();
        for mut budget in [
            Budget::new(5., 1, 17),
            Budget::new(0., 50_000, 17),
            Budget::new(5., 50_000, 17).with_cancellation(cancellation),
        ] {
            let solution = solve(&p, Some(&warm), &mut budget).unwrap().unwrap();
            assert_eq!(check(&p, &solution), Ok(4.));
            assert!(budget.stopped());
            assert!(budget.moves() <= 1);
        }
    }

    #[test]
    fn matches_exhaustive_three_trip_reference() {
        let vehicle_partitions = [
            vec![vec![0, 1, 2]],
            vec![vec![0, 1], vec![2]],
            vec![vec![0, 2], vec![1]],
            vec![vec![0], vec![1, 2]],
            vec![vec![0], vec![1], vec![2]],
        ];
        for break_min in [0., 20., 29., 100.] {
            for gap in [33., 35., 75., 115.] {
                for changeovers in [false, true] {
                    let mut p = sample();
                    p.trips[2].start = 75. + gap;
                    p.trips[2].end = p.trips[2].start + 18.;
                    p.changeovers = changeovers;
                    p.duty_types[1].break_min = Some(break_min);
                    let mut reference = f64::INFINITY;
                    for partition in &vehicle_partitions {
                        let routes: Vec<_> = partition.iter().cloned().map(route).collect();
                        let Ok(pieces) = vehicle_pieces(&p, &routes) else {
                            continue;
                        };
                        let mut s = Solution {
                            routes,
                            duties: pieces
                                .iter()
                                .map(|p| duty(0, vec![p.trips.clone()]))
                                .collect(),
                        };
                        if let Ok(cost) = check(&p, &s) {
                            reference = reference.min(cost);
                        }
                        // With at most three pieces, there can be at most one pair.
                        for (i, a) in pieces.iter().enumerate() {
                            for (j, b) in pieces.iter().enumerate() {
                                if i == j {
                                    continue;
                                }
                                s.duties = vec![duty(1, vec![a.trips.clone(), b.trips.clone()])];
                                s.duties.extend(
                                    pieces
                                        .iter()
                                        .enumerate()
                                        .filter(|(k, _)| *k != i && *k != j)
                                        .map(|(_, p)| duty(0, vec![p.trips.clone()])),
                                );
                                if let Ok(cost) = check(&p, &s) {
                                    reference = reference.min(cost);
                                }
                            }
                        }
                    }
                    let result = solve(&p, None, &mut Budget::new(1., 100_000, 7))
                        .unwrap()
                        .unwrap();
                    assert_eq!(check(&p, &result), Ok(reference));
                }
            }
        }
    }
}
