//! `#[ignore]` stubs for the tests of
//! `src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java`
//! that are not ported, each with the reason.
//!
//! Where the ported tests of that Java class are:
//! - `crates/blaze_sky_loading/src/tests/starlark_rule_class_functions_test.rs`: the tests that
//!   only evaluate .bzl code or only load packages, on the package-loading harness.
//! - `crates/blaze_sky_loading/src/tests/review_s2_natives_test.rs`:
//!   `initializer_failsSettingPrivateAttribute_outsideBuiltins`,
//!   `initializer_settingPrivateAttribute_insideBuiltins`, `initializer_failsCreatingAnotherRule`,
//!   `initializer_failsWithExistingRules`, `initializer_nativeModule`.
//! - The `testSymbolicMacro_*` tests (except `macroFunctionApi`) are in
//!   `crates/blaze_sky_loading/src/tests/starlark_rule_class_functions_test.rs`.
//! - `tests.rs` next to this file: the .bzl-only tests ported with the module-level harness
//!   (`testFunctionAsAttrDefault` among them).

// Java: StarlarkRuleClassFunctionsTest.builtInAttributesAreNotStarlarkDefined runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testImplicitArgsAttribute runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testSymbolicMacro_macroFunctionApi
#[test]
#[ignore = "inspects the MacroFunction object behind ev.lookup (getName, getDocumentation, getMacroClass attributes); portable with the .bzl harness of starlark_defs/tests.rs, not ported yet"]
fn test_symbolic_macro_macro_function_api() {}

// Java: StarlarkRuleClassFunctionsTest.testAttrEquality
#[test]
#[ignore = "needs Guava EqualsTester over attr descriptors (StarlarkAttrModule.Descriptor equality)"]
fn test_attr_equality() {}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithList runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrSingleFileWithList runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrWithProviders runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrWithProvidersOneEmpty runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrWithProvidersList runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testLabelListWithAspects runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testLabelWithAspects runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_stackOfRequiredAspects runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_aspectRequiredByMultipleAspects runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_aspectRequiredByMultipleAspects2 runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_requireExistingAspect_passed runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAspectExtraDeps runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAspectParameter runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAspectParameterWithDefaultValue runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAspectParameterNotRequireValues runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAspectParameterAndExtraDeps runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAspectAddToolchain runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrAllowedRuleClassesSpecificRuleClasses
#[test]
#[ignore = "inspects the built Attribute (buildAttribute); portable with the .bzl harness of starlark_defs/tests.rs (build_attribute), not ported yet"]
fn test_attr_allowed_rule_classes_specific_rule_classes() {}

// Java: StarlarkRuleClassFunctionsTest.testAttrDefaultValue runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testLabelAttrDefaultValueAsString runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrCfgTarget_string runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrCfgTarget_object runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrCfgNone runs in blaze_packages/src/starlark_defs/tests.rs

// Moved: test_rule_cfg_starlark is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.testAttrDoc runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testRuleImplementation
#[test]
#[ignore = "needs analysis (getConfiguredTarget and the providers or actions of the configured target)"]
fn test_rule_implementation() {}

// Java: StarlarkRuleClassFunctionsTest.testRuleDoc runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testStarlarkLabelAndName
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn test_starlark_label_and_name() {}

// Java: StarlarkRuleClassFunctionsTest.testRuleAddAttribute runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testOutputToGenfiles runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testRuleAddMultipleAttributes runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testRuleAttributeFlag runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testRuleOutputs
#[test]
#[ignore = "inspects the RuleClass behind ev.lookup (getRuleClass); portable with the .bzl harness of starlark_defs/tests.rs (get_rule_class), not ported yet"]
fn test_rule_outputs() {}

// Java: StarlarkRuleClassFunctionsTest.testLabel
#[test]
#[ignore = "not applicable (root, 2026-12-04, jvm): asserts Java Label.toString() or identity of ev.eval results, which Starlark str(Label) does not show"]
fn test_label() {}

// Java: StarlarkRuleClassFunctionsTest.testLabelIdempotence
#[test]
#[ignore = "not applicable (root, 2026-12-04, jvm): asserts Java Label.toString() or identity of ev.eval results, which Starlark str(Label) does not show"]
fn test_label_idempotence() {}

// Java: StarlarkRuleClassFunctionsTest.testLabelSameInstance
#[test]
#[ignore = "not applicable (root, 2026-12-04, jvm): asserts Java Label.toString() or identity of ev.eval results, which Starlark str(Label) does not show"]
fn test_label_same_instance() {}

// Java: StarlarkRuleClassFunctionsTest.testRuleLabelDefaultValue runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testIntDefaultValue runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testIntAttributeValueMustBeInt32
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn test_int_attribute_value_must_be_int32() {}

// Java: StarlarkRuleClassFunctionsTest.testIntegerConcatTruncates
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn test_integer_concat_truncates() {}

// Java: StarlarkRuleClassFunctionsTest.testRuleInheritsBaseRuleAttributes runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testJsonFileEncoding
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn test_json_file_encoding() {}

// Java: StarlarkRuleClassFunctionsTest.testLabelGetRelative
#[test]
#[ignore = "not applicable (root, 2026-12-04, jvm): asserts Java Label.toString() or identity of ev.eval results, which Starlark str(Label) does not show"]
fn test_label_get_relative() {}

// Java: StarlarkRuleClassFunctionsTest.testStructCreation runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testStructConcatenationFieldNames runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testDepsetGoodCompositeItem runs in blaze_packages/src/starlark_defs/tests.rs

// The Java helpers of the two tests below, on a heap: `StructProvider.STRUCT.create` is a
// `StarlarkInfo` of the `struct` provider; a list or dict of a null `Mutability` is immutable
// (`StarlarkList.immutableCopyOf`, `Dict.immutableCopyOf`), one of a live `Mutability` an
// ordinary (mutable) value of the heap.
mod struct_mutability {
    use blaze_starlark::structs::{StarlarkInfo, StructProvider, is_immutable};
    use starlark::values::dict::AllocDict;
    use starlark::values::list::AllocList;
    use starlark::values::tuple::AllocTuple;
    use starlark::values::{Heap, Value};

    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:2413 StarlarkRuleClassFunctionsTest.makeStruct
    fn make_struct<'v>(heap: Heap<'v>, field: &str, value: Value<'v>) -> Value<'v> {
        let provider = heap.alloc(StructProvider);
        heap.alloc(StarlarkInfo::new(provider, vec![(field.to_owned(), value)]))
    }

    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:2441 StarlarkRuleClassFunctionsTest.makeList
    fn make_list<'v>(heap: Heap<'v>, immutable: bool) -> Value<'v> {
        let list = heap.alloc(AllocList([1, 2, 3]));
        if immutable {
            blaze_starlark::list::list_immutable_copy_of(heap, list).unwrap()
        } else {
            list
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:2431 StarlarkRuleClassFunctionsTest.dictOf
    fn dict_of<'v>(heap: Heap<'v>, immutable: bool, k: i32, v: i32) -> Value<'v> {
        let dict = heap.alloc(AllocDict([(k, v)]));
        if immutable {
            blaze_starlark::dict::dict_immutable_copy_of(heap, dict).unwrap()
        } else {
            dict
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:2417 StarlarkRuleClassFunctionsTest.makeBigStruct
    fn make_big_struct<'v>(heap: Heap<'v>, immutable: bool) -> Value<'v> {
        // struct(a=[struct(x={1:1}), ()], b=(), c={2:2})
        let empty_tuple = || heap.alloc(AllocTuple(Vec::<Value>::new()));
        let inner = make_struct(heap, "x", dict_of(heap, immutable, 1, 1));
        let a = heap.alloc(AllocList([inner, empty_tuple()]));
        let a = if immutable {
            blaze_starlark::list::list_immutable_copy_of(heap, a).unwrap()
        } else {
            a
        };
        let provider = heap.alloc(StructProvider);
        heap.alloc(StarlarkInfo::new(
            provider,
            vec![
                ("a".to_owned(), a),
                ("b".to_owned(), empty_tuple()),
                ("c".to_owned(), dict_of(heap, immutable, 2, 2)),
            ],
        ))
    }

    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:2437 StarlarkRuleClassFunctionsTest.testStructMutabilityShallow
    #[test]
    fn test_struct_mutability_shallow() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            assert!(is_immutable(make_struct(heap, "a", heap.alloc(1))));
        });
    }

    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:2446 StarlarkRuleClassFunctionsTest.testStructMutabilityDeep
    #[test]
    fn test_struct_mutability_deep() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            assert!(is_immutable(
                heap.alloc(AllocTuple([make_list(heap, true)]))
            ));
            assert!(is_immutable(make_struct(heap, "a", make_list(heap, true))));
            assert!(is_immutable(make_big_struct(heap, true)));

            assert!(!is_immutable(
                heap.alloc(AllocTuple([make_list(heap, false)]))
            ));
            assert!(!is_immutable(make_struct(
                heap,
                "a",
                make_list(heap, false)
            )));
            assert!(!is_immutable(make_big_struct(heap, false)));
        });
    }
}

// Java: StarlarkRuleClassFunctionsTest.declaredProviders runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.declaredProviderDocumentation runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.declaredProvidersWithInit runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.declaredProvidersWithFailingInit_rawConstructorSucceeds runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.declaredProvidersConcatSuccess runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.declaredProvidersWithInitConcatSuccess runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.structsAsDeclaredProvidersTest runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.fancyExports runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.multipleTopLevels runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.providerWithFields runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.providerWithFieldsDict runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.providerWithFieldsOptional runs in blaze_packages/src/starlark_defs/provider.rs

// Java: StarlarkRuleClassFunctionsTest.testMandatoryConfigParameterForExecutableLabels
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn test_mandatory_config_parameter_for_executable_labels() {}

// Java: StarlarkRuleClassFunctionsTest.testRuleAddToolchain_duplicate runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testRuleAddExecGroup runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testRuleOrderedRequirements runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testRuleFunctionReturnsNone
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn test_rule_function_returns_none() {}

// Java: StarlarkRuleClassFunctionsTest.ruleDefinitionEnvironmentDigest_unaffectedByTargetAttrValueChange
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn rule_definition_environment_digest_unaffected_by_target_attr_value_change() {}

// Java: StarlarkRuleClassFunctionsTest.ruleDefinitionEnvironmentDigest_accountsForFunctionWhenCreatingRuleWithAMacro
#[test]
#[ignore = "needs an analysis test harness (Java getConfiguredTarget / createRuleContext on a BuildViewTestCase); the macro involved is a legacy macro"]
fn rule_definition_environment_digest_accounts_for_function_when_creating_rule_with_a_macro() {}

// Java: StarlarkRuleClassFunctionsTest.ruleDefinitionEnvironmentDigest_accountsForAttrsWhenCreatingRuleWithMacro
#[test]
#[ignore = "needs an analysis test harness (Java getConfiguredTarget / createRuleContext on a BuildViewTestCase); the macro involved is a legacy macro"]
fn rule_definition_environment_digest_accounts_for_attrs_when_creating_rule_with_macro() {}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_requiredNativeAspect_getsParamsFromBaseRules
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn test_attr_with_aspect_requiring_aspects_required_native_aspect_gets_params_from_base_rules() {}

// Moved: initializer_basic is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: initializer_string_list_dict is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.stringKeyedLabelDictWithSplitConfiguration
#[test]
#[ignore = "needs analysis (getConfiguredTarget and the providers or actions of the configured target)"]
fn string_keyed_label_dict_with_split_configuration() {}

// Moved: string_keyed_label_dict is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.initializer_labelKeyedStringDict
#[test]
#[ignore = "needs analysis (getConfiguredTarget and the providers or actions of the configured target)"]
fn initializer_label_keyed_string_dict() {}

// Moved: label_list_dict is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.labelListDictWithSplitConfiguration
#[test]
#[ignore = "needs analysis (getConfiguredTarget and the providers or actions of the configured target)"]
fn label_list_dict_with_split_configuration() {}

// Java: StarlarkRuleClassFunctionsTest.initializer_labelListDict
#[test]
#[ignore = "needs analysis (getConfiguredTarget and the providers or actions of the configured target)"]
fn initializer_label_list_dict() {}

// Moved: initializer_legacy_any_type is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: initializer_with_select is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: initializer_overrides_attribute_default is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: initializer_returning_none_sets_default is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.extendRule_allowlist
#[test]
#[ignore = "loading-time rule(parent = ...) error asserted through getConfiguredTarget; needs the scratchParentRule fixture, not ported yet"]
fn extend_rule_allowlist() {}

// Moved: extend_rule_cc_binary is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_basic_use is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.extendRule_withInitializers
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn extend_rule_with_initializers() {}

// Moved: extend_rule_super_not_called is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_super_called_twice is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_no_parent_super_called is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_extend_rule_twice is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_extend_rule_twice_super_not_called is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: ctx_super_called_from_aspect is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.extendRule_attributeAdditionalAspects
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn extend_rule_attribute_additional_aspects() {}

// Moved: test_aspect_with_invalid_toolchains_aspects_fails is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.testAspectWithValidToolchainsAspects_parsesCorrectly runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.testAspectWithWildcardToolchainsAspects_parsesCorrectly runs in blaze_packages/src/starlark_defs/tests.rs

// Java: StarlarkRuleClassFunctionsTest.toolchainsAspectsDefault_emptyList runs in blaze_packages/src/starlark_defs/tests.rs

// Moved: extend_rule_override_private_attribute_fails is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_parent_private_attr_default_visibility_checked_against_parent is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_attribute_override_default is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.extendRule_attributeCollision
#[test]
#[ignore = "loading-time rule(parent = ...) error asserted through getConfiguredTarget; needs the scratchParentRule fixture, not ported yet"]
fn extend_rule_attribute_collision() {}

// Moved: extend_rule_executable_matches is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_test_matches is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.extendRule_controlledParameters_fail
#[test]
#[ignore = "needs analysis (BuildViewTestCase.update with a Java-registered implementation)"]
fn extend_rule_controlled_parameters_fail() {}

// Moved: extend_rule_fragments_merged is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.extendRule_notExtendable
#[test]
#[ignore = "needs analysis (BuildViewTestCase.update with a Java-registered implementation)"]
fn extend_rule_not_extendable() {}

// Moved: extend_rule_extendable_allowed is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_extendable_allowlisted is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_extendable_allowlist_denied is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_extendable_default is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.extendRule_toolchains_merged
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn extend_rule_toolchains_merged() {}

// Java: StarlarkRuleClassFunctionsTest.extendRule_advertisedProviders_merged
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn extend_rule_advertised_providers_merged() {}

// Java: StarlarkRuleClassFunctionsTest.extendRule_execCompatibleWith_merged
#[test]
#[ignore = "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"]
fn extend_rule_exec_compatible_with_merged() {}

// Moved: extend_rule_exec_groups_merged is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.extendRule_execGroups_overwritten
#[test]
#[ignore = "inspects the RuleClass behind ev.lookup (getRuleClass); portable with the .bzl harness of starlark_defs/tests.rs (get_rule_class), not ported yet"]
fn extend_rule_exec_groups_overwritten() {}

// Moved: extend_rule_cfg_from_parent is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_cfg_on_child is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: extend_rule_cfg_on_child_and_from_parent is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: test_analysis_test is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: test_analysis_test_attrs is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: test_analysis_test_duplicate_name_same_package is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.testAnalysisTestDuplicateName_differentAttrs_differentPackage
#[test]
#[ignore = "needs analysis (getConfiguredTarget and the providers or actions of the configured target)"]
fn test_analysis_test_duplicate_name_different_attrs_different_package() {}

// Moved: test_analysis_test_bad_name is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: test_analysis_test_bad_args is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: test_analysis_test_error_on_export is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Moved: test_analysis_test_error_overriding_name is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.testLabelWithStrictVisibility
#[test]
#[ignore = "needs a .bzl module with a hand-made BazelModuleContext and RepositoryMapping (Module.withPredeclaredAndData)"]
fn test_label_with_strict_visibility() {}

// Moved: test_package_metadata_attr_on_all_rules is in crates/blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs

// Java: StarlarkRuleClassFunctionsTest.starlarkRuleFunctionCodec
#[test]
#[ignore = "not applicable (root, 2026-12-04, serialization): needs the Skyframe serialization codecs (RoundTripping)"]
fn starlark_rule_function_codec() {}
