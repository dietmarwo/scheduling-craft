//! Warm-process JSONL driver for the offline weighted-tardiness comparison.
use scheduling_craft::{
    parallel::compact_tardiness::{self as ct, BeamBound, BeamStats, Problem},
    Budget,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

#[derive(Deserialize)]
struct Request {
    problem: Problem,
    method: String,
    seconds: f64,
}

fn run(request: Request) -> Result<Value, String> {
    let mut budget = Budget::new(request.seconds, u64::MAX, 41);
    let (solution, stats) = match request.method.as_str() {
        "native" => (
            ct::solve(&request.problem, None, &mut budget)?,
            BeamStats::default(),
        ),
        "zero" | "earliest" => {
            let bound = if request.method == "zero" {
                BeamBound::Zero
            } else {
                BeamBound::EarliestCompletion
            };
            ct::solve_one_machine_beam(&request.problem, None, bound, &mut budget)?
        }
        _ => return Err("unknown method".into()),
    };
    let elapsed = budget.elapsed();
    let objective = solution
        .as_ref()
        .map(|s| ct::check(&request.problem, s))
        .transpose()?;
    Ok(json!({
        "solution": solution,
        "reported": objective,
        "elapsed_s": elapsed,
        "first_feasible_s": budget.first_feasible_seconds(),
        "stop_reason": budget.stop_reason(),
        "moves": budget.moves(),
        "expanded": stats.expanded,
        "optimal": stats.optimal,
        "beam_passes": stats.passes,
        "max_width": stats.max_width,
        "time_guard": stats.time_guard,
        "peak_bytes": stats.peak_bytes,
        "seconds_to_match_heuristic": stats.seconds_to_match_heuristic,
        "heuristic_objective": stats.heuristic_objective.map(|v| v.to_string()),
        "exact_objective": stats.objective.map(|v| v.to_string()),
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let result = serde_json::from_str::<Request>(&line?)
            .map_err(|e| e.to_string())
            .and_then(run);
        match result {
            Ok(value) => writeln!(out, "{value}")?,
            Err(error) => writeln!(out, "{}", json!({ "error": error }))?,
        }
        out.flush()?;
    }
    Ok(())
}
