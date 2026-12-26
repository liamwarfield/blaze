//! Port of `query2/cquery/CqueryThreadsafeCallback.java`: the state shared by cquery's output
//! formatter callbacks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_events::ExtendedEventHandler;
use blaze_optdefs::command::cquery_options::CqueryOptions;
use blaze_query::query::output::output_formatter::{OutputStream, TextWriter};
use blaze_query_engine::callback::IoExceptionSlot;
use blaze_sky_top::skyframe_executor::SkyframeExecutor;
use indexmap::IndexSet;

use crate::cquery::configured_target_query_environment::ConfiguredTargetQueryEnvironment;
use crate::cquery::cquery_options::CommonQueryOptionsView;

/// Parent class for cquery's output formatter callbacks.
///
/// Human-readable cquery outputters should output short configuration IDs via [`short_id`] for
/// easier reading. Machine-readable output, which are more focused on completeness, should
/// output full configuration checksums.
// Java: com/google/devtools/build/lib/query2/cquery/CqueryThreadsafeCallback.java:44 CqueryThreadsafeCallback
pub struct CqueryThreadsafeCallback<'a> {
    pub event_handler: Arc<dyn ExtendedEventHandler>,
    pub options: &'a CqueryOptions,
    /// Java `outputStream`.
    pub out: Option<OutputStream>,
    /// Java `printStream`: one `BufferedWriter(OutputStreamWriter(out))` (default charset,
    /// ISO-8859-1 on Bazel's server) over `out`, shared by everything the callback prints.
    pub print_stream: Option<Arc<TextWriter>>,
    // Skyframe calls incur a performance cost, even on cache hits. Consider this before exposing
    // direct executor access to child classes.
    skyframe_executor: &'a SkyframeExecutor,
    /// PORT: Java's `configCache` is a `ConcurrentHashMap` filled through `computeIfAbsent`
    /// (CqueryThreadsafeCallback.java:54-55, :110). The port of that class (blaze_query_engine's
    /// `JavaConcurrentHashMap`) models its iteration order on one thread and needs `&mut` and
    /// `JavaHashCode` keys; this cache is never iterated, so a locked `HashMap` stands in. By its
    /// stated contract (java/util/concurrent/ConcurrentHashMap.java:1707, JDK 25.0.2)
    /// `computeIfAbsent` is atomic as a whole, calls its function only when the key is absent,
    /// and stores no null result. Here the lock is held from the lookup through the Skyframe call
    /// to the insert, so the Skyframe call runs only for a key the map does not hold and no two
    /// such calls overlap, and an absent configuration is not stored.
    config_cache: Mutex<HashMap<BuildConfigurationKey, Arc<BuildConfigurationValue>>>,
    pub accessor: &'a ConfiguredTargetQueryEnvironment,
    /// PORT: Java's `result` (CqueryThreadsafeCallback.java:58) is a plain `ArrayList` of the one
    /// thread cquery evaluates on; the lock is there because the callback is `Sync` in Rust.
    /// `close` holds it while it prints the results, so it walks the list itself as Java does
    /// (CqueryThreadsafeCallback.java:93-95); the stream it prints to never calls back into this
    /// callback.
    result: Mutex<Vec<String>>,
    uniquify_results: bool,
    pub io_exception: IoExceptionSlot,
}

impl<'a> CqueryThreadsafeCallback<'a> {
    // Java: com/google/devtools/build/lib/query2/cquery/CqueryThreadsafeCallback.java:62 CqueryThreadsafeCallback.<init>
    pub fn new(
        event_handler: Arc<dyn ExtendedEventHandler>,
        options: &'a CqueryOptions,
        out: Option<OutputStream>,
        skyframe_executor: &'a SkyframeExecutor,
        accessor: &'a ConfiguredTargetQueryEnvironment,
        uniquify_results: bool,
    ) -> Self {
        // This code intentionally uses the platform default encoding.
        let print_stream = out
            .as_ref()
            .map(|out| Arc::new(TextWriter::new(out.clone())));
        CqueryThreadsafeCallback {
            event_handler,
            options,
            out,
            print_stream,
            skyframe_executor,
            config_cache: Mutex::new(HashMap::new()),
            accessor,
            result: Mutex::new(Vec::new()),
            uniquify_results,
            io_exception: IoExceptionSlot::new(),
        }
    }

    // Java: com/google/devtools/build/lib/query2/cquery/CqueryThreadsafeCallback.java:81 CqueryThreadsafeCallback.addResult
    pub fn add_result(&self, string: String) {
        self.result.lock().unwrap().push(string);
    }

    // Java: com/google/devtools/build/lib/query2/cquery/CqueryThreadsafeCallback.java:86 CqueryThreadsafeCallback.getResult
    pub fn get_result(&self) -> Vec<String> {
        self.result.lock().unwrap().clone()
    }

    // Java: com/google/devtools/build/lib/query2/cquery/CqueryThreadsafeCallback.java:91 CqueryThreadsafeCallback.close
    pub fn close(&self, fail_fast: bool) -> std::io::Result<()> {
        if !fail_fast {
            if let Some(print_stream) = &self.print_stream {
                let result = self.result.lock().unwrap();
                let results_to_print: Vec<&String> = if self.uniquify_results {
                    let set: IndexSet<&String> = result.iter().collect();
                    set.into_iter().collect()
                } else {
                    result.iter().collect()
                };
                let line_terminator = self.options.get_line_terminator();
                for s in results_to_print {
                    print_stream.append(s)?.append(line_terminator)?;
                }
                print_stream.flush()?;
            }
        }
        Ok(())
    }

    /// The configuration of a key (cached).
    // Java: com/google/devtools/build/lib/query2/cquery/CqueryThreadsafeCallback.java:102 CqueryThreadsafeCallback.getConfiguration
    pub fn get_configuration(
        &self,
        config_key: Option<&BuildConfigurationKey>,
    ) -> Option<Arc<BuildConfigurationValue>> {
        // Experiments querying:
        //     cquery --output=graph "deps(//src:main/java/com/google/devtools/build/lib:runtime)"
        // 10 times on a warm Blaze instance show 7% less total query time when using this cache
        // vs. calling Skyframe directly (and relying on Skyframe's cache).
        let config_key = config_key?;
        let mut config_cache = self.config_cache.lock().unwrap();
        if let Some(c) = config_cache.get(config_key) {
            return Some(c.clone());
        }
        let value = self
            .skyframe_executor
            .get_configuration_for_key(self.event_handler.clone(), config_key);
        if let Some(value) = &value {
            config_cache.insert(config_key.clone(), value.clone());
        }
        value
    }
}

/// Returns a user-friendly configuration identifier, using special IDs for null configurations.
// Java: com/google/devtools/build/lib/query2/cquery/CqueryThreadsafeCallback.java:117 CqueryThreadsafeCallback.shortId
pub fn short_id(config: Option<&Arc<BuildConfigurationValue>>) -> String {
    match config {
        None => "null".to_owned(),
        Some(config) => config.short_id(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes `printStream` writes for `s`.
    fn print_stream_bytes(s: &str) -> Vec<u8> {
        let bytes = Arc::new(parking_lot::Mutex::new(Vec::<u8>::new()));
        let out: OutputStream = bytes.clone();
        let print_stream = TextWriter::new(out);
        print_stream.append(s).unwrap();
        print_stream.flush().unwrap();
        std::mem::take(&mut *bytes.lock())
    }

    // The oracle's `cquery //:all --output=jsonproto` on the byte-strings workspace
    // (~/.cache/blaze/work/bytes-out/cquery_jsonproto.txt): the JSON holds
    // `internalToUnicode("//:fg_é")` = "//:fg_é" (U+00E9), which the default-charset writer
    // prints as the one byte E9; 🐷 (U+1F437) becomes '?'. Label output prints an internal
    // string's chars as its raw bytes.
    #[test]
    fn print_stream_bytes_is_latin1() {
        assert_eq!(print_stream_bytes("//:fg_\u{e9}"), b"//:fg_\xe9");
        assert_eq!(print_stream_bytes("\u{e9}\u{1f437}\u{fffd}"), b"\xe9??");
        assert_eq!(
            print_stream_bytes("//:fg_\u{c3}\u{a9} (a7a71fd)"),
            b"//:fg_\xc3\xa9 (a7a71fd)"
        );
    }
}
