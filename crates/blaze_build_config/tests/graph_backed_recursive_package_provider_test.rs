//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/GraphBackedRecursivePackageProviderTest.java`
//! (a `BuildViewTestCase`).

use std::sync::Arc;

use blaze_cmdline::PackageIdentifier;
use blaze_packages::package::Packageoid;
use blaze_packages::package::package_piece::{
    PackagePieceIdentifierForBuildFile, PackagePieceKind,
};
use blaze_packages::target::{InputFile, Target};
use blaze_sky_loading::graph_backed_recursive_package_provider::{
    GraphBackedRecursivePackageProvider, UniverseTargetPattern,
};
use blaze_sky_loading::package_function::PackageKey;
use blaze_sky_loading::package_pieces::PackagePieceForBuildFileKey;
use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;
use blaze_skyframe::{SkyKey, WalkableGraph};

// Java: src/test/java/com/google/devtools/build/lib/skyframe/GraphBackedRecursivePackageProviderTest.java:38 GraphBackedRecursivePackageProviderTest.makeWalkableGraph
fn make_walkable_graph(t: &mut BuildViewTestCase, roots: &[SkyKey]) -> Arc<dyn WalkableGraph> {
    t.evaluate(roots, /* keep_going= */ true);
    // (Java: result.getWalkableGraph(); the walkable graph is the evaluator, see
    // EvaluationResult's PORT note.)
    t.get_evaluator()
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/GraphBackedRecursivePackageProviderTest.java:49 GraphBackedRecursivePackageProviderTest.makeGraphBackedRecursivePackageProvider
// PORT: Java also passes `new RecursivePkgValueRootPackageExtractor()`; the Rust provider takes no
// extractor (graph_backed_recursive_package_provider.rs:61), and getBuildFile does not use one.
fn make_graph_backed_recursive_package_provider(
    t: &mut BuildViewTestCase,
    walkable_graph: Arc<dyn WalkableGraph>,
) -> GraphBackedRecursivePackageProvider {
    let pkg_roots = t
        .skyframe_executor()
        .get_package_path()
        .get_path_entries()
        .to_vec();
    GraphBackedRecursivePackageProvider::new(walkable_graph, UniverseTargetPattern::All, pkg_roots)
}

/// `buildFile.getPackageoid()`.
fn packageoid(build_file: &Arc<InputFile>) -> Packageoid {
    Target::InputFile(build_file.clone()).get_packageoid()
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/GraphBackedRecursivePackageProviderTest.java:59 GraphBackedRecursivePackageProviderTest.getBuildFile_eagerMacroExpansion
#[test]
fn get_build_file_eager_macro_expansion() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("pkg1/BUILD", &["filegroup(name = 'foo')"]);

    let pkg_id = PackageIdentifier::create_in_main_repo_str("pkg1");
    let graph = make_walkable_graph(&mut t, &[SkyKey::new(PackageKey::key(pkg_id))]);
    let package_provider = make_graph_backed_recursive_package_provider(&mut t, graph);
    let build_file = package_provider
        .get_build_file_of_package(&PackageIdentifier::create_in_main_repo_str("pkg1"))
        .unwrap_or_else(|e| panic!("FAILED: {e:?}"));
    assert_eq!(build_file.get_name(), "BUILD");
    assert!(
        matches!(packageoid(&build_file), Packageoid::Package(_)),
        "FAILED: not a Package"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/GraphBackedRecursivePackageProviderTest.java:72 GraphBackedRecursivePackageProviderTest.getBuildFile_lazyMacroExpansion
fn get_build_file_lazy_macro_expansion(graph_contains_full_package: bool) {
    let mut t = BuildViewTestCase::new();
    t.set_package_options(&["--experimental_lazy_macro_expansion_packages=*"]);
    t.scratch.file("pkg1/BUILD", &["filegroup(name = 'foo')"]);

    let pkg_id = PackageIdentifier::create_in_main_repo_str("pkg1");
    let package_piece_id = PackagePieceIdentifierForBuildFile::new(pkg_id.clone());
    let pkg_key = SkyKey::new(PackageKey::key(pkg_id));
    let root = if graph_contains_full_package {
        pkg_key.clone()
    } else {
        SkyKey::new(PackagePieceForBuildFileKey(package_piece_id))
    };
    let graph = make_walkable_graph(&mut t, &[root]);
    if graph_contains_full_package {
        assert!(graph.get_value(&pkg_key).is_some());
    } else {
        assert!(graph.get_value(&pkg_key).is_none());
    }
    let package_provider = make_graph_backed_recursive_package_provider(&mut t, graph);
    let build_file = package_provider
        .get_build_file_of_package(&PackageIdentifier::create_in_main_repo_str("pkg1"))
        .unwrap_or_else(|e| panic!("FAILED: {e:?}"));
    assert_eq!(build_file.get_name(), "BUILD");
    assert!(
        matches!(
            packageoid(&build_file),
            Packageoid::PackagePiece(ref piece)
                if matches!(piece.get_kind(), PackagePieceKind::ForBuildFile { .. })
        ),
        "FAILED: not a PackagePiece.ForBuildFile"
    );
}

// Java's `@TestParameter boolean graphContainsFullPackage`: one test per value.
#[test]
fn get_build_file_lazy_macro_expansion_graph_contains_full_package_false() {
    get_build_file_lazy_macro_expansion(false);
}

#[test]
fn get_build_file_lazy_macro_expansion_graph_contains_full_package_true() {
    get_build_file_lazy_macro_expansion(true);
}
