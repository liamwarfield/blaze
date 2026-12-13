//! Port of FileFunctionTest (the parts that do not need incremental re-evaluation or Java's
//! in-memory file system with injected failures).
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/FileFunctionTest.java. Java runs on
//! an in-memory file system rooted at `/root`; Blaze runs on a scratch directory of the real file
//! system (`pkgRoot` = the scratch workspace).

use std::collections::HashSet;
use std::sync::Arc;

use blaze_events::StoredEventHandler;
use blaze_skyframe::{Key, SkyKey};
use blaze_vfs::{FileSystemExt, Path, PathFragment, Root, RootedPath};

use crate::actions::FileValue;
use crate::file::FileKey;
use crate::file_state::FileStateKey;
use crate::io::{IOException, IOExceptionKind};
use crate::test_util::{FakeRepos, TestSetup, evaluate};

struct Fixture {
    setup: TestSetup,
    pkg_root: Root,
    output_base_root: Root,
}

impl Fixture {
    // Java: FileFunctionTest.createFsAndRoot
    fn new() -> Fixture {
        Fixture::with_scratch(crate::test_util::Scratch::new())
    }

    /// Java `createFsAndRoot(fs)` with the test's own file system (see
    /// `Scratch::with_file_system`).
    fn with_scratch(scratch: crate::test_util::Scratch) -> Fixture {
        let setup = TestSetup::with_scratch(FakeRepos::default(), scratch);
        let pkg_root = Root::from_path(setup.workspace().clone());
        let output_base_root = Root::from_path(setup.config.directories.get_output_base().clone());
        Fixture {
            setup,
            pkg_root,
            output_base_root,
        }
    }

    fn path(&self, root_relative_path: &str) -> Path {
        self.pkg_root
            .get_relative(&PathFragment::create(root_relative_path))
    }

    fn file(&self, file_name: &str) -> Path {
        self.file_with(file_name, "")
    }

    fn file_with(&self, file_name: &str, contents: &str) -> Path {
        let p = self.path(file_name);
        self.setup.scratch.file(p.get_path_string(), contents)
    }

    fn directory(&self, directory_name: &str) -> Path {
        self.setup
            .scratch
            .dir(self.path(directory_name).get_path_string())
    }

    fn symlink(&self, link: &str, target: &str) -> Path {
        self.setup
            .scratch
            .symlink(self.path(link).get_path_string(), target)
    }

    // Java: FileFunctionTest.rootedPath (the package locator's entries, then the output base)
    fn rooted_path(&self, path_string: &str) -> RootedPath {
        let mut roots: Vec<Root> = self
            .setup
            .config
            .pkg_locator
            .read()
            .get_path_entries()
            .to_vec();
        roots.push(self.output_base_root.clone());
        RootedPath::to_rooted_path_maybe_under_root(&self.path(path_string), roots.iter())
    }

    fn sky_key(&self, path_string: &str) -> FileKey {
        FileKey::key(self.rooted_path(path_string))
    }

    fn value_for_rooted_path(&self, rooted_path: RootedPath) -> FileValue {
        let evaluator = self.setup.evaluator();
        let key = FileKey::key(rooted_path);
        let result = evaluate(
            &evaluator,
            vec![SkyKey::new(key.clone())],
            false,
            Arc::new(StoredEventHandler::new()),
        );
        assert!(!result.has_error(), "{:?}", result);
        (*result.get(&key).unwrap()).clone()
    }

    fn value_for_path(&self, path: &Path) -> FileValue {
        self.value_for_rooted_path(RootedPath::to_rooted_path(
            self.pkg_root.clone(),
            &self.pkg_root.relativize(path),
        ))
    }

    fn value_for_path_outside_pkg_root(&self, path: &Path) -> FileValue {
        let root = self.setup.scratch.fs.absolute_root();
        self.value_for_rooted_path(RootedPath::to_rooted_path(
            root.clone(),
            &root.relativize(path),
        ))
    }

    // Java: FileFunctionTest.assertNoError
    fn assert_no_error(&self, path_string: &str) {
        let evaluator = self.setup.evaluator();
        let key = self.sky_key(path_string);
        let result = evaluate(
            &evaluator,
            vec![SkyKey::new(key.clone())],
            false,
            Arc::new(StoredEventHandler::new()),
        );
        assert!(
            !result.has_error(),
            "Did not expect error while evaluating {}, got {:?}",
            path_string,
            result
        );
    }

    // Java: FileFunctionTest.assertError
    fn assert_error(&self, path_string: &str) {
        let evaluator = self.setup.evaluator();
        let key = self.sky_key(path_string);
        let result = evaluate(
            &evaluator,
            vec![SkyKey::new(key.clone())],
            false,
            Arc::new(StoredEventHandler::new()),
        );
        assert!(
            result.has_error(),
            "Expected error while evaluating {}, got {:?}",
            path_string,
            result
        );
        let error = result.get_first_error().unwrap();
        assert!(!error.get_cycle_info().is_empty() || error.get_exception().is_some());
    }

    // Java: FileFunctionTest.checkRealPath
    fn check_real_path(&self, path_string: &str) {
        let real_path = self.path(path_string).resolve_symbolic_links().unwrap();
        self.assert_real_path(path_string, self.pkg_root.relativize(&real_path).as_ref());
    }

    // Java: FileFunctionTest.assertRealPath
    fn assert_real_path(&self, path_string: &str, expected_real_path_string: &str) {
        let evaluator = self.setup.evaluator();
        let key = self.sky_key(path_string);
        let result = evaluate(
            &evaluator,
            vec![SkyKey::new(key.clone())],
            false,
            Arc::new(StoredEventHandler::new()),
        );
        if result.has_error() {
            panic!("Evaluation error for {:?}: {:?}", key, result);
        }
        let file_value = result.get(&key).unwrap();
        assert_eq!(
            file_value.real_rooted_path(&key.0).as_path().to_string(),
            self.pkg_root
                .get_relative(&PathFragment::create(expected_real_path_string))
                .to_string()
        );
    }
}

#[test]
fn test_file_value_hash_code_and_equals_contract() {
    let f = Fixture::new();
    let path_a = f.file_with("a", "a");
    let path_b = f.file_with("b", "b");
    let path_c = f.symlink("c", "a");
    let path_d = f.directory("d");
    let path_da = f.file_with("d/a", "da");
    let path_e = f.symlink("e", "d");
    let path_f = f.symlink("f", "a");

    let v = |p: &Path| f.value_for_path_outside_pkg_root(p);
    // PORT: Java's symlink targets are root-relative ("a"); the values compare the real paths
    // and link targets, which match here too.
    super::equals_tester(&[
        vec![v(&path_a), v(&path_a)],
        vec![v(&path_b), v(&path_b)],
        // Both 'f' and 'c' are transitively symlinks to 'a', so all of these FileValues ought to
        // be equal.
        vec![v(&path_c), v(&path_c), v(&path_f), v(&path_f)],
        vec![v(&path_d), v(&path_d)],
        vec![v(&path_da), v(&path_da)],
        vec![v(&path_e), v(&path_e)],
    ]);
}

#[test]
fn test_is_directory() {
    let f = Fixture::new();
    assert!(!f.value_for_path(&f.file("a")).is_directory());
    assert!(!f.value_for_path(&f.path("nonexistent")).is_directory());
    assert!(f.value_for_path(&f.directory("dir")).is_directory());

    assert!(!f.value_for_path(&f.symlink("sa", "a")).is_directory());
    assert!(
        !f.value_for_path(&f.symlink("smissing", "missing"))
            .is_directory()
    );
    assert!(f.value_for_path(&f.symlink("sdir", "dir")).is_directory());
    assert!(f.value_for_path(&f.symlink("ssdir", "sdir")).is_directory());
}

#[test]
fn test_is_file() {
    let f = Fixture::new();
    assert!(f.value_for_path(&f.file("a")).is_file());
    assert!(!f.value_for_path(&f.path("nonexistent")).is_file());
    assert!(!f.value_for_path(&f.directory("dir")).is_file());

    assert!(f.value_for_path(&f.symlink("sa", "a")).is_file());
    assert!(
        !f.value_for_path(&f.symlink("smissing", "missing"))
            .is_file()
    );
    assert!(!f.value_for_path(&f.symlink("sdir", "dir")).is_file());
    assert!(f.value_for_path(&f.symlink("ssfile", "sa")).is_file());
}

#[test]
fn test_self_referencing_symlink() {
    let f = Fixture::new();
    f.symlink("a", "a");
    f.assert_error("a");
}

#[test]
fn test_mutually_referencing_symlinks() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.symlink("b", "a");
    f.assert_error("a");
}

#[test]
fn test_recursive_nesting_symlink() {
    let f = Fixture::new();
    f.symlink("a/a", "../a");
    f.file("b");
    f.assert_no_error("a/a/a/a/b");
}

#[test]
fn test_simple_unbounded_ancestor_symlink_expansion_chain_reported() {
    let f = Fixture::new();
    f.symlink("a/a", "../a");
    let v = f.value_for_path(&f.path("a/a"));
    let chain = v.unbounded_ancestor_symlink_expansion_chain().unwrap();
    // Java: containsExactly (any order).
    assert_eq!(chain.len(), 2);
    assert!(chain.contains(&f.rooted_path("a/a")));
    assert!(chain.contains(&f.rooted_path("a")));
}

#[test]
fn test_traverse_into_virtual_non_directory() {
    let f = Fixture::new();
    f.file("dir/a");
    f.symlink("vdir", "dir");
    // The following evaluation should not throw IOExceptions.
    f.assert_no_error("vdir/a/aa/aaa");
}

#[test]
fn test_file_creation() {
    let f = Fixture::new();
    let a = f.value_for_path(&f.path("file"));
    let p = f.file("file");
    let b = f.value_for_path(&p);
    assert_ne!(a, b);
}

#[test]
fn test_real_path() {
    let f = Fixture::new();
    f.file("file");
    f.directory("directory");
    f.file("directory/file");
    f.symlink("directory/link", "file");
    f.symlink("directory/doublelink", "link");
    f.symlink("directory/parentlink", "../file");
    f.symlink("directory/doubleparentlink", "../link");
    f.symlink("link", "file");
    f.symlink("deadlink", "missing_file");
    f.symlink("dirlink", "directory");
    f.symlink("doublelink", "link");
    f.symlink("doubledirlink", "dirlink");

    f.check_real_path("file");
    f.check_real_path("link");
    f.check_real_path("doublelink");

    for dir in ["directory", "dirlink", "doubledirlink"] {
        f.check_real_path(dir);
        f.check_real_path(&format!("{}/file", dir));
        f.check_real_path(&format!("{}/link", dir));
        f.check_real_path(&format!("{}/doublelink", dir));
        f.check_real_path(&format!("{}/parentlink", dir));
    }

    f.assert_real_path("missing", "missing");
    f.assert_real_path("deadlink", "missing_file");
}

#[test]
fn test_real_path_relative_symlink() {
    let f = Fixture::new();
    f.directory("dir");
    f.symlink("dir/link", "../dir2");
    f.directory("dir2");
    f.symlink("dir2/filelink", "../dest");
    f.file("dest");

    f.check_real_path("dir/link/filelink");
}

// Java: FileFunctionTest.runTestSymlinkCycle
fn run_test_symlink_cycle(ancestor_cycle: bool, start_in_cycle: bool) {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.symlink("b", "c");
    f.symlink("c", "d");
    f.symlink("d", "e");
    f.symlink("e", "c");
    let rp = |s: &str| f.rooted_path(s);
    // We build multiple keys at once to make sure the cycle is reported exactly once.
    let start_to_cycle = |start: &RootedPath| -> Vec<RootedPath> {
        let s = start.get_root_relative_path().get_path_string().to_owned();
        if s.starts_with('d') {
            vec![rp("d"), rp("e"), rp("c")]
        } else if s.starts_with('e') {
            vec![rp("e"), rp("c"), rp("d")]
        } else {
            vec![rp("c"), rp("d"), rp("e")]
        }
    };
    let start_to_path_to_cycle = |start: &RootedPath| -> Vec<RootedPath> {
        let s = start.get_root_relative_path().get_path_string().to_owned();
        if s.starts_with('a') {
            vec![rp("a"), rp("b")]
        } else if s.starts_with('b') {
            vec![rp("b")]
        } else {
            vec![]
        }
    };
    let keys: Vec<FileKey> = if ancestor_cycle && start_in_cycle {
        vec![
            f.sky_key("d/some/descendant"),
            f.sky_key("e/some/descendant"),
        ]
    } else if ancestor_cycle {
        vec![
            f.sky_key("a/some/descendant"),
            f.sky_key("b/some/descendant"),
        ]
    } else if start_in_cycle {
        vec![f.sky_key("d"), f.sky_key("e")]
    } else {
        vec![f.sky_key("a"), f.sky_key("b")]
    };
    let event_handler = Arc::new(StoredEventHandler::new());
    let evaluator = f.setup.evaluator();
    let result = evaluate(
        &evaluator,
        keys.iter().cloned().map(SkyKey::new).collect(),
        true,
        event_handler.clone(),
    );
    assert!(result.has_error());
    for key in &keys {
        let error_info = result.get_error(&SkyKey::new(key.clone())).unwrap();
        // FileFunction detects symlink cycles explicitly.
        assert!(error_info.get_cycle_info().is_empty());
        let fsce = error_info.exception_as::<IOException>().unwrap();
        let IOExceptionKind::FileSymlinkCycle {
            path_to_cycle,
            cycle,
        } = fsce.kind()
        else {
            panic!("not a FileSymlinkCycleException: {:?}", fsce);
        };
        let start = &key.0;
        assert_eq!(*path_to_cycle, start_to_path_to_cycle(start));
        assert_eq!(*cycle, start_to_cycle(start));
    }
    // Check that the unique cycle was reported exactly once.
    let events = event_handler.get_events();
    assert_eq!(events.len(), 1);
    assert!(
        events[0]
            .get_message()
            .contains("circular symlinks detected")
    );
}

#[test]
fn test_symlink_cycle_ancestor_cycle_start_in_cycle() {
    run_test_symlink_cycle(true, true);
}

#[test]
fn test_symlink_cycle_ancestor_cycle_start_out_of_cycle() {
    run_test_symlink_cycle(true, false);
}

#[test]
fn test_symlink_cycle_regular_cycle_start_in_cycle() {
    run_test_symlink_cycle(false, true);
}

#[test]
fn test_symlink_cycle_regular_cycle_start_out_of_cycle() {
    run_test_symlink_cycle(false, false);
}

#[test]
fn test_file_state_equality() {
    let f = Fixture::new();
    f.file("a");
    f.symlink("b1", "a");
    f.symlink("b2", "a");
    f.symlink("b3", "zzz");
    f.directory("d1");
    f.directory("d2");
    let k = |s: &str| FileStateKey::key(f.rooted_path(s));
    let names = ["a", "b1", "b2", "b3", "c1", "c2", "d1", "d2"];
    let keys: Vec<FileStateKey> = names.iter().map(|n| k(n)).collect();
    let evaluator = f.setup.evaluator();
    let result = evaluate(
        &evaluator,
        keys.iter().cloned().map(SkyKey::new).collect(),
        false,
        Arc::new(StoredEventHandler::new()),
    );
    let v = |i: usize| (*result.get(&keys[i]).unwrap()).clone();
    super::equals_tester(&[
        vec![v(0)],
        vec![v(1), v(2)],
        vec![v(3)],
        vec![v(4), v(5)],
        vec![v(6), v(7)],
    ]);
}

#[test]
fn test_symlink_to_package_path_boundary() {
    let f = Fixture::new();
    let path = f.path("this/is/a/path");
    f.setup.scratch.symlink(
        path.get_path_string(),
        f.pkg_root.as_path().unwrap().get_path_string(),
    );
    f.assert_no_error("this/is/a/path");
}

// Java: FileFunctionTest.runTestSimpleInfiniteSymlinkExpansion
fn run_test_simple_infinite_symlink_expansion(symlink_to_ancestor: bool, absolute_symlink: bool) {
    let f = Fixture::new();
    let other_path = f.path("other");
    let other_rooted_path = f.rooted_path("other");
    let ancestor_path = f.path("a");
    let ancestor_rooted_path = f.rooted_path("a");
    f.setup.scratch.symlink(
        other_path.get_path_string(),
        ancestor_path.get_path_string(),
    );
    let intermediate_path = f.path("inter");
    let intermediate_rooted_path = f.rooted_path("inter");
    let descendant_path = f.path("a/b/c/d/e");
    let descendant_rooted_path = f.rooted_path("a/b/c/d/e");
    if symlink_to_ancestor {
        f.setup.scratch.symlink(
            descendant_path.get_path_string(),
            intermediate_path.get_path_string(),
        );
        if absolute_symlink {
            f.setup.scratch.symlink(
                intermediate_path.get_path_string(),
                ancestor_path.get_path_string(),
            );
        } else {
            f.setup.scratch.symlink(
                intermediate_path.get_path_string(),
                ancestor_rooted_path
                    .get_root_relative_path()
                    .get_path_string(),
            );
        }
    } else {
        f.setup.scratch.symlink(
            ancestor_path.get_path_string(),
            intermediate_path.get_path_string(),
        );
        if absolute_symlink {
            f.setup.scratch.symlink(
                intermediate_path.get_path_string(),
                descendant_path.get_path_string(),
            );
        } else {
            f.setup.scratch.symlink(
                intermediate_path.get_path_string(),
                descendant_rooted_path
                    .get_root_relative_path()
                    .get_path_string(),
            );
        }
    }
    let event_handler = Arc::new(StoredEventHandler::new());
    let evaluator = f.setup.evaluator();
    let ancestor_path_key = FileKey::key(ancestor_rooted_path.clone());
    let descendant_path_key = FileKey::key(descendant_rooted_path.clone());
    let other_path_key = FileKey::key(other_rooted_path);
    let (keys, error_keys, expected_chain) = if symlink_to_ancestor {
        (
            vec![descendant_path_key.clone(), other_path_key],
            vec![descendant_path_key],
            vec![
                descendant_rooted_path,
                intermediate_rooted_path,
                ancestor_rooted_path,
            ],
        )
    } else {
        let keys = vec![ancestor_path_key, other_path_key];
        (
            keys.clone(),
            keys,
            vec![
                ancestor_rooted_path,
                intermediate_rooted_path,
                descendant_rooted_path,
            ],
        )
    };

    let result = evaluate(
        &evaluator,
        keys.iter().cloned().map(SkyKey::new).collect(),
        true,
        event_handler.clone(),
    );
    if symlink_to_ancestor {
        assert!(!result.has_error(), "{:?}", result);
    } else {
        assert!(result.has_error());
        for key in &error_keys {
            let error_info = result.get_error(&SkyKey::new(key.clone())).unwrap();
            // FileFunction detects infinite symlink expansion explicitly.
            assert!(error_info.get_cycle_info().is_empty());
            let fsiee = error_info.exception_as::<IOException>().unwrap();
            assert!(fsiee.get_message().contains("Infinite symlink expansion"));
            let IOExceptionKind::FileSymlinkInfiniteExpansion { chain, .. } = fsiee.kind() else {
                panic!("not a FileSymlinkInfiniteExpansionException: {:?}", fsiee);
            };
            assert_eq!(*chain, expected_chain);
        }
        // Check that the unique symlink expansion error was reported exactly once.
        let events = event_handler.get_events();
        assert_eq!(events.len(), 1);
        assert!(
            events[0]
                .get_message()
                .contains("infinite symlink expansion detected")
        );
    }
}

#[test]
fn test_infinite_symlink_expansion_absolute_symlink_to_descendant() {
    run_test_simple_infinite_symlink_expansion(false, true);
}

#[test]
fn test_infinite_symlink_expansion_relative_symlink_to_descendant() {
    run_test_simple_infinite_symlink_expansion(false, false);
}

#[test]
fn test_infinite_symlink_expansion_absolute_symlink_to_ancestor() {
    run_test_simple_infinite_symlink_expansion(true, true);
}

#[test]
fn test_infinite_symlink_expansion_relative_symlink_to_ancestor() {
    run_test_simple_infinite_symlink_expansion(true, false);
}

#[test]
fn test_infinite_symlink_expansion_symlink_to_referrer_to_ancestor() {
    let f = Fixture::new();
    f.symlink("d", "a");
    f.directory("a/b");
    f.symlink("a/b/c", "../../d/b");
    f.symlink("e", "a/b/c");
    let f_path = f.symlink("f", "e");

    let rooted_path_f =
        RootedPath::to_rooted_path(f.pkg_root.clone(), &f.pkg_root.relativize(&f_path));
    let key_f = FileKey::key(rooted_path_f);

    let evaluator = f.setup.evaluator();
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key_f.clone())],
        true,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{:?}", result);
    let e = result.get(&key_f).unwrap();
    assert_eq!(
        e.path_to_unbounded_ancestor_symlink_expansion_chain()
            .unwrap(),
        &[f.rooted_path("f"), f.rooted_path("e")]
    );
    assert_eq!(
        e.unbounded_ancestor_symlink_expansion_chain().unwrap(),
        &[
            f.rooted_path("a/b/c"),
            f.rooted_path("d/b"),
            f.rooted_path("a/b")
        ]
    );
}

#[test]
fn test_infinite_symlink_expansion_symlink_to_referrer_to_ancestor_levels_of_directory_symlinks() {
    let f = Fixture::new();
    f.symlink("dir1/a", "../dir2");
    f.symlink("dir2/b", "../dir1");

    let rooted_path_dir1_ab = RootedPath::to_rooted_path(
        f.pkg_root.clone(),
        &f.pkg_root.relativize(&f.path("dir1/a/b")),
    );
    let key_dir1_ab = FileKey::key(rooted_path_dir1_ab);

    let evaluator = f.setup.evaluator();
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key_dir1_ab)],
        true,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{:?}", result);
}

#[test]
fn test_multiple_levels_of_directory_symlinks_clean() {
    let f = Fixture::new();
    f.symlink("a/b/c", "../c");
    let abcd = f.path("a/b/c/d");
    f.symlink("a/c/d", "../d");
    assert!(f.value_for_path(&abcd).is_symlink());
}

#[test]
fn test_child_of_nonexistent_parent() {
    let f = Fixture::new();
    let ancestor = f.directory("this/is/an/ancestor");
    let parent = ancestor.get_child("parent");
    let child = parent.get_child("child");
    assert!(!f.value_for_path(&parent).exists());
    assert!(!f.value_for_path(&child).exists());
}

/// Java `isInstanceOf(DifferentRealPathFileValueWithStoredChain.class)`: the class and its
/// subclasses (the symlink and unbounded-expansion variants).
fn is_instance_of_different_real_path_with_stored_chain(v: &FileValue) -> bool {
    matches!(
        v,
        FileValue::DifferentRealPathWithStoredChain(_)
            | FileValue::DifferentRealPathWithUnboundedAncestorExpansion(_)
            | FileValue::SymlinkWithStoredChain(_)
            | FileValue::SymlinkWithUnboundedAncestorExpansion(_)
    )
}

/// Java `isInstanceOf(DifferentRealPathFileValueWithoutStoredChain.class)`.
fn is_instance_of_different_real_path_without_stored_chain(v: &FileValue) -> bool {
    matches!(
        v,
        FileValue::DifferentRealPathWithoutStoredChain(_) | FileValue::SymlinkWithoutStoredChain(_)
    )
}

#[test]
fn test_logical_chain_during_resolution_directory_simple_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.symlink("b", "c");
    f.directory("c");
    let rooted_path = f.rooted_path("a");
    let file_value = f.value_for_rooted_path(rooted_path.clone());
    assert!(matches!(file_value, FileValue::SymlinkWithStoredChain(_)));
    assert_eq!(
        *file_value.get_unresolved_link_target(),
        PathFragment::create("b")
    );
    assert_eq!(
        file_value.logical_chain_during_resolution(&rooted_path),
        vec![f.rooted_path("a"), f.rooted_path("b"), f.rooted_path("c")]
    );
}

#[test]
fn test_logical_chain_during_resolution_directory_simple_ancestor_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.symlink("b", "c");
    f.directory("c/d");
    let rooted_path = f.rooted_path("a/d");
    let file_value = f.value_for_rooted_path(rooted_path.clone());
    assert!(is_instance_of_different_real_path_with_stored_chain(
        &file_value
    ));
    assert_eq!(
        file_value.real_rooted_path(&rooted_path),
        f.rooted_path("c/d")
    );
    assert_eq!(
        file_value.logical_chain_during_resolution(&rooted_path),
        vec![
            f.rooted_path("a/d"),
            f.rooted_path("b/d"),
            f.rooted_path("c/d")
        ]
    );
}

#[test]
fn test_logical_chain_during_resolution_file_simple_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.symlink("b", "c");
    f.file("c");
    let rooted_path = f.rooted_path("a");
    let file_value = f.value_for_rooted_path(rooted_path.clone());
    assert!(matches!(
        file_value,
        FileValue::SymlinkWithoutStoredChain(_)
    ));
    assert_eq!(
        *file_value.get_unresolved_link_target(),
        PathFragment::create("b")
    );
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        file_value.logical_chain_during_resolution(&rooted_path)
    }));
    assert!(r.is_err(), "expected IllegalStateException");
}

#[test]
fn test_logical_chain_during_resolution_file_simple_ancestor_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.symlink("b", "c");
    f.file("c/d");
    let rooted_path = f.rooted_path("a/d");
    let file_value = f.value_for_rooted_path(rooted_path.clone());
    assert!(is_instance_of_different_real_path_without_stored_chain(
        &file_value
    ));
    assert_eq!(
        file_value.real_rooted_path(&rooted_path),
        f.rooted_path("c/d")
    );
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        file_value.logical_chain_during_resolution(&rooted_path)
    }));
    assert!(r.is_err(), "expected IllegalStateException");
}

#[test]
fn test_logical_chain_during_resolution_complicated() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.symlink("b", "c");
    f.directory("c");
    f.symlink("c/d", "../e/f");
    f.symlink("e", "g");
    f.directory("g");
    f.symlink("g/f", "../h");
    f.directory("h");
    let rooted_path = f.rooted_path("a/d");
    let file_value = f.value_for_rooted_path(rooted_path.clone());
    assert!(is_instance_of_different_real_path_with_stored_chain(
        &file_value
    ));
    assert_eq!(
        file_value.real_rooted_path(&rooted_path),
        f.rooted_path("h")
    );
    assert_eq!(
        file_value.logical_chain_during_resolution(&rooted_path),
        vec![
            f.rooted_path("a/d"),
            f.rooted_path("b/d"),
            f.rooted_path("c/d"),
            f.rooted_path("e/f"),
            f.rooted_path("g/f"),
            f.rooted_path("h"),
        ]
    );
}

#[test]
fn file_key_debug_matches_java_to_string() {
    let f = Fixture::new();
    let key = f.sky_key("a/b");
    assert_eq!(format!("{:?}", key), format!("FILE:[{}]/[a/b]", f.pkg_root));
    assert_eq!(FileKey::FUNCTION.get_name(), "FILE");
}

/// Java `FileFunctionTest.CustomInMemoryFs` reduced to the stubs the tests below set: the fast
/// digest and the stat of a path (by absolute path), through the hooks of a
/// [`blaze_vfs::testing::FaultInjectingFileSystem`].
#[derive(Default)]
struct CustomFs {
    // Java: FileFunctionTest.CustomInMemoryFs.stubFastDigestError
    fast_digest_errors: parking_lot::Mutex<std::collections::HashMap<String, String>>,
    // Java: FileFunctionTest.CustomInMemoryFs.stubStatError
    stat_errors: parking_lot::Mutex<std::collections::HashMap<String, String>>,
}

fn fixture_with_custom_fs() -> (Fixture, Arc<CustomFs>) {
    let fs = Arc::new(CustomFs::default());
    let (digest_fs, stat_fs) = (fs.clone(), fs.clone());
    let scratch = crate::test_util::Scratch::with_file_system(move |delegate| {
        blaze_vfs::testing::FaultInjectingFileSystem::new(
            delegate,
            blaze_vfs::testing::Hooks {
                get_fast_digest: Some(Box::new(move |path| {
                    digest_fs
                        .fast_digest_errors
                        .lock()
                        .get(path)
                        .map(|message| Err(std::io::Error::other(message.clone())))
                })),
                stat: Some(Box::new(move |path, _follow| {
                    stat_fs
                        .stat_errors
                        .lock()
                        .get(path)
                        .map(|message| Err(std::io::Error::other(message.clone())))
                })),
                ..Default::default()
            },
        )
    });
    (Fixture::with_scratch(scratch), fs)
}

// Java: FileFunctionTest.testFilesystemInconsistencies_getFastDigest
#[test]
fn test_filesystem_inconsistencies_get_fast_digest() {
    let (f, fs) = fixture_with_custom_fs();
    let a = f.file("a");
    // Our custom filesystem says "a/b" exists but "a" does not exist.
    fs.fast_digest_errors
        .lock()
        .insert(a.get_path_string().to_owned(), "nope".to_owned());
    let evaluator = f.setup.evaluator();
    let sky_key = f.sky_key("a");
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(sky_key.clone())],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(result.has_error());
    let error_info = result.get_error(&SkyKey::new(sky_key)).unwrap();
    let e = error_info.exception_as::<IOException>().unwrap();
    assert!(
        matches!(e.kind(), IOExceptionKind::InconsistentFilesystem),
        "not an InconsistentFilesystemException: {e:?}"
    );
    assert!(
        e.get_message().contains("encountered error 'nope'"),
        "{}",
        e.get_message()
    );
    assert!(
        e.get_message()
            .contains(&format!("{} is no longer a file", a.get_path_string())),
        "{}",
        e.get_message()
    );
}

// Java: FileFunctionTest.testFileAccessException
#[test]
fn test_file_access_exception() {
    let (f, fs) = fixture_with_custom_fs();
    let foo = f.file("foo");
    // Java `new FileAccessException("nope")`: the ported IOException is a value without Java's
    // subclasses, so `isSameInstanceAs(fae)` is the exception FileFunction rethrows carrying
    // the stat's message.
    fs.stat_errors
        .lock()
        .insert(foo.get_path_string().to_owned(), "nope".to_owned());
    let sky_key = f.sky_key("foo");
    let evaluator = f.setup.evaluator();
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(sky_key.clone())],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(result.has_error());
    let error_info = result.get_error(&SkyKey::new(sky_key)).unwrap();
    // ErrorInfoSubject.isTransient: isTransitivelyTransient.
    assert!(error_info.is_transitively_transient());
    let e = error_info.exception_as::<IOException>().unwrap();
    assert_eq!(e.get_message(), "nope");
}

// ---- The incremental helpers of FileFunctionTest (one evaluator kept across a change).

impl Fixture {
    // Java: FileFunctionTest.makeEvaluator
    fn make_evaluator(&self) -> blaze_skyframe::Evaluator {
        self.setup.evaluator()
    }

    // Java: FileFunctionTest.fileStateSkyKey
    fn file_state_sky_key(&self, path_string: &str) -> FileStateKey {
        FileStateKey::key(self.rooted_path(path_string))
    }

    // Java: FileFunctionTest.change
    fn change(&self, changed_path_string: &str, is_supposed_to_be_file: bool) -> Change {
        let changed_path = self.path(changed_path_string);
        if changed_path.is_symbolic_link() {
            let files_touched = files_touched_if_touched(&changed_path);
            let old_target = changed_path.read_symbolic_link().unwrap();
            ensure_symbolic_link(&changed_path, &old_target.get_child("__different_target__"));
            // Java: FileFunctionTest.makeSymlinkCallback
            Change {
                files_touched,
                undo: Box::new(move || ensure_symbolic_link(&changed_path, &old_target)),
            }
        } else if is_supposed_to_be_file {
            self.change_file(changed_path_string)
        } else {
            self.change_directory(changed_path_string)
        }
    }

    // Java: FileFunctionTest.changeFile
    fn change_file(&self, file_string_to_change: &str) -> Change {
        let file_to_change = self.path(file_string_to_change);
        if file_to_change.exists() {
            let old_contents = std::fs::read(file_to_change.get_path_string()).unwrap();
            let mut new_contents = old_contents.clone();
            new_contents.push(42);
            std::fs::write(file_to_change.get_path_string(), &new_contents).unwrap();
            // Java: FileFunctionTest.makeWriteFileContentCallback
            Change {
                files_touched: vec![file_to_change.get_path_string().to_owned()],
                undo: Box::new(move || {
                    std::fs::write(file_to_change.get_path_string(), &old_contents).unwrap()
                }),
            }
        } else {
            let files_touched = files_touched_if_touched(&file_to_change);
            self.file_with(file_string_to_change, "new stuff");
            // Java: FileFunctionTest.makeDeletePathCallback
            Change {
                files_touched,
                undo: Box::new(move || {
                    file_to_change.delete().unwrap();
                }),
            }
        }
    }

    // Java: FileFunctionTest.changeDirectory
    fn change_directory(&self, directory_string_to_change: &str) -> Change {
        let directory_to_change = self.path(directory_string_to_change);
        let files_touched = vec![directory_to_change.get_path_string().to_owned()];
        if directory_to_change.exists() {
            directory_to_change.delete().unwrap();
            // Java: FileFunctionTest.makeCreateDirectoryCallback
            Change {
                files_touched,
                undo: Box::new(move || {
                    directory_to_change.create_directory().unwrap();
                }),
            }
        } else {
            directory_to_change.create_directory().unwrap();
            Change {
                files_touched,
                undo: Box::new(move || {
                    directory_to_change.delete().unwrap();
                }),
            }
        }
    }

    // Java: FileFunctionTest.assertValueChangesIfContentsOfFileChanges
    fn assert_value_changes_if_contents_of_file_changes(
        &self,
        changed_path_string: &str,
        changes: bool,
        path_string: &str,
    ) {
        self.get_files_seen_and_assert_value_changes_if_contents_of_file_changes(
            changed_path_string,
            changes,
            path_string,
        );
    }

    // Java: FileFunctionTest.getFilesSeenAndAssertValueChangesIfContentsOfFileChanges
    fn get_files_seen_and_assert_value_changes_if_contents_of_file_changes(
        &self,
        changed_path_string: &str,
        changes: bool,
        path_string: &str,
    ) -> HashSet<RootedPath> {
        self.assert_changes_if_changes(changed_path_string, true, changes, path_string)
    }

    // Java: FileFunctionTest.assertValueChangesIfContentsOfDirectoryChanges
    fn assert_value_changes_if_contents_of_directory_changes(
        &self,
        changed_path_string: &str,
        changes: bool,
        path_string: &str,
    ) {
        self.assert_changes_if_changes(changed_path_string, false, changes, path_string);
    }

    // Java: FileFunctionTest.assertChangesIfChanges
    fn assert_changes_if_changes(
        &self,
        changed_path_string: &str,
        is_file: bool,
        changes: bool,
        path_string: &str,
    ) -> HashSet<RootedPath> {
        let evaluator = self.make_evaluator();
        let key = self.sky_key(path_string);
        let eval = || {
            let result = evaluate(
                &evaluator,
                vec![SkyKey::new(key.clone())],
                false,
                Arc::new(StoredEventHandler::new()),
            );
            assert!(
                !result.has_error(),
                "Evaluation error for {key:?}: {:?}",
                result.get_error(&SkyKey::new(key.clone()))
            );
            (*result.get(&key).unwrap()).clone()
        };
        let old_value = eval();

        let change = self.change(changed_path_string, is_file);
        evaluator.invalidate(
            change
                .files_touched
                .iter()
                .map(|p| SkyKey::new(self.file_state_sky_key(p))),
        );

        let new_value = eval();
        assert!(
            changes != (new_value == old_value),
            "Changing the contents of {} {} should{} change the value for file {}.",
            if is_file { "file" } else { "directory" },
            changed_path_string,
            if changes { "" } else { " not" },
            path_string
        );

        // Restore the original file.
        (change.undo)();
        files_seen(&evaluator)
    }
}

/// The files a change touched and the callback that undoes it (Java's
/// `Pair<ImmutableList<String>, Runnable>`).
struct Change {
    files_touched: Vec<String>,
    undo: Box<dyn FnOnce()>,
}

// Java: FileFunctionTest.filesTouchedIfTouched
fn files_touched_if_touched(path: &Path) -> Vec<String> {
    let mut files_to_be_touched = Vec::new();
    let mut path = path.clone();
    loop {
        files_to_be_touched.push(path.get_path_string().to_owned());
        path = path.get_parent_directory().unwrap();
        if path.exists() {
            break;
        }
    }
    files_to_be_touched
}

/// Java `FileSystemUtils.ensureSymbolicLink(link, target)`: `link` becomes a symbolic link to
/// `target`, replacing what was there.
fn ensure_symbolic_link(link: &Path, target: &PathFragment) {
    let _ = link.delete();
    link.create_symbolic_link_to_fragment(target).unwrap();
}

// Java: FileFunctionTest.filesSeen
fn files_seen(graph: &blaze_skyframe::Evaluator) -> HashSet<RootedPath> {
    graph
        .get_values()
        .keys()
        .filter_map(|k| k.downcast::<FileStateKey>().map(|k| k.0.clone()))
        .collect()
}

// Java: FileFunctionTest.testSimpleIndependentFiles
#[test]
fn test_simple_independent_files() {
    let f = Fixture::new();
    f.file("a");
    f.file("b");

    let mut seen_files = HashSet::new();
    seen_files.extend(
        f.get_files_seen_and_assert_value_changes_if_contents_of_file_changes("a", false, "b"),
    );
    seen_files.extend(
        f.get_files_seen_and_assert_value_changes_if_contents_of_file_changes("b", false, "a"),
    );
    assert_eq!(
        seen_files,
        HashSet::from([f.rooted_path("a"), f.rooted_path("b"), f.rooted_path("")])
    );
}

// Java: FileFunctionTest.testSimpleSymlink
#[test]
fn test_simple_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.file("b");

    f.assert_value_changes_if_contents_of_file_changes("a", false, "b");
    f.assert_value_changes_if_contents_of_file_changes("b", true, "a");
}

// Java: FileFunctionTest.testTransitiveSymlink
#[test]
fn test_transitive_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.symlink("b", "c");
    f.file("c");

    f.assert_value_changes_if_contents_of_file_changes("a", false, "b");
    f.assert_value_changes_if_contents_of_file_changes("a", false, "c");
    f.assert_value_changes_if_contents_of_file_changes("b", true, "a");
    f.assert_value_changes_if_contents_of_file_changes("c", true, "b");
    f.assert_value_changes_if_contents_of_file_changes("c", true, "a");
}

// Java: FileFunctionTest.testFileUnderBrokenDirectorySymlink
#[test]
fn test_file_under_broken_directory_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b/c");
    f.symlink("b", "d");
    f.assert_value_changes_if_contents_of_directory_changes("b", true, "a/e");
}

// Java: FileFunctionTest.testFileUnderDirectorySymlink
#[test]
fn test_file_under_directory_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b/c");
    f.symlink("b", "d");
    f.file("d/c/e");
    f.assert_value_changes_if_contents_of_directory_changes("b", true, "a/e");
}

// Java: FileFunctionTest.testSymlinkInDirectory
#[test]
fn test_symlink_in_directory() {
    let f = Fixture::new();
    f.symlink("a/aa", "ab");
    f.file("a/ab");

    f.assert_value_changes_if_contents_of_file_changes("a/aa", false, "a/ab");
    f.assert_value_changes_if_contents_of_file_changes("a/ab", true, "a/aa");
}

// Java: FileFunctionTest.testRelativeSymlink
#[test]
fn test_relative_symlink() {
    let f = Fixture::new();
    f.symlink("a/aa/aaa", "../ab/aba");
    f.file("a/ab/aba");
    f.assert_value_changes_if_contents_of_file_changes("a/ab/aba", true, "a/aa/aaa");
}

// Java: FileFunctionTest.testDoubleRelativeSymlink
#[test]
fn test_double_relative_symlink() {
    let f = Fixture::new();
    f.symlink("a/b/c/d", "../../e/f");
    f.file("a/e/f");
    f.assert_value_changes_if_contents_of_file_changes("a/e/f", true, "a/b/c/d");
}

// Java: FileFunctionTest.testAbsoluteSymlinkToExternal
#[test]
fn test_absolute_symlink_to_external() {
    let f = Fixture::new();
    let output_base = f.setup.config.directories.get_output_base().clone();
    let external_path = output_base
        .get_relative(&PathFragment::create("external"))
        .get_relative(&PathFragment::create("a/b"))
        .get_path_string()
        .to_owned();
    f.symlink("a", &external_path);
    f.file("b");
    f.file(&external_path);
    let mut seen_files = HashSet::new();
    seen_files.extend(
        f.get_files_seen_and_assert_value_changes_if_contents_of_file_changes("b", false, "a"),
    );
    seen_files.extend(
        f.get_files_seen_and_assert_value_changes_if_contents_of_file_changes(
            &external_path,
            true,
            "a",
        ),
    );
    let output_base = output_base.get_path_string().to_owned();
    assert_eq!(
        seen_files,
        HashSet::from([
            f.rooted_path("a"),
            f.rooted_path(""),
            f.rooted_path(&output_base),
            f.rooted_path(&format!("{output_base}/external")),
            f.rooted_path(&format!("{output_base}/external/a")),
            f.rooted_path(&format!("{output_base}/external/a/b")),
        ])
    );
}

// Java: FileFunctionTest.testSymlinkAsAncestor
#[test]
fn test_symlink_as_ancestor() {
    let f = Fixture::new();
    f.file("a/b/c/d");
    f.symlink("f", "a/b/c");
    f.assert_value_changes_if_contents_of_file_changes("a/b/c/d", true, "f/d");
}

// Java: FileFunctionTest.testSymlinkAsAncestorNested
#[test]
fn test_symlink_as_ancestor_nested() {
    let f = Fixture::new();
    f.file("a/b/c/d");
    f.symlink("f", "a/b");
    f.assert_value_changes_if_contents_of_file_changes("a/b/c/d", true, "f/c/d");
}

// Java: FileFunctionTest.testTwoSymlinksInAncestors
#[test]
fn test_two_symlinks_in_ancestors() {
    let f = Fixture::new();
    f.file("a/aa/aaa/aaaa");
    f.symlink("b/ba/baa", "../../a/aa");
    f.symlink("c/ca", "../b/ba");

    f.assert_value_changes_if_contents_of_file_changes("c/ca", true, "c/ca/baa/aaa/aaaa");
    f.assert_value_changes_if_contents_of_file_changes("b/ba/baa", true, "c/ca/baa/aaa/aaaa");
    f.assert_value_changes_if_contents_of_file_changes("a/aa/aaa/aaaa", true, "c/ca/baa/aaa/aaaa");
}

// Java: FileFunctionTest.testBrokenSymlink
#[test]
fn test_broken_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b");
    let mut seen_files = HashSet::new();
    seen_files.extend(
        f.get_files_seen_and_assert_value_changes_if_contents_of_file_changes("b", true, "a"),
    );
    seen_files.extend(
        f.get_files_seen_and_assert_value_changes_if_contents_of_file_changes("a", false, "b"),
    );
    assert_eq!(
        seen_files,
        HashSet::from([f.rooted_path("a"), f.rooted_path("b"), f.rooted_path("")])
    );
}

// Java: FileFunctionTest.testBrokenDirectorySymlink
#[test]
fn test_broken_directory_symlink() {
    let f = Fixture::new();
    f.symlink("a", "b");
    f.file("c");

    f.assert_value_changes_if_contents_of_directory_changes("a", true, "a/aa");
    // This just creates the directory "b", which doesn't change the value for "a/aa", since "a/aa"
    // still has real path "b/aa" and still doesn't exist.
    f.assert_value_changes_if_contents_of_directory_changes("b", false, "a/aa");
    f.assert_value_changes_if_contents_of_file_changes("c", false, "a/aa");
}

/// Java `valueForPathHelper(root, path, evaluator)` on a kept evaluator.
fn value_for_path_helper(
    root: &Root,
    path: &Path,
    evaluator: &blaze_skyframe::Evaluator,
) -> FileValue {
    let key = FileKey::key(RootedPath::to_rooted_path(
        root.clone(),
        &root.relativize(path),
    ));
    let result = evaluate(
        evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{result:?}");
    (*result.get(&key).unwrap()).clone()
}

// Java: FileFunctionTest.testFileDeletion
#[test]
fn test_file_deletion() {
    let f = Fixture::new();
    let p = f.file("file");
    let a = f.value_for_path(&p);
    p.delete().unwrap();
    let b = f.value_for_path(&p);
    assert!(a != b);
}

// Java: FileFunctionTest.testFileTypeChange
#[test]
fn test_file_type_change() {
    let f = Fixture::new();
    let p = f.file("file");
    let a = f.value_for_path(&p);
    p.delete().unwrap();
    let p = f.symlink("file", "foo");
    let b = f.value_for_path(&p);
    p.delete().unwrap();
    f.pkg_root
        .get_relative(&PathFragment::create("file"))
        .create_directory_and_parents()
        .unwrap();
    let c = f.value_for_path(&p);
    assert!(a != b);
    assert!(b != c);
    assert!(a != c);
}

// Java: FileFunctionTest.testSymlinkTargetChange
#[test]
fn test_symlink_target_change() {
    let f = Fixture::new();
    let p = f.symlink("symlink", "foo");
    let a = f.value_for_path(&p);
    p.delete().unwrap();
    let p = f.symlink("symlink", "bar");
    let b = f.value_for_path(&p);
    assert_ne!(b, a);
}

// Java: FileFunctionTest.testFilesOutsideRootIsReEvaluated
#[test]
fn test_files_outside_root_is_re_evaluated() {
    let f = Fixture::new();
    // Java's `/outsideroot` (pkgRoot is `/root`): a file outside the package root and the output
    // base, here beside the scratch workspace.
    let file = f.setup.scratch.file("outsideroot", "");
    let outside_root = file.get_path_string().to_owned();
    let evaluator = f.make_evaluator();
    let key = f.sky_key(&outside_root);
    let eval = || {
        let result = evaluate(
            &evaluator,
            vec![SkyKey::new(key.clone())],
            false,
            Arc::new(StoredEventHandler::new()),
        );
        assert!(
            !result.has_error(),
            "Evaluation error for {key:?}: {result:?}"
        );
        result.get(&key).unwrap()
    };
    let old_value = eval();
    assert!(old_value.exists());

    file.delete().unwrap();
    evaluator.invalidate([SkyKey::new(f.file_state_sky_key(&outside_root))]);
    let new_value = eval();
    assert!(!Arc::ptr_eq(&new_value, &old_value));
    assert!(!new_value.exists());
}

// Java: FileFunctionTest.testInjectionOverIOException
#[test]
fn test_injection_over_io_exception() {
    let (f, fs) = fixture_with_custom_fs();
    let foo = f.file("foo");
    let foo_key = f.sky_key("foo");
    fs.stat_errors
        .lock()
        .insert(foo.get_path_string().to_owned(), "bork".to_owned());
    let evaluator = f.make_evaluator();
    let eval = || {
        evaluate(
            &evaluator,
            vec![SkyKey::new(foo_key.clone())],
            /* keep_going= */ true,
            Arc::new(StoredEventHandler::new()),
        )
    };
    let result = eval();
    let error_info = result
        .get_error(&SkyKey::new(foo_key.clone()))
        .expect("an error entry for foo");
    // ErrorInfoSubject.isTransient: isTransitivelyTransient.
    assert!(error_info.is_transitively_transient());
    assert_eq!(
        error_info
            .exception_as::<IOException>()
            .unwrap()
            .get_message(),
        "bork"
    );
    fs.stat_errors.lock().remove(foo.get_path_string());
    evaluator.inject(
        f.file_state_sky_key("foo"),
        crate::actions::file_state_value::FileStateValue::create_with_syscall_cache(
            &RootedPath::to_rooted_path(f.pkg_root.clone(), &f.pkg_root.relativize(&foo)),
            &blaze_vfs::syscall_cache::NoCache,
            None,
        )
        .unwrap(),
    );
    let result = eval();
    assert!(!result.has_error(), "{result:?}");
    assert!(result.get(&foo_key).unwrap().exists());
}

// Java: FileFunctionTest.testMultipleLevelsOfDirectorySymlinks_incremental
#[test]
fn test_multiple_levels_of_directory_symlinks_incremental() {
    let f = Fixture::new();
    let evaluator = f.make_evaluator();

    f.symlink("a/b/c", "../c");
    let acd = f.directory("a/c/d");
    let abcd = f.path("a/b/c/d");

    let abcd_file_value = value_for_path_helper(&f.pkg_root, &abcd, &evaluator);
    assert!(abcd_file_value.is_directory());
    assert!(!abcd_file_value.is_symlink());

    acd.delete().unwrap();
    f.symlink("a/c/d", "../d");
    evaluator.invalidate([SkyKey::new(f.file_state_sky_key("a/c/d"))]);

    let abcd_file_value = value_for_path_helper(&f.pkg_root, &abcd, &evaluator);

    assert!(abcd_file_value.is_symlink());
}

// Java: FileFunctionTest.testAbsoluteSymlinksBackIntoSourcesOkWhenExternalDisallowed
#[test]
fn test_absolute_symlinks_back_into_sources_ok_when_external_disallowed() {
    let mut f = Fixture::new();
    let file = f.file("insideroot");
    f.symlink("a", file.get_path_string());

    // Java: makeEvaluator(ExternalFileAction.ASSUME_NON_EXISTENT_AND_IMMUTABLE_FOR_EXTERNAL_PATHS)
    f.setup.config.external_file_action =
        crate::file_state::ExternalFileAction::AssumeNonExistentAndImmutableForExternalPaths;
    let evaluator = f.make_evaluator();
    let key = f.sky_key("a");
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        Arc::new(StoredEventHandler::new()),
    );

    assert!(!result.has_error(), "{result:?}");
    let value = result.get(&key).unwrap();
    assert!(value.exists());
    assert_eq!(
        value
            .real_rooted_path(&key.0)
            .get_root_relative_path()
            .get_path_string(),
        "insideroot"
    );
}

// Java: FileFunctionTest.testSymlinkAcrossPackageRoots
#[test]
fn test_symlink_across_package_roots() {
    let f = Fixture::new();
    // Java's `/other_root`: a second package root beside the scratch workspace.
    let other_pkg_root = f.setup.scratch.dir("other_root");
    *f.setup.config.pkg_locator.write() = crate::pkgcache::PathPackageLocator::new(
        Some(f.setup.config.directories.get_output_base().clone()),
        vec![f.pkg_root.clone(), Root::from_path(other_pkg_root.clone())],
        crate::skyframe_executor::bazel_skyframe_executor_constants::BUILD_FILES_BY_PRIORITY
            .to_vec(),
    );
    let other_b = format!("{}/b", other_pkg_root.get_path_string());
    f.symlink("a", &other_b);
    f.assert_value_changes_if_contents_of_file_changes(&other_b, true, "a");
}

/// The FileValue of `path_string` from an evaluator made with
/// `ExternalFileAction.ASSUME_NON_EXISTENT_AND_IMMUTABLE_FOR_EXTERNAL_PATHS`.
fn value_assuming_external_non_existent(f: &mut Fixture, path_string: &str) -> Arc<FileValue> {
    f.setup.config.external_file_action =
        crate::file_state::ExternalFileAction::AssumeNonExistentAndImmutableForExternalPaths;
    let evaluator = f.make_evaluator();
    let key = f.sky_key(path_string);
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{result:?}");
    result.get(&key).expect("the value")
}

// Java: FileFunctionTest.testFilesOutsideRootWhenExternalAssumedNonExistentAndImmutable
#[test]
fn test_files_outside_root_when_external_assumed_non_existent_and_immutable() {
    let mut f = Fixture::new();
    // Java's `/outsideroot` (pkgRoot is `/root`): outside the package root and the output base.
    let outside_root = f.setup.scratch.file("outsideroot", "");
    let value = value_assuming_external_non_existent(&mut f, outside_root.get_path_string());
    assert!(!value.exists());
}

// Java: FileFunctionTest.testAbsoluteSymlinksToFilesOutsideRootWhenExternalAssumedNonExistentAndImmutable
#[test]
fn test_absolute_symlinks_to_files_outside_root_when_external_assumed_non_existent_and_immutable() {
    let mut f = Fixture::new();
    let outside_root = f.setup.scratch.file("outsideroot", "");
    f.symlink("a", outside_root.get_path_string());
    let value = value_assuming_external_non_existent(&mut f, "a");
    assert!(!value.exists());
}

// Java: FileFunctionTest.testRelativeSymlinksToFilesOutsideRootWhenExternalAssumedNonExistentAndImmutable
#[test]
fn test_relative_symlinks_to_files_outside_root_when_external_assumed_non_existent_and_immutable() {
    let mut f = Fixture::new();
    // `../outsideroot` from the package root (the scratch workspace) is beside it, as in Java.
    f.file("../outsideroot");
    f.symlink("a", "../outsideroot");
    let value = value_assuming_external_non_existent(&mut f, "a");
    assert!(!value.exists());
}

macro_rules! ignored {
    ($($name:ident: $reason:literal,)*) => {
        $(
            #[test]
            #[ignore = $reason]
            fn $name() {}
        )*
    };
}

ignored! {
    test_external_relative_symlink: "needs Java's in-memory file system rooted at /: the test writes /outside and /absolute and asserts the files seen up to the root /, which a scratch directory on the real file system cannot reproduce",
    test_absolute_symlink: "needs Java's in-memory file system rooted at /: the test writes /outside and /absolute and asserts the files seen up to the root /, which a scratch directory on the real file system cannot reproduce",
    test_empty_file: "needs Java's in-memory file system (fast digests, manual clock)",
    test_unreadable_file_with_no_fast_digest: "needs Java's in-memory file system (manual clock): the value without a digest compares the contents proxy's ctime, which a real file system advances on every setLastModifiedTime, so the last isEqualTo cannot hold here",
    test_unreadable_file_with_fast_digest: "needs Java's in-memory file system (fast digests)",
    test_file_modification_digest: "needs incremental re-evaluation (differencer)",
    test_mod_time_vs_digest: "needs incremental re-evaluation (differencer)",
    test_symlink_target_contents_change_c_time: "needs incremental re-evaluation (differencer)",
    test_symlink_target_contents_change_digest: "needs incremental re-evaluation (differencer)",
    test_size: "needs Java's in-memory file system (manual clock)",
    test_digest: "needs Java's in-memory file system (fast digests)",
    test_doesnt_stat_child_if_parent_doesnt_exist: "needs Java's in-memory file system (stat recording)",
    test_filesystem_inconsistencies_get_fast_digest_and_is_readable_failure: "needs an is_readable hook in blaze_vfs::testing::FaultInjectingFileSystem (Java overrides InMemoryFileSystem.isReadable to throw 'isReadable failed'); is_readable is delegated today",
    test_serialization: "not applicable (root, 2026-12-04, serialization): serialization is not ported",
}
