//! The package-construction JUnit tests that drive `Package.Builder` and `RuleFactory` directly,
//! without a BUILD file: `RuleFactoryTest` and `PackageTest`.
//!
//! InputFileTest, OutputFileTest and RuleTest load BUILD files and moved to the PACKAGE harness of
//! blaze_sky_loading (this crate cannot depend on it):
//! `crates/blaze_sky_loading/src/tests/{input_file_test, output_file_test, rule_test}.rs`.

mod rule_factory_test {
    //! Java's `RuleFactoryTest` (a `PackageLoadingTestCase`): `RuleFactory.createAndAddRule` on a
    //! builder of the package factory, with Bazel's rule classes. No BUILD file is loaded.
    //!
    //! Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java

    use std::sync::Arc;

    use blaze_cmdline::repository_mapping::EMPTY;
    use blaze_cmdline::{Label, PackageIdentifier};
    use blaze_packages::attribute::{AttributeMap, RawAttributeMapper};
    use blaze_packages::build::package_factory::PackageFactory;
    use blaze_packages::native_rules::rule_class_provider::RuleClassProvider;
    use blaze_packages::package::package_validator::NoopValidator;
    use blaze_packages::package::rule_factory::{
        BuildLangTypedAttributeValuesMap, CreateAndAddRuleError, create_and_add_rule,
    };
    use blaze_packages::package::{PackageSettings, TargetDefinitionContext};
    use blaze_packages::rule_class::RuleClass;
    use blaze_packages::target::target_utils::is_test_rule;
    use blaze_packages::target::{Rule, Target};
    use blaze_packages::types::{AttrValue, Type};
    use blaze_starlark::error::StackEntry;
    use blaze_starlark::{Location, StarlarkSemantics};
    use blaze_vfs::in_memory_fs::InMemoryFileSystem;
    use blaze_vfs::{DigestHashFunction, PathFragment, Root, RootedPath};
    use indexmap::IndexMap;
    use starlark::environment::Module;
    use starlark::values::Value;

    /// `TestRuleClassProvider.getRuleClassProvider()`: Bazel's rule classes (the test-only rules
    /// it adds are not used here).
    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:45 RuleFactoryTest.provider
    fn provider() -> Arc<RuleClassProvider> {
        Arc::new(RuleClassProvider::create_bazel())
    }

    fn location(file: &str, line: usize, column: usize) -> Option<Location> {
        Some(Location {
            file: file.to_owned(),
            line,
            column,
        })
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:47 RuleFactoryTest.DUMMY_STACK
    fn dummy_stack() -> Vec<StackEntry> {
        let entry = |name: &str, location: Option<Location>| StackEntry {
            name: name.to_owned(),
            location,
            source_line: None,
        };
        vec![
            // StarlarkThread.TOP_LEVEL
            entry("<toplevel>", location("BUILD", 42, 1)),
            entry("foo", location("foo.bzl", 10, 1)),
            entry("myrule", location("bar.bzl", 30, 6)),
        ]
    }

    /// `newBuilder(PackageIdentifier.createInMainRepo("mypkg"), /workspace/mypkg/BUILD)`.
    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:54 RuleFactoryTest.newBuilder
    fn new_builder(provider: &Arc<RuleClassProvider>) -> TargetDefinitionContext {
        let package_factory = PackageFactory::new(
            provider.clone(),
            PackageSettings::default(),
            Arc::new(NoopValidator),
            blaze_packages::package::package_overhead_estimator::NOOP_ESTIMATOR.clone(),
        );
        let file_system: blaze_vfs::FileSystemRef =
            Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let root = Root::from_path(blaze_vfs::Path::create_from_str("/workspace", &file_system));
        let mut builder = package_factory.new_package_builder(
            PackageIdentifier::create_in_main_repo_str("mypkg"),
            RootedPath::to_rooted_path(root, &PathFragment::create("mypkg/BUILD")),
            None,
            None,
            &StarlarkSemantics::default(),
            /* repository_mapping= */ EMPTY.clone(),
            /* main_repository_mapping= */ EMPTY.clone(),
            /* cpu_bound_semaphore= */ None,
            /* generator_map= */ None,
            /* config_setting_visibility_policy= */ None,
            /* globber= */ None,
        );
        // .setLoads(ImmutableList.of())
        builder.set_loads_from_modules(Vec::new());
        builder
    }

    fn genrule(provider: &RuleClassProvider) -> Arc<RuleClass> {
        provider
            .get_rule_class_map()
            .get("genrule")
            .unwrap()
            .clone()
    }

    /// `RuleFactory.createAndAddRule(pkgBuilder, genrule, new
    /// BuildLangTypedAttributeValuesMap(attributeValues), true, DUMMY_STACK)` with the values
    /// `values` builds on a heap.
    fn create_and_add_genrule(
        pkg_builder: &mut TargetDefinitionContext,
        rule_class: &Arc<RuleClass>,
        values: impl for<'v> FnOnce(starlark::values::Heap<'v>) -> Vec<(&'static str, Value<'v>)>,
    ) -> Result<Arc<Rule>, CreateAndAddRuleError> {
        Module::with_temp_heap(|module| {
            let attribute_values: IndexMap<String, Value> = values(module.heap())
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect();
            create_and_add_rule(
                pkg_builder,
                rule_class,
                &BuildLangTypedAttributeValuesMap::new(attribute_values),
                true,
                &dummy_stack(),
            )
        })
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:73 RuleFactoryTest.testCreateRule
    fn test_create_rule(explicitly_set_generator_attrs: bool) {
        let provider = provider();
        let mut pkg_builder = new_builder(&provider);

        let rule_class = genrule(&provider);
        let rule = create_and_add_genrule(&mut pkg_builder, &rule_class, |heap| {
            let mut values = vec![
                ("name", heap.alloc("foo")),
                ("executable", Value::new_bool(true)),
                (
                    "outs",
                    heap.alloc(starlark::values::list::AllocList(["foo.out"])),
                ),
                ("cmd", heap.alloc("echo")),
            ];
            // TODO(b/274802222): Should this be prohibited?
            if explicitly_set_generator_attrs {
                values.push(("generator_name", heap.alloc("fake_generator_name")));
                values.push(("generator_function", heap.alloc("fake_generator_function")));
            }
            values
        })
        .unwrap_or_else(|e| panic!("{e}"));

        // rule.getAssociatedRule() isSameInstanceAs rule
        let as_target = Target::Rule(rule.clone());
        assert!(Arc::ptr_eq(as_target.get_associated_rule().unwrap(), &rule));

        // pkg.getRules() = [rule]
        let pkg = pkg_builder.build().unwrap_or_else(|e| panic!("{e:?}"));
        let rules: Vec<&Arc<Rule>> = pkg
            .get_targets()
            .values()
            .filter_map(|t| match t {
                Target::Rule(r) => Some(r),
                _ => None,
            })
            .collect();
        assert_eq!(rules.len(), 1);
        assert!(Arc::ptr_eq(rules[0], &rule));

        match pkg.get_target("foo").unwrap() {
            Target::Rule(r) => assert!(Arc::ptr_eq(r, &rule)),
            other => panic!("{other:?}"),
        }

        assert_eq!(
            rule.get_label(),
            &Label::parse_canonical("//mypkg:foo").unwrap()
        );
        assert_eq!(rule.get_name(), "foo");

        assert_eq!(rule.get_rule_class(), "genrule");
        assert_eq!(as_target.get_target_kind(), "genrule rule");
        // The rule reports the location of the outermost call (aka generator), in the BUILD file.
        // This behavior was added to fix b/23974287, but it loses information and is redundant
        // w.r.t. generator_location. A better fix to that issue would be to keep rule.location as
        // the innermost call, and to report the entire call stack at the first error for the rule.
        assert_eq!(rule.get_location().file, "BUILD");
        assert_eq!(rule.get_location().line, 42);
        assert_eq!(rule.get_location().column, 1);
        assert!(!rule.contains_errors());

        // Attr with explicitly-supplied value:
        let attributes = RawAttributeMapper::of(rule.as_ref());
        assert_eq!(
            attributes.get("executable", Type::Boolean),
            Some(AttrValue::Bool(true))
        );
        // assertThrows(Exception.class, ...): a wrong type and an unknown attribute.
        let wrong_type = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            attributes.get("tools", Type::String)
        }));
        assert!(wrong_type.is_err());
        let no_such_attr = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            attributes.get("nosuchattr", Type::String)
        }));
        assert!(no_such_attr.is_err());

        // Attrs with default values:
        // cc_library linkstatic default=0 according to build encyc.
        assert_eq!(
            attributes.get("output_to_bindir", Type::Boolean),
            Some(AttrValue::Bool(false))
        );
        assert_eq!(
            attributes.get("testonly", Type::Boolean),
            Some(AttrValue::Bool(false))
        );
        assert_eq!(
            attributes.get("srcs", Type::LabelList),
            Some(AttrValue::LabelList(Vec::new()))
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:73 RuleFactoryTest.testCreateRule (explicitlySetGeneratorAttrs = false)
    #[test]
    fn test_create_rule_explicitly_set_generator_attrs_false() {
        test_create_rule(false);
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:73 RuleFactoryTest.testCreateRule (explicitlySetGeneratorAttrs = true)
    #[test]
    fn test_create_rule_explicitly_set_generator_attrs_true() {
        test_create_rule(true);
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:134 RuleFactoryTest.assertAttr
    fn assert_attr(rule_class: &RuleClass, attr_name: &str, type_: Type) {
        assert!(
            rule_class
                .get_attribute_provider()
                .has_attr(attr_name, type_),
            "Rule class '{}' should have attribute '{attr_name}' of type '{type_:?}'",
            rule_class.get_name()
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:148 RuleFactoryTest.testOutputFileNotEqualDot
    #[test]
    fn test_output_file_not_equal_dot() {
        let provider = provider();
        let mut pkg_builder = new_builder(&provider);

        let rule_class = genrule(&provider);
        let e = create_and_add_genrule(&mut pkg_builder, &rule_class, |heap| {
            vec![
                ("outs", heap.alloc(starlark::values::list::AllocList(["."]))),
                ("name", heap.alloc("some")),
            ]
        })
        .expect_err("RuleFactory.InvalidRuleException");
        assert!(matches!(e, CreateAndAddRuleError::InvalidRule(_)), "{e:?}");
        let message = e.to_string();
        assert!(
            message.contains("output file name can't be equal '.'"),
            "{message}"
        );
    }

    /// Tests mandatory attribute definitions for test rules.
    // TODO(ulfjack): Remove this check when we switch over to the builder
    // pattern, which will always guarantee that these attributes are present.
    // Java: src/test/java/com/google/devtools/build/lib/packages/RuleFactoryTest.java:175 RuleFactoryTest.testTestRules
    #[test]
    fn test_test_rules() {
        let provider = provider();
        let pkg = new_builder(&provider)
            .build()
            .unwrap_or_else(|e| panic!("{e:?}"));

        for rule_class in provider.get_rule_class_map().values() {
            // Create rule instance directly so we'll avoid mandatory attribute check yet will be
            // able to use TargetUtils.isTestRule() method to identify test rules.
            let rule = Rule::new(
                pkg.get_metadata().clone(),
                pkg.get_declarations().clone(),
                /* declaring_macro= */ None,
                Label::create_in_package(pkg.get_package_identifier(), "myrule").unwrap(),
                rule_class.clone(),
                // Location.fromFile(myPkgPath.toString())
                Location {
                    file: "/workspace/mypkg/BUILD".to_owned(),
                    line: 0,
                    column: 0,
                },
                /* interior_call_stack= */ None,
            );
            if is_test_rule(&Target::Rule(Arc::new(rule))) {
                assert_attr(rule_class, "tags", Type::StringList);
                assert_attr(rule_class, "size", Type::String);
                assert_attr(rule_class, "flaky", Type::Boolean);
                assert_attr(rule_class, "shard_count", Type::Integer);
                assert_attr(rule_class, "local", Type::Boolean);
            }
        }
    }
}

mod package_test {
    //! Java's `PackageTest`: a `Package.Builder` driven directly, with a native test rule class.
    //!
    //! Java: src/test/java/com/google/devtools/build/lib/packages/PackageTest.java

    use std::sync::Arc;

    use blaze_cmdline::repository_mapping::EMPTY;
    use blaze_cmdline::{Label, PackageIdentifier};
    use blaze_events::StoredEventHandler;
    use blaze_packages::attribute::attr;
    use blaze_packages::package::{
        Package, PackageLimits, PackageSettings, TargetDefinitionContext,
    };
    use blaze_packages::rule_class::starlark_callable::StarlarkCallable;
    use blaze_packages::rule_class::{RuleClass, RuleClassBuilder, RuleClassType};
    use blaze_packages::target::{Rule, RuleOrMacroInstance};
    use blaze_packages::types::{AttrValue, Type};
    use blaze_vfs::in_memory_fs::InMemoryFileSystem;
    use blaze_vfs::{DigestHashFunction, PathFragment, Root, RootedPath};
    use starlark::values::FrozenHeap;

    /// `FAUX_TEST_CLASS`. `setConfiguredTargetFunction(mock(StarlarkCallable.class))`: a value of
    /// `heap` stands for the mock, which the tests never call.
    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageTest.java:47 PackageTest.FAUX_TEST_CLASS
    fn faux_test_class(heap: &FrozenHeap) -> Arc<RuleClass> {
        Arc::new(
            RuleClassBuilder::new(
                "faux_test",
                RuleClassType::Test,
                /* starlark= */ false,
                &[],
            )
            .add_attribute(
                attr("tags", Type::StringList)
                    .nonconfigurable("tags aren't")
                    .build(),
            )
            .add_attribute(
                attr("size", Type::String)
                    .nonconfigurable("size isn't")
                    .build(),
            )
            .add_attribute(attr("timeout", Type::String).build())
            .add_attribute(attr("flaky", Type::Boolean).build())
            .add_attribute(attr("shard_count", Type::Integer).build())
            .add_attribute(attr("local", Type::Boolean).build())
            .set_configured_target_function(StarlarkCallable::new(heap.alloc("mock")))
            .build(),
        )
    }

    fn label(s: &str) -> Label {
        Label::parse_canonical_unchecked(s)
    }

    fn labels(v: &[&Label]) -> Vec<Label> {
        v.iter().map(|l| (*l).clone()).collect()
    }

    fn tags(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    /// `rule.setAttributeValue(FAUX_TEST_CLASS...getAttributeByName("tags"), tags, true)`.
    fn set_tags(rule: &mut Rule, rule_class: &RuleClass, values: &[&str]) {
        let tags_attr = rule_class
            .get_attribute_provider()
            .get_attribute_by_name("tags")
            .clone();
        rule.set_attribute_value(
            &tags_attr,
            Some(AttrValue::StringList(tags(values))),
            /* explicit= */ true,
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageTest.java:172 PackageTest.pkgBuilder
    fn pkg_builder(name: &str) -> TargetDefinitionContext {
        let file_system: blaze_vfs::FileSystemRef =
            Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let root = Root::from_path(blaze_vfs::Path::create_from_str(
            "/irrelevantRoot",
            &file_system,
        ));
        Package::new_package_builder(
            PackageSettings::default(),
            PackageIdentifier::create_in_main_repo_str(name),
            /* filename= */
            RootedPath::to_rooted_path(root, &PathFragment::create(&format!("{name}/BUILD"))),
            "workspace".to_owned(),
            None,
            None,
            /* no_implicit_file_export= */ true,
            // StarlarkSemantics.DEFAULT.getBool(INCOMPATIBLE_SIMPLIFY_UNCONDITIONAL_SELECTS_IN_RULE_ATTRS):
            // BuildLanguageOptions.java:755 defaultValue = "true".
            /* simplify_unconditional_selects_in_rule_attrs= */
            true,
            /* repository_mapping= */ EMPTY.clone(),
            /* main_repository_mapping= */ EMPTY.clone(),
            blaze_packages::package::package_overhead_estimator::NOOP_ESTIMATOR.clone(),
            /* cpu_bound_semaphore= */ None,
            /* generator_map= */ None,
            /* config_setting_visibility_policy= */ None,
            /* enable_name_conflict_checking= */ true,
            /* track_full_macro_information= */ false,
            PackageLimits::default(),
        )
    }

    /// `addRule(pkgBuilder, label, ruleClass)`, with `tags` set before the rule is added (Java
    /// sets them on the added rule; buildPartial reads them only later).
    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageTest.java:197 PackageTest.addRule
    fn add_rule(
        pkg_builder: &mut TargetDefinitionContext,
        label: &Label,
        rule_class: &Arc<RuleClass>,
        tag_values: Option<&[&str]>,
    ) {
        let mut rule =
            pkg_builder.create_rule(label.clone(), rule_class, /* thread_call_stack= */ &[]);
        rule.populate_output_files(
            &StoredEventHandler::new(),
            &pkg_builder.get_package_identifier().clone(),
        )
        .unwrap();
        if let Some(values) = tag_values {
            set_tags(&mut rule, rule_class, values);
        }
        pkg_builder.add_rule(Arc::new(rule)).unwrap();
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageTest.java:67 PackageTest.testBuildPartialPopulatesImplicitTestSuiteIgnoresManualTests
    #[test]
    fn test_build_partial_populates_implicit_test_suite_ignores_manual_tests() {
        let heap = FrozenHeap::new();
        let faux_test_class = faux_test_class(&heap);
        let mut pkg_builder = pkg_builder("test_pkg");
        let test_label = label("//test_pkg:my_test");
        add_rule(&mut pkg_builder, &test_label, &faux_test_class, None);

        let manual_test_label = label("//test_pkg:my_manual_test");
        add_rule(
            &mut pkg_builder,
            &manual_test_label,
            &faux_test_class,
            Some(&["manual"]),
        );

        let tagged_test_label = label("//test_pkg:my_tagged_test");
        add_rule(
            &mut pkg_builder,
            &tagged_test_label,
            &faux_test_class,
            Some(&["tag1"]),
        );

        let tagged_manual_test_label = label("//test_pkg:my_tagged_manual_test");
        add_rule(
            &mut pkg_builder,
            &tagged_manual_test_label,
            &faux_test_class,
            Some(&["manual", "tag1"]),
        );

        let all_tests = pkg_builder.get_test_suite_implicit_tests_ref(/* tags= */ &[]);
        let tag1_tests = pkg_builder.get_test_suite_implicit_tests_ref(&tags(&["tag1"]));

        pkg_builder.build_partial().unwrap();

        // containsExactly (any order).
        let mut all = all_tests.read().clone();
        all.sort();
        let mut expected = labels(&[&test_label, &tagged_test_label]);
        expected.sort();
        assert_eq!(all, expected);
        assert_eq!(*tag1_tests.read(), labels(&[&tagged_test_label]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageTest.java:103 PackageTest.testBuildPartialPopulatesImplicitTestSuiteValueOnlyForRequestedTags
    #[test]
    fn test_build_partial_populates_implicit_test_suite_value_only_for_requested_tags() {
        let heap = FrozenHeap::new();
        let faux_test_class = faux_test_class(&heap);
        let mut pkg_builder = pkg_builder("test_pkg");
        let tag1_label = label("//test_pkg:my_test_tag_1");
        add_rule(
            &mut pkg_builder,
            &tag1_label,
            &faux_test_class,
            Some(&["tag1"]),
        );

        let tag2_label = label("//test_pkg:my_test_tag_2");
        add_rule(
            &mut pkg_builder,
            &tag2_label,
            &faux_test_class,
            Some(&["tag2"]),
        );

        let result = pkg_builder.get_test_suite_implicit_tests_ref(&tags(&["tag1"]));

        pkg_builder.build_partial().unwrap();

        assert_eq!(*result.read(), labels(&[&tag1_label]));

        // Neither "tag2" nor empty (all tags) were requested before buildPartial, so they weren't
        // accumulated.
        assert!(
            pkg_builder
                .get_test_suite_implicit_tests_ref(&tags(&["tag2"]))
                .read()
                .is_empty()
        );
        assert!(
            pkg_builder
                .get_test_suite_implicit_tests_ref(/* tags= */ &[])
                .read()
                .is_empty()
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageTest.java:133 PackageTest.testBuildPartialPopulatesImplicitTestSuitesMatchingTags
    #[test]
    fn test_build_partial_populates_implicit_test_suites_matching_tags() {
        let heap = FrozenHeap::new();
        let faux_test_class = faux_test_class(&heap);
        let mut pkg_builder = pkg_builder("test_pkg");
        let matching_label = label("//test_pkg:matching");
        add_rule(
            &mut pkg_builder,
            &matching_label,
            &faux_test_class,
            Some(&["tag1"]),
        );

        let excluded_label = label("//test_pkg:excluded");
        add_rule(
            &mut pkg_builder,
            &excluded_label,
            &faux_test_class,
            Some(&["tag1", "tag2"]),
        );

        let result = pkg_builder.get_test_suite_implicit_tests_ref(&tags(&["tag1", "-tag2"]));

        pkg_builder.build_partial().unwrap();
        assert_eq!(*result.read(), labels(&[&matching_label]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageTest.java:156 PackageTest.testBuildPartialPopulatesImplicitTestSuiteValueIdempotently
    #[test]
    fn test_build_partial_populates_implicit_test_suite_value_idempotently() {
        let heap = FrozenHeap::new();
        let faux_test_class = faux_test_class(&heap);
        let mut pkg_builder = pkg_builder("test_pkg");
        let test_label = label("//test_pkg:my_test");
        add_rule(&mut pkg_builder, &test_label, &faux_test_class, None);

        // Ensure targets are accumulated.
        let result = pkg_builder.get_test_suite_implicit_tests_ref(/* tags= */ &[]);

        pkg_builder.build_partial().unwrap();
        assert_eq!(*result.read(), labels(&[&test_label]));

        // Multiple calls are valid - make sure they're safe.
        pkg_builder.build_partial().unwrap();
        assert_eq!(*result.read(), labels(&[&test_label]));
    }
}
