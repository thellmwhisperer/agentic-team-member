# Contributing to ATM

ATM is small and alpha. The contributions that help most are concrete: a
repository and an issue where a run failed, a gate that let something through,
a target repository whose configured commands ATM cannot run.

## Filing an issue

ATM runs on issues, including its own, so an issue here is a contract. Give
it:

- **Title**: what should be true and is not.
- **Evidence**: what happened. For a failed run, the `report.json` of the run
  and the relevant lines of `worker*.jsonl`, with the harness and model
  named. Strip paths and hostnames you do not want published.
- **Issue contract**: follow [the issue requirements](docs/configuration.md#the-issue).
  Number the acceptance criteria.
- **Acceptance test**: the end-to-end test that demonstrates the requested behaviour.

An issue names the existing acceptance test to extend, or the new one to write.

## Development setup

```bash
git clone https://github.com/<your-fork>/agentic-team-member.git
cd agentic-team-member
git config core.hooksPath .githooks
scripts/test.sh
```

Use rustup and a C compiler. `rust-toolchain.toml` pins the Rust version and
the rustfmt, Clippy and `llvm-tools-preview` components.
The suite runs real git and fake harness subprocesses.
The pre-commit hook and lint script run `scripts/slopslint.sh`. If the pinned
binary for the current platform is not cached and executable, the script needs
network access to download it into `.tmp/slopslint/` and verify its SHA256.
Run `scripts/slopslint.sh --version` in the source repository before an offline
ATM run; see [clone preparation](docs/how-a-run-flows.md#issue-clone-and-contract).

To run ATM on this repository you need one coding agent CLI (`claude`,
`codex`, `opencode`, `pi`, `cursor-agent` or `agy`) and, for delivery, `no-mistakes`. See
[docs/self-maintenance.md](docs/self-maintenance.md).

## Making a change

The preferred path is the pipeline: open the issue, run ATM on it, let
no-mistakes open the PR, read it before it merges. A hand-made PR is welcome
when the pipeline cannot do the job yet; say so in the PR body.

Either way:

1. Branch off `main`. One change per PR.
2. Cover the changed behaviour with an end-to-end test of the real binary.
   ATM runs the configured suite on the completed work.
3. Do not weaken, skip or delete a test to make a change pass. If a test is
   wrong, say so in the PR and change it in the open.
4. Keep the diff as small as the change allows. No scaffolding for later, no
   speculative hardening, no helpers nobody calls. The repository's slopslint
   ceilings only go down.
5. `scripts/test.sh` and `scripts/lint.sh` must pass locally. `scripts/test.sh`
   runs `cargo test --locked` with eight test threads and a 30-minute timeout.
   Set `RUST_TEST_THREADS=1` to run serially. `ATM_TEST_SHARDS` still sets
   the default thread count. The changed-line check runs separately under
   [`e2e`](docs/configuration.md#atmyaml). Both commands use the same fresh
   `GOCOVERDIR` so LLVM measures the installed CLI used by the tests.
   `scripts/lint.sh` runs rustfmt, Clippy and slopslint.
6. PR titles use a conventional-commit subject (`fix:`, `feat:`, `docs:`,
   `chore:`, `refactor:`, `test:`). The body says why and links the issue.

## CI

ATM runs on Linux and macOS, and on Windows through WSL.

| Workflow | Runs on | Filtered jobs | Does |
|---|---|---|---|
| `rust.yml` | every PR to `main`, push to `main` | Test/lint: paths classified by [`scripts/changed-areas.sh`](scripts/changed-areas.sh) | `make test` and `make lint` on Ubuntu and macOS |
| `release.yml` | push to `main`; manual dispatch with a published tag | dispatch runs only `answers` | On push, release-please keeps a release PR with the changelog from the commits; when it merges, the workflow builds the darwin and linux archives (amd64, arm64) and their checksums, publishes the release, and verifies installation and the exact version on ubuntu and macos. Manual dispatch repeats only that verification against the given tag, with an authenticated GitHub API request and the installer's checksum check. A maintainer marks the blessed release as latest for `atm update` and `install.sh`. |
| `auto-merge.yml` | PR to `main`: `opened`, `reopened`, `ready_for_review`, `labeled`, `synchronize` | non-draft PRs from the same repository | manages `review-required` and `review-completed`, and arms or disarms auto-merge (below) |

`rust.yml` starts on every PR and skips its test jobs when its paths did not
change. Branch protection still calls the Rust summary **Go checks**.
The summary is green when its tests and lint passed or were skipped, red when
they failed or were cancelled (`scripts/ci-summary.sh`). It is the
required check on `main`; a path-filtered workflow that never starts would
leave its check pending and block the merge.

Subject to the no-mistakes review below, auto-merge by squash is armed when
the PR body's `## Risk Assessment` says Low or Medium, and GitHub merges once
CI is green. PRs with High risk or a missing, empty or unreadable risk section
wait for the `risk-reviewed` label. A PR from
`release-please--branches--main--components--atm` that has no risk section and
changes exactly `CHANGELOG.md`, `.release-please-manifest.json`, `Cargo.toml` and
`Cargo.lock` is treated as Low and arms without a label. For PRs on that
branch, each run applies the usual risk rule if a risk section is present or
the file set differs, and disables any previously armed auto-merge while
required risk clearance is missing.
Editing the PR body alone does not trigger the workflow.

Before adding `risk-reviewed`, whoever launched the run writes one comment:

```
Risk reviewed:
<finding id>: fixed | accepted | dismissed - <one-line reason>
```

The label is the switch; the comment is the record.

For PRs with `no-mistakes(...)` commits, the CoS follows
[the label-based review circuit](skills/no-mistakes-review/SKILL.md), which
defines review completion, invalidation after a push, and discard.

## What is accepted

- **Yes**: bug fixes with a regression test, a new gate with the slop it catches
  documented, language support through repository commands with a real
  repository it was tried on, documentation that matches the code.
- **Discuss first**: changes to the contract the agent receives, to the
  report format, to the CLI flags, a new model call anywhere in the pipeline.
- **No without prior discussion**: heavy dependencies, a different test
  framework, large refactors, anything that lets a model decide an edge of the
  pipeline.

## Licensing of contributions

By submitting a pull request you agree that your contribution may be released
under the project's [Apache 2.0 license](LICENSE). No CLA is required.

## Code of conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md).

## Security

Do not open public issues for vulnerabilities. See [SECURITY.md](SECURITY.md).
