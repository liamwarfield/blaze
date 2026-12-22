//! `SkyValue.debugPrint` of the REGISTERED_EXECUTION_PLATFORMS, REGISTERED_TOOLCHAINS,
//! SINGLE_TOOLCHAIN_RESOLUTION and FLAG_SET values (the Java `toString` that
//! `blaze dump --skyframe=value` prints). See `blaze_skyframe::dump::dump_values`.

use std::sync::Once;

use blaze_analysis::platform::declared_toolchain_info::DeclaredToolchainInfo;

use crate::toolchains::registered_execution_platforms::RegisteredExecutionPlatformsValue;
use crate::toolchains::registered_toolchains::RegisteredToolchainsValue;
use crate::toolchains::single_toolchain_resolution::SingleToolchainResolutionValue;

/// Registers the value's `debugPrint` (once per process).
pub fn register_debug_prints() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        blaze_skyframe::dump::register_to_string::<RegisteredExecutionPlatformsValue>(
            registered_execution_platforms_value_to_string,
        );
        blaze_skyframe::dump::register_to_string::<RegisteredToolchainsValue>(
            registered_toolchains_value_to_string,
        );
        blaze_skyframe::dump::register_to_string::<SingleToolchainResolutionValue>(
            single_toolchain_resolution_value_to_string,
        );
        // No toString or hashCode of its own: Object.toString (PORT: java-identity-hash).
        // Java: com/google/devtools/build/lib/skyframe/config/FlagSetValue.java:34 FlagSetValue
        blaze_skyframe::dump::register_to_string::<crate::flag_set_function::FlagSetValue>(|v| {
            blaze_analysis::java_hash_codes::object_to_string(
                "com.google.devtools.build.lib.skyframe.config.FlagSetValue",
                v,
            )
        });
    });
}

/// A record: `RegisteredExecutionPlatformsValue[registeredExecutionPlatformKeys=[..],
/// rejectedPlatforms=null|{label=reason, ..}]`.
// Java: com/google/devtools/build/lib/skyframe/toolchains/RegisteredExecutionPlatformsValue.java:42 RegisteredExecutionPlatformsValue
fn registered_execution_platforms_value_to_string(v: &RegisteredExecutionPlatformsValue) -> String {
    let keys: Vec<String> = v
        .registered_execution_platform_keys
        .iter()
        .map(|k| format!("{k:?}"))
        .collect();
    let rejected = match &v.rejected_platforms {
        None => "null".to_owned(),
        Some(m) => {
            let entries: Vec<String> = m.iter().map(|(l, r)| format!("{l}={r}")).collect();
            format!("{{{}}}", entries.join(", "))
        }
    };
    format!(
        "RegisteredExecutionPlatformsValue[registeredExecutionPlatformKeys=[{}], \
         rejectedPlatforms={rejected}]",
        keys.join(", ")
    )
}

/// A record: `DeclaredToolchainInfo[toolchainType=.., execConstraints=.., targetConstraints=..,
/// targetSettings=[..], targetLabel=.., resolvedToolchainLabel=..]`. `ToolchainTypeInfo` and
/// `ConstraintCollection` print their Starlark `repr`, `ConfigMatchingProvider` its label.
// Java: com/google/devtools/build/lib/analysis/platform/DeclaredToolchainInfo.java:43 DeclaredToolchainInfo
fn declared_toolchain_info_to_string(d: &DeclaredToolchainInfo) -> String {
    let settings: Vec<String> = d.target_settings().iter().map(|s| s.to_string()).collect();
    format!(
        "DeclaredToolchainInfo[toolchainType={}, execConstraints={}, targetConstraints={}, \
         targetSettings=[{}], targetLabel={}, resolvedToolchainLabel={}]",
        d.toolchain_type(),
        d.exec_constraints(),
        d.target_constraints(),
        settings.join(", "),
        d.target_label(),
        d.resolved_toolchain_label()
    )
}

/// A record: `RegisteredToolchainsValue[registeredToolchains=[..], rejectedToolchains=null|
/// {type={toolchain=reason, ..}, ..}]` (`ImmutableTable.toString` is its row map's).
// Java: com/google/devtools/build/lib/skyframe/toolchains/RegisteredToolchainsValue.java:42 RegisteredToolchainsValue
fn registered_toolchains_value_to_string(v: &RegisteredToolchainsValue) -> String {
    let toolchains: Vec<String> = v
        .registered_toolchains
        .iter()
        .map(declared_toolchain_info_to_string)
        .collect();
    let rejected = match &v.rejected_toolchains {
        None => "null".to_owned(),
        Some(rows) => {
            let rows: Vec<String> = rows
                .iter()
                .map(|(row, cells)| {
                    let cells: Vec<String> =
                        cells.iter().map(|(c, r)| format!("{c}={r}")).collect();
                    format!("{row}={{{}}}", cells.join(", "))
                })
                .collect();
            format!("{{{}}}", rows.join(", "))
        }
    };
    format!(
        "RegisteredToolchainsValue[registeredToolchains=[{}], rejectedToolchains={rejected}]",
        toolchains.join(", ")
    )
}

/// A record: `SingleToolchainResolutionValue[toolchainType=.., availableToolchainLabels={key=label,
/// ..}]`.
// Java: com/google/devtools/build/lib/skyframe/toolchains/SingleToolchainResolutionValue.java:46 SingleToolchainResolutionValue
fn single_toolchain_resolution_value_to_string(v: &SingleToolchainResolutionValue) -> String {
    let labels: Vec<String> = v
        .available_toolchain_labels
        .iter()
        .map(|(k, l)| format!("{k:?}={l}"))
        .collect();
    format!(
        "SingleToolchainResolutionValue[toolchainType={}, availableToolchainLabels={{{}}}]",
        v.toolchain_type,
        labels.join(", ")
    )
}
