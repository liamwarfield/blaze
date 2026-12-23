# JDK version skew audit, re-check 5, 2026-12-22

Role: read-only reviewer, the role that wrote `docs/reviews/2026-12-13-jdk-version-skew.md`
and its re-checks 1 to 4 (re-check 4: STOP at `d8173047`, blocking N4c). Model: Fable 5.2.

Commit read: `e7fac18c` (checkpoint 57q), through `git show`, `git diff d8173047 e7fac18c`
and `git archive e7fac18c crates` (plus the two overlap tools) extracted under
`~/.cache/blaze/work/review-skew5/src`; not the working tree. Read between
Tue Dec 22 09:21:02 PM MST 2026 and Tue Dec 22 09:25:34 PM MST 2026 (both from `date`; the
second was read while this file was being checked). No Cargo, no edit other than this file, no
Bazel or Blaze process, no JVM, no network, no subagent. JDK statements are read from the JDK
25.0.1 source (`~/.cache/blaze/work/jdk-skew-audit/25.0.1/`); the oracle runs 25.0.2, which
ships no source. Guava wording is read from the 33.2.1 sources of re-check 4
(`~/.cache/blaze/work/review-skew-57p/guava`); Guava line numbers are of 33.2.1.

Tools run (read-only, output under `~/.cache/blaze/work/review-skew5/`):
`scripts/jdk-comment-overlap --n 5` on `java_formatter.rs`;
`scripts/jdk-comment-overlap-tree --n 6` over the 131 `.rs` files changed in the range,
against the whole JDK extract (`tree-jdk-n6.txt`, 102 lines) and against Guava
(`tree-guava-n6.txt`, 25 lines); and a small comparison of my own, `wholeline.py`
(`wholeline.txt`, 119 lines), described under N4f. The sweep's `clause.py` was read, not run.

## 1. N4c: repaired

`crates/blaze_optdefs/src/common/resource_converter.rs:227-228`. The clause of
`java/util/regex/Pattern.java:485-486` is gone. The comment is now the owner's sentence (the
dot without DOTALL, the five line breaks the code tests) and keeps the cite
(`Pattern.java:485`). The statement is true of 25.0.1.

## 2. N4d: repaired

| File at `e7fac18c` | Was | Now |
|---|---|---|
| `blaze_remote/src/chunker.rs:67-68` | opening of the Javadoc of `ByteStreams.skipFully` (`ByteStreams.java:810`) | own words; behaviour stated agrees with `:810-815` |
| `blaze_remote/src/grpc_cache_client.rs:39` | the class sentence of `CountingOutputStream.java:26` | own words |
| `blaze_remote/src/grpc_cache_client.rs:51` | `CountingOutputStream.java:47` | own words |
| `blaze_remote/src/client_api_version.rs:114, 124` | a clause of `Comparators.java:215, 253` | own words ("on a tie it gives `a`"), true of `:204, :242` |
| `blaze_remote/src/zstd/zstd_compressing_input_stream.rs:200-201` | close to the `InputStream.read` Javadoc | own words |

## 3. The four reworded rows: hold

- `blaze_exec/src/worker/recording_input_stream.rs:15` (`InputStream.available`): own words.
  Lines 12-13 of the same trait still share two short runs with JDK Javadoc
  (`RandomAccessFile.java:413, 442`; "at the end of the stream"); both are common phrasing
  and about another class. No finding.
- `blaze_runtime/src/server_log.rs:258-259`: own words.
- `blaze_skyframe/src/invalidation.rs:46-47`: own words, with `java/lang/Runtime.java:609`
  (the Javadoc of `availableProcessors` begins there). No clause of it remains.

## 4. F4: the behaviour is closed; the "no JDK text" part is not

`crates/blaze_actions/src/analysis/actions/java_formatter.rs`.

**Behaviour.** `match_specifier` (`:646-735`) was read line by line beside
`Formatter.FormatSpecifierParser` (`Formatter.java:2825-2968`) and `Formatter.parse`
(`:2780-2823`). It follows 25.0.1:

- argument, flags and width as `parseArgument` (`:2924`), `parseFlag` (`:2942`),
  `parseWidth` (`:2950`); the Rust returns `None` when those run to the end of the string,
  where Java's field `c` holds a stale digit, flag or `$` and `parse` returns 0. Same result.
- a `.` without digits gives none (`parsePrecision` returning -1, `:2958-2967`).
- a `t` or `T` followed by a character that is not a conversion: the `t` is not taken and
  the conversion stays NUL (`:2898-2905`); the specifier is still made when any earlier part
  is present (`:2913-2920`), and its constructor then fails on the NUL
  (`conversion`, `:3065-3069`); with no earlier part `parse` returns 0 and the caller reports
  the character after the `%` (`:2818`). A `t` or `T` as the last character is the conversion
  itself (`:2906-2908`). The Rust does each of these (`:702-726`, `:277-283`, `:761-768`).
- the specifier's end is `off` on both sides (`:2919`, `:2816`).

The table `java_formatter_jdk25.txt` (129 rows; header: runtime 25.0.2+10-LTS) has ten rows
for this (`%5t!`, `%-t5`, `%1$T#`, `%.2t!`, `%0t!`, `%5t`, `%1$t`, `%t!`, `%.t5`, `%5T!x`);
each agrees with my reading of the 25.0.1 source. I did not run the test or the program.
`java_formatter_jdk25.java` is the owner's own program, no JDK text.

**Cites.** All 47 `Formatter.java:<line>` markers of the file were checked by script against
the 25.0.1 file: each line is the declaration it names. The header (`:5-8`) names 25.0.1.
F4 and F9.3 are closed.

**Copied wording: N4e, blocking.** Eleven comment lines of the file are, word for word, the
inline comments of the JDK method they sit in:

| Rust line at `e7fac18c` | `java/util/Formatter.java` (25.0.1) |
|---|---|
| `:366`, `:401`, `:423`, `:501` | `:3366`, `:3380`, `:3390`, `:3452` |
| `:474` | `:3438` |
| `:756` | `:2799` |
| `:783` | `:2741` |
| `:800`, `:802`, `:809`, `:818` | `:2749`, `:2751`, `:2756`, `:2763` |

They are two to five words each, which is why `jdk-comment-overlap` (runs of five or six
words) never printed them. They were at `d8173047` and earlier; re-checks 3 and 4 passed the
file on the tool's word and I own that miss. `:738` is close to `Formatter.java:2778` and
should go with them. The two neighbours at `:746` and `:751` were reworded in an earlier
round, so the file's owner already applies the rule to comments of this size.

## 5. Stale cites: closed

- F9.5 `blaze_actions/.../file_write_action.rs:471, 480, 486, 493`: now 25.0.1 lines;
  `GZIPInputStream.java:194, 293, 285, 312` are `readHeader`, `readUByte`, `readUShort`,
  `skipBytes`.
- F9.10 `blaze_exec/src/exec/test_xml_output_parser.rs:344, 376-380`: cited to
  `FloatingDecimal.java:1838` (`readJavaFormatString`); the stated lines (`:1905-1928`,
  `:1931-1961`, `:2044`) are the significand scan, the exponent scan and the hex branch.
  The Rust acceptance rules for a hex literal (at least one digit, one point at most, the
  exponent required, its digits decimal) agree with `:1905-1961`. Own words.
- F9.12 `blaze_query_engine/src/java_concurrent_hash_map.rs:7-37`: the header names 25.0.1;
  29 cited lines of `ConcurrentHashMap.java` checked, each is what the header says it is.
  The statements about 8u472, 11.0.29, 17.0.17 and 21.0.9 were not read (I have 25.0.1 only).

## 6. The cgroup helpers: open, carried over

`crates/blaze_exec/src/sandbox/cgroups_info.rs:132, 137` (empty path): unchanged in the
range. S2, masked, declared; the fix is staged for the next checkpoint. Not new.

## 7. Code added between `d8173047` and `e7fac18c`

143 files changed (131 `.rs` under `crates`), 6,632 added lines, 1,566 of them comments.
Added lines that name a JDK or Guava source were listed by grep (13 files) and read:

- `blaze_remote/src/util/task_deduplicator.rs`: all comment lines read. Bazel's class; the
  two new PORT lines (`:114-115`, `:216-217`) are the owner's. No JDK or Guava wording.
- `blaze_runtime/src/instrumentation_output_factory.rs`: all comment lines read; Bazel's
  wording and the owner's. The `/tmp` statement (`:32-34`) is an oracle observation, not
  read by me.
- `blaze_skyframe/src/evaluator.rs`: the tool's three hits on added lines (`:4004-4007`,
  `:4058-4060`) are Bazel's own comments. The one JDK cite (`:7067-7068`,
  `ForkJoinPool.java:2920-2925`) was there at `d8173047` (`:5998`); it holds three words of
  that Javadoc in quotation marks (`:2923`). S4, not blocking (**N4g**): a line reference
  alone would do.
- `blaze_skyframe/src/tests/restartable_test.rs`, `blaze_options/src/spelling.rs`,
  `blaze_sky_loading/tests/file_symlink_cycle_uniqueness_function_test.rs`: cites of Bazel
  files and one own sentence about Guava's `EqualsTester`. Nothing copied.

Of the 127 tool lines, 9 fall on or next to added lines; all 127 were read as run text and
are common phrases or Bazel's wording ("at the end of the build", "at the start of the
next").

**N4f, blocking: the same class as N4e in other files.** Because N4e showed what the tools
cannot see, I compared whole lines: each Rust comment line of the `.rs` files that cite a JDK
path, against each whole `//` comment of `java.base` (two words or more, case and punctuation
ignored; `wholeline.py`). 119 lines; about 30 are noise ("Do nothing.", "Fall through."). The
rest are JDK inline comments standing in the Rust at the place of the Java they follow:

| File at `e7fac18c` | Lines (count) | JDK 25.0.1 file |
|---|---|---|
| `blaze_util/src/java_regex/engine/parser.rs` | 39, among them `:130, 152, 158, 160, 173, 361, 1364-1505` | `java/util/regex/Pattern.java:1570-3358` |
| `blaze_util/src/java_regex/engine/grapheme.rs`, `matcher.rs`, `matcher_api.rs`, `nodes.rs`, `normalizer.rs`, `java_char.rs` | 8, 3, 3, 2, 1, 1 | `jdk/internal/util/regex/Grapheme.java`, `Pattern.java`, `Matcher.java`, `Character.java` |
| `blaze_util/src/java_hash_map.rs` | `:239, 436, 439, 746, 778, 1086` | `java/util/HashMap.java:650, 2219, 2221, 696, 722, 2330` |
| `blaze_protos/src/jdk.rs` | `:117, 150, 214, 234, 238` | `jdk/internal/math/FloatingDecimal.java:1894, 1929, 2028, 2061, 2065` |
| `blaze_runtime/src/server_log.rs` | `:95, 98, 183` | `java/util/Properties.java:579, 582, 653` |
| `blaze_vfs/src/unix_file_system.rs` | `:318, 320` | `sun/nio/ch/FileChannelImpl.java:568, 576` |
| `blaze_util/src/thread_dumper.rs`, `blaze_skyframe/src/dump.rs` | `:384, 395`; `:195, 209` | `java/nio/file/attribute/FileTime.java:431, 438` |
| `blaze_repo_fetch/src/downloader/checksum.rs`, `blaze_remote/src/authandtls/certificate_factory.rs` | `:202`; `:1149` | `java/util/Base64.java:834` |

Read by eye beside the JDK line: `server_log.rs:95, 98`; `parser.rs:158, 160, 173`;
`java_hash_map.rs:1086`; `jdk.rs:234, 238`; `checksum.rs:202`; `thread_dumper.rs:384, 395`;
`grapheme.rs` (five rows against `Grapheme.java:153-269`). The other rows rest on the exact
whole-line match and were not read one by one; the owners should read `wholeline.txt`, not
take my table as complete. None of these files changed its listed lines in the range: the
class is older than this checkpoint and every earlier round, mine included, missed it.

The comparison covers `java.base` only, inline `//` comments only, and whole lines only. A
short JDK comment joined to other words on the Rust line, a short Javadoc or block comment,
and Guava are not covered.

## Findings

| Rank | Count | Items |
|---|---|---|
| S1 | 0 | |
| S2 | 1 | the two `cgroups_info.rs` helpers (masked, declared, carried over) |
| S3 | 0 | |
| S4 | 3 | N4e (blocking), N4f (blocking), N4g (not blocking) |

Closed in this range: N4c, N4d, the four reworded rows, F4 (behaviour and cites), F9.3,
F9.5, F9.10, F9.12.

N4e and N4f are comment text, not behaviour, S4 by the table of AGENTS.md. I block on them
for the reason of re-checks 2 to 4: the rule (decisions, 2026-12-13) admits no JDK source
text, and re-check 2 already counted four-word section headings of `URI.java` under it.
Whether a two-word label ("relative index") can be anyone's wording is a fair question, and
it is root's or the user's to rule, not mine; a ruling that sets a least length would turn
part of N4f into no finding. It would not cover the longer rows (`java_formatter.rs:800`,
`server_log.rs:95`, the group-syntax comments of `parser.rs:1364-1461`).

Expected fix: each listed line reworded or reduced to its line reference; the sweep's tool
gains a whole-comment comparison for short comments, run over every file that cites a JDK
path. The re-check is those lines and that run.

## Not read

- Any test run, recording or probe; the `/tmp` observation; the table's regeneration.
- JDK releases other than 25.0.1 (the statements of `java_concurrent_hash_map.rs:9-15`).
- The sweep's reading of its 57q table, if one exists; `clause.py` was read as a rule only.
- N4f beyond the rows named as read by eye; Guava and `third_party` for short comments;
  HotSpot and native sources.
- Behaviour of the files of N4f. This round judged their comments only.
- F9 rows 13 and 14, as in re-check 4.

I created `~/.cache/blaze/work/review-skew5/` (the extracted sources, the three tool outputs,
`wholeline.py`, `added-lines.txt`) and left it as evidence.

## Verdict

**STOP**, bound to `e7fac18c`.

Blocking:

- **N4e**: `crates/blaze_actions/src/analysis/actions/java_formatter.rs:366, 401, 423, 474,
  501, 756, 783, 800, 802, 809, 818`: inline comments of `java/util/Formatter.java` (25.0.1
  `:2741-2799`, `:3366-3452`), word for word.
- **N4f**: the same class in `blaze_util/src/java_regex/engine/` (57 lines, `parser.rs` 39 of
  them), `blaze_util/src/java_hash_map.rs`, `blaze_protos/src/jdk.rs`,
  `blaze_runtime/src/server_log.rs`, `blaze_vfs/src/unix_file_system.rs`,
  `blaze_util/src/thread_dumper.rs`, `blaze_skyframe/src/dump.rs`,
  `blaze_repo_fetch/src/downloader/checksum.rs`,
  `blaze_remote/src/authandtls/certificate_factory.rs`.

Open and not blocking: the `cgroups_info.rs` helpers (S2, masked, staged), N4g (S4).
