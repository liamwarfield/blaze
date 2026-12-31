//! Minimal stand-ins for the `lib/actions` types the C++ core touches (`Artifact`, `PathMapper`,
//! `InputMetadataProvider`, `ArtifactResolver`, `ParamFileInfo`, the
//! `ActionExecutionException` / `CommandLineExpansionException` errors) and for `util/OS`.
//!
//! PORT: this crate was ported before `lib/actions` was. `blaze_actions` now has the real types,
//! and this crate depends on it (no cycle: `blaze_actions` and its dependencies do not depend on
//! this crate). `ParameterFileType` is already the `blaze_actions` enum. The rest are still
//! stand-ins, bridged in `blaze_rules/src/cpp/cc_artifact.rs`, because replacing them changes the
//! public signatures that `blaze_rules` implements and calls (the `Artifact` trait object becomes
//! the `blaze_actions::Artifact` struct, `ParamFileInfo` loses its public fields), so that must
//! be one change across both crates (docs/reviews/2026-11-18-actions-response.md, S4-3). Only
//! the members this crate calls are declared, with Java's names and semantics.

use std::fmt;
use std::hash::{Hash, Hasher};

use blaze_util::compact::SmallArc;
use blaze_vfs::PathFragment;

/// The parts of `com.google.devtools.build.lib.actions.Artifact` used here.
// Java: com/google/devtools/build/lib/actions/Artifact.java:119 Artifact
pub trait Artifact: Send + Sync + fmt::Debug {
    /// Java: `Artifact.getExecPath`.
    fn get_exec_path(&self) -> PathFragment;
    /// Java: `Artifact.getExecPathString`.
    fn get_exec_path_string(&self) -> String {
        self.get_exec_path().get_path_string().to_string()
    }
    /// Java: `Artifact.isTreeArtifact`.
    fn is_tree_artifact(&self) -> bool;
    /// Java: `Artifact.isSourceArtifact`.
    fn is_source_artifact(&self) -> bool;
    /// Java: `Artifact.prettyPrint`.
    fn pretty_print(&self) -> String;
    /// Java: `Artifact.equals`.
    fn artifact_equals(&self, other: &dyn Artifact) -> bool;
    /// Java: `Artifact.hashCode` (any hash consistent with [`Artifact::artifact_equals`]).
    fn artifact_hash(&self) -> u64;
}

/// Shared handle to an [`Artifact`] with Java's `equals`/`hashCode`.
#[derive(Clone, Debug)]
pub struct ArtifactRef(Handle);

/// The real artifact is held as it is, without an allocation of its own.
#[derive(Clone, Debug)]
enum Handle {
    Real(blaze_actions::Artifact),
    /// Another implementation (tests).
    Other(SmallArc<Box<dyn Artifact>>),
}

impl ArtifactRef {
    pub fn new<A: Artifact + 'static>(artifact: A) -> ArtifactRef {
        ArtifactRef(Handle::Other(SmallArc::new(Box::new(artifact))))
    }

    pub fn of(artifact: blaze_actions::Artifact) -> ArtifactRef {
        ArtifactRef(Handle::Real(artifact))
    }

    /// The real artifact, if this is one.
    pub fn real(&self) -> Option<&blaze_actions::Artifact> {
        match &self.0 {
            Handle::Real(a) => Some(a),
            Handle::Other(_) => None,
        }
    }
}

impl std::ops::Deref for ArtifactRef {
    type Target = dyn Artifact;
    fn deref(&self) -> &(dyn Artifact + 'static) {
        match &self.0 {
            Handle::Real(a) => a,
            Handle::Other(a) => &***a,
        }
    }
}

/// PORT: Java has one `Artifact` class; the view this crate has of it delegates to the real one.
impl Artifact for blaze_actions::Artifact {
    fn get_exec_path(&self) -> PathFragment {
        self.get_exec_path().clone()
    }

    fn get_exec_path_string(&self) -> String {
        self.get_exec_path_string().to_owned()
    }

    fn is_tree_artifact(&self) -> bool {
        self.is_tree_artifact()
    }

    fn is_source_artifact(&self) -> bool {
        self.is_source_artifact()
    }

    fn pretty_print(&self) -> String {
        self.pretty_print()
    }

    // PORT: the trait gives no downcast; two artifacts are equal when the real artifacts' hashes
    // (std `Hash` of `blaze_actions::Artifact`, consistent with its `Eq`) and exec paths agree.
    fn artifact_equals(&self, other: &dyn Artifact) -> bool {
        other.get_exec_path() == *self.get_exec_path()
            && other.artifact_hash() == self.artifact_hash()
    }

    /// Java `hashCode()` of the artifact (any hash consistent with `equals`).
    fn artifact_hash(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
}

impl PartialEq for ArtifactRef {
    fn eq(&self, other: &Self) -> bool {
        let same = match (&self.0, &other.0) {
            (Handle::Real(a), Handle::Real(b)) => blaze_actions::Artifact::ptr_eq(a, b),
            (Handle::Other(a), Handle::Other(b)) => SmallArc::ptr_eq(a, b),
            _ => false,
        };
        same || self.artifact_equals(&**other)
    }
}

impl Eq for ArtifactRef {}

impl Hash for ArtifactRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.artifact_hash());
    }
}

/// Port of `com.google.devtools.build.lib.actions.PathMapper` (the members used here).
// Java: com/google/devtools/build/lib/actions/PathMapper.java:42 PathMapper
pub trait PathMapper: Send + Sync {
    // Java: com/google/devtools/build/lib/actions/PathMapper.java:102 PathMapper.map
    fn map(&self, exec_path: &PathFragment) -> PathFragment;

    // Java: com/google/devtools/build/lib/actions/PathMapper.java:105 PathMapper.getMappedExecPathString
    fn get_mapped_exec_path_string(&self, artifact: &dyn Artifact) -> String {
        self.map(&artifact.get_exec_path())
            .get_path_string()
            .to_string()
    }

    // Java: com/google/devtools/build/lib/actions/PathMapper.java:150 PathMapper.mapHeuristically
    fn map_heuristically(&self, arg: &str) -> String {
        arg.to_string()
    }

    // Java: com/google/devtools/build/lib/actions/PathMapper.java:185 PathMapper.isNoop
    // PORT: Java compares with the NOOP singleton; only [`NoopPathMapper`] overrides this.
    fn is_noop(&self) -> bool {
        false
    }
}

/// Java: `PathMapper.NOOP`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopPathMapper;

// Java: com/google/devtools/build/lib/actions/PathMapper.java:201 PathMapper.NOOP
impl PathMapper for NoopPathMapper {
    fn map(&self, exec_path: &PathFragment) -> PathFragment {
        exec_path.clone()
    }

    fn get_mapped_exec_path_string(&self, artifact: &dyn Artifact) -> String {
        artifact.get_exec_path_string()
    }

    fn is_noop(&self) -> bool {
        true
    }
}

/// Java: `PathMapper.NOOP`.
pub static NOOP: NoopPathMapper = NoopPathMapper;

/// The member of `com.google.devtools.build.lib.actions.InputMetadataProvider` used here.
// Java: com/google/devtools/build/lib/actions/InputMetadataProvider.java:33 InputMetadataProvider
pub trait InputMetadataProvider: Send + Sync {
    /// Java: `getTreeMetadata(artifact)`, reduced to `TreeArtifactValue.getChildren()`; `None`
    /// where Java returns null.
    fn get_tree_metadata(&self, artifact: &ArtifactRef) -> Option<Vec<ArtifactRef>>;
}

/// The members of `com.google.devtools.build.lib.actions.ArtifactResolver` used by
/// `HeaderDiscovery`.
// Java: com/google/devtools/build/lib/actions/ArtifactResolver.java:30 ArtifactResolver
pub trait ArtifactResolver {
    fn resolve_source_artifact(
        &self,
        exec_path: &PathFragment,
        repository_name: &blaze_cmdline::RepositoryName,
    ) -> Option<ArtifactRef>;

    fn resolve_source_artifacts_ascii_case_insensitively(
        &self,
        exec_path: &PathFragment,
        repository_name: &blaze_cmdline::RepositoryName,
    ) -> Vec<ArtifactRef>;

    fn is_derived_artifact(&self, exec_path: &PathFragment) -> bool;
}

/// `com.google.devtools.build.lib.actions.ParameterFile.ParameterFileType`: the `blaze_actions`
/// port (this crate had its own copy before `lib/actions` was ported).
// Java: com/google/devtools/build/lib/actions/ParameterFile.java:37 ParameterFile.ParameterFileType
pub use blaze_actions::actions::parameter_file::ParameterFileType;

/// The fields of `com.google.devtools.build.lib.actions.ParamFileInfo` set by the C++ code.
// Java: com/google/devtools/build/lib/actions/ParamFileInfo.java:30 ParamFileInfo
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamFileInfo {
    pub file_type: ParameterFileType,
    pub flag_format_string: String,
    pub use_always: bool,
}

/// Port of `com.google.devtools.build.lib.actions.CommandLineExpansionException` (message only).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct CommandLineExpansionException {
    pub message: String,
}

/// `FailureDetails.CppCompile.Code` values raised by the ported code.
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CppCompileCode {
    UNDECLARED_INCLUSIONS,
    COMMAND_GENERATION_FAILURE,
}

/// Port of `com.google.devtools.build.lib.actions.ActionExecutionException` as thrown by the C++
/// include checks: the message, `catastrophe` and the `CppCompile` failure code.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ActionExecutionException {
    pub message: String,
    pub catastrophe: bool,
    pub code: CppCompileCode,
}

/// Port of `com.google.devtools.build.lib.util.OS`.
// Java: com/google/devtools/build/lib/util/OS.java:21 OS
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OS {
    DARWIN,
    FREEBSD,
    OPENBSD,
    LINUX,
    WINDOWS,
    UNKNOWN,
}

impl OS {
    /// Java: `OS.valueOf(name)`; `None` where Java throws `IllegalArgumentException`.
    pub fn value_of(name: &str) -> Option<OS> {
        match name {
            "DARWIN" => Some(OS::DARWIN),
            "FREEBSD" => Some(OS::FREEBSD),
            "OPENBSD" => Some(OS::OPENBSD),
            "LINUX" => Some(OS::LINUX),
            "WINDOWS" => Some(OS::WINDOWS),
            "UNKNOWN" => Some(OS::UNKNOWN),
            _ => None,
        }
    }
}

/// Java: `PathFragment.createForOs(path, os)`.
// Java: com/google/devtools/build/lib/vfs/PathFragment.java:129 PathFragment.createForOs
pub fn path_fragment_create_for_os(path: &str, os: OS) -> PathFragment {
    // Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:77 OsPathPolicy.getFilePathOs (the
    // Windows policy for WINDOWS, the Unix one for every other OS).
    PathFragment::create_for_os(path, os == OS::WINDOWS)
}

#[cfg(test)]
mod create_for_os_tests {
    use super::{OS, path_fragment_create_for_os};

    /// `PathFragment.createForOs(path, os)` as the oracle's jar prints it (path string,
    /// isAbsolute, isEmpty, segmentCount): `toolFromStarlark`'s tool path for a Windows and a
    /// Linux execution platform (~/.cache/blaze/work/debugger-fix/winpath/WinPath.java, JDK 25
    /// on the oracle's A-server.jar).
    #[test]
    fn tool_path_for_the_exec_os() {
        let rows: &[(OS, &str, &str, bool, bool, usize)] = &[
            (OS::WINDOWS, "C:/foo/bar", "C:/foo/bar", true, false, 2),
            (OS::LINUX, "C:/foo/bar", "C:/foo/bar", false, false, 3),
            (
                OS::WINDOWS,
                "C:\\foo\\bar.exe",
                "C:/foo/bar.exe",
                true,
                false,
                2,
            ),
            (
                OS::LINUX,
                "C:\\foo\\bar.exe",
                "C:\\foo\\bar.exe",
                false,
                false,
                1,
            ),
            (OS::WINDOWS, "c:\\Windows\\..\\x", "C:/x", true, false, 1),
            (
                OS::LINUX,
                "c:\\Windows\\..\\x",
                "c:\\Windows\\..\\x",
                false,
                false,
                1,
            ),
            (OS::WINDOWS, "/usr/bin/gcc", "/usr/bin/gcc", true, false, 3),
            (OS::LINUX, "/usr/bin/gcc", "/usr/bin/gcc", true, false, 3),
            (OS::WINDOWS, "bin\\gcc.exe", "bin/gcc.exe", false, false, 2),
            (OS::LINUX, "bin\\gcc.exe", "bin\\gcc.exe", false, false, 1),
            (OS::WINDOWS, "a/./b/../c", "a/c", false, false, 2),
            (OS::LINUX, "a/./b/../c", "a/c", false, false, 2),
            (OS::WINDOWS, "\\\\", "/", true, false, 0),
            (OS::LINUX, "\\\\", "\\\\", false, false, 1),
            (OS::WINDOWS, "C:", "C:", false, false, 1),
            (OS::LINUX, "C:", "C:", false, false, 1),
            (OS::WINDOWS, "C:/", "C:/", true, false, 0),
            (OS::LINUX, "C:/", "C:", false, false, 1),
            (OS::WINDOWS, "x/", "x", false, false, 1),
            (OS::LINUX, "x/", "x", false, false, 1),
            (OS::WINDOWS, "", "", false, true, 0),
            (OS::LINUX, "", "", false, true, 0),
            (OS::WINDOWS, "D:foo", "D:foo", false, false, 1),
            (OS::LINUX, "D:foo", "D:foo", false, false, 1),
        ];
        for &(os, path, string, absolute, empty, segments) in rows {
            let f = path_fragment_create_for_os(path, os);
            assert_eq!(
                (
                    f.get_path_string(),
                    f.is_absolute(),
                    f.is_empty(),
                    f.segment_count()
                ),
                (string, absolute, empty, segments),
                "{os:?} {path:?}"
            );
        }
    }
}
