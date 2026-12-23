//! Tests of a frozen Starlark list, seen from a Starlark file.
//!
//! Java: src/test/java/net/starlark/java/eval/StarlarkListTest.java, `testMutatorsCheckMutability`
//! with its helper `checkImmutable`. Java freezes the list's `Mutability`; here the list is a
//! global of a module that has been executed and frozen (starlark-rust's freeze), and each
//! mutator of `checkImmutable` is called on it from a second file.

mod common;

use blaze_starlark::StarlarkSemantics;
use blaze_starlark::loader::LoadMap;

/// Runs `stmt` in a function of test.bzl, on the list `L = [1, 2, 3]` loaded from the frozen
/// module a.bzl; the error message, if any.
fn mutate_frozen_list(stmt: &str) -> Result<(), String> {
    let a = common::java_default::exec("L = [1, 2, 3]\n").unwrap();
    let mut loads = LoadMap::new();
    loads.insert(":a.bzl", a);
    let src = format!("load(':a.bzl', 'L')\ndef f():\n    {stmt}\nf()\n");
    common::exec_with(&src, StarlarkSemantics::java_default(), loads)
        .0
        .map(|_| ())
        .map_err(|e| e.message)
}

// Java: src/test/java/net/starlark/java/eval/StarlarkListTest.java:209 StarlarkListTest.checkImmutable
fn check_immutable() {
    for stmt in [
        // addElement
        "L.append(4)",
        // addElementAt(0, 4)
        "L.insert(0, 4)",
        // addElements([4, 5, 6])
        "L.extend([4, 5, 6])",
        // removeElementAt(0)
        "L.pop(0)",
        // setElementAt(0, 10)
        "L[0] = 10",
    ] {
        assert_eq!(
            mutate_frozen_list(stmt),
            Err("trying to mutate a frozen list value".to_owned()),
            "{stmt}"
        );
    }
}

// Java: src/test/java/net/starlark/java/eval/StarlarkListTest.java:66 StarlarkListTest.testMutatorsCheckMutability
#[test]
fn test_mutators_check_mutability() {
    check_immutable();
}

// Not ported: `StarlarkListTest.testCopyOfTakesCopy` (`StarlarkListTest.java:88`), see
// docs/not-ported.md (starlark-rust decision: no mutable `copyOf` outside the evaluator).
