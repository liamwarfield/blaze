//! Port of `src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java`.
//!
//! Tests of `BuildConfigurationKeyProducer` (blaze_build_config
//! `build_configuration_key_producer`), driven by `StateMachineEvaluatorForTesting`
//! (blaze_skyframe `state::run_for_testing`) as Java's `ProducerTestCase.executeProducer` does.
//!
//! PORT: three differences of the harness, each kept to the test's observable steps:
//! - Java injects `PrecomputedValue.BASELINE_CONFIGURATION` once, in the `@Before` method
//!   `initializeSkyframExecutor`, into its one executor. The harness's executor holds the
//!   precomputed values it was built with, and a dropped graph (`setBuildLanguageOptions`, an
//!   invalidation that discards it) builds the next one without the test's value; the test case
//!   sets no baseline of its own (`ProducerTestCase.useConfiguration` does nothing:
//!   `producer_test_case`). So `fetch` injects the test's baseline on the evaluator just before
//!   it runs the producer.
//! - `analysisMock.getPrecomputedValues()` is injected by the harness when it builds its executor
//!   (BuildViewTestCase), so `fetch` injects only the baseline.
//! - Java's root directory is `/workspace`; the harness's is `t.root_directory`.

mod producer_test_case;

use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;

use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_build_config::build_configuration_key_producer::{
    BuildConfigurationKeyErrorSink, BuildConfigurationKeyProducer, BuildConfigurationKeyResultSink,
};
use blaze_build_config::build_options::{BuildOptions, ScopeType, StarlarkOptionValue};
use blaze_build_config::fragment::{
    Fragment, FragmentClass, FragmentClassInfo, InvalidConfigurationException,
};
use blaze_build_config::fragment_options_class::FragmentOptionsClassInfo;
use blaze_build_config::platform::SharedPlatformValueProvider;
use blaze_build_config::skyframe::BASELINE_CONFIGURATION;
use blaze_build_config::transitions::EMPTY_OPTIONS;
use blaze_cmdline::Label;
use blaze_optdefs::fragment::FragmentOptions;
use blaze_options::{OptionsParsingException, options};
use blaze_sky_analysis::platform::PlatformFunction;
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_sky_top::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
};
use blaze_skyframe::SkyError;
use blaze_vfs::PathFragment;
use indexmap::IndexMap;
use producer_test_case::{
    execute_producer, invalidate_packages_without_configs, new_producer_test_case,
};

/// `BuildConfigurationKeyProducerTest.DummyTestOptions.class`: extra options for this test.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:86 BuildConfigurationKeyProducerTest.DummyTestOptions
static DUMMY_TEST_OPTIONS: FragmentOptionsClassInfo = FragmentOptionsClassInfo::of::<
    DummyTestOptions,
>(
    "com.google.devtools.build.lib.analysis.producers.BuildConfigurationKeyProducerTest$DummyTestOptions",
);

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:86 BuildConfigurationKeyProducerTest.DummyTestOptions
options! {
    /// Extra options for this test.
    pub struct DummyTestOptions {
        #[option(
            name = "option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "from_default",
        )]
        pub option: String,

        #[option(
            name = "internal_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "from_default",
            metadata_tags = [INTERNAL],
        )]
        pub internal_option: String,

        #[option(
            name = "accumulating",
            allow_multiple = true,
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "null",
        )]
        pub accumulating: Vec<String>,
    }
}

impl FragmentOptions for DummyTestOptions {}

/// `BuildConfigurationKeyProducerTest.DummyTestOptionsFragment.class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:115 BuildConfigurationKeyProducerTest.DummyTestOptionsFragment
static DUMMY_TEST_OPTIONS_FRAGMENT: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.analysis.producers.BuildConfigurationKeyProducerTest$DummyTestOptionsFragment",
    starlark_name: None,
    // @RequiresOptions(options = {DummyTestOptions.class})
    required_options: || vec![&DUMMY_TEST_OPTIONS],
    requires_starlark_options: false,
    constructor: create_dummy_test_options_fragment,
};

fn create_dummy_test_options_fragment(
    options: &BuildOptions,
) -> Result<Arc<dyn Fragment>, InvalidConfigurationException> {
    let fragment: Arc<dyn Fragment> = Arc::new(DummyTestOptionsFragment::new(options));
    Ok(fragment)
}

/// Test fragment. Java keeps the `BuildOptions` only for a getter AutoCodec needs; no test reads
/// it, so this holds nothing.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:115 BuildConfigurationKeyProducerTest.DummyTestOptionsFragment
#[derive(Debug)]
struct DummyTestOptionsFragment;

impl DummyTestOptionsFragment {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:118 BuildConfigurationKeyProducerTest.DummyTestOptionsFragment.<init>
    fn new(_build_options: &BuildOptions) -> DummyTestOptionsFragment {
        DummyTestOptionsFragment
    }
}

impl Fragment for DummyTestOptionsFragment {
    fn fragment_class(&self) -> FragmentClass {
        &DUMMY_TEST_OPTIONS_FRAGMENT
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The test case after Java's `createRuleClassProvider` and the `@Before` methods
/// `iniitalizeProjectScl` and `writePlatforms` (`initializeSkyframExecutor`: see
/// [`default_baseline`] and the PORT note at the top).
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:129 BuildConfigurationKeyProducerTest.createRuleClassProvider
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:79 BuildConfigurationKeyProducerTest.iniitalizeProjectScl
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:137 BuildConfigurationKeyProducerTest.writePlatforms
fn new_test_case() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&DUMMY_TEST_OPTIONS_FRAGMENT);
    let mut t = new_producer_test_case();
    t.use_rule_class_provider(builder.build());

    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);
    write_project_scl_definition(&t, "test/project_proto.scl");
    t.scratch.file("test/BUILD", &[]);

    t.scratch
        .file("platforms/BUILD", &["platform(name = \"sample\")"]);
    t
}

/// The baseline `initializeSkyframExecutor` injects: the default options of the fragments of
/// `AnalysisMock.get().createRuleClassProvider()` (`TestRuleClassProvider.getRuleClassProvider()`,
/// through `LoadingMock.createRuleClassProvider`), not of the test's provider.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:59 BuildConfigurationKeyProducerTest.initializeSkyframExecutor
fn default_baseline() -> BuildOptions {
    let rule_class_provider = TestRuleClassProvider::get_rule_class_provider();
    let build_option_classes = rule_class_provider.configuration.get_options_classes();
    BuildOptions::get_default_build_options_for_fragments(build_option_classes)
}

/// `BuildViewTestCase.writeProjectSclDefinition(dest)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:2119 BuildViewTestCase.writeProjectSclDefinition
// PORT: Java reads `TestConstants.PROJECT_SCL_DEFINITION_PATH` from the runfiles; the file is
// the pinned source's `src/main/protobuf/project/project_proto.scl`.
fn write_project_scl_definition(t: &BuildViewTestCase, dest: &str) {
    let path = std::path::Path::new(&std::env::var_os("HOME").expect("HOME"))
        .join(".cache/blaze/src/bazel-9.3.2/src/main/protobuf/project/project_proto.scl");
    let contents = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {}", path.display(), e));
    t.scratch.file_bytes(dest, &contents);
}

/// `scratch.file("/workspace/<name>", ...)` (see the PORT note at the top).
fn workspace_file(t: &BuildViewTestCase, name: &str, lines: &[&str]) {
    let path = t.root_directory.get_relative(&PathFragment::create(name));
    t.scratch.file(path.get_path_string(), lines);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:145 BuildConfigurationKeyProducerTest.createStarlarkFlagRule
fn create_starlark_flag_rule(t: &BuildViewTestCase) {
    t.scratch.file(
        "flag/def.bzl",
        &[
            "def _impl(ctx):",
            "    return []",
            "",
            "basic_flag = rule(",
            "    implementation = _impl,",
            "    build_setting = config.string(flag = True),",
            "    attrs = {",
            "      \"scope\": attr.string(",
            "          doc = \"The scope\",",
            "          default = \"universal\",",
            "          values = [\"universal\", \"project\"],",
            "      ),",
            "    },",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:166 BuildConfigurationKeyProducerTest.createStarlarkFlag
fn create_starlark_flag(t: &BuildViewTestCase) {
    create_starlark_flag_rule(t);
    t.scratch.file(
        "flag/BUILD",
        &[
            "load(\":def.bzl\", \"basic_flag\")",
            "",
            "basic_flag(",
            "    name = \"flag\",",
            "    build_setting_default = \"from_default\",",
            ")",
        ],
    );
}

/// `createBuildOptions(args)`; its exception fails the test (the Java helper `throws Exception`).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:462 BuildViewTestCase.createBuildOptions
fn create_build_options(t: &mut BuildViewTestCase, args: &[&str]) -> Arc<BuildOptions> {
    let options = t
        .create_build_options(args)
        .unwrap_or_else(|e| panic!("createBuildOptions({args:?}): {e:?}"));
    // Java's fail-fast handler throws on an error event during the evaluation.
    t.check_fail_fast();
    Arc::new(options)
}

fn label(s: &str) -> Label {
    Label::parse_canonical_unchecked(s)
}

fn dummy(key: &BuildConfigurationKey) -> &DummyTestOptions {
    key.get_options()
        .get::<DummyTestOptions>()
        .expect("FAILED: DummyTestOptions")
}

fn starlark_option<'k>(
    key: &'k BuildConfigurationKey,
    name: &str,
) -> Option<&'k StarlarkOptionValue> {
    key.get_options().get_starlark_options().get(&label(name))
}

fn string_value(s: &str) -> StarlarkOptionValue {
    StarlarkOptionValue::Str(s.to_string())
}

const CONTEXT: &str = "context";

/// What `fetch` rethrows: the exception the sink received, by the sink method that received it
/// (Java's exception classes).
///
/// PORT: a `PlatformMappingException` is its message (blaze_build_config
/// `BuildConfigurationKeyErrorSink`); an `InvalidPlatformException` and a
/// `BuildOptionsScopeFunctionException` are the `SkyError`s Skyframe delivered.
// The payloads of three variants are read only through `Debug` in the failure messages, which
// the dead-code lint does not count as a read.
#[allow(dead_code)]
#[derive(Debug)]
enum FetchError {
    OptionsParsing(OptionsParsingException),
    PlatformMapping(String),
    InvalidPlatform(SkyError),
    BuildOptionsScopeFunction(SkyError),
}

/// `fetch(options, label)` with the baseline of `initializeSkyframExecutor` (or of the test).
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:860 BuildConfigurationKeyProducerTest.fetch
fn fetch(
    t: &mut BuildViewTestCase,
    options: Arc<BuildOptions>,
    label: Option<Label>,
    baseline: BuildOptions,
) -> Result<BuildConfigurationKey, FetchError> {
    let services = t
        .skyframe_executor()
        .get_analysis_services()
        .cloned()
        .expect("analysis services");
    // The PLATFORM function the configuration functions use (SkyframeExecutor).
    let platforms: SharedPlatformValueProvider = Arc::new(PlatformFunction::new(services.clone()));
    let evaluator = t.get_evaluator();
    // PrecomputedValue.injected(PrecomputedValue.BASELINE_CONFIGURATION, ...) (see the PORT note
    // at the top).
    BASELINE_CONFIGURATION.set_on(&evaluator, Arc::new(baseline));

    let sink = Rc::new(Sink::default());
    // PORT: Java's `runAfter` (StateMachine.DONE) is not a parameter of the port's producer.
    let producer = BuildConfigurationKeyProducer::new(
        sink.clone() as Rc<dyn BuildConfigurationKeyResultSink<String>>,
        CONTEXT.to_string(),
        options,
        label,
        platforms,
    );
    // Ignore the return value: sink will either return a result or re-throw whatever exception it
    // received from the producer.
    let _unused = execute_producer(t, producer);
    sink.options(CONTEXT)
}

/// Receiver of the producer's result.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:876 BuildConfigurationKeyProducerTest.Sink
#[derive(Default)]
struct Sink {
    options_parsing_exception: RefCell<Option<OptionsParsingException>>,
    platform_mapping_exception: RefCell<Option<String>>,
    invalid_platform_exception: RefCell<Option<SkyError>>,
    build_options_scope_function_exception: RefCell<Option<SkyError>>,
    context: RefCell<Option<String>>,
    key: RefCell<Option<BuildConfigurationKey>>,
}

impl BuildConfigurationKeyErrorSink for Sink {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:885 BuildConfigurationKeyProducerTest.Sink.acceptOptionsParsingError
    fn accept_options_parsing_error(&self, e: OptionsParsingException) {
        *self.options_parsing_exception.borrow_mut() = Some(e);
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:890 BuildConfigurationKeyProducerTest.Sink.acceptPlatformMappingError
    fn accept_platform_mapping_error(&self, e: String) {
        *self.platform_mapping_exception.borrow_mut() = Some(e);
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:895 BuildConfigurationKeyProducerTest.Sink.acceptPlatformFlagsError
    fn accept_platform_flags_error(&self, e: SkyError) {
        *self.invalid_platform_exception.borrow_mut() = Some(e);
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:906 BuildConfigurationKeyProducerTest.Sink.acceptBuildOptionsScopeFunctionError
    fn accept_build_options_scope_function_error(&self, e: SkyError) {
        *self.build_options_scope_function_exception.borrow_mut() = Some(e);
    }
}

impl BuildConfigurationKeyResultSink<String> for Sink {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:900 BuildConfigurationKeyProducerTest.Sink.acceptTransitionedConfiguration
    fn accept_transitioned_configuration(&self, context: String, key: BuildConfigurationKey) {
        *self.context.borrow_mut() = Some(context);
        *self.key.borrow_mut() = Some(key);
    }
}

impl Sink {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:910 BuildConfigurationKeyProducerTest.Sink.options
    fn options(&self, expected_context: &str) -> Result<BuildConfigurationKey, FetchError> {
        if let Some(e) = self.options_parsing_exception.borrow_mut().take() {
            return Err(FetchError::OptionsParsing(e));
        }
        if let Some(e) = self.platform_mapping_exception.borrow_mut().take() {
            return Err(FetchError::PlatformMapping(e));
        }
        if let Some(e) = self.invalid_platform_exception.borrow_mut().take() {
            return Err(FetchError::InvalidPlatform(e));
        }
        if let Some(e) = self
            .build_options_scope_function_exception
            .borrow_mut()
            .take()
        {
            return Err(FetchError::BuildOptionsScopeFunction(e));
        }
        if let Some(key) = self.key.borrow_mut().take() {
            assert_eq!(
                self.context.borrow().as_deref(),
                Some(expected_context),
                "FAILED: context"
            );
            return Ok(key);
        }
        panic!("IllegalStateException: Value and exception not set");
    }
}

/// `fetch` that must succeed (Java's `fetch` throws otherwise).
fn fetch_ok(
    t: &mut BuildViewTestCase,
    options: Arc<BuildOptions>,
    label: Option<Label>,
) -> BuildConfigurationKey {
    match fetch(t, options, label, default_baseline()) {
        Ok(key) => key,
        Err(e) => panic!("FAILED: fetch threw {e:?}"),
    }
}

/// `assertThrows(..., () -> fetch(baseOptions, null))`: the exception.
fn fetch_err(t: &mut BuildViewTestCase, options: Arc<BuildOptions>) -> FetchError {
    match fetch(t, options, None, default_baseline()) {
        Ok(key) => panic!(
            "FAILED: fetch returned a key ({}), expected an exception",
            key.get_options_checksum()
        ),
        Err(e) => e,
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:181 BuildConfigurationKeyProducerTest.createKey
#[test]
fn create_key() {
    let mut t = new_test_case();
    let base_options = create_build_options(
        &mut t,
        &[
            "--platforms=//platforms:sample",
            "--internal_option=from_cmd",
        ],
    );
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(dummy(&result).internal_option, "from_cmd", "FAILED");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:192 BuildConfigurationKeyProducerTest.createKey_emptyConfig
#[test]
fn create_key_empty_config() {
    let mut t = new_test_case();
    let base_options = Arc::new(EMPTY_OPTIONS.clone());
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(
        result.get_options_checksum(),
        EMPTY_OPTIONS.checksum(),
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:201 BuildConfigurationKeyProducerTest.createKey_platformMapping
#[test]
fn create_key_platform_mapping() {
    let mut t = new_test_case();
    workspace_file(
        &t,
        "platform_mappings",
        &[
            "platforms:",
            "  //platforms:sample",
            "    --internal_option=from_mapping_changed",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(
        &mut t,
        &[
            "--platforms=//platforms:sample",
            "--internal_option=from_cmd",
        ],
    );
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(
        dummy(&result).internal_option,
        "from_mapping_changed",
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:221 BuildConfigurationKeyProducerTest.createKey_platformMapping_invalidFile
#[test]
fn create_key_platform_mapping_invalid_file() {
    let mut t = new_test_case();
    workspace_file(&t, "platform_mappings", &["not a mapping file"]);
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(&mut t, &["--platforms=//platforms:sample"]);
    // Fails because the mapping file is poorly formed and cannot be parsed.
    let e = fetch_err(&mut t, base_options);
    assert!(
        matches!(e, FetchError::PlatformMapping(_)),
        "FAILED: expected PlatformMappingException, got {e:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:235 BuildConfigurationKeyProducerTest.createKey_platformMapping_invalidOption
#[test]
fn create_key_platform_mapping_invalid_option() {
    let mut t = new_test_case();
    workspace_file(
        &t,
        "platform_mappings",
        &["platforms:", "  //platforms:sample", "    --fake_option"],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(&mut t, &["--platforms=//platforms:sample"]);
    // Fails because the changed platform has an invalid mapping.
    let e = fetch_err(&mut t, base_options);
    match e {
        FetchError::PlatformMapping(message) => assert!(
            message.contains("Unrecognized option: --fake_option"),
            "FAILED: {message}"
        ),
        e => panic!("FAILED: expected PlatformMappingException, got {e:?}"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:252 BuildConfigurationKeyProducerTest.createKey_platformFlags_native
#[test]
fn create_key_platform_flags_native() {
    let mut t = new_test_case();
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--internal_option=from_platform\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(&mut t, &["--platforms=//platforms:sample"]);
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(dummy(&result).internal_option, "from_platform", "FAILED");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:274 BuildConfigurationKeyProducerTest.createKey_platformFlags_starlark
#[test]
fn create_key_platform_flags_starlark() {
    let mut t = new_test_case();
    create_starlark_flag(&t);
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--//flag=from_platform\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(&mut t, &["--platforms=//platforms:sample"]);
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(
        starlark_option(&result, "//flag"),
        Some(&string_value("from_platform")),
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:297 BuildConfigurationKeyProducerTest.createKey_platformFlags_override_native
#[test]
fn create_key_platform_flags_override_native() {
    let mut t = new_test_case();
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--option=from_platform\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(
        &mut t,
        &["--platforms=//platforms:sample", "--option=from_cli"],
    );
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(dummy(&result).option, "from_platform", "FAILED");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:319 BuildConfigurationKeyProducerTest.createKey_platformFlags_override_starlark
#[test]
fn create_key_platform_flags_override_starlark() {
    let mut t = new_test_case();
    create_starlark_flag(&t);
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--//flag=from_platform\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(
        &mut t,
        &["--platforms=//platforms:sample", "--//flag=from_cli"],
    );
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(
        starlark_option(&result, "//flag"),
        Some(&string_value("from_platform")),
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:343 BuildConfigurationKeyProducerTest.createKey_platformFlags_resetToDefault_native
#[test]
fn create_key_platform_flags_reset_to_default_native() {
    let mut t = new_test_case();
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--option=from_default\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(
        &mut t,
        &["--platforms=//platforms:sample", "--option=from_cli"],
    );
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(dummy(&result).option, "from_default", "FAILED");
}

// Regression test for https://github.com/bazelbuild/bazel/issues/23147
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:366 BuildConfigurationKeyProducerTest.createKey_platformFlags_resetToDefault_starlark
#[test]
fn create_key_platform_flags_reset_to_default_starlark() {
    let mut t = new_test_case();
    create_starlark_flag(&t);
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--//flag=from_default\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(
        &mut t,
        &["--platforms=//platforms:sample", "--//flag=from_cli"],
    );
    let result = fetch_ok(&mut t, base_options, None);

    // Default key values should not be present in starlark options.
    assert!(
        !result
            .get_options()
            .get_starlark_options()
            .contains_key(&label("//flag")),
        "FAILED: {:?}",
        result.get_options().get_starlark_options()
    );
}

// Re-enable this once merging repeatable flags works properly. Also add a corresponding Starlark
// flag to test.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:394 BuildConfigurationKeyProducerTest.createKey_platformFlags_accumulate
#[test]
#[ignore = "@Ignore at the pin: https://github.com/bazelbuild/bazel/issues/22453"]
fn create_key_platform_flags_accumulate() {
    let mut t = new_test_case();
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--accumulating=from_platform\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(
        &mut t,
        &["--platforms=//platforms:sample", "--accumulating=from_cli"],
    );
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(
        dummy(&result).accumulating,
        vec!["from_cli".to_string(), "from_platform".to_string()],
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:418 BuildConfigurationKeyProducerTest.createKey_platformFlags_invalidPlatform
#[test]
fn create_key_platform_flags_invalid_platform() {
    let mut t = new_test_case();
    t.scratch
        .overwrite_file("platforms/BUILD", &["filegroup(name = \"sample\")"]);
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(&mut t, &["--platforms=//platforms:sample"]);
    let e = fetch_err(&mut t, base_options);
    assert!(
        matches!(e, FetchError::InvalidPlatform(_)),
        "FAILED: expected InvalidPlatformException, got {e:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:431 BuildConfigurationKeyProducerTest.createKey_platformFlags_invalidOption
#[test]
fn create_key_platform_flags_invalid_option() {
    let mut t = new_test_case();
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--fake_option_doesnt_exist=from_platform\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(&mut t, &["--platforms=//platforms:sample"]);
    let e = fetch_err(&mut t, base_options);
    assert!(
        matches!(e, FetchError::OptionsParsing(_)),
        "FAILED: expected OptionsParsingException, got {e:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:449 BuildConfigurationKeyProducerTest.createKey_platformFlags_overridesMapping
#[test]
fn create_key_platform_flags_overrides_mapping() {
    let mut t = new_test_case();
    workspace_file(
        &t,
        "platform_mappings",
        &[
            "platforms:",
            "  //platforms:sample",
            "    --internal_option=from_mapping",
        ],
    );
    t.scratch.overwrite_file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"sample\",",
            "    flags = [",
            "        \"--internal_option=from_platform\",",
            "    ],",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(&mut t, &["--platforms=//platforms:sample"]);
    let result = fetch_ok(&mut t, base_options, None);

    assert_eq!(dummy(&result).internal_option, "from_platform", "FAILED");
}

/// The packages `//flag` (`foo` project-scoped, `bar` universal, with a PROJECT.scl naming
/// `//my_project`) and `//out_of_scope_flag` (`baz` project-scoped, with a PROJECT.scl naming
/// `//out_side_of_my_project`) of the two out-of-scope-flag tests.
fn scratch_scoped_flags_with_out_of_scope_flag(t: &BuildViewTestCase) {
    create_starlark_flag_rule(t);
    t.scratch.file(
        "flag/BUILD",
        &[
            "load(\":def.bzl\", \"basic_flag\")",
            "basic_flag(",
            "    name = \"foo\",",
            "    scope = \"project\",",
            "    build_setting_default = \"default\",",
            ")",
            "basic_flag(",
            "    name = \"bar\",",
            "    scope = \"universal\",",
            "    build_setting_default = \"default\",",
            ")",
        ],
    );
    t.scratch.file(
        "flag/PROJECT.scl",
        &[
            "load(\"//test:project_proto.scl\", \"project_pb2\")",
            "project = project_pb2.Project.create(",
            "    project_directories = [\"//my_project\"],",
            ")",
        ],
    );

    t.scratch.file(
        "out_of_scope_flag/BUILD",
        &[
            "load(\"//flag:def.bzl\", \"basic_flag\")",
            "basic_flag(",
            "    name = \"baz\",",
            "    scope = \"project\",",
            "    build_setting_default = \"default\",",
            ")",
        ],
    );
    t.scratch.file(
        "out_of_scope_flag/PROJECT.scl",
        &[
            "load(\"//test:project_proto.scl\", \"project_pb2\")",
            "project = project_pb2.Project.create(",
            "    project_directories = [\"//out_side_of_my_project\"],",
            ")",
        ],
    );
}

/// The package `//flag` with the project-scoped `foo` and a PROJECT.scl naming `//my_project`.
fn scratch_project_scoped_foo(t: &BuildViewTestCase) {
    create_starlark_flag_rule(t);
    t.scratch.file(
        "flag/BUILD",
        &[
            "load(\":def.bzl\", \"basic_flag\")",
            "basic_flag(",
            "    name = \"foo\",",
            "    scope = \"project\",",
            "    build_setting_default = \"default\",",
            ")",
        ],
    );
    t.scratch.file(
        "flag/PROJECT.scl",
        &[
            "load(\"//test:project_proto.scl\", \"project_pb2\")",
            "project = project_pb2.Project.create(",
            "    project_directories = [\"//my_project\"],",
            ")",
        ],
    );
}

/// `assertThat(result.getOptions().getScopeTypeMap()).containsExactlyEntriesIn(expected)`.
fn assert_scope_type_map(result: &BuildConfigurationKey, expected: &[(&str, ScopeType)]) {
    let actual = result.get_options().get_scope_type_map();
    let expected: IndexMap<Label, ScopeType> = expected
        .iter()
        .map(|(name, scope)| (label(name), *scope))
        .collect();
    let mut actual_entries: Vec<(String, ScopeType)> =
        actual.iter().map(|(l, s)| (l.to_string(), *s)).collect();
    let mut expected_entries: Vec<(String, ScopeType)> =
        expected.iter().map(|(l, s)| (l.to_string(), *s)).collect();
    actual_entries.sort();
    expected_entries.sort();
    assert_eq!(actual_entries, expected_entries, "FAILED: scope type map");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:478 BuildConfigurationKeyProducerTest.createKey_withScopedBuildOptions_outOfScopeFlag_flagNotSetInTheBaseline
#[test]
fn create_key_with_scoped_build_options_out_of_scope_flag_flag_not_set_in_the_baseline() {
    let mut t = new_test_case();
    scratch_scoped_flags_with_out_of_scope_flag(&t);

    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(
        &mut t,
        &[
            "--//flag:foo=foo",
            "--//flag:bar=bar",
            "--//out_of_scope_flag:baz=baz",
        ],
    );
    let result = fetch_ok(&mut t, base_options, Some(label("//my_project:my_target")));
    assert_eq!(
        starlark_option(&result, "//flag:foo"),
        Some(&string_value("foo")),
        "FAILED"
    );
    assert_eq!(
        starlark_option(&result, "//flag:bar"),
        Some(&string_value("bar")),
        "FAILED"
    );
    assert_eq!(
        starlark_option(&result, "//out_of_scope_flag:baz"),
        None,
        "FAILED"
    );

    // Since the effective BuildOptions does not have //out_of_scope_flag:baz, its scope type should
    // not exist in the scope type map.
    assert_scope_type_map(
        &result,
        &[
            ("//flag:foo", ScopeType::PROJECT),
            ("//flag:bar", ScopeType::UNIVERSAL),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:563 BuildConfigurationKeyProducerTest.createKey_withScopedBuildOptions_outOfScopeFlag_flagSetInTheBaseline
#[test]
fn create_key_with_scoped_build_options_out_of_scope_flag_flag_set_in_the_baseline() {
    let mut t = new_test_case();
    let mut default_build_options_builder = default_baseline().to_builder();

    // set the out of scope flag in the baseline
    let mut starlark_options: IndexMap<Label, StarlarkOptionValue> = IndexMap::new();
    starlark_options.insert(
        label("//out_of_scope_flag:baz"),
        string_value("baselineValue"),
    );
    default_build_options_builder.add_starlark_options(starlark_options);
    let baseline = default_build_options_builder.build();

    scratch_scoped_flags_with_out_of_scope_flag(&t);

    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(
        &mut t,
        &[
            "--//flag:foo=foo",
            "--//flag:bar=bar",
            "--//out_of_scope_flag:baz=baz",
        ],
    );
    let result = match fetch(
        &mut t,
        base_options,
        Some(label("//my_project:my_target")),
        baseline,
    ) {
        Ok(key) => key,
        Err(e) => panic!("FAILED: fetch threw {e:?}"),
    };
    assert_eq!(
        starlark_option(&result, "//flag:foo"),
        Some(&string_value("foo")),
        "FAILED"
    );
    assert_eq!(
        starlark_option(&result, "//flag:bar"),
        Some(&string_value("bar")),
        "FAILED"
    );
    assert_eq!(
        starlark_option(&result, "//out_of_scope_flag:baz"),
        Some(&string_value("baselineValue")),
        "FAILED"
    );

    // Since the effective BuildOptions has //out_of_scope_flag:baz, its scope type should
    // exist in the scope type map.
    assert_scope_type_map(
        &result,
        &[
            ("//flag:foo", ScopeType::PROJECT),
            ("//flag:bar", ScopeType::UNIVERSAL),
            ("//out_of_scope_flag:baz", ScopeType::PROJECT),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:673 BuildConfigurationKeyProducerTest.createKey_withScopedBuildOptions_projectFlag_isPreservedForInScopeTarget
#[test]
fn create_key_with_scoped_build_options_project_flag_is_preserved_for_in_scope_target() {
    // Tests that when a target is evaluated within a flag's project boundary, the project-scoped
    // flag's value is correctly preserved.
    let mut t = new_test_case();
    scratch_project_scoped_foo(&t);

    invalidate_packages_without_configs(&mut t);

    // The target being built is inside the flag's project boundary.
    let base_options = create_build_options(&mut t, &["--//flag:foo=foo"]);
    let result = fetch_ok(&mut t, base_options, Some(label("//my_project:my_target")));

    // The flag is in scope for //my_project:my_target, so its value should be preserved.
    assert_eq!(
        starlark_option(&result, "//flag:foo"),
        Some(&string_value("foo")),
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:715 BuildConfigurationKeyProducerTest.createKey_withScopedBuildOptions_projectFlag_resetsOutsideProject
#[test]
fn create_key_with_scoped_build_options_project_flag_resets_outside_project() {
    // Tests that when a project-scoped flag arrives at a target evaluation,
    // if the target is outside the flag's project boundary, the project-boundary
    // enforcement resets the flag to its baseline value.
    let mut t = new_test_case();
    scratch_project_scoped_foo(&t);

    invalidate_packages_without_configs(&mut t);

    // The target being built is outside the flag's project boundary.
    let base_options = create_build_options(&mut t, &["--//flag:foo=foo"]);
    let result = fetch_ok(
        &mut t,
        base_options,
        Some(label("//other_project:my_target")),
    );

    // The flag is out of scope and resets to baseline.
    // Since the baseline doesn't have //flag:foo set, it should be absent from the options.
    assert_eq!(starlark_option(&result, "//flag:foo"), None, "FAILED");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:758 BuildConfigurationKeyProducerTest.createKey_withNullLabel_resetsProjectScopedFlags
#[test]
fn create_key_with_null_label_resets_project_scoped_flags() {
    let mut t = new_test_case();
    scratch_project_scoped_foo(&t);

    invalidate_packages_without_configs(&mut t);

    // Provide a non-default flag value
    let base_options = create_build_options(&mut t, &["--//flag:foo=foo"]);

    // Fetching with a null label acts as if evaluating a top-level config or
    // an exec transitions headless config. The flag should be aggressively reset to baseline
    // because no project boundary could possibly be validated.
    let result = fetch_ok(&mut t, base_options, None);

    // It should have reset to baseline, meaning //flag:foo is absent.
    assert_eq!(starlark_option(&result, "//flag:foo"), None, "FAILED");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:800 BuildConfigurationKeyProducerTest.checkFinalizeBuildOptions_haveCorrectScopeTypeMap_noScopingApplied
#[test]
fn check_finalize_build_options_have_correct_scope_type_map_no_scoping_applied() {
    let mut t = new_test_case();
    create_starlark_flag_rule(&t);
    t.scratch.file(
        "flag/BUILD",
        &[
            "load(\":def.bzl\", \"basic_flag\")",
            "basic_flag(",
            "    name = \"foo\",",
            "    scope = \"universal\",",
            "    build_setting_default = \"default\",",
            ")",
            "basic_flag(",
            "    name = \"bar\",",
            "    scope = \"universal\",",
            "    build_setting_default = \"default\",",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    let base_options = create_build_options(&mut t, &["--//flag:foo=foo", "--//flag:bar=bar"]);
    let result = fetch_ok(&mut t, base_options, Some(label("//my_project:my_target")));

    // All flags should be universal
    assert_scope_type_map(
        &result,
        &[
            ("//flag:foo", ScopeType::UNIVERSAL),
            ("//flag:bar", ScopeType::UNIVERSAL),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducerTest.java:836 BuildConfigurationKeyProducerTest.errorThrown_disallowedScopeType
#[test]
fn error_thrown_disallowed_scope_type() {
    let mut t = new_test_case();
    create_starlark_flag_rule(&t);
    t.scratch.file(
        "flag/BUILD",
        &[
            "load(\":def.bzl\", \"basic_flag\")",
            "basic_flag(",
            "    name = \"foo\",",
            "    scope = \"Project\",",
            "    build_setting_default = \"default\",",
            ")",
        ],
    );
    invalidate_packages_without_configs(&mut t);

    // Java: assertThrows(AssertionError.class, () -> createBuildOptions(...)), the AssertionError
    // of the fail-fast handler on the reported error.
    // PORT: the harness's fail-fast handler keeps the first error and panics at
    // `check_fail_fast`, called here whether or not the parse returned an error as well; that
    // panic is Java's AssertionError.
    let payload = catch_unwind(AssertUnwindSafe(|| {
        let _ = t.create_build_options(&["--//flag:foo=foo"]);
        t.check_fail_fast();
    }))
    .expect_err("FAILED: expected the fail-fast handler's AssertionError");
    let message = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(
        message.contains(
            "//flag:foo: invalid value in 'scope' attribute: has to be one of 'universal' or \
             'project' instead of 'Project"
        ),
        "FAILED: {message}"
    );
}
