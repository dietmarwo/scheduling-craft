use super::{
    check, finish_cost, handling, random, Budget, Call, Occupation, Problem, Route, Solution, Visit,
};

#[path = "linear.rs"]
mod linear;
use linear::{Row, Tableau};
#[path = "polish.rs"]
mod polish;

const GEOMETRY_EPS: f64 = 2e-9;
const VALUE_EPS: f64 = 1e-7;
const MAX_VISITS: usize = 48;
const ORIGINAL_DENSE_VISITS: usize = 40;
const EXTENDED_DENSE_NODES: u64 = 16_384;
const MAX_COLUMNS: usize = 300;
const MAX_REPAIR_CALLS: usize = 24;
const MAX_REPAIR_FIXED: usize = 192;
const LARGE_REPAIR_ATTEMPTS: usize = 12;
const MAX_DEPTH: usize = 180;
const TABLEAU_MEMORY_LIMIT: usize = 32 * 1024 * 1024;

#[derive(Clone)]
struct Expression {
    terms: Vec<(usize, f64)>,
    base: f64,
}

impl Expression {
    fn value(&self, values: &[f64]) -> f64 {
        self.base + self.terms.iter().map(|&(i, a)| a * values[i]).sum::<f64>()
    }

    fn minus(&self, other: &Self) -> Row {
        let mut terms = self.terms.clone();
        terms.extend(other.terms.iter().map(|&(i, a)| (i, -a)));
        (terms, other.base - self.base)
    }
}

struct Rectangle {
    length: f64,
    max_left: f64,
    max_start: f64,
    left: Expression,
    right: Expression,
    start: Expression,
    end: Expression,
    fixed: bool,
}

impl Rectangle {
    fn new(
        length: f64,
        max_left: f64,
        left: Expression,
        start: Expression,
        end: Expression,
        fixed: bool,
    ) -> Self {
        let mut right = left.clone();
        right.base += length;
        Self {
            length,
            max_left,
            max_start: if fixed { start.base } else { f64::INFINITY },
            left,
            right,
            start,
            end,
            fixed,
        }
    }

    fn fixed(r: &Occupation) -> Self {
        Self::new(
            r.length,
            r.position,
            constant(r.position),
            constant(r.start),
            constant(r.end()),
            true,
        )
    }
}

struct VisitVars {
    port: usize,
    rectangle: usize,
    displacement: Option<usize>,
}

struct Leg {
    weights: Vec<usize>,
    ship: usize,
    leg: usize,
}

fn constant(base: f64) -> Expression {
    Expression {
        base,
        terms: Vec::new(),
    }
}

#[derive(Default)]
struct Model {
    columns: Vec<f64>,
    rows: Vec<Row>,
    base: f64,
    rectangles: Vec<Vec<Rectangle>>,
    visits: Vec<Vec<VisitVars>>,
    legs: Vec<Leg>,
    penalties: Vec<(usize, Expression, f64)>,
}

impl Model {
    fn var(&mut self) -> usize {
        self.columns.push(0.);
        self.columns.len() - 1
    }

    fn cost(&mut self, expression: &Expression, weight: f64) {
        self.base += expression.base * weight;
        for &(i, coefficient) in &expression.terms {
            self.columns[i] -= coefficient * weight;
        }
    }

    fn penalty(&mut self, end: &Expression, threshold: f64, weight: f64) {
        if weight > 0. {
            let slack = self.var();
            self.rows.push(end.minus(&Expression {
                terms: vec![(slack, 1.)],
                base: threshold,
            }));
            self.columns[slack] = -weight;
            self.penalties.push((slack, end.clone(), threshold));
        }
    }

    fn build(problem: &Problem, upper: Option<f64>, budget: &Budget) -> Option<Self> {
        let mut model = Self {
            rectangles: problem
                .ports
                .iter()
                .map(|p| p.fixed.iter().map(Rectangle::fixed).collect())
                .collect(),
            ..Self::default()
        };
        for (ship_index, ship) in problem.ships.iter().enumerate() {
            let mut route = Vec::new();
            let mut previous_end: Option<Expression> = None;
            let shortest_sail: Vec<_> = ship
                .sailing
                .iter()
                .map(|options| {
                    options
                        .iter()
                        .map(|option| option.duration)
                        .fold(f64::INFINITY, f64::min)
                })
                .collect();
            let minimum_duration: Vec<_> = ship
                .calls
                .iter()
                .map(|&call| {
                    let rightmost = problem.ports[call.port].length - ship.length;
                    handling(problem, call, call.ideal_position.min(rightmost))
                })
                .collect();
            let mut latest_end = vec![f64::INFINITY; ship.calls.len()];
            if let Some(upper) = upper {
                for (index, call) in ship.calls.iter().enumerate().rev() {
                    for (threshold, weight) in [
                        (call.expected_finish, problem.delay_weight),
                        (call.latest_finish, problem.late_weight),
                    ] {
                        if weight > 0. {
                            latest_end[index] = latest_end[index].min(threshold + upper / weight);
                        }
                    }
                    if index + 1 < ship.calls.len() {
                        latest_end[index] = latest_end[index].min(
                            latest_end[index + 1]
                                - minimum_duration[index + 1]
                                - shortest_sail[index],
                        );
                    }
                }
            }
            let mut earliest_end = 0_f64;
            for (index, call) in ship.calls.iter().enumerate() {
                if budget.interrupted() || model.columns.len() >= MAX_COLUMNS {
                    return None;
                }
                let rightmost = problem.ports[call.port].length - ship.length;
                let position = model.var();
                let earliest = if index == 0 {
                    call.earliest
                } else {
                    call.earliest.max(earliest_end + shortest_sail[index - 1])
                };
                earliest_end = earliest + minimum_duration[index];
                if !earliest_end.is_finite() {
                    return None;
                }
                let cap = latest_end[index];
                let finite_cap = cap.is_finite() && cap.abs() <= 1e8;
                let margin = 1e-8
                    * ship.calls.len() as f64
                    * (1. + earliest.abs().max(if finite_cap { cap.abs() } else { 0. }));
                // Nonnegative objective terms bound the finish independently.
                // The remaining handling allowance bounds absolute displacement.
                let (position_min, position_max) = if finite_cap && problem.position_factor > 0. {
                    let reach = (((cap + margin - earliest) / call.minimum_handling - 1.)
                        / problem.position_factor)
                        .max(0.);
                    (
                        (call.ideal_position - reach).clamp(0., rightmost),
                        (call.ideal_position + reach).clamp(0., rightmost),
                    )
                } else {
                    (0., rightmost)
                };
                let left = Expression {
                    terms: vec![(position, 1.)],
                    base: position_min,
                };
                model
                    .rows
                    .push((vec![(position, 1.)], position_max - position_min));
                let start = Expression {
                    terms: vec![(model.var(), 1.)],
                    base: (earliest - margin).max(call.earliest),
                };
                let mut duration = constant(call.minimum_handling);
                let slope = call.minimum_handling * problem.position_factor;
                let displacement = (slope > 0.).then(|| model.var());
                if let Some(displacement) = displacement {
                    duration.terms.push((displacement, slope));
                    model.rows.push((
                        vec![(position, 1.), (displacement, -1.)],
                        call.ideal_position - position_min,
                    ));
                    model.rows.push((
                        vec![(position, -1.), (displacement, -1.)],
                        position_min - call.ideal_position,
                    ));
                    let max_dist = call
                        .ideal_position
                        .max((rightmost - call.ideal_position).abs());
                    model.rows.push((vec![(displacement, 1.)], max_dist));
                }
                let mut end = start.clone();
                end.terms.extend_from_slice(&duration.terms);
                end.base += duration.base;
                if finite_cap {
                    model.rows.push(end.minus(&constant(cap + margin)));
                }
                model.cost(&duration, problem.handling_weight);
                model.penalty(&end, call.expected_finish, problem.delay_weight);
                model.penalty(&end, call.latest_finish, problem.late_weight);
                if let Some(mut arrival) = previous_end {
                    let options = &ship.sailing[index - 1];
                    if options.len() > MAX_COLUMNS.saturating_sub(model.columns.len()) {
                        return None;
                    }
                    let reference = options[0];
                    let mut fuel = constant(reference.cost);
                    arrival.base += reference.duration;
                    let mut weights = Vec::new();
                    for option in &options[1..] {
                        let variable = model.var();
                        weights.push(variable);
                        fuel.terms.push((variable, option.cost - reference.cost));
                        arrival
                            .terms
                            .push((variable, option.duration - reference.duration));
                    }
                    if !weights.is_empty() {
                        model
                            .rows
                            .push((weights.iter().map(|&i| (i, 1.)).collect(), 1.));
                        model.legs.push(Leg {
                            weights,
                            ship: ship_index,
                            leg: index - 1,
                        });
                    }
                    let waiting = arrival.minus(&start);
                    model.cost(
                        &Expression {
                            terms: waiting.0.iter().map(|&(i, a)| (i, -a)).collect(),
                            base: waiting.1,
                        },
                        problem.waiting_weight,
                    );
                    model.rows.push(waiting);
                    model.cost(&fuel, 1.);
                }
                let port = &mut model.rectangles[call.port];
                route.push(VisitVars {
                    port: call.port,
                    rectangle: port.len(),
                    displacement,
                });
                let mut rectangle =
                    Rectangle::new(ship.length, position_max, left, start, end.clone(), false);
                if finite_cap {
                    rectangle.max_start = cap + margin - minimum_duration[index];
                }
                port.push(rectangle);
                previous_end = Some(end);
            }
            model.visits.push(route);
        }
        // Avoid numerically extreme tableaux. The original constructor/search
        // remains available for inputs outside this relaxation's range.
        let acceptable = |x: f64| x.is_finite() && x.abs() <= 1e8;
        (model.columns.len() <= MAX_COLUMNS
            && acceptable(model.base)
            && model.columns.iter().all(|&x| acceptable(x))
            && model
                .rows
                .iter()
                .all(|(terms, b)| acceptable(*b) && terms.iter().all(|&(_, a)| acceptable(a))))
        .then_some(model)
    }

    fn overlap(&self, values: &[f64]) -> Option<Vec<Row>> {
        let mut conflict = None;
        let mut worst = 0.;
        for rectangles in &self.rectangles {
            let coordinates: Vec<_> = rectangles
                .iter()
                .map(|r| {
                    [
                        r.left.value(values),
                        r.right.value(values),
                        r.start.value(values),
                        r.end.value(values),
                    ]
                })
                .collect();
            let fixed = rectangles.partition_point(|rectangle| rectangle.fixed);
            for (i, a) in rectangles.iter().enumerate() {
                for (j, b) in rectangles.iter().enumerate().skip((i + 1).max(fixed)) {
                    let [ax, ar, at, ae] = coordinates[i];
                    let [bx, br, bt, be] = coordinates[j];
                    let gaps = [ar - bx, br - ax, ae - bt, be - at];
                    if gaps.iter().any(|g| *g <= GEOMETRY_EPS) {
                        continue;
                    }
                    let possible = [
                        a.right.base <= b.max_left + GEOMETRY_EPS,
                        b.right.base <= a.max_left + GEOMETRY_EPS,
                        a.end.base <= b.max_start + GEOMETRY_EPS,
                        b.end.base <= a.max_start + GEOMETRY_EPS,
                    ];
                    let severity = gaps[2].min(gaps[3])
                        * if possible[0] || possible[1] {
                            gaps[0].min(gaps[1]) / a.length.min(b.length)
                        } else {
                            2.
                        };
                    if severity > worst {
                        conflict = Some((a, b, gaps, possible));
                        worst = severity;
                    }
                }
            }
        }
        let (a, b, gaps, possible) = conflict?;
        let axes = [
            (&a.right, &b.left),
            (&b.right, &a.left),
            (&a.end, &b.start),
            (&b.end, &a.start),
        ];
        let mut orientations: Vec<_> = axes
            .into_iter()
            .zip(gaps)
            .zip(possible)
            .filter(|(_, feasible)| *feasible)
            .map(|(((from, to), gap), _)| (gap, from.minus(to)))
            .collect();
        orientations.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(orientations.into_iter().map(|(_, row)| row).collect())
    }

    fn sailing(&self, values: &[f64]) -> (Option<Vec<Row>>, Vec<Vec<usize>>) {
        let mut speeds: Vec<_> = self.visits.iter().map(|r| vec![0; r.len() - 1]).collect();
        let mut fractional = None;
        let mut most_fractional = GEOMETRY_EPS;
        for leg in &self.legs {
            let reference = 1. - leg.weights.iter().map(|&v| values[v]).sum::<f64>();
            let options = std::iter::once((0, reference)).chain(
                leg.weights
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| (i + 1, values[v])),
            );
            for (speed, weight) in options {
                if weight >= 1. - GEOMETRY_EPS {
                    speeds[leg.ship][leg.leg] = speed;
                    break;
                }
                let fraction = weight.min(1. - weight);
                if fraction > most_fractional {
                    fractional = Some((leg, speed, weight));
                    most_fractional = fraction;
                }
            }
        }
        let branch = fractional.map(|(leg, speed, weight)| {
            let (terms, bound) = if speed == 0 {
                (leg.weights.iter().map(|&v| (v, -1.)).collect(), -1.)
            } else {
                (vec![(leg.weights[speed - 1], 1.)], 0.)
            };
            let complement = (terms.iter().map(|&(i, a)| (i, -a)).collect(), -1. - bound);
            let exclusion = (terms, bound);
            if weight > 0.5 {
                vec![complement, exclusion]
            } else {
                vec![exclusion, complement]
            }
        });
        (branch, speeds)
    }

    fn exact_durations(&self, problem: &Problem, values: &[f64]) -> Option<Vec<Row>> {
        if problem.waiting_weight <= problem.handling_weight {
            return None;
        }
        let mut branch = None;
        let mut largest = GEOMETRY_EPS;
        for (ship, vars) in problem.ships.iter().zip(&self.visits) {
            for (&call, visit) in ship.calls.iter().zip(vars) {
                let Some(displacement) = visit.displacement else {
                    continue;
                };
                let rect = &self.rectangles[visit.port][visit.rectangle];
                let left = rect.left.value(values);
                let slack = rect.end.value(values)
                    - rect.start.value(values)
                    - handling(problem, call, left);
                if slack > largest {
                    branch = Some((rect, call, left, displacement));
                    largest = slack;
                }
            }
        }
        let (rect, Call { ideal_position, .. }, left, displacement) = branch?;
        let position = rect.left.terms[0].0;
        let ideal_position = ideal_position - rect.left.base;
        let mut rows = vec![
            (vec![(displacement, 1.), (position, 1.)], ideal_position),
            (vec![(displacement, 1.), (position, -1.)], -ideal_position),
        ];
        if left > ideal_position {
            rows.reverse();
        }
        Some(rows)
    }

    fn decode(&self, problem: &Problem, values: &[f64], speeds: Vec<Vec<usize>>) -> Solution {
        let routes = self
            .visits
            .iter()
            .zip(&problem.ships)
            .zip(speeds)
            .map(|((route, ship), speeds)| {
                let visits = route
                    .iter()
                    .map(|v| {
                        let rect = &self.rectangles[v.port][v.rectangle];
                        Visit {
                            position: rect
                                .left
                                .value(values)
                                .clamp(0., problem.ports[v.port].length - ship.length),
                            start: rect.start.value(values),
                        }
                    })
                    .collect();
                Route { visits, speeds }
            })
            .collect();
        Solution { routes }
    }

    fn cutoff(&self, incumbent: &Option<(f64, Solution)>) -> f64 {
        incumbent
            .as_ref()
            .map_or(f64::NEG_INFINITY, |(best, _)| self.base - best + VALUE_EPS)
    }

    fn branches(
        &self,
        problem: &Problem,
        tableau: &Tableau,
        incumbent: &mut Option<(f64, Solution)>,
        budget: &mut Budget,
        record: bool,
    ) -> Vec<Row> {
        if tableau.bound() <= self.cutoff(incumbent) {
            return Vec::new();
        }
        let values = tableau.values();
        if let Some(branches) = self.overlap(&values) {
            return branches;
        }
        let (branches, speeds) = self.sailing(&values);
        if let Some(branches) = branches {
            return branches;
        }
        let candidate = self.decode(problem, &values, speeds);
        if let Ok(value) = check(problem, &candidate) {
            if incumbent
                .as_ref()
                .is_none_or(|(best, _)| value < *best - VALUE_EPS)
            {
                if record {
                    budget.record(value);
                }
                *incumbent = Some((value, candidate));
            }
        }
        self.exact_durations(problem, &values).unwrap_or_default()
    }

    fn visit(
        &self,
        problem: &Problem,
        root: Tableau,
        incumbent: &mut Option<(f64, Solution)>,
        budget: &mut Budget,
        node_limit: u64,
        record: bool,
    ) {
        let stop = budget.moves().saturating_add(node_limit);
        let depth_limit = MAX_DEPTH.min(TABLEAU_MEMORY_LIMIT / root.memory_at_depth(MAX_DEPTH));
        let branches = self.branches(problem, &root, incumbent, budget, record);
        let mut pending = vec![(root, branches.into_iter())];
        while let Some((tableau, branches)) = pending.last_mut() {
            let Some(row) = branches.next() else {
                pending.pop();
                continue;
            };
            if budget.moves() >= stop || !budget.tick() {
                break;
            }
            let mut child = tableau.clone();
            if child
                .constrain(&row, self.cutoff(incumbent), budget)
                .is_some()
            {
                let branches = self.branches(problem, &child, incumbent, budget, record);
                if !branches.is_empty() && pending.len() < depth_limit {
                    pending.push((child, branches.into_iter()));
                }
            }
        }
    }
}

fn improve_relaxation(
    problem: &Problem,
    incumbent: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
    node_limit: u64,
    record: bool,
) {
    if !budget.tick() {
        return;
    }
    let Some(mut model) =
        Model::build(problem, incumbent.as_ref().map(|(score, _)| *score), budget)
    else {
        return;
    };
    if let Some(tableau) = Tableau::new(std::mem::take(&mut model.rows), &model.columns, budget) {
        model.visit(problem, tableau, incumbent, budget, node_limit, record);
    }
}

#[path = "neighborhood.rs"]
mod neighborhood;

fn repair_problem(
    problem: &Problem,
    solution: &Solution,
    selected: &[usize],
    budget: &Budget,
) -> Option<Problem> {
    use std::collections::BTreeMap;

    if selected
        .iter()
        .map(|&i| problem.ships[i].calls.len())
        .sum::<usize>()
        > MAX_REPAIR_CALLS
    {
        return None;
    }
    let mut active = BTreeMap::<usize, (f64, usize)>::new();
    for &i in selected {
        for call in &problem.ships[i].calls {
            let (earliest, _) = active.entry(call.port).or_insert((call.earliest, 0));
            *earliest = earliest.min(call.earliest);
        }
    }
    let mut ports = Vec::with_capacity(active.len());
    let mut blockers = 0;
    for (&original, (earliest, local)) in &mut active {
        *local = ports.len();
        let mut fixed = Vec::new();
        for (i, &occupation) in problem.ports[original].fixed.iter().enumerate() {
            if i.is_multiple_of(32) && budget.interrupted() {
                return None;
            }
            if occupation.end() > *earliest {
                blockers += 1;
                if blockers > MAX_REPAIR_FIXED {
                    return None;
                }
                fixed.push(occupation);
            }
        }
        ports.push(super::Port {
            length: problem.ports[original].length,
            fixed,
        });
    }
    for (i, (ship, route)) in problem.ships.iter().zip(&solution.routes).enumerate() {
        if i.is_multiple_of(32) && budget.interrupted() {
            return None;
        }
        if selected.contains(&i) {
            continue;
        }
        for (j, (&call, visit)) in ship.calls.iter().zip(&route.visits).enumerate() {
            if j != 0 && j.is_multiple_of(32) && budget.interrupted() {
                return None;
            }
            let Some(&(earliest, local)) = active.get(&call.port) else {
                continue;
            };
            let occupation = Occupation {
                position: visit.position,
                length: ship.length,
                start: visit.start,
                duration: handling(problem, call, visit.position),
            };
            if occupation.end() > earliest {
                blockers += 1;
                if blockers > MAX_REPAIR_FIXED {
                    return None;
                }
                ports[local].fixed.push(occupation);
            }
        }
    }
    for port in &mut ports {
        port.fixed.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    Some(Problem {
        ports,
        ships: selected
            .iter()
            .map(|&i| {
                let mut ship = problem.ships[i].clone();
                for call in &mut ship.calls {
                    call.port = active[&call.port].1;
                }
                ship
            })
            .collect(),
        position_factor: problem.position_factor,
        waiting_weight: problem.waiting_weight,
        handling_weight: problem.handling_weight,
        delay_weight: problem.delay_weight,
        late_weight: problem.late_weight,
    })
}

fn repair(
    problem: &Problem,
    incumbent: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
    selected: &[usize],
) {
    let Some((best, solution)) = incumbent.as_ref() else {
        return;
    };
    let Some(subproblem) = repair_problem(problem, solution, selected, budget) else {
        return;
    };
    let initial = Solution {
        routes: selected
            .iter()
            .map(|&i| solution.routes[i].clone())
            .collect(),
    };
    let Ok(initial_cost) = check(&subproblem, &initial) else {
        return;
    };
    let mut local = Some((initial_cost, initial));
    improve_relaxation(&subproblem, &mut local, budget, 1_024, false);
    let Some((score, better)) = local else {
        return;
    };
    if score < initial_cost - VALUE_EPS {
        let mut candidate = solution.clone();
        for (&i, route) in selected.iter().zip(better.routes) {
            candidate.routes[i] = route;
        }
        if let Ok(value) = check(problem, &candidate) {
            if value < *best - VALUE_EPS {
                budget.record(value);
                *incumbent = Some((value, candidate));
            }
        }
    }
}

fn improve_neighborhoods(
    problem: &Problem,
    incumbent: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
    attempts: usize,
) {
    let mut state = budget.seed();
    let n = problem.ships.len();
    for attempt in 0..attempts {
        if budget.stopped() {
            break;
        }
        let Some((_, solution)) = incumbent.as_ref() else {
            break;
        };
        let mut order: Vec<_> = (0..n)
            .filter(|&i| problem.ships[i].calls.len() <= MAX_REPAIR_CALLS)
            .collect();
        if order.is_empty() {
            break;
        }
        let anchor = if attempt.is_multiple_of(3) {
            order
                .iter()
                .copied()
                .max_by(|&i, &j| {
                    let penalty = |i: usize| {
                        problem.ships[i]
                            .calls
                            .iter()
                            .zip(&solution.routes[i].visits)
                            .map(|(&c, v)| {
                                finish_cost(problem, c, v.start + handling(problem, c, v.position))
                            })
                            .sum::<f64>()
                    };
                    penalty(i).total_cmp(&penalty(j))
                })
                .unwrap()
        } else {
            order[attempt % order.len()]
        };
        order.sort_by_cached_key(|&i| {
            let mut separation = f64::INFINITY;
            for (call, visit) in problem.ships[i]
                .calls
                .iter()
                .zip(&solution.routes[i].visits)
            {
                for (other, occupied) in problem.ships[anchor]
                    .calls
                    .iter()
                    .zip(&solution.routes[anchor].visits)
                {
                    if call.port == other.port {
                        separation = separation.min((visit.start - occupied.start).abs());
                    }
                }
            }
            let noise = random(&mut state) % (1 + 8 * (attempt / n) as u64);
            (i != anchor, (separation as u64).saturating_add(noise))
        });
        let width = (n - 1).min(if attempt < n { 3 } else { 4 });
        let mut remaining = MAX_REPAIR_CALLS;
        let selected: Vec<_> = order
            .into_iter()
            .filter(|&i| {
                let calls = problem.ships[i].calls.len();
                if calls > remaining {
                    return false;
                }
                remaining -= calls;
                true
            })
            .take(width)
            .collect();
        repair(problem, incumbent, budget, &selected);
    }
}

fn dense_eligible(problem: &Problem, calls: usize) -> bool {
    let fixed = problem
        .ports
        .iter()
        .map(|port| port.fixed.len())
        .sum::<usize>();
    let columns_per_call = 2
        + usize::from(problem.position_factor > 0.)
        + usize::from(problem.delay_weight > 0.)
        + usize::from(problem.late_weight > 0.);
    let speeds = problem
        .ships
        .iter()
        .flat_map(|ship| &ship.sailing)
        .map(|leg| leg.len() - 1)
        .sum::<usize>();
    calls <= MAX_VISITS
        && calls + fixed <= 2 * MAX_VISITS
        && problem.ports.len() <= 2 * MAX_VISITS
        && calls * columns_per_call + speeds <= MAX_COLUMNS
}

pub(super) fn polish_start(
    problem: &Problem,
    candidate: (f64, Solution),
    budget: &mut Budget,
) -> (f64, Solution) {
    let calls = problem
        .ships
        .iter()
        .map(|ship| ship.calls.len())
        .sum::<usize>();
    if !dense_eligible(problem, calls) {
        return candidate;
    }
    let mut local = Some(candidate);
    polish::improve(problem, &mut local, budget);
    if calls >= 16 && problem.ships.len() >= 5 {
        improve_neighborhoods(problem, &mut local, budget, 1);
    }
    local.unwrap()
}

/// Use a dense relaxation when it fits, or improve a bounded number of small
/// neighborhoods with the other vessels fixed.
pub(super) fn improve(
    problem: &Problem,
    incumbent: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
) {
    let calls = problem
        .ships
        .iter()
        .map(|ship| ship.calls.len())
        .sum::<usize>();
    let n = problem.ships.len();
    if !dense_eligible(problem, calls) {
        if n > 1 {
            improve_neighborhoods(problem, incumbent, budget, LARGE_REPAIR_ATTEMPTS.min(n));
        }
        return;
    }
    polish::improve(problem, incumbent, budget);
    if calls >= 16 && n >= 5 {
        neighborhood::improve(problem, incumbent, budget);
        improve_neighborhoods(problem, incumbent, budget, 3 * n);
    }
    let nodes = if calls > ORIGINAL_DENSE_VISITS {
        EXTENDED_DENSE_NODES
    } else {
        u64::MAX
    };
    improve_relaxation(problem, incumbent, budget, nodes, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::quay_calls::{solve, Port, SailOption, Ship};
    use crate::Cancellation;

    fn call(port: usize, earliest: f64, expected_finish: f64) -> Call {
        Call {
            port,
            ideal_position: 0.,
            minimum_handling: 1.,
            earliest,
            expected_finish,
            latest_finish: 100.,
        }
    }

    fn cargo(calls: Vec<Call>, sailing: Vec<Vec<SailOption>>) -> Ship {
        Ship {
            length: 2.,
            calls,
            sailing,
        }
    }

    fn travel(duration: f64) -> SailOption {
        SailOption { duration, cost: 0. }
    }

    fn instance(ships: Vec<Ship>) -> Problem {
        Problem {
            ports: vec![
                Port {
                    length: 2.,
                    fixed: vec![]
                };
                2
            ],
            ships,
            position_factor: 0.25,
            waiting_weight: 2.,
            handling_weight: 2.,
            delay_weight: 3.,
            late_weight: 5.,
        }
    }

    #[test]
    fn large_instances_use_restricted_neighborhoods() {
        let ships = 50;
        let mut problem = instance(
            (0..ships)
                .map(|port| cargo(vec![call(port, 0., 3.)], vec![]))
                .collect(),
        );
        problem.ports.resize(ships, problem.ports[0].clone());
        let solution = Solution {
            routes: (0..ships)
                .map(|_| Route {
                    visits: vec![Visit {
                        position: 0.,
                        start: 10.,
                    }],
                    speeds: vec![],
                })
                .collect(),
        };
        let score = check(&problem, &solution).unwrap();
        let mut incumbent = Some((score, solution));
        let mut budget = Budget::new(5., 50, 41);
        improve(&problem, &mut incumbent, &mut budget);
        let (improved, route) = incumbent.unwrap();
        assert!(improved < score);
        assert_eq!(check(&problem, &route), Ok(improved));
        assert!(budget.moves() <= 50);
    }

    #[test]
    fn restricted_lp_reoptimizes_linked_routes_around_fixed_blockers() {
        let mut problem = instance(vec![
            cargo(
                vec![call(0, 0., 100.), call(1, 10., 100.)],
                vec![vec![travel(0.)]],
            ),
            cargo(vec![call(0, 0., 100.)], vec![]),
        ]);
        problem.ports[0].fixed.push(Occupation {
            position: 0.,
            length: 2.,
            start: 0.,
            duration: 1.,
        });
        let initial = Solution {
            routes: vec![
                Route {
                    visits: vec![
                        Visit {
                            position: 0.,
                            start: 1.,
                        },
                        Visit {
                            position: 0.,
                            start: 10.,
                        },
                    ],
                    speeds: vec![0],
                },
                Route {
                    visits: vec![Visit {
                        position: 0.,
                        start: 10.,
                    }],
                    speeds: vec![],
                },
            ],
        };
        let mut incumbent = Some((check(&problem, &initial).unwrap(), initial));
        polish::improve(&problem, &mut incumbent, &mut Budget::new(2., 3, 41));
        let (score, solution) = incumbent.unwrap();
        assert_eq!(check(&problem, &solution).unwrap(), score);
        assert_eq!(score, 6.);
        assert_eq!(solution.routes[0].visits[0].start, 9.);
    }

    #[test]
    fn zero_finish_weights_leave_later_starts_available() {
        let mut problem = instance(vec![cargo(
            vec![call(0, 0., 0.), call(1, 100., 0.)],
            vec![vec![travel(0.)]],
        )]);
        problem.delay_weight = 0.;
        problem.late_weight = 0.;
        let initial = solve(&problem, None, &mut Budget::new(1., 100, 41).construction())
            .unwrap()
            .unwrap();
        let mut incumbent = Some((check(&problem, &initial).unwrap(), initial));
        improve_relaxation(
            &problem,
            &mut incumbent,
            &mut Budget::new(2., 50, 41),
            u64::MAX,
            true,
        );
        let (score, solution) = incumbent.unwrap();
        assert_eq!(score, 4.);
        assert_eq!(check(&problem, &solution).unwrap(), score);
        assert_eq!(solution.routes[0].visits[0].start, 99.);
    }

    #[test]
    fn first_berthing_start_can_move_later_to_remove_waiting() {
        let problem = instance(vec![cargo(
            vec![call(0, 0., 100.), call(1, 10., 100.)],
            vec![vec![travel(0.)]],
        )]);
        let initial = solve(&problem, None, &mut Budget::new(1., 100, 41).construction())
            .unwrap()
            .unwrap();
        assert_eq!(check(&problem, &initial).unwrap(), 22.);
        let mut budget = Budget::new(2., 10_000, 41);
        let improved = solve(&problem, Some(&initial), &mut budget)
            .unwrap()
            .unwrap();
        assert_eq!(check(&problem, &improved).unwrap(), 4.);
        assert_eq!(improved.routes[0].visits[0].start, 9.);

        let mut repeat = Budget::new(2., 10_000, 41);
        let again = solve(&problem, Some(&initial), &mut repeat)
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::to_value(improved).unwrap(),
            serde_json::to_value(again).unwrap()
        );
        assert_eq!(budget.trace_hash(), repeat.trace_hash());
        assert_eq!(budget.moves(), repeat.moves());

        let cancellation = Cancellation::default();
        cancellation.cancel();
        for mut limited in [
            Budget::new(0., 1_000, 41),
            Budget::new(2., 0, 41),
            Budget::new(2., 1_000, 41).with_cancellation(cancellation),
        ] {
            let kept = solve(&problem, Some(&initial), &mut limited)
                .unwrap()
                .unwrap();
            assert_eq!(limited.moves(), 0);
            assert_eq!(check(&problem, &kept).unwrap(), 22.);
        }
        let mut invalid = initial;
        invalid.routes[0].speeds[0] = 999;
        assert!(solve(&problem, Some(&invalid), &mut Budget::new(2., 1_000, 41)).is_err());
    }

    #[test]
    fn sailing_choices_are_integral_and_fully_reoptimized() {
        let problem = instance(vec![cargo(
            vec![call(0, 0., 1.), call(1, 3., 4.)],
            vec![vec![travel(1.), travel(3.)]],
        )]);
        // The convex relaxation sails for two time units at zero fuel
        // cost. Real options instead incur two waiting or three delay.
        let mut incumbent = None;
        improve(&problem, &mut incumbent, &mut Budget::new(2., 100, 41));
        let (score, solution) = incumbent.unwrap();
        assert_eq!(score, 6.);
        assert_eq!(solution.routes[0].speeds, [0]);
    }

    #[test]
    fn construction_bias_generates_distinct_feasible_sailing_choices() {
        let mut problem = instance(vec![cargo(
            vec![call(0, 0., 1.), call(1, 3., 4.)],
            vec![vec![travel(1.), travel(3.)]],
        )]);
        problem.waiting_weight = 0.;
        problem.handling_weight = 0.;
        problem.delay_weight = 0.;
        problem.late_weight = 0.;
        let mut budget = Budget::new(2., 100, 41);
        let occupancy = vec![vec![]; problem.ports.len()];
        for (bias, expected) in [(1., 0), (-1., 1)] {
            let route = super::super::insert_ship(
                &problem,
                &problem.ships[0],
                &occupancy,
                2,
                bias,
                &mut budget,
            )
            .unwrap();
            assert_eq!(route.speeds, vec![expected]);
            assert_eq!(
                check(
                    &problem,
                    &Solution {
                        routes: vec![route]
                    }
                ),
                Ok(0.)
            );
        }
    }

    #[test]
    fn waiting_weight_can_make_a_nonideal_position_optimal() {
        let mut first = call(0, 0., 1.);
        first.latest_finish = 1.;
        let mut problem = instance(vec![cargo(
            vec![first, call(1, 0., 100.), call(0, 4., 100.)],
            vec![vec![travel(0.)], vec![travel(0.)]],
        )]);
        problem.ports[1] = Port {
            length: 4.,
            fixed: vec![Occupation {
                position: 3.,
                length: 1.,
                start: 0.,
                duration: 100.,
            }],
        };
        problem.position_factor = 0.5;
        problem.waiting_weight = 10.;
        problem.handling_weight = 1.;
        problem.late_weight = 20.;
        let mut incumbent = None;
        improve(&problem, &mut incumbent, &mut Budget::new(2., 100, 41));
        // Extending real handling at the second call replaces half a unit
        // of waiting. The fixed rectangle rules out extending it further.
        let (score, solution) = incumbent.unwrap();
        assert_eq!(score, 18.5);
        assert_eq!(solution.routes[0].visits[1].position, 1.);
    }

    #[test]
    fn disjunctions_cover_fractional_berths_and_fixed_blockers() {
        let mut problem = instance(vec![
            cargo(vec![call(0, 0., 2.)], vec![]),
            cargo(
                vec![Call {
                    ideal_position: 2.5,
                    ..call(0, 0., 2.)
                }],
                vec![],
            ),
        ]);
        problem.ports[0] = Port {
            length: 4.5,
            fixed: vec![Occupation {
                position: 0.,
                length: 4.5,
                start: 0.,
                duration: 1.,
            }],
        };
        let mut incumbent = None;
        improve(&problem, &mut incumbent, &mut Budget::new(2., 100, 41));
        let (score, solution) = incumbent.unwrap();
        assert_eq!(score, 4.);
        assert_eq!(solution.routes[0].visits[0].start, 1.);
        assert_eq!(solution.routes[1].visits[0].start, 1.);
        assert_eq!(solution.routes[1].visits[0].position, 2.5);
    }
}
