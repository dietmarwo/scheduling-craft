use scheduling_craft::{run_json, Budget, MODELS};
use std::{
    env,
    io::{self, Read},
    process::ExitCode,
};
fn parse<T: std::str::FromStr>(args: &[String], i: usize, default: T) -> Result<T, String> {
    args.get(i).map_or(Ok(default), |s| {
        s.parse().map_err(|_| format!("invalid argument {s:?}"))
    })
}
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() == 1 && args[0] == "--models" {
        println!("{}", MODELS.join("\n"));
        return Ok(());
    }
    if args.len() < 2 || args.len() > 5 {
        return Err("usage: schedule-cli MODEL solve|construct|improve|check|validate [SECONDS [SEED [MAX_MOVES|none]]] < request.json".to_string());
    }
    let seconds = parse(&args, 2, 1.0_f64)?;
    if !seconds.is_finite() || seconds < 0. {
        return Err("seconds must be finite and nonnegative".into());
    }
    let mut input = String::new();
    io::stdin()
        .read_to_string(&mut input)
        .map_err(|e| e.to_string())?;
    let max_moves = if args.get(4).is_some_and(|arg| arg == "none") {
        u64::MAX
    } else {
        parse(&args, 4, 1_000_000)?
    };
    let b = Budget::new(seconds, max_moves, parse(&args, 3, 41)?);
    let output = run_json(&args[0], &args[1], &input, b)?;
    println!("{output}");
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
