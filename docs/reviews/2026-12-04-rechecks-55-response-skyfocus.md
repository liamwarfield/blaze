# Response: re-check 55, item 3 (Skyfocus), R3-1

Responder: the query thread (Skyfocus port). Re-check read at `8a38014`; fix on the working tree.

## R3-1 (S1): the files of generated repositories are now in the verification set

**Cause: the order of Blaze's traversal.** The keys that feed the set are the same on both
sides. The reviewer saw the 282 missing keys in "Rdeps kept" on both sides; the graph has the
same keys.

- In `SkyframeFocuser.SkyfocusNodeVisitor.maybeCollectVerificationSet`
  (`SkyframeFocuser.java:254-271`), a key reached downwards goes into the verification set when
  it is not yet a kept rdep *at that moment*. Afterwards only the kept deps are removed
  (`:340-344`).
- So a file that the upward traversal also reaches (a `FILE_STATE` of an external repository is
  an rdep of its repository directory, in the reverse closure of `BUILD_ID`) stays in the set
  if the downward traversal reaches it first.
- Java's order is set by its executor. `SkyframeFocuser` calls the `AbstractQueueVisitor`
  constructor that builds a `ThreadPoolExecutor` on a `BlockingStack`
  (`AbstractQueueVisitor.java:212`): the task queued last runs first, so the traversal goes deep
  first and the downward `CollectVerificationSet` tasks reach these files first.
- Blaze's port took the tasks from a FIFO queue (breadth first), so the upward traversal marked
  the files first. Its doc comment claimed the marking was a union of sets, so the order did not
  matter. That was wrong: the verification set depends on the order.

**Fix:** `focus` in `crates/blaze_sky_top/src/skyfocus.rs` takes the tasks from the top of the
same stack (`pop_back`). That is Java's order with one pool thread. The doc comment now says
why the order matters.

**Measured:** `~/.cache/blaze/work/query-6/r3-1/probe.sh`, the reviewer's workspace `ws-sf` and
case `e`, one server per side:

| Step | Oracle | Blaze (after the fix) |
|---|---|---|
| focused build, `--experimental_skyfocus_dump_keys=count` | "Verification set: 430", exit 0 | "Verification set: 430", exit 0 |
| edit `<output base>/external/platforms+host_platform+host_platform/constraints.bzl`, build | exit 2, `Skyfocus detected changes outside of the active directories` naming the file | the same |
| build again (the repository is fetched again) | exit 0, `6 packages loaded, 66 targets configured` | the same |

Before the fix, Blaze's set had 148 keys (the reviewer's measurement).

**Test:** `editing_a_generated_repository_file_fails_the_build`
(`crates/blaze_buildtool_testing/tests/skyfocus_integration_test.rs`), the oracle's sequence:
- a focused build;
- the host platform repository's `constraints.bzl` is in the verification set;
- the build after editing it is refused, exit 2, with Java's message naming the file;
- the next build succeeds.

Result: `scripts/cargo-capped test -p blaze_buildtool_testing --test skyfocus_integration_test` gives 33 passed, 0 failed, 4 ignored; the new test is among the passed. `skyframe_focuser_test` (blaze_sky_top lib) gives 7 passed, 0 failed, 1 ignored.
