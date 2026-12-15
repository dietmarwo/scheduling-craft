# Changelog

All notable changes to scheduling-craft are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions are PEP 440
versions of the Python package; the Rust crate carries the matching SemVer
version (`0.1.0a4` = `0.1.0-alpha.4`).

## [Unreleased]

- Improve nonpreemptive flexible job-shop search with critical moves, bounded tabu search and restarts. Add two-operation repair with checked output and an optional isolated CP-SAT control.
- Add opt-in backward beam search for compact tardiness on one machine, with a separate proof indicator and work statistics.
- Add paired scheduling comparisons and isolated external model checks under benchmarks.

## [0.1.0a4] - 2026-12-14

First public release. Alpha: each model supports the assumptions stated in its
guide, and no result is claimed optimal unless a guide says so. The Python
package is published on PyPI; the Rust crate is not published on crates.io.

### Added

- 42 native models in eight families: parallel machines, shops, projects and
  production, rosters and crews, transit, scenarios and healthcare, terminals
  and air traffic, and energy. Each has a constructor, a bounded improvement
  search, an independent checker, a guide in `docs/` and an example in
  `examples/`.
- Python API: `construct`, `solve`, `improve`, `check`, `validate`,
  `capabilities`, `Limits`, `Cancellation`, an optional second worker with an
  independent seed, and trace hashes for work-limited replay.
- `schedule-cli` with the same actions over JSON on standard input.
- Optional controls: OR-Tools CP-SAT for the job shop (`[cp]`), HiGHS duty
  selection and SciPy dispatch (`[mip]`), and an LP-IP-craft partition control
  that needs a build exposing its partition API.
- Four research entry points that need the `[mip]` extra: grid investment,
  cluster investment, gas and power, and expansion on a scenario tree.
- abi3 wheels for CPython 3.10+ on Linux x86-64 and aarch64, macOS x86-64 and
  arm64, and Windows x64, plus the source distribution.

### Fixed before release

- `SurgeryRecourse`: a suite with an absurd room count (for example 10^18)
  passed validation and the solver then aborted the process while allocating
  the room list. Validation now rejects more than 1,000,000 rooms in total.
- `CrewRecovery`: Clippy's `needless_range_loop` on Rust 1.97 failed the
  `-D warnings` build. Behavior is unchanged.
- `examples/robust_appointments.py` no longer fails without NumPy and SciPy; it
  falls back to the native witness constructor.

### Changed

- `scheduling_craft.__version__` reports the PyPI version (`0.1.0a4`). The
  import check against the extension's Cargo version is unchanged.

[Unreleased]: https://github.com/dietmarwo/scheduling-craft/compare/v0.1.0a4...HEAD
[0.1.0a4]: https://github.com/dietmarwo/scheduling-craft/releases/tag/v0.1.0a4
