# Review: engine and execution, checkpoint 58c (re-check of the STOP at 58b)

Role: engine and execution reviewer (Fable 5.2, read-only), the role that wrote
`docs/reviews/2026-12-23-engine-exec-58b.md` (STOP at `e7743b8a`, blocking finding C-1).
Commit read: `5ddb36c915a6c05a4366684dc0898af2a90f3413` (checkpoint 58c). Previous commit of
this role: `e7743b8a`. Written 2026-12-23, 09:20 MST (from `date` at 09:20:45; not re-read
after). The review began at 09:11:39 (from `date`).

Everything below was read with `git show 5ddb36c9:<path>`, `git diff e7743b8a 5ddb36c9` and
`git grep` on the commit, never from the working tree. Nothing was run: no Cargo, no oracle, no
Bazel, no Blaze, no network, no subagent, no git index command. Test and probe results quoted
are the owners', read from their logs; I did not produce them. I edited nothing except this
file (and one note file of grep output in my session scratchpad).

Ranking rule applied (the user's decision of 2026-12-22): a difference in console text, order or
format alone is listed and does not block; wrong behaviour and unported paths under another name
do.

## Verdict in short

**PASS**, bound to `5ddb36c9`, with five conditions (at the end).

- **C-1 is fixed.** The address-keyed memo is gone; the conversion is reached only through the
  transition object and dies with it. No other memo of the same class is left without a
  lifetime argument (seven arena slots and two other tables read; list in part A).
- **Condition 1 (A-4): met.** It landed as erratum 15 describes, with its tests measured.
- **Condition 2 (second half of B-4): not met.** The code at the commit is as at `e7743b8a`.
- **Condition 3 (A-15): not met.** Neither fixed nor marked in the code at the commit.
- **Condition 4 (A-10 and the gate): holds.**
- Conditions 2 and 3 are S2, masked today, and both are recorded with an owner in
  `docs/decisions.md` (:6601-6603, :6625-6626). They do not block this commit; each blocks the
  next checkpoint this role reads if it is in the same state (see "Conditions").

## Counts

| Rank | New in this report | Carried, still open |
|---|---|---|
| S1 | 0 | 0 |
| S2 | 0 | 4 (B-4 second half, A-15, B-6, the timing deviation of A-4, listed) |
| S3 | 3 (N-1, A-4b as recorded, F-1) | 1 (A-10, a standing rule) |
| S4 | 6 (listed) | 0 |

Closed at this commit: C-1, C-2, A-4.

## Part A. C-1

### What changed (seven files, all read: the diff whole, and the functions at the commit)

- `crates/blaze_config/src/transitions.rs:228`, :236. The frozen `transition()` object has two
  new fields: the stamp of the heap it is on (debug builds) and a once-set slot for its
  analysis form. `Freeze` makes the slot empty (:247-268); only the frozen type has the
  accessor (`get_or_init_converted`, :727).
- `crates/blaze_analysis/src/config/transitions.rs:1239-1257`. The converter downcasts the
  handle's value to the frozen object and takes the slot's value, converting on first use
  (`convert_loading_transition`, :1263-1347). `ConvertedTransitions` and its `get`/`insert` are
  removed. My grep over the commit for `ConvertedTransitions` and
  `clear_converted_transitions` finds nothing.
- `crates/blaze_packages/src/starlark_defs/config.rs:323`, :357, :395. The three constructors
  pass the stamp of the module that is executing. `ThreadContext::get` was already called
  earlier in each function (:314, :348, `disallowed_options` :298-303), so no new error path.
- `starlark_callable.rs`, `build_arena.rs`, `starlark_transition.rs`,
  `skyframe_executor.rs:3189-3200`: comments only (and, in `skyframe_executor.rs:1301-1307`, a
  hunk of another step, see part F).

### Is the finding fixed? Yes

The chain of 58b had five links. Link 1 (a table keyed by the object's address, with entries
that do not own the heap) no longer exists, so link 5 (a new object at an old address takes the
old entry) cannot happen: a lookup starts from the object itself and reads a field of that
object. Stated as the two questions root asked:

- **Found by the address of a freed heap: no.** Nothing names an object by its address. The
  slot is inside the object; an object on a new heap has an empty slot of its own.
- **Outlives a freed heap: only in holders that are not read.** The slot is dropped with the
  heap (test t3, `blaze_only_the_conversion_dies_with_its_module_heap`, :2077; the owner's red
  run shows it failing on the tree before, log `20261223-081608-2798601.log`: 2 failed, the
  test and its guard). A copy of the `Arc` can live longer in two places:
  - a `StarlarkTransitionCache` entry (per command). Its key is the address of that `Arc`
    (`transitions.rs:340-357`, :364-366, :523-565), and the entry keeps the `Arc`
    (`starlark_transition.rs:897-899`, :748; `holds_object_identity`, `transitions.rs:457-467`,
    which is true for every key that contains an address: `visit` turns the exec finalizer
    into its Starlark transition, :496-510). So the address names no other conversion while
    the entry lives, and a hit needs the same `Arc`, which only a live object hands out. A
    stale entry is compared as a string and dropped without a read of its handles
    (`OwnedFrozenValue` with an empty owner; `TransitionData` is owned data).
  - a graph value. Unchanged by this step; see "Not settled".
- **No cycle.** The conversion's two handles and the changed-settings values are made without
  an owner (`transitions.rs:1301`, :1307-1320, `starlark_callable.rs:112-120`), so the object's
  heap does not own itself. Test t3 covers a regular transition; an analysis-test transition
  with changed settings takes the same owner-less handle (:1307) by reading, not by a test.

**The retry loop (`BlazeCommandDispatcher.java:291-320`).** `dispatcher.rs:275-333` is
unchanged: one `end_command` (:342) for all attempts. That is sound now. Between two attempts
the per-command slots still live, and each of them either keeps the heaps its entries point
into or keys on something that cannot be reused (list below). Root's reason against a
per-attempt `end_command` holds by reading: `MapEachAdaptors` hands out `&'static` references
that the fingerprint caches hold as keys and compare through
(`nested_set_fingerprint_cache.rs:35`, :160).

**`--nokeep_state_after_build` (`BlazeRuntime.java:790-791`), `BLAZE_INCREMENTAL=none`, no
tracking.** The same argument: whenever the graph is dropped, the objects go with their heaps
or stay pinned by a slot; in both cases the object and its slot agree. The case I left open in
58b (a non-tracking command with more than one executor inside one attempt) is settled by the
shape for this memo.

**Two commands of one server (the owner's stated gap).** By reading it is sound:

- with a kept graph, the graph's lease keeps the arena (`incremental.rs:2296-2302`;
  `dispatcher.rs:1491-1503`: nothing is released while a lease is held), so the generation
  the conversion recorded (`blaze_build_config/src/starlark_transition.rs:1381`) is still the current one in the next
  command, and its heap is alive because the object is;
- the conversion is a function of the object's own immutable data (`transitions.rs:1263-1347`
  reads only the object), so the first command's conversion is right for the second;
- without a kept graph the heaps are gone before the arena is released, and the next command
  loads new objects.

This also brings Blaze nearer to Java: one object now has one analysis form for its life,
where the per-command memo made a new one in every command.

**N-1 (S3, listed).** No Cargo test converts the same user transition in two commands of one
server. I rank the gap S3: the path is covered by reading (above), the owner states it, and it
is a missing test, not a missing port. It does not block. Condition 5 asks for the test.

### C-2 (58b, S2, debug builds): closed

One object reached through two modules now has one conversion, with the stamp of the object's
own heap (`transitions.rs:1343-1345`), not of the handle's module. Test:
`blaze_only_one_object_from_two_modules_gives_one_converted_transition` (:2036).

### Other address-keyed memos over Starlark values at the commit

Patterns I grepped over `crates/` at the commit: every `ArenaSlot` implementation; `.identity()`,
`{:p}`, `as usize` on a pointer, `ptr_eq`; maps keyed by `usize`, a frozen value or a handle;
statics that hold frozen values; `FrozenHeapRef::default()` (owner-less handles: four sites,
`transitions.rs:1301`, `starlark_callable.rs:119`, `starlark_action_factory.rs:2760` (a static
`None`), `repository_module.rs:369` (not read)). What I found, each with its lifetime argument:

| Table | Key | Lifetime argument | Read |
|---|---|---|---|
| `StarlarkTransitionCache` (`blaze_analysis/src/config/starlark_transition.rs:651-713`, per command) | address of the conversion's `Arc`, of a native transition's `Arc` | each entry keeps the `Arc` (above) | whole |
| `MapEachAdaptors` (`blaze_actions/.../starlark_custom_command_line.rs:1962-2024`, per command) | address of the `map_each` function (`ptr_eq`, :2002) | the entry keeps the function with the heap of the frozen `Args` (`map_fn.clone()`, :2014; the caller passes `owner.map(..)`, `args.rs:663`, :689, :858). I did not trace that this heap references the module heap the function is on | the type and `intern` |
| `ArgDepsetMemo` (`args.rs:720-726`, per command) | identity token (never reused) | pins the owner heaps (`blaze_starlark/src/depset.rs:854-877`, :918-937) | the type and the keying |
| `InCommandDepsets` (`blaze_analysis/src/rule/depsets.rs:111-121`, per command) | a set of heap references | holds the heaps themselves | whole |
| `NATIVE_SET_MEMO` (`depsets.rs:83-110`, a process static) | set identity token; address of a children array | the entry holds its depset's heap weakly; a live heap keeps the depset, which keeps the set it wraps (:248-254), so the address is not reused while the entry answers | `depsets.rs:1-300` |
| `ActionInputSets` (`blaze_exec/src/analysis/actions/mod.rs:276-296`, per command) | nested set node and order | the key holds the node; no Starlark value | whole |
| `ModuleHeapUmbrellas` (`blaze_packages/src/package/package.rs:322-371`, per command) | a list of heap references | holds them | whole |
| `LoadingPhaseHeaderInfos` (`blaze_rules/src/cpp/header_info.rs:326-352`, arena life) | address of an `Arc` | the entry holds the `Arc`; no Starlark heap value | whole |
| `GlobalsCache` (`blaze_packages/src/builtins/env.rs:418-447`) | address of a `StarlarkEnv` struct | not a Starlark heap value; the cache is a field beside its environments (`starlark_builtins.rs:51`). I did not trace the environments' owner | the type |
| `DigestMap` (`blaze_collect/src/nestedset/digest_map.rs:12-80`) | address of an `Arc` | the entry holds the keyed allocation | :1-80 |

I found no table of this class without a lifetime argument. The equality and hash of the
converted transition itself use the implementation function's address
(`blaze_build_config/src/starlark_transition.rs:1268-1322`), as Java's equality of a function
is identity; they compare and hash the address without reading through it.

### Listed (S4)

- **A-S4-1.** `starlark_callable.rs:33` still names "the exec transition's `Loaded` memo". No
  such memo exists at the commit (`git grep -w Loaded`: this line only). Stale wording.
- **A-S4-2.** `build_arena.rs:43-45` says a memo keyed by an address must check that a hit was
  taken on the same heap; after this step no memo does so (none needs to). The sentence now
  describes a rule without an instance.

### Not settled by reading (unchanged from 58b; the analysis reviewer's range)

- Whether every graph value that copied a conversion's `Arc` is itself kept safe by an owner of
  the object's heap when the object's module is loaded again in a later command (decision D7).
  In a release build the equality above reads only addresses; in a debug build a read through
  such a holder panics with a message (`blaze_only_a_holder_past_the_object_panics_at_its_first_read`).
- Whether any holder of a frozen module lives outside the graph and the arena (my grep for
  statics that hold frozen values found none; a grep, not a proof). Such an object would meet
  its first conversion's arena generation after a release and panic with the arena's message.

## Part B. Condition 1: A-4 (erratum 15)

**Met.**

- **What landed.** `evaluator.rs` at the commit has sha256 `148db625…`, the file I gave my
  pre-landing opinion on in 58b. `environment.rs` (`9d62e904…`) is new to me and I read its
  diff whole. `abort_wake_test.rs` (`59207ad9…`) is the file of the opinion.
- **The code against the Java.**
  - `entry_seen_in_normal_evaluation` (`evaluator.rs:5810-5820`): a dep that was not done when
    asked for and is done now reads interrupted after an interrupt, and missing when the
    evaluation is aborting or the visitor blocks new actions. That is the set of states in
    which Java's re-run never starts: the enqueue is dropped
    (`NodeEntryVisitor.java:234-238`), or the task returns unrun
    (`AbstractQueueVisitor.java:429-433`, with :489-491 for what blocks). The order is the
    order of `compute_claimed_now` (:4955-4967).
  - `resolve` (:6417-6428): an `Interrupted` under a visitor that blocks new actions ends the
    node abandoned, not interrupted, so the evaluation ends with the visitor's throwable.
  - `depend_on_future` (`environment.rs:645-672`): after the wait, the interrupt, the abort and
    the visitor are read again; in each the wait ends with `Interrupted`. The registration Java
    makes (`NodeEntryVisitor.java:161-169`) and the null return with an external dep
    (`AbstractParallelEvaluator.java:696-724`, :777) are not there: that is A-4b.
  - The PORT note at `wait_for` (:7302-7313) says what the run corresponds to and names the
    timing deviation.
- **The measured table.** The three logs say what the erratum's table says: tree before,
  1 passed, 4 failed, at the lines the table names (`20261223-081354-2795503.log`); staged,
  764 passed, 0 failed, 19 ignored (`20261223-082819-697580.log`); landing, 764/0/19
  (`20261223-083851-2068924.log`). Test 5 is a guard, as stated.
- **A-4b (S3, recorded).** The record is honest and complete against the Java lines above: the
  erratum's section 3 names the three things Java's null return does that Blaze does not, the
  effect on error bubbling, the size, and the place (before 0b-3); the PORT note at
  `environment.rs:651-660` repeats it; `docs/decisions.md:6601` records it. No product code
  calls `depend_on_future` at the commit (my grep: the visitor's delegation
  `multi_executor_queue_visitor.rs:223` and tests).
- **acc1.** `Environment::new_evaluations_prevented` (`environment.rs:493-519`) reads the same
  three states. It has no caller at the commit; it is for the shared action's wait (B-6).
  S4 until its caller lands.
- **Left open, listed.**
  - The timing deviation (S2, listed with its reason; erratum section 4): a key made done only
    by the evaluations the frame waited for reads done in the rest of the run.
  - **B-6 (S2, carried, open at the commit).** `wait_for_shared_result`
    (`skyframe_action_executor.rs:480`) is unchanged in the range.
- **S4, the erratum's text.**
  - **B-S4-1.** Its `environment.rs` line cites (:640-643, :641-643, :617-643) and sha
    (`4743e902…`) are of the file before acc1; at the commit the check is at :669-672 and the
    note at :645-666.
  - **B-S4-2.** Section 4 lists four channels (commit, error, registered dep, event). It does
    not name side effects outside the node that are not events (58b asked for that sentence).

## Part C. Condition 2: the second half of B-4

**Not met.** At the commit `rewinding_enabled()` (`skyframe_action_executor.rs:1499-1503`) and
`invocation_retries_enabled()` (:1482-1486) still read the remote lost-inputs policy, where
Java reads the options (`SkyframeActionExecutor.java:355-357`). The range changes this file only
in `get_xattr_provider` (:1771-1786). S2, masked: the policy's two fields are set from the same
two options when the remote module builds it (`build_remote.rs:948-950`); without a policy both
read false, and I know no producer of lost inputs without the remote module. Java's other
readers of the flag are `ActionExecutionFunction.java:1098` and
`ActionRewindStrategy.java:312`, :319, :480.

Root's word that the step is staged and with the user does not satisfy the condition, and I do
not count it as met.

## Part D. Condition 3: A-15

**Not met at the commit.** `evaluator.rs:2870-2878` and `enqueue_roots_one_task_each` are as at
`e7743b8a`: no fix, no mark. `docs/decisions.md:6602-6603` records root's ruling (a fix, as its
own step after A-4b), which is a record but not the mark the condition asked for.

The staged text (`~/.cache/blaze/work/i3/a15m/evaluator.rs.diff`, sha256 `8b259c84…`, read
whole) would satisfy the "marked" half once committed: it names the Java lines
(`ParallelEvaluator.java:145-156`), both sites, both consequences and the masking. This is an
opinion on a file outside the commit and binds nothing.

## Part E. Condition 4: A-10 and the gate

**Holds.** `git grep -F '.restartable('` on the commit: three files, all under
`crates/blaze_skyframe/src/tests/`, and one doc sentence (`evaluator.rs:919`). `unported!(`:
four hits, all in two `DESIGN.md` files, none in a `.rs` file. `unimplemented!(` and `todo!(`:
none in `crates/`. In the lines the range adds in my area: two `panic!` in the converter
(a value of another type in a transition factory, `transitions.rs:1246-1251`, :1255-1257;
states the type system excludes) and two `unreachable!` in a test's fake service. No
not-ported path under another name. A-10: nothing to report.

## Part F. The rest of the range in my area

`git diff --stat e7743b8a 5ddb36c9` over the five crates: 19 files besides the engine's.

- **The mso step (read whole).** `ActionMetadataSnapshot` now asks the action
  (`action_adapters.rs:257-259`; trait default false, `blaze_actions/src/actions/action.rs:347`,
  as `ActionExecutionMetadata.java:125`). The three overrides of the pin are there and answer
  true: `test_runner_action.rs:1630` (`TestRunnerAction.java:347`),
  `blaze_rules/src/java/java_compile_action.rs:948` (`JavaCompileAction.java:726`),
  `java_header_compile_action.rs:153` (`JavaHeaderCompileAction.java:161`). The helper it
  replaces looked only for the test action, so the two Java actions answered false through
  it; that is right now. Readers: `remote_execution_service.rs:1904`,
  `remote_spawn_cache.rs:455` (`RemoteExecutionService.java:1792`, `RemoteSpawnCache.java:285`).
- **The xattr provider (read whole).** `ModuleOutputService::get_xattr_provider`
  (`module_output_service.rs:111-116`) has Java's default, the delegate
  (`OutputService.java:262-264`). Its three callers pass the syscall cache as Java does:
  the spawn log (`spawn_log_module.rs:192-200`; `SpawnLogModule.java:152-156`), the action
  executor (`skyframe_action_executor.rs:1771-1786`; `SkyframeActionExecutor.java:458-460`), the
  output checker (`output_checker.rs:136-139`, called from `skyframe_executor.rs:1301-1307`;
  `SequencedSkyframeExecutor.java:491-492`). `compute_digest` takes the provider
  (`spawn_log_context.rs:353-392`).
- **`SymlinkTreeStrategy`** gets the module's output service when the command has one
  (`execution_tool.rs:916-924`; `ExecutionTool.java:184`). Read whole.
- **`RemoteOutputTree`** (`action_execution_context.rs:582-600`) is now a marker type; its tree
  operations are removed with their one test. I checked that the commit's landing runs compiled
  (the owners' logs), not every former caller.
- **`spawn_log_module_xattr_test.rs`** (new, skimmed: header, the two helpers, the six tests by
  name and assertion). Blaze-only tests of a method without a JUnit test at the pin.
- **F-1 (S3, marked). The remote output-service integration test**
  (`blaze_buildtool_testing/tests/bazel_output_service_integration_test.rs`, read :1-120 and
  :255-515). Its expected values come from reading `BazelOutputService.java`, not from the
  oracle, and the file says so itself (:7-8: an oracle probe is owed). They do not come from
  Blaze either: the assertions are the Java's calls (StartBuild first, FinalizeBuild last, the
  build id, the locator's type, the digest of `foo`). So it is a marked gap, not an expectation
  taken from Blaze. The owner's notes say an oracle run of the probe tool
  (`scripts/remote/output-service-probe`) was made at 08:31 and compared equal
  (`~/.cache/blaze/work/remote-9/ofs-probe/compare-1223.txt`, whose first lines I read), and
  that the step that pins the test to it landed after the commit. Not in the commit; not
  counted.
- **F-S4-1.** The commit message calls this "the remote output-service test from the oracle".
  At the commit the test's own header says the opposite.
- **F-S4-2.** `skyframe_action_executor.rs:1771-1774` and `output_checker.rs:68-72` describe a
  `None` as "the syscall cache"; the caller's fallback was not re-read in this pass.

## What I read, skimmed, and did not read

- **Read whole:** the diff of the seven C-1 files; `transitions.rs` (analysis) :300-600,
  :1236-1350, :1976-2137; `starlark_transition.rs` (analysis) :630-915;
  `blaze_build_config/src/starlark_transition.rs` :1225-1420; `build_arena.rs` :1-330;
  `starlark_callable.rs` :1-135; `dispatcher.rs` :262-372, :1455-1510; `incremental.rs`
  :2240-2310; the engine diff (`evaluator.rs`, `environment.rs`, `tests.rs`);
  `docs/skyframe-restart-r15.md`; the diff of `blaze_sky_exec`, `blaze_buildtool`, and of
  `blaze_exec/src` in the range; the 58b report; `PORTING.md`.
- **Skimmed:** `abort_wake_test.rs` (names and assertions; it is the file of my 58b opinion);
  `spawn_log_module_xattr_test.rs`; the memo tables of the list above marked "the type";
  the owners' state files at the places root named; the five run logs (result lines and
  failure lines).
- **Not read:** `docs/STATUS.md` and `docs/decisions.md` beyond :6536-6640; the two replay
  binaries beyond their two-line hunks; `spawn_log_compact_test.rs` and
  `spawn_log_expanded_test.rs` beyond their hunks; `repository_module.rs:369`; the other
  crates of the commit (the configuration, packages and analysis changes outside the seven
  files; the test ports; the log calls); the working tree.

## State of the four conditions of 58b

1. **A-4:** met.
2. **Second half of B-4:** not met; unchanged at the commit.
3. **A-15:** not met at the commit; a mark is staged outside it.
4. **A-10 and the gate:** hold.

## Verdict

**PASS**, bound to `5ddb36c915a6c05a4366684dc0898af2a90f3413`.

No blocking finding. The STOP of 58b is lifted: C-1 is fixed by the code at this commit.

Conditions (this role reads the next checkpoint against them):

1. **B-4, second half** lands (`skyframe_action_executor.rs:1482-1503` reads the options, as
   `SkyframeActionExecutor.java:355-357`), or the user's decision on it is recorded in
   `docs/decisions.md`. This is its third carry. At the next checkpoint an open B-4 without
   either blocks.
2. **A-15** is marked in the code at the next checkpoint (the staged text is enough for that)
   and fixed as its own step after A-4b, as root ruled. Neither marked nor fixed at the next
   checkpoint blocks.
3. **A-4b** lands before 0b-3, and **B-6** lands with its test (the caller of
   `new_evaluations_prevented`).
4. The standing rule **A-10** and the gate continue.
5. **Two tests are added:** one that converts the same user transition in two commands of one
   server with a kept graph (N-1), and the output-service test pinned to the oracle's record
   with its PORT line removed (F-1).
