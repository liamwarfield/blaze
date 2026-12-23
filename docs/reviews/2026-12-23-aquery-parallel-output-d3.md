# Review: aquery's parallel output (query-6, step d3)

Date: 2026-12-23. Reviewer: read-only (Fable 5.2). Nothing was run: no Cargo, no tests, no
Bazel, no Blaze. Every statement below about behaviour comes from reading.

## Verdict

**STOP**, bound to `step3-cquery.diff` sha256
`a32c7e1c12b1eca7124842af216c30c2530b493b24f1f698e481e61e1f15da93` (checked before reading).

Blocking: **F1** (S1), **F2** (S1), **F3** (S2), **F4** (S2).
Not blocking: F5 to F7 (S3), F8 to F12 (S4), P1 to P4 (older points outside the diff's hunks).

Reading chosen for the verdict: it covers what the diff adds or changes. A defect in lines the
diff does not change is listed under "Older defects" for root and does not bind the verdict,
unless the diff makes it worse (that is the case of F2).

The blaze_actions draft (`step3-actions-draft.diff`) was read for context only; the verdict is
not bound to it.

Staged files are named by their path in the tree; line numbers are those of the staged copies
under `~/.cache/blaze/work/query-6/d3/new/`. Short names:

- `callback.rs` = `crates/blaze_cquery/src/aquery/action_graph_proto_output_formatter_callback.rs`
- `processor.rs` = `crates/blaze_cquery/src/buildtool/aquery_processor.rs`
- `env.rs` = `crates/blaze_cquery/src/aquery/action_graph_query_environment.rs`
- `Callback.java` = `query2/aquery/ActionGraphProtoOutputFormatterCallback.java`
- `Handler.java` = `skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java`
- `Sequenced.java` = `skyframe/SequencedSkyframeExecutor.java`
- JDK files are under `~/.cache/blaze/work/jdk-skew-audit/25.0.1/java.base/java/util/concurrent/`
  (cited by line, described in my own words).

## Blocking findings

### F1 (S1) The command hangs when one processor is available

- Rust: `callback.rs:435` and `processor.rs:547` make the pool with `available_processors()`
  slots; `callback.rs:400` submits the consumer first; the consumer waits in `queue.take()`
  (`callback.rs:895`); producers wait in `queue.put()` (`callback.rs:861`).
- Java: `Callback.java:159-164`, `Sequenced.java:601-606`, `Handler.java:153`, `:188`.
- What differs. In Java a pool worker that waits in `LinkedBlockingQueue.take` or `put` waits on
  a lock condition (`LinkedBlockingQueue.java:343`, `:435`), and that wait goes through the pool's
  managed block when the thread is a pool worker (`locks/AbstractQueuedSynchronizer.java:1734-1752`,
  `ForkJoinPool.java:4303-4333`). The compensation step (`ForkJoinPool.java:2186-2222`) starts
  another worker when the blocking one is the last active worker; `NamedForkJoinPool` uses the
  four-argument constructor, which allows spare workers and keeps at least one runnable
  (`ForkJoinPool.java:2930-2935`). So Java always has a thread for the queued tasks.
  Blaze's queue waits on a plain monitor (`blaze_util/src/concurrent/blocking_queue.rs:80-90`,
  `:116-119`, `interruptible_wait.rs:57-92`) with no `managed_block`, and the diff calls `take`
  and `put` directly. A waiting worker keeps its slot, and the pool starts no worker while every
  slot is held (`fork_join_pool.rs:1203-1205`, `:1214-1224`).
- Event sequence. `available_processors()` returns 1 (one CPU in the affinity mask or a cgroup
  quota of one CPU; the function follows the JVM's count). Run `aquery --output=proto` (or
  `textproto`, `streamed_proto`, `--skyframe_state`, or the dump after a build). The pool has one
  slot. The consumer takes it and waits in `take`. `invoke_all` queues the tasks; no slot is
  free, so none starts; the command thread waits in the join for ever. Java prints the output.
- With two or more processors I found no Blaze-only hang: the consumer holds one slot and at
  least one producer runs.
- Fix lies either in the diff (the two waits inside `managed_block`) or in blaze_util (the
  queue's waits managed when the caller is a pool worker). The second is another owner's crate.
- Not run. A test with a pool of one slot would show it.

### F2 (S1) A template that cannot be read crashes the command instead of failing with an I/O error

- Rust: `callback.rs:343` maps every `TaskException::TemplateExpansion` to `RootCause::OtherChecked`,
  which ends at the panic of `callback.rs:480`; same at `processor.rs:593`.
- Java: `Callback.java:180`, `Sequenced.java:618`; `ActionGraphDump.java:281`;
  `query2/aquery/AqueryUtils.java:111-118`.
- What differs. The cquery side assumes that `ActionGraphDumpError::TemplateExpansion` always
  stands for a `TemplateExpansionException` with an `EvalException` cause. blaze_actions does not
  give that: `template_expansion_action.rs:313-316` turns the `IOException` of
  `get_template_content` into the same `Err(String)` as an `EvalException`, and
  `action_graph_dump.rs:468-471` wraps both as `TemplateExpansion`. The draft of the
  blaze_actions step does not change this.
- Event sequence. A rule with `ctx.actions.expand_template` whose template is a source file that
  cannot be read when aquery runs (missing or unreadable). `aquery --output=proto`. Java:
  `getTemplateContent` throws an `IOException`, it is the root cause, `:180` throws it again and
  the command fails as an output error. Blaze with this diff: `TemplateExpansion` becomes
  `OtherChecked` and the command panics with "IllegalStateException: Unexpected exception type: ".
  Before this diff the same input gave an I/O error (with the wrong text, see P1).
- This confirms the implementer's finding for blaze_actions (item 9 of the task). It blocks this
  diff because the diff turns a wrong message into a crash. Either the blaze_actions fix lands
  first (the `IOException` kept as `ActionGraphDumpError::Io`) or this diff does not land.

### F3 (S2) `close()` for the proto output flushes the stream; Java does not

- Rust: `callback.rs:731-736` (`CodedOutputStream::flush`: writes the buffer, then `out.flush()`),
  called from `close` at `callback.rs:1026`.
- Java: `Handler.java:163` calls `codedOutputStream.flush()`. In protobuf's stream encoder that
  call writes the buffered bytes and does nothing else, and it writes only when the buffer is
  not empty (protobuf `CodedOutputStream.java`, `OutputStreamEncoder.flush` and `doFlush`; read
  in the copy under `~/.cache/blaze/repo-cache/contents/c8d36835…/java/core/src/main/java/com/google/protobuf/`).
- What differs. Blaze adds a flush of the underlying stream. Masked today: the callers flush the
  stream right after. With a stream whose flush fails, Blaze's `close` returns the error from the
  handler; Java's `close` succeeds and the error comes from the caller's own flush.
- Fix: drop `out.flush()` from `CodedOutputStream::flush`.

### F4 (S2) One test takes its expected text from Blaze

- `callback.rs:1321` (`text_proto_prints_label_and_message`): the expected string is built with
  Blaze's `message_to_string`, the function the code under test calls (`callback.rs:546`). A
  wrong text format would pass.
- Rule: expectations come from Java or the oracle. The wrapper is Java's (`PrintTask.java:134`);
  the message text has an oracle route (`aquery --output=textproto`).
- Fix: a literal expected string, taken from an oracle record, or the mark "not oracle-checked"
  with a literal written from Java.

## Non-blocking findings

### F5 (S3) `get_root_cause` does not follow the cause chain of an unchecked exception

- `callback.rs:346`. Java's `Throwables.getRootCause` (`Callback.java:173`) walks to the end of
  the chain for every exception. A task that throws an unchecked exception with a cause (for
  example an `IllegalStateException` wrapping an `IOException`) gives Java the inner exception:
  an `IOException` is then handled, not a crash. Blaze throws the outer one again.
- Blaze's `Throwable` holds no cause, so this cannot be ported in this step. The PORT note at
  `callback.rs:330-336` names only the template and I/O chains; add the unchecked case.

### F6 (S3) The same PORT note says "either ends the command with a crash"

- `callback.rs:333-335`. That holds when the deeper root is unchecked. If the `EvalException`
  of a failed substitution has a cause that is an `IOException`, an `InterruptedException` or a
  `CommandLineExpansionException`, Java handles it (`Callback.java:174-181`) and Blaze crashes.
  I found no such throw site in `TemplateDict.java:122-181` (its own errors have no cause, and
  it turns an interrupt into a plain `EvalException` at `:156-160`), but an `EvalException` out
  of the `map_each` call can carry any cause. Correct the sentence.

### F7 (S3) Branches with no test

Of `Callback.java:171-186` and `Sequenced.java:613-627`:

- `:172` `stopConsumer(true)` interrupted: no test.
- `:175` `cause instanceof TemplateExpansionException`: cannot be reached in Java (see item 2).
- `:180` reached through the pool only for the consumer's exception; a producer's `IOException`
  only through `map_execution_failure` directly.
- `:181` only through `map_execution_failure` directly, never through the pool.
- `:183` only through `map_execution_failure` directly; no test drives a failing substitution
  through `process_output`.
- `:185` runs in every test; none checks that the pool is shut down.
- An `InterruptedException` out of `invokeAll` or `get` (the consumer left waiting): no test.
- `stop_consumer(true)` dropping queued tasks: no test checks the lost output.
- proto output: no test of the bytes, of the 16384-byte buffer or of `close`.
- `dump_skyframe_state_in_parallel` (`processor.rs:494-594`): no test at all, so none of
  `Sequenced.java:613-627` is reached, including the interrupt that sets the flag and returns.

### F8 (S4) Test names and marks

None of the nine tests ports a Java test. The pinned tree has no test that names
`StreamedConsumingOutputHandler`, `ActionGraphProtoOutputFormatterCallback`, `PrintTask`,
`AqueryOutputHandler`, `stopConsumer`, `startConsumer`, `processOutputInParallel` or
`dumpSkyframeStateInParallel` (search of `src/test`). All nine are Blaze-only and need the
`blaze_only_` prefix:

| Test (`callback.rs`) | Ports a Java test? |
| --- | --- |
| `streamed_proto_failing_sink_reports_the_sink_io_exception` (:1189) | No. Marked "not oracle-checked". |
| `streamed_proto_prints_each_message_in_one_container` (:1212) | No. |
| `a_task_command_line_expansion_exception_becomes_an_io_exception` (:1242) | No. |
| `a_task_unchecked_exception_is_thrown_as_itself` (:1261) | No. |
| `map_execution_failure_io_exception_is_thrown_as_itself` (:1276) | No. |
| `map_execution_failure_interrupted_exception_is_thrown` (:1285) | No. |
| `map_execution_failure_cancellation_is_thrown_as_itself` (:1293) | No. |
| `map_execution_failure_template_expansion_exception_is_unexpected` (:1299) | No. |
| `text_proto_prints_label_and_message` (:1307) | No. See F4. |

Marks: the cancellation text (:1293) has no oracle route and is not marked "not
oracle-checked". The text of :1299 comes from `Callback.java:183`; it has an oracle route (a
failing `map_each` under `--output=proto`) that was not used, so it needs the mark too.

### F9 (S4) Function-level markers on functions that port no method

- `callback.rs:235` `as_consuming`: cites the interface line of `AqueryConsumingOutputHandler`;
  the function is the `instanceof` test. Prose cite.
- `callback.rs:337` `get_root_cause`: cites `Callback.java:173`, not a method-name line; the
  function stands for Guava's `getRootCause`. Prose cite.
- `callback.rs:393-394` `run_tasks_with_consumer`: cites `Callback.java:163` and
  `Sequenced.java:605`, neither a method-name line. Prose cite.
- `callback.rs:430` `process_tasks_in_parallel`: cites `:159`. Prose cite.
- `callback.rs:582` `poison_pill`: the second marker (`PrintTask.java:50 create`) is on a
  consumer; the marker for `create` is at `callback.rs:832`. Drop it.
- `env.rs:135` and `env.rs:267`: both carry `ConfiguredTargetValueAccessor.java:163
  getAspectValues`. The method is now a one-line caller of `get_aspect_values_in`; one marker.

### F10 (S4) Markers inside function bodies that cite a line without the method name

`callback.rs:117`, `:120`, `:443`, `:459`, `:467`, `:471`, `:475`, `:479`; `processor.rs:546`,
`:554`, `:565`, `:576`, `:580`, `:584`, `:588`, `:592`. By the ruling of 2026-12-23 a marker
cites the line that holds the method's name; these should be prose cites. Older lines moved
unchanged have the same form (`callback.rs:189`, `:205`, which are also on consumers of
`ActionGraphDump` methods ported in blaze_actions).

### F11 (S4) Small points of order and form

- `callback.rs:126-129`: the tasks are built before the pool is made and the consumer
  submitted; Java makes the pool (`:159`), submits the consumer (`:163`), then builds the tasks
  (`:164`). `toTasks` has no effect of its own, so nothing can be seen.
- `callback.rs:253-256`: `BLOCKING_QUEUE_SIZE` is a static in Java, read once for the server;
  Blaze reads the processor count for each handler. Seen only if the count changes while the
  server lives.
- `callback.rs:900`: `signal_all` where Java calls `notify` (`Handler.java:193`). There is one
  waiter; no difference.
- No `PORT: skipped` line for the constructors `AqueryOutputTask.<init>` (`Callback.java:202`)
  and `AqueryOutputTaskConsumer.<init>` (`Handler.java:180`), which are struct literals here.

### F12 (S4) `callback.rs:359-366`

After a payload that cannot be copied is moved out, the future holds a placeholder text. No
reader exists after the catch block; say so in the comment in one line (it does, partly).

## Older defects outside the diff's hunks (for root; not part of the verdict)

- **P1** `processor.rs:160`: the message is `"Error while expanding template: {m}"` with the
  cause's message. Java uses the exception's own message (`AqueryProcessor.java:118`), which is
  always "Failed to expand template" (`ActionGraphDump.java:290`). Wrong text on the jsonproto
  path of `--skyframe_state`. S1 by rank.
- **P2** `processor.rs:141-148` and `:782-789`: `close()` is called only when the dump
  succeeded. Java closes the handler in every case (`AqueryProcessor.java:88`,
  `BuildTool.java:814-818`, try-with-resources). On a failed dump Java still writes the buffered
  tail of proto output and the partial JSON container; Blaze does not. S1 by rank.
- **P3** blaze_actions, `template_expansion_action.rs:313-316`: the `IOException` of
  `getTemplateContent` reported as a template expansion error (see F2). On the jsonproto path
  the text is also wrong: Java gives the I/O message, Blaze "Failed to expand template".
- **P4** `callback.rs:191-194`: the check that the actual target is a rule target runs once per
  value, before any action. Java's check is `ActionGraphDump.java:166`, inside
  `dumpSingleAction`, so it runs only for an action that passed the filters. A value with no
  action whose actual target is not a rule target (an alias of a file, if Blaze's
  `ConfiguredTarget::Rule` covers aliases) would panic in Blaze and not in Java. I did not
  check whether Blaze can produce that value. To verify.

## The nine items of the task

1. **Order, threads, locks.** Apart from F1, the ported methods follow Java:
   - `stop_consumer` (`callback.rs:806-824`): drain if asked, take the exit lock, put the pill
     while holding it, wait while `ready_to_exit` is false. The wait checks the condition before
     the interrupt (`interruptible_wait.rs:63-65`), as `while (!readyToExit) wait()` does.
   - Consumer (`callback.rs:891-953`): take; on the pill, lock, set, notify, return; else print
     by output type; the `finally` sets the flag without a notify (`SetReadyToExit`), on a
     return, an error and a panic.
   - `add_task_to_queue` (`callback.rs:835-864`): flag check, task by type, put, interrupt flag
     set again on an interrupted put.
   - `run_tasks_with_consumer` (`callback.rs:395-413`): submit, invoke all, get each in order,
     stop(false), get the consumer. First failure goes to the catch block.
   - Catch block: stop(true) first, then the mapping; an interrupt of stop(true) leaves as an
     `InterruptedException` (cquery) or sets the flag and returns (skyframe state).
   - `finally`: `ShutdownOnDrop` on every exit.
   - Queue capacity `2 x availableProcessors`, pill equality (`Proto { None, 0 }`), pool names
     "aquery" and "action-graph-dump": as Java.

   The three PORT notes describe real Java behaviour, and Blaze does the same:
   - Producer blocked in `put` after the consumer died (`callback.rs:828-830`): the flag is read
     before the put (`Handler.java:135`, `:153`); nobody takes from a full queue after the
     consumer's end. Java's compensation starts other workers but the blocked task never ends,
     so `invokeAll` never returns.
   - `stopConsumer` (`callback.rs:801-804`): the put waits for ever on a full queue with a dead
     consumer (`Handler.java:125`); and a thread that read the flag as false and waits is not
     woken by the `finally` (`Handler.java:126-127`, `:211-214`).
   - Consumer left waiting after an interrupt (`callback.rs:389-392`): the catch names only
     `ExecutionException`; `shutdown()` does not interrupt (`Callback.java:171-186`).

2. **Error mapping.** Matches `Callback.java:173-183` and `Sequenced.java:615-627` for the
   cases the port can express; F2, F5, F6 are the gaps. The claim about `:183` is right:
   `TemplateExpansionException` has one constructor, which takes the `EvalException` as cause
   (`analysis/actions/TemplateExpansionException.java:30-32`), and one throw site
   (`ActionGraphDump.java:290`). So the root cause is never the `TemplateExpansionException`;
   `Callback.java:175` and `Sequenced.java:617` never match; a failed substitution under a
   streamed output ends at `:183` (`:621`). `CommandLineExpansionException`: all ten throw sites
   use the one-argument constructor, so it has no cause.

3. **Write errors.**
   - proto: the consumer's write error becomes the consumer's `IOException` (as Java). The
     buffer goes to the stream at message boundaries once it holds 16384 bytes; Java flushes
     when the next piece does not fit. Same bytes, other chunk boundaries. `close`: F3.
   - streamed_proto: `write_all` error propagates, as `writeDelimitedTo`. `close` flushes the
     stream and reports its error, as Java.
   - textproto: write and flush errors dropped, as a `PrintStream` does. `close` returns Ok.
   - jsonproto `close`: blaze_actions, not reviewed.

4. **`includeCommandline |= includeParamFiles`.** Agreed for readers by name. A bare-name search
   of `includeCommandline` over the pinned tree gives: the declaration (`AqueryOptions.java:39`);
   reads at `AqueryProcessor.java:95`, `Callback.java:76`,
   `ActionGraphTextOutputFormatterCallback.java:275`; writes at `Callback.java:124`, `:158`,
   the text callback `:103` and the summary callback `:62`. The proto callback's dump reads the
   value in the constructor, before the write; the text and summary callbacks are other
   callbacks of other commands' output choice; `AqueryProcessor.java:95` is the skyframe-state
   path, which builds no callback. A reader through reflection (the options object as a map)
   cannot be ruled out by a name search; I did not look for one.

5. **Profiler tasks.** Present: "process partial result" at `callback.rs:118` (parallel) and
   `:1109` (sequential), "aqueryOutputHandler.close" at `callback.rs:1065` inside
   `if !fail_fast`. `dumpSkyframeStateInParallel` has none in Java and none here.

6. **Markers.** F9, F10. All other markers of the three files cite the right line.

7. **Tests.** F4, F7, F8.

8. **Panics and the like on a path Java supports.**
   - `callback.rs:480` and `processor.rs:593`: Java throws here too, except for the inputs of F2
     and F6.
   - `callback.rs:193` (moved, older): see P4.
   - The rest stand for an exception Java throws on the same event: `callback.rs:353`, `:599`,
     `:616`, `:618`, `:678`, `:859`, `:911`, `:925`, `:939`, `:947`, `:1033`; `processor.rs:449`,
     `:472`, `:481`, `:527`, `:534`, `:624`.
   - The pool's `check_state!` guards in `submit`, `invoke_all` and `get`
     (`fork_join_pool.rs:662`, `:682`, `:883`) fire if a caller is a pool worker. I did not check
     that Blaze's command thread is never one when it reaches `process_output` or
     `dump_action_graph`.
   - No `todo!`, `unreachable!` or `unimplemented!` in the new code.

9. **The finding for blaze_actions.** Confirmed: F2 and P3.

## What the cquery side assumes of blaze_actions

- `ActionGraphDump: Send + Sync` and `Arc<dyn AqueryOutputHandler + Send + Sync>`: the draft
  gives both by type; whether it compiles was not checked.
- `ActionGraphDumpError::TemplateExpansion` means an `EvalException` root: not given (F2).

## Not checked

- Nothing was compiled or run; the hang of F1 and the crash of F2 are from reading.
- The pool, queue and monitor ports themselves, beyond what the diff calls.
- `blaze_actions` (`known.rs`, the dump's id tables) under concurrent tasks, and whether the
  order of messages under several producers is acceptable to the oracle comparisons.
- The text format of `message_to_string` and the Latin-1 encoding of the text output.
- `MonolithicOutputHandler` and the jsonproto path, except where the diff changes a call.
- The `java-hash-order` note of `dump_keys` (older, moved).
- The protobuf version: `CodedOutputStream.flush` was read in the copy in the repository cache,
  not in the jar of the oracle.
- Reflection readers of `AqueryOptions` (item 4).
- `gen/edit_processor.py` and `gen/processor_block.rs` under `d3/gen`.
