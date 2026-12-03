//go:build unix

package cli

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"runtime"
	"strings"
	"testing"
	"time"

	"github.com/thellmwhisperer/agentic-team-member/internal/config"
	"gopkg.in/yaml.v3"
)

// fakeAtm is a script that answers --version as atm at tag would, or an exit 1 when tag is empty.
func fakeAtm(tag string) string {
	if tag == "" {
		return "#!/bin/sh\nexit 1\n"
	}
	return "#!/bin/sh\necho 'atm " + tag + " (abc1234) 2026-10-13T00:00:00Z'\n"
}

// fakeRelease serves tag the way GitHub serves a release #262 publishes: the API, the archive and checksums.txt.
// A wrong sum is checksums.txt naming another archive's sha256. The archive holds atm, then share/atm with the
// texts, as the release workflow's tar writes them.
func fakeRelease(t *testing.T, tag, binary string, wrongSum bool) {
	t.Helper()
	fakeReleaseWith(t, tag, binary, wrongSum, true)
}

// fakeReleaseWith is fakeRelease, its archive without share/atm unless texts, as releases before #752 publish.
func fakeReleaseWith(t *testing.T, tag, binary string, wrongSum, texts bool) {
	t.Helper()
	var gz bytes.Buffer
	zw := gzip.NewWriter(&gz)
	tw := tar.NewWriter(zw)
	if err := tw.WriteHeader(&tar.Header{Name: "atm", Mode: 0o755, Size: int64(len(binary))}); err != nil {
		t.Fatal(err)
	}
	_, _ = tw.Write([]byte(binary))
	if texts {
		system := "SYSTEM.md of " + tag + "\n"
		for _, h := range []*tar.Header{{Name: "share/", Mode: 0o755, Typeflag: tar.TypeDir},
			{Name: "share/atm/", Mode: 0o755, Typeflag: tar.TypeDir},
			{Name: "share/atm/SYSTEM.md", Mode: 0o644, Size: int64(len(system))}} {
			if err := tw.WriteHeader(h); err != nil {
				t.Fatal(err)
			}
		}
		_, _ = tw.Write([]byte(system))
	}
	_ = tw.Close()
	_ = zw.Close()
	name := fmt.Sprintf("atm-%s-%s-%s.tar.gz", tag, runtime.GOOS, runtime.GOARCH)
	sum := sha256.Sum256(gz.Bytes())
	if wrongSum {
		sum = sha256.Sum256([]byte("another archive"))
	}
	files := map[string][]byte{name: gz.Bytes(), "checksums.txt": []byte(hex.EncodeToString(sum[:]) + "  " + name + "\n")}
	var srv *httptest.Server
	srv = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		const releases = "/repos/thellmwhisperer/agentic-team-member/releases/"
		if r.URL.Path == releases+"latest" || r.URL.Path == releases+"tags/"+tag {
			assets := []map[string]string{}
			for n := range files {
				assets = append(assets, map[string]string{"name": n, "browser_download_url": srv.URL + "/download/" + n})
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"tag_name": tag, "assets": assets})
			return
		}
		if b, ok := files[strings.TrimPrefix(r.URL.Path, "/download/")]; ok {
			_, _ = w.Write(b)
			return
		}
		http.NotFound(w, r)
	}))
	t.Cleanup(srv.Close)
	t.Setenv("ATM_GITHUB_API", srv.URL)
}

// installed is an atm at tag in a new directory, outside any git repository, which is the working directory.
// GIT_CEILING_DIRECTORIES keeps git from climbing out of it, so a TMPDIR inside a repository whose runs go
// is not that repository.
func installed(t *testing.T, tag string) string {
	t.Helper()
	dir := t.TempDir()
	t.Setenv("GIT_CEILING_DIRECTORIES", filepath.Dir(dir))
	t.Chdir(dir)
	target := filepath.Join(t.TempDir(), "atm")
	if err := os.WriteFile(target, []byte(fakeAtm(tag)), 0o755); err != nil {
		t.Fatal(err)
	}
	return target
}

func assertVersion(t *testing.T, bin, tag string) {
	t.Helper()
	out, err := exec.Command(bin, "--version").Output()
	if err != nil {
		t.Fatalf("%s --version exited with error: %v", bin, err)
	}
	fields := strings.Fields(string(out))
	if len(fields) < 2 || fields[0] != "atm" || fields[1] != tag {
		t.Fatalf("%s --version should report literal tag %q, got %q", bin, tag, out)
	}
}

// installedTexts is target's share/atm, the directory above target's, holding a brief.md.tmpl of tag.
func installedTexts(t *testing.T, target, tag string) string {
	t.Helper()
	share := filepath.Join(filepath.Dir(filepath.Dir(target)), "share", "atm")
	if err := os.MkdirAll(share, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(share, "brief.md.tmpl"), []byte("brief of "+tag+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	return share
}

func TestUpdateReplacesTheBinaryWithTheLatestRelease(t *testing.T) {
	target := installed(t, "v0.1.0")
	share := installedTexts(t, target, "v0.1.0")
	writeDefaults(t, share, editedDefaults)
	fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), false)
	var out bytes.Buffer
	if err := update(&out, "v0.1.0", target); err != nil {
		t.Fatalf("update: %v\n%s", err, out.String())
	}
	assertVersion(t, target, "v0.2.0")
	if entries, _ := os.ReadDir(filepath.Dir(target)); len(entries) != 1 {
		t.Fatalf("update left %v next to atm", entries)
	}
	assertReleaseTexts(t, share, editedDefaults)
}

// editedDefaults is a defaults.yaml the machine's owner changed from the one install.sh writes.
const editedDefaults = "sandbox:\n  write_allowed: [clone, scratch]\n"

// writeDefaults puts a defaults.yaml holding content in share/atm, as install.sh and its owner leave it.
func writeDefaults(t *testing.T, share, content string) {
	t.Helper()
	if err := os.MkdirAll(share, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(share, "defaults.yaml"), []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

// assertReleaseTexts checks share/atm holds only the v0.2.0 release's texts and the defaults.yaml holding
// defaults, and nothing beside it.
func assertReleaseTexts(t *testing.T, share, defaults string) {
	t.Helper()
	if got := read(t, filepath.Join(share, "SYSTEM.md")); got != "SYSTEM.md of v0.2.0\n" {
		t.Fatalf("installed SYSTEM.md: %q", got)
	}
	if got := read(t, filepath.Join(share, "defaults.yaml")); defaults != "" && got != defaults {
		t.Fatalf("installed defaults.yaml: %q, want %q", got, defaults)
	}
	if entries, _ := os.ReadDir(share); len(entries) != 2 {
		t.Fatalf("share/atm holds %v, want the release's texts and defaults.yaml only", entries)
	}
	if entries, _ := os.ReadDir(filepath.Dir(share)); len(entries) != 1 {
		t.Fatalf("left %v beside share/atm", entries)
	}
}

// A release from before the texts left the binary has no share/atm: the update leaves share/atm alone.
func TestUpdateToAReleaseWithoutTextsLeavesThemAlone(t *testing.T) {
	target := installed(t, "v0.1.0")
	share := installedTexts(t, target, "v0.1.0")
	fakeReleaseWith(t, "v0.2.0", fakeAtm("v0.2.0"), false, false)
	var out bytes.Buffer
	if err := update(&out, "v0.1.0", target); err != nil {
		t.Fatalf("update: %v\n%s", err, out.String())
	}
	assertVersion(t, target, "v0.2.0")
	if got := read(t, filepath.Join(share, "brief.md.tmpl")); got != "brief of v0.1.0\n" {
		t.Fatalf("brief.md.tmpl after the update: %q", got)
	}
}

func TestUpdateWithAWrongChecksumTouchesNothing(t *testing.T) {
	target := installed(t, "v0.1.0")
	fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), true)
	var out bytes.Buffer
	if err := update(&out, "v0.1.0", target); err == nil || !strings.Contains(err.Error(), "checksum") {
		t.Fatalf("update with a wrong sum: %v", err)
	}
	assertUntouched(t, target, "v0.1.0")
}

func TestUpdateRollsBackANewBinaryThatDoesNotAnswer(t *testing.T) {
	target := installed(t, "v0.1.0")
	share := installedTexts(t, target, "v0.1.0")
	fakeRelease(t, "v0.2.0", fakeAtm(""), false)
	var out bytes.Buffer
	if err := update(&out, "v0.1.0", target); err == nil || !strings.Contains(err.Error(), "previous") {
		t.Fatalf("update to a binary that does not answer: %v", err)
	}
	assertUntouched(t, target, "v0.1.0")
	if entries, _ := os.ReadDir(share); len(entries) != 1 || read(t, filepath.Join(share, "brief.md.tmpl")) !=
		"brief of v0.1.0\n" {
		t.Fatalf("share/atm after the rollback holds %v, want the previous brief.md.tmpl only", entries)
	}
	if entries, _ := os.ReadDir(filepath.Dir(share)); len(entries) != 1 {
		t.Fatalf("the rollback left %v beside share/atm", entries)
	}
}

func TestUpdateRefusesToOverwriteAPreviousBinary(t *testing.T) {
	target := installed(t, "v0.1.0")
	previous := target + ".previous"
	knownGood := "known-good previous atm"
	if err := os.WriteFile(previous, []byte(knownGood), 0o600); err != nil {
		t.Fatal(err)
	}
	err := swap(target, []byte(fakeAtm("v0.2.0")), nil, "v0.2.0")
	if err == nil || !strings.Contains(err.Error(), previous) {
		t.Fatalf("update with existing backup: %v", err)
	}
	if b, err := os.ReadFile(target); err != nil || string(b) != fakeAtm("v0.1.0") {
		t.Fatalf("current atm changed: %q, %v", b, err)
	}
	if b, err := os.ReadFile(previous); err != nil || string(b) != knownGood {
		t.Fatalf("previous atm changed: %q, %v", b, err)
	}
}

func TestUpdateWhenAlreadyLatestChangesNothing(t *testing.T) {
	target := installed(t, "v0.2.0")
	fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), false)
	var out bytes.Buffer
	if err := update(&out, "v0.2.0", target); err != nil || !strings.Contains(out.String(), "v0.2.0") {
		t.Fatalf("update when already latest: %v\n%s", err, out.String())
	}
	assertUntouched(t, target, "v0.2.0")
}

func TestUpdateRefusesADevBuild(t *testing.T) {
	for _, current := range []string{"dev", "v0.1.0-3-gabc1234"} {
		target := installed(t, current)
		fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), false)
		var out bytes.Buffer
		err := update(&out, current, target)
		if err == nil || !strings.Contains(err.Error(), current) || !strings.Contains(err.Error(), "v0.2.0") ||
			!strings.Contains(err.Error(), "install.sh") {
			t.Fatalf("update of %s: %v", current, err)
		}
		assertUntouched(t, target, current)
	}
}

func TestUpdateRefusesWhileARunGoes(t *testing.T) {
	repoDir := setupConcurrentRunRepo(t)

	_, release := setupBarrierAgent(t)
	if out := atmIn(t, 0, "run", "retry.md"); out != "retry-1\n" {
		t.Fatalf("atm run: %q", out)
	}
	target := filepath.Join(t.TempDir(), "atm")
	if err := os.WriteFile(target, []byte(fakeAtm("v0.1.0")), 0o755); err != nil {
		t.Fatal(err)
	}
	fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), false)
	var out bytes.Buffer
	if err := update(&out, "v0.1.0", target); err == nil || !strings.Contains(err.Error(), "retry-1") {
		t.Fatalf("update while retry-1 runs: %v", err)
	}
	assertUntouched(t, target, "v0.1.0")
	t.Run("update from a temp directory inside the repository", func(t *testing.T) {
		t.Setenv("TMPDIR", repoDir)
		inside := installed(t, "v0.1.0")
		rel, err := filepath.Rel(repoDir, filepath.Dir(inside))
		if err != nil || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) {
			t.Fatalf("update target directory %q is not inside repository %q", filepath.Dir(inside), repoDir)
		}
		if err := update(&out, "v0.1.0", inside); err != nil {
			t.Fatalf("update from a temp directory inside a repository whose run goes: %v", err)
		}
		assertVersion(t, inside, "v0.2.0")
	})
	if err := os.WriteFile(release, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	for deadline := time.Now().Add(10 * time.Second); time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		var runs struct{ Runs []map[string]string }
		if err := json.Unmarshal([]byte(atmIn(t, 0, "axi", "runs", "--json")), &runs); err != nil {
			t.Fatal(err)
		}
		if len(runs.Runs) == 1 && runs.Runs[0]["outcome"] == "waiting" {
			return
		}
	}
	t.Fatal("retry-1 did not finish after releasing the agent")
}

func assertUntouched(t *testing.T, target, tag string) {
	t.Helper()
	if b, err := os.ReadFile(target); err != nil || string(b) != fakeAtm(tag) {
		t.Fatalf("atm was touched: %q, %v", b, err)
	}
	if entries, _ := os.ReadDir(filepath.Dir(target)); len(entries) != 1 {
		t.Fatalf("left %v next to atm", entries)
	}
}

// installSh runs the repository's install.sh into a new prefix, the fake release server's.
func installSh(t *testing.T, prefix string) (string, error) {
	t.Helper()
	cmd := exec.Command("sh", filepath.Join("..", "..", "install.sh"))
	cmd.Env = append(os.Environ(), "ATM_PREFIX="+prefix)
	out, err := cmd.CombinedOutput()
	return string(out), err
}

// installV2 runs install.sh into prefix and checks the atm it installed is v0.2.0.
func installV2(t *testing.T, prefix string) {
	t.Helper()
	if out, err := installSh(t, prefix); err != nil {
		t.Fatalf("install.sh: %v\n%s", err, out)
	}
	assertVersion(t, filepath.Join(prefix, "atm"), "v0.2.0")
}

func TestInstallShInstallsTheLatestRelease(t *testing.T) {
	fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), false)
	prefix := filepath.Join(t.TempDir(), "bin")
	share := filepath.Join(filepath.Dir(prefix), "share", "atm")
	if err := os.MkdirAll(share, 0o755); err != nil {
		t.Fatal(err)
	}
	previous := []byte("a text the previous install left\n")
	if err := os.WriteFile(filepath.Join(share, "brief.md.tmpl"), previous, 0o644); err != nil {
		t.Fatal(err)
	}
	installV2(t, prefix)
	assertReleaseTexts(t, share, "")
	var policy config.Policy
	dec := yaml.NewDecoder(strings.NewReader(read(t, filepath.Join(share, "defaults.yaml"))))
	dec.KnownFields(true)
	if err := dec.Decode(&policy); err != nil {
		t.Fatal(err)
	}
	want := config.Checks{
		Order: []string{"test", "e2e", "typecheck", "lint"}, StopOnFirstRed: true, Extra: map[string]string{},
		RequireChange: true, GuardTestCount: true, TestCountLanguages: []string{"go"},
		RemovalPhrases: []string{"remove", "remove the", "remove test", "remove the test", "remove subtest",
			"remove the subtest", "delete", "delete the", "delete test", "delete the test", "delete subtest",
			"delete the subtest"},
		RequireTestFile: true, FailureTailLines: 60, AgentTailLines: 20, RestoreIgnoredFiles: true, CoverageEnv: "e2e",
		Preflight: []string{"base_green", "worker_files", "delivery", "compile"}, BaseGreenWorkflows: []string{},
	}
	if bool(policy.Sandbox.RestrictWrites) || !reflect.DeepEqual(policy.Checks, want) {
		t.Fatalf("installed policy: %+v, want sandbox writes anywhere and checks %+v", policy, want)
	}
	wantPonytail := config.PonytailRules{RequireShorterDiff: true, RequireFinding: true, Families: []string{
		"agent_artifact_in_repo", "documented_as_convention", "environment_layout_coupling", "format_churn",
		"inline_foreign_language", "mock_heavy_test", "runtime_dependency", "self_validating_test",
		"speculative_feature", "speculative_hardening", "subprocess_foreign_interpreter", "test_weakening"},
		MaxRechecks: 2, TombstonesDir: ".slop/tombstones", CommitMessage: "ponytail: {n} cuts"}
	if !reflect.DeepEqual(policy.PonytailRules, wantPonytail) {
		t.Fatalf("installed ponytail rules: %+v, want %+v", policy.PonytailRules, wantPonytail)
	}
	writeDefaults(t, share, editedDefaults) // the owner's defaults.yaml outlives a reinstall
	installV2(t, prefix)
	assertReleaseTexts(t, share, editedDefaults)
}

// A prefix that is a symlink gets its texts where the atm in it looks for them: beside the directory it points to.
func TestInstallShPutsTheTextsBesideASymlinkedPrefix(t *testing.T) {
	fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), false)
	root := t.TempDir()
	dotfiles, prefix := filepath.Join(root, "dotfiles", "bin"), filepath.Join(root, "local", "bin")
	if err := os.MkdirAll(dotfiles, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Dir(prefix), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(dotfiles, prefix); err != nil {
		t.Fatal(err)
	}
	installV2(t, prefix)
	if got := read(t, filepath.Join(root, "dotfiles", "share", "atm", "SYSTEM.md")); got != "SYSTEM.md of v0.2.0\n" {
		t.Fatalf("SYSTEM.md beside the symlink's target: %q", got)
	}
	if _, err := os.Stat(filepath.Join(root, "local", "share")); !os.IsNotExist(err) {
		t.Fatalf("install.sh put texts beside the symlink itself: %v", err)
	}
}

// A release from before the texts left the binary has no share/atm: it installs, and share/atm gets only
// defaults.yaml.
func TestInstallShInstallsAReleaseWithoutTexts(t *testing.T) {
	fakeReleaseWith(t, "v0.2.0", fakeAtm("v0.2.0"), false, false)
	prefix := filepath.Join(t.TempDir(), "bin")
	installV2(t, prefix)
	share := filepath.Join(filepath.Dir(prefix), "share", "atm")
	if entries, _ := os.ReadDir(share); len(entries) != 1 || entries[0].Name() != "defaults.yaml" {
		t.Fatalf("install.sh of a release without texts left share/atm holding %v, want defaults.yaml only", entries)
	}
}

func TestInstallShRefusesAWrongChecksumWritingNothing(t *testing.T) {
	fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), true)
	prefix := t.TempDir()
	if out, err := installSh(t, prefix); err == nil || !strings.Contains(out, "sha256") {
		t.Fatalf("install.sh with a wrong sum: %v\n%s", err, out)
	}
	if entries, _ := os.ReadDir(prefix); len(entries) != 0 {
		t.Fatalf("install.sh wrote %v", entries)
	}
}

func TestInstallShLeavesAForeignAtmAlone(t *testing.T) {
	fakeRelease(t, "v0.2.0", fakeAtm("v0.2.0"), false)
	prefix := t.TempDir()
	foreign := "#!/bin/sh\necho 'automated teller machine'\n"
	if err := os.WriteFile(filepath.Join(prefix, "atm"), []byte(foreign), 0o755); err != nil {
		t.Fatal(err)
	}
	if out, err := installSh(t, prefix); err == nil || !strings.Contains(out, "not atm") {
		t.Fatalf("install.sh over a foreign atm: %v\n%s", err, out)
	}
	if b, _ := os.ReadFile(filepath.Join(prefix, "atm")); string(b) != foreign {
		t.Fatalf("install.sh replaced a foreign atm with %q", b)
	}
}

// TestPublishedReleaseAnswersItsVersion is the real artefact: ATM_RELEASE_TAG's archive for this machine,
// from GitHub, verified against its checksums.txt, answers --version with that tag.
func TestPublishedReleaseAnswersItsVersion(t *testing.T) {
	tag := os.Getenv("ATM_RELEASE_TAG")
	if tag == "" {
		t.Skip("ATM_RELEASE_TAG names no published release")
	}
	rel, err := release("tags/" + tag)
	if err != nil {
		t.Fatal(err)
	}
	bin, texts, err := rel.contents()
	if err != nil {
		t.Fatal(err)
	}
	atm := filepath.Join(t.TempDir(), "atm")
	if err := os.WriteFile(atm, bin, 0o755); err != nil {
		t.Fatal(err)
	}
	assertVersion(t, atm, tag)
	if texts["brief.md.tmpl"] == nil {
		t.Fatalf("%s's archive carries no share/atm/brief.md.tmpl", tag)
	}
}
