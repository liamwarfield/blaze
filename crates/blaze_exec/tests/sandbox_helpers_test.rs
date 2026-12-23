//! Port of `SandboxHelpersTest.java`.
//!
//! PORT: Java uses an `InMemoryFileSystem` rooted at `/`; these tests use the real file system
//! (a `UnixFileSystem` wrapper that can forbid renames) under a fresh temporary directory.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Barrier, Condvar, Mutex};

use blaze_actions::{
    ActionLookupData, ActionLookupKeyRef, Artifact as BlazeArtifact, ArtifactRoot, RootType,
    SpecialArtifactType,
};
use blaze_collect::{NestedSetBuilder, Order};
use blaze_exec::actions::action_adapters::artifact_input;
use blaze_exec::actions::{
    ActionInput, ActionInputRef, BasicActionInput, BasicVirtualActionInput, FakeOwner,
    HierarchicalPath, InputMapping, PathMapper, ResourceSet, SimpleSpawn, VirtualActionInput,
};
use blaze_exec::exec::bin_tools::PathActionInput;
use blaze_exec::sandbox::SynchronousTreeDeleter;
use blaze_exec::sandbox::sandbox_helpers::{self, SandboxContents, SandboxInputs, SandboxOutputs};
use blaze_vfs::{Dirent, DirentType, FileSystemExt, FileSystemRef, Path, PathFragment, Symlinks};
use indexmap::{IndexMap, IndexSet};

mod hook_fs;
use hook_fs::HookFs;

mod analysis_actions_common;
use analysis_actions_common::NullArtifactOwner;

struct Fixture {
    _tmp: tempfile::TempDir,
    hook_fs: Arc<HookFs>,
    root: Path,
    exec_root: Path,
    sandbox_root: Path,
    tree_deleter: SynchronousTreeDeleter,
}

impl Fixture {
    // Java: SandboxHelpersTest.setUp
    fn new() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let hook_fs = Arc::new(HookFs::new());
        let fs: FileSystemRef = hook_fs.clone();
        let root = fs.get_path(tmp.path().to_str().unwrap());
        let exec_root = root.get_relative_str("execroot");
        exec_root.create_directory_and_parents().unwrap();
        let sandbox_root = root.get_relative_str("sandbox");
        sandbox_root.create_directory_and_parents().unwrap();
        Fixture {
            _tmp: tmp,
            hook_fs,
            root,
            exec_root,
            sandbox_root,
            tree_deleter: SynchronousTreeDeleter,
        }
    }

    fn forbid_rename_to(&self) {
        self.hook_fs.forbid_rename_to.store(true, Ordering::SeqCst);
    }

    /// `scratch.file(path, lines...)`: relative paths resolve against the fixture root.
    fn file(&self, path: &str, lines: &[&str]) -> Path {
        let p = self.root.get_relative_str(path.trim_start_matches('/'));
        p.get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let mut content = String::new();
        for l in lines {
            content.push_str(l);
            content.push('\n');
        }
        write_content(&p, &content);
        p
    }
}

fn write_content(p: &Path, content: &str) {
    let mut out = p.get_output_stream().unwrap();
    out.write_all(content.as_bytes()).unwrap();
    out.flush().unwrap();
}

fn read_content(p: &Path) -> String {
    let mut s = String::new();
    p.get_input_stream()
        .unwrap()
        .read_to_string(&mut s)
        .unwrap();
    s
}

fn read_lines(p: &Path) -> Vec<String> {
    read_content(p).lines().map(str::to_string).collect()
}

/// `containsExactly` on sets: compares as unordered sets.
fn hs<'a>(items: impl IntoIterator<Item = &'a PathFragment>) -> HashSet<PathFragment> {
    items.into_iter().cloned().collect()
}

fn input_map(inputs: &[ActionInputRef]) -> InputMapping {
    let mut m: InputMapping = BTreeMap::new();
    for i in inputs {
        m.insert(HierarchicalPath(i.get_exec_path().clone()), i.clone());
    }
    m
}

/// `new ParamFileActionInput(path, ["-a", "-b"], UNQUOTED)`.
// PORT: `ParamFileActionInput` lives in blaze_actions; an UNQUOTED param file writes each argument
// followed by a newline, which a `BasicVirtualActionInput` with that content reproduces.
fn param_file(path: &str, args: &[&str]) -> ActionInputRef {
    let mut content = Vec::new();
    for a in args {
        content.extend_from_slice(a.as_bytes());
        content.push(b'\n');
    }
    ActionInputRef::new(BasicVirtualActionInput::new(
        PathFragment::create(path),
        content,
    ))
}

/// A test artifact (`ActionsTestUtil.createArtifact` / `createUnresolvedSymlinkArtifact`).
#[derive(Debug)]
struct TestInput {
    exec_path: PathFragment,
    symlink: bool,
}

impl ActionInput for TestInput {
    fn get_exec_path(&self) -> &PathFragment {
        &self.exec_path
    }
    fn is_directory(&self) -> bool {
        false
    }
    fn is_symlink(&self) -> bool {
        self.symlink
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn artifact(exec_path: &str) -> ActionInputRef {
    ActionInputRef::new(TestInput {
        exec_path: PathFragment::create(exec_path),
        symlink: false,
    })
}

fn symlink_artifact(exec_path: &str) -> ActionInputRef {
    ActionInputRef::new(TestInput {
        exec_path: PathFragment::create(exec_path),
        symlink: true,
    })
}

/// `new SpawnBuilder().withOutputs(outputs...).build()`.
fn spawn_with_outputs(outputs: &[&str]) -> SimpleSpawn {
    SimpleSpawn::new_simple(
        Arc::new(FakeOwner::new("Mnemonic", Some("progress message"), None)),
        Vec::new(),
        IndexMap::new(),
        IndexMap::new(),
        NestedSetBuilder::empty_set(Order::STABLE_ORDER),
        outputs
            .iter()
            .map(|o| ActionInputRef::new(BasicActionInput::from_path(o)))
            .collect(),
        Arc::new(ResourceSet::zero()),
    )
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:124 SandboxHelpersTest.processInputFiles_materializesParamFile
#[test]
fn process_input_files_materializes_param_file() {
    let f = Fixture::new();
    let param_file = param_file("paramFile", &["-a", "-b"]);

    let inputs =
        sandbox_helpers::process_input_files(&input_map(&[param_file]), &f.exec_root).unwrap();

    let expected: IndexMap<PathFragment, Option<Path>> = [(
        PathFragment::create("paramFile"),
        Some(f.exec_root.get_child("paramFile")),
    )]
    .into_iter()
    .collect();
    assert_eq!(inputs.get_files(), &expected);
    assert!(inputs.get_symlinks().is_empty());
    assert_eq!(
        read_lines(&f.exec_root.get_child("paramFile")),
        vec!["-a", "-b"]
    );
    assert!(f.exec_root.get_child("paramFile").is_executable().unwrap());
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:143 SandboxHelpersTest.processInputFiles_materializesBinToolsFile
#[test]
fn process_input_files_materializes_bin_tools_file() {
    let f = Fixture::new();
    let tool = ActionInputRef::new(PathActionInput::new(
        f.file("tool", &["#!/bin/bash", "echo hello"]),
        PathFragment::create("_bin/say_hello"),
    ));

    let inputs = sandbox_helpers::process_input_files(&input_map(&[tool]), &f.exec_root).unwrap();

    let expected: IndexMap<PathFragment, Option<Path>> = [(
        PathFragment::create("_bin/say_hello"),
        Some(f.exec_root.get_relative_str("_bin/say_hello")),
    )]
    .into_iter()
    .collect();
    assert_eq!(inputs.get_files(), &expected);
    assert!(inputs.get_symlinks().is_empty());
    assert_eq!(
        read_lines(&f.exec_root.get_relative_str("_bin/say_hello")),
        vec!["#!/bin/bash", "echo hello"]
    );
    assert!(
        f.exec_root
            .get_relative_str("_bin/say_hello")
            .is_executable()
            .unwrap()
    );
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:162 SandboxHelpersTest.processInputFiles_omitsInputsNestedUnderDirectoryInput
#[test]
fn process_input_files_omits_inputs_nested_under_directory_input() {
    let f = Fixture::new();
    // A directory artifact and inputs nested under it.
    let directory = artifact("out/dir");
    let nested_file = artifact("out/dir/sub/nested");
    let nested_symlink = symlink_artifact("out/dir/link");
    f.exec_root
        .get_relative_str("out/dir")
        .create_directory_and_parents()
        .unwrap();
    f.exec_root
        .get_relative_str("out/dir/link")
        .create_symbolic_link_to_fragment(&PathFragment::create("nested_target"))
        .unwrap();
    let other = artifact("out/other");
    // An input symlink and an input nested under it, which is retained.
    let symlink = symlink_artifact("out/link");
    let file_under_symlink = artifact("out/link/file");
    f.exec_root
        .get_relative_str("out/link")
        .create_symbolic_link_to_fragment(&PathFragment::create("target"))
        .unwrap();

    let inputs = sandbox_helpers::process_input_files(
        &input_map(&[
            nested_file,
            directory.clone(),
            other.clone(),
            file_under_symlink.clone(),
            nested_symlink,
            symlink.clone(),
        ]),
        &f.exec_root,
    )
    .unwrap();

    let mut files: Vec<(PathFragment, Option<Path>)> = inputs
        .get_files()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected = vec![
        (
            directory.get_exec_path().clone(),
            Some(f.exec_root.get_relative(directory.get_exec_path())),
        ),
        (
            other.get_exec_path().clone(),
            Some(f.exec_root.get_relative(other.get_exec_path())),
        ),
        (
            file_under_symlink.get_exec_path().clone(),
            Some(f.exec_root.get_relative(file_under_symlink.get_exec_path())),
        ),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(files, expected);
    let symlinks: Vec<(PathFragment, PathFragment)> = inputs
        .get_symlinks()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(
        symlinks,
        vec![(
            symlink.get_exec_path().clone(),
            PathFragment::create("target")
        )]
    );
}

/// A counting semaphore (`java.util.concurrent.Semaphore`).
struct Semaphore {
    permits: Mutex<i32>,
    cv: Condvar,
}

impl Semaphore {
    fn new(permits: i32) -> Semaphore {
        Semaphore {
            permits: Mutex::new(permits),
            cv: Condvar::new(),
        }
    }
    fn acquire(&self) {
        let mut p = self.permits.lock().unwrap();
        while *p <= 0 {
            p = self.cv.wait(p).unwrap();
        }
        *p -= 1;
    }
    fn release(&self) {
        *self.permits.lock().unwrap() += 1;
        self.cv.notify_one();
    }
}

/// Test simulating a scenario when 2 parallel writes of the same virtual input both complete
/// write of the temp file and then proceed with post-processing steps one-by-one.
// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:198 SandboxHelpersTest.sandboxInputMaterializeVirtualInput_parallelWritesForSameInput_writesCorrectFile
#[test]
fn sandbox_input_materialize_virtual_input_parallel_writes_for_same_input_writes_correct_file() {
    let f = Fixture::new();
    let input = ActionInputRef::new(BasicVirtualActionInput::new(
        PathFragment::create("file"),
        b"hello".to_vec(),
    ));
    let both_wrote_temp_file = Arc::new(Barrier::new(2));
    let finish_processing_semaphore = Arc::new(Semaphore::new(1));
    {
        let barrier = both_wrote_temp_file.clone();
        let semaphore = finish_processing_semaphore.clone();
        *f.hook_fs.set_executable_hook.lock().unwrap() = Some(Arc::new(move || {
            barrier.wait();
            semaphore.acquire();
        }));
    }
    let custom_exec_root = f.root.get_relative_str("custom_execroot");
    custom_exec_root.create_directory_and_parents().unwrap();

    let thread = {
        let input = input.clone();
        let exec_root = custom_exec_root.clone();
        let semaphore = finish_processing_semaphore.clone();
        std::thread::spawn(move || {
            sandbox_helpers::process_input_files(&input_map(&[input]), &exec_root).unwrap();
            semaphore.release();
        })
    };
    sandbox_helpers::process_input_files(&input_map(&[input]), &custom_exec_root).unwrap();
    finish_processing_semaphore.release();
    thread.join().unwrap();
    *f.hook_fs.set_executable_hook.lock().unwrap() = None;

    assert_eq!(
        custom_exec_root.readdir(Symlinks::Nofollow).unwrap(),
        vec![Dirent::new("file", DirentType::File)]
    );
    let output_file = custom_exec_root.get_child("file");
    assert_eq!(read_lines(&output_file), vec!["hello"]);
    assert!(output_file.is_executable().unwrap());
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:250 SandboxHelpersTest.atomicallyWriteVirtualInput_writesParamFile
#[test]
fn atomically_write_virtual_input_writes_param_file() {
    let f = Fixture::new();
    let param_file = param_file("paramFile", &["-a", "-b"]);
    let outputs = f.root.get_relative_str("outputs");

    param_file
        .as_virtual_action_input()
        .unwrap()
        .atomically_write_relative_to(&outputs)
        .unwrap();

    assert_eq!(
        outputs.readdir(Symlinks::Nofollow).unwrap(),
        vec![Dirent::new("paramFile", DirentType::File)]
    );
    let output_file = outputs.get_relative_str("paramFile");
    assert_eq!(read_lines(&output_file), vec!["-a", "-b"]);
    assert!(output_file.is_executable().unwrap());
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:267 SandboxHelpersTest.atomicallyWriteVirtualInput_writesBinToolsFile
#[test]
fn atomically_write_virtual_input_writes_bin_tools_file() {
    let f = Fixture::new();
    let tool = PathActionInput::new(
        f.file("tool", &["tool_code"]),
        PathFragment::create("tools/tool"),
    );
    let outputs = f.root.get_relative_str("outputs");

    tool.atomically_write_relative_to(&outputs).unwrap();

    assert_eq!(
        outputs.readdir(Symlinks::Nofollow).unwrap(),
        vec![Dirent::new("tools", DirentType::Directory)]
    );
    let output_file = outputs.get_relative_str("tools/tool");
    assert_eq!(read_lines(&output_file), vec!["tool_code"]);
    assert!(output_file.is_executable().unwrap());
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:282 SandboxHelpersTest.cleanExisting_updatesDirs
#[test]
fn clean_existing_updates_dirs() {
    let f = Fixture::new();
    let input_txt = f.root.get_relative_str("hello.txt");
    let root_dir = f.exec_root.get_parent_directory().unwrap();
    let input1 = PathFragment::create("existing/directory/with/input1.txt");
    let input2 = PathFragment::create("partial/directory/input2.txt");
    let input3 = PathFragment::create("new/directory/input3.txt");
    let inputs = SandboxInputs::new(
        [
            (input1.clone(), Some(input_txt.clone())),
            (input2.clone(), Some(input_txt.clone())),
            (input3.clone(), Some(input_txt.clone())),
        ]
        .into_iter()
        .collect(),
        IndexMap::new(),
        IndexMap::new(),
    );
    let mut inputs_to_create: IndexSet<PathFragment> = IndexSet::new();
    let mut dirs_to_create: IndexSet<PathFragment> = IndexSet::new();
    let input_files: Vec<PathFragment> = inputs
        .get_files()
        .keys()
        .chain(inputs.get_symlinks().keys())
        .cloned()
        .collect();
    sandbox_helpers::populate_inputs_and_dirs_to_create(
        &IndexSet::<PathFragment>::new(),
        &mut inputs_to_create,
        &mut dirs_to_create,
        &input_files,
        &SandboxOutputs::create_from_sets([PathFragment::create("out/dir/output.txt")], []),
    );

    let input_dir1 = input1.get_parent_directory().unwrap();
    let input_dir2 = input2.get_parent_directory().unwrap();
    let input_dir3 = input3.get_parent_directory().unwrap();
    let output_dir = PathFragment::create("out/dir");
    assert_eq!(
        hs(dirs_to_create.iter()),
        hs([&input_dir1, &input_dir2, &input_dir3, &output_dir])
    );
    assert_eq!(hs(inputs_to_create.iter()), hs([&input1, &input2, &input3]));

    // inputdir1 exists fully
    f.exec_root
        .get_relative(&input_dir1)
        .create_directory_and_parents()
        .unwrap();
    // inputdir2 exists partially, should be kept nonetheless.
    f.exec_root
        .get_relative(&input_dir2)
        .get_parent_directory()
        .unwrap()
        .get_relative_str("doomedSubdir")
        .create_directory_and_parents()
        .unwrap();
    // inputDir3 just doesn't exist
    // outputDir only exists partially
    f.exec_root
        .get_relative(&output_dir)
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    f.exec_root
        .get_relative_str("justSomeDir/thatIsDoomed")
        .create_directory_and_parents()
        .unwrap();
    // `thiswillbeafile/output` simulates a directory that was in the stashed dir but whose same
    // path is used later for a regular file.
    f.exec_root
        .get_relative_str("thiswillbeafile/output")
        .create_directory_and_parents()
        .unwrap();
    f.file("execroot/thiswillbeafile/output/file1", &[]);
    dirs_to_create.insert(PathFragment::create("thiswillbeafile"));
    let input4 = PathFragment::create("thiswillbeafile/output");
    let inputs2 = SandboxInputs::new(
        [
            (input1.clone(), Some(input_txt.clone())),
            (input2.clone(), Some(input_txt.clone())),
            (input3.clone(), Some(input_txt.clone())),
            (input4.clone(), Some(input_txt.clone())),
        ]
        .into_iter()
        .collect(),
        IndexMap::new(),
        IndexMap::new(),
    );
    sandbox_helpers::clean_existing(
        &root_dir,
        &inputs2,
        &mut inputs_to_create,
        &mut dirs_to_create,
        &f.exec_root,
        Some(&f.tree_deleter),
    )
    .unwrap();
    assert_eq!(
        hs(dirs_to_create.iter()),
        hs([&input_dir2, &input_dir3, &output_dir])
    );
    assert!(
        f.exec_root
            .get_relative_str("existing/directory/with")
            .exists()
    );
    assert!(f.exec_root.get_relative_str("partial").exists());
    assert!(
        !f.exec_root
            .get_relative_str("partial/doomedSubdir")
            .exists()
    );
    assert!(!f.exec_root.get_relative_str("partial/directory").exists());
    assert!(
        !f.exec_root
            .get_relative_str("justSomeDir/thatIsDoomed")
            .exists()
    );
    assert!(f.exec_root.get_relative_str("out").exists());
    assert!(!f.exec_root.get_relative_str("out/dir").exists());
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:347 SandboxHelpersTest.createContentMap_withOnlyEmptyInput_tracksContainingDirectories
#[test]
fn create_content_map_with_only_empty_input_tracks_containing_directories() {
    let f = Fixture::new();
    let empty_input = PathFragment::create("api/__init__.py");
    let inputs = SandboxInputs::new(
        [(empty_input, None)].into_iter().collect(),
        IndexMap::new(),
        IndexMap::new(),
    );

    let sandbox_contents: SandboxContents = sandbox_helpers::create_content_map(
        &f.exec_root,
        &inputs,
        &SandboxOutputs::get_empty_instance(),
    );

    let work_dir_contents = sandbox_contents
        .dir_map()
        .get(f.exec_root.get_base_name())
        .expect("workDirContents");
    let api_contents = work_dir_contents.dir_map().get("api").expect("apiContents");
    assert_eq!(api_contents.file_map().get("__init__.py"), Some(&None));
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:364 SandboxHelpersTest.updateContentMap_preservesEmptyInputInUpdatedDirectory
#[test]
fn update_content_map_preserves_empty_input_in_updated_directory() {
    // PORT: Java advances a ManualClock by 1 ms; the real clock is used here, with a sleep long
    // enough for the file system's coarse timestamps to move past `timestamp`.
    let f = Fixture::new();
    let work_dir = f.root.get_relative_str("execroot");
    let empty_file = f.file("execroot/api/__init__.py", &[]);
    let empty_input = PathFragment::create("api/__init__.py");
    let inputs = SandboxInputs::new(
        [(empty_input, None)].into_iter().collect(),
        IndexMap::new(),
        IndexMap::new(),
    );
    let mut contents = sandbox_helpers::create_content_map(
        &work_dir,
        &inputs,
        &SandboxOutputs::get_empty_instance(),
    );
    std::thread::sleep(std::time::Duration::from_millis(50));
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    std::thread::sleep(std::time::Duration::from_millis(50));
    let unexpected_file = f.file("execroot/api/unexpected", &["unexpected"]);
    sandbox_helpers::update_content_map(
        &work_dir.get_parent_directory().unwrap(),
        timestamp,
        &mut contents,
    )
    .unwrap();

    assert!(empty_file.is_file());
    assert!(!unexpected_file.exists());
    assert_eq!(
        contents.dir_map()["execroot"].dir_map()["api"]
            .file_map()
            .get("__init__.py"),
        Some(&None)
    );
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:388 SandboxHelpersTest.cleanExisting_withInMemoryContents_tracksEmptyInputs
fn clean_existing_with_in_memory_contents_tracks_empty_inputs(keep_empty_input: bool) {
    let f = Fixture::new();
    let empty_input = PathFragment::create("api/__init__.py");
    let shared_input = PathFragment::create("api/shared.py");
    let shared_source = f.file("inputs/shared.py", &["shared"]);
    let empty_file = f.file("execroot/api/__init__.py", &[]);
    f.exec_root
        .get_relative(&shared_input)
        .create_symbolic_link_to_fragment(shared_source.as_fragment())
        .unwrap();

    let previous_files: IndexMap<PathFragment, Option<Path>> = [
        (empty_input.clone(), None),
        (shared_input.clone(), Some(shared_source.clone())),
    ]
    .into_iter()
    .collect();
    let previous_inputs =
        SandboxInputs::new(previous_files.clone(), IndexMap::new(), IndexMap::new());
    let sandbox_contents = sandbox_helpers::create_content_map(
        &f.exec_root,
        &previous_inputs,
        &SandboxOutputs::get_empty_instance(),
    );

    let mut current_files = previous_files.clone();
    if !keep_empty_input {
        current_files.shift_remove(&empty_input);
    }
    let current_inputs =
        SandboxInputs::new(current_files.clone(), IndexMap::new(), IndexMap::new());
    let mut inputs_to_create: IndexSet<PathFragment> = IndexSet::new();
    let mut dirs_to_create: IndexSet<PathFragment> = IndexSet::new();
    sandbox_helpers::populate_inputs_and_dirs_to_create(
        &IndexSet::<PathFragment>::new(),
        &mut inputs_to_create,
        &mut dirs_to_create,
        current_files.keys(),
        &SandboxOutputs::get_empty_instance(),
    );

    sandbox_helpers::clean_existing_with_contents(
        &f.exec_root.get_parent_directory().unwrap(),
        &current_inputs,
        &mut inputs_to_create,
        &mut dirs_to_create,
        &f.exec_root,
        Some(&f.tree_deleter),
        Some(&sandbox_contents),
    )
    .unwrap();

    assert_eq!(empty_file.exists(), keep_empty_input);
    assert!(inputs_to_create.is_empty());
}

#[test]
fn clean_existing_with_in_memory_contents_tracks_empty_inputs_keep_empty_input_true() {
    clean_existing_with_in_memory_contents_tracks_empty_inputs(true);
}

#[test]
fn clean_existing_with_in_memory_contents_tracks_empty_inputs_keep_empty_input_false() {
    clean_existing_with_in_memory_contents_tracks_empty_inputs(false);
}

/// A `PathMapper` given as a lambda in the Java test.
struct FnPathMapper(fn(&PathFragment) -> PathFragment);

impl blaze_actions::actions::path_mapper::PathMapper for FnPathMapper {
    fn map(&self, exec_path: &PathFragment) -> PathFragment {
        (self.0)(exec_path)
    }
}

/// `execPath -> PathFragment.create(execPath.getPathString().replace("config/", ""))`.
fn strip_config_path_mapper() -> PathMapper {
    PathMapper::of(Arc::new(FnPathMapper(|exec_path| {
        PathFragment::create(&exec_path.get_path_string().replace("config/", ""))
    })))
}

/// `new SpawnBuilder().withOutputs(outputs...).setPathMapper(pathMapper).build()`.
fn spawn_with_outputs_and_path_mapper(
    outputs: Vec<ActionInputRef>,
    path_mapper: PathMapper,
) -> SimpleSpawn {
    SimpleSpawn::new(
        Arc::new(FakeOwner::new("Mnemonic", Some("progress message"), None)),
        Vec::new(),
        IndexMap::new(),
        IndexMap::new(),
        NestedSetBuilder::empty_set(Order::STABLE_ORDER),
        NestedSetBuilder::empty_set(Order::STABLE_ORDER),
        outputs,
        None,
        Arc::new(ResourceSet::zero()),
        path_mapper,
    )
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:434 SandboxHelpersTest.populateInputsAndDirsToCreate_createsMappedDirectories
#[test]
fn populate_inputs_and_dirs_to_create_creates_mapped_directories() {
    let f = Fixture::new();
    let output_root = ArtifactRoot::as_derived_root(&f.exec_root, RootType::OUTPUT, &["outputs"]);
    // `ActionsTestUtil.createArtifact(outputRoot, "bin/config/dir/file")`.
    let output_file = BlazeArtifact::create_derived_artifact(
        output_root.clone(),
        output_root
            .get_exec_path()
            .get_relative_str("bin/config/dir/file"),
        ActionLookupKeyRef::new(NullArtifactOwner),
    );
    // `ActionsTestUtil.createTreeArtifactWithGeneratingAction(outputRoot, "bin/config/other_dir/subdir")`.
    let output_dir = BlazeArtifact::create_special_artifact(
        output_root.clone(),
        output_root
            .get_exec_path()
            .get_relative_str("bin/config/other_dir/subdir"),
        ActionLookupKeyRef::new(NullArtifactOwner),
        SpecialArtifactType::TREE,
    );
    output_dir.set_generating_action_key(ActionLookupData::create(
        ActionLookupKeyRef::new(NullArtifactOwner),
        0,
    ));
    let spawn = spawn_with_outputs_and_path_mapper(
        vec![artifact_input(&output_file), artifact_input(&output_dir)],
        strip_config_path_mapper(),
    );
    let writable_dirs: IndexSet<PathFragment> = IndexSet::new();
    let mut inputs_to_create: IndexSet<PathFragment> = IndexSet::new();
    let mut dirs_to_create: IndexSet<PathFragment> = IndexSet::new();

    sandbox_helpers::populate_inputs_and_dirs_to_create(
        &writable_dirs,
        &mut inputs_to_create,
        &mut dirs_to_create,
        std::iter::empty::<&PathFragment>(),
        &sandbox_helpers::get_outputs(&spawn),
    );

    assert!(writable_dirs.is_empty());
    assert!(inputs_to_create.is_empty());
    assert_eq!(
        hs(&dirs_to_create),
        hs(&[
            PathFragment::create("outputs/bin/dir"),
            PathFragment::create("outputs/bin/other_dir/subdir"),
        ])
    );
    assert_eq!(dirs_to_create.len(), 2);
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:465 SandboxHelpersTest.moveOutputs_movesFile
fn move_outputs_moves_file(force_copy: bool) {
    let f = Fixture::new();
    if force_copy {
        f.forbid_rename_to();
    }

    let sandbox_file = f.sandbox_root.get_relative_str("output");
    write_content(&sandbox_file, "hello");

    let spawn = spawn_with_outputs(&["output"]);
    sandbox_helpers::move_outputs(
        &sandbox_helpers::get_outputs(&spawn),
        &f.sandbox_root,
        &f.exec_root,
    )
    .unwrap();

    let real_file = f.exec_root.get_relative_str("output");
    assert!(real_file.is_file());
    assert_eq!(read_content(&real_file), "hello");
}

#[test]
fn move_outputs_moves_file_force_copy_false() {
    move_outputs_moves_file(false);
}

#[test]
fn move_outputs_moves_file_force_copy_true() {
    move_outputs_moves_file(true);
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:482 SandboxHelpersTest.moveOutputs_movesSymlink
fn move_outputs_moves_symlink(force_copy: bool) {
    let f = Fixture::new();
    if force_copy {
        f.forbid_rename_to();
    }

    let sandbox_symlink = f.sandbox_root.get_relative_str("output");
    sandbox_symlink
        .create_symbolic_link_to_fragment(&PathFragment::create("target"))
        .unwrap();

    let spawn = spawn_with_outputs(&["output"]);
    sandbox_helpers::move_outputs(
        &sandbox_helpers::get_outputs(&spawn),
        &f.sandbox_root,
        &f.exec_root,
    )
    .unwrap();

    let real_symlink = f.exec_root.get_relative_str("output");
    assert!(real_symlink.is_symbolic_link());
    assert_eq!(
        real_symlink.read_symbolic_link().unwrap(),
        PathFragment::create("target")
    );
}

#[test]
fn move_outputs_moves_symlink_force_copy_false() {
    move_outputs_moves_symlink(false);
}

#[test]
fn move_outputs_moves_symlink_force_copy_true() {
    move_outputs_moves_symlink(true);
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:499 SandboxHelpersTest.moveOutputs_movesDirectory
fn move_outputs_moves_directory(force_copy: bool) {
    let f = Fixture::new();
    if force_copy {
        f.forbid_rename_to();
    }

    let sandbox_dir = f.sandbox_root.get_relative_str("output");
    sandbox_dir.create_directory_and_parents().unwrap();
    write_content(&sandbox_dir.get_relative_str("file"), "hello");
    sandbox_dir
        .get_relative_str("symlink")
        .create_symbolic_link_to_fragment(&PathFragment::create("target"))
        .unwrap();
    sandbox_dir
        .get_relative_str("subdir")
        .create_directory_and_parents()
        .unwrap();

    let spawn = spawn_with_outputs(&["output"]);
    sandbox_helpers::move_outputs(
        &sandbox_helpers::get_outputs(&spawn),
        &f.sandbox_root,
        &f.exec_root,
    )
    .unwrap();

    let real_dir = f.exec_root.get_relative_str("output");
    assert!(real_dir.is_directory());
    assert!(real_dir.get_relative_str("file").is_file());
    assert_eq!(read_content(&real_dir.get_relative_str("file")), "hello");
    assert!(real_dir.get_relative_str("symlink").is_symbolic_link());
    assert_eq!(
        real_dir
            .get_relative_str("symlink")
            .read_symbolic_link()
            .unwrap(),
        PathFragment::create("target")
    );
    assert!(real_dir.get_relative_str("subdir").is_directory());
}

#[test]
fn move_outputs_moves_directory_force_copy_false() {
    move_outputs_moves_directory(false);
}

#[test]
fn move_outputs_moves_directory_force_copy_true() {
    move_outputs_moves_directory(true);
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:524 SandboxHelpersTest.moveOutputs_ignoresMissing
fn move_outputs_ignores_missing(force_copy: bool) {
    let f = Fixture::new();
    if force_copy {
        f.forbid_rename_to();
    }

    let spawn = spawn_with_outputs(&["output"]);
    sandbox_helpers::move_outputs(
        &sandbox_helpers::get_outputs(&spawn),
        &f.sandbox_root,
        &f.exec_root,
    )
    .unwrap();

    assert!(!f.exec_root.get_relative_str("output").exists());
}

#[test]
fn move_outputs_ignores_missing_force_copy_false() {
    move_outputs_ignores_missing(false);
}

#[test]
fn move_outputs_ignores_missing_force_copy_true() {
    move_outputs_ignores_missing(true);
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:536 SandboxHelpersTest.moveOutputs_fixesPermissionsOnFileWhenCopying
#[test]
fn move_outputs_fixes_permissions_on_file_when_copying() {
    let f = Fixture::new();
    f.forbid_rename_to();

    let sandbox_file = f.sandbox_root.get_relative_str("output");
    write_content(&sandbox_file, "hello");
    sandbox_file.chmod(0).unwrap();

    let spawn = spawn_with_outputs(&["output"]);
    sandbox_helpers::move_outputs(
        &sandbox_helpers::get_outputs(&spawn),
        &f.sandbox_root,
        &f.exec_root,
    )
    .unwrap();

    let real_file = f.exec_root.get_relative_str("output");
    assert!(real_file.is_file());
    assert_eq!(read_content(&real_file), "hello");
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:552 SandboxHelpersTest.moveOutputs_fixesPermissionsOnDirectoryWhenCopying
#[test]
fn move_outputs_fixes_permissions_on_directory_when_copying() {
    let f = Fixture::new();
    f.forbid_rename_to();

    let sandbox_dir = f.sandbox_root.get_relative_str("output");
    sandbox_dir.create_directory_and_parents().unwrap();
    write_content(&sandbox_dir.get_relative_str("file"), "hello");
    sandbox_dir.chmod(0).unwrap();

    let spawn = spawn_with_outputs(&["output"]);
    sandbox_helpers::move_outputs(
        &sandbox_helpers::get_outputs(&spawn),
        &f.sandbox_root,
        &f.exec_root,
    )
    .unwrap();

    let real_dir = f.exec_root.get_relative_str("output");
    assert!(real_dir.is_directory());
    assert!(real_dir.get_relative_str("file").is_file());
    assert_eq!(read_content(&real_dir.get_relative_str("file")), "hello");
}

// Java: com/google/devtools/build/lib/sandbox/SandboxHelpersTest.java:570 SandboxHelpersTest.moveOutputs_mappedPathMovedToUnmappedPath
fn move_outputs_mapped_path_moved_to_unmapped_path(force_copy: bool) {
    let f = Fixture::new();
    if force_copy {
        f.forbid_rename_to();
    }

    let unmapped_output_path = PathFragment::create("bin/config/output");
    let spawn = spawn_with_outputs_and_path_mapper(
        vec![ActionInputRef::new(BasicActionInput::from_path(
            unmapped_output_path.get_path_string(),
        ))],
        strip_config_path_mapper(),
    );
    let mapped_output_path = PathFragment::create("bin/output");
    f.sandbox_root
        .get_relative(&mapped_output_path)
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    // `FileSystemUtils.writeLinesAs(path, UTF_8, "hello", "pathmapper")`.
    write_content(
        &f.sandbox_root.get_relative(&mapped_output_path),
        "hello\npathmapper\n",
    );

    sandbox_helpers::move_outputs(
        &sandbox_helpers::get_outputs(&spawn),
        &f.sandbox_root,
        &f.exec_root,
    )
    .unwrap();

    assert_eq!(
        read_lines(
            &f.exec_root
                .get_relative_str(unmapped_output_path.get_path_string())
        ),
        vec!["hello".to_string(), "pathmapper".to_string()]
    );
}

#[test]
fn move_outputs_mapped_path_moved_to_unmapped_path_force_copy_false() {
    move_outputs_mapped_path_moved_to_unmapped_path(false);
}

#[test]
fn move_outputs_mapped_path_moved_to_unmapped_path_force_copy_true() {
    move_outputs_mapped_path_moved_to_unmapped_path(true);
}
