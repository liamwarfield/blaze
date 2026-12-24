//! Conversion between the two ports of `actions/ArtifactRoot.java`: the output-directory roots
//! `blaze_build_config` creates for configurations (`output_directories::ArtifactRoot`, derived
//! roots only) and the full `blaze_actions::ArtifactRoot` that artifacts carry.
//!
//! Java has one class; `BuildConfigurationValue.getBinDirectory(...)` returns the same object
//! artifacts use. Both Rust types compare structurally, so converting on each call is equivalent.

use blaze_actions::actions::artifact_root::{ArtifactRoot, RootType};
use blaze_build_config::output_directories::{
    ArtifactRoot as ConfigArtifactRoot, RootType as ConfigRootType,
};

/// The `blaze_actions` root type of a configuration root type (same Java enum constants).
fn to_actions_root_type(t: ConfigRootType) -> RootType {
    match t {
        ConfigRootType::OUTPUT => RootType::OUTPUT,
        ConfigRootType::SIBLING_MAIN_OUTPUT => RootType::SIBLING_MAIN_OUTPUT,
        ConfigRootType::SIBLING_EXTERNAL_OUTPUT => RootType::SIBLING_EXTERNAL_OUTPUT,
    }
}

/// Converts a configuration's derived root to the `blaze_actions` root: the same
/// `ArtifactRoot.asDerivedRoot(execRoot, rootType, execPath)`.
/// Cached per `(file_system, root_path, exec_path, root_type)` so all targets in a configuration
/// share one `ArtifactRoot` `Arc` instead of allocating one per `declare_file` / `get_bin_directory`.
// Java: com/google/devtools/build/lib/actions/ArtifactRoot.java:135 ArtifactRoot.asDerivedRoot
pub fn to_actions_root(root: &ConfigArtifactRoot) -> ArtifactRoot {
    use blaze_util::FastHashMap as HashMap;
    use std::sync::{Arc, LazyLock};
    type Key = (usize, String, String, ConfigRootType);
    static CACHE: LazyLock<parking_lot::Mutex<HashMap<Key, ArtifactRoot>>> =
        LazyLock::new(|| parking_lot::Mutex::new(HashMap::default()));
    let fs_ptr = Arc::as_ptr(root.get_root_path().get_file_system()) as *const () as usize;
    let key: Key = (
        fs_ptr,
        root.get_root_path().get_path_string().to_owned(),
        root.get_exec_path().get_path_string().to_owned(),
        root.get_root_type(),
    );
    {
        let cache = CACHE.lock();
        if let Some(existing) = cache.get(&key) {
            return existing.clone();
        }
    }
    let exec_path = root.get_exec_path().clone();
    // The root path is `execRoot.getRelative(execPath)`: strip the exec path's segments.
    let mut exec_root = root.get_root_path().clone();
    for _ in 0..exec_path.segment_count() {
        exec_root = exec_root
            .get_parent_directory()
            .expect("derived root path is below its exec root");
    }
    let actions_root = ArtifactRoot::as_derived_root_fragment(
        &exec_root,
        to_actions_root_type(root.get_root_type()),
        exec_path,
    );
    let mut cache = CACHE.lock();
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(key, actions_root.clone());
    actions_root
}

/// Alias of [`to_actions_root`] (the name the Starlark layer uses).
pub fn to_actions_artifact_root(root: &ConfigArtifactRoot) -> ArtifactRoot {
    to_actions_root(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_bin_root() {
        let fs = blaze_vfs::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256);
        let exec_root = blaze_vfs::Path::create_from_str("/execroot/_main", &fs);
        let config_root = ConfigArtifactRoot::as_derived_root(
            &exec_root,
            ConfigRootType::OUTPUT,
            &["bazel-out", "k8-fastbuild", "bin"],
        );
        let root = to_actions_root(&config_root);
        assert_eq!(root.get_exec_path_string(), "bazel-out/k8-fastbuild/bin");
        assert_eq!(root.get_root_type(), RootType::OUTPUT);
        assert_eq!(
            root.get_root().as_path().unwrap().get_path_string(),
            "/execroot/_main/bazel-out/k8-fastbuild/bin"
        );
    }
}
