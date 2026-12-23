//! `ModuleActionContextRegistry.logActionContexts` (BlazeExecutor.java:78) for a plain build:
//! one server-log record per identifying type, naming the context that won. Expected records:
//! the oracle's java.log of `bazel build` of one genrule at default options (recorded
//! 2026-12-22, ~/.cache/blaze/work/exec-6/dcc-probe/rec5b/java-222440.676998.log, 14 records).
//! Java writes them in its map's hash order; they are compared as a set.

use std::collections::BTreeSet;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use parking_lot::Mutex;

static RECORDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn capture(
    _level: blaze_util::server_logger::Level,
    class: &str,
    method: &str,
    message: &str,
    _cause: Option<&str>,
) {
    if class == "com.google.devtools.build.lib.exec.ModuleActionContextRegistry"
        && method == "logActionContexts"
    {
        RECORDS.lock().push(message.to_owned());
    }
}

const ORACLE_RECORDS: [&str; 14] = [
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.analysis.test.TestActionContext\" = [StandaloneTestStrategy]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.rules.cpp.CppIncludeScanningContext\" = [CppIncludeScanningContextImpl]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.exec.RemoteLocalFallbackRegistry\" = [SpawnStrategyRegistry]",
    "IdentifyingTypeToContext: \"class com.google.devtools.build.lib.exec.SpawnStrategyResolver\" = [SpawnStrategyResolver]",
    "IdentifyingTypeToContext: \"class com.google.devtools.build.lib.rules.java.JavaCompileActionContext\" = [JavaCompileActionContext]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.analysis.actions.FileWriteActionContext\" = [FileWriteStrategy]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.analysis.WorkspaceStatusAction$Context\" = [BazelWorkspaceStatusActionContext]",
    "IdentifyingTypeToContext: \"class com.google.devtools.build.lib.exec.SpawnStrategyRegistry\" = [SpawnStrategyRegistry]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.analysis.actions.TemplateExpansionContext\" = [LocalTemplateExpansionStrategy]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.actions.DynamicStrategyRegistry\" = [SpawnStrategyRegistry]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.analysis.actions.SymlinkTreeActionContext\" = [SymlinkTreeStrategy]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.rules.cpp.SwigIncludeScanningContext\" = [SwigIncludeScanningContextImpl]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.exec.SpawnCache\" = [RemoteSpawnCache]",
    "IdentifyingTypeToContext: \"interface com.google.devtools.build.lib.rules.cpp.CppIncludeExtractionContext\" = [CppIncludeExtractionContextImpl]",
];

#[test]
fn plain_build_logs_the_oracle_action_contexts() {
    // Set before the runtime exists (the sink is set once per process).
    blaze_util::server_logger::set_sink(capture);
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "x/BUILD",
        &["genrule(name = 'x', outs = ['x.out'], cmd = 'touch $@')"],
    );
    RECORDS.lock().clear();
    assert!(t.build_target(&["//x"]).is_success());
    let records = RECORDS.lock().clone();
    assert_eq!(records.len(), 14, "{records:#?}");
    let got: BTreeSet<&str> = records.iter().map(String::as_str).collect();
    let expected: BTreeSet<&str> = ORACLE_RECORDS.into_iter().collect();
    assert_eq!(got, expected);
}
