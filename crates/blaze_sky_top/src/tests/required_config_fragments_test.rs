//! Port of `src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java`
//! (a `BuildViewTestCase`): `RequiredFragmentsUtil` and the `RequiredConfigFragmentsProvider` of
//! rules and aspects.
//!
//! Java's test class builds its own rule class provider (`createRuleClassProvider`): the standard
//! rules plus the test rules `requires_fragment_a`, `requires_fragment_b`, a rule attaching the
//! native aspect `AspectWithConfigFragmentRequirements`, and the fragments `TestFragmentA` (with
//! options `AOptions`) and `TestFragmentB`. Every test case here is built with it
//! ([`new_test_case`]).
//!
//! The provider names a class where Java holds the `Class`: an options class, and a fragment
//! class it takes from somewhere other than a rule's or aspect's fragment policy, by
//! `ClassName.getSimpleNameWithOuter` (`RequiredConfigFragmentsTest$AOptions`); a fragment class
//! from a policy by the policy's name, `Class.getSimpleName` (`TestFragmentA`).
//!
//! Java runs the parameterized tests (`@TestParameter`) once per value; each value is one Rust
//! test here, named after the Java method with the value as a suffix.

use std::any::Any;
use std::sync::{Arc, LazyLock};

use blaze_analysis::configured_aspect::{ConfiguredAspect, ConfiguredAspectBuilder};
use blaze_analysis::configured_aspect_factory::ConfiguredAspectFactory;
use blaze_analysis::configured_rule_class_provider::{
    CreateConfiguredTargetError, RuleConfiguredTargetFactory,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::providers::file_provider::RunfilesProvider;
use blaze_analysis::providers::required_config_fragments_provider::{
    RequiredConfigFragmentsProvider, RequiredConfigFragmentsProviderBuilder,
};
use blaze_analysis::rule::{RuleConfiguredTargetBuilder, RuleContext};
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::{
    Fragment, FragmentClass, FragmentClassInfo, InvalidConfigurationException,
};
use blaze_build_config::fragment_options_class::FragmentOptionsClassInfo;
use blaze_cmdline::{Label, RepositoryName};
use blaze_optdefs::fragment::FragmentOptions;
use blaze_options::options;
use blaze_packages::aspect::{AspectClass, AspectDefinition, AspectParameters, NativeAspectClass};
use blaze_packages::attribute::attr;
use blaze_packages::native_rules::base_rule_classes::NativeBuildRule;
use blaze_packages::native_rules::{
    RuleDefinition, RuleDefinitionEnvironment, RuleDefinitionMetadata,
};
use blaze_packages::rule_class::{RuleClass, RuleClassBuilder};
use blaze_packages::types::{FileTypeSet, Type};

use crate::testing::BuildViewTestCase;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, NativeRuleDefinition, TestRuleClassProvider,
    attribute,
};

/// `RequiredConfigFragmentsTest.AOptions.class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:54 RequiredConfigFragmentsTest.AOptions
static A_OPTIONS: FragmentOptionsClassInfo = FragmentOptionsClassInfo::of::<AOptions>(
    "com.google.devtools.build.lib.analysis.RequiredConfigFragmentsTest$AOptions",
);

// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:54 RequiredConfigFragmentsTest.AOptions
options! {
    pub struct AOptions {
        #[option(
            name = "a_option",
            default_value = "",
            documentation_category = UNCATEGORIZED,
            effect_tags = [UNKNOWN],
        )]
        pub a_option: String,
    }
}

impl FragmentOptions for AOptions {}

/// `RequiredConfigFragmentsTest.TestFragmentA.class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:68 RequiredConfigFragmentsTest.TestFragmentA
static TEST_FRAGMENT_A: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.analysis.RequiredConfigFragmentsTest$TestFragmentA",
    starlark_name: None,
    // @RequiresOptions(options = {AOptions.class})
    required_options: || vec![&A_OPTIONS],
    requires_starlark_options: false,
    constructor: |options| {
        let fragment: Arc<dyn Fragment> = Arc::new(TestFragmentA::new(options));
        Ok::<_, InvalidConfigurationException>(fragment)
    },
};

// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:68 RequiredConfigFragmentsTest.TestFragmentA
#[derive(Debug)]
struct TestFragmentA;

impl TestFragmentA {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:69 RequiredConfigFragmentsTest.TestFragmentA.<init>
    fn new(_options: &BuildOptions) -> TestFragmentA {
        TestFragmentA
    }
}

impl Fragment for TestFragmentA {
    fn fragment_class(&self) -> FragmentClass {
        &TEST_FRAGMENT_A
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `RequiredConfigFragmentsTest.TestFragmentB.class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:76 RequiredConfigFragmentsTest.TestFragmentB
static TEST_FRAGMENT_B: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.analysis.RequiredConfigFragmentsTest$TestFragmentB",
    starlark_name: None,
    required_options: Vec::new,
    requires_starlark_options: false,
    constructor: |options| {
        let fragment: Arc<dyn Fragment> = Arc::new(TestFragmentB::new(options));
        Ok::<_, InvalidConfigurationException>(fragment)
    },
};

// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:76 RequiredConfigFragmentsTest.TestFragmentB
#[derive(Debug)]
struct TestFragmentB;

impl TestFragmentB {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:77 RequiredConfigFragmentsTest.TestFragmentB.<init>
    fn new(_options: &BuildOptions) -> TestFragmentB {
        TestFragmentB
    }
}

impl Fragment for TestFragmentB {
    fn fragment_class(&self) -> FragmentClass {
        &TEST_FRAGMENT_B
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `TestFragmentA.class` in a rule's `requiresConfigurationFragments`: a configuration fragment
/// policy names its classes by `Class.getSimpleName` (`config_util::has_fragment_named`), and the
/// provider keeps the policy's names.
const TEST_FRAGMENT_A_NAME: &str = "TestFragmentA";
/// `TestFragmentB.class`, as [`TEST_FRAGMENT_A_NAME`].
const TEST_FRAGMENT_B_NAME: &str = "TestFragmentB";
/// `ClassName.getSimpleNameWithOuter(AOptions.class)`.
const A_OPTIONS_NAME: &str = "RequiredConfigFragmentsTest$AOptions";

/// Java `BuildViewTestCase` with this class's `createRuleClassProvider()`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:81 RequiredConfigFragmentsTest.createRuleClassProvider
fn new_test_case() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    builder.add_rule_definition(RuleThatAttachesAspect);
    builder.add_rule_definition(requires_fragment_a());
    builder.add_rule_definition(requires_fragment_b());
    builder.add_native_aspect_class(ASPECT_WITH_CONFIG_FRAGMENT_REQUIREMENTS.clone());
    builder.add_configuration_fragment(&TEST_FRAGMENT_A);
    builder.add_configuration_fragment(&TEST_FRAGMENT_B);
    TestRuleClassProvider::add_standard_rules(&mut builder);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:94 RequiredConfigFragmentsTest.REQUIRES_FRAGMENT_A
fn requires_fragment_a() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "requires_fragment_a",
            Arc::new(|builder, _env| {
                builder
                    .add(&attribute("deps", Type::LabelList, |a| {
                        a.allowed_file_types(FileTypeSet::AnyFile);
                    }))
                    .requires_configuration_fragments(&[TEST_FRAGMENT_A_NAME]);
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:104 RequiredConfigFragmentsTest.REQUIRES_FRAGMENT_B
fn requires_fragment_b() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "requires_fragment_b",
            Arc::new(|builder, _env| {
                builder.requires_configuration_fragments(&[TEST_FRAGMENT_B_NAME]);
            }),
        )
    })
}

fn required_fragments(t: &mut BuildViewTestCase, label: &str) -> RequiredConfigFragmentsProvider {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"))
        .get_provider::<RequiredConfigFragmentsProvider>()
        .unwrap_or_else(|| {
            panic!("NullPointerException: {label} has no RequiredConfigFragmentsProvider")
        })
        .clone()
}

fn aspect_required_fragments(
    t: &mut BuildViewTestCase,
    name: &str,
) -> RequiredConfigFragmentsProvider {
    t.get_aspect(name)
        .get_providers()
        .get_provider::<RequiredConfigFragmentsProvider>()
        .unwrap_or_else(|| {
            panic!("NullPointerException: {name} has no RequiredConfigFragmentsProvider")
        })
        .clone()
}

fn strings(set: &indexmap::IndexSet<String>) -> Vec<String> {
    set.iter().cloned().collect()
}

// Java: RequiredConfigFragmentsTest.provideTransitiveRequiredFragmentsMode
#[test]
fn provide_transitive_required_fragments_mode() {
    let mut t = new_test_case();
    t.use_configuration(&["--include_config_fragments_provider=transitive"]);
    t.scratch.file(
        "a/BUILD",
        &[r#"requires_fragment_b(name = "b")

requires_fragment_a(
    name = "a",
    deps = [":b"],
)
"#],
    );

    let a_transitive_fragments = required_fragments(&mut t, "//a:a");
    let fragment_classes = a_transitive_fragments.fragment_classes();
    // containsAtLeast(TestFragmentA.class, TestFragmentB.class)
    for want in [TEST_FRAGMENT_A_NAME, TEST_FRAGMENT_B_NAME] {
        assert!(
            fragment_classes.contains(want),
            "{:?} does not contain {want}",
            strings(fragment_classes)
        );
    }
}

/// The `a/BUILD` of the two `configSetting...RequiresFragment` tests.
fn write_config_settings(t: &BuildViewTestCase) {
    t.scratch.file(
        "a/BUILD",
        &[r#"config_setting(
    name = "config_on_native",
    values = {"compilation_mode": "dbg"},
)

config_setting(
    name = "config_on_a",
    values = {"a_option": "foo"},
)
"#],
    );
}

/// The assertions of the two `configSetting...RequiresFragment` tests.
fn assert_only_config_on_a_requires_a_options(t: &mut BuildViewTestCase) {
    let config_on_a = required_fragments(t, "//a:config_on_a");
    assert!(
        config_on_a.options_classes().contains(A_OPTIONS_NAME),
        "{:?} does not contain {A_OPTIONS_NAME}",
        strings(config_on_a.options_classes())
    );
    let config_on_native = required_fragments(t, "//a:config_on_native");
    assert!(
        !config_on_native.options_classes().contains(A_OPTIONS_NAME),
        "{:?} contains {A_OPTIONS_NAME}",
        strings(config_on_native.options_classes())
    );
}

// Java: RequiredConfigFragmentsTest.configSettingProvideTransitiveRequiresFragment
#[test]
fn config_setting_provide_transitive_requires_fragment() {
    let mut t = new_test_case();
    t.use_configuration(&["--include_config_fragments_provider=transitive"]);
    write_config_settings(&t);
    assert_only_config_on_a_requires_a_options(&mut t);
}

// Java: RequiredConfigFragmentsTest.provideDirectRequiredFragmentsMode
#[test]
fn provide_direct_required_fragments_mode() {
    let mut t = new_test_case();
    t.use_configuration(&["--include_config_fragments_provider=direct"]);
    t.scratch.file(
        "a/BUILD",
        &[r#"requires_fragment_b(name = "b")

requires_fragment_a(
    name = "a",
    deps = [":b"],
)
"#],
    );

    let a_direct_fragments = required_fragments(&mut t, "//a:a");
    let fragment_classes = a_direct_fragments.fragment_classes();
    assert!(
        fragment_classes.contains(TEST_FRAGMENT_A_NAME),
        "{:?} does not contain {TEST_FRAGMENT_A_NAME}",
        strings(fragment_classes)
    );
    assert!(
        !fragment_classes.contains(TEST_FRAGMENT_B_NAME),
        "{:?} contains {TEST_FRAGMENT_B_NAME}",
        strings(fragment_classes)
    );
}

// Java: RequiredConfigFragmentsTest.configSettingProvideDirectRequiresFragment
#[test]
fn config_setting_provide_direct_requires_fragment() {
    let mut t = new_test_case();
    t.use_configuration(&["--include_config_fragments_provider=direct"]);
    write_config_settings(&t);
    assert_only_config_on_a_requires_a_options(&mut t);
}

// Java: RequiredConfigFragmentsTest.requiresMakeVariablesSuppliedByDefine
#[test]
fn requires_make_variables_supplied_by_define() {
    let mut t = new_test_case();
    t.use_configuration(&[
        "--include_config_fragments_provider=direct",
        "--define",
        "myvar=myval",
    ]);
    t.scratch.file(
        "a/BUILD",
        &[r#"genrule(
    name = "myrule",
    srcs = [],
    outs = ["myrule.out"],
    cmd = "echo $(myvar) $(COMPILATION_MODE) > $@",
)
"#],
    );
    let required = required_fragments(&mut t, "//a:myrule");
    assert_eq!(strings(required.defines()), vec!["myvar".to_owned()]);
}

// Java: RequiredConfigFragmentsTest.starlarkExpandMakeVariables
#[test]
fn starlark_expand_make_variables() {
    let mut t = new_test_case();
    t.use_configuration(&[
        "--include_config_fragments_provider=direct",
        "--define=myvar=myval",
    ]);
    t.scratch.file(
        "a/defs.bzl",
        &[r#"def _impl(ctx):
    print(ctx.expand_make_variables("dummy attribute", "string with $(myvar)!", {}))

simple_rule = rule(
    implementation = _impl,
    attrs = {},
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load("//a:defs.bzl", "simple_rule")

simple_rule(name = "simple")
"#],
    );
    let required = required_fragments(&mut t, "//a:simple");
    assert_eq!(strings(required.defines()), vec!["myvar".to_owned()]);
}

// Java: RequiredConfigFragmentsTest.starlarkCtxVar
#[test]
fn starlark_ctx_var() {
    let mut t = new_test_case();
    t.use_configuration(&[
        "--include_config_fragments_provider=direct",
        "--define=required_var=1,irrelevant_var=1",
    ]);
    t.scratch.file(
        "a/defs.bzl",
        &[r#"def _impl(ctx):
    # Defined, so reported as required.
    if "required_var" not in ctx.var:
        fail("Missing required_var")

    # Not defined, so not reported as required.
    if "prohibited_var" in ctx.var:
        fail("Not allowed to set prohibited_var")

    # Present but not a define variable, so not reported as required.
    if "COMPILATION_MODE" not in ctx.var:
        fail("Missing COMPILATION_MODE")

simple_rule = rule(
    implementation = _impl,
    attrs = {},
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load("//a:defs.bzl", "simple_rule")

simple_rule(name = "simple")
"#],
    );
    let required = required_fragments(&mut t, "//a:simple");
    assert_eq!(strings(required.defines()), vec!["required_var".to_owned()]);
}

/// Not a Java test (review query-2 rounds 2 and 3, P63-1 and P63-2): `ctx.var` passed whole to a
/// native records every key, as Java's `Dict.cast`, `Type.DictType.convert` and `json.encode`
/// read `entrySet()`/`keySet()`; and `{...} == ctx.var` reads `ctx.var.get(k)` for the keys of
/// the mutable left side.
#[test]
fn starlark_ctx_var_read_whole_by_natives() {
    // (name, module-level code, implementation body, the --define keys required)
    let cases: &[(&str, &str, &str, &[&str])] = &[
        (
            "env",
            "",
            r#"    out = ctx.actions.declare_file(ctx.label.name + ".out")
    ctx.actions.run_shell(outputs = [out], command = "touch " + out.path, env = ctx.var)"#,
            &["a", "b"],
        ),
        ("json", "", "    x = json.encode(ctx.var)", &["a", "b"]),
        (
            "eq",
            "",
            "    x = {\"b\": \"2\", \"zz\": \"0\"} == ctx.var",
            &[],
        ),
        // Round 3: Type.STRING_DICT.convert(makeVariables) (StarlarkRuleContext.resolveCommand).
        (
            "resolve_command",
            "",
            "    x = ctx.resolve_command(command = \"echo x\", make_variables = ctx.var)",
            &["a", "b"],
        ),
        // Round 3: Dict.cast of the result of a provider's init (StarlarkProvider.fastcall).
        (
            "provider_init",
            "def _init(v):\n    return v\n\nP, _new_p = provider(init = _init)\n",
            "    x = P(ctx.var)",
            &["a", "b"],
        ),
    ];
    for (name, prelude, body, want) in cases {
        let mut t = new_test_case();
        t.use_configuration(&[
            "--include_config_fragments_provider=direct",
            "--define=a=1",
            "--define=b=2",
        ]);
        t.scratch.file(
            "a/defs.bzl",
            &[&format!(
                "{prelude}def _impl(ctx):\n{body}\n    return []\n\nsimple_rule = rule(implementation = _impl)\n"
            )],
        );
        t.scratch.file(
            "a/BUILD",
            &["load(\"//a:defs.bzl\", \"simple_rule\")\n\nsimple_rule(name = \"simple\")\n"],
        );
        let required = required_fragments(&mut t, "//a:simple");
        let want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(strings(required.defines()), want, "{name}");
    }
}

/// Aspect that requires fragments both in its definition and through
/// `addAspectImplSpecificRequiredConfigFragments`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:293 RequiredConfigFragmentsTest.AspectWithConfigFragmentRequirements
struct AspectWithConfigFragmentRequirements;

impl AspectWithConfigFragmentRequirements {
    /// `ClassName.getSimpleNameWithOuter(JavaConfiguration.class)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:295 RequiredConfigFragmentsTest.AspectWithConfigFragmentRequirements.REQUIRED_FRAGMENT
    const REQUIRED_FRAGMENT: &str = "JavaConfiguration";
    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:296 RequiredConfigFragmentsTest.AspectWithConfigFragmentRequirements.REQUIRED_DEFINE
    const REQUIRED_DEFINE: &str = "myvar";
}

impl NativeAspectClass for AspectWithConfigFragmentRequirements {
    /// Java `NativeAspectClass.getName`: the class's simple name.
    fn get_name(&self) -> &str {
        "AspectWithConfigFragmentRequirements"
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:299 RequiredConfigFragmentsTest.AspectWithConfigFragmentRequirements.getDefinition
    fn get_definition(&self, _params: &AspectParameters) -> Arc<AspectDefinition> {
        let mut builder = AspectDefinition::builder(AspectClass::Native(
            ASPECT_WITH_CONFIG_FRAGMENT_REQUIREMENTS.clone(),
        ));
        builder.requires_configuration_fragments(&[Self::REQUIRED_FRAGMENT]);
        builder.build()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl ConfiguredAspectFactory for AspectWithConfigFragmentRequirements {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:306 RequiredConfigFragmentsTest.AspectWithConfigFragmentRequirements.create
    fn create(
        &self,
        _target_label: &Label,
        _ct: &ConfiguredTarget,
        rule_context: &mut RuleContext,
        _params: &AspectParameters,
        _tools_repository: &RepositoryName,
    ) -> Result<Option<ConfiguredAspect>, CreateConfiguredTargetError> {
        Ok(ConfiguredAspectBuilder::new(rule_context).build()?)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:317 RequiredConfigFragmentsTest.AspectWithConfigFragmentRequirements.addAspectImplSpecificRequiredConfigFragments
    fn add_aspect_impl_specific_required_config_fragments(
        &self,
        required_fragments: &mut RequiredConfigFragmentsProviderBuilder,
    ) {
        required_fragments.add_define(Self::REQUIRED_DEFINE);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:324 RequiredConfigFragmentsTest.ASPECT_WITH_CONFIG_FRAGMENT_REQUIREMENTS
static ASPECT_WITH_CONFIG_FRAGMENT_REQUIREMENTS: LazyLock<
    Arc<AspectWithConfigFragmentRequirements>,
> = LazyLock::new(|| Arc::new(AspectWithConfigFragmentRequirements));

/// Rule that attaches [`AspectWithConfigFragmentRequirements`] to its deps.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:327 RequiredConfigFragmentsTest.RuleThatAttachesAspect
struct RuleThatAttachesAspect;

impl RuleDefinition for RuleThatAttachesAspect {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:330 RequiredConfigFragmentsTest.RuleThatAttachesAspect.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        builder
            .add(
                attr("deps", Type::LabelList)
                    .allowed_file_types(FileTypeSet::NoFile)
                    .native_aspect(ASPECT_WITH_CONFIG_FRAGMENT_REQUIREMENTS.clone()),
            )
            .build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:340 RequiredConfigFragmentsTest.RuleThatAttachesAspect.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("rule_that_attaches_aspect")
            .ancestors(&[NativeBuildRule::CLASS])
            .factory_class("RuleThatAttachesAspect")
    }

    fn definition_class(&self) -> String {
        "RuleThatAttachesAspect".to_owned()
    }
}

impl NativeRuleDefinition for RuleThatAttachesAspect {
    /// The rule is its own factory.
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some(Arc::new(RuleThatAttachesAspect))
    }
}

impl RuleConfiguredTargetFactory for RuleThatAttachesAspect {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/RequiredConfigFragmentsTest.java:350 RequiredConfigFragmentsTest.RuleThatAttachesAspect.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder.add_provider(RunfilesProvider::empty());
        Ok(builder.build()?)
    }
}

// Java: RequiredConfigFragmentsTest.aspectRequiresFragments
#[test]
fn aspect_requires_fragments() {
    let mut t = new_test_case();
    t.scratch.file(
        "a/BUILD",
        &[r#"rule_that_attaches_aspect(
    name = "parent",
    deps = [":dep"],
)

rule_that_attaches_aspect(name = "dep")
"#],
    );
    t.use_configuration(&["--include_config_fragments_provider=transitive"]);
    let required = required_fragments(&mut t, "//a:parent");
    assert!(
        required
            .fragment_classes()
            .contains(AspectWithConfigFragmentRequirements::REQUIRED_FRAGMENT),
        "{:?} does not contain {}",
        strings(required.fragment_classes()),
        AspectWithConfigFragmentRequirements::REQUIRED_FRAGMENT
    );
    // containsExactly(REQUIRED_DEFINE)
    assert_eq!(
        strings(required.defines()),
        vec![AspectWithConfigFragmentRequirements::REQUIRED_DEFINE.to_owned()]
    );
}

// Java: RequiredConfigFragmentsTest.writeStarlarkTransitionsAndAllowList
fn write_starlark_transitions_and_allow_list(t: &BuildViewTestCase) {
    t.scratch.overwrite_file(
        "tools/allowlists/function_transition_allowlist/BUILD",
        &[r#"package_group(
    name = "function_transition_allowlist",
    packages = [
        "//a/...",
    ],
)
"#],
    );
    t.scratch.file(
        "transitions/defs.bzl",
        &[r#"def _java_write_transition_impl(settings, attr):
    return {"//command_line_option:javacopt": ["foo"]}

java_write_transition = transition(
    implementation = _java_write_transition_impl,
    inputs = [],
    outputs = ["//command_line_option:javacopt"],
)

def _cpp_read_transition_impl(settings, attr):
    return {}

cpp_read_transition = transition(
    implementation = _cpp_read_transition_impl,
    inputs = ["//command_line_option:copt"],
    outputs = [],
)
"#],
    );
    t.scratch.file("transitions/BUILD", &[]);
}

// Java: RequiredConfigFragmentsTest.starlarkRuleTransitionReadsFragment
#[test]
fn starlark_rule_transition_reads_fragment() {
    let mut t = new_test_case();
    write_starlark_transitions_and_allow_list(&t);
    t.scratch.file(
        "a/defs.bzl",
        &[r#"load("//transitions:defs.bzl", "cpp_read_transition")

def _impl(ctx):
    pass

has_cpp_aware_rule_transition = rule(
    implementation = _impl,
    cfg = cpp_read_transition,
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load("//a:defs.bzl", "has_cpp_aware_rule_transition")

has_cpp_aware_rule_transition(name = "cctarget")
"#],
    );
    t.use_configuration(&["--include_config_fragments_provider=direct"]);
    let required = required_fragments(&mut t, "//a:cctarget");
    assert!(required.options_classes().contains("CppOptions"));
    assert!(!required.options_classes().contains("JavaOptions"));
}

// Java: RequiredConfigFragmentsTest.starlarkRuleTransitionWritesFragment
#[test]
fn starlark_rule_transition_writes_fragment() {
    let mut t = new_test_case();
    write_starlark_transitions_and_allow_list(&t);
    t.scratch.file(
        "a/defs.bzl",
        &[r#"load("//transitions:defs.bzl", "java_write_transition")

def _impl(ctx):
    pass

has_java_aware_rule_transition = rule(
    implementation = _impl,
    cfg = java_write_transition,
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load("//a:defs.bzl", "has_java_aware_rule_transition")

has_java_aware_rule_transition(name = "javatarget")
"#],
    );
    t.use_configuration(&["--include_config_fragments_provider=direct"]);
    let required = required_fragments(&mut t, "//a:javatarget");
    assert!(required.options_classes().contains("JavaOptions"));
    assert!(!required.options_classes().contains("CppOptions"));
}

// Java: RequiredConfigFragmentsTest.starlarkAttrTransition
#[test]
fn starlark_attr_transition() {
    let mut t = new_test_case();
    write_starlark_transitions_and_allow_list(&t);
    t.scratch.file(
        "a/defs.bzl",
        &[
            r#"load("//transitions:defs.bzl", "cpp_read_transition", "java_write_transition")

def _impl(ctx):
    pass

has_java_aware_attr_transition = rule(
    implementation = _impl,
    attrs = {
        "deps": attr.label_list(cfg = java_write_transition),
    },
)
has_cpp_aware_rule_transition = rule(
    implementation = _impl,
    cfg = cpp_read_transition,
)
"#,
        ],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load("//a:defs.bzl", "has_cpp_aware_rule_transition", "has_java_aware_attr_transition")

has_cpp_aware_rule_transition(name = "ccchild")

has_java_aware_attr_transition(
    name = "javaparent",
    deps = [":ccchild"],
)
"#],
    );
    t.use_configuration(&["--include_config_fragments_provider=direct"]);
    let required = required_fragments(&mut t, "//a:javaparent");
    // We consider the attribute transition over the parent -> child edge a property of the
    // parent.
    assert!(required.options_classes().contains("JavaOptions"));
    // But not the child's rule transition.
    assert!(!required.options_classes().contains("CppOptions"));
}

// Java: RequiredConfigFragmentsTest.aspectInheritsTransitiveFragmentsFromBaseCT
fn aspect_inherits_transitive_fragments_from_base_ct(setting: &str) {
    let mut t = new_test_case();
    write_starlark_transitions_and_allow_list(&t);
    t.scratch.file(
        "a/defs.bzl",
        &[r#"A1Info = provider()

def _a1_impl(target, ctx):
    return []

a1 = aspect(implementation = _a1_impl)

def _java_depender_impl(ctx):
    return []

java_depender = rule(
    implementation = _java_depender_impl,
    fragments = ["java"],
    attrs = {},
)

def _r_impl(ctx):
    return []

r = rule(
    implementation = _r_impl,
    attrs = {"dep": attr.label(aspects = [a1])},
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load(":defs.bzl", "java_depender", "r")

java_depender(name = "lib")

r(
    name = "r",
    dep = ":lib",
)
"#],
    );
    t.use_configuration(&[&format!("--include_config_fragments_provider={setting}")]);
    t.get_configured_target("//a:r");
    let required = aspect_required_fragments(&mut t, "//a:defs.bzl%a1");
    if setting == "TRANSITIVE" {
        assert!(required.fragment_classes().contains("JavaConfiguration"));
    } else {
        assert!(!required.fragment_classes().contains("JavaConfiguration"));
    }
}

#[test]
fn aspect_inherits_transitive_fragments_from_base_ct_direct() {
    aspect_inherits_transitive_fragments_from_base_ct("DIRECT");
}

#[test]
fn aspect_inherits_transitive_fragments_from_base_ct_transitive() {
    aspect_inherits_transitive_fragments_from_base_ct("TRANSITIVE");
}

// Java: RequiredConfigFragmentsTest.aspectInheritsTransitiveFragmentsFromRequiredAspect
fn aspect_inherits_transitive_fragments_from_required_aspect(setting: &str) {
    let mut t = new_test_case();
    t.scratch.file(
        "a/defs.bzl",
        &[r#"A1Info = provider()

def _a1_impl(target, ctx):
    return A1Info(var = ctx.var.get("my_var", "0"))

a1 = aspect(implementation = _a1_impl, provides = [A1Info])

A2Info = provider()

def _a2_impl(target, ctx):
    return A2Info()

a2 = aspect(implementation = _a2_impl, required_aspect_providers = [A1Info])

def _simple_rule_impl(ctx):
    return []

simple_rule = rule(
    implementation = _simple_rule_impl,
    attrs = {},
)

def _r_impl(ctx):
    return []

r = rule(
    implementation = _r_impl,
    attrs = {"dep": attr.label(aspects = [a1, a2])},
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load(":defs.bzl", "r", "simple_rule")

simple_rule(name = "lib")

r(
    name = "r",
    dep = ":lib",
)
"#],
    );
    t.use_configuration(&[
        &format!("--include_config_fragments_provider={setting}"),
        "--define",
        "my_var=1",
    ]);
    t.get_configured_target("//a:r");
    let required = aspect_required_fragments(&mut t, "//a:defs.bzl%a2");
    if setting == "TRANSITIVE" {
        assert!(required.defines().contains("my_var"));
    } else {
        assert!(!required.defines().contains("my_var"));
    }
}

#[test]
fn aspect_inherits_transitive_fragments_from_required_aspect_direct() {
    aspect_inherits_transitive_fragments_from_required_aspect("DIRECT");
}

#[test]
fn aspect_inherits_transitive_fragments_from_required_aspect_transitive() {
    aspect_inherits_transitive_fragments_from_required_aspect("TRANSITIVE");
}

// Java: RequiredConfigFragmentsTest.invalidStarlarkFragmentsFiltered
#[test]
fn invalid_starlark_fragments_filtered() {
    let mut t = new_test_case();
    t.scratch.file(
        "a/defs.bzl",
        &[r#"def _my_rule_impl(ctx):
    pass

my_rule = rule(implementation = _my_rule_impl, fragments = ["java", "doesnotexist"])
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load(":defs.bzl", "my_rule")

my_rule(name = "example")
"#],
    );
    t.use_configuration(&["--include_config_fragments_provider=direct"]);
    let required = required_fragments(&mut t, "//a:example");
    assert!(required.fragment_classes().contains("JavaConfiguration"));
}

// Java: RequiredConfigFragmentsTest.aspectInErrorWithAllowAnalysisFailures
#[test]
fn aspect_in_error_with_allow_analysis_failures() {
    let mut t = new_test_case();
    t.scratch.file(
        "a/defs.bzl",
        &[r#"def _error_aspect_impl(target, ctx):
    fail(ctx.var["FAIL_MESSAGE"])

error_aspect = aspect(implementation = _error_aspect_impl)

def _my_rule_impl(ctx):
    pass

my_rule = rule(
    implementation = _my_rule_impl,
    attrs = {"dep": attr.label(aspects = [error_aspect])},
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load(":defs.bzl", "error_aspect", "my_rule")

my_rule(name = "a")

my_rule(
    name = "b",
    dep = ":a",
)
"#],
    );
    t.use_configuration(&[
        "--allow_analysis_failures",
        "--define=FAIL_MESSAGE=abc",
        "--include_config_fragments_provider=direct",
    ]);
    t.get_configured_target("//a:b");
    let required = aspect_required_fragments(&mut t, "//a:defs.bzl%error_aspect");
    assert_eq!(strings(required.defines()), vec!["FAIL_MESSAGE".to_owned()]);
}

// Java: RequiredConfigFragmentsTest.configuredTargetInErrorWithAllowAnalysisFailures
#[test]
fn configured_target_in_error_with_allow_analysis_failures() {
    let mut t = new_test_case();
    t.scratch.file(
        "a/defs.bzl",
        &[r#"def _error_rule_impl(ctx):
    fail(ctx.var["FAIL_MESSAGE"])

error_rule = rule(implementation = _error_rule_impl)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load(":defs.bzl", "error_rule")

error_rule(name = "error")
"#],
    );
    t.use_configuration(&[
        "--allow_analysis_failures",
        "--define=FAIL_MESSAGE=abc",
        "--include_config_fragments_provider=direct",
    ]);
    let required = required_fragments(&mut t, "//a:error");
    assert_eq!(strings(required.defines()), vec!["FAIL_MESSAGE".to_owned()]);
}

// Java: RequiredConfigFragmentsTest.aliasWithSelectResolvesToConfigSetting
#[test]
fn alias_with_select_resolves_to_config_setting() {
    let mut t = new_test_case();
    t.scratch.file(
        "a/BUILD",
        &[r#"config_setting(
    name = "define_x",
    define_values = {"x": "1"},
)

config_setting(
    name = "k8",
    constraint_values = ["@platforms//cpu:x86_64"]
)

alias(
    name = "alias_to_setting",
    actual = select({":define_x": ":k8"}),
)

genrule(
    name = "gen",
    outs = ["gen.out"],
    cmd = select({":alias_to_setting": "touch $@"}),
)
"#],
    );
    t.use_configuration(&[
        "--define=x=1",
        &format!(
            "--platforms={}",
            crate::testing::analysis_mock::PLATFORM_LABEL
        ),
        "--include_config_fragments_provider=transitive",
    ]);
    let required = required_fragments(&mut t, "//a:gen");
    assert_eq!(strings(required.defines()), vec!["x".to_owned()]);
}
