//! Port of `analysis/PseudoAction.java`.

use std::any::Any;

use blaze_actions::actions::action::{
    AbstractAction, Action, CommandLineError, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::{ActionKeyContext, ActionOwner, Artifact};
use blaze_collect::NestedSet;
use blaze_protos::JavaMessage;
use blaze_protos::blaze::{ExtraActionInfo, PythonInfo, SpawnInfo};
use blaze_util::Fingerprint;
use blaze_vfs::PathFragment;

use crate::rule::RuleContext;

/// The extension of `ExtraActionInfo` a pseudo action sets and its value (Java's
/// `Extension<ExtraActionInfo, InfoType> infoExtension` and `InfoType info`).
#[derive(Clone, Debug, PartialEq)]
pub enum PseudoActionInfo {
    /// `SpawnInfo.spawnInfo` (`StarlarkActionFactory.SPAWN_INFO`).
    Spawn(SpawnInfo),
    /// `PythonInfo.pythonInfo` (`PyCommon.PYTHON_INFO`).
    Python(PythonInfo),
}

impl PseudoActionInfo {
    /// `getInfo().toByteArray()`.
    fn to_byte_array(&self) -> Vec<u8> {
        match self {
            PseudoActionInfo::Spawn(info) => info.to_byte_array(),
            PseudoActionInfo::Python(info) => info.to_byte_array(),
        }
    }

    /// `builder.setExtension(infoExtension, info)`.
    fn set_on(&self, builder: &mut ExtraActionInfo) {
        match self {
            PseudoActionInfo::Spawn(info) => builder.spawn_info = Some(info.clone()),
            PseudoActionInfo::Python(info) => builder.python_info = Some(info.clone()),
        }
    }
}

/// An action that is inserted into the build graph only to provide info about rules to
/// extra_actions.
// Java: com/google/devtools/build/lib/analysis/PseudoAction.java:44 PseudoAction
#[derive(Debug)]
pub struct PseudoAction {
    base: AbstractAction,
    /// `uuid`: (least significant bits, most significant bits).
    uuid: (i64, i64),
    mnemonic: String,
    info: PseudoActionInfo,
}

impl PseudoAction {
    /// `uuid` is `UUID.fromString(s)` of a canonical UUID string.
    // Java: com/google/devtools/build/lib/analysis/PseudoAction.java:52 PseudoAction.<init>
    pub fn new(
        uuid: &str,
        owner: ActionOwner,
        inputs: NestedSet<Artifact>,
        outputs: Vec<Artifact>,
        mnemonic: String,
        info: PseudoActionInfo,
    ) -> PseudoAction {
        PseudoAction {
            base: AbstractAction::new(owner, inputs, outputs),
            uuid: parse_uuid(uuid),
            mnemonic,
            info,
        }
    }

    /// [`PseudoAction::new`] with the UUID as (least significant bits, most significant bits).
    pub fn with_uuid_bits(
        uuid: (i64, i64),
        owner: ActionOwner,
        inputs: NestedSet<Artifact>,
        outputs: Vec<Artifact>,
        mnemonic: String,
        info: PseudoActionInfo,
    ) -> PseudoAction {
        PseudoAction {
            base: AbstractAction::new(owner, inputs, outputs),
            uuid,
            mnemonic,
            info,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/PseudoAction.java:95 PseudoAction.getInfo
    pub fn get_info(&self) -> &PseudoActionInfo {
        &self.info
    }

    // Java: com/google/devtools/build/lib/analysis/PseudoAction.java:105 PseudoAction.getDummyOutput
    pub fn get_dummy_output(rule_context: &RuleContext) -> Artifact {
        rule_context.get_package_relative_artifact(
            &PathFragment::create(&format!(
                "{}.extra_action_dummy",
                rule_context.get_label().get_name()
            )),
            &rule_context.get_genfiles_directory(),
        )
    }
}

/// `UUID.fromString(s)`: (least significant bits, most significant bits) of a canonical UUID.
fn parse_uuid(s: &str) -> (i64, i64) {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    assert_eq!(
        hex.len(),
        32,
        "IllegalArgumentException: Invalid UUID string: {s}"
    );
    let most = u64::from_str_radix(&hex[..16], 16).expect("UUID") as i64;
    let least = u64::from_str_radix(&hex[16..], 16).expect("UUID") as i64;
    (least, most)
}

/// `UUID.nameUUIDFromBytes(name)`: the version 3 (MD5) UUID of the bytes, as (least
/// significant bits, most significant bits).
// Java: java/util/UUID.java UUID.nameUUIDFromBytes
pub fn name_uuid_from_bytes(name: &[u8]) -> (i64, i64) {
    use md5::Digest as _;
    let mut md5_bytes = md5::Md5::digest(name).to_vec();
    md5_bytes[6] &= 0x0f; // keep only the low nibble of byte 6
    md5_bytes[6] |= 0x30; // high nibble 3: the MD5 name-based kind
    md5_bytes[8] &= 0x3f; // drop the two top bits of byte 8
    md5_bytes[8] |= 0x80; // top bits 10: the RFC 4122 layout
    let most = i64::from_be_bytes(md5_bytes[0..8].try_into().unwrap());
    let least = i64::from_be_bytes(md5_bytes[8..16].try_into().unwrap());
    (least, most)
}

impl Action for PseudoAction {
    fn java_class_name(&self) -> &'static str {
        "com.google.devtools.build.lib.analysis.PseudoAction"
    }

    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    // Java: com/google/devtools/build/lib/analysis/PseudoAction.java:82 PseudoAction.getMnemonic
    fn get_mnemonic(&self) -> String {
        self.mnemonic.clone()
    }

    // Java: com/google/devtools/build/lib/analysis/PseudoAction.java:87 PseudoAction.computeKey
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        fp: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        fp.add_uuid(self.uuid.0, self.uuid.1);
        fp.add_bytes(&self.info.to_byte_array());
        Ok(())
    }

    // Java: com/google/devtools/build/lib/analysis/PseudoAction.java:100 PseudoAction.getExtraActionInfo
    fn get_extra_action_info(
        &self,
        action_key_context: &ActionKeyContext,
    ) -> Result<ExtraActionInfo, CommandLineError> {
        let mut builder = blaze_actions::actions::action::abstract_get_extra_action_info(
            self,
            action_key_context,
        )?;
        self.info.set_on(&mut builder);
        Ok(builder)
    }
}

#[cfg(test)]
mod tests {
    use super::{name_uuid_from_bytes, parse_uuid};

    /// `UUID.nameUUIDFromBytes("".getBytes())` is d41d8cd9-8f00-3204-a980-0998ecf8427e (the MD5
    /// of the empty string with version 3 and the IETF variant set).
    #[test]
    fn name_uuid_from_bytes_of_empty_input() {
        let (least, most) = name_uuid_from_bytes(b"");
        assert_eq!(
            (least, most),
            parse_uuid("d41d8cd9-8f00-3204-a980-0998ecf8427e")
        );
    }

    /// `UUID.fromString("8d720129-bc1a-481f-8c4c-dbe11dcef319")`: most significant bits
    /// 0x8d720129bc1a481f, least 0x8c4cdbe11dcef319.
    #[test]
    fn parse_uuid_splits_most_and_least_significant_bits() {
        let (least, most) = parse_uuid("8d720129-bc1a-481f-8c4c-dbe11dcef319");
        assert_eq!(most as u64, 0x8d72_0129_bc1a_481f);
        assert_eq!(least as u64, 0x8c4c_dbe1_1dce_f319);
    }
}
