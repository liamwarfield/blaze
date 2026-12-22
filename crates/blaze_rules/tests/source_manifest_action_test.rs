//! The four tests of `src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java`
//! that read the `__init__.py` entries Bazel's Python support adds
//! (`analysisMock.pySupport().getEmptyRunfilesSupplier()`, which is
//! `BazelPyBuiltins.GET_INIT_PY_FILES`, BazelMockPythonSupport.java:160). That supplier is ported
//! in blaze_rules, above blaze_actions, where the rest of the class is ported
//! (`crates/blaze_actions/tests/source_manifest_action_test.rs`). As there, the Java test's
//! `BuildViewTestCase` workspace is `/workspace` and the artifacts are built directly; none of
//! these four tests touches the file system.

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};

use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::actions::artifact::Artifact;
use blaze_actions::actions::platform_info::empty_platform_info;
use blaze_actions::analysis::runfiles::RunfilesBuilder;
use blaze_actions::analysis::source_manifest_action::{ManifestType, SourceManifestAction};
use blaze_actions::{
    ActionLookupKeyRef, ActionOwner, ArtifactOwner, ArtifactRoot, FileContentsProvider, RootType,
};
use blaze_cmdline::Label;
use blaze_events::Location;
use blaze_rules::python::py_builtins::GET_INIT_PY_FILES;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, Root, UnixFileSystem};
use indexmap::IndexMap;

/// `ActionsTestUtil.NULL_ARTIFACT_OWNER`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NullArtifactOwner;

impl fmt::Display for NullArtifactOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NULL_ARTIFACT_OWNER")
    }
}

impl ActionLookupKey for NullArtifactOwner {
    fn get_label(&self) -> Option<Label> {
        Some(null_label())
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "NULL_ARTIFACT_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().downcast_ref::<NullArtifactOwner>().is_some()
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

/// `ActionsTestUtil.NULL_LABEL`.
fn null_label() -> Label {
    Label::parse_canonical_unchecked("//null/action:owner")
}

/// `ActionsTestUtil.NULL_ACTION_OWNER`.
fn null_action_owner() -> ActionOwner {
    ActionOwner::create_dummy(
        Some(null_label()),
        Location::new("dummy-file", 0, 0),
        "dummy-kind",
        "dummy-configuration-mnemonic",
        "dummy-configuration",
        None,
        false,
        Some(empty_platform_info()),
        Vec::new(),
        IndexMap::new(),
    )
}

/// The `@Before createFiles()` state these four tests read.
struct Fixture {
    root_directory: Path,
    fake_manifest: IndexMap<PathFragment, Artifact>,
    manifest_output_file: Artifact,
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java:62 SourceManifestActionTest.createFiles
fn fixture() -> Fixture {
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let root_directory = Path::create(PathFragment::create("/workspace"), &fs);
    let trivial_root =
        ArtifactRoot::as_source_root(Root::from_path(root_directory.get_relative_str("trivial")));
    let build_file_path = root_directory.get_relative_str("trivial/BUILD");
    let build_file = create_artifact(&trivial_root, &build_file_path);
    let python_source_path = root_directory.get_relative_str("trivial/trivial.py");
    let python_source_file = create_artifact(&trivial_root, &python_source_path);
    let mut fake_manifest = IndexMap::new();
    fake_manifest.insert(build_file_path.relative_to(&root_directory), build_file);
    fake_manifest.insert(
        python_source_path.relative_to(&root_directory),
        python_source_file,
    );
    let output_dir =
        ArtifactRoot::as_derived_root(&root_directory, RootType::OUTPUT, &["blaze-output"]);
    let manifest_output_file = Artifact::create_derived_artifact(
        output_dir,
        PathFragment::create("blaze-output/trivial.runfiles_manifest"),
        ActionLookupKeyRef::new(NullArtifactOwner),
    );
    Fixture {
        root_directory,
        fake_manifest,
        manifest_output_file,
    }
}

/// `ActionsTestUtil.createArtifact(root, path)` for a source root.
fn create_artifact(root: &ArtifactRoot, p: &Path) -> Artifact {
    let exec_path = root
        .get_exec_path()
        .get_relative(&root.get_root().relativize(p));
    Artifact::new_source_artifact(root.clone(), exec_path, ArtifactOwner::NullOwner)
}

impl Fixture {
    /// Puts a source file of a new source root `dir` (Java: `scratch.file` plus
    /// `ActionsTestUtil.createArtifact`) into the manifest.
    fn add_source_file(&mut self, dir: &str, relative: &str) {
        let root = ArtifactRoot::as_source_root(Root::from_path(
            self.root_directory.get_relative_str(dir),
        ));
        let file = self
            .root_directory
            .get_relative_str(&format!("{dir}/{relative}"));
        let artifact = create_artifact(&root, &file);
        self.fake_manifest
            .insert(file.relative_to(&self.root_directory), artifact);
    }

    /// `createAction(type, /* addInitPy= */ true)`: every caller here adds the supplier.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java:110 SourceManifestActionTest.createAction
    fn create_action(&self, type_: ManifestType) -> SourceManifestAction {
        let mut builder = RunfilesBuilder::new("TESTING");
        builder.add_symlinks_map(self.fake_manifest.clone());
        builder.set_empty_files_supplier(GET_INIT_PY_FILES.clone());
        SourceManifestAction::new_for_testing(
            std::sync::Arc::new(type_),
            null_action_owner(),
            self.manifest_output_file.clone(),
            builder.build(),
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java:102 SourceManifestActionTest.createSymlinkAction
    fn create_symlink_action(&self) -> SourceManifestAction {
        self.create_action(ManifestType::SOURCE_SYMLINKS)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java:106 SourceManifestActionTest.createSourceOnlyAction
    fn create_source_only_action(&self) -> SourceManifestAction {
        self.create_action(ManifestType::SOURCES_ONLY)
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java:184 SourceManifestActionTest.testSimpleFileWriting
#[test]
fn test_simple_file_writing() {
    let f = fixture();
    let manifest_contents = f.create_symlink_action().get_file_contents().unwrap();
    assert_eq!(
        manifest_contents,
        "TESTING/trivial/BUILD /workspace/trivial/BUILD\n\
         TESTING/trivial/__init__.py \n\
         TESTING/trivial/trivial.py /workspace/trivial/trivial.py\n"
    );
}

/// Tests that the source-only formatting strategy includes relative paths only (i.e. not
/// symlinks).
// Java: src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java:200 SourceManifestActionTest.testSourceOnlyFormatting
#[test]
fn test_source_only_formatting() {
    let f = fixture();
    let manifest_contents = f.create_source_only_action().get_file_contents().unwrap();
    assert_eq!(
        manifest_contents,
        "TESTING/trivial/BUILD\n\
         TESTING/trivial/__init__.py\n\
         TESTING/trivial/trivial.py\n"
    );
}

/// Test that a directory which has only a .so file in the manifest triggers the inclusion of a
/// __init__.py file for that directory.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java:216 SourceManifestActionTest.testSwigLibrariesTriggerInitDotPyInclusion
#[test]
fn test_swig_libraries_trigger_init_dot_py_inclusion() {
    let mut f = fixture();
    f.add_source_file("swig", "fakeLib.so");
    let manifest_contents = f.create_symlink_action().get_file_contents().unwrap();
    // Java: containsMatch(".*TESTING/swig/__init__.py .*") and containsMatch("fakeLib.so").
    assert!(
        manifest_contents.contains("TESTING/swig/__init__.py "),
        "{manifest_contents}"
    );
    assert!(
        manifest_contents.contains("fakeLib.so"),
        "{manifest_contents}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SourceManifestActionTest.java:228 SourceManifestActionTest.testNoPythonOrSwigLibrariesDoNotTriggerInitDotPyInclusion
#[test]
fn test_no_python_or_swig_libraries_do_not_trigger_init_dot_py_inclusion() {
    let mut f = fixture();
    f.add_source_file("not_python", "blob_of_data");
    let manifest_contents = f.create_symlink_action().get_file_contents().unwrap();
    assert!(
        !manifest_contents.contains("not_python/__init__.py \n"),
        "{manifest_contents}"
    );
    assert!(
        manifest_contents.contains("blob_of_data"),
        "{manifest_contents}"
    );
}
