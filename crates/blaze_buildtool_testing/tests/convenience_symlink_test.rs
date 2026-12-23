//! Port of `ConvenienceSymlinkTest`
//! (src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java).
//!
//! The class's `@TestParameter` is `mergedAnalysisExecution`; each case runs once per value, as
//! `<case>_merged_analysis_execution_<value>`.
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

use std::any::Any;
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
use blaze_cmdline::repository_name::MAIN;
use blaze_events::EventHandler;
use blaze_exec::analysis::actions::file_write_action_context::FileWriteActionContext;
use blaze_exec::analysis::actions::file_write_strategy::FileWriteStrategy;
use blaze_exec::exec::exec_command_environment::ExecCommandEnvironment;
use blaze_optdefs::fragment::FragmentOptions;
use blaze_options::options;
use blaze_packages::attribute::{
    AttributeMap, ImplicitOutputsFunction, NonconfigurableAttributeMapper, TransitionFactory,
};
use blaze_packages::types::{AttrValue, FileTypeSet, Type};
use blaze_runtime::module::{BlazeModule, OptionsSupplier};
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

impl OptionsSupplier for PathTestRulesModule {}

impl BlazeModule for PathTestRulesModule {
    fn name(&self) -> &'static str {
        "ConvenienceSymlinkTest.PathTestRulesModule"
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:193 ConvenienceSymlinkTest.PathTestRulesModule.registerActionContexts
    fn register_action_contexts(
        &self,
        registry_builder: &mut blaze_exec::exec::module_action_context_registry::Builder,
        _env: &ExecCommandEnvironment,
    ) -> Result<(), blaze_exec::exec::spawn_strategy_registry::AbruptExitException> {
        use blaze_buildtool::runtime::standalone_module::file_write_action_context_type;
        let file_write: Arc<dyn FileWriteActionContext> = Arc::new(FileWriteStrategy::new());
        registry_builder.register(
            file_write_action_context_type(),
            blaze_exec::exec::module_action_context_registry::RegisteredContext::new(
                Arc::new(file_write),
                "FileWriteStrategy",
            ),
            &[],
        );
        registry_builder.restrict_to(file_write_action_context_type(), "local");
        Ok(())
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

/// `getExecRoot()`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:283 ConvenienceSymlinkTest.getExecRoot
fn get_exec_root(t: &BuildIntegrationTestCase) -> PathBuf {
    t.get_exec_root()
}

/// `getOutputPath()`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:287 ConvenienceSymlinkTest.getOutputPath
fn get_output_path(t: &BuildIntegrationTestCase) -> PathBuf {
    t.get_output_path()
}

/// `getTargetConfiguration().getCpu()`.
fn target_cpu(t: &BuildIntegrationTestCase) -> String {
    t.get_target_configuration()
        .expect("the last build has a configuration")
        .get_cpu()
        .to_owned()
}

/// `getOutputPath().getRelative(<cpu>-fastbuild-<name>/<dir>)`.
fn config_dir(t: &BuildIntegrationTestCase, name: &str, dir: &str) -> PathBuf {
    get_output_path(t).join(format!("{}-fastbuild-{name}/{dir}", target_cpu(t)))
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

/// A map from `(name, path)` pairs (Truth's `containsExactly` on a map).
fn map_of(entries: Vec<(String, PathBuf)>) -> BTreeMap<String, PathBuf> {
    let map: BTreeMap<String, PathBuf> = entries.iter().cloned().collect();
    assert_eq!(map.len(), entries.len(), "duplicate key in {entries:?}");
    map
}

/// `path.exists(Symlinks.NOFOLLOW)`.
fn exists_no_follow(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// `path.isSymbolicLink()`.
fn is_symbolic_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// `path.isFile(Symlinks.NOFOLLOW)`.
fn is_file_no_follow(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// `path.isDirectory(Symlinks.NOFOLLOW)`.
fn is_directory_no_follow(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir())
}

/// `link.createSymbolicLink(target)`.
fn create_symbolic_link(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// `FileSystemUtils.writeIsoLatin1(path, content)`.
fn write_iso_latin1(path: &Path, content: &str) {
    std::fs::write(path, content).unwrap();
}

/// The prefixed links of the five convenience symlinks: bin, genfiles, testlogs, the workspace
/// (exec root) and out.
fn links(t: &BuildIntegrationTestCase, prefix: &str) -> [PathBuf; 5] {
    let workspace = t.get_workspace();
    [
        workspace.join(format!("{prefix}bin")),
        workspace.join(format!("{prefix}genfiles")),
        workspace.join(format!("{prefix}testlogs")),
        workspace.join(format!("{prefix}{WORKSPACE_NAME}")),
        workspace.join(format!("{prefix}out")),
    ]
}

/// Puts symlinks at bin, genfiles and testlogs into `config` to simulate a prior build.
fn simulate_prior_build(t: &BuildIntegrationTestCase, prefix: &str, config: &Path) -> [PathBuf; 3] {
    let [bin_link, genfiles_link, testlogs_link, _, _] = links(t, prefix);
    create_symbolic_link(&bin_link, &config.join("bin"));
    create_symbolic_link(&genfiles_link, &config.join("genfiles"));
    create_symbolic_link(&testlogs_link, &config.join("testlogs"));
    [bin_link, genfiles_link, testlogs_link]
}

/// The two links that do not depend on the configuration, as `getConvenienceSymlinks` entries.
fn configuration_independent_links(
    t: &BuildIntegrationTestCase,
    prefix: &str,
) -> Vec<(String, PathBuf)> {
    vec![
        (format!("{prefix}{WORKSPACE_NAME}"), get_exec_root(t)),
        (format!("{prefix}out"), get_output_path(t)),
    ]
}

/// The five links of a build whose configuration's output directory is `<cpu>-fastbuild-<name>`.
fn all_links(t: &BuildIntegrationTestCase, prefix: &str, name: &str) -> BTreeMap<String, PathBuf> {
    let mut entries = vec![
        (format!("{prefix}bin"), config_dir(t, name, "bin")),
        (format!("{prefix}genfiles"), config_dir(t, name, "genfiles")),
        (format!("{prefix}testlogs"), config_dir(t, name, "testlogs")),
    ];
    entries.extend(configuration_independent_links(t, prefix));
    map_of(entries)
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

fn write_file_package(t: &BuildIntegrationTestCase) {
    t.write("file/BUILD", &["exports_files(['file'])"]);
    t.write("file/file", &["this is just a file to pretend to build"]);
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

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:327 ConvenienceSymlinkTest.sanityCheckOutputDirectory
fn sanity_check_output_directory(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    // Other tests in this file expect that changing the output_directory_name flag changes the
    // output directory of the configuration to the same value.
    // This test relies on hard-coded paths for intermediate artifacts so
    // must force output directory naming into legacy behaviors for now.
    t.add_options(&[
        "--output_directory_name=set_by_flag",
        "--compilation_mode=fastbuild",
        "--experimental_exec_configuration_distinguisher=legacy",
    ]);

    t.write(
        "path/BUILD",
        &[
            "basic_rule(name = \"from_flag\")",
            "",
            "incoming_transition_rule(",
            "    name = \"from_transition\",",
            "    path = \"set_by_transition\",",
            ")",
            "",
            "incoming_unrelated_transition_rule(",
            "    name = \"unrelated_transition\",",
            "    value = \"whatever\",",
            ")",
            "",
            "outgoing_transition_rule(name = \"outgoing_transition\")",
        ],
    );
    build_ok(
        &mut t,
        &[
            "//path:from_flag",
            "//path:from_transition",
            "//path:unrelated_transition",
            "//path:outgoing_transition",
        ],
    );

    let output_path = get_output_path(&t);
    let actual: BTreeMap<String, String> = t
        .get_actual_targets()
        .iter()
        .map(|target| {
            let configuration = t
                .get_configuration_from_last_build_result(target)
                .expect("a configured target");
            let root = PathBuf::from(
                configuration
                    .get_output_directory(&MAIN)
                    .get_root_path()
                    .get_path_string(),
            );
            (
                target.get_label().to_string(),
                root.strip_prefix(&output_path)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            )
        })
        .collect();
    let cpu = target_cpu(&t);
    let expected: BTreeMap<String, String> = [
        ("//path:from_flag", format!("{cpu}-fastbuild-set_by_flag")),
        (
            "//path:from_transition",
            format!("{cpu}-fastbuild-set_by_transition"),
        ),
        (
            "//path:unrelated_transition",
            format!("{cpu}-fastbuild-set_by_flag-ST-040655c91309"),
        ),
        (
            "//path:outgoing_transition",
            format!("{cpu}-fastbuild-set_by_flag"),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:385 ConvenienceSymlinkTest.buildingNothing_unsetsSymlinks
fn building_nothing_unsets_symlinks(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--symlink_prefix=nothing-",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    let config = t.get_output_base().join("some-imaginary-config");
    // put symlinks at the convenience symlinks spots to simulate a prior build
    let [bin_link, genfiles_link, testlogs_link] = simulate_prior_build(&t, "nothing-", &config);

    build_ok(&mut t, &[]);

    // The links that depend on the configuration are there after the build: they are made again
    // from the top-level configuration (see the expected map below).
    assert!(exists_no_follow(&bin_link));
    assert!(exists_no_follow(&genfiles_link));
    assert!(exists_no_follow(&testlogs_link));

    let mut expected = vec![
        ("nothing-bin".to_owned(), config_dir(&t, "default", "bin")),
        (
            "nothing-genfiles".to_owned(),
            config_dir(&t, "default", "bin"),
        ),
        (
            "nothing-testlogs".to_owned(),
            config_dir(&t, "default", "testlogs"),
        ),
    ];
    expected.extend(configuration_independent_links(&t, "nothing-"));
    assert_eq!(get_convenience_symlinks(&t), map_of(expected));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:427 ConvenienceSymlinkTest.buildingOnlyTargetsWithNullConfigurations_unsetsSymlinks
fn building_only_targets_with_null_configurations_unsets_symlinks(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--symlink_prefix=nulled-",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    let config = t.get_output_base().join("some-imaginary-config");
    // put symlinks at the convenience symlinks spots to simulate a prior build
    let [bin_link, genfiles_link, testlogs_link] = simulate_prior_build(&t, "nulled-", &config);

    write_files_package(&t);
    build_ok(&mut t, &["//files:foo.txt", "//files:bar.txt"]);

    // there should be nothing at any of the convenience symlinks which depend on configuration -
    // the symlinks put there during the simulated prior build should have been deleted
    assert!(!exists_no_follow(&bin_link));
    assert!(!exists_no_follow(&genfiles_link));
    assert!(!exists_no_follow(&testlogs_link));

    // the execroot and output path symlinks should have been created because they don't depend on
    // configuration, but no other symlinks should have been created
    assert_eq!(
        get_convenience_symlinks(&t),
        map_of(configuration_independent_links(&t, "nulled-"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:460 ConvenienceSymlinkTest.buildingTargetsWithDifferentOutputDirectories_unsetsSymlinksIfNoneAreTopLevel
fn building_targets_with_different_output_directories_unsets_symlinks_if_none_are_top_level(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--symlink_prefix=ambiguous-",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    let config = get_output_path(&t).join("some-imaginary-config");
    // put symlinks at the convenience symlinks spots to simulate a prior build
    let [bin_link, genfiles_link, testlogs_link] = simulate_prior_build(&t, "ambiguous-", &config);

    t.write(
        "targets/BUILD",
        &[
            "incoming_transition_rule(",
            "    name = \"config1\",",
            "    path = \"set_from_config1\",",
            ")",
            "",
            "incoming_transition_rule(",
            "    name = \"config2\",",
            "    path = \"set_from_config2\",",
            ")",
        ],
    );
    build_ok(&mut t, &["//targets:config1", "//targets:config2"]);

    // there should be nothing at any of the convenience symlinks which depend on configuration -
    // the symlinks put there during the simulated prior build should have been deleted
    assert!(!exists_no_follow(&bin_link));
    assert!(!exists_no_follow(&genfiles_link));
    assert!(!exists_no_follow(&testlogs_link));

    // the execroot and output path symlinks should have been created because they don't depend on
    // configuration, but no other symlinks should have been created
    assert_eq!(
        get_convenience_symlinks(&t),
        map_of(configuration_independent_links(&t, "ambiguous-"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:507 ConvenienceSymlinkTest.buildingTargetsWithDifferentOutputDirectories_setsSymlinksIfAnyAreTopLevel
fn building_targets_with_different_output_directories_sets_symlinks_if_any_are_top_level(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--symlink_prefix=ambiguous-",
        "--incompatible_skip_genfiles_symlink=false",
        "--incompatible_merge_genfiles_directory=false",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    let config = get_output_path(&t).join("some-imaginary-config");
    // put symlinks at the convenience symlinks spots to simulate a prior build
    simulate_prior_build(&t, "ambiguous-", &config);

    t.write(
        "targets/BUILD",
        &[
            "basic_rule(name = \"default\")",
            "",
            "incoming_transition_rule(",
            "    name = \"config1\",",
            "    path = \"set_from_config1\",",
            ")",
        ],
    );
    build_ok(&mut t, &["//targets:default", "//targets:config1"]);

    assert_eq!(
        get_convenience_symlinks(&t),
        all_links(&t, "ambiguous-", "default")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:554 ConvenienceSymlinkTest.buildingTargetsWithSameConfiguration_setsSymlinks
fn building_targets_with_same_configuration_sets_symlinks(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--symlink_prefix=same-",
        "--compilation_mode=fastbuild",
        "--incompatible_merge_genfiles_directory=false",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    t.write(
        "targets/BUILD",
        &[
            "incoming_transition_rule(",
            "    name = \"configged1\",",
            "    path = \"configured\",",
            ")",
            "",
            "incoming_transition_rule(",
            "    name = \"configged2\",",
            "    path = \"configured\",",
            ")",
        ],
    );
    build_ok(&mut t, &["//targets:configged1", "//targets:configged2"]);

    assert_eq!(
        get_convenience_symlinks(&t),
        all_links(&t, "same-", "configured")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:594 ConvenienceSymlinkTest.buildingSameConfigurationTargetsWithDifferentConfigurationDeps_setsSymlinks
fn building_same_configuration_targets_with_different_configuration_deps_sets_symlinks(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=united-",
        "--compilation_mode=fastbuild",
        "--incompatible_merge_genfiles_directory=false",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    t.write(
        "targets/BUILD",
        &[
            "outgoing_transition_rule(",
            "    name = \"configged1\",",
            "    deps = [\":alternate1\"],",
            ")",
            "",
            "outgoing_transition_rule(",
            "    name = \"configged2\",",
            "    deps = [\":alternate2\"],",
            ")",
            "",
            "basic_rule(name = \"alternate1\")",
            "",
            "incoming_transition_rule(",
            "    name = \"alternate2\",",
            "    path = \"alternate_transition\",",
            ")",
        ],
    );
    build_ok(&mut t, &["//targets:configged1", "//targets:configged2"]);

    assert_eq!(
        get_convenience_symlinks(&t),
        all_links(&t, "united-", "from_flag")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:643 ConvenienceSymlinkTest.differentConfigurationSameOutputDirectory_setsSymlinks
fn different_configuration_same_output_directory_sets_symlinks(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=unchanged-",
        "--compilation_mode=fastbuild",
        "--incompatible_merge_genfiles_directory=false",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    t.write(
        "targets/BUILD",
        &[
            "basic_rule(name = \"from_flag\")",
            "",
            "incoming_unrelated_transition_rule(",
            "    name = \"configged1\",",
            "    value = \"one_transition\",",
            ")",
            "",
            "incoming_unrelated_transition_rule(",
            "    name = \"configged2\",",
            "    value = \"alternate_transition\",",
            ")",
        ],
    );
    build_ok(
        &mut t,
        &[
            "//targets:from_flag",
            "//targets:configged1",
            "//targets:configged2",
        ],
    );

    assert_eq!(
        get_convenience_symlinks(&t),
        all_links(&t, "unchanged-", "from_flag")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:688 ConvenienceSymlinkTest.nullConfigurationWithOtherMatchingOutputDir_setsSymlinks
fn null_configuration_with_other_matching_output_dir_sets_symlinks(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=mixed-",
        "--compilation_mode=fastbuild",
        "--incompatible_merge_genfiles_directory=false",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    t.write(
        "targets/BUILD",
        &[
            "exports_files([\"null\"])",
            "",
            "basic_rule(name = \"configured1\")",
            "",
            "basic_rule(name = \"configured2\")",
        ],
    );
    t.write(
        "targets/null",
        &["This is just a test file to pretend to build."],
    );
    build_ok(
        &mut t,
        &[
            "//targets:null",
            "//targets:configured1",
            "//targets:configured2",
        ],
    );

    assert_eq!(
        get_convenience_symlinks(&t),
        all_links(&t, "mixed-", "from_flag")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:726 ConvenienceSymlinkTest.settingSymlinksReplacesSymlinksAlreadyPresent
fn setting_symlinks_replaces_symlinks_already_present(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=replaced-",
        "--compilation_mode=fastbuild",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    let links = links(&t, "replaced-");
    let original = get_output_path(&t).join("original/destination");
    for link in &links {
        create_symbolic_link(link, &original);
    }

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    // Implicitly test for symlink-ness; read_link fails if they are not symlinks.
    for link in &links {
        assert_ne!(std::fs::read_link(link).unwrap(), original, "{link:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:758 ConvenienceSymlinkTest.settingSymlinksCreatesSymlinksIfNotAlreadyPresent
fn setting_symlinks_creates_symlinks_if_not_already_present(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=created-",
        "--compilation_mode=fastbuild",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    for link in &links(&t, "created-") {
        assert!(is_symbolic_link(link), "{link:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:777 ConvenienceSymlinkTest.genfilesLink_omittedWithIncompatibleFlag
fn genfiles_link_omitted_with_incompatible_flag(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=prefix-",
        "--compilation_mode=fastbuild",
        "--incompatible_skip_genfiles_symlink=true",
    ]);

    // Simulate leftover symlink from prior build.
    let config = get_output_path(&t).join("some-imaginary-config");
    let genfiles_link = t.get_workspace().join("prefix-genfiles");
    create_symbolic_link(&genfiles_link, &config.join("genfiles"));

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    assert!(!is_symbolic_link(
        &t.get_workspace().join("prefix-genfiles")
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:796 ConvenienceSymlinkTest.genfilesLink_presentWithoutIncompatibleFlag
fn genfiles_link_present_without_incompatible_flag(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=prefix-",
        "--compilation_mode=fastbuild",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    assert!(is_symbolic_link(&t.get_workspace().join("prefix-genfiles")));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:810 ConvenienceSymlinkTest.settingSymlinksDoesNotReplaceNormalFilesAlreadyPresent
fn setting_symlinks_does_not_replace_normal_files_already_present(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=blocked-",
        "--compilation_mode=fastbuild",
    ]);

    let links = links(&t, "blocked-");
    for link in &links {
        write_iso_latin1(link, "this file is not a symlink");
    }

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    for link in &links {
        assert!(is_file_no_follow(link), "{link:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:839 ConvenienceSymlinkTest.settingSymlinksDoesNotReplaceDirectoriesAlreadyPresent
fn setting_symlinks_does_not_replace_directories_already_present(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=blocked-",
        "--compilation_mode=fastbuild",
    ]);

    let links = links(&t, "blocked-");
    for link in &links {
        std::fs::create_dir(link).unwrap();
    }

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    for link in &links {
        assert!(is_directory_no_follow(link), "{link:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:868 ConvenienceSymlinkTest.settingSymlinksReplacesSymlinksEvenIfNotPointingInsideExecRoot
fn setting_symlinks_replaces_symlinks_even_if_not_pointing_inside_exec_root(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=replaced-",
        "--compilation_mode=fastbuild",
        "--incompatible_merge_genfiles_directory=false",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    let links = links(&t, "replaced-");
    let original = PathBuf::from("/arbitrary/somewhere/else/in/the/filesystem");
    for link in &links {
        create_symbolic_link(link, &original);
    }

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    // Implicitly test for symlink-ness; read_link fails if they are not symlinks.
    let [
        bin_link,
        genfiles_link,
        testlogs_link,
        workspace_link,
        out_link,
    ] = &links;
    assert_eq!(
        std::fs::read_link(bin_link).unwrap(),
        config_dir(&t, "from_flag", "bin")
    );
    assert_eq!(
        std::fs::read_link(genfiles_link).unwrap(),
        config_dir(&t, "from_flag", "genfiles")
    );
    assert_eq!(
        std::fs::read_link(testlogs_link).unwrap(),
        config_dir(&t, "from_flag", "testlogs")
    );
    assert_eq!(
        std::fs::read_link(workspace_link).unwrap(),
        get_exec_root(&t)
    );
    assert_eq!(std::fs::read_link(out_link).unwrap(), get_output_path(&t));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:913 ConvenienceSymlinkTest.settingSymlinksCreatesDirectoriesIfNeeded
fn setting_symlinks_creates_directories_if_needed(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=created/",
        "--compilation_mode=fastbuild",
        "--incompatible_skip_genfiles_symlink=false",
    ]);

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    assert!(t.get_workspace().join("created").is_dir());
    for link in &links(&t, "created/") {
        assert!(is_symbolic_link(link), "{link:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:934 ConvenienceSymlinkTest.settingSymlinksDoesNothingWhenParentExistsAndIsNotADirectory
fn setting_symlinks_does_nothing_when_parent_exists_and_is_not_a_directory(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=blocked/",
        "--compilation_mode=fastbuild",
    ]);

    let parent_dir = t.get_workspace().join("blocked");
    write_iso_latin1(&parent_dir, "this file is not a directory");

    t.write("target/BUILD", &["basic_rule(name='target')"]);
    build_ok(&mut t, &["//target:target"]);

    assert!(is_file_no_follow(&t.get_workspace().join("blocked")));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:950 ConvenienceSymlinkTest.settingSymlinksUsesExistingOrPopulatedParentDirectoryAsNormal
fn setting_symlinks_uses_existing_or_populated_parent_directory_as_normal(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=cooperating/",
        "--compilation_mode=fastbuild",
        "--incompatible_skip_genfiles_symlink=false",
    ]);
    t.write("target/BUILD", &["basic_rule(name='target')"]);
    t.write(
        "cooperating/original",
        &["this file makes the directory come to life"],
    );
    build_ok(&mut t, &["//target:target"]);

    assert!(t.get_workspace().join("cooperating").is_dir());
    for link in &links(&t, "cooperating/") {
        assert!(is_symbolic_link(link), "{link:?}");
    }
    assert!(t.get_workspace().join("cooperating/original").is_file());
}

/// The body of `settingSymlinksIgnoresSymlinksWithDifferentPrefix` and
/// `unsettingSymlinksIgnoresSymlinksWithDifferentPrefix`, which differ in what they build.
fn symlinks_with_different_prefix_are_ignored(
    merged_analysis_execution: bool,
    write_and_build: impl FnOnce(&mut BuildIntegrationTestCase),
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=new-prefix-",
        "--compilation_mode=fastbuild",
    ]);
    let links = links(&t, "other-prefix-");

    let original = get_output_path(&t).join("original/destination");
    for link in &links {
        create_symbolic_link(link, &original);
    }

    write_and_build(&mut t);

    // Implicitly test for symlink-ness; read_link fails if they are not symlinks.
    for link in &links {
        assert_eq!(std::fs::read_link(link).unwrap(), original, "{link:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:974 ConvenienceSymlinkTest.settingSymlinksIgnoresSymlinksWithDifferentPrefix
fn setting_symlinks_ignores_symlinks_with_different_prefix(merged_analysis_execution: bool) {
    symlinks_with_different_prefix_are_ignored(merged_analysis_execution, |t| {
        t.write("target/BUILD", &["basic_rule(name='target')"]);
        build_ok(t, &["//target:target"]);
    });
}

/// The body of the two `unsettingSymlinksRemoves...` cases: `prior_links` puts symlinks at
/// the links, and after building a file the three configuration links are gone.
fn unsetting_removes_configuration_links(
    merged_analysis_execution: bool,
    prefix: &str,
    prior_links: impl FnOnce(&BuildIntegrationTestCase, &[PathBuf; 5]),
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        &format!("--symlink_prefix={prefix}"),
        "--compilation_mode=fastbuild",
        "--incompatible_skip_genfiles_symlink=false",
    ]);
    let links = links(&t, prefix);
    prior_links(&t, &links);
    let [
        bin_link,
        genfiles_link,
        testlogs_link,
        workspace_link,
        out_link,
    ] = &links;

    write_file_package(&t);
    build_ok(&mut t, &["//file:file"]);

    assert!(!exists_no_follow(bin_link));
    assert!(!exists_no_follow(genfiles_link));
    assert!(!exists_no_follow(testlogs_link));

    assert!(is_symbolic_link(workspace_link));
    assert!(is_symbolic_link(out_link));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1004 ConvenienceSymlinkTest.unsettingSymlinksRemovesConfigurationSymlinksIfAlreadyPresent
fn unsetting_symlinks_removes_configuration_symlinks_if_already_present(
    merged_analysis_execution: bool,
) {
    unsetting_removes_configuration_links(merged_analysis_execution, "deleted-", |t, _links| {
        let config = get_output_path(t).join("some-imaginary-config");
        // put symlinks at the convenience symlinks spots to simulate a prior build
        simulate_prior_build(t, "deleted-", &config);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1035 ConvenienceSymlinkTest.unsettingSymlinksSucceedsIfNotAlreadyPresent
fn unsetting_symlinks_succeeds_if_not_already_present(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=already-absent-",
        "--compilation_mode=fastbuild",
    ]);
    let [
        bin_link,
        genfiles_link,
        testlogs_link,
        workspace_link,
        out_link,
    ] = links(&t, "already-absent-");

    write_file_package(&t);
    build_ok(&mut t, &["//file:file"]);

    assert!(!exists_no_follow(&bin_link));
    assert!(!exists_no_follow(&genfiles_link));
    assert!(!exists_no_follow(&testlogs_link));

    assert!(is_symbolic_link(&workspace_link));
    assert!(is_symbolic_link(&out_link));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1059 ConvenienceSymlinkTest.unsettingSymlinksDoesNotRemoveNormalFilesAlreadyPresent
fn unsetting_symlinks_does_not_remove_normal_files_already_present(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=blocked-",
        "--compilation_mode=fastbuild",
    ]);
    let links = links(&t, "blocked-");
    for link in &links {
        write_iso_latin1(link, "this file is not a symlink");
    }

    write_file_package(&t);
    build_ok(&mut t, &["//file:file"]);

    for link in &links {
        assert!(is_file_no_follow(link), "{link:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1088 ConvenienceSymlinkTest.unsettingSymlinksDoesNotRemoveDirectoriesAlreadyPresent
fn unsetting_symlinks_does_not_remove_directories_already_present(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--output_directory_name=from_flag",
        "--symlink_prefix=blocked-",
        "--compilation_mode=fastbuild",
    ]);
    let links = links(&t, "blocked-");
    for link in &links {
        std::fs::create_dir(link).unwrap();
    }

    write_file_package(&t);
    build_ok(&mut t, &["//file:file"]);

    for link in &links {
        assert!(is_directory_no_follow(link), "{link:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1117 ConvenienceSymlinkTest.unsettingSymlinksRemovesSymlinksEvenIfNotPointingInsideExecRoot
fn unsetting_symlinks_removes_symlinks_even_if_not_pointing_inside_exec_root(
    merged_analysis_execution: bool,
) {
    unsetting_removes_configuration_links(merged_analysis_execution, "deleted-", |_t, links| {
        let original = Path::new("/arbitrary/somewhere/else/in/the/filesystem");
        for link in links {
            create_symbolic_link(link, original);
        }
    });
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1149 ConvenienceSymlinkTest.unsettingSymlinksIgnoresSymlinksWithDifferentPrefix
fn unsetting_symlinks_ignores_symlinks_with_different_prefix(merged_analysis_execution: bool) {
    symlinks_with_different_prefix_are_ignored(merged_analysis_execution, |t| {
        write_file_package(t);
        build_ok(t, &["//file:file"]);
    });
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

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1214 ConvenienceSymlinkTest.convenienceSymlinks_normal_createSymlinks
fn convenience_symlinks_normal_create_symlinks(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--symlink_prefix=test-",
        "--experimental_convenience_symlinks=normal",
    ]);

    write_foo_package(&t);
    build_ok(&mut t, &["//foo:bar.txt"]);

    let symlinks = get_convenience_symlinks(&t);
    assert!(symlinks.contains_key(&format!("test-{WORKSPACE_NAME}")));
    assert!(symlinks.contains_key("test-out"));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java:1227 ConvenienceSymlinkTest.convenienceSymlinks_clean_deletesAndDoesNotCreateSymlinks
fn convenience_symlinks_clean_deletes_and_does_not_create_symlinks(
    merged_analysis_execution: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[
        "--symlink_prefix=test-",
        "--experimental_convenience_symlinks=clean",
    ]);

    write_foo_package(&t);

    // This will be a preexisting symlink that will be deleted after the build
    let bin_link = t.get_workspace().join(format!("test-{WORKSPACE_NAME}"));
    create_symbolic_link(&bin_link, Path::new("foo"));

    build_ok(&mut t, &["//foo:bar.txt"]);

    let symlinks = get_convenience_symlinks(&t);
    assert!(!symlinks.contains_key(&format!("test-{WORKSPACE_NAME}")));
    assert!(!symlinks.contains_key("test-out"));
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
    sanity_check_output_directory => sanity_check_output_directory_merged_analysis_execution_false, sanity_check_output_directory_merged_analysis_execution_true;
    building_nothing_unsets_symlinks => building_nothing_unsets_symlinks_merged_analysis_execution_false, building_nothing_unsets_symlinks_merged_analysis_execution_true;
    building_only_targets_with_null_configurations_unsets_symlinks => building_only_targets_with_null_configurations_unsets_symlinks_merged_analysis_execution_false, building_only_targets_with_null_configurations_unsets_symlinks_merged_analysis_execution_true;
    building_targets_with_different_output_directories_unsets_symlinks_if_none_are_top_level => building_targets_with_different_output_directories_unsets_symlinks_if_none_are_top_level_merged_analysis_execution_false, building_targets_with_different_output_directories_unsets_symlinks_if_none_are_top_level_merged_analysis_execution_true;
    building_targets_with_different_output_directories_sets_symlinks_if_any_are_top_level => building_targets_with_different_output_directories_sets_symlinks_if_any_are_top_level_merged_analysis_execution_false, building_targets_with_different_output_directories_sets_symlinks_if_any_are_top_level_merged_analysis_execution_true;
    building_targets_with_same_configuration_sets_symlinks => building_targets_with_same_configuration_sets_symlinks_merged_analysis_execution_false, building_targets_with_same_configuration_sets_symlinks_merged_analysis_execution_true;
    building_same_configuration_targets_with_different_configuration_deps_sets_symlinks => building_same_configuration_targets_with_different_configuration_deps_sets_symlinks_merged_analysis_execution_false, building_same_configuration_targets_with_different_configuration_deps_sets_symlinks_merged_analysis_execution_true;
    different_configuration_same_output_directory_sets_symlinks => different_configuration_same_output_directory_sets_symlinks_merged_analysis_execution_false, different_configuration_same_output_directory_sets_symlinks_merged_analysis_execution_true;
    null_configuration_with_other_matching_output_dir_sets_symlinks => null_configuration_with_other_matching_output_dir_sets_symlinks_merged_analysis_execution_false, null_configuration_with_other_matching_output_dir_sets_symlinks_merged_analysis_execution_true;
    setting_symlinks_replaces_symlinks_already_present => setting_symlinks_replaces_symlinks_already_present_merged_analysis_execution_false, setting_symlinks_replaces_symlinks_already_present_merged_analysis_execution_true;
    setting_symlinks_creates_symlinks_if_not_already_present => setting_symlinks_creates_symlinks_if_not_already_present_merged_analysis_execution_false, setting_symlinks_creates_symlinks_if_not_already_present_merged_analysis_execution_true;
    genfiles_link_omitted_with_incompatible_flag => genfiles_link_omitted_with_incompatible_flag_merged_analysis_execution_false, genfiles_link_omitted_with_incompatible_flag_merged_analysis_execution_true;
    genfiles_link_present_without_incompatible_flag => genfiles_link_present_without_incompatible_flag_merged_analysis_execution_false, genfiles_link_present_without_incompatible_flag_merged_analysis_execution_true;
    setting_symlinks_does_not_replace_normal_files_already_present => setting_symlinks_does_not_replace_normal_files_already_present_merged_analysis_execution_false, setting_symlinks_does_not_replace_normal_files_already_present_merged_analysis_execution_true;
    setting_symlinks_does_not_replace_directories_already_present => setting_symlinks_does_not_replace_directories_already_present_merged_analysis_execution_false, setting_symlinks_does_not_replace_directories_already_present_merged_analysis_execution_true;
    setting_symlinks_replaces_symlinks_even_if_not_pointing_inside_exec_root => setting_symlinks_replaces_symlinks_even_if_not_pointing_inside_exec_root_merged_analysis_execution_false, setting_symlinks_replaces_symlinks_even_if_not_pointing_inside_exec_root_merged_analysis_execution_true;
    setting_symlinks_creates_directories_if_needed => setting_symlinks_creates_directories_if_needed_merged_analysis_execution_false, setting_symlinks_creates_directories_if_needed_merged_analysis_execution_true;
    setting_symlinks_does_nothing_when_parent_exists_and_is_not_a_directory => setting_symlinks_does_nothing_when_parent_exists_and_is_not_a_directory_merged_analysis_execution_false, setting_symlinks_does_nothing_when_parent_exists_and_is_not_a_directory_merged_analysis_execution_true;
    setting_symlinks_uses_existing_or_populated_parent_directory_as_normal => setting_symlinks_uses_existing_or_populated_parent_directory_as_normal_merged_analysis_execution_false, setting_symlinks_uses_existing_or_populated_parent_directory_as_normal_merged_analysis_execution_true;
    setting_symlinks_ignores_symlinks_with_different_prefix => setting_symlinks_ignores_symlinks_with_different_prefix_merged_analysis_execution_false, setting_symlinks_ignores_symlinks_with_different_prefix_merged_analysis_execution_true;
    unsetting_symlinks_removes_configuration_symlinks_if_already_present => unsetting_symlinks_removes_configuration_symlinks_if_already_present_merged_analysis_execution_false, unsetting_symlinks_removes_configuration_symlinks_if_already_present_merged_analysis_execution_true;
    unsetting_symlinks_succeeds_if_not_already_present => unsetting_symlinks_succeeds_if_not_already_present_merged_analysis_execution_false, unsetting_symlinks_succeeds_if_not_already_present_merged_analysis_execution_true;
    unsetting_symlinks_does_not_remove_normal_files_already_present => unsetting_symlinks_does_not_remove_normal_files_already_present_merged_analysis_execution_false, unsetting_symlinks_does_not_remove_normal_files_already_present_merged_analysis_execution_true;
    unsetting_symlinks_does_not_remove_directories_already_present => unsetting_symlinks_does_not_remove_directories_already_present_merged_analysis_execution_false, unsetting_symlinks_does_not_remove_directories_already_present_merged_analysis_execution_true;
    unsetting_symlinks_removes_symlinks_even_if_not_pointing_inside_exec_root => unsetting_symlinks_removes_symlinks_even_if_not_pointing_inside_exec_root_merged_analysis_execution_false, unsetting_symlinks_removes_symlinks_even_if_not_pointing_inside_exec_root_merged_analysis_execution_true;
    unsetting_symlinks_ignores_symlinks_with_different_prefix => unsetting_symlinks_ignores_symlinks_with_different_prefix_merged_analysis_execution_false, unsetting_symlinks_ignores_symlinks_with_different_prefix_merged_analysis_execution_true;
    symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks => symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks_merged_analysis_execution_false, symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks_merged_analysis_execution_true;
    convenience_symlinks_ignore_leave_symlinks_untouched => convenience_symlinks_ignore_leave_symlinks_untouched_merged_analysis_execution_false, convenience_symlinks_ignore_leave_symlinks_untouched_merged_analysis_execution_true;
    convenience_symlinks_normal_create_symlinks => convenience_symlinks_normal_create_symlinks_merged_analysis_execution_false, convenience_symlinks_normal_create_symlinks_merged_analysis_execution_true;
    convenience_symlinks_clean_deletes_and_does_not_create_symlinks => convenience_symlinks_clean_deletes_and_does_not_create_symlinks_merged_analysis_execution_false, convenience_symlinks_clean_deletes_and_does_not_create_symlinks_merged_analysis_execution_true;
}
