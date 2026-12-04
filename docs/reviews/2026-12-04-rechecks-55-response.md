# Response to docs/reviews/2026-12-04-rechecks-55.md, item 1 (R1-1, R1-2, R1-4)

Fixer's response, 2026-12-04. Tree: checkpoint 55 (8a38014) plus the working tree (interpreter
patch 0096; PATCHES.md updated). Binary for the oracle rows:
`~/.cache/blaze/work/debugger-fix/r55/blaze-r55` (built 04:29, after the patch).

## R1-1 (S1): provider calls outside Java's call order

Java processes each call through the callable's `ArgumentProcessor`. Bazel's `selfCall`
providers use `BuiltinFunction`'s processor, which checks each argument's type and name as it is
added. A `provider()` without `init` uses `RawArgumentProcessor`, which fails at the first
positional argument. With `init`, the arguments go to `init`'s processor. Patch 0089 knew only
documented builtins and `def`s.

Interpreter side (patch 0096, done): `StarlarkValue::java_argument_processor` lets a host
callable name Java's processor (`starlark::values::function::JavaArgumentProcessor`):

- `Builtin { name, receiver, docs }`: the `selfCall` method's name, the receiver Java's parameter
  table files it under, and its parameters;
- `Delegate(callable)`: `ArgumentProcessorWithInit`, the provider's `init`;
- `RejectPositional(make_error)`: `RawArgumentProcessor`; the function makes the error, with the
  callable's frame (`pushCallableAndThrow`).

0089's check uses the processor before a later argument with an effect. When a `Builtin`'s call
fails, Java's first argument error replaces the callable's own. Test:
`patch_0096_host_argument_processors`, with mock providers of the three kinds; the expected
values come from the oracle:

| Case | Input | Expected (oracle) |
|---|---|---|
| n06 | `TemplateVariableInfo(pr(1), bogus = pr(2))` | prints `pr 1`; `parameter 'vars' got value of type 'int', want 'dict'` |
| x02 | `TemplateVariableInfo({}, bogus = 1)` | `TemplateVariableInfo() got unexpected keyword argument 'bogus'` |
| x08 | `P(pr(1), a = pr(2))` | prints `pr 1`; `P: unexpected positional arguments` |
| x10 | `P(pr(1), a = pr(2), b = pr(3))`, with `init` | prints 1, 2; `_init() got multiple values for parameter 'a'` |

What each owner must declare: the callables are in other threads' crates, and until they declare
a processor their calls behave as before. The parameters below were printed from the oracle's
jar by reflection (`~/.cache/blaze/work/debugger-fix/selfcall/decls.txt`).

- blaze_packages, `builtin_provider_type!` / `BuiltinProviderData` (one field, per provider).
  `java_argument_processor` returns `Builtin` with `receiver: Some("Provider")`:
  - `DefaultInfo`: named-only `files`, `runfiles`, `data_runfiles`, `default_runfiles`,
    `executable`, each with default `None`;
  - `TemplateVariableInfo`: `vars` (positional or named, no default);
  - `ExecutionInfo`: `requirements` (positional or named, default `{}`), `exec_group`
    (positional or named, default `'test'`).

  A provider with `BuiltinConstructor::NotCallable` declares none.
- blaze_rules, `config_common.FeatureFlagInfo` (`config_feature_flag_provider.rs`): `Builtin`
  with `receiver: Some("FeatureFlagInfo")`, parameter `value` (positional or named, no default).
- blaze_packages, `provider.rs`:
  - `StarlarkProvider` with `init`: `Delegate(init)`;
  - `StarlarkProvider` without `init`, and `RawConstructor`: `RejectPositional`, whose function
    makes the existing `push_callable_and_throw` error.

  That error must then show the provider's frame once, as Java's named-argument path does: x08
  on the oracle has one `in P` frame, at column 5. Today Blaze always pushes the frame twice;
  that is right only for a call with positional arguments only (`Starlark.positionalOnlyCall`
  pushes the callable before its processor does).

## R1-4 (S1): `use_extension`'s own type error not located as Java's

`use_extension` checks `dev_dependency` in its body, with the call's `(`. Java raises the
error while adding the argument, so an enclosing assignment locates it at its `=` (patch 0061).
Fix (0096): a documented builtin that fails with its own error gets Java's first argument error
of the call, when Java's annotations (the table, no derived type) and its parameter names give
one. That error is a binding error, so it is placed as Java places it.

Tests: a row in `patch_0094_parameter_disabled_by_a_flag`; through the binary, `mods/m2` and
`mods/m4` with and without `--experimental_isolated_extension_usages`: 4 of 4 identical to the
oracle (2:14, 2:14, 2:5, 2:5; exit 48).

## R1-2 (S1): `attr.label(materializer = None)` accepted

The `materializer` parameter dates from W3 (`e46be0e9`, 2026-11-18). It did not come with my
debugger or materializer work; `attr_module.rs` belongs to blaze_packages' owner. The fix is in
the interpreter all the same (0096):

- `materializer = None`: patch 0094's pre-call step now also runs Java's processing before the
  builtin when a named argument (or `**` entry) is `None` and Java's annotation does not allow
  `NoneType` (here `function` only).
- `label_list(materializer = 1)`: the module's own text is replaced by Java's, as for R1-4.

The attr module may still read None as "not given"; the interpreter rejects the call first.

Tests: `patch_0096_materializer_argument_types` (x01 named and through `**`, x11, f09). Through
the binary, x01, x11 and f09 with `--experimental_dormant_deps`: 3 of 3 identical to the oracle
(text, location, exit 7).

## Runs

- `starlark_conformance`: all targets pass (95 patch tests).
- `check --workspace --all-targets --keep-going`: no error in the files changed here. The one
  error is in blaze_build_config's test target (`java_configuration.rs:531`, a `catch_unwind`
  over `BuildOptions`), a file another thread changed at 04:25.
- Oracle comparison: `~/.cache/blaze/work/debugger-fix/r55/run.sh` on a copy of the reviewer's
  workspace: 7 of 7 identical.
- Not covered:
  - R1-1 through the binary waits for the owners' declarations.
  - R1-3 (`type(ctx.outputs)`) and R3/R4 are not this item.
