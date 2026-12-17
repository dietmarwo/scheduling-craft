//! All domain types and solver code live in the Rust library.
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use scheduling_craft::parallel::compact_tardiness::{run_one_machine_beam_json, BeamBound};
use scheduling_craft::{run_json, Budget, Cancellation, MODELS};

#[pyclass(name = "Cancellation", frozen, module = "scheduling_craft._native")]
struct Token(Cancellation);
#[pymethods]
impl Token {
    #[new]
    fn new() -> Self {
        Self(Cancellation::default())
    }
    fn cancel(&self) {
        self.0.cancel();
    }
    #[getter]
    fn cancelled(&self) -> bool {
        self.0.cancelled()
    }
}
#[pyfunction(signature = (model, action, request, seconds, seed, max_moves, token))]
#[allow(clippy::too_many_arguments)] // Flat, positional native API for the Python facade.
fn run(
    py: Python<'_>,
    model: &str,
    action: &str,
    request: &str,
    seconds: f64,
    seed: u64,
    max_moves: Option<u64>,
    token: &Token,
) -> PyResult<String> {
    if !seconds.is_finite() || seconds < 0. {
        return Err(PyValueError::new_err("invalid seconds"));
    }
    let budget = Budget::new(seconds, max_moves.unwrap_or(u64::MAX), seed)
        .with_cancellation(token.0.clone());
    py.detach(move || std::panic::catch_unwind(|| run_json(model, action, request, budget)))
        .map_err(|_| PyRuntimeError::new_err("native solver panicked, no solution returned"))?
        .map_err(PyValueError::new_err)
}
#[pyfunction(signature = (request, bound, seconds, seed, max_moves, token))]
fn run_tardiness_beam(
    py: Python<'_>,
    request: &str,
    bound: &str,
    seconds: f64,
    seed: u64,
    max_moves: Option<u64>,
    token: &Token,
) -> PyResult<String> {
    if !seconds.is_finite() || seconds < 0. {
        return Err(PyValueError::new_err("invalid seconds"));
    }
    let bound = match bound {
        "zero" => BeamBound::Zero,
        "earliest" => BeamBound::EarliestCompletion,
        _ => return Err(PyValueError::new_err("unknown tardiness beam bound")),
    };
    let budget = Budget::new(seconds, max_moves.unwrap_or(u64::MAX), seed)
        .with_cancellation(token.0.clone());
    py.detach(move || {
        std::panic::catch_unwind(|| run_one_machine_beam_json(request, bound, budget))
    })
    .map_err(|_| PyRuntimeError::new_err("native solver panicked, no solution returned"))?
    .map_err(PyValueError::new_err)
}
#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn run_pair(
    py: Python<'_>,
    model: &str,
    action: &str,
    request: &str,
    seconds: f64,
    setup: f64,
    seed: u64,
    max_moves: Option<u64>,
    token: &Token,
) -> PyResult<(String, u64, Option<f64>)> {
    if !seconds.is_finite() || seconds < 0.0 || !setup.is_finite() || setup < 0.0 {
        return Err(PyValueError::new_err("invalid seconds"));
    }
    let limits = scheduling_craft::PairLimits {
        seconds,
        setup,
        limit: max_moves.unwrap_or(u64::MAX),
        seed,
        cancel: token.0.clone(),
    };
    py.detach(move || {
        std::panic::catch_unwind(|| scheduling_craft::run_pair_json(model, action, request, limits))
    })
    .map_err(|_| PyRuntimeError::new_err("native solver panicked, no solution returned"))?
    .map_err(PyValueError::new_err)
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Token>()?;
    m.add_function(wrap_pyfunction!(run_pair, m)?)?;
    m.add_function(wrap_pyfunction!(run, m)?)?;
    m.add_function(wrap_pyfunction!(run_tardiness_beam, m)?)?;
    m.add("MODELS", MODELS.to_vec())?;
    let searches: &[&str] = &[
        #[cfg(feature = "appointment-search")]
        "appointment-search",
        #[cfg(feature = "baggage-search")]
        "baggage-search",
        #[cfg(feature = "crew-recovery-search")]
        "crew-recovery-search",
        #[cfg(feature = "crew-roster-search")]
        "crew-roster-search",
        #[cfg(feature = "cyclic-berth-search")]
        "cyclic-berth-search",
        #[cfg(feature = "gantry-search")]
        "gantry-search",
        #[cfg(feature = "lot-sizing-search")]
        "lot-sizing-search",
        #[cfg(feature = "personal-search")]
        "personal-search",
        #[cfg(feature = "quay-calls-search")]
        "quay-calls-search",
        #[cfg(feature = "shift-search")]
        "shift-search",
        #[cfg(feature = "surgery-search")]
        "surgery-search",
        #[cfg(feature = "vehicle-crew-search")]
        "vehicle-crew-search",
    ];
    m.add("NATIVE_SEARCHES", searches.to_vec())?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
