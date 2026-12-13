//! `NetUtil`'s cache and `overrideHostnameSupplier` (Blaze-only test; Bazel has no NetUtilTest).
//! The cache is process-wide, so the whole sequence is one test in its own test binary.

use blaze_util::net_util::{get_cached_short_host_name, override_hostname_supplier};

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    match payload.downcast::<String>() {
        Ok(s) => *s,
        Err(payload) => payload
            .downcast::<&str>()
            .map(|s| s.to_string())
            .unwrap_or_default(),
    }
}

// Java: com/google/devtools/build/lib/util/NetUtil.java:58 NetUtil.overrideHostnameSupplier
// Java: com/google/devtools/build/lib/util/NetUtil.java:39 NetUtil.getCachedShortHostName
#[test]
fn override_then_cache_then_override_is_illegal() {
    // The last override before the first read wins.
    override_hostname_supplier(|| Some("first".to_owned()));
    // A null from the supplier is "unknown" (firstNonNull).
    override_hostname_supplier(|| None);
    assert_eq!(get_cached_short_host_name(), "unknown");
    // Computed at most once: the value stays.
    assert_eq!(get_cached_short_host_name(), "unknown");
    // checkState(hostname == null, "Hostname already set to %s", hostname)
    let payload = std::panic::catch_unwind(|| {
        override_hostname_supplier(|| Some("late".to_owned()));
    })
    .unwrap_err();
    assert_eq!(
        panic_message(payload),
        "java.lang.IllegalStateException: Hostname already set to unknown"
    );
    assert_eq!(get_cached_short_host_name(), "unknown");
}
