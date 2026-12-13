//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java`: provider for C++
//! compilation and linking information.

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_cmdline::Label;
use blaze_collect::NestedSet;
use blaze_packages::rule_class::ProviderKey;
use blaze_rules::cpp::cc_compilation_context::CcCompilationContext;
use blaze_starlark::structs::StarlarkInfo;
use starlark::values::OwnedFrozenValue;

use super::{
    CcLinkingContext, LibraryToLink, check_starlark_info, frozen, get_starlark_info_value,
    get_value,
};

/// `CcInfo.PROVIDER.getKey()`: `CcInfo` of `@_builtins//:common/cc/cc_info.bzl`
/// (`BzlLoadValue.keyForBuiltins`).
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:43 CcInfo.CcInfoProvider
pub fn provider_key() -> ProviderKey {
    ProviderKey::Starlark {
        extension_label: Label::parse_canonical_unchecked("@_builtins//:common/cc/cc_info.bzl"),
        exported_name: "CcInfo".to_owned(),
    }
}

/// `CcInfo.RULES_CC_PROVIDER.getKey()`: `CcInfo` of `@rules_cc+//cc/private:cc_info.bzl`
/// (`BzlLoadValue.keyForBuild`).
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:57 CcInfo.RulesCcCcInfoProvider
pub fn rules_cc_provider_key() -> ProviderKey {
    ProviderKey::Starlark {
        extension_label: Label::parse_canonical_unchecked("@rules_cc+//cc/private:cc_info.bzl"),
        exported_name: "CcInfo".to_owned(),
    }
}

/// Provider for C++ compilation and linking information.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:30 CcInfo
#[derive(Clone, Debug)]
pub struct CcInfo {
    starlark_info: OwnedFrozenValue,
}

impl CcInfo {
    /// The target's `CcInfo` under `PROVIDER`, else under `RULES_CC_PROVIDER`; `None` (Java
    /// `null`) when it has neither.
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:34 CcInfo.get
    pub fn get(target: &ConfiguredTarget) -> Option<CcInfo> {
        // Java: StarlarkProviderWrapper.wrap of each provider, CcInfo.java:52 and :66
        // (`new CcInfo((StarlarkInfo) value)`).
        target
            .get(&provider_key())
            .or_else(|| target.get(&rules_cc_provider_key()))
            .map(CcInfo::wrap)
    }

    /// `CcInfo.wrap(StarlarkInfo)`; `starlark_info` must be a `StarlarkInfo` (Java's parameter
    /// type).
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:77 CcInfo.wrap
    pub fn wrap(starlark_info: OwnedFrozenValue) -> CcInfo {
        check_starlark_info(&starlark_info);
        CcInfo { starlark_info }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:81 CcInfo.getCcCompilationContext
    pub fn get_cc_compilation_context(&self) -> CcCompilationContext {
        let context = get_starlark_info_value(&self.starlark_info, "compilation_context")
            .unwrap_or_else(|e| panic!("java.lang.IllegalStateException: {e}"))
            // Java: CcCompilationContext.of(null) dereferences it.
            .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        let info = StarlarkInfo::from_value(frozen(&context).to_value())
            .expect("checked by get_starlark_info_value");
        CcCompilationContext::of(info)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:90 CcInfo.getCcLinkingContext
    pub fn get_cc_linking_context(&self) -> CcLinkingContext {
        let context = get_starlark_info_value(&self.starlark_info, "linking_context")
            .unwrap_or_else(|e| panic!("java.lang.IllegalStateException: {e}"))
            // PORT: Java's CcLinkingContext.of(null) wraps null and fails with a
            // NullPointerException at its first read; this fails at once.
            .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        CcLinkingContext::of(context)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:98 CcInfo.getCcDebugInfoContext
    pub fn get_cc_debug_info_context(&self) -> Option<OwnedFrozenValue> {
        get_starlark_info_value(&self.starlark_info, "_debug_context")
            .unwrap_or_else(|e| panic!("java.lang.IllegalStateException: {e}"))
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcInfo.java:106 CcInfo.getTransitiveCcNativeLibrariesForTests
    pub fn get_transitive_cc_native_libraries_for_tests(&self) -> NestedSet<LibraryToLink> {
        let libraries = get_value(&self.starlark_info, "_legacy_transitive_native_libraries")
            // Java: getValue(key, Depset.class) returns null, then `.getSet` dereferences it.
            .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        let v = frozen(&libraries).to_value();
        if blaze_starlark::depset::Depset::from_value(v).is_none() {
            // Java: StructImpl.getValue(key, Depset.class) (StructImpl.java:49);
            // Starlark.classType(Depset.class) is "depset".
            panic!(
                "java.lang.IllegalStateException: for _legacy_transitive_native_libraries field, \
                 got {}, want depset",
                v.get_type()
            );
        }
        let elements =
            super::depset_cast_starlark_info(&libraries, "_legacy_transitive_native_libraries")
                // Java: getSet(StarlarkInfo.class) throws TypeException; the IllegalStateException
                // carries its message.
                .unwrap_or_else(|e| panic!("java.lang.IllegalStateException: {e}"));
        LibraryToLink::wrap_set(elements)
    }
}
