# Re-check: the performance commits, the part the first review did not reach

- Date: 2026-12-12, 21:21 to 21:29 MST (`date`). Reviewer: read-only (Fable 5.2), the role of
  `2026-12-12-performance-rest.md`. No code, test, script or baseline edited; no Cargo; no
  subagent; no network request. This file is the only file written in the repository.
- Commit judged: `084c8c44` (checkpoint 57b; code in its parent `dfd40d61`), read from
  `git archive 084c8c44` exported to `~/.cache/blaze/work/review-rest-recheck/src` and from
  `git diff 27a89211 084c8c44 -- <path>`. Line numbers below are at `084c8c44`.
- Java: `~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/`.

## Verdict

**STOP at `084c8c44`.** Blocking: **N-1** (S1).

R-1, R-2 and R-4 are repaired. R-3 is not repaired and does not block on its own. R-5 is done
where the owners say, and open where they say plus `blaze_packages` and `blaze_sky_analysis`.

## The earlier findings

### R-1 (S1), exec-property order: repaired

`crates/blaze_actions/src/actions/action_owner.rs:119-145`: both comparisons (131, 139) are now
`same_entries_in_order` (112-114: same length, `a.iter().eq(b.iter())`), so a map is shared only
with one that iterates identically. Java keeps each owner's own map
(`lib/actions/ActionOwner.java:189`, `lib/analysis/ExecGroupCollection.java:175-180`) and its
order reaches the key (`lib/actions/ActionKeyComputer.java:56`). The PORT note is there (106-111,
116-118). Test `intern_exec_properties_keeps_each_order` (390-402) checks both orders and that
an identical map is still shared; I did not run it (reviewer rule).

Probe (below, step 1): `//:p1` `ba5af201…b781ff` and `//:p2` `36fb13af…828670` on both sides.
At `27a89211` Blaze gave `d81fdfa2…` for `//:p1`.

### R-2 (S2), bounded syscall cache: repaired

`crates/blaze_vfs/src/syscall_cache.rs:375-424`: `LoadingCache` is one `HashMap`, no bound, no
generations; the two caps are gone. It matches `lib/skyframe/DefaultSyscallCache.java:135-146`
(`maximumSize` only when `maxStats`/`maxReaddirs` is set; `grep` finds no caller of
`setMaxStats` or `setMaxReaddirs` outside that file). `clear()` (387-389) replaces the map, as
Java replaces the cache (`:263-266`).

The race: `finish` (417-424) writes `Ready` only when the slot is still the `Computing` entry of
this caller's own `OnceLock` (`Arc::ptr_eq`). After a `clear()` the key is absent, or belongs to
a newer computation, or is already `Ready` from one; in each case nothing is overwritten, and
waiters of the old computation still get the old value. That is Java's behaviour, where a load
still running finishes into the replaced cache. Checked the three interleavings by reading.

What is kept from the new layout (a finished entry holds its value inline) carries a PORT note
(362-365) and changes no answer. The struct's PORT note (434-436) says what is not ported
(bounds, metric exporters). Test `an_entry_stays_until_clear_however_many_paths_follow`
(`crates/blaze_vfs/tests/syscall_cache_test.rs:264-292`) exceeds both old caps and checks the
first answer and the call counts; not run by me.

### R-3 (S2), `CcCompilationContextData::same_as`: not repaired; does not block on its own

`crates/blaze_rules/src/cpp/cc_compilation_context.rs:55-70` is unchanged
(`git diff 27a89211 084c8c44 -- crates/blaze_rules/src/cpp/cc_compilation_context.rs` is empty):
eleven `node_id()` comparisons, no `get_order()`. The masking named in the first report still
holds (same `header_info` `Arc`, same thread, within four creations, two sets sharing one
children array under different orders). It stays S2, open with its owner. `dedup_context_data`
(91) also still has no PORT marker (see R-5).

### R-4 (S2), `ArtifactNestedSetKey`: repaired

The brief said not repaired; root's correction said it is in the commit, and it is
(`crates/blaze_sky_exec/src/keys.rs`, 156 lines changed since `27a89211`). Java:
`lib/collect/nestedset/ArtifactNestedSetKey.java`.

- (a) Equality and hash: `eq` (181-185) and `hash` (190-194) use `children_identity` (148-154):
  the children array's address from `NestedSet::node_id`
  (`crates/blaze_collect/src/nestedset/nested_set.rs:386-391`), or 0 for the empty set. Java
  `:195-205` is identity of the `Object[]`; `EMPTY_CHILDREN` is one array. Both directions of the
  old finding are closed: equal contents in distinct arrays are two keys; one array under two
  orders is one key. The key holds its set, so the address cannot be reused while the key lives.
- `create` (138-145) refuses a singleton with Java's message and accepts the empty set, as
  `children instanceof Object[]` does (`:49-55`). No caller builds the tuple struct directly
  outside `keys.rs` (`grep "ArtifactNestedSetKey("`).
- (b) `get_direct_dep_keys` (160-175): one pass over the children in order, leaf or sub-array,
  as Java `:72-81`.
- (c) `Debug` (196-213) prints `ArtifactNestedSetKey[<length>]@<identity hash stand-in>`, as
  `:207-209`; the PORT note says the hash differs between runs in Java too.
- Tests 585-668 (four) state Java's contract; not run by me.

Left over, S4: the doc comment at 157-158 still says "its direct leaves, then the keys of its
non-leaf children", which the code no longer does.

### R-5 (S2), markers: done in part, as the owners say

Present at `084c8c44`: `intern_target_kind`, `same_entries_in_order`, `intern_exec_properties`,
`create_shared` (`action_owner.rs`), `intern_sorted_execution_info`, `intern_mnemonic`,
`StoredResourceSet` (`spawn_action.rs:197-199, 244, 273`), `ActionOutputs`,
`ActionLookupData::from_parts`, `intern_arg_str`, `intern_var_str`
(`cc_toolchain_variables.rs:280`), `CacheEntry` (`syscall_cache.rs:362`). The wrong marker on
`intern_var_key_schema` is corrected (804-809, see the last section).

Still without a marker:

- The query thread's crates, as announced: in `blaze_rules`, `intern_cpp_execution_info`,
  `intern_cpp_action_name`, `intern_cpp_include_dirs`, `intern_cpp_include_files`
  (`cpp/cpp_compile_action.rs:123-201`), `dedup_context_data`, `split_dir_result`,
  `materialize_path_fragments` (`cpp/cc_compilation_context.rs:78, 91, 146`),
  `intern_struct_str`, `intern_struct_keys` (`cpp/variables.rs:123, 142`),
  `intern_execution_info` (`java/java_compile_action.rs:210`),
  `intern_java_action_environment` (`java/java_compile_action_builder.rs:114`).
- In neither owner's list: `blaze_packages` (`intern_call_stack_str`, `intern_node` in
  `package/call_stack.rs:14, 81`; `CompactLocation` in `target/input_file.rs:23`) and
  `blaze_sky_analysis` (`CpuBoundPermit`, `configured_target_function.rs:131`). Someone has to
  own these.

Not blocking.

## The environment interners (new since the first report)

Files: `crates/blaze_actions/src/actions/action_environment.rs`,
`crates/blaze_actions/src/analysis/actions/spawn_action.rs`. Java:
`lib/actions/ActionEnvironment.java`, `lib/analysis/actions/SpawnAction.java`.

The port itself is faithful:

- Interning points. `ActionEnvironment::create`/`create_shared` (171-193) return `Empty` for two
  empty parts and otherwise intern a `Simple`, as Java `:67-73`. `with_additional_fixed_variables`
  (310-329) returns `self` for empty variables, interns a `Simple` on `Empty`, else a `Compound`,
  as `:143-153`. `SpawnActionBuilder::set_environment` (`spawn_action.rs:1389-1394`) interns the
  map through `ENV_INTERNER` (240-241), as `SpawnAction.java:891-900`;
  `use_default_shell_environment_with` does not intern, as `:969-970`.
  `create_action_environment_shared` (490-528) has Java's three branches (`:584-615`), and the
  fixed environment holds the builder's map instance, as Java passes the `ImmutableMap` on.
  The capped `intern_fixed_action_environment` is gone. The Starlark factory goes through both
  setters (`blaze_analysis/src/starlark/starlark_action_factory.rs:1057-1061`).
- Equality. `IndexMap` and `IndexSet` `==` ignore order, as `ImmutableMap.equals` and
  `ImmutableSet.equals`; `Compound` compares base and variables by value, as `:244-253`. Java's
  one interner for both subclasses is two tables; an equal pair is always of one class, so the
  answers are the same. The hashes (113-137) are sums over entries, so they agree with the
  order-insensitive equality, and the hash used at each `intern` call equals `environment_hash`
  of the same value.
- Which order survives. `WeakInterner::intern` (82-110) returns the live equal instance and
  otherwise stores the new one, under one mutex: the first one created, as Guava's interner.
- No lock is taken when an entry is dropped, so no deadlock from a drop inside `intern`.

Lifetime, the question in the brief: **yes, the difference can be observed across two commands
in one server**, in two ways. One depends on Java's garbage collector (N-2). The other does not,
and is N-1.

## Probes

Workspaces `~/.cache/blaze/work/review-rest-recheck/ws-{oracle,blaze}` (same files), output
roots `ur-oracle` (189 MB) and `ur-blaze` (74 MB) there, outputs in `out/`. Blaze binary
`~/.cache/blaze/work/root-runs/blaze-084c8c4` with `BLAZE_SERVER_MODE=daemon`; oracle
`bazel-9.3.2-linux-x86_64`. Every command: startup `--max_idle_secs=60`, `aquery --jobs=4
--output=text`, under `systemd-run --user --collect --wait -p MemoryMax=12G -p MemorySwapMax=0`.
One server per side at a time, `shutdown` after each series; no server of mine is left. Nothing
was deleted; the two output roots, `src/` (115 MB) and `out/` are still there.

`BUILD.bazel`: `one(name="p1", exec_properties={"zed":"1","alpha":"2"})`, `p2` with the same
entries in the other order, `envs(name="t")`. `defs.bzl`: rule `envs` makes two `run_shell`
actions with `env = _ENV`, `Envf` with `use_default_shell_env = False` and `Envd` with `True`.
`defs.v1.bzl` has `_ENV = {"ZED": "1", "ALPHA": "2", "MID": "3"}`; `defs.v2.bzl` differs in that
one line: `{"ALPHA": "2", "MID": "3", "ZED": "1"}`.

**Series A** (21:24), `aquery //:all`, one server for steps 1 to 3:
step 1 with v1; step 2 after `cp defs.v2.bzl defs.bzl`; step 3 the same with `--define=probe=1`
(the analysis cache is discarded); `shutdown`; step 4 a fresh server, v2, `--define=probe=1`.

| step | action | oracle `ActionKey` | Blaze `ActionKey` |
|---|---|---|---|
| 1 to 4 | `//:p1` Props | `ba5af201…b781ff` | same |
| 1 to 4 | `//:p2` Props | `36fb13af…828670` | same |
| 1 (v1) | Envf / Envd | `032686cc…91773c` / `b9b78955…e47dce` | same |
| 2 (v2, same server) | Envf / Envd | `032686cc…` / `b9b78955…` (unchanged) | `668a13c2…9d3cc4` / `98404edc…a665f8` **differs** |
| 3 (v2, cache discarded) | Envf / Envd | `032686cc…` / `b9b78955…` (unchanged) | `668a13c2…` / `98404edc…` **differs** |
| 4 (v2, fresh server) | Envf / Envd | `668a13c2…` / `98404edc…` | same |

`diff oracle.stepN.stdout blaze.stepN.stdout`: empty for steps 1 and 4, the two key lines (and
the environment lines) for steps 2 and 3.

**Series B** (21:25): as series A steps 1 and 2, with a second rule `keep_envs` (the v1 order,
in `keep.bzl`, never edited) and `keep_envs(name="keep")` in the same `BUILD.bazel`. Files
`out/{oracle,blaze}.keep{1,2}.*`.

| step | action | oracle | Blaze |
|---|---|---|---|
| keep1 | `//:keep` Envf / Envd | `5d69e098…78c008` / `00a964e8…2006c1` | same |
| keep1 | `//:t` Envf / Envd | `032686cc…` / `b9b78955…` | same |
| keep2 | `//:keep` Envf / Envd | unchanged | `7a178a65…ab561e` **differs** / `00a964e8…` |
| keep2 | `//:t` Envf / Envd | unchanged | `668a13c2…` **differs** / `b9b78955…` |

**Series C** (21:27): as series B with `keep` moved to its own package `//k`, so the edit of
`defs.bzl` does not touch it; `aquery "//k:all + //:all"`. Files `out/*.pkg{1,2}.*`. All four
keys are equal on both sides in both steps: `//:t` keeps `032686cc…` / `b9b78955…` after the
edit, on Blaze too. (A first attempt at 21:26 with two expressions failed on both sides with
"unexpected token"; my mistake, rerun correctly.)

## New findings

### S1

**N-1. After an edit that only reorders an action's `env`, in the same server, Blaze's action
keys differ from Bazel's.** Series A step 2 and series B step keep2.

Java keeps the old order, and not by chance. A changed `.bzl` dirties the configured target's
node; `IncrementalInMemoryNodeEntry.markDirty` (`skyframe/IncrementalInMemoryNodeEntry.java:287-300`)
moves the node's value into the dirty state (`lastBuildValue`, `:446-464`), which holds it
until the new value is set. The old value holds its actions, they hold the interned
environment, so when the function runs again the weak interners still have the first instance
and the new action takes its order. The key and the environment order in `aquery` do not change.

Blaze behaves as if nothing held the old environment while the target is analysed again: the
new order is interned. Series C shows the interner itself works across commands when a holder
in an untouched package is alive, so the port in `action_environment.rs` is not what fails; the
old value of the re-analysed target (or the environment its actions held) is gone too early.
Blaze's node entry does keep the last value
(`crates/blaze_skyframe/src/incremental_in_memory_node_entry.rs:480-495`,
`dirty_building_state.rs:180-192`), so the cause is above it. I did not find it: candidates are
that configured targets of a changed package are deleted instead of dirtied, or that the old
value no longer owns its actions. That is for the owners to locate.

Effects on valid input:

- `aquery` prints another `ActionKey` and another order of `Environment:` than Bazel.
- By inference from the key (not probed with a build): Bazel finds the action unchanged and
  does not run it again; Blaze has a new key and runs it again.
- Series B, keep2: `//:keep`, whose `.bzl` was not edited, gets a key (`7a178a65…`) that neither
  Bazel's server nor a fresh Bazel gives it; it took the edited target's new order because both
  targets of the package are analysed again and the edited one was interned first. `Envf` and
  `Envd` went different ways in the same run (`Envd` kept the old key for both targets), which
  fits two targets analysed in parallel with no old instance alive; so the result also depends
  on thread timing, which Java's does not.

At `27a89211` the `False` path had the capped strong interner, which would have kept the old
order here; the difference on that path is new with this commit.

Fix expected: find what releases the old value's environments before the target is analysed
again and keep them as long as Java does; then a test of the form of series A step 2 and
series B (expectations from the oracle: the keys above).

### S2

None new. R-3 and the open part of R-5 stand.

### S3

**N-2. The lifetime of an interner entry after its last holder is gone.** Series A step 3: the
analysis cache is discarded, nothing holds the old environment, and Bazel still gives the old
order, because the collector has not cleared the weak entry yet; a fresh Bazel gives the new
one (step 4). Blaze gives the new one. Java's answer here depends on when the collector runs, so
no fixed answer exists to port, and the PORT note says so
(`action_environment.rs:57-59`). Two remarks: at the pin, with a small heap, the oracle answers
the old order in the next command; and the test
`create_after_the_first_is_released_keeps_its_own_order`
(`crates/blaze_actions/tests/action_environment_interning_test.rs:75-83`) fixes Blaze's choice,
not an oracle result. Its comment should say so. Step 3 in the table differs today partly
because of N-1 (step 2 already lost the order); judge N-2 again after N-1 is repaired.

### S4

- `keys.rs:157-158`: stale doc comment (see R-4).
- `ActionEnvironment::get_fixed_env` for `Simple` (233) clones the whole map on each call,
  including from `add_to` and `resolve`. Layout, not behaviour.

## `MapVariables`: the withdrawn finding

Confirmed that the withdrawal is right. Java's constructor iterates
`ImmutableList.sortedCopyOf(variablesMap.keySet())` (`lib/rules/cpp/CcToolchainVariables.java:935-949`),
so `keyToIndex` and `values` are in name order and insertion order never shows; Rust sorts the
names (`crates/blaze_cc_features/src/cc_toolchain_variables.rs:977-981`, byte order, which is
Java's `String` order for Bazel's internal Latin-1 strings) and stores the values at the same
positions. `intern_var_key_schema` (810-856) is correctly marked as the port of
`MapVariables.keyInterner` (`:918`) with an honest PORT note (804-809): it is strong and cleared
at 4,096 schemas or 16,384 names where Java's is weak. That cannot be observed: two sorted name
arrays with equal content iterate identically, so it does not matter which instance survives,
and `PartialEq` (917-921) is `ptr_eq || ==`, which gives `Objects.equals(keyToIndex, …)` of
`:1004` its answer even for a schema made again after a clear. Parents are compared by
identity, as `:1001`.

## Not read

`blaze_exec`, `blaze_shell` and the sweep thread's crates beyond the marker check of the names
in R-5; the other files of the 136 changed between `27a89211` and `084c8c44`. Tests were not
run. The cause of N-1 was not located.

## Verdict

**STOP at `084c8c44`.** Blocking finding: **N-1** (S1): after an order-only edit of an action's
`env` in a running server, Blaze's action keys differ from Bazel's (series A step 2, series B).
