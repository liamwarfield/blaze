//! GLOBS: Skyframe globbing of all globs of a package in one node (Bazel's default
//! `GlobbingStrategy.SINGLE_GLOBS_HYBRID`).
//!
//! Java: com/google/devtools/build/lib/skyframe/{GlobsFunction,GlobsValue,GlobDescriptor,
//! GlobException,InvalidGlobPatternException}.java and the state machines of
//! com/google/devtools/build/lib/packages/producers/ (GlobComputationProducer, FragmentProducer,
//! PatternWithWildcardProducer, PatternWithoutWildcardProducer, DirectoryDirentProducer,
//! SymlinkProducer, GlobError).
//!
//! The producers are state machines (`blaze_skyframe::state`), one `Driver` per glob (see
//! [`globs_function`] for the order of the globs).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use blaze_cmdline::PackageIdentifier;
use blaze_packages::build::unix_glob::{self, PatternCache};
use blaze_packages::package::GlobberOperation;
use blaze_skyframe::state::{Driver, Next, StateMachine, Tasks, done, next, state};
use blaze_skyframe::{
    ComputeError, Environment, FunctionHermeticity, Interrupted, Key, SkyFunctionException,
    SkyFunctionName,
};
use blaze_vfs::{DirentType, PathFragment, Root, RootedPath};
use parking_lot::Mutex;

use crate::actions::FileValue;
use crate::directory_listing::{DirectoryListingKey, DirectoryListingValue};
use crate::file::FileKey;
use crate::file_chain_uniqueness::FileSymlinkInfiniteExpansionUniquenessKey;
use crate::ignored_subdirectories::{IgnoredSubdirectories, IgnoredSubdirectoriesKey};
use crate::io::IOException;
use crate::package_lookup::{PackageLookupKey, PackageLookupValue};
use crate::sky_functions;

/// An exception that indicates that a glob pattern is syntactically invalid.
// Java: com/google/devtools/build/lib/skyframe/InvalidGlobPatternException.java:21 InvalidGlobPatternException
// Java: com/google/devtools/build/lib/skyframe/InvalidGlobPatternException.java:23 InvalidGlobPatternException.<init> (the struct literals of GlobRequest::create)
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
// Java: com/google/devtools/build/lib/skyframe/InvalidGlobPatternException.java:29 InvalidGlobPatternException.getMessage
#[error("invalid glob pattern '{pattern}': {error}")]
pub struct InvalidGlobPatternException {
    pattern: String,
    error: String,
}

/// Java `Globber.Operation.toString()` (the enum constant name).
fn operation_name(operation: GlobberOperation) -> &'static str {
    match operation {
        GlobberOperation::Files => "FILES",
        GlobberOperation::FilesAndDirs => "FILES_AND_DIRS",
        GlobberOperation::Subpackages => "SUBPACKAGES",
    }
}

/// One glob pattern of a package and its operation.
// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:62 GlobsValue.GlobRequest
// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:91 GlobsValue.GlobRequest.equals
// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:103 GlobsValue.GlobRequest.hashCode
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct GlobRequest {
    pattern: String,
    glob_operation: GlobberOperation,
}

impl GlobRequest {
    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:73 GlobsValue.GlobRequest.getPattern
    pub fn get_pattern(&self) -> &str {
        &self.pattern
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:77 GlobsValue.GlobRequest.getGlobOperation
    pub fn get_glob_operation(&self) -> GlobberOperation {
        self.glob_operation
    }

    /// Creates a [`GlobRequest`], checking the pattern.
    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:111 GlobsValue.GlobRequest.create
    pub fn create(
        pattern: &str,
        glob_operation: GlobberOperation,
    ) -> Result<GlobRequest, InvalidGlobPatternException> {
        if pattern.contains('?') {
            return Err(InvalidGlobPatternException {
                pattern: pattern.to_owned(),
                error: "wildcard ? forbidden".to_owned(),
            });
        }
        if let Some(error) = unix_glob::check_pattern_for_error(pattern) {
            return Err(InvalidGlobPatternException {
                pattern: pattern.to_owned(),
                error,
            });
        }
        Ok(GlobRequest {
            pattern: pattern.to_owned(),
            glob_operation,
        })
    }

    fn sort_key(&self) -> (&str, u8) {
        (&self.pattern, self.glob_operation as u8)
    }
}

// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:84 GlobsValue.GlobRequest.toString
impl fmt::Display for GlobRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "GlobRequest: {} {}",
            self.pattern,
            operation_name(self.glob_operation)
        )
    }
}

impl fmt::Debug for GlobRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The matches of all globs of a package, relative to the package directory.
// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:39 GlobsValue
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobsValue {
    matches: HashSet<PathFragment>,
}

impl GlobsValue {
    pub fn new(matches: HashSet<PathFragment>) -> Self {
        GlobsValue { matches }
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:48 GlobsValue.getMatches
    pub fn get_matches(&self) -> &HashSet<PathFragment> {
        &self.matches
    }
}

/// The key of GLOBS: a package and the set of its glob requests.
///
/// The requests are kept sorted and deduplicated, so that equality is set equality (Java
/// `ImmutableSet.equals`).
// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:148 GlobsValue.Key
// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:211 GlobsValue.Key.equals
// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:224 GlobsValue.Key.hashCode
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct GlobsKey {
    package_identifier: PackageIdentifier,
    package_root: Root,
    glob_requests: Vec<GlobRequest>,
}

impl GlobsKey {
    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:136 GlobsValue.key
    pub fn key(
        package_identifier: PackageIdentifier,
        package_root: Root,
        glob_requests: impl IntoIterator<Item = GlobRequest>,
    ) -> GlobsKey {
        let mut glob_requests: Vec<GlobRequest> = glob_requests.into_iter().collect();
        glob_requests.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
        glob_requests.dedup();
        GlobsKey {
            package_identifier,
            package_root,
            glob_requests,
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:184 GlobsValue.Key.getPackageIdentifier
    pub fn get_package_identifier(&self) -> &PackageIdentifier {
        &self.package_identifier
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:189 GlobsValue.Key.getPackageRoot
    pub fn get_package_root(&self) -> &Root {
        &self.package_root
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:197 GlobsValue.Key.getGlobRequests
    pub fn get_glob_requests(&self) -> &[GlobRequest] {
        &self.glob_requests
    }
}

// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:228 GlobsValue.Key.toString
impl fmt::Debug for GlobsKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut requests: Vec<String> = self.glob_requests.iter().map(|r| r.to_string()).collect();
        requests.sort();
        write!(
            f,
            "<GlobsKey packageRoot = {}, packageIdentifier = {}, globRequests = [{}]>",
            self.package_root,
            self.package_identifier,
            requests.join(",")
        )
    }
}

impl Key for GlobsKey {
    type Value = GlobsValue;
    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:206 GlobsValue.Key.functionName
    const FUNCTION: SkyFunctionName = sky_functions::GLOBS;
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:55 SkyFunctions.GLOBS (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    /// Java: the set of matches.
    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:48 GlobsValue.equals
    // Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:59 GlobsValue.hashCode
    fn values_equal(old: &GlobsValue, new: &GlobsValue) -> bool {
        old == new
    }
}

/// Tagged union of possible errors that can be accepted while globbing (Java `GlobError`). Both
/// kinds are `IOException`s in Blaze ([`IOException::inconsistent_filesystem`] and
/// [`IOException::file_symlink_infinite_expansion`]).
// Java: com/google/devtools/build/lib/packages/producers/GlobError.java:21 GlobError
type GlobError = IOException;

// Java: com/google/devtools/build/lib/skyframe/GlobException.java:28 GlobException.<init>
// PORT: the GlobException is `SkyFunctionException::transient/persistent` around the error.
// PORT: skipped (dead-at-pin): Bazel always creates the variant with the recursion in one function (SkyframeExecutor.newGlobFunction passes true): GlobFunction.create
/// Wraps the first error of a glob computation (Java `GlobException.handleExceptions`).
// Java: com/google/devtools/build/lib/skyframe/GlobException.java:39 GlobException.handleExceptions
fn handle_exceptions(error: Option<GlobError>) -> Result<(), ComputeError> {
    match error {
        None => Ok(()),
        Some(e) if e.is_inconsistent_filesystem() => Err(SkyFunctionException::transient(e).into()),
        Some(e) => Err(SkyFunctionException::persistent(e).into()),
    }
}

/// Java `GlobComputationProducer.GlobDetail`: the constant information of one glob.
// Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:140 GlobComputationProducer.GlobDetail
struct GlobDetail<'a> {
    package_identifier: &'a PackageIdentifier,
    package_root: &'a Root,
    pattern_fragments: Vec<String>,
    contains_multiple_double_stars: bool,
    ignored_subdirectories: &'a IgnoredSubdirectories,
    glob_operation: GlobberOperation,
    /// The cache of compiled wildcard segments of the function that runs the glob.
    regex_pattern_cache: Arc<Mutex<PatternCache>>,
}

/// The state of `GlobsFunction` the glob computations report to (Java `GlobsFunction.State`, the
/// `GlobComputationProducer.ResultSink` of every glob of the key).
#[derive(Default)]
struct GlobsState {
    matchings: RefCell<HashSet<PathFragment>>,
    /// The first error accepted, of any glob.
    error: RefCell<Option<GlobError>>,
}

impl GlobsState {
    /// Matchings are ignored once an error was accepted.
    // Java: com/google/devtools/build/lib/skyframe/GlobsFunction.java:87 GlobsFunction.State.acceptPathFragmentsWithoutPackageFragment
    // Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:68 GlobComputationProducer.ResultSink.acceptPathFragmentsWithoutPackageFragment
    fn accept_path_fragments_without_package_fragment(
        &self,
        path_fragments: HashSet<PathFragment>,
    ) {
        if self.error.borrow().is_none() {
            self.matchings.borrow_mut().extend(path_fragments);
        }
    }

    /// Keeps the first reported error if there are multiple.
    // Java: com/google/devtools/build/lib/skyframe/GlobsFunction.java:97 GlobsFunction.State.acceptGlobError
    // Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:70 GlobComputationProducer.ResultSink.acceptGlobError
    fn accept_glob_error(&self, error: GlobError) {
        let mut slot = self.error.borrow_mut();
        if slot.is_none() {
            *slot = Some(error);
        }
    }
}

/// What the producers of one glob share: its detail, the `GlobComputationProducer` they report to
/// (Java `FragmentProducer.ResultSink`) and the visited sub-tasks (Java
/// `FragmentProducer.visitedGlobSubTasks`, `None` unless the pattern has several `**`).
struct Glob<'a> {
    detail: GlobDetail<'a>,
    /// The descriptor's subdir (empty for GLOBS), below the package directory.
    subdir: PathFragment,
    state: &'a GlobsState,
    path_fragments_with_package_fragment: RefCell<HashSet<PathFragment>>,
    visited_glob_sub_tasks: Option<RefCell<HashSet<(PathFragment, usize)>>>,
}

impl Glob<'_> {
    // Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:125 GlobComputationProducer.acceptPathFragmentWithPackageFragment
    // Java: com/google/devtools/build/lib/packages/producers/FragmentProducer.java:39 FragmentProducer.ResultSink.acceptPathFragmentWithPackageFragment
    fn accept_path_fragment_with_package_fragment(&self, path_fragment: PathFragment) {
        self.path_fragments_with_package_fragment
            .borrow_mut()
            .insert(path_fragment);
    }

    // Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:130 GlobComputationProducer.acceptGlobError
    // Java: com/google/devtools/build/lib/packages/producers/FragmentProducer.java:41 FragmentProducer.ResultSink.acceptGlobError
    fn accept_glob_error(&self, error: GlobError) {
        self.state.accept_glob_error(error);
    }

    /// `visitedGlobSubTasks == null || visitedGlobSubTasks.add(Pair.of(path, index))`.
    fn visit(&self, path: &PathFragment, index: usize) -> bool {
        match &self.visited_glob_sub_tasks {
            None => true,
            Some(visited) => visited.borrow_mut().insert((path.clone(), index)),
        }
    }

    /// Returns if a matching path at the given pattern index should be added to the result.
    // Java: com/google/devtools/build/lib/packages/producers/FragmentProducer.java:158 FragmentProducer.shouldAddFileMatchingToResult
    fn should_add_file_matching_to_result(&self, fragment_index: usize) -> bool {
        if self.detail.glob_operation == GlobberOperation::Subpackages {
            return false;
        }
        if fragment_index < self.detail.pattern_fragments.len() - 1 {
            return false;
        }
        true
    }
}

/// Computes one glob (Java `GlobComputationProducer`): its `FragmentProducer` for the first pattern
/// fragment, then hands the matches (without the package fragment) to `GlobsFunction`'s state.
// Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:43 GlobComputationProducer
// Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:82 GlobComputationProducer.<init>
fn glob_computation_producer<'a>(glob: Rc<Glob<'a>>) -> Box<dyn StateMachine<'a> + 'a> {
    // Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:91 GlobComputationProducer.step
    state(move |tasks| {
        let base = glob
            .detail
            .package_identifier
            .get_package_fragment()
            .get_relative(&glob.subdir);
        tasks.enqueue(fragment_producer(
            glob.clone(),
            base,
            /* fragment_index= */ 0,
        ));
        // Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:134 GlobComputationProducer.buildAndBubbleUpResult
        next(move |_tasks| {
            // Removes the package fragment from all accepted matching path fragments.
            let package_fragment = glob.detail.package_identifier.get_package_fragment();
            let path_fragments: HashSet<PathFragment> = glob
                .path_fragments_with_package_fragment
                .borrow()
                .iter()
                .map(|p| p.relative_to(package_fragment))
                .collect();
            glob.state
                .accept_path_fragments_without_package_fragment(path_fragments);
            done()
        })
    })
}

/// Handles one pattern fragment at `base` (Java `FragmentProducer`).
// Java: com/google/devtools/build/lib/packages/producers/FragmentProducer.java:43 FragmentProducer
// Java: com/google/devtools/build/lib/packages/producers/FragmentProducer.java:90 FragmentProducer.<init>
fn fragment_producer<'a>(
    glob: Rc<Glob<'a>>,
    base: PathFragment,
    fragment_index: usize,
) -> Box<dyn StateMachine<'a> + 'a> {
    blaze_util::check_state!(
        glob.detail.contains_multiple_double_stars == glob.visited_glob_sub_tasks.is_some()
    );
    // Java: com/google/devtools/build/lib/packages/producers/FragmentProducer.java:107 FragmentProducer.step
    state(move |tasks| {
        blaze_util::check_state!(fragment_index < glob.detail.pattern_fragments.len());
        let pattern_fragment = glob.detail.pattern_fragments[fragment_index].clone();
        if pattern_fragment != "**" {
            return Ok(Some(handle_pattern_fragment(
                glob,
                base,
                fragment_index,
                &pattern_fragment,
            )));
        }

        // It is valid that `**` matches nothing, which is handled in the if-else block below.
        if fragment_index < glob.detail.pattern_fragments.len() - 1 {
            // In the case when `**` is not the last pattern, skip `**` and directly move onto the
            // next pattern fragment.
            if glob.visit(&base, fragment_index + 1) {
                tasks.enqueue(fragment_producer(
                    glob.clone(),
                    base.clone(),
                    fragment_index + 1,
                ));
            }
        } else {
            // In the case when `**` is the last pattern, add `base` to result when operator is
            // FILES_AND_DIRS.
            if glob.detail.glob_operation == GlobberOperation::FilesAndDirs
                && base != *glob.detail.package_identifier.get_package_fragment()
            {
                glob.accept_path_fragment_with_package_fragment(base.clone());
            }
        }

        // Handle the case when `**` does not match an empty fragment.
        Ok(Some(handle_pattern_fragment(
            glob,
            base,
            fragment_index,
            &pattern_fragment,
        )))
    })
}

// Java: com/google/devtools/build/lib/packages/producers/FragmentProducer.java:145 FragmentProducer.handlePatternFragment
fn handle_pattern_fragment<'a>(
    glob: Rc<Glob<'a>>,
    base: PathFragment,
    fragment_index: usize,
    pattern_fragment: &str,
) -> Box<dyn StateMachine<'a> + 'a> {
    if !pattern_fragment.contains('*') && !pattern_fragment.contains('?') {
        return pattern_without_wildcard_producer(
            glob,
            base.get_child(pattern_fragment),
            fragment_index,
        );
    }
    pattern_with_wildcard_producer(glob, base, fragment_index)
}

/// A pattern fragment without wildcard: whether the path exists, and what it is (Java
/// `PatternWithoutWildcardProducer`).
// Java: com/google/devtools/build/lib/packages/producers/PatternWithoutWildcardProducer.java:39 PatternWithoutWildcardProducer
// Java: com/google/devtools/build/lib/packages/producers/PatternWithoutWildcardProducer.java:55 PatternWithoutWildcardProducer.<init>
fn pattern_without_wildcard_producer<'a>(
    glob: Rc<Glob<'a>>,
    file_path: PathFragment,
    fragment_index: usize,
) -> Box<dyn StateMachine<'a> + 'a> {
    // Java: com/google/devtools/build/lib/packages/producers/PatternWithoutWildcardProducer.java:69 PatternWithoutWildcardProducer.step
    state(move |tasks| {
        let file_value: Rc<RefCell<Option<Arc<FileValue>>>> = Rc::default();
        {
            // Java: com/google/devtools/build/lib/packages/producers/PatternWithoutWildcardProducer.java:77 PatternWithoutWildcardProducer.accept
            let file_value = file_value.clone();
            tasks.look_up_typed(
                FileKey::key(RootedPath::to_rooted_path(
                    glob.detail.package_root.clone(),
                    &file_path,
                )),
                move |value| *file_value.borrow_mut() = Some(value),
            );
        }
        // Java: com/google/devtools/build/lib/packages/producers/PatternWithoutWildcardProducer.java:82 PatternWithoutWildcardProducer.processFileValue
        next(move |_tasks| {
            let file_value = file_value
                .borrow()
                .clone()
                .expect("NullPointerException: fileValue");
            if !file_value.exists() {
                // Early exit if the file does not exist.
                return done();
            }

            if file_value.is_directory() {
                return Ok(Some(directory_dirent_producer(
                    glob,
                    file_path,
                    fragment_index,
                )));
            }

            if glob.should_add_file_matching_to_result(fragment_index) {
                glob.accept_path_fragment_with_package_fragment(file_path);
            }
            done()
        })
    })
}

/// A pattern fragment with wildcards: the directory listing of `base`, matched against the
/// fragment (Java `PatternWithWildcardProducer`, which is the `SymlinkProducer.ResultSink` of its
/// symlinks).
// Java: com/google/devtools/build/lib/packages/producers/PatternWithWildcardProducer.java:49 PatternWithWildcardProducer
struct PatternWithWildcard<'a> {
    glob: Rc<Glob<'a>>,
    base: PathFragment,
    fragment_index: usize,
    directory_listing_value: RefCell<Option<Arc<DirectoryListingValue>>>,
    symlinks: RefCell<Vec<(FileKey, Arc<FileValue>)>>,
    symlinks_count: Cell<usize>,
}

// Java: com/google/devtools/build/lib/packages/producers/PatternWithWildcardProducer.java:65 PatternWithWildcardProducer.<init>
fn pattern_with_wildcard_producer<'a>(
    glob: Rc<Glob<'a>>,
    base: PathFragment,
    fragment_index: usize,
) -> Box<dyn StateMachine<'a> + 'a> {
    let this = Rc::new(PatternWithWildcard {
        glob,
        base,
        fragment_index,
        directory_listing_value: RefCell::new(None),
        symlinks: RefCell::new(Vec::new()),
        symlinks_count: Cell::new(0),
    });
    state(move |tasks| this.step(tasks))
}

impl<'a> PatternWithWildcard<'a> {
    // Java: com/google/devtools/build/lib/packages/producers/PatternWithWildcardProducer.java:81 PatternWithWildcardProducer.step
    fn step(self: Rc<Self>, tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        let this = self.clone();
        tasks.look_up_typed(
            DirectoryListingKey::key(RootedPath::to_rooted_path(
                self.glob.detail.package_root.clone(),
                &self.base,
            )),
            // Java: com/google/devtools/build/lib/packages/producers/PatternWithWildcardProducer.java:97 PatternWithWildcardProducer.accept
            move |value| *this.directory_listing_value.borrow_mut() = Some(value),
        );
        next(move |tasks| self.process_directory_listing_value(tasks))
    }

    // Java: com/google/devtools/build/lib/packages/producers/PatternWithWildcardProducer.java:102 PatternWithWildcardProducer.processDirectoryListingValue
    fn process_directory_listing_value(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let directory_listing_value = self
            .directory_listing_value
            .borrow()
            .clone()
            .expect("NullPointerException: directoryListingValue");
        let glob = &self.glob;
        let pattern_fragment = &glob.detail.pattern_fragments[self.fragment_index];
        for dirent in directory_listing_value.get_dirents().iter() {
            if dirent.get_type() == DirentType::Unknown {
                continue;
            }

            let dirent_name = dirent.get_name();

            if !matches_with_cache(
                pattern_fragment,
                dirent_name,
                &glob.detail.regex_pattern_cache,
            ) {
                continue;
            }

            if dirent.get_type() == DirentType::Symlink {
                tasks.enqueue(symlink_producer(
                    FileKey::key(RootedPath::to_rooted_path(
                        glob.detail.package_root.clone(),
                        &self.base.get_child(dirent_name),
                    )),
                    self.clone(),
                ));
                self.symlinks_count.set(self.symlinks_count.get() + 1);
            } else if dirent.get_type() == DirentType::Directory {
                tasks.enqueue(directory_dirent_producer(
                    glob.clone(),
                    self.base.get_child(dirent_name),
                    self.fragment_index,
                ));
            } else if glob.should_add_file_matching_to_result(self.fragment_index) {
                glob.accept_path_fragment_with_package_fragment(self.base.get_child(dirent_name));
            }
        }

        if self.symlinks_count.get() > 0 {
            return next(move |tasks| self.process_symlinks(tasks));
        }
        done()
    }

    // Java: com/google/devtools/build/lib/packages/producers/PatternWithWildcardProducer.java:153 PatternWithWildcardProducer.acceptSymlinkFileValue
    fn accept_symlink_file_value(&self, symlink_value: Arc<FileValue>, symlink_key: FileKey) {
        self.symlinks
            .borrow_mut()
            .push((symlink_key, symlink_value));
    }

    // Java: com/google/devtools/build/lib/packages/producers/PatternWithWildcardProducer.java:158 PatternWithWildcardProducer.acceptInconsistentFilesystemException
    fn accept_inconsistent_filesystem_exception(&self, exception: GlobError) {
        self.glob.accept_glob_error(exception);
    }

    // Java: com/google/devtools/build/lib/packages/producers/PatternWithWildcardProducer.java:162 PatternWithWildcardProducer.processSymlinks
    fn process_symlinks(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let symlinks = std::mem::take(&mut *self.symlinks.borrow_mut());
        if symlinks.is_empty() || symlinks.len() < self.symlinks_count.get() {
            // It is possible that some symlinks cannot be accepted due to inconsistent filesystem
            // error. In this case, since the `InconsistentFilesystemException` is accepted and
            // glob function computation will error out, it is unnecessary to proceed.
            return done();
        }

        let glob = &self.glob;
        for (symlink_key, symlink_value) in symlinks {
            if !symlink_value.exists() {
                // Tolerate when the symlink is pointing to a non-existing path.
                continue;
            }

            // This check is more strict than necessary: we raise an error if globbing traverses
            // into a directory for any reason, even though it's only necessary if that reason was
            // the resolution of a recursive glob ("**"). Fixing this would require plumbing the
            // ancestor symlink information through DirectoryListingValue.
            if symlink_value.is_directory()
                && let Some(chain) = symlink_value.unbounded_ancestor_symlink_expansion_chain()
            {
                tasks.look_up_typed(
                    FileSymlinkInfiniteExpansionUniquenessKey::key(chain),
                    |_| {},
                );
                glob.accept_glob_error(IOException::file_symlink_infinite_expansion(
                    symlink_value
                        .path_to_unbounded_ancestor_symlink_expansion_chain()
                        .expect("set with the chain")
                        .to_vec(),
                    chain.to_vec(),
                ));
                return done();
            }

            // Use the symlink path instead of the target path.
            let dirent_path = symlink_key.argument().get_root_relative_path().clone();
            if symlink_value.is_directory() {
                tasks.enqueue(directory_dirent_producer(
                    glob.clone(),
                    dirent_path,
                    self.fragment_index,
                ));
            } else if glob.should_add_file_matching_to_result(self.fragment_index) {
                glob.accept_path_fragment_with_package_fragment(dirent_path);
            }
        }
        done()
    }
}

/// Resolves a symlink dirent (Java `SymlinkProducer`).
// Java: com/google/devtools/build/lib/packages/producers/SymlinkProducer.java:39 SymlinkProducer
// Java: com/google/devtools/build/lib/packages/producers/SymlinkProducer.java:54 SymlinkProducer.<init>
// Java: com/google/devtools/build/lib/packages/producers/SymlinkProducer.java:44 SymlinkProducer.ResultSink.acceptSymlinkFileValue
// Java: com/google/devtools/build/lib/packages/producers/SymlinkProducer.java:46 SymlinkProducer.ResultSink.acceptInconsistentFilesystemException
fn symlink_producer<'a>(
    symlink_key: FileKey,
    result_sink: Rc<PatternWithWildcard<'a>>,
) -> Box<dyn StateMachine<'a> + 'a> {
    // Java: com/google/devtools/build/lib/packages/producers/SymlinkProducer.java:60 SymlinkProducer.step
    state(move |tasks| {
        let key = symlink_key.clone();
        // Java: com/google/devtools/build/lib/packages/producers/SymlinkProducer.java:66 SymlinkProducer.accept
        tasks.look_up_typed(symlink_key, move |symlink_value| {
            if !symlink_value.is_symlink() {
                result_sink.accept_inconsistent_filesystem_exception(
                    IOException::inconsistent_filesystem(format!(
                        "readdir and stat disagree about whether {} is a symlink.",
                        key.argument().as_path()
                    )),
                );
                return;
            }
            result_sink.accept_symlink_file_value(symlink_value, key);
        });
        done()
    })
}

/// A directory matched by a pattern fragment: unless it is ignored, a subpackage or in another
/// repository, a result and the next fragment (Java `DirectoryDirentProducer`).
// Java: com/google/devtools/build/lib/packages/producers/DirectoryDirentProducer.java:42 DirectoryDirentProducer
// Java: com/google/devtools/build/lib/packages/producers/DirectoryDirentProducer.java:57 DirectoryDirentProducer.<init>
fn directory_dirent_producer<'a>(
    glob: Rc<Glob<'a>>,
    dirent_path: PathFragment,
    fragment_index: usize,
) -> Box<dyn StateMachine<'a> + 'a> {
    // Upstream logic should already have appended some dirent to the package fragment when
    // constructing this `direntPath`.
    blaze_util::check_argument!(
        dirent_path != *glob.detail.package_identifier.get_package_fragment()
    );
    // Java: com/google/devtools/build/lib/packages/producers/DirectoryDirentProducer.java:72 DirectoryDirentProducer.step
    state(move |tasks| {
        // Check whether the next directory path should be ignored according to
        // IgnoredSubdirectories.
        if glob
            .detail
            .ignored_subdirectories
            .matching_entry(&dirent_path)
            .is_some()
        {
            return done();
        }

        let package_lookup_value: Rc<RefCell<Option<Arc<PackageLookupValue>>>> = Rc::default();
        {
            // Java: com/google/devtools/build/lib/packages/producers/DirectoryDirentProducer.java:88 DirectoryDirentProducer.accept
            let package_lookup_value = package_lookup_value.clone();
            tasks.look_up_typed(
                PackageLookupKey::key(PackageIdentifier::create(
                    glob.detail.package_identifier.get_repository().clone(),
                    dirent_path.clone(),
                )),
                move |value| *package_lookup_value.borrow_mut() = Some(value),
            );
        }
        // Java: com/google/devtools/build/lib/packages/producers/DirectoryDirentProducer.java:93 DirectoryDirentProducer.checkSubpackageExistence
        next(move |tasks| {
            let package_lookup_value = package_lookup_value
                .borrow()
                .clone()
                .expect("NullPointerException: packageLookupValue");
            if matches!(
                *package_lookup_value,
                PackageLookupValue::IncorrectRepositoryReference { .. }
            ) {
                // Cross repository boundary, so glob expansion should not descend into that
                // subdir.
                return done();
            }

            if package_lookup_value.package_exists() {
                // Cross the package boundary. The subdir contains a BUILD file and thus defines
                // another package, so glob expansion should not descend into that subdir.
                if glob.detail.glob_operation == GlobberOperation::Subpackages {
                    // If this is a subpackages() call, we need to check whether this subpackage
                    // is a glob matching before returning.
                    if should_add_result(&glob, fragment_index, /* is_subpackage= */ true) {
                        glob.accept_path_fragment_with_package_fragment(dirent_path);
                    }
                }
                return done();
            }

            add_results_or_create_next_fragment_producer(glob, dirent_path, fragment_index, tasks)
        })
    })
}

// Java: com/google/devtools/build/lib/packages/producers/DirectoryDirentProducer.java:117 DirectoryDirentProducer.addResultsOrCreateNextFragmentProducer
fn add_results_or_create_next_fragment_producer<'a>(
    glob: Rc<Glob<'a>>,
    dirent_path: PathFragment,
    fragment_index: usize,
    tasks: &mut Tasks<'_, 'a>,
) -> Result<Next<'a>, Interrupted> {
    // Even for directory dirent, we need to check whether this path is a matching result.
    if should_add_result(&glob, fragment_index, /* is_subpackage= */ false) {
        glob.accept_path_fragment_with_package_fragment(dirent_path.clone());
    }

    let next_fragment_index = if glob.detail.pattern_fragments[fragment_index] == "**" {
        fragment_index
    } else {
        fragment_index + 1
    };
    if next_fragment_index == glob.detail.pattern_fragments.len() {
        // When the last glob pattern is not double star, we have already processed all pattern
        // fragments, so execution enters this block and immediately returns.
        return done();
    }

    if glob.visit(&dirent_path, next_fragment_index) {
        // Create the next unvisited `FragmentProducer` if it has not been processed.
        tasks.enqueue(fragment_producer(
            glob.clone(),
            dirent_path,
            next_fragment_index,
        ));
    }
    done()
}

/// Returns `true` if the dirent can be added as a glob matching result.
// Java: com/google/devtools/build/lib/packages/producers/DirectoryDirentProducer.java:148 DirectoryDirentProducer.shouldAddResult
fn should_add_result(glob: &Glob<'_>, fragment_index: usize, is_subpackage: bool) -> bool {
    match glob.detail.glob_operation {
        // The dirent is always a directory, so it can never match FILE operation.
        GlobberOperation::Files => false,
        GlobberOperation::Subpackages => {
            is_subpackage
                && all_remain_pattern_fragments_double_star(
                    &glob.detail.pattern_fragments,
                    fragment_index,
                )
        }
        GlobberOperation::FilesAndDirs => {
            fragment_index == glob.detail.pattern_fragments.len() - 1 && !is_subpackage
        }
    }
}

// Java: com/google/devtools/build/lib/packages/producers/DirectoryDirentProducer.java:160 DirectoryDirentProducer.allRemainPatternFragmentsDoubleStar
fn all_remain_pattern_fragments_double_star(pattern_fragments: &[String], index: usize) -> bool {
    if index == pattern_fragments.len() - 1 {
        // Already covered all pattern fragments at this point, so we don't need to check
        // additional pattern fragments.
        return true;
    }
    pattern_fragments[index + 1..].iter().all(|p| p == "**")
}

/// `UnixGlob.matches(pattern, str, regexPatternCache)` over a cache the function's computations
/// share.
///
/// PORT: rust-idiom: Java's `ConcurrentHashMap.computeIfAbsent` (UnixGlob.java:247). The lock is
/// held only to look the segment up and to add its compiled pattern, never while matching. As in
/// Java, only a segment that needs a regex enters the cache (the fast paths of `matches_cached`
/// return before it).
fn matches_with_cache(pattern: &str, s: &str, regex_pattern_cache: &Mutex<PatternCache>) -> bool {
    let mut local = PatternCache::new();
    if let Some(compiled) = regex_pattern_cache.lock().get(pattern) {
        local.insert(pattern.to_owned(), compiled.clone());
    }
    let was_cached = !local.is_empty();
    let matches = unix_glob::matches_cached(pattern, s, Some(&mut local));
    if !was_cached && let Some((segment, compiled)) = local.into_iter().next() {
        regex_pattern_cache
            .lock()
            .entry(segment)
            .or_insert(compiled);
    }
    matches
}

/// The `GlobComputationProducer` of one glob (`new GlobComputationProducer(globDescriptor, ...)`
/// in `GlobsFunction.compute` and `GlobFunctionWithRecursionInSingleFunction.compute`).
#[allow(clippy::too_many_arguments)]
fn new_glob_computation<'a>(
    package_identifier: &'a PackageIdentifier,
    package_root: &'a Root,
    subdir: PathFragment,
    pattern: &str,
    glob_operation: GlobberOperation,
    ignored_subdirectories: &'a IgnoredSubdirectories,
    state: &'a GlobsState,
    regex_pattern_cache: &Arc<Mutex<PatternCache>>,
) -> Box<dyn StateMachine<'a> + 'a> {
    let patterns: Vec<String> = pattern.split('/').map(str::to_owned).collect();
    let contains_multiple_double_stars = patterns.iter().filter(|p| *p == "**").count() > 1;
    // Java: com/google/devtools/build/lib/packages/producers/GlobComputationProducer.java:174 GlobComputationProducer.GlobDetail.create
    let detail = GlobDetail {
        package_identifier,
        package_root,
        pattern_fragments: patterns,
        contains_multiple_double_stars,
        ignored_subdirectories,
        glob_operation,
        regex_pattern_cache: Arc::clone(regex_pattern_cache),
    };
    glob_computation_producer(Rc::new(Glob {
        visited_glob_sub_tasks: contains_multiple_double_stars
            .then(|| RefCell::new(HashSet::new())),
        detail,
        subdir,
        state,
        path_fragments_with_package_fragment: RefCell::new(HashSet::new()),
    }))
}

/// GLOBS (Java `GlobsFunction.compute`).
///
/// PORT: Java drives the globs' state machines concurrently, one `Driver` per glob on several
/// evaluator threads, so the interleaving of different globs' requests, and which glob's error is
/// accepted first, vary from run to run. Blaze drives them one after the other, in the key's
/// request order, on the calling thread: one of Java's possible schedules. Within one glob the
/// requests are those of its `Driver`'s rounds, as in Java.
// Java: com/google/devtools/build/lib/skyframe/GlobsFunction.java:107 GlobsFunction.compute
fn globs_function(
    globs_key: &GlobsKey,
    env: &mut Environment<'_>,
    regex_pattern_cache: &Arc<Mutex<PatternCache>>,
) -> Result<Option<GlobsValue>, ComputeError> {
    let repository_name = globs_key.get_package_identifier().get_repository().clone();
    let ignored_subdirectories = env.get_value(IgnoredSubdirectoriesKey::key(repository_name))?;
    if env.values_missing() {
        return Ok(None);
    }
    let Some(ignored_subdirectories) = ignored_subdirectories else {
        return Ok(None);
    };
    let ignored_subdirectories = ignored_subdirectories.as_ignored_subdirectories();

    let state = GlobsState::default();
    let mut glob_drivers: Vec<Driver<'_>> = globs_key
        .get_glob_requests()
        .iter()
        .map(|glob_request| {
            // TODO(b/290998109): Support non-empty subdir when replacing Glob with Globs in
            // IncludeParser.
            // GlobDescriptor.create(packageId, packageRoot, EMPTY_FRAGMENT, pattern, operation).
            Driver::new(new_glob_computation(
                &globs_key.package_identifier,
                &globs_key.package_root,
                PathFragment::empty_fragment(),
                glob_request.get_pattern(),
                glob_request.get_glob_operation(),
                ignored_subdirectories,
                &state,
                regex_pattern_cache,
            ))
        })
        .collect();

    // PORT: one iteration is one Skyframe run of Java's function. Java returns null when a lookup
    // is not done, keeps the drivers in its compute state and runs again when the deps are done;
    // here the function completes the deferred deps (`complete_deferred`) and drives again.
    loop {
        let mut all_complete = true;
        for driver in &mut glob_drivers {
            if !driver.drive(env)? {
                all_complete = false;
            }
        }

        if !all_complete {
            // Java: GlobException.handleExceptions(state.error); return null. A throw with
            // keep_going waits for the deferred deps and the function runs again (Java's
            // evaluator does not let it complete with values missing,
            // AbstractParallelEvaluator.java:482-487).
            if env.has_deferred() && (state.error.borrow().is_none() || env.keep_going()) {
                if env.has_dep_error_key() {
                    // Java: a dep in error or in a cycle without keep_going sets depErrorKey; the
                    // function returns null and is not restarted, and its undone deps are not
                    // enqueued (AbstractParallelEvaluator.java:625-684). The engine takes the
                    // deferred deps back.
                    return Ok(None);
                }
                env.complete_deferred()?;
                if env.values_missing() {
                    // Java restarts the function only when its deps are done: a deferred dep in
                    // error without keep_going, or in a cycle, ends the run (error bubbling).
                    return Ok(None);
                }
                continue;
            }
            handle_exceptions(state.error.borrow_mut().take())?;
            return Ok(None);
        }

        handle_exceptions(state.error.borrow_mut().take())?;
        return Ok(Some(GlobsValue::new(std::mem::take(
            &mut *state.matchings.borrow_mut(),
        ))));
    }
}

/// GLOBS' function object: the cache of compiled wildcard segments its computations share, made
/// with the function and kept for its life.
// Java: com/google/devtools/build/lib/skyframe/GlobsFunction.java:71 GlobsFunction
#[derive(Default)]
pub struct GlobsFunction {
    // Java: com/google/devtools/build/lib/skyframe/GlobsFunction.java:73 GlobsFunction.regexPatternCache
    regex_pattern_cache: Arc<Mutex<PatternCache>>,
}

impl GlobsFunction {
    // Java: com/google/devtools/build/lib/skyframe/GlobsFunction.java:107 GlobsFunction.compute
    pub fn compute(
        &self,
        globs_key: &GlobsKey,
        env: &mut Environment<'_>,
    ) -> Result<Option<GlobsValue>, ComputeError> {
        globs_function(globs_key, env, &self.regex_pattern_cache)
    }

    /// The segments the cache holds, sorted.
    #[cfg(test)]
    pub(crate) fn regex_pattern_cache_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.regex_pattern_cache.lock().keys().cloned().collect();
        keys.sort();
        keys
    }
}

/// The key of GLOB: one glob pattern of a package, below `subdir` of the package directory.
// Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:36 GlobDescriptor
// Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:129 GlobDescriptor.equals
// Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:144 GlobDescriptor.hashCode
// PORT: skipped (rust-idiom): keys are not interned (a SkyKey is compared by value): GlobDescriptor.intern, GlobDescriptor.getSkyKeyInterner
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct GlobDescriptor {
    package_id: PackageIdentifier,
    package_root: Root,
    subdir: PathFragment,
    pattern: String,
    globber_operation: GlobberOperation,
}

impl GlobDescriptor {
    // Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:50 GlobDescriptor.create
    // Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:72 GlobDescriptor.<init>
    pub fn create(
        package_id: PackageIdentifier,
        package_root: Root,
        subdir: PathFragment,
        pattern: &str,
        globber_operation: GlobberOperation,
    ) -> GlobDescriptor {
        GlobDescriptor {
            package_id,
            package_root,
            subdir,
            pattern: pattern.to_owned(),
            globber_operation,
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:97 GlobDescriptor.getPackageId
    pub fn get_package_id(&self) -> &PackageIdentifier {
        &self.package_id
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:102 GlobDescriptor.getPackageRoot
    pub fn get_package_root(&self) -> &Root {
        &self.package_root
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:109 GlobDescriptor.getSubdir
    pub fn get_subdir(&self) -> &PathFragment {
        &self.subdir
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:119 GlobDescriptor.getPattern
    pub fn get_pattern(&self) -> &str {
        &self.pattern
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:124 GlobDescriptor.globberOperation
    pub fn globber_operation(&self) -> GlobberOperation {
        self.globber_operation
    }
}

// Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:86 GlobDescriptor.toString
impl fmt::Debug for GlobDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<GlobDescriptor packageName={} packageRoot={} subdir={} pattern={} globberOperation={}>",
            self.package_id,
            self.package_root,
            self.subdir,
            self.pattern,
            operation_name(self.globber_operation)
        )
    }
}

impl Key for GlobDescriptor {
    type Value = GlobValue;
    // Java: com/google/devtools/build/lib/skyframe/GlobDescriptor.java:157 GlobDescriptor.functionName
    const FUNCTION: SkyFunctionName = sky_functions::GLOB;
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:54 SkyFunctions.GLOB (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    fn values_equal(old: &GlobValue, new: &GlobValue) -> bool {
        old == new
    }
}

/// The matches of one glob, relative to the package directory (Java
/// `GlobValueWithImmutableSet`, the value GLOB makes at the pin).
// Java: com/google/devtools/build/lib/skyframe/GlobValue.java:29 GlobValue
// Java: com/google/devtools/build/lib/skyframe/GlobValueWithImmutableSet.java:28 GlobValueWithImmutableSet
// Java: com/google/devtools/build/lib/skyframe/GlobValueWithImmutableSet.java:47 GlobValueWithImmutableSet.equals
// Java: com/google/devtools/build/lib/skyframe/GlobValueWithImmutableSet.java:58 GlobValueWithImmutableSet.hashCode
// PORT: skipped (dead-at-pin): GLOB makes the ImmutableSet value only (GlobFunctionWithMultipleRecursiveFunctions is never created): GlobValueWithNestedSet.<init>, GlobValueWithNestedSet.getMatches, GlobValueWithNestedSet.equals, GlobValueWithNestedSet.hashCode
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobValue {
    matches: HashSet<PathFragment>,
}

impl GlobValue {
    // Java: com/google/devtools/build/lib/skyframe/GlobValueWithImmutableSet.java:36 GlobValueWithImmutableSet.<init>
    pub fn new(matches: HashSet<PathFragment>) -> GlobValue {
        GlobValue { matches }
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobValueWithImmutableSet.java:42 GlobValueWithImmutableSet.getMatches
    pub fn get_matches(&self) -> &HashSet<PathFragment> {
        &self.matches
    }

    /// Constructs a [`GlobDescriptor`] for a glob pattern, checking it.
    // Java: com/google/devtools/build/lib/skyframe/GlobValue.java:41 GlobValue.key
    // Java: com/google/devtools/build/lib/skyframe/GlobValue.java:66 GlobValue.internalKey
    pub fn key(
        package_id: PackageIdentifier,
        package_root: Root,
        pattern: &str,
        glob_operation: GlobberOperation,
        subdir: PathFragment,
    ) -> Result<GlobDescriptor, InvalidGlobPatternException> {
        // The same checks as GlobRequest.create: `?` forbidden, UnixGlob.checkPatternForError.
        GlobRequest::create(pattern, glob_operation)?;
        Ok(GlobDescriptor::create(
            package_id,
            package_root,
            subdir,
            pattern,
            glob_operation,
        ))
    }
}

/// GLOB's function object: the cache of compiled wildcard segments its computations share, which
/// [`GlobFunction::complete`] replaces at the end of each command.
// Java: com/google/devtools/build/lib/skyframe/GlobFunction.java:54 GlobFunction
#[derive(Default)]
pub struct GlobFunction {
    // Java: com/google/devtools/build/lib/skyframe/GlobFunction.java:56 GlobFunction.regexPatternCache
    regex_pattern_cache: Mutex<Arc<Mutex<PatternCache>>>,
}

impl GlobFunction {
    /// Starts a fresh cache; a computation still holding the old one keeps it.
    // Java: com/google/devtools/build/lib/skyframe/GlobFunction.java:58 GlobFunction.complete
    pub fn complete(&self) {
        *self.regex_pattern_cache.lock() = Arc::default();
    }

    // Java: com/google/devtools/build/lib/skyframe/GlobFunctionWithRecursionInSingleFunction.java:79 GlobFunctionWithRecursionInSingleFunction.compute
    pub fn compute(
        &self,
        glob: &GlobDescriptor,
        env: &mut Environment<'_>,
    ) -> Result<Option<GlobValue>, ComputeError> {
        let regex_pattern_cache = self.regex_pattern_cache.lock().clone();
        glob_function(glob, env, &regex_pattern_cache)
    }

    /// The segments the current cache holds, sorted.
    #[cfg(test)]
    pub(crate) fn regex_pattern_cache_keys(&self) -> Vec<String> {
        let cache = self.regex_pattern_cache.lock().clone();
        let mut keys: Vec<String> = cache.lock().keys().cloned().collect();
        keys.sort();
        keys
    }
}

/// GLOB (Java `GlobFunctionWithRecursionInSingleFunction.compute`, the variant Bazel creates):
/// one `GlobComputationProducer` driven to the end.
///
/// The machine reports to a [`GlobsState`]: Java's `State` sets the matches of its one producer
/// where `GlobsFunction`'s adds them up, the same for a single producer; both keep the first
/// error and ignore matches after it.
// Java: com/google/devtools/build/lib/skyframe/GlobFunctionWithRecursionInSingleFunction.java:79 GlobFunctionWithRecursionInSingleFunction.compute
// Java: com/google/devtools/build/lib/skyframe/GlobFunctionWithRecursionInSingleFunction.java:59 GlobFunctionWithRecursionInSingleFunction.State.acceptPathFragmentsWithoutPackageFragment
// Java: com/google/devtools/build/lib/skyframe/GlobFunctionWithRecursionInSingleFunction.java:69 GlobFunctionWithRecursionInSingleFunction.State.acceptGlobError
fn glob_function(
    glob: &GlobDescriptor,
    env: &mut Environment<'_>,
    regex_pattern_cache: &Arc<Mutex<PatternCache>>,
) -> Result<Option<GlobValue>, ComputeError> {
    let repository_name = glob.get_package_id().get_repository().clone();
    let ignored_subdirectories = env.get_value(IgnoredSubdirectoriesKey::key(repository_name))?;
    if env.values_missing() {
        return Ok(None);
    }
    let Some(ignored_subdirectories) = ignored_subdirectories else {
        return Ok(None);
    };
    let ignored_subdirectories = ignored_subdirectories.as_ignored_subdirectories();

    let state = GlobsState::default();
    let mut glob_computation_driver = Driver::new(new_glob_computation(
        &glob.package_id,
        &glob.package_root,
        glob.subdir.clone(),
        &glob.pattern,
        glob.globber_operation,
        ignored_subdirectories,
        &state,
        regex_pattern_cache,
    ));

    // PORT: one iteration is one Skyframe run of Java's function, which keeps the driver in its
    // compute state; where Java returns null and is restarted when the deps are done, the
    // deferred deps are completed (`complete_deferred`) and the driver is driven again.
    loop {
        if !glob_computation_driver.drive(env)? {
            // Even though glob computation has not completed, we still want to throw exceptions
            // discovered in the current Skyframe session. A throw with keep_going waits for the
            // deferred deps and the function runs again (AbstractParallelEvaluator.java:482-487).
            if env.has_deferred() && (state.error.borrow().is_none() || env.keep_going()) {
                if env.has_dep_error_key() {
                    // A dep in error or in a cycle without keep_going: Java's function returns
                    // null and is not restarted (AbstractParallelEvaluator.java:625-684).
                    return Ok(None);
                }
                env.complete_deferred()?;
                if env.values_missing() {
                    return Ok(None);
                }
                continue;
            }
            handle_exceptions(state.error.borrow_mut().take())?;
            return Ok(None);
        }

        handle_exceptions(state.error.borrow_mut().take())?;
        return Ok(Some(GlobValue::new(std::mem::take(
            &mut *state.matchings.borrow_mut(),
        ))));
    }
}
