//! `blaze_util::server_logger::is_loggable` decides as the server log's sink does, for each
//! record level at each `--logging` value, for a class under `com.google.devtools.build` (whose
//! logger takes `--logging`) and one outside it (whose logger takes a level from the logging
//! configuration, else the root logger's). Its own test binary: the sink and the logging
//! configuration are process-wide.
//!
//! PORT: no JUnit counterpart; `server_logger::is_loggable` stands in for Flogger's level check
//! (`at<Level>()`), which Java does inside the logger.

use blaze_options::converters::LogLevel;
use blaze_runtime::server_log;
use blaze_util::server_logger::{self, Level};

const CLASS: &str = "com.google.devtools.build.lib.util.ServerLogLoggableTest";
/// A class outside `com.google.devtools.build` that logs through the sink today
/// (blaze_remote's google_credentials.rs); the configuration below gives `com.google.auth` SEVERE.
const OUTSIDE: &str = "com.google.auth.http.HttpCredentialsAdapter";

const LOGGING_VALUES: [LogLevel; 7] = [
    LogLevel::OFF,
    LogLevel::SEVERE,
    LogLevel::WARNING,
    LogLevel::INFO,
    LogLevel::FINE,
    LogLevel::FINER,
    LogLevel::FINEST,
];

const RECORD_LEVELS: [(Level, LogLevel); 6] = [
    (Level::Severe, LogLevel::SEVERE),
    (Level::Warning, LogLevel::WARNING),
    (Level::Info, LogLevel::INFO),
    (Level::Fine, LogLevel::FINE),
    (Level::Finer, LogLevel::FINER),
    (Level::Finest, LogLevel::FINEST),
];

fn log_text() -> String {
    server_log::flush_server_log();
    server_log::get_server_log_path()
        .unwrap()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .unwrap_or_default()
}

/// The logging configuration of the test: the client's (handler and root at INFO), and
/// `com.google.auth` at `auth_level`.
fn configuration(dir: &std::path::Path, auth_level: &str) -> String {
    format!(
        "handlers=com.google.devtools.build.lib.util.SimpleLogHandler\n\
         .level=INFO\n\
         com.google.auth.level={auth_level}\n\
         com.google.devtools.build.lib.util.SimpleLogHandler.prefix={}/java.log\n\
         com.google.devtools.build.lib.util.SimpleLogHandler.level=INFO\n",
        dir.display()
    )
}

#[test]
fn blaze_only_is_loggable_agrees_with_the_sink_at_each_level() {
    assert!(!server_logger::is_loggable(Level::Severe, CLASS));
    let tmp = tempfile::tempdir().unwrap();
    // The handler at INFO, so that a level the logger takes can still be refused by the handler.
    server_log::read_configuration(configuration(tmp.path(), "SEVERE").as_bytes());
    let mut n = 0;
    for logging in LOGGING_VALUES {
        server_log::setup_logging(logging);
        for class in [CLASS, OUTSIDE] {
            for (level, log_level) in RECORD_LEVELS {
                let query = server_logger::is_loggable(level, class);
                assert_eq!(query, server_log::is_loggable(log_level, class));
                // The runtime's own path, which does not ask the query.
                n += 1;
                let direct = format!("<direct {n}>");
                server_log::log_with_cause(log_level, class, "m", &direct, None);
                // The path of the crates below the runtime.
                let through_sink = format!("<sink {n}>");
                server_logger::log(level, class, "m", &through_sink, None);
                let text = log_text();
                assert_eq!(
                    query,
                    text.contains(&direct),
                    "--logging={logging:?}, {class}, record {level:?}"
                );
                assert_eq!(
                    query,
                    text.contains(&through_sink),
                    "--logging={logging:?}, {class}, record {level:?}"
                );
            }
        }
    }
    // Record n is logging value i, class c (0: CLASS, 1: OUTSIDE), record level j:
    // n = 12 * i + 6 * c + j + 1. Some were written, some refused by the logger, some by the
    // handler.
    let text = log_text();
    assert!(!text.contains("<direct 1>")); // CLASS SEVERE at --logging=OFF: the logger
    assert!(text.contains("<direct 13>")); // CLASS SEVERE at --logging=SEVERE
    assert!(text.contains("<direct 51>")); // CLASS INFO at --logging=FINE
    assert!(!text.contains("<direct 52>")); // CLASS FINE at --logging=FINE: the handler
    assert!(text.contains("<direct 7>")); // OUTSIDE SEVERE at --logging=OFF: com.google.auth
    assert!(!text.contains("<direct 8>")); // OUTSIDE WARNING at --logging=OFF: com.google.auth
    assert!(!text.contains("<direct 80>")); // OUTSIDE WARNING at --logging=FINEST: com.google.auth

    // A level kept before setupLogging changes is not served after it (--logging changes between
    // two commands of one server).
    server_log::setup_logging(LogLevel::OFF);
    assert!(!server_logger::is_loggable(Level::Severe, CLASS));
    server_log::setup_logging(LogLevel::SEVERE);
    assert!(server_logger::is_loggable(Level::Severe, CLASS));
    // Nor after the configuration is read again: com.google.auth goes from SEVERE to WARNING.
    assert!(!server_logger::is_loggable(Level::Warning, OUTSIDE));
    server_log::read_configuration(configuration(tmp.path(), "WARNING").as_bytes());
    assert!(server_logger::is_loggable(Level::Warning, OUTSIDE));
    assert!(!server_logger::is_loggable(Level::Info, OUTSIDE));
}
