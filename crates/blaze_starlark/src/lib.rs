//! Blaze's Starlark layer on starlark-rust (vendored 0.14.2 + third_party/starlark-rust/PATCHES.md).
//!
//! Design: docs/research/05-starlark-rust.md section 6. Crates above code against:
//! - [`semantics::StarlarkSemantics`]: typed BuildLanguageOptions.
//! - [`file_kind::FileKind`]: parse options and dialect per kind of file.
//! - [`syntax`]: Bazel's static checks (BUILD restrictions, load placement, rebinding, .scl).
//! - [`env`]: universe, `print`/`fail`, and the [`env::NativeRegistry`] crates add natives to.
//! - [`thread::ThreadContext`]: per-evaluation state in `Evaluator::extra`, with an opaque
//!   payload for phase-specific owners (package builder, rule context, …).
//! - [`eval`]: compile, execute, call frozen functions, `frozen_into`, evaluation threads.
//! - [`loader::LoadMap`]: resolved `load()`s.
//! - [`error::EvalError`]: Bazel tracebacks; [`error::SyntaxError`].
//! - Values: [`structs`] (`struct`, provider-instance base), [`depset`], [`label`], [`json`],
//!   [`list`] (immutable lists), [`dict`] (immutable dicts).
//! - [`defining_module`]: the module a Starlark function was defined in.

pub mod cpu_profiler;
pub mod debug;
pub mod defining_module;
pub mod depset;
pub mod dict;
pub mod env;
pub mod error;
pub mod eval;
pub mod file_kind;
pub mod heap_stamp;
pub mod java_object;
pub mod json;
pub mod label;
pub mod list;
pub mod loader;
pub mod printer;
pub mod semantics;
pub mod set;
pub mod structs;
pub mod symbol_generator;
pub mod syntax;
pub mod thread;
pub mod type_checker;
pub mod types;
pub mod value_code;

pub use error::EvalError;
pub use error::Location;
pub use error::SyntaxError;
pub use file_kind::FileKind;
pub use semantics::StarlarkSemantics;
pub use thread::Phase;
pub use thread::ThreadContext;
