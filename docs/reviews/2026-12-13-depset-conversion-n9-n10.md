# Re-check of N-9 and N-10: depset conversion over the node's own array

- Date: 2026-12-13, 05:30 to 05:55 MST (`date`). Reviewer role: depset ("performance commits"),
  read-only (Fable 5.2), the role of `docs/reviews/2026-12-13-performance-commits-recheck5.md`
  (PASS at `a2f0ed0b`; N-9 and N-10 open, S1 by reading).
- Commit read: `040f6142` (code in its parent `75845a51`), by `git show 040f6142:<path>`,
  `git diff a2f0ed0b 040f6142 -- <paths>` and `git grep <pattern> 040f6142`. The working tree was
  not read. No Cargo, no test run, no edit other than this file.
- Probe, after `root-guard-040f614` ended (05:52): one workspace of five targets, oracle and
  `~/.cache/blaze/work/root-runs/blaze-040f614`, one server at a time, both shut down.
  Files: `~/.cache/blaze/work/review-depset-57h/` (`run.sh`, `ws-oracle/`, `out/oracle.txt`,
  `out/blaze.txt`). The output roots `ur-oracle` and `ur-blaze` (261 MB) are left in place.
- Java paths are relative to `src/main/java/com/google/devtools/build/lib/` at the pin.

**Verdict: PASS**, bound to `040f6142`. N-9 and N-10 are repaired. One new S2 (a test that does
not reach the code it names) and one S4, neither blocking.

## State of the earlier findings

**N-9: repaired.** A node over an array converts through `NestedSet::over_array_entries`
(`nested_set.rs:514-547`), which takes each entry in order and clones the sub-set's array
(`ThinChildren::clone`, the same allocation), with no dedup. `z = depset(transitive = [d, e])`,
`e` another order over `d`'s array, is the node `[Array(d), Array(d)]` (`depset.rs:1348-1349`)
and converts to `[A, A]` with one `A`, as NestedSet.java:236.

- Cached (`depset.rs:1006-1018`), memo and uncached (`:954-966`) use the same constructor. After
  freeze the node keeps its cache and token (`:660-668`), so nothing differs.
- aquery: `known.rs:151-166` keys by node and drops the second `A`, as KnownNestedSets.java:44-48.
  The fingerprint walks the array entry by entry (`nested_set_fingerprint_cache.rs:227-246`).
- The integration test's expectation is the oracle's: its string equals `depSetOfFiles` of the
  owner's `oracle.txt` (set 1 over set 2, `inputDepSetIds: [1]`, `ActionKey: 63f6f8f9...`).
- Both new N-9 tests fail without the repair, by reading: the old builder kept one `A`, so the
  set's children were `A`'s leaves.

**N-10: repaired.** A `Shared` node converts through `NestedSet::over_children_of`
(`nested_set.rs:553-561`; `depset.rs:948-953`, `:1000-1005`), and a nested array of any owner
through `over_array_entries`. Neither checks orders.

- No Java check is lost. `depset()` still checks its direct transitive members
  (`depset.rs:1272-1278`, Depset.java:383-387, Order.java:185-187), with Java's message. The
  check the old conversion made (`NestedSetBuilder::add_transitive`) has no Java counterpart at
  `getSet`.
- A native builder that later takes the converted set still checks it against the set's own
  order.

**S4s of re-check 5.** `output_group_info.rs:519` hashes by `identity()`: done. The stale
sentence at `args.rs:711`: reworded. The "AssertionError:" prefix: only the Java check has it
(`nested_set.rs:532-533`, NestedSet.java:233-235); the two Blaze invariants have a `PORT:` line
and no prefix (`:519-525`, `:534-538`), as the owner's notes say.

## The questions of the task

1. **N-9, every path:** yes, see above. The collector's copy is not involved in the repair (the
   node moves with its cache and token; not re-read).
2. **N-10, every path, no check lost:** yes, see above.
3. **Object shape against Java's constructor:**
   - A single nested array: the node takes the owner's array itself (`other.get_children().clone()`),
     as NestedSet.java:253-256. In the memo and uncached paths this is new: the old code rebuilt
     a copy of the array, so the sharing is now Java's there too.
   - Empty: `order.empty_set()`, as before; `with_identity` leaves it alone.
   - A leaf plus an array: `[Leaf, Array(A)]` in node order. LINK_ORDER needs no reversal, because
     the node's array is already in final order (`depset.rs:1286-1297`, `:1315-1319`).
   - Depth: the node's own, computed at `depset()` by Java's formula (`:1339`, `:1346`, `:1379`).
   - Token: every path ends in `with_identity(self.identity)` on a new object (`:969`, `:1022`);
     neither constructor returns an existing non-empty object, so the stamp cannot fail.
4. **`with_order`:** the relabelled set is visible only to `args.rs:277-286`. It is cached under
   `CachedDirectoryArtifact`, a type private to that file, and only `to_list()` is read into a
   set. Membership and list order are unchanged for every input that converted before: the
   builder embeds a member's array whatever its order, and the walk visits each array once
   (`nested_set.rs:931-934`). The one difference is a part of another order reached twice: its
   array is now embedded twice, and the walk skips the second.
5. **Sets that were correct before:** the diff of `blaze_collect` only adds the two functions;
   equality, hash, `to_list` and the fingerprint code are unchanged. For a node without a
   repeated array and without an incompatible owner, the new array has the same entries in the
   same order as the old one, and the same depth.

## Probe

`ws-oracle/r.bzl`, five actions; `diff out/oracle.txt out/blaze.txt` is empty (aquery text and
jsonproto of `mnemonic(Probe, //...)`, then `build` and the five output files).

| Target | Case | Oracle and Blaze |
| --- | --- | --- |
| `n9` | owner's N-9, File elements, cached | set 3 `transitive [4]`, set 4 `direct [2, 4]` |
| `n9s` | N-9 with struct elements and a leaf, `map_each` (memo path) | arguments `a b c`, same key |
| `n9d` | N-9 in a postorder node, directories among the elements | set 5 `transitive [6]`, same key |
| `n10d` z | N-10 with directories: `Shared` over a preorder owner | set 1 `direct [1, 2, 3, 4]` |
| `n10d` w | N-10, topological node `[leaf, array of x]` | set 2 `transitive [1]`, `direct [6]` |

All five action keys agree, and the directories expand alike in the outputs. `n9d` and `n10d`
pass through both `with_order` call sites (by reading: `args.rs:277` runs for every File depset
given to `add_all`; before the repair `n10d` would have panicked there).

## New findings

**T-1 (S2, not blocking). `depset_over_the_array_of_an_incompatible_order_converts` does not
reach the filtered conversion.**

- `crates/blaze_starlark/tests/depset_test.rs:708-735`: the loop first calls `strings_of(.., true)`,
  which caches a `NestedSet<String>` in the node. The following
  `to_nested_set_filtered_cached` is also of element type `String`, so it returns that cached set
  at `depset.rs:1037-1039` and never reaches `:1040-1084`.
- So `with_order` and its two call sites have no test at the commit. The integration test for
  N-10 has no `args.add_all`, and the one for N-9 has no directory and one order. The owner's
  notes say this unit test covers the path; it does not.
- Masked today: the path is right by reading and in the probe above.
- Fix expected: call the filtered conversion with an element type of its own (or on a module not
  converted before), include a part of another order reached twice, and check that the test
  fails with the old `depset.rs`.
- Smaller: the "every order" loop of the N-9 unit test compares with Blaze's own
  `Depset::to_list`. It is a consistency check; the oracle-backed expectation is the
  integration test's.

**S4.** `over_children_of` cites NestedSet.java:253, where Java leaves `cached` non-null for a
dereferenced array (`shallow` false, :268). The Rust derives `has_transitive` from the array, so
a `Shared` node over a flat array takes the fast path (`nested_set.rs:868-880`). Not observable:
a flat array made by `depset()` has distinct leaves, so list and size are the same.

## What was not done

No test was run; the owner's counts are not verified here. Not read: the collector's copy in
starlark-rust, `blaze_starlark/src/eval.rs` beyond a search for depset code in its diff (none),
the `determine_output_groups` change in `output_group_info.rs` (another finding's), the
`blaze_buildtool_testing` harness. The probe does not prove separately that `with_order`'s
relabel branch ran; that is by reading.

## Verdict

**PASS**, bound to `040f6142`. N-9 repaired; N-10 repaired. New: T-1 (S2) and one S4, for the
owner; neither blocks.
