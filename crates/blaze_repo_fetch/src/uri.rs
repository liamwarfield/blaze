//! `java.net.URI` for the downloader. The one port of `java.net.URI` (its parser, getters,
//! `equals`/`hashCode` and the 7-argument constructor) is `blaze_bzlmod_model::java_uri`; this
//! module names it for the downloader's callers.

pub use blaze_bzlmod_model::java_uri::{JavaUri, UriSyntaxException, uri_list_to_string};
