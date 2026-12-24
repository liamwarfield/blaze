# Re-check: blaze_sky_top step si1 with its harness fix (staged)

Reviewer (Fable, read-only), 2026-12-24, written 05:05 MST. Same reviewer role as
`docs/reviews/2026-12-24-sky-top-si1-interrupted-sync.md`. Tree HEAD while reading: 647b043d
(working tree; the step is not in the tree).

## Verdict

**PASS**, bound to:

| File | sha256 |
|---|---|
| staged/si1fix/fix.diff | a727658760255ca2ba78da94ce8006a41f5357448013008a1f4a13005f1a840a |
| staged/si1fix/out/build_view_test_case.rs | 3e4556d7af7ddbe19885c39a7e87e77c3b93a6f84be7c0c098d91a377c49984f |
| staged/si1/si1.diff | ebb51d3798a2ff687759c9100bb9b0da337f2a69763a83d39b06b782de635e42 |
| staged/si1/out/build_view_test_case.rs (the fix's base) | 8736c08f249f139d82895610643da271250b864f31d2b41af1633a3e86fc7814 |
| staged/si1/out/incremental.rs | 82d4c47f2dc3963df6190b05b14d543206d863a73296270ae40c0e039f3bc524 |
| staged/si1/out/skyframe_executor.rs | d48ebea23d631e31933c7bcbce2d014842075baa1f53a486ace3bca3d3d9201d |
| staged/si1/out/sync_interrupted_test.rs | b93f823c584ff1b7d59c54af9f31a921d044545f466c96b7c9b808e69499b929 |
| staged/si1/out/mod.rs | 95588b10b0baf19ab2094dde83ed8db79177ac52b3347b4408967d57488d7456 |
| staged/si1/out/query.rs (read at :400-432 only) | bdb6d9745ebd13db40a996a9484b49e3a855e96ce089fe39aefd18922ed97953 |

No blocking finding. Six non-blocking items (R-1 to R-6). The fix has not been compiled or run,
by the owner or by me; the verdict is on the reading and on the trial log.

Also hashed and read:

| File | sha256 |
|---|---|
| reports/si1-cause-and-fix-0459.md | f1688d51ce8aaeb14d4ca1c167841dbaf58e6defa56f8f7b93d5bde8dfb75e4c |
| staged/si1fix/fix.py | ead058e464c4d07146e9f71d8ad9652696d56ff35eded81ae3f73c3c5ae1c711 |
| staged/si1fix/check.sh | c7603a6d3aaebc09445d4e4165c4fa6189f493cdba52cefc071c4bffcbaf5e43 |
| trial log 20261224-045750-2530984.log | 3e28257c18aa5f263c636d9621801fc2b616a2b54060d6301ef26241db82dc95 |
| first failing run 20261224-044759-1947361.log (hashed, not read) | 2ca0a756200071d783a5887a930101eea03a4c9d5df7b3f7d63fa2ca4683c5ba |

Checked first:
- `diff -u si1/out/build_view_test_case.rs si1fix/out/build_view_test_case.rs`, without its two
  header lines, has the same sha256 as fix.diff without its two header lines (219afa79). The
  fix's output is si1's output plus fix.diff and nothing else.
- The five tree files are at the base sums the first review names (867e132c, e9bc0c80, eced4e4e,
  2855fe7e) and query.rs at 76161887.
- fix.diff adds no `// Java:` line. The helper cites in prose.

Java cites are under `com/google/devtools/build/lib/`. Rust line numbers are in the staged
outputs unless a tree path is named.

## 1. The cause

The owner's account holds on every point.

- **The harness returns before the token moves.** `end_command` (si1 out
  build_view_test_case.rs:1774-1811) leaves at `let Some(state) = self.state.take() else { return }`
  (:1785-1787). `self.command_token += 1` is its last statement (:1810). After a failed creation
  `self.state` is `None`: `try_sync_skyframe_executor` calls `end_command` first (:2025, which takes
  the state) and returns at the `?` (:2031) before it sets a new one.
- **One sync per command token.** `build_evaluator` computes
  `first_in_command = inner.synced_command != Some(command.command_token)` (incremental.rs:1146),
  records the token at once (:1155), and `sync` runs its body only `if first_in_command` (:1484).
- **The log agrees.** Trial log lines 46-50 (test 3): the refused sync is
  `command_token=3 synced_command=Some(2) first_in_command=true`, the harness prints
  `command_token=3` again after `end_command`, and the next creation is
  `command_token=3 synced_command=Some(3) first_in_command=false` with no `get_diffs` line.
  Lines 52-55 are the failed assertion with two entries where three are expected. Lines 34-38
  show the same for test 1's last sync. Lines 18-26 show test 2 with a new token each time.
- **The server gives each command a token and ends each command.** The token is taken in the
  environment's constructor (tree blaze_runtime command_environment.rs:435,
  `NEXT_INCREMENTAL_COMMAND_TOKEN`). `after_command` runs on the normal path (dispatcher.rs:1049)
  and on every early return (`after_command_on_early_exit`, :1133-1141), and calls
  `notify_command_complete` (:1191-1194; Java `BlazeRuntime.afterCommand`, runtime/BlazeRuntime.java:760).
  `check_kept_graph_unshared` follows for every command (:337-340). See R-1 for
  `release_command_functions`.
- **Java's sync runs `handleDiffs` each time.** skyframe/SequencedSkyframeExecutor.java:306, with
  no condition. The Java fixture calls `sync` directly, once per `syncSkyframeExecutor()`.

The first review's derivation of test 3's list assumed each harness sync is a new command. That
was true only for a sync after a creation that succeeded. I did not read `end_command` then.

## 2. Does the fix hide a product fault? No

The question: a sync that failed still leaves `synced_command = Some(token)`. Is that a deviation?

**It is Java's own behaviour, one level up.** `CommandEnvironment.syncPackageLoading`
(runtime/CommandEnvironment.java:851-875) sets `hasSyncedPackageLoading = true` at :861, before
the call to `sync` at :862-864. A second call in the same command throws `IllegalStateException`
(:857-860), whether the first one returned or threw. Java marks the command as synced before the
sync runs and never unmarks it.

**No production path syncs twice in a command.** What I read to rule it out:
- `grep '\.sync('` over `src/main/java`: the only call of `SkyframeExecutor.sync` is
  CommandEnvironment.java:864 (the others are file descriptors).
- The callers of `env.syncPackageLoading`, each of which leaves its command when the sync throws:
  - runtime/BlazeCommandDispatcher.java:651, with `return result` at :662-667;
  - runtime/commands/QueryEnvironmentBasedCommand.java:111, catches return at :117-124;
  - runtime/commands/CanonicalizeCommand.java:173, catches return at :175-182;
  - bazel/commands/ModCommand.java:282, catches return (:324-329);
  - runtime/commands/InfoCommand.java:284, through `ensureSyncPackageLoading` (:282-286).
- `info` is the one command with more than one call site (:185, :223, :267). Its catches are
  outside the loop (:275-285 and the supplier's :191-201), so the first throw ends the command.
  If a second call were reached, `ensureSyncPackageLoading` would skip the sync because the flag
  is already set, which is again "once per command, marked even when the sync failed".

**Blaze's side.** `put_back` keeps the graph of a failed creation only while
`synced_command` is the command's token (incremental.rs:2342-2347), so the mark is also what lets
the next command find the graph. A second executor in the same command after a failed creation
would reuse that graph without a sync; Java's evaluator in the same state would be used without
a second sync too (the guard above). I looked for a Blaze command that goes on after a creation
error and found none: `info` returns `Err(AbruptExitException)` from every arm (tree
blaze_runtime commands/info.rs:185-238) and `create_skyframe_executor_internal` maps the error to
a `BlazeCommandResult` (query.rs:410-422). A pattern grep over the 17 call sites in
blaze_runtime, blaze_buildtool and blaze_cquery found no `Err(_) =>`, `.ok()` or `if let Ok`
around a creation. I did not read each call site (see "Not checked").

So the skipped diff handling exists only where one command token is used for two syncs, and only
the harness does that. The fix removes that and masks nothing in si1 or in incremental.rs.

## 3. `end_failed_command` against the server

Compared: `end_failed_command` (si1fix out :1820-1826) with the harness's `end_command`
(:1774-1811) and with the server's `Dispatcher::after_command` (tree dispatcher.rs:1161-1300)
plus the tail of `exec_internal` (:335-365).

| Server, command without an executor | Harness `end_command` | `end_failed_command` |
|---|---|---|
| `notify_command_complete` (:1191-1194) | yes (:1790) | yes, first |
| modules, metrics, UI, profiler (:1213-1275) | none of it | none of it |
| `reset_evaluator` under `--nokeep_state_after_build` (:1283-1289) | no | no |
| `check_kept_graph_unshared` (:337-340) | yes (:1807-1808) | yes, second |
| `build_arena::end_command` (:343) | no | no |
| `release_command_functions`, when the server releases the arena (:359-364) | yes, always (:1809) | yes, third |
| next command: new token | `command_token += 1` (:1810) | yes, last |

- The order is the server's and `end_command`'s.
- The helper leaves out `executor.after_command()` and the deletion of the
  `RULE_CONTEXT_FOR_TESTING` nodes. Both are right: there is no executor, and no such node can
  have been made since the `end_command` at the start of the same `try_sync_skyframe_executor`,
  which deleted them. The stored result's graph was detached by that same call.
- What the helper leaves out of the server's list is what `end_command` already leaves out. The
  helper adds no new gap.

**Can `check_kept_graph_unshared` fire wrongly here?** Not by what I read. During the sync the
evaluator is held by value. It becomes an `Arc` at skyframe_executor.rs:1100, `attach` keeps a
`Weak` (incremental.rs:923-927), and each of the three failure exits moves the `Arc` into
`put_back` (:1117, :1128, :1141), so the kept graph is its only holder when the creation
returns. The progress receiver holds the in-memory graph's handle, not the evaluator. When
`put_back` does not keep the graph the check sees `None` and passes. Test 1 in the trial log is
evidence for the interrupt exit: it passed the `a/BUILD` identity check, which needs the next
creation's `Arc::try_unwrap` of the kept evaluator to succeed (incremental.rs:1203). There is no
such evidence yet for the Skyfocus exit in the harness (R-4).

## 4. Tests that exist today

- The panic text "cannot create the SkyframeExecutor" appears once in `crates/`, in the harness
  (tree build_view_test_case.rs:2292). No test expects it, in `should_panic` or in a
  `catch_unwind` reader.
- `sync_skyframe_executor` is called outside the harness only in blaze_sky_top
  `src/tests/sequenced_skyframe_executor_test.rs` (four calls); that file names no Skyfocus or
  `DiffStatFailed` case, so none of its syncs is meant to fail. The blaze_runtime file of the
  same name only mentions the function in a comment.
- `create_executor`, which every other harness entry uses, does not call the helper and is
  unchanged.
- `BuildViewTestCase` has no `Drop`, so the changed token is not read during an unwind.
- A test whose `sync_skyframe_executor` fails today panics with the creation's text. With the
  fix it could panic earlier, with the kept-graph message, only if the kept graph were shared at
  that point; section 3 says it is not. Either way such a test is red before and after.

No existing test's expected text or state changes.

## 5. Tests 1 and 2

**Test 2** is unaffected: all its syncs succeed, and the fix changes only the `Err` arm.

**Test 1.** With the fix the last sync is a new command and runs the diff handling. Its two
assertions follow from Java for that sequence, not only from Blaze:
- Java's fixture has no diff awareness (BuildViewTestCase.java:263, an empty list), and
  `invalidateFilesUnderPathForTesting` gives the change straight to the differencer. The
  interrupted sync leaves the values to inject in the evaluator
  (AbstractInMemoryMemoizingEvaluator.java:141-151, first review section 2).
- Java's next `sync` runs `handleDiffs`, whose first evaluation is the ignored subdirectories'
  (SkyframeExecutor.java:3789-3790). That evaluation applies the kept injection, so `b/f.txt`
  has its new value. With no diff awareness the entry is without diff information, and the graph
  scan then finds `b/f.txt` equal to the disk and `a/BUILD` unchanged, so `a/BUILD` keeps its
  node.
- Blaze's harness reaches the same two facts through its own diff awareness (marked
  `PORT: no Java counterpart`, build_view_test_case.rs:471, :548): the diff naming `b/f.txt` was
  marked processed in the interrupted sync (Java :3933-3937 does the same for a complete diff),
  nothing is queued for the next view, and the kept injection is the only carrier of the change.

Both routes give: same node for `a/BUILD`, new value for `b/f.txt`. The first review's reasoning
for test 1 ("the third sync does not stat b/f.txt again") describes the path the test takes with
the fix; without it that sync ran no diff handling at all.

## 6. The first review's eleven items

None is closed or changed by the fix. N-1 and N-2 (test 2) and N-3 to N-11 stand as written.
One addition to its "Not checked" list is resolved: whether the sync after a failed creation is
a new command in the harness. It was not, and the fix makes it one.

## Non-blocking items

- **R-1 (S4, comment).** The helper's doc says the server ends every command "the same way",
  naming the release of the kept graph's functions. The server calls `release_command_functions`
  only when it releases the build arena and the command is not a shutdown (dispatcher.rs:359-364).
  The helper follows the harness's `end_command`, which always calls it. Say that instead.
- **R-2 (S4).** The helper repeats the last four statements of `end_command`. If `end_command`
  called the helper for its tail, the two could not drift apart. Not needed for this step.
- **R-3 (S4, comment).** The helper's doc would be complete with the Java line that makes "once
  per command" a port and not a shortcut: CommandEnvironment.java:857-861.
- **R-4 (first-run risk, test 3).** The re-run is the first time `check_kept_graph_unshared` runs
  directly after a Skyfocus `put_back` in the harness. If it panics with "the kept Skyframe graph
  is still referenced", that is a real holder to find and goes to root; the check must not be
  dropped from the helper to make the run pass.
- **R-5 (S2 candidate, older, other crate).** Blaze's `CommandEnvironment::sync_package_loading`
  is a reduced port (its own `PORT:` note, tree command_environment.rs:928-945) and has no
  counterpart of the `IllegalStateException` at CommandEnvironment.java:857-860. The per-token
  mark in incremental.rs carries the "once per command" rule instead. Section 2 found no caller
  that depends on the difference. For root's routing, not for this step.
- **R-6 (note).** The owner's report says `BLAZE_INCREMENTAL_DEBUG` did not reach the test
  process and was not looked into. It does not bear on the cause; the three trace lines do.

## Not checked

- Nothing was compiled or run. The fix's first compile is the re-run.
- The 17 executor-creation call sites were checked by pattern, not read one by one.
- Whether every `InfoItem.get` in Java lets the sync's exception through to `exec`'s catches was
  taken from `exec`'s structure, not from each item.
- fix.py and check.sh were read for what they do (two counted replacements; si1's check, then the
  generator, format and sum). I did not run them.
- The first failing run's log was hashed only; the trial log repeats its failure.
