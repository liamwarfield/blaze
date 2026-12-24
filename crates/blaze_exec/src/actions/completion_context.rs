//! Port of `CompletionContext`.

use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_actions::actions::artifact_path_resolver::{self, ArtifactPathResolver};

use crate::actions::action_adapters::{artifact_input, as_blaze_artifact};
use crate::actions::action_input_map::ActionInputMap;
use crate::actions::file_artifact_value::FileArtifactValue;
use crate::actions::input_metadata_provider::InputMetadataProvider;

/// `CompletionContext.PathResolverFactory`.
// Java: com/google/devtools/build/lib/actions/CompletionContext.java:122 CompletionContext.PathResolverFactory
pub trait PathResolverFactory {
    /// The resolver gets the map itself (Java passes the reference), so that it can keep it.
    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:123 CompletionContext.PathResolverFactory.createPathResolverForArtifactValues
    fn create_path_resolver_for_artifact_values(
        &self,
        action_input_map: &Arc<ActionInputMap>,
    ) -> Arc<dyn ArtifactPathResolver>;
}

/// `CompletionContext.ArtifactReceiver`.
// Java: com/google/devtools/build/lib/actions/CompletionContext.java:115 CompletionContext.ArtifactReceiver
pub trait ArtifactReceiver {
    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:116 CompletionContext.ArtifactReceiver.accept
    fn accept(&mut self, artifact: &Artifact, metadata: &FileArtifactValue);

    /// `acceptFilesetMapping(Artifact fileset, FilesetOutputSymlink link)`. Never called: only
    /// Google's unreleased fileset rule creates filesets (see `visit_artifacts`).
    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:118 CompletionContext.ArtifactReceiver.acceptFilesetMapping
    fn accept_fileset_mapping(&mut self, fileset: &Artifact);
}

/// `CompletionContext` contains an `ArtifactExpander` and `ArtifactPathResolver` used to
/// resolve output files during a `TargetCompletionFunction` evaluation.
// Java: com/google/devtools/build/lib/actions/CompletionContext.java:32 CompletionContext
#[derive(Clone, Debug)]
pub struct CompletionContext {
    path_resolver: Arc<dyn ArtifactPathResolver>,
    /// Only the metadata of the important artifacts of the completed target or aspect; consult it
    /// only for artifacts known to be important.
    important_input_map: Arc<ActionInputMap>,
    /// Read only by the fileset branch of `visitArtifacts`, which is skipped (see there).
    #[allow(dead_code)]
    expand_filesets: bool,
}

impl CompletionContext {
    /// The constructor with `ArtifactPathResolver.IDENTITY` as the resolver.
    ///
    /// PORT: its callers are tests and [`Self::failed_completion_ctx`] (Java's tests and
    /// `FAILED_COMPLETION_CTX` pass `ArtifactPathResolver.IDENTITY` to the constructor); the
    /// completion functions call [`Self::create`]. The constructor itself,
    /// CompletionContext.java:46, is [`Self::with_path_resolver`].
    pub fn new(important_input_map: ActionInputMap, expand_filesets: bool) -> Self {
        CompletionContext::with_path_resolver(
            Arc::new(artifact_path_resolver::IDENTITY.clone()),
            important_input_map,
            expand_filesets,
        )
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:46 CompletionContext.<init>
    pub fn with_path_resolver(
        path_resolver: Arc<dyn ArtifactPathResolver>,
        important_input_map: ActionInputMap,
        expand_filesets: bool,
    ) -> Self {
        CompletionContext {
            path_resolver,
            important_input_map: Arc::new(important_input_map),
            expand_filesets,
        }
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:53 CompletionContext.create
    pub fn create(
        expand_filesets: bool,
        important_input_map: ActionInputMap,
        path_resolver_factory: &dyn PathResolverFactory,
    ) -> Self {
        let important_input_map = Arc::new(important_input_map);
        let path_resolver =
            path_resolver_factory.create_path_resolver_for_artifact_values(&important_input_map);
        CompletionContext {
            path_resolver,
            important_input_map,
            expand_filesets,
        }
    }

    /// `FAILED_COMPLETION_CTX`.
    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:33 CompletionContext.FAILED_COMPLETION_CTX
    pub fn failed_completion_ctx() -> Self {
        CompletionContext::new(ActionInputMap::new(), false)
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:63 CompletionContext.pathResolver
    pub fn path_resolver(&self) -> &dyn ArtifactPathResolver {
        &*self.path_resolver
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:67 CompletionContext.getImportantInputMap
    pub fn get_important_input_map(&self) -> &Arc<ActionInputMap> {
        &self.important_input_map
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:72 CompletionContext.getFileArtifactValue
    pub fn get_file_artifact_value(&self, artifact: &Artifact) -> Option<&FileArtifactValue> {
        self.important_input_map
            .get_input_metadata_checked(&artifact_input(artifact))
    }

    /// Visits the given artifacts; tree artifacts are expanded to their children, runfiles
    /// trees skipped.
    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:77 CompletionContext.visitArtifacts
    pub fn visit_artifacts<'a>(
        &self,
        artifacts: impl IntoIterator<Item = &'a Artifact>,
        receiver: &mut dyn ArtifactReceiver,
    ) {
        for artifact in artifacts {
            if artifact.is_runfiles_tree() {
                continue;
            }
            // PORT: skipped (platform): Google-internal: only the unreleased fileset rule creates filesets
            // (root's ruling, 2026-12-04; RuleClass.Builder.setOutputFileKind has no caller at
            // the pin, packages/OutputFile.java:123): with expandFilesets, each
            // FilesetOutputSymlink of a fileset goes to receiver.acceptFilesetMapping.
            blaze_util::check_state!(!artifact.is_fileset());
            if artifact.is_tree_artifact() {
                let Some(tree_artifact_value) = self
                    .important_input_map
                    .get_tree_metadata(&artifact_input(artifact))
                else {
                    panic!("missing metadata for tree artifact: {artifact}");
                };
                for (child, metadata) in &tree_artifact_value.child_values {
                    let child = as_blaze_artifact(child).unwrap_or_else(|| {
                        panic!("ClassCastException: a child of {artifact} is not an Artifact")
                    });
                    receiver.accept(child, metadata);
                }
            } else {
                let Some(metadata) = self.get_file_artifact_value(artifact) else {
                    panic!("missing metadata for artifact: {artifact}");
                };
                receiver.accept(artifact, metadata);
            }
        }
    }
}
