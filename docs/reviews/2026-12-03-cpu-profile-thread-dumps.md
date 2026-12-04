# Review: the Starlark CPU profile and thread dumps

Reviewer: Fable 5.2, read-only. Commit 5611029 (code fd7fa73), 2026-12-03. Binary
`~/.cache/blaze/work/root-runs/blaze-5611029`; oracle Bazel 9.3.2; both as daemons, one
workspace and one output base per side. Records: `~/.cache/blaze/work/review-steps-2/`
(`probe.sh`, `probe2.sh`, `pprof.py`, `*-prof*`, `*-dump.txt`, `*-jvm.txt`, `*-td.txt`).

| Item | Verdict |
|---|---|
| Starlark CPU profile | **STOP** (CP-1) |
| Thread dumps | **PASS** |

# Item: the Starlark CPU profile

## What I checked

Read: `cpu_profiler.rs` 1-860 against `CpuProfiler.java` (all), `StarlarkThread.java:262-330`,
`cpu_profiler_posix.cc` by its ported comments only; `dispatcher.rs:505-553, 984-1002` against
`BlazeCommandDispatcher.java:446-478, 833-846`; patch 0085 in `evaluator.rs` (`with_call_stack`,
`java_call_stack`) and `value.rs`; every `Evaluator::new(` in `crates/` at the commit.

Not read: the profiler's unit tests, the patch's tests, `JavaCallSpans`, `LocalInstrumentationOutput`.

Faithful: start before the command and stop after `precompleteCommand`, the two error results
and codes, `IllegalStateException` texts; the timer (`setitimer(ITIMER_PROF)`, `SIGPROF` with
`SA_RESTART`, the handler writing `gettid` to a non-blocking pipe, the router thread), so a tick
goes to the OS thread the kernel interrupted, as in Java, and is dropped if that thread runs no
registered evaluation; push and pop accounting; the writer field by field. Flag off: one atomic
load per evaluator and one `Option` check per call.

Probe (`build --nobuild --starlark_cpu_profile=F //p:all` on a fresh server; a legacy macro, a
symbolic macro, a closure, `sorted` with a lambda key, a rule implementation, top-level work):

- Equal: gzip header, field order (`6,6,6,1,12,11,9,...,2,10`), sample and period type
  (CPU, microseconds), period 10000, `time_nanos` a multiple of 1e6, strings 0-2, one Function
  and one Location per callable with id = address, builtins as `<builtin>` line 0, top levels
  named after their files (`<ws>/p/BUILD`, `<ws>/p/defs.bzl`, registry URLs for MODULE.bazel),
  start lines, and these stacks with the same lines: `leaf:3 < BUILD:3`, `leaf:3 < _sym:21`,
  `leaf:3 < defs.bzl`, `leaf < inner:12 < with_closure:13 < legacy:16 < BUILD:3`,
  `lambda:8 < sorted < mid:8 < legacy:16 < BUILD:3`.
- Unwritable file: "Starlark CPU profiler: /proc/nonexistent/x.gz (No such file or directory)",
  exit 36 on both sides. The next command crashes the server on both sides ("Profiler already
  active", exit 37): Java's early return, ported as it is.
- An action started while the server holds the profiler's pipe sees no extra descriptor (equal
  `/proc/self/fd` lists).

## Findings

### S1

- **CP-1 (blocking). Rule and aspect implementations are never sampled.** Input: the probe
  above, rule `r` with `_impl` calling `leaf(4000000)`, `str` and `join`. Oracle: stacks
  `_impl:27`, `leaf:3 < _impl:27`, `str < _impl:27`, `join < _impl:27`, 570 ms together. Blaze:
  no stack contains `_impl`, `str` or `join`; the time is absent from the profile. Cause: the
  hook is installed only in `blaze_starlark/src/eval.rs` (four sites) and
  `compiled_module_file.rs`; the evaluators of
  `starlark_rule_configured_target_util.rs:202`, `starlark_aspect_factory.rs:124`,
  `starlark_map_action_template.rs:507` (`map_each`), `rule/depsets.rs:299, 369`,
  `platform_common.rs:113`, `blaze_packages/src/builtins/stubs.rs:468`,
  `blaze_repo_rules/.../os.rs:190`, `path.rs:255` are created without
  `EvaluatorProfiling`. Java polls the profiler in every `StarlarkThread.push`, so every thread
  is sampled. The analysis phase is what this profile is mostly used for. Nothing marks the gap.

### S2

- Declared in the code, confirmed as described: the hook is installed only if a profile runs
  when the evaluator is created; a `def` is one Function per declaration (Java: per function
  object, so one per closure).
- The oracle's profile had `_host_platform_repo_impl` (a repository rule); Blaze's run did not
  evaluate or did not sample it. Not followed up; check it with CP-1.

### S3

- `len` and `type` push no entry (known, PATCHES.md 0085).

### S4

- `start`'s doc comment says "Panics" where it returns `Err`.

## Outside the item

- After the crash above the oracle's client prints "Server terminated abruptly (error code: 14,
  error message: 'recvmsg:Connection reset by peer', log file: '...jvm.out')"; Blaze's client
  prints nothing (exit 37 on both). For root to route; not part of the verdict.

# Item: thread dumps

## What I checked

Read: `jvm_signals.rs` (all), `thread_dumper.rs` 1-330, `thread_dump_module.rs` 1-330 (it is
in this commit) against `ThreadDumpModule.java` (all); the client's handler
(`signal_handler.rs:150-200`) against `blaze_util_posix.cc:178-186`.

Not read: `thread_dump_analyzer.rs` and its tests, the rest of the two files, batch and
in-process mode in the probe, raw system calls elsewhere in the server for `EINTR` handling.

Signal safety: the SIGQUIT handler only writes one byte to a pipe; the "Signal Dispatcher"
thread does the rest. Each thread records its own stack in a handler for `SIGRTMIN+3` with
atomics and the unwinder only (no allocation, no symbolisation); the dumper symbolises
afterwards. No thread is suspended, the dumper waits at most 200 ms per thread and takes only
its own lock and stdout's, so a thread holding a lock cannot block the dump for good.

Probe (daemon):

- `kill -QUIT <server>` twice during a build: the build finishes, exit 0, two dumps in jvm.out.
  `kill -QUIT <client>` during a build: "Sending SIGQUIT to JVM process <pid> (see
  <output_base>/server/jvm.out)." as the oracle, exit 0, a dump. Idle: a dump, the same server
  answers the next command. Four dumps on each side; Blaze's: "Full thread dump Blaze (release
  9.3.2):", 17 threads during a build and 11 idle, every thread with name, state and frames
  (none without frames).
- `--experimental_enable_thread_dump` without an interval: the same warning. With
  `--experimental_thread_dump_interval=2s` on a 7 s action: three files
  `server/thread_dumps/thread_dump.<pid>.<yyyyMMddHHmmss>.txt` on both sides, the same three
  `buildToolLogs` entries in the BEP, header lines pid, instant, version, empty line, then
  `#<id> "<name>" <state> <instant>` and `    at <frame>`.

## Findings

### S1

None.

### S2

- The third header line: oracle `25.0.2+10-LTS` (`Runtime.version()`), Blaze `25.0.2`.
- The unwinder in the signal handler is lock-free only with glibc 2.35 or later
  (`_dl_find_object`); older ones take the loader lock there.

### S3

- In-process mode: SIGQUIT prints the message and writes no dump (`signal_handler.rs:158`, the
  comment predates the ruling).
- Declared: kernel thread ids, names cut to 15 bytes, two states, no lock lines.

### S4

- The SIGQUIT pipe's write end is blocking (the profiler's is not).
