//! Tests of the Java-style Starlark resolver, `blaze_starlark::syntax::java::resolver`.
//!
//! Java: src/test/java/net/starlark/java/syntax/ResolverTest.java, 53 of its 65 tests. The
//! twelve `testBindingScopeAndIndex_*` tests are not ported (see the comment after
//! `test_undef_error`).

use blaze_starlark::error::SyntaxError;
use blaze_starlark::syntax::java::JavaOptions;
use blaze_starlark::syntax::java::ParsedFile;
use blaze_starlark::syntax::java::compile_errors;
use blaze_starlark::syntax::java::parse_file;
use blaze_starlark::syntax::java::resolver::{
    ResolverModule, Scope, Undefined, resolve_file_with_doc_comments,
};

/// Java `Resolver.moduleWithPredeclared(names)`.
// Java: net/starlark/java/syntax/Resolver.java:439 Resolver.moduleWithPredeclared
struct ModuleWithPredeclared(Vec<String>);

impl ResolverModule for ModuleWithPredeclared {
    fn resolve(&self, name: &str) -> Result<Scope, Undefined> {
        if self.0.iter().any(|n| n == name) {
            return Ok(Scope::Predeclared);
        }
        Err(Undefined {
            message: format!("name '{name}' is not defined"),
            candidates: Some(self.0.clone()),
        })
    }
}

/// A resolved file: Java's `StarlarkFile` after `Resolver.resolveFile`.
struct ResolvedFile {
    parsed: ParsedFile,
    errors: Vec<SyntaxError>,
}

impl ResolvedFile {
    fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// The state of one Java test instance: its `FileOptions.Builder`.
struct ResolverTest {
    options: JavaOptions,
}

impl ResolverTest {
    fn new() -> ResolverTest {
        ResolverTest {
            options: JavaOptions::DEFAULT,
        }
    }

    fn module() -> ModuleWithPredeclared {
        ModuleWithPredeclared(vec!["pre".to_owned()])
    }

    // Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:34 ResolverTest.resolveFile
    fn resolve_file(&self, lines: &[&str]) -> ResolvedFile {
        // ParserInput.fromLines: the lines joined by newlines, file name "".
        let src = lines.join("\n");
        let parsed = parse_file("", &src, self.options);
        let errors = compile_errors(&parsed, &Self::module(), self.options);
        ResolvedFile { parsed, errors }
    }

    // Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:42 ResolverTest.assertValid
    fn assert_valid(&self, lines: &[&str]) {
        self.get_valid_file(lines);
    }

    // Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:48 ResolverTest.assertInvalid
    fn assert_invalid(&self, expected_error: &str, lines: &[&str]) {
        let errors = self.get_resolution_errors(lines);
        assert_contains_error(&errors, expected_error);
    }

    // Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:53 ResolverTest.getValidFile
    fn get_valid_file(&self, lines: &[&str]) -> ResolvedFile {
        let file = self.resolve_file(lines);
        if !file.ok() {
            panic!("SyntaxError.Exception: {:?}", errors_text(&file.errors));
        }
        file
    }

    // Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:62 ResolverTest.getResolutionErrors
    fn get_resolution_errors(&self, lines: &[&str]) -> Vec<SyntaxError> {
        let file = self.resolve_file(lines);
        if file.ok() {
            panic!("resolution succeeded unexpectedly");
        }
        file.errors
    }
}

fn errors_text(errors: &[SyntaxError]) -> Vec<String> {
    errors.iter().map(ToString::to_string).collect()
}

/// The first error whose text contains `substr`; fails with the errors otherwise.
// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:709 LexerTest.assertContainsError
fn assert_contains_error<'e>(errors: &'e [SyntaxError], substr: &str) -> &'e SyntaxError {
    if let Some(error) = errors.iter().find(|e| e.to_string().contains(substr)) {
        return error;
    }
    if errors.is_empty() {
        panic!("no errors, want '{substr}'");
    } else {
        panic!(
            "error '{substr}' not found, but got these:\n{}",
            errors_text(errors).join("\n")
        );
    }
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:71 ResolverTest.testAssignmentNotValidLValue
#[test]
fn test_assignment_not_valid_l_value() {
    let t = ResolverTest::new();
    t.assert_invalid("cannot assign to '\"a\"'", &["'a' = 1"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:76 ResolverTest.testAugmentedAssignmentWithMultipleLValues
#[test]
fn test_augmented_assignment_with_multiple_l_values() {
    let t = ResolverTest::new();
    t.assert_invalid(
        "cannot perform augmented assignment on a list or tuple expression",
        &["a, b += 2, 3"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:83 ResolverTest.testReturnOutsideFunction
#[test]
fn test_return_outside_function() {
    let t = ResolverTest::new();
    t.assert_invalid(
        "return statements must be inside a function",
        &["return 2\n"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:90 ResolverTest.testLoadAfterStatement
#[test]
fn test_load_after_statement() {
    let mut t = ResolverTest::new();
    t.options.require_load_statements_first = true;
    let errors = t.get_resolution_errors(&["a = 5", "load(':b.bzl', 'c')"]);
    assert_contains_error(
        &errors,
        ":2:1: load statements must appear before any other statement",
    );
    assert_contains_error(&errors, ":1:1: \tfirst non-load statement appears here");
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:98 ResolverTest.testAllowLoadAfterStatement
#[test]
fn test_allow_load_after_statement() {
    let mut t = ResolverTest::new();
    t.options.require_load_statements_first = false;
    t.assert_valid(&["a = 5", "load(':b.bzl', 'c')"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:106 ResolverTest.testDuplicateBindingWithinALoadStatement
#[test]
fn test_duplicate_binding_within_a_load_statement() {
    let t = ResolverTest::new();
    t.assert_invalid(
        "load statement defines 'x' more than once",
        &["load('module', 'x', 'x')"],
    );
    t.assert_invalid(
        "load statement defines 'x' more than once",
        &["load('module', 'x', x='y')"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:116 ResolverTest.testConflictsAtToplevel_default
#[test]
fn test_conflicts_at_toplevel_default() {
    let t = ResolverTest::new();
    let errors = t.get_resolution_errors(&["x=1; x=2"]);
    assert_contains_error(&errors, ":1:6: 'x' redeclared at top level");
    assert_contains_error(&errors, ":1:1: 'x' previously declared here");

    let errors = t.get_resolution_errors(&["x=1; load('module', 'x')"]);
    assert_contains_error(&errors, ":1:22: conflicting file-local declaration of 'x'");
    assert_contains_error(&errors, ":1:1: 'x' previously declared as global here");
    // (and the error that loads must come first)

    let errors = t.get_resolution_errors(&["load('module', 'x'); x=1"]);
    assert_contains_error(&errors, ":1:22: conflicting global declaration of 'x'");
    assert_contains_error(&errors, ":1:17: 'x' previously declared as file-local here");

    let errors = t.get_resolution_errors(&["load('module', 'x'); load('module', 'x')"]);
    assert_contains_error(&errors, ":1:38: 'x' redeclared at top level");
    assert_contains_error(&errors, ":1:17: 'x' previously declared here");
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:136 ResolverTest.testConflictsAtToplevel_loadBindsGlobally
#[test]
fn test_conflicts_at_toplevel_load_binds_globally() {
    let mut t = ResolverTest::new();
    t.options.load_binds_globally = true;

    let errors = t.get_resolution_errors(&["x=1; x=2"]);
    assert_contains_error(&errors, ":1:6: 'x' redeclared at top level");
    assert_contains_error(&errors, ":1:1: 'x' previously declared here");

    let errors = t.get_resolution_errors(&["x=1; load('module', 'x')"]);
    assert_contains_error(&errors, ":1:22: 'x' redeclared at top level");
    assert_contains_error(&errors, ":1:1: 'x' previously declared here");
    // (and the error that loads must come first)

    let errors = t.get_resolution_errors(&["load('module', 'x'); x=1"]);
    assert_contains_error(&errors, ":1:22: 'x' redeclared at top level");
    assert_contains_error(&errors, ":1:17: 'x' previously declared here");

    let errors = t.get_resolution_errors(&["load('module', 'x'); load('module', 'x')"]);
    assert_contains_error(&errors, ":1:38: 'x' redeclared at top level");
    assert_contains_error(&errors, ":1:17: 'x' previously declared here");
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:158 ResolverTest.testConflictsAtToplevel_allowToplevelRebinding
#[test]
fn test_conflicts_at_toplevel_allow_toplevel_rebinding() {
    let mut t = ResolverTest::new();
    // Globals may be rebound, and file-locals too, but no name may be bound both ways.
    t.options.allow_toplevel_rebinding = true;

    t.assert_valid(&["x=1; x=2"]);

    let errors = t.get_resolution_errors(&["x=1; load('module', 'x')"]);
    assert_contains_error(&errors, ":1:22: conflicting file-local declaration of 'x'");
    assert_contains_error(&errors, ":1:1: 'x' previously declared as global here");
    // (and the error that loads must come first)

    let errors = t.get_resolution_errors(&["load('module', 'x'); x=1"]);
    assert_contains_error(&errors, ":1:22: conflicting global declaration of 'x'");
    assert_contains_error(&errors, ":1:17: 'x' previously declared as file-local here");

    t.assert_valid(&["load('module', 'x'); load('module', 'x')"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:178 ResolverTest.testConflictsAtToplevel_loadBindsGlobally_allowToplevelRebinding
#[test]
fn test_conflicts_at_toplevel_load_binds_globally_allow_toplevel_rebinding() {
    let mut t = ResolverTest::new();
    t.options.load_binds_globally = true;
    t.options.allow_toplevel_rebinding = true;
    t.options.require_load_statements_first = false;

    t.assert_valid(&["x=1; x=2"]);
    t.assert_valid(&["x=1; load('module', 'x')"]);
    t.assert_valid(&["load('module', 'x'); x=1"]);
    t.assert_valid(&["load('module', 'x'); load('module', 'x')"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:190 ResolverTest.testForbiddenToplevelIfStatement
#[test]
fn test_forbidden_toplevel_if_statement() {
    let t = ResolverTest::new();
    t.assert_invalid(
        "if statements are not allowed at the top level",
        &["if pre: a = 2"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:197 ResolverTest.testUndefinedName
#[test]
fn test_undefined_name() {
    let t = ResolverTest::new();
    t.assert_invalid("name 'foo' is not defined", &["[foo for x in []]"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:202 ResolverTest.testFunctionLocalVariable
#[test]
fn test_function_local_variable() {
    let t = ResolverTest::new();
    t.assert_invalid(
        "name 'a' is not defined",
        &[
            "def func2(b):",
            "  c = b",
            "  c = a",
            "def func1():",
            "  a = 1",
            "  func2(2)",
        ],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:214 ResolverTest.testFunctionLocalVariableDoesNotEffectGlobalEnv
#[test]
fn test_function_local_variable_does_not_effect_global_env() {
    let t = ResolverTest::new();
    t.assert_invalid(
        "name 'a' is not defined",
        &["def func1():", "  a = 1", "def func2(b):", "  b = a"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:224 ResolverTest.testFunctionParameterDoesNotEffectGlobalEnv
#[test]
fn test_function_parameter_does_not_effect_global_env() {
    let t = ResolverTest::new();
    t.assert_invalid(
        "name 'a' is not defined",
        &["def func1(a):", "  return a", "def func2():", "  b = a"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:234 ResolverTest.testDefinitionByItself
#[test]
fn test_definition_by_itself() {
    let t = ResolverTest::new();
    // A variable is visible in its whole block, initialized or not.
    t.assert_valid(&["a = a"]);
    t.assert_valid(&["a += a"]);
    t.assert_valid(&["[[] for _ in [] for a in a]"]);
    t.assert_valid(&["def f():", "  for a in a: pass"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:244 ResolverTest.testLocalEnvironmentsAreSeparate
#[test]
fn test_local_environments_are_separate() {
    let t = ResolverTest::new();
    t.assert_valid(&["def func1():", "  a = 1", "def func2():", "  a = 'abc'"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:253 ResolverTest.testBuiltinsCanBeShadowed
#[test]
fn test_builtins_can_be_shadowed() {
    let t = ResolverTest::new();
    t.assert_valid(&["pre = 1"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:258 ResolverTest.testGlobalShadowsPredeclaredForEntireFile
#[test]
fn test_global_shadows_predeclared_for_entire_file() {
    let t = ResolverTest::new();
    // The global 'pre' hides the predeclared name.
    let errors = t.get_resolution_errors(&["pre; pre = 1; pre = 2"]);
    assert_contains_error(&errors, ":1:15: 'pre' redeclared at top level");
    assert_contains_error(&errors, ":1:6: 'pre' previously declared here");
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:266 ResolverTest.testTwoFunctionsWithTheSameName
#[test]
fn test_two_functions_with_the_same_name() {
    let t = ResolverTest::new();
    // A def binds its name as an assignment does.
    let errors = t.get_resolution_errors(&["def foo(): pass", "def foo(): pass"]);
    assert_contains_error(&errors, ":2:5: 'foo' redeclared at top level");
    assert_contains_error(&errors, ":1:5: 'foo' previously declared here");
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:274 ResolverTest.testFunctionDefRecursion
#[test]
fn test_function_def_recursion() {
    let t = ResolverTest::new();
    t.assert_valid(&["def func():", "  func()\n"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:279 ResolverTest.testMutualRecursion
#[test]
fn test_mutual_recursion() {
    let t = ResolverTest::new();
    t.assert_valid(&[
        "def foo(i):",
        "  bar(i)",
        "def bar(i):",
        "  foo(i)",
        "foo(4)",
    ]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:284 ResolverTest.testFunctionDefinedBelow
#[test]
fn test_function_defined_below() {
    let t = ResolverTest::new();
    t.assert_valid(&["def bar(): a = foo() + 'a'", "def foo(): return 1\n"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:289 ResolverTest.testGlobalDefinedBelow
#[test]
fn test_global_defined_below() {
    let t = ResolverTest::new();
    t.assert_valid(&["def bar(): return x", "x = 5\n"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:294 ResolverTest.testLocalVariableDefinedBelow
#[test]
fn test_local_variable_defined_below() {
    let t = ResolverTest::new();
    t.assert_valid(&[
        "def bar():",
        "    for i in pre(5):",
        "        if i > 2: return x",
        "        x = i", // x is visible in the whole function block
    ]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:304 ResolverTest.testFunctionDoesNotExist
#[test]
fn test_function_does_not_exist() {
    let t = ResolverTest::new();
    t.assert_invalid("name 'foo' is not defined", &["def bar(): a = foo() + 'a'"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:311 ResolverTest.testTupleLiteralWorksForDifferentTypes
#[test]
fn test_tuple_literal_works_for_different_types() {
    let t = ResolverTest::new();
    t.assert_valid(&["('a', 1)"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:316 ResolverTest.testDictExpressionDifferentValueTypeWorks
#[test]
fn test_dict_expression_different_value_type_works() {
    let t = ResolverTest::new();
    t.assert_valid(&["{'a': 1, 'b': 'c'}"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:323 ResolverTest.testFuncReturningDictAssignmentAsLValue
#[test]
fn test_func_returning_dict_assignment_as_l_value() {
    let t = ResolverTest::new();
    t.assert_valid(&[
        "def my_dict():",
        "  return {'a': 1}",
        "def func():",
        "  my_dict()['b'] = 2",
    ]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:332 ResolverTest.testEmptyLiteralGenericIsSetInLaterConcatWorks
#[test]
fn test_empty_literal_generic_is_set_in_later_concat_works() {
    let t = ResolverTest::new();
    t.assert_valid(&["def func():", "  s = {}", "  s['a'] = 'b'"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:340 ResolverTest.testBuiltinGlobalFunctionsReadOnlyInFuncDefBody
#[test]
fn test_builtin_global_functions_read_only_in_func_def_body() {
    let t = ResolverTest::new();
    t.assert_valid(&["def func():", "  rule = 'abc'"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:345 ResolverTest.testBuiltinGlobalFunctionsReadOnlyAsFuncDefArg
#[test]
fn test_builtin_global_functions_read_only_as_func_def_arg() {
    let t = ResolverTest::new();
    t.assert_valid(&["def func(rule):", "  return rule"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:350 ResolverTest.testTopLevelForFails
#[test]
fn test_top_level_for_fails() {
    let t = ResolverTest::new();
    t.assert_invalid(
        "for loops are not allowed at the top level",
        &["for i in []: 0\n"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:357 ResolverTest.testComprehension
#[test]
fn test_comprehension() {
    let t = ResolverTest::new();
    // The first for clause's operand resolves outside the comprehension's block.
    t.assert_invalid("name 'x' is not defined", &["[() for x in x]"]);
    t.assert_valid(&["[() for x in () for x in x]"]); // forward reference
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:364 ResolverTest.testDuplicateParameter
#[test]
fn test_duplicate_parameter() {
    let t = ResolverTest::new();
    t.assert_invalid("duplicate parameter: a", &["def func(a, b, a):", "  a = 1"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:372 ResolverTest.testParameterOrdering
#[test]
fn test_parameter_ordering() {
    let t = ResolverTest::new();
    // order
    t.assert_invalid(
        "required parameter a may not follow **kwargs",
        &["def func(**kwargs, a): pass"],
    );
    t.assert_invalid(
        "required positional parameter b may not follow an optional parameter",
        &["def func(a=1, b): pass"],
    );
    t.assert_invalid(
        "optional parameter may not follow **kwargs",
        &["def func(**kwargs, a=1): pass"],
    );
    t.assert_invalid(
        "* parameter may not follow **kwargs",
        &["def func(**kwargs, *args): pass"],
    );
    t.assert_invalid(
        "* parameter may not follow **kwargs",
        &["def func(**kwargs, *): pass"],
    );
    t.assert_invalid(
        "bare * must be followed by keyword-only parameters",
        &["def func(*): pass"],
    );

    // duplicates
    t.assert_invalid("duplicate parameter: a", &["def func(a, a): pass"]);
    t.assert_invalid("duplicate parameter: a", &["def func(a, a=1): pass"]);
    t.assert_invalid("duplicate parameter: a", &["def func(a, *a): pass"]);
    t.assert_invalid("duplicate parameter: a", &["def func(*a, a): pass"]);
    t.assert_invalid("duplicate parameter: a", &["def func(*a, a=1): pass"]);
    t.assert_invalid("duplicate parameter: a", &["def func(a, **a): pass"]);
    t.assert_invalid("duplicate parameter: a", &["def func(*a, **a): pass"]);

    // more than one *
    t.assert_invalid(
        "multiple * parameters not allowed",
        &["def func(a, *, b, *): pass"],
    );
    t.assert_invalid(
        "multiple * parameters not allowed",
        &["def func(a, *args, b, *): pass"],
    );
    t.assert_invalid(
        "multiple * parameters not allowed",
        &["def func(a, *, b, *args): pass"],
    );
    t.assert_invalid(
        "multiple * parameters not allowed",
        &["def func(a, *args, b, *args): pass"],
    );

    // more than one **
    t.assert_invalid(
        "multiple ** parameters not allowed",
        &["def func(**kwargs, **kwargs): pass"],
    );

    t.assert_valid(&["def f(a, b, c=1, d=2, *args, e, f=3, g, **kwargs): pass"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:415 ResolverTest.testArgumentOrdering
#[test]
fn test_argument_ordering() {
    let t = ResolverTest::new();
    // positional arguments come before keyword arguments
    t.assert_invalid(
        "positional argument may not follow keyword",
        &["pre(a=1, 0)"],
    );

    // no keyword twice
    t.assert_invalid("duplicate keyword argument: a", &["pre(a=1, a=2)"]);

    // nothing after **kwargs
    t.assert_invalid(
        "positional argument may not follow **kwargs",
        &["pre(**0, 0)"],
    );
    t.assert_invalid(
        "keyword argument a may not follow **kwargs",
        &["pre(**0, a=1)"],
    );
    t.assert_invalid("*args may not follow **kwargs", &["pre(**0, *0)"]);
    t.assert_invalid("multiple **kwargs not allowed", &["pre(**0, **0)"]);
    t.assert_invalid("*args may not follow **kwargs", &["pre(**0, *)"]); // a parse error too

    // what may not follow *args
    t.assert_invalid("positional argument may not follow *args", &["pre(*0, 1)"]);
    t.assert_invalid("keyword argument a may not follow *args", &["pre(*0, a=1)"]); // Python allows this, v2 included
    t.assert_invalid("multiple *args not allowed", &["pre(*0, *0)"]);

    t.assert_valid(&["pre(0, a=0, *0, **0)"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:458 ResolverTest.testUndefError
#[test]
fn test_undef_error() {
    let t = ResolverTest::new();
    let errors = t.get_resolution_errors(&["lambda: undef"]);
    assert_eq!(errors[0].message, "name 'undef' is not defined");
}

// Not ported: the twelve `ResolverTest.testBindingScopeAndIndex_*` tests, `basic` (:465),
// `bindingAfterFirstUse` (:476), `functionBlock` (:490), `nestedFunctions` (:508), `comprehensions`
// (:521), `loads` (:532), `functionAnnotations` (:545), `varAnnotations` (:566), `typeAlias`
// (:586), `cast` (:606), `typeSyntaxNotResolvedWhenFlagDisabled` (:616),
// `genericTypeVars_notResolved` (:636). They read Java's binding of every identifier use;
// docs/not-ported.md, under the starlark-rust decision (root's ruling of 2026-12-22, 22:46).

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:648 ResolverTest.testDocComments
#[test]
fn test_doc_comments() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    let file = t.get_valid_file(&["\
#: Doc for FOO
#: multiline
FOO = 1

BAR, BAZ = (2, 3)  #: Applies to LHS list

#: Applies to var annotation without initialier
QUX : pre
QUUX : pre #: And the trailing version...
"]);
    // StarlarkFile.docCommentsMap, which Resolver.resolveFile fills.
    let (_, doc_comments_map) =
        resolve_file_with_doc_comments(&file.parsed.statements, &ResolverTest::module(), t.options);

    assert_eq!(
        doc_comments_map.keys().cloned().collect::<Vec<_>>(),
        ["FOO", "BAR", "BAZ", "QUX", "QUUX"]
    );
    assert_eq!(
        doc_comments_map
            .values()
            .map(|d| d.get_text())
            .collect::<Vec<_>>(),
        [
            "Doc for FOO\nmultiline",
            "Applies to LHS list",
            "Applies to LHS list",
            "Applies to var annotation without initialier",
            "And the trailing version...",
        ]
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:678 ResolverTest.testTypeAliasStatement_mustBeAtTopLevel
#[test]
fn test_type_alias_statement_must_be_at_top_level() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.assert_invalid(
        ":2:3: type alias statement not at top level",
        &["def f():\n  type X = int\n"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:689 ResolverTest.testTypeAliasStatement_redeclarationDisallowed
#[test]
fn test_type_alias_statement_redeclaration_disallowed() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.options.resolve_type_syntax = true;
    t.assert_invalid(
        ":2:6: 'T' redeclared at top level",
        &["type T = pre\ntype T = pre\n"],
    );
    t.assert_invalid(
        ":2:6: 'T' redeclared at top level",
        &["T = 1\ntype T = pre\n"],
    );
    t.assert_invalid(
        ":2:1: 'T' redeclared at top level",
        &["type T = pre\nT = 1\n"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:713 ResolverTest.testTypeAliasStatement_redeclarationAllowedWithFlag
#[test]
fn test_type_alias_statement_redeclaration_allowed_with_flag() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.options.allow_toplevel_rebinding = true;
    t.assert_valid(&["type T = pre\ntype T = pre\n"]);
    t.assert_valid(&["T = 1\ntype T = pre\n"]);
    t.assert_valid(&["type T = pre\nT = 1\n"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:734 ResolverTest.testMultipleTypeAnnotationsDisallowed_topLevel
#[test]
fn test_multiple_type_annotations_disallowed_top_level() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    // The four combinations of a var statement and an annotated assignment.
    let errors = t.get_resolution_errors(&["\
a : int
a : str

b : int = 123
b : str

c : int
c : str = \"abc\"

d : int = 123
d : str = \"abc\"
"]);
    assert_contains_error(&errors, ":2:1: 'a' redeclared at top level");
    assert_contains_error(&errors, ":5:1: 'b' redeclared at top level");
    assert_contains_error(&errors, ":8:1: 'c' redeclared at top level");
    assert_contains_error(&errors, ":11:1: 'd' redeclared at top level");
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:759 ResolverTest.testMultipleTypeAnnotationsDisallowed_localLevel
#[test]
fn test_multiple_type_annotations_disallowed_local_level() {
    let mut t = ResolverTest::new();
    // As the top-level test, inside a function, where a name may always be reassigned.
    t.options.allow_type_syntax = true;
    let errors = t.get_resolution_errors(&["\
def f():
    a : int
    a : str

    b : int = 123
    b : str

    c : int
    c : str = \"abc\"

    d : int = 123
    d : str = \"abc\"
"]);
    assert_contains_error(
        &errors,
        "type annotation on 'a' may only appear at its first declaration",
    );
    assert_contains_error(
        &errors,
        "type annotation on 'b' may only appear at its first declaration",
    );
    assert_contains_error(
        &errors,
        "type annotation on 'c' may only appear at its first declaration",
    );
    assert_contains_error(
        &errors,
        "type annotation on 'd' may only appear at its first declaration",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:787 ResolverTest.testMultipleTypeAnnotationsDisallowed_defStatement
#[test]
fn test_multiple_type_annotations_disallowed_def_statement() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;

    // A second def without annotations may redefine the name.
    t.assert_valid(&["\
def f():
    # comment line one
    # comment line two
    def a(x : pre):
        pass
    def a(x):
        pass
"]);

    let errors = t.get_resolution_errors(&["\
def f():
    # A second def may not be annotated, even when the first is not.
    # (second comment line)
    def b(x):
        pass
    def b(x : pre):
        pass

    # A return type annotation counts.
    def c(x):
        pass
    def c(x) -> pre:
        pass

    # Generic type variables count.
    def d(x):
        pass
    def d[T](x):
        pass
"]);
    assert_contains_error(
        &errors,
        "type annotation on 'b' may only appear at its first declaration",
    );
    assert_contains_error(
        &errors,
        "type annotation on 'c' may only appear at its first declaration",
    );
    assert_contains_error(
        &errors,
        "type annotation on 'd' may only appear at its first declaration",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:832 ResolverTest.testSingleAnnotationWithReassignmentIsAllowed
#[test]
fn test_single_annotation_with_reassignment_is_allowed() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.assert_valid(&["def f():\n    a : pre\n    a = 123\n"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:843 ResolverTest.testAnnotationFollowedByAssignmentStillCountsAsRedeclaration
#[test]
fn test_annotation_followed_by_assignment_still_counts_as_redeclaration() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.assert_invalid("'a' redeclared at top level", &["a : int\na = 123\n"]);
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:854 ResolverTest.testVarStatementMustPreceedAssignment
#[test]
fn test_var_statement_must_preceed_assignment() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.assert_invalid(
        "type annotation on 'x' may only appear at its first declaration",
        &["def f():\n    x = 123\n    x : int\n"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:866 ResolverTest.onlyFirstAssignmentMayBeAnnotated
#[test]
fn only_first_assignment_may_be_annotated() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.assert_invalid(
        "type annotation on 'x' may only appear at its first declaration",
        &["def f():\n    x = 123\n    x : int = 123\n"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:878 ResolverTest.cannotAnnotateParamInBody
#[test]
fn cannot_annotate_param_in_body() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.assert_invalid(
        "type annotation on 'x' may only appear at its first declaration",
        // invalid although the parameter has no annotation
        &["def f(x):\n    # comment\n    x : int\n"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:890 ResolverTest.testCastExpression_cannotBeLhsOfAssignment
#[test]
fn test_cast_expression_cannot_be_lhs_of_assignment() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    let file =
        t.resolve_file(&["cast(int, x) = 42\ncast(int, y[0]) = 42\ncast(list[int], z) += [42]\n"]);
    assert!(!file.ok());
    assert_contains_error(&file.errors, "cannot assign to 'cast(int, x)'");
    assert_contains_error(&file.errors, "cannot assign to 'cast(int, y[0])'");
    assert_contains_error(&file.errors, "cannot assign to 'cast(list[int], z)'");
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:906 ResolverTest.testCastExpression_valueAndType_areResolved
#[test]
fn test_cast_expression_value_and_type_are_resolved() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    t.options.resolve_type_syntax = true;

    let good_file = t.resolve_file(&["cast(pre, pre)"]);
    assert!(good_file.ok(), "{:?}", errors_text(&good_file.errors));

    let bad_file = t.resolve_file(&["cast(a, b)"]);
    assert!(!bad_file.ok());
    assert_contains_error(&bad_file.errors, "name 'a' is not defined");
    assert_contains_error(&bad_file.errors, "name 'b' is not defined");
}

// Java: src/test/java/net/starlark/java/syntax/ResolverTest.java:921 ResolverTest.testIsInstanceExpression_notYetSupported
#[test]
fn test_is_instance_expression_not_yet_supported() {
    let mut t = ResolverTest::new();
    t.options.allow_type_syntax = true;
    let bad_file = t.resolve_file(&["isinstance(x, list)"]);
    assert!(!bad_file.ok());
    assert_contains_error(&bad_file.errors, "isinstance() is not yet supported");
}
