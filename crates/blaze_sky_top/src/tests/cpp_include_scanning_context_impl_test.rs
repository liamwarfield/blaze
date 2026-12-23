//! Java's `CppIncludeScanningContextImplTest`
//! (src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java),
//! a `BuildViewTestCase`: `CppIncludeScanningContextImpl.findAdditionalInputs` on the
//! `CppCompileAction` of an analyzed `cc_library`, with a mocked include scanner and a Skyframe
//! environment that holds only the given tree artifact values.

use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_events::{Clock, ExtendedEventHandler, JavaClock, StoredEventHandler};
use blaze_exec::actions::action_adapters::artifact_input;
use blaze_exec::actions::{
    ActionExecutionMetadata, ActionInputRef, ExecException, FileArtifactValue, FilesetOutputTree,
    InputMetadataProvider, RunfilesArtifactValue, Spawn, TreeArtifactValue,
};
use blaze_exec::exec::action_execution_context::{
    ActionContextRegistry, ActionExecutionContext, ContainingPackageResult, DiscoveryEnvironment,
    GlobRead, GlobReadError,
};
use blaze_exec::exec::spawn_runner::ProgressStatus;
use blaze_exec::util::FileOutErr;
use blaze_rules::cpp::cpp_compile_action::CppCompileAction;
use blaze_rules::cpp::cpp_include_scanning_context::CppIncludeScanningContext;
use blaze_rules::cpp::include_scanner::{
    IncludeScanner, IncludeScanningError, IncludeScanningHeaderData,
};
use blaze_rules::includescanning::cpp_include_scanning_context_impl::{
    CppIncludeScanningContextImpl, ScannerSupplier,
};
use blaze_vfs::{Path, PathFragment};
use indexmap::{IndexMap, IndexSet};
use parking_lot::Mutex;

use crate::testing::BuildViewTestCase;
use crate::testing::mock_cc_support::{BazelMockCcSupport, CcToolchainConfig};

/// Java `MockCcSupport.HEADER_MODULES_FEATURES`.
// Java: src/test/java/com/google/devtools/build/lib/packages/util/MockCcSupport.java:60 MockCcSupport.HEADER_MODULES_FEATURES
const HEADER_MODULES_FEATURES: &str = "header_modules_feature_configuration";
/// Java `CppRuleClasses.SUPPORTS_PIC`.
// Java: com/google/devtools/build/lib/rules/cpp/CppRuleClasses.java CppRuleClasses.SUPPORTS_PIC
const SUPPORTS_PIC: &str = "supports_pic";

/// `EMPTY_HEADER_DATA`.
// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:72 CppIncludeScanningContextImplTest.EMPTY_HEADER_DATA
fn empty_header_data() -> IncludeScanningHeaderData {
    IncludeScanningHeaderData::new(
        /* path_to_declared_header= */ Default::default(),
        /* modular_headers= */ Default::default(),
        /* system_include_dirs= */ Vec::new(),
        /* cmdline_includes= */ Vec::new(),
        /* is_valid_undeclared_header= */ Some(Arc::new(|_: &Artifact| true)),
    )
}

/// The fixture with `setupCppSupport` (`@Before`).
// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:81 CppIncludeScanningContextImplTest.setupCppSupport
fn new_test() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[HEADER_MODULES_FEATURES, SUPPORTS_PIC]),
    );
    t
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:298 CppIncludeScanningContextImplTest.writeTreeRuleBzl
fn write_tree_rule_bzl(t: &BuildViewTestCase, file: &str) {
    t.scratch.file(
        file,
        &[
            "def _tree(ctx):",
            "  dir = ctx.actions.declare_directory(ctx.label.name)",
            "  ctx.actions.run_shell(command = ':', outputs = [dir])",
            "  return DefaultInfo(files = depset([dir]))",
            "tree = rule(implementation = _tree)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:331 CppIncludeScanningContextImplTest.getCppCompileAction
fn get_cpp_compile_action(t: &mut BuildViewTestCase, label: &str) -> blaze_actions::ActionRef {
    let actions: Vec<blaze_actions::ActionRef> = t
        .get_actions(label)
        .into_iter()
        .filter(|a| a.as_any().downcast_ref::<CppCompileAction>().is_some())
        .collect();
    assert_eq!(
        actions.len(),
        1,
        "onlyElement: {} CppCompileActions",
        actions.len()
    );
    actions.into_iter().next().unwrap()
}

fn as_cpp_compile_action(action: &blaze_actions::ActionRef) -> &CppCompileAction {
    action
        .as_any()
        .downcast_ref::<CppCompileAction>()
        .expect("a CppCompileAction")
}

/// `getSourceArtifact(rootRelativePath)`.
///
/// PORT: the harness has no `getSourceArtifact`; the file is a declared target of its package
/// here, and its configured target's artifact is the source artifact of that path (a source
/// artifact is equal to another of the same exec path and root).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java BuildViewTestCase.getSourceArtifact
fn get_source_artifact(t: &mut BuildViewTestCase, label: &str) -> Artifact {
    let artifact = t.get_artifact(label);
    assert!(
        artifact.is_source_artifact(),
        "{label} is not a source file"
    );
    artifact
}

// ---------------------------------------------------------------------------------------------
// Mocks: the include scanner and its supplier.
// ---------------------------------------------------------------------------------------------

/// What a mocked `IncludeScanner.processAsync` does when called (Mockito's `doAnswer`), and the
/// arguments it saw (`ArgumentCaptor`, `verify`).
struct MockIncludeScanner {
    answer: Box<dyn Fn(&mut IndexSet<Artifact>) + Send + Sync>,
    /// The `sources` argument of each call.
    calls: Mutex<Vec<Vec<Artifact>>>,
}

impl MockIncludeScanner {
    /// `mock(IncludeScanner.class)`: a call does nothing.
    fn new() -> Arc<MockIncludeScanner> {
        Self::answering(|_| {})
    }

    /// `doAnswer(answer).when(includeScanner).processAsync(...)`.
    fn answering(
        answer: impl Fn(&mut IndexSet<Artifact>) + Send + Sync + 'static,
    ) -> Arc<MockIncludeScanner> {
        Arc::new(MockIncludeScanner {
            answer: Box::new(answer),
            calls: Mutex::new(Vec::new()),
        })
    }

    /// `verify(includeScanner).processAsync(any(), collector.capture(), ...)` then
    /// `collector.getValue()`: exactly one call, and its sources.
    fn captured_sources(&self) -> Vec<Artifact> {
        let calls = self.calls.lock();
        assert_eq!(calls.len(), 1, "processAsync calls: {calls:?}");
        calls[0].clone()
    }
}

impl IncludeScanner for MockIncludeScanner {
    fn process_async(
        &self,
        _main_source: &Artifact,
        sources: &[Artifact],
        _include_scanning_header_data: &IncludeScanningHeaderData,
        _cmdline_includes: &[String],
        includes: &mut IndexSet<Artifact>,
        _action_execution_context: &dyn ActionExecutionContext,
        _grep_includes: Option<&Artifact>,
    ) -> Result<(), IncludeScanningError> {
        self.calls.lock().push(sources.to_vec());
        (self.answer)(includes);
        Ok(())
    }
}

/// `createIncludeScanningContext(null)`: Java's mocked supplier returns a null scanner, which
/// the context must not reach.
struct NullIncludeScanner;

impl IncludeScanner for NullIncludeScanner {
    fn process_async(
        &self,
        _main_source: &Artifact,
        _sources: &[Artifact],
        _include_scanning_header_data: &IncludeScanningHeaderData,
        _cmdline_includes: &[String],
        _includes: &mut IndexSet<Artifact>,
        _action_execution_context: &dyn ActionExecutionContext,
        _grep_includes: Option<&Artifact>,
    ) -> Result<(), IncludeScanningError> {
        panic!("NullPointerException: includeScanner is null");
    }
}

/// `mock(IncludeScannerSupplier.class)` with `scannerFor(any(), any(), any())` returning the
/// scanner.
struct MockScannerSupplier(Arc<dyn IncludeScanner>);

impl ScannerSupplier for MockScannerSupplier {
    fn scanner_for(
        &self,
        _quote_include_paths: &[PathFragment],
        _include_paths: &[PathFragment],
        _framework_paths: &[PathFragment],
    ) -> Arc<dyn IncludeScanner> {
        self.0.clone()
    }
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:313 CppIncludeScanningContextImplTest.createIncludeScanningContext
fn create_include_scanning_context(
    include_scanner: Arc<dyn IncludeScanner>,
) -> CppIncludeScanningContextImpl {
    CppIncludeScanningContextImpl::with_scanner_supplier(Arc::new(MockScannerSupplier(
        include_scanner,
    )))
}

// ---------------------------------------------------------------------------------------------
// The Skyframe environment and the action execution context of input discovery.
// ---------------------------------------------------------------------------------------------

/// Java `environmentWithValues(values)`: an `AbstractSkyFunctionEnvironmentForTesting` that
/// answers a key in `values` with its value and any other key with null (a missing value, so
/// `valuesMissing()` turns true).
// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:352 CppIncludeScanningContextImplTest.environmentWithValues
struct TestEnvironment {
    tree_values: Vec<(Artifact, Arc<TreeArtifactValue>)>,
    values_missing: bool,
}

impl DiscoveryEnvironment for TestEnvironment {
    fn get_tree_artifact_values(
        &mut self,
        trees: &[Artifact],
    ) -> Result<Option<Vec<Arc<TreeArtifactValue>>>, ExecException> {
        let mut result = Vec::with_capacity(trees.len());
        for tree in trees {
            match self.tree_values.iter().find(|(t, _)| t == tree) {
                Some((_, value)) => result.push(value.clone()),
                None => {
                    self.values_missing = true;
                    return Ok(None);
                }
            }
        }
        Ok(Some(result))
    }

    fn get_discovered_modules(
        &mut self,
        _modules: &[Artifact],
    ) -> Result<Option<Vec<blaze_collect::NestedSet<Artifact>>>, ExecException> {
        // Only tree artifact values are in the environment.
        self.values_missing = true;
        Ok(None)
    }

    fn in_error_bubbling(&self) -> bool {
        false
    }

    fn values_missing(&self) -> bool {
        self.values_missing
    }

    fn get_containing_packages(
        &mut self,
        _dirs: &[PathFragment],
    ) -> Result<Option<Vec<ContainingPackageResult>>, ExecException> {
        self.values_missing = true;
        Ok(None)
    }

    fn get_glob_matches(
        &mut self,
        _globs: &[GlobRead],
    ) -> Result<Option<Vec<Result<Vec<PathFragment>, GlobReadError>>>, ExecException> {
        self.values_missing = true;
        Ok(None)
    }
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:339 CppIncludeScanningContextImplTest.emptyEnvironment
fn empty_environment() -> TestEnvironment {
    TestEnvironment {
        tree_values: Vec::new(),
        values_missing: false,
    }
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:343 CppIncludeScanningContextImplTest.environmentWithTreeValue
fn environment_with_tree_value(tree: &Artifact, tree_files: &[Artifact]) -> TestEnvironment {
    let value = TreeArtifactValue {
        // treeValue.putChild(treeFile, mock(FileArtifactValue.class)): the metadata is not read.
        child_values: tree_files
            .iter()
            .map(|f| {
                (
                    artifact_input(f),
                    FileArtifactValue::create_for_directory_with_mtime(0),
                )
            })
            .collect(),
        ..Default::default()
    };
    TestEnvironment {
        tree_values: vec![(tree.clone(), Arc::new(value))],
        values_missing: false,
    }
}

/// An input metadata provider that knows no input (the context reads none in these tests).
struct NoInputMetadata;

impl InputMetadataProvider for NoInputMetadata {
    fn get_input_metadata(
        &self,
        _input: &ActionInputRef,
    ) -> std::io::Result<Option<FileArtifactValue>> {
        Ok(None)
    }
    fn get_tree_metadata(&self, _input: &ActionInputRef) -> Option<Arc<TreeArtifactValue>> {
        None
    }
    fn get_fileset(&self, _input: &ActionInputRef) -> Option<Arc<FilesetOutputTree>> {
        None
    }
    fn get_runfiles_metadata(&self, _input: &ActionInputRef) -> Option<Arc<RunfilesArtifactValue>> {
        None
    }
    fn get_input(&self, _exec_path: &PathFragment) -> Option<ActionInputRef> {
        None
    }
}

/// Java `ActionsTestUtil.createContextForInputDiscovery(new DummyExecutor(),
/// NullEventHandler.INSTANCE, new ActionKeyContext(), new FileOutErr(),
/// scratch.resolve("/execroot"), environment, DiscoveredModulesPruner.DEFAULT)`.
// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:320 CppIncludeScanningContextImplTest.createActionExecutionContext
struct TestDiscoveryContext {
    exec_root: Path,
    environment: Mutex<TestEnvironment>,
    metadata: NoInputMetadata,
    out_err: FileOutErr,
    client_env: IndexMap<String, String>,
    events: StoredEventHandler,
    clock: JavaClock,
}

fn create_action_execution_context(
    t: &BuildViewTestCase,
    environment: TestEnvironment,
) -> TestDiscoveryContext {
    let exec_root = t.root_directory.get_relative_str("/execroot");
    TestDiscoveryContext {
        out_err: FileOutErr::new(
            exec_root.get_relative_str("stdout"),
            exec_root.get_relative_str("stderr"),
        ),
        exec_root,
        environment: Mutex::new(environment),
        metadata: NoInputMetadata,
        client_env: IndexMap::new(),
        events: StoredEventHandler::new(),
        clock: JavaClock,
    }
}

impl ActionContextRegistry for TestDiscoveryContext {}

impl ActionExecutionContext for TestDiscoveryContext {
    fn with_environment_for_discovering_inputs(
        &self,
        f: &mut dyn FnMut(&mut dyn DiscoveryEnvironment),
    ) {
        f(&mut *self.environment.lock());
    }
    fn get_exec_root(&self) -> &Path {
        &self.exec_root
    }
    fn get_input_metadata_provider(&self) -> &dyn InputMetadataProvider {
        &self.metadata
    }
    fn get_file_out_err(&self) -> &FileOutErr {
        &self.out_err
    }
    fn get_client_env(&self) -> &IndexMap<String, String> {
        &self.client_env
    }
    fn get_event_handler(&self) -> &dyn ExtendedEventHandler {
        &self.events
    }
    fn get_clock(&self) -> &dyn Clock {
        &self.clock
    }
    fn maybe_report_subcommand(&self, _spawn: &dyn Spawn, _spawn_runner: Option<&str>) {}
    fn post_progress(&self, _action: &dyn ActionExecutionMetadata, _progress: &ProgressStatus) {}
}

const TREE_HEADERS_BUILD: &str = r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load(":def.bzl", "tree")

package(features = [
    "cc_include_scanning",
    "header_modules",
    "use_header_modules",
])

tree(name = "headers")

cc_library(
    name = "foo",
    hdrs = [":headers"],
)
"#;

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:91 CppIncludeScanningContextImplTest.treeArtifactHeader_scansExpandedArtifact
#[test]
fn tree_artifact_header_scans_expanded_artifact() {
    let mut t = new_test();
    write_tree_rule_bzl(&t, "foo/def.bzl");
    t.scratch.file("foo/BUILD", &[TREE_HEADERS_BUILD]);
    let include_scanner = MockIncludeScanner::new();
    let include_scanning_context = create_include_scanning_context(include_scanner.clone());
    let action = get_cpp_compile_action(&mut t, "//foo");
    let header_tree = t.get_artifact("//foo:headers");
    let header_tree_file = Artifact::create_tree_output_str(&header_tree, "file1.h");
    let environment = environment_with_tree_value(&header_tree, &[header_tree_file.clone()]);
    let action_execution_context = create_action_execution_context(&t, environment);

    let result = include_scanning_context
        .find_additional_inputs(
            as_cpp_compile_action(&action),
            &action_execution_context,
            &empty_header_data(),
        )
        .unwrap_or_else(|e| panic!("findAdditionalInputs threw: {e:?}"));

    assert!(result.is_some());
    assert_eq!(include_scanner.captured_sources(), vec![header_tree_file]);
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:133 CppIncludeScanningContextImplTest.treeArtifactAndRegularHeader_scansRegularAndExpandedArtifact
#[test]
fn tree_artifact_and_regular_header_scans_regular_and_expanded_artifact() {
    let mut t = new_test();
    write_tree_rule_bzl(&t, "foo/def.bzl");
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load(":def.bzl", "tree")

package(features = [
    "cc_include_scanning",
    "header_modules",
    "use_header_modules",
])

tree(name = "headers")

cc_library(
    name = "foo",
    hdrs = [
        "header.h",
        ":headers",
    ],
)
"#],
    );
    t.scratch.file("foo/header.h", &[]);
    let include_scanner = MockIncludeScanner::new();
    let include_scanning_context = create_include_scanning_context(include_scanner.clone());
    let action = get_cpp_compile_action(&mut t, "//foo");
    let header_tree = t.get_artifact("//foo:headers");
    let header_tree_file = Artifact::create_tree_output_str(&header_tree, "file1.h");
    let environment = environment_with_tree_value(&header_tree, &[header_tree_file.clone()]);
    let action_execution_context = create_action_execution_context(&t, environment);

    let result = include_scanning_context
        .find_additional_inputs(
            as_cpp_compile_action(&action),
            &action_execution_context,
            &empty_header_data(),
        )
        .unwrap_or_else(|e| panic!("findAdditionalInputs threw: {e:?}"));

    assert!(result.is_some());
    // containsExactly(headerTreeFile, getArtifact("//foo:header.h")): any order.
    let header = t.get_artifact("//foo:header.h");
    let captured = include_scanner.captured_sources();
    assert_eq!(captured.len(), 2, "{captured:?}");
    assert!(captured.contains(&header_tree_file), "{captured:?}");
    assert!(captured.contains(&header), "{captured:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:179 CppIncludeScanningContextImplTest.sourceFileAddedByScanner_notReturnedAsInput
#[test]
fn source_file_added_by_scanner_not_returned_as_input() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ["cc_include_scanning"])

cc_library(
    name = "foo",
    srcs = ["foo.cc"],
    hdrs = ["header.h"],
)
"#],
    );
    t.scratch.file("foo/foo.cc", &[]);
    t.scratch.file("foo/header.h", &[]);
    let action = get_cpp_compile_action(&mut t, "//foo");
    let source_file = as_cpp_compile_action(&action).get_source_file().clone();
    let header = get_source_artifact(&mut t, "//foo:header.h");
    // The include scanner adds the sources it scans to the set of includes.
    let include_scanner = {
        let source_file = source_file.clone();
        let header = header.clone();
        MockIncludeScanner::answering(move |includes| {
            includes.insert(source_file.clone());
            includes.insert(header.clone());
        })
    };
    let include_scanning_context = create_include_scanning_context(include_scanner);
    let action_execution_context = create_action_execution_context(&t, empty_environment());

    let result = include_scanning_context
        .find_additional_inputs(
            as_cpp_compile_action(&action),
            &action_execution_context,
            &empty_header_data(),
        )
        .unwrap_or_else(|e| panic!("findAdditionalInputs threw: {e:?}"))
        .expect("a result");

    assert!(result.contains(&header), "{result:?}");
    assert!(!result.contains(&source_file), "{result:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:221 CppIncludeScanningContextImplTest.treeFileArtifactAddedByScanner_returnsParentTreeArtifact
#[test]
fn tree_file_artifact_added_by_scanner_returns_parent_tree_artifact() {
    let mut t = new_test();
    write_tree_rule_bzl(&t, "foo/def.bzl");
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load(":def.bzl", "tree")

package(features = ["cc_include_scanning"])

tree(name = "headers")

cc_library(
    name = "foo",
    srcs = ["foo.cc"],
    hdrs = [":headers"],
)
"#],
    );
    t.scratch.file("foo/foo.cc", &[]);
    let action = get_cpp_compile_action(&mut t, "//foo");
    let header_tree = t.get_artifact("//foo:headers");
    let header_tree_file = Artifact::create_tree_output_str(&header_tree, "file1.h");
    let include_scanner = {
        let header_tree_file = header_tree_file.clone();
        MockIncludeScanner::answering(move |includes| {
            includes.insert(header_tree_file.clone());
        })
    };
    let include_scanning_context = create_include_scanning_context(include_scanner);
    let environment = environment_with_tree_value(&header_tree, &[header_tree_file.clone()]);
    let action_execution_context = create_action_execution_context(&t, environment);

    let result = include_scanning_context
        .find_additional_inputs(
            as_cpp_compile_action(&action),
            &action_execution_context,
            &empty_header_data(),
        )
        .unwrap_or_else(|e| panic!("findAdditionalInputs threw: {e:?}"))
        .expect("a result");

    assert!(result.contains(&header_tree), "{result:?}");
    assert!(!result.contains(&header_tree_file), "{result:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java:266 CppIncludeScanningContextImplTest.treeArtifactHeader_missingValue_returnsNull
#[test]
fn tree_artifact_header_missing_value_returns_null() {
    let mut t = new_test();
    write_tree_rule_bzl(&t, "foo/def.bzl");
    t.scratch.file("foo/BUILD", &[TREE_HEADERS_BUILD]);
    let include_scanning_context = create_include_scanning_context(Arc::new(NullIncludeScanner));
    let action = get_cpp_compile_action(&mut t, "//foo");
    let action_execution_context = create_action_execution_context(&t, empty_environment());

    let result = include_scanning_context
        .find_additional_inputs(
            as_cpp_compile_action(&action),
            &action_execution_context,
            &empty_header_data(),
        )
        .unwrap_or_else(|e| panic!("findAdditionalInputs threw: {e:?}"));

    assert!(result.is_none());
}
