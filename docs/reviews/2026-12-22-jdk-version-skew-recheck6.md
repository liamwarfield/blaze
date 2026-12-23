# JDK version skew audit, re-check 6, 2026-12-22

Role: read-only reviewer, the role that wrote `docs/reviews/2026-12-13-jdk-version-skew.md`
and its re-checks 1 to 5 (re-check 5: STOP at `e7fac18c`, blocking N4e and N4f).
Model: Fable 5.2.

Commit read: `d371a8333916556e5be6b32d6aaa07e2168383e0` (checkpoint 57r), through `git show`,
`git diff e7fac18c d371a833` and `git archive d371a833 crates scripts/jdk-short-comments
scripts/jdk-comment-overlap scripts/jdk-comment-overlap-tree` extracted under
`~/.cache/blaze/work/review-skew6/src`; not the working tree. Read between
Tue Dec 22 10:43:07 PM MST 2026 and Tue Dec 22 10:50:04 PM MST 2026 (both from `date`; the
report was written after the second reading, time not re-read). No Cargo, no edit other than
this file, no Bazel or Blaze process, no JVM, no network, no subagent. JDK statements are read
from the 25.0.1 source (`~/.cache/blaze/work/jdk-skew-audit/25.0.1/`), Guava from 33.2.1
(`~/.cache/blaze/work/review-skew-57p/guava`), Bazel's wording from
`~/.cache/blaze/src/bazel-9.3.2`.

The rule checked: root's ruling of 2026-12-22, 21:26 (`docs/decisions.md`): no least length;
in a file that follows the JDK or Guava class, a comment that equals a whole JDK or Guava
comment is reworded or reduced to its line cite, from two words up; a match with a class the
file does not follow, or Bazel's own wording, is a coincidence and stays.

Tools run (read-only, output under `~/.cache/blaze/work/review-skew6/`):

- `scripts/jdk-short-comments crates` on the archive: 1,014 rows, 0 in a file that cites the
  Java file, exit 0 (`short-d371.tsv`, `short-d371.err`).
- My predecessor's `wholeline.py` on the archive: 34 rows (`wholeline-d371.txt`), down from
  119 at `e7fac18c`.
- A comparison of my own, `whole6.py` (`whole6.tsv`, 1,829 rows), described in section 6.
- `scripts/jdk-comment-overlap-tree --n 5` over the 159 `.rs` files changed in the range,
  against the JDK extract (`tree-jdk-n5.txt`, 625 lines) and Guava (`tree-guava-n5.txt`,
  210 lines), then cut down to the 7,258 added lines (`added-lines.txt`).

## 1. N4e: repaired

`crates/blaze_actions/src/analysis/actions/java_formatter.rs` (the task named
`crates/blaze_util/src/java_formatter.rs`; no such file is in the commit). All twelve lines
of re-check 5 changed in the range: `:366, 401, 423, 474, 501, 738, 756, 783, 800, 802, 809,
818`. Each is now the owner's sentence, for example `:366` "Left alignment is refused when no
width is given." and `:802` "-1 (`<`): the argument the previous specifier used." I read each
beside `java/util/Formatter.java:2741-2799, 3366-3452`; none repeats the JDK comment and each
is true of the code under it. No behaviour line of the file changed in the range (24 lines
changed, all comments).

## 2. N4f: the listed rows are repaired

Every file of the table of re-check 5 changed in the range, comments only:

| File at `d371a833` | Lines changed | Read |
|---|---|---|
| `blaze_util/src/java_regex/engine/parser.rs` | 40 | all, beside the diff |
| `.../engine/grapheme.rs`, `matcher.rs`, `matcher_api.rs`, `nodes.rs`, `normalizer.rs`, `java_regex/java_char.rs` | 8, 4, 3, 2, 1, 1 | all |
| `blaze_util/src/java_hash_map.rs` | 6 | all |
| `blaze_protos/src/jdk.rs` | 9 (four more than listed) | all |
| `blaze_runtime/src/server_log.rs` | 3 | all |
| `blaze_vfs/src/unix_file_system.rs` | 2 | all |
| `blaze_util/src/thread_dumper.rs`, `blaze_skyframe/src/dump.rs` | 2, 2 | all |
| `blaze_repo_fetch/src/downloader/checksum.rs` | 1 (removed) | yes |
| `blaze_remote/src/authandtls/certificate_factory.rs` | 3 (reduced to line cites `:313, 319, 1149`) | yes |

The rewording is real: the new lines say what the code does in other terms
(`parser.rs` "`(?>...)`: atomic group", `java_hash_map.rs:436` "leftmost node of the right
subtree", `jdk.rs:234` "keep the dropped digits visible to rounding"); none is the JDK line
with a word swapped. Of the 34 rows `wholeline.py` still prints, none is in a file at the
place of the Java it follows: they are "Do nothing.", "Fall through.", "Exact match", test
strings and the like, each against a class the file has nothing to do with.

The sweep's first table (`short-comments-tree-1-follows.tsv`, 34 rows) is empty on the
commit. Sampled against the diff: `blaze_bzlmod_model/src/dep_graph.rs:124` (was 13 words of
`RegularImmutableTable.java:183`, now own words), `blaze_remote/src/chunker.rs:83`,
`blaze_remote/src/authandtls/google_credentials.rs:4352`: reworded.

## 3. The cgroup helpers (S2 of re-checks 4 and 5): closed

`crates/blaze_exec/src/sandbox/cgroups_info.rs:131-139, 142-156`. A new helper
`os_path_for_sys_calls` gives the working directory for the empty path, and `is_directory`
and `can_write` use it. This follows `java/io/UnixFileSystem.java:40` (the substitution),
`:179-180` (`hasBooleanAttributes`, called by `File.isDirectory`, `File.java:811`) and
`:192-193` (`checkAccess`, called by `File.canWrite`, `File.java:776`). The three markers
name the right lines. The stream helpers (`write`, the readers) keep the path as it is, which
is right: the substitution is in `UnixFileSystem` only.

One difference by reading, not a finding: Java substitutes the working directory recorded at
JVM start (`user.dir`), the Rust passes `.`. They agree while the process does not change
directory; I did not check whether the Blaze server ever does.

## 4. N4g: closed

`crates/blaze_skyframe/src/evaluator.rs:7067-7068`: the three quoted words of
`ForkJoinPool.java:2923` are gone; the line cite stays. The row the engine owner kept as
Bazel's own wording is `evaluator.rs:7502` (two words); it stands at the place of
`com/google/devtools/build/skyframe/ParallelEvaluator.java:429`, which has the same comment.
Bazel's wording; no finding.

## 5. `scripts/jdk-short-comments`: read and run

It runs read-only (stdout and stderr only) and its result on the commit is 0 rows in files
that cite the Java file. By reading, it does what its header says. It cannot see the
following, and each of the first four is shown by a row of section 6:

1. Rust `/* */` comments. `rust_comment_lines` reads `//` lines and trailing `//` only.
2. A file that follows a JDK or Guava class but names it without a `.java` path
   (`java.util.regex.Pattern.quote`, "Guava's `HtmlEscapers.htmlEscaper()`",
   "`DataInputStream`"). Without `--all` the file is skipped; with it the row says FOLLOWS
   `no`.
3. A Javadoc sentence that runs over two lines of a longer block. Only single lines and the
   whole block are keys. Inline tags are kept as words (`{@code x}` gives `code x`), so a
   sentence with a tag never equals the Rust line that drops the tag; the n-gram tools have
   the same blind spot.
4. A whole JDK comment of two words that follows a label on the Rust line
   (`` `X.m`: <the two words> ``): `eq` needs the whole line, `within` needs three words.
5. A Rust comment split over lines differently from the Java one (lines are never joined on
   the Rust side), and words after a `// Java...:` marker (the line is skipped whole).

So "0 copied" from this tool is a lower bound, not a clean bill. Ranked S2 below (a check
that passes over what it is meant to find); the product is not affected by it.

Sampled rows the owners left as coincidences (FOLLOWS `no` in `short-d371.tsv`):
`blaze_protos/src/jdk.rs:149` against `Matcher.java:1121` (the file follows
`FloatingDecimal`, not `Matcher`); `blaze_exec/src/sandbox/cgroups_info.rs:71` against
`Pattern.java:2923`; `blaze_bzlmod_model/src/java_uri.rs:469` against `URLPermission.java:164`
(the file follows `java/net/URI.java`, and the Rust line is a longer sentence of its own);
`blaze_optdefs/src/common/resource_converter.rs:169` against `ML_KEM.java:406`;
`blaze_exec/src/exec/test_xml_output_parser/xml_stream_reader.rs:150, 157, 171` against Guava
`Utf8.java:149, 159, 174` (the file follows Xerces' `UTF8Reader`, never names Guava's `Utf8`,
and the three lines cite RFC 3629); `blaze_shell/src/command.rs:19` (Bazel's own Javadoc);
`blaze_remote/src/util/digest_util.rs:220` (Bazel's `DigestOutputStream.java:28`). Each is a
coincidence as the owners said.

## 6. My own comparison, and what it found (N6a, blocking)

`whole6.py` reads every `.rs` file under `crates` (not only those with a `.java` cite). Rust
units: comment lines with markers and cites stripped, runs of comment lines joined, their
sentences, trailing comments, `/* */` blocks. Java units: `//` lines, joined runs, block
lines, whole blocks with inline tags removed, sentences. Kinds: equal; equal but for one
word (four words up); a run of four to twelve words inside a comment of a file the Rust file
names. A row is marked as following when the Rust file names the class by `.java` name,
dotted name or path, and as Bazel's when the words stand in a comment of the Bazel source.
I read all 60 rows marked as following, all 109 equal rows in files that do not name the
class and are not Bazel's wording, and the 101 one-word-off rows of five words or more.

Found, all older than this checkpoint (none of the five files' lines changed in the range),
all missed by `scripts/jdk-short-comments` for the reasons of section 5:

| File at `d371a833` | Lines | JDK or Guava source | Why the tool missed it |
|---|---|---|---|
| `blaze_analysis/src/extra/pseudo_action.rs` | `:129, 130, 131, 132` | `java/util/UUID.java:176, 177, 178, 179` (the four comments of `nameUUIDFromBytes`, word for word; the function cites `java/util/UUID.java` at `:125`) | gap 1 (`/* */`) |
| `blaze_build_config/src/fragments/platform_configuration.rs` | `:140` | `java/util/regex/Pattern.java:1486-1487` (the first Javadoc sentence of `quote`, nine words; `:139` says the function is that port) | gaps 2 and 3 |
| `blaze_options/src/html_utils.rs` | `:20` | Guava `com/google/common/html/HtmlEscapers.java:62` (a whole inline comment, nine words, at the same escape; `:2, 14` say the function is that escaper) | gap 2 |
| `blaze_skyframe/src/reset.rs` | `:24` | Guava `com/google/common/graph/MutableGraph.java:36` (the first Javadoc sentence of `addNode`, after the label naming it) | gaps 2 and 3 |
| `blaze_exec/src/actions/cache/map_codec.rs` | `:143, 155, 168` | `java/io/DataInputStream.java:638, 651, 666` (the bit-pattern comments of `readUTF`, same grouping and spacing; `:59, 121` say the type follows that class) | gap 2 |

The first four are plain: a whole JDK or Guava comment, or its opening sentence, standing in
the Rust at the place of the Java it follows; two of them are nine words, longer than most of
N4f. The fifth is notation, not prose. It is a whole JDK comment in a file that follows the
class, so the ruling as written covers it; if root rules that bit patterns are not wording,
that row drops out and the other four stay.

Not blocking, the same class one step weaker (**N6b**): a two-word JDK comment kept after a
label of the owner's, or one letter off.

- `blaze_util/src/java_regex/engine/matcher.rs:1310, 1336`: the words after the label are the
  comments at `Pattern.java:4797, 4816`. Their sibling at `match0` was reworded in this range.
- `blaze_remote/src/authandtls/certificate_factory.rs:326`: opens with the two words of
  `X509CertInfo.java:358`; its neighbours `:313, 319` were reduced to cites in this range.
- `blaze_bzlmod_model/src/java_uri.rs:741`: the first sentence is `java/net/URI.java:3454`
  with one letter added.

Each is a term of art or the method's name spelled out, and the ruling speaks of a comment
that equals a whole comment; I list them and do not block on them.

Read and left as no finding: `blaze_optdefs/src/misc/auth_and_tls_options.rs:403, 405, 433,
459` (the step numbers are RFC 3490's; the sentences differ from `IDN.java:276-351`);
`blaze_bzlmod_model/src/java_uri.rs:202` (the RFC 2396 grammar);
`blaze_exec/.../xml_stream_reader.rs:1021` (the XML grammar); `blaze_protos/src/jdk.rs:239`
and `java_formatter.rs:615` (a formula); `blaze_client/src/util/md5.rs:60` (the RFC 1321
reference code, also in Bazel's C++ client); the rows that are Java code or API names in a
comment (`Thread.currentThread().interrupt()`, `Phaser.register`).

## 7. Code added between `e7fac18c` and `d371a833`

166 files changed (159 `.rs` under `crates`), 7,258 added lines in `.rs` files.

- n-gram tool, five words, on added lines: eight JDK rows and one Guava row, all common
  phrases against classes the files do not follow ("in the order of the", "at the time of
  the", "at the end of input"). `blaze_build_config/src/core_option_converters.rs:379`
  shares five words with `Pattern.java:4456`; it is a test comment of a file that follows
  `Character.digit`, not `Pattern`. No finding.
- `whole6.py` on added lines: twelve rows, none in a file that names the class; the repaired
  lines of N4e and N4f among them, now matching only unrelated classes by two or three
  common words.
- `scripts/build-staged-binary` and `scripts/jdk-short-comments` are new; neither holds JDK
  or Guava text (the tool's header cites file names only).

No newly copied wording in the range.

## Findings

| Rank | Count | Items |
|---|---|---|
| S1 | 0 | |
| S2 | 1 | the gaps of `scripts/jdk-short-comments` (section 5): not blocking by itself |
| S3 | 0 | |
| S4 | 2 | N6a (blocking), N6b (not blocking) |

Closed in this range: N4e, N4f (every listed row), the S2 of the two cgroup helpers, N4g.

Listed, not blocking and not mine to decide: the lines of N4e, N4f and N6a are in pushed
history (`e7fac18c` and earlier); the licence and history question is open with the user.

N6a is comment text, S4 by the table of AGENTS.md. I block on it for the reason of re-checks
2 to 5: the rule admits no JDK or Guava source text, at any length, and these rows are the
rule's plain case. The number is small (five files, thirteen lines); the reason they
survived is the tool, so the fix has two parts.

Expected fix: (1) each line of N6a reworded or reduced to its line cite, N6b at the owners'
choice; (2) `scripts/jdk-short-comments` closes gaps 1 to 4 (Rust block comments; a file that
names a JDK or Guava class without a path counts as following; Javadoc sentences with inline
tags removed; a short whole comment after a code-span label), and its run over `crates` is
read again. The re-check is those lines and that run.

## Not read

- Any test run, recording or probe; whether the Blaze server changes its working directory.
- Behaviour of the files of N4f and N6a. This round judged their comments only, and the
  behaviour of `cgroups_info.rs:131-156`.
- The one-word-off rows below five words (370 of them) and the 1,189 rows marked as Bazel's
  wording in files that do not name the class, beyond the samples named.
- `scripts/jdk-short-comments --all` (not run; my comparison covers every file).
- JDK releases other than 25.0.1; HotSpot and native sources; `third_party`.
- F9 rows 13 and 14, as in re-checks 4 and 5.

I created `~/.cache/blaze/work/review-skew6/` (the extracted sources, `whole6.py`, the tool
outputs named above, `changed.txt`, `added-lines.txt`) and left it as evidence.

## Verdict

**STOP**, bound to `d371a8333916556e5be6b32d6aaa07e2168383e0`.

Blocking:

- **N6a**: whole JDK or Guava comments left in files that follow the class:
  `crates/blaze_analysis/src/extra/pseudo_action.rs:129-132` (`java/util/UUID.java:176-179`);
  `crates/blaze_build_config/src/fragments/platform_configuration.rs:140`
  (`java/util/regex/Pattern.java:1486-1487`);
  `crates/blaze_options/src/html_utils.rs:20` (Guava `HtmlEscapers.java:62`);
  `crates/blaze_skyframe/src/reset.rs:24` (Guava `MutableGraph.java:36`);
  `crates/blaze_exec/src/actions/cache/map_codec.rs:143, 155, 168`
  (`java/io/DataInputStream.java:638, 651, 666`; notation, drops out if root rules so).

Open and not blocking: the tool's gaps (S2), N6b (S4), the history question (the user's).
