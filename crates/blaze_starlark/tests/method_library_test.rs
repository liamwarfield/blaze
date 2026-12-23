//! Port of the JUnit test `MethodLibraryTest` (net/starlark/java/eval): the builtin functions and
//! methods, seen from a Starlark file. The five stack tests of the class are in
//! `traceback_test.rs`.
//!
//! Java's `EvaluationTestCase.Scenario` (EvaluationTestCase.java:250-400) is followed by
//! [`Scenario`]: the setup lines run before each check, in the same file;
//! - `testExpression` and `testEval` compare two values with Starlark `==`;
//! - `testIfErrorContains` and `testIfExactError` execute the text as a file and compare the
//!   error message;
//! - `testLookup` reads a global.
//!
//! PORT: Java's comparison is `Object.equals` of the evaluated values. Here it is Starlark `==`
//! (the same for every value these tests compare), and a failure shows both reprs. Java gives a
//! `testExpression` expectation as a Java object (`Boolean.TRUE`, a `String`,
//! `StarlarkInt.of(8)`, `Starlark.NONE`); here it is written as the Starlark literal of that
//! value.
//!
//! PORT: `Scenario.update(name, value)` (Java's `Module.setGlobal`) is the API that
//! starlark-rust replaces. A string value is given as a setup line whose literal spells each
//! char as an octal escape (one char 0..=0xFF, Lexer.java escapedStringLiteral; the harness
//! decodes the file as Latin-1, so non-ASCII characters are not written into the source); a
//! native value is a predeclared binding.

mod common;

use std::fmt;
use std::sync::Arc;

use allocative::Allocative;
use blaze_starlark::EvalError;
use blaze_starlark::FileKind;
use blaze_starlark::Phase;
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::env::NativeRegistry;
use blaze_starlark::eval;
use blaze_starlark::loader::LoadMap;
use blaze_starlark::thread::CollectingEvents;
use starlark::any::ProvidesStaticType;
use starlark::environment::FrozenModule;
use starlark::environment::GlobalsBuilder;
use starlark::environment::Methods;
use starlark::environment::MethodsBuilder;
use starlark::environment::MethodsStatic;
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::Heap;
use starlark::values::NoSerialize;
use starlark::values::StarlarkValue;
use starlark::values::Value;
use starlark::values::none::NoneOr;
use starlark::values::starlark_value;

/// Java `MethodLibraryTest.AStruct` (MethodLibraryTest.java:221): a `Structure` with the one
/// field `field`, and no error message of its own for an unknown field.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
struct AStruct;

starlark_simple_value!(AStruct);

impl fmt::Display for AStruct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<AStruct>")
    }
}

#[starlark_value(type = "AStruct")]
impl<'v> StarlarkValue<'v> for AStruct {
    fn get_attr(&self, attribute: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        match attribute {
            "field" => Some(heap.alloc("a")),
            _ => None,
        }
    }

    fn dir_attr(&self) -> Vec<String> {
        vec!["field".to_owned()]
    }
}

/// Java `MethodLibraryTest.NamedOnly` (MethodLibraryTest.java:815): a method `foo(a, *, b=None)`.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
struct NamedOnly;

starlark_simple_value!(NamedOnly);

impl fmt::Display for NamedOnly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<named_only>")
    }
}

#[starlark_value(type = "named_only")]
impl<'v> StarlarkValue<'v> for NamedOnly {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("named_only", named_only_methods);
        Some(RES.methods())
    }
}

#[starlark_module]
fn named_only_methods(builder: &mut MethodsBuilder) {
    fn foo<'v>(
        #[starlark(this)] _this: &NamedOnly,
        #[starlark(require = pos)] a: Value<'v>,
        #[starlark(require = named, default = NoneOr::None)] b: NoneOr<Value<'v>>,
    ) -> anyhow::Result<Value<'v>> {
        let _ = b;
        Ok(a)
    }
}

fn predeclare_astruct(b: &mut GlobalsBuilder) {
    b.set("s", AStruct);
}

fn predeclare_named_only(b: &mut GlobalsBuilder) {
    b.set("named_only", NamedOnly);
}

/// Runs `src` as test.bzl with blaze_starlark's builtins (as `common::exec`), plus the native
/// bindings `extra` and the given semantics. The tests pass `StarlarkSemantics::java_default()`,
/// the semantics of the Java test (`StarlarkSemantics.DEFAULT`, EvaluationTestCase.java:35);
/// `common::java_default` has no way to add the native bindings.
fn run(
    src: String,
    extra: Option<fn(&mut GlobalsBuilder)>,
    semantics: StarlarkSemantics,
) -> Result<FrozenModule, EvalError> {
    eval::run_on_evaluation_thread(move || {
        let events = Arc::new(CollectingEvents::default());
        let ctx = common::context(Phase::BzlLoad, semantics.clone(), events);
        let mut registry = NativeRegistry::with_blaze_starlark_builtins();
        if let Some(extra) = extra {
            registry.register(&[FileKind::Bzl], extra);
        }
        let globals = registry.build(FileKind::Bzl, &semantics);
        // As `common::exec_with`: one char per byte (Java ParserInput.fromLatin1).
        let src = blaze_util::string_encoding::latin1_decode(src.as_bytes()).into_owned();
        eval::compile(FileKind::Bzl, "test.bzl", src).and_then(|c| {
            eval::exec_module(c, &globals, &LoadMap::new(), &ctx, &Default::default())
        })
    })
}

/// Java `EvaluationTestCase.Scenario`.
#[derive(Default)]
struct Scenario {
    setup: Vec<String>,
    extra: Option<fn(&mut GlobalsBuilder)>,
}

impl Scenario {
    fn new() -> Scenario {
        Scenario::default()
    }

    // Java: src/test/java/net/starlark/java/eval/EvaluationTestCase.java Scenario.setUp
    fn set_up(mut self, lines: &[&str]) -> Scenario {
        self.setup.extend(lines.iter().map(|l| l.to_string()));
        self
    }

    /// `update(name, value)` for a string value: a setup line with its octal-escaped literal.
    fn update_str(mut self, name: &str, value: &str) -> Scenario {
        self.setup
            .push(format!("{name} = {}", octal_literal(value)));
        self
    }

    /// `update(name, value)` for any other value, given as Starlark source.
    fn update_src(mut self, name: &str, src: &str) -> Scenario {
        self.setup.push(format!("{name} = {src}"));
        self
    }

    /// `update(name, value)` for a native value: a predeclared binding.
    fn update_native(mut self, extra: fn(&mut GlobalsBuilder)) -> Scenario {
        self.extra = Some(extra);
        self
    }

    fn program(&self, body: &str) -> String {
        let mut src = self.setup.join("\n");
        src.push('\n');
        src.push_str(body);
        src.push('\n');
        src
    }

    fn exec(&self, body: &str) -> Result<FrozenModule, EvalError> {
        run(
            self.program(body),
            self.extra,
            StarlarkSemantics::java_default(),
        )
    }

    fn compare(&self, actual: &str, expected: &str) {
        let body = format!(
            "scenario_actual = ({actual})\nscenario_expected = ({expected})\nscenario_equal = scenario_actual == scenario_expected"
        );
        let m = self
            .exec(&body)
            .unwrap_or_else(|e| panic!("{actual}: unexpected error: {}", e.message));
        assert_eq!(
            common::global_repr(&m, "scenario_equal"),
            "True",
            "{actual}: got {}, want {}",
            common::global_repr(&m, "scenario_actual"),
            common::global_repr(&m, "scenario_expected")
        );
    }

    // Java: src/test/java/net/starlark/java/eval/EvaluationTestCase.java Scenario.testExpression
    fn test_expression(self, src: &str, expected: &str) -> Scenario {
        self.compare(src, expected);
        self
    }

    // Java: src/test/java/net/starlark/java/eval/EvaluationTestCase.java Scenario.testEval
    fn test_eval(self, src: &str, expected: &str) -> Scenario {
        self.compare(src, expected);
        self
    }

    // Java: src/test/java/net/starlark/java/eval/EvaluationTestCase.java Scenario.testLookup
    fn test_lookup(self, name: &str, expected: &str) -> Scenario {
        self.compare(name, expected);
        self
    }

    fn error(&self, src: &str) -> String {
        match self.exec(src) {
            Ok(_) => panic!("{src}: expected an error, got none"),
            Err(e) => e.message,
        }
    }

    // Java: src/test/java/net/starlark/java/eval/EvaluationTestCase.java Scenario.testIfErrorContains
    fn test_if_error_contains(self, expected: &str, src: &str) -> Scenario {
        let message = self.error(src);
        assert!(
            message.contains(expected),
            "{src}: error {message:?} does not contain {expected:?}"
        );
        self
    }

    // Java: src/test/java/net/starlark/java/eval/EvaluationTestCase.java Scenario.testIfExactError
    fn test_if_exact_error(self, expected: &str, src: &str) -> Scenario {
        assert_eq!(self.error(src), expected, "{src}");
        self
    }
}

/// A Starlark string literal for `s` (every char at most U+00FF), each char an octal escape.
fn octal_literal(s: &str) -> String {
    let mut lit = String::from("\"");
    for c in s.chars() {
        let code = c as u32;
        assert!(code <= 0xFF, "{c:?} has no octal escape");
        lit.push_str(&format!("\\{code:03o}"));
    }
    lit.push('"');
    lit
}

/// Java `String.hashCode` of an ASCII string (the value `hash` must give).
fn java_string_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:192 MethodLibraryTest.testBuiltinFunctionErrorMessage
#[test]
fn test_builtin_function_error_message() {
    Scenario::new()
        .test_if_error_contains("substring not found", "'abc'.index('z')")
        .test_if_error_contains(
            "in call to startswith(), parameter 'sub' got value of type 'int', want 'string or \
             tuple'",
            "'test'.startswith(1)",
        )
        .test_if_error_contains("in dict, got string, want iterable", "dict('a')");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:203 MethodLibraryTest.testHasAttr
#[test]
fn test_has_attr() {
    Scenario::new()
        .test_expression("hasattr([], 'append')", "True")
        .test_expression("hasattr('test', 'count')", "True")
        .test_expression("hasattr(dict(a = 1, b = 2), 'items')", "True")
        .test_expression("hasattr({}, 'items')", "True");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:212 MethodLibraryTest.testGetAttrMissingField
#[test]
fn test_get_attr_missing_field() {
    Scenario::new()
        .test_if_exact_error(
            "'string' value has no field or method 'not_there'",
            "getattr('a string', 'not_there')",
        )
        .test_expression("getattr('a string', 'not_there', 'use this')", "'use this'")
        .test_expression("getattr('a string', 'not there', None)", "None");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:244 MethodLibraryTest.testGetAttrMissingField_typoDetection
#[test]
fn test_get_attr_missing_field_typo_detection() {
    Scenario::new()
        .update_native(predeclare_astruct)
        .test_if_exact_error(
            "'AStruct' value has no field or method 'feild' (did you mean 'field'?)",
            "getattr(s, 'feild')",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:253 MethodLibraryTest.testGetAttrWithMethods
#[test]
fn test_get_attr_with_methods() {
    let msg = "'string' value has no field or method 'cnt'";
    Scenario::new()
        .test_if_exact_error(msg, "getattr('a string', 'cnt')")
        .test_expression("getattr('a string', 'cnt', 'default')", "'default'");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:261 MethodLibraryTest.testDir
#[test]
fn test_dir() {
    Scenario::new().test_expression(
        "str(dir({}))",
        r#"'["clear", "get", "items", "keys", "pop", "popitem", "setdefault", "update", "values"]'"#,
    );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:270 MethodLibraryTest.testAbs
#[test]
fn test_abs() {
    Scenario::new()
        // int
        .test_eval("abs(4)", "4")
        .test_eval("abs(-2)", "2")
        .test_eval("abs(0)", "0")
        // float
        .test_eval("abs(-2.3)", "2.3")
        .test_eval("abs(5.2)", "5.2")
        .test_eval("abs(0.0)", "0.0")
        // big int
        .test_eval("abs(-12345678901234567890)", "12345678901234567890")
        .test_eval("abs(12345678901234567890)", "12345678901234567890");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:286 MethodLibraryTest.testBoolean
#[test]
fn test_boolean() {
    Scenario::new()
        .test_expression("False", "False")
        .test_expression("True", "True");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:291 MethodLibraryTest.testBooleanUnsupportedOperationFails
#[test]
fn test_boolean_unsupported_operation_fails() {
    Scenario::new()
        .test_if_error_contains("unsupported binary operation: bool + bool", "True + True");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:297 MethodLibraryTest.testListSort
#[test]
fn test_list_sort() {
    Scenario::new()
        .test_eval("sorted([0,1,2,3])", "[0, 1, 2, 3]")
        .test_eval("sorted([])", "[]")
        .test_eval("sorted([3, 2, 1, 0])", "[0, 1, 2, 3]")
        .test_eval("sorted([[1], [], [2], [1, 2]])", "[[], [1], [1, 2], [2]]")
        .test_eval("sorted([True, False, True])", "[False, True, True]")
        .test_eval("sorted(['a','x','b','z'])", r#"["a", "b", "x", "z"]"#)
        .test_eval("sorted({1: True, 5: True, 4: False})", "[1, 4, 5]")
        .test_eval("sorted([3, 2, 1, 0], reverse=True)", "[3, 2, 1, 0]")
        .test_eval(
            "sorted([[1], [], [1, 2]], key=len, reverse=True)",
            "[[1, 2], [1], []]",
        )
        .test_eval(
            "sorted([[0, 5], [4, 1], [1, 7]], key=max)",
            "[[4, 1], [0, 5], [1, 7]]",
        )
        .test_if_exact_error(
            "unsupported comparison: builtin_function_or_method <=> builtin_function_or_method",
            "sorted([sorted, sorted])",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:315 MethodLibraryTest.testDictionaryCopy
#[test]
fn test_dictionary_copy() {
    Scenario::new()
        .set_up(&["x = {1 : 2}", "y = dict(x)"])
        .test_eval("x[1] == 2 and y[1] == 2", "True");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:322 MethodLibraryTest.testDictionaryCopyKeyCollision
#[test]
fn test_dictionary_copy_key_collision() {
    Scenario::new()
        .set_up(&["x = {'test' : 2}", "y = dict(x, test = 3)"])
        .test_eval("y['test']", "3");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:327 MethodLibraryTest.testDictionaryKeyNotFound
#[test]
fn test_dictionary_key_not_found() {
    Scenario::new()
        .test_if_error_contains("key \"0\" not found in dictionary", "{}['0']")
        .test_if_error_contains("key 0 not found in dictionary", "{'0': 1, 2: 3, 4: 5}[0]");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:334 MethodLibraryTest.testDictionaryAccess
#[test]
fn test_dictionary_access() {
    Scenario::new()
        .test_eval("{1: ['foo']}[1]", "['foo']")
        .test_expression("{'4': 8}['4']", "8")
        .test_expression("{'a': 'aa', 'b': 'bb', 'c': 'cc'}['b']", "'bb'");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:342 MethodLibraryTest.testDictionaryVariableAccess
#[test]
fn test_dictionary_variable_access() {
    Scenario::new()
        .set_up(&["d = {'a' : 1}", "a = d['a']"])
        .test_lookup("a", "1");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:347 MethodLibraryTest.testDictionaryCreation
#[test]
fn test_dictionary_creation() {
    let expected = "{'a': 1, 'b': 2, 'c': 3}";
    Scenario::new()
        .test_eval("dict([('a', 1), ('b', 2), ('c', 3)])", expected)
        .test_eval("dict(a = 1, b = 2, c = 3)", expected)
        .test_eval("dict([('a', 1)], b = 2, c = 3)", expected);
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:357 MethodLibraryTest.testDictionaryCreationInnerLists
#[test]
fn test_dictionary_creation_inner_lists() {
    Scenario::new().test_eval("dict([[1, 2], [3, 4]], a = 5)", "{1: 2, 3: 4, 'a': 5}");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:362 MethodLibraryTest.testDictionaryCreationEmpty
#[test]
fn test_dictionary_creation_empty() {
    Scenario::new()
        .test_eval("dict()", "{}")
        .test_eval("dict([])", "{}");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:367 MethodLibraryTest.testDictionaryCreationDifferentKeyTypes
#[test]
fn test_dictionary_creation_different_key_types() {
    let expected = "{'a': 1, 2: 3}";
    Scenario::new()
        .test_eval("dict([('a', 1), (2, 3)])", expected)
        .test_eval("dict([(2, 3)], a = 1)", expected);
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:376 MethodLibraryTest.testDictionaryCreationKeyCollision
#[test]
fn test_dictionary_creation_key_collision() {
    let expected = "{'a': 1, 'b': 2, 'c': 3}";
    Scenario::new()
        .test_eval("dict([('a', 42), ('b', 2), ('a', 1), ('c', 3)])", expected)
        .test_eval("dict([('a', 42)], a = 1, b = 2, c = 3)", expected);
    Scenario::new().test_eval("dict([('a', 42)], **{'a': 1, 'b': 2, 'c': 3})", expected);
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:386 MethodLibraryTest.testDictionaryCreationInvalidPositional
#[test]
fn test_dictionary_creation_invalid_positional() {
    Scenario::new()
        .test_if_error_contains("in dict, got string, want iterable", "dict('a')")
        .test_if_error_contains(
            "in dict, dictionary update sequence element #0 is not iterable (string)",
            "dict([('a')])",
        )
        .test_if_error_contains(
            "in dict, dictionary update sequence element #0 is not iterable (string)",
            "dict([('a')])",
        )
        .test_if_error_contains(
            "dict() accepts no more than 1 positional argument but got 3",
            "dict((3,4), (3,2), (1,2))",
        )
        .test_if_error_contains(
            "item #0 has length 3, but exactly two elements are required",
            "dict([('a', 'b', 'c')])",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:404 MethodLibraryTest.testDictionaryValues
#[test]
fn test_dictionary_values() {
    Scenario::new()
        .test_eval("{1: 'foo'}.values()", "['foo']")
        .test_eval("{}.values()", "[]")
        .test_eval("{True: 3, False: 5}.values()", "[3, 5]")
        .test_eval("{'a': 5, 'c': 2, 'b': 4, 'd': 3}.values()", "[5, 2, 4, 3]");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:414 MethodLibraryTest.testDictionaryKeys
#[test]
fn test_dictionary_keys() {
    Scenario::new()
        .test_eval("{1: 'foo'}.keys()", "[1]")
        .test_eval("{}.keys()", "[]")
        .test_eval("{True: 3, False: 5}.keys()", "[True, False]")
        .test_eval(
            "{1:'a', 2:'b', 6:'c', 0:'d', 5:'e', 4:'f', 3:'g'}.keys()",
            "[1, 2, 6, 0, 5, 4, 3]",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:424 MethodLibraryTest.testDictionaryGet
#[test]
fn test_dictionary_get() {
    Scenario::new()
        .test_expression("{1: 'foo'}.get(1)", "'foo'")
        .test_expression("{1: 'foo'}.get(2)", "None")
        .test_expression("{1: 'foo'}.get(2, 'a')", "'a'")
        .test_expression("{1: 'foo'}.get(2, default='a')", "'a'")
        .test_expression("{1: 'foo'}.get(2, default=None)", "None");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:434 MethodLibraryTest.testDictionaryItems
#[test]
fn test_dictionary_items() {
    Scenario::new()
        .test_eval("{'a': 'foo'}.items()", "[('a', 'foo')]")
        .test_eval("{}.items()", "[]")
        .test_eval("{1: 3, 2: 5}.items()", "[(1, 3), (2, 5)]")
        .test_eval(
            "{'a': 5, 'c': 2, 'b': 4}.items()",
            "[('a', 5), ('c', 2), ('b', 4)]",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:443 MethodLibraryTest.testDictionaryClear
#[test]
fn test_dictionary_clear() {
    Scenario::new()
        .set_up(&[
            "d = {1: 'foo', 2: 'bar', 3: 'baz'}",
            "len(d) == 3 or fail('clear 1')",
            "d.clear() == None or fail('clear 2')",
        ])
        .test_eval("d", "{}");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:453 MethodLibraryTest.testDictionaryPop
#[test]
fn test_dictionary_pop() {
    Scenario::new().test_if_error_contains(
        "KeyError: 1",
        "d = {1: 'foo', 2: 'bar', 3: 'baz'}\n\
         len(d) == 3 or fail('pop 1')\n\
         d.pop(2) == 'bar' or fail('pop 2')\n\
         d.pop(3, 'quux') == 'baz' or fail('pop 3a')\n\
         d.pop(3, 'quux') == 'quux' or fail('pop 3b')\n\
         d.pop(1) == 'foo' or fail('pop 1')\n\
         d == {} or fail('pop 0')\n\
         d.pop(1)",
    );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:468 MethodLibraryTest.testDictionaryPopItem
#[test]
fn test_dictionary_pop_item() {
    Scenario::new().test_if_error_contains(
        "popitem: empty dictionary",
        "d = {2: 'bar', 3: 'baz', 1: 'foo'}\n\
         len(d) == 3 or fail('popitem 0')\n\
         d.popitem() == (2, 'bar') or fail('popitem 2')\n\
         d.popitem() == (3, 'baz') or fail('popitem 3')\n\
         d.popitem() == (1, 'foo') or fail('popitem 1')\n\
         d == {} or fail('popitem 4')\n\
         d.popitem()",
    );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:482 MethodLibraryTest.testDictionaryUpdate
#[test]
fn test_dictionary_update() {
    Scenario::new()
        .set_up(&["foo = {'a': 2}", "foo.update({'b': 4})"])
        .test_eval("foo", "{'a': 2, 'b': 4}");
    Scenario::new()
        .set_up(&["foo = {'a': 2}", "foo.update({'a': 3, 'b': 4})"])
        .test_eval("foo", "{'a': 3, 'b': 4}");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:492 MethodLibraryTest.testDictionarySetDefault
#[test]
fn test_dictionary_set_default() {
    Scenario::new()
        .set_up(&[
            "d = {2: 'bar', 1: 'foo'}",
            "len(d) == 2 or fail('setdefault 0')",
            "d.setdefault(1, 'a') == 'foo' or fail('setdefault 1')",
            "d.setdefault(2) == 'bar' or fail('setdefault 2')",
            "d.setdefault(3) == None or fail('setdefault 3')",
            "d.setdefault(4, 'b') == 'b' or fail('setdefault 4')",
        ])
        .test_eval("d", "{1: 'foo', 2: 'bar', 3: None, 4: 'b'}");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:505 MethodLibraryTest.testListIndexMethod
#[test]
fn test_list_index_method() {
    Scenario::new()
        .test_expression("['a', 'b', 'c'].index('a')", "0")
        .test_expression("['a', 'b', 'c'].index('b')", "1")
        .test_expression("['a', 'b', 'c'].index('c')", "2")
        .test_expression("[2, 4, 6].index(4)", "1")
        .test_expression("[2, 4, 6].index(4)", "1")
        .test_expression("[0, 1, [1]].index([1])", "2")
        .test_if_error_contains("item \"a\" not found in list", "[1, 2].index('a')")
        .test_if_error_contains("item 0 not found in list", "[].index(0)");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:518 MethodLibraryTest.testHash
#[test]
fn test_hash() {
    // We specify the same string hashing algorithm as String.hashCode().
    Scenario::new()
        .test_expression(
            "hash('starlark')",
            &java_string_hash("starlark").to_string(),
        )
        .test_expression("hash('google')", &java_string_hash("google").to_string())
        .test_if_error_contains(
            "in call to hash(), parameter 'value' got value of type 'NoneType', want 'string'",
            "hash(None)",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:529 MethodLibraryTest.testRangeType
#[test]
fn test_range_type() {
    Scenario::new()
        .set_up(&["a = range(3)"])
        .test_expression("len(a)", "3")
        .test_expression("str(a)", "'range(0, 3)'")
        .test_expression("str(range(1,2,3))", "'range(1, 2, 3)'")
        .test_expression("repr(a)", "'range(0, 3)'")
        .test_expression("repr(range(1,2,3))", "'range(1, 2, 3)'")
        .test_expression("type(a)", "'range'")
        .test_if_error_contains("unsupported binary operation: range + range", "a + a")
        .test_if_error_contains(
            "'range' value has no field or method 'append'",
            "a.append(3)",
        )
        .test_expression("str(list(range(5)))", "'[0, 1, 2, 3, 4]'")
        .test_expression("str(list(range(0)))", "'[]'")
        .test_expression("str(list(range(1)))", "'[0]'")
        .test_expression("str(list(range(-2)))", "'[]'")
        .test_expression("str(list(range(-3, 2)))", "'[-3, -2, -1, 0, 1]'")
        .test_expression("str(list(range(3, 2)))", "'[]'")
        .test_expression("str(list(range(3, 3)))", "'[]'")
        .test_expression("str(list(range(3, 4)))", "'[3]'")
        .test_expression("str(list(range(3, 5)))", "'[3, 4]'")
        .test_expression("str(list(range(-3, 5, 2)))", "'[-3, -1, 1, 3]'")
        .test_expression("str(list(range(-3, 6, 2)))", "'[-3, -1, 1, 3, 5]'")
        .test_expression("str(list(range(5, 0, -1)))", "'[5, 4, 3, 2, 1]'")
        .test_expression("str(list(range(5, 0, -10)))", "'[5]'")
        .test_expression("str(list(range(0, -3, -2)))", "'[0, -2]'")
        .test_expression("range(3)[-1]", "2")
        .test_if_error_contains(
            "index out of range (index is 3, but sequence has 3 elements)",
            "range(3)[3]",
        )
        .test_expression("str(range(5)[1:])", "'range(1, 5)'")
        .test_expression("len(range(5)[1:])", "4")
        .test_expression("str(range(5)[:2])", "'range(0, 2)'")
        .test_expression("str(range(10)[1:9:2])", "'range(1, 9, 2)'")
        .test_expression("str(list(range(10)[1:9:2]))", "'[1, 3, 5, 7]'")
        .test_expression("str(range(10)[1:10:2])", "'range(1, 10, 2)'")
        .test_expression("str(range(10)[1:11:2])", "'range(1, 10, 2)'")
        .test_expression("str(range(0, 10, 2)[::2])", "'range(0, 10, 4)'")
        .test_expression("str(range(0, 10, 2)[::-2])", "'range(8, -2, -4)'")
        .test_expression("str(range(5)[1::-1])", "'range(1, -1, -1)'")
        .test_if_error_contains("step cannot be 0", "range(2, 3, 0)")
        .test_if_error_contains("unsupported binary operation: range * int", "range(3) * 3")
        .test_if_error_contains(
            "unsupported comparison: range <=> range",
            "range(3) < range(5)",
        )
        .test_if_error_contains("unsupported comparison: range <=> list", "range(4) > [1]")
        .test_expression("4 in range(1, 10)", "True")
        .test_expression("4 in range(1, 3)", "False")
        .test_expression("4 in range(0, 8, 2)", "True")
        .test_expression("4 in range(1, 8, 2)", "False")
        .test_expression("range(0, 5, 10) == range(0, 5, 11)", "True")
        .test_expression("range(0, 5, 2) == [0, 2, 4]", "False")
        .test_expression("str(list(range(1, 10, 2)))", "'[1, 3, 5, 7, 9]'")
        .test_expression("str(range(1, 10, 2)[:99])", "'range(1, 11, 2)'")
        .test_expression("range(1, 10, 2) == range(1, 11, 2)", "True")
        .test_expression("range(1, 10, 2) == range(1, 12, 2)", "False")
        // x in range(...), +ve step
        .test_expression("2          in range(3, 0x7ffffffd, 2)", "False") // too low
        .test_expression("3          in range(3, 0x7ffffffd, 2)", "True") // in range
        .test_expression("4          in range(3, 0x7ffffffd, 2)", "False") // even
        .test_expression("5          in range(3, 0x7ffffffd, 2)", "True") // in range
        .test_expression("0x7ffffffb in range(3, 0x7ffffffd, 2)", "True") // in range
        .test_expression("0x7ffffffc in range(3, 0x7ffffffd, 2)", "False") // even
        .test_expression("0x7ffffffd in range(3, 0x7ffffffd, 2)", "False") // too high
        // x in range(...), -ve step
        .test_expression("0x7ffffffe in range(0x7ffffffd, 3, -2)", "False") // too high
        .test_expression("0x7ffffffd in range(0x7ffffffd, 3, -2)", "True") // in range
        .test_expression("0x7ffffffc in range(0x7ffffffd, 3, -2)", "False") // even
        .test_expression("0x7ffffffb in range(0x7ffffffd, 3, -2)", "True") // in range
        .test_expression("5          in range(0x7ffffffd, 3, -2)", "True") // in range
        .test_expression("4          in range(0x7ffffffd, 3, -2)", "False") // even
        .test_expression("3          in range(0x7ffffffd, 3, -2)", "False"); // too low
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:600 MethodLibraryTest.testEnumerate
#[test]
fn test_enumerate() {
    Scenario::new()
        .test_expression("str(enumerate([]))", "'[]'")
        .test_expression("str(enumerate([5]))", "'[(0, 5)]'")
        .test_expression("str(enumerate([5, 3]))", "'[(0, 5), (1, 3)]'")
        .test_expression(
            "str(enumerate(['a', 'b', 'c']))",
            r#"'[(0, "a"), (1, "b"), (2, "c")]'"#,
        )
        .test_expression(
            "str(enumerate(['a']) + [(1, 'b')])",
            r#"'[(0, "a"), (1, "b")]'"#,
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:610 MethodLibraryTest.testEnumerateBadArg
#[test]
fn test_enumerate_bad_arg() {
    Scenario::new().test_if_error_contains("type 'string' is not iterable", "enumerate('a')");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:615 MethodLibraryTest.testReassignmentOfPrimitivesNotForbiddenByCoreLanguage
#[test]
fn test_reassignment_of_primitives_not_forbidden_by_core_language() {
    Scenario::new()
        .set_up(&["cc_binary = (['hello.cc'])"])
        .test_if_error_contains(
            "'list' object is not callable",
            "cc_binary(name = 'hello', srcs=['hello.cc'], malloc = '//base:system_malloc')",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:624 MethodLibraryTest.testLenOnString
#[test]
fn test_len_on_string() {
    Scenario::new().test_expression("len('abc')", "3");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:629 MethodLibraryTest.testLenOnList
#[test]
fn test_len_on_list() {
    Scenario::new().test_expression("len([1,2,3])", "3");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:634 MethodLibraryTest.testLenOnDict
#[test]
fn test_len_on_dict() {
    Scenario::new().test_expression("len({'a' : 1, 'b' : 2})", "2");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:639 MethodLibraryTest.testLenOnBadType
#[test]
fn test_len_on_bad_type() {
    Scenario::new().test_if_error_contains("want 'iterable or string'", "len(1)");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:644 MethodLibraryTest.testIndexOnFunction
#[test]
fn test_index_on_function() {
    Scenario::new()
        .test_if_error_contains(
            "type 'builtin_function_or_method' has no operator [](int)",
            "len[1]",
        )
        .test_if_error_contains(
            "invalid slice operand: builtin_function_or_method",
            "len[1:4]",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:651 MethodLibraryTest.testBool
#[test]
fn test_bool() {
    Scenario::new()
        .test_expression("bool(1)", "True")
        .test_expression("bool(0)", "False")
        .test_expression("bool([1, 2])", "True")
        .test_expression("bool([])", "False")
        .test_expression("bool(None)", "False");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:661 MethodLibraryTest.testStr
#[test]
fn test_str() {
    Scenario::new()
        .test_expression("str(1)", "'1'")
        .test_expression("str(-2)", "'-2'")
        .test_expression("str([1, 2])", "'[1, 2]'")
        .test_expression("str(True)", "'True'")
        .test_expression("str(False)", "'False'")
        .test_expression("str(None)", "'None'")
        .test_expression("str(str)", "'<built-in function str>'");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:673 MethodLibraryTest.testStrFunction
#[test]
fn test_str_function() {
    Scenario::new()
        .set_up(&["def foo(x): pass"])
        .test_expression("str(foo)", "'<function foo>'");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:678 MethodLibraryTest.testType
#[test]
fn test_type() {
    Scenario::new()
        .set_up(&["def f(): pass"])
        .test_expression("type(1)", "'int'")
        .test_expression("type('a')", "'string'")
        .test_expression("type([1, 2])", "'list'")
        .test_expression("type((1, 2))", "'tuple'")
        .test_expression("type((1,))", "'tuple'")
        .test_expression("type(True)", "'bool'")
        .test_expression("type(None)", "'NoneType'")
        .test_expression("type(f)", "'function'")
        .test_expression("type(str)", "'builtin_function_or_method'");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:693 MethodLibraryTest.testZipFunction
#[test]
fn test_zip_function() {
    Scenario::new()
        .test_expression("str(zip())", "'[]'")
        .test_expression("str(zip([1, 2]))", "'[(1,), (2,)]'")
        .test_expression("str(zip([1, 2], ['a', 'b']))", r#"'[(1, "a"), (2, "b")]'"#)
        .test_expression(
            "str(zip([1, 2, 3], ['a', 'b']))",
            r#"'[(1, "a"), (2, "b")]'"#,
        )
        .test_expression("str(zip([1], [2], [3]))", "'[(1, 2, 3)]'")
        .test_expression("str(zip([1], {2: 'a'}))", "'[(1, 2)]'")
        .test_expression("str(zip([1], []))", "'[]'")
        .test_if_error_contains("type 'int' is not iterable", "zip(123)")
        .test_if_error_contains("type 'int' is not iterable", "zip([1], 1)");
}

/// `chars` of Java's `checkStrip`: no argument, `None`, or a string.
enum Chars<'a> {
    Absent,
    None,
    Str(&'a str),
}

/// Asserts that lstrip(), rstrip() and strip() produce the expected result for a given input
/// string and chars argument.
// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:710 MethodLibraryTest.checkStrip
fn check_strip(input: &str, chars: Chars, exp_left: &str, exp_right: &str, exp_both: &str) {
    let lit = octal_literal;
    let s = Scenario::new().update_str("s", input);
    match chars {
        Chars::Absent => {
            s.test_expression("s.lstrip()", &lit(exp_left))
                .test_expression("s.rstrip()", &lit(exp_right))
                .test_expression("s.strip()", &lit(exp_both));
        }
        chars => {
            let s = match chars {
                Chars::None => s.update_src("chars", "None"),
                Chars::Str(c) => s.update_str("chars", c),
                Chars::Absent => unreachable!(),
            };
            s.test_expression("s.lstrip(chars)", &lit(exp_left))
                .test_expression("s.rstrip(chars)", &lit(exp_right))
                .test_expression("s.strip(chars)", &lit(exp_both));
        }
    }
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:730 MethodLibraryTest.testStrip
#[test]
fn test_strip() {
    // Strip nothing.
    check_strip("a b c", Chars::Str(""), "a b c", "a b c", "a b c");
    check_strip(" a b c ", Chars::Str(""), " a b c ", " a b c ", " a b c ");
    // Normal case, found and not found.
    check_strip("abcba", Chars::Str("ba"), "cba", "abc", "c");
    check_strip("abc", Chars::Str("xyz"), "abc", "abc", "abc");
    // Default whitespace.
    check_strip(" a b c ", Chars::Absent, "a b c ", " a b c", "a b c");
    check_strip(" a b c ", Chars::None, "a b c ", " a b c", "a b c");
    // Default whitespace with full range of Latin-1 whitespace chars.
    let whitespace =
        "\u{0009}\n\u{000B}\u{000C}\r\u{001C}\u{001D}\u{001E}\u{001F}\u{0020}\u{0085}\u{00A0}";
    let padded = format!("{whitespace}a{whitespace}");
    let left = format!("a{whitespace}");
    let right = format!("{whitespace}a");
    check_strip(&padded, Chars::Absent, &left, &right, "a");
    check_strip(&padded, Chars::None, &left, &right, "a");
    // Empty cases.
    check_strip("", Chars::Str(""), "", "", "");
    check_strip("abc", Chars::Str("abc"), "", "", "");
    check_strip("", Chars::Str("xyz"), "", "", "");
    check_strip("", Chars::Absent, "", "", "");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:753 MethodLibraryTest.testFail
#[test]
fn test_fail() {
    Scenario::new()
        .test_if_error_contains("abc", "fail('abc')")
        .test_if_error_contains("18", "fail(18)")
        .test_if_error_contains("1 2 3", "fail(1, 2, 3)")
        .test_if_error_contains("1, 2, 3", "fail(1, 2, 3, sep=', ')")
        .test_if_error_contains("attribute foo: 1 2 3", "fail(1, 2, 3, attr='foo')") // deprecated
        .test_if_error_contains("0 1 2 3", "fail(1, 2, 3, msg=0)"); // deprecated
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:764 MethodLibraryTest.testFail_stackTrace
#[test]
fn test_fail_stack_trace() {
    let without_force = StarlarkSemantics::java_default();
    let mut with_force = StarlarkSemantics::java_default();
    with_force.force_starlark_stack_trace = true;
    let message_with_stack = |src: &str, semantics: &StarlarkSemantics| {
        run(format!("{src}\n"), None, semantics.clone())
            .map(|_| ())
            .unwrap_err()
            .message_with_stack()
    };

    assert!(
        message_with_stack("fail('with_a_trace')", &without_force)
            .contains("Traceback (most recent call last)")
    );
    assert!(
        !message_with_stack("fail('without_a_trace', stack_trace=False)", &without_force)
            .contains("Traceback (most recent call last)")
    );
    assert!(
        message_with_stack("fail('without_a_trace', stack_trace=False)", &with_force)
            .contains("Traceback (most recent call last)")
    );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:800 MethodLibraryTest.testTupleCoercion
#[test]
fn test_tuple_coercion() {
    Scenario::new()
        .test_expression("tuple([1, 2]) == (1, 2)", "True")
        .test_expression("tuple({1: 'foo', 2: 'bar'}) == (1, 2)", "True");
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:807 MethodLibraryTest.testPositionalOnlyArgument
#[test]
fn test_positional_only_argument() {
    Scenario::new().test_if_error_contains(
        "join() got named argument for positional-only parameter 'elements'",
        "','.join(elements=['foo', 'bar'])",
    );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:829 MethodLibraryTest.testNamedOnlyArgument
#[test]
fn test_named_only_argument() {
    Scenario::new()
        .update_native(predeclare_named_only)
        .test_if_error_contains(
            "foo() accepts no more than 1 positional argument but got 2",
            "named_only.foo([1, 2, 3], int)",
        );
}

// Java: src/test/java/net/starlark/java/eval/MethodLibraryTest.java:838 MethodLibraryTest.testStringJoinRequiresStrings
#[test]
fn test_string_join_requires_strings() {
    Scenario::new().test_if_error_contains(
        "expected string for sequence element 1, got '2' of type int",
        "', '.join(['foo', 2])",
    );
}
