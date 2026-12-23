//! Port of the JUnit test `BlazeDirectoriesTest`: in Bazel there is no Blaze exec root and no
//! Blaze output path.

use std::sync::Arc;

use blaze_runtime::directories::{BlazeDirectories, ServerDirectories};
use blaze_vfs::{DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path};

// Java: src/test/java/com/google/devtools/build/lib/analysis/BlazeDirectoriesTest.java:28 BlazeDirectoriesTest.directories
fn directories() -> BlazeDirectories {
    // FsUtils.TEST_FILESYSTEM is an InMemoryFileSystem with SHA256.
    let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let output_base = Path::create_from_str("/output_base", &fs);
    // The three-argument ServerDirectories constructor (ServerDirectories.java:69): the exec
    // root base is <output base>/execroot and there is no install MD5.
    let exec_root_base = output_base.get_relative_str(ServerDirectories::EXECROOT);
    BlazeDirectories::new(
        ServerDirectories::new(
            Path::create_from_str("/install_base", &fs),
            output_base,
            Path::create_from_str("/user_root", &fs),
            exec_root_base,
            /* install_md5= */ None,
        ),
        Some(Path::create_from_str("/workspace", &fs)),
        /* default_system_javabase= */ None,
        /* product_name= */ "bazel",
    )
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BlazeDirectoriesTest.java:39 BlazeDirectoriesTest.noBlazeExecRootInBazel
// The Java expects the NullPointerException of checkNotNull.
#[test]
#[should_panic]
fn no_blaze_exec_root_in_bazel() {
    directories().get_blaze_exec_root();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BlazeDirectoriesTest.java:44 BlazeDirectoriesTest.noBlazeOutputPathInBazel
#[test]
#[should_panic]
fn no_blaze_output_path_in_bazel() {
    directories().get_blaze_output_path();
}
