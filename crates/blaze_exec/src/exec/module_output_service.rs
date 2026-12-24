//! The part of `OutputService` (lib/vfs/OutputService.java) that an output service of a module
//! implements beyond the symlink-tree subset
//! ([`OutputService`](crate::exec::symlink_tree_strategy::OutputService)): Bazel's only one at
//! the pin is the remote module's `BazelOutputService` (`--experimental_remote_output_service`).
//!
//! The command's output service is `env.getOutputService()`: the module's when it has one, else
//! `LocalOutputService` (or the remote module's `RemoteOutputService`, which Blaze models with
//! the other fields of [`RemoteModuleContributions`]). An output service of this kind is carried
//! by [`RemoteModuleContributions::output_service`]; `None` keeps the default behaviour.
//!
//! [`RemoteModuleContributions`]: crate::exec::executor_setup::RemoteModuleContributions
//! [`RemoteModuleContributions::output_service`]: crate::exec::executor_setup::RemoteModuleContributions::output_service

use std::io;
use std::sync::Arc;

use blaze_vfs::syscall_cache::XattrProvider;
use blaze_vfs::{ModifiedFileSet, PathFragment};

use crate::actions::ExecException;
use crate::exec::spawn_strategy_registry::AbruptExitException;
use crate::exec::symlink_tree_strategy::OutputService;

/// A `FileStatusWithDigest` of the output service's `BatchStat`: what the service says about one
/// path. Only `isFile`, `isDirectory`, `isSymbolicLink`, `getSize`, `getLastModifiedTime` and
/// `getDigest` are defined by `BazelOutputService`'s records; the other accessors throw
/// `UnsupportedOperationException`.
// Java: com/google/devtools/build/lib/vfs/FileStatusWithDigest.java FileStatusWithDigest
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputServiceFileStatus {
    /// `BazelOutputServiceFile(digest)`: `getDigest()` is the binary hash, `getSize()` the
    /// digest's size.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:509 BazelOutputService.BazelOutputServiceFile
    File { digest: Vec<u8>, size: i64 },
    /// `BazelOutputServiceSymlink(target)`: the target is not read by Bazel at the pin.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:557 BazelOutputService.BazelOutputServiceSymlink
    Symlink { target: String },
    /// `BazelOutputServiceDirectory()`: `getLastModifiedTime()` is 0.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:605 BazelOutputService.BazelOutputServiceDirectory
    Directory,
}

impl OutputServiceFileStatus {
    /// The record's `toString()`: `Name[field=value]`, each field by its own `toString()`. The
    /// `Digest` field prints as the proto's `toString()` (the text format, one line per field,
    /// each ending in a newline), from the Java proto's rules as `blaze_protos` ports them
    /// (`AbstractMessage.toString`), with the hash as the lowercase hex string the record was
    /// built from (`DigestUtil.buildDigest`). A missing path (`null` in Java's list) is printed
    /// by the caller.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:509 BazelOutputService.BazelOutputServiceFile
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:557 BazelOutputService.BazelOutputServiceSymlink
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:605 BazelOutputService.BazelOutputServiceDirectory
    pub fn java_to_string(&self) -> String {
        match self {
            OutputServiceFileStatus::File { digest, size } => {
                let digest = blaze_protos::build::bazel::remote::execution::v2::Digest {
                    hash: hex::encode(digest),
                    size_bytes: *size,
                };
                format!(
                    "BazelOutputServiceFile[digest={}]",
                    blaze_protos::text_format::message_to_string(&digest)
                )
            }
            OutputServiceFileStatus::Symlink { target } => {
                format!("BazelOutputServiceSymlink[target={target}]")
            }
            OutputServiceFileStatus::Directory => "BazelOutputServiceDirectory[]".to_owned(),
        }
    }
}

/// The failure of a module output service's `startBuild` or `finalizeBuild`: the
/// `AbruptExitException` it throws, or an `InterruptedException` (both in the `throws` clauses
/// at OutputService.java:153 and :164).
///
/// PORT: those clauses also name `BuildFailedException`, which is left out: no implementer at
/// the pin throws it. BazelOutputService declares `AbruptExitException, InterruptedException`
/// (BazelOutputService.java:205, :370); LocalOutputService and RemoteOutputService declare
/// `AbruptExitException` on `startBuild` (LocalOutputService.java:61, RemoteOutputService.java:127)
/// and nothing on `finalizeBuild` (LocalOutputService.java:89, RemoteOutputService.java:158).
// Java: com/google/devtools/build/lib/vfs/OutputService.java:151 OutputService.startBuild
// Java: com/google/devtools/build/lib/vfs/OutputService.java:163 OutputService.finalizeBuild
#[derive(Debug, Clone, PartialEq)]
pub enum AbruptExitOrInterrupted {
    /// `AbruptExitException`.
    Abrupt(AbruptExitException),
    /// `InterruptedException`.
    Interrupted,
}

impl From<AbruptExitException> for AbruptExitOrInterrupted {
    fn from(e: AbruptExitException) -> Self {
        AbruptExitOrInterrupted::Abrupt(e)
    }
}

/// The `OutputService` operations of a module's output service that Bazel calls outside the
/// remote module (see the module documentation). The symlink-tree operations are the
/// supertrait's, so the service is also the one `SymlinkTreeStrategy` gets.
// Java: com/google/devtools/build/lib/vfs/OutputService.java:56 OutputService
pub trait ModuleOutputService: OutputService + Send + Sync {
    /// `getFileSystemName(outputBaseFileSystemName)`.
    // Java: com/google/devtools/build/lib/vfs/OutputService.java:120 OutputService.getFileSystemName
    fn get_file_system_name(&self, output_base_file_system_name: &str) -> String;

    /// `startBuild(buildId, workspaceName, eventHandler, finalizeActions)`: the output files the
    /// service reports modified since the last build.
    // Java: com/google/devtools/build/lib/vfs/OutputService.java:151 OutputService.startBuild
    fn start_build(
        &self,
        build_id: &str,
        workspace_name: &str,
        finalize_actions: bool,
    ) -> Result<ModifiedFileSet, AbruptExitOrInterrupted>;

    /// `finalizeBuild(buildSuccessful)`.
    // Java: com/google/devtools/build/lib/vfs/OutputService.java:164 OutputService.finalizeBuild
    fn finalize_build(&self, build_successful: bool) -> Result<(), AbruptExitOrInterrupted>;

    /// `clean()`.
    // Java: com/google/devtools/build/lib/vfs/OutputService.java:195 OutputService.clean
    fn clean(&self) -> Result<(), ExecException>;

    /// `getBatchStatter().batchStat(paths)`: one entry per exec path, `None` for a path the
    /// service does not know (or one outside its output path).
    // Java: com/google/devtools/build/lib/vfs/OutputService.java:172 OutputService.getBatchStatter
    // Java: com/google/devtools/build/lib/vfs/BatchStat.java:33 BatchStat.batchStat
    fn batch_stat(
        &self,
        exec_paths: &[PathFragment],
    ) -> io::Result<Vec<Option<OutputServiceFileStatus>>>;

    /// `getXattrProvider(delegate)`: the default is the delegate itself.
    // Java: com/google/devtools/build/lib/vfs/OutputService.java:262 OutputService.getXattrProvider
    fn get_xattr_provider(
        self: Arc<Self>,
        delegate: Arc<dyn XattrProvider>,
    ) -> Arc<dyn XattrProvider> {
        delegate
    }
}
