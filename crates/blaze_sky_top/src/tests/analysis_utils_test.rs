//! Port of `src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java`
//! (a `ConfigurationTestCase`).
//!
//! Not ported: `checkProviderSucceedsOnClassAnnotatedWithAutoValue` (AnalysisUtilsTest.java:32)
//! and `checkProviderFailsOnClassGeneratedByAutoValue` (AnalysisUtilsTest.java:37). Both check
//! the AutoValue class guard of `AnalysisUtils.checkProvider`, ruled `jvm` in
//! docs/not-ported.md.

use blaze_analysis::rule::analysis_utils;
use blaze_packages::types::TriState;

use crate::testing::configuration_test_case::ConfigurationTestCase;

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java:53 AnalysisUtilsTest.stampingEnabled_yesIgnoresNostamp
#[test]
fn stamping_enabled_yes_ignores_nostamp() {
    let mut t = ConfigurationTestCase::new();
    assert!(analysis_utils::is_stamping_enabled_tri_state(
        TriState::Yes,
        &t.create(&["--nostamp"])
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java:58 AnalysisUtilsTest.stampingEnabled_yesPlusStamp
#[test]
fn stamping_enabled_yes_plus_stamp() {
    let mut t = ConfigurationTestCase::new();
    assert!(analysis_utils::is_stamping_enabled_tri_state(
        TriState::Yes,
        &t.create(&["--stamp"])
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java:63 AnalysisUtilsTest.stampingEnabled_noPlusNostamp
#[test]
fn stamping_enabled_no_plus_nostamp() {
    let mut t = ConfigurationTestCase::new();
    assert!(!analysis_utils::is_stamping_enabled_tri_state(
        TriState::No,
        &t.create(&["--nostamp"])
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java:68 AnalysisUtilsTest.stampingEnabled_noIgnoresStamp
#[test]
fn stamping_enabled_no_ignores_stamp() {
    let mut t = ConfigurationTestCase::new();
    assert!(!analysis_utils::is_stamping_enabled_tri_state(
        TriState::No,
        &t.create(&["--stamp"])
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java:73 AnalysisUtilsTest.stampingEnabled_autoUsesNostamp
#[test]
fn stamping_enabled_auto_uses_nostamp() {
    let mut t = ConfigurationTestCase::new();
    assert!(!analysis_utils::is_stamping_enabled_tri_state(
        TriState::Auto,
        &t.create(&["--nostamp"])
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java:78 AnalysisUtilsTest.stampingEnabled_autoUsesStamp
#[test]
fn stamping_enabled_auto_uses_stamp() {
    let mut t = ConfigurationTestCase::new();
    assert!(analysis_utils::is_stamping_enabled_tri_state(
        TriState::Auto,
        &t.create(&["--stamp"])
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java:83 AnalysisUtilsTest.stampingEnabled_stampDisabledInToolConfig_attributeYes
#[test]
fn stamping_enabled_stamp_disabled_in_tool_config_attribute_yes() {
    let mut t = ConfigurationTestCase::new();
    assert!(!analysis_utils::is_stamping_enabled_tri_state(
        TriState::Yes,
        &t.create_exec(&["--stamp"])
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisUtilsTest.java:88 AnalysisUtilsTest.stampingEnabled_stampDisabledInToolConfig_attributeAuto
#[test]
fn stamping_enabled_stamp_disabled_in_tool_config_attribute_auto() {
    let mut t = ConfigurationTestCase::new();
    assert!(!analysis_utils::is_stamping_enabled_tri_state(
        TriState::Auto,
        &t.create_exec(&["--stamp"])
    ));
}
