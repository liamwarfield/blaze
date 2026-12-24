//! `IncludeScannerSupplier` and `CppIncludeScanningContextImpl`.

use std::collections::HashMap;
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_exec::actions::{EnvironmentalExecException, ExecException, UserExecException};
use blaze_exec::analysis::actions::get_input_path;
use blaze_exec::exec::action_execution_context::ActionExecutionContext;
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use blaze_util::concurrent::executor::ExecutorService;
use blaze_util::profiler::{Profiler, ProfilerTask};
use blaze_vfs::{Path, PathFragment};
use indexmap::IndexSet;
use parking_lot::Mutex;

use super::include_parser::{IncludeParser, Inclusion};
use super::legacy_include_scanner::{LegacyIncludeScanner, PathExistenceCache};
use super::spawn_include_scanner::SpawnIncludeScanner;
use crate::cpp::cpp_compile_action::CppCompileAction;
use crate::cpp::cpp_include_scanning_context::CppIncludeScanningContext;
use crate::cpp::include_scanner::{
    IncludeScanner, IncludeScanningError, IncludeScanningHeaderData,
};

/// `(quoteIncludePaths, includePaths, frameworkIncludePaths)`: the key of a scanner.
// Java: com/google/devtools/build/lib/includescanning/IncludeScannerSupplier.java:41 IncludeScannerSupplier.IncludeScannerParams
// Java: com/google/devtools/build/lib/includescanning/IncludeScannerSupplier.java:56 IncludeScannerParams.hashCode
// Java: com/google/devtools/build/lib/includescanning/IncludeScannerSupplier.java:61 IncludeScannerParams.equals
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct IncludeScannerParams {
    quote_include_paths: Vec<PathFragment>,
    include_paths: Vec<PathFragment>,
    framework_include_paths: Vec<PathFragment>,
}

/// Creates include scanner instances.
///
/// Each include scanner is specific to a given triplet (-I, -isystem, -iquote) of include paths.
///
/// PORT: Java keeps the scanners with weak values (the garbage collector may drop a scanner, and
/// its inclusion cache, that no action uses at the moment); here they live as long as the
/// supplier, which is one command. The cached lookups are only an optimization (see
/// `LegacyIncludeScanner::lookup`).
// Java: com/google/devtools/build/lib/includescanning/IncludeScannerSupplier.java:40 IncludeScannerSupplier
pub struct IncludeScannerSupplier {
    include_parser: Mutex<Option<Arc<IncludeParser>>>,
    /// Cache of include scan results mapping source paths to sets of scanned inclusions. Shared
    /// by all scanner instances.
    include_parse_cache: Arc<Mutex<HashMap<Artifact, Arc<Vec<Inclusion>>>>>,
    /// Cache of include scanner instances mapped by include-path hashes.
    scanners: Mutex<HashMap<IncludeScannerParams, Arc<LegacyIncludeScanner>>>,
    path_cache: Arc<PathExistenceCache>,
    output_path: Path,
    exec_root: Path,
    artifact_factory: Arc<ArtifactFactory>,
    /// `spawnIncludeScannerSupplier`, handed to every scanner.
    spawn_include_scanner: Arc<SpawnIncludeScanner>,
    /// The pool of every scanner's visitor.
    include_pool: Arc<dyn ExecutorService>,
    should_shuffle: bool,
}

impl IncludeScannerSupplier {
    /// `output_path` is `directories.getOutputPath(execRoot.getBaseName())`.
    // Java: com/google/devtools/build/lib/includescanning/IncludeScannerSupplier.java:86 IncludeScannerSupplier.<init>
    pub fn new(
        output_path: Path,
        include_pool: Arc<dyn ExecutorService>,
        should_shuffle: bool,
        exec_root: Path,
        artifact_factory: Arc<ArtifactFactory>,
        spawn_include_scanner: Arc<SpawnIncludeScanner>,
    ) -> IncludeScannerSupplier {
        // Map of grepped include files from input (.cc or .h) to a header-grepped file.
        let path_cache = Arc::new(PathExistenceCache::new(
            exec_root.clone(),
            artifact_factory.clone(),
        ));
        IncludeScannerSupplier {
            include_parser: Mutex::new(None),
            include_parse_cache: Arc::new(Mutex::new(HashMap::new())),
            scanners: Mutex::new(HashMap::new()),
            path_cache,
            output_path,
            exec_root,
            artifact_factory,
            spawn_include_scanner,
            include_pool,
            should_shuffle,
        }
    }

    /// Returns the possibly shared scanner to be used for a given triplet of include paths. The
    /// paths are specified as PathFragments relative to the execution root.
    // Java: com/google/devtools/build/lib/includescanning/IncludeScannerSupplier.java:128 IncludeScannerSupplier.scannerFor
    pub fn scanner_for(
        &self,
        quote_include_paths: &[PathFragment],
        include_paths: &[PathFragment],
        framework_paths: &[PathFragment],
    ) -> Arc<dyn IncludeScanner> {
        let include_parser = self
            .include_parser
            .lock()
            .clone()
            .unwrap_or_else(|| panic!("NullPointerException: includeParser"));
        let key = IncludeScannerParams {
            quote_include_paths: quote_include_paths.to_vec(),
            include_paths: include_paths.to_vec(),
            framework_include_paths: framework_paths.to_vec(),
        };
        let mut scanners = self.scanners.lock();
        let scanner = scanners.entry(key).or_insert_with_key(|key| {
            Arc::new(LegacyIncludeScanner::new(
                include_parser,
                self.include_pool.clone(),
                self.should_shuffle,
                self.include_parse_cache.clone(),
                self.path_cache.clone(),
                &key.quote_include_paths,
                &key.include_paths,
                &key.framework_include_paths,
                &self.output_path,
                self.exec_root.clone(),
                self.artifact_factory.clone(),
                self.spawn_include_scanner.clone(),
            ))
        });
        scanner.clone()
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeScannerSupplier.java:136 IncludeScannerSupplier.init
    pub fn init(&self, include_parser: IncludeParser) {
        let mut current = self.include_parser.lock();
        blaze_util::check_state!(
            current.is_none(),
            "Must only be initialized once: {:?} {:?}",
            current,
            include_parser
        );
        blaze_util::check_state!(self.include_parse_cache.lock().is_empty());
        blaze_util::check_state!(self.scanners.lock().is_empty());
        *current = Some(Arc::new(include_parser));
    }
}

/// The scanner lookup the context uses (Java: `IncludeScannerSupplier.scannerFor`, reached
/// through the context's `Supplier<IncludeScannerSupplier>`).
///
/// PORT: Java's tests replace the supplier with a Mockito mock of the class
/// (`CppIncludeScanningContextImplTest.createIncludeScanningContext`); a trait is the Rust form of
/// that substitution. [`IncludeScannerSupplier`] is the one product implementation.
// Java: com/google/devtools/build/lib/includescanning/IncludeScannerSupplier.java:128 IncludeScannerSupplier.scannerFor
pub trait ScannerSupplier: Send + Sync {
    fn scanner_for(
        &self,
        quote_include_paths: &[PathFragment],
        include_paths: &[PathFragment],
        framework_paths: &[PathFragment],
    ) -> Arc<dyn IncludeScanner>;
}

impl ScannerSupplier for IncludeScannerSupplier {
    fn scanner_for(
        &self,
        quote_include_paths: &[PathFragment],
        include_paths: &[PathFragment],
        framework_paths: &[PathFragment],
    ) -> Arc<dyn IncludeScanner> {
        IncludeScannerSupplier::scanner_for(
            self,
            quote_include_paths,
            include_paths,
            framework_paths,
        )
    }
}

/// Include scanning context implementation.
// Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImpl.java:52 CppIncludeScanningContextImpl
pub struct CppIncludeScanningContextImpl {
    include_scanner_supplier: Arc<dyn ScannerSupplier>,
}

impl CppIncludeScanningContextImpl {
    // Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImpl.java:55 CppIncludeScanningContextImpl.<init>
    pub fn new(
        include_scanner_supplier: Arc<IncludeScannerSupplier>,
    ) -> CppIncludeScanningContextImpl {
        CppIncludeScanningContextImpl {
            include_scanner_supplier,
        }
    }

    /// A context over another scanner lookup (Java's tests: `new
    /// CppIncludeScanningContextImpl(() -> includeScannerSupplier)` with a mocked supplier).
    // Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImpl.java:55 CppIncludeScanningContextImpl.<init>
    pub fn with_scanner_supplier(
        include_scanner_supplier: Arc<dyn ScannerSupplier>,
    ) -> CppIncludeScanningContextImpl {
        CppIncludeScanningContextImpl {
            include_scanner_supplier,
        }
    }

    /// Returns a list of artifacts with all tree artifacts replaced by their expansion or `None`
    /// if we are missing a Skyframe dependency.
    ///
    /// We take an ad-hoc approach, which consults Skyframe to retrieve the tree expansions. This
    /// is necessary because include scanning may include tree artifacts which are not inputs of
    /// the original action.
    // Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImpl.java:149 CppIncludeScanningContextImpl.expandTreeArtifacts
    fn expand_tree_artifacts(
        artifacts: Vec<Artifact>,
        env: &dyn ActionExecutionContext,
    ) -> Result<Option<Vec<Artifact>>, ExecException> {
        let trees: Vec<Artifact> = artifacts
            .iter()
            .filter(|a| a.is_tree_artifact())
            .cloned()
            .collect();
        if trees.is_empty() {
            return Ok(Some(artifacts));
        }

        let mut expansions = Ok(None);
        env.with_environment_for_discovering_inputs(&mut |env| {
            expansions = env.get_tree_artifact_values(&trees);
        });
        // Java: InterruptedException propagates (review round 3, IS-3); a missing value is null.
        let Some(expansions) = expansions? else {
            return Ok(None);
        };
        let mut expansions = expansions.into_iter();
        let mut expanded = Vec::new();
        for artifact in artifacts {
            if !artifact.is_tree_artifact() {
                expanded.push(artifact);
                continue;
            }

            let Some(tree_artifact_value) = expansions.next() else {
                return Ok(None);
            };
            for child in tree_artifact_value.get_children() {
                // Java has no cast here: `getChildren()` is typed `TreeFileArtifact`. Every Blaze
                // tree value with children comes from `TreeArtifactValue::build`, whose production
                // callers all pass `artifact_input` of a blaze_actions artifact: action_adapters.rs
                // `build_tree_artifact_value` and `construct_proxy_tree_metadata`,
                // artifact_function.rs `create_tree_artifact_value_from_action_key`,
                // action_execution_value.rs `transform_shared_tree` and skyframe_action_executor.rs
                // `construct_tree_artifact_value_from_filesystem`. `TreeArtifactValue::new_builder`
                // has no production caller.
                expanded.push(
                    blaze_exec::actions::action_adapters::as_blaze_artifact(&child)
                        .unwrap_or_else(|| {
                            unreachable!("a tree child is not an Artifact: {child:?}")
                        })
                        .clone(),
                );
            }
        }
        Ok(Some(expanded))
    }

    /// PORT: the inputs come in the order of `includes`, the order the scan added them in, which
    /// changes from run to run on a pool; Java's come in the hash order of its concurrent set
    /// (CppIncludeScanningContextImpl.java:68, :174-216). Their one reader,
    /// `CppCompileAction.findUsedHeaders`, sorts them by exec path (CppCompileAction.java:585-591;
    /// cpp_compile_action.rs:1864) before they go anywhere else, so no output shows the order.
    // Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImpl.java:174 CppIncludeScanningContextImpl.collect
    fn collect(
        action_execution_context: &dyn ActionExecutionContext,
        includes: &IndexSet<Artifact>,
        absolute_built_in_include_dirs: &[PathFragment],
        source_file: &Artifact,
    ) -> Result<Vec<Artifact>, ExecException> {
        // Collect inputs and output
        let mut inputs = Vec::with_capacity(includes.len());
        let mut illegal_absolute_include: Option<&Artifact> = None;
        for included in includes {
            // The include scanner adds the sources it scans to the includes, but the source file
            // is already a mandatory input of the action and thus doesn't need to be discovered.
            if included == source_file {
                continue;
            }
            // Check for absolute includes -- we assign the file system root as the root path for
            // such includes
            if included.get_root().get_root().is_absolute() {
                if starts_with_any(
                    get_input_path(action_execution_context, included).as_fragment(),
                    absolute_built_in_include_dirs,
                ) {
                    // Skip include files found in absolute include directories.
                    continue;
                }
                // PORT: when two or more headers qualify, "illegal absolute path to include
                // file" names the one with the smallest exec path (Artifact.EXEC_PATH_COMPARATOR).
                // Java names the first in ConcurrentHashMap order of Artifact.hashCode
                // (CppIncludeScanningContextImpl.java:68, :174-216; Artifact.java:701), which
                // the port does not reproduce; the order the scan adds them in changes from run
                // to run on a pool, so the port fixes its choice (decisions 2026-12-23 17:29
                // (d)). The loop goes on only to find that one.
                if illegal_absolute_include
                    .is_none_or(|i| Artifact::exec_path_comparator(included, i).is_lt())
                {
                    illegal_absolute_include = Some(included);
                }
                continue;
            }
            match included.get_parent() {
                Some(parent) if parent.is_tree_artifact() => {
                    // Note that this means every file in the TreeArtifact becomes an input to the
                    // action, and we have spurious rebuilds if non-included files change.
                    inputs.push(parent.clone());
                }
                _ => inputs.push(included.clone()),
            }
        }
        if let Some(included) = illegal_absolute_include {
            return Err(ExecException::User(UserExecException::new(
                create_failure_detail(
                    &format!(
                        "illegal absolute path to include file: {}",
                        get_input_path(action_execution_context, included)
                    ),
                    failure_details::include_scanning::Code::IllegalAbsolutePath,
                ),
            )));
        }
        Ok(inputs)
    }
}

impl CppIncludeScanningContext for CppIncludeScanningContextImpl {
    // Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImpl.java:61 CppIncludeScanningContextImpl.findAdditionalInputs
    fn find_additional_inputs(
        &self,
        action: &CppCompileAction,
        action_execution_context: &dyn ActionExecutionContext,
        include_scanning_header_data: &IncludeScanningHeaderData,
    ) -> Result<Option<Vec<Artifact>>, ExecException> {
        let mut includes: IndexSet<Artifact> = IndexSet::new();
        includes.extend(action.get_built_in_include_files().iter().cloned());

        // Deduplicate include directories. This can occur especially with "built-in" and
        // "system" include directories because of the way we retrieve them. Duplicate include
        // directories really mess up #include_next directives.
        let mut include_dirs: IndexSet<PathFragment> =
            action.get_include_dirs().into_iter().collect();
        let quote_include_dirs = action.get_quote_include_dirs();
        let framework_include_dirs = action.get_framework_include_dirs();
        let cmdline_includes = include_scanning_header_data.get_cmdline_includes();

        include_dirs.extend(
            include_scanning_header_data
                .get_system_include_dirs()
                .iter()
                .cloned(),
        );

        // Add the system include paths to the list of include paths.
        let mut absolute_built_in_include_dirs = Vec::new();
        for path_fragment in action.get_built_in_include_directories() {
            if path_fragment.is_absolute() {
                absolute_built_in_include_dirs.push(path_fragment.clone());
            }
            include_dirs.insert(path_fragment.clone());
        }

        let include_dir_list: Vec<PathFragment> = include_dirs.into_iter().collect();
        let scanner = self.include_scanner_supplier.scanner_for(
            &quote_include_dirs,
            &include_dir_list,
            &framework_include_dirs,
        );

        let main_source = action.get_main_include_scanner_source();
        let Some(sources) = Self::expand_tree_artifacts(
            action.get_include_scanner_sources(),
            action_execution_context,
        )?
        else {
            return Ok(None);
        };

        let _c = Profiler::instance().profile(
            ProfilerTask::SCANNER,
            action.get_source_file().get_exec_path_string(),
        );
        match scanner.process_async(
            &main_source,
            &sources,
            include_scanning_header_data,
            cmdline_includes,
            &mut includes,
            action_execution_context,
            action.get_grep_includes(),
        ) {
            Ok(()) => {}
            // LegacyIncludeScanner.processAsync: `catch (MissingDepExecException e)`, a Skyframe
            // restart (the input metadata provider's `MissingDepExecException`, carried as an
            // `io::Error`): ignored when `env.valuesMissing()`; otherwise "Missing dep without
            // skyframe request". findAdditionalInputs then returns null.
            // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:619 LegacyIncludeScanner.processAsync
            Err(IncludeScanningError::Io(e))
                if e.get_ref()
                    .and_then(|inner| inner.downcast_ref::<ExecException>())
                    .is_some_and(|inner| matches!(inner, ExecException::MissingDep)) =>
            {
                let mut values_missing = false;
                action_execution_context.with_environment_for_discovering_inputs(&mut |env| {
                    values_missing = env.values_missing();
                });
                if !values_missing {
                    panic!("IllegalStateException: Missing dep without skyframe request: {e}");
                }
                return Ok(None);
            }
            Err(IncludeScanningError::Io(e)) => {
                return Err(ExecException::Environmental(
                    EnvironmentalExecException::with_cause(
                        &e,
                        create_failure_detail(
                            "Include scanning IOException",
                            failure_details::include_scanning::Code::ScanningIoException,
                        ),
                    ),
                ));
            }
            Err(IncludeScanningError::Exec(e)) => return Err(e),
            // Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImpl.java:126 CppIncludeScanningContextImpl.findAdditionalInputs
            Err(IncludeScanningError::NoSuchPackage(message)) => {
                return Err(ExecException::Environmental(
                    EnvironmentalExecException::with_cause(
                        &message,
                        create_failure_detail(
                            &format!("Error for BUILD file during include scanning: {message}"),
                            failure_details::include_scanning::Code::PackageLoadFailure,
                        ),
                    ),
                ));
            }
            // processAsync returned because env.valuesMissing(): findAdditionalInputs returns
            // null.
            Err(IncludeScanningError::ValuesMissing) => return Ok(None),
            // InterruptedException propagates out of findAdditionalInputs; like Java's, its
            // message is not reported.
            Err(IncludeScanningError::Interrupted(_message)) => {
                return Err(ExecException::Interrupted);
            }
        }
        // actionExecutionContext.getEnvironmentForDiscoveringInputs().valuesMissing(): the
        // scanner requests no Skyframe values here (see Hints).
        Self::collect(
            action_execution_context,
            &includes,
            &absolute_built_in_include_dirs,
            action.get_source_file(),
        )
        .map(Some)
    }
}

// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:919 FileSystemUtils.startsWithAny
fn starts_with_any(path: &PathFragment, prefixes: &[PathFragment]) -> bool {
    prefixes.iter().any(|prefix| path.starts_with(prefix))
}

// Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImpl.java:218 CppIncludeScanningContextImpl.createFailureDetail
fn create_failure_detail(
    message: &str,
    detailed_code: failure_details::include_scanning::Code,
) -> FailureDetail {
    FailureDetail {
        message: message.to_owned(),
        category: Some(Category::IncludeScanning(
            failure_details::IncludeScanning {
                code: detailed_code as i32,
                ..Default::default()
            },
        )),
    }
}

// Java: com/google/devtools/build/lib/includescanning/CppIncludeScanningContextImplTest.java runs in
// crates/blaze_sky_top/src/tests/cpp_include_scanning_context_impl_test.rs (it needs
// BuildViewTestCase, which blaze_sky_top holds).

#[cfg(test)]
mod tests {
    use super::*;
    use blaze_actions::actions::artifact_factory::PackageRootLookup;
    use blaze_cmdline::PackageIdentifier;
    use blaze_events::{Clock, ExtendedEventHandler};
    use blaze_exec::actions::{ActionExecutionMetadata, InputMetadataProvider, Spawn};
    use blaze_exec::exec::action_execution_context::ActionContextRegistry;
    use blaze_exec::exec::spawn_runner::ProgressStatus;
    use blaze_exec::util::FileOutErr;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, Root};
    use indexmap::IndexMap;

    struct NoPackageRoots;

    impl PackageRootLookup for NoPackageRoots {
        fn get_root_for_package(&self, _package_identifier: &PackageIdentifier) -> Option<Root> {
            None
        }
    }

    /// An execution context with only an exec root (no action file system, so an input's path
    /// is its own).
    struct ExecRootOnly {
        exec_root: Path,
    }

    impl ActionContextRegistry for ExecRootOnly {}

    impl ActionExecutionContext for ExecRootOnly {
        fn get_exec_root(&self) -> &Path {
            &self.exec_root
        }
        fn get_input_metadata_provider(&self) -> &dyn InputMetadataProvider {
            unreachable!("getInputMetadataProvider")
        }
        fn get_file_out_err(&self) -> &FileOutErr {
            unreachable!("getFileOutErr")
        }
        fn get_client_env(&self) -> &IndexMap<String, String> {
            unreachable!("getClientEnv")
        }
        fn get_event_handler(&self) -> &dyn ExtendedEventHandler {
            unreachable!("getEventHandler")
        }
        fn get_clock(&self) -> &dyn Clock {
            unreachable!("getClock")
        }
        fn maybe_report_subcommand(&self, _spawn: &dyn Spawn, _spawn_runner: Option<&str>) {
            unreachable!("maybeReportSubcommand")
        }
        fn post_progress(&self, _action: &dyn ActionExecutionMetadata, _progress: &ProgressStatus) {
            unreachable!("postProgress")
        }
    }

    /// Not oracle-checked; a choice of the port (decisions 2026-12-23 17:29 (d)). When two
    /// included headers have an illegal absolute path, the error names the one with the
    /// smallest exec path, whichever the scan added first. Java names the first in
    /// ConcurrentHashMap order of `Artifact.hashCode` (CppIncludeScanningContextImpl.java:68,
    /// :174-216).
    #[test]
    fn blaze_only_an_illegal_absolute_include_names_the_smallest_exec_path() {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let exec_root_parent = fs.get_path_fragment(&PathFragment::create("/e/execroot"));
        let exec_root = exec_root_parent.get_relative(&PathFragment::create("_main"));
        let artifact_factory = Arc::new(ArtifactFactory::new(exec_root_parent, "blaze-out"));
        artifact_factory.set_package_roots(Arc::new(NoPackageRoots));
        let absolute_root = Root::absolute_root(&fs);
        let source = |path: &str| {
            artifact_factory.get_source_artifact(&PathFragment::create(path), &absolute_root)
        };
        let main = source("/src/main.cc");
        let mut includes = IndexSet::new();
        includes.insert(main.clone());
        includes.insert(source("/z/later.h"));
        includes.insert(source("/a/first.h"));
        includes.insert(source("/m/middle.h"));

        let error = CppIncludeScanningContextImpl::collect(
            &ExecRootOnly { exec_root },
            &includes,
            /* absolute_built_in_include_dirs= */ &[],
            &main,
        )
        .expect_err("an illegal absolute path");
        assert_eq!(
            error.get_message(),
            "illegal absolute path to include file: /a/first.h"
        );
    }
}
