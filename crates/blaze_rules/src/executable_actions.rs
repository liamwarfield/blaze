//! Registration of the execution half (`blaze_exec::actions::ExecutableAction`) of the action
//! classes this crate defines, and of the action contexts they read.
//!
//! Not a port of a Java class: Java dispatches `Action.execute` virtually; Blaze finds the
//! implementation through `blaze_exec::actions::as_executable`, which needs each class registered
//! once (see `blaze_exec::actions::action_execution`).

use std::sync::Arc;

use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_exec::actions::action_execution::register_executable_action;
use blaze_exec::exec::module_action_context_registry::{
    Builder as ModuleActionContextRegistryBuilder, ContextType, RegisteredContext,
};
use blaze_vfs::Path;

use crate::cpp::cpp_include_extraction_context::{
    CppIncludeExtractionContext, CppIncludeExtractionContextImpl,
    cpp_include_extraction_context_type, cpp_include_scanning_context_type,
};

use crate::cpp::cpp_compile_action::CppCompileAction;
use crate::cpp::cpp_compile_action_template::CppCompileActionTemplate;
use crate::python::py_builtins::CopyWithoutCachingAction;

/// Registers the `ExecutableAction` implementation of every action class of this crate
/// (idempotent): `CppCompileAction`, `LtoBackendAction` and `PyBuiltins.CopyWithoutCachingAction`; and of its
/// action templates (`blaze_exec::actions::ActionTemplate`): `CppCompileActionTemplate`.
pub fn register_executable_actions() {
    register_executable_action::<CppCompileAction>();
    register_executable_action::<crate::cpp::lto_backend_action::LtoBackendAction>();
    register_executable_action::<CopyWithoutCachingAction>();
    register_executable_action::<crate::genquery::QueryResultAction>();
    register_executable_action::<crate::java::java_compile_action::JavaCompileAction>();
    register_executable_action::<crate::java::java_header_compile_action::JavaHeaderCompileAction>(
    );
    blaze_exec::actions::register_action_template::<CppCompileActionTemplate>();
    blaze_exec::actions::register_action_template::<
        crate::cpp::lto_backend_action_template::LtoBackendActionTemplate,
    >();
}

/// `IncludeScanningModule.registerActionContexts`: `CppIncludeExtractionContextImpl`, the
/// lifecycle manager's `SwigIncludeScanningContext` and `CppIncludeScanningContext`, each type
/// restricted to "" (the last registered wins). `artifact_factory` is the command's
/// `SkyframeBuildView.getArtifactFactory()`; `exec_root` is the execution root and
/// `output_path` `directories.getOutputPath(workspaceName)` (`<exec_root>/bazel-out`), with
/// which the lifecycle manager's `IncludeScannerSupplier` is made (its `executorCreated`).
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:96 IncludeScanningModule.registerActionContexts
pub fn register_include_scanning_contexts(
    registry_builder: &mut ModuleActionContextRegistryBuilder,
    artifact_factory: Arc<ArtifactFactory>,
    exec_root: Path,
    output_path: Path,
    include_scanner_lifecycle_manager: &crate::includescanning::IncludeScannerLifecycleManager,
) {
    let extraction: Arc<dyn CppIncludeExtractionContext> =
        Arc::new(CppIncludeExtractionContextImpl::new(artifact_factory));
    let (swig_type_id, swig) = crate::includescanning::swig_include_scanning_context();
    let swig_type = ContextType::new(
        swig_type_id,
        "interface com.google.devtools.build.lib.rules.cpp.SwigIncludeScanningContext",
        "SwigIncludeScanningContext",
    );
    // Keyed as `Arc<dyn CppIncludeScanningContext>`, the type of
    // `cpp_include_scanning_context_type()`.
    let (_, scanning) = crate::includescanning::include_scanning_context(
        exec_root,
        output_path,
        include_scanner_lifecycle_manager,
    );
    registry_builder
        .register(
            cpp_include_extraction_context_type(),
            RegisteredContext::new(Arc::new(extraction), "CppIncludeExtractionContextImpl"),
            &[],
        )
        .register(
            swig_type,
            RegisteredContext::new(swig, "SwigIncludeScanningContextImpl"),
            &[],
        )
        .register(
            cpp_include_scanning_context_type(),
            RegisteredContext::new(scanning, "CppIncludeScanningContextImpl"),
            &[],
        );
    registry_builder
        .restrict_to(cpp_include_extraction_context_type(), "")
        .restrict_to(swig_type, "")
        .restrict_to(cpp_include_scanning_context_type(), "");
}

/// `BazelRulesModule.registerActionContexts`: `JavaCompileActionContext`.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRulesModule.java:975 BazelRulesModule.registerActionContexts
pub fn register_bazel_rules_contexts(registry_builder: &mut ModuleActionContextRegistryBuilder) {
    let (type_id, context) = crate::java::java_compile_action_context::java_action_context();
    registry_builder.register(
        ContextType::new(
            type_id,
            "class com.google.devtools.build.lib.rules.java.JavaCompileActionContext",
            "JavaCompileActionContext",
        ),
        RegisteredContext::new(context, "JavaCompileActionContext"),
        &[],
    );
}
