# Protobuf test schemas

`test_protos.desc` is a `FileDescriptorSet` used only by the `blaze_protos` tests, which read it
with `include_bytes!`. It is never built into the `blaze` binary.

It was written by `protoc` 33.4 (libprotoc 33.4), built by the oracle (Bazel 9.3.2) from
`@protobuf//:protoc` with the repository cache alone (no download), from the eleven test
`.proto` files of protobuf 33.4 (`protobuf-33.4.bazel.tar.gz`, the version Bazel 9.3.2 pins)
whose types protobuf-java's `TextFormatTest.java` uses. The set was made with
`--include_imports`, so it also holds the schemas those files import: among them
`google/protobuf/any.proto`, which `com/google/protobuf/any_test.proto` imports, and
`google/protobuf/descriptor.proto`, which `unittest_proto3_optional.proto` imports. It has no
source info (no comment text). `PROVENANCE` lists the `protoc` sha256, the archive sha256, each input's path and sha256,
the exact command and the sha256 of the set. `scripts/test-protos/run` remakes it
(`build-protoc`, then `make-set`).

The schemas are protobuf's and stay under protobuf's licence (BSD-3-Clause, "Copyright 2008
Google Inc.", the archive's `LICENSE`, sha256
6e5e117324afd944dcf67f36cf329843bc1a92229a8cd9bb573d7a83130fea7d). The `.proto` sources
themselves are not copied here.
