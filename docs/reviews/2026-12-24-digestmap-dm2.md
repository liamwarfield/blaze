# Review: dm2, insertKey through `Fingerprint::digest_and_reset_into` (staged, not compiled, not run)

Date: 2026-12-24, clock read 04:24:57 MST (`date`). Reviewer: read-only review task (Fable 5.2),
same role as `docs/reviews/2026-12-24-digestmap-dm1.md` and `…-dm1-r1.md`. No code, test, script
or baseline edited; no Cargo, build, server or probe run; no subagents; no git index command.

**Verdict: PASS**, bound to `dm2.diff` sha256
`ec51d43f7d51a27fe5b7d937807a754e1106a291c47155f661beaafdd8fed6ee` and the staged
`digest_map.rs` sha256 `37921c9f7300e44387ff16311931743b79b5bd9883a39f5409c0230c3e8bd7db`.

No S1, no S2, no S3, no blocking finding. Five S4 items, none owed before the run. Nobody has
compiled the file. I found nothing that I expect not to compile.

## Sums read

| file | sha256 |
|---|---|
| `dm2/dm2.diff` | ec51d43f7d51a27fe5b7d937807a754e1106a291c47155f661beaafdd8fed6ee |
| `dm2/new/crates/blaze_collect/src/nestedset/digest_map.rs` (staged) | 37921c9f7300e44387ff16311931743b79b5bd9883a39f5409c0230c3e8bd7db |
| tree `crates/blaze_collect/src/nestedset/digest_map.rs` (base) | e93ee69a5fcd73966c6fdc8eced28726bf172c21ccbf88ae1783a32b154ef66a |
| tree `crates/blaze_util/src/fingerprint.rs` (callee) | a1fedf87de105263bd054d1ef1fa18e7875dab94cd15a49dc51989577eafcd68 |
| `reports/2026-12-24-dm2-diff.md` | 285be8d4b4a9f2b85297ec52dc283c68f739ff266da47fc8f5130c4acc236703 |
| `sweep-2/probe-digest-into/digest-into-output.txt` (record) | 37f210f982ba03f5b05a2c73bd5010f08c00a55c3f1c842cca3acf6f4bafa764 |
| `dm2/make.py` | 4a980e2060d4b25cf5095fcaf7688fb0110212099aea664e84befcd0808a862a |
| `dm2/prepare.sh` | f44d65f85ec2ca36f8817924ad58b7bfa6addcc7c800245ca26e4baebc2b5282 |

All hashed by me; each equals the sum in the task or in the author's report. Paths without a
prefix are under `~/.cache/blaze/work/debugger-fix/` (the record under `~/.cache/blaze/work/`).
Line numbers are the staged file's.

- `diff -u` of the tree base against the staged file equals `dm2.diff` below the two header lines
  (`cmp`). The diff is the whole change: two hunks, the import and `insert_key` :224-237.
- `rustfmt --edition 2024 --check` on the staged file (stdin): clean.
- `prepare.sh` guards the staged sum 37921c9f…; `make.py` asserts the base and one match per
  replacement.

## 1. Same bytes, same failures, same text

L is the slot length (`self.digest_length`, the digest length of the map's function, :104-106).
D is the digest length of the fingerprint passed in. The call is
`digest_and_reset_into(&mut slot_bytes, 0, L)` on a buffer of L zero bytes (:229-230). In the
callee (fingerprint.rs:101-121):

- The buffer check (`buf_len - offset < len`, :106) is `L - 0 < L`: never true. In Java the
  buffer is the whole table and the range is one slot of it (DigestMap.java:148-151, :51), so that
  check never fires there either.
- The second check (:114) reduces to `L < D`. The other three terms are false for offset 0 and
  len L equal to the buffer length.

| case | old code | new code | Java |
|---|---|---|---|
| D == L (production: the map is SHA-256, `nested_set_fingerprint_cache.rs:302`, every fingerprint is `Fingerprint::new()`, SHA-256) | D bytes stored, state reset | same L bytes stored, state reset | digest written at the slot, state reset (record lines 25, 31) |
| D < L | D bytes stored, tail untouched (zero), state reset | D digest bytes and L−D zero bytes stored, state reset | D bytes written, tail untouched (zero), state reset (record's long-len lines: only the digest's bytes change) |
| D > L | panic `IllegalStateException: failed to digest`, state **reset** | same panic text, state **kept** | IllegalStateException "failed to digest", state kept (record lines 21, 27: `after=` equals `input-digest=`) |

- **Text.** The old `check_state!` gave `IllegalStateException: failed to digest`
  (`blaze_util/src/lib.rs:121-124`). The callee's panic at fingerprint.rs:116 is the same string.
  The existing test at :670-679 (`should_panic` with that text, SHA-256 digest into a SHA-1 map)
  holds unchanged.
- **Order of check and reset.** The one behaviour that differs from the old code is the D > L
  case: the old code reset the fingerprint and then checked; the callee checks first and keeps the
  state. That is what the record shows for Bazel's own Fingerprint (lines 21 and 27), so the
  change moves toward Java. dm1-r1 named this point as unrecorded; it is now recorded and
  followed. No caller catches the panic and uses the fingerprint again
  (`nested_set_fingerprint_cache.rs:239` is the one production caller), so nothing observes it.
- **The reset on success** is the callee's `digest_and_reset()` at fingerprint.rs:118, the same
  call the old code made. Same state afterwards.

## 2. The tail after a shorter digest

The claim in the new comment (:227-228) holds.

- Java writes only the digest's bytes (record long-len lines 25 and 31: the bytes after the digest
  keep their fill). A slot's bytes are zero when it is claimed: a table is made zeroed
  (DigestMap.java:51), a slot is claimed only from a null key (:142-143), and a resize writes
  bytes only into slots whose key it sets in a new table (:176-180). So Java's tail is zero.
- Here the same three facts hold (`Table::new` :61-63, the claim at :211-219, the resize at
  :265-283), so before the change the untouched tail was zero. After the change the tail is
  stored as zero from the buffer. The slot's L bytes are equal in all three.
- Readers take L bytes in both (`slot_digest` :129-135; Java :73 and :131 with the default
  `getDigestLength`, DigestHashFunction.java:46-47).

The comment states nothing that is not recorded or in the Java: "the same bytes" rests on the
record's long-len lines, and "zero as in a fresh Java slot" on DigestMap.java:51. One word is
loose (D-2).

## 3. A failure after the claim

Unchanged, and as Java leaves it. The panic comes from inside the callee, at the same place as the
old `check_state!`: after the compare-exchange (:211-219), before the byte stores (:232-237), the
keep-alive (:238-243) and the key store (:244). Afterwards the key cell holds the in-progress
marker, no byte is written, `allocated_slots` is not given back, and the read lock is released on
unwind. Java: the exception leaves `insertKey` between :143 and :152 with the same state. The
buffer is a local and is dropped. The later-resize note of dm1-r1 (a Rust-only panic text where
Java would copy the marker) is unchanged by dm2.

## 4. Nothing else depends on what changed

- **Stores against the key publication.** The byte stores are still `Relaxed`, still all before
  the `SeqCst` key store at :244. Their count is now always L where it was D; a reader cannot see
  the slot before :244, so the extra stores in a D < L case are not visible. No `Ordering`
  argument changed.
- **The cast.** `self.digest_length as i32`: L is 32, 20 or 16 (the three functions of
  `DigestHashFunction`, fingerprint.rs:13-15). No truncation. The callee's own
  `i32::try_from(buf.len())` cannot fail for the same reason.
- **Read paths.** `slot_digest`, `read_digest_by_id`, the resize copy and `find_key` are not in
  the diff and read L bytes per slot as before.
- **Types.** `&mut slot_bytes` (a `&mut Vec<u8>`) coerces to `&mut [u8]`; `digest` is
  `&mut Fingerprint` and the method takes `&mut self`; the method is `pub`. `zip(slot_bytes)`
  yields `u8` by value, as `zip(value)` did.
- **The import.** `check_state` has no use left in the staged file (grep: 0). `check_argument` is
  still used at :100.
- **`unsafe`.** None added; the three sites of dm1 are untouched. The author's choice of a buffer
  over an unsafe slice of the table's cells is the right one: same bytes, same outcomes, no new
  SAFETY argument.

## 5. The comment's form

:224 is prose naming the Java call, :225-228 a PORT note saying what differs and why. No
`// Java:` marker on the inner site; the method's own marker at :198 stands. The dropped PORT
lines about the exception's cause are covered at the port itself (fingerprint.rs:90-92). Within
the project's forms; see D-1 for one cite.

## Non-blocking (all S4)

- **D-1.** :224 names the Java call without its lines. The removed comment carried a line cite,
  and the test at :670-672 has one. Suggest `(DigestMap.java:148-151)` at the end of :224.
- **D-2.** :228 "its tail … staying zero": the tail is now stored as zero from the buffer, not
  left alone. The value is the same. "being zero" would be exact.
- **D-3.** No test in digest_map.rs covers D < L through the map (a SHA-1 digest into a SHA-256
  map reads back as the digest and twelve zero bytes), and none covers the kept state after
  D > L. Both are covered at the callee (fingerprint.rs:565-616). Neither is new with dm2;
  optional.
- **D-4.** One more allocation per insert (the buffer beside the callee's digest vector, at most
  32 bytes each). Java writes in place. Not observable.
- **D-5, outside the diff, for root or the callee's owner.** fingerprint.rs:105 and :112-113
  cite JDK lines as "JDK 25.0.1"; the record's first line says `java.version=25.0.2`. I did not
  read JDK source and cannot say which version the cited lines belong to.

## Not checked

- Nothing was compiled or run. The three judges in `checks.txt` are the author's plan, not a
  result.
- The callee as a port: I read `digest_and_reset_into` for the arguments this site passes and
  compared its outcomes with the record. I did not review its other branches, its tests, or the
  JDK lines it cites (no JDK source read).
- The record itself: read as given, not re-made.
- The file outside the diff: I read the non-test part of the staged file (:1-411) for this
  change's dependencies only. The differences between the file dm1-r1 passed (5bc8855c…) and
  today's base (e93ee69a…) were not compared; the dm1 staged copy is no longer at its path.
- `make.py` and `prepare.sh` were read, not run; `prepare-before-guard.sh` was not read.

## Rule for the next change

As before: a change to a non-test line of `digest_map.rs` needs this role again. D-1 and D-2 are
comment words only; if the author takes them, the new sums go to root, and no re-check by this
role is needed for those two edits alone.
