# Re-check: aquery's parallel output (query-6, step d3 re-cut; I3's MB; the patch owner's F2)

Date: 2026-12-23 (read 16:02 to 16:13 MST). Reviewer: read-only (Fable 5.2), the same role as
`docs/reviews/2026-12-23-aquery-parallel-output-d3.md` (STOP on `a32c7e1c`). Nothing was run: no
Cargo, no tests, no Bazel, no Blaze. Every statement about behaviour comes from reading. The one
thing executed was `patch` on copies in my scratchpad, to check that tree plus diff gives the
staged files.

## Verdict

**PASS**, bound to these sha256 sums, hashed before reading:

| What | sha256 |
| --- | --- |
| `~/.cache/blaze/work/query-6/d3r/step3r-cquery.diff` | `e28e4ecd4c5df460412570023487af822dff133e19cd91df33c88392bb7842fd` |
| `~/.cache/blaze/work/query-6/d3r/step3r-actions.diff` | `a7ceaf05b0a788e2035cb36cfa566eeb3032f5f54d71d0c0a4ee5caf71dab986` |
| `~/.cache/blaze/work/i3/mb/mb.diff` | `00277147bb3141f5a76d73ea75f5641bd83b875192f57c40fc6e8b535116a656` |
| F2 diffs: `f2-actions.diff`, `f2-cquery.diff` | `36fadf4e86b6152666c27e7d36cf79c35930d1707d85329bd0b4412ebcd4c361`, `9e5dce09a7edf3ac44554b7fea67572844420d94efcb00a49a2a47b6ad802f08` |

F2 tree files as I hashed them (16:02 and again 16:13, unchanged):

| File | sha256 |
| --- | --- |
| `crates/blaze_actions/src/actions/action.rs` | `4b0644fee82aa3e769fc975515be44a8b6f36f9272ed77bc337d6c8009d295d3` |
| `crates/blaze_actions/src/analysis/actions/template_expansion_action.rs` | `9d1417bc2e45f720be766c8a87fb9bdabf03df3c02a1019f1b76202c8f62d8ef` |
| `crates/blaze_actions/src/skyframe/actiongraph/v2/action_graph_dump.rs` | `c300372c37d886a0315f606946461bb223989f8b53090420dca688fdb67ab49b` |
| `crates/blaze_actions/tests/oracle_aquery_dump.rs` | `dd1b8ebbe6a34ad4e0181424a4589055c9cc80a919d3801490f7586db76a29a9` |
| `crates/blaze_actions/tests/template_expansion_action_test.rs` | `0dbb70ced39de8cb68301df7a6f3b66e97c4818dad891859d61398fec914e036` |
| `crates/blaze_cquery/src/aquery/action_graph_text_output_formatter_callback.rs` | `1d921a4daff6b9c92b8db710f689eb80dab141e92376da028c11c847087ac4b3` |

MB, tree against staged copies. At 16:02 the three tree files still had the base sums
(`20edb079…`, `5b46faf0…`, `1e734e9d…`). At 16:13 they equal the staged copies:

| File | tree = staged |
| --- | --- |
| `crates/blaze_util/src/concurrent/blocking_queue.rs` | `e785decdbe917f93985e6c94981f92adce17f3de87132bbebb3ac79ff2d07a22` |
| `crates/blaze_util/src/concurrent/blocking_stack.rs` | `2bcc8af954c1c99a1215079c53c57efc213de0aa361a7f46fe62ef1f8b61335a` |
| `crates/blaze_util/src/concurrent/fork_join_pool.rs` | `3b12d6323794324a32cb00c4b8e59b8a7115feb7b58f5efc8568b908f7fdb670` |

So MB landed while I read, and the verdict on F1's engine half holds for the tree.

Query-6's re-cut is not landed (tree: callback `a7e2e671…`, env `df1762dc…`, processor
`449ec947…`, the bases the author names). Tree plus `step3r-cquery.diff` and
`step3r-actions.diff`, applied to scratch copies, gives exactly the seven staged files
(`17e7120b…`, `7ee786fb…`, `880dd463…`, `bec1c907…`, `c4433160…`, `099e1722…`, `0200184a…`).

Blocking findings: none. F1, F2, F3 and F4 are fixed, and I found no new S1 or S2 in the re-cut,
in MB or in F2.

Not blocking: N1 to N3 (S3), N4 to N7 (S4), N8 (a note for root), P5 (an older S2 outside the
verdict). P1, P2 and P4 are not made worse.

Condition of the PASS that is not mine to check: nothing was compiled or run by me. The landing
run must include query-6's two one-slot tests, which hang for two minutes and fail on a tree
without MB (it is there now).

Short names, as in the first review:

- `callback.rs`, `processor.rs`, `env.rs`: the staged copies under
  `~/.cache/blaze/work/query-6/d3r/new/`; line numbers are theirs.
- `Callback.java` = `query2/aquery/ActionGraphProtoOutputFormatterCallback.java`,
  `Handler.java` = `skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java`,
  `Sequenced.java` = `skyframe/SequencedSkyframeExecutor.java`.
- `queue.rs`, `stack.rs`, `pool.rs` = `crates/blaze_util/src/concurrent/{blocking_queue,
  blocking_stack, fork_join_pool}.rs` in the tree (equal to MB's staged copies).
- JDK files under `~/.cache/blaze/work/jdk-skew-audit/25.0.1/java.base/java/util/concurrent/`,
  cited by line and described in my own words.

## Findings, ranked

No S1. No S2 inside the verdict.

### N1 (S3) No test fills the queue on a one-slot pool

- `callback.rs:1473` and `processor.rs:447` run one task that puts one message into a queue of
  capacity 64 (`callback.rs:1192`, `processor.rs:370`). The consumer's wait in `take` is
  exercised; a producer's wait in `put` is not.
- The product at one processor has capacity 2 (`callback.rs:261`, `Callback.java:51`), and one
  action alone gives more than two messages (target, rule class, configuration, path fragments,
  artifacts, dep set, action). So the real case of F1, the consumer and a producer taking turns
  on one slot with both waits, is run by no test. MB's put test (`queue.rs:521`) has no consumer
  task in the pool.
- I traced that case by hand (one task, five messages, capacity 2, one slot) through
  `queue.rs:81-132`, `pool.rs:1240-1310`, `:1429-1452`, `:1651-1658`: it ends. See A, F1.
- Wanted: a test at the seam with parallelism 1, a queue of capacity 2 and one task that puts
  ten messages, expecting all ten in order. It is the first thing I would add.

### N2 (S3) `process_output_in_parallel` and the task building of `dump_skyframe_state_in_parallel` have no test

`callback.rs:110-126` and `processor.rs:621-679`. The author says so. Read line by line against
the Java; no difference found. See E.

### N3 (S3) F2's test checks the error kind only

`crates/blaze_actions/tests/template_expansion_action_test.rs:564` expects
`ErrorKind::NotFound` and marks the message "not oracle-checked". An oracle route exists: a
template source file with mode 000 under `aquery --output=proto`, `text` and `jsonproto` gives
Java's message on each path. The expectation is not taken from Blaze, so this is a missing
oracle check, not F4 again.

### N4 (S4) A sentence of MB's PORT note says more than the code does

`queue.rs:106-108`: "Both start a worker for queued tasks when the blocking thread was the
pool's last running one." That holds for a pool with no budget, which is every pool aquery
makes. For a pool with a `SpareThreadBudget` at its cap, a block with `force` false starts no
worker (`pool.rs:1543-1549`; `queue.rs:126` passes false). Today no caller waits in `take` or a
bounded `put` on a worker of a budgeted pool for something a queued task of that pool must
produce (callers listed under C). If one is added, it has F1's hang. The sentence should name
the budget.

### N5 (S4) One expectation without its mark

`callback.rs:1488-1491` expects `"artifacts {\nid: 1\n}\n"` with no "not oracle-checked" mark;
the twin at `processor.rs:471-476` has it.

### N6 (S4) A test that reads its output back with Blaze's own parser

`callback.rs:1260-1286` decodes the streamed output with `parse_delimited_from` and compares
ids. A framing error that Blaze writes and reads the same way would pass. The proto test at
`callback.rs:1294` shows the better form (literal bytes).

### N7 (S4) Markers on `add_task_to_queue`

`callback.rs:849-852`: four markers; the three `create` methods are struct literals inside the
function. By the ruling they are either one `PORT: skipped (rust-idiom)` line, as at
`callback.rs:150` and `:893`, or prose. The first review let this form pass; said for
completeness.

### N8 (note for root) Order and ids of the streamed outputs after the re-cut

With the re-cut, `proto`, `streamed_proto` and `textproto` output of a result with two or more
values depends on how the tasks interleave, and so do the ids. That is Java's behaviour
(`Callback.java:164`, `BaseCache.java:46-70`), so it is not a finding. Two consequences:
`scripts/textproto/compare`'s `aquery_proto` and `aquery_textproto` pairs can differ from run
to run on both sides; the gate's `aquery_actions` surface uses `--output=jsonproto`
(`scripts/oracle/README.md:98`), which stays sequential and is not affected.

### P5 (older, S2 by rank, outside the verdict) The jsonproto handler's `close`

`crates/blaze_actions/src/skyframe/actiongraph/v2/aquery_output_handler.rs:147-159` (staged):
`close` returns the error of a failed write and flushes the stream. Java's
`MonolithicOutputHandler.close` (`MonolithicOutputHandler.java:81-84`) prints through a
`PrintStream` made without auto-flush: a write error is swallowed and the underlying stream is
not flushed. Same kind as F3, masked the same way (the callers flush right after). The re-cut
changes these lines only for the receiver and the mutex; it does not make this worse.

## A. F1 to F4

### F1: fixed (both halves)

**Java.** A pool worker in `LinkedBlockingQueue.take` or `put` waits on a lock condition
(`LinkedBlockingQueue.java:343`, `:435`); the untimed wait goes through the pool's managed
block on a worker thread (`locks/AbstractQueuedSynchronizer.java:1734-1752`,
`ForkJoinPool.java:4303-4311`); the timed wait parks without it (`:1786-1805`). I read all
three again.

**MB (landed).**
- `queue.rs:112-132` `wait_untimed`: checks the guard under the lock, and only if a wait is
  needed gives the lock up, checks the interrupt flag, and waits inside `managed_block(false,
  ..)`, where the guard is checked again under the lock. `put_bounded` (`:81-91`) and
  `take_front` (`:157-159`) use it; `stack.rs:83` takes through `take_front`. The timed poll
  (`queue.rs:165-177`) does not, as Java.
- Interrupt behaviour is unchanged: `take` and `put` of the queue check the flag on entry
  (`queue.rs:277-282`, `:81-86`), the stack's `take` only when it must wait, as the JDK's
  plain lock plus await does.
- Rulings (A) and (B) are in the text: `pool.rs:1041-1043`, `queue.rs:104-110`.

**Query-6's call sites.** `callback.rs:276` makes the queue with
`LinkedBlockingQueue::with_capacity(blocking_queue_size())`; `callback.rs:452` and
`processor.rs:690-693` make the pool with `new_named_pool(name, parallelism)`; the consumer
calls `queue.take()` (`callback.rs:914`), producers `queue.put()` (`callback.rs:879`), the
command thread `queue.put()` of the pill (`callback.rs:835`). No call site wraps a wait itself,
which is right: the block is in the queue.

**Tests and types.** aquery's route: `LinkedBlockingQueue` (bounded) and `ForkJoinPool` from
`new_named_pool`. MB's five tests:

| Test | Queue | Pool |
| --- | --- | --- |
| `queue.rs:496` take lets a queued task run | `LinkedBlockingQueue::new()` (unbounded) | `new_named_pool(.., 1)` |
| `queue.rs:521` bounded put lets a queued task run | `LinkedBlockingQueue::with_capacity(1)` | `new_named_pool(.., 1)` |
| `queue.rs:556` timed poll keeps its slot | `LinkedBlockingQueue::new()` | `new_named_pool(.., 1)` |
| `queue.rs:578` take inside a block blocks once | `LinkedBlockingQueue::new()` | `new_named_pool(.., 1)` |
| `stack.rs:182` stack take lets a queued task run | `BlockingStack::new()` | `new_named_pool(.., 1)` |

Same queue type and same pool constructor as aquery's route. The take tests use the unbounded
queue; the wait path (`take_front` to `wait_untimed`) is the same for both, and the bounded
queue's signal after a managed take (`queue.rs:284`) is run by query-6's one-slot tests
(`callback.rs:1473`, `processor.rs:447`), which go through `process_tasks_in_parallel` and
`run_skyframe_state_tasks` with parallelism 1. Gap: N1.

**The author's argument, judged against the code.** It holds. In detail:

- A thread in `take` or `put` that must wait has given its slot back before it waits
  (`pool.rs:1048-1067`, `begin_block` `:1274-1277`), and `begin_block` starts a worker when
  tasks are queued, a slot is free and the pool is under its limit (`:1307-1310`, `:1216-1226`).
  aquery's pools have no budget (only the evaluator sets one), so `add_worker` never refuses.
- A slot is taken by a new task only when no returning thread waits (`slot_free`, `pool.rs:1205`,
  used at `:1654`). A returning thread proceeds when a slot is free and the live workers fit
  (`:1435`). Every change that can make that true wakes it: a block beginning (`:1304-1306`),
  a task ending (`:1733-1735`), a worker ending (`:1929-1932`).
- A worker beyond the lowered limit ends before it takes a task (`:1651-1653`), and
  `end_block_wait_for_slot` wakes idle workers first (`:1432`), so the second clause of `:1435`
  cannot wait on an idle worker for ever. A worker that runs a task either ends it or blocks in
  `put`, which raises `blocked` and satisfies the clause.
- The signals that `put_bounded` (`queue.rs:89`) and `take` (`queue.rs:284`) give after their
  wait come only after the thread has its slot again. I looked for a deadlock in that delay
  (the consumer asleep on an element it was not told of, the producer waiting for a slot). There
  is none: the slot holder at that moment is a running task, which ends (the returning thread
  then gets the slot and signals) or puts (its own put signals at once when it need not wait).
  The element's state change is made under the queue's lock, so a signal after the unlock is
  not lost.
- No lock is held across a wait in `put`: the id tables release their mutex before they emit
  (`known.rs:49-57`, callers), the param-file map is locked per access (staged
  `action_graph_dump.rs:257-261`, `:327-332`). `stop_consumer` holds the exit lock across the
  pill's `put` as Java does (`Handler.java:124-125`); the consumer needs that lock only after
  it has taken the pill, when the command thread is in its wait.

Interleavings by parallelism:

- **1.** Traced by hand: consumer blocks in `take`; a second worker starts for the task; the
  producer fills the queue and blocks; the consumer returns, takes, signals; they alternate;
  at the task's end the extra worker ends, the consumer takes the slot, blocks again; the pill
  comes from the command thread, the consumer returns on a free slot and ends. No hang. One
  thread runs at a time. While one producer is between its wake-up and its return, the
  consumer's next block can start a third worker for the next task, so two tasks can be in
  progress at once (one running, one waiting for the slot). Java has the same case: the
  compensation step makes a worker when the consumer blocks while the producer's count is still
  down (`ForkJoinPool.java:2186-2222`).
- **2 and N.** The same rules; at most `parallelism` threads hold a slot (`running`, raised
  only at `pool.rs:1439` and `:1658`, both guarded, and at `:1341`, which restores the count after a thread failed to start). Java with N of 2 or more lowers its active
  count at a block instead of making a thread while another worker is active, so it runs N-1
  producers beside a waiting consumer where Blaze can run N. Blaze never runs more than
  `parallelism` unblocked tasks; Java can for a moment (the returning thread).
- **Starvation.** Queued tasks wait while a thread is returning; returning threads are the
  consumer and the producers in progress, a bounded set, and each of them blocks again or ends.

Hangs that remain are Java's and are noted as PORT in the re-cut: a producer in `put` on a full
queue after the consumer died (`callback.rs:846-848`), `stopConsumer` in the same state or
after the consumer's `finally` (`callback.rs:819-822`), the consumer left in `take` after an
interrupt (`callback.rs:407-410`).

**Difference (B)** changes timing only. The set of outputs Blaze can give is the set Java can
give: any interleaving of the tasks' message sequences, each in its own order, with the ids
that follow. How likely each is differs. A cost that follows from (B) and the limit: on one
slot each hand-over between consumer and producer at a task's end ends one OS thread and
starts another (`pool.rs:1651-1653`, `:1307-1310`).

### F2: fixed

- Rust: `action.rs:239-249` `AqueryTemplateError { Io, Eval }`; `template_expansion_action.rs:312-329`
  returns `Io` for the read and `Eval` for a substitution, content first, as
  `ActionGraphDump.java:281` then `:283-291`; `action_graph_dump.rs:469-479` maps `Io` to
  `ActionGraphDumpError::Io` and `Eval` to `TemplateExpansion`.
- Java: `AqueryUtils.java:111-118` throws the read's `IOException`, which leaves
  `dumpSingleAction` as it is (`ActionGraphDump.java:281`); only a substitution's
  `EvalException` is wrapped (`:284-291`).
- Text callback: `action_graph_text_output_formatter_callback.rs:322-330` maps `Io(e)` to
  `Io(e)` and `Eval(m)` to an I/O error with `m`; Java lets the `IOException` pass (`:332`)
  and turns the `EvalException` into `new IOException(e.getMessage())` (`:125-126`). The
  function's caller passes `Io` on (`:112`).
- With the re-cut the parallel paths agree: `ActionGraphDumpError::Io` becomes
  `TaskException::Io` (`callback.rs:306`), the root cause `Io` (`:359`), thrown as itself
  (`:481-483`, `Callback.java:180`; `processor.rs:721-723`, `Sequenced.java:618`). The crash of
  the first review's F2 is gone. Test: `template_expansion_action_test.rs:564` (N3).
- No new defect found. All three implementors of the hook have the new type (`action.rs:729`,
  `template_expansion_action.rs:312`, `tests/oracle_aquery_dump.rs:112`).

### F3: fixed

- Rust: `callback.rs:748-754` writes the buffered bytes when there are any and does not flush
  the stream; `close` for the proto output calls only that (`:1048`).
- Java: `Handler.java:163`. protobuf's stream encoder writes its buffer on `flush` only when it
  holds bytes and does not flush the stream (`CodedOutputStream.java:2851-2856`, `:2941-2946`
  in the copy named under D).
- Test: `callback.rs:1294-1317`, literal bytes and a sink whose flush fails.
- `streamed_proto` flushes the stream and reports its error; `textproto` flushes and drops the
  error (`callback.rs:1049-1054`), as `Handler.java:166` and `:169` with a `PrintStream`.

### F4: fixed

`callback.rs:1325-1352`: the expected text is a literal. I compared it with lines 67-75 of
`~/.cache/blaze/work/query-6/tp-oracle/textproto.txt` (`5ed1a8f4…`; slice `d7af7d42…`): equal,
byte for byte. The record's stderr shows a Bazel 9.3.2 server and exit 0.

## B. F5 to F12

- **F5** addressed: the unchecked-with-cause case is in the note (`callback.rs:349-351`). The
  gap itself stays (S3; Blaze's `Throwable` holds no cause).
- **F6** addressed: `callback.rs:341-348` now says Java handles a handled cause and the port
  throws the `IllegalStateException`.
- **F7** addressed in part: through the pool now a producer's `IOException` (`:1373`), an
  interrupt (`:1385`), a command-line expansion (`:1355`), a failed substitution (`:1413`), an
  interrupt of the waiting thread (`:1437`), the proto bytes and `close` (`:1294`); five tests
  for the skyframe-state mapping (`processor.rs:382-476`). Still unreached, as the author
  lists: `stopConsumer(true)` interrupted, the shutdown, output dropped by `stop(true)`, the
  flush at 16384 bytes, the skyframe-state interrupt out of `invokeAll` or `get`, the task
  building (N2).
- **F8** addressed: all 17 tests carry `blaze_only_`; marks at `callback.rs:1408`, `:1426`,
  `processor.rs:426`. One mark missing: N5.
- **F9** addressed: `as_consuming` (`:231-234`), `get_root_cause` (`:334-353`),
  `run_tasks_with_consumer` (`:399-411`), `process_tasks_in_parallel` (`:444-447`) have prose;
  `poison_pill` one marker (`:596`); `env.rs:135` keeps the marker, `get_aspect_values_in`
  has prose (`env.rs:265-268`). Left: N7.
- **F10** addressed: the in-body cites are prose (`callback.rs:460-493`, `processor.rs:705-734`).
  Older lines with the old form outside the hunks are listed by the author for a later step.
- **F11** addressed: `to_tasks` runs after the consumer is submitted (`callback.rs:416-417`);
  `BLOCKING_QUEUE_SIZE` is read once (`:257-262`); the note at `signal_all` (`:919-922`); the
  two `PORT: skipped` lines (`:150`, `:893`).
- **F12** addressed: `callback.rs:372-373`.

## C. New S1 or S2

None found. What I looked at beyond the old findings:

- **Re-cut, cquery.** `process_single_entry` (`callback.rs:174-212`) against `Callback.java:134-150`;
  `run_tasks_with_consumer` (`:411-429`) against `Callback.java:163-170` and
  `Sequenced.java:605-612`; `map_execution_failure` (`:470-495`) against `Callback.java:173-183`;
  `stop_consumer`, `add_task_to_queue`, the consumer (`:824-976`) against `Handler.java:118-215`;
  the three print functions against `PrintTask.java:54-135`; `close(fail_fast)` and
  `process_output` (`:1084-1150`) against `Callback.java:106-132`. The sequential branch still
  maps `Io` as itself and the two expansion exceptions to an I/O error with their message
  (`:1143-1146`).
- **Re-cut, actions.** `Arc` handles for the filter and the handler, `close(&self)`, the print
  stream under a mutex. `MonolithicOutputHandler::close` takes the container's lock for the
  print and releases it before it locks the stream (the guard is a temporary), so the two
  locks are never held together. Output and order of the sequential path are unchanged.
- **Re-cut, env.** `get_aspect_values_in` (`env.rs:269-306`) is the old body moved, with the
  graph as argument; `get_aspect_value(graph, key)` exists in the tree
  (`post_analysis_query_environment.rs:255`). `WalkableGraph` is `Send + Sync`.
- **MB.** Other callers of the waits it changes: `thread_pool_executor.rs:285` (a thread pool's
  own worker, no slot), `worker_multiplexer.rs:558` and `:703` (a sender thread, no slot),
  `AbstractQueueVisitor`'s stack (the same thread pool). Slots are held only by pool workers
  and by the evaluator's compute threads (`blaze_skyframe/src/evaluator.rs:4868`). So today MB
  changes behaviour for aquery's pools only. N4 is the latent case.
- **F2.** See A.

## D. The first review's "not checked" list

- **Can the command thread be a pool worker at `submit`, `invoke_all`, `get`?** No, by
  reading. `process_output` is reached from `do_post_analysis_query`
  (`post_analysis_query_processor.rs:122`), called by `AqueryProcessor::process`
  (tree `aquery_processor.rs:318`), which `BuildTool` calls after the analysis has returned
  (`blaze_sky_top/src/build_tool.rs:1169`); `dump_action_graph` is reached from
  `aquery_command.rs:185` and from the after-build hook (`build_tool.rs:1225`). None is inside
  a pool task or a Skyframe function. Pools are made only by the evaluator, the invalidator and
  the quiescing executors (search of `crates/` for the three constructors); no command runs on
  one. blaze_cquery and blaze_query_engine start no thread. So the guards at `pool.rs:662`,
  `:682`, `:882` do not fire. A managed block on the command thread (the pill's `put`) finds no
  slot and just runs (`pool.rs:1052-1054`).
- **The id tables under concurrent tasks.** `known.rs:49-57`: one mutex over the lookup and the
  store, the id from the counter under it, the proto made and emitted after the lock. Java
  takes the id under the cache's monitor and emits after it (`BaseCache.java:46-70`). Same
  results, and the same consequence in both: a message can be queued before the message that
  defines an id it uses. The nested-set table recurses without the lock (`known.rs:163-186`).
  The param-file map: Java fills a plain map from the tasks with no lock; Blaze locks each
  access; whether a reader's task sees a writer's entry depends on timing in both.
- **Order of streamed messages against the oracle's.** Not fixed in Java for two or more
  values; see N8. For one value, or one task at a time, the order is the task's own, which the
  sequential path already gave.
- **The Latin-1 text path.** Read at the call: one `write_all` of `latin1_encode_lossy(text)`
  per task (`callback.rs:716-719`), errors dropped as a `PrintStream` does. The text format
  itself (`message_to_string`) is blaze_protos', with its own oracle tests; I did not read it.
- **The jsonproto handler under `close(&self)`.** Read; see C and P5.
- **The protobuf flush question.** The copy the first review read is protobuf 33.4
  (`version.json` and `MODULE.bazel` in
  `~/.cache/blaze/repo-cache/contents/c8d36835…/7f1cd7cb-…/`), the version Bazel 9.3.2 pins
  (`MODULE.bazel:26` of the pinned tree). Bazel's patch to it (`third_party/protobuf.patch`)
  does not touch `CodedOutputStream`. So the source the oracle was built from is the source
  read. The jar inside the oracle binary was not opened.

## E. The two functions no test reaches

Rank: **S3** (N2). It is stated honestly and the code under the seams is tested. Read line by
line:

`process_output_in_parallel` (`callback.rs:110-126`) against `Callback.java:152-188`:
- `:154-155` the cast: the argument (`as_consuming`, `callback.rs:1122`).
- `:156` profiler task "process partial result": `callback.rs:118`.
- `:158` the option write: not written, with root's PORT line (`callback.rs:120`).
- `:159-160` the pool "aquery" with the processor count: `callback.rs:123`, `:452`.
- `:162-170`, `:171-183`, `:184-186`: below the seam (`:447-466`), tested.
- `toTasks` (`:190-196`): `callback.rs:129-145`, one task per value in order; the task owns
  handles of the dump, the graph and `use_aspects` (PORT note `:152-153`).

`dump_skyframe_state_in_parallel` (`processor.rs:621-679`) against `Sequenced.java:564-628`:
- `:570-577` the loop and the null value: `processor.rs:630-634` (order: `dump_keys`, the older
  java-hash-order note).
- `:578-587`: the class test on the command thread (`processor.rs:635-637`), the lookup-key
  test and the dump inside the task (`:640-647`, `:544-562`).
- `:588-599`: the two casts and the base value's lookup on the command thread
  (`processor.rs:652-657`, `:586-601`), the dump inside the task; a missing base value fails
  inside the task with the null-pointer text (`:568-577`), where Java's fails.
- `:601-603` pool "action-graph-dump": `processor.rs:674-678`, `:690-693`.
- `:604-627`: below the seam (`:685-733`), tested, except the interrupt out of `invokeAll` or
  `get` (`:703`).

What an S1 could hide in there, and what I found for each:
- The command thread as a pool worker: ruled out (D).
- A processor count of 0 (pool and queue would be refused): `available_processors` follows the
  JVM's count; its lower bound was not re-derived by me.
- Captures that do not compile as `Send + 'static`: a compile question, for the landing run.
- The product's capacity and parallelism, which the tests replace: N1.

## F. P1, P2, P4

Not made worse.
- **P1** (`processor.rs:160`): unchanged text. The parallel path never returns
  `TemplateExpansion` (it ends at `processor.rs:734`, as `Sequenced.java:621`), so P1 stays
  where it was, on the jsonproto path.
- **P2** (`processor.rs:147`, `:929`): `close` still only after a dump that succeeded.
  For `proto` the buffered tail was lost before the re-cut too (the tree's handler buffers).
  For `textproto` the re-cut is better: the tree's handler held all text until `close`; the
  re-cut prints each task as Java's `PrintStream` does.
- **P4** (`callback.rs:189-192`): the same check at the same place, now inside a task on the
  parallel path. Its panic comes back through `get` and is thrown again on the command thread
  (`callback.rs:490-492`), which is what Java's `throwIfUnchecked` does with the
  `IllegalStateException`.

## Not checked

- Nothing was compiled or run. That the re-cut compiles against the tree with MB and F2, and
  the 17 new tests of blaze_cquery and MB's five, are for the landing run.
- The pool beyond what aquery's route and MB touch: parks with the continue flag, lent slots,
  resume tickets, the budget's implementations.
- The oracle binary's protobuf jar (only the pinned source).
- `message_to_string` and the JSON printer.
- The lower bound of `available_processors`.
- The I/O error's message for an unreadable template on any path (N3), and whether Blaze's
  `get_template_content` gives Java's text.
- `dump_keys` and its java-hash-order note (older).
- Reflection readers of `AqueryOptions` (as in the first review).
- `KeyedConfiguredTargetValue`, `ConfiguredTargetValueAccessor.getAspectValues` against its
  Java (moved unchanged).
- The files under `~/.cache/blaze/work/query-6/d3r/` other than the two diffs, `new/` and
  `findings-to-hunks.md`.

## What I read

- `AGENTS.md`, `PORTING.md`, `docs/reviews/2026-12-23-aquery-parallel-output-d3.md`.
- Diffs, whole: `step3r-cquery.diff` (callback's source and tests in the staged copy, env and
  processor as hunks), `step3r-actions.diff`, `mb.diff`, `f2-actions.diff`, `f2-cquery.diff`.
  `findings-to-hunks.md` as an index.
- Staged: `callback.rs` whole; `action_graph_dump.rs` whole; `aquery_output_handler.rs:108-160`.
- Tree: `queue.rs` and `stack.rs` whole; `pool.rs:1-345`, `:475-560`, `:650-1100`,
  `:1185-1460`, `:1519-1830`, `:1866-2058`; `interruptible_wait.rs`; `named_fork_join_pool.rs:1-80`;
  `known.rs` whole; `template_expansion_action.rs:270-332`;
  `action_graph_text_output_formatter_callback.rs:84-116`; the tree's
  `action_graph_proto_output_formatter_callback.rs:160-300` (the handler the re-cut replaces);
  `aquery_processor.rs:132-165`, `:278-308`; `post_analysis_query_environment.rs:255-260`,
  `:1015-1100`; `blaze_sky_top/src/build_tool.rs:1155-1300`;
  `blaze_skyframe/src/evaluator.rs:4835-4880`; `local_host_capacity.rs:99-125`.
- Java at the pin: `Callback.java:50-215`; `Handler.java:40-217`; `PrintTask.java`;
  `AqueryConsumingOutputHandler.java`; `AqueryOutputHandler.java`; `BaseCache.java`;
  `MonolithicOutputHandler.java`; `ActionGraphDump.java:140-340`; `AqueryUtils.java:105-119`;
  `ActionGraphTextOutputFormatterCallback.java:96-130`, `:322-350`; `Sequenced.java:540-700`;
  `buildtool/AqueryProcessor.java:55-200`.
- JDK 25.0.1: `locks/AbstractQueuedSynchronizer.java:1728-1812`; `ForkJoinPool.java:2180-2226`,
  `:4296-4336`.
- protobuf 33.4 (repository cache copy): `CodedOutputStream.java:2851-2856`, `:2941-2946`,
  checked for which calls they make; `version.json`; Bazel's `third_party/protobuf.patch`
  (file list).
- Oracle record: `tp-oracle/textproto.txt:60-80`, `textproto.err`.
- `scripts/oracle/README.md` (the aquery rows), `scripts/textproto/compare:325-345`.
