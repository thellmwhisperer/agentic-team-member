#!/bin/sh
# Arms GitHub auto-merge by squash on PR $1 ($2 is the pull_request event action): GitHub merges
# it once main's required checks pass. Risk and release eligibility: CONTRIBUTING.md.
# No-mistakes commits label it review-required and wait for review-completed, which any push
# removes; pr-discarded never arms (skills/no-mistakes-review/SKILL.md).
set -eu
# The workflow token's merges start no workflow and close no issue, so never fall back to it.
if [ -z "${GH_TOKEN:-}" ]; then
  echo "AUTO_MERGE_TOKEN is not set" >&2
  exit 1
fi
state=$(gh pr view "$1" --repo "$GITHUB_REPOSITORY" --json autoMergeRequest,labels \
  --jq '"armed \(.autoMergeRequest != null)", "label \(.labels[].name)"')
has() { printf '%s\n' "$state" | grep -qx "$1"; }
# Leaves the PR unarmed, disabling an auto-merge armed earlier.
hold() {
  if has 'armed true'; then
    gh pr merge "$1" --disable-auto --repo "$GITHUB_REPOSITORY"
  fi
  echo "$2"
  exit 0
}
if has 'label pr-discarded'; then
  hold "$1" "pr-discarded: never armed"
fi
block() {
  gh pr edit "$1" --repo "$GITHUB_REPOSITORY" --add-label review-required
  if has 'label review-completed'; then
    gh pr edit "$1" --repo "$GITHUB_REPOSITORY" --remove-label review-completed
  fi
  hold "$1" "no-mistakes commits: waiting for review-completed"
}
nm=$("$(dirname "$0")/no-mistakes-review.sh" "$1") || nm=" unknown"
case "${nm#* }" in
  none) ;;
  # A review covers one head: any push needs a new review-completed.
  found)
    if [ "${2:-}" = synchronize ] || ! has 'label review-completed'; then block "$1"; fi
    # Reviewed: review-required never stays beside review-completed.
    if has 'label review-required'; then gh api -X DELETE "repos/$GITHUB_REPOSITORY/issues/$1/labels/review-required"; fi
    ;;
  *) block "$1" ;;
esac
body=$(gh pr view "$1" --repo "$GITHUB_REPOSITORY" --json body --jq .body)
level=$(printf '%s\n' "$body" | awk '
  { sub(/\r$/, "") }
  !found && /^## Risk Assessment[[:space:]]*$/ { found = 1; next }
  found && /^#+[[:space:]]/ { exit }
  found && NF { if (match($0, /[A-Za-z]+/)) level = substr($0, RSTART, RLENGTH); exit }
  END { if (found) print (level == "" ? "unreadable" : level) }')
changes=$(gh pr view "$1" --repo "$GITHUB_REPOSITORY" --json headRefName,files \
  --jq '"branch \(.headRefName)", "file \(.files[].path)"')
if [ -z "$level" ] && [ "$(printf '%s\n' "$changes" | LC_ALL=C sort)" = 'branch release-please--branches--main--components--atm
file .release-please-manifest.json
file CHANGELOG.md
file Cargo.lock
file Cargo.toml' ]; then
  level=Low
fi
case "$level" in
  Low|Medium) ;;
  *)
    if ! has 'label risk-reviewed'; then
      if printf '%s\n' "$changes" | grep -qx 'branch release-please--branches--main--components--atm'; then
        hold "$1" "risk high: waiting for risk-reviewed"
      fi
      echo "risk high: waiting for risk-reviewed"
      exit 0
    fi
    ;;
esac
gh pr merge "$1" --auto --squash --match-head-commit "${nm% *}" --repo "$GITHUB_REPOSITORY"
