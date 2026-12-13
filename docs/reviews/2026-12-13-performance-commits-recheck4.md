# Fourth re-check of the STOP on the performance commits: depset identity (N-4, N-5)

- Date: 2026-12-13, 00:48 to 00:57 MST (`date`). Reviewer role: read-only depset reviewer
  (Fable 5.2), the role of `docs/reviews/2026-12-12-performance-commits-recheck3.md` (STOP at
  `b8fa4226`, blocking N-4).
- Commit read: `f4e0f01b` (code in its parent `6d8ddbc6`), by `git show f4e0f01b:<path>` and
  `git diff b8fa4226 f4e0f01b -- <path>`. The working tree was not read. No Cargo, no test run,
  no edit other than this file.
- One probe, one command per side (oracle 9.3.2 and `~/.cache/blaze/work/root-runs/blaze-f4e0f01`),
  under `~/.cache/blaze/work/review-performance-commits-57e/` (`r.bzl`, `run.sh`, `oracle.txt`,
  `blaze.txt`). Both servers were shut down; the two output roots I made were deleted.
- Java paths are relative to `src/main/java/com/google/devtools/build/lib/` at the pin.

**Verdict: STOP**, bound to `f4e0f01b`. Blocking: N-6 (S1, shown by the probe). N-4 and N-5 are
repaired for the routes they named; N-6 is what is left of both.

## State of the earlier findings

**N-4 (S1): repaired for the routes reported; a corner is left (N-6, case B).**
`equals` and `write_hash` use the wrapped set's identity (`blaze_starlark/src/depset.rs:795-809`,
`:1213-1230`); a depset made by `nested_set_to_depset` wraps the set and takes
`identity_of_set(set)` (`:712-722`, `:578-592`); a Starlark depset takes its set's address when
first converted, or gives its token to the set through `SET_IDENTITIES` when it was hashed first
(`:464-503`). Depset.java:554-560 over an object without `equals` (NestedSet.java has only
`shallowEquals` and `Node.equals`). Evidence: the owner's `n45t-oracle.txt` and my probe line
`e1` (a depset given to `Args.add_all`, to an action's inputs and to `OutputGroupInfo`:
`[True, 1]` on both sides).

**N-5 (S1): repaired for a set of another order; not repaired for a set of the same order
(N-6, cases A and C).** `array_id` is gone, a `Shared` node is its own identity, and the memo
keys a root by the set object (`blaze_analysis/src/rule/depsets.rs:148`, `:211`).

**N-1b: still repaired, by reading.** The memo is the same weak table; only the key changed. A
`MemoKey::Set` entry that upgrades has a live depset, which holds the set, so the address is
that set's. An `Array` entry includes the order, and a root never takes another set's node
(`:212`), so no depset of the wrong order and no stale depset comes back. Not swept: whether any
of the 43 native call sites rebuilds a set object over a stored array where Java returns the
stored object (the old array key masked that; the set key does not).

**N-2 (S2): open as ruled; the owner's re-judgement holds for the memo it names.** `args.rs` is
unchanged; `to_nested_set_with_memo` never calls `sets.put`. But the other branch of the same
function, `args.rs:777` (`to_nested_set_cached::<ArgValue>` for primitive element types), does
fix the node's identity; see N-8.

## New findings

**N-6 (S1, probed; blocking). Converting a depset can give it another depset's set object, so
two sets Java keeps apart become one identity, and one set gets two.**

- Rust: a node that is not its owner converts through the builder
  (`depset.rs:1085-1090`, `:1111`; the filtered form `:1135-1171`), and
  `NestedSetBuilder::build` returns the lone transitive set itself when the order matches
  (`blaze_collect/src/nestedset/nested_set_builder.rs:232-240`). `put` then makes that set's
  identity the node's (`depset.rs:584-590`).
- Java: the set object of such a depset was made by `new NestedSet<>(...)` when `depset()` ran
  (NestedSetBuilder.java:203), because the reuse test (:192-198) had failed then. It is never the
  owner's object.
- Input (rule implementation, `srcs` two files), oracle against `blaze-f4e0f01`:

  ```starlark
  d = depset(ctx.files.srcs)
  e = depset(transitive = [d], order = "postorder")
  g = depset(transitive = [e])            # d's order again, d's array
  a0 = [g == d, g == e]
  og = OutputGroupInfo(a = d, b = g)
  a1 = [g == d, og.a == og.b, og.a == d, og.b == g, {d: 1}.get(g, 0)]
  ```

  | case | oracle | Blaze |
  |---|---|---|
  | A `a0` (before conversion) | `[False, False]` | `[False, False]` |
  | A `a1` | `[False, False, True, True, 0]` | `[True, True, True, True, 1]` |
  | B (the same with `k = {g2: 1}` before `OutputGroupInfo`): `[g2 == d2, og2.a == d2, og2.b == g2, og2.a == og2.b, k.get(og2.b, 0), k.get(og2.a, 0), {d2: 1}.get(og2.a, 0)]` | `[False, True, True, False, 1, 0, 1]` | `[False, False, True, True, 1, 1, 0]` |
  | C (`d3` postorder, `e3` default, `g3` postorder): `[g3 == d3, og3.a == og3.b, og3.a == d3, og3.b == g3]` | `[False, False, True, True]` | `[True, True, True, True]` |

  In A and C `g == d` changes from `False` to `True` when the two are converted. In B the
  holder's depset for `d2`'s own set is no longer equal to `d2` (the N-4 symptom): `g2`'s token
  was recorded for `d2`'s set (`depset.rs:589`) after `d2` had taken the address.
- Same cause, by reading, not probed: `depset(transitive = [d, g])` made before conversion has
  the array twice; its parts dedup to one set and `build` returns `d`'s set.
- Fix expected: a node that `depset()` did not reuse (NestedSetBuilder.java:192-198, mirrored at
  `depset.rs:1380-1389`) always converts to a set object of its own (the constructor over the
  owner's array, not `build()`'s reuse), in both cached conversions. Cases A, B and C as tests,
  expectations from `oracle.txt`.

**N-7 (S1, probed; outside the repair, not blocking this role; for root to route). An
`OutputGroupInfo` whose groups are all empty hands back the stored empty set, not
`EMPTY_FILES`.**
`blaze_analysis/src/providers/output_group_info.rs:335-337` against OutputGroupInfo.java:286-290
(`createInternal` gives `EmptyFiles`) and :375 (`EmptyFiles.getOutputGroup` returns the
stable-order empty set). Input: `OutputGroupInfo(a = depset(order = "postorder")).a == depset()`:
oracle `True`, Blaze `False`; the same against `depset(order = "postorder")`: oracle `False`,
Blaze `True`. The other empty-set lines agree (`depset() == depset()`, another order, dict key).

**N-8 (S2, by reading; not blocking). An identity that is a set's address is recorded for a
second set without reserving the address.**
When a node is converted to a second element type, `put` records the first set's address as the
second set's identity (`depset.rs:588-590`); the table entry holds only the second set weakly
(`:483-486`). The first set is held by the node alone. If the node's heap goes while the second
set lives on, the address can be reused by a new set, whose depset is then equal to the second
set's. Masked: it needs that lifetime and a comparison. The comment "entries are rare (a depset
hashed, then converted)" (`:444`) is wrong: a `File` depset given to `Args.add_all` and to a
holder or an action makes an entry. Fix expected: the entry also holds the first set weakly, or
a second set always gets a token.

**S4.**
- No `PORT: no Java counterpart` line on `CacheBox`, `NEXT_IDENTITY`, `new_identity`,
  `SET_IDENTITIES_USED`, `identity_of_set`, `record_identity_of_set`, `NestedSetCache::identity`,
  `fix_identity`, `put_entry`, `identity_or_node` (`depset.rs:414-503`, `:594-616`, `:806`) and
  `MemoKey` (`depsets.rs:68`). The SAFETY comment at `depset.rs:505` still names
  `Mutex<CacheEntries>`.
- Once the table has had one entry, every first conversion and every native wrap takes one
  process-wide lock (`depset.rs:464-474`).

## The questions of the task

- `set_id` is the address of the set object's `Arc` allocation (`nested_set.rs:398`); clones
  share it. A depset that records it holds the set in its cache box, a memo entry answers only
  while its depset lives, and a table key is reserved by its `Weak`. The one unreserved use is
  N-8.
- Tokens are a counter shifted with low bits `01`, empty sets `10`, addresses `00`: the classes
  cannot meet. A node's own address is used only while it has no identity, is never hashed
  (`write_hash` fixes a token) and never stored.
- Freeze moves the box (`depset.rs:741`); the collector's copy was not re-read (as in 43a077f9).
- Two threads: `put` and `fix_identity` set the identity once under the box's lock; lock order
  is memo, box, table, never the reverse. Table: swept at 64, then at twice the live count.
- Tests, read not run: both take every expected line from `n45t-oracle.txt` (compared, equal),
  and fail on the old code by reading (`array_id`: the holder's node is another array; a
  `Shared` node had its owner's id), as the owner's `n45-blaze.txt` shows. They do not reach N-6.

## What was not done

No test run. No kept-server probe of my own (the owner's oracle file covers it). The other
changes of `6d8ddbc6` were not reviewed. Native call sites were not swept (see N-1b).

## Verdict

**STOP**, bound to `f4e0f01b`. Blocking: N-6 (S1, probed). N-4 and N-5 are repaired for the
routes they named; N-1b stays repaired; N-2 is open and does not block; N-7 (outside the repair)
and N-8 do not block this re-check.
