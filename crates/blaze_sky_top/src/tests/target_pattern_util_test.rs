//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java`.
//!
//! Java injects a test SkyFunction (`EXPAND_TARGET_PATTERNS_FUNCTION`, through
//! `AnalysisMock.Delegate.getSkyFunctions`) that calls `TargetPatternUtil.parseAllSigned` and
//! `expandTargetPatterns`; here it is registered with `BuildViewTestCase::set_extra_sky_functions`.
//!
//! PORT: Java's `@TestParameters` method `expansion` runs once per case with a new test
//! instance; here one test runs every case, each on a new test case.

use std::fmt;

use blaze_cmdline::repository_name::MAIN;
use blaze_cmdline::{Label, TargetPatternParser};
use blaze_sky_analysis::toolchains::target_pattern_util;
use blaze_sky_loading::repos::RepositoryMappingKey;
use blaze_sky_loading::target_pattern_function::FilteringPolicy;
use blaze_skyframe::{
    EvaluationResult, FunctionHermeticity, Key, SkyFunctionException, SkyFunctionName, SkyKey,
    Transience,
};
use blaze_vfs::PathFragment;
use indexmap::IndexSet;

use crate::testing::BuildViewTestCase;

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:60 TargetPatternUtilTest.expansion
#[test]
fn expansion() {
    for (raw_patterns, expected_labels) in provide_values() {
        let mut t = new_test();
        create_build_files(&t);

        let result = expand_target_pattern_labels(&mut t, &raw_patterns, FilteringPolicy::NoFilter);

        let expected: IndexSet<Label> = expected_labels.iter().cloned().collect();
        assert_eq!(
            result.len(),
            expected_labels.len(),
            "{raw_patterns:?}: {result:?}"
        );
        assert_eq!(result, expected, "{raw_patterns:?}");
    }
}

/// One case of `ExpansionPatternProvider.create(rawPatterns, rawLabels...)`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:77 TargetPatternUtilTest.ExpansionPatternProvider.create
fn create(raw_patterns: &[&str], raw_labels: &[&str]) -> (Vec<String>, Vec<Label>) {
    (
        raw_patterns.iter().map(|p| p.to_string()).collect(),
        raw_labels
            .iter()
            .map(|l| Label::parse_canonical_unchecked(l))
            .collect(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:91 TargetPatternUtilTest.ExpansionPatternProvider.provideValues
fn provide_values() -> Vec<(Vec<String>, Vec<Label>)> {
    vec![
        // Single patterns.
        create(&["//foo/bar:baz"], &["//foo/bar:baz"]),
        create(
            &["//wildcard/single/..."],
            &[
                "//wildcard/single:a",
                "//wildcard/single:b",
                "//wildcard/single:c",
            ],
        ),
        create(
            &["//wildcard/single:all"],
            &[
                "//wildcard/single:a",
                "//wildcard/single:b",
                "//wildcard/single:c",
            ],
        ),
        create(
            &["//wildcard/single:*"],
            &[
                "//wildcard/single:BUILD",
                "//wildcard/single:a",
                "//wildcard/single:b",
                "//wildcard/single:c",
            ],
        ),
        create(
            &["//wildcard/deep/..."],
            &[
                "//wildcard/deep/a",
                "//wildcard/deep/b:b_1",
                "//wildcard/deep/b:b_2",
                "//wildcard/deep/c",
            ],
        ),
        // Combinations of patterns
        create(
            &["//foo/bar:baz", "//foo/bar:quux"],
            &["//foo/bar:baz", "//foo/bar:quux"],
        ),
        create(
            &["//wildcard/deep/a/...", "//wildcard/deep/c/..."],
            &["//wildcard/deep/a", "//wildcard/deep/c"],
        ),
        // Negative patterns.
        create(&["-//foo/bar:baz", "//foo/bar:quux"], &["//foo/bar:quux"]),
        create(
            &["//wildcard/deep/...", "-//wildcard/deep/b/..."],
            &["//wildcard/deep/a", "//wildcard/deep/c"],
        ),
    ]
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:137 TargetPatternUtilTest.ExpansionPatternProvider.createBuildFiles
fn create_build_files(t: &BuildViewTestCase) {
    t.scratch.file(
        "foo/bar/BUILD",
        &["filegroup(name = \"baz\")", "filegroup(name = \"quux\")"],
    );
    t.scratch.file(
        "wildcard/single/BUILD",
        &[
            "filegroup(name = \"a\")",
            "filegroup(name = \"b\")",
            "filegroup(name = \"c\")",
        ],
    );
    t.scratch
        .file("wildcard/deep/a/BUILD", &["filegroup(name = \"a\")"]);
    t.scratch.file(
        "wildcard/deep/b/BUILD",
        &["filegroup(name = \"b_1\")", "filegroup(name = \"b_2\")"],
    );
    t.scratch
        .file("wildcard/deep/c/BUILD", &["filegroup(name = \"c\")"]);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:171 TargetPatternUtilTest.expandTargetPattern
fn expand_target_pattern_labels(
    t: &mut BuildViewTestCase,
    raw_patterns: &[String],
    filtering_policy: FilteringPolicy,
) -> IndexSet<Label> {
    let key = ExpandTargetPatternKey {
        raw_patterns: raw_patterns.to_vec(),
        filtering_policy,
    };
    let result = expand_target_pattern(t, &key);
    // Java: assertThatEvaluationResult(result).hasNoError().
    if result.has_error() {
        panic!(
            "{raw_patterns:?}: unexpected error {:?}",
            result
                .get_first_error()
                .and_then(|e| e.get_exception())
                .map(|e| e.to_string())
        );
    }
    // Java: assertThatEvaluationResult(result).hasEntryThat(key).isNotNull().
    let value = result
        .get(&key)
        .unwrap_or_else(|| panic!("{raw_patterns:?}: no entry for the key"));
    value.result.clone()
}

/// Evaluates `key` with analysis enabled, as Java does
/// (`getSkyframeBuildView().enableAnalysis(true)`, then `false` in `finally`).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:182 TargetPatternUtilTest.expandTargetPattern
fn expand_target_pattern(
    t: &mut BuildViewTestCase,
    key: &ExpandTargetPatternKey,
) -> EvaluationResult {
    let services = t
        .skyframe_executor()
        .get_analysis_services()
        .cloned()
        .expect("analysis services");
    services.enable_analysis(true);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.evaluate(&[SkyKey::new(key.clone())], /* keep_going= */ false)
    }));
    services.enable_analysis(false);
    result.unwrap_or_else(|e| std::panic::resume_unwind(e))
}

/// The test case with `ExpandTargetPatternFunction` registered (Java
/// `getAnalysisMock()` returning `AnalysisMockWithExpandTargetPatternFunction`).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:195 TargetPatternUtilTest.getAnalysisMock
fn new_test() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.set_extra_sky_functions(|builder| {
        builder.typed_function::<ExpandTargetPatternKey, _>(|key, env| {
            expand_target_pattern_function(key, env)
        })
    });
    t
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:223 TargetPatternUtilTest.ExpandTargetPatternKey
#[derive(Clone, PartialEq, Eq, Hash)]
struct ExpandTargetPatternKey {
    raw_patterns: Vec<String>,
    filtering_policy: FilteringPolicy,
}

impl fmt::Debug for ExpandTargetPatternKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ExpandTargetPatternKey[rawPatterns={:?}]",
            self.raw_patterns
        )
    }
}

impl Key for ExpandTargetPatternKey {
    type Value = ExpandTargetPatternValue;
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:199 TargetPatternUtilTest.EXPAND_TARGET_PATTERNS_FUNCTION
    const FUNCTION: SkyFunctionName = SkyFunctionName("EXPAND_TARGET_PATTERNS_FUNCTION");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:237 TargetPatternUtilTest.ExpandTargetPatternValue
#[derive(Debug)]
struct ExpandTargetPatternValue {
    result: IndexSet<Label>,
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternUtilTest.java:243 TargetPatternUtilTest.ExpandTargetPatternFunction.compute
fn expand_target_pattern_function(
    key: &ExpandTargetPatternKey,
    env: &mut blaze_skyframe::Environment<'_>,
) -> Result<Option<ExpandTargetPatternValue>, blaze_skyframe::ComputeError> {
    let main_repo_mapping = env.get_value(RepositoryMappingKey::key(MAIN.clone()))?;
    if env.values_missing() {
        return Ok(None);
    }
    let main_repo_mapping = main_repo_mapping.unwrap();
    let target_pattern_parser = TargetPatternParser::new(
        PathFragment::empty_fragment(),
        MAIN.clone(),
        main_repo_mapping
            .repository_mapping()
            .expect("NullPointerException: main repository mapping")
            .clone(),
    );
    let signed_target_patterns =
        match target_pattern_util::parse_all_signed(&key.raw_patterns, &target_pattern_parser) {
            Ok(patterns) => patterns,
            Err(e) => {
                return Err(SkyFunctionException::new(e, Transience::Persistent).into());
            }
        };
    let labels = match target_pattern_util::expand_target_patterns(
        env,
        &signed_target_patterns,
        key.filtering_policy.clone(),
    )? {
        Ok(labels) => labels,
        Err(e) => return Err(SkyFunctionException::new(e, Transience::Persistent).into()),
    };
    if env.values_missing() {
        return Ok(None);
    }
    Ok(Some(ExpandTargetPatternValue {
        result: labels.expect("values present"),
    }))
}
