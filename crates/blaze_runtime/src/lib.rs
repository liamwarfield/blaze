//! Port of `com.google.devtools.build.lib.runtime` (W1 skeleton): `BlazeRuntime`,
//! `BlazeCommandDispatcher`, directories, the command registry, and the `version`, `info`,
//! `clean` and `shutdown` commands.

#![allow(
    clippy::too_many_arguments,
    clippy::new_without_default,
    non_camel_case_types
)]
// Ported signatures and Java's control flow win (PORTING.md "Style"): maps keyed by `Artifact`
// (Java `Map<Artifact, ...>`), exceptions carried by value, Java method names (`from_*`), Java's
// branch structure.
#![allow(
    clippy::mutable_key_type,
    clippy::result_large_err,
    clippy::large_enum_variant,
    clippy::type_complexity,
    clippy::wrong_self_convention,
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::if_same_then_else
)]

pub mod blaze_command_utils;
pub mod bugreport;
pub use blaze_sky_top::bzlmod_cycle_reporters;
pub mod collect_local_resource_usage;
pub mod command;
pub mod command_environment;
mod command_name_cache_impl;
pub mod command_profiler_module;
pub mod custom_exit_code_publisher;
pub mod directories;
pub mod dispatcher;
pub mod execution_graph_module;
pub mod exit_code;
pub mod idle_tasks;
pub mod info_item;
pub mod instrumentation_output_factory;
pub mod interrupt;
pub mod interrupted_failure_details;
pub mod jvm_signals;
pub mod module;
pub mod options_result;
pub mod process_memory;
pub mod profiler_init;
pub mod project_options;
pub mod quiescing_executors_impl;
pub mod runtime;
pub mod thread_dump_module;
pub mod workspace;

pub mod bazel_modules;
pub mod command_registry;
pub mod commands;
pub mod fragment_options;
pub mod local_resources;
pub mod package_metrics;
pub mod server_log;
pub mod starlark_options_parser;
mod unported_options;
pub mod version_info;

/// Test support (`new_command`); for other crates' tests through the feature `testing`.
#[cfg(any(test, feature = "testing"))]
pub mod testing;

#[cfg(test)]
mod dispatcher_tests;
