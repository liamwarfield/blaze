# JDK version skew audit, re-check 7, 2026-12-23

Role: read-only reviewer, the role that wrote `docs/reviews/2026-12-13-jdk-version-skew.md`
and its re-checks 1 to 6 (re-check 6: STOP at `d371a833`, blocking N6a).
Model: Fable 5.2.

Commit read: `ef318436321abcebfcc77e9f8c7977360064e927` (checkpoint 58a), through `git show`,
`git diff d371a833 ef318436` and a full `git archive ef318436` extracted under
`~/.cache/blaze/work/review-skew7/tree`; not the working tree. Read between
Wed Dec 23 03:07:35 AM MST 2026 and Wed Dec 23 03:15:08 AM MST 2026 (both from `date`; the
report was written after the second reading, time not re-read). No Cargo, no edit other than
this file, no Bazel or Blaze process, no JVM, no network, no subagent, no git index command.
JDK statements are read from the 25.0.1 source (`~/.cache/blaze/work/jdk-skew-audit/25.0.1/`),
Guava from 33.2.1 (`~/.cache/blaze/work/review-skew-57p/guava`), Bazel's wording from
`~/.cache/blaze/src/bazel-9.3.2`. Section 5 also reads two extracts no earlier round of mine
compared against: `~/.cache/blaze/src/jdk-25.0.2-regex` and
`~/.cache/blaze/src/jdk-25.0.2-hotspot-cgroup`.

The rule checked: root's ruling of 2026-12-22, 21:26 (`docs/decisions.md`): no least length;
in a file that follows a JDK or Guava class, a comment that equals a whole JDK or Guava
comment is reworded or reduced to its line cite, from two words up; a match with a class the
file does not follow, or Bazel's own wording, is a coincidence and stays. On notation, the
entry of 2026-12-22, 22:53: root does not rule on whether notation is wording; the three
`map_codec.rs` rows are reduced like the rest. Nothing of the JDK or Guava sources may be
copied into the repository, comments and Javadoc included.

Tools run (read-only; heavy ones under `systemd-run --user` with `MemoryMax=12G`; output under
`~/.cache/blaze/work/review-skew7/`):

- `scripts/jdk-short-comments crates` (sha256 `42a0e235…`, the archive's copy) on the archive:
  310 rows, 0 in a file that names the Java file, exit 0 (`short-ef31.tsv`, `.err`). The same
  count as the sweep owner's run of 01:51 (310 rows); I read mine, not the owner's.
- My comparison of re-check 6, unchanged (`whole7.py`, a copy of `whole6.py`), on all of
  `crates`: 1,848 rows (`whole7.tsv`); the 39 rows that are new against the run at `d371a833`
  are in `whole7-new.tsv`.
- `scripts/jdk-comment-overlap-tree --n 5` over the 256 `.rs` files changed in the range (all
  under `crates`), against the JDK extract (`tree-jdk-n5.txt`, 891 lines) and Guava
  (`tree-guava-n5.txt`, 329 lines), then cut down to the 30,370 added lines
  (`tree-jdk-added.txt`, 63 rows; `tree-guava-added.txt`, 18 rows).
- For section 5: `scripts/jdk-short-comments --jdk ~/.cache/blaze/src/jdk-25.0.2-regex --all
  crates/blaze_util/src/java_regex` (`short-regextest.tsv`, 86 rows, all FOLLOWS `yes`),
  `whole7.py` on the same (`whole7-regextest.tsv`), the tree tool at five words against the
  extract's `test` directory (`tree-regextest-n5.txt`, 1 row), and `whole7.py` on the three
  cgroup files against the HotSpot extract with its C and C++ files given a `.java` name in my
  scratch directory (`whole7-hotspot.tsv`).
- For section 4: the three documents with every line turned into a `//` line in my scratch
  directory, through the tree tool at five words (`md-jdk-n5.txt`, `md-guava-n5.txt`).

## 1. N6a: repaired, every line

All five files changed in the range, comments only on these lines.

| File at `ef318436` | Lines | Now | Judged against |
|---|---|---|---|
| `crates/blaze_analysis/src/extra/pseudo_action.rs` | `:129-132` | four `//` comments in the owner's words (":129" "keep only the low nibble of byte 6", ":132" "top bits 10: the RFC 4122 layout") | `java/util/UUID.java:176-179`: no word run in common beyond single words |
| `crates/blaze_build_config/src/fragments/platform_configuration.rs` | `:140` marker, `:141-142` doc comment | the copied sentence is gone; `:141-142` say what the function builds (the `\Q`...`\E` span and the split at `\E`) | `java/util/regex/Pattern.java:1486-1500`: not a sentence of that Javadoc |
| `crates/blaze_options/src/html_utils.rs` | `:20` | reduced to the line cite `Guava HtmlEscapers.java:62` | the cite names the right line |
| `crates/blaze_skyframe/src/reset.rs` | `:24-25` | own sentence after the label (which value means what) | Guava `com/google/common/graph/MutableGraph.java:36` |
| `crates/blaze_exec/src/actions/cache/map_codec.rs` | `:139, 143-144, 157-158, 171-172` | prose in place of the bit patterns ("Two bytes: a lead byte tagged 110 carrying five bits, ...") | `java/io/DataInputStream.java:638, 651, 666`: the notation is gone |

On `platform_configuration.rs`: the owner is right that the copied sentence stood on `:141`
at a later tree and that re-check 6 cited `:140`; at `d371a833` it was `:140`, and the range
added one line. What remains at `ef318436` is the marker at `:140` (`// PORT: JDK
java.util.regex.Pattern.quote, ported locally.`), which is a name, not JDK text, and the
doc comment of `:141-142`. No cite of a JDK sentence remains and none is needed. Closed.

`scripts/jdk-short-comments` and `whole7.py` print none of the five places any more.
`pseudo_action.rs:187` ("with version 3 and the IETF variant set") is the owner's sentence in
a test comment and equals no unit of `UUID.java`.

N6b (not blocking in re-check 6) is repaired too: `blaze_util/src/java_regex/engine/matcher.rs
:1310-1311, 1337-1338` (own sentences after the labels), `blaze_remote/src/authandtls/
certificate_factory.rs:326` (the two words replaced by the cite `X509CertInfo.java:358`),
`blaze_bzlmod_model/src/java_uri.rs:741` ("Reads dotted-decimal IPv4 text from `start`.").

## 2. The gaps of `scripts/jdk-short-comments` (S2 of re-check 6): four of five closed

Read at the archive (`help` and the lexer): block comments are read; a file that names a class
by dotted name or by class word counts (weak naming, with a higher least length); Javadoc
units are taken a second time with inline tags replaced; the words after a code-span label and
after a marker are units; runs are joined on the Rust side. Root's entry of 2026-12-23, 00:04
item (8) says the rewrite finds the five N6a cases at `d371a833`; I did not rerun it on that
commit, and at `ef318436` the five places are gone from its output for the right reason (the
text changed, section 1). The limits file (`~/.cache/blaze/work/sweep-2/reports/
jdk-short-comments-limits.md`) states the rest honestly: edited copies, three words inside a
longer sentence, `#[doc]` attributes and `.md` files.

One limit it does not state is the one section 5 turns on: the Java side is only the `.java`
files under `--jdk` (default the 25.0.1 extract of five modules) and `--guava`. JDK text the
tree follows from elsewhere is not compared: the JDK's own tests
(`~/.cache/blaze/src/jdk-25.0.2-regex/test`), and C and C++ sources of any kind
(`~/.cache/blaze/src/jdk-25.0.2-hotspot-cgroup`). Limit 5 names "other JDK or Guava versions"
but not these. Still S2 (a check that passes over part of what it is meant to find), not
blocking by itself.

## 3. Code added between `d371a833` and `ef318436`: no new case

274 files changed, 256 of them `.rs` (all under `crates`), 30,370 added lines in `.rs` files.

- `scripts/jdk-short-comments`: 39 of the 310 rows are in changed files, all FOLLOWS `no`;
  read all 39. They are common phrases against classes the files have nothing to do with
  (`merkle_tree_computer.rs:1479-1487` against `SignatureFileVerifier.java:831`,
  `output_checker.rs:1, 6, 7` against `CertificateRevokedException.java:219`,
  `artifact_conflict_finder.rs:494`, six words, against Guava `AggregateFuture.java:137`: the
  file follows Bazel's `ArtifactConflictFinder` and the words are a common clause). The 60 `eq`
  rows of the whole tree read too: none in a file that follows the class
  (`blaze_vfs/src/symlinks.rs:7, 9` against `FileVisitOption.java:38` and `LinkOption.java:36`
  is Bazel's `Symlinks` enum described in the same common words; the file names neither class).
- `whole7.py`: 39 new rows, none marked as following; 22 are Bazel's wording. The other 17
  read: two- to five-word phrases ("exactly once.", "the same object.", "does nothing.")
  against unrelated classes. The 44 rows marked as following are all rows of re-check 6, read
  then; none is new and none is in a line the range changed, except the repaired ones, which
  are gone.
- n-gram tool, five words, on added lines: 63 JDK rows and 18 Guava rows, all common phrases.
  Read beside the class the file follows where there is one:
  `blaze_util/src/concurrent/blocking_queue.rs:124` (five words; `LinkedBlockingQueue.java`,
  `BlockingQueue.java` and `Queue.java` do not hold the phrase; the comments of `:18-31` are
  the owner's summaries), `blaze_vfs/src/file_system.rs:111` (own sentence),
  `certificate_factory.rs:326-327` (five words shared with `sun/security/x509/X509Key.java:179`
  inside a longer sentence of the owner's that was there before the range; a common phrase,
  no finding), `blaze_skyframe/src/tests/restartable_test.rs:1377` against Guava
  `Graphs.java:58, 84` (a test of Bazel's cycle cases; the phrase is a term).
- Added lines that name a JDK or Guava class (eleven, by grep of the diff): cites and labels
  only (`java.util.Random`, Guava `EqualsTester`), each followed by the owner's words.

## 4. `docs/skyframe-restart-r12.md`, `-r13.md`, `-r14.md`: line cites only

r12 `:19-22` says JDK lines are cited by line only, and that holds: the one JDK passage is
`:63-74` (the `ForkJoinPool` submission and scan order), in the author's words, with the cites
`ForkJoinPool.java:3178, 2614-2626, 2623, 2569-2611, 1975-1986`. I checked four of them against
the 25.0.1 file (`execute`, `poolSubmit`, `submissionQueue`, `runWorker` stand on the lines
named). r13 and r14 name no JDK or Guava class. The five-word tool gives 11 JDK and 7 Guava
rows over the three files, every one a common phrase against an unrelated class ("at the end of
the", "the number of entries in" about Blaze's own `state1_parks`) or the Bazel path prefix.
The quoted strings in r13 (`:191, 194`) are Bazel's `checkState` messages. No finding.

## 5. N7a (blocking): comments of the JDK's test sources in the files that port them

Not in the range: no file below changed in the range (the ones I looked up last changed at checkpoint 57k,
`2c8eca08`). No
earlier round of mine, and no tool run, compared against these sources, because they are not
in the 25.0.1 extract. I own that miss for re-checks 1 to 6: re-check 6 listed "HotSpot and
native sources" as not read and did not list the JDK's tests at all. I found it in this round
through an added line of the range that named `java.util.Random` beside a file doing the same.

**(a) `crates/blaze_util/src/java_regex/engine/regex_test.rs` and `regex_test_2.rs` to
`regex_test_10.rs`.** Each file says it ports `test/jdk/java/util/regex/RegExTest.java` (JDK
25.0.2; `regex_test.rs:1-4`). Compared with that file
(`~/.cache/blaze/src/jdk-25.0.2-regex/test/jdk/java/util/regex/RegExTest.java`):
`scripts/jdk-short-comments` gives 86 rows, all `eq`, all FOLLOWS `yes`, of two to five words
(25 of two, 46 of three, 14 of four, 1 of five); with my comparison the union is 95 Rust
lines. Each is a whole inline comment of `RegExTest.java` standing at the same place in the
ported test method. The full list with the Java line of each is
`~/.cache/blaze/work/review-skew7/n7a-rows.tsv`; by file:

| File | Count | Rust lines |
|---|---|---|
| `regex_test.rs` | 5 | 162, 290, 421, 424, 474 |
| `regex_test_2.rs` | 17 | 141, 146, 189, 217, 280, 318, 364, 384-390, 394, 396, 466 |
| `regex_test_3.rs` | 13 | 95, 162, 234, 235, 258, 363, 410, 450, 461, 487, 491, 495, 577 |
| `regex_test_4.rs` | 16 | 20, 32, 46, 56, 101, 210, 245, 284, 319, 325, 330, 411, 413, 416, 417, 422 |
| `regex_test_5.rs` | 5 | 50, 128, 132, 156, 158 |
| `regex_test_6.rs` | 9 | 65, 112, 121, 123, 132, 135, 184, 203, 220 |
| `regex_test_7.rs` | 3 | 384, 387, 393 |
| `regex_test_8.rs` | 10 | 102, 111, 130, 168, 215, 251, 269, 302, 322, 359 |
| `regex_test_9.rs` | 7 | 270, 290, 302, 381, 413, 455, 484 |
| `regex_test_10.rs` | 10 | 123, 172, 189, 258, 302, 308, 487, 555, 558, 800 |

Samples on the Java side: `regex_test.rs:162, 290` are `RegExTest.java:184, 344`;
`regex_test_4.rs:416` is `:1973`; `regex_test_5.rs:128, 132` are `:2202, 2206`;
`regex_test_10.rs:189` is `:4179`. One three-word comment alone stands 18 times. About ten of
the 95 are a bug number or a line of commented-out code rather than a phrase (rows of the form `JDK-nnnnnnn`, for example); the ruling of 22:53 on notation applies to
them as it did to `map_codec.rs`: reduced to cites like the rest. No longer comment is copied:
the five-word tool gives one row over the whole `engine` directory against the test source
(`matcher.rs:1632`, five common words, not a test file). `tests.rs` and `compare_test.rs` give
no row. The test data files are read from the cache and are not in the tree (`tests.rs:2-13`);
no finding there.

**(b) `crates/blaze_optdefs/src/common/container_tests.rs:702, 795, 831`.** The file ports
`test/hotspot/gtest/runtime/test_cgroupSubsystem_linux.cpp` from `:619` on. The three lines
equal the whole comments at `:200, 319, 385` of that file
(`~/.cache/blaze/src/jdk-25.0.2-hotspot-cgroup/test/hotspot/gtest/runtime/`). `:864` equals a
field list at about `:428`; names of the struct's fields, listed with the rest and reduced at
the owner's choice. `container.rs` and `blaze_exec/src/sandbox/cgroups_info.rs` give no row
against the HotSpot and JDK cgroup sources, and the part of `container_tests.rs` that ports
`TestCgroupSubsystemFactory.java` gives none either.

These are the rule's plain case: a file that follows a JDK source, a comment that is a whole
comment of that source, from two words up. That the source is a test or C++ does not take it
out of "the JDK sources".

## Findings

| Rank | Count | Items |
|---|---|---|
| S1 | 0 | |
| S2 | 1 | `scripts/jdk-short-comments` compares only against the `.java` files of the two default extracts; JDK tests and C or C++ sources the tree follows are outside it, and its limits file does not say so (section 2). Not blocking by itself |
| S3 | 0 | |
| S4 | 1 | N7a (blocking) |

Closed in this range: N6a (all five files), N6b (all four rows), gaps 1 to 4 of the tool.

N7a is comment text, S4 by the table of AGENTS.md. I block on it for the reason of re-checks 2
to 6: the rule admits no JDK source text at any length, and these 98 lines are whole JDK
comments in eleven files that say they port the file the comments come from.

Expected fix: (1) each line of `n7a-rows.tsv` and `container_tests.rs:702, 795, 831` reworded
in the owner's words, reduced to its line cite, or removed (`:864` at the owner's choice);
(2) the sweep owner runs `scripts/jdk-short-comments` with `--jdk` set to each side extract
the tree follows (`jdk-25.0.2-regex`, `jdk-25.0.2-hotspot-cgroup`) and lists any other JDK or
Guava source a file follows that is in no extract, and the limits file names the C and C++
gap. The re-check is those lines and those runs.

Listed, not blocking and not mine to decide: the lines of N4e, N4f, N6a and N7a are in pushed
history; the licence and history question is open with the user. To that question belongs a
fact this round met and did not judge: `regex_test*.rs` and `container_tests.rs` port the
bodies of JDK test sources (OpenJDK `test/` files), not only JDK classes. The rule I check is
about copied text; whether porting those tests is wanted is the user's.

## Not read

- Any test run, recording or probe. Behaviour of any file: this round judged comments only.
- `scripts/jdk-short-comments` at `d371a833` (root's statement that it finds the five N6a
  cases is root's).
- The sweep owner's TSV beyond its row count; my own run of the same tool is what I read.
- The 1,217 rows of `whole7.py` marked as Bazel's wording, and its one-word-off rows below
  five words, beyond the new ones.
- `#[doc = "..."]` attributes, string literals, `.md` files other than the three of section 4,
  `third_party`, scripts.
- JDK or Guava sources that are in none of the four extracts named at the top. If a file
  follows such a source, nothing here covers it. I looked for cites of `test/jdk/` and
  `test/hotspot/` only; the files of section 5 are the only ones with such a cite.
- Guava's tests (no extract; I found no file that says it ports one).
- F9 rows 13 and 14, as in re-checks 4 to 6.

I created `~/.cache/blaze/work/review-skew7/` (the extracted tree, `whole7.py`, the tool
outputs named above, `changed.txt`, `added-lines.txt`, `n7a-rows.tsv`, and the copies
`hotspot-as-java/`, `cg-rs/`, `md-rs/`, `empty/`) and left it as evidence. The copies under
`hotspot-as-java/` are JDK text and must stay out of the repository.

## Verdict

**STOP**, bound to `ef318436321abcebfcc77e9f8c7977360064e927`.

Blocking:

- **N7a**: whole comments of JDK test sources left in the files that port them:
  `crates/blaze_util/src/java_regex/engine/regex_test.rs` and `regex_test_2.rs` to
  `regex_test_10.rs`, 95 lines (table of section 5; `test/jdk/java/util/regex/RegExTest.java`
  of JDK 25.0.2), and `crates/blaze_optdefs/src/common/container_tests.rs:702, 795, 831`
  (`test/hotspot/gtest/runtime/test_cgroupSubsystem_linux.cpp:200, 319, 385`). All older than
  this range.

Open and not blocking: the tool's Java-side scope (S2); the history and licence question,
with the ported JDK test bodies added to it (the user's).
