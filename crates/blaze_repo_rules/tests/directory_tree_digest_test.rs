//! Tests for DIRECTORY_TREE_DIGEST.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java.
//!
//! PORT: Java's base class is `FoundationTestCase` (an `InMemoryFileSystem` with SHA-256, a
//! `Scratch` working in `/workspace`, the output base, `/workspace/MODULE.bazel`); no shared Rust
//! fixture offers an in-memory file system with only these functions, so [`Fixture`] ports the
//! parts of `FoundationTestCase.initializeFileSystemAndDirectories` and of the test's `setup()`
//! these tests use, and `getTreeDigest` builds a fresh evaluator per call as Java does. Java's
//! `FileStateFunction` gets a `TimestampGranularityMonitor` over `BlazeClock` (BlazeClock is not
//! ported); here it gets none: the monitor only records file timestamps for the output checker
//! and changes no value of these functions.

use std::sync::Arc;

use blaze_events::StoredEventHandler;
use blaze_repo_rules::repository::directory_tree_digest::DIRECTORY_TREE_DIGEST;
use blaze_repo_rules::repository::directory_tree_digest::DirectoryTreeDigestKey;
use blaze_repo_rules::repository::directory_tree_digest::DirectoryTreeDigestValue;
use blaze_sky_loading::build_file_name::BuildFileName;
use blaze_sky_loading::directories::LoadingDirectories;
use blaze_sky_loading::directory_listing::DirectoryListingKey;
use blaze_sky_loading::directory_listing::DirectoryListingStateFunction;
use blaze_sky_loading::directory_listing::DirectoryListingStateKey;
use blaze_sky_loading::directory_listing::directory_listing_function;
use blaze_sky_loading::file::FileFunction;
use blaze_sky_loading::file::FileKey;
use blaze_sky_loading::file_state::ExternalFileAction;
use blaze_sky_loading::file_state::ExternalFilesHelper;
use blaze_sky_loading::file_state::FileStateFunction;
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::pkgcache::PathPackageLocator;
use blaze_sky_loading::precomputed::PATH_PACKAGE_LOCATOR;
use blaze_sky_loading::precomputed::STARLARK_SEMANTICS;
use blaze_skyframe::EvaluationContext;
use blaze_skyframe::EvaluatorBuilder;
use blaze_skyframe::SkyKey;
use blaze_starlark::StarlarkSemantics;
use blaze_vfs::DigestHashFunction;
use blaze_vfs::FileSystemExt;
use blaze_vfs::FileSystemRef;
use blaze_vfs::InMemoryFileSystem;
use blaze_vfs::NOW_SENTINEL_TIME;
use blaze_vfs::Path;
use blaze_vfs::PathFragment;
use blaze_vfs::Root;
use blaze_vfs::RootedPath;
use parking_lot::RwLock;

/// Java `Scratch` over the fixture's file system, working in `/workspace`.
// Java: com/google/devtools/build/lib/testutil/Scratch.java:39 Scratch
struct Scratch {
    fs: FileSystemRef,
    working_dir: Path,
}

impl Scratch {
    // Java: com/google/devtools/build/lib/testutil/Scratch.java:94 Scratch.resolve
    fn resolve(&self, path_name: &str) -> Path {
        if path_name.starts_with('/') {
            return self.fs.get_path(path_name);
        }
        self.working_dir
            .get_relative(&PathFragment::create(path_name))
    }

    // Java: com/google/devtools/build/lib/testutil/Scratch.java:110 Scratch.dir
    fn dir(&self, path_name: &str) -> Path {
        let dir = self.resolve(path_name);
        if !dir.exists() {
            dir.create_directory_and_parents().unwrap();
        }
        assert!(dir.is_directory(), "{dir} is not a directory");
        dir
    }

    // Java: com/google/devtools/build/lib/testutil/Scratch.java:121 Scratch.file
    fn file(&self, path_name: &str, lines: &[&str]) -> Path {
        let file = self.new_file(path_name);
        let mut out = file.get_output_stream().unwrap();
        std::io::Write::write_all(&mut out, lines_as_string(lines).as_bytes()).unwrap();
        drop(out);
        file.set_last_modified_time(NOW_SENTINEL_TIME).unwrap();
        file
    }

    // Java: com/google/devtools/build/lib/testutil/Scratch.java:196 Scratch.overwriteFile
    fn overwrite_file(&self, path_name: &str, lines: &[&str]) -> Path {
        let old_file = self.resolve(path_name);
        let new_m_time = if old_file.exists() {
            old_file.get_last_modified_time().unwrap() + 1
        } else {
            -1
        };
        old_file.delete().unwrap();
        let new_file = self.file(path_name, lines);
        new_file.set_last_modified_time(new_m_time).unwrap();
        new_file
    }

    // Java: com/google/devtools/build/lib/testutil/Scratch.java:208 Scratch.deleteFile
    fn delete_file(&self, path_name: &str) -> bool {
        self.resolve(path_name).delete().unwrap()
    }

    // Java: com/google/devtools/build/lib/testutil/Scratch.java:213 Scratch.newFile
    fn new_file(&self, path_name: &str) -> Path {
        let file = self.resolve(path_name);
        let parent_dir = file.get_parent_directory().unwrap();
        if !parent_dir.exists() {
            parent_dir.create_directory_and_parents().unwrap();
        }
        assert!(!file.exists(), "File {file} already exists");
        file
    }
}

// Java: com/google/devtools/build/lib/testutil/Scratch.java:230 Scratch.linesAsString
fn lines_as_string(lines: &[&str]) -> String {
    let mut s = String::new();
    for line in lines {
        s.push_str(line);
        s.push('\n');
    }
    s
}

struct Fixture {
    file_system: FileSystemRef,
    scratch: Scratch,
    directories: LoadingDirectories,
    package_locator: Arc<RwLock<PathPackageLocator>>,
    external_files_helper: Arc<ExternalFilesHelper>,
}

// Java: com/google/devtools/build/lib/testutil/FoundationTestCase.java:79 FoundationTestCase.initializeFileSystemAndDirectories
// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:57 DirectoryTreeDigestFunctionTest.setup
fn setup() -> Fixture {
    let file_system: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let scratch = Scratch {
        fs: file_system.clone(),
        working_dir: file_system.get_path("/workspace"),
    };
    let output_base = scratch.dir("/usr/local/google/_blaze_jrluser/FAKEMD5/");
    let root_directory = scratch.dir("/workspace");
    scratch.file(
        root_directory
            .get_relative(&PathFragment::create("MODULE.bazel"))
            .get_path_string(),
        &[],
    );

    let package_locator = Arc::new(RwLock::new(PathPackageLocator::new(
        Some(output_base.clone()),
        vec![Root::from_path(root_directory.clone())],
        // Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:32 BazelSkyframeExecutorConstants.BUILD_FILES_BY_PRIORITY
        vec![BuildFileName::BuildDotBazel, BuildFileName::Build],
    )));
    // new BlazeDirectories(new ServerDirectories(rootDirectory, outputBase, rootDirectory),
    // rootDirectory, ...): install base rootDirectory, output base outputBase, workspace
    // rootDirectory.
    let directories = LoadingDirectories {
        workspace: root_directory.clone(),
        output_base,
        install_base: root_directory,
    };
    let external_files_helper = Arc::new(ExternalFilesHelper::create(
        package_locator.clone(),
        ExternalFileAction::DependOnExternalPkgForExternalRepoPaths,
        directories.clone(),
        None,
    ));
    Fixture {
        file_system,
        scratch,
        directories,
        package_locator,
        external_files_helper,
    }
}

impl Fixture {
    /// The test's `skyFunctions` and the precomputed values its `setup()` puts in the
    /// differencer, on a new evaluator builder.
    // Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:57 DirectoryTreeDigestFunctionTest.setup
    fn evaluator_builder(&self) -> EvaluatorBuilder {
        let file_function = Arc::new(FileFunction::new(
            self.package_locator.clone(),
            &self.directories,
        ));
        let file_state_function =
            Arc::new(FileStateFunction::new(self.external_files_helper.clone()));
        let directory_listing_state_function = Arc::new(DirectoryListingStateFunction::new(
            self.external_files_helper.clone(),
        ));
        let builder = EvaluatorBuilder::new()
            .typed_function::<FileKey, _>(move |k, env| file_function.compute(k, env))
            .typed_function::<FileStateKey, _>(move |k, env| file_state_function.compute(k, env))
            .typed_function::<DirectoryListingKey, _>(directory_listing_function)
            .typed_function::<DirectoryListingStateKey, _>(move |k, env| {
                directory_listing_state_function.compute(k, env)
            })
            .typed_function::<DirectoryTreeDigestKey, _>(|key, env| {
                blaze_repo_rules::repository::directory_tree_digest::compute(key, env)
            });
        let builder = STARLARK_SEMANTICS.set(builder, StarlarkSemantics::default());
        PATH_PACKAGE_LOCATOR.set(builder, self.package_locator.read().clone())
    }

    // Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:100 DirectoryTreeDigestFunctionTest.getTreeDigest
    fn get_tree_digest(&self, path: &str) -> String {
        let rooted_path = RootedPath::to_rooted_path_from_path(
            Root::absolute_root(&self.file_system),
            &self.scratch.resolve(path),
        );
        let key = DirectoryTreeDigestKey::key(rooted_path);
        let evaluator = self.evaluator_builder().build();
        let evaluation_context = EvaluationContext {
            parallelism: 8,
            event_handler: Arc::new(StoredEventHandler::new()),
            ..EvaluationContext::default()
        };
        let result = evaluator
            .evaluate(&[SkyKey::new(key.clone())], &evaluation_context)
            .expect("not interrupted");
        if result.has_error() {
            panic!("{:?}", result.get_first_error());
        }
        result.get(&key).unwrap().hex_digest().to_owned()
    }
}

#[test]
fn function_name_and_value_to_string() {
    // Java: SkyFunctions.DIRECTORY_TREE_DIGEST and the DirectoryTreeDigestValue record toString.
    assert_eq!(DIRECTORY_TREE_DIGEST.get_name(), "DIRECTORY_TREE_DIGEST");
    assert_eq!(
        format!("{:?}", DirectoryTreeDigestValue::of("abc".to_owned())),
        "DirectoryTreeDigestValue[hexDigest=abc]"
    );
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:113 DirectoryTreeDigestFunctionTest.basic
#[test]
fn basic() {
    let t = setup();
    t.scratch.file("a", &["a"]);
    t.scratch.file("b/b", &["b"]);
    t.scratch.file("c", &["c"]);
    let old_digest = t.get_tree_digest("/");

    t.scratch.overwrite_file("b/b", &["something else"]);
    assert_ne!(t.get_tree_digest("/"), old_digest);
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:124 DirectoryTreeDigestFunctionTest.addFile
#[test]
fn add_file() {
    let t = setup();
    t.scratch.file("a", &["a"]);
    t.scratch.file("b/b", &["b"]);
    t.scratch.file("c", &["c"]);
    let old_digest = t.get_tree_digest("/");

    t.scratch.file("b/d", &["something else"]);
    assert_ne!(t.get_tree_digest("/"), old_digest);
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:135 DirectoryTreeDigestFunctionTest.removeFile
#[test]
fn remove_file() {
    let t = setup();
    t.scratch.file("a", &["a"]);
    t.scratch.file("b/b", &["b"]);
    t.scratch.file("c", &["c"]);
    let old_digest = t.get_tree_digest("/");

    t.scratch.delete_file("b/b");
    assert_ne!(t.get_tree_digest("/"), old_digest);
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:146 DirectoryTreeDigestFunctionTest.renameFile
#[test]
fn rename_file() {
    let t = setup();
    t.scratch.file("a", &["a"]);
    t.scratch.file("b/b", &["b"]);
    t.scratch.file("c", &["c"]);
    let old_digest = t.get_tree_digest("/");

    t.scratch.delete_file("b/b");
    t.scratch.file("b/b1", &["b"]);
    assert_ne!(t.get_tree_digest("/"), old_digest);
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:158 DirectoryTreeDigestFunctionTest.swapDirAndFile
#[test]
fn swap_dir_and_file() {
    let t = setup();
    t.scratch.file("a", &["a"]);
    t.scratch.file("b", &["b"]);
    t.scratch.file("c/inner", &["inner"]);
    let old_digest = t.get_tree_digest("/");

    t.scratch.resolve("c").delete_tree().unwrap();
    t.scratch.delete_file("b");
    t.scratch.file("b/inner", &["inner"]);
    t.scratch.file("c", &["b"]);
    assert_ne!(t.get_tree_digest("/"), old_digest);
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:172 DirectoryTreeDigestFunctionTest.changeMtime
#[test]
fn change_mtime() {
    let t = setup();
    t.scratch.file("a", &["a"]);
    t.scratch.file("b", &["b"]);
    t.scratch.file("c", &["c"]);
    let old_digest = t.get_tree_digest("/");

    // We don't digest mtimes so this shouldn't affect anything.
    t.scratch.resolve("c").set_last_modified_time(2024).unwrap();
    assert_eq!(t.get_tree_digest("/"), old_digest);
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:184 DirectoryTreeDigestFunctionTest.symlink
#[test]
fn symlink() {
    let t = setup();
    t.scratch.file("dir/a", &["a"]);
    t.scratch
        .resolve("dir/b")
        .create_symbolic_link(&t.scratch.resolve("otherdir"))
        .unwrap();
    t.scratch.file("dir/c", &["c"]);
    t.scratch.file("otherdir/b", &["b"]);
    t.scratch.file("otherdir/sub/sub", &["sub"]);
    let old_digest = t.get_tree_digest("dir");

    t.scratch.delete_file("dir/b");
    t.scratch
        .resolve("dir/b")
        .create_symbolic_link(&t.scratch.resolve("yetotherdir"))
        .unwrap();
    t.scratch.file("yetotherdir/crazy", &["stuff"]);
    assert_ne!(t.get_tree_digest("dir"), old_digest);
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:199 DirectoryTreeDigestFunctionTest.danglingSymlink
#[test]
fn dangling_symlink() {
    let t = setup();
    t.scratch.file("dir/a", &["a"]);
    t.scratch
        .resolve("dir/b")
        .create_symbolic_link(&t.scratch.resolve("otherdir"))
        .unwrap();
    t.scratch.file("dir/c", &["c"]);
    let old_digest = t.get_tree_digest("dir");

    t.scratch.file("otherdir/b", &["b"]);
    assert_ne!(t.get_tree_digest("dir"), old_digest);
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestFunctionTest.java:210 DirectoryTreeDigestFunctionTest.symlinkPointingToSameContents
#[test]
fn symlink_pointing_to_same_contents() {
    let t = setup();
    t.scratch.file("dir/a", &["a"]);
    t.scratch.file("dir/b/b", &["b"]);
    t.scratch.file("dir/b/sub/sub", &["sub"]);
    t.scratch.file("dir/c", &["c"]);
    let old_digest = t.get_tree_digest("dir");

    // replace dir/b with a symlink pointing to otherdir/, which contains the same contents.
    // this shouldn't affect the tree digest.
    t.scratch.resolve("dir/b").delete_tree().unwrap();
    t.scratch
        .resolve("dir/b")
        .create_symbolic_link(&t.scratch.resolve("otherdir"))
        .unwrap();
    t.scratch.file("otherdir/b", &["b"]);
    t.scratch.file("otherdir/sub/sub", &["sub"]);
    assert_eq!(t.get_tree_digest("dir"), old_digest);
}
