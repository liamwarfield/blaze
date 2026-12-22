//! Port of `ConvenienceSymlinkTest`
//! (src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java).
//!
//! The class's `@TestParameter` is `mergedAnalysisExecution`; each case runs once per value, as
//! `<case>_merged_analysis_execution_<value>`.
//!
//! Three of the 31 cases are here. 25 set the test's options (`--output_directory_name`), which
//! the commands take from Bazel's fixed fragment list until they read the runtime's rule class
//! provider (BlazeRuntime.java:902-904, BlazeCommandUtils.java:87); three more check the
//! workspace link, named after the workspace directory, which the fixture calls `workspace`
//! where Java's is `_main` (BuildIntegrationTestCase.java:507). They are ignored in
//! blaze_buildtool/tests until then.
//!
//! PORT: Java's `getRulesModule()` override replaces the fixture's rules module
//! (`TestRuleModule`, Bazel's rules module) with `PathTestRulesModule`, whose
//! `initializeRuleClasses` first calls the replaced module's. The Rust fixture always has
//! Bazel's modules, so `PathTestRulesModule` is added after them and adds only its own rules,
//! fragment and action context.
//!
//! PORT: Java's `buildTarget` returns the `BuildResult` and throws on a failed build; here the
//! command's result is checked ([`build_ok`]) and the top-level targets come from
//! [`BuildIntegrationTestCase::get_actual_targets`].

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use blaze_analysis::config::transitions::{
    ConfigurationTransition, NativeTestTransitionFactory, NativeTransition,
};
use blaze_build_config::build_options::{BuildOptions, BuildOptionsView};
use blaze_build_config::fragment::{
    AddToMnemonicException, Fragment, FragmentClass, FragmentClassInfo,
    InvalidConfigurationException, OutputDirectoriesContext,
};
use blaze_build_config::fragment_options_class::{FragmentOptionsClass, FragmentOptionsClassInfo};
use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventHandler;
use blaze_exec::actions::action_execution::ActionContextRef;
use blaze_exec::analysis::actions::file_write_action_context::FileWriteActionContext;
use blaze_exec::analysis::actions::file_write_strategy::FileWriteStrategy;
use blaze_exec::exec::exec_command_environment::ExecCommandEnvironment;
use blaze_optdefs::fragment::FragmentOptions;
use blaze_options::options;
use blaze_packages::attribute::{
    AttributeMap, ImplicitOutputsFunction, NonconfigurableAttributeMapper, TransitionFactory,
};
use blaze_packages::types::{AttrValue, FileTypeSet, Type};
use blaze_runtime::module::BlazeModule;
use blaze_sky_top::rule_class_providers::ConfiguredRuleClassProviderBuilder;
use blaze_sky_top::testing::test_rule_class_provider::{MockRule, attribute};

/// `TestConstants.WORKSPACE_NAME`.
const WORKSPACE_NAME: &str = "_main";

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:67 ConvenienceSymlinkTest.PathTestOptions
options! {
    /// Test options that change the output directory.
    pub struct PathTestOptions {
        #[option(
            name = "output_directory_name",
            default_value = "default",
            documentation_category = UNCATEGORIZED,
            effect_tags = [AFFECTS_OUTPUTS],
            help = "",
        )]
        pub output_directory_name: String,

        #[option(
            name = "useless_option",
            default_value = "default",
            documentation_category = UNCATEGORIZED,
            effect_tags = [NO_OP],
            help = "",
        )]
        pub useless_option: String,
    }
}

impl FragmentOptions for PathTestOptions {}

/// `PathTestOptions.class`.
static PATH_TEST_OPTIONS: FragmentOptionsClassInfo = FragmentOptionsClassInfo::of::<PathTestOptions>(
    "com.google.devtools.build.lib.buildtool.ConvenienceSymlinkTest$PathTestOptions",
);

fn path_test_options_class() -> FragmentOptionsClass {
    &PATH_TEST_OPTIONS
}

/// `options.get(PathTestOptions.class)`.
fn path_test_options(options: &BuildOptions) -> &PathTestOptions {
    options
        .get_dyn(path_test_options_class())
        .expect("NullPointerException: PathTestOptions")
        .as_any()
        .downcast_ref::<PathTestOptions>()
        .expect("class matches")
}

fn path_test_options_mut(options: &mut BuildOptions) -> &mut PathTestOptions {
    options
        .get_dyn_mut(path_test_options_class())
        .expect("NullPointerException: PathTestOptions")
        .as_any_mut()
        .downcast_mut::<PathTestOptions>()
        .expect("class matches")
}

/// `PathTestConfiguration.class`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:85 ConvenienceSymlinkTest.PathTestConfiguration
static PATH_TEST_CONFIGURATION: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.buildtool.ConvenienceSymlinkTest$PathTestConfiguration",
    starlark_name: None,
    // @RequiresOptions(options = {PathTestOptions.class})
    required_options: || vec![&PATH_TEST_OPTIONS],
    requires_starlark_options: false,
    constructor: create_path_test_configuration,
};

fn create_path_test_configuration(
    options: &BuildOptions,
) -> Result<Arc<dyn Fragment>, InvalidConfigurationException> {
    let fragment: Arc<dyn Fragment> = Arc::new(PathTestConfiguration::new(options));
    Ok(fragment)
}

/// The test fragment: puts `--output_directory_name` into the output path.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:85 ConvenienceSymlinkTest.PathTestConfiguration
#[derive(Debug)]
struct PathTestConfiguration {
    output_directory_name: String,
}

impl PathTestConfiguration {
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:88 ConvenienceSymlinkTest.PathTestConfiguration.<init>
    fn new(build_options: &BuildOptions) -> PathTestConfiguration {
        PathTestConfiguration {
            output_directory_name: path_test_options(build_options)
                .output_directory_name
                .clone(),
        }
    }
}

impl Fragment for PathTestConfiguration {
    fn fragment_class(&self) -> FragmentClass {
        &PATH_TEST_CONFIGURATION
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:93 ConvenienceSymlinkTest.PathTestConfiguration.processForOutputPathMnemonic
    fn process_for_output_path_mnemonic(
        &self,
        ctx: &mut dyn OutputDirectoriesContext,
    ) -> Result<(), AddToMnemonicException> {
        ctx.mark_as_explicit_in_output_path_for("output_directory_name");
        ctx.add_to_mnemonic(Some(&self.output_directory_name))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The anonymous `PatchTransition` of `PathAttributeTransitionFactory.create` and
/// `PathRuleTransitionFactory.create`: sets `--output_directory_name` to `new_path`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:109 ConvenienceSymlinkTest.PathAttributeTransitionFactory.create
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:134 ConvenienceSymlinkTest.PathRuleTransitionFactory.create
#[derive(Debug)]
struct OutputDirectoryNameTransition {
    new_path: String,
}

impl NativeTransition for OutputDirectoryNameTransition {
    /// An anonymous class: its simple name is empty.
    fn get_name(&self) -> String {
        String::new()
    }

    fn requires_option_fragments(&self) -> Vec<FragmentOptionsClass> {
        vec![path_test_options_class()]
    }

    fn is_split(&self) -> bool {
        false
    }

    fn patch(&self, options: &BuildOptionsView, _event_handler: &dyn EventHandler) -> BuildOptions {
        assert!(
            options.contains(path_test_options_class()),
            "NullPointerException: PathTestOptions"
        );
        let mut clone = options.underlying().clone();
        path_test_options_mut(&mut clone).output_directory_name = self.new_path.clone();
        clone
    }
}

/// `new PathAttributeTransitionFactory(newPath)`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:100 ConvenienceSymlinkTest.PathAttributeTransitionFactory
fn path_attribute_transition_factory(new_path: &str) -> TransitionFactory {
    let new_path = new_path.to_owned();
    NativeTestTransitionFactory::attribute(
        "PathAttributeTransitionFactory",
        /* is_split= */ false,
        move |_data| {
            ConfigurationTransition::Native(Arc::new(OutputDirectoryNameTransition {
                new_path: new_path.clone(),
            }))
        },
    )
}

/// `NonconfigurableAttributeMapper.of(rule).get(name, STRING)`.
fn string_attribute(rule: &blaze_packages::target::rule::Rule, name: &str) -> String {
    match NonconfigurableAttributeMapper::of(rule).get(name, Type::String) {
        Some(AttrValue::String(value)) => value,
        other => panic!("attribute {name} of {}: {other:?}", rule.get_label()),
    }
}

/// `new PathRuleTransitionFactory()`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:131 ConvenienceSymlinkTest.PathRuleTransitionFactory
fn path_rule_transition_factory() -> TransitionFactory {
    NativeTestTransitionFactory::rule("PathRuleTransitionFactory", |rule_data| {
        let new_path = string_attribute(&rule_data.rule, "path");
        ConfigurationTransition::Native(Arc::new(OutputDirectoryNameTransition { new_path }))
    })
}

/// Sets `--useless_option`, which is not part of the output path.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:157 ConvenienceSymlinkTest.UselessOptionTransition
#[derive(Debug)]
struct UselessOptionTransition {
    new_value: String,
}

impl NativeTransition for UselessOptionTransition {
    fn get_name(&self) -> String {
        "UselessOptionTransition".to_owned()
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:165 ConvenienceSymlinkTest.UselessOptionTransition.requiresOptionFragments
    fn requires_option_fragments(&self) -> Vec<FragmentOptionsClass> {
        vec![path_test_options_class()]
    }

    fn is_split(&self) -> bool {
        false
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:170 ConvenienceSymlinkTest.UselessOptionTransition.patch
    fn patch(&self, options: &BuildOptionsView, _event_handler: &dyn EventHandler) -> BuildOptions {
        assert!(
            options.contains(path_test_options_class()),
            "NullPointerException: PathTestOptions"
        );
        let mut clone = options.underlying().clone();
        path_test_options_mut(&mut clone).useless_option = self.new_value.clone();
        clone
    }
}

/// `new UselessOptionTransitionFactory()`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:177 ConvenienceSymlinkTest.UselessOptionTransitionFactory
fn useless_option_transition_factory() -> TransitionFactory {
    NativeTestTransitionFactory::rule("UselessOptionTransitionFactory", |rule_data| {
        ConfigurationTransition::Native(Arc::new(UselessOptionTransition {
            new_value: string_attribute(&rule_data.rule, "value"),
        }))
    })
}

/// `attr("deps", LABEL_LIST).allowedFileTypes()`.
fn deps() -> blaze_packages::attribute::AttributeBuilder {
    attribute("deps", Type::LabelList, |a| {
        a.allowed_file_types(FileTypeSet::NoFile);
    })
}

/// `attr(name, STRING).mandatory().nonconfigurable("used in transition")`.
fn transition_string(name: &str) -> blaze_packages::attribute::AttributeBuilder {
    attribute(name, Type::String, |a| {
        a.mandatory().nonconfigurable("used in transition");
    })
}

fn bin_output() -> ImplicitOutputsFunction {
    ImplicitOutputsFunction::from_templates(&["%{name}.bin"])
}

/// The module of the test's rules, fragment and file write strategy.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:191 ConvenienceSymlinkTest.PathTestRulesModule
struct PathTestRulesModule;

impl BlazeModule for PathTestRulesModule {
    fn name(&self) -> &'static str {
        "ConvenienceSymlinkTest.PathTestRulesModule"
    }

    /// PORT: Java also calls `registryBuilder.restrictTo(FileWriteActionContext.class, "local")`
    /// so that the registration takes effect; the Rust registry keeps the last context
    /// registered for a type without a restriction step.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:193 ConvenienceSymlinkTest.PathTestRulesModule.registerActionContexts
    fn register_action_contexts(
        &self,
        register: &mut dyn FnMut(TypeId, ActionContextRef),
        _env: &ExecCommandEnvironment,
    ) {
        let file_write: Arc<dyn FileWriteActionContext> = Arc::new(FileWriteStrategy::new());
        register(
            TypeId::of::<Arc<dyn FileWriteActionContext>>(),
            Arc::new(file_write) as ActionContextRef,
        );
    }

    /// PORT: Java first runs `TestRuleModule.getModule().initializeRuleClasses(builder)`; the
    /// Rust fixture's own Bazel rules module has already done that (see the file comment).
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:204 ConvenienceSymlinkTest.PathTestRulesModule.initializeRuleClasses
    fn initialize_rule_classes(&self, builder: &mut ConfiguredRuleClassProviderBuilder) {
        let basic_rule = MockRule::new(|| {
            MockRule::define_custom(
                "basic_rule",
                Arc::new(|rule_builder, _env| {
                    rule_builder
                        .add(&deps())
                        .set_implicit_outputs_function(bin_output());
                }),
            )
        });
        let incoming_transition_rule = MockRule::new(|| {
            MockRule::define_custom(
                "incoming_transition_rule",
                Arc::new(|rule_builder, _env| {
                    rule_builder
                        .add(&transition_string("path"))
                        .add(&deps())
                        .set_implicit_outputs_function(bin_output())
                        .cfg(path_rule_transition_factory());
                }),
            )
        });
        let incoming_unrelated_transition_rule = MockRule::new(|| {
            MockRule::define_custom(
                "incoming_unrelated_transition_rule",
                Arc::new(|rule_builder, _env| {
                    rule_builder
                        .add(&transition_string("value"))
                        .add(&deps())
                        .set_implicit_outputs_function(bin_output())
                        .cfg(useless_option_transition_factory());
                }),
            )
        });
        let outgoing_transition_rule = MockRule::new(|| {
            MockRule::define_custom(
                "outgoing_transition_rule",
                Arc::new(|rule_builder, _env| {
                    rule_builder
                        .add(&attribute("deps", Type::LabelList, |a| {
                            a.allowed_file_types(FileTypeSet::NoFile).cfg(
                                path_attribute_transition_factory(
                                    "set_by_outgoing_transition_rule",
                                ),
                            );
                        }))
                        .set_implicit_outputs_function(bin_output());
                }),
            )
        });

        builder
            .add_configuration_fragment(&PATH_TEST_CONFIGURATION)
            .add_rule_definition(basic_rule)
            .add_rule_definition(incoming_transition_rule)
            .add_rule_definition(incoming_unrelated_transition_rule)
            .add_rule_definition(outgoing_transition_rule);
    }
}

/// The fixture with `PathTestRulesModule` and the `setupOptions` override.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:272 ConvenienceSymlinkTest.setupOptions
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:279 ConvenienceSymlinkTest.getRulesModule
fn set_up(merged_analysis_execution: bool) -> BuildIntegrationTestCase {
    let mut t = BuildIntegrationTestCase::new_with_modules(vec![Arc::new(PathTestRulesModule)]);
    t.set_setup_options_override(move |t| {
        t.add_options(&[&format!(
            "--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"
        )]);
    });
    t
}

/// `buildTarget(targets)` that Java expects not to throw.
fn build_ok(t: &mut BuildIntegrationTestCase, targets: &[&str]) {
    let result = t.build_target(targets).clone();
    assert!(
        result.is_success(),
        "build {targets:?}: {:?}\n{}",
        result.get_failure_detail(),
        t.out_err().err_as_latin1()
    );
}

/// Java `Path.getRelative`: `base` joined with `target` (an absolute `target` replaces it),
/// without a trailing separator.
fn get_relative(base: &Path, target: &Path) -> PathBuf {
    base.join(target).components().collect()
}

/// Gets a mapping from the workspace-relative paths of symlinks to the paths they point to.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:292 ConvenienceSymlinkTest.getConvenienceSymlinks
fn get_convenience_symlinks(t: &BuildIntegrationTestCase) -> BTreeMap<String, PathBuf> {
    let workspace = t.get_workspace();
    let mut symlinks = BTreeMap::new();
    for entry in std::fs::read_dir(workspace).unwrap() {
        let path = entry.unwrap().path();
        if !is_symbolic_link(&path) {
            continue;
        }
        let target = std::fs::read_link(&path).unwrap();
        symlinks.insert(
            path.strip_prefix(workspace)
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            get_relative(workspace, &target),
        );
    }
    symlinks
}

/// `path.isSymbolicLink()`.
fn is_symbolic_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// `link.createSymbolicLink(target)`.
fn create_symbolic_link(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

fn write_files_package(t: &BuildIntegrationTestCase) {
    t.write("files/BUILD", &["exports_files(['foo.txt', 'bar.txt'])"]);
    t.write(
        "files/foo.txt",
        &["This is just a test file to pretend to build."],
    );
    t.write(
        "files/bar.txt",
        &["This is just a test file to pretend to build."],
    );
}

fn write_foo_package(t: &BuildIntegrationTestCase) {
    t.write("foo/BUILD", &["exports_files(['bar.txt'])"]);
    t.write(
        "foo/bar.txt",
        &["This is just a test file to pretend to build."],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:308 ConvenienceSymlinkTest.sanityCheckFilesHaveNullConfigurations
fn sanity_check_files_have_null_configurations(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    // Other tests in this file expect that files will have a null configuration.
    write_files_package(&t);
    build_ok(&mut t, &["//files:foo.txt", "//files:bar.txt"]);

    let actual: BTreeMap<String, Option<_>> = t
        .get_actual_targets()
        .iter()
        .map(|target| {
            (
                target.get_label().to_string(),
                target.get_configuration_key(),
            )
        })
        .collect();
    let expected: BTreeMap<String, Option<_>> = [
        ("//files:foo.txt".to_owned(), None),
        ("//files:bar.txt".to_owned(), None),
    ]
    .into_iter()
    .collect();
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1180 ConvenienceSymlinkTest.symlinkPrefix_specialNoCreateValue_doesNotCreateOrDeleteSymlinks
fn symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&["--symlink_prefix=/"]);

    write_foo_package(&t);

    // This will be a preexisting symlink and when --symlink_prefix=/ is used, assert that this
    // preexisting symlink still exists.
    let bin_link = t.get_workspace().join(format!("blaze-{WORKSPACE_NAME}"));
    create_symbolic_link(&bin_link, Path::new("foo"));

    build_ok(&mut t, &["//foo:bar.txt"]);

    let symlinks = get_convenience_symlinks(&t);
    assert!(symlinks.contains_key(&format!("blaze-{WORKSPACE_NAME}")));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1198 ConvenienceSymlinkTest.convenienceSymlinks_ignore_leaveSymlinksUntouched
fn convenience_symlinks_ignore_leave_symlinks_untouched(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&["--experimental_convenience_symlinks=ignore"]);

    write_foo_package(&t);
    build_ok(&mut t, &["//foo:bar.txt"]);

    // This will be a preexisting symlink that will remain after the build
    let bin_link = t.get_workspace().join(format!("blaze-{WORKSPACE_NAME}"));
    create_symbolic_link(&bin_link, Path::new("foo"));

    let symlinks = get_convenience_symlinks(&t);
    assert!(symlinks.contains_key(&format!("blaze-{WORKSPACE_NAME}")));
}

/// Each case once per `mergedAnalysisExecution`.
macro_rules! parameterized {
    ($($case:ident => $false_name:ident, $true_name:ident;)*) => {
        $(
            #[test]
            fn $false_name() {
                $case(false);
            }

            #[test]
            fn $true_name() {
                $case(true);
            }
        )*
    };
}

parameterized! {
    sanity_check_files_have_null_configurations => sanity_check_files_have_null_configurations_merged_analysis_execution_false, sanity_check_files_have_null_configurations_merged_analysis_execution_true;
    symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks => symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks_merged_analysis_execution_false, symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks_merged_analysis_execution_true;
    convenience_symlinks_ignore_leave_symlinks_untouched => convenience_symlinks_ignore_leave_symlinks_untouched_merged_analysis_execution_false, convenience_symlinks_ignore_leave_symlinks_untouched_merged_analysis_execution_true;
}
