# Second re-check of the STOP on the performance commits: N-1 (depset equality)

- Date: 2026-12-12, 21:21 to 21:26 MST (`date`). Reviewer role: read-only reviewer (Fable 5.2),
  the role of `docs/reviews/2026-12-12-performance-commits-recheck.md` (STOP at `27a89211`,
  blocking N-1).
- Commit read: `084c8c44` (code in its parent `dfd40d61`), from an export of the commit
  (`git archive 084c8c44`, in `~/.cache/blaze/work/review-n1-recheck2/src`) and
  `git diff 27a89211 084c8c44 -- <path>`. The working tree was not read. No Cargo, no test run,
  no edit other than this file.
- Scope: N-1 and what its repair touched. Nothing else of the commit was reviewed.
- Java paths are relative to `src/main/java/com/google/devtools/build/lib/` at the pin.

**Verdict: STOP**, bound to `084c8c44`. Blocking: N-1b (S1). N-1 is repaired for a command that
analyses and converts in the same command; it is not repaired when the set was converted in an
earlier command of the same server.

## Answers to the four questions

1. **No path between the start of a command and its end clears or replaces either memo.**
   `drop_temporary_state_after_analysis` (`blaze_sky_top/src/high_water_mark_limiter.rs:164-166`)
   now only calls `drop_unnecessary_temporary_state` (`:143-156`: the syscall cache and the
   allocator trim). `clear_native_set_memo` and `clear_arg_depset_memo` are gone from the tree at
   the commit (grep: no hit). `DepsetMemo::clear` (`blaze_starlark/src/depset.rs:814`) has no
   caller in `blaze_actions` or `blaze_analysis`. The only releases are
   `build_arena::end_command` (`blaze_util/src/build_arena.rs:187-203`), whose one caller is
   `blaze_runtime/src/dispatcher.rs:341`, after the command's retry loop and after the command's
   executors are gone, and `release_if_unused` (`dispatcher.rs:1487`), later on the same path.
   `--discard_analysis_cache`, `--nokeep_state_after_build` and `clean` do not touch the slots
   (read, and probe cases 6, 7a to 7d and probe 2 case c below).
2. **Releasing at command end is not right against Java when the server keeps its graph.** See
   N-1b: a depset stored in a kept provider meets a fresh memo in the next command and compares
   unequal where Java says equal.
3. **The new test takes its expectation from the oracle and fails on the unfixed code, but it
   covers one command per server only.** `depset_identity_after_analysis_test.rs:64-80` expects
   `True\n` three times; the oracle gives that (`~/.cache/blaze/work/ea-8/dsid-oracle.txt`, and
   my own oracle run, cases 1, 4 and 8). The owner's `dsid-before.txt` has `False` for `//:fw`
   and `//:fw2`, and `blaze-27a8921` gives `False` in my probe 2, so the first two cases fail
   without the repair. Each case builds a new `BuildIntegrationTestCase` and runs one command
   (`:19-57`), so no case runs a second command on a kept graph. The unit test
   `mid_analysis_drop_keeps_one_depset_per_nested_set` (`high_water_mark_limiter.rs:415-442`)
   now asserts identity after the after-analysis drop, the reverse of the old assertion.
4. **Nothing found broken nearby.** The limiter's mid-analysis drop is unchanged. The two
   `HighWaterMarkLimiterTest` ports and the one `#[ignore]` added in the same file are outside
   N-1 and were not reviewed.

## Findings

**N-1b (S1). A depset kept in the graph from an earlier command is not equal to the same set
converted in a later command of the same server.**

- Rust: the native-set memo is a per-command slot (`blaze_analysis/src/rule/depsets.rs:50-60`,
  `PER_COMMAND = true`), dropped by `end_command` (`dispatcher.rs:341`) while the server keeps
  the analysis graph. A provider in the kept graph holds the depset node made in command 1
  (`MyInfo.f`); the `DefaultInfo` beside it holds the native set. In command 2
  `nested_set_to_depset` (`depsets.rs:84-126`) finds an empty memo and allocates a second node
  for that set. Depset equality is node identity
  (`blaze_starlark/src/depset.rs:1063-1075`), so the two are unequal.
- Java: a `Depset` made again from the same `NestedSet` wraps the same children
  (`collect/nestedset/Depset.java:180`), and `Depset.equals` is `set.equals(other.set)`
  (`Depset.java:558-560`; `NestedSet.java:532-545`, children identity). The children array
  lives as long as the set, across commands. `NestedSet.java:233-246` dedups transitive members
  by the same identity.
- It reaches analysis, not only cquery: in case 3 a rule analysed in command 2 compares a
  dependency's kept depset with a dependency's `DefaultInfo.files` and gets `False`, so a rule
  can take another branch in a reused server than in a new one.
- Input, the same in `ws-o` and `ws-b` under `~/.cache/blaze/work/review-n1-recheck2/`:

  ```starlark
  MyInfo = provider(fields = ["f"])
  Res = provider(fields = ["eq", "eq_self"])
  def _fwd_impl(ctx):
      f = ctx.attr.dep[DefaultInfo].files
      return [DefaultInfo(files = f), MyInfo(f = f)]
  fwd = rule(implementation = _fwd_impl, attrs = {"dep": attr.label(allow_files = True)})
  def _cmp_impl(ctx):
      return [Res(
          eq = ctx.attr.a[MyInfo].f == ctx.attr.b[DefaultInfo].files,
          eq_self = ctx.attr.a[MyInfo].f == ctx.attr.a[DefaultInfo].files,
      )]
  cmp = rule(implementation = _cmp_impl, attrs = {"a": attr.label(), "b": attr.label()})
  # BUILD: filegroup(name = "fg", srcs = ["a.txt", "b.txt"]); fwd(name = "fw", dep = ":fg")
  #        fwd(name = "fw2", dep = ":fw"); cmp(name = "c1", a = ":fw", b = ":fg")
  ```

- Probe 1 (`probe.sh <o|b> <binary>`, one server per side, `--max_idle_secs=60`, `--jobs=4`,
  `--lockfile_mode=error`, each run under `systemd-run --user --collect --wait -p MemoryMax=12G
  -p MemorySwapMax=0`, servers shut down at the end; outputs `out-o.txt`, `out-b-daemon.txt`).
  `MY` is `providers(target)["DefaultInfo"].files == providers(target)["//:r.bzl%MyInfo"].f`;
  `RES` is `[providers(target)["//:r.bzl%Res"].eq, providers(target)["//:r.bzl%Res"].eq_self]`.
  Oracle `bazel-9.3.2`; Blaze `blaze-084c8c4` with `BLAZE_SERVER_MODE=daemon` (the server
  process was the same from case 1 to 3 and from 4 to 9 on both sides).

  | Case (in this order) | Oracle | Blaze |
  |---|---|---|
  | 1 `cquery //:fw` `MY`, first command | `True` | `True` |
  | 2 the same again | `True` | **`False`** |
  | 3 `cquery //:c1` `RES` (`c1` analysed now, `fw` kept) | `[True, True]` | **`[False, False]`** |
  | shutdown; 4 new server, `cquery //:c1` `RES` | `[True, True]` | `[True, True]` |
  | 5 `cquery //:fw` `MY` | `True` | **`False`** |
  | 6 `clean`, then `cquery //:fw` `MY` | `True` | `True` |
  | 7a the same with `--discard_analysis_cache` | `True` | **`False`** |
  | 7b `cquery //:fw` `MY` | `True` | `True` |
  | 7c the same with `--nokeep_state_after_build` | `True` | **`False`** |
  | 7d `cquery //:fw` `MY` | `True` | `True` |
  | 8 `build //:fw2`, then `cquery //:fw2` `MY` | `True` | **`False`** |
  | 9 `cquery //:c1` `RES` | `[True, True]` | **`[False, False]`** |

  Every `False` is a command whose target was analysed by an earlier command; every command that
  analyses the target itself is right (6, 7b and 7d follow a command that dropped the graph).
  Without `BLAZE_SERVER_MODE` (one process per command, the default at this commit) all twelve
  lines equal the oracle's (`out-b.txt`).
- Probe 2 (`probe2.sh <binary>`, `BLAZE_SERVER_MODE=daemon`, output `out-b-attrib.txt`), `MY` on
  `//:fw`: (a) first command of a new server, (b) second command, (c) new server, first command
  with `--discard_analysis_cache`.

  | Binary | a | b | c |
  |---|---|---|---|
  | `blaze-5611029` (2026-12-03) | `True` | `False` | `True` |
  | `blaze-27a8921` | `False` | `False` | `False` |
  | `blaze-084c8c4` | `True` | `False` | `True` |

  So the repair restores the state of `5611029`, and the fault across commands is older than the
  performance commits: it comes with the memo being a per-command slot (decision D7 as amended
  2026-11-26), not with the repair. It is named here because the repair's ruling ("not cleared
  before the command ends") and the first re-check's own first suggestion rest on command end
  being a safe point, and it is not one while a graph is kept.
- Why it blocks: wrong output on valid input (S1) on the reviewed path, in the mode the upstream
  suite is measured in. Root may rule that it is a separate, older finding of the server mode
  and not of the performance commits; the evidence above supports "older", and the finding
  stands either way.
- Fix expected: the identity must live as long as the set, not as long as the command. Either
  keep the node with the set (the second suggestion of the first re-check), or keep the memo for
  as long as the kept graph can hold its nodes (released with the graph, not by `end_command`),
  or compare depsets by the identity of the set they wrap where both wrap one. Then a test that
  runs two commands in one runtime with a kept graph: cases 2 and 3 above, expectations from the
  oracle (`out-o.txt`).

**N-2 (S2, not blocking). The Args depset memo has the same lifetime in the other direction.**
`blaze_actions/src/analysis/starlark/args.rs:714-720` (per-command slot), used at `:784-792`.
Java's `Depset.getSet` gives the one wrapped `NestedSet` for the life of the depset
(`Depset.java:207`). A non-primitive depset kept in the graph and passed to `Args` again by a
rule analysed in a later command converts to a second `NestedSet`. No output was found that
reads that identity (command lines are expanded; aquery numbers input sets, not Args sets), so
it is masked today. Not probed.

**N-3 (S4).** `args.rs:783` still says the table is "cleared post-analysis"; the struct's own
comment (`:710-711`) says the opposite and is the true one.

## What was not done

No Cargo and no test was run: "the test fails on the unfixed code" is from reading plus the
binaries (`dsid-before.txt`, `blaze-27a8921`). `BLAZE_INCREMENTAL` was left unset (the server's
default kept the graph, as the results show). Remote execution, `test` and `run` were not
probed. The other changes of `dfd40d61` were not read.

## Verdict

**STOP**, bound to `084c8c44`. Blocking: N-1b (S1). N-1 as first reported (one command) is
repaired; N-2 and N-3 do not block.
