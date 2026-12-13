# JDK version skew audit, re-check 2, 2026-12-13

Role: read-only reviewer, the role that wrote `docs/reviews/2026-12-13-jdk-version-skew.md`
(STOP) and `docs/reviews/2026-12-13-jdk-version-skew-recheck1.md` (STOP at `b6d5c8b2`).
Model: Fable 5.2.

Commit read: `f16ce89e` (checkpoint 57j; code in its parent `e9959782`), through
`git show f16ce89e:<path>` and `git diff b6d5c8b2 f16ce89e`, not the working tree. Read between
Sun Dec 13 12:41:34 MST 2026 and Sun Dec 13 12:45:01 MST 2026 (both from `date`). No Cargo, no
edits other than this file, no Bazel or Blaze process, no JVM (the owners' probe records were
enough; `root-guard-f16ce89` was active throughout).

JDK statements below are read from the JDK 25.0.1 source
(`~/.cache/blaze/work/jdk-skew-audit/25.0.1/`); the oracle runs 25.0.2.

## Question 1: N1, N2, N3

All three are **repaired**.

- **One parser.** `crates/blaze_repo_fetch/src/uri.rs` is five lines, a re-export of
  `blaze_bzlmod_model::java_uri::{JavaUri, UriSyntaxException, uri_list_to_string}`.
  `parse_server`, `parse_authority`, `parse_hostname`, `scan_ipv4_address` and
  `parse_ipv6_reference` each exist once in `crates/` (`java_uri.rs:539-984`).
- **It follows `URI.Parser` of 25.0.1.** I read `java_uri.rs:345-984` beside
  `java/net/URI.java:3017-3720` method by method: `scan` (4 forms), `scanEscape`, `checkChars`,
  `parse`, `parseHierarchical`, `parseAuthority`, `parseServer`, `scanByte`,
  `scanIPv4Address`, `takeIPv4Address`, `parseIPv4Address`, `parseHostname`,
  `parseIPv6Reference`, `scanHexPost`, `scanHexSeq`, and the masks (`:136-258` against
  `URI.java:2678-2786`). Branch order, reasons, indices, the -1 cases (no index in the
  message) and the one `ipv6byteCount` per parse all agree. No difference found.
- **N1** (`java_uri.rs:539-609`, `URI.java:3277-3349`): a port that overflows `int` under
  `new URI(s)` is kept as a registry-based authority (the saved exception is dropped when the
  chars fit a registry name); `[` in user info rethrows "Illegal character in user info". Both
  rows of re-check 1 are in `recheck_inputs_and_ipv6_and_escape_branches` (`:1930`) with the
  probe's answers.
- **N2** (`:634-655`, `:879-984`): the IPv6 reference, the scope id and the closing bracket
  are parsed as `URI.java:3378-3398` and `:3631-3720` do. The three rows of re-check 1 and
  sixteen more error rows and ten accepted rows are in the same test.
- **N3**: escapes are checked in every component (`scan_escape`, `:394-413`); `http://a/%zz`
  and `http://a/[x]` are errors (tests `:1745`, `:1930`).
- **The `PORT` note** (was `uri.rs:407-412`, S2): gone with the file. The two inputs of
  re-check 1's table now give the oracle's text and index (index 10; "port number at index 9";
  test `:2049-2056`).
- Tests: I compared 13 rows of the tests against
  `~/.cache/blaze/work/server-5/jdk25c/out-oracle-jdk.txt` (25.0.2); all equal. The
  expectations are the JDK's, and the N1 and N2 rows fail on the code of `b6d5c8b2`.

## Question 2: F5

**Repaired.** `crates/blaze_shell/src/java_file.rs`:

- Empty path: `os_path` (`:170-175`) gives `.` for the empty path, used by `exists` and
  `delete`; that is `getFileForSysCalls` (`UnixFileSystem.java:40`) with `getCWD()` =
  `new File(".")` (`FileSystem.java:48`), called from `hasBooleanAttributes` (`:179`) and
  `delete` (`:224`).
- Second fault: `trim_separator` (`:52-57`) and `resolve` (`:60-73`) match
  `UnixFileSystem.java:110-116` and `:118-127` statement by statement; the fix is right.
  `new_child` matches `File.<init>(File, String)`.
- Tests: all 14 `child` rows, the 12 `file` rows, the `exists` rows and the 9 `delete` rows
  equal `~/.cache/blaze/work/sweep-2/fileprobe/out-oracle.txt` (25.0.2+10). `File("").exists()`
  and the three child rows `("/w","/")`, `("/w","//")`, `("w","/")` fail without the repairs.
- Still open, as declared (S2, masked; the execution thread):
  `crates/blaze_exec/src/sandbox/cgroups_info.rs:132` (`is_directory`) and `:137`
  (`can_write`) pass the empty path to the system as it is; JDK 25 passes `.`
  (`UnixFileSystem.java:40`, `:187`).

## Question 3: F4, F8, F9

- F4 (S2, masked) `java_formatter.rs`: unchanged since `b6d5c8b2`; open.
- F8 (S2, masked) `thread_pool_executor.rs`: unchanged; open.
- F9 (S4): the `java_file.rs` row is repaired (every citation says JDK 25.0.1); the other rows
  (`java_process.rs`, `java_formatter.rs`, `jdk_server_cert_verifier.rs`,
  `java_concurrent_hash_map.rs`) are unchanged at this commit; open.

## Question 4 and 5: new findings

### N4 (rule finding; blocking) JDK comment text copied into `java_uri.rs`

The rule (decisions 2026-12-13: "nothing of JDK source is copied into the repository";
`docs/STATUS.md:556-557` says of this file "read from the JDK 25.0.1 source and cited by
line"). The parser's comments are the JDK's own comments, word for word or nearly so, about
45 lines. At the commit, `crates/blaze_bzlmod_model/src/java_uri.rs`:

| Rust lines | JDK 25.0.1 `java/net/URI.java` comment at |
|---|---|
| `:331`, `:344`, `:356`, `:456` (four section headings) | the headings before `fail`, `at`, `scan`, `parse` |
| `:515-516`, `:521` | in `parseHierarchical` |
| `:551`, `:555-556`, `:561-562`, `:584-585`, `:589`, `:597`, `:600` | in `parseAuthority` |
| `:626`, `:637`, `:639`, `:643`, `:674` | in `parseServer` |
| `:695`, `:703`, `:712`, `:715`, `:718` | in `scanByte` |
| `:744-745`, `:793`, `:808-809` | in `scanIPv4Address`, `takeIPv4Address`, `parseIPv4Address` |
| `:817-819`, `:828`, `:831`, `:863-864` | before and in `parseHostname` |
| `:871-877` | the revised IPv6 grammar before `parseIPv6Reference` (the JDK's own grammar, not the RFC's) |
| `:947`, `:961`, `:970` | in `scanHexSeq` |

Smaller rows of the same kind: `crates/blaze_shell/src/java_file.rs:51` (the comment of
`trimSeparator`, one line), and `crates/blaze_build_config/tests/consistency_test.rs:22-23`
(a sentence of the class Javadoc in quotes) with `:78` and `:84` (two expressions of the
`@implSpec` text).

Not behaviour: nothing is wrong in what the code does. I block on it because the rule is
root's of today, the licence question is the user's and open, and the repair is small.
Expected fix: replace each comment by Blaze's own words or by the line reference alone (the
`// Java (JDK): …:<line>` lines stay). The re-check is confined to these comment lines.

For root and the user, not a finding of mine to rank: apart from the comments, the parser is
a statement-by-statement translation with the JDK's local names; STATUS already lists the file
under licences as ported from the source.

### N5 (S2, masked; not blocking) `URI.decode` without the bracket rule

`java_uri.rs:279-309` `percent_decode` decodes every `%XX`. `URI.decode(String)`
(`URI.java:2913-2946`) leaves a `%` between `[` and `]` alone for the scheme-specific part,
authority, user info and path (query and fragment decode everything, `:1464`, `:1495`). The
`PORT` note at `:276-277` does not say so. Input: `JavaUri::create("file:a[%41]")
.get_scheme_specific_part()` is `a[A]`; Java gives `a[%41]`. Why masked: a path and a user
info cannot hold `[`, there is no decoded-authority getter, and the one caller of
`get_scheme_specific_part` is `downloader/download_manager.rs:581` (an opaque URL's base
name). Expected fix: the `betweenBrackets` state, used by the four getters that Java gives it
to; a test row from `scripts/jdk-probe`.

### Other JDK-following changes: no fault found

- `downloader/http_connector.rs:216-233`: `set_request_property` replaces the last header of
  the name, else appends; that is `MessageHeader.set` (`sun/net/www/MessageHeader.java:457`,
  search from the end, then `add`). Cited with the version.
- `downloader/socket_transport.rs:682-772`, `:882-912`: the JDK's own `Proxy-authorization`
  when the caller set none. The three cited lines hold in 25.0.1
  (`HttpURLConnection.java:597` the preemptive set before the request line and `Host`;
  `:2212` `setHeaders` after a 407; `:3006` `setAuthenticationProperty` → `requests.set`).
  Positions are from the oracle recordings `tests/data/proxy/mirror-*`. The `unported!` it
  replaces is gone. `jdk_http_auth.rs` has no change in the range.
- `blaze_util::java_class::identity_hash_code_of_address` (`java_class.rs:423-439`) and
  `Artifact::identity_hash_code`: a declared stand-in (`PORT`, decisions 2026-12-03), one
  formula in the tree, no claim about a JDK version. Nothing to judge for skew.
- `java.util.Random` in `crates/blaze_build_config/tests/consistency_test.rs:19-96` (test
  code): `next` and `nextInt(bound)` match `java/util/Random.java:425-433` and `:545-560` of
  25.0.1; the five expected values are stated as probed on the JDK on disk.
- Build-info dict order: `build_info_file_write_action.rs` has no change in the range; the
  one-line change in `java_hash_map.rs` was not read.

## Not read

- `java_uri.rs` outside the parser: `quote`, `key` (equality), `exceptions_trim` and
  `url_decoder_decode_utf8` (the last two judged faithful in re-check 1), and the callers in
  `blaze_bzlmod_model` and `blaze_repo_fetch`.
- The proxy recordings themselves and the tests of `socket_transport.rs`.
- The 14-line change of `blaze_analysis/src/java_hash_codes.rs`; `java_hash_map.rs`.
- `java_process.rs` (its re-read markers are not in this commit).
- No test was run and no probe made; tests were judged by reading them against the owners'
  probe records.

## Verdict

**STOP**, bound to `f16ce89e`.

Blocking:

- **N4**: JDK comment text copied into `crates/blaze_bzlmod_model/src/java_uri.rs` (about 45
  lines, table above), with one line in `java_file.rs` and three in `consistency_test.rs`.

Every behaviour finding that blocked before is repaired: N1, N2, N3, the `PORT` note, F5. Not
blocking: N5 (S2, masked), the two `cgroups_info.rs` helpers (S2, masked, declared), F4, F8
and the remaining F9 rows.
