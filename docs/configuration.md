# Configuration

This page covers the YAML configuration files, the flags and issue for `atm run`, and
the JSON plan for `atm axi plan`. What a run does with its configuration is
in [How a run flows](how-a-run-flows.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/config-layers-dark.svg">
  <img alt="Agent selection layers, each overriding shared keys from the one before: built-in defaults (harness claude), ~/.config/atm/config.yaml, .atm.yaml at the repository root, and the flags of one atm run (--harness, --model, --effort)." src="assets/config-layers-light.svg" width="900">
</picture>

## Skill

`atm skill` prints the [installed](#installed-texts) `skills/atm/SKILL.md`
([share/atm/skills/atm/SKILL.md](../share/atm/skills/atm/SKILL.md) in this repository) verbatim. This project
skill is the only ATM driving skill ATM maintains; machine-specific overlays
are maintained separately.

`atm skill install` writes it to `~/.claude/skills/atm/SKILL.md`.
Use `--dir <path>` to choose another skills directory. Directory symlinks are
followed. An identical installation is left alone; different content is
refused with exit 2 unless `--force` is given. Neither skill command requires
a repository.

`atm doctor` reports `skill: ok`, `skill: missing`, or
`skill: outdated (run atm skill install --force)` for the default location.
This advisory line does not change the exit status of the prerequisite checks.

## Layers

Each layer overrides shared keys from the one before. A key not supported
in its file fails the run, except in `~/.config/atm/config.yaml`: there an
unknown key is ignored and named once on stderr (`config: ignored key <key>`);
a required `.atm.yaml` key there still fails.

| Layer | Where | Sets |
|-------|-------|------|
| Built-in defaults | the binary | `harness: claude`, `screen: close` |
| Installed defaults | `../share/atm/defaults.yaml` relative to the binary's directory | `sandbox.write_allowed: any`, the [`delivery` rules](#delivery-rules), every [`checks`](#check-rules) key at today's value and the [`ponytail` rules](#ponytail-rules); the adjacent `harness-defaults.yaml` sets the [harness policy](#harness-policy) |
| Your machine | `~/.config/atm/config.yaml` | Any policy key from the installed defaults, plus `harness`, `model`, `effort`, `screen`, `repository_overrides` |
| The repository | `.atm.yaml` at its root, as the base ref has it committed; otherwise the machine's matching `repository_overrides` entry | keys in [`.atm.yaml`](#atmyaml) below |
| One run | `atm run` flags | [`--follow`](how-a-run-flows.md#following-one-run), `--base-ref`, `--harness`, `--model`, `--effort`, `--system-prompt`, [text overrides](#text-overrides), `--harness-arg`, `--env`, [`--set`](#one-key-for-one-run), `--skip`, `--resume` |

`install.sh` creates the defaults file and preserves it on reinstall.
The adjacent `harness-defaults.yaml` supplies factory values for harness keys
that the installed defaults file omits, including files from older installs;
without it, configuration fails to load, naming the file and `install.sh`.
If no layer sets a write policy, writes are allowed anywhere; a `delivery` rule
no layer sets keeps its value in the [table below](#delivery-rules), and a
`ponytail` rule the value the table in [ponytail rules](#ponytail-rules) gives. A defaults
file without a `checks` key, as an older install left it, gets that key's value below.

### Check rules

How a change is judged green, before the run and after it, is the `checks`
area. Any layer may set any of its keys: the installed defaults, your machine,
`.atm.yaml` or its `repository_overrides` entry. A layer sets only the keys it
names; `extra` adds to the names of the layers before it. A value outside the
list fails `preflight: config`.

| Key | Default | Meaning |
|-----|---------|---------|
| `order` | `[test, e2e, typecheck, lint]` | The [Checks](how-a-run-flows.md#checks) rows that run, in this order, each one of the four commands or an `extra` name. A command left out does not run |
| `stop_on_first_red` | `true` | With `false`, every row runs; the first red one is still Checks' finding |
| `extra` | `{}` | Named commands, each its own row, run after `order`'s rows unless `order` names them. A name may not be `install`, `test`, `e2e`, `typecheck` or `lint` |
| `require_change` | `true` | With `false`, work with no change from the base commit is not rejected |
| `guard_test_count` | `true` | With `false`, disables the [lost-test guard](how-a-run-flows.md#checks) |
| `test_count_languages` | `[go]` | The languages whose test files the guard counts; `go` is the only one. `[]` counts none |
| `removal_phrases` | `remove`, `delete`, each alone or followed by `the`, `test`, `the test`, `subtest` or `the subtest` | What the issue writes before a test's name to remove it, any case, at the start of a line or sentence or after `and`. `[]` lets no issue remove a test |
| `require_test_file` | `true` | With `false`, the worker's report need not name `test_file`; a named one is still read inside the clone |
| `failure_tail_lines` | `60` | The last lines of a Checks command's output kept in `report.json` and its finding |
| `agent_tail_lines` | `20` | The last lines of a failed agent's output kept as its `tail` in `report.json` |
| `restore_ignored_files` | `true` | With `false`, Checks leaves ignored files as the agent left them: it neither removes the ones it made nor restores the ones it changed |
| `coverage_env` | `e2e` | When `test` and `e2e` get a fresh `GOCOVERDIR`: `e2e`, when `e2e` is declared; `always`; or `never` |
| `preflight` | `[base_green, worker_files, delivery, compile]` | The [pre-run checks](how-a-run-flows.md#before-the-run) that run in the declared order after `config`, which always runs first because it reads this key, and `saved work`. Installed texts and `--system-prompt` are read whatever it says |
| `base_green_workflows` | `[]` | The workflows `base green` judges; `[]` judges every one |

### Harness policy

Each entry under `harnesses` can set `args` as a list of individual command-line
arguments and `env` as a list of `KEY=VALUE` strings. Setting either list replaces
that list from the previous layer. An empty list `[]` clears it. ATM supplies the
arguments it uses to exchange messages with the harness. `--harness-arg` and
`--env` add values for one run, and `--env` takes precedence for the same variable.

For example, to let pi load the repository's context files while keeping the
other factory flags, add this to `.atm.yaml`:

```yaml
harnesses:
  pi:
    args: [--no-extensions, --no-skills, --no-prompt-templates]
```

For agents using ACP, `harnesses.acp_permissions` defaults to `by_path`, which
chooses `allow_once` or `reject_once` according to the write policy. To select
the same option kind for each request, set `allow_once`, `allow_always`,
`reject_once`, or `reject_always`. See [Hermes](#hermes) for the path rules.

### One key for one run

`atm run --set key=value` sets one key from the installed defaults or factory
harness defaults for that run only, and wins over every file: the installed
defaults, your machine and `.atm.yaml`. The key is dotted and the value is a
YAML document of its own, so it can change only the named key's contents.
`--set sandbox.write_allowed=any` lets the agent write anywhere even when
`.atm.yaml` says `[clone, scratch]`. Lists and quoted text are accepted, for
example `--set 'sandbox.write_allowed=[clone, scratch]'` and
`--set "delivery.commit_message='set: {title}'"`. The flag is repeatable.

An area such as `delivery` or `ponytail` requires a non-empty map of its keys,
for example `--set 'limits={hang: 5m}'`. The flag can set delivery rules such
as `delivery.commit_hooks=run`, but `delivery.command` belongs to the repository
configuration and is refused even inside a `delivery` map. A key absent from
both defaults files, an omitted or invalid value or a forbidden delivery
command fails the `config` pre-run check with exit 2 and no clone, naming the
key. The Agent step's recorded write policy names the flag, as
`from --set sandbox.write_allowed=any`.

`atm run --system-prompt <file> <issue>` appends the file's full text after
the installed `SYSTEM.md` in the worker's system instructions. The file is
read from the launching directory when relative, or from its absolute path.
A missing or unreadable file fails the `worker files` pre-run check with
exit 2 and no run directory, as does a system prompt meeting hermes or
antigravity, which take none: `--system-prompt` with either, or `--resume` of
a run that saved one, when either the resumed agent's harness or the launch's
is one of them.
`report.json` records the resolved path as `system_prompt_file` and the file bytes' SHA-256 as `system_prompt_sha256`.
`--resume` keeps the saved text even if the original file changes or disappears.

Claude and pi receive `--append-system-prompt`; Codex receives
`developer_instructions`. OpenCode receives an instruction file through
`OPENCODE_CONFIG_CONTENT`, preserving other inline settings and instruction
files. Cursor receives a temporary always-applied `.cursor/rules/*.mdc`
rule, excluded from git and removed after each invocation.

### Text overrides

Each of these `atm run` flags names a file whose full text replaces a default
text for that run. An empty file turns that text off.

| Flag | Replaces |
|------|----------|
| `--system-md <file>` | `SYSTEM.md`, wherever the harness receives it (still followed by any `--system-prompt` text) |
| `--brief-template <file>` | The worker brief's template, `brief.md.tmpl` |
| `--fix-brief-template <file>` | The entire brief for the fix turn |
| `--ponytail-brief-template <file>` | The ponytail brief's template, `brief-ponytail.md.tmpl` |
| `--ponytail-review-skill <file>` | The `ponytail-review` skill given to the ponytail step; empty places no skill |
| `--rejection-message <file>` | The message sent when the agent's final message is rejected; empty fails the step without that retry |
| `--ponytail-skill <file>` | The `ponytail` skill. `atm run` sends none, so the flag always fails |

The fix template receives the issue's `.Title` and `.Body` and the failed
step's `.Failure`. By default the fix turn receives the worker brief followed
by the fix instruction and the failure.

Files are read like `--system-prompt`'s: relative to the launching directory,
and an unreadable file fails the `worker files` pre-run check with exit 2. A
flag naming a text the run would never send fails that check too:
`--ponytail-skill` always; `--ponytail-brief-template` and
`--ponytail-review-skill` under `ponytail: false`; `--system-md` with hermes
or antigravity, and with opencode or cursor unless `--system-prompt` is also given. A template
that does not parse or execute fails the step that renders it.
`report.json` records each replaced text under `agent.text_overrides`, keyed by
flag name, with the resolved `file` and its bytes' `sha256`. `--resume` keeps
the saved texts; a flag given again replaces that text.

### Installed texts

The `atm` binary holds no Markdown. Its texts are files installed beside it, in
`share/atm` under the directory above the one holding `atm`, after resolving
symlinks: `~/.local/share/atm` for `~/.local/bin/atm`, the default of
`install.sh`, which installs them from the release archive, as `atm update`
does with the binary. An `atm update` from v1.21.2 or earlier installs the
binary only: run `install.sh` once after it. In this repository
they are under [`share/atm`](../share/atm): an `atm` built from source into
`<dir>/bin` reads them once they are copied to `<dir>/share/atm`. Each is read
when the command that needs it starts, so changing a file changes the next run
without a new build.

| Installed at `share/atm/` | Text | Replaced for one run by |
|---------------------------|------|-------------------------|
| `SYSTEM.md` | The worker's system instructions | `--system-md` |
| `brief.md.tmpl` | The worker brief's template | `--brief-template` |
| `brief-ponytail.md.tmpl` | The ponytail brief's template | `--ponytail-brief-template` |
| `skills/ponytail/SKILL.md` | The `ponytail` skill, placed by `atm doctor --agent` | `--ponytail-skill` |
| `skills/ponytail-review/SKILL.md` | The `ponytail-review` skill of the ponytail step | `--ponytail-review-skill` |
| `acp-skill.md.tmpl` | The template ending a Hermes or Antigravity brief with its skill, given `Name` and `Text` | none |
| `skills/atm/SKILL.md` | ATM's driving skill, printed and installed by [`atm skill`](#skill) | none |
| `issue.md.tmpl` | The template of a GitHub issue's whole text, `ATM_ISSUE_TEXT`, given `Title` and `Body` | none |

`atm run` reads all but the driving skill and the issue template, and a missing
or unreadable one fails its `worker files` pre-run check with exit 2, naming the
file; a run of a GitHub issue reads the issue template when it reads the issue.

## `~/.config/atm/config.yaml`

Optional. It selects your agent and screen behaviour, can set a policy key for every repository, and can supply configuration for repositories without a committed `.atm.yaml`.

| Key | Meaning |
|-----|---------|
| `harness` | The coding agent CLI: `claude`, `codex`, `opencode`, `pi`, `cursor`, `antigravity` or `hermes` (local models go through `pi`). Any other fails the run |
| `model` | Its model; empty is the CLI's default |
| `effort` | Its effort; empty is the CLI's default |
| `screen` | `close` (default) closes the terminal screen when the run and its gate end. `keep` leaves the boxes and keys working until `q` or Ctrl+C. Any other value fails `atm doctor`, naming `screen`, `close` and `keep` |
| `sandbox` | Sets the machine's [worker write policy](#atmyaml). A repository can override it |
| `delivery` | Sets the machine's [delivery rules](#delivery-rules), never the command: a `delivery` line or `delivery.command` here fails, naming it a project key. A repository can override each rule |
| `ponytail` | Sets the machine's [ponytail rules](#ponytail-rules). A repository can override each. Whether ponytail runs, `ponytail: false`, is the repository's alone: here it is ignored |
| `repository_overrides` | Map from `origin`'s `owner/name` to a complete repository configuration, used only when the base ref has no `.atm.yaml` |

```yaml
harness: claude
model: claude-opus-5-5
effort: high
screen: keep
```

`screen` belongs only in this machine file. It affects the terminal screen of
`atm run` and `atm attach`; `--follow` and plain output have no screen to keep.
With `keep`, leaving the completed screen returns the run's exit code as usual.

For a repository whose configuration must stay on your machine:

```yaml
repository_overrides:
  client/project:
    install: ''
    test: cargo test --locked
    e2e: ''
    compile: cargo test --locked --no-run
    typecheck: cargo check --locked --all-targets
    lint: ''
    test_patterns: ["tests/**/*.rs", "src/**/twins.rs", "src/**/twins/**/*.rs"]
    docs_patterns: ["**/*.md", "docs/**"]
    delivery: ''
```

Each entry accepts the [`.atm.yaml` keys](#atmyaml) other than `base_ref`, including `harness`,
`model` and `effort`, with the same validation and run flag precedence.
HTTPS and SSH origins use the same `owner/name` key, without `.git`.
A committed `.atm.yaml` wins as a whole; a missing or invalid key in that file
still fails instead of taking a value from the machine entry. `atm doctor`
uses the matching entry when there is no working-tree `.atm.yaml`.

ATM opens no terminal tab or split and reports to no terminal multiplexer;
the launcher owns any tab or pane management. A pane whose root process is
`exec atm attach <run>` exits when [the screen](how-a-run-flows.md#the-screen)
closes.

### Cursor

`atm doctor` checks `cursor-agent` on PATH, not the editor's `cursor`
command. See [Agent](how-a-run-flows.md#agent) for the command ATM runs.

Cursor has no effort flag. Leave `effort` unset in every configuration layer
and put it in a parameterized model, for example `model: 'grok[effort=high]'`.
A configured effort fails before cloning with
`cursor has no effort flag: put it in the model, as '<model>[effort=<effort>]'`.

OpenCode takes effort as the model's variant, `-m <provider/model>#<effort>`,
so `effort` needs a `model` in some layer. An effort with no model fails before
cloning with `opencode sets effort through the model: use '<provider/model>#<effort>'`.

### Antigravity

`harness: antigravity` runs Google's Antigravity CLI, `agy`, in its print mode,
not through ACP. `atm doctor` checks `agy` on PATH; signing in to Antigravity
is the operator's. See [Agent](how-a-run-flows.md#agent) for the command ATM
runs: `model` goes to `--model` and `effort` to `--effort`. ATM reads its
`stream-json` events: `init` supplies the model, `step_update` supplies response
fragments and tool calls, and `result` supplies the final response and status.
See Google's [headless protocol](https://antigravity.google/docs/cli/headless/).
`agy` has no flag for a system
prompt or a skill directory, so it receives no `SYSTEM.md`, and the slop
detector receives `ponytail-review` at the end of its brief, as Hermes does.

### Hermes

Hermes has no native headless mode ATM uses: ATM speaks ACP (Agent Client
Protocol, JSON-RPC over the agent's stdin and stdout) with it itself, without
acpx. By default it starts `hermes --ignore-rules acp` in the clone, with pipes and no
terminal, then sends `initialize` (protocol version 1, no `fs`, no
`terminal`), `session/new` in the clone with no MCP servers, and the brief as
one `session/prompt`. The step ends at the prompt's reply: `end_turn` is a
finished agent, any other `stopReason`, or a JSON-RPC error, fails the step
with it. Exiting without a prompt reply also fails, even with exit code zero.
Any other request from the agent gets `-32601 method not found`.
`--ignore-rules` prevents Hermes from automatically loading workspace rules
and skills outside the brief.

With `harnesses.acp_permissions: by_path` and `sandbox.write_allowed: [clone, scratch]`, permission requests get the
first `allow_once` option when every location and raw-input path is inside
the clone or the worker's scratch directory and commands write only there.
Path values are taken whole. Relative values resolve against the clone.
An edit through a link that leaves the clone is outside; a read is not.
With `any`, file edits may name any location and command output destinations
are unrestricted. Other requested paths still have to be in the clone or scratch.
When the policy rejects a request, ATM selects the first `reject_once` option.
If the required option is absent, ATM returns `cancelled`. Each answer is a
line in the agent's log. When enabled, the [post-step write check](how-a-run-flows.md#agent)
also applies to calls made without asking permission.

The implementing agent receives no ponytail skill. When enabled, the slop detector receives
`ponytail-review` in the brief's text.
Hermes takes its model and effort from its own config. `--harness hermes`
drops any `model` and `effort` the global config or `.atm.yaml` set. Passing
`--model` or `--effort` (even empty), or a non-empty effective `model` or
`effort` when the layers rather than the flag choose hermes, fails before
cloning with
`hermes takes model and effort from its own config; unset them in .atm.yaml`.

## `.atm.yaml`

The repository declares every command a run needs. ATM detects nothing and
defaults nothing per language. The table marks the optional keys. An empty
value is a deliberate "none", a missing required key fails with
`config incomplete`. `harness`, `model` and `effort` may go here too, over
your machine's file.

| Key | Meaning |
|-----|---------|
| `base_ref` | Optional branch name, defaults to `main`. A new run reads this key from the `.atm.yaml` committed at the current head of `origin`'s default branch. `--base-ref` takes precedence. The rest of the run's configuration comes from the selected base commit. |
| `install` | Installs dependencies in a fresh clone |
| `test` | Runs the whole test suite. In this repository it is `scripts/test.sh`; see [contribution checks](../CONTRIBUTING.md#making-a-change) for its execution modes |
| `e2e` | Optional command after `test` and before `typecheck`; absent or empty means no row. In this repository it is `scripts/cover-diff.sh`. A changed line inside a coverage block that no end-to-end run of the real `atm` binary executed fails; the check names those lines. Delete them, or write the end-to-end test that reaches them from a real `atm` command. Lines that no coverage block spans, test modules, files under `tests/` and deletions do not fail it. It reads the diff and the coverage blocks, not the text of a line |
| `compile` | Optional. A command [preflight](how-a-run-flows.md#before-the-run) runs on the base commit before any clone or agent, for example `cargo test --locked --no-run` to compile the tests; non-zero stops the launch. Absent or empty means no check |
| `ponytail` | Optional, either a boolean or the [ponytail rules](#ponytail-rules). As a boolean it defaults to `true`; set `ponytail: false` to go from Checks straight to delivery, with no ponytail agent, slop detector pass or screen row. The ponytail node in `report.json` records `result: "skipped"` and `reason: "skipped by configuration: ponytail: false"`. The implementing agent receives no ponytail skill in any run; the enabled ponytail step receives `ponytail-review`. |
| `sandbox` | Optional. `write_allowed: any` allows the worker to write anywhere, as set by the installed defaults file. Set `sandbox: {write_allowed: [clone, scratch]}` to fail the agent step on writes outside its clone and scratch directory. The run records the value it applies and the file or [`--set`](#one-key-for-one-run) it came from as the `reason` of the `agent` node in `report.json`. |
| `limits` | Optional [time limits and retention policy](#limits). |
| `harnesses` | Optional. Replaces selected lists of arguments or environment variables, or sets the ACP permission answer. See [harness policy](#harness-policy). |
| `typecheck` | Typechecks |
| `lint` | Lints |
| `checks` | Optional. Any [check rule](#check-rules) key, over the machine's and the installed defaults |
| `test_file` | Retired: a file that still has it loads, and any value does nothing. Tests run through the configured `test` suite. |
| `test_patterns` | Globs of the test files; Checks also uses them for the [test-loss check](how-a-run-flows.md#checks) on changed Go files |
| `docs_patterns` | Globs of the documentation files |
| `delivery` | Shell line that takes the run's branch from its clone, for example to a PR. Empty skips delivery. As a map, its `command` is that line and its other keys are the [delivery rules](#delivery-rules) |

### Ponytail rules

The `ponytail` area says what counts as a valid ponytail cut and where it
leaves its record. Each key may be set in the installed defaults file, your
machine's file, `.atm.yaml` as a map under `ponytail:`, or for one run with
`--set ponytail.<key>=<value>` (see [one key for one run](#one-key-for-one-run)).
A key the area does not have fails the run, naming it. Setting a rule does not
enable or disable ponytail.

| Key | Default | Meaning |
|-----|---------|---------|
| `require_shorter_diff` | `true` | A cut must leave fewer net added lines than the run's diff had |
| `require_finding` | `true` | A cut must report at least one finding |
| `may_add_files` | `false` | A cut may add a file, even outside the run's diff |
| `may_delete_files` | `false` | A cut may delete a file of the run's diff. A test file may always be deleted |
| `families` | the 12 slopslint families | The families a finding may name. The list replaces the default one; the ponytail brief offers it |
| `max_rechecks` | `4` | After the cut's first check fails, how many more times the checks run in the whole step, whatever the number of cut files. `0` rejects a cut whose first check fails |
| `tombstones_dir` | `.slop/tombstones` | Where, relative to the repository, the tombstone of each kept finding goes |
| `commit_message` | `ponytail: {n} cuts` | The title of the cut's commit, `{n}` its number of findings. Delivery recognises the cut's commits, and their tombstones, by it |

```yaml
ponytail:
  may_add_files: true
  families: [agent_artifact_in_repo, speculative_feature, invented_abstraction]
  commit_message: "slop: {n} cuts"
```

Executable commands run with `sh -c`. For a Rust repository:

```yaml
install: cargo fetch --locked
test: cargo test --locked
typecheck: cargo check --locked --all-targets
lint: cargo clippy --locked --all-targets -- -D warnings
test_patterns: ["tests/**/*.rs", "src/**/twins.rs", "src/**/twins/**/*.rs"]
docs_patterns: ["**/*.md", "docs/**"]
delivery: ''
```

Set `delivery` to the shell command that handles the branch, or leave it empty
to skip delivery. `atm init` sets it to `sh scripts/deliver.sh` and writes
[that script](../scripts/deliver.sh), which this repository uses too: it runs
`no-mistakes init` in the clone, then
`exec no-mistakes axi run --intent "$ATM_INTENT" --wait 24h` to launch the
[no-mistakes](https://github.com/kunchenguid/no-mistakes) gate, adding
`--closes "$ATM_ISSUE"` when the run has an issue number so the pull request
closes it; an issue file leaves `ATM_ISSUE` empty and passes no `--closes`. Delivery passes
when that command returns at the gate's first stop or at its end; the screen
paints the gate from Delivery's start. Without `--wait`, `axi run` returns with
exit 1 once its 8 minute hold elapses while the gate goes on, and the run takes
Delivery as failed. The screen still shows Delivery running while the gate goes
on; see [the screen](how-a-run-flows.md#the-screen).

ATM reads and paints the no-mistakes gate in its own screen. `atm init`'s
script only launches the no-mistakes run with `no-mistakes axi run`; any other
delivery line, `no-mistakes attach` included, loads as written.

### Delivery rules

How a run commits and delivers lives in the `delivery` area. The installed
defaults file sets each rule to the value below, `~/.config/atm/config.yaml`
can override it for the machine and `.atm.yaml` for the repository, where
`delivery` becomes a map whose `command` is the delivery line:

```yaml
delivery:
  command: sh scripts/deliver.sh
  branch: 'feat/{slug40}-{time}'
  commit_hooks: run
```

| Rule | Default | Meaning |
|------|---------|---------|
| `branch` | `atm/{slug40}-{time}` | The delivered branch. `{slug40}` is the issue title in lowercase, other characters as `-`, cut at 40 (`run` when empty); `{time}` is the clone's timestamp |
| `commit_message` | `chore: {title}` | The message of the unit commit, also when the slop detector commits it. `{title}` is the issue title |
| `commit_hooks` | `skip` | `run` runs the repository's git hooks, those of its `core.hooksPath` or `.git/hooks`, on ATM's commits, the unit commit and the slop detector's cut; `skip` passes `--no-verify`. Any other value fails the launch |
| `agent_may_commit` | `false` | `true` lets the worker commit; otherwise Checks fails when the agent made commits |
| `checks_may_commit` | `false` | `true` lets the Checks commands commit; otherwise Checks fails when they made commits |
| `allowed_authors` | `[repository]` | Who may author and commit each commit from the base to the delivered head: `repository` is the repository's git identity, any other entry a `Name <email>`. Delivery fails on any other |
| `refuse_localhost_identity` | `true` | Refuses a repository git identity whose email is at `localhost` |

On a push to `main`, the Rust workflow saves the coverage of the real
ATM binary as `cover-main-<sha>`. To see which lines the tests reach, download
the report for that commit and look up a source file.

    gh run download --name cover-main-<sha> -R thellmwhisperer/agentic-team-member
    grep 'src/checks.rs' cover-main.txt

When `e2e` is non-empty, ATM supplies one fresh `GOCOVERDIR` directory per
Checks, or as [`checks.coverage_env`](#check-rules) says, and exports it to `test` and `e2e` only. `scripts/test.sh` builds the CLI with LLVM coverage enabled in that case.
With no counters, `scripts/cover-diff.sh` fails in the `e2e`
row with its no-coverage-data diagnostic. Counters remain in the run directory.

The retired top-level `check_timeout` and `agent_timeout` keys still load and limit
nothing; set [`limits`](#limits) instead. See [Time limits](how-a-run-flows.md#time-limits) for run behavior.

## Commands

Run repository commands from inside the repository they work on.

| Command | Does |
|---------|------|
| `atm init` | Writes a commented `.atm.yaml` with every required key empty except `delivery: sh scripts/deliver.sh`, and no `e2e` key, unless `.atm.yaml` is already there; writes `scripts/deliver.sh` unless it is already there; and adds `/.atm/` to `.gitignore` unless it is there. Run twice, it changes nothing |
| `atm doctor [--agent]` | Checks git, the configured agent CLI on `PATH`, `gh` when `origin` is on GitHub, `.atm.yaml`. One `ok` or `fail` line per prerequisite; every check runs, and any prerequisite failure exits non-zero. It also reports the advisory [skill status](#skill). Its last line says `run atm doctor --agent to say hello to <harness>`: it makes no model call. With `--agent` it says hello instead, see [saying hello to the agent](#saying-hello-to-the-agent) |
| `atm skill`, `atm skill install [--dir <path>] [--force]` | See [Skill](#skill) |
| `atm run [flags] <issue>` | Starts a run. On a terminal it shows [the screen](how-a-run-flows.md#the-screen), then exits with the run's code; off one it prints the run's label and returns. See [resuming a failed run](#resuming-a-failed-run) |
| `atm status [--json]` | Each run going; text shows label, step, duration, agent and issue, or `nothing runs` |
| `atm attach [run]` | The last run going by default; an ended run too, even after its clone is gone; see [the screen](how-a-run-flows.md#the-screen) |
| `atm runs [--json]` | Retained runs; text shows label, `running`, `passed` or `failed at <step>`, duration, agent, issue, next step and report when present, and `serve` last |
| `atm axi run [--json] [flags] <issue>` | Waits for the run to end, prints its outcome and exits with its code |
| `atm axi status [--json]`, `atm axi runs [--json]` | The runs going, or retained runs, as a table |
| `atm axi plan [--json] [--follow] <plan.json>` | Which tickets of a plan can launch now; see [following a plan](#following-a-plan) |

Leaving a screen with `q` or Ctrl-C, or closing the terminal, leaves the run
going. `atm axi` is for programs: it prints TOON, or JSON with `--json`;
`axi plan --follow` always prints JSON lines. The `axi run` outcome carries
`outcome`, `run`, `failed_node`, `reason`, `report` (empty when the run failed
before its first step) and `next_step`. The `axi status` and `axi runs` tables
have `run`, `issue`, `step`, `duration` and `agent` for `status`, and `run`,
`issue`, `outcome`, `failed_node`, `duration`, `report`, `agent` and `serve` for `runs`.
`atm status --json` and `atm runs --json` use the same JSON format as their
`axi` forms: a `runs` array of objects, empty when no runs match. The
[report reference](how-a-run-flows.md#the-report) defines the `agent` label,
how requested settings differ from the observed model, and the `serve` value.

After a successful run with Delivery skipped, the next-step message in
`atm runs` and `atm axi run` points to [the report](how-a-run-flows.md#the-report)
for the clone path.

The exit codes are in the [README](../README.md#run-it).

### Saying hello to the agent

`atm doctor --agent` starts the configured agent (`harness`, `model`,
`effort`) with the command line a run builds, in a temporary directory it then
removes, with pipes and no terminal, and gives it one brief: `Reply with the
single word OK and nothing else.` It passes when the agent's stream ends within
`limits.hello_limit`, which defaults to 2 minutes, with a final message
containing `OK`. For
Cursor, a result with `is_error: true` fails even after an earlier `OK` and a
zero process exit. Its last line is
`ok agent: <harness> <model> answered in <duration>`, or
`FAIL agent: <harness>: <cause>: <its last 5 lines>`, the cause an exit code,
a signal, `silent`, `timed out after 2 min 00 s`, `no OK in its final message`
or, for Cursor, the error result text.

### Following a plan

`atm axi plan <plan.json>` reads a CoS's plan, never writes it, and makes no
model call. The plan is JSON:

```json
{"version": 1, "max_active": 4, "excluded": [12],
 "tickets": [{"issue": 10, "depends_on": [9], "conflicts_with": [11],
              "hold": "waits for the PR", "hold_owner": "javi"}]}
```

A ticket counts while its issue is open and not in `excluded`. It is going
when its issue is open and its last run in `.atm/runs.jsonl` is `running` or
`passed` (delivery completed, but the issue is still open). A closed issue never blocks a
conflicting ticket, even if its last run still says `running`.
It is ready when it has no `hold`,
every dependency is closed (`depends_on` and each `#N` under the issue's
configured dependency heading), it is not going, and it does not conflict with a
ticket going, named in either one's `conflicts_with`. Every open ticket with a `hold`
appears in `holds`, regardless of `hold_owner`. It prints `open`, `ready`,
`holds`, `working` and `free`. The free slots are `max_active` minus the runs
`running` in their `agent` step.

With `--follow` it reads again at `limits.plan_poll` and prints a JSON line
when the status changes. It repeats the same line at `limits.plan_remind`
while a ready ticket has a free slot or a ticket is held. When no ticket is open it prints
`{"event":"plan_closed"}` and exits 0. A `gh` error goes to stderr and it tries
again. An invalid plan (no `version: 1`, no `max_active` above 0, a ticket
without `issue`) exits 2 naming the field.

## Limits

The installed `share/atm/defaults.yaml` sets the values below. Override
individual keys under `limits` in `.atm.yaml`. A run reads the selected
base commit. `atm doctor --agent` and `atm axi plan` read the working
tree. The server takes its history size and idle delay from the most
recently started run. Each `report.json` records the limits that run
loaded. Durations in the JSON report are in nanoseconds.

| Key | Default | Applies to |
|-----|---------|------------|
| `hang` | `10m` | Silence and inactivity before ATM treats an agent as hung |
| `helper_timeout` | `10m` | Each helper command, including install, preflight compile and preflight's `git ls-remote` and `git fetch` |
| `checks_timeout` | `0s` | Each configured check command |
| `delivery_timeout` | `0s` | The delivery command |
| `agent_timeout` | `0s` | Each agent call, including calls that are active |
| `scratch_retention` | `168h` | How long a failed run keeps worker scratch |
| `scratch_per_call` | `true` | Empty worker scratch before a new worker turn |
| `history_runs` | `200` | Target size of run history. Active and waiting runs are retained |
| `server_idle` | `10m` | How long the background process stays up without a run |
| `hello_limit` | `2m` | The agent call in `atm doctor --agent` |
| `plan_poll` | `1m` | How often `atm axi plan --follow` reads the plan |
| `plan_remind` | `30m` | How often plan follow repeats an unchanged status that needs attention |
| `plan_depends_heading` | `Depends on` | The issue's level-two Markdown heading for dependencies |

Preflight's `git ls-remote` and `git fetch` run before ATM knows the
project's `.atm.yaml`, so their `helper_timeout` is the installed one. They
run without a terminal: git and ssh cannot ask there for a password, a
passphrase or a new host key.

Use durations such as `250ms`, `30s` or `10m`. A value of `0s`
disables a command timeout, the hang detector or plan reminders. For
`scratch_retention` and `server_idle`, `0s` ends retention or idle
waiting immediately. Both `plan_poll` and `history_runs` require a
positive value.

## `atm run` flags

Flags go before or after the issue. A second issue is an error.

| Flag | Default | Meaning |
|------|---------|---------|
| `--base-ref <ref>` | `.atm.yaml`'s `base_ref`, then `main` | Overrides the repository's base branch; preflight fetches it from `origin` and pins its commit for configuration, CI and the fresh clone |
| `--harness <cli>` | from the layers | The `harness` value described [above](#configatmconfigyaml) |
| `--model <model>` | from the layers | The agent's model |
| `--effort <effort>` | from the layers | The agent's effort |
| `--harness-arg <arg>` | none | One argument for the agent CLI, before the brief. Repeatable |
| `--env KEY=VALUE` | none | One variable in the agent's environment. Repeatable |
| `--set key=value` | none | Configuration override for this run. See [one key for one run](#one-key-for-one-run) |
| `--skip <step>` | none | Repeatable; accepts `ponytail` or `delivery` and overrides `.atm.yaml` for this run. Other names fail before the run starts. The Agent step and checks cannot be skipped. See [step results and screen state](how-a-run-flows.md#the-report) |
| `--resume <run>` | none | Runs a resumable run's issue again from its agent's work, in place of an issue |

### Resuming a failed run

A run that fails at the checks, the slop detector or the delivery keeps its
agent's work in `.atm/runs/<label>/resume/`: `resume.json` (the issue argument
and original issue text, the base commit, accepted ponytail cut commits, the
failed unit's number, its agent report, the failed row, its `e2e` output,
and the agent's session and settings) and `work.bundle` (the saved work tree
and any commits since the original base, with new and binary files included
and ignored files left out).
Its `report.json` says `"resumable": true` and names the unit in
`resumable_unit`. The failed row and `e2e` output come from the latest Checks
attempt. While an answer is pending, `next_step` names `atm answer` and offers
`atm run --resume <label>` as recovery only when `resumable` is true. After
`stop`, a resumable run's `next_step` names `atm run --resume <label>`.
A run that failed before or in the agent is not resumable, including an Agent
failure awaiting an answer or stopped by one.

A run kept before follow-ups were retired may have stopped at a later unit.
`atm run --resume` refuses it before restoring anything, saying follow-ups
were retired and to launch the issue again; its `report.json`, `resume.json`
and `work.bundle` stay as they are. Retired fields in a first unit's
`resume.json` (`follow_up`, `pending`, `gross_lines`, `proofs`) are ignored.

`atm run --resume <label>` starts a new run of the same issue under its own
label. It uses the saved original issue for its brief; it never
re-reads the live issue. Like any run, it starts from the last commit of its
base ref on `origin`: it reads `.atm.yaml` from that commit, clones it and puts
the work back on it. When the base ref has moved since and the work conflicts
with it, `atm run --resume` fails before cloning, naming the files, and
`<label>` can still be resumed; see
[Before the run](how-a-run-flows.md#before-the-run).
Its Agent row reads `resumed from <label>`, also as `resumed_from` on its unit
in `report.json`. If the failed row was `e2e` and the saved harness can resume
the saved session, ATM gives that agent exactly one turn in the restored
clone before Checks. The prompt begins:

> Checks failed at e2e: these changed lines are not executed by any end-to-end run of the real binary. Delete them, or write the end-to-end test that reaches them from a real command. Do not touch anything else.

The saved `e2e` output follows it, then a reminder names the new run's worker
scratch directory as `$TMPDIR` and tells the agent to use it instead of an old
scratch directory or the system temp directory. The turn uses the Agent step's
tools, guards and hang detection, keeps the saved report, and must not commit.
A missing or invalid worker report does not fail the turn.
Its event is `agent turn after e2e`, with harness and duration; `--follow`
prints its start and its result before Checks. Checks starts again at `install`.
A second `e2e` red asks for an answer without an automatic agent turn; see
[Checks](how-a-run-flows.md#checks).

Other failures, older bundles without the session fields, missing session
ids and harnesses without session resume go straight to Checks. The screen
and `--follow` say `resume: no agent turn (<reason>)`, for example
`resume: no agent turn (failed row is test)`. No fresh session substitutes
for a saved session. The other flags apply as usual, `--base-ref`
aside: the resumed run keeps the base ref of the one it resumes. A run that
does not exist, is not resumable, or whose base commit the repository no longer
has fails before cloning, saying which. Missing or blank saved original issue
text also blocks resume before cloning with `saved original issue text is
missing`, including for older runs that did not save it.

## The issue

`atm run 300` reads issue 300 with `gh issue view` from the repository
`origin` names. `atm run plans/retry.md` reads a file: its first line is the
title (leading `#` characters dropped), the rest the body.

The title and body must be nonempty. No `Type:` line is required; legacy or
unknown values are ordinary issue text and do not select checks. All issues
use the configured suite, e2e, typecheck and lint on the result. This also
applies to saved runs resumed from an older ATM version.

```markdown
# Retry the upload on a timeout

An upload that times out is lost. It should be retried once.

Non-goals: Do not add retries for errors other than timeouts.
Invariants: Successful uploads and other errors keep their current behavior.
Acceptance: Run `cargo test --locked test_upload_timeout`.
The test must pass, proving one retry on timeout and no second retry.
Split triggers: Persistent retry queues require a separate contract.
```

## What a run leaves on disk

Everything ATM writes lives under `.atm/` in the repository, which `atm init`
ignores.

| Path | Holds | Kept |
|------|-------|------|
| `.atm/runs/<label>/` | `report.json`, the briefs, the agent logs, `delivery-output.txt`, and `resume/` when the run is resumable | Always |
| `.atm/runs/<label>/worker-scratch/` | The worker's scratch directory, its `$TMPDIR` | Removed when the run passes or is stopped; after a failure for any other reason, until the next `atm run` in the repository more than `limits.scratch_retention` after the run ended. Each removal is logged in `.atm/runs/<label>/scratch-cleanup.log` |
| `.atm/clones/atm-run-<timestamp>/` | The run's isolated clone | See the clone cleanup rules below |
| `.atm/runs.jsonl` | The last state of each retained run, so `atm runs` survives the background process | Up to `limits.history_runs` runs. Active and waiting runs are retained |
| `.atm/atm.sock`, `.atm/atm.lock`, `.atm/serve.log` | The background process | While it runs; the log stays |

A run's label is `<issue name>-<n>`, `n` counting the repository's runs; it is
what `atm runs` shows. A run keeps its clone at the end whenever Delivery is
marked `skipped`, regardless of the run's result. `--skip delivery` marks it
skipped at the start. An empty `delivery` command marks it skipped only when
the run reaches Delivery.

A run also keeps its clone if it kept resumable work or delivered a branch
that is not merged and whose PR is still open or unknown. Otherwise, cleanup
removes the run's clone when it can verify its identity.

A run that delivered leaves `<clone>.delivered` with its branch and base.
Before making its clone and again at its end, a run sweeps every other
delivered clone that no live run is using and removes it once its branch is
merged or its PR is merged or closed. The sweep keeps a clone whose run's
`report.json` names it and is resumable, failed or awaits an answer. A
resumable or waiting report that names no clone keeps every delivered clone.
Clones left without a `.delivered` file are for the owner to clean up.
The cleanup lock is held only during removal; agents and delivery commands
inherit no ownership of the clone. On Unix, cleanup keeps a clone if its
original directory name now refers to a different directory. Cleanup
rejects symlinks in the clone's parent path, including an inherited `TMPDIR`
alias; on macOS, the system `/var` to `/private/var` alias is accepted when
its ownership and permissions can be verified.

An eligible clone is removed even when it contains owner-controlled read-only
directories; symlinks inside it are removed as links. If content removal
fails, the remaining clone and its existing `.lock`, `.delivered` and `.pid`
sidecars stay, and release returns the error. If a partly removed delivered
clone has no `.git`, ATM does not consult the enclosing repository: `gh` can
still confirm that its PR is closed or merged; without that answer, ATM keeps
the clone.
