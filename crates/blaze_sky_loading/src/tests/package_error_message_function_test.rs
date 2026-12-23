//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/PackageErrorMessageFunctionTest.java`.
//!
//! PORT: the Java class runs on `BuildViewTestCase`'s executor; here it is this crate's
//! `TestSetup` with Bazel's rules (the loading functions PACKAGE_ERROR_MESSAGE needs). Events go
//! to a `StoredEventHandler`, so no fail-fast handler has to be removed.

use std::sync::Arc;

use blaze_cmdline::PackageIdentifier;
use blaze_events::StoredEventHandler;
use blaze_skyframe::SkyKey;

use crate::recursive_pkg::{PackageErrorMessageKey, PackageErrorMessageValue};
use crate::test_util::{FakeRepos, TestSetup, evaluate};

fn set_up() -> TestSetup {
    TestSetup::with_bazel_rules(FakeRepos::default())
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PackageErrorMessageFunctionTest.java:63 PackageErrorMessageFunctionTest.getPackageErrorMessageValue
fn get_package_error_message_value(
    setup: &TestSetup,
    keep_going: bool,
) -> PackageErrorMessageValue {
    let key = PackageErrorMessageKey(PackageIdentifier::create_in_main_repo_str("a"));
    let evaluator = setup.evaluator();
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        keep_going,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "FAILED: {result:?}");
    (*result.get(&key).expect("a PackageErrorMessageValue")).clone()
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PackageErrorMessageFunctionTest.java:35 PackageErrorMessageFunctionTest.testNoErrorMessage
#[test]
fn test_no_error_message() {
    let setup = set_up();
    setup.scratch.file(&setup.ws("a/BUILD"), "");
    assert_eq!(
        get_package_error_message_value(&setup, /* keep_going= */ false),
        PackageErrorMessageValue::NoError
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PackageErrorMessageFunctionTest.java:42 PackageErrorMessageFunctionTest.testPackageWithErrors
#[test]
fn test_package_with_errors() {
    let setup = set_up();
    setup.scratch.file(
        &setup.ws("a/BUILD"),
        "imaginary_macro(name = 'this macro is not defined')",
    );
    assert_eq!(
        get_package_error_message_value(&setup, /* keep_going= */ false),
        PackageErrorMessageValue::Error
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PackageErrorMessageFunctionTest.java:53 PackageErrorMessageFunctionTest.testNoSuchPackageException
#[test]
fn test_no_such_package_exception() {
    let setup = set_up();
    setup.scratch.file(
        &setup.ws("a/BUILD"),
        "load('//a:does_not_exist.bzl', 'imaginary_macro')",
    );
    let package_error_message_value =
        get_package_error_message_value(&setup, /* keep_going= */ true);
    assert_eq!(
        package_error_message_value,
        PackageErrorMessageValue::NoSuchPackageException(
            "error loading package 'a': cannot load '//a:does_not_exist.bzl': no such file"
                .to_owned()
        ),
        "FAILED: {package_error_message_value:?}"
    );
}
