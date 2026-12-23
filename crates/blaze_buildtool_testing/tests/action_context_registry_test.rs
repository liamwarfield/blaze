//! The action context registry `ExecutionTool.<init>` builds (ExecutionTool.java:151-210), seen
//! through commands:
//! - `--test_strategy` restricts `TestActionContext` to an identifier `StandaloneModule`
//!   registered. An unknown one is the registry's `AbruptExitException`
//!   (`RESTRICTION_UNMATCHED_TO_ACTION_CONTEXT`, exit 2), for build and for cquery, which
//!   constructs the `ExecutionTool` after analysis (BuildTool.java:520).
//! - The constructor's errors come in its order: a module's `registerActionContexts` (:177),
//!   then the spawn strategy registry (:205), then the context registry (:210).
//!
//! Expected texts and exit codes: the oracle (`bazel build --test_strategy=foo` and
//! `bazel cquery --test_strategy=foo`, exit 2, recorded 2026-12-22 under
//! ~/.cache/blaze/work/exec-6/dcc-probe/rec5b/) and the Java order above. Blaze-only tests:
//! no JUnit test at the pin covers them.

use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_exec::exec::exec_command_environment::ExecCommandEnvironment;
use blaze_exec::exec::module_action_context_registry::Builder as ModuleActionContextRegistryBuilder;
use blaze_exec::exec::spawn_strategy_registry::AbruptExitException;
use blaze_protos::failure_details::{self, FailureDetail, failure_detail};
use blaze_runtime::module::{BlazeModule, OptionsSupplier};

/// The oracle's two error lines for `--test_strategy=foo`.
const UNKNOWN_TEST_STRATEGY_ERROR: &str = "No context of type TestActionContext registered for requested value 'foo', available identifiers are: [exclusive, standalone]\n\
     unused [interface com.google.devtools.build.lib.analysis.test.TestActionContext]";

/// The start of `SpawnStrategyRegistry`'s error for an unknown `--spawn_strategy` value.
const UNKNOWN_SPAWN_STRATEGY_ERROR: &str = "'bogus' was requested for ";

const MODULE_ERROR: &str = "FailingRegistrationModule refused to register";

/// A module whose `registerActionContexts` throws.
struct FailingRegistrationModule;

impl OptionsSupplier for FailingRegistrationModule {}

impl BlazeModule for FailingRegistrationModule {
    fn name(&self) -> &'static str {
        "ActionContextRegistryTest.FailingRegistrationModule"
    }

    fn register_action_contexts(
        &self,
        _registry_builder: &mut ModuleActionContextRegistryBuilder,
        _env: &ExecCommandEnvironment,
    ) -> Result<(), AbruptExitException> {
        Err(AbruptExitException::new(FailureDetail {
            message: MODULE_ERROR.to_owned(),
            category: Some(failure_detail::Category::ExecutionOptions(
                failure_details::ExecutionOptions {
                    code: failure_details::execution_options::Code::RestrictionUnmatchedToActionContext
                        as i32,
                },
            )),
        }))
    }
}

fn write_genrule(t: &BuildIntegrationTestCase) {
    t.write(
        "x/BUILD",
        &["genrule(name = 'x', outs = ['x.out'], cmd = 'touch $@')"],
    );
}

/// The command's errors: the collected events and the client's stderr.
fn errors(t: &BuildIntegrationTestCase) -> String {
    let mut text: String = t
        .events()
        .iter()
        .map(|e| format!("{}\n", e.get_message()))
        .collect();
    text.push_str(&t.out_err().err_as_latin1());
    text
}

#[test]
fn build_with_unknown_test_strategy_fails_with_the_registry_error() {
    let mut t = BuildIntegrationTestCase::new();
    write_genrule(&t);
    t.add_options(&["--test_strategy=foo"]);
    let result = t.build_target(&["//x"]);
    assert_eq!(result.get_exit_code().get_numeric_exit_code(), 2);
    let errors = errors(&t);
    assert!(errors.contains(UNKNOWN_TEST_STRATEGY_ERROR), "{errors}");
}

#[test]
fn cquery_with_unknown_test_strategy_fails_with_the_registry_error() {
    let mut t = BuildIntegrationTestCase::new();
    write_genrule(&t);
    let result = t.run_command("cquery", &["--test_strategy=foo", "//x"]);
    assert_eq!(result.get_exit_code().get_numeric_exit_code(), 2);
    let errors = errors(&t);
    assert!(errors.contains(UNKNOWN_TEST_STRATEGY_ERROR), "{errors}");
}

#[test]
fn build_with_a_registered_test_strategy_succeeds() {
    for strategy in ["", "exclusive", "standalone"] {
        let mut t = BuildIntegrationTestCase::new();
        write_genrule(&t);
        t.add_options(&[&format!("--test_strategy={strategy}")]);
        assert!(
            t.build_target(&["//x"]).is_success(),
            "--test_strategy={strategy}"
        );
    }
}

#[test]
fn module_registration_error_comes_before_spawn_strategy_error() {
    let mut t =
        BuildIntegrationTestCase::new_with_modules(vec![Arc::new(FailingRegistrationModule)]);
    write_genrule(&t);
    t.add_options(&["--spawn_strategy=bogus"]);
    let result = t.build_target(&["//x"]);
    assert!(!result.is_success());
    let errors = errors(&t);
    assert!(errors.contains(MODULE_ERROR), "{errors}");
    assert!(!errors.contains(UNKNOWN_SPAWN_STRATEGY_ERROR), "{errors}");
}

#[test]
fn module_registration_error_comes_before_context_registry_error() {
    let mut t =
        BuildIntegrationTestCase::new_with_modules(vec![Arc::new(FailingRegistrationModule)]);
    write_genrule(&t);
    t.add_options(&["--test_strategy=foo"]);
    let result = t.build_target(&["//x"]);
    assert!(!result.is_success());
    let errors = errors(&t);
    assert!(errors.contains(MODULE_ERROR), "{errors}");
    assert!(!errors.contains(UNKNOWN_TEST_STRATEGY_ERROR), "{errors}");
}

#[test]
fn spawn_strategy_error_comes_before_context_registry_error() {
    let mut t = BuildIntegrationTestCase::new();
    write_genrule(&t);
    t.add_options(&["--spawn_strategy=bogus", "--test_strategy=foo"]);
    let result = t.build_target(&["//x"]);
    assert!(!result.is_success());
    let errors = errors(&t);
    assert!(errors.contains(UNKNOWN_SPAWN_STRATEGY_ERROR), "{errors}");
    assert!(!errors.contains(UNKNOWN_TEST_STRATEGY_ERROR), "{errors}");
}

/// cquery constructs the `ExecutionTool` after analysis (BuildTool.java:520), so it runs the
/// modules' `registerActionContexts`: a module's error stops it as it stops a build.
#[test]
fn cquery_runs_the_module_registrations() {
    let mut t =
        BuildIntegrationTestCase::new_with_modules(vec![Arc::new(FailingRegistrationModule)]);
    write_genrule(&t);
    let result = t.run_command("cquery", &["//x"]);
    assert!(!result.is_success());
    let errors = errors(&t);
    assert!(errors.contains(MODULE_ERROR), "{errors}");
}
