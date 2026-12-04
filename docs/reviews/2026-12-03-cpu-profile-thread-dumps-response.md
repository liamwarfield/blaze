# Response: the Starlark CPU profile and thread dumps

Responding to `2026-12-03-cpu-profile-thread-dumps.md` (commit 5611029). Implementer: the
Commands session. The work tree is a65d3e86 plus uncommitted changes. Probe binary:
`~/.cache/blaze/work/sweep-2/bin/blaze`, built at 20:12 from that tree. Oracle: Bazel 9.3.2. Both
sides ran as daemons.

## CP-1 (S1): evaluators made without the profiler hook. Fixed.

There is now a single constructor, `blaze_starlark::eval::new_evaluator(module, ctx, kind, opts)`
(`crates/blaze_starlark/src/eval.rs`). Every evaluator the runtime creates comes from it, and it
installs the same three things on each:

- the CPU profiler's call-stack hook, `cpu_profiler::install_hook`, always;
- the debugger's statement hook, `debug::install_hook` for `EvaluationKind::File` and
  `install_hook_for_call` for `EvaluationKind::Calls`;
- `ctx` as the evaluator's extra, the recursion and byte-strings settings, and, given `opts`, the
  call-depth limit, cancellation and Java's computation steps.

Sites moved to it:

| Site | Owner |
|---|---|
| `blaze_starlark/src/eval.rs`: `with_evaluator`, `exec_module`, `exec_module_with_extra_value`, `call_frozen_and_freeze` | |
| `blaze_bzlmod/src/module_file/compiled_module_file.rs` (MODULE.bazel files) | mine |
| `blaze_analysis/src/starlark/starlark_rule_configured_target_util.rs` (rule implementations) | another thread |
| `blaze_analysis/src/starlark/starlark_aspect_factory.rs` (aspect implementations) | another thread |
| `blaze_analysis/src/actions/starlark_map_action_template.rs` (`map_directory` implementation) | another thread |

The remaining `Evaluator::new` calls are in tests or test-only modules: `platform_common`,
`depsets`, `starlark_rule_context` and the builtins `stubs` (`#[cfg(test)]` blocks), the
repository `os`/`path` tests, `blaze_packages/src/types/test_util.rs`, files under `tests/`, and
the conformance harness.

Repository rules and module extensions already went through `call_frozen` and `with_evaluator`,
and so had the hook. `map_each` and the depset callbacks go through `with_evaluator`.

Guard: `crates/blaze_starlark/tests/every_evaluator_test.rs`
`every_evaluator_is_made_by_new_evaluator` fails on any `Evaluator::new(` in a crate's `src/`
outside `new_evaluator`, a `#[cfg(test)]` block, or the listed test-only files.

One behaviour change at the blaze_analysis rule and aspect sites: they now pass `opts`, so they
compile computation steps when the semantics ask for them (`--max_computation_steps`), as Java's
threads count steps. Nothing reads those counts there.

**Can a profile start after evaluators exist? Yes. Closed.**

The dispatcher starts the profile before the command evaluates anything, as Java does
(`BlazeCommandDispatcher.java:447`). But an evaluation started by an earlier command can still be
running, for example a repository fetch on a worker thread.

The hook is now always installed and does what Java's push does. On every push it polls the
running profile (`ACTIVE`, one atomic load; with no profile running and no profiled evaluation
on the thread it returns right there). It registers the evaluation at the first push that sees a
profile, and drops it at the evaluation's last pop. Per-evaluation state is in a thread-local map
keyed by the evaluator's module.

The bottom entry is the file's `<toplevel>` frame when it has a location, and no Java frame when
Rust calls a function. Java's `Starlark.call` pushes only the callee.

Declared: a file whose top level makes no call at all has no location. Its own ticks are dropped
at its last pop; Java writes them with the `<toplevel>` frame.

**Oracle check.** `~/.cache/blaze/work/sweep-2/cpu2-probe.sh` builds a rule whose `_impl` does
`str`/`join` work, an aspect `_aimpl` doing the same work, and `@r//:f`, a repository rule
`_repo_impl` reached through a module extension, all under `--starlark_cpu_profile`.

- Both sides have the Functions `_impl`, `_aimpl`, `_repo_impl`, `_http_archive_impl`, `str` and
  `join`.
- Stacks: oracle `str < _aimpl`, `join < _repo_impl`, ...; Blaze `str < _aimpl`,
  `str < _impl`, `str < _repo_impl`, ....
- Before the fix Blaze had none of these.

Remaining differences (sampling aside):
- The oracle writes one `join` Function per call. Java's bound method `",".join` is a new
  callable object for each call, so it has a new identity hash. Blaze writes one.
- Blaze's profile shows a builtin `call` (twice). It is not in this oracle run; not chased.
- Blaze names bazel_tools' module file `@@bazel_tools//:MODULE.bazel`. This oracle run took no
  sample there, so I can't compare the name.

## Not blocking

- **Thread-dump header, third line.** It now carries Blaze's name and release,
  `Blaze (<release name>)`. That is the same product string the SIGQUIT dump prints
  (`jvm_signals::thread_dump_product`). The JDK-release value (`25.0.2`) is gone, and so is
  `info/items.rs` `server_runtime_version`.
- **The unwinder in the signal handler.** `thread_dumper::unwinding_in_handler_is_safe` reads
  `gnu_get_libc_version()` once. With glibc older than 2.35, which has no lock-free
  `_dl_find_object`, other threads are listed without frames, and the handler never unwinds.
  This machine has 2.43.
- **The SIGQUIT pipe.** Its write end is now `O_NONBLOCK` (`jvm_signals.rs`
  `install_quit_handler`). With the pipe full, a write fails with EAGAIN, and the byte already
  pending asks for the dump anyway.
- **`start`'s doc comment.** It now says the function returns `Err` with Java's texts.

## Files changed for this response

- `crates/blaze_starlark/src/eval.rs`
- `crates/blaze_starlark/src/cpu_profiler.rs`
- `crates/blaze_starlark/tests/every_evaluator_test.rs` (new)
- `crates/blaze_bzlmod/src/module_file/compiled_module_file.rs`
- `crates/blaze_analysis/src/starlark/starlark_rule_configured_target_util.rs`,
  `starlark_aspect_factory.rs` and `crates/blaze_analysis/src/actions/starlark_map_action_template.rs`
  (another thread's crate)
- `crates/blaze_runtime/src/jvm_signals.rs` (the SIGQUIT dump is another session's addition)
- `crates/blaze_runtime/src/thread_dump_module.rs`
- `crates/blaze_runtime/src/commands/info/items.rs`
- `crates/blaze_util/src/thread_dumper.rs`

Tests: blaze_starlark 124 passed, 0 failed, 0 ignored (tree above, 20:05).
