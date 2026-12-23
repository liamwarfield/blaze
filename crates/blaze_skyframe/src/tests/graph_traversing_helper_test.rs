//! Port of `skyframe/GraphTraversingHelperTest.java` (src/test/java).
//!
//! PORT: Java drives the helper with a mocked `SkyFunction.Environment` whose lookup result is
//! set by hand. Here the helper runs inside a real evaluation: a `parent` node calls it, and the
//! deps are test nodes in the states the mocks give (a value, a `SomeErrorException`, a dep the
//! environment counts as missing). Each test records what the one call of the helper returned.
//! The bug reporter is the overload's `log_unexpected` function, which gets the formatted
//! message (see graph_traversing_helper.rs).

use super::*;

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:32 GraphTraversingHelperTest

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:40 GraphTraversingHelperTest.SomeOtherErrorException
#[derive(Debug, Clone, PartialEq)]
struct SomeOtherErrorException;
impl fmt::Display for SomeOtherErrorException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("")
    }
}
impl std::error::Error for SomeOtherErrorException {}

fn catches_some_error_exception(e: &SkyError) -> bool {
    e.downcast_ref::<SomeErrorException>().is_some()
}

fn catches_some_other_error_exception(e: &SkyError) -> bool {
    e.downcast_ref::<SomeOtherErrorException>().is_some()
}

/// Makes `name` a node that throws `SomeErrorException` (Java's `ValueOrUntypedException.ofExn`
/// of `exn`).
fn set_error(tester: &Tester, name: &'static str) {
    tester.set_has_error(name, true);
}

/// Makes `name` a dep that is not done when `parent` first requests it: a plain value, read by a
/// restartable `parent` (see [`run_helper_before_compute`]).
///
/// Java's mock returns null from `getValuesAndExceptions` with `valuesMissing()` true, the state
/// of a dep that is not done. In restartable mode a request of a dep that is not done reads it as
/// missing and evaluates nothing (`EvaluatorBuilder::restartable`).
fn set_not_done(tester: &Tester, name: &'static str) {
    tester.set(name, "value");
}

/// Evaluates `parent` (keep going, one thread), whose function calls `helper` once with the
/// environment; returns what each call returned.
fn run_helper(
    tester: Arc<Tester>,
    helper: impl Fn(&mut Environment<'_>) -> Result<bool, Interrupted> + Send + Sync + 'static,
) -> Vec<bool> {
    run_helper_with(tester, tester_evaluator, helper)
}

/// As [`run_helper`] with the test functions restartable, and returns what the first call of the
/// helper returned: the call made before any dep of `parent` is done. The later run after the
/// restart (the deps done) is not part of the Java tests, whose mock answers one call.
fn run_helper_before_compute(
    tester: Arc<Tester>,
    helper: impl Fn(&mut Environment<'_>) -> Result<bool, Interrupted> + Send + Sync + 'static,
) -> bool {
    let results = run_helper_with(
        tester,
        super::restartable_tester::restartable_tester_evaluator,
        helper,
    );
    results[0]
}

fn run_helper_with(
    tester: Arc<Tester>,
    make_evaluator: fn(Arc<Tester>) -> Evaluator,
    helper: impl Fn(&mut Environment<'_>) -> Result<bool, Interrupted> + Send + Sync + 'static,
) -> Vec<bool> {
    let results = Arc::new(Mutex::new(Vec::new()));
    tester.set_builder("parent", {
        let results = results.clone();
        move |_, env| {
            let values_missing = helper(env)?;
            results.lock().push(values_missing);
            Ok(if values_missing {
                None
            } else {
                Some("done".to_owned())
            })
        }
    });
    let ev = make_evaluator(tester);
    let _ = eval(&ev, true, 1, &[k("parent")]);
    let results = results.lock().clone();
    results
}

fn missing_message(key: &SkyKey) -> String {
    format!("Value for: '{key:?}' was missing, this should never happen")
}

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:45 GraphTraversingHelperTest.declareDependenciesAndCheckIfValuesMissing_valuesMissingBeforeCompute
#[test]
fn declare_dependencies_and_check_if_values_missing_values_missing_before_compute() {
    let tester = new_tester();
    set_not_done(&tester, "keyA");
    let values_missing = run_helper_before_compute(tester, |env| {
        crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing(
            env,
            &[k("keyA")],
            catches_some_other_error_exception,
        )
    });
    assert!(values_missing);
}

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:56 GraphTraversingHelperTest.declareDependenciesAndCheckIfValuesMissing_valuesMissingAfterCompute
#[test]
fn declare_dependencies_and_check_if_values_missing_values_missing_after_compute() {
    let tester = new_tester();
    set_error(&tester, "keyA");
    let reported = Arc::new(Mutex::new(Vec::<String>::new()));
    let results = run_helper(tester, {
        let reported = reported.clone();
        move |env| {
            crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing_with_reporter(
                env,
                &[k("keyA")],
                catches_some_other_error_exception,
                // exceptionClass2 is null: nothing else is caught.
                &|m| reported.lock().push(m.to_owned()),
            )
        }
    });
    // verify(mockReporter).logUnexpected(..., keyA); verifyNoMoreInteractions(mockReporter).
    assert_eq!(*reported.lock(), vec![missing_message(&k("keyA"))]);
    assert_eq!(results, vec![true]);
}

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:77 GraphTraversingHelperTest.declareDependenciesAndCheckIfValuesMissing_notValuesMissingAfterCompute
#[test]
fn declare_dependencies_and_check_if_values_missing_not_values_missing_after_compute() {
    let tester = new_tester();
    set_error(&tester, "keyA");
    tester.set("keyB", "value");
    let results = run_helper(tester, |env| {
        crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing(
            env,
            &[k("keyA"), k("keyB")],
            catches_some_error_exception,
        )
    });
    assert_eq!(results, vec![false]);
}

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:96 GraphTraversingHelperTest.declareDependenciesAndCheckIfValuesMissing_nullAfterError_hasCorrectKeyInBugReport
#[test]
fn declare_dependencies_and_check_if_values_missing_null_after_error_has_correct_key_in_bug_report()
{
    let tester = new_tester();
    set_error(&tester, "keyA");
    // PORT: Java's keyB is `ValueOrUntypedException.ofNull()` (neither a value nor an exception)
    // with `valuesMissing()` false. A real evaluation gives no such dep: a dep that is not done is
    // missing. keyB here throws an exception the helper does not catch, which leaves the lookup
    // null in the same way (`getOrThrow` returns null), so the reporter must name keyB, not keyA.
    tester.set_builder("keyB", |_, _| {
        Err(SkyFunctionException::persistent(SomeOtherErrorException).into())
    });
    let reported = Arc::new(Mutex::new(Vec::<String>::new()));
    let results = run_helper(tester, {
        let reported = reported.clone();
        move |env| {
            crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing_with_reporter(
                env,
                &[k("keyA"), k("keyB")],
                catches_some_error_exception,
                &|m| reported.lock().push(m.to_owned()),
            )
        }
    });
    assert_eq!(results, vec![true]);
    assert_eq!(*reported.lock(), vec![missing_message(&k("keyB"))]);
}

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:121 GraphTraversingHelperTest.declareDependenciesAndCheckIfValuesMissingMaybeWithExceptions_beforeCompute
#[test]
fn declare_dependencies_and_check_if_values_missing_maybe_with_exceptions_before_compute() {
    let tester = new_tester();
    set_not_done(&tester, "keyB");
    let values_missing = run_helper_before_compute(tester, |env| {
        crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing_maybe_with_exceptions(
            env,
            &[k("keyB")],
        )
    });
    assert!(values_missing);
}

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:133 GraphTraversingHelperTest.declareDependenciesAndCheckIfValuesMissingMaybeWithExceptions_valuesMissing
#[test]
fn declare_dependencies_and_check_if_values_missing_maybe_with_exceptions_values_missing() {
    let tester = new_tester();
    set_error(&tester, "keyA");
    let results = run_helper(tester, |env| {
        crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing_maybe_with_exceptions(
            env,
            &[k("keyA")],
        )
    });
    assert_eq!(results, vec![true]);
}

// Java: src/test/java/com/google/devtools/build/skyframe/GraphTraversingHelperTest.java:147 GraphTraversingHelperTest.declareDependenciesAndCheckIfValuesMissingMaybeWithExceptions_notValuesMissing
#[test]
fn declare_dependencies_and_check_if_values_missing_maybe_with_exceptions_not_values_missing() {
    let tester = new_tester();
    tester.set("keyB", "value");
    let results = run_helper(tester, |env| {
        crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing_maybe_with_exceptions(
            env,
            &[k("keyB")],
        )
    });
    assert_eq!(results, vec![false]);
}
