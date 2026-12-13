//! The tests of Java's `ConfiguredTargetQuerySemanticsTest`.
//!
//! Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java

use super::*;

#[allow(unused_imports)]
use blaze_query_engine::Setting;

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:71 ConfiguredTargetQuerySemanticsTest.testConfigurationRespected
pub fn test_configuration_respected(t: &mut AbstractQueryTest) {
    t.write_build_files_with_configurable_attributes_unconditionally();
    assert!(
        t.eval("deps(//configurable:main) ^ //configurable:adep")
            .is_empty(),
        "{:?}",
        t.eval("deps(//configurable:main) ^ //configurable:adep")
    );
    assert_eq!(
        t.eval("deps(//configurable:main) ^ //configurable:defaultdep")
            .len(),
        1,
        "{:?}",
        t.eval("deps(//configurable:main) ^ //configurable:defaultdep")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:412 ConfiguredTargetQuerySemanticsTest.testConfig_nullConfig
pub fn test_config_null_config(t: &mut AbstractQueryTest) {
    t.write_file(
        "test/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_library\")
java_library(
    name = \"my_java\",
    srcs = [\"foo.java\"],
)
"],
    );

    let result = t.eval_result("config(//test:foo.java,null)");
    assert_eq!(result.labels.len(), 1, "{:?}", result.labels);
    assert!(t.get_configuration(&result, 0).is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:428 ConfiguredTargetQuerySemanticsTest.testConfig_configHash
pub fn test_config_config_hash(t: &mut AbstractQueryTest) {
    t.create_config_transitioning_rule_class();
    t.write_file(
        "test/BUILD",
        &["load(\"//test:rules.bzl\", \"rule_with_deps_transition\", \"simple_rule\", \"string_flag\")

string_flag(
    name = \"my_flag\",
    build_setting_default = \"\",
)

rule_with_deps_transition(
    name = \"buildme\",
    deps = [\":mydep\"],
)

simple_rule(name = \"mydep\")
"],
    );

    // If we don't set --universe_scope=//test:buildme, cquery builds both //test:buildme and
    // //test:mydep as top-level targets. That means //test:mydep will have two configured
    // targets: one under the transitioned configuration and one under the top-level
    // configuration. By setting --universe_scope we ensure only the transitioned version exists.
    t.helper.set_universe_scope("//test:buildme");
    t.helper
        .set_query_settings(&[Setting::OnlyTargetDeps, Setting::NoImplicitDeps]);
    let correction = t.get_dependency_correction();
    let result = t.eval_result(&format!("deps(//test:buildme, 1){correction}"));
    assert_eq!(result.labels.len(), 2, "{:?}", result.labels);

    let my_dep_index = if result.labels[0] == "//test:mydep" {
        0
    } else {
        1
    };
    let my_dep_config = t
        .get_configuration(&result, my_dep_index)
        .expect("a configuration");
    let string_flag_config = t
        .get_configuration(&result, 1 - my_dep_index)
        .expect("a configuration");

    // Note: eval() resets the universe scope after each call. We have to xplicitly set it again.
    t.helper.set_universe_scope("//test:buildme");
    let r = t.eval_result(&format!(
        "config(//test:mydep, {})",
        my_dep_config.checksum()
    ));
    assert_eq!(r.labels.len(), 1, "{:?}", r.labels);

    t.helper.set_universe_scope("//test:buildme");
    let e = t.eval_query_exception(&format!(
        "config(//test:mydep, {})",
        string_flag_config.checksum()
    ));
    assert!(
        e.message.contains(
            "No target (in) //test:mydep could be found in the configuration with checksum"
        ),
        "{}",
        e.message
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:512 ConfiguredTargetQuerySemanticsTest.testConfig_exprArgumentFailure
pub fn test_config_expr_argument_failure(t: &mut AbstractQueryTest) {
    t.write_file(
        "test/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_library\")
java_library(
    name = \"my_java\",
    srcs = [\"foo.java\"],
)
"],
    );

    let eval_throws_result = t.eval_throws(
        "config(filter(\"??not-a-valid-regex\", //test:foo.java), null)",
        /* unconditionally_throws= */ true,
    );
    assert!(
        eval_throws_result
            .message
            .starts_with("illegal 'filter' pattern regexp '??not-a-valid-regex'"),
        "{}",
        eval_throws_result.message
    );
    assert_eq!(
        query_code(&eval_throws_result.failure_detail),
        Some(blaze_protos::failure_details::query::Code::SyntaxError as i32)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:543 ConfiguredTargetQuerySemanticsTest.testRecursiveTargetPatternNeverThrowsError
pub fn test_recursive_target_pattern_never_throws_error(t: &mut AbstractQueryTest) {
    t.write_file("parent/BUILD", &["filegroup(name = 'parent')"]);
    let parent = t.helper.get_root_directory().get_relative_str("parent");
    let child = parent.get_relative_str("child");
    child.create_directory().expect("create child");
    let bad_build = child.get_relative_str("BUILD");
    bad_build
        .create_symbolic_link(&bad_build)
        .expect("create symlink");

    t.helper.set_keep_going(true);
    assert_eq!(t.eval("//parent:all"), t.eval("//parent:parent"));

    t.helper.set_keep_going(false);
    t.helper.turn_off_fail_fast();
    let e = t.eval_throws_target_parsing_exception("//parent/...");
    assert_eq!(
        e.message,
        format!(
            "error loading package under directory 'parent': no such package 'parent/child': \
             Symlink cycle detected while trying to find BUILD file {}/parent/child/BUILD",
            t.helper.get_root_directory().get_path_string()
        )
    );
    assert_eq!(
        package_loading_code(&e.failure_detail),
        Some(
            blaze_protos::failure_details::package_loading::Code::SymlinkCycleOrInfiniteExpansion
                as i32
        )
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:573 ConfiguredTargetQuerySemanticsTest.testRecursiveTargetPatternOutsideOfScopeFailsGracefully
pub fn test_recursive_target_pattern_outside_of_scope_fails_gracefully(t: &mut AbstractQueryTest) {
    t.write_file("testA/BUILD", &["filegroup(name = 'testA')"]);
    t.write_file("testB/BUILD", &["filegroup(name = 'testB')"]);
    t.write_file("testB/testC/BUILD", &["filegroup(name = 'testC')"]);
    t.helper.set_universe_scope("//testA");
    let e = t.eval_query_exception("//testB/...");
    assert_eq!(
        query_code(&e.failure_detail),
        Some(blaze_protos::failure_details::query::Code::TargetNotInUniverseScope as i32)
    );
    assert!(
        e.message.contains("package is not in scope"),
        "{}",
        e.message
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:586 ConfiguredTargetQuerySemanticsTest.testMultipleTopLevelConfigurations_nullConfigs
pub fn test_multiple_top_level_configurations_null_configs(t: &mut AbstractQueryTest) {
    t.write_file(
        "test/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_library\")
java_library(
    name = \"my_java\",
    srcs = [\"foo.java\"],
)
"],
    );

    let result = t.eval_result("//test:my_java+//test:foo.java");

    assert_eq!(result.labels.len(), 2, "{:?}", result.labels);

    if result.labels[0] == "//test:foo.java" {
        assert!(t.get_configuration(&result, 0).is_none());
        assert!(t.get_configuration(&result, 1).is_some());
    } else {
        assert!(t.get_configuration(&result, 0).is_some());
        assert!(t.get_configuration(&result, 1).is_none());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:613 ConfiguredTargetQuerySemanticsTest.testSomePath_depInCustomConfiguration
pub fn test_some_path_dep_in_custom_configuration(t: &mut AbstractQueryTest) {
    t.create_config_transitioning_rule_class();
    t.write_file(
        "test/BUILD",
        &["load(\"//test:rules.bzl\", \"rule_with_deps_transition\", \"simple_rule\", \"string_flag\")

string_flag(
    name = \"my_flag\",
    build_setting_default = \"\",
)

rule_with_deps_transition(
    name = \"buildme\",
    deps = [\":mydep\"],
)

simple_rule(name = \"mydep\")
"],
    );

    // If we don't set --universe_scope=//test:buildme, then cquery builds both //test:buildme and
    // //test:mydep as top-level targets. That means //test:mydep will have two configured
    // targets: one under the transitioned configuration and one under the top-level
    // configuration. In these cases cquery prefers the top-level configured one, which won't
    // produce a match since that's not the one down this dependency path.
    t.helper.set_universe_scope("//test:buildme");
    let result = t.eval_result("somepath(//test:buildme, //test:mydep)");
    assert!(
        result.labels.contains(&"//test:mydep".to_owned()),
        "{:?}",
        result.labels
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:712 ConfiguredTargetQuerySemanticsTest.testLabelExpressionsMatchesAllConfiguredTargetsWithLabel
pub fn test_label_expressions_matches_all_configured_targets_with_label(t: &mut AbstractQueryTest) {
    t.create_config_transitioning_rule_class();
    t.write_file(
        "test/BUILD",
        &["load(\"//test:rules.bzl\", \"rule_with_deps_transition\", \"simple_rule\", \"string_flag\")

string_flag(
    name = \"my_flag\",
    build_setting_default = \"\",
)

rule_with_deps_transition(
    name = \"transitioner\",
    deps = [\":simple\"],
)

simple_rule(name = \"simple\")
"],
    );

    t.helper
        .set_universe_scope("//test:transitioner,//test:simple");
    let result = t.eval_result("//test:simple");
    assert_eq!(result.labels.len(), 2, "{:?}", result.labels);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:738 ConfiguredTargetQuerySemanticsTest.testConfigFunctionRefinesMultipleMatches
pub fn test_config_function_refines_multiple_matches(t: &mut AbstractQueryTest) {
    // Peer to testLabelExpressionsMatchesAllConfiguredTargetsWithLabel. The point of that test is
    // to show "cquery //foo:bar" might return multiple configured targets. The point of this
    // test is to show that config() can refine the same query to a specific one.
    t.create_config_transitioning_rule_class();
    t.write_file(
        "test/BUILD",
        &["load(\"//test:rules.bzl\", \"rule_with_deps_transition\", \"simple_rule\", \"string_flag\")

string_flag(
    name = \"my_flag\",
    build_setting_default = \"\",
)

rule_with_deps_transition(
    name = \"transitioner\",
    deps = [\":simple\"],
)

simple_rule(name = \"simple\")
"],
    );

    t.helper
        .set_universe_scope("//test:transitioner,//test:simple");
    let result = t.eval_result("config(//test:simple, target)");
    assert_eq!(result.labels.len(), 1, "{:?}", result.labels);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:767 ConfiguredTargetQuerySemanticsTest.testAspectDepsAppearInCqueryDeps
pub fn test_aspect_deps_appear_in_cquery_deps(t: &mut AbstractQueryTest) {
    t.write_file(
        "donut/test.bzl",
        &[
            r#"TestAspectInfo = provider("TestAspectInfo", fields = ["info"])

def _test_aspect_impl(target, ctx):
    return [
        TestAspectInfo(
            info = depset([target.label]),
        ),
    ]

_test_aspect = aspect(
    implementation = _test_aspect_impl,
    attr_aspects = ["deps"],
    attrs = {
        "_test_attr": attr.label(
            allow_files = True,
            default = Label("//donut:test_filegroup"),
        ),
    },
    provides = [TestAspectInfo],
)

def _test_impl(ctx):
    pass

test_rule = rule(
    _test_impl,
    attrs = {
        "deps": attr.label_list(
            aspects = [_test_aspect],
        ),
    },
)
"#,
        ],
    );
    t.write_file(
        "donut/BUILD",
        &[r#"load(":test.bzl", "test_rule")

filegroup(
    name = "test_filegroup",
    srcs = ["test.bzl"],
)

test_rule(
    name = "test_rule_dep",
)

test_rule(
    name = "test_rule",
    deps = [":test_rule_dep"],
)
"#],
    );
    t.helper
        .set_query_settings(&[Setting::IncludeAspects, Setting::ExplicitAspects]);
    let result = t.eval_descriptions("filter(//donut, deps(//donut:test_rule))");
    assert_eq!(
        sorted(result),
        sorted(vec![
            String::from("//donut:test_rule"),
            String::from("//donut:test_rule_dep"),
            String::from("//donut:test.bzl%_test_aspect of //donut:test_rule_dep"),
            String::from("//donut:test.bzl"),
            String::from("//donut:test_filegroup")
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:839 ConfiguredTargetQuerySemanticsTest.testToolchainPropagatingAspectDepsAppearInCqueryDeps
pub fn test_toolchain_propagating_aspect_deps_appear_in_cquery_deps(t: &mut AbstractQueryTest) {
    t.write_file("donut_toolchains/test_toolchain.bzl", &["def _impl(ctx):\n    return [platform_common.ToolchainInfo()]\n\ntest_toolchain = rule(\n    implementation = _impl,\n)\n"]);
    t.write_file(
        "donut_toolchains/BUILD",
        &[
            r#"load("//donut_toolchains:test_toolchain.bzl", "test_toolchain")

toolchain_type(name = "toolchain_type_1")

test_toolchain(
    name = "foo",
)

toolchain(
    name = "foo_toolchain",
    toolchain = ":foo",
    toolchain_type = ":toolchain_type_1",
)
"#,
        ],
    );
    t.write_file(
        "donut/test.bzl",
        &[
            r#"TestAspectInfo = provider("TestAspectInfo", fields = ["info"])

def _test_aspect_impl(target, ctx):
    return [
        TestAspectInfo(
            info = depset([target.label]),
        ),
    ]

_test_aspect = aspect(
    implementation = _test_aspect_impl,
    toolchains_aspects = ["//donut_toolchains:toolchain_type_1"],
    attrs = {
        "_test_attr": attr.label(
            allow_files = True,
            default = Label("//donut:test_filegroup"),
        ),
    },
    provides = [TestAspectInfo],
)

def _test_impl(ctx):
    pass

test_rule = rule(
    _test_impl,
    attrs = {
        "deps": attr.label_list(
            aspects = [_test_aspect],
        ),
    },
)

rule_with_toolchain = rule(
    _test_impl,
    toolchains = ["//donut_toolchains:toolchain_type_1"],
)
"#,
        ],
    );
    t.write_file(
        "donut/BUILD",
        &[r#"load(":test.bzl", "test_rule", "rule_with_toolchain")

filegroup(
    name = "test_filegroup",
    srcs = ["test.bzl"],
)

rule_with_toolchain(
    name = "test_rule_dep",
)

test_rule(
    name = "test_rule",
    deps = [":test_rule_dep"],
)
"#],
    );
    t.helper
        .set_query_settings(&[Setting::IncludeAspects, Setting::ExplicitAspects]);
    t.helper
        .use_configuration(&["--extra_toolchains=//donut_toolchains:foo_toolchain"]);
    let result = t.eval_descriptions("filter(//donut, deps(//donut:test_rule))");
    assert_eq!(
        sorted(result),
        sorted(vec![
            String::from("//donut:test_rule"),
            String::from("//donut:test_rule_dep"),
            String::from("//donut:test.bzl%_test_aspect of //donut:test_rule_dep"),
            String::from("//donut:test.bzl"),
            String::from("//donut:test_filegroup"),
            String::from("//donut_toolchains:foo"),
            String::from("//donut_toolchains:toolchain_type_1"),
            String::from("//donut:test.bzl%_test_aspect of //donut_toolchains:foo")
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:949 ConfiguredTargetQuerySemanticsTest.testAspectOnAspectDepsAppearInCqueryDeps
pub fn test_aspect_on_aspect_deps_appear_in_cquery_deps(t: &mut AbstractQueryTest) {
    t.write_file(
        "donut/test.bzl",
        &[
            r#"TestAspectInfo = provider("TestAspectInfo", fields = ["info"])
TestAspectOnAspectInfo = provider("TestAspectOnAspectInfo", fields = ["info"])

def _test_aspect_impl(target, ctx):
    return [
        TestAspectInfo(
            info = depset([target.label]),
        ),
    ]

_test_aspect = aspect(
    implementation = _test_aspect_impl,
    attr_aspects = ["deps"],
    attrs = {
        "_test_attr": attr.label(
            allow_files = True,
            default = Label("//donut:test_aspect_filegroup"),
        ),
    },
    provides = [TestAspectInfo],
)

def _test_aspect_on_aspect_impl(target, ctx):
    return [
        TestAspectOnAspectInfo(
            info = depset(
                direct = [target.label],
                transitive = [target[TestAspectInfo].info],
            ),
        ),
    ]

_test_aspect_on_aspect = aspect(
    implementation = _test_aspect_on_aspect_impl,
    attr_aspects = ["deps"],
    attrs = {
        "_test_attr": attr.label(
            allow_files = True,
            default = Label("//donut:test_aspect_on_aspect_filegroup"),
        ),
    },
    required_aspect_providers = [TestAspectInfo],
    provides = [TestAspectOnAspectInfo],
)

def _test_impl(ctx):
    pass

test_rule = rule(
    _test_impl,
    attrs = {
        "deps": attr.label_list(
            aspects = [_test_aspect],
        ),
    },
)

def _test_aspect_on_aspect_rule_impl(ctx):
    pass

test_aspect_on_aspect_rule = rule(
    _test_aspect_on_aspect_rule_impl,
    attrs = {
        "deps": attr.label_list(
            aspects = [_test_aspect, _test_aspect_on_aspect],
        ),
    },
)
"#,
        ],
    );
    t.write_file("donut/test_aspect.file", &[]);
    t.write_file("donut/test_aspect_on_aspect.file", &[]);
    t.write_file(
        "donut/BUILD",
        &[
            r#"load(":test.bzl", "test_aspect_on_aspect_rule", "test_rule")

filegroup(
    name = "test_aspect_filegroup",
    srcs = ["test_aspect.file"],
)

filegroup(
    name = "test_aspect_on_aspect_filegroup",
    srcs = ["test_aspect_on_aspect.file"],
)

test_rule(
    name = "test_rule_dep",
)

test_rule(
    name = "test_rule",
    deps = [":test_rule_dep"],
)

test_aspect_on_aspect_rule(
    name = "test_aspect_on_aspect_rule",
    deps = ["test_rule"],
)
"#,
        ],
    );
    t.helper.set_universe_scope("//donut/...");
    t.helper
        .set_query_settings(&[Setting::IncludeAspects, Setting::ExplicitAspects]);
    let result = t.eval_descriptions("filter(//donut, deps(//donut:test_aspect_on_aspect_rule))");
    assert_eq!(
        sorted(result),
        sorted(vec![
            String::from(format!(
                "{}{}",
                "//donut:test.bzl%_test_aspect_on_aspect on top of",
                " [//donut:test.bzl%_test_aspect of //donut:test_rule_dep]"
            )),
            String::from(format!(
                "{}{}",
                "//donut:test.bzl%_test_aspect_on_aspect on top of",
                " [//donut:test.bzl%_test_aspect of //donut:test_rule]"
            )),
            String::from("//donut:test_rule_dep"),
            String::from("//donut:test_rule"),
            String::from("//donut:test.bzl%_test_aspect of //donut:test_rule_dep"),
            String::from("//donut:test.bzl%_test_aspect of //donut:test_rule"),
            String::from("//donut:test_aspect_on_aspect_rule"),
            String::from("//donut:test_aspect.file"),
            String::from("//donut:test_aspect_on_aspect_filegroup"),
            String::from("//donut:test_aspect_on_aspect.file"),
            String::from("//donut:test_aspect_filegroup")
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:1078 ConfiguredTargetQuerySemanticsTest.testAspectDepsAppearInCqueryRdeps
pub fn test_aspect_deps_appear_in_cquery_rdeps(t: &mut AbstractQueryTest) {
    t.write_file(
        "donut/test.bzl",
        &[
            r#"TestAspectInfo = provider("TestAspectInfo", fields = ["info"])

def _test_aspect_impl(target, ctx):
    return [
        TestAspectInfo(
            info = depset([target.label]),
        ),
    ]

_test_aspect = aspect(
    implementation = _test_aspect_impl,
    attr_aspects = ["deps"],
    attrs = {
        "_test_attr": attr.label(
            allow_files = True,
            default = Label("//donut:test_filegroup"),
        ),
    },
    provides = [TestAspectInfo],
)

def _test_impl(ctx):
    pass

test_rule = rule(
    _test_impl,
    attrs = {
        "deps": attr.label_list(
            aspects = [_test_aspect],
        ),
    },
)
"#,
        ],
    );
    t.write_file(
        "donut/BUILD",
        &[r#"load(":test.bzl", "test_rule")

filegroup(
    name = "test_filegroup",
    srcs = ["test.bzl"],
)

test_rule(
    name = "test_rule_dep",
)

test_rule(
    name = "test_rule",
    deps = [":test_rule_dep"],
)
"#],
    );
    t.helper
        .set_query_settings(&[Setting::IncludeAspects, Setting::ExplicitAspects]);
    let result = t.eval_descriptions("rdeps(//donut/..., //donut:test_filegroup)");
    assert_eq!(
        sorted(result),
        sorted(vec![
            String::from("//donut:test_filegroup"),
            String::from("//donut:test_rule"),
            String::from("//donut:test.bzl%_test_aspect of //donut:test_rule_dep")
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:1194 ConfiguredTargetQuerySemanticsTest.testOnlySelectedDormantDepsReturned
pub fn test_only_selected_dormant_deps_returned(t: &mut AbstractQueryTest) {
    t.write_file(
        "a/a.bzl",
        &[r#"ComponentInfo = provider(fields=["dormant"])

def _bin_impl(ctx):
  return [DefaultInfo()]

def _materializer(ctx):
  return [d for d in ctx.attr.dep[ComponentInfo].dormant if "yes" in str(d.label)]

bin = rule(
  implementation = _bin_impl,
  attrs = {
    "_materialized": attr.label_list(materializer=_materializer),
    "dep": attr.label(for_dependency_resolution = True) })

def _component_impl(ctx):
  return [ComponentInfo(dormant=ctx.attr.impl)]

component = rule(
  implementation = _component_impl,
  dependency_resolution_rule = True,
  attrs = { "impl": attr.dormant_label_list() })
"#],
    );

    t.write_file(
        "a/BUILD",
        &[r#"load("a.bzl", "bin", "component")

filegroup(name="a_yes")
filegroup(name="b_no")

bin(name="bin", dep=":c")
component(name="c", impl=[":a_yes", "b_no"])
"#],
    );

    t.helper.use_configuration(&["--experimental_dormant_deps"]);
    let deps = t.eval_to_list_of_strings("deps('//a:bin')");
    for label in ["//a:bin", "//a:c", "//a:a_yes"] {
        assert!(deps.contains(&label.to_owned()), "{label} not in {deps:?}");
    }
    assert!(!deps.contains(&"//a:b_no".to_owned()), "{deps:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:1240 ConfiguredTargetQuerySemanticsTest.testMaterializerRuleQuery
pub fn test_materializer_rule_query(t: &mut AbstractQueryTest) {
    t.write_file(
        "defs.bzl",
        &[r#"# Component ######################################

ComponentInfo = provider(fields = ["output"])

def _component_impl(ctx):
   f = ctx.actions.declare_file(ctx.label.name + ".txt")
   ctx.actions.write(f, ctx.label.name)
   return ComponentInfo(output = f)

component = rule(
    implementation = _component_impl,
    provides = [ComponentInfo],
)

# Component selector #############################

def _component_selector_impl(ctx):
    selected = []
    for cd in ctx.attr.all_components_dormant:
        if "yes" in str(cd.label):
            selected.append(cd)
    return MaterializedDepsInfo(deps = selected)

component_selector = materializer_rule(
    implementation = _component_selector_impl,
    attrs = {
        "all_components_dormant": attr.dormant_label_list(),
    },
)

# Binary #########################################

def _binary_impl(ctx):
    return DefaultInfo()

binary = rule(
    implementation = _binary_impl,
    attrs = {
        "deps": attr.label_list(providers = [ComponentInfo]),
    },
)
"#],
    );
    t.write_file(
        "BUILD",
        &[
            r#"load(":defs.bzl", "component", "component_selector", "binary")

binary(
    name = "bin",
    deps = [
        ":aaa",
        ":component_selector",
        ":zzz",
    ],
)

component_selector(
    name = "component_selector",
    all_components_dormant = [":a_yes", ":b_yes", ":c_no", ":d_no"],
)

component(name = "aaa")
component(name = "a_yes")
component(name = "b_yes")
component(name = "c_no")
component(name = "d_no")
component(name = "zzz")
"#,
        ],
    );
    t.helper.use_configuration(&["--experimental_dormant_deps"]);
    let direct_deps = t.eval_to_list_of_strings("deps('//:bin', 1)");
    assert!(
        direct_deps.contains(&String::from("//:a_yes")),
        "{:?}",
        direct_deps
    );
    assert!(
        direct_deps.contains(&String::from("//:b_yes")),
        "{:?}",
        direct_deps
    );
    assert!(
        direct_deps.contains(&String::from("//:component_selector")),
        "{:?}",
        direct_deps
    );
    assert!(
        !direct_deps.contains(&String::from("//:c_no")),
        "{:?}",
        direct_deps
    );
    assert!(
        !direct_deps.contains(&String::from("//:d_no")),
        "{:?}",
        direct_deps
    );
    let all_deps = t.eval_to_list_of_strings("deps('//:bin')");
    assert!(
        all_deps.contains(&String::from("//:a_yes")),
        "{:?}",
        all_deps
    );
    assert!(
        all_deps.contains(&String::from("//:b_yes")),
        "{:?}",
        all_deps
    );
    assert!(
        all_deps.contains(&String::from("//:component_selector")),
        "{:?}",
        all_deps
    );
    assert!(
        !all_deps.contains(&String::from("//:c_no")),
        "{:?}",
        all_deps
    );
    assert!(
        !all_deps.contains(&String::from("//:d_no")),
        "{:?}",
        all_deps
    );
    let component_selector_deps = t.eval_to_list_of_strings("deps('//:component_selector', 1)");
    assert!(
        !component_selector_deps.contains(&String::from("//:a_yes")),
        "{:?}",
        component_selector_deps
    );
    assert!(
        !component_selector_deps.contains(&String::from("//:b_yes")),
        "{:?}",
        component_selector_deps
    );
    assert!(
        !component_selector_deps.contains(&String::from("//:c_no")),
        "{:?}",
        component_selector_deps
    );
    assert!(
        !component_selector_deps.contains(&String::from("//:d_no")),
        "{:?}",
        component_selector_deps
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:1335 ConfiguredTargetQuerySemanticsTest.testMaterializerRuleRealDepsQuery
pub fn test_materializer_rule_real_deps_query(t: &mut AbstractQueryTest) {
    t.write_file(
        "defs.bzl",
        &[r#"# Component ######################################

ComponentInfo = provider(fields = ["output", "info"])

def _component_impl(ctx):
    f = ctx.actions.declare_file(ctx.label.name + ".txt")
    ctx.actions.write(f, ctx.label.name)
    return ComponentInfo(output = f, info = ctx.attr.info)

component = rule(
    implementation = _component_impl,
    provides = [ComponentInfo],
    attrs = {
        "info": attr.string(),
    }
)

# Component selector #############################

def _component_selector_impl(ctx):
    selected = []
    for c in ctx.attr.all_components:
        if "yes" in c[ComponentInfo].info:
            selected.append(c)
    return MaterializedDepsInfo(deps = selected)

component_selector = materializer_rule(
    implementation = _component_selector_impl,
    allow_real_deps = True,
    attrs = {
        "all_components": attr.label_list(),
    },
)

# Binary #########################################

def _binary_impl(ctx):
    return DefaultInfo()

binary = rule(
    implementation = _binary_impl,
    attrs = {
        "deps": attr.label_list(providers = [ComponentInfo]),
    },
)
"#],
    );
    t.write_file(
        "BUILD",
        &[
            r#"load(":defs.bzl", "component", "component_selector", "binary")

binary(
    name = "bin",
    deps = [
        ":aaa",
        ":component_selector",
        ":zzz",
    ],
)

component_selector(
    name = "component_selector",
    all_components = [":a", ":b", ":c", ":d"],
)

component(name = "aaa")
component(name = "a", info = "yes")
component(name = "b", info = "yes")
component(name = "c", info = "no")
component(name = "d", info = "no")
component(name = "zzz")
"#,
        ],
    );
    t.helper.use_configuration(&["--experimental_dormant_deps"]);
    let direct_deps = t.eval_to_list_of_strings("deps('//:bin', 1)");
    assert!(
        direct_deps.contains(&String::from("//:a")),
        "{:?}",
        direct_deps
    );
    assert!(
        direct_deps.contains(&String::from("//:b")),
        "{:?}",
        direct_deps
    );
    assert!(
        direct_deps.contains(&String::from("//:component_selector")),
        "{:?}",
        direct_deps
    );
    assert!(
        !direct_deps.contains(&String::from("//:c")),
        "{:?}",
        direct_deps
    );
    assert!(
        !direct_deps.contains(&String::from("//:d")),
        "{:?}",
        direct_deps
    );
    let all_deps = t.eval_to_list_of_strings("deps('//:bin')");
    assert!(all_deps.contains(&String::from("//:a")), "{:?}", all_deps);
    assert!(all_deps.contains(&String::from("//:b")), "{:?}", all_deps);
    assert!(all_deps.contains(&String::from("//:c")), "{:?}", all_deps);
    assert!(all_deps.contains(&String::from("//:d")), "{:?}", all_deps);
    assert!(
        all_deps.contains(&String::from("//:component_selector")),
        "{:?}",
        all_deps
    );
    let component_selector_deps = t.eval_to_list_of_strings("deps('//:component_selector', 1)");
    assert!(
        component_selector_deps.contains(&String::from("//:a")),
        "{:?}",
        component_selector_deps
    );
    assert!(
        component_selector_deps.contains(&String::from("//:b")),
        "{:?}",
        component_selector_deps
    );
    assert!(
        component_selector_deps.contains(&String::from("//:c")),
        "{:?}",
        component_selector_deps
    );
    assert!(
        component_selector_deps.contains(&String::from("//:d")),
        "{:?}",
        component_selector_deps
    );
}

// ---------------------------------------------------------------------------------------------
// Tests on native mock rules (`helper.useRuleClassProvider(setRuleClassProviders(...))`).
// ---------------------------------------------------------------------------------------------

use blaze_packages::native_rules::exec_transition_factory;
use blaze_packages::types::{AttrValue, FileTypeSet, Type};
use blaze_protos::failure_details::configurable_query;
use blaze_sky_top::testing::test_rule_class_provider::{MockRule, attribute};

use super::post_analysis_query_tests::assert_configurable_query_code;

/// `attr(name, type).allowedFileTypes(FileTypeSet.ANY_FILE)`.
fn any_file(name: &str, type_: Type) -> blaze_packages::attribute::AttributeBuilder {
    attribute(name, type_, |a| {
        a.allowed_file_types(FileTypeSet::AnyFile);
    })
}

/// The labels and configuration checksums of a result (Java compares `CqueryNode`s, which are
/// equal when their label and configuration are).
fn nodes(t: &mut AbstractQueryTest, query: &str) -> Vec<(String, Option<String>)> {
    let result = t.eval_result(query);
    let mut nodes: Vec<(String, Option<String>)> = (0..result.labels.len())
        .map(|i| {
            (
                result.labels[i].clone(),
                t.get_configuration(&result, i)
                    .map(|c| c.checksum().to_owned()),
            )
        })
        .collect();
    nodes.sort();
    nodes
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:198 ConfiguredTargetQuerySemanticsTest.testGetPrerequisitesFromAliasReturnsActualPrerequisites
pub fn test_get_prerequisites_from_alias_returns_actual_prerequisites(t: &mut AbstractQueryTest) {
    let rule_with_dep =
        MockRule::new(|| MockRule::define("rule_with_dep", vec![any_file("dep", Type::Label)]));
    let builder = t.set_rule_class_providers(vec![rule_with_dep]);
    t.helper.use_rule_class_provider(builder.build());
    t.write_file(
        "test/BUILD",
        &[r#"alias(
    name = "alias",
    actual = ":actual",
)

rule_with_dep(
    name = "actual",
    dep = ":dep",
)

rule_with_dep(name = "dep")
"#],
    );

    let dep = t.eval_result("labels('dep', '//test:alias')");
    assert_eq!(dep.labels, vec!["//test:dep".to_owned()]);
}

/// `Iterables.getOnlyElement(result).getLabel()` of a cquery result: the label of the actual
/// configured target (an alias's `getOriginalLabel` is the harness's `labels`).
fn cquery_node_labels(result: &blaze_query_testing::ResultAndTargets) -> String {
    match &result.nodes {
        Some(blaze_query_testing::PostAnalysisNodes::Cquery(nodes)) => {
            assert_eq!(nodes.len(), 1, "getOnlyElement: {:?}", result.labels);
            nodes[0].get_label().to_string()
        }
        _ => panic!("not a cquery result"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:226 ConfiguredTargetQuerySemanticsTest.testAlias_filtering
pub fn test_alias_filtering(t: &mut AbstractQueryTest) {
    let rule_with_exec_dep = MockRule::new(|| {
        MockRule::define(
            "rule_with_exec_dep",
            vec![
                attribute("exec_dep", Type::Label, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile)
                        .cfg(exec_transition_factory());
                }),
                attribute("$impl_dep", Type::Label, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile)
                        .value(Some(AttrValue::Label(
                            blaze_cmdline::Label::parse_canonical_unchecked("//test:other"),
                        )));
                }),
            ],
        )
    });
    let simple_rule = MockRule::new(|| MockRule::define("simple_rule", vec![]));
    let builder = t.set_rule_class_providers(vec![rule_with_exec_dep, simple_rule]);
    t.helper.use_rule_class_provider(builder.build());
    t.write_file(
        "test/BUILD",
        &[r#"alias(
    name = "other_my_rule",
    actual = ":my_rule",
)

rule_with_exec_dep(
    name = "my_rule",
    exec_dep = ":exec_dep",
)

alias(
    name = "other_exec_dep",
    actual = ":exec_dep",
)

simple_rule(name = "exec_dep")

alias(
    name = "other_impl_dep",
    actual = "impl_dep",
)

simple_rule(name = "impl_dep")
"#],
    );

    let other = t.eval_result("//test:other_my_rule");
    let my_rule = t.eval_result("//test:my_rule");
    // Note: ConfiguredTarget#getLabel returns the label of the "actual" value not the label of
    // the alias, so we need to check the underlying label.
    assert_eq!(cquery_node_labels(&other), cquery_node_labels(&my_rule));

    // Regression test for b/73496081 in which alias-ed configured targets were skipping filtering.
    t.helper
        .set_query_settings(&[Setting::OnlyTargetDeps, Setting::NoImplicitDeps]);
    let correction = t.get_dependency_correction_with_gen();
    assert_eq!(
        t.eval_to_list_of_strings(&format!(
            "deps(//test:other_my_rule)-//test:other_my_rule{correction}"
        )),
        t.eval_to_list_of_strings("//test:my_rule")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:305 ConfiguredTargetQuerySemanticsTest.createConfigRulesAndBuild
fn create_config_rules_and_build(t: &mut AbstractQueryTest) {
    let rule_with_transitions = MockRule::new(|| {
        MockRule::define(
            "my_rule",
            vec![
                any_file("target", Type::Label),
                attribute("exec", Type::Label, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile)
                        .cfg(exec_transition_factory());
                }),
                any_file("deps", Type::LabelList),
            ],
        )
    });
    let simple_rule =
        MockRule::new(|| MockRule::define("simple_rule", vec![any_file("dep", Type::Label)]));
    let builder = t.set_rule_class_providers(vec![rule_with_transitions, simple_rule]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"my_rule(
    name = "my_rule",
    exec = ":exec_dep",
    target = ":target_dep",
    deps = [":dep"],
)

simple_rule(
    name = "target_dep",
    dep = ":dep",
)

simple_rule(
    name = "exec_dep",
    dep = ":dep",
)

simple_rule(name = "dep")
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:389 ConfiguredTargetQuerySemanticsTest.testConfig_target
pub fn test_config_target(t: &mut AbstractQueryTest) {
    create_config_rules_and_build(t);

    assert_eq!(
        nodes(t, "config(//test:target_dep, target)"),
        nodes(t, "//test:target_dep")
    );

    t.helper.set_whole_test_universe_scope("test:my_rule");

    assert_eq!(
        nodes(t, "config(//test:target_dep, target)"),
        nodes(t, "//test:target_dep")
    );
    let exec_result = t.eval_throws("config(//test:exec_dep, target)", true);
    assert_eq!(
        exec_result.message,
        "No target (in) //test:exec_dep could be found in the 'target' configuration"
    );
    assert_configurable_query_code(
        &exec_result.failure_detail,
        configurable_query::Code::TargetMissing,
    );

    let result = t.eval_result("config(//test:dep, target)");
    assert_eq!(result.labels.len(), 1, "{:?}", result.labels);
    let configuration = t.get_configuration(&result, 0);

    let configuration = configuration.expect("a configuration");
    assert!(!configuration.is_exec_configuration());
    assert!(!configuration.is_tool_configuration());
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:478 ConfiguredTargetQuerySemanticsTest.testConfig_configHashPrefix
pub fn test_config_config_hash_prefix(t: &mut AbstractQueryTest) {
    create_config_rules_and_build(t);
    t.write_file("mytest/BUILD", &["simple_rule(name = 'mytarget')"]);

    let result = nodes(t, "//mytest:mytarget");
    assert_eq!(result.len(), 1);
    let config_hash = result[0].1.clone().expect("a configuration");
    let hash_prefix = &config_hash[..config_hash.len() / 2];

    let result_from_prefix = nodes(t, &format!("config(//mytest:mytarget,{hash_prefix})"));
    assert_eq!(result_from_prefix, result);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:491 ConfiguredTargetQuerySemanticsTest.testConfig_configHashUnknownPrefix
pub fn test_config_config_hash_unknown_prefix(t: &mut AbstractQueryTest) {
    create_config_rules_and_build(t);
    t.write_file("mytest/BUILD", &["simple_rule(name = 'mytarget')"]);

    let result = nodes(t, "//mytest:mytarget");
    assert_eq!(result.len(), 1);
    let config_hash = result[0].1.clone().expect("a configuration");
    let right_prefix = &config_hash[..config_hash.len() / 2];
    // (char) (lastChar + 1): the checksum is hex, so the next character is ASCII.
    let last_char = right_prefix.as_bytes()[right_prefix.len() - 1];
    let wrong_prefix = format!(
        "{}{}",
        &right_prefix[..right_prefix.len() - 1],
        (last_char + 1) as char
    );

    let e = t.eval_query_exception(&format!("config(//mytest:mytarget,{wrong_prefix})"));
    assert_configurable_query_code(
        &e.failure_detail,
        configurable_query::Code::IncorrectConfigArgumentError,
    );
    assert!(
        e.message
            .contains("config()'s second argument must identify a unique configuration"),
        "{}",
        e.message
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:535 ConfiguredTargetQuerySemanticsTest.testExecTransitionNotFilteredByNoToolDeps
pub fn test_exec_transition_not_filtered_by_no_tool_deps(t: &mut AbstractQueryTest) {
    create_config_rules_and_build(t);
    t.helper
        .set_query_settings(&[Setting::OnlyTargetDeps, Setting::NoImplicitDeps]);
    let correction = t.get_dependency_correction();
    let mut actual = t.eval_to_list_of_strings(&format!("deps(//test:my_rule){correction}"));
    actual.sort();
    let mut expected = vec![
        "//test:my_rule".to_owned(),
        "//test:target_dep".to_owned(),
        "//test:dep".to_owned(),
    ];
    expected.sort();
    // containsExactly: the same elements, duplicates counted.
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:1148 ConfiguredTargetQuerySemanticsTest.testAttrRespectsConfiguration
pub fn test_attr_respects_configuration(t: &mut AbstractQueryTest) {
    let rule_with_list = MockRule::new(|| {
        MockRule::define(
            "rule_with_list",
            vec![blaze_packages::attribute::attr(
                "string_values",
                Type::StringList,
            )],
        )
    });
    let builder = t.set_rule_class_providers(vec![rule_with_list]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"load(":flag.bzl", "bool_flag")
bool_flag(
    name = "enable",
    build_setting_default = False,
)
"#],
    );
    t.write_file(
        "configurable/BUILD",
        &[r#"config_setting(
    name = "enabled",
    define_values = {"test_enable": "true"})
rule_with_list(
    name = 'target',
    string_values = select({
        ':enabled': ['foo', 'bar'],
        '//conditions:default': ['quux'],
    }),
)
"#],
    );

    // Using default configuration, 'quux' is the only value in the attribute.
    assert_eq!(
        t.eval_to_string("attr(string_values, 'foo', '//configurable:target')"),
        ""
    );
    assert_eq!(
        t.eval_to_string("attr(string_values, 'bar', '//configurable:target')"),
        ""
    );
    assert_eq!(
        t.eval_to_string("attr(string_values, 'quux', '//configurable:target')"),
        "//configurable:target"
    );

    // When the flag is enabled, 'foo' and 'bar' are present, but not 'quux'
    t.helper.use_configuration(&["--define=test_enable=true"]);
    assert_eq!(
        t.eval_to_string("attr(string_values, 'foo', '//configurable:target')"),
        "//configurable:target"
    );
    assert_eq!(
        t.eval_to_string("attr(string_values, 'bar', '//configurable:target')"),
        "//configurable:target"
    );
    assert_eq!(
        t.eval_to_string("attr(string_values, 'quux', '//configurable:target')"),
        ""
    );
}

// ---------------------------------------------------------------------------------------------
// Tests on the native test transitions of PostAnalysisQueryTest.
// ---------------------------------------------------------------------------------------------

use std::sync::Arc;

use super::post_analysis_query_tests::{
    dummy_test_options_of, foo_patch_attr_transition_factory, foo_patch_rule_transition_factory,
    foo_split_transition_factory,
};

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:77 ConfiguredTargetQuerySemanticsTest.setUpLabelsFunctionTests
fn set_up_labels_function_tests(t: &mut AbstractQueryTest) {
    let rule_with_transitions =
        MockRule::new(|| {
            MockRule::define(
                "rule_with_transitions",
                vec![
                    attribute("patch_dep", Type::Label, |a| {
                        a.allowed_file_types(FileTypeSet::AnyFile)
                            .cfg(foo_patch_attr_transition_factory("SET BY PATCH"));
                    }),
                    attribute("string_dep", Type::String, |_| {}),
                    attribute("split_dep", Type::Label, |a| {
                        a.allowed_file_types(FileTypeSet::AnyFile).cfg(
                            foo_split_transition_factory("SET BY SPLIT 1", "SET BY SPLIT 2"),
                        );
                    }),
                    attribute("patch_dep_list", Type::LabelList, |a| {
                        a.allowed_file_types(FileTypeSet::AnyFile)
                            .cfg(foo_patch_attr_transition_factory("SET BY PATCH 2"));
                    }),
                ],
            )
        });
    let no_attribute_rule = MockRule::new(|| MockRule::define("no_attribute_rule", vec![]));

    let builder = t.set_rule_class_providers(vec![rule_with_transitions, no_attribute_rule]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"rule_with_transitions(
    name = "my_rule",
    patch_dep = ":dep-1",
    patch_dep_list = [
        ":dep-3",
        ":dep-4",
    ],
    split_dep = ":dep-2",
    string_dep = "some string",
)

no_attribute_rule(name = "dep-1")

no_attribute_rule(name = "dep-2")

no_attribute_rule(name = "dep-3")

no_attribute_rule(name = "dep-4")
"#],
    );

    t.helper.set_universe_scope("//test:*");
}

/// The configuration checksums of a result's nodes, in the result's order
/// (`CqueryNode.getConfigurationChecksum()`).
fn configuration_checksums(t: &mut AbstractQueryTest, query: &str) -> Vec<Option<String>> {
    let result = t.eval_result(query);
    (0..result.labels.len())
        .map(|i| {
            t.get_configuration(&result, i)
                .map(|c| c.checksum().to_owned())
        })
        .collect()
}

/// `Iterables.getOnlyElement(eval(query)).getConfigurationChecksum()`.
fn only_configuration_checksum(t: &mut AbstractQueryTest, query: &str) -> Option<String> {
    let checksums = configuration_checksums(t, query);
    assert_eq!(checksums.len(), 1, "getOnlyElement: {checksums:?}");
    checksums.into_iter().next().unwrap()
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:124 ConfiguredTargetQuerySemanticsTest.testLabelFunction_getsCorrectConfigurations
pub fn test_label_function_gets_correct_configurations(t: &mut AbstractQueryTest) {
    set_up_labels_function_tests(t);

    // (Test that you can use the labels function without an error (b/112593112)).
    // Note - 'labels' as a command for cquery is a slight misnomer since it always prints
    // labels AND configurations. But still a helpful function so oh well.
    let result = t.eval_result("labels('patch_dep', //test:my_rule)");
    assert_eq!(
        result.labels.len(),
        1,
        "getOnlyElement: {:?}",
        result.labels
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:134 ConfiguredTargetQuerySemanticsTest.testLabelFunction_getCorrectlyConfiguredDeps
pub fn test_label_function_get_correctly_configured_deps(t: &mut AbstractQueryTest) {
    set_up_labels_function_tests(t);

    // Test that this retrieves the correctly configured version(s) of the dep(s).
    let patch_dep = only_configuration_checksum(t, "labels('patch_dep', //test:my_rule)");
    let target_configuration = only_configuration_checksum(t, "//test:my_rule");
    // doesNotMatch(regex): a checksum is hex digits, so a full match is equality.
    assert_ne!(patch_dep, target_configuration);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:145 ConfiguredTargetQuerySemanticsTest.testLabelsFunction_splitTransitionAttribute
pub fn test_labels_function_split_transition_attribute(t: &mut AbstractQueryTest) {
    set_up_labels_function_tests(t);

    let target_configuration = only_configuration_checksum(t, "//test:my_rule");

    let split_deps = configuration_checksums(t, "labels('split_dep', //test:my_rule)");
    assert_eq!(split_deps.len(), 2, "{split_deps:?}");
    for kct in split_deps {
        assert_ne!(kct, target_configuration);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:159 ConfiguredTargetQuerySemanticsTest.testLabelsFunction_labelListAttribute
pub fn test_labels_function_label_list_attribute(t: &mut AbstractQueryTest) {
    set_up_labels_function_tests(t);

    let target_configuration = only_configuration_checksum(t, "//test:my_rule");

    // Test that this works for label_lists as well.
    let deps = configuration_checksums(t, "labels('patch_dep_list', //test:my_rule)");
    assert_eq!(deps.len(), 2, "{deps:?}");
    for kct in deps {
        assert_ne!(kct, target_configuration);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:174 ConfiguredTargetQuerySemanticsTest.testLabelsFunction_errorsOnBadAttribute
pub fn test_labels_function_errors_on_bad_attribute(t: &mut AbstractQueryTest) {
    set_up_labels_function_tests(t);

    // Test that the proper error is thrown when requesting an attribute that doesn't exist.
    let eval_throws_result = t.eval_throws("labels('fake_attr', //test:my_rule)", true);
    assert_configurable_query_code(
        &eval_throws_result.failure_detail,
        configurable_query::Code::AttributeMissing,
    );
    assert_eq!(
        eval_throws_result.message,
        "in 'fake_attr' of rule //test:my_rule: configured target of type \
         rule_with_transitions does not have attribute 'fake_attr'"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:188 ConfiguredTargetQuerySemanticsTest.testLabelsFunction_nonLabelAttribute
pub fn test_labels_function_non_label_attribute(t: &mut AbstractQueryTest) {
    set_up_labels_function_tests(t);
    assert!(t.eval("labels('string_dep', //test:my_rule)").is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:284 ConfiguredTargetQuerySemanticsTest.testTopLevelTransition
pub fn test_top_level_transition(t: &mut AbstractQueryTest) {
    let rule_class_transition = MockRule::new(|| {
        MockRule::define_custom(
            "rule_class_transition",
            Arc::new(|builder, _env| {
                builder.cfg(foo_patch_rule_transition_factory("SET BY PATCH"));
            }),
        )
    });

    let builder = t.set_rule_class_providers(vec![rule_class_transition]);
    t.helper.use_rule_class_provider(builder.build());
    t.helper.set_universe_scope("//test:rule_class");

    t.write_file("test/BUILD", &["rule_class_transition(name='rule_class')"]);

    let rule_class = t.eval_result("//test:rule_class");
    assert_eq!(
        rule_class.labels.len(),
        1,
        "getOnlyElement: {:?}",
        rule_class.labels
    );
    let configuration = t
        .get_configuration(&rule_class, 0)
        .expect("a configuration");
    let test_options = dummy_test_options_of(configuration.get_options());
    assert_eq!(test_options.foo, "SET BY PATCH");
}

/// Return an empty BuildOptions for testing fragment dropping.
///
/// `new RemoveTestOptionsTransitionFactory()`; neither the factory nor its anonymous
/// `PatchTransition` defines `equals`, so both compare by identity.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:645 ConfiguredTargetQuerySemanticsTest.RemoveTestOptionsTransitionFactory
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:649 ConfiguredTargetQuerySemanticsTest.RemoveTestOptionsTransitionFactory.create
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:671 ConfiguredTargetQuerySemanticsTest.RemoveTestOptionsTransitionFactory.transitionType
fn remove_test_options_transition_factory() -> blaze_packages::attribute::TransitionFactory {
    blaze_analysis::config::transitions::NativeTestTransitionFactory::attribute(
        "RemoveTestOptionsTransitionFactory",
        /* is_split= */ false,
        |_data| {
            blaze_analysis::config::transitions::ConfigurationTransition::Native(Arc::new(
                RemoveTestOptionsTransition,
            ))
        },
    )
}

/// The anonymous `PatchTransition` of `RemoveTestOptionsTransitionFactory.create`.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:650 ConfiguredTargetQuerySemanticsTest.RemoveTestOptionsTransitionFactory.create
#[derive(Debug)]
struct RemoveTestOptionsTransition;

impl blaze_analysis::config::transitions::NativeTransition for RemoveTestOptionsTransition {
    /// The interface's default: the simple name of an anonymous class, `""`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:89 ConfigurationTransition.getName
    fn get_name(&self) -> String {
        String::new()
    }

    // Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:652 ConfiguredTargetQuerySemanticsTest.RemoveTestOptionsTransitionFactory.create
    fn requires_option_fragments(
        &self,
    ) -> Vec<blaze_build_config::fragment_options_class::FragmentOptionsClass> {
        vec![&blaze_build_config::fragment_options_class::TEST_OPTIONS]
    }

    fn is_split(&self) -> bool {
        false
    }

    // Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:657 ConfiguredTargetQuerySemanticsTest.RemoveTestOptionsTransitionFactory.create
    fn patch(
        &self,
        options: &blaze_build_config::build_options::BuildOptionsView,
        _event_handler: &dyn blaze_events::EventHandler,
    ) -> blaze_build_config::build_options::BuildOptions {
        let mut builder = blaze_build_config::build_options::BuildOptions::builder();
        for (class, option) in options.underlying().get_native_options() {
            // !(option instanceof TestOptions)
            if !std::ptr::eq(
                class,
                &blaze_build_config::fragment_options_class::TEST_OPTIONS,
            ) {
                builder.add_fragment_options_dyn(class, option);
            }
        }
        // This does not copy over Starlark options!!
        builder.build()
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java:677 ConfiguredTargetQuerySemanticsTest.testQueryHandlesDroppingFragments
pub fn test_query_handles_dropping_fragments(t: &mut AbstractQueryTest) {
    let rule_drop_options = MockRule::new(|| {
        MockRule::define(
            "rule_drop_options",
            vec![attribute("dep", Type::Label, |a| {
                a.allowed_file_types(FileTypeSet::AnyFile)
                    .cfg(remove_test_options_transition_factory());
            })],
        )
    });
    let simple_rule =
        MockRule::new(|| MockRule::define("simple_rule", vec![any_file("deps", Type::LabelList)]));

    let builder = t.set_rule_class_providers(vec![rule_drop_options, simple_rule]);
    t.helper.use_rule_class_provider(builder.build());
    t.write_file(
        "test/BUILD",
        &[r#"rule_drop_options(
    name = "top",
    dep = ":foo",
)

simple_rule(
    name = "foo",
    deps = [":bar"],
)

simple_rule(name = "bar")
"#],
    );

    let result = t.eval("somepath(//test:top, filter(//test:bar, deps(//test:top)))");
    assert!(!result.is_empty());
}
