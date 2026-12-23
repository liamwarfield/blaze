//! The JUnit tests of `skyframe/packages` (AbstractPackageLoaderTest, run through
//! BazelPackageLoaderTest). The standalone package loader is a library for other tools that the
//! bazel binary does not link (see the `PORT: skipped` lines in `package_function.rs`); its only
//! end-to-end test, src/test/shell/bazel/bazel_package_loader_test.sh, runs the Java
//! `BazelPackageLoaderTester` and uses the binary under test only for `bazel info install_base`.
//!
//! Not ported: every test below; row `package-loader` of docs/not-ported.md (18; root's ruling
//! 2026-12-04). No stubs (19:11 rule): one comment per Java @Test method, for the coverage map.

// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:92 AbstractPackageLoaderTest.simpleNoPackage
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:105 AbstractPackageLoaderTest.simpleBadPackage
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:117 AbstractPackageLoaderTest.simpleGoodPackage
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:130 AbstractPackageLoaderTest.simpleMultipleGoodPackage
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:156 AbstractPackageLoaderTest.testGoodAndBadAndMissingPackages
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:189 AbstractPackageLoaderTest.loadPackagesToleratesDuplicates
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:208 AbstractPackageLoaderTest.simpleGoodPackage_Starlark
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:233 AbstractPackageLoaderTest.externalFile_SupportedByDefault
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:247 AbstractPackageLoaderTest.externalFile_AssumeNonExistentAndImmutable
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:263 AbstractPackageLoaderTest.testNonPackageEventsReported
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:280 AbstractPackageLoaderTest.testClosesForkJoinPool
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:289 AbstractPackageLoaderTest.loadingContext_loadModules_basicFunctionality
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:332 AbstractPackageLoaderTest.loadingContext_loadModules_failsOnBrokenModule
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:365 AbstractPackageLoaderTest.loadingContext_loadModules_failsOnCycle
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:412 AbstractPackageLoaderTest.loadingContext_resetsLoadedEvents
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/AbstractPackageLoaderTest.java:468 AbstractPackageLoaderTest.loadingContext_getRepositoryMapping_basicFunctionality

// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/BazelPackageLoaderTest.java:154 BazelPackageLoaderTest.simpleLocalRepositoryPackage
// Java: src/test/java/com/google/devtools/build/lib/skyframe/packages/BazelPackageLoaderTest.java:178 BazelPackageLoaderTest.buildDotBazelForSubpackageCheckDuringGlobbing
