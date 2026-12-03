#!/bin/sh
# Installs atm, the latest release or --version vX.Y.Z, into ${ATM_PREFIX:-$HOME/.local/bin}, and the texts it
# reads, its archive's share/atm, into share/atm beside that directory once its symlinks are resolved, where atm
# looks for them ($HOME/.local/share/atm by default):
#
#   curl -fsSL https://raw.githubusercontent.com/thellmwhisperer/agentic-team-member/main/install.sh | sh
#
# The sha256 is verified before anything is written; atm is replaced only by mv of a whole file, so a killed
# run leaves the previous one answering; an atm in the prefix that is not this product is left alone. A release
# whose archive has no share/atm holds its texts in the binary, and its install leaves share/atm as it is.
# ATM_GITHUB_API stands in for GitHub's API. POSIX sh: it runs under whatever /bin/sh a `curl | sh` gets.
set -eu

API="${ATM_GITHUB_API:-https://api.github.com}"
PREFIX="${ATM_PREFIX:-$HOME/.local/bin}"
TARGET="$PREFIX/atm"
RELEASE=latest

die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }

case "${1:-}" in
  "") ;;
  --version) [ -n "${2:-}" ] || die "--version needs a tag, like v0.2.0"; RELEASE="tags/$2" ;;
  *) die "usage: install.sh [--version vX.Y.Z]" ;;
esac

case "$(uname -s)" in
  Darwin) os=darwin ;;
  Linux) os=linux ;;
  *) die "atm installs on macOS and Linux; on Windows, use WSL" ;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch=amd64 ;;
  arm64|aarch64) arch=arm64 ;;
  *) die "no atm is published for $(uname -m)" ;;
esac

if [ -e "$TARGET" ] && ! "$TARGET" --version 2>/dev/null | grep -q '^atm '; then
  die "$TARGET is not atm and is left alone: move it, or install elsewhere with ATM_PREFIX"
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/atm-install.XXXXXX")
STAGED="$PREFIX/.atm-install.$$"
STAGED_SHARE=
trap 'rm -rf "$WORK" "$STAGED" ${STAGED_SHARE:+"$STAGED_SHARE"}' EXIT
trap 'exit 1' INT TERM

curl -fsSL -o "$WORK/release.json" "$API/repos/thellmwhisperer/agentic-team-member/releases/$RELEASE" ||
  die "GitHub has no release at $RELEASE"
field() { grep -o "\"$1\": *\"[^\"]*\"" "$WORK/release.json" | sed 's/.*"\([^"]*\)"$/\1/'; }
TAG=$(field tag_name | head -1)
ARCHIVE="atm-$TAG-$os-$arch.tar.gz"

for f in "$ARCHIVE" checksums.txt; do
  url=$(field browser_download_url | grep "/$f\$" | head -1)
  [ -n "$url" ] || die "release $TAG publishes no $f"
  curl -fsSL -o "$WORK/$f" "$url" || die "cannot download $url"
done

want=$(awk -v f="$ARCHIVE" '$2 == f { print $1 }' "$WORK/checksums.txt")
if command -v sha256sum >/dev/null 2>&1; then
  got=$(sha256sum "$WORK/$ARCHIVE" | awk '{ print $1 }')
else
  got=$(shasum -a 256 "$WORK/$ARCHIVE" | awk '{ print $1 }')
fi
[ -n "$want" ] && [ "$want" = "$got" ] ||
  die "the sha256 of $ARCHIVE is $got, checksums.txt says '$want': nothing was installed"

tar -xzf "$WORK/$ARCHIVE" -C "$WORK"
mkdir -p "$PREFIX"
SHARE="$(dirname "$(CDPATH= cd -- "$PREFIX" && pwd -P)")/share/atm"
if [ -d "$WORK/share/atm" ]; then
  STAGED_SHARE="$SHARE.atm-install.$$"
  mkdir -p "$(dirname "$SHARE")"
  cp -R "$WORK/share/atm" "$STAGED_SHARE"
  [ ! -e "$SHARE/defaults.yaml" ] || cp -p "$SHARE/defaults.yaml" "$STAGED_SHARE/"
  rm -rf "$SHARE"
  mv "$STAGED_SHARE" "$SHARE"
fi
DEFAULTS="$SHARE/defaults.yaml"
if [ ! -e "$DEFAULTS" ]; then
  mkdir -p "${DEFAULTS%/*}"
  (set -C; cat > "$DEFAULTS" <<'EOF'
sandbox:
  write_allowed: any
delivery:
  branch: 'atm/{slug40}-{time}'
  commit_message: 'chore: {title}'
  commit_hooks: skip
  agent_may_commit: false
  checks_may_commit: false
  allowed_authors: [repository]
  refuse_localhost_identity: true
checks:
  order: [test, e2e, typecheck, lint]
  stop_on_first_red: true
  extra: {}
  require_change: true
  guard_test_count: true
  test_count_languages: [go]
  removal_phrases: [remove, remove the, remove test, remove the test, remove subtest, remove the subtest,
    delete, delete the, delete test, delete the test, delete subtest, delete the subtest]
  require_test_file: true
  failure_tail_lines: 60
  agent_tail_lines: 20
  restore_ignored_files: true
  coverage_env: e2e
  preflight: [base_green, worker_files, delivery, compile]
  base_green_workflows: []
ponytail:
  require_shorter_diff: true
  require_finding: true
  may_add_files: false
  may_delete_files: false
  families:
    - agent_artifact_in_repo
    - documented_as_convention
    - environment_layout_coupling
    - format_churn
    - inline_foreign_language
    - mock_heavy_test
    - runtime_dependency
    - self_validating_test
    - speculative_feature
    - speculative_hardening
    - subprocess_foreign_interpreter
    - test_weakening
  max_rechecks: 2
  tombstones_dir: .slop/tombstones
  commit_message: "ponytail: {n} cuts"
EOF
  )
fi
cp "$WORK/atm" "$STAGED"
chmod 755 "$STAGED"
mv -f "$STAGED" "$TARGET"
"$TARGET" --version
