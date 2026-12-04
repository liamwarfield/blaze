# Response to the re-check at 2a0c6b0 (docs/reviews/2026-12-03-rechecks-54.md), items 1 and 2

Fixer's response, 2026-12-04. Tree: HEAD + working tree (interpreter patches 0088, 0089, 0093,
0094; PATCHES.md entries updated).

## S1

- **O89-1** (a field declared as an attribute is called with its arguments dropped). Fixed.
  `java_resolve_callee` (`eval/bc/instr_impl.rs`) resolves `x.m` with `m` an attribute
  (`UnboundValue::Attr`) to the field's value, as `Eval.evalDot` does; `InstrJavaCallee` then
  rejects a value that is not callable before any argument ("'string' object is not callable"
  for `Label("//a:b").name(...)`, "'Label' object is not callable" for `ctx.label(...)`), and
  patch 0093 keeps the value for the call. `UnboundValue::invoke_method`
  (`values/types/unbound.rs`) calls the attribute's value with the arguments (the path without
  the check: every argument without effect), so `x.name()` fails as Java's.
  Test `patch_0089_called_attribute_field`: a host attribute field called with an argument
  that prints, without arguments, and with a named one: "'string' object is not callable",
  nothing printed; read without a call: its value. The `Label("//a:b").name(...)` rows through
  the binaries are written (`~/.cache/blaze/work/debugger-fix/r54/bin-cases`) and wait for a
  tree that builds (`blaze_skyframe/src/environment.rs` was mid-edit by another thread).
- **O89-2** (an unassigned local counted as an argument without effect). Fixed.
  `java_no_effect` (`eval/bc/compiler/call.rs`) takes a local only when the compiler knows it
  is assigned (`BcWriter::try_definitely_assigned`). Cases `c16`, `c17`, `c23` as interp cases
  `o89_unassigned_callee` ("'int' object is not callable", 1:5 in `g`), `o89_unassigned_method`
  (3:6), `o89_unassigned_type` (2:16, `Error in split:`), and `o89_unassigned_plain` (the
  local's own error when nothing else fails), recorded on Bazel's interpreter and added to
  tests/data/interp (`java_recorded_interp`).

## S2 and S3

- **O88-1** (`strip(chars)`). `strip` / `lstrip` / `rstrip` with `chars` fail loudly with the
  flag false when both strings hold a character outside the BMP (Java's `CharMatcher.anyOf`
  matches a surrogate); a row in `patch_0088_utf16_units_outside_the_bmp`, and a row that
  `strip` with BMP characters only gives Java's result.
- **O88-2** (`len` of a constant at compile time). Checked: patch 0083 removed the `len` and
  `type` folds and the speculative evaluation of calls, so nothing counts units at compile time;
  a test row defines `def f(): return len("a😹")` without calling it, with the flag false: no
  failure.
- **O93-1** (a same-named call inside the argument takes the outer call's lookup). Fixed: a
  pending lookup is matched by the call's site too. `patch_0093_one_lookup_of_a_called_field`
  has a host value whose n-th lookup gives a different callee: the outer call now uses its own
  lookup (`str(len("ab"))`, the old code gave `len("ab")`), two lookups for two calls.
- **Disabled parameters** (S3). New patch 0094: the parameters Java's annotations enable or
  disable by a semantics flag (5, printed from the server jar), skipped as positional and
  rejected as named in the replay, with Java's text. The flag is read through
  `register_java_semantics_flag`, which Blaze's `blaze_starlark` has to install (the sweep
  thread's crate; root is told); until then the step finds nothing and the builtins' own checks
  report the error after the arguments, as before.
- **Cost note.** Measured: re2, three cold `query //...` loads per binary (`~/.cache/blaze/work/
  debugger-fix/cost/cost.sh`): checkpoint 51's binary (before 0089) 10.46, 10.03, 10.81 s; with
  0089 9.61, 9.69, 10.15 s (same 34 targets, the same `app` package error on both). Not
  measurably slower, so the replay stays. (workerd was not measured: its load fetches external
  repositories.)

## Follow-up, 2026-12-04

- **O89-1 through the binaries.** The four `Label("//a:b").name` rows
  (`~/.cache/blaze/work/debugger-fix/r54/bin-cases`: called with a printing argument, without
  arguments, with a named argument, read without a call) through `scripts/starlark/interp-diff
  binary` with a binary built after the fixes: 8 of 8 packages identical (BUILD and .bzl forms;
  query exit 3 on both sides). The whole-stderr row differs only in the order in which the
  parallel package loads finished.
- **0094 under an assignment.** With Blaze's flag reader installed, `ext =
  use_extension(..., isolate = True)` stood at the call's `(` (1:20) where the oracle has the
  `=` (1:5): the step ran only after the builtin failed, and Blaze's `use_extension` reports the
  text itself. The check now runs before the builtin (PATCHES.md 0094, second fix); three oracle
  rows in `patch_0094_parameter_disabled_by_a_flag`, identical through the binary.
