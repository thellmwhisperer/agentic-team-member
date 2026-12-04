//go:build unix

package run

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"testing"
)

func TestHarnessArgsComeFromConfig(t *testing.T) {
	bin := builtATM(t)
	for _, tc := range []struct {
		harness, policy string
		want, removed   []string
	}{
		{"pi", "args: [--no-extensions]", []string{"--mode", "rpc", "--no-extensions"},
			[]string{"--no-context-files", "--no-skills", "--no-prompt-templates"}},
		{"claude", `args: [--tools, Read, --allowedTools, Read], env: [ATM_HARNESS_ENV=policy]`,
			[]string{"stream-json", "--tools", "Read", "--allowedTools"},
			[]string{"--strict-mcp-config", "Read,Edit,Write,Bash,Glob,Grep,Skill"}},
		{"codex", "args: [--sandbox, read-only]", []string{"--json", "--sandbox", "read-only"}, []string{"workspace-write"}},
		{"opencode", "args: [--agent, local]", []string{"run", "--format", "json", "--agent", "local"},
			[]string{"--standalone", "--auto"}},
		{"cursor", "args: [--force]", []string{"stream-json", "--force", "--workspace"}, []string{"--trust"}},
		{"antigravity", "args: [--sandbox]", []string{"--output-format", "stream-json", "--sandbox"},
			[]string{"-p", "--dangerously-skip-permissions"}},
		{"hermes", "args: [--verbose], env: [ATM_HARNESS_ENV=policy]", []string{"--verbose", "acp"},
			[]string{"--ignore-rules"}},
	} {
		t.Run(tc.harness, func(t *testing.T) {
			policy := fmt.Sprintf("harnesses:\n  %s: {%s}\n", tc.harness, tc.policy)
			if tc.harness == "hermes" {
				policy += "  acp_permissions: allow_always\n" + restrictWorkerWrites
			}
			args, env := runHarnessConfig(t, bin, tc.harness, policy)
			assertHarnessArgs(t, args, tc.want, tc.removed)
			if tc.harness == "claude" || tc.harness == "hermes" {
				if !slices.Contains(env, "ATM_HARNESS_ENV=policy") ||
					slices.Contains(env, "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1") {
					t.Error("the harness did not receive the replacement environment")
				}
			}
		})
	}
	t.Run("policy layers", func(t *testing.T) { harnessPolicyLayers(t) })
	t.Run("empty arguments", func(t *testing.T) {
		args, _ := runHarnessConfig(t, bin, "pi", "harnesses: {pi: {args: [--no-skills]}}\n",
			"--set", "harnesses.pi.args=[]")
		if slices.Contains(args, "--no-skills") || slices.Contains(args, "--no-context-files") {
			t.Fatalf("empty policy args kept flags: %q", args)
		}
	})
	t.Run("invalid permissions", func(t *testing.T) {
		top := repo(t, "local", atmYAML+"harnesses: {acp_permissions: sometimes}\n")
		f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
		f.exit(2)
		if got := f.errors(); !strings.Contains(got, `harnesses.acp_permissions "sometimes"`) {
			t.Fatalf("want a config error naming acp_permissions, got %s", got)
		}
	})
	t.Run("codex resume", func(t *testing.T) {
		t.Setenv("FAKE_AGENT_STREAM", `{"type":"thread.started","thread_id":"sess-1"}`+"\n")
		t.Setenv("FAKE_AGENT_WORK", reportWork)
		t.Setenv("FAKE_REPORT_1", "not json")
		t.Setenv("FAKE_REPORT_2", validWorker)
		args, _ := runHarnessConfig(t, bin, "codex", "harnesses: {codex: {args: [-s=read-only]}}\n")
		if !slices.Contains(args, "resume") || !slices.Contains(args, `sandbox_mode="read-only"`) ||
			slices.Contains(args, "-s=read-only") || slices.Contains(args, `sandbox_mode="workspace-write"`) {
			t.Fatalf("resume did not use the configured sandbox: %q", args)
		}
	})
}

func assertHarnessArgs(t *testing.T, args, want, removed []string) {
	t.Helper()
	for _, arg := range want {
		if !slices.Contains(args, arg) {
			t.Errorf("missing argument %q in %q", arg, args)
		}
	}
	for _, arg := range removed {
		if slices.Contains(args, arg) {
			t.Errorf("replaced argument %q in %q", arg, args)
		}
	}
}

func harnessPolicyLayers(t *testing.T) {
	t.Helper()
	bin, defaults := installSandboxTestATM(t)
	writeFixture(t, defaults, allowWorkerWrites+"harnesses: {claude: {args: [--tools, Read]}}\n")
	const project = "harnesses: {claude: {env: [ATM_HARNESS_ENV=policy]}}\n"
	args, env := runHarnessConfig(t, bin, "claude", project, "--harness-arg", "--extra", "--env", "ATM_HARNESS_ENV=run")
	if !strings.Contains(strings.Join(args, " "), "--tools Read ") || !slices.Contains(args, "--extra") ||
		slices.Contains(args, "--strict-mcp-config") {
		t.Fatalf("installed arguments and --harness-arg did not reach the worker: %q", args)
	}
	if !slices.Contains(env, "ATM_HARNESS_ENV=run") || slices.Contains(env, "ATM_HARNESS_ENV=policy") ||
		slices.Contains(env, "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1") {
		t.Fatal("--env did not override the project environment, or the factory environment was retained")
	}
	// Doctor uses the same configured command to check the harness.
	t.Setenv("FAKE_AGENT_WORK", "mkdir -p .atm; printf OK > .atm/fake-report.json")
	if out, err := exec.Command(bin, "doctor", "--agent").CombinedOutput(); err != nil {
		t.Fatalf("atm doctor --agent: %v\n%s", err, out)
	}
	doctor := agentCall(t, os.Getenv("FAKE_AGENT_CALL"))
	if !strings.Contains(strings.Join(doctor.Args, " "), "--tools Read ") ||
		!slices.Contains(doctor.Env, "ATM_HARNESS_ENV=policy") {
		t.Fatal("doctor did not use the harness policy")
	}
	writeFixture(t, filepath.Join(filepath.Dir(defaults), "harness-defaults.yaml"), "harnesses: {pi: {args: invalid}}\n")
	top, err := os.Getwd()
	if err != nil {
		t.Fatal(err)
	}
	f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
	f.exit(2)
	if !strings.Contains(f.errors(), "harness-defaults.yaml") {
		t.Fatalf("want an error naming the malformed defaults, got %s", f.errors())
	}
}

func runHarnessConfig(t *testing.T, bin, harness, policy string, flags ...string) ([]string, []string) {
	t.Helper()
	top := repo(t, "local", atmYAML+"ponytail: false\nharness: "+harness+"\n"+policy)
	top = gitT(t, top, "rev-parse", "--show-toplevel")
	call := filepath.Join(t.TempDir(), "call.json")
	t.Setenv("FAKE_AGENT_CALL", call)
	t.Setenv("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "")
	if err := os.Unsetenv("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS"); err != nil {
		t.Fatal(err)
	}
	if harness == "hermes" {
		fakeHermesOnPath(t)
		t.Setenv("FAKE_ACP_CALL", call)
		t.Setenv("FAKE_ACP_REQUEST", permissionRequest(fmt.Sprintf(`[{"path":%q}]`, call), `{}`))
	}
	ponytailConfigServer(t, bin, top)
	followedRun(t, bin, top, 0, append(flags, issueFile(t, issue))...)
	got := agentCall(t, call)
	if harness == "hermes" {
		want := obj{"jsonrpc": "2.0", "id": 7.0, "result": obj{"outcome": obj{"outcome": "selected", "optionId": "aa"}}}
		if reply := hermesCall(t, call)["reply"]; !reflect.DeepEqual(reply, want) {
			t.Fatalf("permission reply = %v, want %v", reply, want)
		}
	}
	return got.Args, got.Env
}
