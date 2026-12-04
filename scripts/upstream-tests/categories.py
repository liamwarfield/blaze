"""Why upstream tests do not count on this machine (pin 9.3.2, Fedora 44 x86-64, 16 cores).

summarize uses OVERRIDES (per target, set after reading the logs of both baseline runs and a
--test-jobs 2 retry) first, then the first matching pattern over the failing shards' test.log.
VACUOUS targets pass without running a test function on Linux; they are kept out of the
passing list, since any binary passes them.
"""

CATEGORY_DOC = {
    "host-gcc-gcov": "gcov output of the host GCC 16.2 differs from the expected coverage text "
                     "(upstream CI also skips these on Rocky Linux 8 for its gcov version)",
    "host-no-clang": "test builds with --repo_env=CC=clang (or a module that does); clang is "
                     "not installed",
    "host-jdk": "@local_jdk resolves to the host javac's JDK 11 (alternatives: java is 25, "
                "javac is temurin-11); VanillaJavaBuilder needs Java 17+",
    "release-binary": "expects 'release: development version' from a from-source //src:bazel; "
                      "the binary under test is a release build",
    "memory-cap": "OOM-killed under the job's MemoryMax=14G",
    "network": "needs network the sandbox blocks or an external host",
    "timeout": "hit the size timeout on this machine",
    "uncategorized": "not yet classified",
}

# (category, regex), first match wins.
PATTERNS = [
    ("host-no-clang", r"Cannot find gcc or CC \(clang\)"),
    ("network", r"UnknownHostException|Network is unreachable|Temporary failure in name resolution"
                r"|Error downloading|connect timed out"),
]

# label -> category, from reading the logs.
OVERRIDES = {
    "//src/test/shell/bazel:bazel_cc_code_coverage_test": "host-gcc-gcov",
    "//src/test/shell/bazel:bazel_coverage_cc_head_test_gcc": "host-gcc-gcov",
    "//src/test/shell/bazel:bazel_coverage_cc_released_test_gcc": "host-gcc-gcov",
    "//src/test/shell/bazel:cc_integration_test": "host-no-clang",
    "//src/test/shell/bazel:path_mapping_test": "host-no-clang",
    "//src/test/shell/integration:bazel_java_test": "host-jdk",
    "//src/test/shell/integration:info_test": "release-binary",
    "//src/test/shell/bazel:bazel_proto_library_test": "memory-cap",  # if it fails every run
}

# Flaky on the oracle here (pass in some baseline runs, not in others), with the cause.
FLAKY_DOC = {
    "//src/test/shell/bazel:bazel_proto_library_test":
        "shard 2's inner Bazel compiles protobuf with 16 parallel C++ jobs and is OOM-killed when "
        "the job's MemoryMax=14G is reached (also at --test-jobs 2); passes when memory allows",
    "//src/test/py/bazel:bazel_module_test":
        "testReverseDependencyDirection: 'JUST FETCHED: bar' missing (refetch timing); failed in "
        "run 2 and in the retry",
    "//src/test/shell/bazel:external_integration_test":
        "oracle-9.3.2-iso-r1, shard 4: test_flip_flopping waited for its own HTTP server until "
        "the 900s timeout (curl got 'Received HTTP/0.9 when not allowed' on the port the server "
        "had announced: another process answered there); test_integrity_correct and "
        "test_query_cached, later in that shard, never started. Passed in r2 and r3. (With the "
        "shared repository cache of the first baseline the test_deferred_download_* functions "
        "hung instead; under the per-action cache they pass in all three runs.)",
    "//src/test/shell/integration:bazel_worker_test":
        "test_worker_restarts_when_worker_runfiles_change: worker restart count 1, expected 2",
    "//src/test/shell/integration:build_event_stream_test":
        "test_glob_filesystem_operation_cost: cost differs; a large failure log then overflows "
        "unittest.bash's perl XML writer (Argument list too long), losing later testcases",
}

# Pass without running any test function on Linux.
VACUOUS = {
    "//src/test/py/bazel:bazel_windows_cpp_test": "windows-only",
    "//src/test/py/bazel:bazel_windows_symlinks_test": "windows-only",
    "//src/test/py/bazel:bazel_windows_test": "windows-only",
    "//src/test/py/bazel:test_wrapper_test": "windows-only",
    "//src/test/shell/bazel:bazel_windows_example_test": "windows-only",
    "//src/test/shell/bazel:bazel_windows_java8_cross_drive_test": "windows-only",
    "//src/test/shell/bazel:bazel_windows_java11_cross_drive_test": "windows-only",
    "//src/test/shell/bazel:bazel_windows_java17_cross_drive_test": "windows-only",
    "//src/test/shell/bazel:bazel_windows_java21_cross_drive_test": "windows-only",
    "//src/test/shell/bazel/apple:bazel_apple_test": "macos-only",
    "//src/test/shell/bazel/apple:bazel_objc_test": "macos-only",
    "//src/test/shell/bazel:cpp_darwin_integration_test": "macos-only",
    "//src/test/shell/bazel:bazel_java_test_no_windows": "never calls run_suite (upstream)",
    "//src/test/shell/bazel:cc_import_starlark_test": "run_suite commented out (upstream)",
}

# Not applicable to a binary without a JVM (the user's ruling of 2026-12-03, docs/decisions.md:
# "It's fine to remove the JVM bound functions"). `compare` reports these names in their own
# class `not-applicable`: never retained, lost, absent or new, and out of the denominators. A
# target all of whose baseline functions are listed leaves the target denominator; a target
# with some of them is judged on the rest. Every name must be in the baseline summary's passing
# list (checked at start), and one that passes in a result is reported as a stale entry.
# Lines are of the pinned source, src/test/...
_DGE = ("shell/integration/discard_graph_edges_test.sh:51 runs the JDK's jmap -histo:live on "
        "the server's pid and counts Java classes")
NOT_APPLICABLE = {
    "//src/test/shell/integration:discard_graph_edges_test#test_packages_cleared":
        _DGE + " (:209 in prepare_histogram, :244 counts PackageValue, Module, "
        "RuleConfiguredTarget and InMemoryNodeEntry instances)",
    "//src/test/shell/integration:discard_graph_edges_test#test_packages_cleared_nobatch":
        _DGE + " (:386 runs test_packages_cleared, which reads a jmap histogram, :209)",
    "//src/test/shell/integration:discard_graph_edges_test"
    "#test_packages_cleared_implicit_noincrementality_data":
        _DGE + " (:396 runs test_packages_cleared, which reads a jmap histogram, :209)",
    "//src/test/shell/integration:discard_graph_edges_test"
    "#test_actions_not_deleted_after_execution":
        _DGE + " (:412, counting GenRuleAction instances)",
    "//src/test/shell/integration:discard_graph_edges_test"
    "#test_rules_with_no_actions_deleted_if_not_top_level":
        _DGE + " (:440 and :448, counting RuleConfiguredTargetValue instances)",
    "//src/test/shell/integration:discard_graph_edges_test"
    "#test_aspects_with_no_actions_deleted_if_not_top_level":
        _DGE + " (:473 and :481, counting AspectValue instances)",
    "//src/test/shell/integration:nonincremental_builds_test"
    "#test_inmemory_state_present_after_build":
        "shell/integration/nonincremental_builds_test.sh:115 runs jmap -histo:live on the "
        "server's pid and expects the Java classes GenRuleAction and InMemoryNodeEntry (:118)",
    "//src/test/shell/integration:nonincremental_builds_test"
    "#test_inmemory_state_absent_after_build_with_nokeep_state":
        "shell/integration/nonincremental_builds_test.sh:129 and :134 run jmap -histo:live on "
        "the server's pid and expect no GenRuleAction or InMemoryNodeEntry instances (:137)",
    "//src/test/shell/integration:discard_analysis_cache_test"
    "#test_aspect_and_configured_target_cleared":
        "shell/integration/discard_analysis_cache_test.sh:185, :197 and :215 run jmap "
        "-histo:live on the server's pid and count RuleConfiguredTarget and Aspect instances",
    "//src/test/shell/integration:dump_test#test_memory_summary":
        "shell/integration/dump_test.sh:60 runs `dump --memory=deep,summary`, which measures "
        "the objects a node retains by walking the JVM heap (ObjectGraphTraverser, Java "
        "reflection)",
    "//src/test/shell/integration:dump_test#test_memory_shallow":
        "shell/integration/dump_test.sh:81 runs `dump --memory=shallow,count` and expects the "
        "Java class count \"net.starlark.java.eval.Module\": 1 from the JVM heap walk",
    "//src/test/shell/integration:dump_test#test_memory_full":
        "shell/integration/dump_test.sh:97 and :101 run `dump --memory=full` and expect the "
        "Java class count \"com.google.devtools.build.lib.skyframe.PackageValue\": 1 (:103)",
    "//src/test/shell/integration:dump_test#test_memory_needle":
        "shell/integration/dump_test.sh:112 and :114 run `dump --memory=...,needle=<Java class>`"
        " and expect a heap path to com.google.devtools.build.lib.packages.Package",
    "//src/test/shell/integration:dump_test#test_memory_transitive":
        "shell/integration/dump_test.sh:133 runs `dump --memory=transitive,count` and expects "
        "the Java class count InputFileConfiguredTarget: 2 from the JVM heap walk",
    "//src/test/shell/integration:dump_test#test_memory_after_build":
        "shell/integration/dump_test.sh:145 builds with --experimental_skyframe_memory_dump, "
        "which BuildTool.java:922 hands to SkyframeMemoryDumper, a reflection walk over the "
        "JVM objects each Skyframe node retains",
    "//src/test/shell/bazel:command_profiler_test#test_alloc_profiler_enabled":
        "shell/bazel/command_profiler_test.sh:57 builds with --experimental_command_profile="
        "alloc, which starts async-profiler's JVM allocation profiling into a JFR file "
        "(CommandProfilerModule.java:110, :159); the test checks the file (:60)",
    "//src/test/shell/bazel:command_profiler_test#test_lock_profiler_enabled":
        "shell/bazel/command_profiler_test.sh:57 builds with --experimental_command_profile="
        "lock, which starts async-profiler's Java monitor-contention profiling into a JFR file "
        "(CommandProfilerModule.java:110, :159); the test checks the file (:60)",
    "//src/test/shell/integration:client_test#test_local_startup_timeout":
        "shell/integration/client_test.sh:579 starts the server with --host_jvm_args="
        "-agentlib:jdwp=...,suspend=y, a JVM debug agent that stops the server until a "
        "debugger attaches, to make the client time out",
    "//src/test/shell/integration:bazel_java_test#test_server_javabase":
        "shell/integration/bazel_java_test.sh:40 passes --server_javabase=<dir> and expects the "
        "client to start <dir>/bin/java as the server; :48 expects `info` java-home to be the "
        "embedded JDK",
    "//src/test/py/bazel:remote_repo_contents_cache_test"
    "#RemoteRepoContentsCacheTest.testMemoryPressureRestartDuringCachedFetch":
        "py/bazel/bzlmod/remote_repo_contents_cache_test.py:2092-2096 shrinks the JVM heap "
        "(--host_jvm_args=-Xmx512m) so that minor GC events drop Skyframe state "
        "(--skyframe_high_water_mark_*), and :2116 expects the fetch restart that drop causes",
}
