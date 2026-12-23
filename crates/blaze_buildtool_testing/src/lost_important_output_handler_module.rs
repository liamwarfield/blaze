//! Port of `LostImportantOutputHandlerModule`
//! (`src/main/java/com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java`):
//! a module that installs an `ImportantOutputHandler` which reports the outputs a test chose as
//! lost, for the rewinding tests of lost top-level outputs.
//!
//! PORT: Java keeps the class in the main tree (target `lost_important_output_handler_module`,
//! used only by tests); here it lives with the test fixture, which can name both the runtime's
//! `BlazeModule` and the executor's `ImportantOutputHandler`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_exec::actions::input_metadata_provider::InputMetadataProvider;
use blaze_exec::actions::{ActionInputRef, LostArtifacts};
use blaze_exec::exec::action_execution_context::{ImportantOutputError, ImportantOutputHandler};
use blaze_exec::exec::exec_command_environment::ExecCommandEnvironment;
use blaze_runtime::module::{BlazeModule, OptionsSupplier};
use parking_lot::Mutex;

/// The digest function of the lost outputs' keys (`BiFunction<byte[], Long, String>`).
pub type DigestFn = Arc<dyn Fn(&[u8], i64) -> String + Send + Sync>;

/// Installs an [`ImportantOutputHandler`] that allows customizing lost outputs for rewinding
/// tests.
// Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:48 LostImportantOutputHandlerModule
pub struct LostImportantOutputHandlerModule {
    /// This is a multiset so an output can be marked lost more than once. This is necessary to
    /// test scenarios where there might be a restart in rewinding.
    paths_to_consider_lost: Arc<Mutex<HashMap<String, usize>>>,
    digest_fn: DigestFn,
    output_handler_enabled: AtomicBool,
}

impl LostImportantOutputHandlerModule {
    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:57 LostImportantOutputHandlerModule.<init>
    pub fn new(digest_fn: DigestFn) -> LostImportantOutputHandlerModule {
        LostImportantOutputHandlerModule {
            paths_to_consider_lost: Arc::default(),
            digest_fn,
            output_handler_enabled: AtomicBool::new(true),
        }
    }

    /// Controls whether an [`ImportantOutputHandler`] will be installed.
    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:62 LostImportantOutputHandlerModule.setOutputHandlerEnabled
    pub fn set_output_handler_enabled(&self, enabled: bool) {
        self.output_handler_enabled.store(enabled, Ordering::SeqCst);
    }

    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:66 LostImportantOutputHandlerModule.addLostOutput
    pub fn add_lost_output(&self, exec_path: &str) {
        *self
            .paths_to_consider_lost
            .lock()
            .entry(exec_path.to_owned())
            .or_insert(0) += 1;
    }

    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:70 LostImportantOutputHandlerModule.verifyAllLostOutputsConsumed
    pub fn verify_all_lost_outputs_consumed(&self) {
        let paths = self.paths_to_consider_lost.lock();
        assert!(paths.is_empty(), "lost outputs not consumed: {paths:?}");
    }

    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:80 LostImportantOutputHandlerModule.createOutputHandler
    fn create_output_handler(&self) -> Arc<dyn ImportantOutputHandler> {
        Arc::new(MockImportantOutputHandler {
            paths_to_consider_lost: self.paths_to_consider_lost.clone(),
            digest_fn: self.digest_fn.clone(),
        })
    }
}

impl OptionsSupplier for LostImportantOutputHandlerModule {}

impl BlazeModule for LostImportantOutputHandlerModule {
    fn name(&self) -> &'static str {
        "LostImportantOutputHandlerModule"
    }

    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:75 LostImportantOutputHandlerModule.registerActionContexts
    fn register_action_contexts(
        &self,
        registry_builder: &mut blaze_exec::exec::module_action_context_registry::Builder,
        _env: &ExecCommandEnvironment,
    ) -> Result<(), blaze_exec::exec::spawn_strategy_registry::AbruptExitException> {
        if self.output_handler_enabled.load(Ordering::SeqCst) {
            // registryBuilder.register(ImportantOutputHandler.class, createOutputHandler(env))
            registry_builder.register(
                blaze_exec::exec::executor_setup::important_output_handler_context_type(),
                blaze_exec::exec::module_action_context_registry::RegisteredContext::new(
                    Arc::new(self.create_output_handler()),
                    "MockImportantOutputHandler",
                ),
                &[],
            );
        }
        Ok(())
    }
}

// Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:99 LostImportantOutputHandlerModule.MockImportantOutputHandler
struct MockImportantOutputHandler {
    paths_to_consider_lost: Arc<Mutex<HashMap<String, usize>>>,
    digest_fn: DigestFn,
}

impl MockImportantOutputHandler {
    /// Returns whether the given output should be treated as lost.
    ///
    /// If `true` is returned, the given output is removed from the set of lost outputs so that a
    /// subsequent call to this method with the same output will return `false`.
    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:95 LostImportantOutputHandlerModule.outputIsLost
    fn output_is_lost(&self, exec_path: &str) -> bool {
        // pathsToConsiderLost.removeExactly(execPath.getPathString(), 1)
        let mut paths = self.paths_to_consider_lost.lock();
        match paths.get_mut(exec_path) {
            None => false,
            Some(count) => {
                *count -= 1;
                if *count == 0 {
                    paths.remove(exec_path);
                }
                true
            }
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:131 LostImportantOutputHandlerModule.MockImportantOutputHandler.getLostOutputs
    fn get_lost_outputs(
        &self,
        outputs: &[ActionInputRef],
        metadata_provider: &dyn InputMetadataProvider,
    ) -> LostArtifacts {
        let mut lost = LostArtifacts::default();
        for output in expand(outputs, metadata_provider) {
            if !self.output_is_lost(&output.0.get_exec_path_string()) {
                continue;
            }
            let metadata = metadata_provider
                .get_input_metadata(&output)
                .unwrap_or_else(|e| panic!("IllegalStateException: {e}"))
                .unwrap_or_else(|| panic!("NullPointerException: metadata of {output:?}"));
            let digest = (self.digest_fn)(
                metadata.get_digest().expect("digest of a lost output"),
                metadata.get_size(),
            );
            lost.by_digest.entry(digest).or_default().insert(output);
        }
        lost
    }
}

/// `expand(outputs, inputMetadataProvider)`: a tree artifact is its children (and its archived
/// representation, if any), a fileset the targets of its links; anything else itself.
// Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:149 LostImportantOutputHandlerModule.MockImportantOutputHandler.expand
// Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:156 LostImportantOutputHandlerModule.MockImportantOutputHandler.expand
fn expand(
    outputs: &[ActionInputRef],
    input_metadata_provider: &dyn InputMetadataProvider,
) -> Vec<ActionInputRef> {
    let mut expanded = Vec::new();
    for output in outputs {
        let artifact = output.0.as_artifact();
        if artifact.is_some_and(|a| a.is_tree_artifact()) {
            let tree_artifact_value = input_metadata_provider
                .get_tree_metadata(output)
                .unwrap_or_else(|| panic!("NullPointerException: tree metadata of {output:?}"));
            expanded.extend(tree_artifact_value.get_children());
            expanded.extend(tree_artifact_value.get_archived_artifact());
        } else if artifact.is_some_and(|a| a.is_fileset()) {
            let fileset = input_metadata_provider
                .get_fileset(output)
                .unwrap_or_else(|| panic!("NullPointerException: fileset of {output:?}"));
            expanded.extend(fileset.symlinks.iter().map(|link| link.target.clone()));
        } else {
            expanded.push(output.clone());
        }
    }
    expanded
}

impl ImportantOutputHandler for MockImportantOutputHandler {
    /// Registered whenever the module registered it.
    fn is_registered(&self) -> bool {
        true
    }

    /// The interface's default.
    // Java: com/google/devtools/build/lib/actions/ImportantOutputHandler.java:46 ImportantOutputHandler.requiresHiddenOutputMetadata
    fn requires_hidden_output_metadata(&self) -> bool {
        false
    }

    // PORT: skipped, no caller at the pin (the mock's other handler methods): LostImportantOutputHandlerModule.MockImportantOutputHandler.processRunfilesAndGetLostArtifacts, LostImportantOutputHandlerModule.MockImportantOutputHandler.processTestOutputs, LostImportantOutputHandlerModule.MockImportantOutputHandler.processWorkspaceStatusOutputs, LostImportantOutputHandlerModule.MockImportantOutputHandler.processTooLargeStdoutErr
    /// PORT: Blaze's `processOutputsAndGetLostArtifacts` also passes the runfiles trees of the
    /// metadata provider (the remote handler reads them); Java's mock sees only the important
    /// outputs. (`processRunfilesAndGetLostArtifacts`, `processTestOutputs`,
    /// `processWorkspaceStatusOutputs` and `processTooLargeStdoutErr` have no caller at the pin.)
    // Java: com/google/devtools/build/lib/skyframe/rewinding/LostImportantOutputHandlerModule.java:102 LostImportantOutputHandlerModule.MockImportantOutputHandler.processOutputsAndGetLostArtifacts
    fn process_outputs_and_get_lost_artifacts(
        &self,
        important_outputs: &[ActionInputRef],
        _runfiles_tree_artifacts: &[ActionInputRef],
        metadata_provider: &dyn InputMetadataProvider,
    ) -> Result<LostArtifacts, ImportantOutputError> {
        Ok(self.get_lost_outputs(important_outputs, metadata_provider))
    }
}
