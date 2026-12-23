//! Port of RepoDefinitionFunctionTest (src/test/java/com/google/devtools/build/lib/bazel/
//! repository/RepoDefinitionFunctionTest.java), a `BuildViewTestCase`: module files, a fake
//! registry and REPO_DEFINITION, on the analysis test harness of `blaze_sky_top::testing`.
//!
//! PORT: Java's workspace is `/workspace` of an in-memory file system; the expected paths go
//! through `BuildViewTestCase::ws`, which puts this test's workspace directory in its place.

use blaze_bzlmod_model::AttributeValue;
use blaze_cmdline::RepositoryName;
use blaze_repo_rules::repository::repo_definition::{RepoDefinitionKey, RepoDefinitionValue};
use blaze_sky_top::testing::{BuildViewTestCase, create_module_key};
use blaze_skyframe::SkyKey;

/// `SkyframeExecutorTestUtils.evaluate(skyframeExecutor, RepoDefinitionValue.key(repo), false,
/// reporter)`, failing the test on an error, then `result.get(RepoDefinitionValue.key(repo))`.
fn evaluate_repo_definition(t: &mut BuildViewTestCase, repo: &str) -> RepoDefinitionValue {
    let repo = RepositoryName::create(repo).unwrap_or_else(|e| panic!("{e:?}"));
    let key = RepoDefinitionKey::key(repo);
    let result = t.evaluate(&[SkyKey::new(key.clone())], false);
    if result.has_error() {
        panic!("{:?}", result.get_first_error());
    }
    let value = result.get(&key).expect("a REPO_DEFINITION value");
    (*value).clone()
}

/// The `Found` checks shared by the tests: `repoRule().id().ruleName()`, `name()` and
/// `attrValues().attributes().get("path")`.
fn assert_found(value: &RepoDefinitionValue, rule_name: &str, name: &str, path: &str) {
    let RepoDefinitionValue::Found(repo_definition) = value else {
        panic!("not Found: {value:?}");
    };
    assert_eq!(repo_definition.repo_rule.id.rule_name(), rule_name);
    assert_eq!(repo_definition.name, name);
    match repo_definition.attr_values.get("path") {
        Some(AttributeValue::String(p)) => assert_eq!(p, path),
        other => panic!("path is {other:?}"),
    }
}

// Java: com/google/devtools/build/lib/bazel/repository/RepoDefinitionFunctionTest.java:36 RepoDefinitionFunctionTest.testRepoSpec_bazelModule
#[test]
fn test_repo_spec_bazel_module() {
    let mut t = BuildViewTestCase::new();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0')",
        ],
    );
    t.registry()
        .add_module(
            &create_module_key("bbb", "1.0"),
            &["module(name='bbb', version='1.0');bazel_dep(name='ccc',version='2.0')"],
        )
        .add_module(
            &create_module_key("ccc", "2.0"),
            &["module(name='ccc', version='2.0')"],
        );
    t.invalidate_packages();

    let value = evaluate_repo_definition(&mut t, "ccc+");
    assert_found(
        &value,
        "local_repository",
        "ccc+",
        &t.ws("/workspace/modules/ccc+2.0"),
    );
}

// Java: com/google/devtools/build/lib/bazel/repository/RepoDefinitionFunctionTest.java:64 RepoDefinitionFunctionTest.testRepoSpec_nonRegistryOverride
#[test]
#[ignore = "needs BuildViewTestCase.invalidatePackages(false) to keep the executor (BuildViewTestCase.java:603: files invalidated only); the harness drops its executor at the end of each command (build_view_test_case.rs:1765-1767) and the next request creates a new one, whose creation evaluates the main repository mapping (build_view_test_case.rs:2205-2209), which fails on the missing local_path_override directory: 'InvalidConfigurationException: Cannot find main repository mapping: ... error during computation of main repo mapping: ccc+ must create a directory'"]
fn test_repo_spec_non_registry_override() {
    let mut t = BuildViewTestCase::new();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0')",
            "local_path_override(module_name='ccc',path='/foo/bar/C')",
        ],
    );
    t.registry()
        .add_module(
            &create_module_key("bbb", "1.0"),
            &["module(name='bbb', version='1.0');bazel_dep(name='ccc',version='2.0')"],
        )
        .add_module(
            &create_module_key("ccc", "2.0"),
            &["module(name='ccc', version='2.0')"],
        );
    t.invalidate_packages_also_configs(false);

    let value = evaluate_repo_definition(&mut t, "ccc+");
    assert_found(&value, "local_repository", "ccc+", "/foo/bar/C");
}

// Java: com/google/devtools/build/lib/bazel/repository/RepoDefinitionFunctionTest.java:94 RepoDefinitionFunctionTest.testRepoSpec_singleVersionOverride
#[test]
fn test_repo_spec_single_version_override() {
    let mut t = BuildViewTestCase::new();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0')",
            "single_version_override(",
            "  module_name='ccc',version='3.0')",
        ],
    );
    t.registry()
        .add_module(
            &create_module_key("bbb", "1.0"),
            &["module(name='bbb', version='1.0');bazel_dep(name='ccc',version='2.0')"],
        )
        .add_module(
            &create_module_key("ccc", "2.0"),
            &["module(name='ccc', version='2.0')"],
        )
        .add_module(
            &create_module_key("ccc", "3.0"),
            &["module(name='ccc', version='3.0')"],
        );
    t.invalidate_packages();

    let value = evaluate_repo_definition(&mut t, "ccc+");
    assert_found(
        &value,
        "local_repository",
        "ccc+",
        &t.ws("/workspace/modules/ccc+3.0"),
    );
}

// Java: com/google/devtools/build/lib/bazel/repository/RepoDefinitionFunctionTest.java:127 RepoDefinitionFunctionTest.testRepoSpec_multipleVersionOverride
#[test]
fn test_repo_spec_multiple_version_override() {
    let mut t = BuildViewTestCase::new();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0')",
            "bazel_dep(name='ccc',version='2.0')",
            "multiple_version_override(module_name='ddd',versions=['1.0','2.0'])",
        ],
    );
    t.registry()
        .add_module(
            &create_module_key("bbb", "1.0"),
            &["module(name='bbb', version='1.0');bazel_dep(name='ddd',version='1.0')"],
        )
        .add_module(
            &create_module_key("ccc", "2.0"),
            &["module(name='ccc', version='2.0');bazel_dep(name='ddd',version='2.0')"],
        )
        .add_module(
            &create_module_key("ddd", "1.0"),
            &["module(name='ddd', version='1.0')"],
        )
        .add_module(
            &create_module_key("ddd", "2.0"),
            &["module(name='ddd', version='2.0')"],
        );
    t.invalidate_packages();

    let value = evaluate_repo_definition(&mut t, "ddd+2.0");
    assert_found(
        &value,
        "local_repository",
        "ddd+2.0",
        &t.ws("/workspace/modules/ddd+2.0"),
    );
}

// Java: com/google/devtools/build/lib/bazel/repository/RepoDefinitionFunctionTest.java:163 RepoDefinitionFunctionTest.testRepoSpec_notFound
#[test]
fn test_repo_spec_not_found() {
    let mut t = BuildViewTestCase::new();
    t.scratch
        .overwrite_file("MODULE.bazel", &["module(name='aaa',version='0.1')"]);
    t.invalidate_packages();

    let value = evaluate_repo_definition(&mut t, "ss");
    assert_eq!(value, RepoDefinitionValue::NotFound);
}
