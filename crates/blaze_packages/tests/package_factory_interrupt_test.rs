//! Blaze-only: `PackageFactory.executeBuildFileImpl` suppresses an `InterruptedException` when
//! the package already has an error, and sets the thread's interrupt status again.
//!
//! PORT: Blaze-only test; no Java test covers this branch.
// Java: com/google/devtools/build/lib/packages/PackageFactory.java:549 PackageFactory.executeBuildFileImpl

use std::sync::Arc;

use blaze_cmdline::PackageIdentifier;
use blaze_cmdline::repository_mapping::EMPTY;
use blaze_events::EventHandler;
use blaze_packages::build::package_factory::DebugPrintHandler;
use blaze_packages::build::package_factory::PackageFactory;
use blaze_packages::exceptions::PackageLoadingCode;
use blaze_packages::native_rules::rule_class_provider::RuleClassProvider;
use blaze_packages::package::Package;
use blaze_packages::package::PackageSettings;
use blaze_packages::package::TargetDefinitionContext;
use blaze_packages::package::package_validator::NoopValidator;
use blaze_starlark::FileKind;
use blaze_starlark::Phase;
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::ThreadContext;
use blaze_starlark::eval::EvalOptions;
use blaze_starlark::loader::LoadMap;
use blaze_vfs::DigestHashFunction;
use blaze_vfs::PathFragment;
use blaze_vfs::Root;
use blaze_vfs::RootedPath;
use blaze_vfs::in_memory_fs::InMemoryFileSystem;
use starlark::environment::GlobalsBuilder;
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::values::none::NoneType;

const ERROR_TEXT: &str = "an error of the package";

/// A BUILD-file function that records an error on the package and then interrupts the thread
/// that evaluates the file.
#[starlark_module]
fn error_then_interrupt_module(builder: &mut GlobalsBuilder) {
    fn error_then_interrupt<'v>(eval: &mut Evaluator<'v, '_, '_>) -> starlark::Result<NoneType> {
        let mut pkg_builder =
            TargetDefinitionContext::from_or_fail_allow_build_only(eval, "error_then_interrupt()")
                .expect("the BUILD thread's package builder");
        pkg_builder
            .get_local_event_handler()
            .handle(&Package::error(
                None,
                ERROR_TEXT,
                PackageLoadingCode::StarlarkEvalError,
            ));
        pkg_builder.set_contains_errors();
        drop(pkg_builder);
        blaze_util::thread_interrupt::interrupt_current();
        Ok(NoneType)
    }
}

#[test]
fn blaze_only_interrupt_after_an_error_is_suppressed_and_the_thread_stays_interrupted() {
    let provider = Arc::new(RuleClassProvider::create_bazel());
    let package_factory = PackageFactory::new(
        provider,
        PackageSettings::default(),
        Arc::new(NoopValidator),
        blaze_packages::package::package_overhead_estimator::NOOP_ESTIMATOR.clone(),
    );
    let file_system: blaze_vfs::FileSystemRef =
        Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let root = Root::from_path(blaze_vfs::Path::create_from_str("/workspace", &file_system));
    let semantics = Arc::new(StarlarkSemantics::default());
    let pkg_builder = package_factory.new_package_builder(
        PackageIdentifier::create_in_main_repo_str("pkg"),
        RootedPath::to_rooted_path(root, &PathFragment::create("pkg/BUILD")),
        None,
        None,
        &semantics,
        /* repository_mapping= */ EMPTY.clone(),
        /* main_repository_mapping= */ EMPTY.clone(),
        /* cpu_bound_semaphore= */ None,
        /* generator_map= */ None,
        /* config_setting_visibility_policy= */ None,
        /* globber= */ None,
    );
    let events = Arc::new(DebugPrintHandler::new(
        pkg_builder.get_local_event_handler_arc().clone(),
    ));
    let ctx = ThreadContext::new(Phase::Loading, semantics, events).with_payload(pkg_builder);
    let globals = GlobalsBuilder::standard()
        .with(error_then_interrupt_module)
        .build();
    // The comprehension's calls and iterations are interrupt checks.
    let program = blaze_starlark::eval::compile(
        FileKind::Build,
        "/workspace/pkg/BUILD",
        "error_then_interrupt()\n[str(x) for x in range(3)]\n".to_owned(),
    )
    .expect("the BUILD file compiles");

    let result = package_factory.execute_build_file(
        &ctx,
        program,
        &globals,
        &LoadMap::default(),
        Vec::new(),
        &EvalOptions::default(),
    );

    // The interrupt is suppressed: the package has an error of its own to return.
    assert!(result.is_ok());
    // Thread.currentThread().interrupt(): the status is set again for the caller.
    assert!(blaze_util::thread_interrupt::is_current_interrupted());
    // Clear it, so that nothing else on this test thread sees it.
    assert!(blaze_util::thread_interrupt::interrupted());
    let pkg_builder = ctx
        .take_payload::<TargetDefinitionContext>()
        .expect("the BUILD thread context holds the package builder");
    assert!(pkg_builder.contains_errors());
    let messages: Vec<String> = pkg_builder
        .get_local_event_handler()
        .get_events()
        .iter()
        .map(|e| e.get_message().into_owned())
        .collect();
    assert_eq!(messages, vec![ERROR_TEXT.to_owned()]);
}
