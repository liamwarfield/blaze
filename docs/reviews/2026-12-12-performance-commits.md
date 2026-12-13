# Review: the four performance commits, everything outside the engine

- Date: 2026-12-12. Reviewer role: read-only reviewer (Fable 5.2), medium effort.
- Commit read: `aad6e198` (code of `d52c52e1`, `43a077f9`, `baab60e9`, `c44eaf05` over base
  `5416a39b`). Committed content only (`git show aad6e198:<path>`, `git diff 5416a39b aad6e198`);
  the working tree was not read.
- Scope: every changed file except `crates/blaze_skyframe/**`.
- No Cargo was run, no code was edited. Nothing here was measured; every finding is from reading.
- Ruling applied: `docs/decisions.md`, 2026-12-12 17:02 (layout stays; behaviour is still Java's).

**Verdict: STOP**, bound to `aad6e198`. Blocking: F-1 (S1), F-2, F-3, F-4 (S2).

Java paths are relative to `src/main/java/com/google/devtools/build/lib/` at the pin unless they
start with `net/`.

## What was read

Read in full (diff and the committed file around it), against the Java named:

| Area | Rust | Java |
|---|---|---|
| NestedSet | `blaze_collect/src/nestedset/{nested_set,digest_map,nested_set_fingerprint_cache}.rs` | `collect/nestedset/NestedSet.java:168-262, 582-640` |
| Starlark depset | `blaze_starlark/src/depset.rs` | `NestedSet.java:181-262`, `Depset.java` |
| Args | `blaze_actions/src/analysis/starlark/args.rs`, `starlark_custom_command_line.rs` (ArgValue, StarlarkObject) | `analysis/starlark/Args.java`, `StarlarkActionFactory.java:695` |
| Action factory | `blaze_analysis/src/starlark/starlark_action_factory.rs` | same |
| struct / providers | `blaze_starlark/src/structs.rs`, `blaze_analysis/src/provider_map.rs`, `providers/output_group_info.rs` | `packages/StructImpl.java:97-118`, `StarlarkInfoNoSchema.java` |
| `ctx.files` | `blaze_analysis/src/starlark/starlark_attributes_collection.rs` | `analysis/starlark/StarlarkAttributesCollection.java:403-460` |
| Transitions | `blaze_analysis/src/config/{starlark_transition,transitions}.rs`, `blaze_sky_analysis/src/producers/{transition_applier,target_and_configuration_producer}.rs`, `toolchains/platform_keys.rs` | `analysis/config/StarlarkTransitionCache.java:49-230`, `ComposingTransitionFactory.java:169` |
| Platform mapping | `blaze_build_config/src/{skyframe,build_options,build_configuration_key_producer}.rs` | `skyframe/config/PlatformMappingValue.java:55-117`, `analysis/config/BuildOptions.java:273-286` |
| BUILD evaluation | `blaze_starlark/src/eval.rs`, `blaze_packages/src/build/package_factory.rs`, `blaze_sky_loading/src/{package_function,starlark_builtins}.rs` | `PackageFunction.java:1068, 1400` |
| Package | `blaze_packages/src/package/package.rs`, `target/rule_or_macro_instance.rs` | `packages/Package.java`, `RuleOrMacroInstance.java:405-440` |
| Conflicts | `blaze_sky_top/src/{artifact_conflict_finder,skyframe_build_view,skyframe_executor}.rs` | `skyframe/ArtifactConflictFinder.java:61-160`, `actions/MapBasedActionGraph.java:46`, `actions/Actions.java:320` |
| Memory limiter | `blaze_sky_top/src/high_water_mark_limiter.rs` | `skyframe/HighWaterMarkLimiter.java:43-124` |
| Process | `Cargo.toml`, `blaze/src/main.rs`, `blaze_runtime/src/runtime.rs`, `blaze_util/src/lib.rs`, `blaze_util/src/profiler/json_trace_file_writer.rs` | `server/GrpcServerImpl.java:539-665` |
| Small caches | `blaze_analysis/src/rule/{artifact_roots,config_util,action_environments,depsets}.rs`, `blaze_events/src/location.rs`, `blaze_starlark/src/{error,env}.rs`, `blaze_query/src/query/label_visitor.rs`, `configuredtargets/mod.rs` (implicit deps) | as cited in the findings |
| Tests | all eight test files the commits touch (list below) | |

Skimmed for the same kinds of change only: `blaze_rules/src/cpp/{cc_compilation_context,
cpp_compile_action,variables}.rs`, `blaze_rules/src/java/*`. Not read: see the last section.

## Findings

### S1

**F-1. `ctx.files` is no longer a struct to anything but itself.**
`starlark_attributes_collection.rs` (`LazyFilesStruct`, `ImmutableLazyFilesStruct`, new in
`d52c52e1`; `files_object: heap.alloc(LazyFilesStruct::new(..))`). Java keeps an ordinary struct
and makes only the lists lazy: `StarlarkAttributesCollection.java:403-406`
(`filesBuilder.put(skyname, files.isEmpty() ? StarlarkList.empty() :
StarlarkList.lazyImmutable(files::toList))`) and `:460` (`StarlarkInfoWithMessage
.createWithCustomMessage(StructProvider.STRUCT, filesBuilder, ...)`). The port made a new value
type of Starlark type `"struct"` that is not a `StarlarkInfo`. Every place that recognises a
struct by `StarlarkInfo::from_value` now misses it:

- `blaze_starlark/src/structs.rs`, `StarlarkInfoGen::equals`: `StarlarkInfo::from_value(other)`
  is `None` for a `LazyFilesStruct`, so the result is `false`. `LazyFilesStruct::equals` on the
  other hand compares field by field with a `StarlarkInfo` (`files_struct_equals`) and gives
  `true`. Java `StructImpl.equals` (`packages/StructImpl.java:97-118`) is symmetric.
- `StarlarkInfoGen::add` returns `None` for a right operand that is not a `StarlarkInfo`; the
  lazy type defines `add` but no `radd`.
- `blaze_analysis/src/info.rs:56,75` (`is_info`, the `"structure"` matcher of the builtins'
  parameter table): `false` for `ctx.files`; Java's value is a `StructImpl`, so `Info` and
  `Structure`.

Input (valid, and it worked at the base, where `files_object` was `alloc_struct(..)`):

```starlark
def _impl(ctx):
    s = struct(**{k: getattr(ctx.files, k) for k in dir(ctx.files)})
    if ctx.files != s: fail("a")     # Java: equal.  Blaze: equal.
    if s != ctx.files: fail("b")     # Java: equal.  Blaze: fails with "b".
    t = struct(x = 1) + ctx.files    # Java: a struct. Blaze: unsupported binary operation.
```

Fix direction (layout kept): keep the value a `StarlarkInfo` and put the laziness in the list
values, as Java does, or teach `StarlarkInfoGen::equals`/`add` and `info.rs` the lazy type.
A run that decides it: the rule above under the oracle and under Blaze.

### S2

**F-2. Prefix-conflict lookup names an action that never registered the artifact.**
`artifact_conflict_finder.rs:365-380`: the generating action of a prefix-conflicting artifact is
found by scanning all actions for the first one that lists the artifact among its outputs. Java
asks the graph (`Actions.findArtifactPrefixConflicts(actionGraph, artifacts)`,
`ArtifactConflictFinder.java:79`; `MapBasedActionGraph.getGeneratingAction`), which holds only
actions that were registered for that output. `MapBasedActionGraph.registerAction` (`:46`) stops
at the first conflicting output, so an action that lost a conflict on output `o1` never
registers its later output `o2`.
Scenario: Z owns `o1`; A (outputs `o1`, `o2`) conflicts with Z on `o1` and is recorded bad; B
then registers `o2`; C declares `o2/x`. Java reports the prefix conflict for B and C. Blaze's
scan returns A for `o2` (A comes before B): A's output-conflict exception is overwritten by the
prefix exception, and B is not in the conflict map, so with `--keep_going` B is executed.
Masked today by needing an action that is in an output conflict and also shares another output
that is in a prefix conflict.
Related, S4: the `PORT:` note at `:178-181` ("registers the values one after the other, in the
order of the traversal") is no longer true above 4,096 outputs (rayon over 128 shards), and the
traversal itself is now racy in order (`skyframe_build_view.rs`, `mark_seen`). Both are within
Java's own nondeterminism (`Executors.newFixedThreadPool`, `ArtifactConflictFinder.java:103`),
so no finding on which action is named first; only the note is wrong.

**F-3. `HighWaterMarkLimiter` is not the Java class, ignores the user's flags, and is marked as
a port.** `high_water_mark_limiter.rs` against `skyframe/HighWaterMarkLimiter.java:43-124`.

- The only call site passes `MemoryPressureOptions::default()`
  (`skyframe_build_view.rs:229-232`), not the command's options. Java reads
  `options.skyframeHighWaterMarkMemoryThreshold` and the two `...DropsPerInvocation` values of
  the invocation (`:52-60, 64`). `--skyframe_high_water_mark_threshold=100` (off) or any other
  value has no effect in Blaze.
- Trigger: Java reacts to `MemoryPressureEvent` (tenured space after a GC, `:63`); Blaze polls
  RSS against `MemTotal`/cgroup `memory.max` every second with a five-second minimum gap. The
  thresholds mean different things. `fullGcDropsRemaining` and `populateStats` (`:117`) have no
  counterpart and no `unported!`.
- The log line written to `java.log` is invented: "Dropping unnecessary temporary state in
  response to memory pressure. actual=.. threshold=.. dropsRemaining=.." Java's two lines are
  "... in response to minor GC and memory pressure. actual=%s threshold=%s
  minorGcDropsRemaining=%d" and the full-GC form (`:79-93`).
- The drop also clears `NativeSetMemo` (`blaze_analysis/src/rule/depsets.rs`,
  `clear_native_set_memo`) while analysis is running. That memo is what makes one `NestedSet`
  convert to one depset node (module comment of `depsets.rs`; `Depset.java:207`). After a drop
  in the middle of analysis, a later conversion of the same `NestedSet` gives a second node:
  `dep_a.files == dep_b.files` is then `False` where Java says `True`, and
  `depset(transitive = [d1, d2])` keeps both where Java dedups by array identity
  (`NestedSet.java:233-246`), which changes the set's structure and with it fingerprints and
  aquery. Provisional as to reachability: root can decide it with a small `memory.max` and a
  rule that compares the `files` of one dependency reached twice.
- `// Java:` markers `HighWaterMarkLimiter.java:52 <init>` and `:97 handle` sit on code that
  does not follow those methods.

Masked today by: default flags, memory far below 85 % of RAM in the corpus, `java.log` not
compared. The unconditional drop after analysis (`skyframe_build_view.rs:258-262`) is fine as
far as read: nothing converts a `NestedSet` to a depset after it.

**F-4. `Location::bazel_position_arc`: the key is coarser than the value.**
`blaze_starlark/src/error.rs`, process-wide `CACHE: HashMap<(CodeMapId, Span), Arc<Location>>`,
checked on a hit only by file name. `CodeMapId` is the address of the code map
(`third_party/starlark-rust/starlark_syntax/src/codemap.rs:197, 336-343`). The line and column
depend on the file's contents. In a server: build 1 loads `foo.bzl`; the file is edited (a line
added above a call); build 2 parses it again; the old code map is freed with its module and the
new one can get the same address. A call at the same byte span then gets the cached `Location`
of build 1: the creation location of a struct or provider instance, and the location passed to
`Args` (`args.rs`, `caller`), carry the old line. Java has no cache here
(`net/starlark/java/eval/StarlarkThread.java` `getCallerLocation`). The cache is never cleared
between commands (only when it reaches 16,384 entries).
Masked today by needing the allocator to reuse the address. Fix direction: key by something that
dies with the code map (hold the `CodeMap` in the entry), or keep the cache per file.
The thread-local `OPERATOR_OFFSET_CACHE` in the same file compares the text and is correct.

**F-5 (provisional). Interning by an order-insensitive equality.**
`IndexMap == IndexMap` ignores order. Three interners return the first-seen map for a later map
with the same entries in another order: `intern_cpp_execution_info`
(`blaze_rules/src/cpp/cpp_compile_action.rs`), `intern_java_action_environment` (compares
`utf8_environment`, `blaze_rules/src/java/java_compile_action_builder.rs`), and the Java
execution-info interner beside it. Java's `ImmutableMap` keeps each action's own insertion
order. Masked today because every call site builds its map in one fixed order. Whether an order
could reach an output (aquery `ExecutionInfo`, the spawn's execution info) was not followed to
the end; root can decide by reading the two consumers. `intern_implicit_deps`
(`configuredtargets/mod.rs:113`) keys by an ordered `Vec` and is correct.

### S3

**F-6. `PlatformMappingValue.clearMappingCache` has no caller.** The cache is now ported
(`blaze_build_config/src/skyframe.rs`, `mapping_cache`, keyed by the options checksum, which is
`BuildOptions.equals`, `BuildOptions.java:273-281`; lifetime is the value's, as Java
`PlatformMappingValue.java:55,74`). Java clears it from
`SkyframeExecutor.clearPlatformMappingCache` (`SkyframeExecutor.java:2458-2466`). The former
`PORT: skipped` note was removed and the call site is neither ported nor marked. Memory only.

### S4

- F-7. `artifact_conflict_finder.rs:178-181`: stale `PORT:` note (see F-2).
- F-8. `JsonTraceFileWriter`: with the former channel a send to a dead writer thread returned an
  error that was ignored; `BoundedTraceQueue::send` blocks once a million events are queued if
  the writer thread died by panic. Order and loss are otherwise unchanged (FIFO, blocking when
  full, poison pill last; `profiler/JsonTraceFileWriter.java:89, 237`).
- F-9. `to_nested_set_with_memo` (`depset.rs`) and `ArgDepsetMemo` (`args.rs`) say the memo is
  safe because nodes "live for the lifetime of the memo". That holds only because every entry's
  elements own or are pinned with their heap; the comment should say so (see question 2 below).

## Answers to the questions

1. **Order.** No finding beyond F-5. `SortedTargetMap` sorts by name with `str` order as the
   `BTreeMap` did. `TransitiveInfoProviderMap` and `OutputGroups` keep insertion order; native
   providers are still found by their concrete type (`add_native` keys by `TypeId::of::<P>()`,
   the flat entry recovers it from `as_any()`). `PackageArgs` and transitive loads are interned
   by full equality. `AttributeContainer::freeze` omits exactly what Java omits
   (`RuleOrMacroInstance.java:416-428`). `get_package_roots` still sorts. Foldhash maps that
   were read (`to_nested_set` memo, conflict shards, seen shards, field-name and schema
   interners) are not iterated into an output, except the conflict finder's
   `into_keys()`, which is sorted by exec path afterwards and deduplicated by
   `OwnerlessArtifactWrapper`; ties are only between artifacts of one exec path, where Java is
   thread-order dependent too.
2. **Depsets.** `to_list` for all four orders, the dedup rule, depth and equality are unchanged;
   `from_direct_and_transitive` now follows `NestedSet.java:216-246` more closely (hashed
   `CompactHashSet` semantics, `hoisted` created only when needed). `ThinChildren` and
   `ThinDepsetArray` keep array identity. The fingerprint cache keys by the same identity and
   keeps the array alive. A cached set cannot be of another order: both caches are per depset
   node and the node carries its order. `NestedSetCache` is keyed by element type; the only
   `ArgValue` user converts primitive element types with one pure function
   (`ArgValue::try_from_pure_value`), frozen or not, so two callers cannot store different
   sets. `ArgDepsetMemo` is a per-command arena slot; an entry's elements are
   `ArgValue::Starlark(owner.map(..))`, so the heaps of its key stay alive while the entry
   exists and an address cannot be reused under it. `StarlarkObject::hash`: 0 is "not
   computed", the stored value is hash + 1.
3. **Laziness.** F-1. `StarlarkInfo` hash memo: only when `is_frozen`, 0 mapped to 1, errors not
   stored. Pointer-equality fast path is Java's `this == other` (`StructImpl.java:104`). Field
   order is still `String.compareTo` order (`java_string_compare`; the ASCII fast path agrees
   with UTF-16 order). `try_build_pure_args` builds at registration, which is when Java calls
   `args.build` (`StarlarkActionFactory.java:695`). `CcCompilationContext` include dirs are lazy
   in Java too, and the error is still raised at the getter.
4. **Caches.** F-4, F-5, F-6. The others hold: `StarlarkTransitionCache` key (transition
   identity, options checksum, MD5 of the details' Debug form; `StarlarkTransitionCache.java:
   192-230`), interned options by checksum and equality, `clear()` clears the intern table;
   `build_settings_cache_key` is the visited definitions in order, which is all the value
   depends on besides `--flag_alias` (Java's own assumption, `:59-60`); `apply_arc` no-op
   conditions equal the `patch` arms; `to_actions_root` (the entry holds the file system it is
   keyed by); `to_build_configuration_info_arc` (keyed by the configuration checksum); prelude
   globals (the entry holds the prelude heap; the env address is a field of the value);
   builtins umbrella (owned by the value); `LabelVisitor` target cache (one visitation, successes
   only; whether a repeated `get_target` replays package events in the engine was not checked).
5. **BUILD files.** No finding. At the base the frozen module was already dropped on return
   (`Ok(_module) => Ok(())`), so nothing could rely on its heap. The only loss is a freeze error
   of a BUILD module, which Java does not have. The umbrella of a package's module heaps is
   interned per command but owned by the package (`DeclarationsInner.module_heaps`), so a
   package kept across commands keeps its heaps.
6. **Parallelism.** F-2. Rayon's global pool stands in for `NUM_JOBS`
   (`ArtifactConflictFinder.java:103`) and the fork-join pool of
   `SkyframeExecutor.collectActionLookupValuesInBuild`; neither is sized by `--jobs` in Java.
   Counts in `ActionLookupValuesTraversal::merge` are sums.
7. **Process.** F-3, F-8. The fast exit forgets `runtime` and `dispatcher` only after
   `runtime.shutdown()` and `dispatcher.shutdown()` on the single path of the in-process server
   (`runtime.rs:934-939`), error results included. Not decided by reading: whether a `Drop`
   that used to run there flushes or stops something (a buffered log, a persistent worker).
   Run for root: one build with `--profile`, a BEP file, `--execution_log_json_file` and a
   persistent worker, compare the files and the surviving processes with the flag off.
   `trim_allocator` is memory only.
8. **Rules.** No `unported!` removed (counts per file equal before and after). No test deleted,
   ignored or weakened. One `#[ignore]` removed with its port
   (`call_stack.rs`, `shares_common_tail`). No protected path touched by the four commits.
   Marker mismatches: F-3, F-7.

Test files touched, all of them adaptations to changed signatures with unchanged assertions:
`blaze_actions/tests/artifact_test.rs` (one deref), `blaze_cc_features/tests/
cc_toolchain_features_test.rs` and `tests/common/mod.rs` (`Box::new` around values),
`blaze_packages/tests/package_builder_test.rs` (`&str` keys), `blaze_sky_exec/tests/
rewinding_test.rs` (one borrow), `blaze_sky_loading/src/tests/file_function_test.rs` (tuple
variants), `.../lazy_existing_rules_oracle_test.rs` (`str::to_owned`),
`blaze_sky_top/src/tests/starlark_rule_context_test.rs` (match through `Arc<ProviderKey>`).
New tests: `skyframe.rs` (1), `structs.rs` (2), `high_water_mark_limiter.rs` (2).

## Not reached

Not read, or only their headers: `blaze_actions/src/actions/{action,action_lookup,action_owner,
artifact,command_lines}.rs`, `analysis/actions/{custom_command_line,spawn_action}.rs`;
`blaze_analysis/src/{configuredtargets/target_value,rule/rule_context,
rule/rule_error_consumer,starlark/thread_payload,actions/starlark_map_action_template}.rs`;
`blaze_cc_features`; `blaze_cmdline/src/interner.rs`; `blaze_cquery`; `blaze_packages/src/
{attribute/*,package/call_stack,package/package_piece,package/target_definition_context,
target/input_file,target/output_file,target/rule,types/type_,starlark_defs/provider}.rs`;
`blaze_rules` beyond the skim; `blaze_sky_analysis/src/configured_target_function.rs`
(`CpuBoundPermit`); `blaze_sky_exec`; `blaze_sky_loading/src/actions/file_value.rs`;
`blaze_vfs/src/syscall_cache.rs`. The body of `CppCompileAction` after the struct (364 changed
lines) deserves a read of its own.
