//! Joint depot and crew selection with an optimal vehicle cover at each leaf.
use super::{
    arc, check, connect_pieces, pair_type, path_cover, piece, single_type, Arc, Budget, Duty,
    Piece, Problem, Solution,
};
use std::collections::HashMap;

const MAX_PARTS: usize = 4096;
const MAX_DUTIES: usize = 65_536;
const IMPOSSIBLE: usize = usize::MAX / 2;
const MAX_MEMO: usize = 1 << 20;

type Trips = u128;

fn bit(trip: usize) -> Trips {
    1 << trip
}

fn trips(mut mask: Trips) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let i = mask.trailing_zeros() as usize;
        mask ^= bit(i);
        Some(i)
    })
}

struct Part {
    piece: Piece,
    mask: Trips,
}

struct Column {
    mask: Trips,
    first: usize,
    second: Option<usize>,
    duty_type: usize,
}

struct Catalogue {
    parts: Vec<Part>,
    duties: Vec<Column>,
}

struct PartBuilder<'a> {
    problem: &'a Problem,
    depot: usize,
    short: &'a [Vec<usize>],
    piece_max: f64,
    parts: &'a mut Vec<Part>,
    budget: &'a mut Budget,
    poll: u8,
}

impl PartBuilder<'_> {
    fn extend(&mut self, path: &mut Vec<usize>, mask: Trips, start: f64) -> Option<()> {
        if !self.budget.tick_small(&mut self.poll) {
            return None;
        }
        let last = *path.last()?;
        // The trip end is a lower bound on this piece's eventual pull-in time.
        if self.problem.trips[last].end - start > self.piece_max {
            return Some(());
        }
        let part = piece(self.problem, self.depot, 0, path.clone());
        if self
            .problem
            .duty_types
            .iter()
            .any(|ty| super::legal_piece(ty, &part))
        {
            if self.parts.len() == MAX_PARTS {
                return None;
            }
            self.parts.push(Part { piece: part, mask });
        }
        for &next in &self.short[last] {
            path.push(next);
            self.extend(path, mask | bit(next), start)?;
            path.pop();
        }
        Some(())
    }
}

impl Catalogue {
    fn build(problem: &Problem, budget: &mut Budget) -> Option<Self> {
        let n = problem.trips.len();
        let piece_max = problem
            .duty_types
            .iter()
            .map(|ty| ty.piece_max)
            .fold(0., f64::max);
        let mut parts = Vec::new();
        let mut duties = Vec::new();
        let mut poll = 0;
        for (depot, &home) in problem.depots.iter().enumerate() {
            let offset = parts.len();
            let mut short = vec![Vec::new(); n];
            for (i, row) in short.iter_mut().enumerate() {
                if !budget.tick_small(&mut poll) {
                    return None;
                }
                row.extend((0..n).filter(|&j| arc(problem, depot, i, j) == Some(Arc::Short)));
            }
            let mut builder = PartBuilder {
                problem,
                depot,
                short: &short,
                piece_max,
                parts: &mut parts,
                budget,
                poll: 0,
            };
            for (i, trip) in problem.trips.iter().enumerate() {
                let start = trip.start - problem.travel_times[home][trip.origin];
                builder.extend(&mut vec![i], bit(i), start)?;
            }
            let pairs = problem.duty_types.iter().any(|ty| ty.piece_count == 2);
            for i in offset..parts.len() {
                if !budget.tick_small(&mut poll) {
                    return None;
                }
                let a = &parts[i];
                if let Some(duty_type) = single_type(problem, &a.piece) {
                    duties.push(Column {
                        mask: a.mask,
                        first: i,
                        second: None,
                        duty_type,
                    });
                }
                if !pairs {
                    continue;
                }
                if duties.len() >= MAX_DUTIES {
                    return None;
                }
                for (j, b) in parts.iter().enumerate().skip(offset) {
                    if !budget.tick_small(&mut poll) {
                        return None;
                    }
                    if a.mask & b.mask == 0 {
                        if let Some(duty_type) = pair_type(problem, &a.piece, &b.piece) {
                            if duties.len() == MAX_DUTIES {
                                return None;
                            }
                            duties.push(Column {
                                mask: a.mask | b.mask,
                                first: i,
                                second: Some(j),
                                duty_type,
                            });
                        }
                    }
                }
            }
        }
        Some(Self { parts, duties })
    }
}

struct CrewBound {
    pivot_order: Vec<usize>,
    masks: Vec<Vec<Trips>>,
    max_cover: usize,
    memo: HashMap<Trips, usize>,
}

impl CrewBound {
    fn pivot(&self, mask: Trips) -> Option<usize> {
        self.pivot_order
            .iter()
            .copied()
            .find(|&i| mask & bit(i) != 0)
    }

    // Project away depot and piece choices. This is the exact minimum number
    // of duties on the remaining trips, without any vehicle constraints.
    fn minimum(&mut self, mask: Trips, budget: &mut Budget, poll: &mut u8) -> Option<usize> {
        let Some(i) = self.pivot(mask) else {
            return Some(0);
        };
        if let Some(&known) = self.memo.get(&mask) {
            return Some(known);
        }
        let floor = (mask.count_ones() as usize).div_ceil(self.max_cover);
        let mut best = IMPOSSIBLE;
        for j in 0..self.masks[i].len() {
            if !budget.tick_small(poll) {
                return None;
            }
            let cover = self.masks[i][j];
            if cover & mask != cover {
                continue;
            }
            let rest = mask ^ cover;
            if 1 + (rest.count_ones() as usize).div_ceil(self.max_cover) >= best {
                continue;
            }
            best = best.min(1 + self.minimum(rest, budget, poll)?);
            if best == floor {
                break;
            }
        }
        if self.memo.len() >= MAX_MEMO {
            self.memo.clear();
        }
        self.memo.insert(mask, best);
        Some(best)
    }
}

struct Search<'a> {
    problem: &'a Problem,
    catalogue: Catalogue,
    by_trip: Vec<Vec<usize>>,
    crew: CrewBound,
    min_vehicles: usize,
    lower_bound: usize,
    chosen: Vec<usize>,
    best: &'a mut Option<(f64, Solution)>,
    budget: &'a mut Budget,
    poll: u8,
}

impl Search<'_> {
    fn incumbent(&self) -> usize {
        self.best
            .as_ref()
            .map_or(IMPOSSIBLE, |(cost, _)| *cost as usize)
    }

    fn branch(&mut self, mask: Trips) -> Option<()> {
        if !self.budget.tick_small(&mut self.poll) {
            return None;
        }
        let duties = self.crew.minimum(mask, self.budget, &mut self.poll)?;
        if self.chosen.len() + duties + self.min_vehicles >= self.incumbent() {
            return Some(());
        }
        let Some(i) = self.crew.pivot(mask) else {
            return self.candidate();
        };
        for j in 0..self.by_trip[i].len() {
            if self.incumbent() == self.lower_bound {
                break;
            }
            if !self.budget.tick_small(&mut self.poll) {
                return None;
            }
            let col = self.by_trip[i][j];
            let covered = self.catalogue.duties[col].mask;
            if covered & mask == covered {
                self.chosen.push(col);
                let result = self.branch(mask ^ covered);
                self.chosen.pop();
                result?;
            }
        }
        Some(())
    }

    fn candidate(&mut self) -> Option<()> {
        let mut parts = Vec::new();
        let mut duties = Vec::new();
        for &i in &self.chosen {
            let col = &self.catalogue.duties[i];
            let first = &self.catalogue.parts[col.first].piece;
            let mut pieces = Vec::new();
            for id in std::iter::once(col.first).chain(col.second) {
                let part = &self.catalogue.parts[id].piece;
                parts.push(part.clone());
                pieces.push(part.trips.clone());
            }
            duties.push(Duty {
                depot: first.depot,
                duty_type: col.duty_type,
                pieces,
            });
        }
        let routes = connect_pieces(self.problem, &parts, self.budget)?;
        let solution = Solution { routes, duties };
        if solution.routes.len() + solution.duties.len() < self.incumbent() {
            if let Ok(cost) = check(self.problem, &solution) {
                self.budget.record(cost);
                *self.best = Some((cost, solution));
            }
        }
        Some(())
    }
}

pub(super) fn improve(
    problem: &Problem,
    best: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
) -> Option<()> {
    let n = problem.trips.len();
    let catalogue = Catalogue::build(problem, budget)?;
    let max_cover = catalogue
        .duties
        .iter()
        .map(|col| col.mask.count_ones())
        .max()? as usize;
    let mut by_trip = vec![Vec::new(); n];
    let mut poll = 0;
    for (i, col) in catalogue.duties.iter().enumerate() {
        if !budget.tick_small(&mut poll) {
            return None;
        }
        for k in trips(col.mask) {
            by_trip[k].push(i);
        }
    }
    let mut masks = Vec::with_capacity(n);
    for row in &mut by_trip {
        if !budget.tick_small(&mut poll) {
            return None;
        }
        let occupation = |col: &Column| {
            std::iter::once(col.first)
                .chain(col.second)
                .map(|i| {
                    let part = &catalogue.parts[i].piece;
                    part.end - part.start
                })
                .sum::<f64>()
        };
        // A shorter occupation leaves more room for vehicle links around a duty.
        row.sort_unstable_by(|&i, &j| {
            let a = &catalogue.duties[i];
            let b = &catalogue.duties[j];
            b.mask
                .count_ones()
                .cmp(&a.mask.count_ones())
                .then_with(|| occupation(a).total_cmp(&occupation(b)))
                .then_with(|| i.cmp(&j))
        });
        let mut candidates: Vec<_> = row.iter().map(|&i| catalogue.duties[i].mask).collect();
        candidates.sort_unstable_by_key(|&mask| (std::cmp::Reverse(mask.count_ones()), mask));
        candidates.dedup();
        masks.push(candidates);
    }
    let mut pivot_order: Vec<_> = (0..n).collect();
    pivot_order.sort_by_key(|&i| (masks[i].len(), i));
    let mut crew = CrewBound {
        pivot_order,
        masks,
        max_cover,
        memo: HashMap::new(),
    };
    let mut relaxed = vec![Vec::new(); n];
    for (i, row) in relaxed.iter_mut().enumerate() {
        if !budget.tick_small(&mut poll) {
            return None;
        }
        row.extend((0..n).filter(|&j| arc(problem, 0, i, j).is_some()));
    }
    // Every feasible vehicle block is a path in this graph, which relaxes depot
    // consistency and the split between short and long connections.
    let min_vehicles = path_cover(&relaxed, budget)?.len();
    let full = Trips::MAX >> (Trips::BITS as usize - n);
    let min_crew = crew.minimum(full, budget, &mut poll)?;
    Search {
        problem,
        catalogue,
        by_trip,
        crew,
        min_vehicles,
        lower_bound: min_vehicles + min_crew,
        chosen: Vec::new(),
        best,
        budget,
        poll: 0,
    }
    .branch(full)
}
