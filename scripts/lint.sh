#!/bin/sh
# The gate's lint: rustfmt, Clippy and slopslint.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
scripts/slopslint.sh check --classify --enforce > /dev/null
