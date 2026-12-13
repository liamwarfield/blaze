# Response to docs/reviews/2026-12-04-rechecks-56.md (interpreter items)

Fixer's response, 2026-12-04. Tree: checkpoint 56 plus the working tree. Root's suite run held
Cargo while this was written; the test and binary results are added below when they are in.

## R1-1d: declared providers, residue (y02, y35, y12)

Oracle, recorded for this answer (`~/.cache/blaze/work/debugger-fix/r56/run.sh bazel`, workspace
`r56/ws`, cases c1 to c7):

| Case | Oracle |
|---|---|
| `DefaultInfo(pr(1))` (y02) | `DefaultInfo() got unexpected positional argument`, column 12 (the call's `(`) |
| `OutputGroupInfo(pr(1), a = pr(depset()))` (y35) | `OutputGroupInfo() got unexpected positional argument`, column 16 |
| `TemplateVariableInfo(*pr([1, 2]), **pr({"q": 1}))` (y12) | the type of `vars`, column 41 (the `(` of the `*` argument's call) |
| `TemplateVariableInfo(*pr([{}, 2]))` | `accepts no more than 1 positional argument but got 2`, column 37 |

Two causes, both in patch 0096's processor of a declared (`Builtin`) provider:

- A surplus positional argument. Java's `ArgumentProcessor` counts it when it is added and
  raises in `call` (`BuiltinFunction.java:419`), at the call's `(`: `got unexpected positional
  argument` when no positional parameter was bound, else `accepts no more than N positional
  argument(s) but got M`. The replay ignored surplus positionals, so the provider's own text
  came through. Fix: after the argument replay finds nothing, `java_processor_on_error` applies
  Java's `call` check, as a call error (not an argument's), so it stays at the `(`.
- The `*args` column. A positional parameter's error is placed at the argument that supplied
  it, through `java_positional_index`. That function knew only native functions and methods.
  It now also reads a declared provider's parameters.

`OutputGroupInfo` (y35) has `**kwargs` only. It is not among the declared providers, so it
follows when its owner declares it (named-only `**kwargs`, receiver `Provider`).

Test: `patch_0096_declared_provider_positionals` (c1, c5, c3 with mock providers).

## Step counts (0074), from the query thread's `cqstar` case

The location differs, not the count. Java counts one step per statement executed
(`Eval.exec`, `:295`) and one per expression evaluated (`Eval.eval`, `:547`). "too many steps"
has no location of its own: it takes the location of the innermost handler whose `try` covers
the step. `execAssignment` sets its operator for anything raised while either side is
evaluated (`:125`, also `n` in `n += 1`); `execFor` sets the `for`'s start for anything raised in
the body (`:155`). Without a handler it takes the frame's location.

0074 compiled the step of `n += 1` and the step of the name `n` as one batch at the statement,
and each step instruction raised its error at its own expression. So in the reviewer's loop the
limit, falling on the `1`'s step, was reported at the `1`, where Java's handler reports the `+=`.

Fix (0074, amended): each step instruction carries the handler span the compiler already tracks
for patch 0061 (`Compiler::java_handler`: an assignment's operator, a `for`'s start, the
comprehension clauses). The augmented assignment's batch is split:

- the statement's own step, under the enclosing handler;
- the name's step, under the operator.

An assignment's target is compiled under the assignment's handler too (`assign` evaluates
`x[i]` inside the same `try`).

Without a handler (added 2026-12-12): the error stands where the running frame stands, as
Java's `fr.loc`: the `(` of the frame's last call (patch 0083's `java_frame_call`), with a
debugger its statement (0091), else the `def`'s name, else the file's start
(`java_call::running_frame_location`). This shows when the limit falls inside a helper called
from a loop (v07 below).

### Results (2026-12-12)

Ten `format` functions under `cquery --output=starlark` (Java's limit 500,000,
StarlarkOutputFormatterCallback.java:228), recorded on the oracle and run on Blaze
(`~/.cache/blaze/work/debugger-fix/steps74/run.sh`; outputs `out-oracle.txt`,
`out-blaze.txt`). v01 is the `cqstar` case.

| Case | Body in the loop | Oracle | Blaze (release build of the tree, 17:34) |
|---|---|---|---|
| v01 | `n += 1` (nested loops) | 5:15 | 5:15 |
| v02 | `n = n + 1` | 4:11 | 4:11 |
| v03 | `l[0] += 1` | 3:5 | 3:5 |
| v04 | `d["k"] = d["k"] + 1` | 4:16 | 4:16 |
| v05 | `n += len([i])` | 4:11 | 4:11 |
| v06 | `x = [j for j in range(10) if j]` | 4:11 | 4:11 |
| v07 | `n += f(i)`, the limit in `f` | 6:15, then 2:9 in `f` | 6:15, then 3:18 in `f` |
| v08 | `if`/`else` with `+=`/`-=` | 3:5 | 3:5 |
| v09 | `a, b = b, a` | 4:14 | 4:14 |
| v10 | `n = n + 1 if i else n - 1` | 4:11 | 4:11 |

The limit falls on the same step in all ten, so the counts are equal. v07 was the frame
location without a handler, fixed as above after that binary was built. Test:
`patch_0074_step_limit_locations` (all ten, the oracle's frames) passes. v07 has not yet been
run through a new binary. The counts of the earlier rows (`patch_0074_computation_steps`, the ten
review programs of `patch_0074_computation_steps_review_rows`) still pass.

## I1-3: garbage of a running evaluation is not collected (design note)

### What the interpreter offers

- The heap is an arena with a copying collector (`Heap::garbage_collect`). It moves every value
  reachable from the evaluator's roots: the module, the current frame, the frames on
  `frame_stack`, the call stack, and 0093's pending lookups. Every other `Value<'v>` (a Rust
  local in a builtin, a value an embedder holds) is left pointing at freed memory. The
  function's own doc says "Do not call during Starlark evaluation".
- It runs only at `InstrPossibleGc`. That instruction is compiled only between the top-level
  statements of `eval_module` (`allow_gc` is true only there), when the allocated bytes pass a
  threshold that doubles. Nothing collects inside a function call. A rule implementation,
  aspect, repository rule or module extension is a function call from Blaze (`eval_function` /
  `call_frozen`), so all its garbage lives until the evaluation ends and the heap is dropped.
- There is no freeing per call: values are not reference-counted, and a `def`'s frame dies
  with the call while the values it allocated stay in the arena.

Java collects at any time because every reference is precise and the JVM knows all roots.

### A bounded fix

Collect at safe points inside the evaluation: a loop's back-edge (`InstrContinue`) and a `def`'s
entry, when the heap passes the threshold, under two conditions.

1. No native frame between the evaluator and the current Starlark frame. A builtin that is
   running (`sorted` with `key`, `map_each`, any callback) holds values in Rust locals the
   collector cannot see. An `Evaluator::native_depth` counter is raised and lowered around the
   invocation of a builtin; a safe point collects only at depth 0.
2. The entry point declares its roots. `eval_module` holds nothing outside the evaluator, as
   today's top-level collection already relies on. A call from the embedder (`eval_function`,
   `call_frozen`) holds its arguments and whatever it keeps: `ctx`, the attribute values, the
   rule's `self`. Collection there is allowed only after the embedder registers those values as
   roots (`Evaluator::enable_gc_with_roots(&[Value])`), and only for embedder call sites that
   have been audited to hold no other `Value` across the call.

Phase 1, interpreter only: safe points under condition 1 for evaluations entered through
`eval_module` (BUILD files, `.bzl` top levels and the functions they call). This covers loops in
macros and in `.bzl` initialization.

Phase 2: blaze_starlark's `call_frozen` / `eval_function` register their arguments, and the
rule, aspect, repository-rule and module-extension call sites in blaze_analysis and
blaze_repo_rules opt in one by one after their audit. The reviewer's case (a rule
implementation) needs phase 2.

Cost: one counter increment and decrement per builtin call. The threshold test can ride on the
existing infrequent check (`report_forward_progress`, every 1000 instructions), so a loop pays
nothing more until the heap has grown.

### Risk

- Soundness is the risk. One `Value` held outside the roots across a safe point is a
  use-after-move: memory corruption, not an error. The places that can do that:
  - a builtin that calls back into Starlark while holding values (excluded by condition 1, if
    every such builtin goes through the counted invocation path);
  - host values that keep `Value`s in Rust state outside the heap (caches, thread-locals,
    `OnceLock`s in embedder structs);
  - embedder code that holds values across a call (condition 2).
- Mitigations:
  - a GC-stress mode (collect at every safe point) over the conformance corpus, the loading
    corpus and the analysis tests, under a debug check that poisons the old arena;
  - phase 2 opt-in per call site, after an audit of that site.
- Behaviour is unchanged: values and their identities are the same, only their addresses move.
  `id()`-like observations do not exist in Starlark.
- I recommend phase 1 now, with the stress mode as its test, and phase 2 per call site,
  starting with rule implementations. Nothing is patched until root rules.

### Root's ruling, 2026-12-12

Neither phase now. Collection inside a running evaluation changes no result, only memory, and
its failure mode is memory corruption; the interpreter is starlark-rust by the user's decision,
and the three projects analyse within the limits (workerd about 1 GiB after the performance
commits). Condition for taking it up again: a corpus project whose loading or analysis exceeds
the memory limit because of garbage inside one evaluation, shown by a measurement. The work
then starts with the GC-stress mode, not with safe points. The finding I1-3 is answered by this
note and this ruling.
