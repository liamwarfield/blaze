# Fifth re-check of the STOP on the performance commits: depset identity as a token (N-6, N-7, N-8)

- Date: 2026-12-13, 03:41 to 03:50 MST (`date`). Reviewer role: "performance commits", read-only
  (Fable 5.2), the role of `docs/reviews/2026-12-13-performance-commits-recheck4.md` (STOP at
  `f4e0f01b`: N-6 blocking, N-7 S1, N-8 S2).
- Commit read: `a2f0ed0b` (code in its parent `bc77fdbf`), by `git show a2f0ed0b:<path>`,
  `git diff f4e0f01b a2f0ed0b -- <paths>` and `git grep <pattern> a2f0ed0b`. The working tree was
  not read, except the owner's response file (a description, not evidence). No Cargo, no test
  run, no edit other than this file.
- No probe: `root-guard-a2f0ed0` was active the whole time. Evidence for the oracle side is my
  own `oracle.txt` and `blaze.txt` of re-check 4
  (`~/.cache/blaze/work/review-performance-commits-57e/`). N-9 and N-10 below are by reading.
- Contract checked against: `docs/decisions.md`, entry of 2026-12-13 01:26 (form (i')).
- Java paths are relative to `src/main/java/com/google/devtools/build/lib/` at the pin.

**Verdict: PASS**, bound to `a2f0ed0b`. N-6, N-7 and N-8 are repaired; N-2 is closed by the
token. Two new S1 findings by reading, N-9 and N-10, are in the conversion's use of
`NestedSetBuilder`. Both predate the performance commits (the lines are in `2c16fc64`), are not
identity faults and were not changed by the repair, so they do not block this role; they are
for root to route.

## State of the earlier findings

**N-6 (S1, was blocking): repaired.** One source of identity, the token.

- Token given at creation: `depset()` (`blaze_starlark/src/depset.rs:1378-1389`), a native
  structure node (`:617-620`), a wrap takes the set's (`:643`), the empty depsets take their
  order's (`:618`, `:1182`, `:1379`). Freeze copies it (`:666`). Equality and hash are the field
  (`:1135`, `:1141`); the transitive dedup of `depset()` uses it (`:1271`, `:1281`), as Java's
  `LinkedHashSet<NestedSet>` does.
- Route (a): the reuse returns the same value (`:1293-1300`, NestedSetBuilder.java:192-198).
- Routes (b) and (e): cached (`:1025-1027`), memo and uncached (`:970`) all make
  `build_new_object()` (`blaze_collect/src/nestedset/nested_set_builder.rs:255`: the constructor,
  never the reuse; `nested_set.rs:687-695` always allocates) and stamp it with the node's token.
  Every element type gets the same token; a wrap returns its set from the cache (`:988`). So `g`
  of cases A, B and C converts to an object of its own with `g`'s token, whatever was hashed or
  converted first. The third input of N-6 (`depset(transitive = [d, g])`) is also its own
  identity now; its structure is N-9.
- Route (c): `nested_set_to_depset` keys the root by `set.identity()`
  (`blaze_analysis/src/rule/depsets.rs:151`) and wraps the set (`:248`). Two Rust objects made
  from one depset give equal depsets, as Java's one object does.
- Route (d): `NestedSetBuilder::build` is unchanged (`nested_set_builder.rs:218-243`).
- No address-based identity of a set object is left. `node_id` (`nested_set.rs:413`) is the
  children array's identity (Java's `Object[]`), used by `MemoKey::Array` for structure nodes
  (`depsets.rs:214`), aquery's set numbering (`blaze_actions/.../v2/known.rs:151`,
  KnownNestedSets.java:35 `toNode`), `ArtifactNestedSetKey` (`blaze_sky_exec/src/keys.rs:153`)
  and the fingerprint cache (`nested_set_fingerprint_cache.rs:228`). None of these uses set
  equality, so the change of `PartialEq`/`Hash` does not reach them.
- `NestedSet`'s `PartialEq`/`Hash` on the token (`nested_set.rs:338-351`): the only table keyed
  by a set is the builder's transitive set (`nested_set_builder.rs:16`, `:284`), Java's
  `CompactHashSet<NestedSet>` by object identity; `shallow_equals` starts with it
  (`nested_set.rs:759`, NestedSet.java:533 `this == other`). Two Rust objects share a token only
  when both were made from one depset, which is one Java object, so the relation is Java's.
  Structs that derive equality over a set field were not swept; the same argument covers them.
- No path found where two depsets Java keeps apart share a token, or one depset shows two.

**N-7 (S1): repaired.** `OutputGroups::from_vec` gives every group `empty_files()` when all are
empty (`blaze_analysis/src/providers/output_group_info.rs:145-155`), and `single_group` goes
through it (`:306`); every constructor does (`:253`, `:320`, `:334`). OutputGroupInfo.java:266,
:286-290, :375. Test keyed to `oracle.txt` line `f1`.

**N-8 (S2): repaired.** No identity is an address, so none can be reused; `set_id`,
`downgrade_any` and the side table are gone.

**N-2 (S2, open as ruled): closed.** The memo and uncached conversions stamp the depset's token,
so a set converted again in a later command is equal and hashes equal
(`depsets.rs:552` test). The memo is a pure cache.

**N-1b: still repaired.** The root key is now a token (stronger); `MemoKey::Array` is unchanged.

**S4s of re-check 4:** the PORT lines are there; the SAFETY comment is right; the process-wide
lock is gone. One stale line is left (below).

## The questions of the task

1. See N-6. Live and frozen: one field, copied by `Freeze`. The collector: the field is
   untraced data of the node; the test asserts the node moved and the token did not.
2. The filtered conversion (`depset.rs:1036-1090`, `build()` at `:1089`): right. Java makes no
   set there (Args.java:614-623 iterates `toList()` into a `HashSet`). The element type
   `CachedDirectoryArtifact` is private to `args.rs:259`, the set is only read by `to_list`
   (`args.rs:277-288`), so its lazy token is never seen; it comes from the same counter, so it
   cannot meet a depset's.
3. The counter starts at 4 (`nested_set.rs:301`, `Order::VALUES` has four); empty sets answer
   their ordinal before the field is read (`:435`); `fetch_add` gives each caller another value
   and the compare-and-set keeps the first (`:442-450`); `with_identity` runs on a fresh object
   and skips an empty one (`:457-470`). `with_identity` has no caller outside `depset.rs`.
   No way found for two sets to share a token or one set to show two.
4. See N-7 and N-8.
5. Tests, read not run. `r.bzl` in the test is my probe file line for line; the expected lines
   of A, B, C, E and N-7 equal `oracle.txt`; the "before" lines in the comments equal my
   `blaze.txt` at `f4e0f01b`, so A, B, C and N-7 fail without the repair (E passed before too,
   as the owner says). The Args memo test fails without it (two objects, address equality).
   The collector/freeze test and the N-8 test use `identity()`, which the old code has not;
   their expectations are Java's rule (one object per depset, Depset.java:207), not Blaze
   output. N-8's test is not keyed to the oracle and cannot be: the fault needed an address to
   be reused. I accept it for the decision's condition.
6. `git grep` at the commit for `set_id(`, `SET_IDENTITIES`, `identity_or_node`, `fix_identity`,
   `downgrade_any`, `CacheBox`, `identity_of_set`, `record_identity_of_set`, `NEXT_IDENTITY`,
   `new_identity(`, `empty_identity(` over `crates` and `third_party`: only `named_set_id` in a
   BEP test. Confirmed.

## New findings

Both come from one cause: a conversion rebuilds the node through `NestedSetBuilder`, which
dedups and checks orders, where Java's set was made once by the constructor. Not probed.

**N-9 (S1, by reading; not blocking). A children array that holds one nested array twice is
converted with it once.**

- Java: NestedSet.java:227-237 adds each transitive set's array without comparing arrays
  (`children[n++] = a`, :236), so `depset(transitive = [d, e])` with `e` another order over
  `d`'s array has children `[A, A]` (KnownNestedSets.java:44-48 names such sets).
- Rust: the depset node has both entries (`depset.rs:1338-1339`), but the conversion adds the
  owner's set twice to a builder that keeps one (`:1005-1020`, `:951-966`;
  `nested_set_builder.rs:206`), and the constructor then takes `A` itself as the children
  (`nested_set.rs:679-682`). The comment "the rebuilt children array is identical"
  (`depset.rs:947-950`) does not hold here.
- Input: `d = depset(ctx.files.srcs)` (two files), `e = depset(transitive = [d], order =
  "postorder")`, `z = depset(transitive = [d, e])`, `z` as an action's `inputs` and in
  `args.add_all(z)`. Expected difference in `aquery`: Java prints a set for `[A, A]` with
  `transitive_dep_set_ids` of `A`; Blaze points at `A`. The action key differs too
  (NestedSetFingerprintCache digests the array).
- Fix expected: build the node from its array entries in order, without the builder's dedup.

**N-10 (S1, by reading; not blocking). Converting a depset whose array belongs to a depset of
an incompatible order panics.**

- Rust: a `Shared` node passes its owner on (`depset.rs:1339`, `:1372`), so the owner's order
  need not be compatible with the node's. The cached conversion adds the owner's set to a
  builder of the node's order (`:997-1001`; filtered `:1053-1058`), and `add_transitive` panics
  on the mismatch (`nested_set_builder.rs:189-194`). The memo form does the same for a nested
  array of such an owner (`:956-965`).
- Java: `depset()` checks only the direct transitive members (Depset.java
  `fromDirectAndTransitive`, Order.java:185-187), and the set object exists from then on.
- Input: `x = depset(ctx.files.srcs, order = "preorder")`, `y = depset(transitive = [x])`,
  `z = depset(transitive = [y], order = "postorder")`, `DefaultInfo(files = z)`. Java: builds.
  Blaze: `IllegalArgumentException: Order mismatch: preorder != postorder`.
- Fix expected: as N-9 (a constructor over the owner's array, no order check).

**S4.**
- `blaze_actions/src/analysis/starlark/args.rs:711`: "not cleared earlier, as it carries
  identities" is stale (the owner names it).
- `output_group_info.rs:513` hashes a group by `node_id()`. It is consistent with equality
  today (one `Artifact` object per token); `identity()` would say what Java does.
- Every set a default builder takes as a transitive member now draws a token from one
  process-wide counter when it is hashed, the leaf sets of a conversion included
  (`depset.rs:1009`). Cost only; root measures.

## What was not done

No test run and no probe (N-9 and N-10 want one oracle line each when they are repaired). The
collector's copy in starlark-rust was not re-read; the test covers it. Structs deriving equality
over a set field and the native call sites (N-1b of re-check 4) were not swept. Other changes of
`bc77fdbf` were not reviewed.

## Verdict

**PASS**, bound to `a2f0ed0b`. N-6, N-7, N-8 repaired; N-2 closed; N-1b holds. Open, not
blocking, for root to route: N-9 and N-10 (S1, by reading, older than the performance commits),
three S4s.
