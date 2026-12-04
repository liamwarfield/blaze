//! Java `hashCode()` of the keys whose `HashMap` iteration order Bazel's output depends on:
//! `String`, `Label` (with `PackageIdentifier`, `RepositoryName`), `ConfiguredTargetKey` and
//! `Artifact` (shared by blaze_sky_top's result-map orders and the `Actions` provider).
//!
//! PORT: java-hash-order (see blaze_sky_top `java_result_map_order`).

use blaze_actions::Artifact;
use blaze_actions::actions::action_lookup::ArtifactOwner;
use blaze_cmdline::{Label, PackageIdentifier, RepositoryName};

use crate::configured_target_key::ConfiguredTargetKey;

/// `String.hashCode()` of an internal string: Bazel holds names as Latin-1 strings of their
/// UTF-8 bytes, and so does Blaze (`blaze_util::string_encoding`: one char `<= U+00FF` per byte),
/// so each char is one UTF-16 unit, the byte. Checked against the oracle with non-ASCII target
/// names (review round 2, C-4).
// Java: java/lang/String.java String.hashCode
pub fn string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for c in s.chars() {
        let mut units = [0u16; 2];
        for unit in c.encode_utf16(&mut units) {
            h = h.wrapping_mul(31).wrapping_add(*unit as i32);
        }
    }
    h
}

/// `HashCodes.hashObjects(o1, ..., on)` (`Arrays.hashCode` of the hash codes; null is 0).
// Java: com/google/devtools/build/lib/util/HashCodes.java:46 HashCodes.hashObjects
pub fn hash_objects(hashes: &[i32]) -> i32 {
    let mut result: i32 = 1;
    for h in hashes {
        result = result.wrapping_mul(31).wrapping_add(*h);
    }
    result
}

/// `Boolean.hashCode(b)`.
pub fn boolean_hash_code(b: bool) -> i32 {
    if b { 1231 } else { 1237 }
}

/// `RepositoryName.hashCode()`: `hashObjects(name, contextRepoIfNotVisible,
/// didYouMeanSuffix)`.
///
/// PORT: the repository of a top-level target is visible (`contextRepoIfNotVisible` and
/// `didYouMeanSuffix` are null): a target in a repository that is not visible fails to load.
// Java: com/google/devtools/build/lib/cmdline/RepositoryName.java:167 RepositoryName.<init>
pub fn repository_name_hash_code(repository: &RepositoryName) -> i32 {
    hash_objects(&[string_hash_code(repository.get_name()), 0, 0])
}

/// `PackageIdentifier.hashCode()`: `hashObjects(repository, pkgName)`; a `PathFragment` hashes
/// as its normalized path string.
// Java: com/google/devtools/build/lib/cmdline/PackageIdentifier.java:142 PackageIdentifier.<init>
pub fn package_identifier_hash_code(package_identifier: &PackageIdentifier) -> i32 {
    hash_objects(&[
        repository_name_hash_code(package_identifier.get_repository()),
        string_hash_code(package_identifier.get_package_fragment().get_path_string()),
    ])
}

/// `Label.hashCode()`: `hashCode(name, packageIdentifier)`.
// Java: com/google/devtools/build/lib/cmdline/Label.java:642 Label.hashCode
pub fn label_hash_code(label: &Label) -> i32 {
    let result = 31i32.wrapping_add(string_hash_code(label.get_name()));
    31i32
        .wrapping_mul(result)
        .wrapping_add(package_identifier_hash_code(label.get_package_identifier()))
}

/// `ConfiguredTargetKey.hashCode()`: `computeHashCode(label, configurationKey,
/// executionPlatformLabel, shouldApplyRuleTransition)`. `BuildConfigurationKey.hashCode()` is
/// `options.hashCode()`, `31 + checksum().hashCode()`.
// Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetKey.java:320 ConfiguredTargetKey.computeHashCode
// Java: com/google/devtools/build/lib/analysis/config/BuildOptions.java:284 BuildOptions.hashCode
pub fn configured_target_key_hash_code(key: &ConfiguredTargetKey) -> i32 {
    let configuration_key_hash = key.get_configuration_key().map_or(0, |c| {
        31i32.wrapping_add(string_hash_code(c.get_options_checksum()))
    });
    let mut hash_code = hash_objects(&[
        label_hash_code(key.get_label()),
        configuration_key_hash,
        key.get_execution_platform_label()
            .map_or(0, label_hash_code),
    ]);
    if !key.should_apply_rule_transition() {
        hash_code = !hash_code;
    }
    hash_code
}

/// `Artifact.hashCode()`: a source artifact's is `execPath.hashCode()`; a derived artifact's is
/// `hashObjects(execPath, getOwnerToUseForHashCode(owner))`, its owner (an `ActionLookupKey`).
/// A `PathFragment` hashes as its normalized path string.
///
/// The outputs of a rule's actions (the only artifacts whose hash this port needs, the keys of
/// `ActionsProvider.create`) are owned by the rule's `ConfiguredTargetKey`.
// Java: com/google/devtools/build/lib/actions/Artifact.java:238 DerivedArtifact.<init>
// Java: com/google/devtools/build/lib/actions/Artifact.java:759 SourceArtifact.<init>
// Java: com/google/devtools/build/lib/vfs/PathFragment.java:501 PathFragment.hashCode
pub fn artifact_hash_code(artifact: &Artifact) -> i32 {
    let exec_path_hash = string_hash_code(artifact.get_exec_path().get_path_string());
    match artifact.get_artifact_owner() {
        ArtifactOwner::ActionLookupKey(owner) if !artifact.is_source_artifact() => {
            let key = owner
                .0
                .as_any()
                .downcast_ref::<ConfiguredTargetKey>()
                .expect("the output of a rule's action is owned by its ConfiguredTargetKey");
            hash_objects(&[exec_path_hash, configured_target_key_hash_code(key)])
        }
        _ if artifact.is_source_artifact() => exec_path_hash,
        other => panic!("IllegalStateException: a derived artifact owned by {other:?}"),
    }
}

/// `System.identityHashCode`: the accepted stand-in (the same as blaze_sky_loading's and
/// blaze_sky_exec's `debug_print`), derived from the object's address; fixed for the object's
/// life and different between live objects (Java's differs between runs too).
// Java (JDK): java/lang/Object.java Object.hashCode
pub fn identity_hash_code<T: ?Sized>(object: &T) -> u32 {
    let address = object as *const T as *const () as usize as u64;
    ((address >> 4) ^ (address >> 36)) as u32 & 0x7fff_ffff
}

/// `Object.toString()`: the class's binary name, `@` and the identity hash in hex.
// Java (JDK): java/lang/Object.java Object.toString
pub fn object_to_string<T: ?Sized>(class_name: &str, object: &T) -> String {
    format!("{class_name}@{:x}", identity_hash_code(object))
}
