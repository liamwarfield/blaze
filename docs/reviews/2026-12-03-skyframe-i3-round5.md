# Review, round 5: the stall gate after the drainer deadlock, and the removal of the remote fail-safe

Reviewer role: read-only reviewer (Fable 5.2), 2026-12-03. Commit under review: **2a0c6b0**
(checkpoint 54; code commit 352f1fb), read with `git show` / `git archive` (the working tree was
not read). Binary: `~/.cache/blaze/work/root-runs/blaze-2a0c6b0`, server mode
(`BLAZE_SERVER_MODE=daemon`) unless said. Oracle: `bazel-9.3.2-linux-x86_64`. Round 4:
`2026-12-03-skyframe-i3-round4.md`. `J:` = `~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/`.
`ev:` = `crates/blaze_skyframe/src/evaluator.rs` at the commit. No Cargo.

## Verdicts

- **Part 1 (stall gate): STOP at 2a0c6b0.** Blocking: **R5-1**. The deadlock itself is gone as
  far as I can tell: no wait found that could close an unseen cycle, and 82 builds on two cores
  without a hang. But the fix changed scheduling in the default mode: a build with about 30 or
  more top-level targets runs the actions below a shared dependency one at a time.
- **Part 2 (remote fail-safe removed): PASS at 2a0c6b0.** Eleven command sequences of my own,
  134 compared commands, equal to the oracle line for line; no S1 to S3 found.

Counts: S1 2 (R5-1; R5-2, which belongs to neither part), S2 3 (R5-3, R5-4, P2-3 still open),
S3 1, S4 3.

## Part 1

### (a) Every wait of the evaluator

| # | Wait | Where | Holds while waiting | In the wait graph | Released by | Verdict |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | A root worker's first permit | `ev:1742` | nothing (counted running) | no claims | any park or thread end | ok |
| 2 | The evaluating thread, for the workers | `ev:1796` (20 ms `wait_for`) | the workers' count lock, given up by the wait; no claim, not counted | n/a | the last worker's drop (`ev:1728`), a request (`ev:1880`), the poll | ok |
| 3 | The evaluating thread's joins | `ev:1809` | nothing; reached only with the count at 0 | n/a | the threads have ended their work | ok |
| 4 | The gate | `ev:2045` | the claims of its whole stack (root, ..., the stallable key), its job entry; no permit, no lock | **no**: the gate is not a key | go-ahead, the quiescence release (`ev:1898`), abort, interrupt, watchdog | not a finding, see below |
| 5 | Permit after the gate | `ev:2068` | the same claims | no | a permit: every other thread gives its permit back when it parks | ok |
| 6 | A node's outcome | `ev:4046`, `in_memory_graph.rs:267` | the claims of its stack; no permit | yes (`ev:4012-4017`), cycle checked first | `publish_outcome` (`ev:2320`, `ev:2286`); every claim publishes, a function's panic is caught (`ev:2342`) | ok |
| 7 | Permit after a node | `ev:4051` | the claims; its wait-graph entry stays until `ev:4053`; parked with its condition met (`seen`) | yes | a permit | ok |
| 8 | Join of the deep-key thread | `ev:2274` | the claims of its stack; its permit, lent to the child | yes (`ev:2249-2254`), on the key the child computes | the child's end | ok |
| 9 | Batch helper's permit | `ev:4195` | nothing | no claims | a permit | ok |
| 10 | Join of the batch helpers | `ev:4217` | the claims of its stack; no permit (`ev:4214`) | yes (`ev:4153-4158`), on the rest of the batch, recorded and cycle checked before a helper starts | the helpers' end | ok |
| 11 | Permit after the batch | `ev:4221` | the claims | entry stays until `ev:4225` | a permit | ok |
| 12 | Join of the error-bubbling thread | `ev:4246` | nothing; after the workers ended | n/a | the thread's end | ok |
| 13 | Rewinding | `ev:3259` | uses wait 6; an unstarted claim is taken by the first asker (`ev:3204`), never waited for | yes | as 6 | ok |
| 14 | The wait graph's lock | `ev:1277`, `2249`, `2301`, `4012`, `4153` | held over `find_cycle`, which takes node locks one at a time; no thread blocks under it | n/a | n/a | ok |
| 15 | The activity lock | `ev:1834`, `1852`, `1888` | held over the release check (root queue, gate state, node locks, each briefly) | n/a | n/a | ok |

Row 4 is the only wait that holds claims outside the wait graph. I do not rank it: the gate
waiter waits for no thread, so it cannot be the edge that closes a cycle; a thread that needs
one of its claims is a node waiter (row 6), and when nothing runs the release lets the gate
waiter go undone, as Java's queued runnable never runs
(`J:lib/concurrent/MultiExecutorQueueVisitor.java:101-112`). What it rests on: the release
needs `running == 0`, so a thread that is counted running but blocked outside the evaluator
would leave only the watchdog (R5-4). I found no such thread in the evaluator; functions were
not read for it.

Lock order at the commit: wait graph, then a node; workers' count, then root queue, then
activity (`ev:1870-1878`); activity, then root queue, gate state, a node (`ev:1903-1915`);
`describe` only tries the workers' count (`ev:1967`). No inversion found.

### (b) The worker on request

- Who asks: every park with a gate (`ev:1851`), from root workers and from the helpers and
  deep-key threads scoped inside them. The error-bubbling thread can park, but the queue is
  empty by then.
- Lost: no. The request counts the worker and raises the request counter under the workers'
  count lock (`ev:1871-1879`); the evaluating thread reads the counter under the same lock
  before each wait (`ev:1774`) and cannot leave the loop while the count is above 0.
- Doubled: yes, harmless for correctness. Parks that see the same last root each get a worker;
  the extra ones find the queue empty and end. Their thread reservations stay until the
  evaluation ends (`ev:1814`), which matters for R5-1 and R5-3.
- The final join waits only for threads that have left `drain_root_queue`. Nothing a worker
  waits for is given by the evaluating thread except its own start.

### (c) Counted from the request

No way found for the count to stay above 0. A request needs a live root worker (or a thread
scoped inside one), so the workers' count is above 0 and the evaluating thread is still in its
loop; a spawn that fails takes the count back and crashes the evaluation (`ev:1783-1789`), and
gate waiters leave on the abort. The queue only shrinks, so "running 0, roots left" cannot
persist.

### (d) Tests, by reading

- `a_handed_on_root_that_needs_the_released_stalled_key_ends`: builds what it claims. With one
  permit, `Requester(0)` stalls with two roots queued, the second worker waits for `Stalled(0)`,
  a third takes the done root; the old code hangs here.
- `a_handed_on_root_gets_the_stalled_key_after_its_go_ahead`: builds what it claims, including
  a root (`Root(2)`) that needs a key on the stalled thread's stack.
- `the_watchdog_crashes_the_evaluation_and_ends_the_stalled_key`: builds what it claims; that
  `Root(0)`'s thread is not left waiting is shown only by `evaluate` returning.
- I found two new gate tests and the watchdog test, not three and one. The three new tests of
  `rewinding_evaluator_test.rs` belong to the rewinding review.
- `within` sets the process-wide `WATCHDOG_FOR_TESTING` for every test of the binary (S4).

### (e) Open from round 4

- P2-1: open, and wider. See R5-3.
- P2-2: fixed as described (`seen` set under the node's lock, `in_memory_graph.rs:271-275`;
  read under the same lock, `ev:1913-1916`). No test covers it (S3).
- P2-3: open. The check is still at `crates/blaze_runtime/src/commands/bep.rs:492`. p5 was not
  rerun; in `ov` and `hc50` both sides exit 37 at the same steps.

### Probes (Part 1)

Driver and results: `~/.cache/blaze/work/review-i3-5/probe.py` (`help`), `res/<seq>.<side>.txt`
and `.log`. One workspace and one output root per side, a new server per sequence,
`--max_idle_secs=60`, 6 GiB limit, `root-suite-5f68157` inactive at every start (23:16 to
23:39). Output roots, workspaces and worker directories are deleted.

| Seq | What | Result |
| --- | --- | --- |
| p1, p4 | round 3's S1-F sequences, also under `taskset -c 0,1 --jobs=2` | equal to the oracle's record |
| ov | round 4's overlap probe at 0, 50, 100, also on two cores | equal, apart from the crash text of the step where both sides exit 37 |
| ha0, ha50 | 59 top-level targets (a chain of 30 genrules, 20 independent ones, 6 tests on chain members, 3 slow rules on chain members), `--aspects` with an output group, after `clean`; overlap 0 and 50; `taskset -c 0,1`, `--jobs=2`; 10 runs each, 240 s limit | no hang, 20 of 20 exit 0, 112 outputs each; lines equal to the oracle's (2 oracle runs each) |
| hb0, hb50 | the same targets with `test`; 10 runs each | no hang, 20 of 20; equal to the oracle |
| hc0, hc50 | kept graph: 10 edits of the chain's source, two builds after each, every second pair with one `--invocation_id`; 21 builds each | no hang. Equal to the oracle (2 rounds) except the first build's process line, which depends on what my earlier sequences left in the shared output base. At 50 the second build with one id exits 37 on both sides |
| big400 | 400 independent genrules at 0, 50, 100 | 400 outputs each; peak threads 416, 231, 36 |
| big1500 | 1,500 independent genrules at 100 and 0 | 1,500 outputs each, equal to the oracle; peak threads 58 and 1,512, peak address space 15 GiB and 397 GiB |
| par, par30, parthr | R5-1 | see R5-1 |
| cf | R5-2 | see R5-2 |

## Part 2

### Against Java, by reading

| Decision | Java | Blaze | Verdict |
| --- | --- | --- | --- |
| Download mode or command changed | `RemoteOutputChecker.maybeInvalidateSkyframeValues` deletes completion nodes (`J:lib/remote/RemoteOutputChecker.java:382-399`), called in `beforeCommand` (`J:lib/remote/RemoteModule.java:574`) | `blaze_remote/src/remote_output_checker.rs:591-611`; the delete reaches the kept graph (`blaze_runtime/src/commands/build_remote.rs:312-317`, `blaze_sky_top/src/incremental.rs:597-606`) | as Java |
| The previous command's checker | `lastRemoteOutputChecker`, set in every `afterCommand` (`J:lib/remote/RemoteModule.java:1120`) | a process-wide cell, cleared by a command without one (`blaze_remote/src/remote_module.rs:137-159`, `build_remote.rs:475`) | as Java; probed by `info` between two builds |
| Outputs dirty at the start of execution | `ExecutionTool` (`J:lib/buildtool/ExecutionTool.java:316-324`, `:493-513`), `detectModifiedOutputFiles` with the output service's checker (`J:lib/skyframe/SequencedSkyframeExecutor.java:481-511`) | `incremental.rs:1191-1245`, checker from the execution state (`blaze_sky_top/src/skyframe_executor.rs:1059-1072`), the trusted-remote test at `blaze_sky_exec/src/output_checker.rs:214-225` | as Java |
| Remote metadata past its TTL | `shouldTrustMetadata` checks it only with a clock (`J:lib/remote/RemoteOutputChecker.java:366-374`); `setCheckMetadataTtl` has no caller at the pin | `remote_output_checker.rs:648-683`; `set_check_metadata_ttl` has no caller either | as Java: neither side checks the TTL here. The response's "(TTL)" overstates |
| Lost blobs | rewinding by default (`--rewind_lost_inputs`, `J:lib/buildtool/BuildRequestOptions.java:373`); without it `LeaseService.handleMissingInputs` deletes remote action values and cache entries (`J:lib/remote/LeaseService.java:79-103`) and the dispatcher retries (`J:lib/runtime/BlazeCommandDispatcher.java:851`) | `blaze_remote/src/lease_service.rs`, called with the build's evaluator (`build_remote.rs:1191-1201`) | as Java by the sequences; the lease service's body was not read |
| `run` after `build` | `TopLevelArtifactContext` in the keys (`J:lib/analysis/TopLevelArtifactContext.java:27`, `J:lib/skyframe/BuildDriverKey.java:123-135`) | `blaze_sky_exec/src/keys.rs:197-211` in all four keys, filled as `J:lib/buildtool/BuildRequest.java:410-418` (`blaze_runtime/src/commands/build.rs:2428-2436`) | as Java |
| The switch | none | `incremental.rs:147-152`, `:848-870`: off unless `BLAZE_INCREMENTAL_REMOTE_FAILSAFE=on` | as ruled |

### Sequences

One server per side and sequence, each starting with `clean` so that the first build fills the
cache; Bazel's remote worker per side through `scripts/remote/worker` (stopped at the end); a
lost cache is a restarted, empty worker or a deleted disk cache directory. Compared per
command: exit code, the `Analyzed` and process lines, every ERROR and WARNING, the retry line,
`run`'s output, and after each build which of eight output files exist with their contents.

| Seq | Steps | Result |
| --- | --- | --- |
| modes-grpc, modes-disk | build; `clean`; minimal; toplevel; all; minimal; `clean`; minimal; all; edit; minimal; toplevel of another target; toplevel of a third; `clean`; minimal of two; toplevel of each | equal (83 lines each) |
| lost-grpc, lost-disk | build; `clean`; minimal of `//app:app` and a tree; cache emptied; minimal, then toplevel of a dependent target never built; a genrule reading the lost tree; cache emptied; toplevel of two, twice | equal. The lost inputs are produced again and appear on disk |
| lost-grpc-norewind, lost-disk-norewind | the same with `--norewind_lost_inputs` | equal: `Lost inputs no longer available remotely: app/app.out`, `Found transient remote cache error, retrying the build...`, then success |
| moved | disk cache: build; `clean`; minimal; directory moved and the flag following it; dependent target; toplevel; `clean`; minimal; directory moved away with the flag left on the old path; a target reading the lost tree; toplevel; a third, empty directory | equal |
| run-grpc, run-disk | build; `clean`; minimal build of an executable with runfiles; `run`; build; `clean`; the same with `--noexperimental_check_output_files`; `clean`; `run` first, then minimal and toplevel builds; edit; build; `run` | equal, `run`'s output included |
| ttl | `--experimental_remote_cache_ttl=3s`: minimal; 5 s; dependent target; toplevel; `clean`; minimal; 5 s; cache emptied; dependent target; toplevel | equal |
| switch | gRPC minimal; then a disk cache only; both caches; `clean`; gRPC minimal; no cache at all; gRPC toplevel; `info`; minimal of two; toplevel of two | equal, including an output the oracle leaves absent after the build without a cache |

The first run of these sequences did not start with `clean`; six of them then had local
outputs where I wanted remote ones, and I discarded that run. The numbers above are from the
second run.

Memory (the 4.6 MB a round of the gRPC fuzz): I do not see the holder. Read without result: the
chain of previous checkers (Java keeps the same chain) and the two persistent Merkle sub-tree
caches, whose weak keys are purged only at a doubling size.

## Findings

### S1

- **R5-1 (Part 1, blocking). With about 30 or more top-level targets, the actions below a
  shared dependency run one at a time.** Workspace: 24 genrules `s0..s23` of `sleep 1`, a
  genrule `L` reading all of them, genrules `r0..r119` each reading `L`. Command, after
  `clean`, in a server: `build --jobs=8 //par:r0 ... //par:r119`.

  | Binary | Top-level targets | Wall time | Peak threads |
  | --- | --- | --- | --- |
  | oracle | 120 | 3.6 s | |
  | `blaze-5611029` (round 4) | 120 | 3.6 s | 40 |
  | `blaze-2a0c6b0` | 1, 2, 4, 10 | 3.4 s each (oracle 3.2 s) | 35 to 58 |
  | `blaze-2a0c6b0` | 30, 60, 120 | 24.5 to 24.8 s (4 of 4 runs, one at overlap 0) | 53 to 146 |

  Cause by reading, not instrumented: every park now requests a root worker while roots are
  queued (`ev:1851`, `ev:1869-1881`), at any overlap percentage, so every root is under
  evaluation at once; the workers are reserved past the cap (`ev:1778`) and released only when
  the evaluation ends (`ev:1814`); `eval_keys` then gets no helper under the cap of 64
  (`ev:4122-4133`, `crates/blaze_sky_top/src/skyframe_build_view.rs:1210`) and evaluates its
  batch inline. Java runs such a batch on `--jobs` threads. Output is correct; `--jobs` is not
  honoured.
- **R5-2 (neither part; found in the diff of `skyframe_build_view.rs`). A debug print reaches
  the user.** `crates/blaze_sky_top/src/skyframe_build_view.rs:383` prints
  `EXEC6DEBUG key ... error_free ... conflicts [...]` per top-level key when the analysis
  without merged execution finds an action conflict. With one process per command (no
  `BLAZE_SERVER_MODE`): two targets declaring the same output, `build --nobuild //p:a //p/sub:b`
  and `build --noexperimental_merged_skyframe_analysis_execution [--keep_going] //p:a //p/sub:b`
  print two such lines each on stderr (6 lines over the three commands). Java has no such
  line; the oracle was not run on this sequence. In server mode the lines go to the server's output, not the client. Not counted in
  either verdict; it is one line to delete.

### S2

- **R5-3. Threads above the cap, now at every percentage (P2-1, wider).** Round 4 had one
  thread per stalled key below 100. Now any park starts a worker: 146 threads and 47 GiB of
  address space for 120 targets at the default 100 (`par`); 1,512 threads and 397 GiB for 1,500
  targets at 0 (`big1500`). Both passed here; `skyframe_build_view.rs:1203-1210` says why the
  cap exists (forks failing).
- **R5-4. The watchdog crashes a valid build, by reading only.** `ev:2052-2066`: a gate waiter
  that sees no node finish for ten minutes crashes the evaluation. Below 100, one target
  concludes and stalls while another target's analysis waits on a single node for more than ten
  minutes (a slow repository rule): the build ends with "stall gate: no progress". Java has no
  such limit. Not probed (twelve minutes a run). Masked at 100, where a key stalls only when no
  driver runs.
- **P2-3**, open from round 4, unchanged.

### S3

- No test for P2-2's `seen` flag.

### S4

- `WATCHDOG_FOR_TESTING` is process-wide (`stall_gate_test.rs`, `within`).
- The fixer's response and the task speak of three new gate tests; the commit has two.
- The `remote` fields of `KeptGraph` and `ExecutorHandle` and the switch remain, as declared.

## Not read, not run

- Part 1: `SkyFunction`s for waits of their own outside the evaluator; the evaluator outside
  the lines cited and round 4's ranges (`evaluate_node`, the dirty check, error bubbling's
  body); R5-1's cause was not instrumented; R5-4 was not run; p5 (P2-3), an interrupt while a
  key is stalled, and one process per command for the gate were not run. No Cargo, so the
  fixer's 200 runs were not reproduced.
- Part 2: the bodies of `lease_service.rs`, `remote_lease_extension.rs` and the action cache's
  check of remote entries; `BazelOutputService`; the remote repository contents cache. Not
  probed: remote execution (`--remote_executor`), `--experimental_remote_cache_lease_extension`,
  `--remote_download_regex`, `test` and `coverage` between builds, an HTTP cache, a top-level
  aspect, `BLAZE_INCREMENTAL_REMOTE_FAILSAFE=on`, the fuzz, the six suite functions.
