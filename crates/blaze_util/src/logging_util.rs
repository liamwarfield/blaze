//! `LoggingUtil`: the process-wide remote logger, and the calls that send it a record.
//!
//! At the pin the only logger ever installed is the runtime's test crash logger
//! (`BlazeRuntime.getTestCrashLogger`, installed when the server runs inside a test); outside a
//! test no logger is installed and [`log_to_remote`] does nothing.
//!
//! PORT: Java keeps a `Future<Logger>`. Its only producer at the pin is
//! `Futures.immediateFuture` (BlazeRuntime.java:1603 and the tests), so the slot holds the logger
//! itself.

use std::sync::{Arc, Mutex};

use crate::server_logger::Level;

/// The record a remote logger receives: the `LogRecord` that [`log_to_remote`] or
/// [`log_to_remote_with_values`] hands to `Logger.log`, as far as a handler at the pin reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteLogRecord<'a> {
    pub level: Level,
    pub message: &'a str,
    /// The cause's text (`toString()`), as causes are carried elsewhere in the port; `None` for
    /// a null trace.
    pub thrown: Option<&'a str>,
    /// The record's parameters: `None` from [`log_to_remote`] (the record `Logger.log(level,
    /// msg, thrown)` makes has none), `Some(values)` from [`log_to_remote_with_values`], empty
    /// when no values are given.
    pub parameters: Option<&'a [&'a str]>,
    /// [`SOURCE_CLASS_NAME`] in every record.
    pub source_class_name: &'static str,
    /// [`SOURCE_METHOD_NAME`] in every record.
    pub source_method_name: &'static str,
}

/// The source class of every record: the JDK takes the caller of `Logger.log`, which is
/// `LoggingUtil.logToRemote` in both forms. Shown by `scripts/remote-logger-probe` (output:
/// ~/.cache/blaze/work/sweep-2/probe-remote-logger/output.txt).
pub const SOURCE_CLASS_NAME: &str = "com.google.devtools.build.lib.util.LoggingUtil";

/// The source method of every record (see [`SOURCE_CLASS_NAME`]).
pub const SOURCE_METHOD_NAME: &str = "logToRemote";

/// A `java.util.logging.Logger` installed as the remote logger. It receives every record; a
/// logger that filters by level does so itself.
pub trait RemoteLogger: Send + Sync {
    fn log(&self, record: &RemoteLogRecord<'_>);
}

// Java: com/google/devtools/build/lib/util/LoggingUtil.java:34 LoggingUtil.remoteLogger
static REMOTE_LOGGER: Mutex<Option<Arc<dyn RemoteLogger>>> = Mutex::new(None);

fn slot() -> std::sync::MutexGuard<'static, Option<Arc<dyn RemoteLogger>>> {
    REMOTE_LOGGER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Installs the remote logger. Only one install is allowed.
// Java: com/google/devtools/build/lib/util/LoggingUtil.java:43 LoggingUtil.installRemoteLogger
pub fn install_remote_logger(logger: Arc<dyn RemoteLogger>) {
    let mut slot = slot();
    crate::check_state!(slot.is_none());
    *slot = Some(logger);
}

/// Installs the remote logger, or removes it with `None`, without the check of
/// [`install_remote_logger`]: tests of one process install it more than once.
// Java: com/google/devtools/build/lib/util/LoggingUtil.java:52 LoggingUtil.installRemoteLoggerForTesting
pub fn install_remote_logger_for_testing(logger: Option<Arc<dyn RemoteLogger>>) {
    *slot() = logger;
}

/// The installed logger, if any.
// Java: com/google/devtools/build/lib/util/LoggingUtil.java:58 LoggingUtil.getRemoteLogger
pub fn get_remote_logger() -> Option<Arc<dyn RemoteLogger>> {
    // PORT: skipped, not reachable at the pin: the installed future is always already completed (the module doc), so the branch at :61-63 that wraps its ExecutionException never runs: LoggingUtil.getRemoteLogger
    slot().clone()
}

/// Sends a record without parameters to the installed logger; nothing without one.
// Java: com/google/devtools/build/lib/util/LoggingUtil.java:69 LoggingUtil.logToRemote
pub fn log_to_remote(level: Level, msg: &str, trace: Option<&str>) {
    if let Some(logger) = get_remote_logger() {
        logger.log(&RemoteLogRecord {
            level,
            message: msg,
            thrown: trace,
            parameters: None,
            source_class_name: SOURCE_CLASS_NAME,
            source_method_name: SOURCE_METHOD_NAME,
        });
    }
}

/// Sends a record whose parameters are `values` to the installed logger; nothing without one.
// Java: com/google/devtools/build/lib/util/LoggingUtil.java:85 LoggingUtil.logToRemote
pub fn log_to_remote_with_values(level: Level, msg: &str, trace: Option<&str>, values: &[&str]) {
    if let Some(logger) = get_remote_logger() {
        logger.log(&RemoteLogRecord {
            level,
            message: msg,
            thrown: trace,
            parameters: Some(values),
            source_class_name: SOURCE_CLASS_NAME,
            source_method_name: SOURCE_METHOD_NAME,
        });
    }
}

/// Serializes the tests of this crate that install a remote logger (the slot is process-wide).
#[cfg(test)]
pub(crate) static TEST_SLOT_LOCK: Mutex<()> = Mutex::new(());

/// A logger that keeps a copy of each record it receives.
#[cfg(test)]
pub(crate) mod capture {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Owned {
        pub level: Level,
        pub message: String,
        pub thrown: Option<String>,
        pub parameters: Option<Vec<String>>,
        pub source_class_name: String,
        pub source_method_name: String,
    }

    #[derive(Default)]
    pub(crate) struct Capture(pub Mutex<Vec<Owned>>);

    impl RemoteLogger for Capture {
        fn log(&self, r: &RemoteLogRecord<'_>) {
            self.0.lock().unwrap().push(Owned {
                level: r.level,
                message: r.message.to_owned(),
                thrown: r.thrown.map(str::to_owned),
                parameters: r
                    .parameters
                    .map(|p| p.iter().map(|s| (*s).to_owned()).collect()),
                source_class_name: r.source_class_name.to_owned(),
                source_method_name: r.source_method_name.to_owned(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::capture::{Capture, Owned};
    use super::*;

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        TEST_SLOT_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Both forms reach an installed logger with their level, message, cause and values, and
    /// the source `LoggingUtil#logToRemote`; the three-argument form has no parameters.
    #[test]
    fn blaze_only_installed_logger_receives_the_record() {
        let _guard = lock();
        let capture = Arc::new(Capture::default());
        install_remote_logger_for_testing(Some(capture.clone()));
        log_to_remote(
            Level::Warning,
            "three-argument form",
            Some("java.lang.IllegalStateException: cause"),
        );
        log_to_remote_with_values(
            Level::Severe,
            "varargs form",
            Some("java.lang.RuntimeException: x"),
            &["v1", "v2"],
        );
        log_to_remote_with_values(Level::Warning, "varargs form, no values", None, &[]);
        install_remote_logger_for_testing(None);
        let got = capture.0.lock().unwrap().clone();
        let record =
            |level, message: &str, thrown: Option<&str>, parameters: Option<&[&str]>| Owned {
                level,
                message: message.to_owned(),
                thrown: thrown.map(str::to_owned),
                parameters: parameters.map(|p| p.iter().map(|s| (*s).to_owned()).collect()),
                source_class_name: "com.google.devtools.build.lib.util.LoggingUtil".to_owned(),
                source_method_name: "logToRemote".to_owned(),
            };
        assert_eq!(
            got,
            vec![
                record(
                    Level::Warning,
                    "three-argument form",
                    Some("java.lang.IllegalStateException: cause"),
                    None,
                ),
                record(
                    Level::Severe,
                    "varargs form",
                    Some("java.lang.RuntimeException: x"),
                    Some(&["v1", "v2"]),
                ),
                record(Level::Warning, "varargs form, no values", None, Some(&[])),
            ]
        );
    }

    /// With no logger installed nothing is sent; a second `install_remote_logger` fails its
    /// state check.
    #[test]
    fn blaze_only_no_logger_installed_and_second_install() {
        let _guard = lock();
        install_remote_logger_for_testing(None);
        assert!(get_remote_logger().is_none());
        log_to_remote(Level::Severe, "none installed", None);
        log_to_remote_with_values(Level::Severe, "none installed", None, &["v"]);

        let capture = Arc::new(Capture::default());
        install_remote_logger(capture.clone());
        let second = std::panic::catch_unwind(|| {
            install_remote_logger(Arc::new(Capture::default()));
        });
        install_remote_logger_for_testing(None);
        let message = second.expect_err("second install must fail");
        assert_eq!(
            message.downcast_ref::<&str>().copied(),
            Some("IllegalStateException")
        );
        assert!(capture.0.lock().unwrap().is_empty());
    }
}
