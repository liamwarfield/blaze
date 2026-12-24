Verdict: PASS

# Review: query engine and callbacks `Send + Sync` (staged diff, locks and semantics)

## What the verdict is bound to

- Staged diff `s1real2.diff`, sha256
  `fb74b1c91d38915dadfd2a3503afe30f8cb4c295c94d026291158e125c0703c9`. I hashed it; the sum matches
  the one given.
- I rebuilt the diff from the stage directory's `orig/` and `new/` files (59 pairs, `diff -u` with
  the same labels); the result is byte-equal to `s1real2.diff`.
- The 59 files in `new/` match `approved-staged.sha256`, the 59 in `orig/` match `base.sha256`, and
  every `orig/` file is byte-equal to its tree file. The tree was at commit `ed93703a` when read.
- The diff has not been compiled in this form. The earlier version was compile-checked by the
  owner's account; two files changed since (`cquery_threadsafe_callback.rs`, code;
  `xml_output_formatter.rs`, comment only). I ran no Cargo, test, server or build.
- The verdict covers the staged diff only. A change to any staged file ends it.

## Findings

No S1, S2 or S3 finding. Four S4 findings, none blocking.

**F1 (S4) cquery `close` copies every result line before printing.**
`new/…cquery_threadsafe_callback.rs`, `close`: `self.result.lock().unwrap().clone()`. Java iterates
the list in place (CqueryThreadsafeCallback.java:93-95). The output and its order are the same; the
cost is one transient copy of the whole result list, once per command. The writer does not call
back into the callback, so holding the guard across the loop (as the XML callback does) would avoid
the copy. Same remark, much smaller, for the four summary maps and the package names.

**F2 (S4) a panic under a held guard poisons a `std::sync::Mutex`.**
Three guards live across a call that can panic: `config_cache` across the Skyframe lookup,
`query_elem` across `transform` (which panics by design when the stream fails, as Java throws
IllegalStateException at XmlOutputFormatter.java:130-132), and the aquery text map while an action's
inputs are flattened. With `RefCell` the borrow was released on unwind; now a later
`.lock().unwrap()` on the same callback panics with a poison message instead. Each callback belongs
to one command and Java treats these exceptions as a crash, so no valid input sees a difference.
It matters only to a test that catches the first panic and then uses the same callback again. I
found none.

**F3 (S4) two JDK statements cannot be checked against JDK 25 sources on this machine.**
- `TextWriter`: "the JDK guards both layers with one lock (the writer's lock object)". The local
  JDK 25 excerpts hold no `java.io` writer sources. The JDK 17 sources that are present show that
  structure: `BufferedWriter` takes the wrapped writer as its lock (BufferedWriter.java:95) and
  `OutputStreamWriter` hands itself to its `StreamEncoder` as the lock (OutputStreamWriter.java:99).
- `config_cache`: "as `computeIfAbsent` does with a null result" and "Java locks one bin". The
  first is the documented contract of the method; `ConcurrentHashMap.java` is not among the local
  JDK 25 excerpts, so "one bin" is not shown by a source I could read.
Both comments are in the owner's words and cite no JDK line; nothing is copied.

**F4 (S4) the `TargetOutputter.printed` PORT line gives the query path only.**
It says Java calls the outputter under the synchronized wrapper made at BuildOutputFormatter.java:235.
That is true for `query`. The struct's own doc two fields up says cquery makes a new outputter per
`processOutput`, which is not under that wrapper. The line is true but incomplete.

**Compile risks to know before the run (not blocking):** none found by reading. See answer 4.

## Answers

### 1. Deadlock and lock order

No guard is held across a call that can take the same lock again, and no two new locks are taken
in opposite orders anywhere.

**The two named holds are as the owner says.**

- **XML `close`.** The guard `doc` lives to the end of the `if !fail_fast` block and covers
  `transform`. `transform` (same file, line 715) serializes into a `String`, then locks the output
  stream twice, each as a statement-long temporary, and touches nothing of the callback. Java does
  the same: the transform at XmlOutputFormatter.java:129 runs inside `close`, which the wrapper made
  at :76 calls from a `synchronized` method (SynchronizedDelegatingOutputFormatterCallback.java:35).
  Order: `query_elem`, then the stream. No site holds the stream's lock and then takes
  `query_elem`: every stream guard in blaze_query and blaze_cquery is a temporary.
- **cquery `config_cache`.** The guard is taken once in `get_configuration` and lives to its
  return, across `SkyframeExecutor::get_configuration_for_key`.
  - That function (blaze_sky_top `skyframe_executor.rs:2326`) only calls `evaluate_sky_keys` on one
    key and reads the result. `evaluate_sky_keys` takes the package manager's value lookup lock
    (a reentrant lock, as Java's monitor at SkyframeExecutor.java:2270) and evaluates.
  - The Skyframe path cannot reach the cache. `config_cache` is private; a bare-name grep of
    `crates/` finds it only in its own file. blaze_sky_top, blaze_sky_loading, blaze_skyframe,
    blaze_build_config and blaze_events do not depend on blaze_cquery. The one thing of the
    callback handed in is the command's event handler, which holds no callback.
  - The indirect route, the Starlark formatter's thread-local lookup
    (`starlark_output_formatter_callback.rs:64-110`), is only reached by the cquery dialect's
    native, which needs the formatter's thread payload. A configuration evaluation makes its own
    threads' contexts and has no such payload.
  - Order: `config_cache`, then the value lookup lock. The other holders of the value lookup lock
    (`package_manager.rs:296`, `:366`, `skyframe_build_view.rs:1879`, `print_action.rs:535`) call
    no cquery callback, so no site reverses it.
  - Java has the same shape: the mapping function of `computeIfAbsent`
    (CqueryThreadsafeCallback.java:110-111) runs inside the map's own lock and calls
    `SkyframeExecutor.getConfiguration` (SkyframeExecutor.java:2092-2098).

**Holds the owner did not name as exceptions, all safe.**

- **`TextWriter` (`output_formatter.rs`).** `append`, `flush` and `flush_buffers` hold `cb` while
  the encoder writes to the stream, a user-visible write. Order is always `cb`, `encoder`, stream.
  `encoder` is taken alone only in the file's tests, and nothing takes `cb` under a stream guard.
  The PORT line states this hold; it follows the JDK writer, which writes under its lock.
- **aquery text map.** `let map = …lock().unwrap()` in `write_text` lives to the end of the
  `include_param_files` block, across `get_action_inputs(..).to_list()`. That reaches no query
  lock. It is released before `write_action` writes the text to the print stream.
- **Proto buffer.** The guard is a temporary inside the `write_message_field` call: held while one
  target is encoded into memory.

**Temporaries checked for a long life.**

- **`check_state!`.** The macro is `if !$cond { panic!(.., format_args!(..)) }`
  (`blaze_util/src/lib.rs:121-125`). A guard made in an `if` condition is dropped before the block
  runs, so the second lock in the message of `preload_or_throw` (both environments) is taken after
  the first is released. No self-deadlock.
- **`if self.printed.lock().unwrap().contains(..)`** in `TargetOutputter`: dropped before
  `output_rule` runs.
- **No new guard sits in an `if let`, `match` or `for` head.** The cquery proto callback's `for`
  over the configurations takes them into a local first, so its `write_data` calls run unlocked.
- **`*lock = value` statements** (`query_task_future_cancelled`, `last_visitation`, `graph`): the
  right-hand sides call nothing that locks; `last_visitation.lock().success = success` uses a value
  computed in the statement before.
- **Pairs of locks in one function** (`configuration_cache` and `cquery_result_builder` in the
  cquery proto `close`; the four summary maps): each is released before the next is taken.

### 2. Semantics

No observable change other than the named cache change.

- **Flags.** `processed.replace(true)` became `swap(true, SeqCst)`: still one step. `done_query` was
  a separate `get` and `set` in the tree and is a separate `load` and `store` now, as Java's
  check and assignment (BlazeQueryEnvironment.java:92). `resolved_any` and genquery's `restart` are
  plain set and read.
- **Check-then-act.** `printed` (contains, write the rule, insert) was two borrows and is two
  locks; Java does the three steps under the wrapper's monitor for `query`. `preload_or_throw`
  (empty check, preload, extend) is unchanged in shape.
- **Order of output.** `close` in the cquery base, the package callback and the summary callback
  copy and then print in the same iteration order (`Vec`, `BTreeSet`, insertion-ordered `CountMap`).
  The proto callback already took its bytes out before writing.
- **Copies.** The added `Clone` on `CountMap` and the copies in `close` change no result; cost is
  in F1.
- **The cache change is Java's.** Java stores nothing when the mapping function returns null and
  asks Skyframe again on the next call. The tree stored `None`; the staged code stores only a
  present value. The lookup runs at most once per absent key under the lock, as in Java.
  One difference without a visible result: a hit on another key waits while a miss is evaluated,
  where Java's map would not block it. Evaluations themselves are serial in Java too
  (SkyframeExecutor.java:2270).

### 3. PORT lines

Every Java line the added comments cite says what the comment says.

| Comment | Cited | Found at the pin |
|---|---|---|
| `config_cache` | CqueryThreadsafeCallback.java:54-55, :110 | `ConcurrentHashMap` field; `computeIfAbsent` call |
| `result` | :58 | plain `ArrayList` |
| cquery proto builder and cache | ProtoOutputFormatterCallback.java:154, :158, :84 | plain fields; `LinkedHashMap` |
| summary maps | ActionGraphSummaryOutputFormatterCallback.java:38-41 | four `HashMap`s |
| text map | ActionGraphTextOutputFormatterCallback.java:77 | plain `Map` field |
| `query_task_future_cancelled` (both copies) | AbstractBlazeQueryEnvironment.java:286 | plain `queryTaskFuture` field |
| cite fixes | :283, :295, :303, :310 | class, `eval`, `gracefullyCancel`, `isUngracefullyCancelled` |
| `resolved_target_patterns`, `done_query` | BlazeQueryEnvironment.java:79, :92; GraphlessBlazeQueryEnvironment.java:83, :95 | plain `HashMap`; plain `boolean` |
| `last_visitation` | LabelVisitor.java:149 | plain field |
| `printed` | BuildOutputFormatter.java:71, :235 | plain set; wrapper (see F4) |
| `package_names` | PackageOutputFormatter.java:43, :74 | `TreeSet`; wrapper |
| proto `buffer` | ProtoOutputFormatter.java:619, :179 | `codedOut`; wrapper |
| `query_elem` | XmlOutputFormatter.java:98-99, :76, :129 | `doc`, `queryElem`; wrapper; transform |
| `graph`, provider | SkyQueryEnvironment.java:170, :171 | plain fields under the "set in beforeEvaluateQuery" note |

- The three Blaze-only flags say Java has no such field. That is true: no such field in
  ActionGraphProtoOutputFormatterCallback (the handler is made in the constructor, :73), none in
  TransitionsOutputFormatterCallback, and GenQuery uses an exception (GenQuery.java:324, :450, :476).
- The statements about the code ("not held while…", "copies … out before…", "`cb` then `encoder`")
  match the staged files.
- No added comment names a worklist row, a review item, an agent or a thread (grep of the added
  lines). None copies JDK or Guava wording.
- Two JDK statements are not shown by sources I could read at the pinned JDK: F3.

### 4. Bounds

- **No unsafe wrapper.** The diff adds no `unsafe`, raw pointer, `unsafe impl`, or `AssertSend`-style
  type (grep of added lines). blaze_query_engine, blaze_query, blaze_cquery, blaze_query_testing
  and blaze_rules' genquery contain no `unsafe impl … Send/Sync` at all. Every bound is met by
  auto traits over atomics, mutexes and `Arc`.
- **One older `unsafe` sits near a type that is now `Sync`.** `starlark_output_formatter_callback.rs`
  (not in the diff) keeps a raw pointer to the running formatter's lookup in a thread-local for the
  length of one format call. It is a static, not a field, so it does not take part in the
  callback's `Sync`; each thread sets and restores its own slot. It smuggles nothing across threads.
- **Left as `Rc`/`RefCell` in the staged files:** `ProtoOutputFormatter.state` and
  `XmlOutputFormatter.state` (the formatter objects, which the callbacks copy from and do not
  hold), and a local `RefCell` in `parallel_sky_query_utils.rs:135`, captured by a closure that the
  visitor runs on the calling thread. None is inside a type the diff declares `Sync`. If one were
  required to be `Sync` the check would refuse it; by reading, none is.
- **The two files changed after the compile check.** `get_configuration` reads as well-typed:
  `get` gives `Option<&Arc<_>>`, cloned into `Some`; the shared borrow ends before `insert`; the
  guard is `mut`; the return type is unchanged. The XML change is a comment.

### 5. Duplicate boolean hash

Same value at all five call sites. The removed local function and
`blaze_util::hash_codes::boolean_hash_code` (`hash_codes.rs:39-41`) have the same body: 1231 for
true, 1237 for false, as `i32`. The five sites: the toolchain context key's `debug_target`, a
toolchain requirement's `mandatory` and `ignore_if_invalid`, the `debug` element of the
`Objects.hash` pair, and the configured target key's `debug_target`. blaze_cquery already depends
on blaze_util, and the module is public.

### 6. Anything else

Nothing wrong on valid input. `SynchronizedDelegatingOutputFormatterCallback` gains only bounds.
The generic bounds do not change which function object `get_typed_function` downcasts to.

## What I read

- The stage directory: `s1real2.diff` (all 2640 lines), `approved-staged.sha256`, `base.sha256`,
  `prepare.sh`; in `new/`, the staged versions of the cquery base callback, the cquery proto
  callback, the aquery text callback, `output_formatter.rs`, `xml_output_formatter.rs`,
  `label_visitor.rs` and `parallel_sky_query_utils.rs` around each lock.
- The owner's two reports and the interdiff between the compile-checked version and this one.
- Tree files outside the diff: `blaze_util/src/lib.rs` (`check_state!`),
  `blaze_util/src/hash_codes.rs`, blaze_sky_top `skyframe_executor.rs:2310-2342` and
  `skyframe_build_view.rs:1868-1892`, blaze_sky_loading `package_manager.rs` (the value lookup
  lock), blaze_runtime `print_action.rs:525-545`, blaze_cquery
  `starlark_output_formatter_callback.rs:50-125` and `:780-815`, and the Cargo manifests of the
  crates on the Skyframe path.
- Java at the pin: the files and lines in the table of answer 3, plus
  SynchronizedDelegatingOutputFormatterCallback.java:20-45, SkyframeExecutor.java:2092-2098 and
  :2262-2274, LabelVisitor.java:160-200, TargetPatternPreloader.java:36-41.
- JDK 17 sources present on the machine (not the pinned JDK): the constructor and lock lines of
  `BufferedWriter`, `OutputStreamWriter` and `Writer`, for F3 only.
