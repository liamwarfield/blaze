# Review, round 3: incremental builds (kept graph, invalidation, `--watchfs`) and heap ownership (D7)

Reviewer role: read-only reviewer (Fable 5.2), 2026-12-03. Commit under review: **ebfc600**
(checkpoint 51), read from `git archive ebfc600` (the working tree was not read). Binary:
`~/.cache/blaze/work/root-runs/blaze-ebfc600`, server mode (`BLAZE_SERVER_MODE=daemon`). Oracle:
`bazel-9.3.2-linux-x86_64`. Rounds 1 and 2: `2026-11-26-skyframe-i3.md`,
`2026-11-26-skyframe-i3-round2.md`; response: `2026-11-26-skyframe-i3-response.md`. `J:` =
`~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/lib/`. No Cargo.

## Verdicts

- **Part 1 (round-2 findings): STOP at ebfc600.** Blocking: **S1-F** (round 2's S1-A input, two
  builds in a row with one `--invocation_id`: Blaze's second build never ends; the oracle
  finishes). S1-A as written (sync keyed on the user's id), S1-B, S1-C, S2-1 and S2-3 to S2-5
  are closed; S2-2 rests on the fixer's runs and the fail-safe is still on.
- **Part 2 (heap ownership, D7): STOP at ebfc600.** Blocking: **S1-D** (`dep[DefaultInfo]` of a
  dependency that has an aspect is a pointer into a heap freed before the caller gets it) and
  **S1-E** (a merged provider of such a dependency, kept in a provider, is freed when the
  dependent's analysis ends; the next reader crashes the server). Both were reproduced. S1-D
  did not come with D7 (the same code is at 38cd662; S1-E's was not compared) and needs one
  command only; both are the class of the crash of checkpoints 49 and 50: a bare handle whose
  owner is gone.

Counts: S1 3 (all blocking), S2 4, S3 0, S4 1.

## What I checked

- Part 1, by reading: `git diff 38cd662 ebfc600` of `incremental.rs` (all of it),
  `diff_awareness.rs` `put_key`/`remove_key`, `command_environment.rs` (the token),
  `action_lookup_conflict_finding_function.rs` (the precomputed), `build_remote.rs`
  `invalidate_repo_directories`, `skyframe_executor.rs:2464-2490`. By probe: section "Probes".
- Part 2, by reading: `build_arena.rs` (all), every `ArenaSlot`, every `values_equal`, every
  `unchecked_frozen_value`, every `OwnedFrozenValue` with an empty owner, the struct fields and
  native containers of `FrozenValue`, `StarlarkCallable`, `FrozenModule` and `BzlLoadValue`
  outside `crates/starlark*`, the statics and thread-locals of the analysis, loading, action and
  repository crates, `set_value`, `get_values`/`get_done_values` and their callers, `delete`,
  `release_build_arena` and `end_command` in the dispatcher.
- Not read: the rest of the `blaze_skyframe` and `blaze_sky_loading` diffs (evaluator claims,
  stall gate, syscall cache, listener events: other reviews), `FilesystemValueChecker` and
  `ExternalFilesHelper` again (rounds 1 and 2 found them faithful; no diff to their logic was
  read), Guava's `HashBiMap` source (not in the pinned tree; `put` judged from memory), the
  native C++ and Java rule values that hold frozen values (`blaze_rules`), the scoped
  thread-local pointers, the remote crates, the thread joins behind rule 1 of `build_arena.rs`
  (no detached thread holds a frozen value). `scripts/incremental/reuse-check --scenario
  exec-reload` was not run again (root ran it on this binary).

## Part 2 (a): holders of frozen Starlark values at ebfc600

The mechanism at this commit: the arena (`blaze_util/src/build_arena.rs`) is released only when
no lease is held, and the kept graph holds one, so under a kept graph the arena lives on; D7's
owners are per value. A value is safe when whatever holds a bare handle also holds the heap, or
is only read while the graph node that owns the heap is current.

| # | Holder | Holds | Lifetime | Owner of the heap | Verdict |
| --- | --- | --- | --- | --- | --- |
| 1 | `BzlLoadValue` (`blaze_sky_loading/src/bzl_load.rs:241`) | the `FrozenModule` (its heap references its loads' heaps) and `builtins_heaps` | BZL_LOAD node | itself | ok |
| 2 | `KeepAlive` slot (`bzl_load.rs:797`, push at `:1704`) | every `@_builtins` module loaded in this arena | arena | itself | ok for safety. Grows by one set per builtins reload; under the remote fail-safe that is every command (the 8.6 MB per command of decisions.md), since the arena is never released while a graph is kept |
| 3 | `StarlarkBuiltinsValue` | the environments' `OwnedFrozenValue`s | node | owned | ok |
| 4 | Package: `PackageDeclarations.module_heaps` (`blaze_packages/src/package/package.rs:244`, filled at `blaze_sky_loading/src/package_function.rs:1405`) | rule classes, macro classes, attribute defaults, transitions and aspects as bare `StarlarkCallable`s | PACKAGE node and every target (targets hold the declarations) | heaps of the direct loads, the prelude and the builtins | ok |
| 5 | `StarlarkCallable` (`blaze_packages/src/rule_class/starlark_callable.rs:32`) | a bare `FrozenValue` and an arena stamp | wherever it is copied | the type docs and the SAFETY note at `:70` name "BZL_LOAD keeps [the heap] in the build arena": not true at ebfc600 for any module but `@_builtins`; the real owners are rows 4, 6, 7, 14, 15 | S2-1: the note is wrong, and the stamp check cannot see a freed module heap (the arena generation does not change), which is the failure class of checkpoints 49 and 50 |
| 6 | Rule configured target: providers on the frozen analysis heap, actions with `OwnedFrozenValue`s of that heap | CONFIGURED_TARGET node, and its actions wherever they are held | the analysis heap, which references the package's module heaps (`blaze_analysis/src/starlark/starlark_rule_configured_target_util.rs:181-187`) | ok for module values; dependency values: row 8 |
| 7 | Starlark aspect (`starlark_aspect_factory.rs:103-111`) | as row 6 | ASPECT node | analysis heap references the aspect module's heap (from the node's BZL_LOAD dependency) and the target package's heaps | ok |
| 8 | Provider values of a dependency handed to an implementation (`blaze_analysis/src/configuredtargets/target_value.rs:156`, `toolchains/aspect_base_target_resolved_toolchain_context.rs:269`) | bare values of the dependency's provider heap, which end up in the dependent's providers and `Args` | the dependent's node | the dependency's `ConfiguredTarget` object | ok for graph values, by three facts I checked: CONFIGURED_TARGET and ASPECT keys keep the default `values_equal` (false), so a dependent is always rebuilt after its dependency; `delete` removes reverse dependencies; the readers of dirty values (`Evaluator::get_values`: `dump --packages`, the output checker, the remote output service) read no providers. **Not ok for a merged target (a dependency with an aspect): S1-D, S1-E** |
| 9 | Depsets (`blaze_analysis/src/rule/depsets.rs`) | the set in the node; sub-depset heaps referenced (`:122`); `NativeSetMemo` per command; `depset_value` adds a reference | heap of the depset | owned | ok; `depset_value_in_command` (`:179`) is read at once by all its callers (`output_group_info.rs:272,344,377`, `default_info.rs:149` from `configuredtargets/mod.rs:974`, `starlark_rule_configured_target_util.rs:566`, `execution_seam.rs:1024`) |
| 10 | `ConvertedTransitions` (`blaze_analysis/src/config/transitions.rs:999`) and the transition's empty-owner handles (`:1054`) | implementation functions of transitions | per command; the converted `Arc` is held by `StarlarkTransition` and `AttributeTransitionData`, both local to one evaluation | package module heaps, `KeepAlive`, or the user exec file's `BzlLoadValue` (a dependency of the requesting node) | ok; the SAFETY note still names BZL_LOAD's keep-alive (S4) |
| 11 | `StarlarkTransitionCache` (`starlark_transition.rs:654`) | `BuildOptions`, events; keys are address strings | per command | none needed | ok (the fix) |
| 12 | Exec transition memo `Loaded` (`blaze_sky_analysis/src/dependency_resolver.rs:733`) | the provider with a bare callable | per command | `KeepAlive` (builtins file) | ok (the fix) |
| 13 | `MapEachAdaptors` (`blaze_actions/src/analysis/starlark/starlark_custom_command_line.rs:1789`), handed out as `&'static` (`:1803`) | `map_each` functions (owning handles) | per command | the table | the references live in the fingerprint caches of `ActionKeyContext`s. Two are per command (analysis services, action executor); **`ExtraActionInfoFileWriteAction` keeps the analysis-time context in a graph value and uses it at execution: S2-3** |
| 14 | `KeptBzlHeaps` (`bzl_load.rs:813`, `load_aspects_function.rs:128`) | heaps of `--aspects` modules | arena | itself | ok; one heap per edit of such a file, not "bounded by the modules" as the comment says (S4) |
| 15 | `RepoDefinition.owned_heaps` (`blaze_repo_rules/src/repository/repo_definition.rs:51`), `RepoRule` implementation with an empty owner (`starlark/repository_module.rs:358`), extension runners holding the `BzlLoadValue` (`bzlmod/runnable_extension.rs:266,784`) | repo rule implementation and attributes | REPO_DEFINITION node, the extension evaluation | owned | ok |
| 16 | Values whose key has a real `values_equal` (bzlmod values, `SingleExtensionValue`, toolchain resolution, platform, configuration, file and package-lookup values, completion values) | no frozen values | node | none needed | ok: change pruning never keeps a holder whose owner was replaced. `set_value` keeps the old value on equality (`incremental_in_memory_node_entry.rs:186-192`), as Java |
| 17 | `ACTION_CONFLICTS` precomputed, `ConflictCheckingState` | actions by identity (they own their analysis heaps), keys | graph, server | owned | ok |
| 18 | Arena slots that are not per command: `ActionInputSets`, `ByFilename`, `LoadingPhaseHeaderInfos`, `BuildDriverStates`, `SkymeldStates` | no frozen values | arena | none needed | ok for safety. Their comments say the server releases the arena after every command, which is false under a kept graph: `ActionInputSets` (`blaze_exec/src/analysis/actions/mod.rs:282`) grows for the life of the graph (S2-4); the two Skymeld slots are reset explicitly as Java does |
| 19 | Statics and thread-locals | `EMPTY_DEPSETS`, `instrumented_files_info::EMPTY` (own heaps); `Aspect::DEFINITION_CACHE` (native aspects only); debugger tables (owning; only with the debugger) | process | owned | ok. The scoped thread-local pointers (`skyframe_env::CURRENT`, `STORED_PATH_MAPPER`, `MAP_EACH_PROVIDER`) were not reviewed |
| 20 | `SkyframeIncrementalState` (`incremental.rs:292`) | options, keys, the evaluator | server | none needed | ok |

Sequences of the task, by reading: an invalidation drops owner and holder together or leaves
both dirty (row 8); a failed or interrupted command gives the graph back with both; query, cquery
and build on one server use one graph and one arena; after `--discard_analysis_cache` Blaze
deletes at the next command (`incremental.rs:1622`) and deletion takes the reverse dependencies.

## Part 2 (b): `unsafe` that casts a lifetime or drops an owner

| Site | Owner named | Real at ebfc600 |
| --- | --- | --- |
| `target_value.rs:158` | "every provider heap is held by the graph" | **no** for a merged target's `DefaultInfo` (S1-D) and its merged providers (S1-E); yes otherwise |
| `aspect_base_target_resolved_toolchain_context.rs:271` | as above | yes (toolchain targets are graph values) |
| `starlark_callable.rs:73`, `transitions.rs:1054` | BZL_LOAD's keep-alive in the arena | no (S2-1); other owners exist |
| `repository_module.rs:358` | holders of the `RepoRule` | yes |
| `load_aspects_function.rs:135` | `KeptBzlHeaps` | yes |
| `depsets.rs:125`, `:183`; `blaze_starlark/src/depset.rs:603,611`; `eval.rs:485`; `builtins/env.rs:285,363,407`; `starlark_builtins.rs:285`; `attr_module.rs:1012`; `info.rs:86,94`; `java_plugin_info.rs:237`; `java_plugins_flag_alias.rs:118`; `module_info_extractor.rs:106` | the heap passed or referenced at the site | yes |
| `starlark_custom_command_line.rs:1812` (`interned_adaptor`) | "every holder belongs to one command" | **no** for `ExtraActionInfoFileWriteAction` (S2-3) |
| `starlark_custom_command_line.rs:1510,1538,1753`, `starlark_file.rs:62`, `discovery_env.rs:59`, `thread_payload.rs:74`, `types/type_.rs:912` | a borrow scoped to one call | read only as far as the notes; not traced |

## Probes

Driver and results: `~/.cache/blaze/work/review-i3-3/probe.py` (`help`), `res/<seq>.<side>.txt`.
One workspace and one output base per side, a new server per sequence, `--max_idle_secs=60`,
`--jobs=4`, run in the gap after root's suite run (17:28 to 17:47), oracle first. The output
roots and workspaces are deleted.

| Seq | What | Result (Blaze against the oracle) |
| --- | --- | --- |
| q4 | merged target: `c` keeps `[d[DefaultInfo] for d in deps]` and reads `.files` later, and returns `G(og = [d[OutputGroupInfo] ...])`; `e` reads `c[G].og` in the next command | **differs**: S1-D, S1-E |
| q1 | dependency's provider values in a dependent's `Args` and providers (list and depset with `map_each`), two hops; BUILD edit of the dependency, build of the dependency alone, `dump --rules`, build of the dependent; `--discard_analysis_cache` and the build after it; `.bzl` and BUILD edit together, build of the dependency alone, `query`, `cquery --output=starlark`, build; a BUILD syntax error and its repair | equal (every exit code, kept line and output file). `aquery --skyframe_state --output=text` is refused on both sides (my flag error) |
| q2 | outgoing Starlark transition, exec tool, top-level `--aspects`: `query`, `cquery`, build, `.bzl` edits that move the heaps, build of one dependency, a broken aspect file (failed command) and its repair, `cquery`, `-c opt` (analysis cache discarded), `clean`, `--nokeep_state_after_build`, build | equal outputs, messages and exit codes; one count: the first `cquery //x:all` loads 7 packages on the oracle, 6 on Blaze |
| q3 | `--experimental_action_listener` on the Starlark action with `map_each`; the `.xa` files deleted between builds, BUILD and `.bzl` edits | equal (S2-3 was not made visible) |
| p1 | round 2's S1-A: `build U`, `build U`, edit, `build U`, BUILD edit, `build U`, edit, `build U --notrack_incremental_state` (U = a fixed `--invocation_id`) | **differs**: S1-F at the second command; the later steps equal the oracle |
| p4 | `build U`, edit, `build U`, `build` | **differs**: S1-F at the second `build U` |
| p2, p3 | round 2's S1-B sequences (`--watchfs`, `mv a b`, re-created `a`, `a/sub` made and removed, edits under `b/sub`) | equal: `x-2`, then `x-3`, no crash |

S1-C has no sequence (a window of milliseconds; round 2 could not reproduce it either).
`res/p4.blaze.txt` holds a later run of p4 that I made for the stack sample of S1-F, on a server
left from the run before (not a clean run); the clean p4 run is the one quoted in S1-F.
A first, wrong version of q2 (a transition on `--define`, an error on both sides) showed one
more count: a build that fails in analysis prints `INFO: 0 processes.` on the oracle and
`INFO: 1 process: 1 internal.` on Blaze (Skymeld thread; not followed).

## Findings

### S1

**S1-D. `dep[DefaultInfo]` of a merged target points into a freed heap.**

- Rust: `blaze_analysis/src/configuredtargets/mod.rs:1341` (`ConfiguredTarget::Merged(_) =>
  build()`): each call makes a new `DelegatingDefaultInfo` on a new heap
  (`default_info.rs:87`, `info.rs:81` `freeze_native_info`). `target_value.rs:386-387` returns
  `owned_to_value(&declared_provider)` (`:156-158`, `unchecked_frozen_value`) and drops the only
  owner at the end of the `if let`. The SAFETY note ("every provider heap is held by the graph")
  does not hold: this heap is held by nothing. The `Rule`, `InputFile`, `OutputFile` and group
  variants cache the value in the target (`:1335-1339`); `Merged` does not. `at` has the `Heap`
  it could register the owner with (`depsets.rs:172` does that for depsets).
- Java: `J:analysis/configuredtargets/AbstractConfiguredTarget.java:201-209`
  (`DefaultInfo.build(this)` on every call; the collector keeps the object).
- When: any dependency with an aspect (`attr.label_list(aspects = [...])`), also inside an
  aspect implementation.
- Sequence (q4, one command is enough): `build //m:c`, where `_c_impl` does
  `infos = [d[DefaultInfo] for d in ctx.attr.deps]`, allocates, then reads `i.files` for each.
  Oracle: `f1.txt` ... `f6.txt` in both analyses of `//m:c`. Blaze: right in the first (the
  freed memory was not yet reused), and in the second (after a BUILD edit, new server, step 6):
  `Error: 'File' value has no field or method 'files'` at `m.bzl:21`, analysis of `//m:c`
  fails: the pointer now reads another value. Reading `d[DefaultInfo].files` in one expression
  is the same read of freed memory with a shorter window.
- This may be the "undiagnosed Starlark heap assertion seen once in ten runs" of decisions.md
  (2026-12-03) and part of the `!self.is_forward()` panics; I did not test that.

**S1-E. A merged provider kept by the dependent is freed when its analysis ends.**

- Rust: `configuredtargets/mod.rs:994-997` and `:1001-1008` build the merged `OutputGroupInfo`
  and `AnalysisFailureInfo` on heaps owned by the `MergedConfiguredTarget`
  (`non_base_providers`, `:861`); `target_value.rs:252` and `:386` hand them out unowned. The
  merged target is not a graph value: it lives in the dependent's prerequisites and dies with
  that analysis. A provider of the dependent that keeps the object (not a field of it: the
  fields are depsets with a referenced heap) points at freed memory from then on.
- Java: `J:analysis/configuredtargets/MergedConfiguredTarget.java:242-244`.
- Sequence (q4): rule `f` returns `OutputGroupInfo(base_out = ...)`, aspect `asp` returns
  `OutputGroupInfo(asp_out = ...)`, `c` (deps with `aspects = [asp]`) returns
  `G(og = [d[OutputGroupInfo] for d in ctx.attr.deps])`, `e` reads
  `[og.asp_out.to_list() + og.base_out.to_list() for og in ctx.attr.dep[G].og]`.
  `build //m:c`, then `build //m:e`. Oracle: `f1.asp,f1.txt` ... `f6.asp,f6.txt`. Blaze: the
  second command ends with exit 37, `FATAL: bazel crashed due to an internal error`, panic
  "Went past end of probe sequence" (hashbrown) under `OutputGroupInfo::get_output_group`
  (`output_group_info.rs:214`): the server is gone.

**S1-F. Two builds in a row with one `--invocation_id`: the second never ends (Part 1).**

- Sequence (p1): server start, `build --invocation_id=1111...1111 //app` (a genrule), the same
  command again. Oracle: `INFO: Found 0 targets...`, `INFO: 0 processes.`, exit 0. Blaze: the
  client stood at "Analyzing" for 9 min 16 s with the server at 0.5 % CPU until I sent SIGINT
  (`ERROR: build interrupted`, exit 8). p4 (`build U`, edit of the source, `build U`): the same,
  interrupted after 50 s; the oracle finishes there too (stale output, Bazel's own defect, as
  the response says). After the interrupt the later steps of p1 equal the oracle.
- Where: one stack sample of a `build U` command on a server that had already run such builds
  shows the evaluator thread in `StallGate::wait` under `Run::stall_until_go_ahead`
  (`blaze_skyframe/src/evaluator.rs:1652`, called at `:1942`; `stall_gate.rs`): a stallable
  key waits for the go-ahead of the merged analysis and execution. My reading, not traced:
  `BuildDriverFunction` depends on `BUILD_ID` (`J:skyframe/BuildDriverFunction.java:163-165`);
  with an equal id it is not run again, nothing gives the go-ahead, and the gate is not
  released when the evaluation has nothing else to do. Java's queued runnables are simply never
  run (`J:concurrent/MultiExecutorQueueVisitor.java:45`). That sampled command ended by itself,
  so the wait is not endless in every state; the two clean runs above did not end.
- The response reports for the same input at `blaze26` "rebuilds" and at `blaze31` a panic in
  the progress receiver; at ebfc600 it is a hang. The per-command token (S1-A's fix) is in place
  and correct; the input of S1-A still gives a result the oracle does not give, so Part 1 cannot
  pass. The fix belongs with the stall gate (evaluator thread).

### S2

- **S2-1. Safety notes that name an owner that no longer exists.**
  `starlark_callable.rs:19-30,70-72`, `transitions.rs:1047-1053`, `value_cell.rs:8-10`: "BZL_LOAD
  keeps the heap in the build arena". At ebfc600 only `@_builtins` modules are kept
  (`bzl_load.rs:1704`). The handles are safe today through rows 4, 6, 7, 14, 15, but a new
  holder written against these notes is the next use after free, and `ArenaStamp::check`
  (`build_arena.rs:280`) cannot catch it: it compares arena generations, and a module heap is
  now freed without a release. Expected: the notes name the per-value owners; the stamp is
  either dropped or documented as covering arena releases only.
- **S2-2.** Folded into S1-E after the probe (the merged `AnalysisFailureInfo` at
  `mod.rs:1001-1008` has the same owner and was not probed).
- **S2-3. `ExtraActionInfoFileWriteAction` uses the action key context of the command that
  analyzed it.** `blaze_analysis/src/extra/extra_action_info_file_write_action.rs:35,135`
  (Java: `ctx.getActionKeyContext()`, `J:analysis/extra/ExtraActionInfoFileWriteAction.java:66`).
  The action is a value of the kept graph; its context's fingerprint cache keys
  `MapFnKey::Parametrized(&'static CommandLineItemMapEachAdaptor)`
  (`blaze_collect/src/nestedset/nested_set_fingerprint_cache.rs:28`), references into the
  `MapEachAdaptors` table that `end_command` dropped. A later command that writes the file
  again interns a new adaptor with the same `hash_code` (the identity is the table index,
  `starlark_custom_command_line.rs:1838`) and `equals` reads the freed one (`:1903-1916`).
  q3 ran that path four times without a visible difference (the read is of two words of a
  freed box). Expected: the context of the executing command, as Java.
- **S2-4. Memory that the comments say is per command but lives as long as the graph.**
  `ActionInputSets` (`blaze_exec/src/analysis/actions/mod.rs:282`, every converted input set of
  every command), `KeepAlive` under the remote fail-safe (a builtins set per command),
  `KeptBzlHeaps` (a heap per edit of an `--aspects` file). No unsafety; a long-lived server
  grows. `ActionInputSets` wants `PER_COMMAND` or an owner in the graph.
- **S2-5. Counts** seen in q2 (first `cquery`: 7 packages on the oracle, 6 on Blaze; a build
  failing in analysis: 0 processes against 1 internal). Not followed; reported to their threads.

### S4

- Stale comments: `bzl_context.rs:72-76`, `build_driver_function.rs:96-97`,
  `execution_seam.rs:139-140`, `starlark_transition.rs:620-624`, `dispatcher.rs:1292-1295` say
  the server releases the arena after every command; `bzl_load.rs:810` says `KeptBzlHeaps` is
  bounded by the modules.

## Part 1: the round-2 findings

| Finding | At ebfc600 |
| --- | --- |
| S1-A | The sync, the keep decision, the output check and `KeptGraph` are keyed on `command_token` (`incremental.rs:223,259,298-300,328,696`, allocated per `CommandEnvironment`, `command_environment.rs:367,1057`); `command_id` is only passed to `BUILD_ID` and a debug line. Closed as written. The input: **S1-F** |
| S1-B | `put_key` (`diff_awareness.rs:592-606`): equal mapping is a no-op, a directory bound to another key fails, a key's previous directory leaves the inverse map. Closed; p2 and p3 equal the oracle |
| S1-C | A new graph of a first executor goes through `handle_diffs` (`incremental.rs:777-792`), then the environment injection. Closed by reading; no probe exists |
| S2-1 | Panics with Java's exception text (`skyframe_executor.rs:2487`). Closed |
| S2-2 | The eight groups are the fixer's evidence (response, 2026-12-03 proposal); I did not rerun them. The fail-safe is still on in a release binary. Open by decision, not blocking |
| S2-3 | `cfg!(debug_assertions)` only (`incremental.rs:144-150`). Closed |
| S2-4 | `ACTION_CONFLICTS` is a precomputed read through Skyframe; equality by action identity and message. Closed |
| S2-5 | `delete` reaches the evaluator of the current executor through a weak reference, else the kept graph (`incremental.rs:531-541`); `invalidate_repo_directories` deletes the named `REPOSITORY_DIRECTORY` nodes. Closed |

The kept graph unshared after each command: `check_kept_graph_unshared` is called by the
dispatcher before `end_command` (`dispatcher.rs:319-325`); read, not probed.

## Part 3: other threads' evidence, one line each

- 34 nodes not done after a second build: not explained by this review. A dirty node is rebuilt
  only when a requested node reaches it over a recorded edge; the missing edges of the sweep list
  would leave such nodes, but I did not match the 34 to them.
- 575 nodes against 612 after a null build: partly explained by reading: Blaze has no
  BZL_COMPILE nodes (compiled inside `BzlLoadFunction`, `bzl_load.rs:875`) and the per-command
  memos replace nodes Java keeps; the number 37 was not derived.
- MODULE.bazel edit, 5 packages and 12 targets against 1 and 6: not explained. Heap ownership
  does not force it: REPO_DEFINITION and REPOSITORY_DIRECTORY values are not comparable in Java
  either (`J:bazel/repository/RepoDefinitionValue.java:49`), so the extra work starts above them.
- Graph dropped every command with a disk or remote cache: explained, it is the declared
  fail-safe (`incremental.rs:733-761`); its cost in this review's terms is the builtins set per
  command in S2-4.

