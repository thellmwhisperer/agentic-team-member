package run

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"testing"

	"github.com/thellmwhisperer/agentic-team-member/internal/share"
)

// fakes holds the fake agent under each agent CLI's name, first on PATH in every repo test.
var fakes string

// repoShare is the repository's share/atm, the texts an atm install puts beside the binary.
var repoShare = func() string {
	_, file, _, _ := runtime.Caller(0)
	return filepath.Join(filepath.Dir(file), "..", "..", "share", "atm")
}()

// TestMain doubles as fake command-line tools under their executable names, and builds the fake agent.
func TestMain(m *testing.M) {
	// ATM's code running in this process, or in this binary run again, reads the repository's texts.
	share.Dir = func() (string, error) { return repoShare, nil }
	if len(os.Args) > 1 && os.Args[1] == "serve" { // the background process connect starts, as atm serve
		root, err := git("", "rev-parse", "--show-toplevel")
		if err == nil {
			err = Serve(root)
		}
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		os.Exit(0)
	}
	if out, ok := os.LookupEnv("FAKE_GH_OUT"); ok {
		_ = os.WriteFile(os.Getenv("FAKE_GH_ARGS"), []byte(strings.Join(os.Args[1:], " ")), 0o600)
		fmt.Print(out)
		if os.Getenv("FAKE_GH_FAIL") != "" {
			os.Exit(1)
		}
		os.Exit(0)
	}
	if runtime.GOOS == "darwin" {
		directGit()
	}
	// Child test processes inherit HOME from repo(t); keep Go's module cache outside its TempDir.
	if cache, err := exec.Command("go", "env", "GOMODCACHE").Output(); err != nil {
		fmt.Fprintln(os.Stderr, "go module cache:", err)
		os.Exit(1)
	} else if err := os.Setenv("GOMODCACHE", strings.TrimSpace(string(cache))); err != nil {
		fmt.Fprintln(os.Stderr, "go module cache:", err)
		os.Exit(1)
	}
	dir, err := linkFakes()
	if err != nil {
		fmt.Fprintln(os.Stderr, "fake agents:", err)
		os.Exit(1)
	}
	fakes = dir
	// Every git of the test process, and of the processes it starts, reads its global configuration from
	// gitConfig and no system one: the machine's could ignore, convert or sign what a test commits.
	config, err := gitConfig(dir)
	if err != nil {
		fmt.Fprintln(os.Stderr, "git configuration:", err)
		os.Exit(1)
	}
	_ = os.Setenv("GIT_CONFIG_NOSYSTEM", "1")
	_ = os.Setenv("GIT_CONFIG_GLOBAL", config)
	// serve and gh invocations returned above; the fake agents inherit this as their owning test's PID.
	_ = os.Setenv("ATM_FAKE_OWNER_PID", strconv.Itoa(os.Getpid()))
	code := m.Run()
	_ = os.RemoveAll(dir)
	if repoTemplate.dir != "" {
		_ = os.RemoveAll(repoTemplate.dir)
	}
	os.Exit(code)
}

// gitConfig writes dir/.gitconfig and returns its path: a global configuration whose excludes and attributes
// files are none, so git reads neither from $XDG_CONFIG_HOME or ~/.config.
func gitConfig(dir string) (string, error) {
	path := filepath.Join(dir, ".gitconfig")
	none := filepath.ToSlash(filepath.Join(dir, "none"))
	return path, os.WriteFile(path, []byte("[core]\n\texcludesFile = "+none+"\n\tattributesFile = "+none+"\n"), 0o600)
}

// directGit puts first on PATH the git that macOS's /usr/bin/git, an xcrun shim, runs: the shim costs about 8 ms
// on each of the hundred git calls of a run. Other installations keep their PATH.
func directGit() {
	path, err := exec.LookPath("git")
	if err != nil || path != "/usr/bin/git" {
		return
	}
	out, err := exec.Command("git", "--exec-path").Output()
	core := strings.TrimSpace(string(out))
	if _, statErr := os.Stat(filepath.Join(core, "git")); err != nil || statErr != nil {
		return
	}
	_ = os.Setenv("PATH", core+string(os.PathListSeparator)+os.Getenv("PATH"))
}

// linkFakes builds testdata/fakeagent once, into a new directory, and links it there under each agent CLI's name.
func linkFakes() (string, error) {
	dir, err := os.MkdirTemp("", "atm-fakes-")
	if err != nil {
		return "", err
	}
	exe := filepath.Join(dir, "fakeagent")
	build := exec.Command("go", "build", "-o", exe, "./testdata/fakeagent")
	_, file, _, _ := runtime.Caller(0)
	build.Dir = filepath.Dir(file) // a child test process may start in a test's repository
	if out, err := build.CombinedOutput(); err != nil {
		return dir, fmt.Errorf("build: %v\n%s", err, out)
	}
	for _, name := range []string{"claude", "codex", "opencode", "pi", "cursor-agent", "agy"} {
		if err := os.Symlink(exe, filepath.Join(dir, name)); err != nil {
			return dir, err
		}
	}
	return dir, nil
}

// fakeGH makes gh print out, failing when fail is set, and returns the file its arguments go to.
func fakeGH(t *testing.T, out string, fail bool) string {
	t.Helper()
	dir := t.TempDir()
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	b, err := os.ReadFile(exe)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "gh"), b, 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", dir+string(os.PathListSeparator)+os.Getenv("PATH"))
	t.Setenv("FAKE_GH_OUT", out)
	t.Setenv("FAKE_GH_ARGS", filepath.Join(dir, "args"))
	if fail {
		t.Setenv("FAKE_GH_FAIL", "1")
	}
	return filepath.Join(dir, "args")
}

const atmYAML = `install: ""
test: sh a_test.sh
typecheck: ""
lint: ""
test_file: sh {file}
test_patterns: ["**/*_test.sh"]
docs_patterns: ["**/*.md"]
delivery: ""
`

// repo is a git repository with one commit on main, where a.txt is broken and a_test.sh passes, origin and
// .atm.yaml, the working directory for the rest of the test, whose agents are the fakes.
func repo(t *testing.T, origin, atm string) string {
	t.Helper()
	dir := t.TempDir()
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("USERPROFILE", home)
	config, err := gitConfig(home) // its own: a test may write the global configuration
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("GIT_CONFIG_GLOBAL", config)
	t.Setenv("GIT_AUTHOR_NAME", "atm")
	t.Setenv("GIT_AUTHOR_EMAIL", "atm@example.com")
	t.Setenv("GIT_COMMITTER_NAME", "atm")
	t.Setenv("GIT_COMMITTER_EMAIL", "atm@example.com")
	t.Setenv("PATH", fakes+string(os.PathListSeparator)+os.Getenv("PATH"))
	repoTemplate.once.Do(func() { repoTemplate.dir, repoTemplate.err = initRepo() })
	if repoTemplate.err != nil {
		t.Fatal(repoTemplate.err)
	}
	if err := os.CopyFS(dir, os.DirFS(repoTemplate.dir)); err != nil {
		t.Fatal(err)
	}
	gitT(t, dir, "remote", "add", "origin", origin)
	localFetch(t, dir, origin, dir)
	if atm != "" {
		if err := os.WriteFile(filepath.Join(dir, ".atm.yaml"), []byte(atm), 0o600); err != nil {
			t.Fatal(err)
		}
		// The run reads it from the base ref: it goes in the one commit.
		gitT(t, dir, "add", ".atm.yaml")
		gitT(t, dir, "commit", "-q", "--amend", "--no-edit")
	}
	gitT(t, dir, "update-ref", "refs/remotes/origin/main", "main")
	t.Chdir(dir)
	return dir
}

// repoTemplate is repo's base, built once per test process: each repo copies it.
var repoTemplate struct {
	once sync.Once
	dir  string
	err  error
}

// initRepo is a new git repository with one commit on main, where a.txt is broken and a_test.sh passes.
func initRepo() (string, error) {
	dir, err := os.MkdirTemp("", "atm-repo-")
	if err != nil {
		return "", err
	}
	for name, text := range map[string]string{"a.txt": "broken\n", "a_test.sh": "test -f a.txt\n"} {
		if err := os.WriteFile(filepath.Join(dir, name), []byte(text), 0o600); err != nil {
			return "", err
		}
	}
	for _, args := range [][]string{{"init", "-q", "-b", "main"}, {"add", "."}, {"commit", "-q", "-m", "init"}} {
		// No detached maintenance: it would change .git while repo copies it.
		cmd := exec.Command("git", append([]string{"-C", dir, "-c", "maintenance.auto=false"}, args...)...)
		cmd.Env = append(os.Environ(), "GIT_AUTHOR_NAME=atm", "GIT_AUTHOR_EMAIL=atm@example.com",
			"GIT_COMMITTER_NAME=atm", "GIT_COMMITTER_EMAIL=atm@example.com")
		if out, err := cmd.CombinedOutput(); err != nil {
			return "", fmt.Errorf("git %v: %v\n%s", args, err, out)
		}
	}
	return dir, nil
}

// gitT runs git in dir and returns its trimmed output, failing the test when git fails.
func gitT(t *testing.T, dir string, args ...string) string {
	t.Helper()
	out, err := exec.Command("git", append([]string{"-C", dir}, args...)...).CombinedOutput()
	if err != nil {
		t.Fatalf("git %v: %v\n%s", args, err, out)
	}
	return strings.TrimSpace(string(out))
}

func issueFile(t *testing.T, text string) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), "issue.md")
	if err := os.WriteFile(path, []byte(text), 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}

func events(t *testing.T, out io.Reader) []map[string]any {
	t.Helper()
	var evs []map[string]any
	dec := json.NewDecoder(out)
	for dec.More() {
		var ev map[string]any
		if err := dec.Decode(&ev); err != nil {
			t.Fatal(err)
		}
		evs = append(evs, ev)
	}
	return evs
}

// issueStep is the issue step's end event, after checking its start came first and nothing followed a failure.
func issueStep(t *testing.T, out io.Reader) map[string]any {
	t.Helper()
	evs := events(t, out)
	if len(evs) < 2 || evs[0]["step"] != "issue" || evs[0]["state"] != "started" || evs[1]["step"] != "issue" ||
		evs[1]["state"] == "failed" && len(evs) != 2 {
		t.Fatalf("want the issue step's start and end, got %v", evs)
	}
	return evs[1]
}

func TestRunReadsIssueFile(t *testing.T) {
	for _, c := range []struct {
		name, issue string
	}{
		{name: "LF", issue: "# Retry on timeout\n\nType: hotfix\n\nRetry once.\n"},
		{name: "CRLF", issue: "# Retry on timeout\r\n\r\nType: hotfix  \r\n\r\nRetry once.\r\n"},
	} {
		t.Run(c.name, func(t *testing.T) {
			repo(t, "https://example.com/owner/repo.git", atmYAML)
			path := issueFile(t, c.issue)
			var out bytes.Buffer
			if err := Run("t", []string{path}, &out, io.Discard); err != nil {
				t.Fatal(err)
			}
			end := issueStep(t, &out)
			if end["state"] != "passed" || end["title"] != "Retry on timeout" || end["type"] != nil {
				t.Fatalf("end event: %v", end)
			}
			if _, ok := end["number"]; ok {
				t.Fatalf("a file issue has no number: %v", end)
			}
		})
	}
}

func TestRunReadsGitHubIssueFromOrigin(t *testing.T) {
	repo(t, "git@github.com:owner/repo.git", atmYAML)
	args := fakeGH(t, `{"title":"Retry","body":"Type: feature\nRetry once."}`, false)
	var out bytes.Buffer
	if err := Run("t", []string{"--model", "m", "7"}, &out, io.Discard); err != nil {
		t.Fatal(err)
	}
	end := issueStep(t, &out)
	if end["state"] != "passed" || end["number"] != float64(7) || end["type"] != nil {
		t.Fatalf("end event: %v", end)
	}
	got, _ := os.ReadFile(args)
	if string(got) != "issue view 7 --repo owner/repo --json title,body" {
		t.Fatalf("gh args: %q", got)
	}
}

func TestRunReadsFlagsAfterTheIssue(t *testing.T) {
	root := repo(t, "git@github.com:owner/repo.git", atmYAML)
	fakeGH(t, `{"title":"Retry","body":"Type: fix\nRetry once."}`, false)
	gitT(t, root, "checkout", "-q", "-b", "feature")
	gitT(t, root, "commit", "-q", "--allow-empty", "-m", "feature")
	sha := gitT(t, root, "rev-parse", "feature")
	var out bytes.Buffer
	if err := Run("t", []string{"7", "--base-ref", "feature"}, &out, io.Discard); err != nil {
		t.Fatal(err)
	}
	if end := cloneStep(t, &out); end["state"] != "passed" || end["sha"] != sha {
		t.Fatalf("want the clone on feature %s, got %v", sha, end)
	}
}

func TestRunDiesWhenIssueIsUnusable(t *testing.T) {
	cases := []struct {
		name, file, gh, why string
		viaGH, ghFails      bool
	}{
		{name: "unreadable file", why: "issue"},
		{name: "gh fails", viaGH: true, gh: "not found", ghFails: true, why: "gh issue view"},
		{name: "gh returns no JSON", viaGH: true, why: "JSON"},
		{name: "empty title", file: "# \nType: fix\nbody", why: "title"},
		{name: "empty body", file: "# Title\n", why: "body"},
		{name: "missing type", file: "# Title\nbody", why: ""},
		{name: "unknown type", viaGH: true, gh: `{"title":"T","body":"Type: bugfix\nbody"}`, why: ""},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			repo(t, "https://github.com/owner/repo", atmYAML)
			arg := filepath.Join(t.TempDir(), "missing.md")
			if c.file != "" {
				arg = issueFile(t, c.file)
			}
			if c.viaGH {
				fakeGH(t, c.gh, c.ghFails)
				arg = "3"
			}
			var out bytes.Buffer
			err := Run("t", []string{arg}, &out, io.Discard)
			if c.why == "" {
				if err != nil {
					t.Fatalf("type metadata must not reject an issue: %v", err)
				}
				if end := issueStep(t, &out); end["state"] != "passed" || end["type"] != nil {
					t.Fatalf("issue classification: %v", end)
				}
				return
			}
			if err == nil || !strings.Contains(err.Error(), c.why) {
				t.Fatalf("want an error naming %q, got %v", c.why, err)
			}
			if end := issueStep(t, &out); end["state"] != "failed" || end["error"] != err.Error() {
				t.Fatalf("end event: %v", end)
			}
		})
	}
}

func TestRunNumberNeedsGitHubOrigin(t *testing.T) {
	repo(t, "https://gitlab.com/owner/repo.git", atmYAML)
	var out bytes.Buffer
	if err := Run("t", []string{"7"}, &out, io.Discard); err == nil || !strings.Contains(err.Error(), "GitHub") {
		t.Fatalf("want a GitHub origin error, got %v", err)
	}
}

func TestRunDiesOnIncompleteConfigBeforeReadingIssue(t *testing.T) {
	repo(t, "https://github.com/owner/repo", "test: go test ./...\n")
	var out bytes.Buffer
	err := Run("t", []string{issueFile(t, "# T\nType: fix\nbody")}, &out, io.Discard)
	if err == nil || !strings.Contains(err.Error(), "config incomplete") {
		t.Fatalf("want config incomplete, got %v", err)
	}
	if out.Len() != 0 {
		t.Fatalf("no step should start: %s", out.String())
	}
}

// Every agent CLI on PATH is one fake agent this process built, not this test binary run again.
func TestFakeAgentBuiltOnce(t *testing.T) {
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	self, err := os.Stat(exe)
	if err != nil {
		t.Fatal(err)
	}
	var first os.FileInfo
	for _, name := range []string{"claude", "codex", "opencode", "pi", "cursor-agent"} {
		fi, err := os.Stat(filepath.Join(fakes, name))
		if err != nil {
			t.Fatal(err)
		}
		if os.SameFile(fi, self) {
			t.Fatalf("%s is the test binary", name)
		}
		if first == nil {
			first = fi
		} else if !os.SameFile(fi, first) {
			t.Fatalf("%s is not the binary %s is", name, first.Name())
		}
	}
}

// repo copies one base commit, built once per process, whatever the clock says when each test asks for it.
func TestRepoTemplate(t *testing.T) {
	var heads []string
	for _, c := range []struct{ date, origin string }{{"2001-01-01T00:00:00Z", "https://example.com/a.git"},
		{"2002-02-02T00:00:00Z", "https://example.com/b.git"}} {
		t.Setenv("GIT_AUTHOR_DATE", c.date)
		t.Setenv("GIT_COMMITTER_DATE", c.date)
		dir := repo(t, c.origin, "")
		if got := gitT(t, dir, "remote", "get-url", "origin"); got != c.origin {
			t.Fatalf("origin %q, want %q", got, c.origin)
		}
		if got := gitT(t, dir, "status", "--porcelain"); got != "" {
			t.Fatalf("a new repo is not clean: %q", got)
		}
		heads = append(heads, gitT(t, dir, "rev-parse", "HEAD"))
	}
	if heads[0] != heads[1] {
		t.Fatalf("each repo made its own base commit: %v", heads)
	}
}

func Run(label string, args []string, out, summary io.Writer) error {
	_, base, resume, _, _, err := parseArgs(args)
	if err != nil {
		return err
	}
	root, err := git("", "rev-parse", "--show-toplevel")
	if err != nil {
		return runAt(label, "main", args, nil, out, summary)
	}
	if *base == "" {
		*base = "main"
		args = append([]string{"--base-ref", *base}, args...)
	}
	if _, _, err = resuming(root, *resume, base); err != nil {
		return err
	}
	return runAt(label, *base, args, nil, out, summary)
}

func localFetch(t *testing.T, root, origin, source string) {
	t.Helper()
	gitT(t, root, "config", "atm.test-origin", origin)
	gitT(t, root, "config", "atm.test-fetch", source)
	realGit, err := exec.LookPath("git")
	if err != nil {
		t.Fatal(err)
	}
	quoted := "'" + strings.ReplaceAll(realGit, "'", "'\"'\"'") + "'"
	script := `#!/bin/sh
real=` + quoted + `
if [ "$3" = origin ] && { [ "$1:$2" = fetch:-q ] || [ "$1:$2" = ls-remote:-- ]; }; then
    origin=$("$real" config --get remote.origin.url)
    mapped=$("$real" config --get atm.test-origin)
    if [ "$origin" = "$mapped" ]; then
        source=$("$real" config --get atm.test-fetch)
        op=$1 option=$2
        shift 3
        exec "$real" "$op" "$option" "$source" "$@"
    fi
fi
exec "$real" "$@"
`
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "git"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", dir+string(os.PathListSeparator)+os.Getenv("PATH"))
}
