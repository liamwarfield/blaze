//! Port of `lib/actions/ActionOutputDirectoryHelper.java`: creates the output directories of
//! actions, replacing files or symlinks left in the way by earlier builds.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::io;
use std::sync::{Arc, OnceLock};

use blaze_actions::Artifact;
use blaze_options::caffeine_spec::{CaffeineSpec, UNSET_INT};
use blaze_vfs::{Path, PathFragment, Symlinks};
use parking_lot::Mutex;

/// Whether a directory was found or created in this invocation.
// Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:47 ActionOutputDirectoryHelper.DirectoryState
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DirectoryState {
    Found,
    Created,
}

/// Helper class to create directories for action outputs.
///
/// PORT: Java's `Striped<Lock>` (64 stripes) guarding the check-then-delete of
/// `forceCreateDirectoryAndParents` is one lock.
// Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:39 ActionOutputDirectoryHelper
pub struct ActionOutputDirectoryHelper {
    known_directories: Mutex<KnownDirectories>,
    output_directory_deletion_lock: Mutex<()>,
}

/// `knownDirectories`: the Caffeine cache of `--directory_creation_cache`
/// (`BuildRequestOptions.directoryCreationCacheSpec`, default `maximumSize=100000`), seen as a
/// map. An entry missing from it only makes a later call look at the directory again.
///
/// PORT: of the spec only `maximumSize` bounds the map here; which entry goes when the map is
/// full is Blaze's own (Caffeine's W-TinyLFU order is skipped: docs/not-ported.md, 2026-12-22,
/// `knownDirectories`), as is the moment (at once,
/// where Caffeine evicts in its maintenance). `expireAfterWrite`, `expireAfterAccess`, weak or
/// soft keys and values and `recordStats` keep entries that Caffeine could drop; nothing reads
/// the statistics. The keys that make Caffeine throw are ported in
/// [`ActionOutputDirectoryHelper::from_spec`].
// Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:46 ActionOutputDirectoryHelper.knownDirectories
struct KnownDirectories {
    /// Each entry's state and the sequence number of its insertion.
    map: HashMap<PathFragment, (DirectoryState, u64)>,
    /// The insertion order, oldest first: each key with the sequence number it was inserted
    /// under. An item whose key was removed (or removed and inserted again) since is stale and
    /// skipped.
    order: VecDeque<(PathFragment, u64)>,
    next_sequence: u64,
    /// `maximumSize`; `None` when the spec sets none (an unbounded cache).
    maximum_size: Option<usize>,
}

impl KnownDirectories {
    fn contains_key(&self, key: &PathFragment) -> bool {
        self.map.contains_key(key)
    }

    fn get(&self, key: &PathFragment) -> Option<&DirectoryState> {
        self.map.get(key).map(|(state, _)| state)
    }

    fn is_live(&self, key: &PathFragment, sequence: u64) -> bool {
        self.map.get(key).is_some_and(|(_, s)| *s == sequence)
    }

    /// Past `maximumSize` the oldest entries go first (the map keeps insertion order; a key put
    /// again keeps its place).
    fn insert(&mut self, key: PathFragment, state: DirectoryState) {
        if let Some(entry) = self.map.get_mut(&key) {
            entry.0 = state;
            return;
        }
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        self.map.insert(key.clone(), (state, sequence));
        self.order.push_back((key, sequence));
        if let Some(maximum_size) = self.maximum_size {
            while self.map.len() > maximum_size {
                let (oldest, sequence) = self
                    .order
                    .pop_front()
                    .expect("every entry of the map is in the order");
                if self.is_live(&oldest, sequence) {
                    self.map.remove(&oldest);
                }
            }
        }
        self.compact();
    }

    fn remove(&mut self, key: &PathFragment) {
        self.map.remove(key);
        self.compact();
    }

    /// Drops the stale items of the order once they outnumber the live ones.
    fn compact(&mut self) {
        if self.order.len() > 2 * self.map.len() + 16 {
            let map = &self.map;
            self.order
                .retain(|(key, sequence)| map.get(key).is_some_and(|(_, s)| s == sequence));
        }
    }
}

/// An exception that occurred while attempting to create an output directory.
// Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:317 ActionOutputDirectoryHelper.CreateOutputDirectoryException
#[derive(Debug)]
pub struct CreateOutputDirectoryException {
    directory_path: PathFragment,
    cause: io::Error,
}

impl CreateOutputDirectoryException {
    /// Returns the path to the output directory for which the exception occurred.
    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:327 CreateOutputDirectoryException.getDirectoryPath
    pub fn get_directory_path(&self) -> &PathFragment {
        &self.directory_path
    }

    /// The `IOException` cause (`getMessage()` is the cause's message).
    pub fn get_cause(&self) -> &io::Error {
        &self.cause
    }
}

impl fmt::Display for CreateOutputDirectoryException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.cause, f)
    }
}

impl std::error::Error for CreateOutputDirectoryException {}

/// The one helper of a command: `CommandEnvironment.getOutputDirectoryHelper` makes it on the
/// first call, from the command's `--directory_creation_cache`, and gives the same helper to
/// every later caller (the action executor, `ExecutionTool.createBuilder`, and the remote
/// module's action input prefetcher, `RemoteModule.createActionInputFetcher`).
///
/// PORT: Java keeps the helper in `CommandEnvironment`; the environment here holds this, so
/// that the execution tool (a crate below the runtime) reaches the same helper.
// Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:1055 CommandEnvironment.getOutputDirectoryHelper
pub struct CommandOutputDirectoryHelper {
    /// `BuildRequestOptions.directoryCreationCacheSpec`; `None` when the command has no
    /// `BuildRequestOptions`.
    directory_creation_cache_spec: Option<CaffeineSpec>,
    output_directory_helper: OnceLock<Arc<ActionOutputDirectoryHelper>>,
}

impl CommandOutputDirectoryHelper {
    pub fn new(
        directory_creation_cache_spec: Option<CaffeineSpec>,
    ) -> CommandOutputDirectoryHelper {
        CommandOutputDirectoryHelper {
            directory_creation_cache_spec,
            output_directory_helper: OnceLock::new(),
        }
    }

    /// The command's helper, made on the first call (which panics, as Java crashes, for the
    /// specs [`ActionOutputDirectoryHelper::from_spec`] refuses).
    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:1055 CommandEnvironment.getOutputDirectoryHelper
    pub fn get(&self) -> Arc<ActionOutputDirectoryHelper> {
        self.output_directory_helper
            .get_or_init(|| {
                let spec = self.directory_creation_cache_spec.as_ref().expect(
                    "NullPointerException: getOutputDirectoryHelper without BuildRequestOptions",
                );
                Arc::new(ActionOutputDirectoryHelper::from_spec(spec))
            })
            .clone()
    }
}

impl ActionOutputDirectoryHelper {
    /// `new ActionOutputDirectoryHelper(cacheBuilderSpec)`: `knownDirectories` is
    /// `Caffeine.from(spec).initialCapacity(availableProcessors()).build().asMap()`.
    ///
    /// Panics, as Java throws `IllegalStateException` (the server crashes; the oracle, recorded
    /// on 2026-12-22 under `~/.cache/blaze/work/exec-6/dcc-probe/rec/`, exits 37 with these
    /// messages), when the spec sets `initialCapacity` (Caffeine refuses a second
    /// `initialCapacity`), `maximumWeight` (no weigher is given) or `refreshAfterWrite` (the
    /// cache is not a loading one), checked in that order.
    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:53 ActionOutputDirectoryHelper.<init>
    pub fn from_spec(cache_builder_spec: &CaffeineSpec) -> ActionOutputDirectoryHelper {
        // Caffeine.from(spec) copied initialCapacity; the second initialCapacity call refuses it.
        // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:56 ActionOutputDirectoryHelper.<init>
        // Java (Caffeine 3.1.8): com/github/benmanes/caffeine/cache/Caffeine.java:297 Caffeine.initialCapacity
        if i64::from(cache_builder_spec.initial_capacity) != UNSET_INT {
            panic!(
                "java.lang.IllegalStateException: initial capacity was already set to {}",
                cache_builder_spec.initial_capacity
            );
        }
        // build(): requireWeightWithWeigher, then requireNonLoadingCache.
        // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:57 ActionOutputDirectoryHelper.<init>
        // Java (Caffeine 3.1.8): com/github/benmanes/caffeine/cache/Caffeine.java:1042 Caffeine.build
        if cache_builder_spec.maximum_weight != UNSET_INT {
            panic!("java.lang.IllegalStateException: maximumWeight requires weigher");
        }
        // Java (Caffeine 3.1.8): com/github/benmanes/caffeine/cache/Caffeine.java:1043 Caffeine.build
        if cache_builder_spec.refresh_after_write.is_some() {
            panic!("java.lang.IllegalStateException: refreshAfterWrite requires a LoadingCache");
        }
        let maximum_size = (cache_builder_spec.maximum_size != UNSET_INT).then(|| {
            usize::try_from(cache_builder_spec.maximum_size)
                .expect("CaffeineSpec.parse refuses a negative maximumSize")
        });
        ActionOutputDirectoryHelper {
            known_directories: Mutex::new(KnownDirectories {
                map: HashMap::new(),
                order: VecDeque::new(),
                next_sequence: 0,
                maximum_size,
            }),
            output_directory_deletion_lock: Mutex::new(()),
        }
    }

    /// `createForTesting()`: Java's comment says `maximumSize=10000` matches the
    /// `--directory_creation_cache` default, which is `maximumSize=100000`
    /// (BuildRequestOptions.java:306); the value is Java's.
    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:62 ActionOutputDirectoryHelper.createForTesting
    pub fn create_for_testing() -> ActionOutputDirectoryHelper {
        ActionOutputDirectoryHelper::from_spec(
            &CaffeineSpec::parse("maximumSize=10000").expect("a valid spec"),
        )
    }

    /// Whether `knownDirectories` holds `directory` now.
    ///
    /// PORT: no Java counterpart (the map is private); a view for tests that see which helper
    /// an action's output directories went through.
    pub fn is_known_directory(&self, directory: &PathFragment) -> bool {
        self.known_directories.lock().contains_key(directory)
    }

    /// Creates output directories, including missing ancestor directories, for the given set of
    /// action outputs.
    ///
    /// This method should only be used with an action filesystem
    /// (`OutputService.ActionFileSystemType`). Otherwise, please use call
    /// [`Self::create_output_directories`] to avoid recreating output directories shared by
    /// multiple actions.
    ///
    /// `artifact_path_resolver` is `ArtifactPathResolver.createPathResolver(actionFileSystem,
    /// execRoot)`, given by its action file system (`None`: `IDENTITY`).
    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:79 ActionOutputDirectoryHelper.createActionFsOutputDirectories
    pub fn create_action_fs_output_directories(
        &self,
        action_outputs: &[Artifact],
        artifact_path_resolver: Option<&blaze_vfs::FileSystemRef>,
    ) -> Result<(), CreateOutputDirectoryException> {
        // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:86 IdentityResolver.convertPath
        // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:124 TransformResolver.convertPath
        let convert_path = |path: &Path| -> Path {
            match artifact_path_resolver {
                Some(file_system) => Path::create(path.as_fragment().clone(), file_system),
                None => path.clone(),
            }
        };
        let mut done: HashSet<Path> = HashSet::new(); // avoid redundant calls for the same directory.
        for output_file in action_outputs {
            // artifactPathResolver.toPath(outputFile): an Artifact's path on the resolver's file
            // system (ArtifactPathResolver.java:75,107).
            let output_dir = if output_file.is_tree_artifact() {
                convert_path(&output_file.get_path())
            } else {
                convert_path(&output_file.get_path())
                    .get_parent_directory()
                    .expect("output has a parent directory")
            };

            if done.insert(output_dir.clone()) {
                match output_dir
                    .create_directory_and_parents()
                    .and_then(|()| output_dir.set_writable(true))
                {
                    Ok(()) => continue,
                    Err(_) => { /* Fall through to plan B. */ }
                }

                let root_path = convert_path(
                    output_file
                        .get_root()
                        .get_root()
                        .as_path()
                        .expect("output root is a path"),
                )
                .as_fragment()
                .clone();
                self.force_create_directory_and_parents(&output_dir, &root_path)?;
            }
        }
        Ok(())
    }

    /// Invalidates the cached creation of tree artifact directories when an action is going to
    /// be rewound.
    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:110 ActionOutputDirectoryHelper.invalidateTreeArtifactDirectoryCreation
    pub fn invalidate_tree_artifact_directory_creation(&self, action_outputs: &[Artifact]) {
        for output in action_outputs {
            if output.is_tree_artifact() {
                self.known_directories
                    .lock()
                    .remove(output.get_path().as_fragment());
            }
        }
    }

    /// Creates output directories, including missing ancestor directories, for the given set of
    /// action outputs.
    ///
    /// For a non-tree output, the parent directory is created; for a tree output, the root
    /// directory for the tree is created.
    ///
    /// If a path to be created already exists but is not a directory, it is recursively deleted
    /// and an empty directory is created in its place. If the path exists but is a non-writable
    /// directory, it is made writable.
    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:149 ActionOutputDirectoryHelper.createOutputDirectories
    pub fn create_output_directories(
        &self,
        action_outputs: &[Artifact],
    ) -> Result<(), CreateOutputDirectoryException> {
        let mut done: HashSet<Path> = HashSet::new(); // avoid redundant calls for the same directory.
        for output_file in action_outputs {
            // Given we know that we are not using action file system, we can get safely get paths
            // directly from the artifacts.
            let output_dir = if output_file.is_tree_artifact() {
                output_file.get_path()
            } else {
                output_file
                    .get_path()
                    .get_parent_directory()
                    .expect("output has a parent directory")
            };
            if done.insert(output_dir.clone()) {
                let root_path = output_file
                    .get_root()
                    .get_root()
                    .as_path()
                    .expect("output root is a path")
                    .as_fragment()
                    .clone();
                self.create_output_directory(&output_dir, &root_path)?;
            }
        }
        Ok(())
    }

    /// Creates a writable output directory, including missing ancestor directories.
    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:183 ActionOutputDirectoryHelper.createOutputDirectory
    pub fn create_output_directory(
        &self,
        output_dir: &Path,
        root_path: &PathFragment,
    ) -> Result<(), CreateOutputDirectoryException> {
        match self.create_and_check_for_symlinks(output_dir, root_path) {
            Ok(()) => Ok(()),
            // Fall through to plan B.
            Err(_) => self.force_create_directory_and_parents(output_dir, root_path),
        }
    }

    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:192 ActionOutputDirectoryHelper.forceCreateDirectoryAndParents
    fn force_create_directory_and_parents(
        &self,
        output_dir: &Path,
        root_path: &PathFragment,
    ) -> Result<(), CreateOutputDirectoryException> {
        // Possibly some direct ancestors are not directories. In that case, we traverse the
        // ancestors downward, deleting any non-directories. This handles the case where a file
        // becomes a directory. The traversal is done downward because otherwise we may delete
        // files through a symlink in a parent directory. Since Blaze never creates such
        // directories within a build, we have no idea where on disk we're actually deleting.
        //
        // Symlinks should not be followed so in order to clean up symlinks pointing to Fileset
        // outputs from previous builds. See bug [incremental build of Fileset fails if
        // Fileset.out was changed to be a subdirectory of the old value].
        let result = (|| -> io::Result<()> {
            let mut p = root_path.clone();
            let relative = output_dir.as_fragment().relative_to(root_path);
            for segment in relative.segments() {
                p = p.get_relative(&PathFragment::create(segment));
                let path = Path::create(p.clone(), output_dir.get_file_system());
                // This lock ensures that the only thread that observes a filesystem transition
                // in which the path p first exists and then does not is the thread that calls
                // p.delete() and causes the transition.
                let _lock = self.output_directory_deletion_lock.lock();
                let Some(stat) = path.stat_if_found(Symlinks::Nofollow)? else {
                    // Missing entry: Break out and create expected directories.
                    break;
                };
                if stat.is_directory() {
                    // If this directory used to be a tree artifact it won't be writable.
                    path.set_writable(true)?;
                    self.known_directories
                        .lock()
                        .insert(p.clone(), DirectoryState::Found);
                } else {
                    // p may be a file or symlink (possibly from a Fileset in a previous build).
                    path.delete()?; // throws IOException
                    break;
                }
            }
            output_dir.create_directory_and_parents()
        })();
        result.map_err(|cause| CreateOutputDirectoryException {
            directory_path: output_dir.as_fragment().clone(),
            cause,
        })
    }

    /// Create an output directory and ensure that no symlinks exists between the output root and
    /// the output file. These are all expected to be regular directories. Violations of this
    /// expectations can only come from state left behind by previous invocations or external
    /// filesystem mutation.
    // Java: com/google/devtools/build/lib/actions/ActionOutputDirectoryHelper.java:260 ActionOutputDirectoryHelper.createAndCheckForSymlinks
    fn create_and_check_for_symlinks(&self, dir: &Path, root: &PathFragment) -> io::Result<()> {
        let fs = dir.get_file_system();
        // If the output root has not been created yet, do so now.
        if !self.known_directories.lock().contains_key(root) {
            let root_path = Path::create(root.clone(), fs);
            let stat = root_path.stat_nullable(Symlinks::Nofollow);
            if stat.is_none() {
                root_path.create_directory_and_parents()?;
                self.known_directories
                    .lock()
                    .insert(root.clone(), DirectoryState::Created);
            } else {
                self.known_directories
                    .lock()
                    .insert(root.clone(), DirectoryState::Found);
            }
        }

        // Walk up until the first known directory is found (must be root or below).
        let mut check_dirs: Vec<PathFragment> = Vec::new();
        let mut dir_fragment = dir.as_fragment().clone();
        while dir_fragment != *root && !self.known_directories.lock().contains_key(&dir_fragment) {
            check_dirs.push(dir_fragment.clone());
            dir_fragment = dir_fragment
                .get_parent_directory()
                .expect("output directory below its root");
        }

        // Check in reverse order (parent directory first).
        let parent_created =
            self.known_directories.lock().get(&dir_fragment) == Some(&DirectoryState::Created);
        for path_fragment in check_dirs.into_iter().rev() {
            let path = Path::create(path_fragment.clone(), fs);
            if parent_created {
                // If we have created this directory's parent, we know that it doesn't exist or
                // else we would know about it already. Even if a parallel thread has created it in
                // the meantime, createDirectory() will succeed and we can assume that a regular
                // directory exists afterwards.
                path.create_directory()?;
                self.known_directories
                    .lock()
                    .insert(path_fragment, DirectoryState::Created);
                continue;
            }

            // Otherwise, check whether the directory already exists.
            // Note: while we could also optimistically try to create the directory upfront,
            // benchmarks indicate that doing it this way is faster.
            match path.stat_if_found(Symlinks::Nofollow)? {
                Some(stat) => {
                    // Already exists, but make sure it's a directory.
                    if !stat.is_directory() {
                        return Err(io::Error::other(format!(
                            "{} (File exists)",
                            path.get_path_string()
                        )));
                    }
                    // Adjust permissions on the directory if necessary.
                    // Avoid touching permissions for group/other, which may have been overridden
                    // by umask(2) when this directory was originally created.
                    // PORT: Java's `perms == -1` (permissions unknown) does not occur for a Unix
                    // stat.
                    let perms = stat.get_permissions();
                    if (perms & 0o700) != 0o700 {
                        path.chmod(perms | 0o700)?;
                    }
                    self.known_directories
                        .lock()
                        .insert(path_fragment, DirectoryState::Found);
                }
                None => {
                    // Create the directory. Even if a parallel thread has created it in the
                    // meantime, createDirectory() will succeed and we can assume that a regular
                    // directory exists afterwards.
                    path.create_directory()?;
                    self.known_directories
                        .lock()
                        .insert(path_fragment, DirectoryState::Created);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! Port of the `ActionOutputDirectoryHelper` behaviour `SkyframeActionExecutorTest` and
    //! `ActionOutputDirectoryHelperTest` exercise: a stale file in the way is deleted, a
    //! read-only directory is made writable, a symlink in the way is replaced.

    use std::os::unix::fs::PermissionsExt;

    use blaze_vfs::{DigestHashFunction, FileSystemExt, Path, PathFragment, UnixFileSystem};

    use super::{ActionOutputDirectoryHelper, DirectoryState, KnownDirectories};

    fn known_directories(maximum_size: usize) -> KnownDirectories {
        KnownDirectories {
            map: std::collections::HashMap::new(),
            order: std::collections::VecDeque::new(),
            next_sequence: 0,
            maximum_size: Some(maximum_size),
        }
    }

    /// The live keys, oldest first.
    fn keys(known: &KnownDirectories) -> Vec<String> {
        known
            .order
            .iter()
            .filter(|(k, s)| known.is_live(k, *s))
            .map(|(k, _)| k.get_path_string().to_owned())
            .collect()
    }

    // PORT: no Java counterpart (Caffeine's eviction order is skipped: docs/not-ported.md,
    // 2026-12-22, `knownDirectories`); Blaze's bound drops
    // the oldest entries first.
    #[test]
    fn known_directories_evict_the_oldest_entries_past_the_bound() {
        let mut known = known_directories(2);
        for dir in ["/a", "/b", "/c", "/d"] {
            known.insert(PathFragment::create(dir), DirectoryState::Found);
        }
        assert_eq!(keys(&known), ["/c", "/d"]);
    }

    // PORT: no Java counterpart (see above): a removal keeps the order of the others.
    #[test]
    fn known_directories_keep_their_order_after_a_removal() {
        let mut known = known_directories(3);
        for dir in ["/a", "/b", "/c"] {
            known.insert(PathFragment::create(dir), DirectoryState::Created);
        }
        known.remove(&PathFragment::create("/a"));
        for dir in ["/d", "/e"] {
            known.insert(PathFragment::create(dir), DirectoryState::Created);
        }
        assert_eq!(keys(&known), ["/c", "/d", "/e"]);
    }

    fn root() -> (tempfile::TempDir, Path) {
        let dir = tempfile::tempdir().unwrap();
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let root = fs.get_path(dir.path().to_str().unwrap()).get_child("out");
        std::fs::create_dir_all(root.get_path_string()).unwrap();
        (dir, root)
    }

    #[test]
    fn creates_missing_directories() {
        let (_d, root) = root();
        let helper = ActionOutputDirectoryHelper::create_for_testing();
        let dir = root.get_relative(&PathFragment::create("a/b/c"));
        helper
            .create_output_directory(&dir, root.as_fragment())
            .unwrap();
        assert!(dir.is_directory());
    }

    #[test]
    fn deletes_file_in_the_way() {
        // Build 1 produced file `p/foo`; build 2 needs directory `p/foo`.
        let (_d, root) = root();
        std::fs::create_dir_all(format!("{}/p", root.get_path_string())).unwrap();
        std::fs::write(format!("{}/p/foo", root.get_path_string()), "x").unwrap();
        let helper = ActionOutputDirectoryHelper::create_for_testing();
        let dir = root.get_relative(&PathFragment::create("p/foo"));
        helper
            .create_output_directory(&dir, root.as_fragment())
            .unwrap();
        assert!(dir.is_directory());
    }

    #[test]
    fn replaces_symlink_in_the_way() {
        let (_d, root) = root();
        let elsewhere = root.get_parent_directory().unwrap().get_child("elsewhere");
        std::fs::create_dir_all(elsewhere.get_path_string()).unwrap();
        std::os::unix::fs::symlink(
            elsewhere.get_path_string(),
            format!("{}/p", root.get_path_string()),
        )
        .unwrap();
        let helper = ActionOutputDirectoryHelper::create_for_testing();
        let dir = root.get_relative(&PathFragment::create("p/q"));
        helper
            .create_output_directory(&dir, root.as_fragment())
            .unwrap();
        let p = root.get_child("p");
        assert!(!p.is_symbolic_link());
        assert!(dir.is_directory());
        // Nothing was written through the stale symlink.
        assert!(!elsewhere.get_child("q").exists());
    }

    #[test]
    fn makes_read_only_directory_writable() {
        let (_d, root) = root();
        let p = format!("{}/p", root.get_path_string());
        std::fs::create_dir_all(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o555)).unwrap();
        let helper = ActionOutputDirectoryHelper::create_for_testing();
        let dir = root.get_relative(&PathFragment::create("p/q"));
        helper
            .create_output_directory(&dir, root.as_fragment())
            .unwrap();
        assert!(dir.is_directory());
        let mode = std::fs::metadata(&p).unwrap().permissions().mode();
        assert_eq!(mode & 0o700, 0o700);
    }
}
