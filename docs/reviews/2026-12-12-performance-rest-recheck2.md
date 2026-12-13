# Second re-check: the performance commits, "the rest", at checkpoint 57c

- Date: 2026-12-12, ended 23:52 MST (`date`; the first `date` call of this session was 23:50,
  the reading began some minutes before it). Reviewer: read-only (Fable 5.2), the role of
  `2026-12-12-performance-rest.md` and `…-performance-rest-recheck.md`. No code, test, script or
  baseline edited; no Cargo; no subagent; no network request. This file is the only file written.
- Commit judged: `b8fa4226` (parent `b69fadde`), read with `git show b8fa4226:<path>`,
  `git grep … b8fa4226` and `git diff 084c8c44 b8fa4226 -- <path>`. Line numbers are at
  `b8fa4226`. The working tree was not read.
- Java: `~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/lib/`.
- No probe was run: `systemctl --user is-active root-guard-b8fa422` printed `active` at every
  check (23:50, 23:51), so the brief forbade starting a bazel or blaze process. What is said
  below about the behaviour after `clean` is from reading both sides, not from a run.

## Verdict

**STOP at `b8fa4226`.** Blocking: **N-1** (S1), in its remaining part: the interner is
repaired, but nothing at this commit calls `system_gc()`, so an interned environment is never
collected, also where Java's is certain to be (after `clean`, after the idle task, after an
evaluator reset). The only thing open for a PASS is the call sites; the list is in "What must be
in the tree for a PASS".

R-3 is repaired. R-5 is repaired at every site the earlier report listed, with one site left
(S4). N-2 is closed by root's ruling. One new S2 (N-3) and one new item in the list of Java's
sites (N-4, part of N-1's completion).

## N-1 (S1): the interner is repaired; the collection points are missing

### What is repaired

`crates/blaze_actions/src/actions/action_environment.rs:55-112` `GcInterner`: the table holds
each entry strongly (`Arc<T>`), `intern` (78-87) returns the equal instance already in the table
and otherwise stores the new one, under one mutex; `sweep` (92-111) removes the entries only the
table holds (`Arc::strong_count == 1`, checked under the lock that every `intern` needs, so no
new reference can appear in between) and drops them after the lock. The three tables register
their sweep on first use (`action_environment.rs:147-156`, `spawn_action.rs:241-245`).
`crates/blaze_util/src/system_gc.rs:59-71` repeats the sweeps until a pass releases nothing,
which is needed: a `Simple` environment holds the map that `ENV_INTERNER` holds, and a
`Compound` holds its base.

- (b) Equality, order and hash are unchanged from `084c8c44`, where I found them faithful to
  `actions/ActionEnvironment.java:52-72, :143-153, :244-253` and
  `analysis/actions/SpawnAction.java:891-900` (order-insensitive equality as
  `ImmutableMap.equals`, hash a sum over entries, the first instance's order survives). The
  diff changes only how long an entry stays. `get_fixed_env_shared` (249-264) returns the
  `Simple` environment's own map, as Java returns the field (`:183`); `add_to`, `resolve` and
  `describe_key` read the same entries in the same order as before.
- (d) The test `crates/blaze_buildtool_testing/tests/action_environment_order_across_commands_test.rs`
  takes its expectation from the oracle. I compared its ten constants with
  `~/.cache/blaze/work/review-rest-recheck/out/oracle.{step1,step2,step3,step4,keep1,keep2}.stdout`
  (my recordings of 21:24 to 21:25, untouched since): all equal, per target and mnemonic.
  Series A steps 2 and 3 and series B keep2 expect the old keys (`032686cc…`/`b9b78955…`),
  step 4 the new ones (`668a13c2…`/`98404edc…`). It fails without the repair (the owner's run:
  step 2 gives `668a…`/`9840…`), and its step 4 fails if `system_gc()` leaves an old entry, so
  it also tests the sweep. Not run by me.
  `create_after_release_keeps_the_first_order_until_system_gc`
  (`crates/blaze_actions/tests/action_environment_interning_test.rs:83-95`) now states the
  ruling and says so in its comment.
- The series of the first re-check therefore has Bazel's answer at this commit, by the owner's
  run and by reading. Not probed again (guard active).

### (a) The state at this commit: S1, not only memory

With no call site, an entry is never removed. That is not only unbounded memory. Java's explicit
`System.gc()` points are deterministic, root's ruling takes exactly them as the port, and at
each of them Blaze at `b8fa4226` gives another answer than Bazel on valid input:

1. `clean`. v1 (`_ENV = {"ZED": "1", "ALPHA": "2", "MID": "3"}`): `aquery //:all`. Edit to v2
   (`{"ALPHA": "2", "MID": "3", "ZED": "1"}`). `clean`. `aquery //:all`.
   Java: `runtime/commands/CleanCommand.java:276` resets the evaluator, `:308` `System.gc()`;
   nothing holds the v1 environment, its weak entry is cleared, the re-analysed action interns
   the v2 order: keys `668a13c2…`/`98404edc…` (the fresh-server keys of step 4).
   Blaze at the commit: the v1 entry is still in the table: `032686cc…`/`b9b78955…`, and the
   `Environment:` lines of `aquery` in the v1 order. After `clean` every action runs again, so
   on a build the difference is in the action key that is written to the action cache and in
   the order of the spawn's environment (the order `env` prints inside the action; the order
   sent to a remote executor).
2. The idle task (`server/GcAndInternerShrinkingIdleTask.java:52`; `--idle_server_tasks`
   defaults to true; delay 10 s after a command that kept state, `:42-44`). v1 `aquery`; remove
   `envs(name = "t")` from `BUILD.bazel`; `aquery` (the node is deleted, nothing holds the
   environment); wait more than 10 s; put the target back with v2; `aquery`. Java: v2 order.
   Blaze at the commit: v1 order. This needs no flag and no `clean`: an ordinary edit session.
3. `--nokeep_state_after_build` followed by a command
   (`skyframe/SequencedSkyframeExecutor.java:274-284`, `:454-455`): the same as 1.

The direction is the reverse of the first re-check's N-1 (there Blaze forgot too early, here it
never forgets), and the common case of series A and B is right now. But case 2 is plain use,
so this is S1 and it blocks. It is the unfinished half of the same repair, not a new fault of
the interner.

### (c) Java's explicit collection sites at the pin

`grep -rn "System\.gc()\|\.gc();" src/main/java`, comments and help texts removed:

| Java site | In the task's list | In `system_gc.rs:8-31` |
|---|---|---|
| `server/GcAndInternerShrinkingIdleTask.java:52` `run` | yes | yes |
| `runtime/commands/CleanCommand.java:308` `exec` (not on `--expunge`, which shuts down, `:305-307`) | yes | yes |
| `skyframe/SequencedSkyframeExecutor.java:284` `sync` (when `needGcAfterResettingEvaluator`, set at `:455`) | yes (279-284) | yes |
| `skyframe/SkyframeExecutor.java:4703` (when `dumpPostGcStats`) and `:4755` `runSkyfocus` | yes | yes |
| `runtime/commands/info/UsedHeapSizeAfterGcInfoItem.java:38` `get` | yes | yes |
| `metrics/PostGCMemoryUseRecorder.java:301` `GcAfterBuildModule.afterCommand` (`build`/`test` with `--experimental_force_gc_after_build`, and no post-GC peak recorded yet, `:290-300`) | yes | yes |
| **`profiler/MemoryProfiler.java:125` and `:145` `prepareBeanAndGetLocalMinUsage`: `bean.gc()`** | **no** | **no** |
| `profiler/memory/AllocationTracker.java:252`, `:287` | no | yes, "none", with the reason |
| `worker/WorkRequestHandler.java:603`, `:661` | no | no |
| `bugreport/BugReport.java:411` `dumpHeap(path, live = true)` | no | no |

**N-4 (part of N-1, blocking with it). `MemoryProfiler`'s `bean.gc()` is missed by both lists.**
`MemoryMXBean.gc()` is `System.gc()` (its Javadoc: "equivalent to `System.gc()`"). It runs in
the server at every phase mark of a command with `--memory_profile=<file>`
(`profiler/Profiler.java:999-1000` `markPhase` → `MemoryProfiler.java:92-96` → `:125`), and
again `:145` per `--memory_profile_stable_heap_parameters` at FINISH. Blaze ports this class
and the flag (`crates/blaze_runtime/src/runtime.rs:218-242`,
`crates/blaze_util/src/profiler/memory_profiler.rs:190, :208` call `bean.gc()`), and the bean's
`gc` is `crates/blaze_runtime/src/process_memory.rs:153-155` `ProcessMemoryBean::gc`, which only
calls `release_free_memory()`. Input: v1 `aquery`; edit to v2; `aquery --memory_profile=/dev/null
//:all`: Java deletes the dirtied nodes (`QueryCommandUtils.java:77-83`) and collects at the
next phase mark, before or after the re-analysis depending on the mark's place, and in either
case the command after it differs from a Blaze that never collects there. Fix:
`ProcessMemoryBean::gc` calls `blaze_util::system_gc::system_gc()` (one place covers `:125`
and `:145`), and `system_gc.rs`'s list gets the two lines.

The other two unlisted sites need no call, only a line each in `system_gc.rs`'s list (S4):
`WorkRequestHandler` is the library a persistent worker process links, not the server;
`BugReport.dumpHeap(live = true)` forces a collection only on the way to a crash exit.

### (e) N-2 of the earlier report: closed

N-2 said that the lifetime of an entry after its last holder is gone has no fixed answer in
Java. Root's ruling (`docs/decisions.md`, 2026-12-12 21:53) gives it one: only Java's explicit
points. The oracle's step 3 (analysis cache discarded, old order kept) agrees with it and is now
in the test with the oracle's keys; the unit test's comment names the ruling. What remains of
N-2 is what Java itself does not fix (a spontaneous collection under memory pressure may give
the new order earlier in Bazel); that is recorded as a PORT note (`system_gc.rs:35-39`,
`action_environment.rs:58-63`) and is S3, accepted by the ruling. Closed.

## What must be in the tree for a PASS

A call of `blaze_util::system_gc::system_gc()` at the port of each of these, under Java's
condition and at Java's place in the sequence (after the state is dropped, where Java's call
is after it):

1. `server/GcAndInternerShrinkingIdleTask.java:52` `run`: in the idle task's `run`, with the
   task's delay as `:42-44` (10 s when state was kept, else 0) and registered as
   `runtime/BlazeRuntime.java:657`.
2. `runtime/commands/CleanCommand.java:308` `exec`: at the end of `clean`, after the evaluator
   reset of `:276`, not on the `--expunge` return of `:305-307`.
3. `skyframe/SequencedSkyframeExecutor.java:284` `sync`: after `resetEvaluator()` (`:277`), only
   when `needGcAfterResettingEvaluator` (`:279`, set at `:454-455`, cleared at `:291`).
4. `skyframe/SkyframeExecutor.java:4703` (only when `dumpPostGcStats`, `:4700`) and `:4755`
   (after the graph dropped its nodes) `runSkyfocus`.
5. `runtime/commands/info/UsedHeapSizeAfterGcInfoItem.java:38` `get`.
6. `metrics/PostGCMemoryUseRecorder.java:301` `GcAfterBuildModule.afterCommand`, under the
   condition of `:290-300`.
7. `profiler/MemoryProfiler.java:125` and `:145`: in `ProcessMemoryBean::gc`
   (`crates/blaze_runtime/src/process_memory.rs:153`), and both lines added to the list in
   `system_gc.rs` (N-4).

And a test per kind that fails without the call, with the expectation from the oracle: at
least `clean` (case 1 above; expected keys from an oracle run of that sequence, which I expect
to be step 4's `668a13c2…`/`98404edc…` but have not recorded) and the idle task or the reset.
Sites 4 to 6 may be `unported!`/not-ported rows if their feature is not ported, but then the
list in `system_gc.rs` must say so instead of naming a Rust site that does not call.
`system_gc.rs:11-29` today names Rust sites as if they called; at this commit none does, so the
comment is ahead of the code.

## R-3 (S2): repaired

`crates/blaze_rules/src/cpp/cc_compilation_context.rs:58-84`: the eleven comparisons go through
`same_set` (81-83): `get_order()` equal and `node_id()` equal, the order first as
`collect/nestedset/NestedSet.java:532` `shallowEquals`. The test
`same_children_in_another_order_are_not_the_same` (760-796) builds the finding's case (a
STABLE set and a COMPILE set of that one transitive), asserts the precondition (same
`node_id`, different order), then that the two contexts differ and that an identical one is
still shared. It fails on the old code by its own precondition. Not run by me. Markers on
`same_as`, `same_set`, the data struct, `split_dir_result` and `dedup_context_data` are there.

## R-5 (S2): repaired at the listed sites; one left (S4)

`git grep -n "PORT: no Java counterpart" b8fa4226 | wc -l` is 162 (82 at `084c8c44`). Of the
sites the earlier report listed as unmarked, all carry the marker now:
`intern_cpp_execution_info`, `intern_cpp_action_name`, `intern_cpp_include_dirs`,
`intern_cpp_include_files` (`cpp/cpp_compile_action.rs:124, 155, 174, 205`),
`dedup_context_data`, `split_dir_result` (`cpp/cc_compilation_context.rs:106, 92`),
`intern_struct_str`, `intern_struct_keys` (`cpp/variables.rs:124, 144`), `intern_execution_info`
(`java/java_compile_action.rs:211`), `intern_java_action_environment`
(`java/java_compile_action_builder.rs:115`), `intern_call_stack_str`, `intern_node`
(`blaze_packages/src/package/call_stack.rs:15, 84`), `CompactLocation`
(`blaze_packages/src/target/input_file.rs:22-24`), `CpuBoundPermit`
(`blaze_sky_analysis/src/configured_target_function.rs:133`), and `to_actions_env_arc`.

Left: `materialize_path_fragments` (`cpp/cc_compilation_context.rs:161`) has neither a
`// Java:` line nor a PORT marker (the `// Java:` line eleven lines above belongs to
`path_fragment_set`). S4.

## New findings

### S1

None beyond N-1's remaining part (with N-4).

### S2

**N-3. Two strong caches with no Java counterpart pin interner entries past a collection.**
`crates/blaze_analysis/src/rule/action_environments.rs:35-58` `to_actions_env_arc` (a static
`Vec` of up to 64 `Arc<ActionEnvironment>`, never emptied) and
`crates/blaze_rules/src/java/java_compile_action_builder.rs:115-150`
`intern_java_action_environment` (the same shape) hold interned environments for the life of
the server. `GcInterner::sweep` frees an entry only when the table is its one holder, so these
entries survive every `system_gc()`, where Java's (held by the configuration value and the
actions only) are cleared once the graph is dropped. Equality in the interner ignores order, and
a configuration's environment is sorted (`ActionEnvironment.split`), so the pinned instance can
decide the order of a later, equal, differently ordered environment:
`aquery --action_env=ALPHA=2 --action_env=ZED=1 //:all` (any target with an action using the
default shell environment); `clean`; then a rule with
`run_shell(env = {"ZED": "1", "ALPHA": "2"}, use_default_shell_env = False)` and no
`--action_env`. Java after the collection of `CleanCommand.java:308`: order ZED, ALPHA. Blaze
once the call sites are in: ALPHA, ZED (the configuration's instance is still in the cache and
so in the table; `create_action_environment_shared`, `spawn_action.rs:525-530`, interns the
equal `Simple`). Masked today because nothing collects at all, and narrow after that (it needs
`inherited` empty on both sides). Fix: empty both caches at `system_gc()` (register a sweep
that clears them; the loop in `system_gc` then frees their entries in the next pass), or hold
`Weak` in them. Not blocking on its own; it should land with the call sites, since it is the
same contract.

### S3

None.

### S4

- `materialize_path_fragments` without a marker (R-5).
- `system_gc.rs:8-31`: the list names calling Rust sites that do not call at this commit, and
  lacks `MemoryProfiler.java:125/:145` (N-4), `WorkRequestHandler.java:603/:661` and
  `BugReport.java:411` (reason lines only).
- Carried over, not re-read: `keys.rs` stale doc comment (first re-check, R-4).

## Not read

The working tree. Everything of `git diff 084c8c44 b8fa4226` outside the four repair files of
N-1, the two tests, `system_gc.rs` and `blaze_rules/src/cpp/cc_compilation_context.rs` (of the
other `blaze_rules` files in that diff only the marker lines named above). No test was run and
no probe was made; the `clean`, idle-task and `--memory_profile` sequences above are from the
Java and Rust sources, and their oracle keys are to be recorded by the owner of the tests.

## Verdict

**STOP at `b8fa4226`.** Blocking finding: **N-1** (S1), remaining part: `system_gc()` has no
call site, so interned environments are never collected where Java's are certain to be
(`clean`, the idle task, the evaluator reset, and with `--memory_profile` the phase marks,
N-4). PASS needs the seven sites of "What must be in the tree for a PASS" and their tests.
