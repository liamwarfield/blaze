//! `SkyValue.debugPrint` of the TOOLCHAIN_RESOLUTION value (the Java `toString` that
//! `blaze dump --skyframe=value` prints). See `blaze_skyframe::dump::dump_values`.

use std::sync::Once;

use blaze_packages::rule_class::ToolchainTypeRequirement;

use crate::toolchains::no_matching_platform_data::NoMatchingPlatformData;
use crate::toolchains::toolchain_context::ToolchainContext;
use crate::toolchains::unloaded_toolchain_context::UnloadedToolchainContextImpl;

/// Registers the value's `debugPrint` (once per process).
pub fn register_debug_prints() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        blaze_skyframe::dump::register_to_string::<UnloadedToolchainContextImpl>(
            unloaded_toolchain_context_to_string,
        );
        // The precomputed coverage report actions (CoverageReportFunction.COVERAGE_REPORT_KEY).
        crate::coverage_report_value::register_debug_print();
        // CONFIGURED_TARGET and BUILD_INFO.
        crate::configured_target_value::register_debug_print();
        crate::analysis_services::register_workspace_status_value_debug_print();
        // ASPECT, LOAD_ASPECTS and TOP_LEVEL_ASPECTS.
        crate::aspect_value::register_debug_print();
        crate::aspect_key_creator::register_debug_prints();
    });
}

/// A record: `ToolchainTypeRequirement[toolchainType=.., mandatory=.., ignoreIfInvalid=..]`.
// Java: com/google/devtools/build/lib/analysis/config/ToolchainTypeRequirement.java:35 ToolchainTypeRequirement
fn toolchain_type_requirement(r: &ToolchainTypeRequirement) -> String {
    format!(
        "ToolchainTypeRequirement[toolchainType={}, mandatory={}, ignoreIfInvalid={}]",
        r.toolchain_type, r.mandatory, r.ignore_if_invalid
    )
}

fn java_list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(", "))
}

/// An AutoValue: `NoMatchingPlatformData{toolchainTypes=[..], availableExecutionPlatformKeys=[..],
/// targetPlatformKey=..}`.
// Java: com/google/devtools/build/lib/skyframe/toolchains/NoMatchingPlatformData.java:27 NoMatchingPlatformData
fn no_matching_platform_data(d: &NoMatchingPlatformData) -> String {
    format!(
        "NoMatchingPlatformData{{toolchainTypes={}, availableExecutionPlatformKeys={}, \
         targetPlatformKey={:?}}}",
        java_list(d.toolchain_types.iter().map(toolchain_type_requirement)),
        java_list(
            d.available_execution_platform_keys
                .iter()
                .map(|k| format!("{k:?}"))
        ),
        d.target_platform_key
    )
}

/// An AutoValue: `UnloadedToolchainContextImpl{key=.., executionPlatform=.., targetPlatform=..,
/// toolchainTypes=[..], toolchainTypeToResolved={..}, requestedLabelToToolchainType={..},
/// errorData=..}`. `toolchainTypeToResolved` is an `ImmutableSetMultimap`, printed as
/// `{type=[label, ..], ..}` by key in insertion order.
// Java: com/google/devtools/build/lib/skyframe/toolchains/UnloadedToolchainContextImpl.java UnloadedToolchainContextImpl
fn unloaded_toolchain_context_to_string(c: &UnloadedToolchainContextImpl) -> String {
    let mut multimap: Vec<(String, Vec<String>)> = Vec::new();
    for (t, label) in c.toolchain_type_to_resolved() {
        let key = t.to_string();
        match multimap.iter_mut().find(|(k, _)| *k == key) {
            Some((_, labels)) => labels.push(label.to_string()),
            None => multimap.push((key, vec![label.to_string()])),
        }
    }
    let multimap: Vec<String> = multimap
        .into_iter()
        .map(|(k, labels)| format!("{k}={}", java_list(labels)))
        .collect();
    let requested: Vec<String> = c
        .requested_label_to_toolchain_type()
        .iter()
        .map(|(l, t)| format!("{l}={t}"))
        .collect();
    format!(
        "UnloadedToolchainContextImpl{{key={:?}, executionPlatform={}, targetPlatform={}, \
         toolchainTypes={}, toolchainTypeToResolved={{{}}}, requestedLabelToToolchainType={{{}}}, \
         errorData={}}}",
        c.key(),
        c.execution_platform(),
        c.target_platform(),
        java_list(c.toolchain_types().iter().map(toolchain_type_requirement)),
        multimap.join(", "),
        requested.join(", "),
        c.error_data()
            .map(no_matching_platform_data)
            .unwrap_or_else(|| "null".to_owned())
    )
}
