#!/usr/bin/env python3
"""[R160-9] The boundary of the compiled level (design 160).

The crates of the compiled level are a group. No crate of `crates/` outside the group depends
on one of them. The one exception is the program `semilla`: `semilla-compiled` is its optional
dependency, and only its feature `compiled` turns that dependency on. The dependencies of the
tests and the spikes are not a part of the rule.

The script reads the manifests through `cargo metadata`, so each form of a dependency counts:
a table, a renamed package, a dependency of one target, and a dependency of a build script.
It prints each finding as `FILE: TEXT` and gives the exit code 1 when it has a finding.
"""

import json
import os
import subprocess
import sys

GROUP = {"semilla-mir", "semilla-normal", "semilla-verify", "semilla-compiled"}
PROGRAM, OPTIONAL, FEATURE = "semilla", "semilla-compiled", "compiled"


def turns_on(part: str, key: str) -> bool:
    """One entry of a feature turns the optional dependency with this key on."""
    return part in (key, f"dep:{key}") or part.startswith(f"{key}/")


def allowed(package: dict, dependency: dict) -> bool:
    """The optional dependency of the program that only the feature `compiled` turns on."""
    if package["name"] != PROGRAM or dependency["name"] != OPTIONAL or not dependency["optional"] or dependency["kind"]:
        return False
    key = dependency["rename"] or dependency["name"]
    features = [name for name, parts in package["features"].items() if any(turns_on(part, key) for part in parts)]
    return features == [FEATURE]


def findings(metadata: dict, root: str) -> list[str]:
    lines = []
    for package in metadata["packages"]:
        manifest = os.path.relpath(package["manifest_path"], root)
        if package["name"] in GROUP or not manifest.startswith("crates/"):
            continue
        for dependency in package["dependencies"]:
            if dependency["name"] not in GROUP or dependency["kind"] == "dev" or allowed(package, dependency):
                continue
            kind = dependency["kind"] or "normal"
            lines.append(f"{manifest}: a {kind} dependency on {dependency['name']}, a crate of the compiled level")
    return sorted(lines)


def main() -> int:
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    command = ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked", "--manifest-path", os.path.join(root, "Cargo.toml")]
    # A tree with manifests that cargo does not read has a finding too, so its list is never empty.
    failed = ["Cargo.toml: `cargo metadata --locked` fails"]
    try:
        run = subprocess.run(command, check=False, capture_output=True, text=True)
    except OSError as error:
        print(f"{failed[0]}: {error}")
        return 1
    lines = findings(json.loads(run.stdout), root) if run.returncode == 0 else failed
    sys.stderr.write(run.stderr)
    print("\n".join(lines), end="\n" if lines else "")
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main())
