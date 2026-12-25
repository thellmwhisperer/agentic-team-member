#!/bin/sh
set -eu
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-${ATM_TEST_SHARDS:-8}}"
if [ -n "${GOCOVERDIR:-}" ]; then
    mkdir -p "$GOCOVERDIR"
    # RUSTFLAGS reaches the library too. It also instruments build scripts and
    # macros, whose profiles would otherwise land in the sources.
    RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C instrument-coverage" LLVM_PROFILE_FILE=/dev/null \
        cargo build --locked --bin atm --target-dir target/e2e
    export ATM_E2E_BIN="$PWD/target/e2e/debug/atm"
    GOCOVERDIR="$(cd "$GOCOVERDIR" && pwd -P)"
    export GOCOVERDIR
fi
# macOS versions without timeout ship Perl.
if command -v timeout >/dev/null; then
    exec timeout 30m cargo test --locked "$@"
fi
exec perl -e 'alarm 30 * 60; exec @ARGV or die $!' cargo test --locked "$@"
