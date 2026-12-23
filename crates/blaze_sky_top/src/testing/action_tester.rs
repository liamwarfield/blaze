//! Port of `ActionTester` (src/test/java analysis/util/ActionTester.java): a test helper for
//! testing `Action` implementations.
//!
//! PORT: Java's attribute class is an enum class; here the caller passes the enum's constants in
//! declaration order (Java's `getEnumConstants()`), and a flipped-attribute set is an `IndexSet`
//! in that order (Java's `Sets.immutableEnumSet` iterates in ordinal order).

use std::hash::Hash;
use std::sync::Arc;

use blaze_actions::{ActionKeyContext, ActionRef};
use blaze_analysis::rule::actions_util::can_be_shared;
use indexmap::IndexSet;

/// A generator for action instances.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:37 ActionTester.ActionCombinationFactory
pub trait ActionCombinationFactory<E> {
    /// Returns a new action instance. The parameter `attributes_to_flip` is used to vary the
    /// parameters used to create the action.
    ///
    /// When called with identical parameters, this method should return different instances,
    /// but they should have the same key.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:61 ActionCombinationFactory.generate
    fn generate(&mut self, attributes_to_flip: &IndexSet<E>) -> ActionRef;
}

impl<E, F: FnMut(&IndexSet<E>) -> ActionRef> ActionCombinationFactory<E> for F {
    fn generate(&mut self, attributes_to_flip: &IndexSet<E>) -> ActionRef {
        self(attributes_to_flip)
    }
}

/// Test helper for testing `Action` implementations.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:34 ActionTester
pub struct ActionTester {
    action_key_context: Arc<ActionKeyContext>,
    actions: Vec<ActionRef>,
}

impl ActionTester {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:67 ActionTester.<init>
    pub fn new(action_key_context: Arc<ActionKeyContext>) -> ActionTester {
        ActionTester {
            action_key_context,
            actions: Vec::new(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:71 ActionTester.<init>
    pub fn new_with_fresh_key_context() -> ActionTester {
        ActionTester::new(Arc::new(ActionKeyContext::new()))
    }

    /// Creates all possible combinations of actions given a set of flags which can be either on
    /// or off. This requires that all combinations result in different actions, i.e., all flags
    /// must be orthogonal. The generated actions are added to a local list for a subsequent call
    /// to [`ActionTester::run_test`]. This method can be called multiple times to generate
    /// different sets of actions.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:82 ActionTester.combinations
    #[must_use]
    pub fn combinations<E: Copy + Eq + Hash>(
        mut self,
        attribute_class: &[E],
        factory: &mut impl ActionCombinationFactory<E>,
    ) -> ActionTester {
        let attributes_count = attribute_class.len();
        assert!(
            attributes_count <= 30,
            "Maximum attribute count is 30, more will overflow the max array size."
        );
        assert!(attributes_count > 0, "Minimum attribute count is 1");
        let count = 1u32 << attributes_count;
        let mut first_action: Option<ActionRef> = None;
        for i in 0..count {
            let action = factory.generate(&make_enum_set_initialized_to(attribute_class, i));
            self.actions.push(action.clone());
            // Check that creating the same action twice results in equal actions.
            let again = factory.generate(&make_enum_set_initialized_to(attribute_class, i));
            assert!(self.can_be_shared(&action, &again));
            if i == 0 {
                first_action = Some(action);
            }
        }
        // Check that the count is correct.
        let wrapped = factory.generate(&make_enum_set_initialized_to(attribute_class, count));
        assert!(self.can_be_shared(first_action.as_ref().expect("the first action"), &wrapped));
        self
    }

    /// Checks that all actions are different.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:116 ActionTester.runTest
    pub fn run_test(&self) {
        assert!(!self.actions.is_empty());
        for i in 0..self.actions.len() {
            for j in i + 1..self.actions.len() {
                assert!(
                    !self.can_be_shared(&self.actions[i], &self.actions[j]),
                    "{i} and {j}"
                );
            }
        }
    }

    /// `Actions.canBeShared(actionKeyContext, a, b)`; an interruption propagates as Java's
    /// `InterruptedException` does, failing the test.
    fn can_be_shared(&self, a: &ActionRef, b: &ActionRef) -> bool {
        can_be_shared(&self.action_key_context, a, b)
            .unwrap_or_else(|_| panic!("InterruptedException"))
    }
}

/// Tests that different actions have different keys. The factory makes one action for each
/// subset of `attribute_class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:131 ActionTester.runTest
pub fn run_test<E: Copy + Eq + Hash>(
    attribute_class: &[E],
    factory: &mut impl ActionCombinationFactory<E>,
    action_key_context: Arc<ActionKeyContext>,
) {
    ActionTester::new(action_key_context)
        .combinations(attribute_class, factory)
        .run_test();
}

/// The attributes whose bit is set in `seed`; bits at or above the attribute count are ignored.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/ActionTester.java:139 ActionTester.makeEnumSetInitializedTo
fn make_enum_set_initialized_to<E: Copy + Eq + Hash>(
    attribute_class: &[E],
    seed: u32,
) -> IndexSet<E> {
    let mut result = IndexSet::new();
    for (i, attribute) in attribute_class.iter().enumerate() {
        if (u64::from(seed) >> i) & 1 == 1 {
            result.insert(*attribute);
        }
    }
    result
}
