//! `SpawnIncludeScanner`: the part of the class that decides whether a file would be parsed by
//! grep-includes run as a spawn (remote include extraction).
//!
//! PORT: skipped, not applicable 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`): the rest
//! of the class (`extractInclusions`, `spawnGrep`, `getIncludesOutput`, `execPath`, `dump`,
//! `GrepIncludesAction`, `GrepIncludesSpawn`, `setInMemoryOutput`) runs only with a
//! `grep_includes` tool in `CcToolchainInfo`, which Bazel never sets (rules_cc
//! `cc_toolchain.bzl:78-80` reads `_grep_includes` only `if not semantics.is_bazel`; the builtins'
//! `semantics.bzl:67` gives the attribute no default).
//! `IncludeParser::extract_inclusions_from_file` fails the action where Java would call it.

use std::sync::OnceLock;

use blaze_actions::Artifact;
use blaze_vfs::Symlinks;

/// The remote include scanner of a build (Java `SpawnIncludeScanner`), as far as
/// [`SpawnIncludeScanner::should_parse_remotely`] reads it.
///
/// PORT: the constructor's `execRoot` and `syscallCache` are not kept: `execRoot` is read only by
/// the parts that are not applicable (see the module), and the syscall cache answers a source
/// file's stat as `Path.statIfFound` does (it only caches it). The output service is kept as the
/// one thing `shouldParseRemotely` asks of it, `isLocalOnly()`.
// Java: com/google/devtools/build/lib/includescanning/SpawnIncludeScanner.java:63 SpawnIncludeScanner
#[derive(Debug)]
pub struct SpawnIncludeScanner {
    /// `outputService.isLocalOnly()`, set once by [`SpawnIncludeScanner::set_output_service`].
    output_service_is_local_only: OnceLock<bool>,
    /// `--experimental_remote_include_extraction_size_threshold`.
    remote_extraction_threshold: i32,
}

impl SpawnIncludeScanner {
    /// Constructs a new SpawnIncludeScanner.
    // Java: com/google/devtools/build/lib/includescanning/SpawnIncludeScanner.java:75 SpawnIncludeScanner.<init>
    pub fn new(remote_extraction_threshold: i32) -> SpawnIncludeScanner {
        SpawnIncludeScanner {
            output_service_is_local_only: OnceLock::new(),
            remote_extraction_threshold,
        }
    }

    /// `setOutputService(outputService)`, given `outputService.isLocalOnly()`: true for
    /// `LocalOutputService` (LocalOutputService.java:54), false for the remote module's
    /// `RemoteOutputService` and `BazelOutputService` (OutputService.java:123, the default).
    // Java: com/google/devtools/build/lib/includescanning/SpawnIncludeScanner.java:82 SpawnIncludeScanner.setOutputService
    pub fn set_output_service(&self, output_service_is_local_only: bool) {
        blaze_util::check_state!(
            self.output_service_is_local_only
                .set(output_service_is_local_only)
                .is_ok()
        );
    }

    /// Returns whether `file` should be parsed using this include scanner.
    // Java: com/google/devtools/build/lib/includescanning/SpawnIncludeScanner.java:111 SpawnIncludeScanner.shouldParseRemotely
    pub fn should_parse_remotely(&self, file: &Artifact) -> std::io::Result<bool> {
        // We currently cannot remotely extract inclusions from files that aren't underneath a
        // known Blaze root (e.g. that are in /usr/include). Likely, it's not a good idea to look
        // at those in the first place as it means we have a non-hermetic build.
        if file.get_root().get_root().is_absolute() {
            return Ok(false);
        }
        // Enable include scanning remotely when explicitly directed to via a flag.
        if self.remote_extraction_threshold == 0 {
            return Ok(true);
        }
        // Files written remotely that are not locally available should be scanned remotely to
        // avoid the bandwidth and disk space penalty of bringing them across.
        let local_only = *self
            .output_service_is_local_only
            .get()
            .unwrap_or_else(|| panic!("NullPointerException: outputService"));
        if !local_only && !file.is_source_artifact() {
            return Ok(true);
        }
        let path = file.get_path();
        // Java stats a source file through the syscall cache and a derived one directly (it might
        // have been statted before it was regenerated); both read the file system's current state.
        let status = path.stat_if_found(Symlinks::Follow)?;
        Ok(match status {
            None => true,
            Some(status) => status.get_size() > i64::from(self.remote_extraction_threshold),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use blaze_actions::analysis::workspace_status_action::BuildInfoKey;
    use blaze_actions::{ActionLookupKeyRef, ArtifactOwner, ArtifactRoot, RootType};
    use blaze_vfs::{DigestHashFunction, FileSystemExt, PathFragment, Root, UnixFileSystem};

    use super::*;

    /// A temporary directory with `files` (relative path, size in bytes) written under it.
    fn temp_dir(name: &str, files: &[(&str, usize)]) -> blaze_vfs::Path {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let dir = fs
            .get_path(std::env::temp_dir().to_str().expect("utf-8 temp dir"))
            .get_relative_str(&format!(
                "blaze_rules_spawn_include_scanner_{}_{name}",
                std::process::id()
            ));
        let _ = dir.delete_tree();
        for (path, size) in files {
            let file = dir.get_relative_str(path);
            file.get_parent_directory()
                .expect("parent")
                .create_directory_and_parents()
                .expect("mkdir");
            file.get_output_stream()
                .expect("open")
                .write_all(&vec![b'x'; *size])
                .expect("write");
        }
        dir
    }

    /// A scanner with `threshold` whose output service is `LocalOutputService`.
    fn local(threshold: i32) -> SpawnIncludeScanner {
        let scanner = SpawnIncludeScanner::new(threshold);
        scanner.set_output_service(true);
        scanner
    }

    fn source_artifact(root: Root, exec_path: &str) -> Artifact {
        Artifact::new_source_artifact(
            ArtifactRoot::as_source_root(root),
            PathFragment::create(exec_path),
            ArtifactOwner::NullOwner,
        )
    }

    // Java: SpawnIncludeScanner.java:117 (a file outside a known root is never parsed remotely,
    // whatever its size and the threshold).
    #[test]
    fn should_parse_remotely_is_false_under_the_absolute_root() {
        let dir = temp_dir("absolute", &[("big.h", 20)]);
        let absolute = Root::absolute_root(dir.get_file_system());
        let file = source_artifact(absolute, &dir.get_relative_str("big.h").get_path_string());
        assert!(!local(0).should_parse_remotely(&file).unwrap());
        assert!(!local(10).should_parse_remotely(&file).unwrap());
        let _ = dir.delete_tree();
    }

    // Java: SpawnIncludeScanner.java:121 (threshold 0: every file under a known root).
    #[test]
    fn should_parse_remotely_with_threshold_zero() {
        let dir = temp_dir("zero", &[("small.h", 1)]);
        let file = source_artifact(Root::from_path(dir.clone()), "small.h");
        assert!(local(0).should_parse_remotely(&file).unwrap());
        let missing = source_artifact(Root::from_path(dir.clone()), "missing.h");
        assert!(local(0).should_parse_remotely(&missing).unwrap());
        let _ = dir.delete_tree();
    }

    // Java: SpawnIncludeScanner.java:128-136 (above the threshold, or not found: remotely).
    #[test]
    fn should_parse_remotely_by_size() {
        let dir = temp_dir("size", &[("ten.h", 10), ("eleven.h", 11)]);
        let root = Root::from_path(dir.clone());
        let scanner = local(10);
        assert!(
            !scanner
                .should_parse_remotely(&source_artifact(root.clone(), "ten.h"))
                .unwrap()
        );
        assert!(
            scanner
                .should_parse_remotely(&source_artifact(root.clone(), "eleven.h"))
                .unwrap()
        );
        assert!(
            scanner
                .should_parse_remotely(&source_artifact(root, "missing.h"))
                .unwrap()
        );
        let _ = dir.delete_tree();
    }

    // The default of --experimental_remote_include_extraction_size_threshold
    // (IncludeScanningOptions.java:62): a file of a million bytes is parsed locally, one byte more
    // is not.
    #[test]
    fn should_parse_remotely_at_the_default_threshold() {
        let dir = temp_dir("default", &[("at.h", 1_000_000), ("over.h", 1_000_001)]);
        let root = Root::from_path(dir.clone());
        let scanner = local(1_000_000);
        assert!(
            !scanner
                .should_parse_remotely(&source_artifact(root.clone(), "at.h"))
                .unwrap()
        );
        assert!(
            scanner
                .should_parse_remotely(&source_artifact(root, "over.h"))
                .unwrap()
        );
        let _ = dir.delete_tree();
    }

    // Java: SpawnIncludeScanner.java:126 (with an output service that is not local-only, such as
    // the remote module's, a derived file is parsed remotely whatever its size; a source file is
    // still decided by its size).
    #[test]
    fn should_parse_remotely_derived_file_with_a_remote_output_service() {
        let dir = temp_dir("remote", &[("bazel-out/gen.h", 1), ("src.h", 1)]);
        let derived = Artifact::create_derived_artifact(
            ArtifactRoot::as_derived_root(&dir, RootType::OUTPUT, &["bazel-out"]),
            PathFragment::create("bazel-out/gen.h"),
            ActionLookupKeyRef(std::sync::Arc::new(BuildInfoKey)),
        );
        let source = source_artifact(Root::from_path(dir.clone()), "src.h");
        let remote = SpawnIncludeScanner::new(10);
        remote.set_output_service(false);
        assert!(remote.should_parse_remotely(&derived).unwrap());
        assert!(!remote.should_parse_remotely(&source).unwrap());
        assert!(!local(10).should_parse_remotely(&derived).unwrap());
        let _ = dir.delete_tree();
    }
}
