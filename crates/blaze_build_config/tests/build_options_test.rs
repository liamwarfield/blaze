//! Port of `src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionsTest.java`.
//!
//! The Java class's test-only `DummyTestOptions`/`SecondDummyTestOptions` fragment options
//! classes are declared below; the serialization tests are ruled not applicable.

use blaze_build_config::build_options::{BuildOptions, ScopeType, StarlarkOptionValue};
use blaze_cmdline::Label;
use blaze_options::{OptionsParser, Value};

/// A parser whose Starlark options are `entries` (Java `parser.setStarlarkOptions(Map.of(...))`).
///
/// PORT: the Java tests build the parser with `BUILD_CONFIG_OPTIONS` (the test-only
/// `DummyTestOptions`); the tests ported with this helper parse no native option, so the options
/// class does not matter.
fn parser_with_starlark_options(entries: &[(&str, &str)]) -> OptionsParser {
    let mut parser = OptionsParser::builder().build().unwrap();
    parser.set_starlark_options(
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), Value::new(v.to_string())))
            .collect(),
    );
    parser
}

#[test]
#[ignore = "not applicable (root, 2026-12-04, serialization): needs serialization (SerializationTester, OptionsChecksumCache) and test-only FragmentOptions class"]
fn serialization() {}

#[test]
#[ignore = "not applicable (root, 2026-12-04, serialization): needs serialization (ObjectCodecs, OptionsChecksumCache) and test-only FragmentOptions class"]
fn serialize_prime_fails_throws() {}

#[test]
#[ignore = "not applicable (root, 2026-12-04, serialization): needs serialization (ObjectCodecs, MapBackedChecksumCache) and test-only FragmentOptions class"]
fn deserialize_unprimed_cache_throws() {}

#[test]
#[ignore = "not applicable (root, 2026-12-04, serialization): needs serialization (ObjectCodecs, MapBackedChecksumCache) and test-only FragmentOptions class"]
fn deserialize_primed_cache_returns_primed_instance() {}

#[test]
fn parsing_result_match_starlark() {
    let original = BuildOptions::builder()
        .add_starlark_option(
            Label::parse_canonical_unchecked("//custom:flag"),
            StarlarkOptionValue::Str("hello".to_string()),
        )
        .build();

    let matching_parser = parser_with_starlark_options(&[("//custom:flag", "hello")]);
    let not_matching_parser = parser_with_starlark_options(&[("//custom:flag", "foo")]);

    assert!(original.matches(&matching_parser).unwrap());
    assert!(!original.matches(&not_matching_parser).unwrap());
}

#[test]
fn parsing_result_match_starlark_option_missing() {
    let original = BuildOptions::builder()
        .add_starlark_option(
            Label::parse_canonical_unchecked("//custom:flag1"),
            StarlarkOptionValue::Str("hello".to_string()),
        )
        .build();

    let parser = parser_with_starlark_options(&[("//custom:flag2", "foo")]);

    assert!(!original.matches(&parser).unwrap());
}

#[test]
fn starlark_options_ordered_by_label() {
    let label1 = Label::parse_canonical_unchecked("//pkg:option1");
    let label2 = Label::parse_canonical_unchecked("//pkg:option2");

    let forward = BuildOptions::builder()
        .add_starlark_option(label1.clone(), StarlarkOptionValue::Bool(true))
        .add_starlark_option(label2.clone(), StarlarkOptionValue::Bool(false))
        .build();
    let backward = BuildOptions::builder()
        .add_starlark_option(label2.clone(), StarlarkOptionValue::Bool(false))
        .add_starlark_option(label1.clone(), StarlarkOptionValue::Bool(true))
        .build();

    let expected: Vec<(Label, StarlarkOptionValue)> = vec![
        (label1.clone(), StarlarkOptionValue::Bool(true)),
        (label2.clone(), StarlarkOptionValue::Bool(false)),
    ];
    let forward_entries: Vec<(Label, StarlarkOptionValue)> = forward
        .get_starlark_options()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let backward_entries: Vec<(Label, StarlarkOptionValue)> = backward
        .get_starlark_options()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(forward_entries, expected);
    assert_eq!(backward_entries, expected);
}

fn strs(v: &[&str]) -> Vec<StarlarkOptionValue> {
    v.iter()
        .map(|e| StarlarkOptionValue::Str(e.to_string()))
        .collect()
}

// Blaze-only: a Starlark option value keeps the `toString()` of its Java class (analysis review
// S2-2). Expected strings: `AbstractCollection.toString` for ImmutableList/ArrayList and sets,
// `Starlark.repr` for StarlarkList (net/starlark/java/eval/StarlarkList.java:272) and Tuple
// (net/starlark/java/eval/Tuple.java:139), `Label.repr` (cmdline/Label.java:718); the oracle's
// `config` output prints `//:multi: [m0]` for the list of a command line and
// `//:multi: ["m0"]` for the list a transition returned.
#[test]
fn starlark_option_values_print_like_their_java_class() {
    let elems = strs(&["a", "b c", "d\"e"]);
    assert_eq!(
        StarlarkOptionValue::list(elems.clone()).java_to_string(),
        "[a, b c, d\"e]"
    );
    assert_eq!(
        StarlarkOptionValue::set(elems.clone()).java_to_string(),
        "[a, b c, d\"e]"
    );
    assert_eq!(
        StarlarkOptionValue::starlark_list(elems.clone()).java_to_string(),
        "[\"a\", \"b c\", \"d\\\"e\"]"
    );
    assert_eq!(
        StarlarkOptionValue::tuple(elems).java_to_string(),
        "(\"a\", \"b c\", \"d\\\"e\")"
    );
    assert_eq!(
        StarlarkOptionValue::tuple(strs(&["a"])).java_to_string(),
        "(\"a\",)"
    );
    assert_eq!(
        StarlarkOptionValue::starlark_list(vec![
            StarlarkOptionValue::Bool(true),
            StarlarkOptionValue::Int(-3),
            StarlarkOptionValue::Label(Label::parse_canonical_unchecked("//pkg:t")),
        ])
        .java_to_string(),
        "[True, -3, Label(\"//pkg:t\")]"
    );
    assert_eq!(StarlarkOptionValue::Bool(true).java_to_string(), "true");
}

// Blaze-only: `equals` across the Java collection classes. `ImmutableList.equals` accepts any
// `java.util.List` with equal elements; `StarlarkList.equals` (StarlarkList.java:244) and
// `Tuple.equals` (Tuple.java:129) require their own class; a `Set` never equals a `List`.
#[test]
fn starlark_option_values_compare_like_their_java_class() {
    let list = StarlarkOptionValue::list(strs(&["a", "b"]));
    let starlark_list = StarlarkOptionValue::starlark_list(strs(&["a", "b"]));
    let tuple = StarlarkOptionValue::tuple(strs(&["a", "b"]));
    let set = StarlarkOptionValue::set(strs(&["a", "b"]));
    let reversed_set = StarlarkOptionValue::set(strs(&["b", "a"]));

    assert!(list.java_equals(&starlark_list));
    assert!(list.java_equals(&tuple));
    assert!(!starlark_list.java_equals(&list));
    assert!(starlark_list.java_equals(&starlark_list.clone()));
    assert!(!starlark_list.java_equals(&tuple));
    assert!(!tuple.java_equals(&list));
    assert!(!list.java_equals(&set));
    assert!(!set.java_equals(&list));
    assert!(set.java_equals(&reversed_set));
    assert!(!list.java_equals(&StarlarkOptionValue::list(strs(&["b", "a"]))));
    assert!(!StarlarkOptionValue::Str("a".to_string()).java_equals(&list));
    // `==` is structural: the class is part of the value.
    assert_ne!(list, starlark_list);
}

// BuildOptions.of(optionsList, provider): labelizeStarlarkOptions and convertScopesAttributes
// (analysis/config/BuildOptions.java:76 and :87). The scope of a flag that is not in the
// Starlark options map (a flag set to its default) is dropped; scope names are matched ignoring
// case (Scope.ScopeType.valueOfIgnoreCase).
#[test]
fn of_takes_starlark_options_and_scopes_from_the_provider() {
    let mut parser = OptionsParser::builder().build().unwrap();
    parser.set_starlark_options(
        [
            (
                "//pkg:b".to_string(),
                Value::new(StarlarkOptionValue::Int(7)),
            ),
            (
                "@@repo+//pkg:a".to_string(),
                Value::new(StarlarkOptionValue::list(strs(&["x"]))),
            ),
        ]
        .into_iter()
        .collect(),
    );
    parser.set_scopes_attributes(
        [
            ("//pkg:b".to_string(), "universal".to_string()),
            ("@@repo+//pkg:a".to_string(), "DEFAULT".to_string()),
            ("//pkg:at_default".to_string(), "target".to_string()),
        ]
        .into_iter()
        .collect(),
    );

    let options = BuildOptions::of(&[], &parser);

    let starlark: Vec<(String, String)> = options
        .get_starlark_options()
        .iter()
        .map(|(k, v)| (k.to_string(), v.java_to_string()))
        .collect();
    assert_eq!(
        starlark,
        vec![
            ("//pkg:b".to_string(), "7".to_string()),
            ("@@repo+//pkg:a".to_string(), "[x]".to_string()),
        ]
    );
    let scopes: Vec<(String, ScopeType)> = options
        .get_scope_type_map()
        .iter()
        .map(|(k, v)| (k.to_string(), *v))
        .collect();
    assert_eq!(
        scopes,
        vec![
            ("//pkg:b".to_string(), ScopeType::UNIVERSAL),
            ("@@repo+//pkg:a".to_string(), ScopeType::DEFAULT),
        ]
    );
}

// Scope.ScopeType.allowedAttributeValues (analysis/config/Scope.java:54); the oracle prints them
// in the error of flags-probe case 48: `Allowed values: ["universal", "target", "project"].`
#[test]
fn scope_type_allowed_attribute_values() {
    assert_eq!(
        ScopeType::allowed_attribute_values(),
        vec!["universal", "target", "project"]
    );
}

// ---- The test-only fragment options classes of BuildOptionsTest

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionsTest.java:52 (test) BuildOptionsTest.DummyTestOptions
blaze_options::options! {
    /// `BuildOptionsTest.DummyTestOptions`.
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
        "com.google.devtools.build.lib.analysis.config.BuildOptionsTest$DummyTestOptions",
    );

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionsTest.java:116 (test) BuildOptionsTest.SecondDummyTestOptions
blaze_options::options! {
    /// `BuildOptionsTest.SecondDummyTestOptions`.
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

/// `BUILD_CONFIG_OPTIONS`.
fn build_config_options() -> Vec<blaze_build_config::fragment_options_class::FragmentOptionsClass> {
    vec![&DUMMY_TEST_OPTIONS]
}

fn both_options() -> Vec<blaze_build_config::fragment_options_class::FragmentOptionsClass> {
    vec![&DUMMY_TEST_OPTIONS, &SECOND_DUMMY_TEST_OPTIONS]
}

/// `OptionsParser.builder().optionsClasses(classes).build()`.
fn parser_for(
    classes: &[blaze_build_config::fragment_options_class::FragmentOptionsClass],
) -> OptionsParser {
    let classes: Vec<_> = classes.iter().map(|c| c.options_class()).collect();
    OptionsParser::builder()
        .options_classes(&classes)
        .build()
        .unwrap_or_else(|e| panic!("{}", e.get_message()))
}

// Java: BuildOptionsTest.optionSetCaching
#[test]
fn option_set_caching() {
    let a = BuildOptions::of(
        &build_config_options(),
        &parser_for(&build_config_options()),
    );
    let b = BuildOptions::of(
        &build_config_options(),
        &parser_for(&build_config_options()),
    );
    // The cache keys of the OptionSets must be equal even if these are
    // different objects, if they were created with the same options (no options in this case).
    assert_eq!(format!("{b:?}"), format!("{a:?}"));
    assert_eq!(b.checksum(), a.checksum());
    assert_eq!(a, b);
}

// Java: BuildOptionsTest.optionsEquality
#[test]
fn options_equality() {
    let options1 = ["--str_option=foo"];
    let options2 = ["--str_option=bar"];
    let of = |classes: &[_], args: &[&str]| BuildOptions::of_args(classes, args).unwrap();
    // Distinct instances with the same values are equal:
    assert_eq!(
        of(&build_config_options(), &options1),
        of(&build_config_options(), &options1)
    );
    // Same fragments, different values aren't equal:
    assert!(of(&build_config_options(), &options1) != of(&build_config_options(), &options2));
    // Same values, different fragments aren't equal:
    assert!(of(&build_config_options(), &options1) != of(&both_options(), &options1));
}

// Java: BuildOptionsTest.testMultiValueOptionImmutability
#[test]
fn test_multi_value_option_immutability() {
    let options = BuildOptions::of(
        &build_config_options(),
        &parser_for(&build_config_options()),
    );
    // PORT: Java's `dummyTestOptions.accumulatingOption.add("foo")` throws
    // UnsupportedOperationException (an immutable list); `BuildOptions::get` hands out a shared
    // reference, so the mutation does not compile here. The value is the immutable default.
    let dummy_test_options: &DummyTestOptions = options.get::<DummyTestOptions>().unwrap();
    assert!(dummy_test_options.accumulating_option.is_empty());
}

// Java: BuildOptionsTest.parsingResultMatch
#[test]
fn parsing_result_match() {
    let original = BuildOptions::of_args(
        &build_config_options(),
        &["--str_option=foo", "--bool_option"],
    )
    .unwrap();

    let mut matching_parser = parser_for(&build_config_options());
    matching_parser
        .parse(&["--str_option=foo", "--bool_option"])
        .unwrap();

    let mut not_matching_parser = parser_for(&build_config_options());
    not_matching_parser
        .parse(&["--str_option=foo", "--nobool_option"])
        .unwrap();

    assert!(original.matches(&matching_parser).unwrap());
    assert!(!original.matches(&not_matching_parser).unwrap());
}

// Java: BuildOptionsTest.parsingResultMatchMissingFragment
#[test]
fn parsing_result_match_missing_fragment() {
    let original = BuildOptions::of_args(&build_config_options(), &["--str_option=foo"]).unwrap();

    let mut parser = parser_for(&both_options());
    parser
        .parse(&["--str_option=foo", "--second_str_option=bar"])
        .unwrap();

    assert!(original.matches(&parser).unwrap());
}

// Java: BuildOptionsTest.parsingResultMatchEmptyNativeMatch
#[test]
fn parsing_result_match_empty_native_match() {
    let original = BuildOptions::of_args(&build_config_options(), &["--str_option=foo"]).unwrap();

    let mut parser = parser_for(&both_options());
    parser.parse(&["--second_str_option=bar"]).unwrap();

    assert!(!original.matches(&parser).unwrap());
}

// Java: BuildOptionsTest.parsingResultMatchEmptyNativeMatchWithStarlark
#[test]
fn parsing_result_match_empty_native_match_with_starlark() {
    let original = BuildOptions::builder()
        .add_starlark_option(
            Label::parse_canonical_unchecked("//custom:flag"),
            StarlarkOptionValue::Str("hello".to_string()),
        )
        .build();

    let mut parser = parser_for(&both_options());
    parser.parse(&["--second_str_option=bar"]).unwrap();
    parser.set_starlark_options(
        [("//custom:flag".to_string(), Value::new("hello".to_string()))]
            .into_iter()
            .collect(),
    );

    assert!(original.matches(&parser).unwrap());
}

// Java: BuildOptionsTest.parsingResultMatchNullOption
#[test]
fn parsing_result_match_null_option() {
    let original = BuildOptions::of_args(&build_config_options(), &[]).unwrap();

    let mut parser = parser_for(&build_config_options());
    parser.parse(&["--null_option=foo"]).unwrap(); // Note: null_option is null by default.

    assert!(!original.matches(&parser).unwrap());
}

// Java: BuildOptionsTest.nativeOptionsOrderedLexicographically
#[test]
fn native_options_ordered_lexicographically() {
    let options1 = DummyTestOptions::default();
    let options2 = SecondDummyTestOptions::default();

    let forward = BuildOptions::builder()
        .add_fragment_options_dyn(&DUMMY_TEST_OPTIONS, &options1)
        .add_fragment_options_dyn(&SECOND_DUMMY_TEST_OPTIONS, &options2)
        .build();
    let backward = BuildOptions::builder()
        .add_fragment_options_dyn(&SECOND_DUMMY_TEST_OPTIONS, &options2)
        .add_fragment_options_dyn(&DUMMY_TEST_OPTIONS, &options1)
        .build();

    // isInOrder(LEXICAL_FRAGMENT_OPTIONS_COMPARATOR): by Class.getName.
    for options in [&forward, &backward] {
        let names: Vec<&str> = options
            .get_fragment_classes()
            .iter()
            .map(|c| c.get_name())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        // getNativeOptions(): containsExactly(options1, options2).inOrder()
        let get = |class| options.get_dyn(class).map(|o| o.as_any());
        assert_eq!(
            get(&DUMMY_TEST_OPTIONS).and_then(|o| o.downcast_ref::<DummyTestOptions>()),
            Some(&options1)
        );
        assert_eq!(
            get(&SECOND_DUMMY_TEST_OPTIONS)
                .and_then(|o| o.downcast_ref::<SecondDummyTestOptions>()),
            Some(&options2)
        );
        assert_eq!(
            names,
            vec![
                DUMMY_TEST_OPTIONS.get_name(),
                SECOND_DUMMY_TEST_OPTIONS.get_name()
            ]
        );
    }
}

// `BuildOptions.get(Class)` answers for any `FragmentOptions` class in the map: the typed
// accessors find a test options class, and a class not in the map is absent.
#[test]
fn typed_accessors_answer_for_a_test_options_class() {
    let mut options = BuildOptions::of(
        &build_config_options(),
        &parser_for(&build_config_options()),
    );
    assert!(std::ptr::eq(
        options.get::<DummyTestOptions>().unwrap(),
        options
            .get_dyn(&DUMMY_TEST_OPTIONS)
            .and_then(|o| o.as_any().downcast_ref::<DummyTestOptions>())
            .unwrap()
    ));
    assert!(options.get::<SecondDummyTestOptions>().is_none());
    options.get_mut::<DummyTestOptions>().unwrap().dummy_option = "changed".to_owned();
    assert_eq!(
        options.get::<DummyTestOptions>().unwrap().dummy_option,
        "changed"
    );
    assert!(options.get_mut::<SecondDummyTestOptions>().is_none());

    let view = blaze_build_config::build_options::BuildOptionsView::new(
        &options,
        vec![&DUMMY_TEST_OPTIONS],
    );
    assert_eq!(
        view.get::<DummyTestOptions>().unwrap().dummy_option,
        "changed"
    );
}

// Builder.getFragmentOptions of a class that was not added is null.
#[test]
fn builder_get_fragment_options_of_a_test_options_class_is_absent() {
    let mut builder = BuildOptions::builder();
    assert!(builder.get_fragment_options::<DummyTestOptions>().is_none());
}

// Builder.addFragmentOptions takes any FragmentOptions class in Java: a test options class comes
// in with its class handle (add_fragment_options_dyn), and Builder.getFragmentOptions finds it.
#[test]
fn builder_add_fragment_options_of_a_test_options_class_by_its_handle() {
    let options = BuildOptions::of(
        &build_config_options(),
        &parser_for(&build_config_options()),
    );
    let dummy = options.get::<DummyTestOptions>().unwrap().clone();
    let mut builder = BuildOptions::builder();
    builder.add_fragment_options_dyn(&DUMMY_TEST_OPTIONS, &dummy);
    assert_eq!(
        builder
            .get_fragment_options::<DummyTestOptions>()
            .unwrap()
            .dummy_option,
        dummy.dummy_option
    );
}

// The typed form finds its class handle in the product registry only; a test options class has
// its handle in the test's static.
#[test]
#[should_panic(expected = "is not a registered FragmentOptions class")]
fn builder_add_fragment_options_typed_of_a_test_options_class_panics() {
    let options = BuildOptions::of(
        &build_config_options(),
        &parser_for(&build_config_options()),
    );
    let dummy = options.get::<DummyTestOptions>().unwrap().clone();
    BuildOptions::builder().add_fragment_options(&dummy);
}

// BuildOptionsView.get of a test class that is not allowed fails the check.
#[test]
#[should_panic(expected = "IllegalArgumentException")]
fn view_get_of_a_test_options_class_not_allowed() {
    let options = BuildOptions::of(&both_options(), &parser_for(&both_options()));
    let view = blaze_build_config::build_options::BuildOptionsView::new(
        &options,
        vec![&DUMMY_TEST_OPTIONS],
    );
    view.get::<SecondDummyTestOptions>();
}

/// A stored `OutputGroupInfo` iterates as its group names (`OutputGroupInfo` implements
/// `StarlarkIterable<String>`), which its constructor sorts (OutputGroupInfo.java:578).
/// Oracle probe config-cluster ogi-probe, case `match` (2026-12-13): a transition returning
/// `OutputGroupInfo(zz = depset(), aa = depset())` for a `string_list` setting whose default
/// is `["zz", "aa"]` leaves the object in the configuration (the dependency prints
/// `struct(aa = depset([]), zz = depset([]))`), because `StarlarkTransition.validate`'s
/// conversion gives `["aa", "zz"]`, not the default; with the default `["aa", "zz"]`
/// (case `sorted`) the setting keeps its default.
/// Not a Java test: the regression test of `OutputGroupInfo.iterator` in
/// `function_transition_util::starlark_object_iterable` (root, 2026-12-13). The object is
/// evaluated with blaze_analysis's `OutputGroupInfo` (a dev-dependency) and put in its
/// `BuildOptions` form as `function_transition_util.rs` `java_to_starlark_option` does for a
/// stored object.
#[test]
fn list_conversion_iterates_an_output_group_info_by_sorted_group_name() {
    use blaze_build_config::build_options::StarlarkObjectJava;
    use blaze_build_config::starlark_transition::to_java_object_owned;
    use starlark::environment::{GlobalsBuilder, LibraryExtension, Module};
    use starlark::eval::Evaluator;
    use starlark::syntax::{AstModule, Dialect};
    let globals = GlobalsBuilder::extended_by(&[LibraryExtension::StructType])
        .with(blaze_starlark::depset::register_depset)
        .with(blaze_analysis::providers::register_provider_toplevels)
        .build();
    let frozen = Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        let ast = AstModule::parse(
            "t.bzl",
            "x = OutputGroupInfo(zz = depset(), aa = depset())".to_owned(),
            &Dialect::Extended,
        )
        .expect("parses");
        eval.eval_module(ast, &globals).expect("evaluates");
        drop(eval);
        module.freeze().expect("freezes")
    });
    let owned = frozen.get("x").expect("x");
    let java = to_java_object_owned(owned.value(), Some(&owned));
    let stored = StarlarkOptionValue::StarlarkObject {
        repr: java.starlark_repr(),
        type_name: java.starlark_type().into_owned(),
        java: StarlarkObjectJava(Some(std::sync::Arc::new(java))),
    };
    assert_eq!(
        stored.java_iterable_elements(),
        Some(vec![
            StarlarkOptionValue::Str("aa".to_owned()),
            StarlarkOptionValue::Str("zz".to_owned()),
        ])
    );
}
