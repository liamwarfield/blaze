//! Port of `src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java`.
//!
//! PORT: Java's `parseOptions` returns the parsed `FragmentOptions` objects and
//! `BuildOptionDetails.forOptionsForTesting` / `forOptions(options, starlarkOptions)` read them;
//! Blaze's `BuildOptionDetails::for_options` reads a `BuildOptions`, so the parsed objects are held
//! in one (`BuildOptions::of_args`, the given classes only) and the Starlark options are added to
//! it.

use std::fmt;

use blaze_analysis::config::build_option_details::BuildOptionDetails;
use blaze_build_config::build_options::{BuildOptions, StarlarkOptionValue};
use blaze_build_config::fragment_options_class::{FragmentOptionsClass, FragmentOptionsClassInfo};
use blaze_cmdline::Label;
use blaze_optdefs::fragment::FragmentOptions;
use blaze_options::{
    ConversionContext, Converter, OptionScalar, OptionsParsingException, Value, option_field_type,
    options,
};

/// Instantiates the given options classes, parsing the given options as well.
// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:37 BuildOptionDetailsTest.parseOptions
fn parse_options(options_classes: &[FragmentOptionsClass], options: &[&str]) -> BuildOptions {
    BuildOptions::of_args(options_classes, options)
        .unwrap_or_else(|e| panic!("OptionsParsingException: {}", e.get_message()))
}

/// `BuildOptionDetails.forOptionsForTesting(buildOptions)`: `forOptions(buildOptions,
/// ImmutableMap.of())`.
// Java: com/google/devtools/build/lib/analysis/config/BuildOptionDetails.java:51 BuildOptionDetails.forOptionsForTesting
fn for_options_for_testing(build_options: BuildOptions) -> BuildOptionDetails {
    BuildOptionDetails::for_options(&build_options)
}

/// `BuildOptionDetails.forOptions(buildOptions, starlarkOptions)`.
// Java: com/google/devtools/build/lib/analysis/config/BuildOptionDetails.java:57 BuildOptionDetails.forOptions
fn for_options(
    build_options: BuildOptions,
    starlark_options: &[(Label, StarlarkOptionValue)],
) -> BuildOptionDetails {
    let mut builder = build_options.to_builder();
    for (label, value) in starlark_options {
        builder.add_starlark_option(label.clone(), value.clone());
    }
    BuildOptionDetails::for_options(&builder.build())
}

/// Truth `assertThat(actual).isEqualTo(expected)` of a `Class` (identity).
fn assert_class(actual: Option<FragmentOptionsClass>, expected: &'static FragmentOptionsClassInfo) {
    match actual {
        Some(c) => assert!(
            std::ptr::eq(c, expected),
            "expected {}, got {}",
            expected.get_name(),
            c.get_name()
        ),
        None => panic!("expected {}, got null", expected.get_name()),
    }
}

/// Guava's `Optional<String>`, the value type of `Optionalizer`.
#[derive(Clone, Debug, PartialEq)]
struct GuavaOptional(Option<String>);

impl fmt::Display for GuavaOptional {
    /// Guava `Optional.toString`: `Optional.of(<value>)` or `Optional.absent()`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(v) => write!(f, "Optional.of({v})"),
            None => f.write_str("Optional.absent()"),
        }
    }
}

impl OptionScalar for GuavaOptional {
    fn java_to_string(&self) -> String {
        self.to_string()
    }
}

option_field_type!(
    GuavaOptional,
    "com.google.common.base.Optional",
    raw = GuavaOptional(None)
);

/// Example converter for working with options with converters.
// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:51 BuildOptionDetailsTest.Optionalizer
#[derive(Clone, Copy, Debug, Default)]
struct Optionalizer;

impl Converter for Optionalizer {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:53 BuildOptionDetailsTest.Optionalizer.convert
    fn convert(
        &self,
        input: Option<&str>,
        _conversion_context: Option<&ConversionContext>,
    ) -> Result<Option<Value>, OptionsParsingException> {
        let input = blaze_options::converter::non_null(input);
        if input.is_empty() {
            return Ok(Some(Value::new(GuavaOptional(None))));
        }
        Ok(Some(Value::new(GuavaOptional(Some(input.to_owned())))))
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:61 BuildOptionDetailsTest.Optionalizer.getTypeDescription
    fn get_type_description(&self) -> String {
        "a string".to_owned()
    }
}

/// `Options.class`.
static OPTIONS: FragmentOptionsClassInfo = FragmentOptionsClassInfo::of::<Options>(
    "com.google.devtools.build.lib.analysis.config.BuildOptionDetailsTest$Options",
);

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:67 BuildOptionDetailsTest.Options
options! {
    /// Example options class for testing options lookup.
    struct Options {
        #[option(
            name = "boolean_option",
            documentation_category = UNCATEGORIZED,
            effect_tags = [NO_OP],
            default_value = "true",
        )]
        boolean_option: bool,

        #[option(
            name = "convertible_option",
            converter = Optionalizer,
            documentation_category = UNCATEGORIZED,
            effect_tags = [NO_OP],
            default_value = "",
        )]
        convertible_option: GuavaOptional,

        #[option(
            name = "null_default",
            documentation_category = UNCATEGORIZED,
            effect_tags = [NO_OP],
            default_value = "null",
        )]
        null_default: Option<String>,

        #[option(
            name = "late_bound_default",
            documentation_category = UNCATEGORIZED,
            effect_tags = [NO_OP],
            default_value = "null",
        )]
        late_bound_default: Option<String>,

        #[option(
            name = "multi_option",
            documentation_category = UNCATEGORIZED,
            effect_tags = [NO_OP],
            default_value = "null",
            allow_multiple = true,
        )]
        multi_option: Vec<String>,

        #[option(
            name = "internal option",
            default_value = "secret",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            metadata_tags = [INTERNAL],
        )]
        internal_option: String,

        #[option(
            name = "internal multi option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "null",
            metadata_tags = [INTERNAL],
            allow_multiple = true,
        )]
        internal_multi_option: Vec<String>,
    }
}

impl FragmentOptions for Options {}

/// `MoreOptions.class`.
static MORE_OPTIONS: FragmentOptionsClassInfo = FragmentOptionsClassInfo::of::<MoreOptions>(
    "com.google.devtools.build.lib.analysis.config.BuildOptionDetailsTest$MoreOptions",
);

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:124 BuildOptionDetailsTest.MoreOptions
options! {
    /// Additional options class for testing options lookup.
    struct MoreOptions {
        #[option(
            name = "other_option",
            documentation_category = UNCATEGORIZED,
            effect_tags = [NO_OP],
            default_value = "",
        )]
        other_option: String,
    }
}

impl FragmentOptions for MoreOptions {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:134 BuildOptionDetailsTest.getOptionClass_ReturnsClassOfPresentOptions
#[test]
fn get_option_class_returns_class_of_present_options() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert_class(details.get_option_class("boolean_option"), &OPTIONS);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:141 BuildOptionDetailsTest.getOptionClass_SelectsCorrectClassWhenMultipleArePresent
#[test]
fn get_option_class_selects_correct_class_when_multiple_are_present() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS, &MORE_OPTIONS], &[]));
    assert_class(details.get_option_class("boolean_option"), &OPTIONS);
    assert_class(details.get_option_class("other_option"), &MORE_OPTIONS);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:150 BuildOptionDetailsTest.getOptionClass_ReturnsNullIfOptionsClassIsNotPartOfOptionDetails
#[test]
fn get_option_class_returns_null_if_options_class_is_not_part_of_option_details() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(details.get_option_class("other_option").is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:157 BuildOptionDetailsTest.getOptionClass_SelectsCorrectClassEvenWhenValueIsNull
#[test]
fn get_option_class_selects_correct_class_even_when_value_is_null() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert_class(details.get_option_class("null_default"), &OPTIONS);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:164 BuildOptionDetailsTest.getOptionClass_ReturnsNullWhenOptionIsUndefined
#[test]
fn get_option_class_returns_null_when_option_is_undefined() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(details.get_option_class("undefined_option").is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:171 BuildOptionDetailsTest.getOptionClass_ReturnsNullIfOptionIsInternal
#[test]
fn get_option_class_returns_null_if_option_is_internal() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(details.get_option_class("internal option").is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:178 BuildOptionDetailsTest.getOptionValue_ReturnsDefaultValueIfNotSet
#[test]
fn get_option_value_returns_default_value_if_not_set() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert_eq!(
        details.get_option_value("boolean_option"),
        Some(&Value::new(true))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:185 BuildOptionDetailsTest.getOptionValue_ReturnsCommandLineValueIfSet
#[test]
fn get_option_value_returns_command_line_value_if_set() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &["--noboolean_option"]));
    assert_eq!(
        details.get_option_value("boolean_option"),
        Some(&Value::new(false))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:193 BuildOptionDetailsTest.getOptionValue_ReturnsEmptyListForUnspecifiedMultiOptions
#[test]
fn get_option_value_returns_empty_list_for_unspecified_multi_options() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &["--noboolean_option"]));
    assert_eq!(
        details.get_option_value("multi_option"),
        Some(&Value::list_of(Vec::<String>::new()))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:201 BuildOptionDetailsTest.getOptionValue_ReturnsListOfValuesForSpecifiedMultiOptions
#[test]
fn get_option_value_returns_list_of_values_for_specified_multi_options() {
    let details = for_options_for_testing(parse_options(
        &[&OPTIONS],
        &[
            "--multi_option=one",
            "--multi_option=2",
            "--multi_option=iii",
        ],
    ));
    assert_eq!(
        details.get_option_value("multi_option"),
        Some(&Value::list_of(["one", "2", "iii"].map(String::from)))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:214 BuildOptionDetailsTest.getOptionValue_DrawsValuesFromAllOptionsClasses
#[test]
fn get_option_value_draws_values_from_all_options_classes() {
    let details = for_options_for_testing(parse_options(
        &[&OPTIONS, &MORE_OPTIONS],
        &["--other_option=set"],
    ));
    assert_eq!(
        details.get_option_value("other_option"),
        Some(&Value::new("set".to_owned()))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:222 BuildOptionDetailsTest.getOptionValue_UsesConvertersIfSpecified
#[test]
fn get_option_value_uses_converters_if_specified() {
    let details =
        for_options_for_testing(parse_options(&[&OPTIONS], &["--convertible_option=Set"]));
    assert_eq!(
        details.get_option_value("convertible_option"),
        Some(&Value::new(GuavaOptional(Some("Set".to_owned()))))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:230 BuildOptionDetailsTest.getOptionValue_UsesConvertersForDefaultsIfSpecified
#[test]
fn get_option_value_uses_converters_for_defaults_if_specified() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert_eq!(
        details.get_option_value("convertible_option"),
        Some(&Value::new(GuavaOptional(None)))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:237 BuildOptionDetailsTest.getOptionValue_ReturnsNullIfOptionIsNotDefined
#[test]
fn get_option_value_returns_null_if_option_is_not_defined() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(details.get_option_value("undefined_option").is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:244 BuildOptionDetailsTest.getOptionValue_ReturnsNullIfOptionIsInternal
#[test]
fn get_option_value_returns_null_if_option_is_internal() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(details.get_option_value("internal option").is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:251 BuildOptionDetailsTest.getOptionValue_ReturnsNullIfOptionIsDefinedInNonIncludedOptionsClass
#[test]
fn get_option_value_returns_null_if_option_is_defined_in_non_included_options_class() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(details.get_option_value("other_option").is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:259 BuildOptionDetailsTest.getOptionValue_ReturnsNullIfOptionDefaultValueIsNull
#[test]
fn get_option_value_returns_null_if_option_default_value_is_null() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(details.get_option_value("null_option").is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:266 BuildOptionDetailsTest.allowsMultipleValues_ReturnsFalseForUndefinedOption
#[test]
fn allows_multiple_values_returns_false_for_undefined_option() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(!details.allows_multiple_values("undefined_option"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:273 BuildOptionDetailsTest.allowsMultipleValues_ReturnsFalseForNonMultiOption
#[test]
fn allows_multiple_values_returns_false_for_non_multi_option() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(!details.allows_multiple_values("boolean_option"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:280 BuildOptionDetailsTest.allowsMultipleValues_ReturnsFalseForInternalNonMultiOption
#[test]
fn allows_multiple_values_returns_false_for_internal_non_multi_option() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(!details.allows_multiple_values("internal option"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:287 BuildOptionDetailsTest.allowsMultipleValues_ReturnsFalseForInternalMultiOption
#[test]
fn allows_multiple_values_returns_false_for_internal_multi_option() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(!details.allows_multiple_values("internal multi option"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:294 BuildOptionDetailsTest.allowsMultipleValues_ReturnsTrueForMultiOption
#[test]
fn allows_multiple_values_returns_true_for_multi_option() {
    let details = for_options_for_testing(parse_options(&[&OPTIONS], &[]));
    assert!(details.allows_multiple_values("multi_option"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionDetailsTest.java:301 BuildOptionDetailsTest.starlarkOptions
#[test]
fn starlark_options() {
    let details = for_options(
        parse_options(&[&OPTIONS], &[]),
        &[(
            Label::parse_canonical_unchecked("//test:setting"),
            StarlarkOptionValue::Str("value".to_owned()),
        )],
    );
    assert_eq!(
        details.get_starlark_option_value(&Label::parse_canonical_unchecked("//test:setting")),
        Some(&StarlarkOptionValue::Str("value".to_owned()))
    );
}
