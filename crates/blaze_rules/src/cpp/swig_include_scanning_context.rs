//! `SwigIncludeScanningContext`, the action context of include scanning for SWIG actions
//! (implemented by `includescanning::SwigIncludeScanningContextImpl`).

/// Context for include scanning of SWIG files.
// Java: com/google/devtools/build/lib/rules/cpp/SwigIncludeScanningContext.java:34 SwigIncludeScanningContext
// PORT: skipped, no caller in src/main/java at the pin (no rule of Bazel's creates a SWIG action): SwigIncludeScanningContext.extractSwigIncludes
pub trait SwigIncludeScanningContext: Send + Sync {}
