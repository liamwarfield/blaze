//! Port of `lib/remote/Store.java`.
//!
//! PORT: the enum lives in `blaze_exec::remote::store`, with the `lib/actions` upload events that
//! carry it (the UI subscriber reads them without depending on this crate); this re-exports it.

pub use blaze_exec::remote::store::Store;
