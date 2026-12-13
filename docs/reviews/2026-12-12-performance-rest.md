# Review: the performance commits, the part the first review did not reach

- Date: 2026-12-12. Reviewer: read-only (Fable 5.2). No code, test, script or baseline edited; no Cargo.
- Commit judged: `27a89211` (checkpoint 57; code in its parent `8e398a20`).
- Commits reviewed: `d52c52e1`, `43a077f9`, `baab60e9`, `c44eaf05`, read as
  `git diff 2e043e0 aad6e198 -- <path>` plus `git diff aad6e198 27a89211 -- <path>`.
- Ruling reviewed against: `docs/decisions.md`, 2026-12-12 17:02 (layout stays; result, observable
  order, error text and error timing are Java's; functions without a Java counterpart carry
  `// PORT: no Java counterpart (performance, <commit>)`).
- Not repeated here: F-1 to F-9 of `2026-12-12-performance-commits.md`; `blaze_skyframe`.

## Verdict

**STOP at `27a89211`.** Blocking: **R-1** (S1).

## Scope read

Whole performance diff of each, against the Java it ports:

- `blaze_sky_exec`: the three one-line changes (`action_rewind_strategy.rs`,
  `skyframe_action_executor.rs`, `tests/rewinding_test.rs`); `src/keys.rs` `ArtifactNestedSetKey`
  with `artifact_function.rs` `compute_artifact_nested_set`.
- `blaze_rules`: `cpp/cpp_compile_action.rs` (all 364 lines), `cpp/cc_compilation_context.rs`,
  `cpp/variables.rs`, `java/java_compile_action.rs`, `java/java_compile_action_builder.rs`,
  `java/java_header_compile_action.rs`, `python/py_builtins.rs`, and the owners' `ordered_map.rs`.
- `blaze_cc_features`: `cc_toolchain_variables.rs`, `cc_toolchain_features.rs`.
- `blaze_cmdline/src/interner.rs`, `blaze_vfs/src/syscall_cache.rs`,
  `blaze_sky_loading/src/actions/file_value.rs`,
  `blaze_sky_analysis/src/configured_target_function.rs` (`CpuBoundPermit`).
- `blaze_actions`: `actions/{action,action_lookup,action_owner,artifact,command_lines}.rs`,
  `analysis/actions/{custom_command_line,spawn_action}.rs`.
- `blaze_analysis`: `configuredtargets/target_value.rs`, `rule/rule_context.rs`,
  `rule/rule_error_consumer.rs`, `starlark/thread_payload.rs`,
  `actions/starlark_map_action_template.rs`.
- `blaze_cquery/src/cquery/starlark_output_formatter_callback.rs`.
- `blaze_packages`: `attribute/{attribute,computed_default,aggregating_attribute_mapper}.rs`,
  `package/{package_piece,target_definition_context}.rs`, `target/{input_file,rule}.rs`,
  `types/type_.rs`, `starlark_defs/provider.rs`, `package/call_stack.rs` (the interner and the
  node construction; the tail of the diff after about line 190 only skimmed).

## Scope not read

- `blaze_packages/src/target/output_file.rs` (2 lines), the tail of `package/call_stack.rs`.
- The owners' changes since `aad6e198` outside the lines the performance commits touched (for
  example `blaze_sky_exec/src/output_checker.rs`, 687 lines; `blaze_packages/src/package/package.rs`).
- Callers were followed only where a finding needed it. `Depset::to_nested_set_cached`,
  `Depset::is_singleton`, `to_build_configuration_info_arc`, `to_actions_env_arc` and
  `intern_arg_str` belong to files the first review read and were taken as given.
- Tests were not run (reviewer rule). One probe was run (below).

## Probe

Workspace `~/.cache/blaze/work/review-perf-rest/ws-{oracle,blaze}` (same files), output roots
`ur-oracle`, `ur-blaze` there, outputs in `out/`. Command on both sides:
`aquery --jobs=4 --output=text //:all`, startup `--max_idle_secs=60`, both servers shut down
after their one command. Blaze binary `~/.cache/blaze/work/root-runs/blaze-27a8921`
(`BLAZE_SERVER_MODE=daemon`), oracle `bazel-9.3.2-linux-x86_64`. `root-suite-5f68157` was
`inactive`. Nothing was deleted; the two output roots (188 MB, 73 MB) are still there.

`BUILD.bazel`: `one(name="p1", exec_properties={"zed":"1","alpha":"2"})`,
`one(name="p2", exec_properties={"alpha":"2","zed":"1"})` (each one `run_shell` action), and a
rule `two` with two `run_shell` actions whose `env` dicts hold the same entries in opposite order.

| action | oracle `ActionKey` | Blaze `ActionKey` |
|---|---|---|
| `//:p1` Props | `ba5af201…b781ff` | `d81fdfa2…c8ab6d` **differs** |
| `//:p2` Props | `36fb13af…828670` | `36fb13af…828670` |
| `//:t` EnvA | `c7295a2c…e63b96` | same |
| `//:t` EnvB | `15ce402a…8aa7e7` | same |

The rest of the two outputs is identical (`diff` shows the one line).

## Findings

### S1

**R-1. `intern_exec_properties` hands one target another target's exec-property order; the action
key is wrong.** `crates/blaze_actions/src/actions/action_owner.rs:106-131` (comparisons at 119
and 127: `**existing == map`, `IndexMap` equality, which ignores order). Added by the performance
commits; not among the three interners of F-5 and not repaired at `27a89211`.
Java: `ActionOwner.getExecProperties` (`actions/ActionOwner.java:189`) returns each owner's own
`ImmutableMap`, built in insertion order (`analysis/ExecGroupCollection.java:175-180`,
`LinkedHashMap` then `ImmutableMap.copyOf`); no interner. Its order reaches the action key:
`actions/ActionKeyComputer.java:56` `fp.addStringMap(getExecProperties())`,
`util/Fingerprint.java:304-312` iterates `entrySet()`.
Input: the probe above. Two targets with the same `exec_properties` entries written in another
order; the one analysed second gets the first one's order, and its `ActionKey` in `aquery`
differs from Bazel's (`//:p1`). The same key goes to the action cache. Which of the two is wrong
depends on analysis order.
Fix expected: compare in order (the owners' `same_entries_in_order`, moved to where
`blaze_actions` can use it), with a test like `intern_cpp_execution_info_keeps_each_order`.

### S2

**R-2. `DefaultSyscallCache` is now bounded; Java's is not.**
`crates/blaze_vfs/src/syscall_cache.rs:367-432` (`BoundedCache`, two generations,
`STAT_CACHE_GEN_CAP = 32_768`, `READDIR_CACHE_GEN_CAP = 16_384`; rotation at line 408).
Java: `skyframe/DefaultSyscallCache.java:137-146` sets `maximumSize` only when `maxStats` or
`maxReaddirs` was set, and nothing in Bazel calls `setMaxStats`/`setMaxReaddirs` (the comment the
commit deleted said exactly that). Effect: after 65,536 distinct stats (32,768 readdirs) an entry
is dropped and the next request reads the filesystem again, so one build can see two answers for
one path where Java gives the first answer until `clear()`; an entry still `Computing` when its
generation is dropped is computed a second time by the next caller (Caffeine loads once per key).
Masked while the tree does not change during a build. The struct still carries
`// Java: … DefaultSyscallCache` and no PORT note says the bound is not Java's.
Fix expected: either no bound, or a ruling plus a `// PORT:` note and a row in `docs/not-ported.md`
or the decisions; this is behaviour, not layout, so it is not covered by ruling (1).

**R-3. `CcCompilationContextData::same_as` ignores the order of the sets.**
`crates/blaze_rules/src/cpp/cc_compilation_context.rs:55-70`, used by `dedup_context_data` (91).
It compares `NestedSet::node_id()` (the children array's identity). A set built from one
transitive member of another order shares that member's array (Java `NestedSet` constructor, one
child), so two contexts that differ only in the order of, say, `includes` compare as the same and
the second gets the first one's `-I` order. Masked: `header_info` must also be the same `Arc` and
both contexts must be created on one thread within four creations; `rules_cc` does not do that.
No Java counterpart (Java builds a `CcCompilationContext` per `StarlarkInfo`).
Fix expected: compare `get_order()` beside each `node_id()`.

**R-4. `ArtifactNestedSetKey` (`crates/blaze_sky_exec/src/keys.rs`): what differs from Java beside
the known equality finding.** The four commits did not touch this file (`git diff 2e043e0
aad6e198` is empty for it); the differences are older.
(a) Known, being repaired: `eq` at 153-157 is `shallow_equals` (order plus element-wise children),
`hash` at 161-165 is `shallow_hash_code`; Java `ArtifactNestedSetKey.java:195-205` is identity of
the `Object[]`. Two directions: distinct arrays with equal direct children are one node in Rust
and two in Java; one array under two `Order`s is two nodes in Rust and one in Java.
(b) `get_direct_dep_keys` (140-149) returns all leaves, then all non-leaves; Java (72-81) keeps
the children's order, interleaved. Masked: `ArtifactNestedSetFunction.java:66-104` puts leaf
errors in `add` and nested ones in `addTransitive` of a stable-order builder, so the first
exception and the whole exception set come out the same; only the order of the dep group changes.
The function carries a `// Java:` marker for code it does not follow.
(c) `Debug` (167-171) prints the set's contents (it flattens the set); Java `toString` (207-209)
prints `ArtifactNestedSetKey[<length>]@<hash>`. Reaches output only where a key is printed; the
`SkyKey:` of `ArtifactNestedSetFunction`'s message is always a leaf key.
Fix expected: with the identity repair, iterate the children once in order for (b), and print
length and identity for (c).

**R-5. Markers.** None of the interners and helpers the commits added carries the PORT marker the
ruling asks for: `intern_cpp_execution_info`, `intern_cpp_action_name`, `intern_cpp_include_dirs`,
`intern_cpp_include_files` (`cpp_compile_action.rs:123-229`), `dedup_context_data`,
`split_dir_result`, `materialize_path_fragments` (`cc_compilation_context.rs`),
`intern_struct_str`, `intern_struct_keys` (`cpp/variables.rs:123,142`), `intern_execution_info`
(`java_compile_action.rs:210`), `intern_java_action_environment`
(`java_compile_action_builder.rs:114`), `intern_var_str` (`cc_toolchain_variables.rs:280`),
`intern_target_kind`, `intern_exec_properties` (`action_owner.rs:87,106`),
`intern_sorted_execution_info`, `intern_fixed_action_environment`, `intern_mnemonic`,
`StoredResourceSet` (`spawn_action.rs:197-300`), `BoundedCache` (`syscall_cache.rs:367`),
`intern_call_stack_str`, `intern_node` (`package/call_stack.rs`), `CompactLocation`
(`target/input_file.rs`), `ActionOutputs` (`actions/action.rs`), `ActionLookupData::from_parts`.
One wrong marker: `intern_var_key_schema` (`cc_toolchain_variables.rs:805`) sits directly under
`// Java: …CcToolchainVariables.java:917 CcToolchainVariables.MapVariables`, which belongs to the
struct `MapVariables` two blocks below.

### S3

None.

### S4

`ActionOwner::create_shared` has no `// Java:` or PORT line; `intern_exec_properties` and its
neighbours use a linear scan under a lock (128 entries), fine as layout.

## Checked and found to hold

- `CppCompileAction`: the move of the execution-time fields into `exec_state` and of the rare
  fields into `optional` keeps every read and write, the `NullPointerException` panics and their
  texts; `set_modules_without_include_scanning` writes the same two values. The execution-info
  interner compares in order since the F-5 repair; the name, include-dir and include-file
  interners key by ordered, exact equality.
- `CcCompilationContext`: the include-dir errors still surface at the getter with the same text
  (`IllegalStateException: …`), which is where Java computes them
  (`CcCompilationContext.java:82-141`); `PathFragment` creation moved to the getter, as in Java.
- `variables.rs` `ConvertedStructure`: keys in field order, lookup by name, same result.
- `CcToolchainVariables.MapVariables`: sorted keys plus binary search with the same comparison;
  schema interned by the ordered key list; equality unchanged.
- Java rules: both interners compare in order at `27a89211`; the environment interner's key
  (configuration checksum, the UTF-8 map in order) determines the value.
- `intern_fixed_action_environment` (`spawn_action.rs:237-268`) compares `IndexMap`s without
  order, and that matches Java here: `ActionEnvironment.create` interns
  (`actions/ActionEnvironment.java:67-73`) and `ImmutableMap.equals` ignores order. The probe's
  `EnvA`/`EnvB` keys are equal on both sides. `intern_sorted_execution_info` keys a sorted map
  (Java `SpawnAction.java:103,155` interns the same sorted map).
- `WeakInterner`: bucket by the full 64-bit hash, equality decides, dead entries replaced; the
  hash is seeded with a constant (`blaze_util::fast_hash_one`) and is not used for any order.
- `CpuBoundPermit`: the two flags became two bits of one atomic; the pre-fetch, post-fetch and
  drop transitions are the old ones, all three run on the computing thread, and the key logged is
  the same key. No new lock, no change in the order of acquire and release, so no new way to
  deadlock and no change to event or error order.
- `FileValue`: boxing only; every accessor, constructor branch and `toString` text unchanged.
- `Artifact`: the generating action key packed as (set, shareable, index) beside `owner_key` is
  lossless because Java requires `generatingActionKey.getActionLookupKey().equals(owner)`
  (`Artifact.java`, `setGeneratingActionKey`); `owners_equal` gives the old answers.
- `AbstractAction` outputs: same duplicate-free insertion order, same empty-outputs error.
- `CommandLines` and `CustomCommandLine`: the new `Obj` variants expand to the same strings and
  take the same branches (`path_mapper` for artifacts and path fragments, `previous_flag` for
  strings).
- `StarlarkTarget`: `DefaultInfo in target` is always true and indexing by it always yields a
  value, as `AbstractConfiguredTarget.get` does.
- `blaze_packages`: `Attribute` behind an `Arc` with value equality kept; computed-default
  dependencies still sorted (in the template's constructor, Java `Attribute.java:1389`);
  `CompactLocation` round-trips file, line and column; list conversion reports the same error for
  the same element; call-stack nodes interned by name, file, line, column and the identity of a
  live `next`.
- `blaze_cquery`: key accessors only.
