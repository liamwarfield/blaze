//! Classes of `lib/util` and `lib/collect` that stand for a Java idiom Rust has in the language or
//! in `std`, or that serve only the JVM. Their uses are ported with the Rust form; the lines below
//! name, per Java method, what plays its role.

// PORT: skipped (rust-idiom): Rust enums (Result or an enum of the use) at each of the 42 uses: Either.ofLeft, Either.ofRight, Either.consume, Either.map
// PORT: skipped (rust-idiom): Rust enums (Result or an enum of the use) at each of the 42 uses: Either.hashCode, Either.equals, Either.toString
// PORT: skipped (rust-idiom): Result (derive(PartialEq, Hash, Debug) where needed): ValueOrException.ofValue, ValueOrException.ofException, ValueOrException.isPresent
// PORT: skipped (rust-idiom): Result (derive(PartialEq, Hash, Debug) where needed): ValueOrException.get, ValueOrException.getUnchecked, ValueOrException.getException
// PORT: skipped (rust-idiom): Result (derive(PartialEq, Hash, Debug) where needed): ValueOrException.toString, ValueOrException.equals, ValueOrException.hashCode
// PORT: skipped (rust-idiom): Rust tuples: Pair.of, Pair.getFirst, Pair.getSecond
// PORT: ported elsewhere, in blaze_runtime/src/bazel_modules.rs (its CacheHit is a Pair in Java): Pair.equals, Pair.hashCode
// PORT: skipped (rust-idiom): Rust has no null (Option and std collections at the uses): CollectionUtils.asSetWithoutNulls, CollectionUtils.copyOf, CollectionUtils.isNullOrEmpty
// PORT: skipped (rust-idiom): CharSequence plumbing (the ported uses render with Display): OnDemandString.charAt, OnDemandString.length, OnDemandString.subSequence
// PORT: skipped (rust-idiom): JVM-only (jdk.internal.misc.Blocker for virtual threads around blocking calls): Blocker.begin, Blocker.end, Blocker.blockerType
// PORT: skipped (rust-idiom): JVM-only (jdk.internal.misc.Blocker for virtual threads around blocking calls): Blocker.getEnd, Blocker.getBegin
// PORT: skipped (rust-idiom): the private constructor of a static-only class: FileChannels.<init>
// PORT: skipped (rust-idiom): a holder of the JVM's java.lang.ref.Cleaner (Rust drops values deterministically): BazelCleaner.<init>
// PORT: skipped (rust-idiom): JVM-only (FileChannel interruptibility; Rust I/O is never closed by an interrupt): FileChannels.setUninterruptible
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): PathFragmentFilter.convert, PathFragmentFilter.getTypeDescription
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): PathFragmentFilter.isIncluded, PathFragmentFilter.toString
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): ByteStringDeterministicWriter.writeTo, ByteStringDeterministicWriter.getBytes
// PORT: skipped (dead-at-pin): no caller at the pin: UserUtils.getOriginatingUser
// PORT: skipped (dead-at-pin): unused at the pin (no class outside util/io refers to it, so --test_output and worker logs never pass through it): StreamDemultiplexer.close, StreamDemultiplexer.flush, StreamDemultiplexer.write, StreamDemultiplexer.parseSize
// PORT: skipped (dead-at-pin): unused at the pin (no class outside util/io refers to it, so --test_output and worker logs never pass through it): StreamDemultiplexer.parseMarkerByte, StreamDemultiplexer.parsePayload
// PORT: skipped (dead-at-pin): unused at the pin (no class outside util/io refers to it, so --test_output and worker logs never pass through it): StreamMultiplexer.flushingHook, StreamMultiplexer.createStdout, StreamMultiplexer.createStderr, StreamMultiplexer.createControl
// PORT: skipped (dead-at-pin): unused at the pin (no class outside util/io refers to it, so --test_output and worker logs never pass through it): LineFlushingOutputStream.write, LineFlushingOutputStream.close, LineFlushingOutputStream.flush, LineFlushingOutputStream.flushingHook
// PORT: skipped (dead-at-pin): unused at the pin (no class outside util/io refers to it, so --test_output and worker logs never pass through it): LinePrefixingOutputStream.<init>, LinePrefixingOutputStream.flushingHook
// PORT: skipped (serialization): serialization for remote analysis caching (not ported, ruling 2026-11-19 (1)): NestedSetCodecWithStore.getEncodedClass, NestedSetCodecWithStore.serialize, NestedSetCodecWithStore.deserialize
// PORT: skipped (serialization): serialization for remote analysis caching (not ported, ruling 2026-11-19 (1)): NestedSetCodecWithStore.intern, NestedSetCodecWithStore.hashCode, NestedSetCodecWithStore.deserializingAndMaterializedSetsAreEqual, NestedSetCodecWithStore.equals
