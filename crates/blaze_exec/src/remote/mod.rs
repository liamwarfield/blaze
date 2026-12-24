//! The `lib/remote` types that `lib/actions` names.
//!
//! PORT: Java's `lib/actions` upload events (`ActionUploadStartedEvent`,
//! `ActionUploadFinishedEvent`) carry a `lib/remote/Store`. `blaze_remote` sits above this crate,
//! and the UI subscriber (`blaze_buildtool`) that unpacks those events does not depend on it, so
//! `Store` lives here and `blaze_remote::store` re-exports it.

pub mod store;
