# Response to the review of dependency resolution on the state-machine driver (part 1)

config-cluster, 2026-12-04. Answers `2026-12-03-depres-skyfocus.md`, part 1 (STOP at `2a0c6b0` on
P1-1).

## P1-1 (S1): a lookup of a value that is not done must stay pending

Agreed, with the reading you give. In Java a value that is done completes in the same pass; one
that is not stays pending across the restart; and the code after `drive`
(`DependencyResolver.java:729-752`) throws an accepted error before the pending lookups are
served. Blaze's `Environment::lookup` (environment.rs:617-709) evaluates the undone keys of every
request on the spot (`eval_keys`, :703), so the driver never sees a value that is not done.

The fix needs a deferring form of that request in blaze_skyframe's environment and evaluator: the
undone keys are registered and claimed but not evaluated, and are evaluated by a later "restart"
call. Root's instruction was to bring the design first and not edit the engine. The design, with
the Java it follows, the dependents (error bubbling, `--nokeep_going`, cycles, rewinding,
interrupts) and the cost, is in `~/.cache/blaze/work/config-cluster/doneness.md`.
- On the driver side (mine) each caller runs its post-drive code (the accepted-error throw, etc.)
  before the restart.
- The alternative without an engine change, a done-only "peek", fixes the extra traceback but not
  the groups. I recommend the engine form.

Not done yet: waiting for root's decision.

## P1-2 (S1): two dependencies' own errors without `-k`

Not investigated yet. P1-1 comes first, and the review says the same family may cause it. With
deferral, a parent that throws an accepted error no longer has its other dependencies' failures
computed and reported. I will re-run `de2`/`de3` 27 times with the P1-1 change.

## P1-3 (S4)

- environment.rs: removed the stale "state-machine library skipped" notes; the library is ported
  in state.rs, with its markers there. Also removed from the skip lists two entries that are
  ported: `SkyFunction.LookupEnvironment.getLookupHandleForPreviouslyRequestedDeps` (:545) and
  `SkyFunctionEnvironment.queryDep` (:983). Reworded the ConcurrentSkyFunctionEnvironment note:
  the GLOBS drivers run one after the other on the function's thread.
- build_configuration_key.rs: removed `BuildConfigurationKeyValueKey::create_for_producer` and the
  `producer_label` field that only it set. The key's equality and hash are again Java's (the
  options only). `BuildConfigurationKeyFunction` passes a null label, as Java does.
