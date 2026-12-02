//go:build unix

package run

import (
	"os"
	"path/filepath"
	"testing"
)

func TestRunSignsSlopslintOnDarwin(t *testing.T) {
	builtATM(t)
	script, err := os.ReadFile("../../scripts/slopslint.sh")
	if err != nil {
		t.Fatal(err)
	}
	fixtures := t.TempDir()
	t.Setenv("ATM_TEST_SLOPSLINT_FIXTURES", fixtures)
	t.Setenv("FAKE_AGENT_WORK", fixWork)
	writeFixture(t, filepath.Join(fixtures, "slopslint.sh"), string(script))
	writeFixture(t, filepath.Join(fixtures, "check"), checkDarwinSlopslint)
	writeFixture(t, filepath.Join(fixtures, "uname"), `#!/bin/sh
case $1 in -s) echo Darwin;; -m) echo arm64;; esac
`, 0o700)
	writeFixture(t, filepath.Join(fixtures, "asset"), `#!/bin/sh
grep -qx '# signed' "$0" || exit 137
test "$1" = --version || exit 1
echo 'slopslint 0.3.0'
`, 0o700)
	writeFixture(t, filepath.Join(fixtures, "codesign"), `#!/bin/sh
set -eu
test "$1 $2 $3" = '--force --sign -'
printf '# signed\n' >> "$4"
`, 0o700)
	writeFixture(t, filepath.Join(fixtures, "curl"), `#!/bin/sh
set -eu
test "$CASE" = fresh
case "$4" in
  */slopslint-darwin-arm64) cp "$ATM_TEST_SLOPSLINT_FIXTURES/asset" "$3" ;;
  */SHA256SUMS)
    hash=$(shasum -a 256 "$ATM_TEST_SLOPSLINT_FIXTURES/asset")
    printf '%s  slopslint-darwin-arm64\n' "${hash%% *}" > "$3" ;;
  *) exit 1 ;;
esac
`, 0o700)

	cfg := atmSet(atmYAML, "lint", `bash "$ATM_TEST_SLOPSLINT_FIXTURES/check"`)
	top := repo(t, "https://example.com/owner/repo.git", cfg)
	bin := followUpsServer(t, top)
	followedRun(t, bin, top, 0, issueFile(t, issue))
	lastRun(t, top, "passed")
}

const checkDarwinSlopslint = `set -eu
fixtures=$ATM_TEST_SLOPSLINT_FIXTURES
export PATH="$fixtures:$PATH"
work=$(mktemp -d "$fixtures/check.XXXXXX")
trap 'rm -rf "$work"' EXIT
cache=.tmp/slopslint/v0.3.0
for CASE in fresh cached; do
  export CASE
  mkdir -p "$work/$CASE/scripts"
  cd "$work/$CASE"
  cp "$fixtures/slopslint.sh" scripts/
  if [ "$CASE" = cached ]; then
    mkdir -p "$cache"
    cp -p "$fixtures/asset" "$cache/slopslint-darwin-arm64"
  fi
  version=$(bash scripts/slopslint.sh --version)
  test "$version" = 'slopslint 0.3.0'
  test "$(bash scripts/slopslint.sh --version)" = "$version"
done
`
