//! `exec/ModuleActionContextRegistry.java` is ported in blaze_exec
//! ([`blaze_exec::exec::module_action_context_registry`], Java's `lib/exec`), where the modules'
//! registrations (executor_setup, the runtime's modules) can name its builder; it is re-exported
//! here for this crate's users.

pub use blaze_exec::exec::module_action_context_registry::*;
