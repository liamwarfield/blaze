//! `ACTION_KEY_UNIQUIFIER` from the process's system properties, in a test binary of its own: the
//! properties are set once per process, and this one sets `-DACTION_KEY_UNIQUIFIER=1` before any
//! action is built.
//!
//! The oracle with that flag (server-5's system-property record 66591d1b, case uq1) gives //:g of
//! its workspace a key other than the one without it (case base); that the int reaches the key is
//! ActionKeyComputer.java:56 (`addInt(ACTION_KEY_UNIQUIFIER)` last).

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};

use blaze_actions::actions::action::action_key_uniquifier;
use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::actions::platform_info::empty_platform_info;
use blaze_actions::analysis::actions::file_write_action::FileWriteAction;
use blaze_actions::{
    Action, ActionKeyContext, ActionLookupKeyRef, ActionOwner, Artifact, ArtifactRoot, RootType,
};
use blaze_cmdline::Label;
use blaze_events::location::Location;
use blaze_util::Fingerprint;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, UnixFileSystem};
use indexmap::IndexMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NullArtifactOwner;

impl fmt::Display for NullArtifactOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NULL_ARTIFACT_OWNER")
    }
}

impl ActionLookupKey for NullArtifactOwner {
    fn get_label(&self) -> Option<Label> {
        Some(Label::parse_canonical("//null/action:owner").unwrap())
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "NULL_ARTIFACT_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<NullArtifactOwner>()
    }
    fn key_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `ActionsTestUtil.NULL_ACTION_OWNER`.
fn null_action_owner() -> ActionOwner {
    ActionOwner::create_dummy(
        Some(Label::parse_canonical("//null/action:owner").unwrap()),
        Location::new("dummy-file", 0, 0),
        "dummy-kind",
        "dummy-configuration-mnemonic",
        "dummy-configuration",
        None,
        false,
        Some(empty_platform_info()),
        Vec::new(),
        IndexMap::new(),
    )
}

/// `getBinArtifactWithNoOwner(rootRelativePath)`.
fn get_bin_artifact_with_no_owner(root_relative_path: &str) -> Artifact {
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let exec_root = Path::create(PathFragment::create("/execroot/_main"), &fs);
    let root = ArtifactRoot::as_derived_root(
        &exec_root,
        RootType::OUTPUT,
        &["bazel-out", "k8-fastbuild", "bin"],
    );
    let exec_path = root.get_exec_path().get_relative_str(root_relative_path);
    Artifact::create_derived_artifact(root, exec_path, ActionLookupKeyRef::new(NullArtifactOwner))
}

/// The key `getKey` computes for `action`, with `uniquifier` as its last int, built by hand along
/// ActionKeyComputer.java:40-56.
fn key_with_uniquifier(action: &dyn Action, ctx: &ActionKeyContext, uniquifier: i32) -> String {
    let mut fp = Fingerprint::new();
    action.compute_key(ctx, None, &mut fp).unwrap();
    match action.get_execution_platform() {
        None => {
            fp.add_boolean(false);
        }
        Some(execution_platform) => {
            fp.add_boolean(true);
            execution_platform.add_to(&mut fp);
        }
    }
    let exec_properties = action.get_exec_properties();
    fp.add_string_map(
        exec_properties
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str())),
    );
    fp.add_int(uniquifier);
    fp.hex_digest_and_reset()
}

#[test]
fn blaze_only_the_property_is_the_last_int_of_every_action_key() {
    assert!(
        blaze_util::system_properties::init_from_jvm_flags(&[
            "-DACTION_KEY_UNIQUIFIER=1".to_owned()
        ]),
        "the system properties were read before this test set them"
    );
    let action = FileWriteAction::create_from_context(
        null_action_owner(),
        get_bin_artifact_with_no_owner("out.txt"),
        "contents".to_owned(),
        false,
    );
    assert_eq!(action_key_uniquifier(), 1);
    let ctx = ActionKeyContext::new();
    let key = action.get_key(&ctx, None).unwrap();
    assert_eq!(key, key_with_uniquifier(&action, &ctx, 1));
    assert_ne!(key, key_with_uniquifier(&action, &ctx, 0));
}
