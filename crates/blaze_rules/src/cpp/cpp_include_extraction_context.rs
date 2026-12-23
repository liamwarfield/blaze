//! `CppIncludeExtractionContext` (the action context `CppCompileAction.execute` reads the
//! `ArtifactResolver` from) and Bazel's standalone implementation of it.
//!
//! Also the seam for the build-language option `CppCompileAction` reads during execution
//! ([`CppExecutionOptions`]), until the execution layer's `ActionExecutionContext` exposes
//! `getOptions()`.

use std::any::TypeId;
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_exec::actions::ExecException;
use blaze_exec::actions::action_execution::ActionContextRef;
use blaze_exec::exec::action_execution_context::{ActionExecutionContext, get_context};
use blaze_exec::exec::module_action_context_registry::{
    Builder as ModuleActionContextRegistryBuilder, ContextType, RegisteredContext,
};

use super::cpp_compile_action::CppCompileAction;
use super::cpp_include_scanning_context::CppIncludeScanningContext;
use super::include_scanner::IncludeScanningHeaderData;

/// Context for actions that do include scanning.
// Java: com/google/devtools/build/lib/rules/cpp/CppIncludeExtractionContext.java:20 CppIncludeExtractionContext
pub trait CppIncludeExtractionContext: Send + Sync {
    /// Returns the artifact resolver.
    // Java: com/google/devtools/build/lib/rules/cpp/CppIncludeExtractionContext.java:22 CppIncludeExtractionContext.getArtifactResolver
    fn get_artifact_resolver(&self) -> &ArtifactFactory;
}

/// An IncludeExtractionContext that does nothing. Since local execution does not need to
/// discover inclusion in advance, we do not need include scanning.
///
/// PORT: the Java class lives in `lib/standalone` (registered by `StandaloneModule`); it is here
/// because the trait it implements is this crate's. `env.getSkyframeBuildView()
/// .getArtifactFactory()` is passed in.
// Java: com/google/devtools/build/lib/standalone/DummyCppIncludeExtractionContext.java:24 DummyCppIncludeExtractionContext
pub struct DummyCppIncludeExtractionContext {
    artifact_factory: Arc<ArtifactFactory>,
}

impl DummyCppIncludeExtractionContext {
    // Java: com/google/devtools/build/lib/standalone/DummyCppIncludeExtractionContext.java:27 DummyCppIncludeExtractionContext.<init>
    pub fn new(artifact_factory: Arc<ArtifactFactory>) -> DummyCppIncludeExtractionContext {
        DummyCppIncludeExtractionContext { artifact_factory }
    }
}

impl CppIncludeExtractionContext for DummyCppIncludeExtractionContext {
    // Java: com/google/devtools/build/lib/standalone/DummyCppIncludeExtractionContext.java:32 DummyCppIncludeExtractionContext.getArtifactResolver
    fn get_artifact_resolver(&self) -> &ArtifactFactory {
        &self.artifact_factory
    }
}

/// The command options `CppCompileAction` reads through `actionExecutionContext.getOptions()`:
/// `getOptions(BuildLanguageOptions.class).experimentalSiblingRepositoryLayout`.
///
/// PORT: seam. The execution layer's `ActionExecutionContext` has no `getOptions()`; the
/// command registers this value as an action context (see [`cpp_execution_options_context`]).
#[derive(Clone, Copy, Debug)]
pub struct CppExecutionOptions {
    /// `--experimental_sibling_repository_layout`.
    pub experimental_sibling_repository_layout: bool,
}

/// `actionExecutionContext.getContext(CppIncludeExtractionContext.class)`; `None` where Java's
/// `getContext` returns null.
pub fn get_cpp_include_extraction_context(
    ctx: &dyn ActionExecutionContext,
) -> Option<Arc<dyn CppIncludeExtractionContext>> {
    get_context::<Arc<dyn CppIncludeExtractionContext>>(ctx).map(|c| (*c).clone())
}

/// `actionExecutionContext.getOptions().getOptions(BuildLanguageOptions.class)
/// .experimentalSiblingRepositoryLayout`.
pub fn experimental_sibling_repository_layout(ctx: &dyn ActionExecutionContext) -> bool {
    match get_context::<CppExecutionOptions>(ctx) {
        Some(o) => o.experimental_sibling_repository_layout,
        None => panic!(
            "NullPointerException: getOptions(BuildLanguageOptions.class) (CppExecutionOptions \
             context not registered)"
        ),
    }
}

/// The `CppIncludeExtractionContext` of `IncludeScanningModule`: the artifact resolver is the
/// command's artifact factory.
///
/// PORT: Java's nested class keeps the `CommandEnvironment` and reads
/// `env.getSkyframeBuildView().getArtifactFactory()` on each call; the command's artifact
/// factory, which that call returns for the whole build, is passed in.
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:156 IncludeScanningModule.CppIncludeExtractionContextImpl
pub struct CppIncludeExtractionContextImpl {
    artifact_factory: Arc<ArtifactFactory>,
}

impl CppIncludeExtractionContextImpl {
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:159 IncludeScanningModule.CppIncludeExtractionContextImpl.<init>
    pub fn new(artifact_factory: Arc<ArtifactFactory>) -> CppIncludeExtractionContextImpl {
        CppIncludeExtractionContextImpl { artifact_factory }
    }
}

impl CppIncludeExtractionContext for CppIncludeExtractionContextImpl {
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:164 IncludeScanningModule.CppIncludeExtractionContextImpl.getArtifactResolver
    fn get_artifact_resolver(&self) -> &ArtifactFactory {
        &self.artifact_factory
    }
}

/// A `CppIncludeScanningContext` that does not expect to be called.
///
/// PORT: the Java class lives in `lib/standalone` (registered by `StandaloneModule`); it is here,
/// beside [`DummyCppIncludeExtractionContext`], because the trait it implements is this crate's.
// Java: com/google/devtools/build/lib/standalone/DummyCppIncludeScanningContext.java:24 DummyCppIncludeScanningContext
pub struct DummyCppIncludeScanningContext;

impl CppIncludeScanningContext for DummyCppIncludeScanningContext {
    // Java: com/google/devtools/build/lib/standalone/DummyCppIncludeScanningContext.java:26 DummyCppIncludeScanningContext.findAdditionalInputs
    fn find_additional_inputs(
        &self,
        action: &CppCompileAction,
        _action_execution_context: &dyn ActionExecutionContext,
        _include_scanning_header_data: &IncludeScanningHeaderData,
    ) -> Result<Option<Vec<Artifact>>, ExecException> {
        panic!(
            "UnsupportedOperationException: Include scanning unexpected for {}",
            blaze_actions::actions::action::Action::describe(action)
        )
    }
}

/// The identifying type `CppIncludeExtractionContext`, stored as
/// `Arc<dyn CppIncludeExtractionContext>` (where [`get_cpp_include_extraction_context`] finds it).
pub fn cpp_include_extraction_context_type() -> ContextType {
    ContextType::of::<Arc<dyn CppIncludeExtractionContext>>(
        "interface com.google.devtools.build.lib.rules.cpp.CppIncludeExtractionContext",
        "CppIncludeExtractionContext",
    )
}

/// The identifying type `CppIncludeScanningContext`, stored as
/// `Arc<dyn CppIncludeScanningContext>`.
pub fn cpp_include_scanning_context_type() -> ContextType {
    ContextType::of::<Arc<dyn CppIncludeScanningContext>>(
        "interface com.google.devtools.build.lib.rules.cpp.CppIncludeScanningContext",
        "CppIncludeScanningContext",
    )
}

/// The C++ half of `StandaloneModule.registerActionContexts`: `DummyCppIncludeExtractionContext`
/// and `DummyCppIncludeScanningContext`, registered before the module's test strategies.
/// `artifact_factory` is `env.getSkyframeBuildView().getArtifactFactory()`.
// Java: com/google/devtools/build/lib/standalone/StandaloneModule.java:50 StandaloneModule.registerActionContexts
pub fn register_standalone_cpp_contexts(
    registry_builder: &mut ModuleActionContextRegistryBuilder,
    artifact_factory: Arc<ArtifactFactory>,
) {
    let extraction: Arc<dyn CppIncludeExtractionContext> =
        Arc::new(DummyCppIncludeExtractionContext::new(artifact_factory));
    registry_builder.register(
        cpp_include_extraction_context_type(),
        RegisteredContext::new(Arc::new(extraction), "DummyCppIncludeExtractionContext"),
        &[],
    );
    let scanning: Arc<dyn CppIncludeScanningContext> = Arc::new(DummyCppIncludeScanningContext);
    registry_builder.register(
        cpp_include_scanning_context_type(),
        RegisteredContext::new(Arc::new(scanning), "DummyCppIncludeScanningContext"),
        &[],
    );
}

/// The [`CppExecutionOptions`] seam as a context outside the registry (`TypeId`, context), as
/// [`experimental_sibling_repository_layout`] finds it.
pub fn cpp_execution_options_context(
    experimental_sibling_repository_layout: bool,
) -> (TypeId, ActionContextRef) {
    (
        TypeId::of::<CppExecutionOptions>(),
        Arc::new(CppExecutionOptions {
            experimental_sibling_repository_layout,
        }) as ActionContextRef,
    )
}
