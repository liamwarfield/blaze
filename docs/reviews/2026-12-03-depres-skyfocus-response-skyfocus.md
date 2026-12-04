# Response: review 2026-12-03 depres-skyfocus, part 2 (Skyfocus)

Responder: the query thread (Skyfocus port). Review read at `2a0c6b0`; fixes on the working tree
over `2a0c35bb`.

## P2-1 (S1): a frontier violation now holds until `clean`

Cause: when `handleSkyfocusVerificationSet` threw, `SkyframeExecutor::new`
(`skyframe_executor.rs`, the violation branch after `attach`) dropped the evaluator and its
handle. The handle is how an executor gives the graph back to the server
(`SkyframeIncrementalState::put_back`, which `Drop for SkyframeExecutor` calls), so the kept
graph was lost. The next command started on a new, empty graph: no FILE_STATE value to compare,
no violation, a full load ("83 packages loaded"), and no focusing, because `runSkyfocus` saw the
same active directories and returned early. Meanwhile the Skyfocus state still said "focused".

Java (`SkyframeExecutor.java:4136-4138`, `:4170-4226`): the `AbruptExitException` leaves the
pending invalidations unapplied (`handleSkyfocusVerificationSet` runs before
`recordingDiffer.invalidate`/`inject`), and leaves the evaluator and `skyfocusState` as they
were. So the next command's diff finds the same changed FILE_STATE keys and throws again, until
`clean` resets the evaluator and the state.

Fix: the violation branch gives the evaluator back through its handle, as an executor's drop
does (`handle.state().clone().put_back(handle, evaluator)`). It then returns the error.
`handle_changed_files` already stopped before any invalidation (`incremental.rs`, unchanged).

Test: `frontier_violation_is_refused_until_clean`
(`crates/blaze_buildtool_testing/tests/skyfocus_integration_test.rs`). It follows the
reviewer's sequence (`run-sf2.sh`), with the oracle's results (`out-oracle/sf2`) as the
expectations:
- the first build focuses;
- after an edit of a dependency outside the active directories, three builds are refused. Each
  exits 2 with Skyfocus `NON_ACTIVE_DIRECTORIES_CHANGE` and Java's message naming only that file,
  and the state's active directories and verification set are unchanged after each;
- an edit inside the active directories is still refused, naming the same file;
- an edit of a second file outside the build and of the first file again: refused, naming only
  the first (the second is not in the verification set);
- after `clean`, the build focuses again, and the output has every edit.

Result: `scripts/cargo-capped test -p blaze_buildtool_testing --test skyfocus_integration_test` gives 31 passed, 0 failed, 4 ignored; the new test is among the passed. Without the fix, the second refused build would succeed on the empty graph and the test's second `assert_refused` would fail. That is reasoned from the code path; I did not rebuild without the fix to show it.

## P2-2 (S2): the order of user-defined active directories

Shown not to be a Blaze deviation:

- Java collects the keys in `Sets.newConcurrentHashSet()` from `parallelForEach` threads
  (`SkyfocusExecutor.java:226-233`), and copies them with `ImmutableSet.copyOf`. Blaze applies
  that map's order (`skyfocus.rs`, `concurrent_hash_set_order`, `RootedPath.hashCode` =
  `31 * root + rootRelativePath`).
- The reviewer's keys fall in these bins of the 16-bin table:

  | Key | Bin |
  |---|---|
  | `MODULE.bazel.lock` (workspace) | 3 |
  | `MODULE.bazel.lock` (output base), oracle's path `ur-oracle/...` | 8 |
  | `MODULE.bazel.lock` (output base), Blaze's path `ur-blaze/...` | 13 |
  | `top/BUILD.bazel` | 10 |
  | `top` | 11 |
  | `top/in.txt` | 11 |

  Blaze printed exactly that hash order. The output-base key moves because the two sides'
  output bases have different paths.
- `top` and `top/in.txt` share bin 11. Their order is the order the graph's threads inserted
  them, which Java does not fix: the oracle itself printed `top/in.txt, top` in the reviewer's
  `p2/s02` and `top, top/in.txt` in `sf2/t5`. Blaze's order is one of the oracle's.
- With the same workspace and output base paths on both sides, run one after the other
  (`~/.cache/blaze/work/query-6/skyfocus/probe.sh oracle-same|blaze-same dump`), the dump is
  identical. The one line that differs is `BUILD_INFO:...BuildInfoKey@<identity hash>`, an
  `Object.toString` identity hash that changes between oracle servers.

No code change.

## P2-3 (S2): `isPackage` and `getBuildFileForPackage`

At the pin `SkyframePackageManager.isPackage` is `getBuildFileForPackage(packageName) != null`
(`SkyframePackageManager.java:90-93`). `getBuildFileForPackage` checks the deleted packages, then
asks the package path with the syscall cache (`:103-113`). Blaze's
`SkyframePackageManager::get_build_file_for_package` (`blaze_sky_loading` `package_manager.rs`,
delegating to `SkyframePackageLocator` in `package_function.rs`) does the same two steps. Neither
side checks ignored prefixes.

So the derivation asks the same question. A marker for `SkyframePackageManager.isPackage` now
says so at the call site (`skyfocus.rs`).

## P2-4 (S3): `--experimental_skyfocus_dump_post_gc_stats`

A JVM matter: `System.gc()` and the JVM heap histogram (`SkyframeExecutor.java:4700`, `:4787`).
It has a row in `~/.cache/blaze/work/query-6/not-applicable.tsv`. The proposal: a plain error
naming the flag, because Bazel's effect (a "Heap" metric line) is visible. The site stays
`unported!` until root rules.

The other S3 items are in the thread's list:
- the project-file active directories (`crate::project`);
- the four ignored integration tests (three need project files, one needs `sharedDep`);
- the ignored focuser test (`NullAction`).
