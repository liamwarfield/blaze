//! `SkyValue.debugPrint` of the REGISTERED_EXECUTION_PLATFORMS value (the Java `toString` that
//! `blaze dump --skyframe=value` prints). See `blaze_skyframe::dump::dump_values`.

use std::sync::Once;

use crate::toolchains::registered_execution_platforms::RegisteredExecutionPlatformsValue;

/// Registers the value's `debugPrint` (once per process).
pub fn register_debug_prints() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        blaze_skyframe::dump::register_to_string::<RegisteredExecutionPlatformsValue>(
            registered_execution_platforms_value_to_string,
        );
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
