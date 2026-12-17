# Releasing

A release is a tag `vX` on `main`, where `X` is the PEP 440 version of the Python package (for example `v0.1.0a4`). Pushing the tag starts `.github/workflows/python-release.yml`, which builds five abi3 wheels and the source distribution, tests them, and uploads them to PyPI through Trusted Publishing. The Rust crate is not published on crates.io.

## Version

The version lives in five places, all checked by `python scripts/package_version.py`:

| File | Form |
|---|---|
| `Cargo.toml`, `bindings/python/Cargo.toml` | SemVer, `0.1.0-alpha.4` |
| `Cargo.lock` (`scheduling-craft`, `scheduling-craft-python`) | SemVer; run `cargo update -w` after editing the manifests |
| `python/scheduling_craft/__init__.py` | `__version__ = "0.1.0a4"` and `_NATIVE_VERSION = "0.1.0-alpha.4"` |
| `CHANGELOG.md` | a `## [0.1.0a4] - YYYY-MM-DD` section |

maturin derives the wheel version from `bindings/python/Cargo.toml` (`-alpha.N` → `aN`, `-beta.N` → `bN`, `-rc.N` → `rcN`). The script prints the PEP 440 version; the workflow refuses a tag that differs from `v` plus that output. PyPI never accepts the same version twice, so a failed upload after a partial success needs a new version.

## PyPI setup, once

Trusted Publishing needs no token in the repository.

1. GitHub → Settings → Environments → New environment `release`. Optionally restrict it to tags `v*` and add yourself as required reviewer, so every upload waits for approval.
2. pypi.org → Account settings → Publishing → Add a new pending publisher: project `scheduling-craft`, owner `dietmarwo`, repository `scheduling-craft`, workflow `python-release.yml`, environment `release`.

The first upload creates the project on PyPI and turns the pending publisher into a regular one.

## Steps

1. **Check the tree.**

   ```sh
   python scripts/package_version.py
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo test --workspace --locked
   cargo build --release --locked --bin schedule-cli --features "$(python scripts/wheel_features.py)"
   python -m pip install '.[test]'
   SCHEDULE_CLI="$PWD/target/release/schedule-cli" python -m pytest -q
   ```

   The pull request runs the same checks in `test.yml`, the optional backends, and the complete `python-release.yml` without the upload.
   Clippy and rustfmt run on a pinned toolchain (1.97.0 in `test.yml`); the tests also run on Rust 1.90.0 and current stable.
   Newer Clippy releases add lints, so raise the pin in its own change and fix what it reports there.

2. **Write the changelog entry** with the date of the tag, and move `[Unreleased]` items into it. Update the compare links at the bottom.

3. **Merge to `main`** once every check is green.

4. **Tag.** On GitHub → Releases → Draft a new release → "Choose a tag" → type `v0.1.0a4` → "Create new tag on publish", target `main`. Paste the changelog section as the description, tick "Set as a pre-release" for an alpha, beta or release candidate, and publish. Creating the tag starts the workflow. From a computer, `git tag -a v0.1.0a4 -m "scheduling-craft 0.1.0a4" && git push origin v0.1.0a4` does the same.

5. **Watch the run.** Actions → python-release → the run for the tag. If the environment requires a reviewer, approve the `publish` and `publish-macos` jobs. The macOS jobs `macos-x86_64` and `macos-arm64` each build and test one wheel. GitHub often has no macOS runner free. Until the end of the FrontierOR competition (February 2027) no macOS job gates the release: `publish` uploads the Linux and Windows wheels and the source distribution as soon as they pass, and `publish-macos` later adds each macOS wheel whose job succeeded. A failed or cancelled macOS job only leaves its wheel out. Re-run it later ("Re-run failed jobs"): that also re-runs `publish-macos`, and the upload skips the files already on PyPI, so only the missing wheel is added. After the competition, decide whether a failed macOS job should block the upload again.

6. **Verify the upload** in a fresh environment outside the checkout:

   ```sh
   python -m venv /tmp/sc-pypi
   /tmp/sc-pypi/bin/python -m pip install "scheduling-craft==0.1.0a4"
   cd /tmp && EXPECTED_VERSION=0.1.0a4 /tmp/sc-pypi/bin/python -I path/to/scheduling-craft/scripts/smoke_installed.py
   ```

   It prints `scheduling-craft 0.1.0a4 from …: ok`.

## Platforms

Wheels: Linux x86-64 and aarch64 (manylinux2014), macOS x86-64 and arm64, Windows x64, each tested on CPython 3.10 and 3.14. A macOS wheel whose job failed or got no runner is added later; see step 5. Anything else installs from the source distribution, which needs Rust.

## Check native search selection

Review the explicit feature list in `pyproject.toml` before versioning.
Keep it sorted. Build from a clean checkout and install the resulting wheel
and the source distribution in separate clean environments. Run
`scripts/smoke_installed.py` outside the checkout in each environment. It
compares the compiled feature set against the checkout's release policy.
From the repository root run
`python -m unittest benchmarks.s3_controls.test_wheel_searches` against each
installation to check the enabled searches on small deterministic problems.

To roll back a selection, remove the feature from the list, rebuild both
artifacts and rerun the same checks. Set the list to `[]` for the original
no-search policy. Do not reuse a published version for a different wheel.
