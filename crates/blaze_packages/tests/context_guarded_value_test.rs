//! Port of the JUnit test `ContextGuardedValueTest`: `ContextGuardedValue.onlyInAllowedRepos`
//! is `Guard::InAllowedRepos`, and the `BazelCompileContext` client data is the label of the
//! file being compiled.

use blaze_cmdline::{Label, PackageIdentifier};
use blaze_packages::builtins::env::Guard;
use blaze_starlark::StarlarkSemantics;

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:97 ContextGuardedValueTest.createClientData
fn create_client_data(caller_label_str: &str) -> Label {
    // BazelCompileContext.create(label, "unused_caller.bzl"): the guard reads only the label.
    Label::parse_canonical_unchecked(caller_label_str)
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:102 ContextGuardedValueTest.createGuard
fn create_guard(allowed_label_strs: &[&str]) -> Guard {
    let mut allowed_entries: Vec<PackageIdentifier> = Vec::new();
    for label_str in allowed_label_strs {
        let entry = PackageIdentifier::parse(label_str).expect("a package identifier");
        // toImmutableSet: the first of equal entries stays.
        if !allowed_entries.contains(&entry) {
            allowed_entries.push(entry);
        }
    }
    Guard::InAllowedRepos { allowed_entries }
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:119 ContextGuardedValueTest.assertAllowed
fn assert_allowed(caller_label_str: &str, allowed_label_strs: &[&str]) {
    let client_data = create_client_data(caller_label_str);
    let guard = create_guard(allowed_label_strs);
    assert!(
        guard.is_object_accessible_using_semantics(
            &StarlarkSemantics::default(),
            Some(&client_data)
        ),
        "{caller_label_str} should be allowed by {allowed_label_strs:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:126 ContextGuardedValueTest.assertNotAllowed
fn assert_not_allowed(caller_label_str: &str, allowed_label_strs: &[&str]) {
    let client_data = create_client_data(caller_label_str);
    let guard = create_guard(allowed_label_strs);
    assert!(
        !guard.is_object_accessible_using_semantics(
            &StarlarkSemantics::default(),
            Some(&client_data)
        ),
        "{caller_label_str} should not be allowed by {allowed_label_strs:?}"
    );
}

/// The empty string must not mean "allow everything"; most allowlists have an entry like
/// ("", "tools/build_defs/lang").
// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:39 ContextGuardedValueTest.emptyRepoAllowed_doesntMatchNonAllowed
#[test]
fn empty_repo_allowed_doesnt_match_non_allowed() {
    assert_not_allowed("@mylang//bar:baz", &["@//tools/lang"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:44 ContextGuardedValueTest.emptyRepoAllowed_matchesAllowed
#[test]
fn empty_repo_allowed_matches_allowed() {
    assert_allowed("@//tools/lang", &["@//tools/lang"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:49 ContextGuardedValueTest.workspaceRepo_matchesAllowedRepo
#[test]
fn workspace_repo_matches_allowed_repo() {
    assert_allowed("@rules_foo//tools/lang", &["@rules_foo//"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:54 ContextGuardedValueTest.workspaceRepo_doesntMatchCommonSubstr
#[test]
fn workspace_repo_doesnt_match_common_substr() {
    assert_not_allowed("@my_rules_foo_helper//tools/lang", &["@rules_foo//"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:59 ContextGuardedValueTest.bzlmodRepo_matchesStart
#[test]
fn bzlmod_repo_matches_start() {
    assert_allowed("@rules_foo+override//tools/lang", &["@rules_foo//"]);
    assert_allowed("@rules_foo+1.2.3//tools/lang", &["@rules_foo//"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:65 ContextGuardedValueTest.bzlmodRepo_matchesWithin
#[test]
fn bzlmod_repo_matches_within() {
    assert_allowed(
        "@rules_lang+override+ext+foo_helper//tools/lang",
        &["@foo_helper//"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:70 ContextGuardedValueTest.bzlmodRepo_doesntMatchCommonSubstr
#[test]
fn bzlmod_repo_doesnt_match_common_substr() {
    assert_not_allowed(
        "@rules_lang+override+ext+my_foo_helper_lib//tools/lang",
        &["@foo_helper//"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:75 ContextGuardedValueTest.reposWithDotsDontMatch
#[test]
fn repos_with_dots_dont_match() {
    assert_not_allowed("@my.lang//foo", &["@my_lang//"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlarkbuildapi/core/ContextGuardedValueTest.java:80 ContextGuardedValueTest.verifySomeRealisticCases
#[test]
fn verify_some_realistic_cases() {
    // Python with workspace
    assert_allowed(
        "@//tools/build_defs/python/private",
        &["@//tools/build_defs/python"],
    );
    assert_allowed("@rules_python//python/private", &["@rules_python//"]);

    // Python with bzlmod
    assert_allowed(
        "@rules_python+override+internal_deps+rules_python_internal//private",
        &["@rules_python//"],
    );

    // CC with workspace
    assert_allowed("@//tools/build_defs/cc", &["@//tools/build_defs/cc"]);
    assert_not_allowed("@rules_cc_helper//tools/build_defs/cc", &["@rules_cc//"]);

    // CC with Bzlmod
    assert_allowed(
        "@rules_cc+1.2.3+ext_name+local_cc_config//foo",
        &["@local_cc_config//"],
    );
}
