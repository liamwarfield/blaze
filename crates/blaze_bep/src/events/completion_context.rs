//! Port of `CompletionContext`.

use std::collections::HashMap;
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_actions::actions::artifact_path_resolver::{self, ArtifactPathResolver};
use blaze_exec::actions::file_artifact_value::FileArtifactValue;

/// `CompletionContext.PathResolverFactory`.
// Java: com/google/devtools/build/lib/actions/CompletionContext.java:122 CompletionContext.PathResolverFactory
pub trait PathResolverFactory {
    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:123 CompletionContext.PathResolverFactory.createPathResolverForArtifactValues
    fn create_path_resolver_for_artifact_values(
        &self,
        action_input_map: &ImportantInputMap,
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

/// `ActionInputMap` restricted to what completion reads: the metadata of the target's
/// important artifacts, and the children of its tree artifacts.
// Java: com/google/devtools/build/lib/actions/ActionInputMap.java:51 ActionInputMap
#[derive(Clone, Debug, Default)]
pub struct ImportantInputMap {
    metadata: HashMap<Artifact, FileArtifactValue>,
    /// `TreeArtifactValue.getChildValues()` (sorted by tree file artifact, as Java's
    /// `ImmutableSortedMap`).
    trees: HashMap<Artifact, Vec<(Artifact, FileArtifactValue)>>,
}

impl ImportantInputMap {
    pub fn new() -> Self {
        Self::default()
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:99 ActionInputMap.put
    pub fn put(&mut self, artifact: Artifact, metadata: FileArtifactValue) {
        self.metadata.entry(artifact).or_insert(metadata);
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:403 ActionInputMap.putTreeArtifact
    pub fn put_tree_artifact(
        &mut self,
        tree: Artifact,
        tree_metadata: FileArtifactValue,
        children: Vec<(Artifact, FileArtifactValue)>,
    ) {
        self.metadata.entry(tree.clone()).or_insert(tree_metadata);
        self.trees.entry(tree).or_insert(children);
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:206 ActionInputMap.getInputMetadata
    pub fn get_input_metadata(&self, artifact: &Artifact) -> Option<&FileArtifactValue> {
        self.metadata.get(artifact)
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:319 ActionInputMap.getTreeMetadata
    pub fn get_tree_children(
        &self,
        artifact: &Artifact,
    ) -> Option<&[(Artifact, FileArtifactValue)]> {
        self.trees.get(artifact).map(Vec::as_slice)
    }
}

/// `CompletionContext` contains an `ArtifactExpander` and `ArtifactPathResolver` used to
/// resolve output files during a `TargetCompletionFunction` evaluation.
///
/// PORT: the factory that `create` takes has no implementation yet. Java's
/// `PathResolverFactoryImpl` (`SkyframeExecutor.java:657-667`) gives the output service's
/// resolver when the service supports one: with the remote output service that is a
/// `RemoteActionFileSystem` over the important inputs (`RemoteOutputService.java:215-227`),
/// through which an output that exists only remotely is found. Both are missing in their crates
/// (blaze_sky_top and blaze_remote), so today's callers use `new`, which passes
/// `ArtifactPathResolver.IDENTITY` as the factory does when the service has no resolver.
// PORT: skipped, MISSING in blaze_sky_top and blaze_remote (above); the callers use `new` (the identity resolver) until they exist: SkyframeExecutor.PathResolverFactoryImpl.createPathResolverForArtifactValues, RemoteOutputService.supportsPathResolverForArtifactValues, RemoteOutputService.createPathResolverForArtifactValues
// Java: com/google/devtools/build/lib/actions/CompletionContext.java:32 CompletionContext
#[derive(Clone, Debug)]
pub struct CompletionContext {
    path_resolver: Arc<dyn ArtifactPathResolver>,
    important_input_map: ImportantInputMap,
    /// Read only by the fileset branch of `visitArtifacts`, which is skipped (see there).
    #[allow(dead_code)]
    expand_filesets: bool,
}

impl CompletionContext {
    /// The constructor with `ArtifactPathResolver.IDENTITY` as the resolver: what `create` gives
    /// when the factory has no resolver for the output service (`SkyframeExecutor.java:667`).
    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:46 CompletionContext.<init>
    pub fn new(important_input_map: ImportantInputMap, expand_filesets: bool) -> Self {
        CompletionContext::with_path_resolver(
            Arc::new(artifact_path_resolver::IDENTITY.clone()),
            important_input_map,
            expand_filesets,
        )
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:46 CompletionContext.<init>
    pub fn with_path_resolver(
        path_resolver: Arc<dyn ArtifactPathResolver>,
        important_input_map: ImportantInputMap,
        expand_filesets: bool,
    ) -> Self {
        CompletionContext {
            path_resolver,
            important_input_map,
            expand_filesets,
        }
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:53 CompletionContext.create
    pub fn create(
        expand_filesets: bool,
        important_input_map: ImportantInputMap,
        path_resolver_factory: &dyn PathResolverFactory,
    ) -> Self {
        let path_resolver =
            path_resolver_factory.create_path_resolver_for_artifact_values(&important_input_map);
        CompletionContext::with_path_resolver(path_resolver, important_input_map, expand_filesets)
    }

    /// `FAILED_COMPLETION_CTX`.
    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:33 CompletionContext.FAILED_COMPLETION_CTX
    pub fn failed_completion_ctx() -> Self {
        CompletionContext::new(ImportantInputMap::new(), false)
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:63 CompletionContext.pathResolver
    pub fn path_resolver(&self) -> &dyn ArtifactPathResolver {
        &*self.path_resolver
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:67 CompletionContext.getImportantInputMap
    pub fn get_important_input_map(&self) -> &ImportantInputMap {
        &self.important_input_map
    }

    // Java: com/google/devtools/build/lib/actions/CompletionContext.java:72 CompletionContext.getFileArtifactValue
    pub fn get_file_artifact_value(&self, artifact: &Artifact) -> Option<&FileArtifactValue> {
        self.important_input_map.get_input_metadata(artifact)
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
                let Some(children) = self.important_input_map.get_tree_children(artifact) else {
                    panic!("missing metadata for tree artifact: {artifact}");
                };
                for (child, metadata) in children {
                    receiver.accept(child, metadata);
                }
            } else {
                let Some(metadata) = self.important_input_map.get_input_metadata(artifact) else {
                    panic!("missing metadata for artifact: {artifact}");
                };
                receiver.accept(artifact, metadata);
            }
        }
    }
}
