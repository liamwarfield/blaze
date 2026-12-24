//! `LegacyIncludeScanner` (which, despite its name, is not really legacy), its inclusion cache,
//! and `PathExistenceCache`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use blaze_actions::Artifact;
use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_exec::actions::ExecException;
use blaze_exec::exec::action_execution_context::ActionExecutionContext;
use blaze_util::concurrent::abstract_queue_visitor::{
    AbstractQueueVisitor, ExceptionHandlingMode, ExecutorOwnership,
};
use blaze_util::concurrent::error_classifier::{ErrorClassification, ErrorClassifier};
use blaze_util::concurrent::executor::{Executor, ExecutorService};
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::concurrent::throwable::Throwable;
use blaze_util::java_random::{Random, shuffle};
use blaze_util::thread_interrupt::InterruptedException;
use blaze_vfs::{Path, PathFragment, Root};
use indexmap::IndexSet;
use parking_lot::Mutex;

use super::include_parser::{IncludeParser, Inclusion, Kind};
use super::inclusion_with_context::{IncludeScannerHelper, InclusionWithContext};
use super::spawn_include_scanner::SpawnIncludeScanner;
use crate::cpp::include_scanner::{
    IncludeScanner, IncludeScanningError, IncludeScanningHeaderData,
};

/// Cache to store file existence status for include paths. Only paths that are considered
/// immutable for the duration of the build (any path outside of blaze-out directory will satisfy
/// that criteria) are cached. This information is used by [`LegacyIncludeScanner`].
// Java: com/google/devtools/build/lib/includescanning/PathExistenceCache.java:33 PathExistenceCache
pub struct PathExistenceCache {
    exec_root: Path,
    artifact_factory: Arc<ArtifactFactory>,
    file_existence_cache: Mutex<HashMap<PathFragment, bool>>,
    directory_existence_cache: Mutex<HashMap<PathFragment, bool>>,
}

impl PathExistenceCache {
    // Java: com/google/devtools/build/lib/includescanning/PathExistenceCache.java:42 PathExistenceCache.<init>
    pub fn new(exec_root: Path, artifact_factory: Arc<ArtifactFactory>) -> PathExistenceCache {
        PathExistenceCache {
            exec_root,
            artifact_factory,
            file_existence_cache: Mutex::new(HashMap::new()),
            directory_existence_cache: Mutex::new(HashMap::new()),
        }
    }

    /// Returns true if given path exists and is a file, false otherwise.
    // Java: com/google/devtools/build/lib/includescanning/PathExistenceCache.java:48 PathExistenceCache.fileExists
    pub fn file_exists(&self, exec_path: &PathFragment, is_source: bool) -> bool {
        if let Some(&exists) = self.file_existence_cache.lock().get(exec_path) {
            return exists;
        }
        let path = if is_source {
            self.artifact_factory
                .get_path_from_source_exec_path(&self.exec_root, exec_path)
        } else {
            self.exec_root.get_relative(exec_path)
        };
        let exists = path.is_file();
        *self
            .file_existence_cache
            .lock()
            .entry(exec_path.clone())
            .or_insert(exists)
    }

    /// Returns true if given path exists and is a directory, false otherwise.
    // Java: com/google/devtools/build/lib/includescanning/PathExistenceCache.java:70 PathExistenceCache.directoryExists
    pub fn directory_exists(&self, exec_path: &PathFragment) -> bool {
        if let Some(&exists) = self.directory_existence_cache.lock().get(exec_path) {
            return exists;
        }
        let path = self
            .artifact_factory
            .get_path_from_source_exec_path(&self.exec_root, exec_path);
        let exists = path.is_directory();
        *self
            .directory_existence_cache
            .lock()
            .entry(exec_path.clone())
            .or_insert(exists)
    }
}

/// `(artifact, contextKind, contextPathPos)`: one visit of the include traversal.
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:76 LegacyIncludeScanner.ArtifactWithInclusionContext
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:88 ArtifactWithInclusionContext.hashCode
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:93 ArtifactWithInclusionContext.equals
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ArtifactWithInclusionContext {
    artifact: Artifact,
    context_kind: Option<Kind>,
    context_path_pos: i32,
}

// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:371 LegacyIncludeScanner.LocateOnPathResult
#[derive(Clone, Debug)]
struct LocateOnPathResult {
    path: Option<Artifact>,
    include_position: i32,
    viewed_illegal_output_file: bool,
}

impl LocateOnPathResult {
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:387 LocateOnPathResult.create
    fn create(
        path: Artifact,
        include_position: i32,
        viewed_illegal_output_file: bool,
    ) -> LocateOnPathResult {
        LocateOnPathResult {
            path: Some(path),
            include_position,
            viewed_illegal_output_file,
        }
    }

    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:393 LocateOnPathResult.createNotFound
    fn create_not_found(viewed_illegal_output_file: bool) -> LocateOnPathResult {
        LocateOnPathResult {
            path: None,
            include_position: -1,
            viewed_illegal_output_file,
        }
    }
}

/// C include scanner. Quickly scans C/C++ source files to determine the bounding set of
/// transitively referenced include files.
///
/// Maintains caches for parses and search-matches for performance.
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:75 LegacyIncludeScanner
pub struct LegacyIncludeScanner {
    exec_root: Path,
    artifact_factory: Arc<ArtifactFactory>,
    /// Externally-scoped cache of file path => parsed inclusion set mappings. Shared by scanners
    /// with different search paths.
    file_parse_cache: Arc<Mutex<HashMap<Artifact, Arc<Vec<Inclusion>>>>>,
    parser: Arc<IncludeParser>,
    /// `spawnIncludeScannerSupplier.get()`: the build's remote include scanner.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:401 LegacyIncludeScanner.spawnIncludeScannerSupplier
    spawn_include_scanner: Arc<SpawnIncludeScanner>,
    /// Search path for searching for all quoted "xyz.h" includes, composed of all the -iquote, -I
    /// and -isystem paths (in this order).
    quote_include_paths: Vec<PathFragment>,
    /// The index position within quoteIncludePaths at which framework paths (-F) should be
    /// searched.
    quote_include_paths_framework_index: usize,
    /// Search path for searching for all includes, composed of all the -I and -isystem paths (in
    /// this order).
    include_paths: Vec<PathFragment>,
    /// Search path for searching for all includes from frameworks.
    framework_include_paths: Vec<PathFragment>,
    output_path_fragment: PathFragment,
    absolute_root: Root,
    /// Scanner-scoped cache of inclusions with their resolved files and include path entries.
    inclusion_cache: Mutex<HashMap<InclusionWithContext, LocateOnPathResult>>,
    path_cache: Arc<PathExistenceCache>,
    /// The pool the visitor's tasks run on, shared by every scanner of the build.
    include_pool: Arc<dyn ExecutorService>,
    should_shuffle: bool,
}

/// We are using this Random just for shuffling, so keep the order deterministic by hardcoding
/// the seed.
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:451 LegacyIncludeScanner.CONSTANT_SEED_RANDOM
static CONSTANT_SEED_RANDOM: LazyLock<Random> = LazyLock::new(|| Random::new(88));

impl LegacyIncludeScanner {
    /// Constructs a new IncludeScanner.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:462 LegacyIncludeScanner.<init>
    pub fn new(
        parser: Arc<IncludeParser>,
        include_pool: Arc<dyn ExecutorService>,
        should_shuffle: bool,
        cache: Arc<Mutex<HashMap<Artifact, Arc<Vec<Inclusion>>>>>,
        path_cache: Arc<PathExistenceCache>,
        quote_include_paths: &[PathFragment],
        include_paths: &[PathFragment],
        framework_include_paths: &[PathFragment],
        output_path: &Path,
        exec_root: Path,
        artifact_factory: Arc<ArtifactFactory>,
        spawn_include_scanner: Arc<SpawnIncludeScanner>,
    ) -> LegacyIncludeScanner {
        let mut all_quote_include_paths = quote_include_paths.to_vec();
        all_quote_include_paths.extend(include_paths.iter().cloned());
        let absolute_root = Root::absolute_root(exec_root.get_file_system());
        LegacyIncludeScanner {
            parser,
            include_pool,
            should_shuffle,
            spawn_include_scanner,
            file_parse_cache: cache,
            path_cache,
            artifact_factory,
            quote_include_paths: all_quote_include_paths,
            quote_include_paths_framework_index: quote_include_paths.len(),
            include_paths: include_paths.to_vec(),
            framework_include_paths: framework_include_paths.to_vec(),
            inclusion_cache: Mutex::new(HashMap::new()),
            output_path_fragment: output_path.relative_to(&exec_root),
            exec_root,
            absolute_root,
        }
    }

    /// Locates an included file along the search paths. The result is cacheable.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:124 InclusionCache.locateOnPaths
    fn locate_on_paths(
        &self,
        inclusion: &InclusionWithContext,
        header_data: &IncludeScanningHeaderData,
        only_check_generated: bool,
    ) -> LocateOnPathResult {
        let name = &inclusion.get_inclusion().path_fragment;

        // A framework header must begin with a framework name, followed by a path separator,
        // followed by the rest of the header path. We do not currently support include_next of
        // framework headers.
        let search_framework_include_paths = !self.framework_include_paths.is_empty()
            && !inclusion.get_inclusion().kind.is_next()
            && !name.contains_uplevel_references()
            && PathFragment::contains_separator(name.get_path_string());

        // For #include_next directives we start searching on the include path where we found the
        // previous inclusion.
        let search_start: i32 = if inclusion.get_inclusion().kind.is_next() {
            inclusion.get_context_path_pos()
        } else {
            0
        };

        // Search the header on the remaining paths.
        let paths = if inclusion.get_context_kind() == Some(Kind::Quote) {
            &self.quote_include_paths
        } else {
            &self.include_paths
        };
        let also_search_framework_at_index: i32 =
            if inclusion.get_context_kind() == Some(Kind::Quote) {
                self.quote_include_paths_framework_index as i32
            } else {
                0
            };
        let also_search_framework_at_index = also_search_framework_at_index.max(search_start);
        let mut viewed_illegal_output = false;
        let mut i = search_start;
        while i < paths.len() as i32 {
            if i == also_search_framework_at_index && search_framework_include_paths {
                let framework_name = format!("{}.framework", name.sub_fragment(0, 1));
                let rel_header_path = name.sub_fragment_from(1);
                let result = self.locate_on_framework_paths(
                    &framework_name,
                    &rel_header_path,
                    header_data,
                    only_check_generated,
                    viewed_illegal_output,
                );
                if result.path.is_some() {
                    return result;
                }
                viewed_illegal_output = viewed_illegal_output || result.viewed_illegal_output_file;
            }
            let mut file_fragment = paths[i as usize].get_relative(name);
            if file_fragment.contains_uplevel_references() {
                // Deal with fragments that escape the execroot. They most likely come right back
                // in.
                let exec_root_relative_path = self.exec_root.get_relative(&file_fragment);
                if exec_root_relative_path.starts_with(&self.exec_root) {
                    // Common case: transform #include "../execroot/foo.h" into #include "foo.h"
                    file_fragment = exec_root_relative_path.relative_to(&self.exec_root);
                } else {
                    // Ugh: successfully escaped the exec root. It's their funeral.
                    file_fragment = exec_root_relative_path.as_fragment().clone();
                }
                // This can happen when we are processing Windows paths with backslashes on Unix,
                // since we do not do any #ifdef processing. We can safely discard these here.
                if file_fragment.contains_uplevel_references() {
                    i += 1;
                    continue;
                }
            }
            if only_check_generated && !self.is_output_file(&file_fragment) {
                i += 1;
                continue;
            }
            viewed_illegal_output =
                viewed_illegal_output || self.is_illegal_output_file(&file_fragment, header_data);
            let is_output_directory = file_fragment.starts_with(&self.output_path_fragment);
            if !self.is_file(&file_fragment, name, !is_output_directory, header_data) {
                i += 1;
                continue;
            }
            let artifact = if is_output_directory {
                // May be a normal output file or an inc_library header.
                match header_data.get_header_artifact(&file_fragment) {
                    Some(artifact) => artifact.clone(),
                    None => {
                        // This happens if an included file exists in a cc_inc_library's output
                        // directory, but is not an output of the cc_inc_library.
                        return LocateOnPathResult::create_not_found(viewed_illegal_output);
                    }
                }
            } else if !file_fragment.is_absolute() {
                match self
                    .artifact_factory
                    .resolve_source_artifact(&file_fragment, &blaze_cmdline::repository_name::MAIN)
                {
                    Some(artifact) => artifact,
                    None => {
                        // There was a real file, but we couldn't resolve it, probably because it
                        // belonged to a package that wasn't actually loaded this build.
                        i += 1;
                        continue;
                    }
                }
            } else {
                // This file is given with an absolute path. We will error out after transitive
                // scanning of the top-level source is finished unless this corresponds to a
                // built-in include directory, and will ignore this artifact in any case, but
                // track it here so that its includes can be processed.
                self.artifact_factory
                    .get_source_artifact(&file_fragment, &self.absolute_root)
            };
            // +1 to account for the virtual entry for relative includes.
            return LocateOnPathResult::create(artifact, i + 1, viewed_illegal_output);
        }

        // Not found.
        LocateOnPathResult::create_not_found(viewed_illegal_output)
    }

    /// Locates an included file along the framework search paths. The result is cacheable.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:243 InclusionCache.locateOnFrameworkPaths
    fn locate_on_framework_paths(
        &self,
        framework_name: &str,
        rel_header_path: &PathFragment,
        header_data: &IncludeScanningHeaderData,
        only_check_generated: bool,
        mut viewed_illegal_output: bool,
    ) -> LocateOnPathResult {
        for include_path in &self.framework_include_paths {
            // Construct the full framework path path/to/foo.framework.
            let full_framework_path = include_path.get_relative_str(framework_name);

            if only_check_generated && !self.is_output_file(&full_framework_path) {
                return LocateOnPathResult::create_not_found(viewed_illegal_output);
            }

            // Look for header in path/to/foo.framework/Headers/
            let found_header_path;
            let mut full_header_path = full_framework_path
                .get_relative_str("Headers")
                .get_relative(rel_header_path);

            viewed_illegal_output = viewed_illegal_output
                || self.is_illegal_output_file(&full_header_path, header_data);
            let is_output_directory = full_header_path.starts_with(&self.output_path_fragment);
            if self.is_file(
                &full_header_path,
                rel_header_path,
                is_output_directory,
                header_data,
            ) {
                found_header_path = full_header_path;
            } else {
                // Look for header in path/to/foo.framework/PrivateHeaders/
                full_header_path = full_framework_path
                    .get_relative_str("PrivateHeaders")
                    .get_relative(rel_header_path);
                viewed_illegal_output = viewed_illegal_output
                    || self.is_illegal_output_file(&full_header_path, header_data);
                if self.is_file(
                    &full_header_path,
                    rel_header_path,
                    is_output_directory,
                    header_data,
                ) {
                    found_header_path = full_header_path;
                } else {
                    continue;
                }
            }

            let artifact = if is_output_directory {
                match header_data.get_header_artifact(&found_header_path) {
                    Some(artifact) => artifact.clone(),
                    // Note that the corresponding case for non-framework paths aborts the search
                    // here, but for framework paths, we keep going.
                    None => continue,
                }
            } else if !found_header_path.is_absolute() {
                match self.artifact_factory.resolve_source_artifact(
                    &found_header_path,
                    &blaze_cmdline::repository_name::MAIN,
                ) {
                    Some(artifact) => artifact,
                    None => continue,
                }
            } else {
                self.artifact_factory
                    .get_source_artifact(&found_header_path, &self.absolute_root)
            };
            // Reset contextPathPos to 0 so that include_next in a framework header searches the
            // include paths from the beginning.
            return LocateOnPathResult::create(artifact, 0, viewed_illegal_output);
        }
        // Not found.
        LocateOnPathResult::create_not_found(viewed_illegal_output)
    }

    /// Locates an included file along the search paths.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:328 InclusionCache.lookup
    fn lookup(
        &self,
        inclusion: &InclusionWithContext,
        header_data: &IncludeScanningHeaderData,
    ) -> LocateOnPathResult {
        let cached = self.inclusion_cache.lock().get(inclusion).cloned();
        let Some(result) = cached else {
            // Do not use computeIfAbsent() as the implementation of locateOnPaths might do
            // multiple file stats.
            let result = self.locate_on_paths(inclusion, header_data, false);
            self.inclusion_cache
                .lock()
                .insert(inclusion.clone(), result.clone());
            return result;
        };
        // If the previous computation for this inclusion had a different pathToDeclaredHeader
        // map, result may not be valid for this lookup. Because this is a hot spot, we tolerate a
        // known correctness bug but try to catch most issues.
        // (1) [correct]: The prior computation found an output file, but that file is not in the
        // current lookup's inputs. We don't reuse the computation. b/149935208.
        // (2) [correct]: The prior computation checked an output path not in its legal outputs,
        // and then didn't find a file anywhere. However, that output file is a legal input for
        // this lookup. We don't reuse the computation. b/2097998.
        // (3) [INCORRECT]: Same as (2), except that the prior computation found a file after
        // checking the output path not in its legal inputs. We incorrectly cache this
        // computation, assuming it is very rare. b/150307245.
        match &result.path {
            Some(path) => {
                if path.is_source_artifact()
                    || header_data.get_header_artifact(path.get_exec_path()) == Some(path)
                {
                    return result;
                }
            }
            None => {
                if !result.viewed_illegal_output_file {
                    return result;
                }
            }
        }

        let result = self.locate_on_paths(inclusion, header_data, true);
        if result.path.is_some() || !result.viewed_illegal_output_file {
            // In this case, the result is now cachable either because a file has been found or
            // because there are no more illegal output files.
            self.inclusion_cache
                .lock()
                .insert(inclusion.clone(), result.clone());
        }
        result
    }

    /// Locates an included file relative to the including file. The result is not cacheable.
    ///
    /// Returns the resolved artifact, or `None` if no file could be found.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:504 LegacyIncludeScanner.locateRelative
    fn locate_relative(
        &self,
        inclusion: &Inclusion,
        header_data: &IncludeScanningHeaderData,
        includer: &Artifact,
        parent: &PathFragment,
    ) -> Option<Artifact> {
        if inclusion.kind != Kind::Quote {
            return None;
        }
        let name = &inclusion.path_fragment;

        // The most effective way to see that something is not a relative inclusion is to see
        // whether the include statement starts with a directory (has a '/') and whether that
        // directory exists. We only do this for source files as we never match generated files
        // against the file system.
        if includer.is_source_artifact() && !name.contains_uplevel_references() {
            let first_segment = name.get_segment(0);
            if first_segment.len() < name.get_path_string().len()
                && !self
                    .path_cache
                    .directory_exists(&parent.get_relative_str(first_segment))
            {
                return None;
            }
        }
        let exec_path = parent.get_relative(name);
        if !self.is_file(&exec_path, name, includer.is_source_artifact(), header_data) {
            return None;
        }
        let parent_directory = includer
            .get_root_relative_path()
            .get_parent_directory()
            .unwrap_or_else(|| panic!("NullPointerException: getParentDirectory()"));
        let root_relative_path = parent_directory.get_relative(name);
        if root_relative_path.contains_uplevel_references() {
            // An include cannot break out of a (package path) root via a relative inclusion.
            return None;
        }
        if let Some(header) = header_data.get_header_artifact(&exec_path) {
            return Some(header.clone());
        }
        let root = includer.get_root();
        let source_artifact = self.artifact_factory.resolve_source_artifact_with_ancestor(
            name,
            Some(parent),
            Some(root),
            &blaze_cmdline::repository_name::MAIN,
        );
        if source_artifact.is_none() {
            // If the name had up-level references, this path may not be under any package.
            // Otherwise, we must have gotten an artifact, since it should be under the same
            // package as the including artifact.
            blaze_util::check_state!(
                name.contains_uplevel_references(),
                "{} {} {} {:?}",
                name,
                parent,
                root_relative_path,
                root
            );
        }
        source_artifact
    }

    /// Returns whether the given path exists in the filesystem.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:555 LegacyIncludeScanner.isFile
    fn is_file(
        &self,
        exec_path: &PathFragment,
        include_as_written: &PathFragment,
        is_source: bool,
        header_data: &IncludeScanningHeaderData,
    ) -> bool {
        if self.is_output_file(exec_path) {
            return header_data.is_declared_header(exec_path);
        }
        if is_source && !exec_path.is_absolute() && exec_path.ends_with(include_as_written) {
            // Verify that the directory of execPath exists as an optimization. If testing whether
            // "a/b/c.h" is a file beneath the include path "e/f/", verify that "e/f/a" and
            // "e/f/a/b" are valid directories (and cache the result).
            let exec_path_segments = exec_path.segment_count();
            let name_segments = include_as_written.segment_count();
            for i in (exec_path_segments - name_segments + 1)..exec_path_segments {
                if !self
                    .path_cache
                    .directory_exists(&exec_path.sub_fragment(0, i))
                {
                    return false;
                }
            }
        }
        // Shortcut: If this is a declared header, it's bound to exist.
        if header_data.is_declared_header(exec_path) {
            return true;
        }
        self.path_cache.file_exists(exec_path, is_source)
    }

    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:639 LegacyIncludeScanner.isIllegalOutputFile
    fn is_illegal_output_file(
        &self,
        include_file: &PathFragment,
        header_data: &IncludeScanningHeaderData,
    ) -> bool {
        self.is_output_file(include_file) && !header_data.is_declared_header(include_file)
    }

    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:644 LegacyIncludeScanner.isOutputFile
    fn is_output_file(&self, path: &PathFragment) -> bool {
        path.starts_with(&self.output_path_fragment)
    }
}

/// `checkForInterrupt(operation, source)`: an interrupt ends the scan with
/// `InterruptedException("Include scanning interrupted while <operation> <source>")`.
///
/// We require passing in the operation and the source to avoid intermediate String operations.
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:628 LegacyIncludeScanner.checkForInterrupt
fn check_for_interrupt(operation: &str, source: &Artifact) -> Result<(), IncludeScanningError> {
    if blaze_shell::thread_interrupt::interrupted() {
        return Err(IncludeScanningError::Interrupted(format!(
            "Include scanning interrupted while {operation} {source}"
        )));
    }
    Ok(())
}

/// `new UncheckedIOException(e)`: the `IOException` of a task, thrown out of it (with
/// `std::panic::panic_any`) and unwrapped by [`IncludeVisitor::sync`].
// PORT: JDK class UncheckedIOException, a holder of its cause; not a port of its source
struct UncheckedIoException(std::io::Error);

/// The `ExecException` of a task, thrown out of it and unwrapped by [`IncludeVisitor::sync`].
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:968 LegacyIncludeScanner.ExecRuntimeException
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:971 ExecRuntimeException.<init>
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:976 ExecRuntimeException.getRealCause
struct ExecRuntimeException(ExecException);

/// The `InterruptedException` (its message) of a task, thrown out of it and unwrapped by
/// [`IncludeVisitor::sync`].
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:981 LegacyIncludeScanner.InterruptedRuntimeException
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:984 InterruptedRuntimeException.<init>
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:989 InterruptedRuntimeException.getRealCause
struct InterruptedRuntimeException(String);

/// Throws the error of a task as the unchecked exception that wraps it
/// (LegacyIncludeScanner.java:863-869, :953-959).
fn throw_unchecked(e: IncludeScanningError) -> ! {
    match e {
        IncludeScanningError::Io(e) => std::panic::panic_any(UncheckedIoException(e)),
        IncludeScanningError::Exec(e) => std::panic::panic_any(ExecRuntimeException(e)),
        IncludeScanningError::Interrupted(message) => {
            std::panic::panic_any(InterruptedRuntimeException(message))
        }
        // Not reached. This function's one caller is `IncludeVisitor::execute`, which runs the
        // tasks of `process_async_if_not_extracted` (`process`) and of
        // `process_file_level_hints_async` (`process_bulk_async`); Java's two declare only
        // IOException, ExecException and InterruptedException (LegacyIncludeScanner.java:782-783,
        // :934). The other two kinds are built only in `Hints::get_path_level_hinted_inclusions`
        // (include_parser.rs:392, :415, :443), which `process_async` calls in the calling thread
        // before the visitor exists.
        IncludeScanningError::NoSuchPackage(_) | IncludeScanningError::ValuesMissing => {
            unreachable!("an include scanning task failed with {e:?}")
        }
    }
}

/// Treats lost inputs (`LostInputsExecException`) with higher priority so that rewinding can be
/// initiated.
///
/// Notably, this allows lost inputs to be prioritized over a missing dependency
/// (`MissingDepExecException`), which is more likely to resolve on its own (Skyframe evaluation
/// of the missing dep completes).
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:654 LegacyIncludeScanner.INCLUDE_SCANNING_ERROR_CLASSIFIER
struct IncludeScanningErrorClassifier;

impl ErrorClassifier for IncludeScanningErrorClassifier {
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:657 LegacyIncludeScanner.classifyException
    fn classify_exception(&self, e: &Throwable) -> ErrorClassification {
        if let Some(ExecRuntimeException(exec)) = e.downcast_ref::<ExecRuntimeException>() {
            return match exec {
                ExecException::Environmental(environmental)
                    if environmental.lost_inputs.is_some() =>
                {
                    ErrorClassification::NotCriticalHigherPriority
                }
                _ => ErrorClassification::NotCritical,
            };
        }
        if e.downcast_ref::<UncheckedIoException>().is_some()
            || e.downcast_ref::<InterruptedRuntimeException>().is_some()
        {
            return ErrorClassification::NotCritical;
        }
        // Every other throwable of a task is a panic, Java's `RuntimeException`: probably a
        // crash. (Java's `default` arm, a checked exception, has no counterpart: a task throws
        // only unchecked ones.)
        ErrorClassification::Critical
    }
}

/// A set of visited artifacts that tasks on the pool add to (Java passes the same `Set` to them).
type VisitedSet = Arc<Mutex<IndexSet<Artifact>>>;

/// What the visitor's tasks share: Java's `IncludeVisitor` object with its outer
/// `LegacyIncludeScanner`.
struct VisitorState<'a> {
    scanner: &'a LegacyIncludeScanner,
    action_execution_context: &'a dyn ActionExecutionContext,
    grep_includes: Option<&'a Artifact>,
    header_data: &'a IncludeScanningHeaderData,
    /// The set of all processed inclusions, to avoid processing duplicate inclusions.
    visited_inclusions: Mutex<HashSet<ArtifactWithInclusionContext>>,
    /// The `AbstractQueueVisitor` that `IncludeVisitor` extends.
    queue_visitor: AbstractQueueVisitor,
}

/// Implements a potentially parallel traversal over source files using a thread pool shared
/// across different IncludeScanner instances.
///
/// PORT: a handle on the shared state, which a task clones; its lifetime is erased (see
/// [`LegacyIncludeScanner::process_async`] and [`AwaitTasksOnExit`]).
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:675 LegacyIncludeScanner.IncludeVisitor
// Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:685 IncludeVisitor.<init>
#[derive(Clone)]
struct IncludeVisitor {
    state: Arc<VisitorState<'static>>,
}

/// Waits, when it is dropped, until no task of the visitor is left: on return, on error and on
/// unwind of [`LegacyIncludeScanner::process_async`]. Then it checks that no handle on the
/// shared state is left, and aborts the process if one is: a task that an executor kept, or a
/// handle copied out of a task, would otherwise read the caller's state after it is gone (see the
/// SAFETY comment in `process_async`).
///
/// PORT: no Java counterpart. A Java task holds the objects it reads by reference, so they live
/// as long as it runs; here the tasks borrow the caller's state (the scanner, the context, the
/// header data), so the call that lent it may not return before they have ended. After a
/// catastrophe (a task the pool refused) Java's `sync` throws at once, before the remaining
/// tasks have ended (AbstractQueueVisitor.java:611); here `process_async` returns that error only
/// after them.
struct AwaitTasksOnExit<'a> {
    queue_visitor: AbstractQueueVisitor,
    /// The shared state, not kept alive by the guard.
    state: std::sync::Weak<VisitorState<'a>>,
}

impl Drop for AwaitTasksOnExit<'_> {
    fn drop(&mut self) {
        self.queue_visitor.await_no_remaining_tasks();
        let handles = self.state.strong_count();
        if handles != 0 {
            eprintln!(
                "include scanning: {handles} handle(s) on the visitor's state outlive its tasks; \
                 aborting before they read freed memory"
            );
            std::process::abort();
        }
    }
}

impl IncludeVisitor {
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:703 IncludeVisitor.processInternal
    fn process_internal(
        &self,
        main_source: &Artifact,
        sources: &[Artifact],
        cmdline_includes: &[String],
        includes: &VisitedSet,
        path_hints: &[Artifact],
    ) -> Result<(), IncludeScanningError> {
        match self.process_internal_body(
            main_source,
            sources,
            cmdline_includes,
            includes,
            path_hints,
        ) {
            Ok(()) => Ok(()),
            // An error of `sync` itself: Java's catch calls `sync` again, which waits for no
            // task (the first one waited for all of them, or threw a catastrophe, which it
            // throws again) and throws the same saved throwable. PORT: not called again here,
            // since the visitor throws a task's throwable whose payload cannot be copied only
            // once (abstract_queue_visitor.rs `Saved::rethrow`); the error is the same.
            Err(ProcessError::Sync(e)) => Err(e),
            Err(ProcessError::Frame(e)) => {
                // Careful: Do not leak visitation threads if we have an exception in the initial
                // thread.
                self.sync()?;
                Err(e)
            }
        }
    }

    /// The `try` block of `processInternal`. PORT: an error says whether `sync` threw it (see
    /// [`Self::process_internal`]).
    fn process_internal_body(
        &self,
        main_source: &Artifact,
        sources: &[Artifact],
        cmdline_includes: &[String],
        includes: &VisitedSet,
        path_hints: &[Artifact],
    ) -> Result<(), ProcessError> {
        let sync = || self.sync().map_err(ProcessError::Sync);
        // Process cmd line includes, if specified.
        if !cmdline_includes.is_empty() {
            self.process_cmdline_includes(main_source, cmdline_includes, includes)
                .map_err(ProcessError::Frame)?;
            sync()?;
        }

        self.process_bulk_async(sources, includes)
            .map_err(ProcessError::Frame)?;
        sync()?;

        // Process include hints
        let scanner = self.state.scanner;
        if let Some(hints) = scanner.parser.get_hints() {
            // Hints.syscallCache: the executor's cache, as the context has it (see Hints::new).
            let syscall_cache = self.state.action_execution_context.get_syscall_cache();
            // Follow "path" hints.
            self.process_bulk_async(path_hints, includes)
                .map_err(ProcessError::Frame)?;
            // Follow "file" hints for the primary sources.
            for source in sources {
                self.process_file_level_hints_async(
                    hints.get_file_level_hinted_inclusions_legacy(source, &syscall_cache),
                    includes,
                );
            }
            sync()?;

            // Follow "file" hints for all included headers, transitively.
            let mut frontier: Vec<Artifact> = includes.lock().iter().cloned().collect();
            while !frontier.is_empty() {
                let adjacent: VisitedSet = Arc::new(Mutex::new(IndexSet::new()));
                for include in &frontier {
                    self.process_file_level_hints_async(
                        hints.get_file_level_hinted_inclusions_legacy(include, &syscall_cache),
                        &adjacent,
                    );
                }
                sync()?;
                // Keep novel nodes as the next frontier.
                let mut adjacent = std::mem::take(&mut *adjacent.lock());
                let mut includes = includes.lock();
                adjacent.retain(|a| includes.insert(a.clone()));
                frontier = adjacent.into_iter().collect();
            }
        }
        Ok(())
    }

    /// Block for the completion of all outstanding visitations.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:757 IncludeVisitor.sync
    fn sync(&self) -> Result<(), IncludeScanningError> {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.state.queue_visitor.await_quiescence(true)
        }));
        let payload = match result {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(InterruptedException)) => {
                return Err(IncludeScanningError::Interrupted(
                    "Interrupted during include visitation".to_string(),
                ));
            }
            Err(payload) => payload,
        };
        let payload = match payload.downcast::<UncheckedIoException>() {
            Ok(e) => return Err(IncludeScanningError::Io(e.0)),
            Err(payload) => payload,
        };
        let payload = match payload.downcast::<ExecRuntimeException>() {
            Ok(e) => return Err(IncludeScanningError::Exec(e.0)),
            Err(payload) => payload,
        };
        match payload.downcast::<InterruptedRuntimeException>() {
            Ok(e) => Err(IncludeScanningError::Interrupted(e.0)),
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    /// Hands `task` to the visitor (`super.execute`): its error is thrown as the unchecked
    /// exception that wraps it.
    ///
    /// `actionExecutionContext.getThreadStateReceiverForMetrics().started()` around the task
    /// (LegacyIncludeScanner.java:858-859, :954-955) is not called: in Bazel the receiver is
    /// always `ThreadStateReceiver.NULL_INSTANCE` (nothing calls
    /// `WorkspaceBuilder.setSkyKeyStateReceiver`), whose `started()` does nothing; see the skip
    /// line at blaze_exec `exec/action_execution_context.rs:101`.
    fn execute(
        &self,
        task: impl FnOnce(&IncludeVisitor) -> Result<(), IncludeScanningError> + Send + 'static,
    ) {
        let visitor = self.clone();
        self.state.queue_visitor.execute(Box::new(move || {
            if let Err(e) = task(&visitor) {
                throw_unchecked(e);
            }
        }));
    }

    /// Processes a given file for includes and populates the provided set with the visited
    /// includes.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:781 IncludeVisitor.process
    fn process(
        &self,
        source: &Artifact,
        context_path_pos: i32,
        context_kind: Option<Kind>,
        visited: &VisitedSet,
    ) -> Result<(), IncludeScanningError> {
        check_for_interrupt("processing", source)?;

        let scanner = self.state.scanner;
        // PORT: `fileParseCache` is a map of finished extractions, not Java's map of futures with
        // put-if-absent, a wait on another thread's extraction, and removal and retry on a
        // failure (LegacyIncludeScanner.java:786-817): two tasks that reach one file at once both
        // extract it, with an equal result. Open as docs/missing-features.md, test-port's table,
        // row 1 (REMAINING item 1); it waits on blaze_util's value-carrying future (I3's row 7).
        let cached = scanner.file_parse_cache.lock().get(source).cloned();
        let inclusions = match cached {
            Some(inclusions) => inclusions,
            None => {
                let inclusions = Arc::new(scanner.parser.extract_inclusions_from_file(
                    source,
                    self.state.action_execution_context,
                    self.state.grep_includes,
                    Some(&scanner.spawn_include_scanner),
                    scanner.is_output_file(source.get_exec_path()),
                )?);
                scanner
                    .file_parse_cache
                    .lock()
                    .entry(source.clone())
                    .or_insert(inclusions)
                    .clone()
            }
        };

        let maybe_shuffled_inclusions =
            maybe_shuffle(&inclusions, scanner.should_shuffle, &CONSTANT_SEED_RANDOM);

        // For each inclusion: get or locate its target file & recursively process
        let mut helper =
            IncludeScannerHelper::new(&scanner.include_paths, &scanner.quote_include_paths, source);
        let parent = source
            .get_exec_path()
            .get_parent_directory()
            .unwrap_or_else(|| panic!("NullPointerException: getParentDirectory()"));
        for inclusion in maybe_shuffled_inclusions.iter() {
            let inclusion =
                helper.create_inclusion_with_context(inclusion, context_path_pos, context_kind);
            self.find_and_process(&inclusion, source, &parent, visited)?;
        }
        Ok(())
    }

    /// Visits an inclusion starting from a source file.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:873 IncludeVisitor.findAndProcess
    fn find_and_process(
        &self,
        inclusion: &InclusionWithContext,
        source: &Artifact,
        parent: &PathFragment,
        visited: &VisitedSet,
    ) -> Result<(), IncludeScanningError> {
        let scanner = self.state.scanner;
        let header_data = self.state.header_data;
        // Try to find the included file relative to the file that contains the inclusion.
        // Relative inclusions are handled like the first entry on the quote include path.
        let mut include_file =
            scanner.locate_relative(inclusion.get_inclusion(), header_data, source, parent);
        let mut context_path_pos = 0;
        let mut context_kind = None;

        check_for_interrupt("visiting", source)?;

        // If nothing has been found, get an inclusion from the cache. This will automatically
        // search on the include paths and populate the cache if necessary.
        if include_file.is_none() {
            let result = scanner.lookup(inclusion, header_data);
            include_file = result.path;
            context_path_pos = result.include_position;
            context_kind = inclusion.get_context_kind();
        }

        // Recursively process the found file (if not yet done).
        let Some(include_file) = include_file else {
            return Ok(());
        };
        if scanner.is_illegal_output_file(include_file.get_exec_path(), header_data)
            || !header_data.is_legal_header(&include_file)
        {
            return Ok(());
        }
        // A statement of its own, so that the lock is released before the recursion below.
        let first_visit =
            self.state
                .visited_inclusions
                .lock()
                .insert(ArtifactWithInclusionContext {
                    artifact: include_file.clone(),
                    context_kind,
                    context_path_pos,
                });
        if first_visit {
            visited.lock().insert(include_file.clone());
            if header_data.is_modular_header(&include_file) {
                return Ok(());
            }
            self.process_async_if_not_extracted(
                &include_file,
                context_path_pos,
                context_kind,
                visited,
            )?;
        }
        Ok(())
    }

    /// Same as [`Self::process`], but executes asynchronously if the #include lines of `source`
    /// haven't been extracted yet. For sources that have already been extracted, just continue
    /// walking them in the current thread. The overhead of scheduling this on other threads is
    /// larger than the gain in concurrency. The only really slow operation is the (possibly
    /// remote) extraction of includes.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:849 IncludeVisitor.processAsyncIfNotExtracted
    fn process_async_if_not_extracted(
        &self,
        source: &Artifact,
        context_path_pos: i32,
        context_kind: Option<Kind>,
        visited: &VisitedSet,
    ) -> Result<(), IncludeScanningError> {
        // `cacheResult != null && cacheResult.isDone()`: an entry of the cache is a finished
        // extraction.
        let extracted = self
            .state
            .scanner
            .file_parse_cache
            .lock()
            .contains_key(source);
        if extracted {
            self.process(source, context_path_pos, context_kind, visited)
        } else {
            let source = source.clone();
            let visited = visited.clone();
            self.execute(move |visitor| {
                visitor.process(&source, context_path_pos, context_kind, &visited)
            });
            Ok(())
        }
    }

    /// Processes a given list of includes for a given base file and populates the provided set
    /// with the visited includes.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:916 IncludeVisitor.processCmdlineIncludes
    fn process_cmdline_includes(
        &self,
        source: &Artifact,
        includes: &[String],
        visited: &VisitedSet,
    ) -> Result<(), IncludeScanningError> {
        let parent = source
            .get_exec_path()
            .get_parent_directory()
            .unwrap_or_else(|| panic!("NullPointerException: getParentDirectory()"));
        for incl in includes {
            let inclusion = InclusionWithContext::simple(incl, Kind::Quote);
            self.find_and_process(&inclusion, source, &parent, visited)?;
        }
        Ok(())
    }

    /// Processes a bunch sources asynchronously and adds them and their included files to the
    /// provided set.
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:933 IncludeVisitor.processBulkAsync
    fn process_bulk_async(
        &self,
        sources: &[Artifact],
        visited: &VisitedSet,
    ) -> Result<(), IncludeScanningError> {
        for source in sources {
            // TODO(djasper): This looks suspicious. We should only stop based on
            // visitedInclusions.
            if !visited.lock().insert(source.clone()) {
                continue;
            }
            self.process_async_if_not_extracted(
                source, /* context_path_pos= */ -1, /* context_kind= */ None, visited,
            )?;
        }
        Ok(())
    }

    /// PORT: takes the hinted inclusions of the include, which the caller has read
    /// (`hints.getFileLevelHintedInclusionsLegacy(include)`, the method's first statement).
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:945 IncludeVisitor.processFileLevelHintsAsync
    fn process_file_level_hints_async(&self, sources: Vec<Artifact>, also_visited: &VisitedSet) {
        // Early-out if there's nothing to do to avoid enqueuing a closure
        if sources.is_empty() {
            return;
        }
        let also_visited = also_visited.clone();
        self.execute(move |visitor| visitor.process_bulk_async(&sources, &also_visited));
    }
}

/// Which part of `processInternal` an error came from (see [`IncludeVisitor::process_internal`]).
enum ProcessError {
    /// Thrown by `sync`.
    Sync(IncludeScanningError),
    /// Thrown by the calling thread's own visit.
    Frame(IncludeScanningError),
}

/// The shuffle of `process` (LegacyIncludeScanner.java:819-827): with `shouldShuffle`, the
/// inclusions in the order `Collections.shuffle(list, random)` gives them; otherwise in their
/// own order.
fn maybe_shuffle<'i>(
    inclusions: &'i [Inclusion],
    should_shuffle: bool,
    random: &Random,
) -> std::borrow::Cow<'i, [Inclusion]> {
    if should_shuffle {
        // Shuffle the inclusions to get better parallelism. See b/62200470.
        let mut shuffled_inclusions = inclusions.to_vec();
        shuffle(&mut shuffled_inclusions, random);
        std::borrow::Cow::Owned(shuffled_inclusions)
    } else {
        std::borrow::Cow::Borrowed(inclusions)
    }
}

impl IncludeScanner for LegacyIncludeScanner {
    // Java: com/google/devtools/build/lib/includescanning/LegacyIncludeScanner.java:586 LegacyIncludeScanner.processAsync
    fn process_async(
        &self,
        main_source: &Artifact,
        sources: &[Artifact],
        include_scanning_header_data: &IncludeScanningHeaderData,
        cmdline_includes: &[String],
        includes: &mut IndexSet<Artifact>,
        action_execution_context: &dyn ActionExecutionContext,
        grep_includes: Option<&Artifact>,
    ) -> Result<(), IncludeScanningError> {
        let path_hints = match self.parser.get_hints() {
            None => Vec::new(),
            Some(hints) => {
                // parser.getHints().getPathLevelHintedInclusions(quoteIncludePaths, env); if
                // (env.valuesMissing()) return;
                let mut path_hints = Ok(Vec::new());
                action_execution_context.with_environment_for_discovering_inputs(&mut |env| {
                    path_hints = hints.get_path_level_hinted_inclusions(
                        &self.quote_include_paths,
                        env,
                        action_execution_context.get_event_handler(),
                    );
                });
                path_hints?
            }
        };

        let queue_visitor = AbstractQueueVisitor::with_executor_service(
            self.include_pool.clone(),
            ExecutorOwnership::Shared,
            ExceptionHandlingMode::FailFast,
            Arc::new(IncludeScanningErrorClassifier),
        );
        let state: Arc<VisitorState<'_>> = Arc::new(VisitorState {
            scanner: self,
            action_execution_context,
            grep_includes,
            header_data: include_scanning_header_data,
            visited_inclusions: Mutex::new(HashSet::new()),
            queue_visitor: queue_visitor.clone(),
        });
        // Declared before the visitor, so that it is dropped after it, last of all.
        let await_tasks = AwaitTasksOnExit {
            queue_visitor,
            state: Arc::downgrade(&state),
        };
        // SAFETY: only the lifetime changes; the borrowed state (`self`, the context, the
        // header data, `grep_includes`) outlives every use of the 'static handle, by this count
        // protocol of the visitor: the count of remaining tasks goes up before a task is handed
        // to the pool (abstract_queue_visitor.rs `execute_with_executor_service`), and down only
        // after the task's closure has run and been dropped (`WrappedRunnable::run` calls the
        // boxed closure by value, which drops its captures, among them its clone of the handle,
        // before `decrement_remaining_tasks`); a task the pool refuses must have been dropped
        // unrun before `record_error` takes it off the count. `await_tasks` waits on the
        // visitor's zero-remaining-tasks monitor when it is dropped, which is when this call
        // returns, by a value, an error or an unwind; `visitor` below, the frame's own handle, is
        // dropped before it. So when this call returns no clone of the handle is left and no task
        // runs.
        //
        // Preconditions, which the compiler does not check:
        // - An executor whose `execute` panics must not keep the runnable (it must drop it before
        //   the panic leaves `execute`). The four pools of IncludeScanningModule.java:326-351
        //   meet it: the thread-per-task executor, the reuse pool and the slack pool (both a
        //   `ThreadPoolExecutor` over a `SynchronousQueue` with at least one core thread, whose
        //   refusal hands the runnable to the caller-runs handler or drops it), and the direct
        //   executor (which refuses before it takes the runnable). A `ThreadPoolExecutor` over a
        //   queue that holds tasks would not: it queues the runnable and then panics when it
        //   cannot start a worker for it (thread_pool_executor.rs:695-699).
        // - No reference may be copied out of the 'static state into anything that outlives the
        //   task or this call.
        // `await_tasks` checks the result: it aborts the process if a handle is left after the
        // wait.
        let state: Arc<VisitorState<'static>> = unsafe {
            std::mem::transmute::<Arc<VisitorState<'_>>, Arc<VisitorState<'static>>>(state)
        };
        let visitor = IncludeVisitor { state };
        let shared_includes: VisitedSet = Arc::new(Mutex::new(std::mem::take(includes)));
        let result = visitor.process_internal(
            main_source,
            sources,
            cmdline_includes,
            &shared_includes,
            &path_hints,
        );
        drop(visitor);
        drop(await_tasks);
        *includes = std::mem::take(&mut *shared_includes.lock());
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blaze_actions::actions::artifact_factory::PackageRootLookup;
    use blaze_cmdline::PackageIdentifier;
    use blaze_events::{Clock, ExtendedEventHandler};
    use blaze_exec::actions::{
        ActionExecutionMetadata, EnvironmentalExecException, InputMetadataProvider, Spawn,
    };
    use blaze_exec::exec::action_execution_context::ActionContextRegistry;
    use blaze_exec::exec::spawn_runner::ProgressStatus;
    use blaze_exec::util::FileOutErr;
    use blaze_protos::failure_details::FailureDetail;
    use blaze_util::concurrent::direct_executor_service::new_direct_executor_service;
    use blaze_util::concurrent::executor::{RejectedExecutionException, Runnable};
    use blaze_util::concurrent::executor_util::new_slack_pool;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem};
    use indexmap::IndexMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    /// No package has a root: every source path resolves below the exec root, and an absolute
    /// path stays itself.
    struct NoPackageRoots;

    impl PackageRootLookup for NoPackageRoots {
        fn get_root_for_package(&self, _package_identifier: &PackageIdentifier) -> Option<Root> {
            None
        }
    }

    /// An execution context with only an exec root; the scan reads files through it.
    struct ExecRootOnly {
        exec_root: Path,
    }

    impl ActionContextRegistry for ExecRootOnly {}

    impl ActionExecutionContext for ExecRootOnly {
        fn get_exec_root(&self) -> &Path {
            &self.exec_root
        }
        fn get_input_metadata_provider(&self) -> &dyn InputMetadataProvider {
            unreachable!("getInputMetadataProvider: no output file is scanned")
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

    /// An in-memory file system that holds `files` (path, content); a path listed in
    /// `unreadable` is made unreadable.
    fn file_system(files: &[(String, String)], unreadable: &[&str]) -> FileSystemRef {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        for (path, content) in files {
            let path = fs.get_path_fragment(&PathFragment::create(path));
            path.get_parent_directory()
                .unwrap()
                .create_directory_and_parents()
                .unwrap();
            blaze_vfs::file_system_utils::write_content_as_latin1(&path, content).unwrap();
        }
        for path in unreadable {
            fs.get_path_fragment(&PathFragment::create(path))
                .set_readable(false)
                .unwrap();
        }
        fs
    }

    /// Scans `/src/main.cc` with the include path `/inc` over `fs`, on `include_pool`, and
    /// returns what `processAsync` returned with the exec paths of `includes` in their order.
    fn scan_main_on(
        fs: &FileSystemRef,
        include_pool: Arc<dyn ExecutorService>,
        should_shuffle: bool,
    ) -> (Result<(), IncludeScanningError>, Vec<String>) {
        scan_on(fs, include_pool, should_shuffle, &["/src/main.cc"])
    }

    /// Scans `sources` (the first is the main source) with the include path `/inc` over `fs`, on
    /// `include_pool`, and returns what `processAsync` returned with the exec paths of
    /// `includes` in their order.
    fn scan_on(
        fs: &FileSystemRef,
        include_pool: Arc<dyn ExecutorService>,
        should_shuffle: bool,
        sources: &[&str],
    ) -> (Result<(), IncludeScanningError>, Vec<String>) {
        let exec_root_parent = fs.get_path_fragment(&PathFragment::create("/e/execroot"));
        let exec_root = exec_root_parent.get_relative(&PathFragment::create("_main"));
        exec_root.create_directory_and_parents().unwrap();
        let artifact_factory = Arc::new(ArtifactFactory::new(exec_root_parent, "blaze-out"));
        artifact_factory.set_package_roots(Arc::new(NoPackageRoots));
        let scanner = LegacyIncludeScanner::new(
            Arc::new(IncludeParser::new(None)),
            include_pool,
            should_shuffle,
            Arc::new(Mutex::new(HashMap::new())),
            Arc::new(PathExistenceCache::new(
                exec_root.clone(),
                artifact_factory.clone(),
            )),
            /* quote_include_paths= */ &[],
            /* include_paths= */ &[PathFragment::create("/inc")],
            /* framework_include_paths= */ &[],
            &exec_root.get_relative(&PathFragment::create("blaze-out")),
            exec_root.clone(),
            artifact_factory.clone(),
            Arc::new(SpawnIncludeScanner::new(0)),
        );
        let absolute_root = Root::absolute_root(fs);
        let sources: Vec<Artifact> = sources
            .iter()
            .map(|path| {
                artifact_factory.get_source_artifact(&PathFragment::create(path), &absolute_root)
            })
            .collect();
        let header_data = IncludeScanningHeaderData::new(
            HashMap::new(),
            HashSet::new(),
            Vec::new(),
            Vec::new(),
            None,
        );
        let mut includes = IndexSet::new();
        let result = scanner.process_async(
            &sources[0],
            &sources,
            &header_data,
            &[],
            &mut includes,
            &ExecRootOnly { exec_root },
            None,
        );
        let includes = includes
            .iter()
            .map(|a| a.get_exec_path_string().to_string())
            .collect();
        (result, includes)
    }

    /// [`scan_main_on`] on a direct executor (`--experimental_include_scanning_parallelism=0`),
    /// with the shuffle on (Bazel's default, `shouldShuffle` is `!useAsyncExecution`), which
    /// must succeed.
    fn scan_main(files: &[(String, String)]) -> Vec<String> {
        let (result, includes) = scan_main_on(
            &file_system(files, &[]),
            Arc::new(new_direct_executor_service()),
            /* should_shuffle= */ true,
        );
        result.unwrap();
        includes
    }

    fn file(path: &str, content: &str) -> (String, String) {
        (path.to_string(), content.to_string())
    }

    /// The visit is depth first, as Java's recursion (`process` → `findAndProcess` →
    /// `processAsyncIfNotExtracted`, run in place on the direct executor): a header's own
    /// inclusions are visited before the next inclusion of the file that included it.
    /// `main.cc` includes `a.h` and `b.h`; `a.h` includes `c.h`; `b.h` includes `d.h`. The order
    /// of `a.h` and `b.h` is left open, since Java shuffles a file's inclusions
    /// (LegacyIncludeScanner.java:819-827).
    #[test]
    fn blaze_only_visit_is_depth_first() {
        let visited = scan_main(&[
            file("/src/main.cc", "#include <a.h>\n#include <b.h>\n"),
            file("/inc/a.h", "#include <c.h>\n"),
            file("/inc/b.h", "#include <d.h>\n"),
            file("/inc/c.h", ""),
            file("/inc/d.h", ""),
        ]);
        let a_first = [
            "/src/main.cc",
            "/inc/a.h",
            "/inc/c.h",
            "/inc/b.h",
            "/inc/d.h",
        ];
        let b_first = [
            "/src/main.cc",
            "/inc/b.h",
            "/inc/d.h",
            "/inc/a.h",
            "/inc/c.h",
        ];
        assert!(
            visited == a_first || visited == b_first,
            "not depth first: {visited:?}"
        );
    }

    /// A chain of 256 headers, each including the next, is walked to its end on the test's own
    /// thread: on the direct executor every level runs its task in place, nested in the frames
    /// of the level that handed it over.
    #[test]
    fn blaze_only_a_deep_include_chain_is_walked() {
        const DEPTH: usize = 256;
        let mut files = vec![file("/src/main.cc", "#include <h001.h>\n")];
        for i in 1..=DEPTH {
            let content = if i < DEPTH {
                format!("#include <h{:03}.h>\n", i + 1)
            } else {
                String::new()
            };
            files.push((format!("/inc/h{i:03}.h"), content));
        }
        let visited = scan_main(&files);
        assert_eq!(visited.len(), DEPTH + 1, "{visited:?}");
        assert_eq!(visited.last().map(String::as_str), Some("/inc/h256.h"));
    }

    /// A diamond (`main.cc` → `a.h`, `b.h` → `d.h`) with a cycle (`d.h` → `a.h`) and a header
    /// reached twice (`c.h` from `a.h` and `d.h`).
    fn diamond_with_cycle() -> Vec<(String, String)> {
        vec![
            file("/src/main.cc", "#include <a.h>\n#include <b.h>\n"),
            file("/inc/a.h", "#include <c.h>\n#include <d.h>\n"),
            file("/inc/b.h", "#include <d.h>\n"),
            file("/inc/c.h", ""),
            file("/inc/d.h", "#include <a.h>\n#include <c.h>\n"),
        ]
    }

    /// Not oracle-checked. The set of visited files on a slack pool of four threads
    /// (`--experimental_include_scanning_parallelism=4`, ExecutorUtil.java:104) equals the set
    /// on the direct executor: the visitor's tasks share `visitedInclusions` and the set of
    /// includes (LegacyIncludeScanner.java:683, :897-899), so each file is visited once
    /// whichever thread reaches it first. Only the set is compared; the order differs between
    /// runs on a pool.
    #[test]
    fn blaze_only_a_slack_pool_visits_the_same_files_as_the_direct_executor() {
        let files = diamond_with_cycle();
        let mut direct = scan_main(&files);
        direct.sort();
        assert_eq!(
            direct,
            [
                "/inc/a.h",
                "/inc/b.h",
                "/inc/c.h",
                "/inc/d.h",
                "/src/main.cc"
            ]
        );
        let pool: Arc<dyn ExecutorService> = Arc::new(new_slack_pool(4, "Include scanner"));
        for _ in 0..20 {
            let (result, mut pooled) =
                scan_main_on(&file_system(&files, &[]), Arc::clone(&pool), true);
            result.unwrap();
            pooled.sort();
            assert_eq!(pooled, direct);
        }
        pool.shutdown();
    }

    /// Not oracle-checked. The shuffle changes the order of the walk only: the set of visited
    /// files is the same with it and without it (the visited `(artifact, contextKind,
    /// contextPathPos)` triples do not depend on the order, LegacyIncludeScanner.java:897-899).
    /// Without the shuffle the direct executor walks each file's inclusions in the file's order,
    /// depth first (`process` iterates `inclusions` as extracted, :833-839, and every task runs
    /// in place): `main.cc`, `a.h` with `c.h` and `d.h` (whose `a.h` and `c.h` are visited
    /// already), then `b.h` (whose `d.h` is).
    #[test]
    fn blaze_only_the_shuffle_changes_no_visited_file() {
        let files = diamond_with_cycle();
        let all = [
            "/inc/a.h",
            "/inc/b.h",
            "/inc/c.h",
            "/inc/d.h",
            "/src/main.cc",
        ];
        let mut shuffled = scan_main(&files);
        let (result, in_order) = scan_main_on(
            &file_system(&files, &[]),
            Arc::new(new_direct_executor_service()),
            /* should_shuffle= */ false,
        );
        result.unwrap();
        assert_eq!(
            in_order,
            [
                "/src/main.cc",
                "/inc/a.h",
                "/inc/c.h",
                "/inc/d.h",
                "/inc/b.h"
            ]
        );
        let mut in_order = in_order;
        shuffled.sort();
        in_order.sort();
        assert_eq!(shuffled, all);
        assert_eq!(in_order, all);
    }

    /// Not oracle-checked. A file that cannot be read in a task on the pool fails the scan with
    /// its `IOException`: the task throws it as an `UncheckedIOException`
    /// (LegacyIncludeScanner.java:863-864), the fail-fast visitor keeps it
    /// (AbstractQueueVisitor.java:428-433) and `sync` throws its cause
    /// (LegacyIncludeScanner.java:762-763).
    #[test]
    fn blaze_only_an_unreadable_header_on_the_pool_fails_the_scan() {
        let files = diamond_with_cycle();
        let pool: Arc<dyn ExecutorService> = Arc::new(new_slack_pool(4, "Include scanner"));
        let (result, _) =
            scan_main_on(&file_system(&files, &["/inc/d.h"]), Arc::clone(&pool), true);
        pool.shutdown();
        match result {
            Err(IncludeScanningError::Io(e)) => {
                assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}")
            }
            other => panic!("expected the IOException of /inc/d.h, got {other:?}"),
        }
    }

    fn exec_runtime_exception(lost_inputs: bool) -> Throwable {
        let mut environmental = EnvironmentalExecException::new(FailureDetail::default());
        if lost_inputs {
            environmental.lost_inputs = Some(Arc::default());
        }
        Throwable::from_panic(Box::new(ExecRuntimeException(
            ExecException::Environmental(environmental),
        )))
    }

    /// Not oracle-checked. The classifier ranks a task's lost inputs above its other errors
    /// (LegacyIncludeScanner.java:658-662), so that the visitor keeps them over an error of
    /// another task (AbstractQueueVisitor.java:367-371); any other panic is critical
    /// (LegacyIncludeScanner.java:665).
    #[test]
    fn blaze_only_lost_inputs_are_classified_above_other_task_errors() {
        let classifier = IncludeScanningErrorClassifier;
        assert_eq!(
            classifier.classify(&exec_runtime_exception(true)),
            ErrorClassification::NotCriticalHigherPriority
        );
        assert_eq!(
            classifier.classify(&exec_runtime_exception(false)),
            ErrorClassification::NotCritical
        );
        assert_eq!(
            classifier.classify(&Throwable::from_panic(Box::new(UncheckedIoException(
                std::io::Error::other("x")
            )))),
            ErrorClassification::NotCritical
        );
        assert_eq!(
            classifier.classify(&Throwable::from_panic(Box::new(
                InterruptedRuntimeException("x".to_string())
            ))),
            ErrorClassification::NotCritical
        );
        assert_eq!(
            classifier.classify(&Throwable::from_panic(Box::new("a crash"))),
            ErrorClassification::Critical
        );
        assert!(ErrorClassification::NotCriticalHigherPriority > ErrorClassification::NotCritical);
    }

    /// The shuffle of `process` is `Collections.shuffle(list, new Random(88))`
    /// (LegacyIncludeScanner.java:451, :819-827): ten inclusions come out in the order of the
    /// row `seed 88 shuffle 10` of crates/blaze_util/tests/data/java_random/expected.txt
    /// (sha256 78ae2542eed73b6faceef8a13432e7696a9135f5fdf1a8eac13e1d66e160ce28), recorded
    /// from the JDK. The test uses a fresh `Random(88)`: the scanner's own is shared by every
    /// scan of the process, so its next order depends on the scans before.
    #[test]
    fn blaze_only_inclusions_are_shuffled_as_collections_shuffle_with_seed_88() {
        let inclusions: Vec<Inclusion> = (0..10)
            .map(|i| Inclusion::create(&format!("h{i}.h"), Kind::Angle))
            .collect();
        let shuffled = maybe_shuffle(&inclusions, true, &Random::new(88));
        let order: Vec<&str> = shuffled
            .iter()
            .map(|i| i.path_fragment.get_path_string())
            .collect();
        assert_eq!(
            order,
            [
                "h2.h", "h7.h", "h8.h", "h1.h", "h3.h", "h9.h", "h6.h", "h5.h", "h4.h", "h0.h"
            ]
        );
        let kept = maybe_shuffle(&inclusions, false, &Random::new(88));
        assert_eq!(&*kept, &inclusions[..]);
    }

    /// A slack pool of one thread.
    fn one_thread_pool() -> Arc<dyn ExecutorService> {
        Arc::new(new_slack_pool(1, "guard test"))
    }

    /// The guard on a bare visitor, with no shared state to check.
    fn guard_on(queue_visitor: AbstractQueueVisitor) -> AwaitTasksOnExit<'static> {
        AwaitTasksOnExit {
            queue_visitor,
            state: std::sync::Weak::new(),
        }
    }

    /// A task that waits until `release` is set and then sets `ended`; it sets `started` first.
    fn waiting_task(
        started: &Arc<AtomicBool>,
        release: &Arc<AtomicBool>,
        ended: &Arc<AtomicBool>,
    ) -> Runnable {
        let (started, release, ended) = (started.clone(), release.clone(), ended.clone());
        Box::new(move || {
            started.store(true, Ordering::SeqCst);
            while !release.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            ended.store(true, Ordering::SeqCst);
        })
    }

    fn wait_until(flag: &AtomicBool) {
        while !flag.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// When dropped, starts a thread that sets `release` after 50 ms, and keeps its handle.
    struct ReleaseLaterOnDrop {
        release: Arc<AtomicBool>,
        releaser: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
    }

    impl Drop for ReleaseLaterOnDrop {
        fn drop(&mut self) {
            let release = self.release.clone();
            *self.releaser.lock() = Some(std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                release.store(true, Ordering::SeqCst);
            }));
        }
    }

    /// Not oracle-checked. A task still runs when a critical error is recorded (the second
    /// task's panic); the guard returns only after the first task has ended, although the
    /// visitor stops waiting for it at once (`jobsMustBeStopped`,
    /// AbstractQueueVisitor.java:373-378). The panicking task is handed over only once the first
    /// one has started, so that the first is not stopped by `blockNewActions` before it runs
    /// (AbstractQueueVisitor.java:428-433).
    #[test]
    fn blaze_only_the_guard_waits_for_a_running_task_after_a_critical_error() {
        let pool = Arc::new(new_slack_pool(2, "guard test"));
        let queue_visitor = AbstractQueueVisitor::with_executor_service(
            pool.clone(),
            ExecutorOwnership::Shared,
            ExceptionHandlingMode::FailFast,
            Arc::new(IncludeScanningErrorClassifier),
        );
        let started = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let releaser = Arc::new(Mutex::new(None));
        {
            let _guard = guard_on(queue_visitor.clone());
            queue_visitor.execute(waiting_task(&started, &release, &ended));
            wait_until(&started);
            queue_visitor.execute(Box::new(|| panic!("a crash")));
            // The visitor stops waiting at the critical error, with the first task running.
            queue_visitor
                .await_quiescence_without_shutdown(false)
                .unwrap();
            assert!(queue_visitor.must_jobs_be_stopped());
            assert!(!ended.load(Ordering::SeqCst));
            // Declared after the guard: dropped first, it starts the 50 ms to the release.
            let _probe = ReleaseLaterOnDrop {
                release: release.clone(),
                releaser: releaser.clone(),
            };
        }
        assert!(
            ended.load(Ordering::SeqCst),
            "the guard returned before the task ended"
        );
        releaser.lock().take().unwrap().join().unwrap();
        pool.shutdown();
    }

    /// Not oracle-checked. On an unwind of the calling frame the guard still waits for the
    /// task that runs on the pool. The 50 ms to the release start when the frame unwinds (a
    /// probe dropped before the guard), so without the guard the assert fails whatever the
    /// timing.
    #[test]
    fn blaze_only_the_guard_waits_for_a_running_task_on_unwind() {
        let pool = one_thread_pool();
        let queue_visitor = AbstractQueueVisitor::with_executor_service(
            pool.clone(),
            ExecutorOwnership::Shared,
            ExceptionHandlingMode::FailFast,
            Arc::new(IncludeScanningErrorClassifier),
        );
        let started = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let releaser = Arc::new(Mutex::new(None));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = guard_on(queue_visitor.clone());
            let _probe = ReleaseLaterOnDrop {
                release: release.clone(),
                releaser: releaser.clone(),
            };
            queue_visitor.execute(waiting_task(&started, &release, &ended));
            wait_until(&started);
            panic!("the calling frame unwinds");
        }));
        assert!(unwound.is_err());
        assert!(
            ended.load(Ordering::SeqCst),
            "the guard returned before the task ended"
        );
        releaser.lock().take().unwrap().join().unwrap();
        pool.shutdown();
    }

    /// An executor that runs its first task on a thread of its own after `delay`, and refuses
    /// every later one with a `RejectedExecutionException` (dropping it at once).
    struct FirstTaskLateThenRefuse {
        delay: Duration,
        calls: std::sync::atomic::AtomicUsize,
        worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    }

    impl Executor for FirstTaskLateThenRefuse {
        fn execute(&self, command: Runnable) {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                let delay = self.delay;
                *self.worker.lock() = Some(std::thread::spawn(move || {
                    std::thread::sleep(delay);
                    command();
                }));
            } else {
                drop(command);
                std::panic::panic_any(RejectedExecutionException {
                    message: "refused by the test".to_string(),
                });
            }
        }
    }

    impl ExecutorService for FirstTaskLateThenRefuse {
        fn shutdown(&self) {}
        fn shutdown_now(&self) -> Vec<Runnable> {
            Vec::new()
        }
        fn is_shutdown(&self) -> bool {
            false
        }
        fn is_terminated(&self) -> bool {
            false
        }
        fn await_termination(
            &self,
            _timeout: Option<Duration>,
        ) -> Result<bool, InterruptedException> {
            unreachable!("the visitor does not own the test's executor")
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    /// Not oracle-checked. `process_async` returns only after its tasks have ended, also after a
    /// catastrophe, where Java's `sync` throws at once (AbstractQueueVisitor.java:611; see the
    /// PORT note on [`AwaitTasksOnExit`]). Two sources: the first one's task is accepted and
    /// runs 300 ms later; the second one's is refused, which `record_error` keeps as the
    /// catastrophe (:396-404), so the first `sync` throws it at once. The call unwinds with that
    /// throwable, and only after the 300 ms. Without the guard in `process_async` it would
    /// unwind at once and the elapsed-time assert fails.
    #[test]
    fn blaze_only_process_async_waits_for_its_tasks_after_a_catastrophe() {
        let delay = Duration::from_millis(300);
        let pool = Arc::new(FirstTaskLateThenRefuse {
            delay,
            calls: std::sync::atomic::AtomicUsize::new(0),
            worker: Mutex::new(None),
        });
        let files = [
            file("/src/main.cc", "#include <a.h>\n"),
            file("/src/other.cc", "#include <a.h>\n"),
            file("/inc/a.h", ""),
        ];
        let fs = file_system(&files, &[]);
        let start = std::time::Instant::now();
        let thrown = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scan_on(
                &fs,
                pool.clone(),
                /* should_shuffle= */ true,
                &["/src/main.cc", "/src/other.cc"],
            )
        }));
        let elapsed = start.elapsed();
        let payload = thrown.expect_err("the catastrophe is thrown");
        assert!(
            payload
                .downcast_ref::<RejectedExecutionException>()
                .is_some(),
            "not the refusal"
        );
        assert!(
            elapsed >= delay,
            "process_async returned after {elapsed:?}, before its task ran"
        );
        pool.worker.lock().take().unwrap().join().unwrap();
    }
}
