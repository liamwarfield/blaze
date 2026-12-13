//! Port of `GraphTraversingHelper`: checks that requested nodes are done in the graph.

use crate::environment::Environment;
use crate::{Interrupted, SkyError, SkyKey};

/// Requests `sky_keys` (`getValuesAndExceptions`) and returns false iff for each key the node is
/// done with a value, or with an error that `catch` accepts (Java: one of the exception classes
/// given). Only use this helper if you know what you are doing! Most Skyframe users should not
/// need to call it.
///
/// PORT: Java's exception classes are a predicate on the dependency's exception (Rust has no
/// `Class` objects); `null` classes are a predicate that accepts nothing. Java's checks that a
/// class is not a `RuntimeException` or an `InterruptedException`
/// (`SkyFunctionException.validateExceptionType`) have no Rust counterpart.
// Java: com/google/devtools/build/skyframe/GraphTraversingHelper.java:37 GraphTraversingHelper.declareDependenciesAndCheckIfValuesMissing
// Java: com/google/devtools/build/skyframe/GraphTraversingHelper.java:51 GraphTraversingHelper.declareDependenciesAndCheckIfValuesMissing
// Java: com/google/devtools/build/skyframe/GraphTraversingHelper.java:58 GraphTraversingHelper.declareDependenciesAndCheckIfValuesMissing
pub fn declare_dependencies_and_check_if_values_missing(
    env: &mut Environment<'_>,
    sky_keys: &[SkyKey],
    catch: impl Fn(&SkyError) -> bool,
) -> Result<bool, Interrupted> {
    declare_dependencies_and_check_if_values_missing_with_reporter(
        env,
        sky_keys,
        catch,
        &|message| blaze_util::bug_report::log_unexpected(message),
    )
}

/// [`declare_dependencies_and_check_if_values_missing`] with the bug reporter's `logUnexpected`
/// given (Java's `@VisibleForTesting` overload with a `BugReporter`).
///
/// PORT: Blaze's `BugReporter` has no `logUnexpected` (blaze_util); the reporter is the function
/// that receives the formatted message.
// Java: com/google/devtools/build/skyframe/GraphTraversingHelper.java:70 GraphTraversingHelper.declareDependenciesAndCheckIfValuesMissing
pub(crate) fn declare_dependencies_and_check_if_values_missing_with_reporter(
    env: &mut Environment<'_>,
    sky_keys: &[SkyKey],
    catch: impl Fn(&SkyError) -> bool,
    log_unexpected: &dyn Fn(&str),
) -> Result<bool, Interrupted> {
    let result = env.get_values_and_exceptions(sky_keys)?;
    if env.values_missing() {
        return Ok(true);
    }
    for key in sky_keys {
        match result.get_or_throw_dyn_with(key, |e| catch(e).then_some(())) {
            Ok(Some(_)) => {}
            Ok(None) => {
                log_unexpected(&format!(
                    "Value for: '{key:?}' was missing, this should never happen"
                ));
                return Ok(true);
            }
            // One of the expected exceptions.
            Err(()) => continue,
        }
    }
    Ok(false)
}

/// Requests `sky_keys` and returns false iff for each key the node is done with a value in the
/// graph, and every node evaluated successfully without an exception.
///
/// Prefer [`declare_dependencies_and_check_if_values_missing`] when possible. This method is for
/// `SkyFunction` callers that don't handle child exceptions themselves, and just want to
/// propagate child exceptions upwards via Skyframe.
// Java: com/google/devtools/build/skyframe/GraphTraversingHelper.java:110 GraphTraversingHelper.declareDependenciesAndCheckIfValuesMissingMaybeWithExceptions
pub fn declare_dependencies_and_check_if_values_missing_maybe_with_exceptions(
    env: &mut Environment<'_>,
    sky_keys: &[SkyKey],
) -> Result<bool, Interrupted> {
    let result = env.get_values_and_exceptions(sky_keys)?;
    if env.values_missing() {
        return Ok(true);
    }
    for key in sky_keys {
        if result.get(key).is_none() {
            return Ok(true);
        }
    }
    Ok(false)
}
