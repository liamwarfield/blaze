//! `lib/actions/ExecutionRequirements.java`: its string constants, re-exported.
//!
//! PORT: the constants are ported in blaze_packages/src/execution_requirements.rs, below this
//! crate, because `packages/TargetUtils.java:27` imports the class; this module keeps them at the
//! class's place for the callers above.

pub use blaze_packages::execution_requirements::*;
