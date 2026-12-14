"""Print the Python package version after checking that every source agrees.

The Cargo manifests carry the SemVer form (``0.1.0-alpha.4``); maturin turns it
into the PEP 440 form (``0.1.0a4``) for the wheel. This script checks

- ``Cargo.toml`` and ``bindings/python/Cargo.toml``,
- both package entries in ``Cargo.lock``,
- ``__version__`` and ``_NATIVE_VERSION`` in ``python/scheduling_craft/__init__.py``,
- a ``## [X.Y.Z...]`` section in ``CHANGELOG.md``,

and prints the PEP 440 version. The release workflow requires the tag to be
``v`` followed by that output. Runs on Python 3.10 and later without extra
packages.
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PRE = {"alpha": "a", "beta": "b", "rc": "rc"}


def read(path: str) -> str:
    return (ROOT / path).read_text(encoding="utf-8")


def package_version(manifest: str) -> str:
    section = re.search(r"^\[package\]\s*$(.*?)(?=^\[|\Z)", read(manifest), re.M | re.S)
    if section is None:
        raise SystemExit(f"{manifest}: no [package] section")
    match = re.search(r'^version\s*=\s*"([^"]+)"', section.group(1), re.M)
    if match is None:
        raise SystemExit(f"{manifest}: no package version")
    return match.group(1)


def lock_version(name: str) -> str:
    match = re.search(r'\[\[package\]\]\nname = "' + re.escape(name) + r'"\nversion = "([^"]+)"',
                      read("Cargo.lock"))
    if match is None:
        raise SystemExit(f"Cargo.lock: no entry for {name}")
    return match.group(1)


def pep440(cargo: str) -> str:
    match = re.fullmatch(r"(\d+\.\d+\.\d+)(?:-(alpha|beta|rc|dev)\.(\d+))?", cargo)
    if match is None:
        raise SystemExit(f"unsupported Cargo version {cargo!r}")
    release, kind, number = match.groups()
    if kind is None:
        return release
    if kind == "dev":
        return f"{release}.dev{number}"
    return f"{release}{PRE[kind]}{number}"


def python_constant(name: str) -> str:
    match = re.search(r"^" + name + r'\s*=\s*"([^"]+)"', read("python/scheduling_craft/__init__.py"), re.M)
    if match is None:
        raise SystemExit(f"python/scheduling_craft/__init__.py: no {name}")
    return match.group(1)


def main() -> None:
    cargo = package_version("Cargo.toml")
    found = {
        "bindings/python/Cargo.toml": package_version("bindings/python/Cargo.toml"),
        "Cargo.lock scheduling-craft": lock_version("scheduling-craft"),
        "Cargo.lock scheduling-craft-python": lock_version("scheduling-craft-python"),
        "_NATIVE_VERSION": python_constant("_NATIVE_VERSION"),
    }
    errors = [f"{where} has {value}, Cargo.toml has {cargo}" for where, value in found.items() if value != cargo]
    version = pep440(cargo)
    if python_constant("__version__") != version:
        errors.append(f"__version__ is {python_constant('__version__')}, expected {version}")
    if not re.search(r"^## \[" + re.escape(version) + r"\]", read("CHANGELOG.md"), re.M):
        errors.append(f"CHANGELOG.md has no '## [{version}]' section")
    if errors:
        raise SystemExit("version mismatch:\n  " + "\n  ".join(errors))
    print(version)


if __name__ == "__main__":
    sys.exit(main())
