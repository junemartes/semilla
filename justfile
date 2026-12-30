# Semilla dev tasks. Run `just` to list recipes.
#
# The workspace builds with the pinned nightly in rust-toolchain.toml.

_default:
    @just --list

# Type-check the whole workspace.
check:
    cargo check --workspace --all-targets --locked

# Mechanical style checks from docs/STYLE.md. Run before you open a PR.
style:
    scripts/style-check.sh

# Print each open style finding of the tree, one for each line. Compare two lists with
# `scripts/style-check.sh --new BASE HEAD`.
style-list:
    scripts/style-check.sh --list

# Format the whole workspace.
fmt:
    cargo fmt --all

# Run the test suite.
test:
    cargo test --workspace --locked

