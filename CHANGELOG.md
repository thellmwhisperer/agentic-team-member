# Changelog

## [1.8.0](https://github.com/thellmwhisperer/agentic-team-member/compare/atm-v1.37.4...atm-v1.8.0) (2026-12-13)


### Features

* A check that fails after the agent stops the run and asks: approve, fix or stop (part 1 of [#501](https://github.com/thellmwhisperer/agentic-team-member/issues/501)) ([7974cf5](https://github.com/thellmwhisperer/agentic-team-member/commit/7974cf5ea855fc945e5c789005762e23fc47d0c6))
* Agent box: thinking folds like tool calls, clickable rows marked by an underlined arrow, clearer t/h hints ([ef9d278](https://github.com/thellmwhisperer/agentic-team-member/commit/ef9d278ed034f5dd10564b2a0cf26df22b9866c1))
* atm attach of an ended run shows the whole run, gate included, after its clone is gone ([#677](https://github.com/thellmwhisperer/agentic-team-member/issues/677)) ([79ae971](https://github.com/thellmwhisperer/agentic-team-member/commit/79ae971b54d928f847078b877907d62a3e57b736))
* atm run checks config, base green, worker files and delivery before the run ([2bc91c1](https://github.com/thellmwhisperer/agentic-team-member/commit/2bc91c181e401ddd26b0c3f135e6e04e828b482b)), closes [#506](https://github.com/thellmwhisperer/agentic-team-member/issues/506)
* build, test and ship ATM in Rust ([#825](https://github.com/thellmwhisperer/agentic-team-member/issues/825)) ([8fb006f](https://github.com/thellmwhisperer/agentic-team-member/commit/8fb006fae0bcabe423a695285a210dfb33affc77))
* Checks: an e2e row after test runs cover-diff, and resume after an e2e red gives the agent one turn before Checks ([d58450f](https://github.com/thellmwhisperer/agentic-team-member/commit/d58450fe6fb61439327b09cf1f46b40a0c49ae18))
* Checks: every changed line must be executed by an end-to-end run of the real atm binary, or test fails naming the lines ([3d63321](https://github.com/thellmwhisperer/agentic-team-member/commit/3d633216294c09645334577383fe2e9006a1cdfc))
* **cli:** add atm axi watch for gate events ([#690](https://github.com/thellmwhisperer/agentic-team-member/issues/690)) ([6dc3756](https://github.com/thellmwhisperer/agentic-team-member/commit/6dc37565c46a56edc2de384e33e721199c01aa29))
* **cli:** atm steer sends a message to a running pi worker ([#706](https://github.com/thellmwhisperer/agentic-team-member/issues/706)) ([c9b70b4](https://github.com/thellmwhisperer/agentic-team-member/commit/c9b70b49d0a38e2720fcafcbca21bd136aebb4f0))
* **cli:** report pull requests waiting for review in axi watch ([#692](https://github.com/thellmwhisperer/agentic-team-member/issues/692)) ([63b9545](https://github.com/thellmwhisperer/agentic-team-member/commit/63b9545b9eee24c7c84c3053fb18f9fc31e64a1f))
* **cli:** report stalled runs in atm axi watch ([#693](https://github.com/thellmwhisperer/agentic-team-member/issues/693)) ([c457e83](https://github.com/thellmwhisperer/agentic-team-member/commit/c457e836db2f0cc5ac2f3455f24252f21272eb6e))
* **config:** let the machine configuration set any policy key ([#776](https://github.com/thellmwhisperer/agentic-team-member/issues/776)) ([12675f7](https://github.com/thellmwhisperer/agentic-team-member/commit/12675f70e01f395c5288315d4d7f60a69c50e7f8))
* **config:** make check rules configurable under a checks policy area ([#790](https://github.com/thellmwhisperer/agentic-team-member/issues/790)) ([00a7e4e](https://github.com/thellmwhisperer/agentic-team-member/commit/00a7e4e64422b68b32c545b9852d2aa24bcca529))
* **config:** read harness command lines and environment from policy ([#791](https://github.com/thellmwhisperer/agentic-team-member/issues/791)) ([4f30f39](https://github.com/thellmwhisperer/agentic-team-member/commit/4f30f392db4a7289c9683318ea31a652336904f3))
* **config:** read run commit and delivery rules from a delivery policy area ([#786](https://github.com/thellmwhisperer/agentic-team-member/issues/786)) ([f1191b6](https://github.com/thellmwhisperer/agentic-team-member/commit/f1191b639c6d7f70fdd693d23ac2d955fd546a06))
* **config:** read run time limits and retention periods from a limits policy area ([#785](https://github.com/thellmwhisperer/agentic-team-member/issues/785)) ([7105ba6](https://github.com/thellmwhisperer/agentic-team-member/commit/7105ba6d90f28b9d80bb01618a80cfeadcf6f7d7))
* every push to main keeps the end-to-end coverage profile as the cover-main-&lt;sha&gt; artifact ([7668c46](https://github.com/thellmwhisperer/agentic-team-member/commit/7668c46a0f4c29f2bde19818afffe537c94b06e8))
* Remove ATM task types and the entire red/green test ([ff7dd05](https://github.com/thellmwhisperer/agentic-team-member/commit/ff7dd059e463bc23bf9c47ecd4593f1d10e0e2d9))
* Remove the ATM follow-up mechanism ([7aaf300](https://github.com/thellmwhisperer/agentic-team-member/commit/7aaf3008bea7667d3171e2f0b95efe3385cea653))
* **run:** add `ponytail: false` .atm.yaml key to skip the ponytail step ([#678](https://github.com/thellmwhisperer/agentic-team-member/issues/678)) ([a423fd4](https://github.com/thellmwhisperer/agentic-team-member/commit/a423fd47a2e29b36c38734f55d17d1a950c3a868))
* **run:** add antigravity harness running agy in print mode ([#799](https://github.com/thellmwhisperer/agentic-team-member/issues/799)) ([6005f61](https://github.com/thellmwhisperer/agentic-team-member/commit/6005f6146238f510dd5595e82f13b28857d9de11))
* **run:** add atm run --set key=value to override a policy key for one run ([#780](https://github.com/thellmwhisperer/agentic-team-member/issues/780)) ([9ae457d](https://github.com/thellmwhisperer/agentic-team-member/commit/9ae457d3acd8ec3aa96c6ed2f90ed153b4e0384b))
* **run:** add atm run --system-prompt for every worker harness ([#684](https://github.com/thellmwhisperer/agentic-team-member/issues/684)) ([73ccb45](https://github.com/thellmwhisperer/agentic-team-member/commit/73ccb45f53455eb34160807918c98aca7c5a8214))
* **run:** add per-run step skipping ([#705](https://github.com/thellmwhisperer/agentic-team-member/issues/705)) ([daaf9dc](https://github.com/thellmwhisperer/agentic-team-member/commit/daaf9dcc0380295f39316e1187987fcb4c852d48))
* **run:** let a run replace the fix turn's brief with --fix-brief-template ([#781](https://github.com/thellmwhisperer/agentic-team-member/issues/781)) ([1421dd5](https://github.com/thellmwhisperer/agentic-team-member/commit/1421dd55d1681587ec6805a35470e5f3c4af4401))
* **run:** let atm run replace or turn off each embedded agent text ([#703](https://github.com/thellmwhisperer/agentic-team-member/issues/703)) ([4f191c7](https://github.com/thellmwhisperer/agentic-team-member/commit/4f191c721118849fb0b0e049f9253b8633790fad))
* **run:** make ponytail cut rules configurable in the policy file ([#793](https://github.com/thellmwhisperer/agentic-team-member/issues/793)) ([c91f70d](https://github.com/thellmwhisperer/agentic-team-member/commit/c91f70dadd6942e3ba1e45aa974d5ad8c678417c))
* **run:** make the worker write sandbox configurable, allowing writes anywhere by default ([#757](https://github.com/thellmwhisperer/agentic-team-member/issues/757)) ([446446f](https://github.com/thellmwhisperer/agentic-team-member/commit/446446f1e3fe23f062dddd602ec7e800d60c0ca1))
* **run:** read briefs, system prompt and skills from files installed beside atm ([#761](https://github.com/thellmwhisperer/agentic-team-member/issues/761)) ([8fe9cc9](https://github.com/thellmwhisperer/agentic-team-member/commit/8fe9cc976251fe50c7d198ee92b4e737db335bcb))
* **run:** read retry, ask, resume and skip rules from the decisions config ([#794](https://github.com/thellmwhisperer/agentic-team-member/issues/794)) ([69cd97c](https://github.com/thellmwhisperer/agentic-team-member/commit/69cd97cb58f30d5e9ea07026cf4cc515a763107d))
* **run:** read the base branch from .atm.yaml's base_ref key ([#758](https://github.com/thellmwhisperer/agentic-team-member/issues/758)) ([0482e0b](https://github.com/thellmwhisperer/agentic-team-member/commit/0482e0be366a264af7803d6dfc1c90b122bb66e6))
* **run:** show a codex worker's context used and window in the Agent row ([#719](https://github.com/thellmwhisperer/agentic-team-member/issues/719)) ([9f38b67](https://github.com/thellmwhisperer/agentic-team-member/commit/9f38b67572783926cb5852c62fa2888ffd667906))
* **run:** show a hermes worker's context used and window in the Agent row ([#775](https://github.com/thellmwhisperer/agentic-team-member/issues/775)) ([a907f7a](https://github.com/thellmwhisperer/agentic-team-member/commit/a907f7acda2596fabe276e99f7361d89f8f000cf))
* **run:** show OpenCode worker context and window ([#724](https://github.com/thellmwhisperer/agentic-team-member/issues/724)) ([dd1f855](https://github.com/thellmwhisperer/agentic-team-member/commit/dd1f8553d9d073b6b606b904c8ec8a1f8f81ff01))
* **run:** workers start with SYSTEM.md as their system prompt ([c14f26f](https://github.com/thellmwhisperer/agentic-team-member/commit/c14f26f94e7e693121f500ed22d31e5c3141342e))
* **run:** x on the run screen and atm stop stop one run whose agent is working ([#720](https://github.com/thellmwhisperer/agentic-team-member/issues/720)) ([2473918](https://github.com/thellmwhisperer/agentic-team-member/commit/2473918b80bfb1f6196a909b96dc3b687d9334a8))
* The Delivery row opens like Checks: one sub-row per part (commit, review, repair, command) with its state and time ([eb5e743](https://github.com/thellmwhisperer/agentic-team-member/commit/eb5e743a4b9fb496edac03132ae42b5415a938a4))
* The output event names the command that printed the line (child A of [#480](https://github.com/thellmwhisperer/agentic-team-member/issues/480)) ([2891833](https://github.com/thellmwhisperer/agentic-team-member/commit/28918339f33c40e8fd290946060bc481c34c4671))
* **tui:** name each gate step's no-mistakes agent in the Gate box ([#805](https://github.com/thellmwhisperer/agentic-team-member/issues/805)) ([480c252](https://github.com/thellmwhisperer/agentic-team-member/commit/480c2526aa99846fb7975e83bea4fcf9dde1fc2a))
* **tui:** name the harness, model and effort on the Agent and Slop detector rows ([#806](https://github.com/thellmwhisperer/agentic-team-member/issues/806)) ([8efd0e6](https://github.com/thellmwhisperer/agentic-team-member/commit/8efd0e63822d50e4b61b0efe4f8ecf3a8d9b5bfe))
* **tui:** show a steer and the agent's answer to it on the run screen ([#760](https://github.com/thellmwhisperer/agentic-team-member/issues/760)) ([2af0a80](https://github.com/thellmwhisperer/agentic-team-member/commit/2af0a808cd5edc33014f77c0bca9e288477b6073))
* **tui:** show the worker's context used and window on the Agent row ([#704](https://github.com/thellmwhisperer/agentic-team-member/issues/704)) ([fb52a0c](https://github.com/thellmwhisperer/agentic-team-member/commit/fb52a0c38cd2258c728387a094daab286c2cbfe4))


### Bug Fixes

* A contract repair agent that merges main fails as moved HEAD, not as a protected test it never edited ([aea9b05](https://github.com/thellmwhisperer/agentic-team-member/commit/aea9b05f6a1fc6e4af35a7c8208d9d6230fd3f97))
* allow ATM agents to work beyond one hour ([3c4e252](https://github.com/thellmwhisperer/agentic-team-member/commit/3c4e25220a157334e2c5cfb8a426be9dc5b698f1))
* An agent running a checks command is not stopped as silent before check_timeout ([0499760](https://github.com/thellmwhisperer/agentic-team-member/commit/04997602f0a9dce003d62d5785e12f084be45a25))
* atm run --follow creates the herdr workspace when it is missing, instead of starting the run with no tab ([e7202bf](https://github.com/thellmwhisperer/agentic-team-member/commit/e7202bf1d3b27ad63f7bd5a2fdc824a7cf4f92bc))
* **ci:** authenticate published release verification ([#557](https://github.com/thellmwhisperer/agentic-team-member/issues/557)) ([01575d2](https://github.com/thellmwhisperer/agentic-team-member/commit/01575d2511d4b7432b9d5337ef82e95668e816f0))
* **cli:** pass --closes from the delivery script so merged PRs close their issue ([#769](https://github.com/thellmwhisperer/agentic-team-member/issues/769)) ([8bb652a](https://github.com/thellmwhisperer/agentic-team-member/commit/8bb652a36909b08b20ca1ca6639b294b5bbfad8a))
* **cli:** remove broken axi watch command ([#696](https://github.com/thellmwhisperer/agentic-team-member/issues/696)) ([25876ac](https://github.com/thellmwhisperer/agentic-team-member/commit/25876ac0c3a0f3ac39d05b97a2b035fc51169ec4))
* **config:** let --harness hermes drop inherited model and effort ([#801](https://github.com/thellmwhisperer/agentic-team-member/issues/801)) ([513449d](https://github.com/thellmwhisperer/agentic-team-member/commit/513449d90527e1bd488848756722ea2f4cc5a974))
* Delivery fails a run when no-mistakes' 8-minute wait elapses while the gate is still running ([319997a](https://github.com/thellmwhisperer/agentic-team-member/commit/319997a31384f2ae80f1aedeb3cd23b7aea6a1bb))
* Delivery keeps waiting while its bound no-mistakes run awaits a decision ([e6815df](https://github.com/thellmwhisperer/agentic-team-member/commit/e6815dfde18dabcb14b197aeabd9fed795889a2b))
* detect hung agents by activity and uncap Checks ([2a711b8](https://github.com/thellmwhisperer/agentic-team-member/commit/2a711b85b315101d07cd8e220eb67b7fb8d9b5a1))
* Fake agents of the test suites exit when their test is killed, instead of polling forever as orphans ([f785b78](https://github.com/thellmwhisperer/agentic-team-member/commit/f785b78d2253bc41afcfae79911210ef757f805f))
* held fakes of codex, pi, cursor and opencode exit when their test binary is killed ([06a3d18](https://github.com/thellmwhisperer/agentic-team-member/commit/06a3d18f521127399609b3b03e35e1ea54a2ed39))
* OpenCode 2 worker fails on removed CLI flags ([#676](https://github.com/thellmwhisperer/agentic-team-member/issues/676)) ([5d177ac](https://github.com/thellmwhisperer/agentic-team-member/commit/5d177acfcce1ca38de68e14a5bfaedf0f3dd4565))
* Ponytail keeps every cut that compiles and passes: quoting the issue is no reason to undo, dependent files are judged together ([4134f2d](https://github.com/thellmwhisperer/agentic-team-member/commit/4134f2d01839a48d516e0266ac2f41f20d2fc090))
* Process substitution in an agent's command crashes atm serve and every run in it ([74775d2](https://github.com/thellmwhisperer/agentic-team-member/commit/74775d20589fe17a4ec1c14d77f56953f964182c))
* Proof: test_file reutiliza un verde de Go aunque cambien las fuentes del binario hijo ([74a4802](https://github.com/thellmwhisperer/agentic-team-member/commit/74a4802489de263d530e140bc2cfc3dc1ca0ba8f))
* re-sign the downloaded slopslint binary ad hoc on macOS ([#759](https://github.com/thellmwhisperer/agentic-team-member/issues/759)) ([9fe6f25](https://github.com/thellmwhisperer/agentic-team-member/commit/9fe6f25f0339a97b718a4e82a9b42c1519260348))
* Read-only reviewers get a scratch directory outside the clone for the files their checks write ([7e2acba](https://github.com/thellmwhisperer/agentic-team-member/commit/7e2acba7fd9fec19889c08e5be38c305a05b07a4))
* Release PRs from release-please arm auto-merge at once, without labels ([bb493ad](https://github.com/thellmwhisperer/agentic-team-member/commit/bb493ad837a63631c62ea19374c4edec2a15ca60))
* remove remaining issue and test preservation policies ([d14c4c9](https://github.com/thellmwhisperer/agentic-team-member/commit/d14c4c9d7d46ec5b98f0ba7d79f29bf1971a6d2e))
* **run:** handle ignored nested repositories without commits ([#754](https://github.com/thellmwhisperer/agentic-team-member/issues/754)) ([1df3e26](https://github.com/thellmwhisperer/agentic-team-member/commit/1df3e26fbd9110d27d9ac628423aa5a7021a2d06))
* **run:** keep the Agent's context and compactions after the step and in report.json ([#762](https://github.com/thellmwhisperer/agentic-team-member/issues/762)) ([23f31f5](https://github.com/thellmwhisperer/agentic-team-member/commit/23f31f5a8e8f521e112a23177b2bd9fc8c6bbc2e))
* **run:** keep the clone when delivery is skipped ([#823](https://github.com/thellmwhisperer/agentic-team-member/issues/823)) ([1634f3f](https://github.com/thellmwhisperer/agentic-team-member/commit/1634f3f5dd017c9738a6c1242f32c022cd7ebb7b))
* **run:** read .atm.yaml from the saved base commit on resume ([#778](https://github.com/thellmwhisperer/agentic-team-member/issues/778)) ([a78d7e5](https://github.com/thellmwhisperer/agentic-team-member/commit/a78d7e50fb86738ed5fa07e418061285f5080bfb))
* Runs in one atm serve race on wordText's shared shell config ([2dfa462](https://github.com/thellmwhisperer/agentic-team-member/commit/2dfa462fb8bedd75896aa15a49d96b8a4ed6ea2d))
* **run:** send codex, opencode and cursor their brief on stdin ([#768](https://github.com/thellmwhisperer/agentic-team-member/issues/768)) ([33a6d9e](https://github.com/thellmwhisperer/agentic-team-member/commit/33a6d9eda393d9bde4543d679f97bc4cfa26e1e0))
* **run:** show a claude worker's context window in the Agent row ([#726](https://github.com/thellmwhisperer/agentic-team-member/issues/726)) ([44232ed](https://github.com/thellmwhisperer/agentic-team-member/commit/44232ed657439d7aa34757585b5429c4612518d4))
* **run:** show pi built-in provider context windows ([#722](https://github.com/thellmwhisperer/agentic-team-member/issues/722)) ([93aa073](https://github.com/thellmwhisperer/agentic-team-member/commit/93aa073cf4adb45ca7a3a88b3d7153b08da2d244))
* **run:** show the window of a pi model an extension registers ([#818](https://github.com/thellmwhisperer/agentic-team-member/issues/818)) ([b5e4381](https://github.com/thellmwhisperer/agentic-team-member/commit/b5e4381a1330edc7d6ce1a178670155c63d0c5a7))
* Screen fix batch: the right column always shows the running step, the Agent box names model and effort, the issue title wraps and folds ([025d0c0](https://github.com/thellmwhisperer/agentic-team-member/commit/025d0c04b0ac1183f5fa9a7a0685a08854999c6f))
* Test repository template races Git maintenance while being copied ([dea225c](https://github.com/thellmwhisperer/agentic-team-member/commit/dea225cf07ce33b2803e67e488c526f92e211a45))
* the fake agent takes its own session when FAKE_AGENT_SETSID is set ([715601d](https://github.com/thellmwhisperer/agentic-team-member/commit/715601d33fac41d45aa812a5be32f738d6e73893))
* The implementing agent gets its own scratch directory, as the scope review does ([12a970b](https://github.com/thellmwhisperer/agentic-team-member/commit/12a970b3f58467f8979ab27d673404243d5b7eef))
* the lost-server test waits for its released fake agent ([8360133](https://github.com/thellmwhisperer/agentic-team-member/commit/8360133aa8787307af41e16208d4acf48a2fd18d))
* **tui:** a decision shows what failed and how to answer, and a gate over offers no abort ([a9c0cbd](https://github.com/thellmwhisperer/agentic-team-member/commit/a9c0cbdc2713641927bfea576c169e03389344a2))
* **tui:** a gate step that runs shows the time it has run, also on a screen opened after it started ([a294835](https://github.com/thellmwhisperer/agentic-team-member/commit/a294835654752af20277b86feff7fca5494244b4))
* **tui:** Delivery shows running while its gate goes on, and a decision keeps the screen ([a796dc6](https://github.com/thellmwhisperer/agentic-team-member/commit/a796dc66314e4111662b6e38d0b078b332c35cba))
* **tui:** keep a wrapped code line's last letter off its own row ([#765](https://github.com/thellmwhisperer/agentic-team-member/issues/765)) ([1b2f2bc](https://github.com/thellmwhisperer/agentic-team-member/commit/1b2f2bc6034b331618dc441eedc25df37957b977))
* **tui:** keep the attach screen open once the gate is over, until q ([8d20b23](https://github.com/thellmwhisperer/agentic-team-member/commit/8d20b236468dec011afdcf9fb60c3dd2504c8856))
* **tui:** read an ended run's gate reported under other_branch_run ([#815](https://github.com/thellmwhisperer/agentic-team-member/issues/815)) ([3089900](https://github.com/thellmwhisperer/agentic-team-member/commit/3089900f2b308779c230aebbd96bc07a3c461ec2))
* **tui:** stop the run screen showing a gate step as running after its clone is removed ([#812](https://github.com/thellmwhisperer/agentic-team-member/issues/812)) ([e4260cf](https://github.com/thellmwhisperer/agentic-team-member/commit/e4260cf29d25418f906d6ee73abd523eb7f44766))
* **tui:** the delivery command's output never shows, and Delivery never flickers failed before the gate answers ([c8f7f3d](https://github.com/thellmwhisperer/agentic-team-member/commit/c8f7f3d61cbc7feeff7b5a40c6d0ec29b54670a6))
* **tui:** the Gate box leaves out the empty lines no-mistakes writes between log entries ([da89e08](https://github.com/thellmwhisperer/agentic-team-member/commit/da89e08223bb6558b25c3c51f446da9baf151ad1)), closes [#621](https://github.com/thellmwhisperer/agentic-team-member/issues/621)
* **tui:** the gate's running step turns and counts in real time after the run's end ([c8c126b](https://github.com/thellmwhisperer/agentic-team-member/commit/c8c126b04bddad74c3ce5376a828620b6c1bbe54)), closes [#621](https://github.com/thellmwhisperer/agentic-team-member/issues/621)
* **tui:** the screen keeps the terminal through Delivery and shows the gate from Delivery's start ([648253c](https://github.com/thellmwhisperer/agentic-team-member/commit/648253c1958d770a52505930b3d16258aca3aff1))


### Miscellaneous Chores

* release 1.8.0 ([#669](https://github.com/thellmwhisperer/agentic-team-member/issues/669)) ([821521b](https://github.com/thellmwhisperer/agentic-team-member/commit/821521bb86d918b4a01f5fdcf3e39178510f17e0))

## [1.37.4](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.37.3...v1.37.4) (2026-12-13)


### Bug Fixes

* **run:** keep the clone when delivery is skipped ([#823](https://github.com/thellmwhisperer/agentic-team-member/issues/823)) ([1634f3f](https://github.com/thellmwhisperer/agentic-team-member/commit/1634f3f5dd017c9738a6c1242f32c022cd7ebb7b))

## [1.37.3](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.37.2...v1.37.3) (2026-12-07)


### Bug Fixes

* **run:** show the window of a pi model an extension registers ([#818](https://github.com/thellmwhisperer/agentic-team-member/issues/818)) ([b5e4381](https://github.com/thellmwhisperer/agentic-team-member/commit/b5e4381a1330edc7d6ce1a178670155c63d0c5a7))

## [1.37.2](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.37.1...v1.37.2) (2026-12-06)


### Bug Fixes

* **tui:** read an ended run's gate reported under other_branch_run ([#815](https://github.com/thellmwhisperer/agentic-team-member/issues/815)) ([3089900](https://github.com/thellmwhisperer/agentic-team-member/commit/3089900f2b308779c230aebbd96bc07a3c461ec2))

## [1.37.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.37.0...v1.37.1) (2026-12-06)


### Bug Fixes

* **tui:** stop the run screen showing a gate step as running after its clone is removed ([#812](https://github.com/thellmwhisperer/agentic-team-member/issues/812)) ([e4260cf](https://github.com/thellmwhisperer/agentic-team-member/commit/e4260cf29d25418f906d6ee73abd523eb7f44766))

## [1.37.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.36.0...v1.37.0) (2026-12-04)


### Features

* **tui:** name the harness, model and effort on the Agent and Slop detector rows ([#806](https://github.com/thellmwhisperer/agentic-team-member/issues/806)) ([8efd0e6](https://github.com/thellmwhisperer/agentic-team-member/commit/8efd0e63822d50e4b61b0efe4f8ecf3a8d9b5bfe))

## [1.36.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.35.1...v1.36.0) (2026-12-04)


### Features

* **tui:** name each gate step's no-mistakes agent in the Gate box ([#805](https://github.com/thellmwhisperer/agentic-team-member/issues/805)) ([480c252](https://github.com/thellmwhisperer/agentic-team-member/commit/480c2526aa99846fb7975e83bea4fcf9dde1fc2a))

## [1.35.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.35.0...v1.35.1) (2026-12-04)


### Bug Fixes

* **config:** let --harness hermes drop inherited model and effort ([#801](https://github.com/thellmwhisperer/agentic-team-member/issues/801)) ([513449d](https://github.com/thellmwhisperer/agentic-team-member/commit/513449d90527e1bd488848756722ea2f4cc5a974))

## [1.35.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.34.0...v1.35.0) (2026-12-04)


### Features

* **run:** add antigravity harness running agy in print mode ([#799](https://github.com/thellmwhisperer/agentic-team-member/issues/799)) ([6005f61](https://github.com/thellmwhisperer/agentic-team-member/commit/6005f6146238f510dd5595e82f13b28857d9de11))

## [1.34.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.33.0...v1.34.0) (2026-12-03)


### Features

* **config:** read harness command lines and environment from policy ([#791](https://github.com/thellmwhisperer/agentic-team-member/issues/791)) ([4f30f39](https://github.com/thellmwhisperer/agentic-team-member/commit/4f30f392db4a7289c9683318ea31a652336904f3))

## [1.33.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.32.0...v1.33.0) (2026-12-03)


### Features

* **run:** read retry, ask, resume and skip rules from the decisions config ([#794](https://github.com/thellmwhisperer/agentic-team-member/issues/794)) ([69cd97c](https://github.com/thellmwhisperer/agentic-team-member/commit/69cd97cb58f30d5e9ea07026cf4cc515a763107d))

## [1.32.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.31.0...v1.32.0) (2026-12-03)


### Features

* **run:** make ponytail cut rules configurable in the policy file ([#793](https://github.com/thellmwhisperer/agentic-team-member/issues/793)) ([c91f70d](https://github.com/thellmwhisperer/agentic-team-member/commit/c91f70dadd6942e3ba1e45aa974d5ad8c678417c))

## [1.31.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.30.0...v1.31.0) (2026-12-03)


### Features

* **config:** make check rules configurable under a checks policy area ([#790](https://github.com/thellmwhisperer/agentic-team-member/issues/790)) ([00a7e4e](https://github.com/thellmwhisperer/agentic-team-member/commit/00a7e4e64422b68b32c545b9852d2aa24bcca529))

## [1.30.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.29.0...v1.30.0) (2026-12-03)


### Features

* **config:** read run commit and delivery rules from a delivery policy area ([#786](https://github.com/thellmwhisperer/agentic-team-member/issues/786)) ([f1191b6](https://github.com/thellmwhisperer/agentic-team-member/commit/f1191b639c6d7f70fdd693d23ac2d955fd546a06))

## [1.29.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.28.0...v1.29.0) (2026-12-03)


### Features

* **config:** read run time limits and retention periods from a limits policy area ([#785](https://github.com/thellmwhisperer/agentic-team-member/issues/785)) ([7105ba6](https://github.com/thellmwhisperer/agentic-team-member/commit/7105ba6d90f28b9d80bb01618a80cfeadcf6f7d7))

## [1.28.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.27.0...v1.28.0) (2026-12-03)


### Features

* **run:** add atm run --set key=value to override a policy key for one run ([#780](https://github.com/thellmwhisperer/agentic-team-member/issues/780)) ([9ae457d](https://github.com/thellmwhisperer/agentic-team-member/commit/9ae457d3acd8ec3aa96c6ed2f90ed153b4e0384b))

## [1.27.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.26.1...v1.27.0) (2026-12-03)


### Features

* **run:** let a run replace the fix turn's brief with --fix-brief-template ([#781](https://github.com/thellmwhisperer/agentic-team-member/issues/781)) ([1421dd5](https://github.com/thellmwhisperer/agentic-team-member/commit/1421dd55d1681587ec6805a35470e5f3c4af4401))

## [1.26.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.26.0...v1.26.1) (2026-12-03)


### Bug Fixes

* **run:** read .atm.yaml from the saved base commit on resume ([#778](https://github.com/thellmwhisperer/agentic-team-member/issues/778)) ([a78d7e5](https://github.com/thellmwhisperer/agentic-team-member/commit/a78d7e50fb86738ed5fa07e418061285f5080bfb))

## [1.26.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.25.0...v1.26.0) (2026-12-03)


### Features

* **config:** let the machine configuration set any policy key ([#776](https://github.com/thellmwhisperer/agentic-team-member/issues/776)) ([12675f7](https://github.com/thellmwhisperer/agentic-team-member/commit/12675f70e01f395c5288315d4d7f60a69c50e7f8))

## [1.25.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.24.1...v1.25.0) (2026-12-03)


### Features

* **run:** show a hermes worker's context used and window in the Agent row ([#775](https://github.com/thellmwhisperer/agentic-team-member/issues/775)) ([a907f7a](https://github.com/thellmwhisperer/agentic-team-member/commit/a907f7acda2596fabe276e99f7361d89f8f000cf))

## [1.24.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.24.0...v1.24.1) (2026-12-03)


### Bug Fixes

* **run:** keep the Agent's context and compactions after the step and in report.json ([#762](https://github.com/thellmwhisperer/agentic-team-member/issues/762)) ([23f31f5](https://github.com/thellmwhisperer/agentic-team-member/commit/23f31f5a8e8f521e112a23177b2bd9fc8c6bbc2e))

## [1.24.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.23.3...v1.24.0) (2026-12-03)


### Features

* **run:** read the base branch from .atm.yaml's base_ref key ([#758](https://github.com/thellmwhisperer/agentic-team-member/issues/758)) ([0482e0b](https://github.com/thellmwhisperer/agentic-team-member/commit/0482e0be366a264af7803d6dfc1c90b122bb66e6))

## [1.23.3](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.23.2...v1.23.3) (2026-12-03)


### Bug Fixes

* **cli:** pass --closes from the delivery script so merged PRs close their issue ([#769](https://github.com/thellmwhisperer/agentic-team-member/issues/769)) ([8bb652a](https://github.com/thellmwhisperer/agentic-team-member/commit/8bb652a36909b08b20ca1ca6639b294b5bbfad8a))

## [1.23.2](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.23.1...v1.23.2) (2026-12-03)


### Bug Fixes

* **run:** send codex, opencode and cursor their brief on stdin ([#768](https://github.com/thellmwhisperer/agentic-team-member/issues/768)) ([33a6d9e](https://github.com/thellmwhisperer/agentic-team-member/commit/33a6d9eda393d9bde4543d679f97bc4cfa26e1e0))

## [1.23.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.23.0...v1.23.1) (2026-12-02)


### Bug Fixes

* **tui:** keep a wrapped code line's last letter off its own row ([#765](https://github.com/thellmwhisperer/agentic-team-member/issues/765)) ([1b2f2bc](https://github.com/thellmwhisperer/agentic-team-member/commit/1b2f2bc6034b331618dc441eedc25df37957b977))

## [1.23.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.22.0...v1.23.0) (2026-12-02)


### Features

* **run:** read briefs, system prompt and skills from files installed beside atm ([#761](https://github.com/thellmwhisperer/agentic-team-member/issues/761)) ([8fe9cc9](https://github.com/thellmwhisperer/agentic-team-member/commit/8fe9cc976251fe50c7d198ee92b4e737db335bcb))

## [1.22.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.21.2...v1.22.0) (2026-12-02)


### Features

* **run:** make the worker write sandbox configurable, allowing writes anywhere by default ([#757](https://github.com/thellmwhisperer/agentic-team-member/issues/757)) ([446446f](https://github.com/thellmwhisperer/agentic-team-member/commit/446446f1e3fe23f062dddd602ec7e800d60c0ca1))
* **tui:** show a steer and the agent's answer to it on the run screen ([#760](https://github.com/thellmwhisperer/agentic-team-member/issues/760)) ([2af0a80](https://github.com/thellmwhisperer/agentic-team-member/commit/2af0a808cd5edc33014f77c0bca9e288477b6073))


### Bug Fixes

* re-sign the downloaded slopslint binary ad hoc on macOS ([#759](https://github.com/thellmwhisperer/agentic-team-member/issues/759)) ([9fe6f25](https://github.com/thellmwhisperer/agentic-team-member/commit/9fe6f25f0339a97b718a4e82a9b42c1519260348))

## [1.21.2](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.21.1...v1.21.2) (2026-11-28)


### Bug Fixes

* **run:** handle ignored nested repositories without commits ([#754](https://github.com/thellmwhisperer/agentic-team-member/issues/754)) ([1df3e26](https://github.com/thellmwhisperer/agentic-team-member/commit/1df3e26fbd9110d27d9ac628423aa5a7021a2d06))

## [1.21.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.21.0...v1.21.1) (2026-11-19)


### Bug Fixes

* **run:** show a claude worker's context window in the Agent row ([#726](https://github.com/thellmwhisperer/agentic-team-member/issues/726)) ([44232ed](https://github.com/thellmwhisperer/agentic-team-member/commit/44232ed657439d7aa34757585b5429c4612518d4))

## [1.21.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.20.0...v1.21.0) (2026-11-19)


### Features

* **run:** show a codex worker's context used and window in the Agent row ([#719](https://github.com/thellmwhisperer/agentic-team-member/issues/719)) ([9f38b67](https://github.com/thellmwhisperer/agentic-team-member/commit/9f38b67572783926cb5852c62fa2888ffd667906))

## [1.20.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.19.1...v1.20.0) (2026-11-19)


### Features

* **run:** show OpenCode worker context and window ([#724](https://github.com/thellmwhisperer/agentic-team-member/issues/724)) ([dd1f855](https://github.com/thellmwhisperer/agentic-team-member/commit/dd1f8553d9d073b6b606b904c8ec8a1f8f81ff01))

## [1.19.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.19.0...v1.19.1) (2026-11-19)


### Bug Fixes

* **run:** show pi built-in provider context windows ([#722](https://github.com/thellmwhisperer/agentic-team-member/issues/722)) ([93aa073](https://github.com/thellmwhisperer/agentic-team-member/commit/93aa073cf4adb45ca7a3a88b3d7153b08da2d244))

## [1.19.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.18.0...v1.19.0) (2026-11-19)


### Features

* **run:** x on the run screen and atm stop stop one run whose agent is working ([#720](https://github.com/thellmwhisperer/agentic-team-member/issues/720)) ([2473918](https://github.com/thellmwhisperer/agentic-team-member/commit/2473918b80bfb1f6196a909b96dc3b687d9334a8))

## [1.18.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.17.0...v1.18.0) (2026-11-18)


### Features

* **run:** add per-run step skipping ([#705](https://github.com/thellmwhisperer/agentic-team-member/issues/705)) ([daaf9dc](https://github.com/thellmwhisperer/agentic-team-member/commit/daaf9dcc0380295f39316e1187987fcb4c852d48))

## [1.17.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.16.0...v1.17.0) (2026-11-17)


### Features

* **cli:** atm steer sends a message to a running pi worker ([#706](https://github.com/thellmwhisperer/agentic-team-member/issues/706)) ([c9b70b4](https://github.com/thellmwhisperer/agentic-team-member/commit/c9b70b49d0a38e2720fcafcbca21bd136aebb4f0))

## [1.16.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.15.0...v1.16.0) (2026-11-17)


### Features

* **run:** let atm run replace or turn off each embedded agent text ([#703](https://github.com/thellmwhisperer/agentic-team-member/issues/703)) ([4f191c7](https://github.com/thellmwhisperer/agentic-team-member/commit/4f191c721118849fb0b0e049f9253b8633790fad))

## [1.15.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.14.1...v1.15.0) (2026-11-17)


### Features

* **tui:** show the worker's context used and window on the Agent row ([#704](https://github.com/thellmwhisperer/agentic-team-member/issues/704)) ([fb52a0c](https://github.com/thellmwhisperer/agentic-team-member/commit/fb52a0c38cd2258c728387a094daab286c2cbfe4))

## [1.14.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.14.0...v1.14.1) (2026-11-15)


### Bug Fixes

* **cli:** remove broken axi watch command ([#696](https://github.com/thellmwhisperer/agentic-team-member/issues/696)) ([25876ac](https://github.com/thellmwhisperer/agentic-team-member/commit/25876ac0c3a0f3ac39d05b97a2b035fc51169ec4))

## [1.14.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.13.0...v1.14.0) (2026-11-15)


### Features

* **cli:** report stalled runs in atm axi watch ([#693](https://github.com/thellmwhisperer/agentic-team-member/issues/693)) ([c457e83](https://github.com/thellmwhisperer/agentic-team-member/commit/c457e836db2f0cc5ac2f3455f24252f21272eb6e))

## [1.13.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.12.0...v1.13.0) (2026-11-15)


### Features

* **cli:** report pull requests waiting for review in axi watch ([#692](https://github.com/thellmwhisperer/agentic-team-member/issues/692)) ([63b9545](https://github.com/thellmwhisperer/agentic-team-member/commit/63b9545b9eee24c7c84c3053fb18f9fc31e64a1f))

## [1.12.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.11.0...v1.12.0) (2026-11-15)


### Features

* **cli:** add atm axi watch for gate events ([#690](https://github.com/thellmwhisperer/agentic-team-member/issues/690)) ([6dc3756](https://github.com/thellmwhisperer/agentic-team-member/commit/6dc37565c46a56edc2de384e33e721199c01aa29))

## [1.11.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.10.1...v1.11.0) (2026-11-13)


### Features

* **run:** add atm run --system-prompt for every worker harness ([#684](https://github.com/thellmwhisperer/agentic-team-member/issues/684)) ([73ccb45](https://github.com/thellmwhisperer/agentic-team-member/commit/73ccb45f53455eb34160807918c98aca7c5a8214))

## [1.10.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.10.0...v1.10.1) (2026-11-13)


### Bug Fixes

* OpenCode 2 worker fails on removed CLI flags ([#676](https://github.com/thellmwhisperer/agentic-team-member/issues/676)) ([5d177ac](https://github.com/thellmwhisperer/agentic-team-member/commit/5d177acfcce1ca38de68e14a5bfaedf0f3dd4565))

## [1.10.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.9.0...v1.10.0) (2026-11-13)


### Features

* **run:** add `ponytail: false` .atm.yaml key to skip the ponytail step ([#678](https://github.com/thellmwhisperer/agentic-team-member/issues/678)) ([a423fd4](https://github.com/thellmwhisperer/agentic-team-member/commit/a423fd47a2e29b36c38734f55d17d1a950c3a868))

## [1.9.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.8.0...v1.9.0) (2026-11-13)


### Features

* atm attach of an ended run shows the whole run, gate included, after its clone is gone ([#677](https://github.com/thellmwhisperer/agentic-team-member/issues/677)) ([79ae971](https://github.com/thellmwhisperer/agentic-team-member/commit/79ae971b54d928f847078b877907d62a3e57b736))

## [1.8.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.7.3...v1.8.0) (2026-11-11)


### Miscellaneous Chores

* release 1.8.0 ([#669](https://github.com/thellmwhisperer/agentic-team-member/issues/669)) ([821521b](https://github.com/thellmwhisperer/agentic-team-member/commit/821521bb86d918b4a01f5fdcf3e39178510f17e0))

## [1.7.3](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.7.2...v1.7.3) (2026-11-09)


### Bug Fixes

* **tui:** a decision shows what failed and how to answer, and a gate over offers no abort ([a9c0cbd](https://github.com/thellmwhisperer/agentic-team-member/commit/a9c0cbdc2713641927bfea576c169e03389344a2))
* **tui:** a gate step that runs shows the time it has run, also on a screen opened after it started ([a294835](https://github.com/thellmwhisperer/agentic-team-member/commit/a294835654752af20277b86feff7fca5494244b4))
* **tui:** Delivery shows running while its gate goes on, and a decision keeps the screen ([a796dc6](https://github.com/thellmwhisperer/agentic-team-member/commit/a796dc66314e4111662b6e38d0b078b332c35cba))
* **tui:** the delivery command's output never shows, and Delivery never flickers failed before the gate answers ([c8f7f3d](https://github.com/thellmwhisperer/agentic-team-member/commit/c8f7f3d61cbc7feeff7b5a40c6d0ec29b54670a6))
* **tui:** the screen keeps the terminal through Delivery and shows the gate from Delivery's start ([648253c](https://github.com/thellmwhisperer/agentic-team-member/commit/648253c1958d770a52505930b3d16258aca3aff1))

## [1.7.2](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.7.1...v1.7.2) (2026-11-09)


### Bug Fixes

* **tui:** keep the attach screen open once the gate is over, until q ([8d20b23](https://github.com/thellmwhisperer/agentic-team-member/commit/8d20b236468dec011afdcf9fb60c3dd2504c8856))
* **tui:** the Gate box leaves out the empty lines no-mistakes writes between log entries ([da89e08](https://github.com/thellmwhisperer/agentic-team-member/commit/da89e08223bb6558b25c3c51f446da9baf151ad1)), closes [#621](https://github.com/thellmwhisperer/agentic-team-member/issues/621)
* **tui:** the gate's running step turns and counts in real time after the run's end ([c8c126b](https://github.com/thellmwhisperer/agentic-team-member/commit/c8c126b04bddad74c3ce5376a828620b6c1bbe54)), closes [#621](https://github.com/thellmwhisperer/agentic-team-member/issues/621)

## [1.7.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.7.0...v1.7.1) (2026-10-21)


### Bug Fixes

* detect hung agents by activity and uncap Checks ([2a711b8](https://github.com/thellmwhisperer/agentic-team-member/commit/2a711b85b315101d07cd8e220eb67b7fb8d9b5a1))

## [1.7.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.6.0...v1.7.0) (2026-10-20)


### Features

* Remove ATM task types and the entire red/green test ([ff7dd05](https://github.com/thellmwhisperer/agentic-team-member/commit/ff7dd059e463bc23bf9c47ecd4593f1d10e0e2d9))

## [1.6.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.5.0...v1.6.0) (2026-10-20)


### Features

* **run:** workers start with SYSTEM.md as their system prompt ([c14f26f](https://github.com/thellmwhisperer/agentic-team-member/commit/c14f26f94e7e693121f500ed22d31e5c3141342e))

## [1.5.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.4.2...v1.5.0) (2026-10-20)


### Features

* A check that fails after the agent stops the run and asks: approve, fix or stop (part 1 of [#501](https://github.com/thellmwhisperer/agentic-team-member/issues/501)) ([7974cf5](https://github.com/thellmwhisperer/agentic-team-member/commit/7974cf5ea855fc945e5c789005762e23fc47d0c6))

## [1.4.2](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.4.1...v1.4.2) (2026-10-20)


### Bug Fixes

* remove remaining issue and test preservation policies ([d14c4c9](https://github.com/thellmwhisperer/agentic-team-member/commit/d14c4c9d7d46ec5b98f0ba7d79f29bf1971a6d2e))

## [1.4.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.4.0...v1.4.1) (2026-10-20)


### Bug Fixes

* Delivery keeps waiting while its bound no-mistakes run awaits a decision ([e6815df](https://github.com/thellmwhisperer/agentic-team-member/commit/e6815dfde18dabcb14b197aeabd9fed795889a2b))

## [1.4.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.3.4...v1.4.0) (2026-10-20)


### Features

* Remove the ATM follow-up mechanism ([7aaf300](https://github.com/thellmwhisperer/agentic-team-member/commit/7aaf3008bea7667d3171e2f0b95efe3385cea653))

## [1.3.4](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.3.3...v1.3.4) (2026-10-20)


### Bug Fixes

* **ci:** authenticate published release verification ([#557](https://github.com/thellmwhisperer/agentic-team-member/issues/557)) ([01575d2](https://github.com/thellmwhisperer/agentic-team-member/commit/01575d2511d4b7432b9d5337ef82e95668e816f0))

## [1.3.3](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.3.2...v1.3.3) (2026-10-20)


### Bug Fixes

* Screen fix batch: the right column always shows the running step, the Agent box names model and effort, the issue title wraps and folds ([025d0c0](https://github.com/thellmwhisperer/agentic-team-member/commit/025d0c04b0ac1183f5fa9a7a0685a08854999c6f))

## [1.3.2](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.3.1...v1.3.2) (2026-10-20)


### Bug Fixes

* allow ATM agents to work beyond one hour ([3c4e252](https://github.com/thellmwhisperer/agentic-team-member/commit/3c4e25220a157334e2c5cfb8a426be9dc5b698f1))

## [1.3.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.3.0...v1.3.1) (2026-10-20)


### Bug Fixes

* Delivery fails a run when no-mistakes' 8-minute wait elapses while the gate is still running ([319997a](https://github.com/thellmwhisperer/agentic-team-member/commit/319997a31384f2ae80f1aedeb3cd23b7aea6a1bb))

## [1.3.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.2.3...v1.3.0) (2026-10-20)


### Features

* The output event names the command that printed the line (child A of [#480](https://github.com/thellmwhisperer/agentic-team-member/issues/480)) ([2891833](https://github.com/thellmwhisperer/agentic-team-member/commit/28918339f33c40e8fd290946060bc481c34c4671))

## [1.2.3](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.2.2...v1.2.3) (2026-10-20)


### Bug Fixes

* Proof: test_file reutiliza un verde de Go aunque cambien las fuentes del binario hijo ([74a4802](https://github.com/thellmwhisperer/agentic-team-member/commit/74a4802489de263d530e140bc2cfc3dc1ca0ba8f))

## [1.2.2](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.2.1...v1.2.2) (2026-10-20)


### Bug Fixes

* Test repository template races Git maintenance while being copied ([dea225c](https://github.com/thellmwhisperer/agentic-team-member/commit/dea225cf07ce33b2803e67e488c526f92e211a45))

## [1.2.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.2.0...v1.2.1) (2026-10-20)


### Bug Fixes

* Runs in one atm serve race on wordText's shared shell config ([2dfa462](https://github.com/thellmwhisperer/agentic-team-member/commit/2dfa462fb8bedd75896aa15a49d96b8a4ed6ea2d))

## [1.2.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.1.3...v1.2.0) (2026-10-20)


### Features

* atm run checks config, base green, worker files and delivery before the run ([2bc91c1](https://github.com/thellmwhisperer/agentic-team-member/commit/2bc91c181e401ddd26b0c3f135e6e04e828b482b)), closes [#506](https://github.com/thellmwhisperer/agentic-team-member/issues/506)


### Bug Fixes

* Ponytail keeps every cut that compiles and passes: quoting the issue is no reason to undo, dependent files are judged together ([4134f2d](https://github.com/thellmwhisperer/agentic-team-member/commit/4134f2d01839a48d516e0266ac2f41f20d2fc090))
* Process substitution in an agent's command crashes atm serve and every run in it ([74775d2](https://github.com/thellmwhisperer/agentic-team-member/commit/74775d20589fe17a4ec1c14d77f56953f964182c))
* Release PRs from release-please arm auto-merge at once, without labels ([bb493ad](https://github.com/thellmwhisperer/agentic-team-member/commit/bb493ad837a63631c62ea19374c4edec2a15ca60))

## [1.1.3](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.1.2...v1.1.3) (2026-10-20)


### Bug Fixes

* the fake agent takes its own session when FAKE_AGENT_SETSID is set ([715601d](https://github.com/thellmwhisperer/agentic-team-member/commit/715601d33fac41d45aa812a5be32f738d6e73893))
* the lost-server test waits for its released fake agent ([8360133](https://github.com/thellmwhisperer/agentic-team-member/commit/8360133aa8787307af41e16208d4acf48a2fd18d))

## [1.1.2](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.1.1...v1.1.2) (2026-10-19)


### Bug Fixes

* held fakes of codex, pi, cursor and opencode exit when their test binary is killed ([06a3d18](https://github.com/thellmwhisperer/agentic-team-member/commit/06a3d18f521127399609b3b03e35e1ea54a2ed39))

## [1.1.1](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.1.0...v1.1.1) (2026-10-19)


### Bug Fixes

* The implementing agent gets its own scratch directory, as the scope review does ([12a970b](https://github.com/thellmwhisperer/agentic-team-member/commit/12a970b3f58467f8979ab27d673404243d5b7eef))

## [1.1.0](https://github.com/thellmwhisperer/agentic-team-member/compare/v1.0.0...v1.1.0) (2026-10-19)


### Features

* Checks: an e2e row after test runs cover-diff, and resume after an e2e red gives the agent one turn before Checks ([d58450f](https://github.com/thellmwhisperer/agentic-team-member/commit/d58450fe6fb61439327b09cf1f46b40a0c49ae18))
* Checks: every changed line must be executed by an end-to-end run of the real atm binary, or test fails naming the lines ([3d63321](https://github.com/thellmwhisperer/agentic-team-member/commit/3d633216294c09645334577383fe2e9006a1cdfc))
* every push to main keeps the end-to-end coverage profile as the cover-main-&lt;sha&gt; artifact ([7668c46](https://github.com/thellmwhisperer/agentic-team-member/commit/7668c46a0f4c29f2bde19818afffe537c94b06e8))
* The Delivery row opens like Checks: one sub-row per part (commit, review, repair, command) with its state and time ([eb5e743](https://github.com/thellmwhisperer/agentic-team-member/commit/eb5e743a4b9fb496edac03132ae42b5415a938a4))

## 1.0.0 (2026-10-17)


### Features

* 303/A: Read gate findings and CI repair commits for the follow stream ([653ce71](https://github.com/thellmwhisperer/agentic-team-member/commit/653ce716eddff09e96ae6b58c34a8b45788c6746))
* 303/B: Follow one existing run as JSON until its PR or run ends ([7f135d8](https://github.com/thellmwhisperer/agentic-team-member/commit/7f135d8c4643c2c47334aba8a33e771d4455a487))
* 303/C: Expose atm run --follow with a lease owned by the launch process ([cd4979d](https://github.com/thellmwhisperer/agentic-team-member/commit/cd4979db79aa9df980daf2406a0770b997445cb4))
* 323/A: Bloquear entrega sin revisión de issue/diff del commit actual ([8cd3e89](https://github.com/thellmwhisperer/agentic-team-member/commit/8cd3e8910373de884db600f11a3ac50ce4b64c59))
* 323/B: Aplicar task-slicing al resultado de la revisión antes de entregar ([3451d5d](https://github.com/thellmwhisperer/agentic-team-member/commit/3451d5d5670cb812a5b4100c9e95b2e884a7aabf))
* 323/C: Corregir incumplimientos originales con un máximo de dos rondas y repetir todas las pruebas ([e2d255e](https://github.com/thellmwhisperer/agentic-team-member/commit/e2d255e23348c86c9ca02e33464c0fe8e6e7bb93))
* Agent box: thinking folds like tool calls, clickable rows marked by an underlined arrow, clearer t/h hints ([ef9d278](https://github.com/thellmwhisperer/agentic-team-member/commit/ef9d278ed034f5dd10564b2a0cf26df22b9866c1))
* An agent whose final JSON report is invalid gets it back once, with the exact error, in the same session ([3a50a5c](https://github.com/thellmwhisperer/agentic-team-member/commit/3a50a5ca97509eb98806d6022ee980ce2583f216))
* atm axi plan lists which plan tickets can launch now and, with --follow, keeps following the plan until every ticket is closed ([0c40728](https://github.com/thellmwhisperer/agentic-team-member/commit/0c40728dac7491e53d5775cc5e783278054b2e9a))
* atm runs and report.json name the version of the serve that executed each run ([dd44b70](https://github.com/thellmwhisperer/agentic-team-member/commit/dd44b7084cceec065d0732332252c8e12e58c192))
* ATM: cap additional follow-up work by cumulative gross diff and preserve mandatory gaps ([b0f53d3](https://github.com/thellmwhisperer/agentic-team-member/commit/b0f53d330c1cc1e43ab573c8dc73810b43551579))
* Block follow-up scope expansion before starting the next worker unit ([cd5a40a](https://github.com/thellmwhisperer/agentic-team-member/commit/cd5a40ae35bccfa0b4515d3801411b37f5c061be))
* Block merge when no-mistakes adds code; bounded review path to clear it ([751bf6a](https://github.com/thellmwhisperer/agentic-team-member/commit/751bf6acee1e093e1cb997d616bec470f28fc6a8))
* Go port: a run in herdr owns its tab: atm run --follow opens it and closes it on its last line ([b4d8e8b](https://github.com/thellmwhisperer/agentic-team-member/commit/b4d8e8b33cf6c5beee770c88bbbb995ddd276c88))
* Go port: atm run stays alive through delivery until merge, as one state machine with no-mistakes ([632a1df](https://github.com/thellmwhisperer/agentic-team-member/commit/632a1df1b4595ac0340b3ae021f43da84a8504c0))
* Go port: atm ships its own skill, atm skill prints it and atm skill install puts it in place ([12685f1](https://github.com/thellmwhisperer/agentic-team-member/commit/12685f1b52d3566e24ed0ef3bc85d54bf3f27686))
* Go port: ATM speaks ACP itself, without acpx, and runs Hermes through it ([2957e52](https://github.com/thellmwhisperer/agentic-team-member/commit/2957e525424bfb8f6a82e24653b6e325daa78cb7))
* Go port: Cursor as a native harness, cursor-agent with stream-json ([4d02f2b](https://github.com/thellmwhisperer/agentic-team-member/commit/4d02f2b1317f23fb2bd1c8c6108bacb35d6f1be9))
* Go port: independently scroll native pipeline and Agent history boxes ([dbf6eec](https://github.com/thellmwhisperer/agentic-team-member/commit/dbf6eecced2591832cae3f61f1ddad69d92b279c))
* Go port: report.json and atm runs say which harness, model and effort did the run ([e719884](https://github.com/thellmwhisperer/agentic-team-member/commit/e719884045212e0d814a2e134ccb168b1ff968e1))
* Make the agent time limit configurable in .atm.yaml, defaulting to 30 minutes ([0d71f29](https://github.com/thellmwhisperer/agentic-team-member/commit/0d71f298553b65dff99b6ac40c9f73163aecf762))
* The Agent box lists every tool call the agent makes, folded by default, `t` to unfold them all and a click to unfold one ([0db7c0d](https://github.com/thellmwhisperer/agentic-team-member/commit/0db7c0db234f256cce09843902abcbdd8bb1e291))
* Windows CI: internal/run tests exceed the 30-minute limit on main ([a2d5846](https://github.com/thellmwhisperer/agentic-team-member/commit/a2d5846b1ec739d781af1c9e9c6ef6b64a1d1b21))


### Bug Fixes

* A clone gets the pinned slopslint binary, so an agent without network can run lint ([6e0a17c](https://github.com/thellmwhisperer/agentic-team-member/commit/6e0a17c4f473618c81c4bb54a3813f01aab06207))
* A contract repair agent that merges main fails as moved HEAD, not as a protected test it never edited ([aea9b05](https://github.com/thellmwhisperer/agentic-team-member/commit/aea9b05f6a1fc6e4af35a7c8208d9d6230fd3f97))
* a delivery that failed before any gate step ends the follow on an unreadable status ([aef077e](https://github.com/thellmwhisperer/agentic-team-member/commit/aef077e907d777afc757804386538fc1bda482ec))
* A pi agent whose model call errors fails the run with the provider's message, not as a missing skill proof ([73f0efe](https://github.com/thellmwhisperer/agentic-team-member/commit/73f0efeabd59e0eaf4327612d9ffdf291d0269b6))
* A run never executes on an atm serve built from an older binary ([024021a](https://github.com/thellmwhisperer/agentic-team-member/commit/024021ad8fdd599566a0b09400ffaebc87e5f4c3))
* A run whose gate skipped its CI step sees its PR merge and ends ([b9f2dc8](https://github.com/thellmwhisperer/agentic-team-member/commit/b9f2dc8da9ed63d61a39d8191f2e6483e0ad6f47))
* Align feature and greenfield briefs with the executed-red rule from [#306](https://github.com/thellmwhisperer/agentic-team-member/issues/306) ([ab5eb9f](https://github.com/thellmwhisperer/agentic-team-member/commit/ab5eb9fd01c2ec256dc8a5885ef968d065f2c280))
* An agent running a checks command is not stopped as silent before check_timeout ([0499760](https://github.com/thellmwhisperer/agentic-team-member/commit/04997602f0a9dce003d62d5785e12f084be45a25))
* atm attach on a finished run exits 2 when the server's close resets the socket on Linux ([a94ad26](https://github.com/thellmwhisperer/agentic-team-member/commit/a94ad267e421b38677999f51a7a1f1549f53e5a3))
* atm axi plan treats a closed issue as going when its last run never recorded an end ([148e611](https://github.com/thellmwhisperer/agentic-team-member/commit/148e61185c3fbe56a08338320988781f6c2e84b0))
* ATM keeps ponytail's valid cuts and undoes only the files whose cut fails ([a397793](https://github.com/thellmwhisperer/agentic-team-member/commit/a3977937348cecb2621ffaebd7e1dc5c91f36a25))
* atm run --follow creates the herdr workspace when it is missing, instead of starting the run with no tab ([e7202bf](https://github.com/thellmwhisperer/agentic-team-member/commit/e7202bf1d3b27ad63f7bd5a2fdc824a7cf4f92bc))
* atm run --follow reports a terminal gate failure as run_failed at delivery, with the gate's real reason ([0e09de8](https://github.com/thellmwhisperer/agentic-team-member/commit/0e09de880727bea222f52fd5357dc645fb50aec9))
* atm run --follow reports every no-mistakes commit as gate_fixing_ci, with its step ([dab25bf](https://github.com/thellmwhisperer/agentic-team-member/commit/dab25bf81e900d524e40533119eae664ef755711))
* Bind Unix clone eligibility and removal to the same trusted directory identity ([2122f4b](https://github.com/thellmwhisperer/agentic-team-member/commit/2122f4bacc63d52ffdebf283c6b685d0ebdc5cc4))
* Brief: say the red runs with the source reverted, so a Go test may only name identifiers on the base ([9e6ae1c](https://github.com/thellmwhisperer/agentic-team-member/commit/9e6ae1c17c64a567e09c796e75b9a760e112b83f))
* check_timeout in .atm.yaml sets how long each checks command may run ([1ec753d](https://github.com/thellmwhisperer/agentic-team-member/commit/1ec753d2d0a3b5ecb341d6b0fe5ac034d4159316))
* Checks does not put back the files of an ignored nested repository the agent changed ([bac8c09](https://github.com/thellmwhisperer/agentic-team-member/commit/bac8c090374ed990eb751c934db2bfd58b843629))
* Checks keeps the agent's version of ignored files the clone already had, so a package manager skips the reinstall ([d66c375](https://github.com/thellmwhisperer/agentic-team-member/commit/d66c375f06f5daed513f01e8e309a9f4794daa68))
* Checks removes new ignored directories and read-only caches before proof ([9e687b0](https://github.com/thellmwhisperer/agentic-team-member/commit/9e687b08de0a2406e0b43175e9fa9a2eaaeae0a8))
* Codex harness: a skill read is not counted when the same command exits nonzero ([4ecd777](https://github.com/thellmwhisperer/agentic-team-member/commit/4ecd777f62648e364b93573dbb8eaff40615c1ef))
* Ctrl-C during delivery fails it again instead of passing a gate that never finished ([7d7cad7](https://github.com/thellmwhisperer/agentic-team-member/commit/7d7cad74a484e205606aca90956c48f3b5aeb2bb))
* Doctor: propagate a Cursor error result after an OK greeting ([fa0f906](https://github.com/thellmwhisperer/agentic-team-member/commit/fa0f9067524db5d81539b158c811dd500b6fef60))
* drop repair evidence with zero rounds ([8e74c36](https://github.com/thellmwhisperer/agentic-team-member/commit/8e74c3613b8b3e192c1a234b4a0b297d244121dc))
* drop the sleeping end-to-end test no-mistakes added; the worker's PR-order test covers both cases ([ced4877](https://github.com/thellmwhisperer/agentic-team-member/commit/ced487744ec73e3763437e8cf6aa6069431afda0))
* Fake agents of the test suites exit when their test is killed, instead of polling forever as orphans ([f785b78](https://github.com/thellmwhisperer/agentic-team-member/commit/f785b78d2253bc41afcfae79911210ef757f805f))
* Gate nodes: herdr names the node that failed, and report.json does not invent their start times ([1ac01b6](https://github.com/thellmwhisperer/agentic-team-member/commit/1ac01b6bb4e7014c8e97bef184514758524099c6))
* Go port: a red is classified at the red/green boundary for every runner and task type ([e1d2fe8](https://github.com/thellmwhisperer/agentic-team-member/commit/e1d2fe88bdd65d4023c8db0c1f1d93f46adb55aa))
* Go port: a unit that fails Checks keeps the follow-ups its agent reported ([7e11213](https://github.com/thellmwhisperer/agentic-team-member/commit/7e112133b8e097fbcfd1b40af650700b760721e4))
* Go port: atm watch stops polling a run whose delivery failed before any gate, and its tests use real no-mistakes output ([229dab8](https://github.com/thellmwhisperer/agentic-team-member/commit/229dab81a795b9e71ea933e8151e6630859a0f7c))
* Go port: render Markdown in native ATM agent messages within panel width ([35e5041](https://github.com/thellmwhisperer/agentic-team-member/commit/35e50413519a3201f19d423f780ec89fb14af3bc))
* keep retrying gate status when the delivery command ran before failing ([3ce6287](https://github.com/thellmwhisperer/agentic-team-member/commit/3ce6287246cc57db855cc39c7f3c524cc065351c))
* Ponytail tombstones name no producer: what_went_wrong does not say ATM ([7687e5c](https://github.com/thellmwhisperer/agentic-team-member/commit/7687e5c618ea6111c415c1d43ebf6ce86d5fe61d))
* Read-only reviewers get a scratch directory outside the clone for the files their checks write ([7e2acba](https://github.com/thellmwhisperer/agentic-team-member/commit/7e2acba7fd9fec19889c08e5be38c305a05b07a4))
* Remove eligible read-only clone contents without losing lease safeguards ([d7dd155](https://github.com/thellmwhisperer/agentic-team-member/commit/d7dd155d6aad2db17e1f1a80dffa90ddf711df15))
* report.json names the files a partly kept ponytail cut put back, and why ([38452b1](https://github.com/thellmwhisperer/agentic-team-member/commit/38452b16e913e52b5c09955aeafb67408821781f))
* report.json records whether ponytail's cut was kept and why it was discarded ([e20e122](https://github.com/thellmwhisperer/agentic-team-member/commit/e20e1221d6a5b07043360e8bfbf563cc734ef7d8))
* Revert the no-mistakes merge gate to the decided label-only circuit ([183202a](https://github.com/thellmwhisperer/agentic-team-member/commit/183202a8cd50e05fe45d34698709c8e48f39ff63))
* review-required stays on a PR that already has review-completed ([a59af45](https://github.com/thellmwhisperer/agentic-team-member/commit/a59af457bf15971f4bcf3fce5f962a02ba3d1b46))
* **run:** distinguish quoted heredoc fixture data from network reach ([2bd222b](https://github.com/thellmwhisperer/agentic-team-member/commit/2bd222bdf4e0dc1b0551d439bf83e5bcbc22ae68))
* **run:** judge the reach of a write by its path, not by the text it writes ([c6c8e4b](https://github.com/thellmwhisperer/agentic-team-member/commit/c6c8e4bd225667b1c8a393ec3c73bc924d76eb34))
* **run:** move the final report's parse out of agent.run ([fa63723](https://github.com/thellmwhisperer/agentic-team-member/commit/fa637236e4c58db8fff4e77abe39a010cdd8911a))
* **run:** rename reported to declared to avoid clashing with the watch test helper ([55951ba](https://github.com/thellmwhisperer/agentic-team-member/commit/55951ba47d756c18bddf0d79717c03bcca8b906f))
* **run:** stop flagging clone-local relative paths as reach ([05ac5f3](https://github.com/thellmwhisperer/agentic-team-member/commit/05ac5f3f818aea10892874721fae5ed72353e0af))
* **run:** tell unwatched runs only under the server lock ([833f484](https://github.com/thellmwhisperer/agentic-team-member/commit/833f484a8dabf3f77960f47c87e731c13e0f8dad))
* TestWatchingHoldsWhileItsWatcherRewritesItsLease still fails on Windows CI after PR 369 ([d561bf6](https://github.com/thellmwhisperer/agentic-team-member/commit/d561bf693a1f9fba30d4c995cf4a1f14c0ccbfe9))
* The ponytail brief forbids shell writes, URLs in commands and background commands, like the worker brief ([e8bb000](https://github.com/thellmwhisperer/agentic-team-member/commit/e8bb000a4bf298bea5cbfe451474c1b098147c13))
* The worker brief forbids file writes through shell, URLs in commands and background commands ([d448676](https://github.com/thellmwhisperer/agentic-team-member/commit/d448676bbd8ceed2926035a4b689831cec0a0b32))
* **tui:** retain completed native pipeline and restore saved node results ([455778f](https://github.com/thellmwhisperer/agentic-team-member/commit/455778f67616e43f6319213a2a09df995d09c748))
* Workers on the claude harness cannot end their turn while a background command runs ([c867455](https://github.com/thellmwhisperer/agentic-team-member/commit/c867455c489766a2c5fa5c74a9b9f2f7b082e4dd))
