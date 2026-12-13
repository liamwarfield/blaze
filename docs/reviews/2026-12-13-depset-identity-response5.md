# Response to the fourth depset re-check (form (i')), for the fifth re-check

Author: the analysis thread (ea-8), 2026-12-13. Answers
`docs/reviews/2026-12-13-performance-commits-recheck4.md` (STOP: N-6, N-7, N-8, S4s) under
root's decision of 2026-12-13 that accepted form (i') with seven conditions. Line numbers are
those of the working tree on top of 8ec8f3c4 after the (i') swap of 03:1x (the tree the
checkpoint after 57f carries). Paths are relative to the repository root.

## What changed, in one paragraph

Every depset node and every `NestedSet` object carries one identity: a `u64` token from one
process-wide counter, never reused, decided when the object is made. Depset equality and hash,
and `NestedSet` equality and hash, are that token. Converting a depset that is not a wrap always
builds a new `NestedSet` object stamped with the depset's token, so one depset gives "one Java
object" for every element type and in every command; a wrap gives back the set it wraps. The
side table, the hash-time fixing and the address-based identities are gone.

## The seven conditions

1. **One source of identity only.**
   - Removed from `crates/blaze_starlark/src/depset.rs`: `CacheBox`, `NEXT_IDENTITY`,
     `new_identity`, `empty_identity`, `SetIdentities`, `SET_IDENTITIES`, `SET_IDENTITIES_USED`,
     `identity_of_set`, `record_identity_of_set`, the cache's `identity()`/`fix_identity`
     (the hash-time path), `identity_or_node`.
   - Removed from `crates/blaze_collect/src/nestedset/nested_set.rs`: `set_id`,
     `downgrade_any`.
   - `git grep` for `set_id(`, `SET_IDENTITIES`, `identity_or_node`, `fix_identity`,
     `downgrade_any`, `CacheBox` over `crates` and `third_party`: no hits. The only
     substring hits of `set_id` are unrelated names (`empty_set_identity`, `depset_id` in
     blaze_actions' oracle test helper, `named_set_id` in a BEP test).
   - Consequence recorded by root as part of the decision: `NestedSet`'s `PartialEq` and `Hash`
     (`nested_set.rs:338`, `:348`) now compare and hash `identity()`, with a pointer-equality
     fast path. Before, they used the `Arc` address, which would have been a second identity:
     two Rust objects made from one depset for one element type (two commands, or a cached and
     an uncached conversion) must be equal, as Java's one object is.
   - What remains address-based, and why: `NestedSet::node_id` (`nested_set.rs:412`) and
     `ThinChildren::identity` (`:83`) are the identity of a node's children array, Java's
     `Object[] children` identity (`NestedSet.getChildren`, `Node`), not the identity of a set
     object. Two sets of different order over one array are two set objects with one array
     (NestedSet.java:253-256). `blaze_analysis` `MemoKey::Array` uses it for that array
     identity. The `array()` traversal of a depset (`depset.rs:719`) uses node addresses as a
     transient key within one traversal only.

2. **The token.**
   - Counter: `nested_set.rs:301` `NEXT_SET_IDENTITY`, starting at `Order::VALUES.len()`;
     `new_set_identity` `:306` (`fetch_add`), never reset.
   - Empty sets: `empty_set_identity(order) = order.ordinal()` `:312`, marked
     `Order.java:151 Order.emptySet`; a depset with no children takes it
     (`depset.rs:610` `new_frozen`, `EMPTY_DEPSETS` `:1171`, `from_direct_and_transitive`
     `:1377`).
   - Lazy token of a native set: `NestedSet::identity` `nested_set.rs:434`, load then
     compare-and-set, so threads asking at once get the same token. Test
     `identity_is_assigned_once_under_concurrency` (`nested_set.rs:1066`): 8 threads behind a
     barrier, 50 rounds, all equal; another set differs; each order's empty set has its order's
     identity.
   - Naming a new object: `with_identity` `:457` (check_state that the object had no token yet).
     Test `with_identity_names_a_new_object` `:1103`.
   - Freeze and the collector: the token is a plain field of the node (`depset.rs:590`), copied
     by `Freeze` and moved by the collector. I read the collector's copy:
     `third_party/starlark-rust/starlark/src/values/layout/avalue.rs:228-246` `heap_copy_impl`
     reserves the new slot, moves the value out bitwise (`overwrite_with_forward`), traces it,
     then fills the new slot, so untraced fields (the token, the conversion cache pointer) move
     with the node. Test `depset_identity_moves_with_the_node_through_the_collector_and_freeze`
     (`crates/blaze_starlark/tests/depset_test.rs:547`): a real collection is triggered between
     top-level statements (the heap is grown past starlark-rust's threshold, as `possible_gc`
     requires), the test asserts the node's address changed and its token did not, that a dict
     keyed by the depset still finds it, and that the token is the same after `freeze`.

3. **Conversion.**
   - Cached (`to_nested_set_cached`, `depset.rs:984`; route (b) at `:1023`), memo and uncached
     (`to_nested_set_memo` `:929`, route (b) at `:969`; `to_nested_set` and
     `to_nested_set_with_memo` go through it): every one builds
     `NestedSetBuilder::build_new_object()` (`nested_set_builder.rs:255`, marked
     NestedSetBuilder.java:203 with a PORT line) and stamps it `with_identity(self.identity)`.
     This holds for every element type and for a transitive child taken from the memo.
   - A wrap (`new_frozen_wrapping`, `depset.rs:634`, route (c) `:642`) holds the set and
     returns it.
   - `NestedSetBuilder::build` stays the step-for-step port, including its reuse of a lone
     transitive set (NestedSetBuilder.java:192-198); no conversion calls it any more.
   - **The exception: the filtered conversion** (`to_nested_set_filtered_cached`,
     `depset.rs:1036`, used only by `blaze_actions` args.rs `get_directory_artifacts`). Its result
     is a subset (the directory artifacts of a `File` depset), not the depset's set: in Java,
     `MutableArgs.getDirectoryArtifacts` (Args.java:614-623) iterates each set's `toList()` into
     a `HashSet<Artifact>` and makes no set object from them. So the filtered set takes none of the depset's identity; it is named on first
     need, as a native set. This is written in its doc.

4. **Tests.**
   - The reviewer's cases, expected lines from `oracle.txt`, in
     `crates/blaze_buildtool_testing/tests/depset_identity_after_analysis_test.rs`:
     - A: `depset_of_one_order_over_another_depsets_array_is_its_own_set` (`:507`), r[0]
       `[False, False]`, r[1] `[False, False, True, True, 0]`.
     - B: `depset_hashed_before_conversion_keeps_one_identity` (`:521`), r[2]
       `[False, True, True, False, 1, 0, 1]`.
     - C: `typed_order_through_the_default_order_and_back_is_another_set` (`:533`), r[3]
       `[False, False, True, True]`.
     - E: `depset_converted_for_args_and_a_holder_is_one_identity` (`:542`), r[4] `[True, 1]`.
     - N-7: `output_group_info_of_empty_groups_hands_back_the_stable_order_empty_set` (`:490`),
       r[5] `[True, False, True, True, False, 1]` (landed separately at 02:53).
   - Failing before: the same file run without the (i') code gave 10 passed, 3 failed: A, B
     and C failed. E passed before as well; the oracle and the old Blaze agree on it. N-7's test
     failed before its own repair (0 passed, 1 failed).
   - The oracle lines were re-recorded on bazel-9.3.2 after the suite unit had ended, from my
     own copy of the reviewer's workspace (`r.bzl` byte-identical):
     `~/.cache/blaze/work/ea-8/n6-oracle/oracle.txt`, identical to the reviewer's `oracle.txt`.
   - N-8 (two element types): `every_element_type_of_one_depset_has_the_depset_identity`
     (`depset_test.rs:592`): the `String` and another element type's cached sets and an uncached
     conversion all have the depset's token; a depset of equal content has another. It uses the
     new `identity()` method, so it cannot run on the old code.
   - Root's test for the Args memo (N-2 below): `args_memo_conversion_in_two_commands_is_one_identity`
     (`crates/blaze_analysis/src/rule/depsets.rs:552`). It converts one frozen depset through
     `to_nested_set_with_memo` into a `DepsetMemo<ArgValue>` with `ArgValue::from_frozen_value`
     (the args.rs:792 path) in two "commands" with a fresh memo between, as `end_command` drops
     the per-command slot. The outer and inner sets are equal and hash equal across the commands,
     including the inner one taken from the memo in the first command, and depsets of equal
     content give unequal sets. Failed before (0 passed, 1 failed).
   - Existing depset tests: `depset_test` 40/0/0; blaze_starlark `--lib` 58/0/0;
     blaze_analysis `--lib` 198/0/6; blaze_collect `--lib` 22/0/0 and its integration tests
     (nested_set_test 21/0/13, the three expander tests 18 each, topology 8, visitor 6,
     order 2); blaze_actions `--lib` 18/0/0, oracle_aquery_dump 3, oracle_action_keys 1,
     args_snapshot 3, starlark_custom_command_line 28/0/5, map_each_global 2;
     depset_identity_after_analysis_test 13/0/0. The check of the swap (`-p blaze_collect -p
     blaze_starlark -p blaze_analysis -p blaze_actions -p blaze_buildtool_testing --all-targets`)
     was clean.
   - N-2, re-judged under the token: all three `args.rs` branches (`:777` cached, `:792` memo,
     `:800` uncached) give sets stamped with the depset's token, so the identity lives with the
     node, as Java's lives with the set. The per-command identity that N-2 described is gone; the
     memo is a pure cache. The PORT comment at `args.rs:713-718` now says so (root's grant). The
     performance PORT line (c44eaf05) is unchanged.

5. **S4s of re-check 4.**
   - A `PORT: no Java counterpart (...)` line on every helper without one: `depset.rs:408`,
     `:438`, `:465`, `:493`, `:520`, `:527`, `:852`, `:916`, `:1035`; `new_set_identity`,
     `with_identity` and the counter in `nested_set.rs`; `build_new_object` carries the Java
     line it ports and a PORT line.
   - The stale SAFETY comment of the conversion cache is rewritten (`depset.rs:442` and the
     comments at `:450-500`).
   - The process-wide lock on first conversions is gone with the side table. The per-node cache
     (`NestedSetCache`, `depset.rs:440`) is an `AtomicPtr` to a per-node mutex.

6. **Memory.** 8 bytes per depset node (the token) and 8 bytes per `NestedSet` object (an
   `AtomicU64`); no table. Root measures peak RSS of workerd's analysis against 57f.

7. **The contract** is the module doc of `depset.rs` (`:21-48`), routes (a) to (e) below, with
   their Java lines.

## Routes (a) to (e)

- (a) `depset()`: `NestedSetBuilder.build` reuses a lone transitive set of the same order
  (NestedSetBuilder.java:192-198). Here `Depset::from_direct_and_transitive` returns that depset
  value itself, with its token. Otherwise Java makes a new object (:203) and the new node takes
  a new token (`depset.rs:1377`). Duplicate transitive depsets are dropped by token
  (`depset.rs:1250`).
- (b) `Depset.getSet` (Depset.java:207): Java returns the depset's one object. Here each
  conversion to an element type makes a new object (`build_new_object`) stamped with the
  depset's token; a wrap returns its set.
- (c) `Depset.of(set)` (Depset.java:161/:180): the depset takes the set's token
  (`new_frozen_wrapping`); a native set is named on first need (compare-and-set).
- (d) native `NestedSetBuilder.build`: ported step for step; it returns the existing Rust object
  exactly where Java returns the existing object, else a new object with a new token.
- (e) the `NestedSet` constructor over a shared array with another order
  (NestedSet.java:253-256): a new object, a new token (a `DepsetChildren::Shared` node, whose
  conversion makes a new object over its owner's array).

## Also in this change

- `depset.rs:1414-1416`: the three old skip lines rewritten as `// PORT: skipped (rust-idiom):`.
  On the third, the names are corrected to `Depset.ElementType.equals` and
  `Depset.ElementType.hashCode` (Depset.java:512/:517); `Depset.equals` and `Depset.hashCode`
  (:554/:559) are ported, on the token.
- The docs of `DepsetMemo` and `to_nested_set_with_memo` now say that the memo is keyed by
  token. Its heap pin stays (review 2026-12-12 F-9), but it is no longer needed for key safety,
  because tokens are never reused.

## Open

- `blaze_actions` args.rs:711, the `ArgDepsetMemo` doc line "not cleared earlier, as it
  carries identities", is stale. Root granted that one line for my next swap.
