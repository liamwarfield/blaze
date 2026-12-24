//! Port of Bazel's execution-phase SkyFunctions (`lib/skyframe`: `ActionExecutionFunction`,
//! `SkyframeActionExecutor`, `ArtifactFunction`, `ArtifactNestedSetFunction`,
//! `CompletionFunction`/`TargetCompletor`, `TestCompletionFunction`, `BuildDriverFunction`).
//!
//! The analysis crates plug in through [`analysis_seam::AnalysisSeam`]; actions execute through
//! `blaze_exec::actions::ExecutableAction` implementations registered with
//! `blaze_exec::actions::register_executable_action`.

#![allow(clippy::too_many_arguments, clippy::new_without_default)]
// Ported signatures win: `ActionExecutionException` is Java's exception carried by value.

// Ported signatures and Java's control flow win (PORTING.md "Style"): maps keyed by `Artifact`
// (Java `Map<Artifact, ...>`), exceptions carried by value, Java method names (`from_*`), Java's
// branch structure.
#![allow(
    clippy::mutable_key_type,
    clippy::result_large_err,
    clippy::large_enum_variant,
    clippy::type_complexity,
    clippy::wrong_self_convention,
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::if_same_then_else
)]

pub mod action_concurrency_meter;
pub mod action_execution_function;
pub mod action_execution_permit;
pub mod action_execution_value;
pub mod action_template_expansion_value;
pub mod analysis_seam;
pub mod artifact_function;
pub mod build_driver_function;
pub mod completion_function;
pub mod debug_print;
pub mod discovery_env;
pub mod events;
pub mod keys;
pub mod metadata_consumer_for_metrics;
pub mod module_action_context_registry;
pub mod node_dropping_inconsistency_receiver;
pub mod output_checker;
pub mod recursive_filesystem_traversal_function;
pub mod rewinding;
pub mod skyframe_action_executor;
pub mod test_completion_function;

use std::sync::Arc;

use blaze_actions::actions::artifact_path_resolver::{self, ArtifactPathResolver};
use blaze_exec::actions::action_input_map::ActionInputMap;
use blaze_exec::actions::completion_context::PathResolverFactory;
use blaze_skyframe::EvaluatorBuilder;

use crate::action_execution_function::ActionExecutionFunction;
use crate::analysis_seam::AnalysisSeam;
use crate::keys::{
    ActionExecutionKey, ArtifactKey, ArtifactNestedSetKey, AspectCompletionKey, BuildDriverKey,
    TargetCompletionKey, TestCompletionKey,
};
use crate::recursive_filesystem_traversal_function::DirectoryArtifactTraversalRequest;
use crate::skyframe_action_executor::SkyframeActionExecutor;
use crate::test_completion_function::UnrunnableTestReporter;

/// Installs blaze_exec's `ActionTemplateExpansionValue.key` factory: the key type is this
/// crate's ([`action_template_expansion_value::ActionTemplateExpansionKey`]), and templates
/// that compute their action key from a dummy expansion (`SpawnActionTemplate.computeKey`) are
/// defined in crates that cannot depend on it. Idempotent (the first call wins).
// Java: com/google/devtools/build/lib/skyframe/ActionTemplateExpansionValue.java:58 ActionTemplateExpansionValue.key
pub fn install_action_template_expansion_key_factory() {
    blaze_exec::actions::set_action_template_expansion_key_factory(|key, index| {
        blaze_actions::ActionLookupKeyRef::new(
            action_template_expansion_value::ActionTemplateExpansionValue::key(key, index),
        )
    });
}

/// `SkyframeExecutor.PathResolverFactoryImpl`: the completion functions' resolver over the
/// important inputs, from the output service as it is when asked.
///
/// PORT: Java's inner class reads SkyframeExecutor's `outputService`, `directories` and
/// `fileSystem`. In Blaze the executor's contexts stand for the output service and the executor
/// holds the exec root and its file system (see
/// [`SkyframeActionExecutor::supports_path_resolver_for_artifact_values`]), so the factory holds
/// the executor. [`register_execution_functions`] makes the one instance, as SkyframeExecutor's
/// field does (SkyframeExecutor.java:468).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:657 SkyframeExecutor.PathResolverFactoryImpl
pub struct PathResolverFactoryImpl {
    executor: Arc<SkyframeActionExecutor>,
}

impl PathResolverFactoryImpl {
    /// The factory over `executor` (Java's implicit constructor).
    pub fn new(executor: Arc<SkyframeActionExecutor>) -> PathResolverFactoryImpl {
        PathResolverFactoryImpl { executor }
    }
}

impl PathResolverFactory for PathResolverFactoryImpl {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:659 SkyframeExecutor.PathResolverFactoryImpl.createPathResolverForArtifactValues
    fn create_path_resolver_for_artifact_values(
        &self,
        action_input_map: &Arc<ActionInputMap>,
    ) -> Arc<dyn ArtifactPathResolver> {
        if self.executor.supports_path_resolver_for_artifact_values() {
            self.executor
                .create_path_resolver_for_artifact_values(action_input_map)
        } else {
            Arc::new(artifact_path_resolver::IDENTITY.clone())
        }
    }
}

/// Registers the execution SkyFunctions (`ACTION_EXECUTION`, `ARTIFACT`, `ARTIFACT_NESTED_SET`,
/// `RECURSIVE_FILESYSTEM_TRAVERSAL`, `TARGET_COMPLETION`, `ASPECT_COMPLETION`,
/// `TEST_COMPLETION`, `BUILD_DRIVER`) on `builder`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:988 SkyframeExecutor.newActionExecutionFunction
pub fn register_execution_functions(
    builder: EvaluatorBuilder,
    executor: Arc<SkyframeActionExecutor>,
    seam: Arc<dyn AnalysisSeam>,
    unrunnable_test_reporter: Option<Arc<UnrunnableTestReporter>>,
) -> EvaluatorBuilder {
    // `ActionTemplateExpansionValue.key` for the templates of crates below this one (a static
    // method in Java).
    install_action_template_expansion_key_factory();
    // The values' debugPrint for `dump --skyframe=value`.
    debug_print::register_debug_prints();
    let completion_executor = executor.clone();
    // The executor's one `pathResolverFactory` (SkyframeExecutor.java:468), given to the target
    // and aspect completion functions (SkyframeExecutor.java:908-921).
    let path_resolver_factory = Arc::new(PathResolverFactoryImpl::new(executor.clone()));
    let aspect_path_resolver_factory = path_resolver_factory.clone();
    // new ArtifactFunction(..., actionExecutor, ...): the closure registered below.
    // Java: com/google/devtools/build/lib/skyframe/ArtifactFunction.java:116 ArtifactFunction.<init>
    let artifact_executor = executor.clone();
    let seam_artifact = seam.clone();
    let traversal_executor = executor.clone();
    let action_execution = Arc::new(ActionExecutionFunction {
        skyframe_action_executor: executor,
        seam: seam.clone(),
    });
    let seam_tc = seam.clone();
    let seam_ac = seam.clone();
    let aspect_completion_executor = completion_executor.clone();
    let seam_test = seam.clone();
    // Java: SkyframeExecutor.skyFunctions: `new RecursiveFilesystemTraversalFunction(
    // syscallCache, directories.getOutputBase().getRelative(LabelConstants.EXTERNAL_PATH_PREFIX))`.
    let recursive_filesystem_traversal = Arc::new(
        recursive_filesystem_traversal_function::RecursiveFilesystemTraversalFunction::new(
            traversal_executor.get_external_directory().clone(),
        ),
    );
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:967 SkyframeExecutor.newBuildDriverFunction
    let build_driver = Arc::new(build_driver_function::BuildDriverFunction::new(seam));
    builder
        // ActionExecutionFunction may return a `Reset` (action rewinding), so it is registered
        // untyped.
        .function(
            <ActionExecutionKey as blaze_skyframe::Key>::FUNCTION,
            move |k: &blaze_skyframe::SkyKey, env: &mut blaze_skyframe::Environment<'_>| {
                let k = k
                    .downcast::<ActionExecutionKey>()
                    .expect("key type matches function name");
                Ok(action_execution
                    .compute(k, env)?
                    .map(action_execution_function::ActionExecutionFunctionValue::into_sky_value))
            },
        )
        .function(
            <ArtifactKey as blaze_skyframe::Key>::FUNCTION,
            blaze_skyframe::Tagged {
                function: blaze_skyframe::typed::<ArtifactKey, _>(move |k, env| {
                    artifact_function::compute_artifact(&artifact_executor, &*seam_artifact, k, env)
                }),
                // Java: com/google/devtools/build/lib/skyframe/ArtifactFunction.java:373 ArtifactFunction.extractTag
                tag: |k: &blaze_skyframe::SkyKey| {
                    k.downcast::<ArtifactKey>()
                        .map(|k| blaze_cmdline::Label::print(k.0.get_owner().as_ref()))
                },
            },
        )
        .typed_function::<ArtifactNestedSetKey, _>(artifact_function::compute_artifact_nested_set)
        .typed_function::<DirectoryArtifactTraversalRequest, _>(move |k, env| {
            recursive_filesystem_traversal.compute(k, env)
        })
        // The completion functions may return a `Reset` (lost top-level outputs), so they are
        // registered untyped.
        .function(
            <TargetCompletionKey as blaze_skyframe::Key>::FUNCTION,
            blaze_skyframe::Tagged {
                function:
                    move |k: &blaze_skyframe::SkyKey, env: &mut blaze_skyframe::Environment<'_>| {
                        let k = k
                            .downcast::<TargetCompletionKey>()
                            .expect("key type matches function name");
                        completion_function::compute_target_completion(
                            &completion_executor,
                            &*seam_tc,
                            &*path_resolver_factory,
                            k,
                            env,
                        )
                    },
                // Java: com/google/devtools/build/lib/skyframe/CompletionFunction.java:461 CompletionFunction.extractTag
                tag: |k: &blaze_skyframe::SkyKey| {
                    k.downcast::<TargetCompletionKey>().map(|k| {
                        blaze_cmdline::Label::print(k.action_lookup_key.get_label().as_ref())
                    })
                },
            },
        )
        .function(
            <AspectCompletionKey as blaze_skyframe::Key>::FUNCTION,
            blaze_skyframe::Tagged {
                function:
                    move |k: &blaze_skyframe::SkyKey, env: &mut blaze_skyframe::Environment<'_>| {
                        let k = k
                            .downcast::<AspectCompletionKey>()
                            .expect("key type matches function name");
                        completion_function::compute_aspect_completion(
                            &aspect_completion_executor,
                            &*seam_ac,
                            &*aspect_path_resolver_factory,
                            k,
                            env,
                        )
                    },
                // Java: com/google/devtools/build/lib/skyframe/CompletionFunction.java:461 CompletionFunction.extractTag
                tag: |k: &blaze_skyframe::SkyKey| {
                    k.downcast::<AspectCompletionKey>().map(|k| {
                        blaze_cmdline::Label::print(k.action_lookup_key.get_label().as_ref())
                    })
                },
            },
        )
        .function(
            <TestCompletionKey as blaze_skyframe::Key>::FUNCTION,
            blaze_skyframe::Tagged {
                function: blaze_skyframe::typed::<TestCompletionKey, _>(move |k, env| {
                    test_completion_function::compute_test_completion(
                        &*seam_test,
                        unrunnable_test_reporter.as_deref(),
                        k,
                        env,
                    )
                }),
                // `((ConfiguredTargetKey) skyKey.argument())`: a TestCompletionKey's argument()
                // is the key itself, so the cast would fail. Neither side gets here: the tag is
                // computed only by `EnvListener::get_tag_from_key`, for a stored event
                // (`report_events_and_get_events_to_store`) or a warning (`handle`), and
                // `compute_test_completion` posts only `TestAttempt` and `TestResult`, which are
                // not stored, and reports no warning.
                // Java: com/google/devtools/build/lib/skyframe/TestCompletionFunction.java:100 TestCompletionFunction.extractTag
                tag: |k: &blaze_skyframe::SkyKey| -> Option<String> {
                    unreachable!("the tag of a test completion key: {k:?}")
                },
            },
        )
        .typed_function::<BuildDriverKey, _>(move |k, env| build_driver.compute(k, env))
}

/// Not Java tests: no Java test covers the completion path resolver (src/test at the pin names
/// `createPathResolverForArtifactValues` nowhere). The expectations follow from
/// SkyframeExecutor.java:657-667, OutputService.java:244, RemoteOutputService.java:215-227,
/// ArtifactPathResolver.java:53-58 and RemoteActionFileSystem.java:297 (isRemote) and :631 (stat,
/// which reads the input metadata first).
#[cfg(test)]
mod path_resolver_factory_tests {
    use std::any::{Any, TypeId};
    use std::fmt;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::sync::Arc;

    use blaze_actions::actions::action_lookup::ActionLookupKey;
    use blaze_actions::{ActionLookupKeyRef, Artifact, ArtifactRoot, RootType};
    use blaze_cmdline::Label;
    use blaze_events::StoredEventHandler;
    use blaze_exec::actions::action_adapters::artifact_input;
    use blaze_exec::actions::completion_context::PathResolverFactory;
    use blaze_exec::actions::{ActionInputMap, FileArtifactValue};
    use blaze_exec::exec::action_execution_context::{ActionInputPrefetcher, RemoteOutputTree};
    use blaze_exec::exec::remote_action_file_system::RemoteActionFileSystem;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, Path, UnixFileSystem};
    use indexmap::IndexMap;

    use super::PathResolverFactoryImpl;
    use crate::skyframe_action_executor::{
        ActionContexts, OutputPermissions, SkyframeActionExecutor, SkyframeActionExecutorConfig,
    };

    /// The owner of the test's output.
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct Owner;

    impl fmt::Display for Owner {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("NULL_ARTIFACT_OWNER")
        }
    }

    impl ActionLookupKey for Owner {
        fn get_label(&self) -> Option<Label> {
            None
        }
        fn get_configuration_checksum(&self) -> Option<String> {
            None
        }
        fn function_name(&self) -> &'static str {
            "NULL_ARTIFACT_OWNER"
        }
        fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
            other.as_any().downcast_ref::<Owner>().is_some()
        }
        fn key_hash(&self) -> u64 {
            let mut h = DefaultHasher::new();
            self.hash(&mut h);
            h.finish()
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    /// A fetcher that never runs: the tests read metadata only.
    struct NoPrefetch;

    impl ActionInputPrefetcher for NoPrefetch {
        fn prefetch_files(
            &self,
            _action: &dyn blaze_exec::actions::ActionExecutionMetadata,
            _action_ref: Option<&blaze_actions::actions::action::ActionRef>,
            _inputs: &[blaze_exec::actions::ActionInputRef],
            _metadata_provider: &dyn blaze_exec::actions::InputMetadataProvider,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The contexts the remote module registers for a build with a cache: `RemoteOutputTree` and
    /// its input fetcher.
    fn remote_contexts() -> ActionContexts {
        let mut contexts = ActionContexts::default();
        contexts.register_raw(
            TypeId::of::<RemoteOutputTree>(),
            Arc::new(RemoteOutputTree::new()),
        );
        let prefetcher: Arc<dyn ActionInputPrefetcher> = Arc::new(NoPrefetch);
        contexts.register_raw(
            TypeId::of::<Arc<dyn ActionInputPrefetcher>>(),
            Arc::new(prefetcher),
        );
        contexts
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        exec_root: Path,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
            let exec_root = fs.get_path(dir.path().to_str().unwrap());
            Fixture {
                _dir: dir,
                exec_root,
            }
        }

        fn factory(&self, contexts: ActionContexts) -> PathResolverFactoryImpl {
            PathResolverFactoryImpl::new(Arc::new(SkyframeActionExecutor::new(
                SkyframeActionExecutorConfig {
                    exec_root: self.exec_root.clone(),
                    action_out_dir: self.exec_root.get_child("action_outs"),
                    external_directory: self.exec_root.get_child("external"),
                    reporter: Arc::new(StoredEventHandler::new()),
                    contexts,
                    client_env: IndexMap::new(),
                    keep_going: false,
                    verbose_failures: false,
                    output_permissions: OutputPermissions::READONLY,
                },
            )))
        }

        /// `bazel-out/k8-fastbuild/bin/p/out`, never written to the local file system.
        fn output(&self) -> Artifact {
            let root = ArtifactRoot::as_derived_root(
                &self.exec_root,
                RootType::OUTPUT,
                &["bazel-out", "k8-fastbuild", "bin"],
            );
            let exec_path = root.get_exec_path().get_relative_str("p/out");
            Artifact::create_derived_artifact(root, exec_path, ActionLookupKeyRef::new(Owner))
        }
    }

    /// A file that exists only in the remote cache.
    fn remote_metadata() -> FileArtifactValue {
        FileArtifactValue::create_for_remote_file(vec![1; 32], 7, 0)
    }

    #[test]
    fn blaze_only_without_the_remote_output_tree_the_resolver_is_identity() {
        let f = Fixture::new();
        let output = f.output();
        let mut map = ActionInputMap::new();
        map.put(artifact_input(&output), remote_metadata());

        let resolver = f
            .factory(ActionContexts::default())
            .create_path_resolver_for_artifact_values(&Arc::new(map));

        let path = resolver.to_path(&output);
        assert_eq!(path.as_fragment(), output.get_path().as_fragment());
        assert!(
            path.get_file_system()
                .as_any()
                .downcast_ref::<RemoteActionFileSystem>()
                .is_none()
        );
    }

    #[test]
    fn blaze_only_a_remote_only_output_is_found_through_the_resolver() {
        let f = Fixture::new();
        let output = f.output();
        // The output's directory exists locally, as the build creates it before the action runs;
        // the file itself is never written. RemoteActionFileSystem resolves each parent of the
        // path through its sources (resolveOneLink, RemoteActionFileSystem.java:332-344), so a
        // directory no source knows ends the lookup.
        output
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let mut map = ActionInputMap::new();
        map.put(artifact_input(&output), remote_metadata());

        let resolver = f
            .factory(remote_contexts())
            .create_path_resolver_for_artifact_values(&Arc::new(map));

        let path = resolver.to_path(&output);
        assert_eq!(path.as_fragment(), output.get_path().as_fragment());
        let remote_file_system = path
            .get_file_system()
            .as_any()
            .downcast_ref::<RemoteActionFileSystem>()
            .expect("the resolver's path is on the RemoteActionFileSystem");
        assert!(remote_file_system.is_remote(path.as_fragment()).unwrap());
        assert_eq!(path.get_file_size().unwrap(), 7);
        assert!(!output.get_path().exists());
    }
}
