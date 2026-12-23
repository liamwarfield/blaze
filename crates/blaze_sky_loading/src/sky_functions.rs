//! Names of the SkyFunctions in this crate.
//!
//! Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java, plus
//! `vfs/FileStateKey.FILE_STATE` and the `lib/io` uniqueness function names. A name's
//! hermeticity (where Java creates it with `createHermetic` / `createNonHermetic` /
//! `createSemiHermetic`) is declared by each key type that uses the name, as
//! `blaze_skyframe::Key::HERMETICITY`.

use blaze_skyframe::{SkyFunctionName, SkyKey};

// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:22 SkyFunctions.PRECOMPUTED
pub const PRECOMPUTED: SkyFunctionName = SkyFunctionName("PRECOMPUTED");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:26 SkyFunctions.ACTION_ENVIRONMENT_VARIABLE
pub const ACTION_ENVIRONMENT_VARIABLE: SkyFunctionName =
    SkyFunctionName("ACTION_ENVIRONMENT_VARIABLE");
// Java: com/google/devtools/build/lib/vfs/FileStateKey.java:26 FileStateKey.FILE_STATE
pub const FILE_STATE: SkyFunctionName = SkyFunctionName("FILE_STATE");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:32 SkyFunctions.DIRECTORY_LISTING_STATE
pub const DIRECTORY_LISTING_STATE: SkyFunctionName = SkyFunctionName("DIRECTORY_LISTING_STATE");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:34 SkyFunctions.DIRECTORY_LISTING
pub const DIRECTORY_LISTING: SkyFunctionName = SkyFunctionName("DIRECTORY_LISTING");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:40 SkyFunctions.PACKAGE_LOOKUP
pub const PACKAGE_LOOKUP: SkyFunctionName = SkyFunctionName("PACKAGE_LOOKUP");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:42 SkyFunctions.CONTAINING_PACKAGE_LOOKUP
pub const CONTAINING_PACKAGE_LOOKUP: SkyFunctionName = SkyFunctionName("CONTAINING_PACKAGE_LOOKUP");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:47 SkyFunctions.BZL_COMPILE
pub const BZL_COMPILE: SkyFunctionName = SkyFunctionName("BZL_COMPILE");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:48 SkyFunctions.STARLARK_BUILTINS
pub const STARLARK_BUILTINS: SkyFunctionName = SkyFunctionName("STARLARK_BUILTINS");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:50 SkyFunctions.BZL_LOAD
pub const BZL_LOAD: SkyFunctionName = SkyFunctionName("BZL_LOAD");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:53 SkyFunctions.FILE
pub const FILE: SkyFunctionName = SkyFunctionName("FILE");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:54 SkyFunctions.GLOB
pub const GLOB: SkyFunctionName = SkyFunctionName("GLOB");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:55 SkyFunctions.GLOBS
pub const GLOBS: SkyFunctionName = SkyFunctionName("GLOBS");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:56 SkyFunctions.PACKAGE
pub const PACKAGE: SkyFunctionName = SkyFunctionName("PACKAGE");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:68 SkyFunctions.TARGET_PATTERN
pub const TARGET_PATTERN: SkyFunctionName = SkyFunctionName("TARGET_PATTERN");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:84 SkyFunctions.IGNORED_SUBDIRECTORIES
pub const IGNORED_SUBDIRECTORIES: SkyFunctionName = SkyFunctionName("IGNORED_SUBDIRECTORIES");
// Java: com/google/devtools/build/lib/rules/genquery/GenQueryPackageProviderFactory.java:68 GenQueryPackageProviderFactory.GENQUERY_SCOPE
pub const GENQUERY_SCOPE: SkyFunctionName = SkyFunctionName("GENQUERY_SCOPE");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:133 SkyFunctions.REPOSITORY_DIRECTORY
pub const REPOSITORY_DIRECTORY: SkyFunctionName = SkyFunctionName("REPOSITORY_DIRECTORY");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:137 SkyFunctions.LOCAL_REPOSITORY_LOOKUP
pub const LOCAL_REPOSITORY_LOOKUP: SkyFunctionName = SkyFunctionName("LOCAL_REPOSITORY_LOOKUP");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:147 SkyFunctions.REPOSITORY_MAPPING
pub const REPOSITORY_MAPPING: SkyFunctionName = SkyFunctionName("REPOSITORY_MAPPING");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:151 SkyFunctions.REPO_PACKAGE_ARGS
pub const REPO_PACKAGE_ARGS: SkyFunctionName = SkyFunctionName("REPO_PACKAGE_ARGS");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:153 SkyFunctions.REPO_FILE
pub const REPO_FILE: SkyFunctionName = SkyFunctionName("REPO_FILE");
// Java: com/google/devtools/build/lib/io/FileSymlinkCycleUniquenessFunction.java:31 FileSymlinkCycleUniquenessFunction.NAME
pub const FILE_SYMLINK_CYCLE_UNIQUENESS: SkyFunctionName =
    SkyFunctionName("FILE_SYMLINK_CYCLE_UNIQUENESS");
// Java: com/google/devtools/build/lib/io/FileSymlinkInfiniteExpansionUniquenessFunction.java:32 FileSymlinkInfiniteExpansionUniquenessFunction.NAME
pub const FILE_SYMLINK_INFINITE_EXPANSION_UNIQUENESS: SkyFunctionName =
    SkyFunctionName("FILE_SYMLINK_INFINITE_EXPANSION_UNIQUENESS");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:57 SkyFunctions.PACKAGE_DECLARATIONS
pub const PACKAGE_DECLARATIONS: SkyFunctionName = SkyFunctionName("PACKAGE_DECLARATIONS");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:62 SkyFunctions.EVAL_MACRO
pub const EVAL_MACRO: SkyFunctionName = SkyFunctionName("EVAL_MACRO");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:63 SkyFunctions.MACRO_INSTANCE
pub const MACRO_INSTANCE: SkyFunctionName = SkyFunctionName("MACRO_INSTANCE");
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:65 SkyFunctions.NON_FINALIZER_PACKAGE_PIECES
pub const NON_FINALIZER_PACKAGE_PIECES: SkyFunctionName =
    SkyFunctionName("NON_FINALIZER_PACKAGE_PIECES");

/// A predicate that holds for the keys of the SkyFunction `function_name`.
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:188 SkyFunctions.isSkyFunction
pub fn is_sky_function(function_name: SkyFunctionName) -> impl Fn(&SkyKey) -> bool {
    move |key| key.function_name() == function_name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::starlark_builtins::StarlarkBuiltinsKey;

    // Not a Java test: the predicate holds for a key of the named function only.
    #[test]
    fn is_sky_function_matches_the_function_name_of_the_key() {
        let key = SkyKey::new(StarlarkBuiltinsKey::key(false));
        assert!(is_sky_function(STARLARK_BUILTINS)(&key));
        assert!(!is_sky_function(BZL_LOAD)(&key));
    }
}
