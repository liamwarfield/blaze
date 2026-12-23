//! Port of `src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java`.
//!
//! Tests of `BuildConfigurationKeyMapProducer` (blaze_build_config
//! `build_configuration_key_producer`), driven by `StateMachineEvaluatorForTesting` (blaze_skyframe
//! `state::run_for_testing`) through `ProducerTestCase.executeProducer`
//! (`producer_test_case`).
//!
//! PORT: Java's root directory is `/workspace`; the harness's is `t.root_directory`.

mod producer_test_case;

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_build_config::build_configuration_key_producer::{
    BuildConfigurationKeyErrorSink, BuildConfigurationKeyMapProducer,
    BuildConfigurationKeyMapResultSink,
};
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::{
    Fragment, FragmentClass, FragmentClassInfo, InvalidConfigurationException,
};
use blaze_build_config::fragment_options_class::FragmentOptionsClassInfo;
use blaze_build_config::platform::SharedPlatformValueProvider;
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

/// `BuildConfigurationKeyMapProducerTest.DummyTestOptions.class`: extra options for this test.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:53 BuildConfigurationKeyMapProducerTest.DummyTestOptions
static DUMMY_TEST_OPTIONS: FragmentOptionsClassInfo = FragmentOptionsClassInfo::of::<
    DummyTestOptions,
>(
    "com.google.devtools.build.lib.analysis.producers.BuildConfigurationKeyMapProducerTest$DummyTestOptions",
);

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:53 BuildConfigurationKeyMapProducerTest.DummyTestOptions
options! {
    /// Extra options for this test.
    pub struct DummyTestOptions {
        #[option(
            name = "option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "super secret",
        )]
        pub option: String,

        #[option(
            name = "internal_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "super secret",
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

/// `BuildConfigurationKeyMapProducerTest.DummyTestOptionsFragment.class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:82 BuildConfigurationKeyMapProducerTest.DummyTestOptionsFragment
static DUMMY_TEST_OPTIONS_FRAGMENT: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.analysis.producers.BuildConfigurationKeyMapProducerTest$DummyTestOptionsFragment",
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
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:82 BuildConfigurationKeyMapProducerTest.DummyTestOptionsFragment
#[derive(Debug)]
struct DummyTestOptionsFragment;

impl DummyTestOptionsFragment {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:85 BuildConfigurationKeyMapProducerTest.DummyTestOptionsFragment.<init>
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

/// The test case after Java's `createRuleClassProvider` and the `@Before` method
/// `writePlatforms`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:96 BuildConfigurationKeyMapProducerTest.createRuleClassProvider
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:104 BuildConfigurationKeyMapProducerTest.writePlatforms
fn new_test_case() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&DUMMY_TEST_OPTIONS_FRAGMENT);
    let mut t = new_producer_test_case();
    t.use_rule_class_provider(builder.build());

    t.scratch
        .file("platforms/BUILD", &["platform(name = \"sample\")"]);
    t
}

/// `scratch.file("/workspace/<name>", ...)` (see the PORT note at the top).
fn workspace_file(t: &BuildViewTestCase, name: &str, lines: &[&str]) {
    let path = t.root_directory.get_relative(&PathFragment::create(name));
    t.scratch.file(path.get_path_string(), lines);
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

fn dummy(key: &BuildConfigurationKey) -> &DummyTestOptions {
    key.get_options()
        .get::<DummyTestOptions>()
        .expect("FAILED: DummyTestOptions")
}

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

/// `fetch(options)`: the key of the one option set.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:328 BuildConfigurationKeyMapProducerTest.fetch
fn fetch(
    t: &mut BuildViewTestCase,
    options: Arc<BuildOptions>,
) -> Result<Option<BuildConfigurationKey>, FetchError> {
    let mut result = fetch_map(t, IndexMap::from([("only".to_string(), options)]))?;
    Ok(result.shift_remove("only"))
}

/// `fetch(Map<String, BuildOptions>)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:338 BuildConfigurationKeyMapProducerTest.fetch
fn fetch_map(
    t: &mut BuildViewTestCase,
    options: IndexMap<String, Arc<BuildOptions>>,
) -> Result<IndexMap<String, BuildConfigurationKey>, FetchError> {
    let services = t
        .skyframe_executor()
        .get_analysis_services()
        .cloned()
        .expect("analysis services");
    // PORT: the PLATFORM function the configuration functions use (SkyframeExecutor); the
    // port's producer takes it to recognize an `InvalidPlatformException` (Java catches it by
    // class).
    let platforms: SharedPlatformValueProvider = Arc::new(PlatformFunction::new(services));
    let sink = Rc::new(Sink::default());
    let producer = BuildConfigurationKeyMapProducer::new(
        sink.clone() as Rc<dyn BuildConfigurationKeyMapResultSink>,
        // StateMachine.DONE
        None,
        options,
        None,
        platforms,
    );
    // Ignore the return value: sink will either return a result or re-throw whatever exception it
    // received from the producer.
    let _unused = execute_producer(t, producer);
    sink.options()
}

/// Receiver of the producer's result.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:354 BuildConfigurationKeyMapProducerTest.Sink
#[derive(Default)]
struct Sink {
    options_parsing_exception: RefCell<Option<OptionsParsingException>>,
    platform_mapping_exception: RefCell<Option<String>>,
    invalid_platform_exception: RefCell<Option<SkyError>>,
    build_options_scope_function_exception: RefCell<Option<SkyError>>,
    keys: RefCell<Option<IndexMap<String, BuildConfigurationKey>>>,
}

impl BuildConfigurationKeyErrorSink for Sink {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:362 BuildConfigurationKeyMapProducerTest.Sink.acceptOptionsParsingError
    fn accept_options_parsing_error(&self, e: OptionsParsingException) {
        *self.options_parsing_exception.borrow_mut() = Some(e);
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:367 BuildConfigurationKeyMapProducerTest.Sink.acceptPlatformMappingError
    fn accept_platform_mapping_error(&self, e: String) {
        *self.platform_mapping_exception.borrow_mut() = Some(e);
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:372 BuildConfigurationKeyMapProducerTest.Sink.acceptPlatformFlagsError
    fn accept_platform_flags_error(&self, e: SkyError) {
        *self.invalid_platform_exception.borrow_mut() = Some(e);
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:382 BuildConfigurationKeyMapProducerTest.Sink.acceptBuildOptionsScopeFunctionError
    fn accept_build_options_scope_function_error(&self, e: SkyError) {
        *self.build_options_scope_function_exception.borrow_mut() = Some(e);
    }
}

impl BuildConfigurationKeyMapResultSink for Sink {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:377 BuildConfigurationKeyMapProducerTest.Sink.acceptTransitionedConfigurations
    fn accept_transitioned_configurations(&self, keys: IndexMap<String, BuildConfigurationKey>) {
        *self.keys.borrow_mut() = Some(keys);
    }
}

impl Sink {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:386 BuildConfigurationKeyMapProducerTest.Sink.options
    fn options(&self) -> Result<IndexMap<String, BuildConfigurationKey>, FetchError> {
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
        if let Some(keys) = self.keys.borrow_mut().take() {
            return Ok(keys);
        }
        panic!("IllegalStateException: Value and exception not set");
    }
}

/// `fetch` that must succeed with a key (`assertThat(result).isNotNull()`).
fn fetch_ok(t: &mut BuildViewTestCase, options: Arc<BuildOptions>) -> BuildConfigurationKey {
    match fetch(t, options) {
        Ok(Some(key)) => key,
        Ok(None) => panic!("FAILED: expected not to be null"),
        Err(e) => panic!("FAILED: fetch threw {e:?}"),
    }
}

/// `assertThrows(..., () -> fetch(baseOptions))`: the exception.
fn fetch_err(t: &mut BuildViewTestCase, options: Arc<BuildOptions>) -> FetchError {
    match fetch(t, options) {
        Ok(key) => panic!(
            "FAILED: fetch returned {:?}, expected an exception",
            key.map(|k| k.get_options_checksum().to_string())
        ),
        Err(e) => e,
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:113 BuildConfigurationKeyMapProducerTest.createKey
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
    let result = fetch_ok(&mut t, base_options);

    assert_eq!(dummy(&result).internal_option, "from_cmd", "FAILED");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:124 BuildConfigurationKeyMapProducerTest.createKeys_preservesOrder
#[test]
fn create_keys_preserves_order() {
    let mut t = new_test_case();
    let base_options1 = create_build_options(
        &mut t,
        &["--platforms=//platforms:sample", "--internal_option=first"],
    );
    let base_options2 = create_build_options(
        &mut t,
        &["--platforms=//platforms:sample", "--internal_option=second"],
    );
    let base_options3 = create_build_options(
        &mut t,
        &["--platforms=//platforms:sample", "--internal_option=third"],
    );

    // Use a sorted map implementation to ensure consistent ordering of the input.
    let mut sorted = std::collections::BTreeMap::new();
    sorted.insert("first".to_string(), base_options1);
    sorted.insert("second".to_string(), base_options2);
    sorted.insert("third".to_string(), base_options3);
    let input: IndexMap<String, Arc<BuildOptions>> = sorted.into_iter().collect();
    assert_eq!(
        input.keys().collect::<Vec<_>>(),
        ["first", "second", "third"],
        "FAILED"
    );
    let result = match fetch_map(&mut t, input) {
        Ok(result) => result,
        Err(e) => panic!("FAILED: fetch threw {e:?}"),
    };

    assert_eq!(
        result.keys().collect::<Vec<_>>(),
        ["first", "second", "third"],
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:147 BuildConfigurationKeyMapProducerTest.createKey_platformMapping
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
    let result = fetch_ok(&mut t, base_options);

    assert_eq!(
        dummy(&result).internal_option,
        "from_mapping_changed",
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:167 BuildConfigurationKeyMapProducerTest.createKey_platformMapping_invalidFile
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

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:181 BuildConfigurationKeyMapProducerTest.createKey_platformMapping_invalidOption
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

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:198 BuildConfigurationKeyMapProducerTest.createKey_platformFlags
#[test]
fn create_key_platform_flags() {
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
    let result = fetch_ok(&mut t, base_options);

    assert_eq!(dummy(&result).internal_option, "from_platform", "FAILED");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:220 BuildConfigurationKeyMapProducerTest.createKey_platformFlags_override
#[test]
fn create_key_platform_flags_override() {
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
    let result = fetch_ok(&mut t, base_options);

    assert_eq!(dummy(&result).option, "from_platform", "FAILED");
}

// Re-enable this once merging repeatable flags works properly.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:244 BuildConfigurationKeyMapProducerTest.createKey_platformFlags_accumulate
#[test]
#[ignore = "@Ignore in Java at the pin: https://github.com/bazelbuild/bazel/issues/22453"]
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
    let result = fetch_ok(&mut t, base_options);

    assert_eq!(
        dummy(&result).accumulating,
        ["from_cli", "from_platform"],
        "FAILED"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:268 BuildConfigurationKeyMapProducerTest.createKey_platformFlags_invalidPlatform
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

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:281 BuildConfigurationKeyMapProducerTest.createKey_platformFlags_invalidOption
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

    t.use_configuration(&["--platforms=//platforms:sample"]);
    let base_options = create_build_options(&mut t, &["--platforms=//platforms:sample"]);
    let e = fetch_err(&mut t, base_options);
    assert!(
        matches!(e, FetchError::OptionsParsing(_)),
        "FAILED: expected OptionsParsingException, got {e:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducerTest.java:300 BuildConfigurationKeyMapProducerTest.createKey_platformFlags_overridesMapping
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
    let result = fetch_ok(&mut t, base_options);

    assert_eq!(dummy(&result).internal_option, "from_platform", "FAILED");
}
