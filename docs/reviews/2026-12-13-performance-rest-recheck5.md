# Fifth re-check: the performance commits, "the rest", at checkpoint 57g

- Date: 2026-12-13, finished 03:43 MST by `date`. Reviewer: read-only (Fable 5.2), the role of
  `2026-12-12-performance-rest.md` and its four re-checks. No code, test, script or baseline
  edited; no Cargo; no subagent; no network request; no bazel or blaze process started. This
  file is the only file written.
- Commit judged: `a2f0ed0b` (code in its parent `bc77fdbf`), read with `git show a2f0ed0b:<path>`,
  `git grep … a2f0ed0b` and `git diff 2a0b980d a2f0ed0b -- <path>`. Line numbers are at
  `a2f0ed0b`. The working tree was not read.
- Java: `~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/lib/`.

## Verdict

**PASS at `a2f0ed0b`.** N-7 is repaired for both dicts; no other reader of the sorted copies
reaches Starlark, an action key, aquery or a spawn's environment. The claim about the inherited
set is right by the Java. Series K takes its expectations from the oracle's recording and fails
without the repair. No new S1, S2 or S3.

## N-7 (S1): repaired

Java: `analysis/config/BuildConfigurationValue.java:556-557` `getLocalShellEnvironment` returns
`actionEnv.getFixedEnv()`; `:710-711` `getTestEnv` returns `testEnv.getFixedEnv()`: the map of
the interned instance, in that instance's order.

Rust:

- `crates/blaze_analysis/src/starlark/starlark_configuration.rs:121-127`: `default_shell_env`
  iterates `get_action_environment().actions_environment().get_fixed_env_shared()`, the held
  interned instance's map.
- `crates/blaze_build_config/src/build_configuration_value.rs:613-615`: `get_test_env` returns
  `test_env.actions_environment().get_fixed_env_shared()`; its one caller is
  `starlark_configuration.rs:136` (`git grep` at the commit).
- The held instance is the one `split` got from the interner at the configuration's creation
  (N-5, judged repaired in re-check 4; `action_environment.rs:42-72` is unchanged in substance),
  so both orders follow: the rule's when an equal rule environment was interned first, the
  sorted one otherwise.

### Other readers of the sorted copies (`git grep` at the commit over `crates/*/src`)

Readers of the configuration type's `get_fixed_env()` / `get_inherited_env()` (the `BTreeMap` /
`BTreeSet`) that are left:

- `blaze_analysis/src/test/test_runner_action.rs:198-211`: the inherited sets for
  `requiredClientEnvVariables` (Java `analysis/test/TestRunnerAction.java:286-290`). Order not
  visible; see below.
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs:1445`: a test that
  compares the content as a sorted map. Not a product reader.

Everything else takes the held instance: `to_actions_env` / `to_actions_env_arc`
(`rule/action_environments.rs:19-28`) at `config_util.rs:253`, `extra_action_spec.rs:183`,
`runfiles_support.rs:93`, `test_runner_action.rs:743-744, :790`,
`test_runner_action_execution.rs:74-77`, `genrule.rs:322`, `cpp_compile_action.rs:322`,
`java_compile_action_builder.rs:124`. `SpawnAction.createActionEnvironment`
(`blaze_actions/src/analysis/actions/spawn_action.rs:492-530`, Java
`analysis/actions/SpawnAction.java:584-612`) reads the fixed and inherited parts from the
action layer's instance. `ctx.actions`' `env` field (`starlark_action.rs:146-153`), aquery
(`action_graph_text_output_formatter_callback.rs:242`) and `java_compile_action.rs:324` read an
action's own environment, action-layer type. `blaze_exec`'s `TestRunnerAction` and
`test_policy.rs:113-119` hold action-layer instances. There is no
`get_local_shell_environment` or `get_variable_shell_environment` in the port besides these.

### The inherited set: the claim is right

`requiredClientEnvVariables` has one reader, `getClientEnvironmentVariables`
(`TestRunnerAction.java:878-879`), and that has three for a test action:

- `skyframe/ActionExecutionFunction.java:221-240`: Skyframe keys and a client-environment map
  in the set's order. The map is used for lookups by name (`exec/TestPolicy.java:75-78`;
  `ActionEnvironment.resolve`, `actions/ActionEnvironment.java:125-126`, which iterates the
  environment's own inherited set, in Blaze the held instance) and for the action cache.
- `actions/ActionCacheChecker.java:291-300` `computeEffectiveEnvironment`: a map in that order,
  which goes only into the cache entry's digest, `ActionCache.java:412` →
  `computeMapDigest` `:419-427`, `combineUnordered`.
- `computeKey` adds none of it (`TestRunnerAction.java:544`); the fixed and inherited parts of
  the two configuration environments go in through `addTo` at `:542-543`, which Blaze does on
  the held instances (`test_runner_action.rs:743-744`).

So the order of `test_runner_action.rs:198-211` reaches no output. The doc paragraph in the
test says the same, with the right lines.

### Series K

- Expectations: the six key constants and the four argument lists
  (`action_environment_order_across_commands_test.rs`, constants `N7_*`) equal
  `~/.cache/blaze/work/debugger-fix/n7/out/oracle.txt`, steps k1, k2 and f, compared by me
  (k1 `baec6ea4…`, `7381d475…`; k2 Envp `82dee99c…`, TestRunner `182da9f3…`, dicts
  `{PATH, C, A}` and `{B, A}`; f Envp `84af5b35…`, TestRunner `fa636f8a…`, dicts `{A, C, PATH}`
  and `{A, B}`). The dict orders are asserted through Envp's arguments, which the rule builds
  by iterating the two dicts; the oracle's `DEBUG` lines give the same orders.
- Fails without the repair: `n7/out/blaze.txt` (`blaze-2a0b980`) has both dicts sorted in k2
  and Envp `d850ed5d…`; `n7/before/swap.log` shows the assertion at `:561` (k2,
  `default_shell_env`) failing, 0 passed / 1 failed, with `get_test_env` already repaired and
  the `default_shell_env` half swapped back. The `test_env` half alone was not shown failing by
  a run; by reading it must (the same sorted `BTreeMap` before the change, `{A, B}` against
  `{B, A}`).
- The TestRunner key in k2 was already the oracle's at `2a0b980d` (`addTo` on the held
  instance since N-5); the test pins it, it does not show the repair. Stated so in the test.
- Owners' counts (1 passed / 0 failed / 0 ignored; `blaze_build_config` 201 passed / 0 failed /
  7 ignored) are theirs, not checked by me.

## New findings

S1, S2, S3: none.

### S4

- `blaze_analysis/src/rule/action_environments.rs:1-7`: the module comment still says the
  converted value "iterates in the same order" as the sorted configuration copy; untrue when an
  equal environment was interned first.
- The configuration type's sorted `get_fixed_env()` / `get_inherited_env()`
  (`blaze_build_config/src/action_environment.rs:85-91`) have no product reader whose order
  shows. They are the trap N-7 fell into; `test_runner_action.rs:198-211` could read the held
  instance and the two accessors could go or be marked as content-only.
- Carried over: `crates/blaze_sky_exec/src/keys.rs` stale doc comment;
  `action_environment.rs:3` stale "PORT: move …" comment.

### Seen, not judged (outside N-7)

In `n7/out/blaze.txt` (`blaze-2a0b980`) the `SourceSymlinkManifest` and `SymlinkTree` keys of
`//:u_test`, `//:p_test` and `collect_coverage` differ from the oracle's in k2 and f. The owner
kept `out/rf.*` files on it (not read by me). Series K does not assert those keys. Whether the
difference is real at `a2f0ed0b` or comes from the probe's two workspace paths is for the
oracle comparison running on this commit or its owner to say.

## Carried over (S3, unchanged)

Site 1 has no in-process sequence test; site 6 can collect where a JVM that ran its own full
collection would not.

## Not read

The working tree. Everything of `git diff 2a0b980d a2f0ed0b` outside the three paths the task
named. `n7/out/run2/`, `n7/out/rf.*`, `n7/run.sh`. No test and no probe was run; the oracle
lines are the owner's recording, compared but not recorded again.
