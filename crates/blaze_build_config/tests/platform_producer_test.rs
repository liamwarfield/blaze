//! Port of `src/test/java/com/google/devtools/build/lib/analysis/producers/PlatformProducerTest.java`
//! (a `ProducerTestCase`).
//!
//! Java drives the producer with `StateMachineEvaluatorForTesting`; `produce_platform` is a plain
//! function over a SkyFunction environment here, so a test SkyFunction calls it under a test key
//! (registered with `BuildViewTestCase::set_extra_sky_functions`), and the key's value is the
//! test's `PlatformInfoSink`.

mod producer_test_case;

use std::collections::BTreeMap;
use std::sync::Arc;

use blaze_build_config::build_options::StarlarkOptionValue;
use blaze_build_config::platform::{PlatformValue, PlatformValueKey};
use blaze_cmdline::Label;
use blaze_options::Value;
use blaze_sky_analysis::platform::platform_producer::{
    PlatformProducerError, platform_info_of, produce_platform,
};
use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;
use blaze_skyframe::{EvaluationResult, FunctionHermeticity, Key, SkyFunctionName, SkyKey};
use producer_test_case::new_producer_test_case;

/// The test key: the producer's arguments (`new PlatformProducer(platformLabel,
/// flagAliasMappings, sink, StateMachine.DONE)`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PlatformProducerTestKey {
    platform_label: Label,
    flag_alias_mappings: Vec<(String, Label)>,
}

/// What the test's `PlatformInfoSink` received.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/PlatformProducerTest.java:217 PlatformProducerTest.PlatformInfoSink
#[derive(Debug)]
struct PlatformInfoSink(Result<Arc<PlatformValue>, PlatformProducerError>);

impl Key for PlatformProducerTestKey {
    type Value = PlatformInfoSink;
    // PORT: Java's StateMachineEvaluatorForTesting runs outside Skyframe and has no function
    // name; this one exists for the test only.
    const FUNCTION: SkyFunctionName = SkyFunctionName("PLATFORM_PRODUCER_FOR_TESTING");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// The test case with the test function registered.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java:25 ProducerTestCase
fn new_test() -> BuildViewTestCase {
    // PORT: the shared `execute_producer` drives a `StateMachine`; `produce_platform` is a plain
    // function over a SkyFunction environment, so this test runs it inside a test SkyFunction
    // and has its own `execute_producer` below.
    let mut t = new_producer_test_case();
    t.set_extra_sky_functions(|builder| {
        builder.typed_function::<PlatformProducerTestKey, _>(|key, env| {
            let result = match produce_platform(env, &key.platform_label, &key.flag_alias_mappings)
            {
                Ok(Some(result)) => result,
                // A missing value: Skyframe restarts the function.
                Ok(None) => return Ok(None),
                Err(interrupted) => return Err(interrupted.into()),
            };
            Ok(Some(PlatformInfoSink(result)))
        })
    });
    t
}

/// The fetch failed (Java's thrown `InvalidPlatformException` or `OptionsParsingException`).
#[derive(Debug)]
enum FetchError {
    InvalidPlatform,
    OptionsParsing,
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/PlatformProducerTest.java:197 PlatformProducerTest.fetch
fn fetch(
    t: &mut BuildViewTestCase,
    platform_label: Label,
    flag_alias_mappings: &[(&str, Label)],
) -> Result<Arc<PlatformValue>, FetchError> {
    let key = PlatformProducerTestKey {
        platform_label,
        flag_alias_mappings: flag_alias_mappings
            .iter()
            .map(|(name, label)| (name.to_string(), label.clone()))
            .collect(),
    };
    let platform_key = PlatformValueKey {
        platform_label: key.platform_label.clone(),
        flag_alias_mappings: key.flag_alias_mappings.clone(),
    };
    let (result, success) = execute_producer(t, &key, platform_key);
    let sink = result
        .get(&key)
        .unwrap_or_else(|| panic!("FAILED: no value for {key:?}: {result:?}"));
    match &sink.0 {
        Ok(platform_value) => {
            assert!(success, "FAILED: a value and an error: {result:?}");
            Ok(platform_value.clone())
        }
        Err(error) => {
            assert!(
                !success,
                "FAILED: error comes from a Skyframe dep: {result:?}"
            );
            Err(match error {
                PlatformProducerError::InvalidPlatform(_) => FetchError::InvalidPlatform,
                PlatformProducerError::OptionsParsing(_) => FetchError::OptionsParsing,
            })
        }
    }
}

/// Java `executeProducer`: a keep-going evaluation with analysis enabled; success is
/// `!result.hasError()`.
///
/// PORT: Java's `StateMachineEvaluatorForTesting` evaluates the producer's lookups (here the one
/// PLATFORM key) as the top-level keys, so a PLATFORM error is in `result.hasError()`. The test
/// SkyFunction catches that error into its sink and succeeds, so the PLATFORM key is evaluated
/// beside it as a top-level key of the same evaluation; `success` is then Java's.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java:38 ProducerTestCase.executeProducer
fn execute_producer(
    t: &mut BuildViewTestCase,
    key: &PlatformProducerTestKey,
    platform_key: PlatformValueKey,
) -> (EvaluationResult, bool) {
    let services = t
        .skyframe_executor()
        .get_analysis_services()
        .cloned()
        .expect("analysis services");
    services.enable_analysis(true);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.evaluate(
            &[SkyKey::new(key.clone()), SkyKey::new(platform_key)],
            /* keep_going= */ true,
        )
    }));
    services.enable_analysis(false);
    let result = result.unwrap_or_else(|e| std::panic::resume_unwind(e));
    let success = !result.has_error();
    (result, success)
}

/// `result.platformInfo().label()`.
fn platform_info_label(result: &PlatformValue) -> Label {
    platform_info_of(result).label().clone()
}

/// `result.parsedFlags().get().parsingResult().canonicalize()`, sorted for `containsExactly`.
fn canonicalized_flags(result: &PlatformValue) -> Vec<String> {
    let mut flags = result
        .parsed_flags
        .as_ref()
        .expect("FAILED: parsedFlags() is empty")
        .parsing_result()
        .canonicalize();
    flags.sort();
    flags
}

fn label(s: &str) -> Label {
    Label::parse_canonical_unchecked(s)
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/PlatformProducerTest.java:39 PlatformProducerTest.basicLookup
#[test]
fn basic_lookup() {
    let mut t = new_test();
    t.scratch.overwrite_file(
        "lookup/BUILD",
        &[
            r#"constraint_setting(name = "setting1")"#,
            r#"constraint_value("#,
            r#"    name = "value1","#,
            r#"    constraint_setting = ":setting1","#,
            r#")"#,
            r#"platform("#,
            r#"    name = "basic","#,
            r#"    constraint_values = [":value1"],"#,
            r#"    flags = ["--cpu=fast"],"#,
            r#")"#,
        ],
    );

    let platform_label = label("//lookup:basic");
    let result = fetch(
        &mut t,
        platform_label.clone(),
        /* flagAliasMappings= */ &[],
    )
    .unwrap_or_else(|e| panic!("FAILED: {e:?}"));

    assert_eq!(platform_info_label(&result), platform_label);
    assert_eq!(canonicalized_flags(&result), vec!["--cpu=fast".to_string()]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/PlatformProducerTest.java:67 PlatformProducerTest.alias
#[test]
fn alias() {
    let mut t = new_test();
    t.scratch.overwrite_file(
        "lookup/BUILD",
        &[
            r#"constraint_setting(name = "setting1")"#,
            r#""#,
            r#"constraint_value("#,
            r#"    name = "value1","#,
            r#"    constraint_setting = ":setting1","#,
            r#")"#,
            r#""#,
            r#"platform("#,
            r#"    name = "basic","#,
            r#"    constraint_values = [":value1"],"#,
            r#"    flags = ["--cpu=fast"],"#,
            r#")"#,
            r#""#,
            r#"alias("#,
            r#"    name = "alias","#,
            r#"    actual = ":basic","#,
            r#")"#,
        ],
    );

    let platform_label = label("//lookup:alias");
    let result = fetch(&mut t, platform_label, /* flagAliasMappings= */ &[])
        .unwrap_or_else(|e| panic!("FAILED: {e:?}"));

    assert_eq!(platform_info_label(&result), label("//lookup:basic"));
    assert_eq!(canonicalized_flags(&result), vec!["--cpu=fast".to_string()]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/PlatformProducerTest.java:101 PlatformProducerTest.invalidPlatformError
#[test]
fn invalid_platform_error() {
    let mut t = new_test();
    t.scratch.overwrite_file(
        "lookup/BUILD",
        &[r#"filegroup("#, r#"    name = "basic","#, r#")"#],
    );

    let platform_label = label("//lookup:basic");
    let result = fetch(&mut t, platform_label, /* flagAliasMappings= */ &[]);
    assert!(
        matches!(result, Err(FetchError::InvalidPlatform)),
        "FAILED: expected InvalidPlatformException, got {result:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/PlatformProducerTest.java:117 PlatformProducerTest.optionsParsingError
#[test]
fn options_parsing_error() {
    let mut t = new_test();
    t.scratch.overwrite_file(
        "lookup/BUILD",
        &[
            r#"platform("#,
            r#"    name = "basic","#,
            r#"    flags = ["--//starlark:flag=does_not_exist"],"#,
            r#")"#,
        ],
    );

    let platform_label = label("//lookup:basic");
    let result = fetch(&mut t, platform_label, /* flagAliasMappings= */ &[]);
    assert!(
        matches!(result, Err(FetchError::OptionsParsing)),
        "FAILED: expected OptionsParsingException, got {result:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/PlatformProducerTest.java:134 PlatformProducerTest.flagAliasUsesCanonicalFlag
#[test]
fn flag_alias_uses_canonical_flag() {
    let mut t = new_test();
    t.scratch.overwrite_file(
        "starlark/flags.bzl",
        &[
            r#"string_flag = rule(implementation = lambda ctx: [], build_setting = config.string(flag = True))"#,
            r#"bool_flag = rule(implementation = lambda ctx: [], build_setting = config.bool(flag = True))"#,
        ],
    );
    t.scratch.overwrite_file(
        "starlark/BUILD",
        &[
            r#"load("//starlark:flags.bzl", "string_flag", "bool_flag")"#,
            r#"string_flag("#,
            r#"    name = "actual1","#,
            r#"    build_setting_default = "value1","#,
            r#")"#,
            r#"bool_flag("#,
            r#"    name = "actual2","#,
            r#"    build_setting_default = False,"#,
            r#")"#,
            r#"bool_flag("#,
            r#"    name = "actual3","#,
            r#"    build_setting_default = True,"#,
            r#")"#,
            r#""#,
        ],
    );
    t.scratch.overwrite_file(
        "lookup/BUILD",
        &[
            r#"constraint_setting(name = "setting1")"#,
            r#"constraint_value("#,
            r#"    name = "value1","#,
            r#"    constraint_setting = ":setting1","#,
            r#")"#,
            r#"platform("#,
            r#"    name = "basic","#,
            r#"    constraint_values = [":value1"],"#,
            r#"    flags = ["#,
            r#"        "--aliasname1=fast","#,
            r#"        "--aliasname2","#,
            r#"        "--noaliasname3","#,
            r#"        "--compilation_mode=opt","#,
            r#"    ],"#,
            r#")"#,
        ],
    );

    let result = fetch(
        &mut t,
        label("//lookup:basic"),
        /* flagAliasMappings= */
        &[
            ("aliasname1", label("//starlark:actual1")),
            ("aliasname2", label("//starlark:actual2")),
            ("aliasname3", label("//starlark:actual3")),
        ],
    )
    .unwrap_or_else(|e| panic!("FAILED: {e:?}"));

    // Native flags:
    assert_eq!(
        canonicalized_flags(&result),
        vec!["--compilation_mode=opt".to_string()]
    );
    // Starlark flags:
    // PORT: the parsing result keeps a Starlark option's Java object (`String`, `Boolean`) as a
    // `StarlarkOptionValue` (blaze_build_config build_options.rs).
    let expected: BTreeMap<String, Value> = [
        (
            "//starlark:actual1".to_string(),
            Value::new(StarlarkOptionValue::Str("fast".to_string())),
        ),
        (
            "//starlark:actual2".to_string(),
            Value::new(StarlarkOptionValue::Bool(true)),
        ),
        (
            "//starlark:actual3".to_string(),
            Value::new(StarlarkOptionValue::Bool(false)),
        ),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        result
            .parsed_flags
            .as_ref()
            .expect("FAILED: parsedFlags() is empty")
            .parsing_result()
            .get_starlark_options(),
        &expected
    );
}
