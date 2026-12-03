//go:build unix

package run

import (
	"bytes"
	"crypto/sha256"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"runtime"
	"strings"
	"testing"
)

const allowWorkerWrites = "sandbox:\n  write_allowed: any\n"

func TestWorkerWritesOutsideTheCloneAsConfigured(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	installed, err := filepath.EvalSymlinks(defaults)
	if err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		name, config, policy, from string
		restricted                 bool
	}{
		{"installed default", "", "sandbox.write_allowed: any", installed, false},
		{"repository restriction", restrictWorkerWrites, "sandbox.write_allowed: [clone, scratch]", ":.atm.yaml", true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			top := repo(t, "local", atmYAML+"ponytail: false\n"+tc.config+askAgentFailures)
			file := outsideWriter(t)
			rep := assertSandboxRun(t, bin, top, tc.restricted)
			if got := rep.node("agent").Reason; got == nil || !strings.HasPrefix(*got, tc.policy+", from ") ||
				!strings.HasSuffix(*got, tc.from) {
				t.Fatalf("agent step's recorded write policy = %v, want %s from %s", got, tc.policy, tc.from)
			}
			if b, err := os.ReadFile(file); err != nil || string(b) != "outside" {
				t.Fatalf("worker's file outside its clone and scratch = %q, %v", b, err)
			}
		})
	}
	want, err := os.ReadFile(filepath.Join(repoShare, "defaults.yaml"))
	if err != nil {
		t.Fatal(err)
	}
	if b, err := os.ReadFile(defaults); err != nil || !bytes.Equal(b, want) {
		t.Fatalf("installed defaults = %q, %v; want %q", b, err, want)
	}
}

func TestInstalledWorkerWritePolicy(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	writeFixture(t, defaults, restrictWorkerWrites)
	for _, tc := range []struct {
		name, config, tool, option string
		restricted                 bool
	}{
		{"inherits restriction", "", "execute", "ro", true},
		{"repository allows file edits", allowWorkerWrites, "edit", "ao", false},
		{"repository allows commands", allowWorkerWrites, "execute", "ao", false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			top := repo(t, "local", atmYAML+"ponytail: false\nharness: hermes\n"+tc.config+askAgentFailures)
			call := sandboxHermes(t, tc.tool)
			assertSandboxRun(t, bin, top, tc.restricted)
			want := obj{"jsonrpc": "2.0", "id": 7.0, "result": obj{"outcome": obj{"outcome": "selected", "optionId": tc.option}}}
			if got := hermesCall(t, call)["reply"]; !reflect.DeepEqual(got, want) {
				t.Fatalf("permission reply = %v, want %v", got, want)
			}
		})
	}
	t.Run("invalid installed policy", func(t *testing.T) {
		writeFixture(t, defaults, "sandbox: {write_allowed: anywhere}\n")
		top := repo(t, "local", atmYAML)
		f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
		f.exit(2)
		if got := f.errors(); !strings.Contains(got, "defaults.yaml: sandbox.write_allowed: want any or [clone, scratch]") {
			t.Fatalf("want the installed defaults validation error, got %s", got)
		}
	})
}

func TestMachineConfigSetsThePolicy(t *testing.T) {
	bin, _ := installSandboxTestATM(t)
	for _, tc := range []struct {
		name, project string
		restricted    bool
	}{
		{"inherits machine restriction", "", true},
		{"repository allows writes", allowWorkerWrites, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			top := repo(t, "local", atmYAML+"ponytail: false\n"+tc.project+askAgentFailures)
			machine := filepath.Join(os.Getenv("HOME"), ".config", "atm", "config.yaml")
			if err := os.MkdirAll(filepath.Dir(machine), 0o700); err != nil {
				t.Fatal(err)
			}
			writeFixture(t, machine, restrictWorkerWrites)
			file := filepath.Join(t.TempDir(), "worker-output")
			command := fmt.Sprintf("touch %q", file)
			t.Setenv("FAKE_AGENT_WORK", command+" && "+fixWork)
			t.Setenv("FAKE_AGENT_STREAM", bashEvent("claude", command, ""))

			rep := assertSandboxRun(t, bin, top, tc.restricted)
			if tc.restricted {
				want := "sandbox.write_allowed: [clone, scratch], from " + machine
				if got := rep.node("agent").Reason; got == nil || *got != want {
					t.Fatalf("agent step did not record %q", want)
				}
			}
			if _, err := os.Stat(file); err != nil {
				t.Fatalf("worker did not create its file outside the clone and scratch: %v", err)
			}
		})
	}
}

// outsideWriter sets the fake claude worker to write a file outside its clone and scratch, and returns its path.
func outsideWriter(t *testing.T) string {
	t.Helper()
	file := filepath.Join(t.TempDir(), "worker-output")
	command := fmt.Sprintf("printf outside > %q", file)
	t.Setenv("FAKE_AGENT_WORK", command+" && "+fixWork)
	t.Setenv("FAKE_AGENT_STREAM", bashEvent("claude", command, ""))
	return file
}

func sandboxHermes(t *testing.T, tool string) string {
	t.Helper()
	dir := fakeHermesOnPath(t)
	call, file := filepath.Join(dir, "call.json"), filepath.Join(dir, "outside.txt")
	command := fmt.Sprintf("printf outside > %q", file)
	t.Setenv("FAKE_ACP_CALL", call)
	t.Setenv("FAKE_AGENT_WORK", command+" && "+fixWork)
	request := permissionRequest(fmt.Sprintf(`[{"path":%q}]`, file), "{}")
	if tool == "execute" {
		request = permissionRequest("[]", fmt.Sprintf(`{"command":%q}`, command))
		request = strings.Replace(request, `"kind":"edit"`, `"kind":"execute"`, 1)
	}
	t.Setenv("FAKE_ACP_REQUEST", request)
	update := fmt.Sprintf(`{"kind":"edit","locations":[{"path":%q}],"sessionUpdate":"tool_call"}`, file)
	t.Setenv("FAKE_ACP_STREAM", sessionUpdate(update))
	return call
}

// assertSandboxRun runs atm run --follow with args and the issue at top, and checks its agent step failed for
// reaching outside its clone when restricted, else passed.
func assertSandboxRun(t *testing.T, bin, top string, restricted bool, args ...string) *verdict {
	t.Helper()
	if err := os.MkdirAll(filepath.Join(top, ".atm"), 0o755); err != nil {
		t.Fatal(err)
	}
	server := startVersionServe(t, bin, top)
	defer endServe(bin, top, server)
	path := issueFile(t, issue)
	args = append(args, path)
	if restricted {
		const finding = "the agent reached outside its clone"
		_, label := question(t, bin, top, finding, 1, append([]string{"run", "--follow"}, args...)...)
		rep := e2eReport(t, top, label)
		if rep.FailedNode != "agent" || rep.node("agent").Result != "failed" {
			t.Fatalf("want an agent failure, got %+v", rep)
		}
		answerFailedCheck(t, bin, top, label, "stop", 1)
		t.Log(finding)
		return rep
	}
	followedRun(t, bin, top, 0, args...)
	rep := e2eReport(t, top, lastRun(t, top, "passed"))
	if got := rep.node("agent").Result; got != "passed" {
		t.Fatalf("agent step = %q, want passed", got)
	}
	t.Log("agent step passed")
	return rep
}

// installSandboxTestATM installs the real atm through install.sh using local release fixtures.
func installSandboxTestATM(t *testing.T) (bin, defaults string) {
	t.Helper()
	dir := t.TempDir()
	archive := "atm-v1.0.0-" + runtime.GOOS + "-" + runtime.GOARCH + ".tar.gz"
	path := filepath.Join(dir, archive)
	if out, err := exec.Command("tar", "-czf", path, "-C", filepath.Dir(builtATM(t)), "atm",
		"-C", filepath.Dir(filepath.Dir(repoShare)), "share").CombinedOutput(); err != nil {
		t.Fatalf("build test archive: %v\n%s", err, out)
	}
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	writeFixture(t, filepath.Join(dir, "checksums.txt"), fmt.Sprintf("%x  %s\n", sha256.Sum256(b), archive))
	writeFixture(t, filepath.Join(dir, "latest"), fmt.Sprintf(`{"tag_name":"v1.0.0","assets":[
{"browser_download_url":"https://example.test/%s"},{"browser_download_url":"https://example.test/checksums.txt"}]}`,
		archive))
	writeFixture(t, filepath.Join(dir, "curl"), `#!/bin/sh
cp "$ATM_TEST_RELEASE/${4##*/}" "$3"
`, 0o755)
	prefix := filepath.Join(dir, "bin")
	installer := exec.Command("sh", "../../install.sh")
	installer.Env = append(os.Environ(), "ATM_PREFIX="+prefix, "ATM_TEST_RELEASE="+dir,
		"PATH="+dir+string(os.PathListSeparator)+os.Getenv("PATH"))
	if out, err := installer.CombinedOutput(); err != nil {
		t.Fatalf("install.sh: %v\n%s", err, out)
	}
	return filepath.Join(prefix, "atm"), filepath.Join(dir, "share", "atm", "defaults.yaml")
}
