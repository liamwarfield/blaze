# Response to the review of checkpoint 55's ports (blaze_vfs, blaze_util)

Answers the findings of `docs/reviews/2026-12-04-ports-55.md` that the review sent back to the
sweep thread: F3.1 (S1, the STOP for blaze_vfs) and F4.2 (S2). The tree is the working tree
on top of `87a85055`, uncommitted.

## F3.1 (S1): the `DeleteTreesBelow` line numbers

Fixed. The nine constants in `crates/blaze_vfs/src/delete_trees_below.rs` (module `line`) are
now the oracle's: 764, 774, 782, 792, 829, 838, 875, 938, 986 (were 763, 773, 781, 791, 828, 837,
874, 937, 985). The `// Java:` markers next to them are the same numbers.

**How the numbers are derived (one rule for all twenty).** Every `[unix_jni.cc:<line>] ` prefix
comes from the strings compiled into the oracle's library (`main/native/libunix_jni.so` inside
the install base's `A-server.jar`), never from counting source lines. The compiler records the
line where a macro call's statement ends, so a call that spans two lines (each
`POST_DELETE_TREES_BELOW_EXCEPTION`) carries its second line. The new tool
`scripts/unix-jni-lines/run` (`help` prints its usage) extracts the library and prints the
numbers:

```
104 110 111 112 114 115 119 120 124 125 126 129 130 131 133 134 135 262 281 297 382 444 471
562 581 599 638 660 684 764 774 782 792 829 838 875 938 986
```

- The nine `DeleteTreesBelow` prefixes are whole strings in the library: 764 to 986 above.
- The eleven `POST_EXCEPTION_FROM_ERRNO` prefixes Blaze uses (`jni_line` in
  `crates/blaze_vfs/src/unix_file_system.rs`) are stored inline in 16-byte pieces:
  262, 281, 297, 382, 444, 471, 562, 581, 638, 660, and 1041, which shows as `104` because the
  piece is cut after it. They are the constants Blaze has, as the reviewer found. These calls
  are one line each, so source-line counting and the library agree for them. The module comment
  now names the tool and the rule.
- Not used by Blaze: 599 (readdir's `closedir`, which std's `read_dir` does not report) and 684
  (`mkfifo`, which only Java's tests call). The numbers from 110 to 135 belong to other native
  modules (system notifications) in the same library.

Tests: blaze_vfs 146 passed, 0 failed, 12 ignored. No test held the old numbers.

## F4.2 (S2): a release lost for `acquire_uninterruptibly` waiters

Fixed in `crates/blaze_util/src/semaphore.rs`. When a waiter in `acquire` leaves on an interrupt
and a permit is available, it passes the wake-up on (`notify_one`). Java's
`AbstractQueuedSynchronizer.cancelAcquire` does the same: a cancelled waiter wakes its successor.
So a release whose wake-up reached the interrupted waiter still reaches a waiter in
`acquire_uninterruptibly`, which does not poll.

New test `a_release_is_not_lost_when_the_woken_waiter_is_interrupted` runs 50 rounds of one
interruptible and one uninterruptible waiter, an interrupt, and one release. Each round checks
that the uninterruptible waiter gets the permit within 5 s. When the interruptible waiter took
the permit before it saw the interrupt (which Java allows), the round releases once more.

- Without the fix (the notify removed): the test fails, the waiter is left asleep.
- With it: blaze_util's semaphore tests pass (6 of 6).
