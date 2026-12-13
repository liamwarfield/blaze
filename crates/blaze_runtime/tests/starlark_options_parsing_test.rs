//! Port of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java`
//! (the tests of `runtime/StarlarkOptionsParser.java`).
//!
//! The Java tests extend `StarlarkOptionsTestCase` (a `BuildViewTestCase`): they write BUILD and
//! .bzl files into a scratch workspace and load the build settings through a real
//! `SkyframeExecutor`. The tests that only need a `BuildSettingLoader` that fails run here against
//! a fake loader; the others need loaded `Target`s and are ignored. The same behaviours are
//! compared end to end with the oracle (Bazel 9.3.2) by `scripts/w4/flags-probe` (transcript:
//! `crates/blaze_sky_top/tests/data/flags_probe.oracle.txt`); each ignore reason names the case.

use blaze_cmdline::{TargetParsingException, TargetPatternsCode};
use blaze_options::OptionsParser;
use blaze_packages::target::Target;
use blaze_runtime::starlark_options_parser::{
    BuildSettingLoadError, BuildSettingLoader, StarlarkOptionsParser, StarlarkOptionsParsingError,
};

/// A loader for a workspace without build settings: every flag name fails to load, like the
/// Java tests' `scratch.file("test/BUILD")` workspace does for `//fake_flag`.
struct NoSuchTargetLoader;

impl BuildSettingLoader for NoSuchTargetLoader {
    fn load_build_setting(&self, name: &str) -> Result<Option<Target>, BuildSettingLoadError> {
        Err(BuildSettingLoadError::TargetParsing(
            TargetParsingException::new(
                format!("no such target '{}'", name),
                TargetPatternsCode::TargetPatternParseFailure,
            ),
        ))
    }
}

/// `StarlarkOptionsTestCase.parseStarlarkOptions(options, onlyStarlarkParser = true)`.
fn parse_starlark_options(options: &str) -> Result<bool, StarlarkOptionsParsingError> {
    let as_list: Vec<String> = options.split(' ').map(str::to_string).collect();
    let mut options_parser = OptionsParser::builder().build().unwrap();
    let loader = NoSuchTargetLoader;
    let mut starlark_options_parser = StarlarkOptionsParser::builder()
        .build_setting_loader(&loader)
        .native_options_parser(&mut options_parser)
        .build();
    starlark_options_parser.parse_given_args(&as_list)
}

fn options_parsing_exception(
    result: Result<bool, StarlarkOptionsParsingError>,
) -> blaze_options::OptionsParsingException {
    match result {
        Err(StarlarkOptionsParsingError::OptionsParsing(e)) => e,
        other => panic!("expected an OptionsParsingException, got {:?}", other),
    }
}

// test --fake_flag=value
#[test]
fn test_bad_flag_equals_form() {
    let e = options_parsing_exception(parse_starlark_options("--//fake_flag=blahblahblah"));

    assert!(
        e.get_message().contains("Error loading option //fake_flag"),
        "{}",
        e.get_message()
    );
    assert_eq!(e.get_invalid_argument(), Some("//fake_flag"));
}

// test --fake_flag
#[test]
fn test_bad_flag_bool_form() {
    let e = options_parsing_exception(parse_starlark_options("--//fake_flag"));

    assert!(
        e.get_message().contains("Error loading option //fake_flag"),
        "{}",
        e.get_message()
    );
    assert_eq!(e.get_invalid_argument(), Some("//fake_flag"));
}

#[test]
fn test_single_dash_not_allowed() {
    let e = options_parsing_exception(parse_starlark_options("-//test:my_int_setting=666"));
    assert_eq!(
        e.get_message(),
        "Invalid options syntax: -//test:my_int_setting=666"
    );
}

// The message of a failed load, as the oracle prints it (flags-probe case 35):
// "ERROR: //:nonexistent :: Error loading option //:nonexistent: <loader's message>".
#[test]
fn error_loading_option_carries_the_loaders_message() {
    let e = options_parsing_exception(parse_starlark_options("--//:nonexistent=1"));
    assert_eq!(
        e.get_message(),
        "Error loading option //:nonexistent: no such target '//:nonexistent'"
    );
    assert_eq!(e.get_invalid_argument(), Some("//:nonexistent"));
}

// Java: StarlarkOptionsParsingTest.testFlagEqualsValueForm runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testFlagNameWithExternalRepo runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testBadFlag_keepGoing runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testNonFlagParsing runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testBooleanFlag runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testNoPrefixedBooleanFlag runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testNoPrefixedBooleanFlag_withWorkspace runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testNoPrefixedNonBooleanFlag runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testFlagWithoutValue runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testRepeatFlagLastOneWins runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testMultipleFlags runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testNonBuildSetting runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testNonRuleConfiguredTarget runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testWrongValueType_int runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testWrongValueType_bool runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testDontStoreDefaultValue runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testOptionsAreParsedWithBuildTestsOnly runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testExpectedBuildEventOutput_asFlag runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testExpectedBuildEventOutput_asTarget runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testAllowMultipleStringFlag runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testRepeatedStringListFlag runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.flagReferencesExactlyOneTarget runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.flagIsAlias runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.flagIsAlias_cycle runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.flagIsAlias_usesSelect runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.flagIsAlias_resolvesToNonBuildSettingTarget runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
// Java: StarlarkOptionsParsingTest.testStringSetFlag runs in blaze_runtime/tests/starlark_options_parsing_build_view_test.rs
