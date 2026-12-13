//! Port of `ActionEnvironmentFunction`: the effective value of a client environment variable for
//! actions, either its `--action_env` value (when the flag sets one explicitly) or the value from
//! the client environment.
//!
//! Java: com/google/devtools/build/lib/skyframe/ActionEnvironmentFunction.java. Registered for
//! `ACTION_ENVIRONMENT_VARIABLE` as at the pin (`SkyframeExecutor.skyFunctions`, :776); at the
//! pin no function or command requests its key.

use std::fmt;

use blaze_skyframe::precomputed::{ClientEnvironmentKey, EnvironmentVariableValue};
use blaze_skyframe::{ComputeError, Environment, FunctionHermeticity, Interrupted, Key, SkyKey};
use indexmap::{IndexMap, IndexSet};

use crate::precomputed::ACTION_ENV;
use crate::sky_functions::ACTION_ENVIRONMENT_VARIABLE;

/// `ActionEnvironmentFunction.Key`: the name of an environment variable. `Debug` is
/// `ACTION_ENVIRONMENT_VARIABLE:<name>` (Java `AbstractSkyKey.toString`).
// Java: com/google/devtools/build/lib/skyframe/ActionEnvironmentFunction.java:58 ActionEnvironmentFunction.Key
// PORT: skipped (rust-idiom): a struct key (Key::FUNCTION; no interning): ActionEnvironmentFunction.Key.<init>, ActionEnvironmentFunction.Key.create, ActionEnvironmentFunction.Key.intern, ActionEnvironmentFunction.Key.getSkyKeyInterner
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ActionEnvironmentKey(pub String);

impl ActionEnvironmentKey {
    /// Returns the key of this function for the environment variable `variable`.
    // Java: com/google/devtools/build/lib/skyframe/ActionEnvironmentFunction.java:52 ActionEnvironmentFunction.key
    pub fn key(variable: &str) -> ActionEnvironmentKey {
        ActionEnvironmentKey(variable.to_string())
    }
}

impl fmt::Debug for ActionEnvironmentKey {
    // Java: com/google/devtools/build/skyframe/AbstractSkyKey.java:59 AbstractSkyKey.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", ACTION_ENVIRONMENT_VARIABLE, self.0)
    }
}

impl Key for ActionEnvironmentKey {
    type Value = EnvironmentVariableValue;
    // Java: com/google/devtools/build/lib/skyframe/ActionEnvironmentFunction.java:76 ActionEnvironmentFunction.Key.functionName
    const FUNCTION: blaze_skyframe::SkyFunctionName = ACTION_ENVIRONMENT_VARIABLE;
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:26 SkyFunctions.ACTION_ENVIRONMENT_VARIABLE (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    /// Java: `EnvironmentVariableValue` is a record of one nullable string.
    // Java: com/google/devtools/build/lib/skyframe/EnvironmentVariableValue.java:28 EnvironmentVariableValue
    fn values_equal(old: &EnvironmentVariableValue, new: &EnvironmentVariableValue) -> bool {
        old == new
    }
}

/// The variable's `--action_env` value when the flag sets one, else the client environment's
/// value (`ClientEnvironmentFunction`).
///
/// PORT: Java returns the client environment node's value object itself; the typed function
/// returns an owned value, so this is a clone of it (an equal record).
// Java: com/google/devtools/build/lib/skyframe/ActionEnvironmentFunction.java:42 ActionEnvironmentFunction.compute
pub fn action_environment_function(
    key: &ActionEnvironmentKey,
    env: &mut Environment<'_>,
) -> Result<Option<EnvironmentVariableValue>, ComputeError> {
    let Some(action_env) = ACTION_ENV.get(env)? else {
        return Ok(None);
    };
    if let Some(Some(value)) = action_env.get(&key.0) {
        return Ok(Some(EnvironmentVariableValue(Some(value.clone()))));
    }
    Ok(env
        .get_value(ClientEnvironmentKey::key(&key.0))?
        .map(|value| (*value).clone()))
}

/// Returns a map of environment variable key => values, getting them from Skyframe. Returns
/// `None` if and only if some dependencies from Skyframe still need to be resolved.
///
/// The keys are taken in the order of `keys`, without duplicates (Java `toImmutableSet` over the
/// set's stream), and the map has that order.
// Java: com/google/devtools/build/lib/skyframe/ActionEnvironmentFunction.java:91 ActionEnvironmentFunction.getEnvironmentView
pub fn get_environment_view<'a>(
    env: &mut Environment<'_>,
    keys: impl IntoIterator<Item = &'a str>,
) -> Result<Option<IndexMap<String, Option<String>>>, Interrupted> {
    let skyframe_keys: IndexSet<ActionEnvironmentKey> =
        keys.into_iter().map(ActionEnvironmentKey::key).collect();
    let dyn_keys: Vec<SkyKey> = skyframe_keys.iter().cloned().map(SkyKey::new).collect();
    let values = env.get_values_and_exceptions(&dyn_keys)?;
    if env.values_missing() {
        return Ok(None);
    }

    let mut result = IndexMap::with_capacity(skyframe_keys.len());
    for key in &skyframe_keys {
        let Some(value) = values.get_typed(key) else {
            blaze_util::bug_report::send_bug_report(&format!(
                "ClientEnvironmentValue {key:?} was missing, this should never happen"
            ));
            return Ok(None);
        };
        result.insert(key.0.clone(), value.0.clone());
    }
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blaze_skyframe::{EvaluationContext, EvaluatorBuilder};

    use super::*;

    /// A function that reads `get_environment_view` for its variable names.
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct ViewKey(Vec<&'static str>);

    impl Key for ViewKey {
        type Value = IndexMap<String, Option<String>>;
        const FUNCTION: blaze_skyframe::SkyFunctionName =
            blaze_skyframe::SkyFunctionName("ACTION_ENVIRONMENT_VIEW_FOR_TEST");
        const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    }

    fn evaluator() -> blaze_skyframe::Evaluator {
        let client_env: Arc<IndexMap<String, String>> = Arc::new(IndexMap::from([
            ("B".to_string(), "client-b".to_string()),
            ("C".to_string(), "client-c".to_string()),
            ("A".to_string(), "client-a".to_string()),
        ]));
        let builder = ACTION_ENV.set(
            EvaluatorBuilder::new(),
            IndexMap::from([
                ("A".to_string(), Some("action-a".to_string())),
                ("B".to_string(), None),
            ]),
        );
        builder
            .typed_function::<ClientEnvironmentKey, _>(move |key, _env| {
                Ok(Some(EnvironmentVariableValue(
                    client_env.get(&key.0).cloned(),
                )))
            })
            .typed_function::<ActionEnvironmentKey, _>(action_environment_function)
            .typed_function::<ViewKey, _>(|key, env| {
                Ok(get_environment_view(env, key.0.iter().copied())?)
            })
            .build()
    }

    // An explicit --action_env value wins; a variable --action_env inherits (null value) or does
    // not name comes from the client environment; an unset variable has a null value.
    #[test]
    fn compute_prefers_an_explicit_action_env_value() {
        let evaluator = evaluator();
        let keys: Vec<ActionEnvironmentKey> = ["A", "B", "C", "D"]
            .into_iter()
            .map(ActionEnvironmentKey::key)
            .collect();
        let roots: Vec<SkyKey> = keys.iter().cloned().map(SkyKey::new).collect();
        let result = evaluator
            .evaluate(&roots, &EvaluationContext::default())
            .unwrap();
        let values: Vec<Option<String>> = keys
            .iter()
            .map(|k| result.get(k).unwrap().0.clone())
            .collect();
        assert_eq!(
            values,
            [
                Some("action-a".to_string()),
                Some("client-b".to_string()),
                Some("client-c".to_string()),
                None
            ]
        );
        assert_eq!(format!("{:?}", keys[0]), "ACTION_ENVIRONMENT_VARIABLE:A");
    }

    #[test]
    fn get_environment_view_keeps_the_order_of_the_keys_without_duplicates() {
        let evaluator = evaluator();
        let key = ViewKey(vec!["D", "B", "A", "B"]);
        let result = evaluator
            .evaluate(&[SkyKey::new(key.clone())], &EvaluationContext::default())
            .unwrap();
        let view = result.get(&key).unwrap();
        assert_eq!(
            view.iter()
                .map(|(k, v)| (k.as_str(), v.as_deref()))
                .collect::<Vec<_>>(),
            [
                ("D", None),
                ("B", Some("client-b")),
                ("A", Some("action-a"))
            ]
        );
    }
}
