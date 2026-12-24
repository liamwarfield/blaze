//! Port of `CompletionContext`: moved to blaze_exec (`blaze_exec::actions::completion_context`),
//! next to the one `ActionInputMap` port; re-exported here for the build event stream's readers.

pub use blaze_exec::actions::completion_context::{
    ArtifactReceiver, CompletionContext, PathResolverFactory,
};
