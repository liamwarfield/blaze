//! `ActionEnvironment` (the configuration-level part) and `BazelRuleClassProvider.SHELL_ACTION_ENV`.
//!
//! PORT: Java has one class. This is its configuration-level part (the fixed map and the
//! inherited set, sorted, for content); it holds the action layer's interned instance
//! (`blaze_actions::ActionEnvironment`, see `actions_environment`), which actions fingerprint
//! and whose order is Java's.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use blaze_optdefs::fragment::bazel_rule_class_provider::BazelRuleClassProviderStrictActionEnvOptions;
use blaze_optdefs::fragment::core_options::CoreOptions;
use blaze_optdefs::fragment::shell_configuration::ShellConfigurationOptions;
use blaze_options::EnvVar;
use blaze_vfs::PathFragment;

use crate::build_options::BuildOptions;

// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:48 ActionEnvironment
/// Environment variables for build or test actions: fixed values and names inherited from the
/// client environment.
#[derive(Clone)]
pub struct ActionEnvironment {
    fixed_env: BTreeMap<String, String>,
    inherited_env: BTreeSet<String>,
    /// The action layer's instance of this environment, interned when this one was made.
    // PORT: Java has one class, whose `split` interns the instance it makes
    // (ActionEnvironment.java:80 -> :67-72); this port of the configuration's part holds the
    // action layer's interned instance from the moment it is made, so a configuration's
    // environment is interned when the configuration value is created and stays interned while
    // the value lives (review N-5, 2026-12-13). Not part of equality or the hash.
    actions_environment: Arc<blaze_actions::ActionEnvironment>,
}

impl ActionEnvironment {
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:50 ActionEnvironment.EMPTY
    pub fn empty() -> Self {
        ActionEnvironment {
            fixed_env: BTreeMap::new(),
            inherited_env: BTreeSet::new(),
            actions_environment: Arc::new(blaze_actions::ActionEnvironment::Empty),
        }
    }

    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:80 ActionEnvironment.split
    /// Splits the given map into a map of variables with a fixed value, and a set of variables
    /// that should be inherited, the latter of which are identified by having a `null` value in
    /// the given map.
    pub fn split(env: &BTreeMap<String, Option<String>>) -> Self {
        let mut fixed_env = BTreeMap::new();
        let mut inherited_env = BTreeSet::new();
        for (k, v) in env {
            match v {
                Some(v) => {
                    fixed_env.insert(k.clone(), v.clone());
                }
                None => {
                    inherited_env.insert(k.clone());
                }
            }
        }
        // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:90 ActionEnvironment.split
        let actions_environment = Arc::new(blaze_actions::ActionEnvironment::create(
            fixed_env
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            inherited_env.iter().cloned().collect(),
        ));
        ActionEnvironment {
            fixed_env,
            inherited_env,
            actions_environment,
        }
    }

    /// The action layer's instance of this environment (`BuildConfigurationValue
    /// .getActionEnvironment()` as the object actions fingerprint): the one interned when this
    /// environment was made.
    // PORT: no Java counterpart (one class in Java; see the field).
    pub fn actions_environment(&self) -> &Arc<blaze_actions::ActionEnvironment> {
        &self.actions_environment
    }

    // PORT: content only; iteration order is not Java's (use actions_environment() for order).
    pub fn get_fixed_env(&self) -> &BTreeMap<String, String> {
        &self.fixed_env
    }

    // PORT: content only; iteration order is not Java's (use actions_environment() for order).
    pub fn get_inherited_env(&self) -> &BTreeSet<String> {
        &self.inherited_env
    }
}

impl Default for ActionEnvironment {
    fn default() -> Self {
        ActionEnvironment::empty()
    }
}

// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:199 ActionEnvironment.SimpleActionEnvironment.equals
impl PartialEq for ActionEnvironment {
    fn eq(&self, other: &Self) -> bool {
        self.fixed_env == other.fixed_env && self.inherited_env == other.inherited_env
    }
}

impl Eq for ActionEnvironment {}

// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:210 ActionEnvironment.SimpleActionEnvironment.hashCode
impl std::hash::Hash for ActionEnvironment {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.fixed_env.hash(state);
        self.inherited_env.hash(state);
    }
}

impl std::fmt::Debug for ActionEnvironment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActionEnvironment")
            .field("fixed_env", &self.fixed_env)
            .field("inherited_env", &self.inherited_env)
            .finish()
    }
}

const FALLBACK_SHELL: &str = "/bin/bash";

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:116 BazelRuleClassProvider.getDefaultPathFromOptions
/// PORT: `System.getenv("BAZEL_SH")` is the server's environment; Blaze runs in-process, so it is
/// the process environment.
pub fn get_default_path_from_options(options: &ShellConfigurationOptions) -> Option<PathFragment> {
    if let Some(shell_executable) = &options.shell_executable {
        return Some(shell_executable.0.clone());
    }
    // Honor BAZEL_SH env variable for backwards compatibility.
    std::env::var_os("BAZEL_SH")
        .map(|path| PathFragment::create(&blaze_util::string_encoding::platform_to_internal(&path)))
}

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:130 BazelRuleClassProvider.getShellExecutableForOs
pub fn get_shell_executable_for_os(options: &ShellConfigurationOptions) -> PathFragment {
    // PORT: Linux only; SHELL_EXECUTABLES maps LINUX to /bin/bash.
    get_default_path_from_options(options).unwrap_or_else(|| PathFragment::create(FALLBACK_SHELL))
}

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:163 BazelRuleClassProvider.pathOrDefault
pub fn path_or_default(_path: Option<&str>, _sh: Option<&PathFragment>) -> String {
    // PORT: skipped (platform): Windows only (MSYS root computation).
    "/bin:/usr/bin:/usr/local/bin".to_string()
}

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:139 BazelRuleClassProvider.SHELL_ACTION_ENV
pub fn shell_action_env(options: &BuildOptions) -> ActionEnvironment {
    if options.has_no_config() {
        return ActionEnvironment::empty();
    }
    let strict_action_env = options
        .get::<BazelRuleClassProviderStrictActionEnvOptions>()
        .expect("StrictActionEnvOptions")
        .use_strict_action_env;
    let shell_executable = get_shell_executable_for_os(
        options
            .get::<ShellConfigurationOptions>()
            .expect("ShellConfiguration.Options"),
    );

    let mut env: BTreeMap<String, Option<String>> = BTreeMap::new();

    // All entries in the builder that have a value of null inherit the value from the client
    // environment, which is only known at execution time - we don't want to bake the client env
    // into the configuration since any change to the configuration requires rerunning the full
    // analysis phase.
    if !strict_action_env {
        env.insert("LD_LIBRARY_PATH".into(), None);
    }

    if strict_action_env {
        env.insert(
            "PATH".into(),
            Some(path_or_default(None, Some(&shell_executable))),
        );
    } else {
        // The previous implementation used System.getenv (which uses the server's environment),
        // and fell back to a hard-coded "/bin:/usr/bin" if PATH was not set.
        env.insert("PATH".into(), None);
    }

    // Shell environment variables specified via options take precedence over the ones inherited
    // from the fragments. In the long run, these fragments will be replaced by appropriate
    // default rc files anyway.
    let core = options.get::<CoreOptions>().expect("CoreOptions");
    for env_var in &core.action_environment {
        match env_var {
            EnvVar::Set { name, value } => {
                env.insert(name.clone(), Some(value.clone()));
            }
            EnvVar::Inherit { name } => {
                env.insert(name.clone(), None);
            }
            EnvVar::Unset { name } => {
                env.remove(name);
            }
        }
    }

    if !crate::build_configuration_value::runfiles_enabled(core) {
        // Setting this environment variable is for telling the binary running in a Bazel action
        // when to use runfiles library or runfiles tree.
        env.insert("RUNFILES_MANIFEST_ONLY".into(), Some("1".into()));
    }

    ActionEnvironment::split(&env)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Not a Java test: ActionEnvironment.split interns what it makes (ActionEnvironment.java:90
    // -> create :72), so while one configuration's environment lives an equal environment made
    // later is the same instance, and an empty one is EMPTY (:69).
    #[test]
    fn split_holds_the_interned_action_layer_environment() {
        let env: BTreeMap<String, Option<String>> = BTreeMap::from([
            ("PATH".to_string(), Some("/bin".to_string())),
            ("HOME".to_string(), None),
        ]);
        let first = ActionEnvironment::split(&env);
        let second = ActionEnvironment::split(&env);
        match (
            &**first.actions_environment(),
            &**second.actions_environment(),
        ) {
            (
                blaze_actions::ActionEnvironment::Simple(a),
                blaze_actions::ActionEnvironment::Simple(b),
            ) => assert!(std::sync::Arc::ptr_eq(a, b)),
            other => panic!("not two simple environments: {other:?}"),
        }
        assert_eq!(
            first.actions_environment().get_inherited_env(),
            indexmap::IndexSet::from(["HOME".to_string()])
        );
        assert_eq!(
            **ActionEnvironment::split(&BTreeMap::new()).actions_environment(),
            blaze_actions::ActionEnvironment::Empty
        );
    }
}
