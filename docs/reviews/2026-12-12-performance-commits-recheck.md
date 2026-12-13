# Re-check of the STOP on the performance commits (outside the engine)

- Date: 2026-12-12. Reviewer role: read-only reviewer (Fable 5.2).
- First report: `docs/reviews/2026-12-12-performance-commits.md` (STOP at `aad6e198`).
- Commit read: `27a89211` (code in its parent `8e398a20`), committed content only
  (`git show 27a89211:<path>`, `git diff aad6e198 27a89211 -- <path>`). The working tree was not
  read. No Cargo, no edits other than this file.
- Java paths are relative to `src/main/java/com/google/devtools/build/lib/` at the pin.

**Verdict: STOP**, bound to `27a89211`. Blocking: N-1 (S1). F-1 to F-9 are repaired.

## What was read, what was not

Read: the diff of the files named by F-1 to F-9 and the three additions, with the committed
file around each change: `blaze_starlark/src/{structs,depset,error}.rs`,
`blaze_analysis/src/{info.rs, starlark/starlark_attributes_collection.rs,
starlark/starlark_rule_configured_target_util.rs, rule/depsets.rs}`,
`blaze_actions/src/analysis/starlark/args.rs`, `blaze_sky_top/src/{artifact_conflict_finder,
high_water_mark_limiter,skyframe_build_view,skyframe_executor}.rs`,
`blaze_util/src/profiler/json_trace_file_writer.rs`, `blaze_rules/src/{ordered_map.rs,
cpp/cpp_compile_action.rs, java/java_compile_action.rs, java/java_compile_action_builder.rs}`,
`blaze_build_config/src/skyframe.rs`, `blaze/src/main.rs`, `blaze_runtime/src/{runtime.rs,
dispatcher.rs, commands/query.rs}` (the exit and the after-command guard only), and
`docs/decisions.md` 2026-12-12 16:50 to 18:38.

Not read: the rest of the 444-file diff (work unrelated to the findings), the "Not reached"
list of the first report, `blaze_skyframe`. No test was run; test names below are from reading.
The list of `Drop` types skipped at the fast exit (sweep thread) was not re-derived; the exit
was judged by one probe instead. The order of `AfterCommand` against the modules' `afterCommand`
hooks was read only at the guard and at `dispatcher.rs:1155-1178`, not hook by hook.

Probe (one workspace and one output root per side under
`~/.cache/blaze/work/review-perf-recheck/`, `--jobs=4`, `--max_idle_secs=60`,
`--lockfile_mode=error`, nothing fetched, each server shut down after its case; workspace
`ws-o`/`ws-b`, scripts `run-o.sh`, `run-b.sh`, `run-cq.sh`): a rule with the first report's F-1
input, a build with `--profile`, `--build_event_json_file`, `--execution_log_json_file`, and
three `cquery --output=starlark` expressions. Oracle `bazel-9.3.2`, Blaze `blaze-27a8921`; one
case repeated on `blaze-5611029` and `blaze-aad6e19`.

## The findings of the first report

**F-1 (S1): repaired.** The lazy type stays; a hook makes it the struct Java holds.
`structs.rs:65-107` (`LazyStruct`, `lazy_struct`, `starlark_info_or_materialized`);
`StarlarkInfoGen::equals` asks the lazy value (`structs.rs:590-601`) and `add` materialises it
(`:650`), against `packages/StructImpl.java:97-118` and `StarlarkInfoNoSchema.java:221`.
`files_struct_equals_struct` (`starlark_attributes_collection.rs:178-208`) compares provider,
names and lists, as `StructImpl.equals`. Hashes agree on both sides
(`write_files_struct_hash` against `java_hash_code_fields`, `structs.rs:467-490`: "struct",
name, "list", elements, 0 mapped to 1). `info.rs:51,61,88` (`info_provider_key`, `is_info`,
`"structure"`). Tests that fail on the old code: `starlark_rule_context_test.rs`
`ctx_files_equals_hash_repr_dir_type_json_as_struct`, `struct_plus_ctx_files_duplicate_field`,
`provider_instance_plus_ctx_files`. Probe: the first report's rule (both directions of `==`,
both of `+`, a dict lookup of `ctx.files` under an equal struct key) analyses under both
binaries and prints the same line. The five `#[ignore]`d tests beside it are older faults,
marked honestly (S3, not from these commits).

**F-2 (S2): repaired.** `artifact_conflict_finder.rs:381-390` takes the generating action from
the registration maps (the single map, or the shard `fast_hash_one(wrapper) & 127` that
registration used, `:309-310`), which is `MapBasedActionGraph.getGeneratingAction`
(`actions/MapBasedActionGraph.java:41`); registration still stops at the first conflicting
output (`:249-251`, `:333-334`; Java `:46-60`). Tests that fail on the old scan:
`prefix_conflict_names_registered_generating_action` and `..._parallel` (`:709-761`).

**F-3 (S2): repaired as ruled**, except what N-1 names. The command's options are read
(`skyframe_build_view.rs:231-234`, `skyframe_executor.rs:348`); the comparison is Java's
`actual < threshold` return and the minor-GC budget (`high_water_mark_limiter.rs:117-127`
against `skyframe/HighWaterMarkLimiter.java:63-66, 85-88`); the two markers left
(`:91`, `:101`) sit on `DropDecider`, which does follow those lines, and every other item says
"no Java counterpart"; the log line is marked as the facility's own; the drop in the middle of
analysis clears only the syscall cache (`:141-152`; Java `:96-97`). The owner's correction of
root's ruling is right: Java has no off switch at 100 (`:65`). Tests: `threshold_100_never_drops`,
`low_threshold_drops_at_most_the_budget`, `mid_analysis_drop_keeps_one_depset_per_nested_set`
(the last fails on the old code).

**F-4 (S2): repaired.** `error.rs:47-68`: each entry holds a clone of its `CodeMap`, and
`CodeMapId` is the address of that `Arc`'s data (`starlark_syntax/src/codemap.rs:336-343`), so
the address cannot be reused while the entry exists. Test:
`a_file_parsed_again_gets_its_own_locations` (owner: line 2 against 8 on the old cache). Cost,
memory only: up to 16,384 entries keep their files' source text until the table is cleared.

**F-5 (S2, provisional): repaired.** All three interners compare with
`ordered_map::same_entries_in_order` (`cpp_compile_action.rs:135,143`,
`java_compile_action.rs:217,225`, `java_compile_action_builder.rs:130,141`). Test:
`intern_cpp_execution_info_keeps_each_order`.

**F-6 (S3): repaired.** `skyframe_executor.rs:280-293` against
`skyframe/SkyframeExecutor.java:2458-2466`, called from `notify_command_complete` (`:324`).

**F-7 (S4): repaired** (`artifact_conflict_finder.rs:178-183`). **F-8 (S4): repaired**
(`json_trace_file_writer.rs`, `closed` flag set by a guard on every end of the writer thread;
test `a_send_after_the_writer_ended_does_not_block`). **F-9 (S4): repaired** (`depset.rs:838-847`
states the condition, and the memo now enforces it, see addition 1).

## The three additions

**1. The depset memo pins its owner heaps: sound as read; no finding.**
`depset.rs:788-859`. Entries are written only through `to_nested_set_with_memo`, which pins
`owner` before converting; every node visited is reachable from the root depset; `clear` drops
the entries before the pins. The one caller that passes an owner
(`args.rs:658-666`, `:681-689`) passes the heap of the frozen `Args` value itself, and takes the
memo only for a frozen root (`args.rs:780-782`); the caller whose owner is a new empty heap
passes `None` (`args.rs:845-858`), as do the two unfrozen paths. `snapshot_args` allocates on
the rule's own heap (`args.rs:432-440`), so its frozen copy has the same owner. So an entry
cannot outlive its node, and a live node's address cannot belong to another value. An entry made
under one owner and hit under another holds `ArgValue::Starlark` of the first owner, which that
entry's pin keeps alive. What remains is S4: the condition on `owner` is the caller's promise and
is not checked; it rests on the starlark-rust rule that a frozen heap keeps the heaps it points
into, which `ArgValue::from_frozen_value` relies on already.

**2. The one-process exit: nothing observable found skipped.** The change is in the commit:
`blaze/src/main.rs:131-134` ends in `BlazeRuntime::exit` (`blaze_runtime/src/runtime.rs:418-440`):
SIGKILL of the children, the registered shutdown hooks, a flush of both streams,
`std::process::exit` (atexit handlers run), against `runtime/BlazeRuntime.java:937-942`. The
graph is forgotten only after `runtime.shutdown()` and `dispatcher.shutdown()`
(`runtime.rs:934-939`). Probe: the files written at the end of a build are whole on Blaze
(`--build_event_json_file`: 29 events on both sides, the last one `buildMetrics`; `--profile`
closed with its "Finishing" event and the closing brackets; `--execution_log_json_file`
written). Not probed: a persistent worker (the kill was read, not run).

**3. `notify_command_complete` and `clear_platform_mapping_cache`: faithful as read.**
`skyframe_executor.rs:307-326` has the statements of `SkyframeExecutor.java:1195-1206` in
Java's order. The two no-ops are shown dead with evidence that holds: `ChangedFilesMessage` has
no subscriber under `src/main/java` (its record, a BUILD file and the post only), and the glob
pattern cache does not exist in Blaze. One guard (`commands/query.rs:126-136`, `AfterCommand`),
with the kept graph's statistics reset in `dispatcher.rs:1166-1171` and the event posted once.
The guard runs when the command's executor goes out of scope, which is before
`BlazeRuntime.afterCommand`'s other steps rather than inside it (`BlazeRuntime.java:760`); no
output was found to depend on that, and it was not followed hook by hook.

## New finding

**N-1 (S1). A depset made from a native set before the end of analysis is not equal to the
same set converted afterwards.**

- Rust: `blaze_sky_top/src/skyframe_build_view.rs:263-265` calls
  `drop_temporary_state_after_analysis` (`high_water_mark_limiter.rs:159-163`), which clears
  the memo of native sets (`blaze_analysis/src/rule/depsets.rs:68-73`). That memo is what makes
  one `NestedSet` one depset node (`depsets.rs:8-13`); depset equality is identity of the
  children array (`blaze_starlark/src/depset.rs:1051-1062`). After the clear, a conversion of a
  set already converted during analysis gives a second node.
- Java: `Depset.equals` is `set.equals(other.set)` (`collect/nestedset/Depset.java:559-560`),
  and a `Depset` made again from the same `NestedSet` wraps the same children
  (`Depset.java:180`), so the two are equal whenever they are made.
- The first report took this clear to be safe ("nothing converts a `NestedSet` to a depset
  after it"). `cquery --output=starlark` does: `providers(target)` runs after analysis.
- Input (in `~/.cache/blaze/work/review-perf-recheck/ws-b`):

  ```starlark
  MyInfo = provider(fields = ["f"])
  def _fwd_impl(ctx):
      f = ctx.attr.dep[DefaultInfo].files
      return [DefaultInfo(files = f), MyInfo(f = f)]
  fwd = rule(implementation = _fwd_impl, attrs = {"dep": attr.label(allow_files = True)})
  # BUILD: filegroup(name = "fg", srcs = ["a.txt", "b.txt"]); fwd(name = "fw", dep = ":fg")
  ```

  `cquery //:fw --output=starlark --starlark:expr='providers(target)["DefaultInfo"].files ==
  providers(target)["//:r.bzl%MyInfo"].f'`: oracle `True`; `blaze-27a8921` `False`;
  `blaze-aad6e19` `False`; `blaze-5611029` (2026-12-03, before the performance commits) `True`.
  The same on `//:fw2` (`fwd` of `:fw`): oracle `True`, Blaze `False`. Two conversions that are
  both after analysis agree (`//:fg`, `DefaultInfo.files == DefaultInfo.files`: `True` on both).
- Attribution: by reading plus the three binaries. 86 commits lie between `5611029` and the
  base of the performance commits, so the binaries alone do not single out the clear; the code
  path does. A binary with the two `clear_*` lines at `high_water_mark_limiter.rs:160-161`
  removed decides it.
- The memo of `Args` depsets cleared on the same line carries the other direction (one depset,
  one `NestedSet`) for non-primitive depsets; no output was found that reads that identity after
  analysis, so it is not part of this finding, but the same reasoning should be checked by the
  owner (aquery numbers sets by node identity).
- Fix expected: do not clear the native-set memo before the command ends (it is already a
  per-command arena slot, `depsets.rs:53-55`), or make the conversion return the node the set
  was first given, by keeping it with the set rather than in a table. Then the three cquery
  cases above as an oracle-backed test.

S4, no action required for the verdict: the unchecked `owner` condition of addition 1; the
location cache of F-4 keeps source text for the life of the process.

## Verdict

**STOP**, bound to `27a89211`. Blocking: N-1. F-1 to F-9: repaired. Additions 1 to 3: no
blocking finding.
