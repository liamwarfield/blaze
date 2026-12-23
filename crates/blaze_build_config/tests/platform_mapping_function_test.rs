//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java`.
//!
//! Unit tests for `PlatformMappingFunction` (blaze_build_config `compute_platform_mapping`); the
//! parsing tests are in blaze_sky_analysis `platform_mapping_function_parser_test.rs`.
//!
//! PORT: the harness has no public `createBuildOptions` (Java
//! `skyframeExecutor.createBuildOptionsForTesting(reporter, args)`); the options of `args` are
//! parsed the way blaze_sky_top's flag_set_function_test does: `useConfiguration(args)`, then the
//! build options of that configuration.
//!
//! PORT: `scratch.setWorkingDir("/other/package/path")`: the harness's scratch writes to the real
//! file system, so the other package path is `<test directory>/other/package/path`, beside the
//! workspace, instead of a directory at the file system's root.

use std::any::Any;
use std::sync::Arc;

use blaze_build_config::build_options::{BuildOptions, StarlarkOptionValue};
use blaze_build_config::fragment::{
    Fragment, FragmentClass, FragmentClassInfo, InvalidConfigurationException,
};
use blaze_build_config::fragment_options_class::FragmentOptionsClassInfo;
use blaze_build_config::skyframe::{PlatformMappingSkyKey, PlatformMappingValue};
use blaze_cmdline::Label;
use blaze_optdefs::fragment::FragmentOptions;
use blaze_optdefs::fragment::platform_mapping_key::PlatformMappingKey;
use blaze_optdefs::fragment::platform_options::PlatformOptions;
use blaze_options::{CommaSeparatedOptionListConverter, options};
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_sky_top::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
};
use blaze_skyframe::SkyKey;
use blaze_vfs::{Path, PathFragment};

const PLATFORM1: &str = "//platforms:one";

/// What stands for Java's `hasCauseThat().isInstanceOf(...)`: the port's PlatformMappingException
/// keeps only its message, which is the cause's `toString()` (`super(cause)`), so the cause's
/// class is the message's prefix.
const MISSING_INPUT_FILE_EXCEPTION: &str =
    "com.google.devtools.build.lib.actions.MissingInputFileException: ";
const PLATFORM_MAPPING_PARSING_EXCEPTION: &str =
    "com.google.devtools.build.lib.skyframe.config.PlatformMappingParsingException: ";

/// `PlatformMappingFunctionTest.DummyTestOptions.class`: extra options for this test.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java:56 PlatformMappingFunctionTest.DummyTestOptions
static DUMMY_TEST_OPTIONS: FragmentOptionsClassInfo = FragmentOptionsClassInfo::of::<
    DummyTestOptions,
>(
    "com.google.devtools.build.lib.skyframe.config.PlatformMappingFunctionTest$DummyTestOptions",
);

// Java: src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java:56 PlatformMappingFunctionTest.DummyTestOptions
options! {
    /// Extra options for this test.
    pub struct DummyTestOptions {
        #[option(
            name = "str_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "defVal",
        )]
        pub str_option: String,

        #[option(
            name = "internal_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "super secret",
            metadata_tags = [INTERNAL],
        )]
        pub internal_option: String,

        #[option(
            name = "list",
            converter = CommaSeparatedOptionListConverter,
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "null",
        )]
        pub list: Option<Vec<String>>,
    }
}

impl FragmentOptions for DummyTestOptions {}

/// `PlatformMappingFunctionTest.DummyTestOptionsFragment.class`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java:85 PlatformMappingFunctionTest.DummyTestOptionsFragment
static DUMMY_TEST_OPTIONS_FRAGMENT: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.skyframe.config.PlatformMappingFunctionTest$DummyTestOptionsFragment",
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

/// Test fragment. Java keeps the `BuildOptions` only for a getter that AutoCodec needs (Java's
/// own comment); no test reads it, so this holds nothing.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java:85 PlatformMappingFunctionTest.DummyTestOptionsFragment
#[derive(Debug)]
struct DummyTestOptionsFragment;

impl DummyTestOptionsFragment {
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java:88 PlatformMappingFunctionTest.DummyTestOptionsFragment.<init>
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

/// The test case with Java's `createRuleClassProvider`: the standard test rules and the fragment.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java:99 PlatformMappingFunctionTest.createRuleClassProvider
fn new_test_case() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    // Needed to properly initialize skyframe.
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&DUMMY_TEST_OPTIONS_FRAGMENT);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

fn label(s: &str) -> Label {
    Label::parse_canonical_unchecked(s)
}

/// `<test directory>/other/package/path` (see the PORT note at the top).
fn other_package_path(t: &BuildViewTestCase) -> Path {
    t.root_directory
        .get_parent_directory()
        .expect("the workspace has a parent")
        .get_relative(&PathFragment::create("other/package/path"))
}

/// A file under the other package path (Java: after `scratch.setWorkingDir`).
fn other_file(t: &BuildViewTestCase, name: &str, lines: &[&str]) {
    let path = other_package_path(t).get_relative(&PathFragment::create(name));
    t.scratch.file(path.get_path_string(), lines);
}

/// `createBuildOptions(args)` (see the PORT note at the top). The stand-in builds a configuration
/// of `args`, which Java's method does not; the tests that use it are ignored until the harness's
/// `createBuildOptions` is public.
fn create_build_options(t: &mut BuildViewTestCase, args: &[&str]) -> Arc<BuildOptions> {
    t.use_configuration(args);
    t.get_build_options()
}

/// `executeFunction(key)`: the value, or the message of the PlatformMappingException.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java:553 PlatformMappingFunctionTest.executeFunction
fn execute_function(
    t: &mut BuildViewTestCase,
    key: PlatformMappingKey,
) -> Result<Arc<PlatformMappingValue>, String> {
    let key = PlatformMappingSkyKey(key);
    let result = t.evaluate(&[SkyKey::new(key.clone())], false);
    if result.has_error() {
        let error = result
            .get_error(&SkyKey::new(key))
            .expect("an error for the key");
        return Err(error
            .get_exception()
            .expect("an exception, not a cycle")
            .to_string());
    }
    Ok(result.get(&key).expect("a value"))
}

fn explicitly_set(path: &str) -> PlatformMappingKey {
    PlatformMappingKey::create_explicitly_set(PathFragment::create(path))
}

fn map(value: &PlatformMappingValue, options: &BuildOptions) -> Arc<BuildOptions> {
    value.map(options).expect("mapped").get_options().clone()
}

fn dummy(options: &BuildOptions) -> &DummyTestOptions {
    options.get::<DummyTestOptions>().expect("DummyTestOptions")
}

fn platforms(options: &BuildOptions) -> Vec<Label> {
    options
        .get::<PlatformOptions>()
        .expect("PlatformOptions")
        .platforms
        .iter()
        .map(|l| l.0.clone())
        .collect()
}

const STR_OPTION_ONE: [&str; 3] = ["platforms:", "  //platforms:one", "    --str_option=one"];

#[test]
fn invalid_mapping_file_does_not_exist_custom_location() {
    let mut t = new_test_case();
    let message = execute_function(&mut t, explicitly_set("random_location")).unwrap_err();
    // hasCauseThat().isInstanceOf(MissingInputFileException.class): the message's prefix.
    assert!(
        message.starts_with(MISSING_INPUT_FILE_EXCEPTION),
        "{message}"
    );
    assert!(message.contains("random_location"), "{message}");
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn invalid_mapping_file_does_not_exist_default_location() {
    let mut t = new_test_case();
    let value = execute_function(&mut t, PlatformMappingKey::default_key()).unwrap();

    let options = create_build_options(&mut t, &[]);
    let mapped = map(&value, &options);

    assert_eq!(
        platforms(&mapped),
        [label("@bazel_tools//tools:host_platform")]
    );
}

#[test]
fn invalid_mapping_file_is_directory() {
    let mut t = new_test_case();
    t.scratch.dir("somedir");

    let message = execute_function(&mut t, explicitly_set("somedir")).unwrap_err();
    // hasCauseThat().isInstanceOf(MissingInputFileException.class): the message's prefix.
    assert!(
        message.starts_with(MISSING_INPUT_FILE_EXCEPTION),
        "{message}"
    );
    assert!(message.contains("somedir"), "{message}");
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn map_from_platform() {
    let mut t = new_test_case();
    t.scratch.file("my_mapping_file", &STR_OPTION_ONE);

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(&mut t, &["--platforms=//platforms:one"]);

    let mapped = map(&value, &modified_options);

    assert_eq!(dummy(&mapped).str_option, "one");
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn map_from_platform_from_alternate_package_path() {
    let mut t = new_test_case();
    let module = t.scratch.read_file("MODULE.bazel");
    let module_path = other_package_path(&t).get_relative(&PathFragment::create("MODULE.bazel"));
    t.scratch
        .file_bytes(module_path.get_path_string(), module.as_bytes());
    let package_path = format!(
        "--package_path={}",
        other_package_path(&t).get_path_string()
    );
    t.set_package_options(&[&package_path]);
    other_file(&t, "my_mapping_file", &STR_OPTION_ONE);

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(&mut t, &["--platforms=//platforms:one"]);

    let mapped = map(&value, &modified_options);

    assert_eq!(dummy(&mapped).str_option, "one");
}

#[test]
fn map_from_platform_no_workspace() {
    // --package_path is not relevant for Bazel and difficult to get to work correctly with
    // WORKSPACE suffixes in tests. Java returns here when `analysisMock.isThisBazel()`, which
    // holds for Blaze's mock (it is Bazel's); the rest of the Java test never runs.
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn multiple_package_paths() {
    let mut t = new_test_case();
    other_file(&t, "my_mapping_file", &STR_OPTION_ONE);
    let package_path = format!(
        "--package_path=%workspace%:{}",
        other_package_path(&t).get_path_string()
    );
    t.set_package_options(&[&package_path]);

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(&mut t, &["--platforms=//platforms:one"]);

    let mapped = map(&value, &modified_options);

    assert_eq!(dummy(&mapped).str_option, "one");
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn multiple_package_paths_first_wins() {
    let mut t = new_test_case();
    t.scratch.file("my_mapping_file", &STR_OPTION_ONE);
    other_file(
        &t,
        "my_mapping_file",
        &["platforms:", "  //platforms:one", "    --str_option=two"],
    );
    let package_path = format!(
        "--package_path=%workspace%:{}",
        other_package_path(&t).get_path_string()
    );
    t.set_package_options(&[&package_path]);

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(&mut t, &["--platforms=//platforms:one"]);

    let mapped = map(&value, &modified_options);

    assert_eq!(dummy(&mapped).str_option, "one");
}

// Internal flags (OptionMetadataTag.INTERNAL) cannot be set from the command-line, but
// platform mapping needs to access them.
#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn map_from_platform_internal_option() {
    let mut t = new_test_case();
    t.scratch.file(
        "my_mapping_file",
        &[
            "platforms:",
            "  //platforms:one",
            "    --internal_option=something_new",
        ],
    );

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(&mut t, &["--platforms=//platforms:one"]);

    let mapped = map(&value, &modified_options);

    assert_eq!(dummy(&mapped).internal_option, "something_new");
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn map_from_platform_starlark_flag() {
    let mut t = new_test_case();
    write_starlark_flag(&t);
    t.scratch.file(
        "my_mapping_file",
        &[
            "platforms:",
            "  //platforms:one",
            "    --//flag:my_string_flag=mapped_value",
        ],
    );

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(&mut t, &["--platforms=//platforms:one"]);

    let mapped = map(&value, &modified_options);

    let starlark_options: Vec<(Label, StarlarkOptionValue)> = mapped
        .get_starlark_options()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(
        starlark_options,
        [(
            label("//flag:my_string_flag"),
            StarlarkOptionValue::Str("mapped_value".to_owned())
        )]
    );
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn map_from_platform_list_flag_overrides_config() {
    let mut t = new_test_case();
    t.scratch.file(
        "my_mapping_file",
        &["platforms:", "  //platforms:one", "    --list=from_mapping"],
    );

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(
        &mut t,
        &["--platforms=//platforms:one", "--list=from_config"],
    );

    let mapped = map(&value, &modified_options);

    // The mapping should completely replace the list, because it is not accumulating.
    assert_eq!(dummy(&mapped).list, Some(vec!["from_mapping".to_owned()]));
}

#[test]
fn map_from_platform_bad_starlark_flag() {
    let mut t = new_test_case();
    t.scratch.file("test/BUILD", &[]); // Set up a valid package but invalid flag.
    t.scratch.file(
        "my_mapping_file",
        &[
            "platforms:",
            "  //platforms:one",
            "    --//test:this_flag_doesnt_exist=mapped_value",
        ],
    );

    let message = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap_err();
    // hasCauseThat().isInstanceOf(PlatformMappingParsingException.class): the message's prefix.
    assert!(
        message.starts_with(PLATFORM_MAPPING_PARSING_EXCEPTION),
        "{message}"
    );
    assert!(
        message.contains("Failed to load //test:this_flag_doesnt_exist"),
        "{message}"
    );
}

#[test]
fn platform_transition_with_starlark_flag_mapping() {
    let mut t = new_test_case();
    write_starlark_flag(&t);

    // Define a custom platform and mapping from that platform to the flag:
    t.scratch.file(
        "test/platforms/BUILD",
        &["platform(", "    name = \"my_platform\",", ")"],
    );
    t.scratch.file(
        "my_mapping_file",
        &[
            "platforms:",
            "  //test/platforms:my_platform",
            "    --//flag:my_string_flag=platform-mapped value",
        ],
    );

    // Define a rule that platform-transitions its deps:
    t.scratch.overwrite_file(
        "tools/allowlists/function_transition_allowlist/BUILD",
        &[
            "package_group(",
            "    name = \"function_transition_allowlist\",",
            "    packages = [",
            "        \"//test/...\",",
            "    ],",
            ")",
        ],
    );
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[
            "def transition_func(settings, attr):",
            "    return {\"//command_line_option:platforms\": \"//test/platforms:my_platform\"}",
            "",
            "my_transition = transition(",
            "    implementation = transition_func,",
            "    inputs = [],",
            "    outputs = [\"//command_line_option:platforms\"],",
            ")",
            "transition_rule = rule(",
            "    implementation = lambda ctx: [],",
            "    attrs = {",
            "        \"dep\": attr.label(cfg = my_transition),",
            "    },",
            ")",
        ],
    );
    t.scratch.file("test/starlark/BUILD", &[]);

    // Define a target to build and its dep:
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test/starlark:rules.bzl\", \"transition_rule\")",
            "",
            "transition_rule(",
            "    name = \"main\",",
            "    dep = \":dep\",",
            ")",
            "",
            "transition_rule(name = \"dep\")",
        ],
    );

    // Set the Starlark flag explicitly. Otherwise it won't show up at all in the top-level
    // config's getOptions().getStarlarkOptions() map.
    t.use_configuration(&[
        "--//flag:my_string_flag=top-level value",
        "--platform_mappings=my_mapping_file",
    ]);
    let main = t.get_configured_target("//test:main").expect("//test:main");
    let dep = t
        .get_direct_prerequisite(&main, "//test:dep")
        .expect("//test:dep");

    let flag = label("//flag:my_string_flag");
    let main_configuration = t.get_configuration(&main).expect("a configuration");
    assert_eq!(
        main_configuration
            .get_options()
            .get_starlark_options()
            .get(&flag),
        Some(&StarlarkOptionValue::Str("top-level value".to_owned()))
    );
    let dep_configuration = t.get_configuration(&dep).expect("a configuration");
    assert_eq!(
        dep_configuration
            .get_options()
            .get_starlark_options()
            .get(&flag),
        Some(&StarlarkOptionValue::Str(
            "platform-mapped value".to_owned()
        ))
    );
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn map_from_flag() {
    let mut t = new_test_case();
    t.scratch.file(
        "my_mapping_file",
        &["flags:", "  --str_option=one", "      //platforms:one"],
    );

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(&mut t, &["--str_option=one"]);

    let mapped = map(&value, &modified_options);

    assert_eq!(platforms(&mapped), [label(PLATFORM1)]);
}

#[test]
#[ignore = "needs BuildViewTestCase.createBuildOptions (BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in blaze_sky_top build_view_test_case.rs:1980; the stand-in useConfiguration builds a top-level configuration, which Java does not (it fails on the unloaded //platforms:one, or the options come back already mapped)"]
fn map_from_flag_starlark_flag() {
    let mut t = new_test_case();
    write_starlark_flag(&t);
    t.scratch.file(
        "my_mapping_file",
        &[
            "flags:",
            "  --//flag:my_string_flag=mapped_value",
            "    //platforms:one",
        ],
    );

    let value = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap();

    let modified_options = create_build_options(&mut t, &["--//flag:my_string_flag=mapped_value"]);

    let mapped = map(&value, &modified_options);

    assert_eq!(platforms(&mapped), [label(PLATFORM1)]);
}

#[test]
fn map_from_flag_bad_starlark_flag() {
    let mut t = new_test_case();
    t.scratch.file("test/BUILD", &[]); // Set up a valid package but invalid flag.
    t.scratch.file(
        "my_mapping_file",
        &[
            "flags:",
            "  --//test:this_flag_doesnt_exist=mapped_value",
            "    //platforms:one",
        ],
    );

    let message = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap_err();
    // hasCauseThat().isInstanceOf(PlatformMappingParsingException.class): the message's prefix.
    assert!(
        message.starts_with(PLATFORM_MAPPING_PARSING_EXCEPTION),
        "{message}"
    );
    assert!(
        message.contains("Failed to load //test:this_flag_doesnt_exist"),
        "{message}"
    );
}

#[test]
fn mapping_syntax_error() {
    let mut t = new_test_case();
    t.scratch.file("test/BUILD", &[]);
    t.scratch.file(
        "my_mapping_file",
        &[
            "platforms:",
            "  //platforms:one",
            "    --str_option=k8",
            "  # Duplicate platform label",
            "  //platforms:one",
            "    --str_option=arm",
        ],
    );

    let message = execute_function(&mut t, explicitly_set("my_mapping_file")).unwrap_err();
    // hasCauseThat().isInstanceOf(PlatformMappingParsingException.class): the message's prefix.
    assert!(
        message.starts_with(PLATFORM_MAPPING_PARSING_EXCEPTION),
        "{message}"
    );
    assert!(
        message.contains("Got duplicate platform entries"),
        "{message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/config/PlatformMappingFunctionTest.java:529 PlatformMappingFunctionTest.writeStarlarkFlag
fn write_starlark_flag(t: &BuildViewTestCase) {
    t.scratch.file(
        "flag/build_setting.bzl",
        &[
            "def _impl(ctx):",
            "    return []",
            "",
            "string_flag = rule(",
            "    implementation = _impl,",
            "    build_setting = config.string(flag = True),",
            ")",
        ],
    );
    t.scratch.file(
        "flag/BUILD",
        &[
            "load(\"//flag:build_setting.bzl\", \"string_flag\")",
            "",
            "string_flag(",
            "    name = \"my_string_flag\",",
            "    build_setting_default = \"default value\",",
            ")",
        ],
    );
}
