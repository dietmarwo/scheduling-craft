use super::*;

fn contact(a: &Occupation, b: &Occupation) -> f64 {
    let spatial_gap = (a.position - b.right()).max(b.position - a.right());
    let time_gap = (a.start - b.end()).max(b.start - a.end());
    (spatial_gap / a.length.min(b.length)).max(time_gap / a.duration.min(b.duration))
}

fn regions(problem: &Problem, solution: &Solution) -> Vec<Vec<usize>> {
    let mut anchor = (0., 0);
    let mut ports = vec![Vec::new(); problem.ports.len()];
    // Every pair of successive calls is linked by sailing. Collapse those
    // edges into ship vertices before finding the active component.
    for (i, (ship, route)) in problem.ships.iter().zip(&solution.routes).enumerate() {
        for (&call, visit) in ship.calls.iter().zip(&route.visits) {
            let duration = handling(problem, call, visit.position);
            let delay = finish_cost(problem, call, visit.start + duration);
            if delay > anchor.0 {
                anchor = (delay, i);
            }
            ports[call.port].push((
                i,
                Occupation {
                    position: visit.position,
                    length: ship.length,
                    start: visit.start,
                    duration,
                },
            ));
        }
    }
    let n = problem.ships.len();
    let mut gaps = vec![vec![f64::INFINITY; n]; n];
    for visits in ports {
        for (i, (ship, a)) in visits.iter().enumerate() {
            for (other, b) in &visits[i + 1..] {
                if ship != other {
                    let gap = gaps[*ship][*other].min(contact(a, b));
                    gaps[*ship][*other] = gap;
                    gaps[*other][*ship] = gap;
                }
            }
        }
    }
    let mut component = vec![anchor.1];
    let mut cursor = 0;
    while cursor < component.len() {
        let ship = component[cursor];
        for (other, &gap) in gaps[ship].iter().enumerate() {
            if gap <= 0.05 && !component.contains(&other) {
                component.push(other);
            }
        }
        cursor += 1;
    }
    let mut ring = component.clone();
    for (other, adjacent) in gaps.iter().enumerate() {
        if !component.contains(&other) && component.iter().any(|&ship| adjacent[ship] <= 0.25) {
            ring.push(other);
        }
    }
    let mut result = vec![component];
    if ring.len() > result[0].len() {
        result.push(ring);
    }
    result
}

pub(super) fn improve(
    problem: &Problem,
    incumbent: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
) {
    let Some((_, solution)) = incumbent.as_ref() else {
        return;
    };
    for selected in regions(problem, solution) {
        if budget.stopped() {
            break;
        }
        // Leave a whole-instance component to the full search.
        if selected.len() < problem.ships.len() {
            repair(problem, incumbent, budget, &selected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::quay_calls::{Port, Ship};

    #[test]
    fn delay_anchor_reopens_touching_component_and_one_ring() {
        let ships = (0..4)
            .map(|i| Ship {
                length: 2.,
                calls: vec![Call {
                    port: 0,
                    ideal_position: (i * 2) as f64,
                    minimum_handling: 2.,
                    earliest: 0.,
                    expected_finish: if i == 0 { 0. } else { 10. },
                    latest_finish: 10.,
                }],
                sailing: vec![],
            })
            .collect();
        let problem = Problem {
            ports: vec![Port {
                length: 9.,
                fixed: vec![],
            }],
            ships,
            position_factor: 0.,
            waiting_weight: 0.,
            handling_weight: 0.,
            delay_weight: 1.,
            late_weight: 0.,
        };
        let solution = Solution {
            routes: [0., 2., 4.3, 6.6]
                .into_iter()
                .map(|position| Route {
                    visits: vec![Visit {
                        position,
                        start: 0.,
                    }],
                    speeds: vec![],
                })
                .collect(),
        };
        assert!(check(&problem, &solution).is_ok());
        assert_eq!(
            regions(&problem, &solution),
            vec![vec![0, 1], vec![0, 1, 2]]
        );
    }
}
