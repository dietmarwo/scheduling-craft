//! Wire protocol shared by the command-line runner and Python bindings.
use crate::{energy, parallel, project, roster, scenario, shop, terminal, transit, Budget};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

pub const MODELS: &[&str] = &[
    "peak_cost",
    "calendar_project",
    "lag_packing",
    "line_balance",
    "u_line",
    "order_windows",
    "lot_sizing",
    "crew_recovery",
    "crew_roster",
    "personal_roster",
    "shift_roster",
    "depot_routes",
    "rail_timetable",
    "bus_timetable",
    "vehicle_crew",
    "scenario_assignment",
    "surgery",
    "surgery_recourse",
    "robust_appointments",
    "baggage",
    "crane_profile",
    "cyclic_berth",
    "quay_calls",
    "gantry",
    "lock_quay",
    "air_traffic",
    "common_commitment",
    "tree_profit",
    "weighted_completion",
    "late_jobs",
    "batch",
    "compact_tardiness",
    "flow_shop",
    "no_wait",
    "flexible",
    "load_balance",
    "weighted_tardiness",
    "job_shop",
    "multimode_rcpsp",
    "duty_partition",
    "nurse_scheduling",
    "unit_commitment",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request<P, S> {
    problem: P,
    solution: Option<S>,
}

fn finite(x: f64) -> Result<f64, String> {
    x.is_finite()
        .then_some(x)
        .ok_or_else(|| "objective is not finite".into())
}
fn encode(value: impl Serialize) -> Result<String, String> {
    serde_json::to_string(&value).map_err(|e| e.to_string())
}
type Solver<P, S> = fn(&P, Option<&S>, &mut Budget) -> Result<Option<S>, String>;
fn execute<P: DeserializeOwned, S: DeserializeOwned + Serialize + Clone>(
    action: &str,
    request: &str,
    budget: &mut Budget,
    validate: fn(&P) -> Result<(), String>,
    check: fn(&P, &S) -> Result<f64, String>,
    solve: Solver<P, S>,
    maximize: bool,
) -> Result<String, String> {
    let Request {
        problem: p,
        solution: start,
    } = serde_json::from_str::<Request<P, S>>(request)
        .map_err(|e| format!("invalid request: {e}"))?;
    validate(&p)?;
    if action == "validate" {
        return encode(json!({"valid":true}));
    }
    if action == "check" {
        let solution = start.as_ref().ok_or("check requires a solution")?;
        return encode(match check(&p, solution).and_then(finite) {
            Ok(cost) => json!({"feasible":true,"objective":cost,"reason":null}),
            Err(e) => json!({"feasible":false,"objective":null,"reason":e}),
        });
    }
    let initial = checked_start(action, &p, start.as_ref(), check)?;
    encode(search(
        &p,
        start.as_ref(),
        initial,
        budget,
        check,
        solve,
        maximize,
    )?)
}

fn checked_start<P, S>(
    action: &str,
    p: &P,
    start: Option<&S>,
    check: fn(&P, &S) -> Result<f64, String>,
) -> Result<Option<f64>, String> {
    if action == "improve" && start.is_none() {
        return Err("improve requires a solution".into());
    }
    start
        .map(|s| check(p, s).and_then(finite))
        .transpose()
        .map_err(|e| format!("invalid initial solution: {e}"))
}

#[derive(Serialize)]
struct Outcome<S> {
    status: &'static str,
    objective: Option<f64>,
    solution: Option<S>,
    stop_reason: &'static str,
    stats: Value,
}

fn search<'a, P, S: Clone>(
    p: &P,
    start: Option<&'a S>,
    initial: Option<f64>,
    budget: &mut Budget,
    check: fn(&P, &S) -> Result<f64, String>,
    solve: Solver<P, S>,
    maximize: bool,
) -> Result<Outcome<std::borrow::Cow<'a, S>>, String> {
    if let Some(x) = initial {
        budget.record(if maximize { -x } else { x });
    }
    let new = if budget.stopped() || (budget.construct_only() && initial.is_some()) {
        None
    } else {
        solve(p, start, budget)?
    };
    let value = match new
        .as_ref()
        .map(|s| check(p, s).and_then(finite))
        .transpose()
    {
        Ok(value) => value,
        // An invalid result must not discard a checked start: keep the start.
        // Without a start there is nothing to fall back to.
        Err(_) if initial.is_some() => None,
        Err(e) => return Err(format!("solver returned invalid solution: {e}")),
    };
    let (answer, cost) = match (initial, value) {
        (Some(x), Some(y)) if (maximize && x > y) || (!maximize && x < y) => {
            (start.map(std::borrow::Cow::Borrowed), initial)
        }
        (_, Some(_)) => (new.map(std::borrow::Cow::Owned), value),
        _ => (start.map(std::borrow::Cow::Borrowed), initial),
    };
    if let Some(v) = cost {
        budget.record(if maximize { -v } else { v });
    }
    let status = if answer.is_some() {
        "feasible"
    } else {
        "no_incumbent"
    };
    Ok(Outcome {
        status,
        objective: cost,
        solution: answer,
        stop_reason: budget.stop_reason(),
        stats: json!({"moves":budget.moves(),"elapsed_seconds":budget.elapsed(),
          "first_feasible_seconds":budget.first_feasible_seconds(),"improvements":budget.improvements(),"seed":budget.seed(),
          "trace_hash":format!("{:016x}",budget.trace_hash()),"trace_count":budget.trace_count(),
          "trace_preview":budget.trace_preview()}),
    })
}

/// Timing and cancellation inputs for two isolated search states.
#[doc(hidden)]
pub struct PairLimits {
    pub seconds: f64,
    pub setup: f64,
    pub limit: u64,
    pub seed: u64,
    pub cancel: crate::Cancellation,
}

#[allow(clippy::too_many_arguments)]
fn execute_pair<P, S>(
    action: &str,
    input: &str,
    limits: PairLimits,
    validate: fn(&P) -> Result<(), String>,
    check: fn(&P, &S) -> Result<f64, String>,
    solve: Solver<P, S>,
    maximize: bool,
    makespan: fn(&S) -> u64,
) -> Result<(String, u64, Option<f64>), String>
where
    P: DeserializeOwned + Sync,
    S: DeserializeOwned + Serialize + Clone + Send + Sync,
{
    let begin = std::time::Instant::now();
    let request = serde_json::from_str::<Request<P, S>>(input)
        .map_err(|e| format!("invalid request: {e}"))?;
    validate(&request.problem)?;
    let initial = checked_start(action, &request.problem, request.solution.as_ref(), check)?;
    let worker = |index: u64| {
        let setup = limits.setup + begin.elapsed().as_secs_f64();
        let mut budget = Budget::new(
            (limits.seconds - setup).max(0.0),
            limits.limit,
            limits
                .seed
                .wrapping_add(index.wrapping_mul(0x9E3779B97F4A7C15)),
        )
        .with_cancellation(limits.cancel.clone());
        if action == "construct" {
            budget = budget.construction();
        }
        let mut outcome = search(
            &request.problem,
            request.solution.as_ref(),
            initial,
            &mut budget,
            check,
            solve,
            maximize,
        )?;
        if let Some(first) = budget.first_feasible_seconds() {
            outcome.stats["first_feasible_seconds"] = json!(first + setup);
        }
        Ok::<_, String>(outcome)
    };
    let (first, second) = std::thread::scope(|scope| {
        let first = std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn_scoped(scope, || worker(0))
            .map_err(|error| format!("cannot start native search worker: {error}"))?;
        let second = worker(1);
        Ok::<_, String>((first.join().unwrap(), second))
    })?;
    let (first, second) = (first?, second?);
    let key = |outcome: &Outcome<std::borrow::Cow<'_, S>>| {
        let value = outcome
            .objective
            .map_or(f64::INFINITY, |v| if maximize { -v } else { v });
        (value, outcome.solution.as_deref().map_or(0, makespan))
    };
    let (winner, loser) = if key(&second) < key(&first) {
        (second, first)
    } else {
        (first, second)
    };
    let loser_stats = (
        loser.stats["moves"].as_u64().unwrap(),
        loser.stats["first_feasible_seconds"].as_f64(),
    );
    Ok((encode(winner)?, loser_stats.0, loser_stats.1))
}

macro_rules! dispatch_model {
    ($model:expr, $family:ident) => {
        match $model {
            "peak_cost" => $family!(project::peak_cost),
            "calendar_project" => $family!(project::calendar_project),
            "lag_packing" => $family!(project::lag_packing),
            "line_balance" => $family!(project::line_balance),
            "u_line" => $family!(project::u_line),
            "order_windows" => $family!(project::order_windows),
            "lot_sizing" => $family!(project::lot_sizing),
            "crew_recovery" => $family!(roster::crew_recovery),
            "crew_roster" => $family!(roster::crew_roster),
            "personal_roster" => $family!(roster::personal_roster),
            "shift_roster" => $family!(roster::shift_roster),
            "depot_routes" => $family!(transit::depot_routes),
            "rail_timetable" => $family!(transit::rail_timetable),
            "bus_timetable" => $family!(transit::bus_timetable),
            "vehicle_crew" => $family!(transit::vehicle_crew),
            "scenario_assignment" => $family!(scenario::scenario_assignment),
            "surgery" => $family!(scenario::surgery),
            "surgery_recourse" => $family!(scenario::surgery_recourse),
            "robust_appointments" => $family!(scenario::robust_appointments),
            "baggage" => $family!(terminal::baggage),
            "crane_profile" => $family!(terminal::crane_profile),
            "cyclic_berth" => $family!(terminal::cyclic_berth),
            "quay_calls" => $family!(terminal::quay_calls),
            "gantry" => $family!(terminal::gantry),
            "lock_quay" => $family!(terminal::lock_quay),
            "air_traffic" => $family!(terminal::air_traffic),
            "common_commitment" => $family!(energy::common_commitment),
            "tree_profit" => $family!(energy::tree_profit),
            "weighted_completion" => $family!(parallel::weighted_completion),
            "late_jobs" => $family!(parallel::late_jobs),
            "batch" => $family!(parallel::batch),
            "compact_tardiness" => $family!(parallel::compact_tardiness),
            "flow_shop" => $family!(shop::flow_shop),
            "no_wait" => $family!(shop::no_wait),
            "flexible" => $family!(shop::flexible),
            "load_balance" => $family!(parallel::load_balance),
            "weighted_tardiness" => $family!(parallel::weighted_tardiness),
            "job_shop" => $family!(shop::job_shop),
            "multimode_rcpsp" => $family!(project::multimode_rcpsp, makespan),
            "duty_partition" => $family!(roster::duty_partition),
            "nurse_scheduling" => $family!(roster::nurse_scheduling),
            "unit_commitment" => $family!(energy::unit_commitment),
            _ => Err(format!("unknown model {:?}", $model)),
        }
    };
}

/// Accept a JSON object with `problem` and optionally `solution`. Model names
/// match the Rust leaf modules. One budget is used for parsing and search.
pub fn run_json(
    model: &str,
    action: &str,
    input: &str,
    mut budget: Budget,
) -> Result<String, String> {
    match action {
        "construct" => budget = budget.construction(),
        "check" | "validate" | "solve" | "improve" => {}
        _ => return Err(format!("unknown action {action:?}")),
    }
    macro_rules! family {
        ($m:path $(, makespan)?) => {{
            use $m as f;
            execute(
                action,
                input,
                &mut budget,
                f::validate,
                f::check,
                f::solve,
                model == "tree_profit",
            )
        }};
    }
    dispatch_model!(model, family)
}

#[doc(hidden)]
pub fn run_pair_json(
    model: &str,
    action: &str,
    input: &str,
    limits: PairLimits,
) -> Result<(String, u64, Option<f64>), String> {
    if !matches!(action, "construct" | "solve" | "improve") {
        return Err(format!("unknown action {action:?}"));
    }
    macro_rules! family {
        ($m:path) => {{
            use $m as f;
            execute_pair(
                action,
                input,
                limits,
                f::validate,
                f::check,
                f::solve,
                model == "tree_profit",
                |_| 0,
            )
        }};
        ($m:path, makespan) => {{
            use $m as f;
            execute_pair(
                action,
                input,
                limits,
                f::validate,
                f::check,
                f::solve,
                false,
                |s| s.makespan,
            )
        }};
    }
    dispatch_model!(model, family)
}

#[cfg(test)]
mod start_tests {
    use super::*;

    fn check(_: &(), s: &i64) -> Result<f64, String> {
        if *s >= 0 {
            Ok(*s as f64)
        } else {
            Err("negative".into())
        }
    }

    fn invalid(_: &(), _: Option<&i64>, budget: &mut Budget) -> Result<Option<i64>, String> {
        budget.tick();
        Ok(Some(-1))
    }

    #[test]
    fn an_invalid_result_keeps_a_checked_start() {
        let start = 5;
        let mut budget = Budget::new(1.0, 10, 41);
        let out = search(
            &(),
            Some(&start),
            Some(5.0),
            &mut budget,
            check,
            invalid,
            false,
        )
        .unwrap();
        assert_eq!(out.status, "feasible");
        assert_eq!(out.objective, Some(5.0));
        assert_eq!(out.solution.as_deref(), Some(&5));
    }

    #[test]
    fn an_invalid_result_without_a_start_is_an_error() {
        let mut budget = Budget::new(1.0, 10, 41);
        let error = search(&(), None, None, &mut budget, check, invalid, false)
            .err()
            .unwrap();
        assert!(error.starts_with("solver returned invalid solution"));
    }
}

#[cfg(test)]
mod pair_tests {
    use super::*;

    #[derive(Clone, Deserialize, Serialize)]
    struct Answer {
        cost: f64,
        makespan: u64,
    }

    fn solve(
        shorter_second: &bool,
        _: Option<&Answer>,
        budget: &mut Budget,
    ) -> Result<Option<Answer>, String> {
        budget.tick();
        Ok(Some(Answer {
            cost: if budget.seed() == 17 { 7.0 } else { 8.0 },
            makespan: if budget.seed() == 17 || !shorter_second {
                10
            } else {
                9
            },
        }))
    }

    fn pair(
        check: fn(&bool, &Answer) -> Result<f64, String>,
        maximize: bool,
    ) -> Result<(String, u64, Option<f64>), String> {
        execute_pair(
            "solve",
            r#"{"problem":true}"#,
            PairLimits {
                seconds: 3.0,
                setup: 0.01,
                limit: 3,
                seed: 17,
                cancel: Default::default(),
            },
            |_| Ok(()),
            check,
            solve,
            maximize,
            |s| s.makespan,
        )
    }

    #[test]
    fn chooses_exact_worker_order_and_propagates_losing_audit_failure() {
        let (best, other_moves, other_first) = pair(|_, s| Ok(s.cost), true).unwrap();
        let best: Value = serde_json::from_str(&best).unwrap();
        assert_eq!(best["objective"], 8.0);
        assert_eq!(other_moves, 1);
        assert!(other_first.unwrap() >= 0.01);

        let (best, _, _) = pair(|_, _| Ok(4.0), false).unwrap();
        let best: Value = serde_json::from_str(&best).unwrap();
        assert_eq!(best["solution"]["makespan"], 9);

        let error = pair(
            |_, s| {
                if s.cost == 8.0 {
                    Err("bad second witness".into())
                } else {
                    Ok(4.0)
                }
            },
            false,
        )
        .unwrap_err();
        assert_eq!(
            error,
            "solver returned invalid solution: bad second witness"
        );
    }
}
