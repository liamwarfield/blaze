//! The "build phase marker" events of a JSON profile (`Profiler.markPhase`) in a build with and
//! without merged analysis and execution. Expected lists from the oracle (Bazel 9.3.2):
//! `scripts/exec/phase-marker-probe/run ~/.cache/blaze/work/exec-6/phase-probe`, one genrule
//! `//:g`, files `noskymeld.phases` (sha256 165dbd7b19beab8f8efc75e43f1f0c0a7acefd15026eb1ffd9c55d08e4b72f12)
//! and `skymeld.phases` (sha256 cf32dac0f2abca277c12abf0d687d2309fdc95485a5682ee85f0eb6311007f5f) there.
//!
//! PORT: no JUnit test at the pin checks the phases of a build; `ProfilerTest` checks the markers
//! of a profiler driven by hand (blaze_runtime tests/profiler_test.rs).

use blaze_buildtool_testing::BuildIntegrationTestCase;

/// The names of the profile's phase marker events, in timestamp order.
fn phase_markers(profile: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(profile).expect("the JSON profile");
    let data: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let events = match &data {
        serde_json::Value::Object(o) => o["traceEvents"].as_array().expect("traceEvents").clone(),
        serde_json::Value::Array(a) => a.clone(),
        other => panic!("not a trace: {other}"),
    };
    let mut markers: Vec<(i64, String)> = events
        .iter()
        .filter(|e| e.get("cat").and_then(|c| c.as_str()) == Some("build phase marker"))
        .map(|e| {
            (
                e.get("ts").and_then(|t| t.as_i64()).unwrap_or(0),
                e["name"].as_str().expect("name").to_string(),
            )
        })
        .collect();
    markers.sort_by_key(|(ts, _)| *ts);
    markers.into_iter().map(|(_, name)| name).collect()
}

fn build_with_profile(merged_analysis_execution: bool) -> Vec<String> {
    let profile_dir = tempfile::tempdir().expect("temporary directory");
    let profile = profile_dir.path().join("profile.json");
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&[
        &format!("--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"),
        &format!("--profile={}", profile.display()),
    ]);
    t.write(
        "BUILD",
        &["genrule(name = 'g', outs = ['g.txt'], cmd = 'echo hi > $@')"],
    );
    assert!(t.build_target(&["//:g"]).is_success());
    phase_markers(&profile)
}

/// Not in Java's tests: without merged analysis and execution the build marks "Prepare for build"
/// (ExecutionTool.prepare, :617) and "Build artifacts" (ExecutionTool.executeBuild, :458); with
/// it, one "Load, analyze dependencies and build artifacts". One test, so that the process-wide
/// profiler serves one build at a time.
// The marking methods: ExecutionTool.prepare (ExecutionTool.java:615) and
// ExecutionTool.executeBuild (:372).
#[test]
fn blaze_only_phase_markers_follow_the_oracle_with_and_without_merged_execution() {
    assert_eq!(
        build_with_profile(false),
        vec![
            "Launch Blaze",
            "Initialize command",
            "Evaluate target patterns",
            "Load and analyze dependencies",
            "Prepare for build",
            "Build artifacts",
            "Complete build",
        ]
    );
    assert_eq!(
        build_with_profile(true),
        vec![
            "Launch Blaze",
            "Initialize command",
            "Evaluate target patterns",
            "Load, analyze dependencies and build artifacts",
            "Complete build",
        ]
    );
}
