# Fourth re-check: the performance commits, "the rest", at checkpoint 57f

- Date: 2026-12-13, finished 01:09 MST by `date`. Reviewer: read-only (Fable 5.2), the role of
  `2026-12-12-performance-rest.md` and its three re-checks. No code, test, script or baseline
  edited; no Cargo; no subagent; no network request; no bazel or blaze process started
  (`root-guard-2a0b980` was `active` for the whole review). This file is the only file written.
- Commit judged: `2a0b980d` (code in its parent `5307bac8`), read with `git show 2a0b980d:<path>`,
  `git grep … 2a0b980d` and `git diff 7a016071 2a0b980d -- <path>`. Line numbers are at
  `2a0b980d`. The working tree was not read.
- Java: `~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/lib/`.

## Verdict

**PASS at `2a0b980d`.** N-5 is repaired in both forms, at Java's moment, for every configuration
environment. Series D and E take their keys from the oracle recording and fail without the
repair. Nothing the removed cache did is left undone.

One new finding, **N-7 (S1, narrow, by reading only, older than this repair, not blocking)**:
the Starlark readers of the configuration's environment still read the sorted copy, not the
held instance. It needs a repair and a re-check by this role.

## N-5 (S1): repaired

Java: `ActionEnvironment.split` (`actions/ActionEnvironment.java:80-91`) sorts and calls
`create` (`:67-73`), which returns `EMPTY` or the interned instance. The configuration value
gets it in `create` (`analysis/config/BuildConfigurationValue.java:228`, field `:122`) and
makes the test environment in its constructor (`:315` → `:194`); `getActionEnvironment` `:530`
returns the field.

Rust:

- `crates/blaze_build_config/src/action_environment.rs:42-72` `split` calls
  `blaze_actions::ActionEnvironment::create` (`:60`) and keeps the result in the value (`:29`).
  `create` (`blaze_actions/src/actions/action_environment.rs:182-199`) is `Empty` or
  `SIMPLE_INTERNER.intern`, so the inner instance is the interned one. `empty()` holds `Empty`
  (Java `:69`, `EMPTY`).
- The fields are private and `split` and `empty` are the only constructors (`git grep` at the
  commit), so no configuration environment exists without its held instance.
- Moment: `build_configuration_value.rs:313` and `:346` call the provider's
  `get_action_environment` (`bazel_rule_class_provider.rs:81` → `shell_action_env`,
  `action_environment.rs:151-209`, ends in `split`), and `:424` calls `setup_test_environment`
  (`:257-281`, `split` or `empty`), all inside the value's creation, before any action. Every
  configuration (target, exec, one made by a transition) is made by this one function, so all
  four cases the task names are covered.
- Equality, hash and `Debug` (`action_environment.rs:97-121`) are on the fixed and inherited
  parts only, as before the derive was replaced. `Clone` shares the `Arc`, as Java shares the
  reference.
- `blaze_analysis/src/rule/action_environments.rs:19-28`: both functions return the held
  instance; the cache and its sweep are gone. Every maker of an action-layer environment from a
  configuration goes through them: `config_util.rs:253`, `extra_action_spec.rs:183`,
  `runfiles_support.rs:93`, `test_runner_action.rs:743-744, :790`,
  `test_runner_action_execution.rs:74-77`, `genrule.rs:321`, `cpp_compile_action.rs:321`,
  `java_compile_action_builder.rs:123`. The other constructors found
  (`spawn_action.rs:515, :525, :1119`, `runfiles_support.rs:739, :771`,
  `cc_starlark_internal.rs:1453, :1540`, `blaze-build-replay.rs:78`) build rule or action
  environments, not a configuration's, as Java does at those places.
- Second form: the held `Arc` is a strong holder of the interned entry, so the interner's sweep
  (`strong_count == 1`) cannot drop it while the configuration's environment lives.
- `java_compile_action_builder.rs:112-198`: its own cache and sweep are still right. The cached
  value is `held.with_additional_fixed_variables(utf8)`, built from the held instance; the cache
  holds no configuration environment by itself, and its sweep is unchanged from N-3.
- Nothing is left that the removed cache did: its only jobs were to share one `Arc` (the value
  does now) and to release at a collection (the value's drop does now; test
  `nothing_keeps_the_environment_after_the_configuration_environment_is_gone`).
  `system_gc.rs` does not mention the removed sweep.

### The other order (a rule's environment interned first)

Java: when an equal rule environment is still in the weak interner (its action lives in a kept
server's graph) and a new configuration is created, `split` → `intern` returns the rule's
instance, so the configuration takes the **rule's** order. Blaze: `split` goes through the same
interner (`GcInterner::intern`, `action_environment.rs:77-86`, returns the entry in the table),
so the held instance is the rule's and action keys follow it. Same as Java for action keys.
Not the same for the Starlark readers: see N-7.

### Tests

- `action_environment_order_across_commands_test.rs:50-60`: the three constants equal
  `~/.cache/blaze/work/debugger-fix/n5/out/oracle.keys` (d0 `986d95ad…`, d and e4 `d55e1983…`,
  e1 `64dd8c2e…`), compared by me, character for character.
- Series D (`:348-368`) fails without the repair: `n5/before/swap.log` shows the assertion at
  `:362` with `986d95ad…` against `d55e1983…`, 0 passed / 1 failed. By reading it must: on a
  fresh server nothing interned the configuration's environment before the rule's.
- Series E (`:370-410`) fails without the repair by reading (the cache's entry went at the
  `info used-heap-size-after-gc` collection); `n5/out/blaze.keys` e4 is `986d95ad…` on
  `blaze-7a01607`. The configuration lives through steps 2 and 3 (the filegroup keeps it).
- The two unit tests in `action_environments.rs:60-92` and the one in
  `action_environment.rs:216-245` follow Java's `:69-72`; the first fails on the old code only
  through series D's route (stated in its comment), the others guard the hold and the release.
- Owners' counts (2 passed; 1 passed / 0 failed / 0 ignored; 200 passed / 7 ignored plus 1)
  are theirs, not checked by me.

## The S4s of the third re-check

- Site 6 unit test: repaired. `bazel_modules.rs` has a pure `peak_present_since` with its own
  test; the collecting test passes the answer in (`after_command_given`) and counts on its own
  thread.
- `process_memory.rs:76, :180`: `// PORT:` lines now. Closed.
- `crates/blaze_sky_exec/src/keys.rs` stale doc comment: file unchanged since `7a016071`. Open.

## New findings

### S1

**N-7. `ctx.configuration.default_shell_env` and `test_env` read the sorted copy, not the held
instance.** Open; not caused by this repair (the same lines at `7a016071`); found by reading.

- Java: `BuildConfigurationValue.java:556-557` `getLocalShellEnvironment` and `:710-711`
  `getTestEnv` return `actionEnv.getFixedEnv()` / `testEnv.getFixedEnv()`: the map of the
  interned instance, in that instance's order.
- Rust: `blaze_analysis/src/starlark/starlark_configuration.rs:121` and
  `build_configuration_value.rs:613-614` iterate the value's own `BTreeMap` (always sorted).
  The inherited sets at `blaze_analysis/src/test/test_runner_action.rs:199-207` read the sorted
  copy too (Java `TestRunnerAction.java:288-289`); I did not check whether their order is
  visible.
- Input: a kept server. Command 1: `aquery //:t`, `//:t` with
  `run_shell(env = {"PATH": "/bin:/usr/bin:/usr/local/bin", "A": "1"})`. Command 2: the BUILD
  gains `//:u` whose dependency `//:p` is reached through a Starlark transition setting
  `//command_line_option:action_env` to `["A=1"]`; `//:p`'s rule prints
  `ctx.configuration.default_shell_env`. Java: the new configuration's environment is `//:t`'s
  instance, the dict prints `PATH` first. Blaze by reading: `A` first. A rule that iterates the
  dict into arguments gets another action key.
- Masked today only by narrowness (an equal rule environment in unsorted order must be in the
  table before the configuration is made).
- Fix I expect: the three readers take the fixed and inherited parts from
  `actions_environment()`; a test with the input above and the oracle's output.
- Probe I would have run (not run: `root-guard-2a0b980` active): the two commands above on both
  sides with `BLAZE_SERVER_MODE=daemon`, comparing the printed dict and `//:p`'s `ActionKey`.

### S2

None.

### S3

Carried over, unchanged: site 1 has no in-process sequence test; site 6 can collect where a JVM
that ran its own full collection would not.

### S4

- `keys.rs` stale doc comment (carried over).
- `action_environment.rs:3` module comment "PORT: move `ActionEnvironment` to `blaze_actions`
  when it exists" is stale now that the crate depends on `blaze_actions`.

## Not read

The working tree. Everything of `git diff 7a016071 2a0b980d` outside the paths the task named
and the two S4 files. `system_gc.rs` and `java_compile_action_builder.rs` are unchanged in that
diff; the latter was re-read only at `:112-223`. No test and no probe was run; the oracle keys
are the patch owner's recording, compared but not recorded again.

## Verdict

**PASS at `2a0b980d`**: N-5 repaired in both forms. Open: **N-7 (S1, narrow, by reading, older
than this repair, not blocking)**, two S3, two S4.
