//! Execution of `lib/analysis/actions/BuildInfoFileWriteAction.java` (`TranslateBuildInfo`).

use std::io::Read;

use blaze_actions::actions::action::Action;
use blaze_actions::analysis::actions::build_info_file_write_action::{
    BuildInfoFileWriteAction, TranslateError,
};
use blaze_actions::analysis::actions::substitution::Substitution;
use blaze_actions::analysis::actions::template::Template;
use blaze_actions::analysis::actions::template_expansion_action::TemplateExpansionContextTemplateMetadata;
use blaze_actions::analysis::workspace_status_action::parse_values_in_insertion_order;
use blaze_protos::failure_details::execution::Code;
use blaze_util::java_hash_map::JavaHashMap;

use super::template_expansion_action::execute_template_expansion;
use super::{execution_category, failure_detail, get_input_path};
use crate::actions::{ActionExecutionException, ActionResult, ExecutableAction};
use crate::exec::action_execution_context::ActionExecutionContext;

impl ExecutableAction for BuildInfoFileWriteAction {
    /// Parses the workspace status file (`WorkspaceStatusAction.parseValues`), calls the Starlark
    /// translation callback with the values and expands the template with the returned dict
    /// (`TemplateExpansionAction.execute`).
    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteAction.java:97 BuildInfoFileWriteAction.execute
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        // Parse values from text file.
        let value_file = self
            .get_primary_input()
            .unwrap_or_else(|| panic!("NullPointerException: getPrimaryInput"));
        let parsed = (|| -> std::io::Result<Vec<(String, String)>> {
            let mut bytes = Vec::new();
            get_input_path(ctx, &value_file)
                .get_input_stream()?
                .read_to_end(&mut bytes)?;
            Ok(parse_values_in_insertion_order(&bytes))
        })();
        let parsed = match parsed {
            Ok(p) => p,
            Err(e) => {
                // Java: "Failed to parse workspace status: " + e.getMessage()
                let message = format!("Failed to parse workspace status: {e}");
                return Err(ActionExecutionException::with_cause(
                    message.clone(),
                    &super::io_exception_to_string(&e),
                    Some(self),
                    /* catastrophe= */ false,
                    failure_detail(&message, execution_category(Code::SourceInputIoException)),
                ));
            }
        };
        let values = java_hash_map_iteration_order(parsed);

        // Call Starlark callback function which takes workspace status file's content as an
        // input and produces a dict which is written to the output.
        let substitution_dict = match self.call_translation_callback(&values) {
            Ok(d) => d,
            Err(TranslateError::Callback(e)) => {
                let message = format!(
                    "Error during translating {} status file : {}",
                    if self.is_volatile_status() {
                        "volatile"
                    } else {
                        "stable"
                    },
                    e
                );
                return Err(non_action_failure(self, message, &e));
            }
            Err(TranslateError::NotStringDict(e)) => {
                let message = format!(
                    "BuildInfo translation callback function is expected to return dict of \
                     strings to strings, could not convert return value to Java type: {e}"
                );
                return Err(non_action_failure(self, message, &e));
            }
            Err(TranslateError::Interrupted) => {
                return Err(ActionExecutionException::new(
                    "interrupted",
                    Some(self),
                    /* catastrophe= */ false,
                    failure_detail(
                        "interrupted",
                        execution_category(Code::NonActionExecutionFailure),
                    ),
                ));
            }
        };
        let substitution_list: Vec<Substitution> = substitution_dict
            .into_iter()
            .map(|(k, v)| Substitution::of(k, v))
            .collect();
        execute_template_expansion(
            ctx,
            self,
            &TemplateExpansionContextTemplateMetadata {
                template: Template::for_artifact(self.get_template().clone()),
                primary_output: self.get_primary_output(),
                substitutions: substitution_list,
                make_executable: false,
            },
        )
    }
}

/// `new ActionExecutionException(message, e, this, false,
/// DetailedExitCode(Execution.NON_ACTION_EXECUTION_FAILURE))`.
fn non_action_failure(
    action: &BuildInfoFileWriteAction,
    message: String,
    cause: &str,
) -> ActionExecutionException {
    ActionExecutionException::with_cause(
        message.clone(),
        &cause,
        Some(action),
        /* catastrophe= */ false,
        failure_detail(
            &message,
            execution_category(Code::NonActionExecutionFailure),
        ),
    )
}

/// The iteration order of `values` in Java: `parseValues` puts the entries into a `HashMap`
/// (`new HashMap<>()`, keys in file order) and returns `ImmutableMap.copyOf` of it, which keeps
/// that order; `execute` copies them with `putAll` into another `new HashMap<>()`, which sizes its
/// table for the entry count before the first put (`putMapEntries`) and so may iterate in another
/// order; `Dict.immutableCopyOf` keeps the second map's order.
///
/// PORT: java-hash-order, through the shared `HashMap` model (`blaze_util::java_hash_map`).
// Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteAction.java:99 BuildInfoFileWriteAction.execute
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:120 WorkspaceStatusAction.parseValues
// JDK: java/util/HashMap.java:503 HashMap.putMapEntries (read from the JDK 25.0.1 source)
fn java_hash_map_iteration_order(entries: Vec<(String, String)>) -> Vec<(String, String)> {
    // parseValues: `result.put(key, value)` per line.
    let mut parsed = JavaHashMap::new();
    for (key, value) in entries {
        parsed.put(key, value);
    }
    // execute: `values.putAll(...)` into `new HashMap<>()`.
    let mut values = JavaHashMap::new();
    values.put_map_entries(&parsed.into_entries());
    values.into_entries()
}

/// Expected orders: `new HashMap<>()` filled with the keys in the given order, then `putAll` into
/// another `new HashMap<>()`, run on the oracle's embedded JDK (`java.runtime.version=25.0.2+10-LTS`;
/// probe `~/.cache/blaze/work/exec-6/jprobe/src/PutAllProbe.java`, output `out-oracle-jdk.txt`,
/// 2026-12-13). The three-, six- and the `key`/`STABLE_n` twelve-key cases are ones where the table
/// size of JDK 18 and older (`(int) (n / 0.75f + 1)`) gives another order.
///
/// Before: `java_hash_map_iteration_order` sized the second table with that older formula and gave
/// `BUILD_EMBED_LABEL, BUILD_HOST, BUILD_USER` for the default three keys (review F1).
#[cfg(test)]
mod tests {
    use super::java_hash_map_iteration_order;

    /// Entries for `keys`, each with a value of its own, and the keys of the order computed for
    /// them.
    fn order(keys: &[&str]) -> Vec<String> {
        let entries: Vec<(String, String)> = keys
            .iter()
            .map(|k| (k.to_string(), format!("value of {k}")))
            .collect();
        let result = java_hash_map_iteration_order(entries);
        for (k, v) in &result {
            assert_eq!(v, &format!("value of {k}"));
        }
        result.into_iter().map(|(k, _)| k).collect()
    }

    #[test]
    fn default_stable_status_keys() {
        assert_eq!(
            order(&["BUILD_EMBED_LABEL", "BUILD_HOST", "BUILD_USER"]),
            ["BUILD_HOST", "BUILD_EMBED_LABEL", "BUILD_USER"]
        );
    }

    #[test]
    fn default_volatile_status_key() {
        assert_eq!(order(&["BUILD_TIMESTAMP"]), ["BUILD_TIMESTAMP"]);
    }

    #[test]
    fn six_keys() {
        assert_eq!(
            order(&["k1", "k2", "k3", "k4", "k5", "k6"]),
            ["k3", "k4", "k5", "k6", "k1", "k2"]
        );
        assert_eq!(
            order(&[
                "BUILD_EMBED_LABEL",
                "BUILD_HOST",
                "BUILD_USER",
                "STABLE_GIT_COMMIT",
                "STABLE_GIT_BRANCH",
                "STABLE_VERSION",
            ]),
            [
                "STABLE_GIT_COMMIT",
                "BUILD_EMBED_LABEL",
                "STABLE_GIT_BRANCH",
                "STABLE_VERSION",
                "BUILD_HOST",
                "BUILD_USER",
            ]
        );
    }

    #[test]
    fn twelve_keys() {
        assert_eq!(
            order(&[
                "k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "k9", "k10", "k11", "k12",
            ]),
            [
                "k1", "k2", "k3", "k4", "k5", "k11", "k6", "k10", "k7", "k8", "k12", "k9",
            ]
        );
        assert_eq!(
            order(&[
                "key1", "key2", "key3", "key4", "key5", "key6", "key7", "key8", "key9", "key10",
                "key11", "key12",
            ]),
            [
                "key1", "key2", "key12", "key5", "key6", "key3", "key4", "key9", "key7", "key8",
                "key11", "key10",
            ]
        );
        assert_eq!(
            order(&[
                "BUILD_EMBED_LABEL",
                "BUILD_HOST",
                "BUILD_USER",
                "STABLE_1",
                "STABLE_2",
                "STABLE_3",
                "STABLE_4",
                "STABLE_5",
                "STABLE_6",
                "STABLE_7",
                "STABLE_8",
                "STABLE_9",
            ]),
            [
                "STABLE_1",
                "BUILD_EMBED_LABEL",
                "STABLE_3",
                "STABLE_2",
                "BUILD_HOST",
                "STABLE_9",
                "STABLE_8",
                "STABLE_5",
                "STABLE_4",
                "STABLE_7",
                "BUILD_USER",
                "STABLE_6",
            ]
        );
    }
}
