#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
base=${1:?base commit is required}
classify_path() {
  case "$1" in
    *.rs|Cargo.toml|Cargo.lock|.cargo/*|.slop/*|.githooks/*|.atm.yaml|.no-mistakes.yaml|.gitattributes|tests/*|src/*|share/*|scripts/*|Makefile|install.sh|release-please-config.json|.release-please-manifest.json|.github/workflows/rust.yml|.github/workflows/auto-merge.yml|.github/workflows/release.yml)
      rust=true
      ;;
  esac
}

git diff --name-status -M "$base" HEAD | {
  rust=false
  while IFS="$(printf '\t')" read -r status first second; do
    case "$status" in
      R*|C*) classify_path "$first"; classify_path "$second" ;;
      *) classify_path "$first" ;;
    esac
  done

  if [ ! -f Cargo.toml ]; then
    rust=false
  fi

  printf 'rust=%s\n' "$rust"
  if [ -n "${GITHUB_OUTPUT:-}" ]; then
    printf 'rust=%s\n' "$rust" >> "$GITHUB_OUTPUT"
  fi
}
