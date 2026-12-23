//! Port of `src/test/java/com/google/devtools/build/lib/io/FileSymlinkCycleUniquenessFunctionTest.java`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use blaze_sky_loading::file_chain_uniqueness::FileSymlinkCycleUniquenessKey;
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, PathFragment, Root,
    RootedPath,
};

fn hash_of<T: Hash>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// Guava `EqualsTester`: members of a group are equal (with equal hashes), groups are unequal.
fn equals_tester(groups: &[Vec<FileSymlinkCycleUniquenessKey>]) {
    for (i, g) in groups.iter().enumerate() {
        for a in g {
            for b in g {
                assert_eq!(a, b);
                assert_eq!(hash_of(a), hash_of(b));
            }
            for (j, h) in groups.iter().enumerate() {
                if i != j {
                    for b in h {
                        assert_ne!(a, b);
                    }
                }
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/io/FileSymlinkCycleUniquenessFunctionTest.java:30 FileSymlinkCycleUniquenessFunctionTest.testHashCodeAndEqualsContract
#[test]
fn test_hash_code_and_equals_contract() {
    let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let root = Root::from_path(fs.get_path("/root"));
    let p1 = RootedPath::to_rooted_path(root.clone(), &PathFragment::create("p1"));
    let p2 = RootedPath::to_rooted_path(root.clone(), &PathFragment::create("p2"));
    let p3 = RootedPath::to_rooted_path(root, &PathFragment::create("p3"));
    let cycle_a1 = vec![p1.clone()];
    let cycle_b1 = vec![p2.clone()];
    let cycle_c1 = vec![p1.clone(), p2.clone(), p3.clone()];
    let cycle_c2 = vec![p2.clone(), p3.clone(), p1.clone()];
    let cycle_c3 = vec![p3, p1, p2];
    equals_tester(&[
        vec![FileSymlinkCycleUniquenessKey::key(&cycle_a1)],
        vec![FileSymlinkCycleUniquenessKey::key(&cycle_b1)],
        vec![
            FileSymlinkCycleUniquenessKey::key(&cycle_c1),
            FileSymlinkCycleUniquenessKey::key(&cycle_c2),
            FileSymlinkCycleUniquenessKey::key(&cycle_c3),
        ],
    ]);
}
