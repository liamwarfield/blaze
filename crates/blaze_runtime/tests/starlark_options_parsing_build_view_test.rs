//! Port of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java`
//! on a port of its base class `src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java` (a `BuildViewTestCase`).
//!
//! The rest of the class (the cases that run on a fake build setting loader) is in
//! `blaze_runtime/tests/starlark_options_parsing_test.rs`. This file runs the cases that load
//! build settings through a real `SkyframeExecutor`: blaze_sky_top's `BuildViewTestCase` (its
//! `testing` feature) with blaze_runtime's `SkyframeExecutorTargetLoader`.

use std::collections::BTreeMap;

use blaze_bep::events::pkgcache_events::TargetParsingCompleteEvent;
use blaze_build_config::bazel_rule_class_provider::BazelRuleClassProvider;
use blaze_build_config::build_options::{JavaCollectionClass, StarlarkOptionValue};
use blaze_optdefs::command::build_language_options::BuildLanguageOptions;
use blaze_optdefs::command::client_options::ClientOptions;
use blaze_optdefs::command::common_command_options::CommonCommandOptions;
use blaze_optdefs::command::keep_going_option::KeepGoingOption;
use blaze_optdefs::command::loading_options::LoadingOptions;
use blaze_optdefs::command::package_options::PackageOptions;
use blaze_optdefs::command::ui_options::UiOptions;
use blaze_options::definition::OptionsClassRef;
use blaze_options::{OptionsClass, OptionsParser, OptionsParsingException};
use blaze_runtime::starlark_options_parser::{
    SkyframeExecutorTargetLoader, StarlarkOptionsParser, StarlarkOptionsParsingError,
};
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_vfs::PathFragment;

/// Java `StarlarkOptionsTestCase`: a `BuildViewTestCase` with a native options parser and a
/// Starlark options parser over it.
// Java: src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java:41 StarlarkOptionsTestCase
struct StarlarkOptionsTestCase {
    t: BuildViewTestCase,
    /// Java `optionsParser`.
    options_parser: OptionsParser,
}

impl StarlarkOptionsTestCase {
    /// `@Before setUp`. Java builds the `StarlarkOptionsParser` here once, over the test case's
    /// `skyframeExecutor`; the harness may replace its executor when the workspace changes
    /// (Java keeps one executor and invalidates it), so the parser and its
    /// `SkyframeExecutorTargetLoader` are built over the current executor at each parse.
    // Java: src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java:57 StarlarkOptionsTestCase.setUp
    fn new() -> StarlarkOptionsTestCase {
        let t = BuildViewTestCase::new();
        // Java: REQUIRED_OPTIONS_CLASSES, then ruleClassProvider.getFragmentRegistry()
        // .getOptionsClasses() (the default BuildViewTestCase provider: Bazel's).
        // Java: src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java:43 StarlarkOptionsTestCase.REQUIRED_OPTIONS_CLASSES
        let mut classes: Vec<OptionsClassRef> = vec![
            PackageOptions::class(),
            BuildLanguageOptions::class(),
            KeepGoingOption::class(),
            LoadingOptions::class(),
            ClientOptions::class(),
            UiOptions::class(),
            CommonCommandOptions::class(),
        ];
        for class in BazelRuleClassProvider::create().get_options_classes() {
            classes.push(class.options_class());
        }
        let options_parser = OptionsParser::builder()
            .options_classes(&classes)
            .skip_starlark_option_prefixes()
            .build()
            .unwrap_or_else(|e| panic!("ConstructionException: {}", e.get_message()));
        StarlarkOptionsTestCase { t, options_parser }
    }

    /// `parseStarlarkOptions(options)`.
    // Java: src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java:75 StarlarkOptionsTestCase.parseStarlarkOptions
    fn parse_starlark_options(&mut self, options: &str) -> Result<(), OptionsParsingException> {
        self.parse_starlark_options_only(options, /* only_starlark_parser= */ false)
    }

    /// `parseStarlarkOptions(options, onlyStarlarkParser)`. Returns the `OptionsParsingException`
    /// either parser throws; the result is `self.options_parser`.
    // Java: src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java:79 StarlarkOptionsTestCase.parseStarlarkOptions
    fn parse_starlark_options_only(
        &mut self,
        options: &str,
        only_starlark_parser: bool,
    ) -> Result<(), OptionsParsingException> {
        let as_list: Vec<String> = options.split(' ').map(str::to_string).collect();
        if !only_starlark_parser {
            let args: Vec<&str> = as_list.iter().map(String::as_str).collect();
            let result = self.options_parser.parse(&args);
            self.t.check_fail_fast();
            result?;
        }
        let reporter = self.t.event_handler();
        let loader = SkyframeExecutorTargetLoader::new(
            self.t.skyframe_executor(),
            PathFragment::empty_fragment(),
            reporter,
        );
        let result = {
            let mut starlark_options_parser = StarlarkOptionsParser::builder()
                .build_setting_loader(&loader)
                .native_options_parser(&mut self.options_parser)
                .build();
            starlark_options_parser.parse_given_args(&as_list)
        };
        // Java's fail-fast handler throws at the error event.
        self.t.check_fail_fast();
        match result {
            // assertThat(starlarkOptionsParser.parseGivenArgs(asList)).isTrue()
            Ok(parsed) => {
                assert!(parsed, "parseGivenArgs returned false");
                Ok(())
            }
            Err(StarlarkOptionsParsingError::OptionsParsing(e)) => Err(e),
            Err(StarlarkOptionsParsingError::Interrupted) => panic!("InterruptedException"),
        }
    }

    /// `writeBuildSetting(type, defaultValue, isFlag)`.
    // Java: src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java:105 StarlarkOptionsTestCase.writeBuildSetting
    fn write_build_setting(&self, type_: &str, default_value: &str, is_flag: bool) {
        let flag = if is_flag { "True" } else { "False" };
        self.t.scratch.file(
            "test/build_setting.bzl",
            &[
                "def _build_setting_impl(ctx):",
                "  return []",
                &format!("{type_}_setting = rule("),
                "  implementation = _build_setting_impl,",
                &format!("  build_setting = config.{type_}(flag={flag})"),
                ")",
            ],
        );
        self.t.scratch.file(
            "test/BUILD",
            &[
                &format!("load('//test:build_setting.bzl', '{type_}_setting')"),
                &format!(
                    "{type_}_setting(name = 'my_{type_}_setting', build_setting_default = {default_value})"
                ),
            ],
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java:128 StarlarkOptionsTestCase.writeBasicIntFlag
    fn write_basic_int_flag(&self) {
        self.write_build_setting("int", "42", true);
    }

    // Java: src/test/java/com/google/devtools/build/lib/starlark/util/StarlarkOptionsTestCase.java:132 StarlarkOptionsTestCase.writeBasicBoolFlag
    fn write_basic_bool_flag(&self) {
        self.write_build_setting("bool", "True", true);
    }

    /// `result.getStarlarkOptions()`, as the Starlark option values.
    fn starlark_options(&self) -> BTreeMap<String, StarlarkOptionValue> {
        self.options_parser
            .get_starlark_options()
            .iter()
            .map(|(k, v)| {
                let v = v
                    .downcast_ref::<StarlarkOptionValue>()
                    .unwrap_or_else(|| panic!("{k}: not a Starlark option value"))
                    .clone();
                (k.clone(), v)
            })
            .collect()
    }

    /// `result.getResidue()`.
    fn residue(&self) -> Vec<String> {
        self.options_parser.get_residue()
    }
}

/// `assertThrows(OptionsParsingException.class, ...)`.
fn expect_exception(result: Result<(), OptionsParsingException>) -> OptionsParsingException {
    match result {
        Err(e) => e,
        Ok(()) => panic!("expected an OptionsParsingException"),
    }
}

/// The string items of a collection-valued option, sorted (Truth `containsExactly` without
/// `inOrder`), with the collection's Java class.
fn sorted_strings(value: &StarlarkOptionValue) -> (JavaCollectionClass, Vec<String>) {
    match value {
        StarlarkOptionValue::List(list) => {
            let mut items: Vec<String> = list
                .items()
                .iter()
                .map(|v| match v {
                    StarlarkOptionValue::Str(s) => s.clone(),
                    other => panic!("ClassCastException: {other:?} is not a String"),
                })
                .collect();
            items.sort();
            (list.class(), items)
        }
        other => panic!("ClassCastException: {other:?} is not a collection"),
    }
}

// test --flag=value
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:70 StarlarkOptionsParsingTest.testFlagEqualsValueForm
#[test]
fn test_flag_equals_value_form() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();

    t.parse_starlark_options("--//test:my_int_setting=666")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    assert_eq!(options.len(), 1);
    assert_eq!(
        options.get("//test:my_int_setting"),
        Some(&StarlarkOptionValue::Int(666))
    );
    assert!(t.residue().is_empty());
}

// test --@main_workspace//flag=value parses out to //flag=value
// test --@other_workspace//flag=value parses out to @other_workspace//flag=value
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:84 StarlarkOptionsParsingTest.testFlagNameWithExternalRepo
#[test]
fn test_flag_name_with_external_repo() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();
    t.t.scratch
        .file("test/repo2/MODULE.bazel", &["module(name = 'repo2')"]);
    t.t.scratch.file(
        "test/repo2/defs.bzl",
        &[
            "def _impl(ctx):",
            "    pass",
            "",
            "my_flag = rule(",
            "    implementation = _impl,",
            "    build_setting = config.int(flag = True),",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/repo2/BUILD",
        &[
            "load(\":defs.bzl\", \"my_flag\")",
            "",
            "my_flag(",
            "    name = \"flag2\",",
            "    build_setting_default = 2,",
            ")",
        ],
    );

    t.t.rewrite_module_dot_bazel(&[
        "module(name = \"starlark_options_test\")",
        "",
        "bazel_dep(name = \"repo2\")",
        "",
        "local_path_override(",
        "    module_name = \"repo2\",",
        "    path = \"test/repo2\",",
        ")",
    ]);

    t.parse_starlark_options_only(
        "--@starlark_options_test//test:my_int_setting=666 --@repo2//:flag2=222",
        /* only_starlark_parser= */ true,
    )
    .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    assert_eq!(options.len(), 2);
    assert_eq!(
        options.get("//test:my_int_setting"),
        Some(&StarlarkOptionValue::Int(666))
    );
    assert_eq!(
        options.get("@@repo2+//:flag2"),
        Some(&StarlarkOptionValue::Int(222))
    );
    assert!(t.residue().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:162 StarlarkOptionsParsingTest.testBadFlag_keepGoing
#[test]
fn test_bad_flag_keep_going() {
    let mut t = StarlarkOptionsTestCase::new();
    t.options_parser
        .parse(&["--keep_going"])
        .unwrap_or_else(|e| panic!("{}", e.get_message()));
    t.t.scratch.file("test/BUILD", &[]);
    t.t.remove_fail_fast_handler();

    let e = expect_exception(t.parse_starlark_options("--//fake_flag"));

    assert!(
        e.get_message().contains("Error loading option //fake_flag"),
        "{}",
        e.get_message()
    );
    assert_eq!(e.get_invalid_argument(), Some("//fake_flag"));
}

// test --non_flag_setting=value
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:188 StarlarkOptionsParsingTest.testNonFlagParsing
#[test]
fn test_non_flag_parsing() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/build_setting.bzl",
        &[
            "def _build_setting_impl(ctx):",
            "    return []",
            "",
            "int_flag = rule(",
            "    implementation = _build_setting_impl,",
            "    build_setting = config.int(flag = False),",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:build_setting.bzl\", \"int_flag\")",
            "",
            "int_flag(",
            "    name = \"my_int_setting\",",
            "    build_setting_default = 42,",
            ")",
        ],
    );

    let e = expect_exception(t.parse_starlark_options("--//test:my_int_setting=666"));

    assert_eq!(
        e.get_message(),
        "Unrecognized option: //test:my_int_setting=666"
    );
}

// test --bool_flag
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:221 StarlarkOptionsParsingTest.testBooleanFlag
#[test]
fn test_boolean_flag() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_bool_flag();

    t.parse_starlark_options("--//test:my_bool_setting=false")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    assert_eq!(options.len(), 1);
    assert_eq!(
        options.get("//test:my_bool_setting"),
        Some(&StarlarkOptionValue::Bool(false))
    );
    assert!(t.residue().is_empty());
}

// test --nobool_flag
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:233 StarlarkOptionsParsingTest.testNoPrefixedBooleanFlag
#[test]
fn test_no_prefixed_boolean_flag() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_bool_flag();

    t.parse_starlark_options("--no//test:my_bool_setting")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    assert_eq!(options.len(), 1);
    assert_eq!(
        options.get("//test:my_bool_setting"),
        Some(&StarlarkOptionValue::Bool(false))
    );
    assert!(t.residue().is_empty());
}

// test --no@main_workspace//:bool_flag
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:245 StarlarkOptionsParsingTest.testNoPrefixedBooleanFlag_withWorkspace
#[test]
fn test_no_prefixed_boolean_flag_with_workspace() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_bool_flag();

    t.parse_starlark_options("--no@//test:my_bool_setting")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    assert_eq!(options.len(), 1);
    assert_eq!(
        options.get("//test:my_bool_setting"),
        Some(&StarlarkOptionValue::Bool(false))
    );
    assert!(t.residue().is_empty());
}

// test --noint_flag
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:257 StarlarkOptionsParsingTest.testNoPrefixedNonBooleanFlag
#[test]
fn test_no_prefixed_non_boolean_flag() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();

    let e = expect_exception(t.parse_starlark_options("--no//test:my_int_setting"));

    assert_eq!(
        e.get_message(),
        "Illegal use of 'no' prefix on non-boolean option: //test:my_int_setting"
    );
}

// test --int_flag
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:271 StarlarkOptionsParsingTest.testFlagWithoutValue
#[test]
fn test_flag_without_value() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();

    let e = expect_exception(t.parse_starlark_options("--//test:my_int_setting"));

    assert_eq!(
        e.get_message(),
        "Expected value after --//test:my_int_setting"
    );
}

// test --flag --flag
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:283 StarlarkOptionsParsingTest.testRepeatFlagLastOneWins
#[test]
fn test_repeat_flag_last_one_wins() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();

    t.parse_starlark_options("--//test:my_int_setting=4 --//test:my_int_setting=7")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    assert_eq!(options.len(), 1);
    assert_eq!(
        options.get("//test:my_int_setting"),
        Some(&StarlarkOptionValue::Int(7))
    );
    assert!(t.residue().is_empty());
}

// test --flagA=valueA --flagB=valueB
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:297 StarlarkOptionsParsingTest.testMultipleFlags
#[test]
fn test_multiple_flags() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/build_setting.bzl",
        &[
            "def _build_setting_impl(ctx):",
            "    return []",
            "",
            "int_flag = rule(",
            "    implementation = _build_setting_impl,",
            "    build_setting = config.int(flag = True),",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:build_setting.bzl\", \"int_flag\")",
            "",
            "int_flag(",
            "    name = \"my_int_setting\",",
            "    build_setting_default = 42,",
            ")",
            "",
            "int_flag(",
            "    name = \"my_other_int_setting\",",
            "    build_setting_default = 77,",
            ")",
        ],
    );

    t.parse_starlark_options("--//test:my_int_setting=0 --//test:my_other_int_setting=0")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    assert!(t.residue().is_empty());
    let options = t.starlark_options();
    assert_eq!(options.len(), 2);
    assert_eq!(
        options.get("//test:my_int_setting"),
        Some(&StarlarkOptionValue::Int(0))
    );
    assert_eq!(
        options.get("//test:my_other_int_setting"),
        Some(&StarlarkOptionValue::Int(0))
    );
}

// test --non_build_setting
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:338 StarlarkOptionsParsingTest.testNonBuildSetting
#[test]
fn test_non_build_setting() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/rules.bzl",
        &[
            "def _impl(ctx):",
            "    return []",
            "",
            "my_rule = rule(",
            "    implementation = _impl,",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:rules.bzl\", \"my_rule\")",
            "",
            "my_rule(name = \"my_rule\")",
        ],
    );
    let e = expect_exception(t.parse_starlark_options("--//test:my_rule"));
    assert_eq!(e.get_message(), "Unrecognized option: //test:my_rule");
}

// test --non_rule_configured_target
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:363 StarlarkOptionsParsingTest.testNonRuleConfiguredTarget
#[test]
fn test_non_rule_configured_target() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/BUILD",
        &[
            "genrule(",
            "    name = \"my_gen\",",
            "    srcs = [\"x.in\"],",
            "    outs = [\"x.cc\"],",
            "    cmd = \"$(locations :tool) $< >$@\",",
            "    tools = [\":tool\"],",
            ")",
            "",
            "filegroup(name = \"tool-dep\")",
        ],
    );
    let e = expect_exception(t.parse_starlark_options("--//test:x.in"));
    assert_eq!(e.get_message(), "Unrecognized option: //test:x.in");
}

// test --int_flag=non_int_value
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:384 StarlarkOptionsParsingTest.testWrongValueType_int
#[test]
fn test_wrong_value_type_int() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();

    let e = expect_exception(t.parse_starlark_options("--//test:my_int_setting=woohoo"));

    assert_eq!(
        e.get_message(),
        "While parsing option //test:my_int_setting=woohoo: 'woohoo' is not a int"
    );
}

// test --bool_flag=non_bool_value
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:399 StarlarkOptionsParsingTest.testWrongValueType_bool
#[test]
fn test_wrong_value_type_bool() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_bool_flag();

    let e = expect_exception(t.parse_starlark_options("--//test:my_bool_setting=woohoo"));

    assert_eq!(
        e.get_message(),
        "While parsing option //test:my_bool_setting=woohoo: 'woohoo' is not a boolean"
    );
}

// test --int-flag=same value as default
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:414 StarlarkOptionsParsingTest.testDontStoreDefaultValue
#[test]
fn test_dont_store_default_value() {
    let mut t = StarlarkOptionsTestCase::new();
    // build_setting_default = 42
    t.write_basic_int_flag();

    t.parse_starlark_options("--//test:my_int_setting=42")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    assert!(t.starlark_options().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:424 StarlarkOptionsParsingTest.testOptionsAreParsedWithBuildTestsOnly
#[test]
fn test_options_are_parsed_with_build_tests_only() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();
    t.options_parser
        .parse(&["--build_tests_only"])
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    t.parse_starlark_options("--//test:my_int_setting=15")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    assert_eq!(
        t.starlark_options().get("//test:my_int_setting"),
        Some(&StarlarkOptionValue::Int(15))
    );
}

/// When Starlark flags are only set as flags, they shouldn't produce
/// `TargetParsingCompleteEvent`s. That's intended to communicate (to the build event protocol)
/// which of the targets in `blaze build //foo:all //bar:all` were built.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:440 StarlarkOptionsParsingTest.testExpectedBuildEventOutput_asFlag
#[test]
#[ignore = "finding: Blaze's TargetPatternPhaseFunction does not post TargetParsingCompleteEvent (blaze_sky_top target_pattern_phase.rs:1109, PORT note: the command builds it for the build event stream); Java posts it from TargetPatternPhaseFunction.compute (skyframe/TargetPatternPhaseFunction.java:237), so the test's event bus gets none"]
fn test_expected_build_event_output_as_flag() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();
    t.t.scratch.file(
        "blah/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'mylib')",
        ],
    );
    t.t.use_configuration(&["--//test:my_int_setting=15"]);
    // update(..., keepGoing = false, LOADING_PHASE_THREADS, doAnalysis = true, eventBus)
    t.t.update(&["//blah:mylib"])
        .unwrap_or_else(|e| panic!("{e:?}"));
    let target_parsing_complete_events = t.t.event_bus.get::<TargetParsingCompleteEvent>();
    assert_eq!(target_parsing_complete_events.len(), 1);
    let mut patterns = target_parsing_complete_events[0]
        .get_original_target_pattern()
        .to_vec();
    patterns.sort();
    let mut expected: Vec<String> = vec!["//blah:mylib".to_string()];
    expected.sort();
    assert_eq!(patterns, expected);
}

/// But Starlark are also targets. When they're requested as normal build targets they should
/// produce `TargetParsingCompleteEvent` just like any other target.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:466 StarlarkOptionsParsingTest.testExpectedBuildEventOutput_asTarget
#[test]
#[ignore = "finding: Blaze's TargetPatternPhaseFunction does not post TargetParsingCompleteEvent (blaze_sky_top target_pattern_phase.rs:1109, PORT note: the command builds it for the build event stream); Java posts it from TargetPatternPhaseFunction.compute (skyframe/TargetPatternPhaseFunction.java:237), so the test's event bus gets none"]
fn test_expected_build_event_output_as_target() {
    let mut t = StarlarkOptionsTestCase::new();
    t.write_basic_int_flag();
    t.t.scratch.file(
        "blah/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'mylib')",
        ],
    );
    t.t.use_configuration(&["--//test:my_int_setting=15"]);
    // update(..., keepGoing = false, LOADING_PHASE_THREADS, doAnalysis = true, eventBus)
    t.t.update(&["//blah:mylib", "//test:my_int_setting"])
        .unwrap_or_else(|e| panic!("{e:?}"));
    let target_parsing_complete_events = t.t.event_bus.get::<TargetParsingCompleteEvent>();
    assert_eq!(target_parsing_complete_events.len(), 1);
    let mut patterns = target_parsing_complete_events[0]
        .get_original_target_pattern()
        .to_vec();
    patterns.sort();
    let mut expected: Vec<String> = vec![
        "//blah:mylib".to_string(),
        "//test:my_int_setting".to_string(),
    ];
    expected.sort();
    assert_eq!(patterns, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:489 StarlarkOptionsParsingTest.testAllowMultipleStringFlag
#[test]
fn test_allow_multiple_string_flag() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/build_setting.bzl",
        &[
            "def _build_setting_impl(ctx):",
            "    return []",
            "",
            "allow_multiple_flag = rule(",
            "    implementation = _build_setting_impl,",
            "    build_setting = config.string(flag = True, allow_multiple = True),",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:build_setting.bzl\", \"allow_multiple_flag\")",
            "",
            "allow_multiple_flag(",
            "    name = \"cats\",",
            "    build_setting_default = \"tabby\",",
            ")",
        ],
    );

    t.parse_starlark_options("--//test:cats=calico --//test:cats=bengal")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    assert_eq!(options.keys().collect::<Vec<_>>(), ["//test:cats"]);
    // (List<String>) ...: containsExactly("calico", "bengal")
    let (class, items) = sorted_strings(&options["//test:cats"]);
    // The cast to java.util.List accepts an ArrayList, a StarlarkList or a Tuple.
    assert!(
        matches!(
            class,
            JavaCollectionClass::List
                | JavaCollectionClass::StarlarkList
                | JavaCollectionClass::Tuple
        ),
        "ClassCastException: {class:?} is not a List"
    );
    assert_eq!(items, ["bengal", "calico"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:521 StarlarkOptionsParsingTest.testRepeatedStringListFlag
#[test]
fn test_repeated_string_list_flag() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/build_setting.bzl",
        &[
            "def _build_setting_impl(ctx):",
            "    return []",
            "",
            "repeated_flag = rule(",
            "    implementation = _build_setting_impl,",
            "    build_setting = config.string_list(flag = True, repeatable = True),",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:build_setting.bzl\", \"repeated_flag\")",
            "",
            "repeated_flag(",
            "    name = \"cats\",",
            "    build_setting_default = [\"tabby\"],",
            ")",
        ],
    );

    t.parse_starlark_options("--//test:cats=calico --//test:cats=bengal")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    assert_eq!(options.keys().collect::<Vec<_>>(), ["//test:cats"]);
    // (List<String>) ...: containsExactly("calico", "bengal")
    let (class, items) = sorted_strings(&options["//test:cats"]);
    // The cast to java.util.List accepts an ArrayList, a StarlarkList or a Tuple.
    assert!(
        matches!(
            class,
            JavaCollectionClass::List
                | JavaCollectionClass::StarlarkList
                | JavaCollectionClass::Tuple
        ),
        "ClassCastException: {class:?} is not a List"
    );
    assert_eq!(items, ["bengal", "calico"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:552 StarlarkOptionsParsingTest.flagReferencesExactlyOneTarget
#[test]
fn flag_references_exactly_one_target() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/build_setting.bzl",
        &[
            "string_flag = rule(",
            "    implementation = lambda ctx, attr: [],",
            "    build_setting = config.string(flag = True),",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:build_setting.bzl\", \"string_flag\")",
            "",
            "string_flag(",
            "    name = \"one\",",
            "    build_setting_default = \"\",",
            ")",
            "",
            "string_flag(",
            "    name = \"two\",",
            "    build_setting_default = \"\",",
            ")",
        ],
    );

    let e = expect_exception(t.parse_starlark_options("--//test:all"));

    assert!(
        e.get_message()
            .contains("//test:all: user-defined flags must reference exactly one target"),
        "{}",
        e.get_message()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:586 StarlarkOptionsParsingTest.flagIsAlias
#[test]
fn flag_is_alias() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/build_setting.bzl",
        &[
            "string_flag = rule(",
            "    implementation = lambda ctx: [],",
            "    build_setting = config.string(flag = True),",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:build_setting.bzl\", \"string_flag\")",
            "",
            "alias(",
            "    name = \"one\",",
            "    actual = \"//test/pkg:two\",",
            ")",
            "",
            "string_flag(",
            "    name = \"three\",",
            "    build_setting_default = \"\",",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/pkg/BUILD",
        &[
            "alias(",
            "    name = \"two\",",
            "    actual = \"//test:three\",",
            ")",
        ],
    );

    t.parse_starlark_options("--//test:one=one --//test/pkg:two=two")
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    // containsExactly("//test:three", "two")
    let options = t.starlark_options();
    assert_eq!(options.len(), 1);
    assert_eq!(
        options.get("//test:three"),
        Some(&StarlarkOptionValue::Str("two".to_string()))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:625 StarlarkOptionsParsingTest.flagIsAlias_cycle
#[test]
fn flag_is_alias_cycle() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/BUILD",
        &[
            "alias(",
            "    name = \"one\",",
            "    actual = \"//test/pkg:two\",",
            ")",
            "",
            "alias(",
            "    name = \"three\",",
            "    actual = \":one\",",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/pkg/BUILD",
        &[
            "alias(",
            "    name = \"two\",",
            "    actual = \"//test:three\",",
            ")",
        ],
    );

    let e = expect_exception(t.parse_starlark_options("--//test:one=one"));

    assert_eq!(
        e.get_message(),
        "Failed to load build setting '//test:one' due to a cycle in alias chain: //test:one \
         -> //test/pkg:two -> //test:three -> //test:one"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:659 StarlarkOptionsParsingTest.flagIsAlias_usesSelect
#[test]
fn flag_is_alias_uses_select() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/BUILD",
        &[
            "alias(",
            "    name = \"one\",",
            "    actual = \"//test/pkg:two\",",
            ")",
            "",
            "alias(",
            "    name = \"three\",",
            "    actual = \":one\",",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/pkg/BUILD",
        &[
            "# Needed to avoid select() being eliminated as trivial.",
            "config_setting(",
            "    name = \"config\",",
            "    values = {\"define\": \"pi=3\"},",
            ")",
            "",
            "alias(",
            "    name = \"two\",",
            "    actual = select({",
            "        \":config\": \"//test:three\",",
            "        \"//conditions:default\": \"//test:three\",",
            "    }),",
            ")",
        ],
    );

    let e = expect_exception(t.parse_starlark_options("--//test:one=one"));

    assert_eq!(
        e.get_message(),
        "Failed to load build setting '//test:one' as it resolves to an alias with an actual \
         value that uses select(): //test:one -> //test/pkg:two. This is not supported as build \
         settings are needed to determine the configuration the select is evaluated in."
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:704 StarlarkOptionsParsingTest.flagIsAlias_resolvesToNonBuildSettingTarget
#[test]
fn flag_is_alias_resolves_to_non_build_setting_target() {
    let mut t = StarlarkOptionsTestCase::new();
    t.t.scratch.file(
        "test/BUILD",
        &[
            "alias(",
            "    name = \"one\",",
            "    actual = \"//test/pkg:two\",",
            ")",
            "",
            "genrule(",
            "    name = \"three\",",
            "    outs = [\"out\"],",
            "    cmd = \"echo hello > $@\",",
            ")",
        ],
    );
    t.t.scratch.file(
        "test/pkg/BUILD",
        &[
            "alias(",
            "    name = \"two\",",
            "    actual = \"//test:three\",",
            ")",
        ],
    );

    let e = expect_exception(t.parse_starlark_options("--//test:one=one"));

    assert_eq!(
        e.get_message(),
        "Unrecognized option: //test:one -> //test/pkg:two -> //test:three"
    );
}

/// `testStringSetFlag(defaultValue, repeatable, cmdValue, expectedValue)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkOptionsParsingTest.java:751 StarlarkOptionsParsingTest.testStringSetFlag
fn test_string_set_flag(
    default_value: &[&str],
    repeatable: bool,
    cmd_value: &[&str],
    expected_value: Option<&[&str]>,
) {
    let mut t = StarlarkOptionsTestCase::new();
    let repeatable = if repeatable { "True" } else { "False" };
    t.t.scratch.file(
        "test/build_setting.bzl",
        &[
            "def _build_setting_impl(ctx):",
            "    return []",
            "",
            "string_set_flag = rule(",
            "    implementation = _build_setting_impl,",
            &format!(
                "    build_setting = config.string_set(flag = True, repeatable = {repeatable}),"
            ),
            ")",
        ],
    );
    let default_value = default_value
        .iter()
        .map(|v| format!("'{v}'"))
        .collect::<Vec<_>>()
        .join(",");
    t.t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:build_setting.bzl\", \"string_set_flag\")",
            "",
            "string_set_flag(",
            "    name = \"my_flag\",",
            &format!("    build_setting_default = set([{default_value}]),"),
            ")",
        ],
    );

    let args = cmd_value
        .iter()
        .map(|v| format!("--//test:my_flag={v}"))
        .collect::<Vec<_>>()
        .join(" ");
    t.parse_starlark_options(&args)
        .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let options = t.starlark_options();
    match expected_value {
        None => assert!(options.is_empty(), "{options:?}"),
        Some(expected_value) => {
            assert_eq!(options.keys().collect::<Vec<_>>(), ["//test:my_flag"]);
            // isEqualTo(ImmutableSet.copyOf(expectedValue)): Set equality, any order.
            let (class, items) = sorted_strings(&options["//test:my_flag"]);
            assert!(
                matches!(
                    class,
                    JavaCollectionClass::Set | JavaCollectionClass::StarlarkSet
                ),
                "{class:?} is not a Set"
            );
            let mut expected: Vec<String> = expected_value.iter().map(|s| s.to_string()).collect();
            expected.sort();
            expected.dedup();
            assert_eq!(items, expected);
        }
    }
}

// Not repeatable, flag value is not the same as the default, flag added to options.
#[test]
fn test_string_set_flag_not_repeatable_not_default() {
    test_string_set_flag(
        &["default"],
        false,
        &["v1,v4,v3,v2,v3,v1,v4,v1"],
        Some(&["v1", "v2", "v3", "v4"]),
    );
}

// Repeatable, flag value is not the same as the default, flag added to options.
#[test]
fn test_string_set_flag_repeatable_not_default() {
    test_string_set_flag(
        &["default"],
        true,
        &["v2", "v2", "v1", "v3", "v4", "v1"],
        Some(&["v1", "v2", "v3", "v4"]),
    );
}

// Not repeatable, flag value is the same as the default, flag not added to options.
#[test]
fn test_string_set_flag_not_repeatable_default() {
    test_string_set_flag(
        &["v2", "v1", "v1", "v3", "v2", "v3", "v4"],
        false,
        &["v1,v4,v3,v2,v3,v1,v4,v1"],
        None,
    );
}

// Repeatable, flag value is the same as the default, flag not added to options.
#[test]
fn test_string_set_flag_repeatable_default() {
    test_string_set_flag(
        &["v2", "v1", "v1", "v3", "v2", "v3", "v4"],
        true,
        &["v2", "v2", "v1", "v3", "v4", "v1"],
        None,
    );
}
