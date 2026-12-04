# Response: re-checks at checkpoint 54, item 7 (`ctx.created_actions()`)

Fixer: ea-8 (Analysis 2). Review: `docs/reviews/2026-12-03-rechecks-54.md` (commit read `2a0c6b0`).
Tree: HEAD `d6f337c2` plus the uncommitted working tree of 2026-12-04 ~00:45; binary
`~/.cache/blaze/work/ea-8/blaze-bin` (built 00:40 from that tree). Oracle: Bazel 9.3.2.

## CA-1 (S1): `map_each` results unmapped in a view under `--experimental_output_paths=strip`

Fixed. It was not fixed in `2a0c6b0`.

Java runs a view's `map_each` when `argv` (`SpawnAction.getArguments`) or `content`
(`ParameterFileWriteAction.getFileContents`) is read. At that point the action's path mapper
(`PathMappers.create(this, ...)`) is stored for the callback, so `File.path` there is mapped
(`StarlarkCustomCommandLine.applyMapEach`: `pathMapper.storeIn(semantics)`). Blaze runs the
`map_each` of an unfrozen `Args` when it builds the view, and ran it with no mapper.

The view now runs it with the action's mapper stored (`with_stored_path_mapper`, the port of
`storeIn`), in blaze_analysis `starlark/starlark_action_factory.rs`, `actions_for_created_actions`.

That mapper depends only on the action's inputs, outputs, mnemonic and execution info
(`StrippingPathMapper.tryCreate`), never on the `Args`. So it is the mapper of a probe action
built from a copy of the builder without the `Args`:
- for a spawn: the string parts of the command line;
- for a parameter file write: the `Args`' directories as inputs, read without running
  `map_each`.

Each `map_each` still runs once, so the declared deviation (it runs when `created_actions()`
builds the view) is unchanged.

## CA-2 (S2): `by_file` in insertion order

Fixed. `ActionsProvider.create` fills a `HashMap<Artifact, ActionAnalysisMetadata>` with
`putIfAbsent`, and `Dict.immutableCopyOf` keeps its iteration order. Blaze now builds `by_file`
the same way (blaze_analysis `providers/actions_provider.rs`, `create_from`):
- the map is blaze_util's `HashMap` port (`JavaHashTable`, `contains_key` then `put`);
- its keys hash as Java's artifacts do. A derived artifact hashes as
  `hashObjects(execPath, owner)` (`Artifact.java:238`), its owner being the rule's
  `ConfiguredTargetKey` (`ConfiguredTargetKey.computeHashCode`);
- a source artifact hashes as `execPath.hashCode()` (`Artifact.java:759`).

The hash code helpers moved from blaze_sky_top `java_result_map_order.rs` into the new
blaze_analysis module `java_hash_codes.rs`, which blaze_sky_top re-exports, so there is one
implementation.

A tree bin (8 or more equal bucket indices) breaks ties by `System.identityHashCode`, because
`HashMap.comparableClassFor` of a `DerivedArtifact` is null. That case stays `unported!` in
`JavaHashTable`, as for every user of the port. The reviewer's open question, whether Java's order
is stable between server runs, is answered by the hash: it is computed from the exec path, the
label and the configuration checksum only, with no identity hash, so it is the same in every run.

Also in this round (same item, found while checking): a `map_directory` action template in
`by_file` (built, or pending in a view) is now the template's value. Java's `ActionTemplate` is a
`StarlarkValue` without `@StarlarkBuiltin`:
- its type is the class's simple name, e.g. `StarlarkMapActionTemplate`;
- `dir()` is empty;
- its `repr` is `prettyPrint()`.

Before, Blaze showed it as an `Action`. `target.actions` keeps only `ActionApi` instances
(`RuleConfiguredTarget.java:271`, `MergedConfiguredTarget.java:171`).

## Evidence

- **`ca1-run.sh`**, the reviewer's `//p9` package copied from `review-batch-54/ws/p9` with
  `CALL = True`: `build --nobuild` of `//p9:t`, `t2`, `t6` and `t0`, each with
  `--experimental_output_paths=strip` and `=off`.
  - It compares the DEBUG lines `ORDER` (`by_file` keys), `ACT` (each view's mnemonic, `argv`,
    `content`) and `BYFILE`.
  - Result: oracle and Blaze byte-equal in all 8 cases (`diff ca1-oracle.txt ca1-blaze.txt`: no
    difference).
  - For example, `t0` under `strip` gives
    `["p9/tool.sh", "p9/src.txt", "bazel-out/cfg/bin/p9/gen.txt", "s/t",
    "--d=bazel-out/cfg/bin/p9/gen.txt", "--d=p9/gen.txt", "--d=p9/src.txt", "--j",
    "bazel-out/cfg/bin/p9/gen.txt,p9/src.txt", "bazel-out/cfg/bin/p9/t0.out", "tail"]` on both
    sides.
  - The `by_file` order is `[t0.out, t0.params]` for `t0` and `[t2.params, t2.out]` for `t2`
    under `strip`, equal on both sides, as is every other target and mode.
- **`cpm-run.sh`**: `aquery --output=jsonproto --experimental_output_paths=strip` of a rule with
  and without a `created_actions()` call. Byte-equal on Blaze, and Blaze's output byte-equal to
  the oracle's, so the registered action is unchanged.
- **`ctm-run.sh`**: `created_actions()` after `map_directory`, and `dep[Actions]` of a testable
  rule with a template. Equal to the oracle, including the template value's `type`, `dir`,
  `repr`, hashability, and the `by_file` order, which differed before CA-2.
