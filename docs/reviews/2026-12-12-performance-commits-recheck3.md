# Third re-check of the STOP on the performance commits: N-1b (depset identity in a kept graph)

- Date: 2026-12-12, 23:44 to 23:55 MST (`date`). Reviewer role: read-only depset reviewer
  (Fable 5.2), the role of `docs/reviews/2026-12-12-performance-commits-recheck2.md` (STOP at
  `084c8c44`, blocking N-1b).
- Commit read: `b8fa4226` (code in its parent `b69fadde`), by `git show b8fa4226:<path>` and
  `git diff 084c8c44 b8fa4226 -- <path>`. The working tree was not read. No Cargo, no test run,
  no edit other than this file.
- **No probe was run.** The oracle comparison `root-guard-b8fa422` was `active` for the whole
  review (started 23:46, time limit 03:46), so the brief forbade starting bazel or blaze.
  Everything below is by reading. The two new findings name the probe that decides them.
- Java paths are relative to `src/main/java/com/google/devtools/build/lib/` at the pin.

**Verdict: STOP**, bound to `b8fa4226`. Blocking: N-4 (S1, by reading, not probed). N-1b as
reported is repaired; N-3 is repaired; N-2 is open as ruled (S2, masked, written at the memo).

## State of the earlier findings

**N-1b (S1): repaired, by reading.**

- The native-set memo is no longer a per-command slot. It is a process-wide table
  (`blaze_analysis/src/rule/depsets.rs:68-83`) keyed by `(TypeId, NestedSet::node_id)`, whose
  entry holds the depset's `FrozenValue` and a `WeakFrozenHeapRef` to the heap it lives on
  (`:48-64`). `end_command`, `clean`, `--discard_analysis_cache` and
  `--nokeep_state_after_build` do not touch it; nothing clears it.
- Kept provider, later command: the rule's frozen module took the depset by
  `depset_value` (`:254-256`, `access_owned_frozen_value`), so the kept configured target holds
  the depset's heap; the entry upgrades (`:57-61`) and the later conversion returns the same
  node. So `==`, dict key (hash is the same node identity, `blaze_starlark/src/depset.rs:1079`)
  and transitive dedup agree with command 1 for as long as anything can still hold the first
  node. This is the lifetime Java's `Depset.of(set)` gives (Depset.java:180, :554-560).
- Nothing is kept alive by the table: an entry holds a `Weak` and a raw value only. The depset
  holds the set it was made from (`FrozenDepset::new_frozen_wrapping`, `:219-225`), the heap
  holds the depset, the holders hold the heap. When the graph is dropped the heaps go, then the
  sets. Dead entries stay until the next sweep (`prune_if_due`, `:86-93`: at 1024 entries, then
  at twice the live count); each costs one map entry and the heap's empty `Arc` block. Bounded,
  and no sweep happens without an insertion (S4, noted only).
- Reuse of a freed set's address: not possible while an entry can answer. The key's node is
  freed only after the depset's heap is freed (the depset holds a clone of the set), and
  `Weak::upgrade` fails from the moment the strong count is zero, which is before the heap's
  contents (and so the set) are dropped. A later set at the same address finds a dead entry,
  converts, and `insert` replaces it (`:140-150`).
- Patch 0097 (`third_party/starlark-rust/starlark/src/values/layout/heap/heap_type.rs:823-851`):
  `Weak` of the heap's `Arc`, `upgrade`, `is_alive` by strong count. Sound. The `None` case
  (static or empty heap, "always alive") cannot be reached from the table: a memo miss always
  allocates the root depset on the new heap, so `into_ref` (`:1001`) never gives the empty ref.
- Unowned values: every caller of `artifacts_to_depset` / `strings_to_depset` /
  `nested_set_to_depset` (43 sites in `blaze_analysis` and `blaze_rules`) either keeps the
  `OwnedFrozenValue`, attaches it to a heap with `depset_value`, or goes through
  `depset_value_in_command` (`:263-271`; two callers, `default_info.rs:169`,
  `output_group_info.rs:378`), which keeps the heap in a per-command slot. No site relied on the
  old memo's strong reference. That slot keeps a set alive to the end of the command only.
- Lock: the conversion closure runs under the table's lock; no closure converts another set
  (checked all `nested_set_to_depset` callers), so no re-entry. Upgraded references are dropped
  after the lock (`:151-155`).
- `OutputGroupInfo.write_hash` now hashes the group's set node (`output_group_info.rs:499-503`),
  which is the key of the depset `equals` compares (`:464-470`): consistent with
  StructImpl.java:122 over Depset.java:554.
- Tests, read not run: `crates/blaze_buildtool_testing/tests/depset_identity_after_analysis_test.rs`
  (the task names `blaze_sky_top/src/tests/`; the file at the commit is here).
  `kept_graph_depset_equals_depset_of_a_later_command` (cases 1 to 3 of my `probe.sh`) and
  `kept_graph_depset_equality_across_clean_discard_and_build` (cases 4 to 9) run the commands on
  one runtime and take every expected line from the oracle's `out-o.txt`;
  `kept_graph_output_group_info_in_a_kept_dict` takes `ogh-oracle.txt`. They fail on the old
  code only if `run_command` reaches `build_arena::end_command` between commands (the only call
  is `blaze_runtime/src/dispatcher.rs:341`); I did not trace the harness to it and rely on the
  owner's "0 of 3 before".

**N-2 (S2): open, as ruled.** `blaze_actions/src/analysis/starlark/args.rs:713-717` now states
the deviation and why no output reads the identity. Still a per-command slot (`:720-724`). Not
blocking (root, 21:35).

**N-3 (S4): repaired.** `args.rs:788-791` says "released at command end".

## New findings

**N-4 (S1 by reading; blocking). A set that came out of a Starlark depset gets a second,
unequal depset node when it is converted back.**

- Rust: the table knows only depsets made by `nested_set_to_depset`. A depset made in Starlark
  converts to its `NestedSet` by `to_nested_set_cached` (`blaze_starlark/src/depset.rs:924`),
  which stores the set in the depset but registers nothing. When a native holder of that set
  hands it back (`OutputGroupInfo.get_value`, `output_group_info.rs:375`; the same for
  `FileProvider.files_to_build`, runfiles `.files`, `InstrumentedFilesInfo`, `ctx.actions`
  inputs), `nested_set_to_depset` misses and allocates a new node (`depsets.rs:205-228`).
  Equality is node identity (`depset.rs:1065-1075`), so the two are unequal, in the same
  command and in every later one.
- Java: `Depset.getSet` returns the wrapped `NestedSet` object (Depset.java:207),
  `OutputGroupInfo` stores it, `getValue` returns `Depset.of(Artifact.class, thatSet)`
  (OutputGroupInfo.java:342), and `Depset.equals` is `set.equals(other.set)` (Depset.java:559),
  the same object. Equal.
- Input (rule implementation; also as `providers(target)` in `cquery --output=starlark`, first
  and second command):

  ```starlark
  def _impl(ctx):
      d = depset(ctx.files.srcs)          # two files
      og = OutputGroupInfo(g = d)
      return [og, Res(eq = og.g == d, key = {d: 1}.get(og.g, 0))]
  ```

  Java by reading: `eq = True`, `key = 1`. Blaze by reading: `False`, `0`.
- Why it is in this re-check: it is the question of item 1 (a depset in a kept provider against
  the same set met again) under the ruling "the identity lives exactly as long as the set", and
  the repair rewrote the function that makes the second node; the module comment's claim
  (`depsets.rs:11-14`) holds only for sets that were native first. It is older than the repair
  (the key was the same at `084c8c44`).
- Not probed (guard active). One oracle and one Blaze run of the input above decide it; if the
  oracle prints `False`, the finding is wrong and the verdict is PASS.
- Fix expected: one identity per set whichever side made it first. Either `nested_set_to_depset`
  finds the depset that already wraps the set (the conversion registers its depset weakly under
  the set's node, as the table does now), or depset equality and hash compare the wrapped set's
  node where both sides wrap one. Then the input above as a test, expectation from the oracle.

**N-5 (S1 by reading; outside the repair, not blocking this verdict; for root to route).
Identity is taken from the children array where Java takes it from the `NestedSet` object.**

- Java: `NestedSet` does not override `equals` (only its inner `Node` does, NestedSet.java:758),
  so `Depset.equals` is object identity of the set. `NestedSet.shallowEquals`
  (NestedSet.java:532-545), which the earlier reports of this role cited, is not what
  `Depset.equals` calls. Two sets of different order can share one children array
  (NestedSetBuilder.java:192-201, NestedSet.java:253-256) and are different objects.
- Rust: `equals` and `write_hash` use `array_id` (`depset.rs:1069`, `:1081`), and a depset
  whose lone child is another depset's array is `Shared(owner)` with the owner's id
  (`depset.rs:1312`, `:656`). The table's key is the same array identity
  (`blaze_collect/src/nestedset/nested_set.rs:386-391`), so a native set of another order that
  shares the array would get the first set's depset, with the first set's order.
- Input: `d = depset(["a", "b"]); e = depset(transitive = [d], order = "postorder"); d == e`.
  Java by reading: `False`. Blaze by reading: `True`. Not probed.

## What was not done

No probe, no test run. The harness path from `run_command` to `end_command` was not traced.
The other changes of `b69fadde` in the three crates (rule class ids, toolchain context, test
ports) were not reviewed. `blaze_starlark/src/depset.rs` is unchanged since `084c8c44` and was
read only for equality, hash, `Shared` and `to_nested_set_cached`.

## Verdict

**STOP**, bound to `b8fa4226`. Blocking: N-4 (S1, by reading; one probe decides it). N-1b and
N-3 are repaired; N-2 is open and does not block; N-5 does not block this re-check.
