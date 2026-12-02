//! Port of the Android parts of `rules/android` that remain in Bazel: the `android_common`
//! toplevel (`AndroidStarlarkCommon.java`) and its helpers (`AndroidCommon.java`).

pub mod android_common;
pub mod android_starlark_common;

pub use android_starlark_common::{AndroidStarlarkCommon, android_common_value};
