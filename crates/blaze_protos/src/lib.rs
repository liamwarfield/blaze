//! Rust types for the Bazel protocol buffers whose bytes or JSON Blaze must reproduce, and
//! encoders that match Java protobuf byte for byte.
//!
//! The `.proto` sources are vendored under `proto/` (Bazel 9.3.2, remote-apis as vendored by
//! Bazel, googleapis at the commit Bazel's MODULE.bazel pins) and compiled by `build.rs` with
//! `protox` and `prost-build`.
//!
//! PORT: `proto/google/rpc/error_details.proto` is not the pinned googleapis commit's but the
//! one of Maven `com.google.api.grpc:proto-google-common-protos:2.51.0` (Bazel's
//! `maven_install.json`; jar sha256
//! 0b27938f3d28ccd6884945d7e4f75f4e26a677bbf3cd39bbcb694f130f782aa9, its resource
//! `google/rpc/error_details.proto` with sha256
//! 83b33955a74d0318035af732fc57ffa713b96054ef13862817e4c395f99347a8, byte for byte the same
//! resource as in the oracle's `A-server.jar`): the oracle runs that artifact's `google.rpc`
//! classes. The other vendored googleapis files, compared with the jar's resources, show no
//! skew in the descriptors (see `descriptors::tests::SKEW_BLAZE_ONLY`). Package `a.b` becomes module `a::b`
//! (`blaze_protos::blaze_query::Target`, `blaze_protos::tools::protos::SpawnExec`,
//! `blaze_protos::build_event_stream::BuildEvent`, ...).
//!
//! - Binary: use [`JavaMessage`] (`to_byte_array`, `write_to`, `write_delimited_to`,
//!   `write_message_field`), not `prost::Message::encode`. prost writes a oneof at the position
//!   of its lowest field number and drops default map keys and values; Java does neither.
//! - JSON: [`json::JsonFormat::printer`], a port of `com.google.protobuf.util.JsonFormat`.
//! - Text: [`text_format::printer`] and [`text_format::get_parser`], a port of
//!   `com.google.protobuf.TextFormat`, driven by the runtime descriptors of [`descriptors`].
//! - Map fields are `Vec<XxxEntry>` in insertion order (Java's `MapField` order); keep keys
//!   unique, as a Java map would.

/// `blaze_util::unported!`, with the same text: a not-yet-ported path fails loudly.
///
/// PORT: crate-local because blaze_util depends on blaze_protos, so this crate cannot use
/// blaze_util's macro. Defined before the modules so they see it.
macro_rules! unported {
    ($what:expr) => {
        panic!("blaze: not ported yet: {}", $what)
    };
    ($what:expr, $($arg:tt)+) => {
        panic!("blaze: not ported yet: {}: {}", $what, format_args!($($arg)+))
    };
}

pub mod descriptors;
pub mod dynamic_message;
pub mod java;
pub mod jdk;
pub mod json;
pub mod text_format;

pub use java::JavaMessage;

#[allow(
    clippy::all,
    clippy::pedantic,
    missing_docs,
    rustdoc::all,
    non_camel_case_types,
    unused_qualifications
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/_includes.rs"));
}

pub use generated::*;

#[allow(clippy::all, clippy::pedantic, deprecated)]
mod java_impls {
    include!(concat!(env!("OUT_DIR"), "/java_impls.rs"));
}

pub(crate) use java_impls::{any_entry, file_dependencies};
