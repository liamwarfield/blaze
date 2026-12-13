//! Port of `src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java`.
//!
//! Every test of the Java class runs under `BuildViewTestCase` with a Bazel module registry
//! (`bare_rule@1.0`), MODULE.bazel resolution and Starlark rule analysis, and inspects the
//! `RepoMappingManifestAction` that analysis registers. Blaze has no analysis layer yet, so the
//! tests are ignored stubs.

// Java: RunfilesRepoMappingManifestTest.diamond runs in blaze_sky_top/src/tests/runfiles_repo_mapping_manifest_test.rs

// Java: RunfilesRepoMappingManifestTest.runfilesFromToolchain runs in blaze_sky_top/src/tests/runfiles_repo_mapping_manifest_test.rs

// Java: RunfilesRepoMappingManifestTest.actionRerunsOnRepoMappingChange_repoName runs in blaze_sky_top/src/tests/runfiles_repo_mapping_manifest_test.rs

// Java: RunfilesRepoMappingManifestTest.actionRerunsOnRepoMappingChange_newEntry runs in blaze_sky_top/src/tests/runfiles_repo_mapping_manifest_test.rs

// Java: RunfilesRepoMappingManifestTest.hasMappingForSymlinks runs in blaze_sky_top/src/tests/runfiles_repo_mapping_manifest_test.rs

// Java: RunfilesRepoMappingManifestTest.repoMappingOnFilesToRunProvider runs in blaze_sky_top/src/tests/runfiles_repo_mapping_manifest_test.rs

// Java: RunfilesRepoMappingManifestTest.runfilesFromExtension (compactRepoMapping = true) runs in blaze_sky_top/src/tests/runfiles_repo_mapping_manifest_test.rs

// Java: RunfilesRepoMappingManifestTest.runfilesFromExtension (compactRepoMapping = false) runs in blaze_sky_top/src/tests/runfiles_repo_mapping_manifest_test.rs
