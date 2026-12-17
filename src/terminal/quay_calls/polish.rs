use super::*;

fn satisfies(row: &Row, values: &[f64]) -> bool {
    let (terms, rhs) = row;
    let value = terms.iter().map(|&(i, a)| a * values[i]).sum::<f64>();
    value <= rhs + super::super::TOLERANCE
}

pub(super) fn improve(
    problem: &Problem,
    incumbent: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
) {
    let Some((score, solution)) = incumbent.as_ref() else {
        return;
    };
    if budget.stopped() || check(problem, solution).ok() != Some(*score) {
        return;
    }
    let Some(model) = Model::build(problem, None, budget) else {
        return;
    };
    let mut witness = vec![0.; model.columns.len()];
    let mut rows = model.rows.clone();
    for ((ship, route), visits) in problem
        .ships
        .iter()
        .zip(&solution.routes)
        .zip(&model.visits)
    {
        for ((call, given), visit) in ship.calls.iter().zip(&route.visits).zip(visits) {
            let rect = &model.rectangles[visit.port][visit.rectangle];
            let x = rect.left.terms[0].0;
            witness[x] = given.position - rect.left.base;
            witness[rect.start.terms[0].0] = given.start - rect.start.base;
            if let Some(d) = visit.displacement {
                witness[d] = (given.position - call.ideal_position).abs();
                let side = if given.position <= call.ideal_position {
                    1.
                } else {
                    -1.
                };
                rows.push((
                    vec![(d, 1.), (x, side)],
                    side * (call.ideal_position - rect.left.base),
                ));
            }
        }
    }
    for leg in &model.legs {
        let speed = solution.routes[leg.ship].speeds[leg.leg];
        for (option, &variable) in leg.weights.iter().enumerate() {
            let weight = f64::from(u8::from(option + 1 == speed));
            witness[variable] = weight;
            rows.push((vec![(variable, 1.)], weight));
            if weight == 1. {
                rows.push((vec![(variable, -1.)], -1.));
            }
        }
    }
    for (slack, end, threshold) in &model.penalties {
        witness[*slack] = (end.value(&witness) - threshold).max(0.);
    }
    if witness.iter().any(|&v| v < -super::super::TOLERANCE)
        || !rows.iter().all(|row| satisfies(row, &witness))
    {
        return;
    }

    let mut alternatives = Vec::new();
    for port in &model.rectangles {
        for (i, a) in port.iter().enumerate() {
            for b in &port[i + 1..] {
                if a.fixed && b.fixed {
                    continue;
                }
                let mut choices = [
                    (&a.right, &b.left),
                    (&b.right, &a.left),
                    (&a.end, &b.start),
                    (&b.end, &a.start),
                ]
                .into_iter()
                .filter_map(|(from, to)| {
                    let row = from.minus(to);
                    satisfies(&row, &witness)
                        .then(|| (to.value(&witness) - from.value(&witness), row))
                })
                .collect::<Vec<_>>();
                choices.sort_by(|a, b| a.0.total_cmp(&b.0));
                if choices.is_empty() {
                    return;
                }
                alternatives.push(choices);
            }
        }
    }

    let speeds = solution
        .routes
        .iter()
        .map(|r| r.speeds.clone())
        .collect::<Vec<_>>();
    let mut best = *score;
    for variant in 0..3 {
        if variant > 0 && alternatives.iter().all(|options| options.len() <= variant) {
            break;
        }
        if !budget.tick() {
            break;
        }
        let mut restricted = rows.clone();
        restricted.extend(
            alternatives
                .iter()
                .map(|choices| choices[variant.min(choices.len() - 1)].1.clone()),
        );
        let Some(lp) = Tableau::new(restricted, &model.columns, budget) else {
            continue;
        };
        let candidate = model.decode(problem, &lp.values(), speeds.clone());
        if let Ok(value) = check(problem, &candidate) {
            if value < best - VALUE_EPS {
                best = value;
                budget.record(value);
                *incumbent = Some((value, candidate));
            }
        }
    }
}
