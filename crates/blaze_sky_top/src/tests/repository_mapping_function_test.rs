//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java`.

use blaze_bzlmod_model::version::Version;
use blaze_cmdline::RepositoryName;
use blaze_cmdline::repository_mapping::RepositoryMapping;
use blaze_cmdline::repository_name::MAIN;
use blaze_sky_loading::repos::{RepositoryMappingKey, RepositoryMappingValue};
use blaze_skyframe::{EvaluationResult, SkyKey};
use blaze_vfs::{ModifiedFileSet, PathFragment, Root};
use indexmap::IndexMap;

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::local_path_repo_spec;
use crate::testing::fake_registry::create_module_key;

fn repo(name: &str) -> RepositoryName {
    RepositoryName::create(name).unwrap()
}

/// The test case with the test's `getAnalysisMock()`: minimal built-in modules affecting the
/// dependency graph.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:58 RepositoryMappingFunctionTest.getAnalysisMock
fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    // isThisBazel() is true for Blaze.
    t.set_builtin_modules(|working_directory| {
        IndexMap::from([
            (
                "bazel_tools".to_owned(),
                blaze_bzlmod_model::module::NonRegistryOverride::new(local_path_repo_spec(
                    working_directory
                        .get_relative(&PathFragment::create("embedded_tools"))
                        .get_path_string(),
                )),
            ),
            (
                "platforms".to_owned(),
                blaze_bzlmod_model::module::NonRegistryOverride::new(local_path_repo_spec(
                    working_directory
                        .get_relative(&PathFragment::create("platforms_workspace"))
                        .get_path_string(),
                )),
            ),
        ])
    });
    t
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:46 RepositoryMappingFunctionTest.eval
fn eval(t: &mut BuildViewTestCase, key: &RepositoryMappingKey) -> EvaluationResult {
    let root = Root::from_path(t.root_directory.clone());
    t.invalidate_files_under_path_for_testing(
        ModifiedFileSet::builder()
            .modify(PathFragment::create("MODULE.bazel"))
            .build(),
        &root,
    );
    t.evaluate(&[SkyKey::new(key.clone())], /* keep_going= */ false)
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:86 RepositoryMappingFunctionTest.value
fn value(
    repository_mapping: &[(&str, RepositoryName)],
    owner_repo: RepositoryName,
    associated_module_name: &str,
    associated_module_version: &str,
) -> RepositoryMappingValue {
    let mut all_mappings: Vec<(String, RepositoryName)> = repository_mapping
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    // AnalysisMock.get().isThisBazel() is true for Blaze.
    all_mappings.push(("bazel_tools".to_owned(), repo("bazel_tools")));
    all_mappings.push(("platforms".to_owned(), repo("platforms")));
    RepositoryMappingValue::create(
        RepositoryMapping::create(all_mappings, owner_repo),
        associated_module_name,
        Version::parse(associated_module_version)
            .unwrap()
            .get_normalized(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:105 RepositoryMappingFunctionTest.valueForRootModule
fn value_for_root_module(
    repository_mapping: &[(&str, RepositoryName)],
    root_module_name: &str,
    root_module_version: &str,
) -> RepositoryMappingValue {
    value(
        repository_mapping,
        MAIN.clone(),
        root_module_name,
        root_module_version,
    )
}

/// `assertThatEvaluationResult(result).hasEntryThat(key).isEqualTo(expected)`.
fn assert_entry(
    result: &EvaluationResult,
    key: &RepositoryMappingKey,
    expected: RepositoryMappingValue,
) {
    let actual = result
        .get(key)
        .unwrap_or_else(|| panic!("no entry for {key:?}: {result:?}"));
    assert_eq!(*actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:117 RepositoryMappingFunctionTest.testRepoNameMapping_asRootModule
#[test]
fn test_repo_name_mapping_as_root_module() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0', repo_name = 'com_foo_bar_b')",
        ],
    );
    t.registry().add_module(
        &create_module_key("bbb", "1.0"),
        &["module(name='bbb', version='1.0')"],
    );

    let sky_key = RepositoryMappingKey::key(MAIN.clone());
    let result = eval(&mut t, &sky_key);

    assert!(!result.has_error(), "{result:?}");
    assert_entry(
        &result,
        &sky_key,
        value_for_root_module(
            &[
                ("", MAIN.clone()),
                ("aaa", MAIN.clone()),
                ("com_foo_bar_b", repo("bbb+")),
            ],
            "aaa",
            "0.1",
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:144 RepositoryMappingFunctionTest.testRepoNameMapping_asRootModule_withOwnRepoName
#[test]
fn test_repo_name_mapping_as_root_module_with_own_repo_name() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1',repo_name='haha')",
            "bazel_dep(name='bbb',version='1.0', repo_name = 'com_foo_bar_b')",
        ],
    );
    t.registry().add_module(
        &create_module_key("bbb", "1.0"),
        &["module(name='bbb', version='1.0')"],
    );

    let sky_key = RepositoryMappingKey::key(MAIN.clone());
    let result = eval(&mut t, &sky_key);

    assert!(!result.has_error(), "{result:?}");
    assert_entry(
        &result,
        &sky_key,
        value_for_root_module(
            &[
                ("", MAIN.clone()),
                ("haha", MAIN.clone()),
                ("com_foo_bar_b", repo("bbb+")),
            ],
            "aaa",
            "0.1",
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:171 RepositoryMappingFunctionTest.testRepoNameMapping_asDependency
#[test]
fn test_repo_name_mapping_as_dependency() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0')",
            "bazel_dep(name='ccc',version='1.0', repo_name = 'com_foo_bar_c')",
        ],
    );
    t.registry()
        .add_module(
            &create_module_key("bbb", "1.0"),
            &["module(name='bbb', version='1.0')"],
        )
        .add_module(
            &create_module_key("ccc", "1.0"),
            &[
                "module(name='ccc', version='1.0')",
                "bazel_dep(name='bbb', version='1.0', repo_name='com_foo_bar_b')",
            ],
        );

    let name = repo("ccc+");
    let sky_key = RepositoryMappingKey::key(name.clone());
    let result = eval(&mut t, &sky_key);

    assert!(!result.has_error(), "{result:?}");
    assert_entry(
        &result,
        &sky_key,
        value(
            &[("ccc", repo("ccc+")), ("com_foo_bar_b", repo("bbb+"))],
            name,
            "ccc",
            "1.0",
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:202 RepositoryMappingFunctionTest.testRepoNameMapping_dependencyOnRootModule
#[test]
fn test_repo_name_mapping_dependency_on_root_module() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0')",
        ],
    );
    t.registry().add_module(
        &create_module_key("bbb", "1.0"),
        &[
            "module(name='bbb', version='1.0')",
            "bazel_dep(name='aaa',version='3.0')",
        ],
    );

    let name = repo("bbb+");
    let sky_key = RepositoryMappingKey::key(name.clone());
    let result = eval(&mut t, &sky_key);

    assert!(!result.has_error(), "{result:?}");
    assert_entry(
        &result,
        &sky_key,
        value(
            &[("bbb", repo("bbb+")), ("aaa", repo(""))],
            name,
            "bbb",
            "1.0",
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:227 RepositoryMappingFunctionTest.testRepoNameMapping_multipleVersionOverride_fork
#[test]
fn test_repo_name_mapping_multiple_version_override_fork() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0',repo_name='bbb1')",
            "bazel_dep(name='bbb',version='2.0',repo_name='bbb2')",
            "multiple_version_override(module_name='bbb',versions=['1.0','2.0'])",
        ],
    );
    t.registry()
        .add_module(
            &create_module_key("bbb", "1.0"),
            &["module(name='bbb', version='1.0')"],
        )
        .add_module(
            &create_module_key("bbb", "2.0"),
            &["module(name='bbb', version='2.0')"],
        );

    let sky_key = RepositoryMappingKey::key(MAIN.clone());
    let result = eval(&mut t, &sky_key);

    if result.has_error() {
        panic!("{result:?}");
    }
    assert_entry(
        &result,
        &sky_key,
        value_for_root_module(
            &[
                ("", MAIN.clone()),
                ("aaa", MAIN.clone()),
                ("bbb1", repo("bbb+1.0")),
                ("bbb2", repo("bbb+2.0")),
            ],
            "aaa",
            "0.1",
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:262 RepositoryMappingFunctionTest.testRepoNameMapping_multipleVersionOverride_diamond
#[test]
fn test_repo_name_mapping_multiple_version_override_diamond() {
    let mut t = set_up();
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
            &["module(name='bbb', version='1.0');bazel_dep(name='ddd', version='1.0')"],
        )
        .add_module(
            &create_module_key("ccc", "2.0"),
            &["module(name='ccc', version='2.0');bazel_dep(name='ddd', version='2.0')"],
        )
        .add_module(
            &create_module_key("ddd", "1.0"),
            &["module(name='ddd', version='1.0')"],
        )
        .add_module(
            &create_module_key("ddd", "2.0"),
            &["module(name='ddd', version='2.0')"],
        );

    let name = repo("bbb+");
    let sky_key = RepositoryMappingKey::key(name.clone());
    let result = eval(&mut t, &sky_key);

    if result.has_error() {
        panic!("{result:?}");
    }
    assert_entry(
        &result,
        &sky_key,
        value(
            &[("bbb", repo("bbb+")), ("ddd", repo("ddd+1.0"))],
            name,
            "bbb",
            "1.0",
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:299 RepositoryMappingFunctionTest.testRepoNameMapping_multipleVersionOverride_lookup
#[test]
fn test_repo_name_mapping_multiple_version_override_lookup() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0',repo_name='bbb1')",
            "bazel_dep(name='bbb',version='2.0',repo_name='bbb2')",
            "multiple_version_override(module_name='bbb',versions=['1.0','2.0'])",
        ],
    );
    t.registry()
        .add_module(
            &create_module_key("bbb", "1.0"),
            &["module(name='bbb', version='1.0');\
               bazel_dep(name='ccc', version='1.0', repo_name='com_foo_bar_c')"],
        )
        .add_module(
            &create_module_key("bbb", "2.0"),
            &["module(name='bbb', version='2.0')"],
        )
        .add_module(
            &create_module_key("ccc", "1.0"),
            &["module(name='ccc', version='1.0')"],
        );

    let name = repo("bbb+1.0");
    let sky_key = RepositoryMappingKey::key(name.clone());
    let result = eval(&mut t, &sky_key);

    if result.has_error() {
        panic!("{result:?}");
    }
    assert_entry(
        &result,
        &sky_key,
        value(
            &[("bbb", repo("bbb+1.0")), ("com_foo_bar_c", repo("ccc+"))],
            name,
            "bbb",
            "1.0",
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepositoryMappingFunctionTest.java:334 RepositoryMappingFunctionTest.builtinsRepo
#[test]
fn builtins_repo() {
    let mut t = set_up();
    let builtins_key = RepositoryMappingKey::key(repo("_builtins"));
    // PORT: RepositoryMappingFunctionTest.java:336 `ruleClassProvider.getToolsRepository()`; the
    // harness has no ruleClassProvider accessor, and the test's provider is Bazel's (it sets no
    // other).
    let tools_key = RepositoryMappingKey::key(
        blaze_packages::native_rules::RuleClassProvider::create_bazel()
            .get_tools_repository()
            .clone(),
    );
    let builtins_result = eval(&mut t, &builtins_key);
    assert!(!builtins_result.has_error(), "{builtins_result:?}");
    let builtins_mapping = builtins_result
        .get(&builtins_key)
        .expect("builtins value")
        .repository_mapping()
        .expect("a mapping")
        .clone();
    let tools_result = eval(&mut t, &tools_key);
    assert!(!tools_result.has_error(), "{tools_result:?}");
    let tools_mapping = tools_result
        .get(&tools_key)
        .expect("tools value")
        .repository_mapping()
        .expect("a mapping")
        .clone();

    for (k, v) in tools_mapping.entries() {
        assert_eq!(
            builtins_mapping.entries().get(k),
            Some(v),
            "{k} of {tools_mapping:?} not in {builtins_mapping:?}"
        );
    }
    assert_eq!(builtins_mapping.get("_builtins"), repo("_builtins"));
    assert_eq!(builtins_mapping.get(""), MAIN.clone());
}
