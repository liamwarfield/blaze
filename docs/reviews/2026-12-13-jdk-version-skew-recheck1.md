# JDK version skew audit, re-check 1, 2026-12-13

Role: read-only reviewer, the role that wrote `docs/reviews/2026-12-13-jdk-version-skew.md`
(verdict STOP). Model: Fable 5.2.

Commit read: `b6d5c8b2` (code in its parent `38dcd5e6`), through `git show b6d5c8b2:<path>`, not
the working tree. Read between Sun Dec 13 11:05:12 MST 2026 and Sun Dec 13 11:09:12 MST 2026
(both from `date`). No Cargo, no edits other than this file, no Bazel or Blaze process.

JDK statements below are read from the JDK 25.0.1 source (Zulu, extract in
`~/.cache/blaze/work/jdk-skew-audit/25.0.1/`); the oracle runs 25.0.2.

A choice I made: one probe on the oracle's JDK with the owners' tool `scripts/jdk-probe/run`
(one JVM, about a second, under `systemd-run` with `MemoryMax=1G`; it is not a Bazel or Blaze
process, so the active `root-guard-b6d5c8b` unit does not forbid it). Inputs and output:
`~/.cache/blaze/work/review-skew-57i/inputs.txt`, `out-oracle-jdk.txt`
(`java.runtime.version=25.0.2+10-LTS`). It decides N1, N2 and the rank of the `PORT` note.

## Findings of the earlier report

### F1 (S1, was blocking): repaired

`crates/blaze_exec/src/analysis/actions/build_info_file_write_action.rs:138-149`:
`parseValues` is modelled as `put` per line into a `JavaHashMap`, `execute` as
`put_map_entries` into a second one. `JavaHashTable::presize_for_put_all`
(`crates/blaze_util/src/java_hash_map.rs:183-200`) sizes with the ceiling of `s / 0.75`, the
form of `HashMap.putMapEntries` in 25.0.1. The old formula is gone from the file.

Tests (:160-265, four): every expected order equals the line of the owner's record
`~/.cache/blaze/work/exec-6/jprobe/out-oracle-jdk.txt` (25.0.2+10), which I compared row by row.
`default_stable_status_keys` and both `six_keys` rows fail on the old formula (table 8 against 4,
16 against 8); the expectations come from the JDK, not from Blaze.

### F2 (S1, was blocking): repaired as written; see N1 and N2 for what the repair's code still gets wrong

- Echoed input: `exceptions_trim` (`crates/blaze_bzlmod_model/src/java_uri.rs:46-68`) follows
  `Exceptions.trim` (`jdk/internal/util/Exceptions.java:185-208`) step for step. Both parsers
  apply it to the echoed input and count the index on the input before trimming:
  `java_uri.rs:112-116`, `crates/blaze_repo_fetch/src/uri.rs:56-69`. This matches
  `URI.Parser.fail` (`java/net/URI.java:2995-3003`) under the oracle's `hostInfoExclSocket`.
- Bazel's own `new URISyntaxException(...)` calls (`index_registry.rs:870, 877, 892`) are not
  trimmed, which is right: they do not go through `Parser.fail`.
- 7-argument constructor (`uri.rs:479-541`): the relative-path check now runs on the built
  string and echoes it trimmed, as `URI.checkPath` (`URI.java:2034-2041`) does.
- IPv4 and host names: `scan_byte`, `scan_ipv4_address`, `parse_ipv4_address`, `parse_hostname`
  (`uri.rs:155-281`) follow `URI.java:3431-3590`, with Java's reason and index.
- Tests: `syntax_error_input_is_trimmed_of_spaces` in both files has leading, trailing and
  doubled spaces and tabs; expectations are from the 25.0.2 probe records in
  `~/.cache/blaze/work/server-5/jdk25/`. They fail without the trim.

### F3 (S1 narrow, was blocking): repaired

One port, `url_decoder_decode_utf8` (`java_uri.rs:281-327`), used by
`vendor_manager.rs:173-175` and `repo_fetch/src/downloader/proxy_helper.rs:164-166`. It reads
two hex digits one at a time as `HexFormat.fromHexDigits` does (`URLDecoder.java:206-227`,
`HexFormat.java:900-906`), so `%+f` is an error, with the JDK 25 text after " pattern - ". The
incomplete-escape branch matches. The test rows `%+f`, `%-f`, `%f+`, `%+1%41` fail on the old
`from_str_radix` code. A lone surrogate after `%` is `unported!` (cannot occur in a `&str`).

### F6 (S2): repaired

`crates/blaze_util/src/concurrent/fork_join_pool.rs:669-706`: a task given to `execute` that
throws calls the uncaught-exception handler on the worker, ignores what the handler throws, and
the worker goes on (`ForkJoinTask.java:1742-1763`, `:507-518`). A forked task's throwable is
dropped, as nobody joins it. A failure of the loop outside a task still ends the worker
(`:574-602`). Test `a_throwing_execute_task_calls_the_handler_on_its_worker_which_goes_on`.

### F7 (S2, was blocking): repaired

`fork_join_pool.rs:669-680`: the interrupt status is cleared only at the start of an
`Executed` task, and before the worker waits (`:654-657`); not between `Forked` tasks. That is
`InterruptibleTask.exec` (`ForkJoinTask.java:1650`) and `awaitWork` (`ForkJoinPool.java:2098`).
Test `an_interrupt_a_forked_task_leaves_reaches_the_next_forked_task_but_not_an_execute_task`
fails on the old clear-before-every-task code. Whether the engine's tasks behave correctly
with the interrupt now kept is the engine reviewer's question, not judged here.

### F9.1 (S4): repaired

The "JDK 11 src.zip … source not on this machine" texts are gone; the module text and the
sites cite JDK 25.0.1 lines (`:23-34`, `:565-573`, `:621-627`, `:654-656`, `:673-677`,
`:691-695`), and the cited lines fit.

### Not repaired, routed, not blocking (state only, not re-reviewed)

- F4 (S2, masked) `java_formatter.rs`: unchanged since `1f5b837b`; open.
- F5 (S2, masked for the callers read) `blaze_shell/src/java_file.rs`: unchanged; open.
- F8 (S2, masked) `thread_pool_executor.rs`: unchanged; open.
- F9.2 to F9.7, F9.9 to F9.14 (S4): the files I checked (`jdk_server_cert_verifier.rs`,
  `java_formatter.rs`, `java_process.rs`, `java_file.rs`, `java_concurrent_hash_map.rs`) are
  unchanged; open. F9.8 (`java_uri.rs` "JDK 21" test text) is repaired: the tests now cite the
  25.0.2 probe.

## The `PORT` note the brief asked me to rank

`crates/blaze_repo_fetch/src/uri.rs:407-412` (`parse_server_authority`): when a server-based
authority is required, bad user info or a bad port fails with "Illegal character in hostname"
at the start of the authority.

Rank: **S2, masked.** Inputs that reach it, with the oracle's answer (probe):

| 7-argument call | JDK 25.0.2 | Blaze at the commit (read) |
|---|---|---|
| `("http", "u", "a@b", -1, "/x", null, null)` | `Illegal character in hostname at index 10: http://u@a@b/x` | same text, index 7 |
| `("http", null, "h", -2, "/x", null, null)` | `Illegal character in port number at index 9: http://h:-2/x` | `Illegal character in hostname at index 7: …` |

Why masked: `from_components` has two callers. `HttpUtils.mergeUrls`
(`downloader/http_utils.rs:108-118`) drops the message ("Could not merge …"), and
`HttpCacheClient.create` (`blaze_remote/src/http/http_cache_client.rs:893-902`) passes 80 or
443. In both, the host comes from `getHost()` of a parsed URI (no `@`), the port from
`getPort()` (never below -1), and the user info is quoted, so an `@` in it becomes `%40`
(probe: `("http", "a@b", "h", …)` is accepted). A required server with a host in brackets is
N2.

## New findings

### N1 (S1, narrow; blocking) `new URI(s)`: two authorities decided differently from Java

`crates/blaze_repo_fetch/src/uri.rs:413-475`. The note at :409-410 says user info and port
"decide registry-based authorities as Java does". Two cases do not. Both were in the code
before the repair; the repair rewrote the function and added that statement.

| Input to `new URI` | JDK 25.0.2 (probe) | Blaze at the commit (read) |
|---|---|---|
| `http://example.com:99999999999/x` | accepted, registry-based: `getHost()` null, authority `example.com:99999999999` | `Malformed port number at index 19: …` (`uri.rs:459-468` returns the error whether or not a server is required) |
| `http://u[x@host/x` | `Illegal character in user info at index 8: …` | accepted, host `host`, user info `u[x` |

Java: `URI.Parser.parseAuthority` (`URI.java:3263-3322`) catches the exception of
`parseServer` when a server is not required and, if the authority's chars fit a registry name,
keeps it as registry-based; if they do not (`[` in user info), it rethrows.

Reach: `http_archive(urls = ["https://example.com:99999999999/x.tar.gz"], …)`. Bazel's
`new URI(urlString)` succeeds (`StarlarkBaseExternalContext.java:475`) and the download fails
later; Blaze reports `Bad URL: …` with the syntax error. For the second input Bazel reports
`Bad URL` and Blaze tries the download. Nothing masks either.

Expected fix: a port overflow under `!require_server_authority` gives a registry-based
authority; user info is split at the first `@` and checked against `L_USERINFO`, with Java's
rethrow when the authority's chars do not fit a registry name. Tests from the probe.

### N2 (S1, narrow; not blocking in this re-check) IPv6 literals are not validated

`uri.rs:426-431`, declared in the module note (:8-12) since before the earlier report, which
saw the note and did not rank it; the repair did not touch this branch.

Probe: `http://[zz]/x` is `Malformed IPv6 address at index 8`, `http://[::1/x` is
`Expected closing bracket for IPv6 address at index 11`, and
`("http", null, "h:1", -1, "/x", null, null)` is `Malformed IPv6 address at index 8:
http://[h:1]/x`. Blaze accepts all three (the second as registry-based). Expected fix: port
`parseIPv6Reference` and the scope-id check (`URI.java:3378-3398`, `3600-3720`).

### N3 (S2) `blaze_bzlmod_model/src/java_uri.rs` parser: escapes are not checked

Outside the repair, noticed while reading it; not reviewed further. `JavaUri::new`
(:106-225) accepts `http://a/%zz` (Java: "Malformed escape pair") and `[` in a path. The note
at :71-72 says "the common cases". For the registry owner.

## Small items in scope

- Query XML close path (`crates/blaze_query/src/query/output/xml_output_formatter.rs:688-717`),
  short read: at the commit nothing is printed before the `IllegalStateException("XML output
  failed")`; no `ERROR:` line from JDK 8 remains in `crates/blaze_query*`. The citations say
  "JDK 25.0.1 sources; the oracle runs 25.0.2", and I checked three against 25.0.1:
  `TransformerImpl.java:785-793` (post to listener, then throw), `:846-853` (the listener's
  rethrow is ignored), `TransformErrorListener.java:60-64` (`error` rethrows). They hold.
- Sweep step 7 (`crates/blaze_protos/src/jdk.rs:351-383`), short read: `check_multiple_points`
  and `check` with `MAX_OUT`, `OMITTED`, `L_HALF`, `R_HALF` match
  `FloatingDecimal.java:2306-2326` of 25.0.1, counted in UTF-16 units. A cut through a
  surrogate pair prints `?` under a `PORT` note (S4). I did not read the rest of the 673 new
  lines (`readJavaFormatString` and the digit handling).

## Not read

- The rest of `fork_join_pool.rs` and its tests (another reviewer's task).
- `jdk.rs` beyond the lines named; `java_uri.rs`'s parser beyond the error path and N3.
- `registry.rs`, `repo_spec.rs`, `index_registry.rs` changes in `blaze_bzlmod_model`.
- No test was run; tests were judged by reading.

## Verdict

**STOP**, bound to `b6d5c8b2`.

Blocking:

- **N1** (S1, narrow): `crates/blaze_repo_fetch/src/uri.rs:413-475`, a port that overflows `int`
  and illegal user-info chars under `new URI(s)`.

The earlier report's blocking findings F1, F2, F3 and F7 are repaired. Not blocking: N2, N3,
the `PORT` note (S2, masked), F4, F5, F8 and the remaining F9 rows.
