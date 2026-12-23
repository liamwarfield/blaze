//! The `replaceAllLiteral` case of `util/StringUtilitiesTest.java`. Blaze's port of
//! `StringUtilities.replaceAllLiteral` is in `template_expansion_action.rs`, beside its caller.

use blaze_actions::analysis::actions::template_expansion_action;

// Java: src/test/java/com/google/devtools/build/lib/util/StringUtilitiesTest.java:46 StringUtilitiesTest.replaceAllLiteral
#[test]
fn replace_all_literal() {
    assert_eq!(
        template_expansion_action::replace_all_literal("bababa", "ba", "ab"),
        "ababab"
    );
    assert_eq!(
        template_expansion_action::replace_all_literal("bababa", "ba", ""),
        ""
    );
    assert_eq!(
        template_expansion_action::replace_all_literal("bababa", "", "ab"),
        "bababa"
    );
}
