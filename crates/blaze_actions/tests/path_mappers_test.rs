//! Port of `src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java`.

use blaze_actions::actions::path_mapper::OutputPathsMode;
use blaze_vfs::PathFragment;

// Java: PathMappersTest.javaLibraryWithJavacopts runs in blaze_sky_top/src/tests/path_mappers_test.rs

// Java: PathMappersTest.starlarkRule_optedInViaExecutionRequirements runs in blaze_sky_top/src/tests/path_mappers_test.rs

// Java: PathMappersTest.starlarkRule_optedInViaModifyExecutionInfo runs in blaze_sky_top/src/tests/path_mappers_test.rs

// Java: PathMappersTest.starlarkRule_stringExecutablePath runs in blaze_sky_top/src/tests/path_mappers_test.rs

#[test]
fn for_action_key() {
    let path_mapper = blaze_actions::actions::path_mapper::for_action_key(OutputPathsMode::STRIP);
    assert!(!path_mapper.is_noop());
    assert_eq!(
        path_mapper.map(&PathFragment::create("pkg/file")),
        PathFragment::create("pkg/file")
    );
    assert_eq!(
        path_mapper.map(&PathFragment::create(
            "bazel-out/k8-fastbuild-ST-12345/bin/pkg/file"
        )),
        PathFragment::create("bazel-out/pm-k8-fastbuild-ST-12345/bin/pkg/file")
    );
}

// Java: PathMappersTest.starlarkRule_inputsOutputsCollision runs in blaze_sky_top/src/tests/path_mappers_test.rs
