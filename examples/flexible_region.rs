use scheduling_craft::{shop::flexible, Budget};
use serde::Deserialize;
use serde_json::json;
use std::{env, io, time::Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    problem: flexible::Problem,
    solution: flexible::Solution,
    released: [[usize; 2]; 2],
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let args: Vec<_> = env::args().skip(1).collect();
    let [seconds, seed, max_moves] = args.as_slice() else {
        return Err("usage: flexible_region SECONDS SEED MAX_MOVES < request.json".into());
    };
    let seconds = seconds.parse::<f64>()?;
    if !seconds.is_finite() || seconds < 0. {
        return Err("seconds must be finite and nonnegative".into());
    }
    let request: Request = serde_json::from_reader(io::stdin().lock())?;
    let mut budget = Budget::new(
        (seconds - started.elapsed().as_secs_f64()).max(0.),
        max_moves.parse()?,
        seed.parse()?,
    );
    let solution = flexible::repair_two_operations(
        &request.problem,
        &request.solution,
        request.released,
        &mut budget,
    )?;
    let objective = flexible::check(&request.problem, &solution)?;
    println!(
        "{}",
        json!({
            "solution": solution,
            "objective": objective,
            "moves": budget.moves(),
            "stop_reason": budget.stop_reason(),
            "elapsed_s": started.elapsed().as_secs_f64(),
        })
    );
    Ok(())
}
