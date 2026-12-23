//! Tests of `StarlarkThread` seen from a Starlark file: assignment, reference, shadowing.
//!
//! Java: src/test/java/net/starlark/java/eval/StarlarkThreadTest.java, 5 of its 8 tests. Not
//! ported, by docs/not-ported.md (row of 2026-12-22, 22:12): `testLookupAndUpdate` (:35) and
//! `testDoubleUpdateSucceeds` (:42), under the starlark-rust decision (Java's `Module` API);
//! `testBindToNullThrowsException` (:77), `jvm` (a `null` argument).
//!
//! Java's `EvaluationTestCase` runs each text in one module; here each text is a .bzl file run
//! with blaze_starlark's builtins (`common::context`), and `ev.lookup(name)` reads the frozen
//! module's global. `ev.update(name, value)` (Java's `Module.setGlobal`) is the API that
//! starlark-rust replaces; [`exec_with_foo`] gives the value as a predeclared binding instead.

mod common;

use std::sync::Arc;

use blaze_starlark::FileKind;
use blaze_starlark::Phase;
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::env::NativeRegistry;
use blaze_starlark::eval;
use blaze_starlark::loader::LoadMap;
use blaze_starlark::thread::CollectingEvents;
use starlark::environment::GlobalsBuilder;

/// `foo = "bar"` as a binding the file sees (stands for `ev.update("foo", "bar")`).
fn predeclare_foo(b: &mut GlobalsBuilder) {
    b.set("foo", "bar");
}

/// Runs `src` as test.bzl, with `foo` predeclared if `with_foo`; the repr of the global `r` or
/// the error message.
fn exec_with_foo(src: &str, with_foo: bool) -> Result<Option<String>, String> {
    let src = src.to_owned();
    eval::run_on_evaluation_thread(move || {
        let semantics = StarlarkSemantics::java_default();
        let events = Arc::new(CollectingEvents::default());
        let ctx = common::context(Phase::BzlLoad, semantics.clone(), events);
        let mut registry = NativeRegistry::with_blaze_starlark_builtins();
        if with_foo {
            registry.register(&[FileKind::Bzl], predeclare_foo);
        }
        let globals = registry.build(FileKind::Bzl, &semantics);
        eval::compile(FileKind::Bzl, "test.bzl", src)
            .and_then(|c| {
                eval::exec_module(c, &globals, &LoadMap::new(), &ctx, &Default::default())
            })
            .map(|m| m.get("r").ok().map(|v| v.value().to_repr()))
            .map_err(|e| e.message)
    })
}

/// `ev.eval(expr)`: the repr of the value, or the error message.
fn eval(expr: &str, with_foo: bool) -> Result<String, String> {
    exec_with_foo(&format!("r = {expr}\n"), with_foo).map(|r| r.unwrap())
}

// Java: src/test/java/net/starlark/java/eval/StarlarkThreadTest.java:52 StarlarkThreadTest.testAssign
#[test]
fn test_assign() {
    let m = common::java_default::exec("").unwrap();
    assert!(m.get("foo").is_err());
    let m = common::java_default::exec("foo = 'bar'").unwrap();
    assert_eq!(common::global_repr(&m, "foo"), "\"bar\"");
}

// Java: src/test/java/net/starlark/java/eval/StarlarkThreadTest.java:60 StarlarkThreadTest.testReference
// PORT: Java binds `foo` with `ev.update` (`Module.setGlobal`, EvaluationTestCase.java:69);
// here it is a predeclared binding, because starlark-rust replaces Java's Module API (the
// starlark-rust decision).
#[test]
fn test_reference() {
    assert_eq!(
        eval("foo", false),
        Err("name 'foo' is not defined".to_owned())
    );
    assert_eq!(eval("foo", true), Ok("\"bar\"".to_owned()));
}

// Java: src/test/java/net/starlark/java/eval/StarlarkThreadTest.java:69 StarlarkThreadTest.testAssignAndReference
#[test]
fn test_assign_and_reference() {
    assert_eq!(
        eval("foo", false),
        Err("name 'foo' is not defined".to_owned())
    );
    let m = exec_with_foo("foo = 'bar'\nr = foo\n", false).unwrap();
    assert_eq!(m, Some("\"bar\"".to_owned()));
}

// Java: src/test/java/net/starlark/java/eval/StarlarkThreadTest.java:84 StarlarkThreadTest.testUniverseCanBeShadowed
#[test]
fn test_universe_can_be_shadowed() {
    let m = common::java_default::exec("True = 123").unwrap();
    assert_eq!(common::global_repr(&m, "True"), "123");
}

// Java: src/test/java/net/starlark/java/eval/StarlarkThreadTest.java:94 StarlarkThreadTest.testVariableIsReferencedBeforeAssignment
#[test]
fn test_variable_is_referenced_before_assignment() {
    let err = common::java_default::exec_err(
        "y = 1\n\
         def foo(x):\n  x += y\n  y = 2\n  return x\n\
         foo(1)",
    )
    .unwrap_err();
    assert!(
        err.contains("local variable 'y' is referenced before assignment"),
        "{err}"
    );
    let err = common::java_default::exec_err("print(len)\nlen = 1").unwrap_err();
    assert!(
        err.contains("global variable 'len' is referenced before assignment"),
        "{err}"
    );
}
