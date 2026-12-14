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
fn execute<P: DeserializeOwned, S: DeserializeOwned + Serialize>(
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
    if action == "improve" && start.is_none() {
        return Err("improve requires a solution".into());
    }
    let initial = start
        .as_ref()
        .map(|s| check(&p, s).and_then(finite))
        .transpose()
        .map_err(|e| format!("invalid initial solution: {e}"))?;
    if let Some(x) = initial {
        budget.record(if maximize { -x } else { x });
    }
    let new = if budget.stopped() || (budget.construct_only() && initial.is_some()) {
        None
    } else {
        solve(&p, start.as_ref(), budget)?
    };
    let value = new
        .as_ref()
        .map(|s| check(&p, s).and_then(finite))
        .transpose()
        .map_err(|e| format!("solver returned invalid solution: {e}"))?;
    // Keep the checked initial schedule if improvement failed.
    let (answer, cost) = match (initial, value) {
        (Some(x), Some(y)) if (maximize && x > y) || (!maximize && x < y) => (start, initial),
        (_, Some(_)) => (new, value),
        _ => (start, initial),
    };
    if let Some(v) = cost {
        budget.record(if maximize { -v } else { v });
    }
    let status = if answer.is_some() {
        "feasible"
    } else {
        "no_incumbent"
    };
    #[derive(Serialize)]
    struct Outcome<S> {
        status: &'static str,
        objective: Option<f64>,
        solution: Option<S>,
        stop_reason: &'static str,
        stats: Value,
    }
    encode(Outcome {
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
        ($m:path) => {{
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
    match model {
        "peak_cost" => family!(project::peak_cost),
        "calendar_project" => family!(project::calendar_project),
        "lag_packing" => family!(project::lag_packing),
        "line_balance" => family!(project::line_balance),
        "u_line" => family!(project::u_line),
        "order_windows" => family!(project::order_windows),
        "lot_sizing" => family!(project::lot_sizing),
        "crew_recovery" => family!(roster::crew_recovery),
        "crew_roster" => family!(roster::crew_roster),
        "personal_roster" => family!(roster::personal_roster),
        "shift_roster" => family!(roster::shift_roster),
        "depot_routes" => family!(transit::depot_routes),
        "rail_timetable" => family!(transit::rail_timetable),
        "bus_timetable" => family!(transit::bus_timetable),
        "vehicle_crew" => family!(transit::vehicle_crew),
        "scenario_assignment" => family!(scenario::scenario_assignment),
        "surgery" => family!(scenario::surgery),
        "surgery_recourse" => family!(scenario::surgery_recourse),
        "robust_appointments" => family!(scenario::robust_appointments),
        "baggage" => family!(terminal::baggage),
        "crane_profile" => family!(terminal::crane_profile),
        "cyclic_berth" => family!(terminal::cyclic_berth),
        "quay_calls" => family!(terminal::quay_calls),
        "gantry" => family!(terminal::gantry),
        "lock_quay" => family!(terminal::lock_quay),
        "air_traffic" => family!(terminal::air_traffic),
        "common_commitment" => family!(energy::common_commitment),
        "tree_profit" => family!(energy::tree_profit),
        "weighted_completion" => family!(parallel::weighted_completion),
        "late_jobs" => family!(parallel::late_jobs),
        "batch" => family!(parallel::batch),
        "compact_tardiness" => family!(parallel::compact_tardiness),
        "flow_shop" => family!(shop::flow_shop),
        "no_wait" => family!(shop::no_wait),
        "flexible" => family!(shop::flexible),
        "load_balance" => family!(parallel::load_balance),
        "weighted_tardiness" => family!(parallel::weighted_tardiness),
        "job_shop" => family!(shop::job_shop),
        "multimode_rcpsp" => family!(project::multimode_rcpsp),
        "duty_partition" => family!(roster::duty_partition),
        "nurse_scheduling" => family!(roster::nurse_scheduling),
        "unit_commitment" => family!(energy::unit_commitment),
        _ => Err(format!("unknown model {model:?}")),
    }
}
