//! `ActionTemplateExpansionValue.key` after a command that analyzes and does not execute
//! (`cquery`). Blaze-only test: Java's `key` is a static method with nothing to install; here the
//! key type is blaze_sky_exec's and blaze_exec's templates reach it through a factory, which
//! every SkyframeExecutor installs when it is created. Analysis alone asks for a template's key
//! (the message of an action conflict, ActionConflictException.java:262).
//!
//! A test binary of its own: the factory is process-wide, and no other test of this binary may
//! install it first.

use std::any::Any;
use std::hash::{DefaultHasher, Hash, Hasher};

use blaze_actions::ActionLookupKeyRef;
use blaze_actions::actions::action_lookup::{ACTION_TEMPLATE_EXPANSION, ActionLookupKey};
use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_cmdline::Label;
use blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionValue;

/// A template's owner for the key.
#[derive(Debug, Hash, PartialEq, Eq)]
struct TemplateOwner;

impl std::fmt::Display for TemplateOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TEMPLATE_OWNER")
    }
}

impl ActionLookupKey for TemplateOwner {
    fn get_label(&self) -> Option<Label> {
        Some(Label::parse_canonical("//pkg:owner").unwrap())
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "TEMPLATE_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<TemplateOwner>()
    }
    fn key_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Before (negative control on the tree without the install in `skyframe_executor.rs`): the
/// call panicked at the not-ported marker of `ActionTemplateExpansionValue.key`
/// (action_template.rs:165, "no factory installed by blaze_sky_exec").
// Java: com/google/devtools/build/lib/skyframe/ActionTemplateExpansionValue.java:53 ActionTemplateExpansionValue.key
#[test]
fn template_expansion_key_after_cquery_without_execution() {
    let mut t = BuildIntegrationTestCase::new();
    t.write("pkg/BUILD", &["filegroup(name = \"fg\")"]);
    let result = t.run_command("cquery", &["//pkg:fg"]).clone();
    assert!(
        result.is_success(),
        "cquery: {:?}",
        result.get_failure_detail()
    );

    let owner = ActionLookupKeyRef::new(TemplateOwner);
    let key = blaze_exec::actions::action_template_expansion_key(owner.clone(), 0);
    assert_eq!(key.function_name(), ACTION_TEMPLATE_EXPANSION);
    assert!(key == ActionLookupKeyRef::new(ActionTemplateExpansionValue::key(owner, 0)));
}
