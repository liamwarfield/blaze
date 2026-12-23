//! Port of the parts of `testutil/TestConstants.java` (src/test/java, the Bazel version) that
//! tests share: constants of the test environment.

/// `TestConstants.TOOLS_REPOSITORY`: the repository of the built-in tools
/// (`RepositoryName.BAZEL_TOOLS`), as tests print it into BUILD files.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:119 TestConstants.TOOLS_REPOSITORY
pub const TOOLS_REPOSITORY: &str = "@bazel_tools";

/// `TestConstants.LOAD_PROTO_LANG_TOOLCHAIN`: the `load` of `proto_lang_toolchain` from the
/// protobuf repository.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:30 TestConstants.LOAD_PROTO_LANG_TOOLCHAIN
pub const LOAD_PROTO_LANG_TOOLCHAIN: &str = "load('@com_google_protobuf//bazel/toolchains:proto_lang_toolchain.bzl', 'proto_lang_toolchain')";

/// `TestConstants.WORKSPACE_NAME`: the main repository's directory name in the runfiles tree.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:53 TestConstants.WORKSPACE_NAME
pub const WORKSPACE_NAME: &str = "_main";
