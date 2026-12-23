//! Port of `src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java`.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use blaze_actions::actions::artifact_factory::{
    ArtifactFactory, PackageRootLookup, PackageRootResolver,
};
use blaze_actions::{Artifact, ArtifactRoot, RootType};
use blaze_cmdline::repository_name::MAIN;
use blaze_cmdline::{PackageIdentifier, RepositoryName};
use blaze_vfs::{DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, PathFragment, Root};

/// `packageRootMap::get`: the package roots the test sets.
struct MapRoots(Vec<(PackageIdentifier, Root)>);

impl PackageRootLookup for MapRoots {
    fn get_root_for_package(&self, package_identifier: &PackageIdentifier) -> Option<Root> {
        self.0
            .iter()
            .find(|(p, _)| p == package_identifier)
            .map(|(_, r)| r.clone())
    }
}

/// The test's fields, as `createFiles` sets them.
struct Fixture {
    fs: FileSystemRef,
    exec_root: Path,
    client_root: Root,
    client_ro_root: Root,
    alien_root: Root,
    out_root: ArtifactRoot,
    foo_package: PackageIdentifier,
    foo_relative: PathFragment,
    bar_package: PackageIdentifier,
    bar_relative: PathFragment,
    alien_package: PackageIdentifier,
    alien_relative: PathFragment,
    artifact_factory: ArtifactFactory,
}

/// `scratch.dir(path)`.
fn scratch_dir(fs: &FileSystemRef, path: &str) -> Path {
    let p = Path::create(PathFragment::create(path), fs);
    p.create_directory_and_parents().unwrap();
    p
}

/// `scratch.file(path, "")`.
fn scratch_file(fs: &FileSystemRef, path: &str) -> Path {
    let p = Path::create(PathFragment::create(path), fs);
    p.get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    drop(p.get_output_stream().unwrap());
    p
}

impl Fixture {
    // Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:73 ArtifactFactoryTest.createFiles
    fn new() -> Fixture {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let exec_root = scratch_dir(&fs, "/output/workspace");
        let client_root = Root::from_path(scratch_dir(&fs, "/client/workspace"));
        let client_ro_root = Root::from_path(scratch_dir(&fs, "/client/RO/workspace"));
        let alien_root = Root::from_path(scratch_dir(&fs, "/client/workspace"));
        let out_root =
            ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["out-root", "x", "bin"]);

        let foo_path = PathFragment::create("foo");
        let foo_package = PackageIdentifier::create_in_main_repo(foo_path.clone());
        let foo_relative = foo_path.get_relative(&PathFragment::create("foosource.txt"));

        let bar_path = PathFragment::create("foo/bar");
        let bar_package = PackageIdentifier::create_in_main_repo(bar_path.clone());
        let bar_relative = bar_path.get_relative(&PathFragment::create("barsource.txt"));

        let alien_path = PathFragment::create("external/alien");
        let alien_package =
            PackageIdentifier::create(RepositoryName::create("alien").unwrap(), alien_path.clone());
        let alien_relative = alien_path.get_relative(&PathFragment::create("alien.txt"));

        let artifact_factory =
            ArtifactFactory::new(exec_root.get_parent_directory().unwrap(), "bazel-out");
        let f = Fixture {
            fs,
            exec_root,
            client_root,
            client_ro_root,
            alien_root,
            out_root,
            foo_package,
            foo_relative,
            bar_package,
            bar_relative,
            alien_package,
            alien_relative,
            artifact_factory,
        };
        f.setup_roots();
        f
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:96 ArtifactFactoryTest.setupRoots
    fn setup_roots(&self) {
        self.artifact_factory
            .set_package_roots(Arc::new(MapRoots(vec![
                (self.foo_package.clone(), self.client_root.clone()),
                (self.bar_package.clone(), self.client_ro_root.clone()),
                (self.alien_package.clone(), self.alien_root.clone()),
            ])));
    }

    fn source(&self, exec_path: &PathFragment, root: &Root) -> Artifact {
        self.artifact_factory.get_source_artifact(exec_path, root)
    }

    fn resolve(&self, exec_path: &PathFragment) -> Option<Artifact> {
        self.artifact_factory
            .resolve_source_artifact(exec_path, &MAIN)
    }

    fn resolve_case_insensitively(&self, exec_path: &str) -> Vec<Artifact> {
        self.artifact_factory
            .resolve_source_artifacts_ascii_case_insensitively(
                &PathFragment::create(exec_path),
                &MAIN,
            )
    }
}

fn pf(s: &str) -> PathFragment {
    PathFragment::create(s)
}

/// Truth's `isSameInstanceAs`.
fn assert_same(a: &Artifact, b: &Artifact) {
    assert!(
        Artifact::ptr_eq(a, b),
        "{a:?} is not the same instance as {b:?}"
    );
}

/// Truth's `containsExactly` on instances (any order).
fn assert_contains_exactly(got: &[Artifact], want: &[&Artifact]) {
    assert_eq!(got.len(), want.len(), "{got:?}");
    for w in want {
        assert!(
            got.iter().any(|g| Artifact::ptr_eq(g, w)),
            "{w:?} missing from {got:?}"
        );
    }
}

/// `assertThrows(IllegalArgumentException.class, ...)`.
fn assert_illegal_argument(f: impl FnOnce()) {
    let e = catch_unwind(AssertUnwindSafe(f)).expect_err("no IllegalArgumentException");
    let msg = e
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(msg.starts_with("IllegalArgumentException"), "{msg}");
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:105 ArtifactFactoryTest.testGetSourceArtifactYieldsSameArtifact
#[test]
fn test_get_source_artifact_yields_same_artifact() {
    let f = Fixture::new();
    assert_same(
        &f.source(&f.foo_relative, &f.client_root),
        &f.source(&f.foo_relative, &f.client_root),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:111 ArtifactFactoryTest.testGetSourceArtifactUnnormalized
#[test]
fn test_get_source_artifact_unnormalized() {
    let f = Fixture::new();
    assert_same(
        &f.source(&pf("foo/./foosource.txt"), &f.client_root),
        &f.source(&f.foo_relative, &f.client_root),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:119 ArtifactFactoryTest.testResolveArtifact_noDerived_simpleSource
#[test]
fn test_resolve_artifact_no_derived_simple_source() {
    let f = Fixture::new();
    assert_same(
        &f.resolve(&f.foo_relative).unwrap(),
        &f.source(&f.foo_relative, &f.client_root),
    );
    assert_same(
        &f.resolve(&f.bar_relative).unwrap(),
        &f.source(&f.bar_relative, &f.client_ro_root),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:127 ArtifactFactoryTest.testResolveArtifact_inExternalRepo
#[test]
fn test_resolve_artifact_in_external_repo() {
    let f = Fixture::new();
    let a1 = f.source(&f.alien_relative, &f.alien_root);
    let a2 = f.resolve(&f.alien_relative).unwrap();
    assert_same(&a1, &a2);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:134 ArtifactFactoryTest.testGetPathFromSourceExecPath_inExternalRepo
#[test]
fn test_get_path_from_source_exec_path_in_external_repo() {
    let f = Fixture::new();
    let external_root = Root::from_path(scratch_dir(&f.fs, "/external/alien"));
    let source_file = scratch_file(&f.fs, "/external/alien/pkg/header.h");
    f.artifact_factory
        .set_package_roots(Arc::new(MapRoots(vec![(
            PackageIdentifier::create(RepositoryName::create("alien").unwrap(), pf("pkg")),
            external_root,
        )])));

    let path = f
        .artifact_factory
        .get_path_from_source_exec_path(&f.exec_root, &pf("external/alien/pkg/header.h"));

    assert_eq!(path, source_file);
    assert!(path.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:151 ArtifactFactoryTest.testGetPathFromSourceExecPath_externalRepoPackageDirectory
#[test]
fn test_get_path_from_source_exec_path_external_repo_package_directory() {
    let f = Fixture::new();
    let external_root = Root::from_path(scratch_dir(&f.fs, "/external/alien"));
    let package_directory = scratch_dir(&f.fs, "/external/alien/pkg");
    f.artifact_factory
        .set_package_roots(Arc::new(MapRoots(vec![(
            PackageIdentifier::create(RepositoryName::create("alien").unwrap(), pf("pkg")),
            external_root,
        )])));

    let path = f
        .artifact_factory
        .get_path_from_source_exec_path(&f.exec_root, &pf("external/alien/pkg"));

    assert_eq!(path, package_directory);
    assert!(path.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:168 ArtifactFactoryTest.testResolveArtifact_noDerived_derivedRoot
#[test]
fn test_resolve_artifact_no_derived_derived_root() {
    let f = Fixture::new();
    let under_out = |p: &PathFragment| {
        f.out_root
            .get_root()
            .get_relative(p)
            .relative_to(&f.exec_root)
    };
    assert!(f.resolve(&under_out(&f.foo_relative)).is_none());
    assert!(f.resolve(&under_out(&f.bar_relative)).is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:180 ArtifactFactoryTest.testResolveArtifact_noDerived_simpleSource_other
#[test]
fn test_resolve_artifact_no_derived_simple_source_other() {
    let f = Fixture::new();
    let actual = f.resolve(&f.foo_relative).unwrap();
    assert_same(&actual, &f.source(&f.foo_relative, &f.client_root));
    let actual = f.resolve(&f.bar_relative).unwrap();
    assert_same(&actual, &f.source(&f.bar_relative, &f.client_ro_root));
}

/// `MockPackageRootResolver`: for each exec path, the root of a package that is one of its
/// ancestors (the outermost, as Java's loop keeps overwriting), or none.
// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:474 ArtifactFactoryTest.MockPackageRootResolver
struct MockPackageRootResolver {
    package_roots: Vec<(PathFragment, Root)>,
}

impl MockPackageRootResolver {
    // Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:477 MockPackageRootResolver.setPackageRoots
    fn set_package_roots(&mut self, package_roots: &[(PackageIdentifier, Root)]) {
        for (package, root) in package_roots {
            self.package_roots
                .push((package.get_package_fragment().clone(), root.clone()));
        }
    }
}

impl PackageRootResolver for MockPackageRootResolver {
    // Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:484 MockPackageRootResolver.findPackageRootsForFiles
    fn find_package_roots_for_files(
        &self,
        exec_paths: &[PathFragment],
    ) -> Result<Option<BTreeMap<PathFragment, Option<Root>>>, String> {
        let mut result: BTreeMap<PathFragment, Option<Root>> = BTreeMap::new();
        for exec_path in exec_paths {
            let mut dir = exec_path.get_parent_directory();
            while let Some(d) = dir {
                if let Some((_, root)) = self.package_roots.iter().find(|(p, _)| *p == d) {
                    result.insert(exec_path.clone(), Some(root.clone()));
                }
                dir = d.get_parent_directory();
            }
            result.entry(exec_path.clone()).or_insert(None);
        }
        Ok(Some(result))
    }
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:189 ArtifactFactoryTest.testResolveArtifactWithUpLevelFailsCleanly
#[test]
fn test_resolve_artifact_with_up_level_fails_cleanly() {
    let f = Fixture::new();
    // We need a package in the root directory to make every exec path (even one with up-level
    // references) be in a package.
    let package_roots = vec![(
        PackageIdentifier::create_in_main_repo(pf("")),
        f.client_root.clone(),
    )];
    f.artifact_factory
        .set_package_roots(Arc::new(MapRoots(package_roots.clone())));
    let outside_workspace = pf("../foo");
    let inside_workspace = pf("../workspace/foo");
    assert!(f.resolve(&outside_workspace).is_none());
    assert!(
        f.resolve(&inside_workspace).is_none(),
        "Up-level-containing paths that descend into the right workspace aren't allowed"
    );
    let mut package_root_resolver = MockPackageRootResolver {
        package_roots: Vec::new(),
    };
    package_root_resolver.set_package_roots(&package_roots);
    let mut result: BTreeMap<PathFragment, Option<Artifact>> = BTreeMap::new();
    result.insert(inside_workspace.clone(), None);
    result.insert(outside_workspace.clone(), None);
    assert_eq!(
        f.artifact_factory
            .resolve_source_artifacts(
                &[inside_workspace, outside_workspace],
                &package_root_resolver
            )
            .unwrap()
            .unwrap(),
        result
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:213 ArtifactFactoryTest.testClearResetsFactory
#[test]
fn test_clear_resets_factory() {
    let f = Fixture::new();
    let foo_artifact = f.source(&f.foo_relative, &f.client_root);
    f.artifact_factory.clear();
    f.setup_roots();
    assert!(!Artifact::ptr_eq(
        &f.source(&f.foo_relative, &f.client_root),
        &foo_artifact
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:222 ArtifactFactoryTest.testFindDerivedRoot
#[test]
fn test_find_derived_root() {
    let f = Fixture::new();
    assert!(!f.artifact_factory.is_derived_artifact(&f.foo_relative));
    assert!(
        f.artifact_factory
            .is_derived_artifact(&pf("bazel-out/local-fastbuild/bin/foo"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:229 ArtifactFactoryTest.testAbsoluteArtifact
#[test]
fn test_absolute_artifact() {
    let f = Fixture::new();
    let absolute_root = Root::absolute_root(&f.fs);

    assert_eq!(
        f.source(&pf("foo"), &f.client_root).get_exec_path(),
        &pf("foo")
    );
    assert_eq!(
        f.source(&pf("/foo"), &absolute_root).get_exec_path(),
        &pf("/foo")
    );
    assert_illegal_argument(|| {
        f.source(&pf("/foo"), &f.client_root);
    });
    assert_illegal_argument(|| {
        f.source(&pf("foo"), &absolute_root);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:249 ArtifactFactoryTest.testSetGeneratingActionIdempotenceNewActionGraph
#[test]
#[ignore = "MapBasedActionGraph (blaze_sky_top artifact_conflict_finder.rs:29) and ActionConflictException (blaze_analysis) live above blaze_actions, so a blaze_actions test cannot build them; the test can run from blaze_sky_top's tests"]
fn test_set_generating_action_idempotence_new_action_graph() {}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:269 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_exactMatch
#[test]
fn test_resolve_source_artifact_case_insensitively_exact_match() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    let original = f.source(&f.foo_relative, &f.client_root);

    let result = f
        .artifact_factory
        .resolve_source_artifacts_ascii_case_insensitively(&f.foo_relative, &MAIN);

    assert_contains_exactly(&result, &[&original]);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:280 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_upperCaseLookupFindsLowerCaseArtifact
#[test]
fn test_resolve_source_artifact_case_insensitively_upper_case_lookup_finds_lower_case_artifact() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    let original = f.source(&pf("foo/foosource.txt"), &f.client_root);

    let result = f.resolve_case_insensitively("foo/FooSource.txt");

    assert_contains_exactly(&result, &[&original]);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:293 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_lowerCaseLookupFindsUpperCaseArtifact
#[test]
fn test_resolve_source_artifact_case_insensitively_lower_case_lookup_finds_upper_case_artifact() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    let original = f.source(&pf("foo/FooSource.txt"), &f.client_root);

    let result = f.resolve_case_insensitively("foo/foosource.txt");

    assert_contains_exactly(&result, &[&original]);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:306 ArtifactFactoryTest.testGetSourceArtifactDifferentCasings_returnsDifferentArtifacts
#[test]
fn test_get_source_artifact_different_casings_returns_different_artifacts() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    let lower = pf("foo/header.h");
    let upper = pf("foo/Header.h");
    let lower_artifact = f.source(&lower, &f.client_root);
    let upper_artifact = f.source(&upper, &f.client_root);

    assert!(!Artifact::ptr_eq(&upper_artifact, &lower_artifact));
    assert_eq!(lower_artifact.get_exec_path(), &lower);
    assert_eq!(upper_artifact.get_exec_path(), &upper);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:319 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_multipleMatches
#[test]
fn test_resolve_source_artifact_case_insensitively_multiple_matches() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    let lower_artifact = f.source(&pf("foo/header.h"), &f.client_root);
    let upper_artifact = f.source(&pf("foo/Header.h"), &f.client_root);

    let result_from_lower = f.resolve_case_insensitively("foo/header.h");
    let result_from_upper = f.resolve_case_insensitively("foo/Header.h");

    assert_contains_exactly(&result_from_lower, &[&lower_artifact, &upper_artifact]);
    assert_contains_exactly(&result_from_upper, &[&lower_artifact, &upper_artifact]);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:336 ArtifactFactoryTest.testCaseInsensitiveLookupWithThreeVariants
#[test]
fn test_case_insensitive_lookup_with_three_variants() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    let a1 = f.source(&pf("foo/File.h"), &f.client_root);
    let a2 = f.source(&pf("foo/file.h"), &f.client_root);
    let a3 = f.source(&pf("foo/FILE.h"), &f.client_root);

    assert_contains_exactly(
        &f.resolve_case_insensitively("foo/File.h"),
        &[&a1, &a2, &a3],
    );
    assert_contains_exactly(
        &f.resolve_case_insensitively("foo/file.h"),
        &[&a1, &a2, &a3],
    );
    assert_contains_exactly(
        &f.resolve_case_insensitively("foo/fIlE.h"),
        &[&a1, &a2, &a3],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:356 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_derivedPathReturnsEmpty
#[test]
fn test_resolve_source_artifact_case_insensitively_derived_path_returns_empty() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();

    let result = f.resolve_case_insensitively("bazel-out/x/bin/foo/header.h");

    assert!(result.is_empty(), "{result:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:367 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_staleArtifactRevalidatedViaSourceRoot
#[test]
fn test_resolve_source_artifact_case_insensitively_stale_artifact_revalidated_via_source_root() {
    let f = Fixture::new();
    // First build: create an artifact.
    f.artifact_factory.note_analysis_starting();
    let path = pf("foo/stale.h");
    let _unused = f.source(&path, &f.client_root);

    // Second build: the artifact from the first build is invalid in the cache, but the method
    // falls back to source root resolution which re-validates it.
    f.artifact_factory.note_analysis_starting();
    let result = f.resolve_case_insensitively("foo/stale.h");

    assert_eq!(result.len(), 1, "{result:?}");
    assert_eq!(result[0].get_exec_path(), &path);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:384 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_uplevelReturnsEmpty
#[test]
fn test_resolve_source_artifact_case_insensitively_uplevel_returns_empty() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();

    let result = f.resolve_case_insensitively("../outside/header.h");

    assert!(result.is_empty(), "{result:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:395 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_fallbackToSourceRootResolution
#[test]
fn test_resolve_source_artifact_case_insensitively_fallback_to_source_root_resolution() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    // Path not in cache but resolvable via source roots (foo package exists).
    let path = pf("foo/brand_new.h");

    let result = f.resolve_case_insensitively("foo/brand_new.h");

    assert_eq!(result.len(), 1, "{result:?}");
    assert_eq!(result[0].get_exec_path(), &path);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:408 ArtifactFactoryTest.testExactLookupStillWorksWithCaseInsensitiveCache
#[test]
fn test_exact_lookup_still_works_with_case_insensitive_cache() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    let lower = pf("foo/header.h");
    let lower_artifact = f.source(&lower, &f.client_root);

    // Exact-case resolveSourceArtifact should return the correct artifact.
    assert_same(&f.resolve(&lower).unwrap(), &lower_artifact);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:418 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_staleArtifactWithDifferentCasingRevalidated
#[test]
fn test_resolve_source_artifact_case_insensitively_stale_artifact_with_different_casing_revalidated()
 {
    let f = Fixture::new();
    // First build: create an artifact with specific casing.
    f.artifact_factory.note_analysis_starting();
    let original_path = pf("foo/Header.h");
    let original = f.source(&original_path, &f.client_root);

    // Second build: the artifact from the first build is stale. Resolve with different casing.
    f.artifact_factory.note_analysis_starting();
    let result = f.resolve_case_insensitively("foo/header.h");

    // Should return the original artifact with correct casing, not a new one.
    assert_eq!(result.len(), 1, "{result:?}");
    assert_eq!(result[0].get_exec_path(), &original_path);
    assert_same(&result[0], &original);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:438 ArtifactFactoryTest.testResolveSourceArtifactCaseInsensitively_multipleStaleArtifactsWithDifferentCasingsRevalidated
#[test]
fn test_resolve_source_artifact_case_insensitively_multiple_stale_artifacts_with_different_casings_revalidated()
 {
    let f = Fixture::new();
    // First build: create artifacts with different casings.
    f.artifact_factory.note_analysis_starting();
    let artifact1 = f.source(&pf("foo/Header.h"), &f.client_root);
    let artifact2 = f.source(&pf("foo/HEADER.h"), &f.client_root);

    // Second build: both are stale. Resolve with yet another casing.
    f.artifact_factory.note_analysis_starting();
    let result = f.resolve_case_insensitively("foo/header.h");

    // Both original artifacts should be revalidated and returned.
    assert_contains_exactly(&result, &[&artifact1, &artifact2]);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:458 ArtifactFactoryTest.testClearResetsCaseInsensitiveCache
#[test]
fn test_clear_resets_case_insensitive_cache() {
    let f = Fixture::new();
    f.artifact_factory.note_analysis_starting();
    let path = pf("foo/header.h");
    let old_artifact = f.source(&path, &f.client_root);

    f.artifact_factory.clear();
    f.setup_roots();
    f.artifact_factory.note_analysis_starting();

    let new_artifact = f.source(&path, &f.client_root);
    assert!(!Artifact::ptr_eq(&new_artifact, &old_artifact));
    let result = f.resolve_case_insensitively("foo/header.h");
    assert_contains_exactly(&result, &[&new_artifact]);
}
