//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaCcInfoProvider.java`: the
//! C++ libraries a Java target carries for its native dependencies.

use starlark::values::{Heap, OwnedFrozenValue, Value};

use super::{JavaWrapError, field_cast_error, frozen, get_value, owned_from};
use crate::testing::cpp::CcInfo;

/// Provides information about C++ libraries to be linked into Java targets.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCcInfoProvider.java:31 JavaCcInfoProvider
#[derive(Clone, Debug)]
pub struct JavaCcInfoProvider {
    cc_info: CcInfo,
    /// The wrapped struct, for the equality of `cc_info` (below).
    cc_info_struct: OwnedFrozenValue,
}

/// Java's record equality compares `ccInfo` by `CcInfo.equals`, which the test-side `CcInfo`
/// does not override (identity of the wrapper).
///
/// PORT: a Rust wrapper has no object identity; the identity of the wrapped struct stands in
/// for it.
impl PartialEq for JavaCcInfoProvider {
    fn eq(&self, other: &Self) -> bool {
        frozen(&self.cc_info_struct)
            .to_value()
            .ptr_eq(frozen(&other.cc_info_struct).to_value())
    }
}

impl Eq for JavaCcInfoProvider {}

impl JavaCcInfoProvider {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCcInfoProvider.java:31 JavaCcInfoProvider.ccInfo
    pub fn cc_info(&self) -> &CcInfo {
        &self.cc_info
    }

    /// `JavaCcInfoProvider.create(CcInfo.wrap(cc_info))`: Java's `create(CcInfo)` with the
    /// struct the `CcInfo` wraps (for the equality above).
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCcInfoProvider.java:38 JavaCcInfoProvider.create
    pub fn create(cc_info: OwnedFrozenValue) -> JavaCcInfoProvider {
        JavaCcInfoProvider {
            cc_info: CcInfo::wrap(cc_info.clone()),
            cc_info_struct: cc_info,
        }
    }

    /// The `cc_link_params_info` of a rules_java `JavaInfo` struct; `None` (Java `null`) when
    /// the field is unset.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCcInfoProvider.java:43 JavaCcInfoProvider.fromStarlarkJavaInfo
    pub(super) fn from_starlark_java_info<'v>(
        owner: &OwnedFrozenValue,
        java_info: Value<'v>,
        heap: Heap<'v>,
    ) -> Result<Option<JavaCcInfoProvider>, JavaWrapError> {
        // Java: javaInfo.getValue("cc_link_params_info", StarlarkInfo.class); the class type of
        // StarlarkInfo is StructApi's @StarlarkBuiltin, "struct".
        let Some(cc_info) = get_value(java_info, "cc_link_params_info", heap) else {
            return Ok(None);
        };
        if blaze_starlark::structs::StarlarkInfo::from_value(cc_info).is_none() {
            return Err(field_cast_error("cc_link_params_info", cc_info, "struct"));
        }
        Ok(Some(Self::create(owned_from(owner, cc_info))))
    }
}
