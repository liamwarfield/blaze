# Response to the review of dependency resolution on the state-machine driver (part 1)

config-cluster, 2026-12-04. Answers `2026-12-03-depres-skyfocus.md`, part 1 (STOP at `2a0c6b0` on
P1-1).

## P1-1 (S1): a lookup of a value that is not done must stay pending

Fixed. Measured with the binary `~/.cache/blaze/work/config-cluster/blaze-p12` (tree `81e3d97c` plus
the uncommitted P1-1 work, the same code as checkpoint 55 for these paths).

What changed:
- Engine (incremental thread, root's ruling of 2026-12-04): `Environment::lookup_deferring`
  registers a dep that is not done in the request's group without evaluating it (its value reads
  missing). `complete_deferred` is the restart: it evaluates or waits for the deferred deps and
  adds no group. Also new: `has_deferred`, `keep_going`, `has_dep_error_key`, and the
  end-of-function rules (doneness.md and the evaluator owner's restart-model note, option B).
- Driver adapter (state.rs): `look_up_one` and `look_up_batch` use `lookup_deferring`, so a
  lookup of a value that is not done stays pending and `drive` returns false, as in Java.
- The five callers of `drive` are each a loop. One iteration is one Skyframe run of Java's
  function. The callers are `produce_dependency_map`, `apply_transition`,
  `produce_configured_targets_and_data`, `build_configuration_key_producer` and
  `globs_function`. Each iteration:
  1. drive;
  2. run Java's code after the drive (an accepted error is thrown at once);
  3. if a dep is in error or in a cycle without keep_going (`has_dep_error_key`), return missing
     without completing, since Java's function is not restarted (AbstractParallelEvaluator.java
     :625-684);
  4. with keep_going, an error waits for the deferred deps first (AbstractParallelEvaluator.java
     :482-487);
  5. otherwise `complete_deferred` and drive again.
- BuildConfigurationKeyFunction keeps no state in Java, so its restart builds a new sink and
  driver. The other callers keep their driver, as Java's compute state does.
- The same doneness was behind a glob finding, so PACKAGE's request of GLOBS now defers too.
  - Without `-k`, the non-Skyframe globbing error is thrown while GLOBS is not done, as in Java.
  - Effect: a symlink cycle under a glob now prints the oracle's `error globbing [...] op=FILES:
    [unix_jni.cc:382] <path> (Too many levels of symbolic links)` and no `circular symlinks
    detected`.

Evidence:
- `//de:two` (the review's `tmpl/de`), cold server, `build --nobuild //de:two`. Script
  `~/.cache/blaze/work/config-cluster/p11-probe.sh <name> <binary> <side> two`; outputs in
  `p11-out/{oracle,blaze-p12}/two`.
  - Each run: a new server, `//top:top`, then `//de:two`; 5 runs without `-k` and 5 with `-k`.
  - Normalized stderr (workspace path, configuration hash, timing lines) is identical to the
    oracle's in 10 of 10 runs.
  - Without `-k`, both sides print one traceback (B's) and the edge error.
  - With `-k`, the oracle prints two tracebacks, B's then A's, and Blaze now does the same (5 of
    5 on both sides). So "one traceback" holds only without `-k`: with keep_going Java's evaluator
    restarts the function after the pending lookup, and A's transition runs.
- `dump --skyframe=deps` groups, tool `scripts/deps-groups/compare` (oracle and Blaze in one unit
  each, groups compared node by node):
  - graph-order cold (`scripts/w4/scenarios/graph-order/ws`, `cquery deps(//pkg:top)`): 472
    CONFIGURED_TARGET nodes, all equal except the text of `//pkg:top`'s BUILD_OPTIONS_SCOPE key.
    Java prints that key with `Object.toString` (an identity hash); this is a text item kept for
    the end. Its position is equal. `//pkg:tool`'s position, which differed before, is now equal.
  - `//toppkg:t1` cold (`cquery deps(//toppkg:t1)`): 459 nodes, all equal.
  - globs g1 (`cquery //g1:all`, the GLOBS and PACKAGE nodes of `g1`): equal.
  - With the binary before `has_dep_error_key` (blaze-p11), one external node
    (`@@protobuf+//bazel/toolchains:prefer_prebuilt_protoc.flag_set`) had its BUILD_CONFIGURATION
    one group early. It was equal in the blaze-p12 run, so it depends on the schedule.
- `StateMachineTest`: the 8 cases ignored for this finding are ported. Its harness runs the
  function body as Java's restarting function: a restart is `complete_deferred` and a second run
  with the same state. Result: 20 passed, 0 failed, 1 ignored (the ConcurrentSkyFunctionEnvironment
  case, another reason).

## P1-2 (S1): two dependencies' own errors without `-k`

Fixed. Cause: the restart rule for a dep in error without keep_going.
- Example: `//de3:m2` requests `[:bad2, :bad]` after `//de3:m1` has committed `:bad` in error.
  `:bad` is done in error, so without `-k` its value reads missing, and `:bad2` is not done.
- Java's function returns null, its evaluator does not restart it and drops the undone deps
  (AbstractParallelEvaluator.java:625-684), so `:bad2` is never analysed.
- Blaze's blocking request analysed `:bad2` on the spot and reported its error too. So did the
  first deferring version of the callers, through `complete_deferred`.
- With `has_dep_error_key` the callers return missing instead.

Evidence: 27 runs without `-k`, counted as the review counts them (a dependency's own error is an
`in failing rule` block, a top-level `no such package/target`, or a transition traceback):
- the review's `fail` set: one server, `//top:top`, then 3 rounds of `//de:two //de2:missing
  //de2:nopkg //de2:badtwo` (12 runs);
- its `fail2` set: 2 rounds of `//de3:m1..m5` (10 runs);
- the 5 cold `//de:two` runs above.

| Binary | Runs with two or more dependencies' own errors |
| --- | --- |
| Oracle (the review's recordings, and the 5 cold runs) | 0 of 27 |
| Blaze `2a0c6b0` (the review's count) | 7 of 27 |
| blaze-p11 (deferral, before `has_dep_error_key`) | 4 of 27 |
| blaze-p12 | 0 of 27 |

Outputs: `~/.cache/blaze/work/config-cluster/p11-out/blaze-p12/{fail,fail2,two}`.

## P1-3 (S4)

- environment.rs: removed the stale "state-machine library skipped" notes; the library is ported
  in state.rs, with its markers there. Also removed from the skip lists two entries that are
  ported: `SkyFunction.LookupEnvironment.getLookupHandleForPreviouslyRequestedDeps` (:545) and
  `SkyFunctionEnvironment.queryDep` (:983). Reworded the ConcurrentSkyFunctionEnvironment note:
  the GLOBS drivers run one after the other on the function's thread.
- build_configuration_key.rs: removed `BuildConfigurationKeyValueKey::create_for_producer` and the
  `producer_label` field that only it set. The key's equality and hash are again Java's (the
  options only). `BuildConfigurationKeyFunction` passes a null label, as Java does.
