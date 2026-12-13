//! Port of the analysis tests of
//! `src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java` (a
//! `BuildViewTestCase`). The builder-level tests are in `crates/blaze_exec/tests/spawn_action_test.rs`.

use crate::testing::BuildViewTestCase;

/// Tests that the ExtraActionInfo proto that's generated from an action, contains Aspect-related
/// information.
// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:443 SpawnActionTest.testGetExtraActionInfoOnAspects
#[test]
#[ignore = "blocked on the harness: BuildViewTestCase.getGeneratingAction of an artifact owned by an aspect key (SimpleAspectKey) is unported!() in blaze_sky_top/src/testing/build_view_test_case.rs:2464 (Java BuildViewTestCase.getGeneratingAction looks the action up through the aspect's AspectValue)"]
fn test_get_extra_action_info_on_aspects() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[
            r#"load("//a:def.bzl", "testrule")"#,
            "",
            "testrule(",
            r#"    name = "a","#,
            r#"    deps = [":b"],"#,
            ")",
            "",
            r#"testrule(name = "b")"#,
        ],
    );
    t.scratch.file(
        "a/def.bzl",
        &[
            "MyInfo = provider()",
            "",
            "def _aspect_impl(target, ctx):",
            r#"    f = ctx.actions.declare_file("foo.txt")"#,
            r#"    ctx.actions.run_shell(outputs = [f], command = 'echo foo > "$1"')"#,
            "    return MyInfo(output = f)",
            "",
            "def _rule_impl(ctx):",
            "    return DefaultInfo(",
            "        files = depset([artifact[MyInfo].output for artifact in ctx.attr.deps]),",
            "    )",
            "",
            "aspect1 = aspect(",
            "    _aspect_impl,",
            r#"    attr_aspects = ["deps"],"#,
            r#"    attrs = {"parameter": attr.string(values = ["param_value"])},"#,
            ")",
            "testrule = rule(_rule_impl, attrs = {",
            r#"    "deps": attr.label_list(aspects = [aspect1]),"#,
            r#"    "parameter": attr.string(default = "param_value"),"#,
            "})",
        ],
    );

    // update(ImmutableList.of("//a:a"), keepGoing = false, loadingPhaseThreads = 1,
    // doAnalysis = true, new EventBus())
    t.update(&["//a:a"]).expect("the analysis of //a:a");

    let target = t
        .get_configured_target("//a:a")
        .expect("the configured target");
    let files = crate::testing::get_files_to_build(&target).to_list();
    assert_eq!(files.len(), 1, "getSingleton");
    let action = t
        .get_generating_action(&files[0])
        .expect("a generating action");
    let extra_action_info = action
        .get_extra_action_info(&blaze_actions::actions::action_key_context::ActionKeyContext::new())
        .unwrap();
    #[allow(deprecated)]
    let (aspect_name, aspect_parameters) = (
        extra_action_info.aspect_name.clone(),
        extra_action_info.aspect_parameters.clone(),
    );
    assert_eq!(aspect_name.as_deref(), Some("//a:def.bzl%aspect1"));
    // getAspectParametersMap() containsExactly("parameter", StringList["param_value"])
    let parameters: Vec<(String, Vec<String>)> = aspect_parameters
        .into_iter()
        .map(|entry| (entry.key, entry.value.unwrap_or_default().value))
        .collect();
    assert_eq!(
        parameters,
        vec![("parameter".to_string(), vec!["param_value".to_string()])]
    );
}
