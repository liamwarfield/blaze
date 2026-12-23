# JDK version skew audit, re-check 8, 2026-12-23

Role: read-only reviewer, the role that wrote `docs/reviews/2026-12-13-jdk-version-skew.md`
and its re-checks 1 to 7 (re-check 7: STOP at `ef318436`, blocking N7a).
Model: Fable 5.2.

Commit read: `e7743b8ab563d0db322263747a4d793f98892407` (checkpoint 58b), through `git show`,
`git diff ef318436 e7743b8a` and a full `git archive e7743b8a` extracted under
`~/.cache/blaze/work/review-skew8/tree`; not the working tree. Read between
Wed Dec 23 06:45:03 AM MST 2026 and Wed Dec 23 06:53:04 AM MST 2026 (both from `date`; the
report was written after the second reading, time not re-read). No Cargo, no edit other than
this file, no Bazel or Blaze process, no JVM, no network, no subagent, no git index command.
JDK statements are read from the 25.0.1 source (`~/.cache/blaze/work/jdk-skew-audit/25.0.1/`),
Guava from 33.2.1 (`~/.cache/blaze/work/review-skew-57p/guava`), the JDK's regex tests and
classes from `~/.cache/blaze/src/jdk-25.0.2-regex`, the HotSpot and JDK cgroup sources and
tests from `~/.cache/blaze/src/jdk-25.0.2-hotspot-cgroup`, Bazel's wording from
`~/.cache/blaze/src/bazel-9.3.2`.

The rule checked: root's ruling of 2026-12-22, 21:26 (`docs/decisions.md`): nothing of the JDK
or Guava sources may be in the repository, comments and Javadoc included; no least length; in
a file that follows a JDK or Guava source, a comment that equals a whole JDK or Guava comment
is reworded or reduced to its line cite, from two words up; a match with a source the file
does not follow, or Bazel's own wording, is a coincidence and stays. The rule covers JDK test
sources and the HotSpot C and C++ sources the tree follows.

Tools run (read-only; heavy ones under `systemd-run --user` with `MemoryMax=12G`; output under
`~/.cache/blaze/work/review-skew8/`):

- `scripts/jdk-short-comments` (sha256 `42a0e235…`, the archive's copy; the same file as in
  re-check 7, it did not change in the range):
  - `crates`, default extracts: 314 rows, 0 in a file that names the Java file, exit 0
    (`short-e774.tsv`, `.err`); 4 of them on lines added in the range (`short-added.tsv`).
  - `--jdk ~/.cache/blaze/src/jdk-25.0.2-regex --all crates/blaze_util/src/java_regex`: 2 rows,
    both FOLLOWS `no` (`short-regextest.tsv`); in re-check 7 this run gave 86.
  - `--jdk ~/.cache/blaze/work/review-skew7/hotspot-as-java --all` on
    `crates/blaze_optdefs/src/common` and `crates/blaze_exec/src/sandbox/cgroups_info.rs`:
    0 rows (`short-hotspot.tsv`). The same run on the old tree of re-check 7 prints the four
    places of section 1 (b), so the run can see them.
- `scripts/jdk-comment-overlap-tree` (sha256 `35cc5be7…`) at five words over the 153 `.rs`
  files under `crates` changed in the range, against the JDK extract (`tree-jdk-n5.txt`, 615
  lines), Guava (`tree-guava-n5.txt`, 194), the regex extract (`tree-regex-n5.txt`, 43) and
  the `.java`-named copies of the HotSpot sources in re-check 7's scratch directory
  (`tree-hotspot-n5.txt`, 18); each cut down to the 26,355 added lines (`tree-*-added.txt`:
  48, 15, 2 and 0 rows). At four words over the four cgroup files against the HotSpot copies
  (`cg-hotspot-n4.txt`, 18 rows). At five words over `docs/skyframe-restart-r14.md` turned
  into `//` lines in my scratch directory (`md-jdk-n5.txt` 6 rows, `md-guava-n5.txt` 3).
- `scripts/jdk-comment-overlap` (sha256 `3aae41a8…`): not run; the tree tool applies its rule.
- My comparison of re-checks 6 and 7, unchanged (`whole8.py`, a byte copy of `whole7.py`), on
  all of `crates`: 1,862 rows (`whole8.tsv`), 18 on added lines (`whole8-added.tsv`).
- A new script of mine, `cmp8.py`: the units of `whole8.py`, compared with every `.java`,
  `.c`, `.cpp`, `.hpp` and `.h` file of the two side extracts, with no Bazel exclusion and no
  filter on what a file names (every row read by hand). On all of `crates`: 117 rows
  (`cmp8-side.tsv`), 0 on added lines.
- `check_n7a.py`: reads each row of re-check 7's `n7a-rows.tsv` at the new tree.

## 1. N7a: repaired, every row

**(a) `regex_test.rs`, `regex_test_2.rs` to `regex_test_10.rs`.** The ten files changed by 95
lines in the range, comment text only. Every one of the 95 rows of
`~/.cache/blaze/work/review-skew7/n7a-rows.tsv` is now a bare cite `// RegExTest.java:<n>`
on the same Rust line, and `<n>` is the Java line my row named (95 of 95; 0 other). 83 stand
alone on their line and 12 follow code. The owner's statement "86 rows to 0" holds for the
tool (86 then, 0 now in these files); my union of 95 is 0 too. `cmp8.py` gives one row in the
ten files, `regex_test_4.rs:62`: two words before a colon that equal a sentence of an
unrelated routine at `Pattern.java:5688`; the line is the owner's sentence, older than the
range, and `RegExTest.java` has no such comment. No finding.

**(b) `crates/blaze_optdefs/src/common/container_tests.rs`.** `:702, 795, 831` are bare cites
of `test_cgroupSubsystem_linux.cpp:200, 319, 385`; `:864` is the owner's sentence with the cite
`:428`. The cited lines are the ones re-check 7 named.

**`crates/blaze_optdefs/src/common/container.rs:1287`**, the copy the owner found: two words
equal to the whole comment at `src/hotspot/os/linux/cgroupUtil_linux.cpp:74` (and `:137`),
now reworded in the owner's words. This one was my miss, and I record how: `whole7.py` printed
the row in re-check 7 (`whole7-hotspot.tsv`, first line), but its Bazel column said `yes`
because that column is a substring test over all Bazel comments, and I took the row for
Bazel's wording without reading it; my report then said `container.rs` gave no row. The
owner's own check was better than mine here. In this round the side-extract comparison
(`cmp8.py`) has no Bazel exclusion.

After the repair: `cmp8.py` gives no row in `container.rs`, `container_tests.rs`,
`local_host_capacity.rs` or `blaze_exec/src/sandbox/cgroups_info.rs` against the HotSpot and
JDK cgroup sources and tests; the four-word run tool gives 18 rows over the four files, all
terms and identifiers (the name of a function the file ports, the names of the proc files,
a four-word term about mount points). N7a is closed.

## 2. Comment lines added or changed between `ef318436` and `e7743b8a`: no new case

177 files changed, 162 of them `.rs` (153 under `crates`, 9 under `third_party/starlark-rust`),
26,355 added lines in `.rs` files.

Files of the range that follow a JDK or Guava source, found by their cites (48 changed files
name the JDK or Guava in some way; `added-naming.txt` lists the 221 added lines that do, its
line numbers approximate). 191 of those lines are Bazel's own `net/starlark/java` marker paths
in four test files. The rest:

| File at `e7743b8a` | Follows (as cited) | Added comments read | Result |
|---|---|---|---|
| `crates/blaze_vfs/src/file_system_utils.rs` | `sun/nio/fs/UnixFileSystem.java` (`copy`, `copyFile`), `sun/nio/fs/LinuxUserDefinedFileAttributeView.java` | `:239-255, 263, 266, 297-298, 319-322, 335, 347` | own words; read beside every comment of `UnixFileSystem.java:354-1045`; no unit equal or one word off |
| `crates/blaze_vfs/src/unix_file_system.rs` | `sun/nio/fs/UnixException.java:83`, `java/nio/file/FileSystemException.java:118`, `FileChannelImpl.java`; native: section 4 | `:179-183, 203-207, 227-230, 259, 283-285, 303-329, 1243-1245` | own words; `UnixException.java:79-99` and `FileSystemException.java:105-130` share no comment with them |
| `crates/blaze_vfs/src/file_system.rs` | `java/io/OutputStream.java` (`close`), `SeekableByteChannel.java` | `:29-40, 524-531, 645-699` | own words; `:649, 653` are one word each, Bazel's (`FileSystem.java`) |
| `crates/blaze_exec/src/exec/io/mod.rs` | `java.io.BufferedOutputStream` | `:45-61, 145` | own words |
| `crates/blaze_skyframe/src/evaluator.rs` | cites `ForkJoinPool.java:2569-2626, 1975-1986` | `:7010-7021` | own words, line cites only |
| `regex_test*.rs`, `container_tests.rs`, `container.rs` | section 1 | the repaired lines | section 1 |

On owner statement 3 (the `FileSystemUtilsTest` port): I cannot see what the owner reworded
before landing, only what landed. `crates/blaze_vfs/tests/file_system_utils_test.rs` names no
JDK or Guava source, and the new `blaze_vfs` files hold no copied unit that any of the runs or
my reading found.

The tool rows on added lines, all read:

- `scripts/jdk-short-comments`: 4 rows, all FOLLOWS `no`.
  `crates/blaze_sky_top/src/skyframe_executor.rs:3826` (four words equal to a sentence at
  `java/net/HttpURLConnection.java:328`; a test comment about a Bazel option, with a Bazel
  cite; the file has nothing to do with that class); `crates/blaze_starlark/src/syntax/java/
  ast.rs:241, 283` and `crates/blaze_starlark/tests/parser_tree_test.rs:1917` (four words
  shared with a trailing comment at `sun/nio/fs/UnixPath.java:574`; the files follow Bazel's
  `net.starlark.java`). Coincidences.
- `whole8.py`: 18 rows on added lines, none marked as following; all two to five words
  (a label before a colon, the end of a sentence, a class name in a code span) against
  unrelated classes. Four are in the `blaze_vfs` files of the table
  (`file_system_utils.rs:42`, `unix_file_system.rs:203, 207, 1243`): code spans and four
  common words against `MemorySegment.java`, Guava `Files.java` and
  `DatagramChannelImpl.java`, none of which the files follow. The 44 rows marked as following
  are in the same files, with the same counts, as the 44 of re-check 7; none is in a file the
  range changed.
- n-gram tool, five words, added lines: 48 JDK, 15 Guava, 2 regex-extract and 0 HotSpot rows,
  all common phrases. The ones in files of the table read beside the source the file follows:
  `file_system_utils.rs:182, 249, 415, 442, 451-452` share five common words with
  `java/nio/file/Files.java`, which the file does not follow (`:442-453` are Bazel's Javadoc
  of `traverseTree`, reworded); `:319-321` are the owner's summary.
- `cmp8.py` against the side extracts: 0 rows on added lines.

`docs/skyframe-restart-r14.md` (208 lines added): the added text names no JDK or Guava
class; the five-word tool gives 6 JDK and 3 Guava rows over the file, all common phrases or
the Bazel path prefix. `docs/not-ported.md` names `java.util.logging.Logger`
as a class name only. The nine `third_party/starlark-rust` files follow no JDK or Guava
source.

## 3. The tool's scope (S2 of re-check 7): stated; where it is stated is the remainder

The limits text is `~/.cache/blaze/work/sweep-2/reports/jdk-short-comments-limits.md` (sha256
`4ada9978…`, modified 2026-12-23 03:26 by the file's own time stamp). It is **not at the
commit**: it lies in a work directory outside the repository. `git grep` at `e7743b8a` finds
no limits text for the tool, and the tool's `help` at the commit (unchanged) says only that
the Java side is "every .java file under --jdk".

What the file says, limit 5, third item: the default JDK extract holds library sources only;
JDK test sources under `test/jdk` and `test/hotspot`, and every C or C++ source (`.c`, `.cpp`,
`.hpp`, HotSpot and the `native/` libraries) are not compared unless the run is pointed at
them; a JDK test written in Java is covered by passing its extract with `--jdk`; a C or C++
file is not read at all even when it lies under `--jdk`, with the cgroup extract as the
example (only its two `.java` tests compared, 0 rows for the copied C++ test comments); such a
file is compared only through a copy renamed to `.java` or by hand. That states both gaps
plainly and I have nothing to add to its wording. It does not list `.h`; the tool does not
read `.h` on the Java side either (its Bazel side does).

Checked: the tool with `--jdk` on the cgroup extract reads no C or C++ (the owner's
statement), and with my renamed copies it prints the four places at the old tree and none at
the new one (tools list above). The owner's use of my scratch copies was read-only as far as
I can tell: the files of `hotspot-as-java/` carry the time stamps of re-check 7.

Rank now: S3 (a gap marked honestly), not S2. Two things remain, neither blocking: the text
should be where the tool is (its `help`, or a file in the repository beside it), since a
reader of the commit cannot find it; and the tool still cannot read a C or C++ source, so
every file of section 4 stays a hand comparison.

## 4. Sources the tree follows for which no extract is on this machine

I fetched nothing. For each file: what it cites, and that the cited native source is
uncovered. No verdict is given for these; the Java classes the same files cite are in the
25.0.1 extract and are covered by the default runs (no row marked as following).

The owner's nine:

| File at `e7743b8a` | Cites | Extract |
|---|---|---|
| `crates/blaze_vfs/src/stream_open.rs` | `:49, 104` `java.base/unix/native/libjava/io_util_md.c` (`fileOpen`, `handleOpen`) | none; uncovered |
| `crates/blaze_vfs/src/unix_file_system.rs` | `:354` `java.base/unix/native/libnio/ch/FileDispatcherImpl.c`; `:1245` `io_util_md.c` (`fileDescriptorClose`; added in this range) | none; uncovered |
| `crates/blaze_util/src/io/mod.rs` | `:13` `java.base/share/native/libjava/io_util.c` (`writeBytes`), `jni_util.c` | none; uncovered |
| `crates/blaze_util/src/net_util.rs` | `:130` HotSpot `utf8.cpp`; `:161` `jnu_util.c`; `:172` `Inet6AddressImpl.c` | none; uncovered (`utf8.cpp` is not in the cgroup extract) |
| `crates/blaze_optdefs/src/common/options_utils.rs` | `:187` `java.base/unix/native/libjava/java_props_md.c` (`GetJavaProperties`) | none; uncovered |
| `crates/blaze_exec/src/worker/error_message.rs` | `:59, 61` `io_util_md.c` (`handleWrite`), `JNU_ThrowIOExceptionWithLastError` | none; uncovered |
| `crates/blaze_runtime/src/commands/info/items.rs` | `:930` `java_props_md.c` (`ParseLocale`); `:905-908` describe the native encoding | none; uncovered |
| `crates/blaze_runtime/src/jvm_signals.rs` | `:54` `hotspot/share/runtime/threads.cpp` (`Threads::print_on`) | none; uncovered (not in the cgroup extract) |
| `crates/blaze_shell/src/java_process.rs` | `:306` `ProcessImpl_md.c`; `:445-446` `childproc.c` (the file says it was read at JDK 21); `:636` `ProcessHandleImpl_unix.c` | none; uncovered |

None of the nine cites a native source that is in an extract here.

Six more files cite a JDK native source by name and are not on the owner's list (found by a
grep for `.c`, `.cpp` and `.hpp` names in `crates`, Bazel's own files set aside). Each is a
mention in one comment; whether the file "follows" the source is the owner's to say:

| File at `e7743b8a` | Cites | Extract |
|---|---|---|
| `crates/blaze_actions/src/analysis/actions/file_write_action.rs:633` | `Deflater.c` | none; uncovered |
| `crates/blaze_bes/src/uploader.rs:1024` | `io_util.c` (`readBytes`) | none; uncovered |
| `crates/blaze_remote/src/common/errors.rs:414` | `io_util.c` | none; uncovered |
| `crates/blaze_bzlmod_model/src/registry.rs:160` | `jnu_util.c` | none; uncovered |
| `crates/blaze_repo_fetch/src/downloader/http_connector.rs:276` | `jnu_util.c` | none; uncovered |
| `crates/blaze_util/src/string_encoding.rs:135` | `jnu_util.c` | none; uncovered |

Covered, for completeness: `crates/blaze_optdefs/src/common/local_host_capacity.rs:102, 118`
cites `hotspot/os/linux/os_linux.cpp`, which is in the cgroup extract; compared in section 1,
no row.

## Findings

| Rank | Count | Items |
|---|---|---|
| S1 | 0 | |
| S2 | 0 | |
| S3 | 2 | (1) `scripts/jdk-short-comments` reads no C or C++ source and no test source by default; stated plainly, but only in a file outside the repository (section 3). (2) Fifteen files cite JDK native sources that are in no extract on this machine and so were compared by nobody (section 4): the owner's nine and six more |
| S4 | 0 | |

Closed in this range: N7a (a) all 95 rows, N7a (b) all four lines, and the owner's own find
at `container.rs:1287`. The S2 of re-check 7 is restated as S3 (1).

Neither S3 blocks. Both are open work with a named owner: the sweep owner moves the limits
text to where the tool is, and root decides whether the native sources of section 4 are
brought to this machine for one comparison (that needs a download, which is root's and the
user's call, not mine). Until then no statement of mine covers those fifteen files against
their native sources.

Listed, not blocking and not mine to decide: the lines of N4e, N4f, N6a and N7a are in pushed
history; the licence and history question is open with the user, and with it the fact that
`regex_test*.rs` and `container_tests.rs` port the bodies of JDK test sources.

## Not read

- Any test run, recording or probe. Behaviour of any file: this round judged comments only.
- The native sources of section 4 (no extract; nothing fetched).
- What the `FileSystemUtilsTest` owner changed before landing (only the landed text is in
  the commit).
- The sweep owner's own tool outputs; my runs are what I read.
- Rows of `whole8.py` outside the added lines, beyond the comparison of the rows marked as
  following with re-check 7's by file and count; its rows marked as Bazel's wording outside
  the files that follow a side extract (the miss of section 1 came from that column, and I
  did not re-read the whole column for the main extracts).
- Rows of `cmp8.py` outside the added lines in files that follow neither side extract (about
  a hundred; two- and three-word common phrases by the sample I read).
- `#[doc = "..."]` attributes, string literals, `.md` files other than
  `docs/skyframe-restart-r14.md` and the added lines of `docs/not-ported.md`, scripts,
  `third_party` beyond the note above.
- Guava's tests (no extract; I found no file that says it ports one).
- F9 rows 13 and 14, as in re-checks 4 to 7.

I created `~/.cache/blaze/work/review-skew8/` (the extracted tree, `whole8.py`, `cmp8.py`,
`check_n7a.py`, `cut.py`, the tool outputs named above, `changed.txt`, `changed-rs.txt`,
`added-lines.txt`, `added-naming.txt`, `jdk-naming-changed.txt`, `w7-yes-files.txt`,
`w8-yes-files.txt`, `md-rs/`, and a `__pycache__` made by Python) and left it as evidence. It
holds no JDK text: `cmp8-side.tsv` and `whole8.tsv` carry the Rust side's words only. I
changed nothing under `~/.cache/blaze/work/review-skew7/`.

## Verdict

**PASS**, bound to `e7743b8ab563d0db322263747a4d793f98892407`.

Blocking: none.

Open and not blocking: S3 (1) the limits text of `scripts/jdk-short-comments` is outside the
repository and the tool reads no C or C++; S3 (2) fifteen files cite JDK native sources that
no one could compare (section 4); the history and licence question (the user's).

The PASS covers what the extracts on this machine can show. It says nothing about the
fifteen files of section 4 against their native sources.
