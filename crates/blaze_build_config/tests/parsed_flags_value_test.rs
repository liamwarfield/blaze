//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/config/ParsedFlagsValueTest.java`.
//!
//! The Java test's options classes are declared below: its own `DummyTestOptions`
//! (`BUILD_CONFIG_OPTIONS`) and `BuildOptionsTest.SecondDummyTestOptions` (a copy of that class,
//! which the Java test borrows from BuildOptionsTest).

use blaze_build_config::build_options::{BuildOptions, ScopeType, StarlarkOptionValue};
use blaze_build_config::fragment_options_class::FragmentOptionsClass;
use blaze_build_config::parsed_flags::{NativeAndStarlarkFlags, ParsedFlagsValue};
use blaze_cmdline::Label;

/// `BUILD_CONFIG_OPTIONS`: the Java test's own `DummyTestOptions`.
fn build_config_options() -> Vec<FragmentOptionsClass> {
    dummy_options()
}

fn str_value(s: &str) -> StarlarkOptionValue {
    StarlarkOptionValue::from_option_value(&blaze_options::Value::new(s.to_string()))
}

fn map<M: FromIterator<(String, StarlarkOptionValue)>>(entries: &[(&str, &str)]) -> M {
    entries
        .iter()
        .map(|(k, v)| (k.to_string(), str_value(v)))
        .collect()
}

fn flags(
    native_flags: &[&str],
    starlark_flags: &[(&str, &str)],
    starlark_flag_defaults: &[(&str, &str)],
) -> NativeAndStarlarkFlags {
    NativeAndStarlarkFlags {
        native_flags: native_flags.iter().map(|s| s.to_string()).collect(),
        starlark_flags: map(starlark_flags),
        starlark_flag_defaults: map(starlark_flag_defaults),
        options_classes: build_config_options(),
        ..NativeAndStarlarkFlags::default()
    }
}

fn label(s: &str) -> Label {
    Label::parse_canonical_unchecked(s)
}

fn starlark(options: &BuildOptions, flag: &str) -> Option<String> {
    options
        .get_starlark_options()
        .get(&label(flag))
        .map(|v| v.java_to_string())
}

#[test]
#[should_panic]
fn merge_with_illegal_starlark_label() {
    let original = BuildOptions::of_args(&build_config_options(), &[]).unwrap();

    let flags = flags(&[], &[("@@@", "hello")], &[]);
    let parsed_flags_value = ParsedFlagsValue::parse_and_create(flags).unwrap();

    // BuildOptions, unlike OptionsParser, uses a Label for the key, so this is the only code path
    // that validates that a starlark flag is actually a Label.
    let _ = parsed_flags_value.merge_with(&original);
}

fn original_with(entries: &[(&str, &str, Option<ScopeType>)]) -> BuildOptions {
    let mut builder = BuildOptions::of_args(&build_config_options(), &[])
        .unwrap()
        .to_builder();
    for (flag, value, scope) in entries {
        builder.add_starlark_option(label(flag), str_value(value));
        if let Some(scope) = scope {
            builder.add_scope_type(label(flag), *scope);
        }
    }
    builder.build()
}

#[test]
fn merge_with_starlark() {
    let original = original_with(&[("//custom:flag", "direct", None)]);

    let flags = flags(
        &[],
        &[("//custom:flag", "override")],
        &[("//custom:flag", "default")],
    );
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    // Check the modified values.
    assert_eq!(
        starlark(&modified, "//custom:flag").as_deref(),
        Some("override")
    );
}

#[test]
fn merge_with_starlark_reset_to_default() {
    let original = original_with(&[("//custom:flag", "direct", None)]);

    let flags = flags(
        &[],
        &[("//custom:flag", "default")],
        &[("//custom:flag", "default")],
    );
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    // The Starlark flag should not be present since it was reset to the default value
    assert_eq!(starlark(&modified, "//custom:flag"), None);
}

#[test]
fn merge_with_starlark_reset_to_default_removes_scope() {
    // Regression test: when a starlark flag is reset to its default value, the scope entry
    // should also be removed.
    let flag_label = label("//custom:flag");
    let original = original_with(&[("//custom:flag", "non_default", Some(ScopeType::DEFAULT))]);

    let mut flags = flags(
        &[],
        &[("//custom:flag", "default")],
        &[("//custom:flag", "default")],
    );
    flags
        .scopes_attributes
        .insert("//custom:flag".to_string(), "project".to_string());
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    // The flag should be removed (at default).
    assert!(!modified.get_starlark_options().contains_key(&flag_label));
    // The scope should also be removed - not leaked from the source.
    assert!(!modified.get_scope_type_map().contains_key(&flag_label));
}

#[test]
fn merge_with_scope_preserved_for_retained_flag() {
    // Verifies that scopes already present in the source are preserved through mergeWith when
    // the flag is not removed.
    let flag_label = label("//custom:flag");
    let original = original_with(&[("//custom:flag", "original_value", Some(ScopeType::TARGET))]);

    // mergeWith with no starlark flags - original flags should be untouched.
    let flags = flags(&[], &[], &[]);
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    assert_eq!(
        starlark(&modified, "//custom:flag").as_deref(),
        Some("original_value")
    );
    assert_eq!(
        modified.get_scope_type_map().get(&flag_label),
        Some(&ScopeType::TARGET)
    );
}

#[test]
fn merge_with_scope_preserved_for_new_flag() {
    // When mergeWith introduces a new starlark flag that already has a scope in the source, the
    // scope should be preserved in the result.
    let original = original_with(&[
        ("//custom:existing", "val", Some(ScopeType::TARGET)),
        (
            "//custom:new_flag",
            "source_val",
            Some(ScopeType::UNIVERSAL),
        ),
    ]);

    let flags = flags(
        &[],
        &[("//custom:new_flag", "new_val")],
        &[("//custom:new_flag", "default")],
    );
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    assert_eq!(
        starlark(&modified, "//custom:new_flag").as_deref(),
        Some("new_val")
    );
    // Both flags' scopes should be preserved.
    assert_eq!(
        modified
            .get_scope_type_map()
            .get(&label("//custom:new_flag")),
        Some(&ScopeType::UNIVERSAL)
    );
    assert_eq!(
        modified
            .get_scope_type_map()
            .get(&label("//custom:existing")),
        Some(&ScopeType::TARGET)
    );
}

#[test]
fn merge_with_new_flag_not_in_source() {
    // A flag not present in the source config is added by the merged flags, together with the
    // scope from its parsed scope attribute.
    let original = original_with(&[("//custom:existing", "val", Some(ScopeType::TARGET))]);

    let mut flags = flags(
        &[],
        &[("//custom:new_flag", "new_val")],
        &[("//custom:new_flag", "default")],
    );
    flags
        .scopes_attributes
        .insert("//custom:new_flag".to_string(), "project".to_string());
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    // New flag should be present with the merged value and the scope from its parsed scope
    // attribute.
    assert_eq!(
        starlark(&modified, "//custom:new_flag").as_deref(),
        Some("new_val")
    );
    assert_eq!(
        modified
            .get_scope_type_map()
            .get(&label("//custom:new_flag")),
        Some(&ScopeType::PROJECT)
    );
    // Existing flag and its scope should be unaffected.
    assert_eq!(
        starlark(&modified, "//custom:existing").as_deref(),
        Some("val")
    );
    assert_eq!(
        modified
            .get_scope_type_map()
            .get(&label("//custom:existing")),
        Some(&ScopeType::TARGET)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/config/ParsedFlagsValueTest.java:42 (test) ParsedFlagsValueTest.DummyTestOptions
blaze_options::options! {
    /// `ParsedFlagsValueTest.DummyTestOptions`.
    pub struct DummyTestOptions {
        #[option(
            name = "str_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "defVal",
        )]
        pub str_option: String,

        #[option(
            name = "another_str_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "defVal",
        )]
        pub another_str_option: String,

        #[option(
            name = "bool_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "false",
        )]
        pub bool_option: bool,

        #[option(
            name = "list_option",
            converter = blaze_options::CommaSeparatedOptionListConverter,
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "null",
        )]
        pub list_option: Option<Vec<String>>,

        #[option(
            name = "null_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "null",
        )]
        pub null_option: Option<String>,

        #[option(
            name = "accumulating_option",
            allow_multiple = true,
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "null",
        )]
        pub accumulating_option: Vec<String>,

        #[option(
            name = "dummy_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "internal_default",
            implicit_requirements = ["--implicit_option=set_implicitly"],
        )]
        pub dummy_option: String,

        #[option(
            name = "implicit_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "implicit_default",
        )]
        pub implicit_option: String,
    }
}

impl blaze_optdefs::fragment::FragmentOptions for DummyTestOptions {}

static DUMMY_TEST_OPTIONS: blaze_build_config::fragment_options_class::FragmentOptionsClassInfo =
    blaze_build_config::fragment_options_class::FragmentOptionsClassInfo::of::<DummyTestOptions>(
        "com.google.devtools.build.lib.skyframe.config.ParsedFlagsValueTest$DummyTestOptions",
    );

/// `BUILD_CONFIG_OPTIONS` of the Java test (its own DummyTestOptions).
fn dummy_options() -> Vec<FragmentOptionsClass> {
    vec![&DUMMY_TEST_OPTIONS]
}

/// `modified.get(DummyTestOptions.class)` (a class handle: the test class is not in the product
/// registry that `get::<T>` reads).
fn dummy(options: &BuildOptions) -> &DummyTestOptions {
    options
        .get_dyn(&DUMMY_TEST_OPTIONS)
        .and_then(|o| o.as_any().downcast_ref::<DummyTestOptions>())
        .expect("DummyTestOptions")
}

fn dummy_flags(native_flags: &[&str]) -> NativeAndStarlarkFlags {
    NativeAndStarlarkFlags {
        native_flags: native_flags.iter().map(|s| s.to_string()).collect(),
        options_classes: dummy_options(),
        ..NativeAndStarlarkFlags::default()
    }
}

// Java: ParsedFlagsValueTest.mergeWith_multiValueOption_nonAccumulating
#[test]
fn merge_with_multi_value_option_non_accumulating() {
    let original = BuildOptions::of_args(&dummy_options(), &["--list_option=baz,quux"]).unwrap();

    let parsed_flags =
        ParsedFlagsValue::parse_and_create(dummy_flags(&["--list_option=foo,bar"])).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    // Because this flag does not allow multiple values the list simply overwrites the previous
    // value.
    assert_eq!(
        dummy(&modified).list_option,
        Some(vec!["foo".to_owned(), "bar".to_owned()])
    );
}

// Java: ParsedFlagsValueTest.mergeWith_implicitOption
#[test]
fn merge_with_implicit_option() {
    let original = BuildOptions::of_args(&dummy_options(), &[]).unwrap();

    let parsed_flags =
        ParsedFlagsValue::parse_and_create(dummy_flags(&["--dummy_option=direct"])).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    assert_eq!(dummy(&modified).dummy_option, "direct");
    assert_eq!(dummy(&modified).implicit_option, "set_implicitly");
}

// Java: ParsedFlagsValueTest.parse
#[test]
fn parse() {
    let flags = flags(
        &["--str_option=bar", "--nobool_option"],
        &[("//custom:flag", "hello")],
        &[("//custom:flag", "default")],
    );

    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let result = parsed_flags.parsing_result();
    let dummy_test_options = result
        .get_options_dyn(DUMMY_TEST_OPTIONS.options_class())
        .expect("DummyTestOptions");
    let dummy_test_options = dummy_test_options
        .as_any()
        .downcast_ref::<DummyTestOptions>()
        .unwrap();
    assert_eq!(dummy_test_options.str_option, "bar");
    assert!(!dummy_test_options.bool_option);
    assert_eq!(
        result
            .get_starlark_options()
            .get("//custom:flag")
            .map(|v| StarlarkOptionValue::from_option_value(v).java_to_string()),
        Some("hello".to_string())
    );
}

// Java: ParsedFlagsValueTest.mergeWith
#[test]
fn merge_with() {
    let original = BuildOptions::of_args(
        &build_config_options(),
        &["--str_option=foo", "--bool_option"],
    )
    .unwrap();

    let flags = flags(
        &["--str_option=bar", "--nobool_option"],
        &[("//custom:flag", "hello")],
        &[("//custom:flag", "default")],
    );
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    // Ensure the original wasn't modified.
    assert_ne!(dummy(&original), dummy(&modified));

    // Check the modified values.
    assert_eq!(dummy(&modified).str_option, "bar");
    assert!(!dummy(&modified).bool_option);
    assert_eq!(
        starlark(&modified, "//custom:flag").as_deref(),
        Some("hello")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionsTest.java:116 (test) BuildOptionsTest.SecondDummyTestOptions
blaze_options::options! {
    /// `BuildOptionsTest.SecondDummyTestOptions` (the Java test uses BuildOptionsTest's class).
    pub struct SecondDummyTestOptions {
        #[option(
            name = "second_str_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "defVal",
        )]
        pub str_option: String,
    }
}

impl blaze_optdefs::fragment::FragmentOptions for SecondDummyTestOptions {}

static SECOND_DUMMY_TEST_OPTIONS:
    blaze_build_config::fragment_options_class::FragmentOptionsClassInfo =
    blaze_build_config::fragment_options_class::FragmentOptionsClassInfo::of::<
        SecondDummyTestOptions,
    >("com.google.devtools.build.lib.analysis.config.BuildOptionsTest$SecondDummyTestOptions");

// Java: ParsedFlagsValueTest.mergeWith_unknownNativeFragment
#[test]
fn merge_with_unknown_native_fragment() {
    // Only use the basic flags.
    let original = BuildOptions::of_args(&build_config_options(), &[]).unwrap();

    // Add another fragment with different flags.
    let mut flags = flags(&["--second_str_option=bar"], &[], &[]);
    flags.options_classes = vec![&DUMMY_TEST_OPTIONS, &SECOND_DUMMY_TEST_OPTIONS];
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    // The native flags that are unknown to the original options should not be present.
    let modified = parsed_flags.merge_with(&original).get_options().clone();
    assert!(!modified.contains(&SECOND_DUMMY_TEST_OPTIONS));
}

// Java: ParsedFlagsValueTest.mergeWith_accumulating
#[test]
fn merge_with_accumulating() {
    let original = BuildOptions::of_args(&build_config_options(), &[]).unwrap();

    let flags = flags(
        &["--accumulating_option=foo", "--accumulating_option=bar"],
        &[],
        &[],
    );
    let parsed_flags = ParsedFlagsValue::parse_and_create(flags).unwrap();

    let modified = parsed_flags.merge_with(&original).get_options().clone();

    assert_eq!(
        dummy(&modified).accumulating_option,
        vec!["foo".to_string(), "bar".to_string()]
    );
}

/// `ParsedFlagsValue.toString` and the AutoValue `NativeAndStarlarkFlags.toString` (no Java test
/// covers them). Expected text: the oracle's `dump --skyframe=value`, the PARSED_FLAGS value of a
/// platform with `flags = ["--compilation_mode=dbg", "--//pfv:sg=y", "--//pfv:sf=x"]`
/// (`ws-oracle/pfv`); the identity hash after `OptionsParser@` is a stand-in (any hex digits).
#[test]
fn to_string_is_javas_form() {
    use blaze_cmdline::RepositoryMapping;
    use blaze_cmdline::repository_name::{MAIN, RepositoryName};
    let flags = NativeAndStarlarkFlags {
        native_flags: vec!["--compilation_mode=dbg".to_owned()],
        starlark_flags: map(&[("//pfv:sf", "x"), ("//pfv:sg", "y")]),
        scopes_attributes: [("//pfv:sf", "DEFAULT"), ("//pfv:sg", "DEFAULT")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        // Insertion order: the order the parser met the flags.
        starlark_flag_defaults: map(&[("//pfv:sg", "e"), ("//pfv:sf", "d")]),
        options_classes:
            blaze_build_config::fragment_options_class::all_known_fragment_options_classes(),
        repo_mapping: Some(RepositoryMapping::create(
            [
                ("", MAIN.clone()),
                ("rules_cc", RepositoryName::create_unvalidated("rules_cc+")),
                (
                    "rules_java",
                    RepositoryName::create_unvalidated("rules_java+"),
                ),
                (
                    "bazel_tools",
                    RepositoryName::create_unvalidated("bazel_tools"),
                ),
            ],
            MAIN.clone(),
        )),
    };
    let value = ParsedFlagsValue::parse_and_create(flags).expect("parses");
    let text = format!("{value:?}");
    let expected_prefix = concat!(
        "ParsedFlagsValue{flags=NativeAndStarlarkFlags{nativeFlags=[--compilation_mode=dbg], ",
        "starlarkFlags={//pfv:sf=x, //pfv:sg=y}, scopesAttributes={//pfv:sf=DEFAULT, ",
        "//pfv:sg=DEFAULT}, starlarkFlagDefaults={//pfv:sg=e, //pfv:sf=d}, ",
        "optionsClasses=[class com.google.devtools.build.lib.analysis.PlatformOptions, ",
        "class com.google.devtools.build.lib.analysis.ShellConfiguration$Options, ",
        "class com.google.devtools.build.lib.analysis.config.CoreOptions, ",
        "class com.google.devtools.build.lib.analysis.test.CoverageConfiguration$CoverageOptions, ",
        "class com.google.devtools.build.lib.analysis.test.TestConfiguration$TestOptions, ",
        "class com.google.devtools.build.lib.bazel.rules.BazelRuleClassProvider$StrictActionEnvOptions, ",
        "class com.google.devtools.build.lib.bazel.rules.python.BazelPythonConfiguration$Options, ",
        "class com.google.devtools.build.lib.rules.android.AndroidConfiguration$Options, ",
        "class com.google.devtools.build.lib.rules.android.BazelAndroidConfiguration$Options, ",
        "class com.google.devtools.build.lib.rules.apple.AppleCommandLineOptions, ",
        "class com.google.devtools.build.lib.rules.config.ConfigFeatureFlagOptions, ",
        "class com.google.devtools.build.lib.rules.cpp.CppOptions, ",
        "class com.google.devtools.build.lib.rules.java.JavaOptions, ",
        "class com.google.devtools.build.lib.rules.objc.J2ObjcCommandLineOptions, ",
        "class com.google.devtools.build.lib.rules.objc.ObjcCommandLineOptions, ",
        "class com.google.devtools.build.lib.rules.proto.ProtoConfiguration$Options, ",
        "class com.google.devtools.build.lib.rules.python.PythonOptions], ",
        "repoMapping=RepositoryMapping{entries={=@@, rules_cc=@@rules_cc+, ",
        "rules_java=@@rules_java+, bazel_tools=@@bazel_tools}, contextRepo=@@}}, ",
        "parsingResult=com.google.devtools.common.options.",
        "OptionsParser@",
    );
    let hash = text
        .strip_prefix(expected_prefix)
        .and_then(|rest| rest.strip_suffix('}'))
        .unwrap_or_else(|| panic!("not Java's form: {text}"));
    assert!(
        !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit()),
        "{text}"
    );
}
