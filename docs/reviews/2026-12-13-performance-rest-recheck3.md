# Third re-check: the performance commits, "the rest", at checkpoint 57d

- Date: 2026-12-13, 00:29 to 00:33 MST by `date` for the probes; the reading began some minutes
  earlier. Reviewer: read-only (Fable 5.2), the role of `2026-12-12-performance-rest.md`,
  `…-recheck.md` and `…-recheck2.md`. No code, test, script or baseline edited; no Cargo; no
  subagent; no network request. This file is the only repository file written.
- Commit judged: `7a016071`, read with `git show 7a016071:<path>`, `git grep … 7a016071` and
  `git diff b8fa4226 7a016071 -- <path>`. Line numbers are at `7a016071`. The working tree was
  not read.
- Java: `~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/lib/`.
- Probes (mine): `~/.cache/blaze/work/review-performance-rest-57d/` (`ws/`, `out/`, `ur-oracle`,
  `ur-blaze`), four one-command `aquery` runs per the brief (one unit each side, `--jobs=4`,
  `--max_idle_secs=60`, `shutdown` at the end; no server left, checked with `pgrep`). Nothing
  deleted.

## Verdict

**PASS at `7a016071`** for what this re-check was given: N-1's remaining part, N-4 and N-3 are
repaired, and the repairs' tests take their expectations from the oracle or from Java's
condition and fail without the repair, by reading.

One new finding is **S1 and open: N-5** (oracle-confirmed, one command on a fresh server). It
is not a fault of this commit's repairs: `blaze-b8fa422` gives the same wrong key. I do not let
it block this checkpoint, because 57d is not worse than 57c in it and the brief limits new
findings to what the repairs changed; but it is the same contract as N-1 (whose order an
interned environment has), it is not masked, and it needs a repair and a re-check by this role.
Root may read that as a reason to hold the checkpoint; the finding stands either way.

No suite and no oracle comparison was run on `7a016071` by anyone yet; the owners' focused
counts are theirs (47 passed / 7 ignored; site 6: 7 passed; N-3: 1 and 19 passed; the sequence
test 1 passed), not checked by me.

## N-1, remaining part (S1): repaired

Each of Java's sites, read against the pin:

| # | Java | Rust at `7a016071` | Judged |
|---|---|---|---|
| 1 | `server/GcAndInternerShrinkingIdleTask.java:52` `run`; delay `:42-44`; registered `runtime/BlazeRuntime.java:655-657` | `blaze_runtime/src/idle_tasks.rs:64` (`process_memory::system_gc`), delay `:46-54` (10 s when state kept, else 0), registered `runtime.rs:244-248` with `command != "clean" && keep_state_after_build`; run by `blaze_server` `IdleTaskManager` (`command_manager.rs:203`) | faithful |
| 2 | `runtime/commands/CleanCommand.java:308` `actuallyClean`, after `resetEvaluator` `:276`, not on expunge `:305-307` | `commands/clean.rs:347`, after `reset_evaluator` (`:307`) and the link removal, after the expunge return (`:343-345`) | faithful |
| 3 | `skyframe/SequencedSkyframeExecutor.java:284` `sync`; flag `:454-455`, `lastCommandKeptState` `:457`, cleared `:291` | `blaze_sky_top/src/incremental.rs:1079` in `reset_if_needed`, after the graph is dropped; flag `:1049-1052` (set when `evaluator_needs_reset && last_command_kept_state`, then `last_command_kept_state = keep_state_after_build`), cleared `:1081`; the option reaches it from `command_environment.rs:490-506` (Java `CommandEnvironment.java:896-908`) | faithful |
| 4 | `skyframe/SkyframeExecutor.java:4703` (when `dumpPostGcStats`) and `:4755` `runSkyfocus` | `blaze_sky_top/src/skyfocus.rs:839` (inside the `dump_post_gc_stats` branch) and `:890` (after the rdeps check, before the key dump) | faithful |
| 5 | `runtime/commands/info/UsedHeapSizeAfterGcInfoItem.java:38` `get` | `commands/info/items.rs:633` | faithful |
| 6 | `metrics/PostGCMemoryUseRecorder.java:301` under `:290-300`; reset `:238-242` | `bazel_modules.rs:2229` (`after_command`), `force_gc` per `:288-296` at `:2209-2223`, reset at `:2173-2178` (not for `info`), "peak present" `:2146-2149`; modules' `after_command` called at `dispatcher.rs:1230` | faithful to the ruling, see below |
| 7 | `profiler/MemoryProfiler.java:125`, `:145` `bean.gc()` (N-4) | `process_memory.rs:181` `ProcessMemoryBean::gc` → `system_gc` (`:77`: the sweeps, then `release_free_memory`); `blaze_util/src/profiler/memory_profiler.rs:190, :208` call `bean.gc()` | faithful; **N-4 repaired** |

- `blaze_util/src/system_gc.rs:8-43`: the list now names the seven calling sites, each of which
  calls, plus `AllocationTracker`, `WorkRequestHandler` and `BugReport.dumpHeap` with the reason
  none does. The list matches what calls.
- `collection_count()` (`system_gc.rs:98`): one per finished `system_gc` call, marked as having
  no Java counterpart, used only for site 6. Its own test asserts one count for a three-pass
  collection.
- Site 3's unit test (`incremental.rs:2385-2402`) follows `:448-457` case by case (reset
  without a kept-state predecessor: no collection) and counts on its own thread. It fails
  without the call and without the flag.
- Note on my earlier report: its case 3 ("`--nokeep_state_after_build` followed by a command")
  was misdescribed by me. By `:454-457` the reset collects when the command *before* kept its
  state; after a `--nokeep_state_after_build` command it is the idle task (delay 0) that
  collects. The port follows Java, not my sentence.

### Site 6 and the ruling of 2026-12-12 23:57

Applied as written: the reset remembers `collection_count()`, "peak present" is "the count
changed since the reset", `forceGc` is set only for `build` and `test`. I do not think the
ruling is wrong. Java's peak becomes present on a full-GC notification
(`PostGCMemoryUseRecorder.java:155-200`, `isFullGc`), which comes either from an explicit
`System.gc()` (ported: sites 3 and 7 in the same command prevent the second collection, as in
Java) or from a collection the JVM starts itself, which the ruling of 21:53 already excludes.
The one direction in which Blaze can differ is that it collects in `afterCommand` where a JVM
that happened to run a full collection during the build would not; that follows from the
earlier ruling, is behind an undocumented experimental flag, and is recorded in
`system_gc.rs:30-35`. S3, accepted.

## The sequence test (item 3): expectations are the oracle's

`crates/blaze_buildtool_testing/tests/action_environment_order_across_commands_test.rs`,
series C and R. I compared its four new constants (`:42-48`) with
`~/.cache/blaze/work/debugger-fix/gc-probe/out/oracle.keys` (recorded 00:08 by
`gc-probe/run.sh`, oracle side): steps c3 and r3 are `668a13c2…` / `98404edc…`, c1 and r1
`032686cc…` / `b9b78955…`, equal to the test, per target and mnemonic. The oracle's refusal of
`aquery --notrack_incremental_state` is in `out/oracle.aquery-notrack.stderr` (exit 2, the
quoted message). The recording also holds series I (i3 has the new keys after the idle wait).

- Series C fails without site 2: with no collection after `clean` the v1 entry stays in the
  table and step 3 gives `032686cc…`.
- Series R fails without site 3: step 2 would intern v2 against the v1 entry, and step 3's
  second reset would not collect either.
- The idle task has no in-process series (the fixture has no `IdleTaskManager`); the reason is
  stated in the test's comment and the oracle's series I is kept as evidence. Site 1 is
  therefore covered by reading only. S3, stated honestly.

## N-3 (S2): repaired

- `crates/blaze_analysis/src/rule/action_environments.rs:60-88`: the cache registers
  `sweep_interned` when it is first used; the sweep removes, under the write lock, every entry
  only the cache holds and drops them after the lock; `system_gc`'s next pass then frees the
  action layer's entries. The test (`:99-109`) fails on the old code (the static `Vec` kept the
  `Arc`, so `weak.upgrade()` would be `Some`).
- `crates/blaze_rules/src/java/java_compile_action_builder.rs:119-198`: the same shape, keyed by
  checksum and UTF-8 map; `intern_java_action_environment` builds the same value as before.
  The owner did not run its test (`:207-223`) against the old code. By reading it would fail
  there: the old static held the `Arc` for the life of the process, so the last assertion
  (`weak.upgrade().is_none()`) could not hold without the sweep and its registration.
- `system_gc` copies the sweep list before it runs the sweeps (`system_gc.rs:79`), so a
  registration from inside a sweep cannot deadlock.

## New findings

### S1

**N-5. The configuration's action environment is not interned until an action asks for it, so
an equal rule environment in another order wins where Java's configuration wins.** Open, not
caused by this commit.

- Java: `analysis/config/BuildConfigurationValue.java:122, :228` holds an
  `actions.ActionEnvironment` made by `ActionEnvironment.split` (`ActionEnvironment.java:80`,
  sorted) and interned (`:72`) when the configuration is created, before any action of it. A
  `run_shell(env = …)` whose map equals it gets the configuration's instance and its order.
- Rust: the configuration holds `blaze_build_config`'s own type
  (`build_configuration_value.rs:559`); the action layer's instance is made on demand by
  `to_actions_env_arc` (`blaze_analysis/src/rule/action_environments.rs:37`, callers
  `config_util.rs:252`, `cpp_compile_action.rs:321`, `java_compile_action_builder.rs:123`). If
  the rule's own environment is interned first, its order stays.
- Input (my probe, `review-performance-rest-57d/ws`): a rule with
  `run_shell(env = {"PATH": "/bin:/usr/bin:/usr/local/bin", "A": "1"})` and
  `aquery --action_env=A=1 --output=text //:t` on a fresh server.
  Oracle: `ActionKey: d55e1983…`. `blaze-7a01607`: `986d95ad…`. Control without `--action_env`
  (the environments are then not equal): both sides `986d95ad…`, so the difference is the
  order taken from the configuration's instance. `blaze-b8fa422` on the same input:
  `986d95ad…`, so it is older than this checkpoint. `aquery`'s `Environment:` line is the same
  on both sides; the key differs, and with it the order of the spawn's environment.
- A second form came with the N-3 repair and has the same cause: while the configuration lives
  but no action holds its environment (its only default-environment target was removed), a
  collection now drops the cached instance, where Java's configuration keeps it interned.
- Narrow: the rule must repeat the configuration's whole fixed environment (with `PATH`) in an
  order other than sorted. That is why I rank it below N-1 for urgency, not below S1.
- Fix I expect: the action layer's instance is made and interned when the configuration value
  is created and is held by (or with) that value for its life, so `to_actions_env_arc` returns
  it and the sweep cannot drop it while the configuration lives; a test with the probe's input
  and the oracle's key `d55e1983…`.

### S2

None.

### S3

- Site 1 has no in-process sequence test (stated in the test; oracle evidence kept).
- Site 6 can collect where a JVM that ran its own full collection would not (follows from the
  ruling; recorded).

### S4

- `bazel_modules.rs:2275-2292` `force_gc_after_build_collects_only_without_a_collection_since_the_reset`
  reads the process-wide collection count while other tests of the same binary call
  `system_gc` (`process_memory.rs` `bean_gc_runs_the_system_gc_sweeps`, the idle-task tests): a
  collection on another thread between `post_gc_recorder_reset()` and the first assertion makes
  it fail. A small window; `incremental.rs`'s test avoids it with a thread-local counter.
- `process_memory.rs:76` `// Java: java/lang/System.gc` and `:179` name JDK files that are not
  under the pin's `src/main/java`; a PORT line would say it better.

## The S4s of the earlier report (state only)

- `materialize_path_fragments` (`cpp/cc_compilation_context.rs:161-163`): has its PORT marker
  now. Closed.
- `system_gc.rs` list: matches what calls, with the three reason lines. Closed.
- `crates/blaze_sky_exec/src/keys.rs` stale doc comment: the file is unchanged between
  `b8fa4226` and `7a016071`. Open.

## Not read

The working tree. Everything of `git diff b8fa4226 7a016071` outside the paths the task named
(eleven files). R-3 and R-5 were not re-read. No test was run. Of the oracle I ran only the
four `aquery` commands of N-5's probe; the series C, R and I keys are the patch owner's
recording, which I compared with the test but did not record again.

## Verdict

**PASS at `7a016071`**: N-1 (remaining part), N-4 and N-3 are repaired. Open: **N-5 (S1,
oracle-confirmed, older than this checkpoint, not blocking by my decision above)**, two S3,
two new S4, one S4 carried over.
