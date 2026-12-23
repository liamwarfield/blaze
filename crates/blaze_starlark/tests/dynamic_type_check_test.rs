//! Ports of DynamicTypeCheckTest's evaluation methods: `--experimental_starlark_type_checking`
//! checks of call arguments against a typed `def` (blaze_starlark `type_checker` and starlark-rust
//! patch 0098). The class's other methods are in `src/type_checker.rs` (testStarlarkUniverseTypes,
//! testStringFields, testListFields, isSubtypeOf_union and the facts of
//! runtimeTypecheck_primitiveTypes).
// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:33 DynamicTypeCheckTest

use std::sync::Arc;

use blaze_starlark::FileKind;
use blaze_starlark::Phase;
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::env::NativeRegistry;
use blaze_starlark::eval;
use blaze_starlark::file_kind::FileOptions;
use blaze_starlark::loader::LoadMap;
use blaze_starlark::thread::CollectingEvents;
use blaze_starlark::thread::ThreadContext;
use starlark::environment::GlobalsBuilder;
use starlark::values::none::NoneType;

/// `ev.update("Collection" | "Sequence" | "Mapping", Starlark.NONE)` (the test's @Before).
fn predeclare_collection_types(b: &mut GlobalsBuilder) {
    b.set("Collection", NoneType);
    b.set("Sequence", NoneType);
    b.set("Mapping", NoneType);
}

/// `ev.exec(lines...)` with the test's @Before set-up (DynamicTypeCheckTest.java:38-50): file
/// options allowing and resolving type syntax, and semantics with
/// `EXPERIMENTAL_STARLARK_TYPE_CHECKING` set to `checking` on Java's empty semantics. Ok, or the
/// EvalException's message.
// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:38 DynamicTypeCheckTest.setUp
fn exec_with(checking: bool, lines: &[&str]) -> Result<(), String> {
    run_bzl(true, checking, lines).map_err(|e| e.message)
}

/// `exec_with`'s evaluation with the file option `type_checking` (BzlCompileFunction's
/// `doTypeChecking`: false makes Java's parser tolerate invalid type expressions) given apart
/// from the semantics flag. Ok, or the error.
fn run_bzl(
    file_type_checking: bool,
    checking: bool,
    lines: &[&str],
) -> Result<(), blaze_starlark::EvalError> {
    let src = lines.join("\n") + "\n";
    let semantics = StarlarkSemantics {
        experimental_starlark_type_checking: checking,
        ..StarlarkSemantics::java_default()
    };
    eval::run_on_evaluation_thread(move || {
        let mut registry = NativeRegistry::with_blaze_starlark_builtins();
        registry.register(&[FileKind::Bzl], predeclare_collection_types);
        let globals = registry.build(FileKind::Bzl, &semantics);
        let names: Vec<String> = globals.names().map(|n| n.as_str().to_owned()).collect();
        let options = FileOptions {
            allow_type_syntax: true,
            type_checking: file_type_checking,
            ..FileOptions::DEFAULT
        };
        let ctx = ThreadContext::new(
            Phase::BzlLoad,
            Arc::new(semantics),
            Arc::new(CollectingEvents::default()),
        );
        eval::compile_and_resolve(FileKind::Bzl, options, "test.bzl", src, names, &|_| None)
            .and_then(|c| {
                eval::exec_module(c, &globals, &LoadMap::new(), &ctx, &Default::default())
            })
            .map(|_| ())
    })
}

fn exec(lines: &[&str]) {
    if let Err(e) = exec_with(true, lines) {
        panic!("{lines:?}: unexpected error: {e}");
    }
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:379 DynamicTypeCheckTest.assertExecThrows
fn assert_exec_throws(lines: &[&str], message: &str) {
    match exec_with(true, lines) {
        Ok(()) => panic!("{lines:?}: expected EvalException {message:?}"),
        Err(e) => assert_eq!(e, message, "{lines:?}"),
    }
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:52 DynamicTypeCheckTest.typechecking_disabledByFlag
#[test]
fn typechecking_disabled_by_flag() {
    exec_with(false, &["def f(a : int): pass", "f('abc')"]).unwrap();
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:86 DynamicTypeCheckTest.runtimeTypecheck_list
#[test]
fn runtime_typecheck_list() {
    exec(&["def f(a: list[int]): pass", "f([1, 2])"]);
    exec(&["def f(a: list[int]): pass", "f([])"]);
    exec(&["def f(a: list[list[int]]): pass", "f([[], [1]])"]);
    assert_exec_throws(
        &["def f(a: list[int]): pass", "f([True])"],
        "in call to f(), parameter 'a' got value of type 'list[bool]', want 'list[int]'",
    );
    assert_exec_throws(
        &["def f(a: list[list[int]]): pass", "f([[1], [True]])"],
        "in call to f(), parameter 'a' got value of type 'list[list[int]|list[bool]]', \
         want 'list[list[int]]'",
    );
    assert_exec_throws(
        &["def f(a: list[list[int]]): pass", "f([[1, True]])"],
        "in call to f(), parameter 'a' got value of type 'list[list[int|bool]]', \
         want 'list[list[int]]'",
    );
    // invariance
    assert_exec_throws(
        &["def f(a: list[None|int]): pass", "f([1])"],
        "in call to f(), parameter 'a' got value of type 'list[int]', want 'list[None|int]'",
    );
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:108 DynamicTypeCheckTest.runtimeTypecheck_unions
#[test]
fn runtime_typecheck_unions() {
    exec(&["def f(a: None|bool): pass", "f(None)"]);
    exec(&["def f(a: None|bool): pass", "f(True)"]);
    assert_exec_throws(
        &["def f(a: None|bool): pass", "f(1)"],
        "in call to f(), parameter 'a' got value of type 'int', want 'None|bool'",
    );
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:116 DynamicTypeCheckTest.runtimeTypecheck_dict
#[test]
fn runtime_typecheck_dict() {
    exec(&["def f(a: dict[int, str]): pass", "f({1: 'a', 2: 'b'})"]);
    exec(&["def f(a: dict[int, str]): pass", "f({})"]);
    assert_exec_throws(
        &["def f(a: dict[int, str]): pass", "f({'a': 1})"],
        "in call to f(), parameter 'a' got value of type 'dict[str, int]', want 'dict[int, str]'",
    );
    assert_exec_throws(
        &["def f(a: dict[int, str]): pass", "f({1: 1})"],
        "in call to f(), parameter 'a' got value of type 'dict[int, int]', want 'dict[int, str]'",
    );
    exec(&[
        "def f(a: dict[int, list[str]]): pass",
        "f({1: ['a'], 2: ['b']})",
    ]);
    assert_exec_throws(
        &[
            "def f(a: dict[int, list[str]]): pass",
            "f({1: [1], 2: [2]})",
        ],
        "in call to f(), parameter 'a' got value of type 'dict[int, list[int]]', \
         want 'dict[int, list[str]]'",
    );
    assert_exec_throws(
        &["def f(a: dict[int, list[str]]): pass", "f({1: ['a', 1]})"],
        "in call to f(), parameter 'a' got value of type 'dict[int, list[str|int]]', \
         want 'dict[int, list[str]]'",
    );
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:141 DynamicTypeCheckTest.runtimeTypecheck_set
#[test]
fn runtime_typecheck_set() {
    exec(&["def f(a: set[int]): pass", "f(set([1, 2]))"]);
    exec(&["def f(a: set[int]): pass", "f(set())"]);
    assert_exec_throws(
        &["def f(a: set[int]): pass", "f(set([True]))"],
        "in call to f(), parameter 'a' got value of type 'set[bool]', want 'set[int]'",
    );
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:149 DynamicTypeCheckTest.runtimeTypecheck_tuple
#[test]
fn runtime_typecheck_tuple() {
    exec(&["def f(a: tuple[int, str]): pass", "f((1, 'a'))"]);
    exec(&["def f(a: tuple[int, str, bool]): pass", "f((1, 'a', True))"]);
    assert_exec_throws(
        &["def f(a: tuple[int, str]): pass", "f((1, 2))"],
        "in call to f(), parameter 'a' got value of type 'tuple[int, int]', want 'tuple[int, str]'",
    );
    assert_exec_throws(
        &["def f(a: tuple[int, str]): pass", "f((1,))"],
        "in call to f(), parameter 'a' got value of type 'tuple[int]', want 'tuple[int, str]'",
    );
    exec(&[
        "def f(a: tuple[int, tuple[str, bool]]): pass",
        "f((1, ('a', True)))",
    ]);
    // Covariance
    exec(&["def f(a: tuple[None|int]): pass", "f((1,))"]);
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:166 DynamicTypeCheckTest.runtimeTypecheck_collection
#[test]
fn runtime_typecheck_collection() {
    exec(&["def f(a: Collection[int]): pass", "f([1, 2])"]);
    exec(&["def f(a: Collection[str]): pass", "f({'a': 1, 'b': 2})"]);
    exec(&["def f(a: Collection[str]): pass", "f(set(['a', 'b']))"]);
    exec(&["def f(a: Collection[str]): pass", "f(('a', 'b'))"]);
    exec(&[
        "def f(a: Collection[list[str]]): pass",
        "f([['a', 'b'], ['c']])",
    ]);
    exec(&["def f(a: Collection[int|str]): pass", "f(['a', 'b'])"]);
    exec(&["def f(a: Collection[int|str]): pass", "f(['a', 1])"]);
    exec(&["def f(a: Collection[int|str]): pass", "f(('a', 1))"]);
    exec(&[
        "def f(a: Collection[Collection[str]]): pass",
        "f([['a', 'b'], ['c']])",
    ]);
    assert_exec_throws(
        &["def f(a: Collection[int]): pass", "f({'a': 1})"],
        "in call to f(), parameter 'a' got value of type 'dict[str, int]', want 'Collection[int]'",
    );
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:183 DynamicTypeCheckTest.runtimeTypecheck_sequence
#[test]
fn runtime_typecheck_sequence() {
    exec(&["def f(a: Sequence[int]): pass", "f([1, 2])"]);
    exec(&["def f(a: Sequence[str]): pass", "f(('a', 'b'))"]);
    exec(&[
        "def f(a: Sequence[list[str]]): pass",
        "f([['a', 'b'], ['c']])",
    ]);
    exec(&["def f(a: Sequence[int|str]): pass", "f(['a', 'b'])"]);
    exec(&["def f(a: Sequence[int|str]): pass", "f(['a', 1])"]);
    exec(&["def f(a: Sequence[int|str]): pass", "f(('a', 1))"]);
    exec(&[
        "def f(a: Sequence[Sequence[str]]): pass",
        "f([['a', 'b'], ['c']])",
    ]);
    assert_exec_throws(
        &["def f(a: Sequence[int]): pass", "f({'a': 1})"],
        "in call to f(), parameter 'a' got value of type 'dict[str, int]', want 'Sequence[int]'",
    );
    assert_exec_throws(
        &["def f(a: Sequence[int]): pass", "f(set([1, 2]))"],
        "in call to f(), parameter 'a' got value of type 'set[int]', want 'Sequence[int]'",
    );
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:202 DynamicTypeCheckTest.runtimeTypecheck_mapping
#[test]
fn runtime_typecheck_mapping() {
    exec(&["def f(a: Mapping[str, int]): pass", "f({'a': 1, 'b': 2})"]);
    assert_exec_throws(
        &["def f(a: Mapping[str, int]): pass", "f([1, 2])"],
        "in call to f(), parameter 'a' got value of type 'list[int]', want 'Mapping[str, int]'",
    );
    assert_exec_throws(
        &["def f(a: Mapping[str, int]): pass", "f(set([1, 2]))"],
        "in call to f(), parameter 'a' got value of type 'set[int]', want 'Mapping[str, int]'",
    );
    // Covariance in value
    exec(&["def f(a: Mapping[str, None|int]): pass", "f({'a': 1})"]);
    // Invariance in key
    assert_exec_throws(
        &["def f(a: Mapping[None|str, int]): pass", "f({'a': 1})"],
        "in call to f(), parameter 'a' got value of type 'dict[str, int]', \
         want 'Mapping[None|str, int]'",
    );
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:222 DynamicTypeCheckTest.union_edgeCaseSyntax
#[test]
fn union_edge_case_syntax() {
    exec(&["def f(a: None|None): pass", "f(None)"]);
    exec(&["def f(a: None|bool|bool): pass", "f(None)"]);
    exec(&["def f(a: None|bool|str): pass", "f(None)"]);
}

// Java: src/test/java/net/starlark/java/eval/DynamicTypeCheckTest.java:259 DynamicTypeCheckTest.lambdaDoesntFail
#[test]
fn lambda_doesnt_fail() {
    // Lambda has functionType set to null
    exec(&[
        "def f(a: None):",
        "  x = lambda y: 1",
        "  x(1)",
        "  y = lambda y = 1: 1",
        "  y(1)",
        "f(None)",
    ]);
}

// Type applications with three or more arguments, which starlark-rust's second parse takes since
// its patch 0107. Expected values: the oracle (Bazel 9.3.2, `query` of a .bzl under
// --experimental_starlark_type_syntax with and without --experimental_starlark_type_checking,
// probe ~/.cache/blaze/work/debugger-fix/ta1o/probe.sh, 2026-12-23), except the Java-reading
// test below that says so.

/// The static errors of `lines` as Java prints them (`file:line:col: message`), first first.
fn syntax_errors(file_type_checking: bool, lines: &[&str]) -> Vec<String> {
    match run_bzl(file_type_checking, file_type_checking, lines) {
        Ok(()) => Vec::new(),
        Err(e) => match e.kind {
            blaze_starlark::error::EvalErrorKind::Syntax(errors) => {
                errors.iter().map(|e| e.to_string()).collect()
            }
            other => vec![format!("not a syntax error: {other:?}")],
        },
    }
}

#[test]
fn blaze_only_runtime_typecheck_tuple_of_three_or_more() {
    exec(&[
        "def f(a: tuple[int, str, bool, None]): pass",
        "f((1, 'a', True, None))",
    ]);
    exec(&[
        "def f(a: tuple[int, tuple[str, bool, int], dict[str, int]]): pass",
        "f((1, ('a', True, 2), {'k': 1}))",
    ]);
    assert_exec_throws(
        &["def f(a: tuple[int, str, bool]): pass", "f((1, 2, True))"],
        "in call to f(), parameter 'a' got value of type 'tuple[int, int, bool]', want 'tuple[int, str, bool]'",
    );
    assert_exec_throws(
        &["def f(a: tuple[int, str, bool]): pass", "f((1, 'a'))"],
        "in call to f(), parameter 'a' got value of type 'tuple[int, str]', want 'tuple[int, str, bool]'",
    );
    assert_exec_throws(
        &[
            "def f(a: tuple[int, str, bool]): pass",
            "f((1, 'a', True, 2))",
        ],
        "in call to f(), parameter 'a' got value of type 'tuple[int, str, bool, int]', want 'tuple[int, str, bool]'",
    );
}

/// A type argument must follow each comma (Parser.java:1218-1219). blaze_starlark's first
/// parse (the Java port) reports the error, before starlark-rust's parse runs. Expected value:
/// the oracle, first line (Bazel also prints three "contains syntax errors" lines after it,
/// which this test does not judge).
#[test]
fn blaze_only_type_application_trailing_comma_error() {
    let errors = syntax_errors(true, &["def f(a: tuple[int, str,]): pass", "X = 1"]);
    assert_eq!(
        errors.first().map(String::as_str),
        Some("test.bzl:1:25: syntax error at ']': expected a type argument"),
        "{errors:?}"
    );
}

/// `dict` with three arguments: the type resolver's error, in the file's error list twice.
/// Expected value: the Java, by reading (not the oracle: Bazel's console shows the line once,
/// which is a later level than this list). TypeResolver.visit(DefStatement)
/// (TypeResolver.java:261) calls createFunctionType, whose evalType of the parameter's type
/// records the error (:164); super.visit then reaches visit(Parameter), whose evalType records
/// it again (:275). Each record is a plain add to the file's list (errorf, :56); annotateFile
/// throws with that list (:312-315) and SyntaxError.Exception keeps a copy of it
/// (SyntaxError.java:80, ImmutableList.copyOf), so nothing between the two records and the list
/// this test reads removes a duplicate.
#[test]
fn blaze_only_dict_of_three_type_arguments_java_reading() {
    assert_eq!(
        syntax_errors(true, &["def f(a: dict[int, str, bool]): pass", "X = 1"]),
        [
            "test.bzl:1:10: dict[] accepts exactly 2 arguments but got 3",
            "test.bzl:1:10: dict[] accepts exactly 2 arguments but got 3",
        ]
    );
}

/// Type syntax without type checking: Java's parser tolerates invalid type expressions and no
/// check runs.
#[test]
fn blaze_only_type_application_of_three_without_type_checking() {
    assert_eq!(
        run_bzl(
            false,
            false,
            &["def f(a: tuple[int, str, bool]): pass", "f((1, 2, True))"]
        )
        .map_err(|e| e.message),
        Ok(())
    );
    let errors = syntax_errors(false, &["def f(a: tuple[int, str,]): pass", "X = 1"]);
    assert_eq!(
        errors.first().map(String::as_str),
        Some("test.bzl:1:25: Trailing comma is allowed only in parenthesized tuples."),
        "{errors:?}"
    );
}
