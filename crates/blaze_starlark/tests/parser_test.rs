//! Tests of the Java-style Starlark parser's errors, `blaze_starlark::syntax::java::parser`.
//!
//! Java: src/test/java/net/starlark/java/syntax/ParserTest.java, the 69 tests that check only
//! errors or that a text parses (they read no tree). The other tests of the class read the
//! syntax tree or the printer and are not in this file.

use blaze_starlark::error::SyntaxError;
use blaze_starlark::syntax::java::JavaOptions;
use blaze_starlark::syntax::java::parse_expression;
use blaze_starlark::syntax::java::parse_file;
use blaze_starlark::syntax::java::parse_type_expression;

/// The state of one Java test instance.
struct ParserTest {
    events: Vec<SyntaxError>,
    fail_fast: bool,
    file_options: JavaOptions,
}

fn errors_text(errors: &[SyntaxError]) -> Vec<String> {
    errors.iter().map(ToString::to_string).collect()
}

/// `FileOptions.builder().allowTypeSyntax(b).build()`.
fn allow_type_syntax(b: bool) -> JavaOptions {
    JavaOptions {
        allow_type_syntax: b,
        ..JavaOptions::DEFAULT
    }
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:709 LexerTest.assertContainsError
fn assert_contains_error_in<'e>(errors: &'e [SyntaxError], substr: &str) -> &'e SyntaxError {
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

fn assert_contains(got: &str, want: &str) {
    assert!(got.contains(want), "{got:?} does not contain {want:?}");
}

impl ParserTest {
    fn new() -> ParserTest {
        ParserTest {
            events: Vec::new(),
            fail_fast: true,
            file_options: JavaOptions::DEFAULT,
        }
    }

    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:41 ParserTest.assertContainsError
    fn assert_contains_error(&self, expected_message: &str) {
        assert_contains_error_in(&self.events, expected_message);
    }

    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:45 ParserTest.setFailFast
    fn set_fail_fast(&mut self, fail_fast: bool) {
        self.fail_fast = fail_fast;
    }

    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:49 ParserTest.setFileOptions
    fn set_file_options(&mut self, file_options: JavaOptions) {
        self.file_options = file_options;
    }

    /// Parses the lines (joined by newlines) as an expression; it must parse without errors.
    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:54 ParserTest.parseExpression
    fn parse_expression(&self, lines: &[&str]) {
        let errors = parse_expression("", &lines.join("\n"), self.file_options);
        assert!(
            errors.is_empty(),
            "SyntaxError.Exception: {:?}",
            errors_text(&errors)
        );
    }

    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:61 ParserTest.parseExpressionError
    fn parse_expression_error(&self, src: &str) -> String {
        let errors = parse_expression("", src, self.file_options);
        match errors.first() {
            Some(e) => e.to_string(),
            None => panic!("parseExpressionError() succeeded unexpectedly: {src}"),
        }
    }

    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:72 ParserTest.parseStatementError
    fn parse_statement_error(&self, src: &str) -> String {
        let file = parse_file("", src, self.file_options);
        match file.errors.first() {
            Some(e) => e.to_string(),
            None => panic!("parseStatementError() succeeded unexpectedly: {src}"),
        }
    }

    /// Parses the lines (joined by newlines) as a file and returns its statement count. Errors
    /// fail the test if `fail_fast`, else they are added to `events`.
    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:100 ParserTest.parseFile
    fn parse_file(&mut self, lines: &[&str]) -> usize {
        let file = parse_file("", &lines.join("\n"), self.file_options);
        if !file.errors.is_empty() {
            if self.fail_fast {
                panic!("SyntaxError.Exception: {:?}", errors_text(&file.errors));
            }
            self.events.extend(file.errors);
        }
        file.statements.len()
    }

    /// [`Self::parse_file`]; the file must have exactly one statement (`getOnlyElement`).
    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:114 ParserTest.parseStatement
    fn parse_statement(&mut self, lines: &[&str]) {
        let n = self.parse_file(lines);
        assert_eq!(n, 1, "statements of {lines:?}");
    }

    /// Parses `src` as a type expression; parsing must fail; the first error's text.
    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:88 ParserTest.parseTypeExpressionError
    fn parse_type_expression_error(&self, src: &str) -> String {
        let errors = parse_type_expression("", src, self.file_options);
        match errors.first() {
            Some(e) => e.to_string(),
            None => panic!("parseTypeExpressionError() succeeded unexpectedly: {src}"),
        }
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1692 ParserTest.TypeParamTestKind
#[derive(Clone, Copy, Debug)]
enum TypeParamTestKind {
    DefStatement,
    TypeAliasStatement,
}

const TYPE_PARAM_TEST_KINDS: [TypeParamTestKind; 2] = [
    TypeParamTestKind::DefStatement,
    TypeParamTestKind::TypeAliasStatement,
];

impl ParserTest {
    // Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1697 ParserTest.parseTypeParamTestCaseStatement
    fn parse_type_param_test_case_statement(
        &mut self,
        test_kind: TypeParamTestKind,
        type_params: &str,
    ) {
        match test_kind {
            // two spaces after `def`, so that the type parameters start at offset 6 in both
            TypeParamTestKind::DefStatement => {
                self.parse_statement(&[&format!("def  f{type_params}(): pass")])
            }
            TypeParamTestKind::TypeAliasStatement => {
                self.parse_statement(&[&format!("type X{type_params} = int")])
            }
        }
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:199 ParserTest.testNonAssociativeOperators
#[test]
fn test_non_associative_operators() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_expression_error("0 < 2 < 4"),
        "Operator '<' is not associative with operator '<'",
    );
    assert_contains(
        &t.parse_expression_error("0 == 2 < 4"),
        "Operator '==' is not associative with operator '<'",
    );
    assert_contains(
        &t.parse_expression_error("1 in [1, 2] == True"),
        "Operator 'in' is not associative with operator '=='",
    );
    assert_contains(
        &t.parse_expression_error("1 >= 2 <= 3"),
        "Operator '>=' is not associative with operator '<='",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:211 ParserTest.testNonAssociativeOperatorsWithParens
#[test]
fn test_non_associative_operators_with_parens() {
    let t = ParserTest::new();
    t.parse_expression(&["(0 < 2) < 4"]);
    t.parse_expression(&["(0 == 2) < 4"]);
    t.parse_expression(&["(1 in [1, 2]) == True"]);
    t.parse_expression(&["1 >= (2 <= 3)"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:424 ParserTest.testDoesntGetStuck
#[test]
fn test_doesnt_get_stuck() {
    let t = ParserTest::new();
    // The parser must always advance past a syntax error, or it fills its error list forever.
    t.parse_expression_error("f(1, ], 3)");
    t.parse_expression_error("f(1, ), 3)");
    t.parse_expression_error("[ ) for v in 3)");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:452 ParserTest.testAssignKeyword
#[test]
fn test_assign_keyword() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_expression_error("with = 4"),
        "keyword 'with' not supported",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:457 ParserTest.testBreak
#[test]
fn test_break() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_expression_error("break"),
        "syntax error at 'break': expected expression",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:463 ParserTest.testTry
#[test]
fn test_try() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_expression_error("try: 1 + 1"),
        "'try' not supported, all exceptions are fatal",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:469 ParserTest.testDel
#[test]
fn test_del() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_expression_error("del d['a']"),
        "'del' not supported, use '.pop()' to delete",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:492 ParserTest.testInvalidAssign
#[test]
fn test_invalid_assign() {
    let t = ParserTest::new();
    assert_contains(&t.parse_expression_error("1 + (b = c)"), "syntax error");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:523 ParserTest.testVarAnnotation_requiresTypeSyntax
#[test]
fn test_var_annotation_requires_type_syntax() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(false));
    assert_contains(
        &t.parse_statement_error("x : T"),
        "syntax error at ':': type annotations are disallowed",
    );
    assert_contains(
        &t.parse_statement_error("x : T = 123"),
        "syntax error at ':': type annotations are disallowed",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:532 ParserTest.testVarAnnotation_takesOneIdentifier
#[test]
fn test_var_annotation_takes_one_identifier() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));

    // reported at the colon, column 6
    let err_message = ":1:6: syntax error at ':': type annotations must have a single \
                       identifier on the left-hand side";

    assert_contains(&t.parse_statement_error("x, y : T"), err_message);
    assert_contains(&t.parse_statement_error("x, y : T = 123"), err_message);

    // Not parsed as `x : (T, y)`: that would need to know what the comma is before knowing
    // whether the statement is a var statement or an assignment (Python does not allow it
    // either).
    assert_contains(
        &t.parse_statement_error("x : T, y"),
        ":1:6: syntax error at ',': expected newline",
    );
    assert_contains(
        &t.parse_statement_error("x : T, y = 123"),
        ":1:6: syntax error at ',': expected newline",
    );

    assert_contains(&t.parse_statement_error("x[0] : T"), err_message);
    assert_contains(&t.parse_statement_error("x[0] : T = 123"), err_message);

    // Only for an assignment, not a var statement.
    assert_contains(
        &t.parse_statement_error("(x : T, y) = 123"),
        ":1:4: syntax error at ':': expected )",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:563 ParserTest.testVarAnnotation_notAllowedOnAugmentedAssignment
#[test]
fn test_var_annotation_not_allowed_on_augmented_assignment() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    assert_contains(
        &t.parse_statement_error("x : T += 123"),
        ":1:3: syntax error at ':': type annotations not allowed on augmented assignment \
         statements",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:582 ParserTest.testAssignWithAnnotation_illegalTypeExpression_disallowedWithoutFlag
#[test]
fn test_assign_with_annotation_illegal_type_expression_disallowed_without_flag() {
    let mut t = ParserTest::new();
    t.set_file_options(JavaOptions {
        allow_type_syntax: true,
        tolerate_invalid_type_expressions: false,
        ..JavaOptions::DEFAULT
    });
    assert_contains(
        &t.parse_statement_error("x : (lambda x: x)"),
        ":1:5: syntax error at '(': expected a type",
    );
    assert_contains(
        &t.parse_statement_error("x : (lambda x: x) = 123"),
        ":1:5: syntax error at '(': expected a type",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:919 ParserTest.testListComprehensionSyntax
#[test]
fn test_list_comprehension_syntax() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_expression_error("[x for"),
        "syntax error at 'newline'",
    );
    assert_contains(
        &t.parse_expression_error("[x for x"),
        "syntax error at 'newline'",
    );
    assert_contains(
        &t.parse_expression_error("[x for x in"),
        "syntax error at 'newline'",
    );
    assert_contains(
        &t.parse_expression_error("[x for x in []"),
        "syntax error at 'newline'",
    );
    assert_contains(
        &t.parse_expression_error("[x for x for y in ['a']]"),
        "syntax error at 'for'",
    );
    assert_contains(
        &t.parse_expression_error("[x for x for y in 1, 2]"),
        "syntax error at 'for'",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:988 ParserTest.testParserContainsErrors
#[test]
fn test_parser_contains_errors() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["*"]);
    t.assert_contains_error("syntax error at '*'");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1391 ParserTest.testMissingComma
#[test]
fn test_missing_comma() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    // There is no comma after name='foo'.
    t.parse_file(&["genrule(name = 'foo'\n      srcs = ['in'])"]);
    t.assert_contains_error("syntax error at 'srcs'");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1401 ParserTest.testDoubleSemicolon
#[test]
fn test_double_semicolon() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["x = 1; ; x = 2;"]);
    t.assert_contains_error("syntax error at ';'");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1443 ParserTest.testDefAssignmentToStarArgs
#[test]
fn test_def_assignment_to_star_args() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_statement(&["def f(*args=1): pass"]);
    t.assert_contains_error("syntax error at '=': expected ,");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1450 ParserTest.testDefAssignmentToBareStar
#[test]
fn test_def_assignment_to_bare_star() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_statement(&["def f(* = 1): pass"]);
    t.assert_contains_error("syntax error at '=': expected ,");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1457 ParserTest.testDefAssignmentToKwargs
#[test]
fn test_def_assignment_to_kwargs() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_statement(&["def f(**kwargs=1): pass"]);
    t.assert_contains_error("syntax error at '=': expected ,");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1517 ParserTest.testIllegalTypeExpression_disallowed
#[test]
fn test_illegal_type_expression_disallowed() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    t.parse_statement(&["def f(a : (lambda x: x)): pass"]);
    t.assert_contains_error("syntax error at '(': expected a type");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1541 ParserTest.testDefWithTypeAnnotations
#[test]
fn test_def_with_type_annotations() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.parse_statement(&["def f(a: int): pass"]);
    t.parse_statement(&["def f(a: tuple[()]): pass"]);
    t.parse_statement(&["def f(a: list[str]): pass"]);
    t.parse_statement(&["def f(a: dict[str, int]): pass"]);

    // with default values
    t.parse_statement(&["def f(a: int, *, b: bool = True, c): pass"]);

    // *args and **kwargs
    t.parse_statement(&["def f(*args: list[int]): pass"]);
    t.parse_statement(&["def f(**kwargs: dict[str, Any]): pass"]);

    // a return type
    t.parse_statement(&["def f() -> int: pass"]);

    // type parameters
    t.parse_statement(&["def f[T, U](x: dict[T, U]) -> dict[U, T]: pass"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1563 ParserTest.testDefBareStarCannotHaveTypeAnnotation
#[test]
fn test_def_bare_star_cannot_have_type_annotation() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    t.parse_statement(&["def f(a, *: int, b: bool): pass"]);
    t.assert_contains_error("syntax error at ':': expected )");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1572 ParserTest.testTrailingCommaNotAllowedInTypeArgumentList
#[test]
fn test_trailing_comma_not_allowed_in_type_argument_list() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_type_expression_error("list[int,]"),
        "syntax error at ']': expected a type argument",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1578 ParserTest.testDefWithDisallowedTypeAnnotations
#[test]
fn test_def_with_disallowed_type_annotations() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(false));
    t.set_fail_fast(false);
    t.parse_statement(&["def f(a: int): pass"]);
    t.assert_contains_error("syntax error at ':': type annotations are disallowed");
    t.events.clear();
    t.parse_statement(&["def f[T](): pass"]);
    t.assert_contains_error("syntax error at '[': type annotations are disallowed");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1589 ParserTest.testTypeApplicationsRequireConstructor
#[test]
fn test_type_applications_require_constructor() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_type_expression_error("[int]"),
        "syntax error at '[': expected a type",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1594 ParserTest.testFunctionCallsNotAllowedInTypeExpressions
#[test]
fn test_function_calls_not_allowed_in_type_expressions() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_type_expression_error("int[f(1)]"),
        "syntax error at '(': expected ,",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1599 ParserTest.testOnlyPipeOperatorsAllowedInTypeExpressions
#[test]
fn test_only_pipe_operators_allowed_in_type_expressions() {
    let t = ParserTest::new();
    // TokenKind.toString of AMPERSAND, EQUALS, GREATER, LESS, MINUS, PLUS, SLASH, STAR.
    let bad_operators = ["&", "=", ">", "<", "-", "+", "/", "*"];
    for op in bad_operators {
        assert_contains(
            &t.parse_type_expression_error(&format!("int {op} str")),
            &format!("syntax error at '{op}'"),
        );
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1639 ParserTest.testTypeAliasStatement_requiresTypeSyntax
#[test]
fn test_type_alias_statement_requires_type_syntax() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(false));
    t.set_fail_fast(false);
    t.parse_statement(&["type X = list"]);
    t.assert_contains_error("syntax error at 'type': type annotations are disallowed");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1647 ParserTest.testTypeAliasStatement_requiresExactlyOneName
#[test]
fn test_type_alias_statement_requires_exactly_one_name() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    t.parse_statement(&["type X, Y = list, int"]);
    t.assert_contains_error("syntax error at ',': expected =");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1655 ParserTest.testTypeAliasStatement_requiresDefinition
#[test]
fn test_type_alias_statement_requires_definition() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    t.parse_statement(&["type X # = define_later"]);
    t.assert_contains_error("syntax error at 'newline': expected =");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1663 ParserTest.testTypeAliasStatement_allowsParsingWithUnresolvableDefinition
#[test]
fn test_type_alias_statement_allows_parsing_with_unresolvable_definition() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.parse_statement(&["type x = no_such_type"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1669 ParserTest.testTypeAliasStatement_disallowsIllegalDefinition
#[test]
fn test_type_alias_statement_disallows_illegal_definition() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    t.parse_statement(&["type X = lambda x: x"]);
    t.assert_contains_error("syntax error at 'lambda': expected a type");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1685 ParserTest.testTypeIsSoftKeyword
#[test]
fn test_type_is_soft_keyword() {
    let mut t = ParserTest::new();
    // `type` is an identifier wherever an identifier may stand.
    t.set_file_options(allow_type_syntax(true));
    t.parse_statement(&["type = type.type(type)"]);
    t.parse_statement(&["type type = type"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1707 ParserTest.testTypeParams_mayBeUnused
#[test]
fn test_type_params_may_be_unused() {
    for test_kind in TYPE_PARAM_TEST_KINDS {
        let mut t = ParserTest::new();
        t.set_file_options(allow_type_syntax(true));
        t.parse_type_param_test_case_statement(test_kind, "[T, U]");
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1714 ParserTest.testTypeParams_allowOnlyIdentifiers
#[test]
fn test_type_params_allow_only_identifiers() {
    for test_kind in TYPE_PARAM_TEST_KINDS {
        let mut t = ParserTest::new();
        t.set_file_options(allow_type_syntax(true));
        t.set_fail_fast(false);
        t.parse_type_param_test_case_statement(test_kind, "[1]");
        t.assert_contains_error("syntax error at '1': expected identifier");
        t.events.clear();
        t.parse_type_param_test_case_statement(test_kind, "['two']");
        t.assert_contains_error("syntax error at '\"two\"': expected identifier");
        t.events.clear();
        t.parse_type_param_test_case_statement(test_kind, "[(THREE)]");
        t.assert_contains_error("syntax error at '(': expected identifier");
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1729 ParserTest.testTypeParams_disallowDuplicates
#[test]
fn test_type_params_disallow_duplicates() {
    for test_kind in TYPE_PARAM_TEST_KINDS {
        let mut t = ParserTest::new();
        t.set_file_options(allow_type_syntax(true));
        t.set_fail_fast(false);
        t.parse_type_param_test_case_statement(test_kind, "[T, U, T]");
        t.assert_contains_error("1:14: syntax error at 'T': duplicate type parameter");
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1738 ParserTest.testTypeParams_allowsTrailingCommas
#[test]
fn test_type_params_allows_trailing_commas() {
    for test_kind in TYPE_PARAM_TEST_KINDS {
        let mut t = ParserTest::new();
        t.set_file_options(allow_type_syntax(true));
        t.parse_type_param_test_case_statement(test_kind, "[T, U,]");
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1745 ParserTest.testTypeParams_cannotBeEmptyIfPresent
#[test]
fn test_type_params_cannot_be_empty_if_present() {
    for test_kind in TYPE_PARAM_TEST_KINDS {
        let mut t = ParserTest::new();
        t.set_file_options(allow_type_syntax(true));
        t.set_fail_fast(false);
        t.parse_type_param_test_case_statement(test_kind, "[]");
        t.assert_contains_error("syntax error at ']': expected identifier");
        t.events.clear();
        t.parse_type_param_test_case_statement(test_kind, "[,]");
        t.assert_contains_error("syntax error at ',': expected identifier");
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1757 ParserTest.testEllipsisNotAllowedInValueExpressions
#[test]
fn test_ellipsis_not_allowed_in_value_expressions() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    assert_contains(
        &t.parse_expression_error("print(...)"),
        "ellipsis ('...') is not allowed outside type expressions",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1764 ParserTest.testEllipsisAllowedInTypeExpressionArgumentsOnly
#[test]
fn test_ellipsis_allowed_in_type_expression_arguments_only() {
    let mut t = ParserTest::new();
    t.set_file_options(JavaOptions {
        allow_type_syntax: true,
        tolerate_invalid_type_expressions: false,
        ..JavaOptions::DEFAULT
    });
    t.parse_statement(&["x : tuple[int, ...]"]);
    assert_contains(
        &t.parse_statement_error("x : ..."),
        "syntax error at '...': expected a type",
    );
    assert_contains(
        &t.parse_statement_error("x : int | ..."),
        "syntax error at '...': expected identifier",
    );
    assert_contains(
        &t.parse_statement_error("x : tuple[int | ...]"),
        "syntax error at '...': expected identifier",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1784 ParserTest.testCastExpression_isExpression
#[test]
fn test_cast_expression_is_expression() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.parse_statement(&[
        "cast(list, x) += cast(list[list], (cast(struct, y)).foo())[cast(int, z)]",
    ]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1790 ParserTest.testCast_isKeyword
#[test]
fn test_cast_is_keyword() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    assert_contains(
        &t.parse_expression_error("something.cast(list, x)"),
        "syntax error at 'cast': expected identifier after dot",
    );
    assert_contains(&t.parse_expression_error("(cast)(list, x)"), "expected (");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1806 ParserTest.testCastExpression_goodSyntax
#[test]
fn test_cast_expression_good_syntax() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.parse_expression(&["cast(\n    int,\n    n\n)"]);
    t.parse_expression(&["cast(int, x,)"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1819 ParserTest.testCastExpression_badSyntax
#[test]
fn test_cast_expression_bad_syntax() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    assert_contains(
        &t.parse_expression_error("cast int, x"),
        "syntax error at 'int': expected (",
    );
    assert_contains(
        &t.parse_expression_error("cast(int, x, y)"),
        "syntax error at 'y': expected )",
    );
    assert_contains(
        &t.parse_expression_error("cast(int, x"),
        "syntax error at 'newline': expected )",
    );
    assert_contains(
        &t.parse_expression_error("cast(*args)"),
        "syntax error at '*': expected a type",
    );
    assert_contains(
        &t.parse_expression_error("cast(type=int, value=x"),
        "syntax error at '=': expected ,",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1842 ParserTest.testIsInstanceExpression_isExpression
#[test]
fn test_is_instance_expression_is_expression() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.parse_statement(&["if isinstance(isinstance(y, list), bool): isinstance(z, str)"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1848 ParserTest.testIsInstance_isKeyword
#[test]
fn test_is_instance_is_keyword() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    assert_contains(
        &t.parse_expression_error("something.isinstance(x, list)"),
        "syntax error at 'isinstance': expected identifier after dot",
    );
    assert_contains(
        &t.parse_expression_error("(isinstance)(x, list)"),
        "expected (",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1864 ParserTest.testIsInstanceExpression_goodSyntax
#[test]
fn test_is_instance_expression_good_syntax() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.parse_expression(&["isinstance(\n    x,\n    T | U[V]\n)"]);
    t.parse_expression(&["isinstance(x, tuple,)"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1877 ParserTest.testIsInstanceExpression_badSyntax
#[test]
fn test_is_instance_expression_bad_syntax() {
    let mut t = ParserTest::new();
    t.set_file_options(allow_type_syntax(true));
    t.set_fail_fast(false);
    assert_contains(
        &t.parse_expression_error("isinstance x, int"),
        "syntax error at 'x': expected (",
    );
    assert_contains(
        &t.parse_expression_error("isinstance(x, y, int)"),
        "syntax error at 'int': expected )",
    );
    assert_contains(
        &t.parse_expression_error("isinstance(x, int"),
        "syntax error at 'newline': expected )",
    );
    assert_contains(
        &t.parse_expression_error("isinstance(*args)"),
        "syntax error at '*': expected expression",
    );
    assert_contains(
        &t.parse_expression_error("isinstance(value=x, type=int)"),
        "syntax error at '=': expected ,",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1968 ParserTest.testForLoopBadSyntax
#[test]
fn test_for_loop_bad_syntax() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["[1 for (a, b, c in var]\n"]);
    t.assert_contains_error("syntax error");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1975 ParserTest.testForLoopBadSyntax2
#[test]
fn test_for_loop_bad_syntax2() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["[1 for in var]\n"]);
    t.assert_contains_error("syntax error");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1982 ParserTest.testFunCallBadSyntax
#[test]
fn test_fun_call_bad_syntax() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["f(1,\n"]);
    t.assert_contains_error("syntax error");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1989 ParserTest.testFunCallBadSyntax2
#[test]
fn test_fun_call_bad_syntax2() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["f(1, 5, ,)\n"]);
    t.assert_contains_error("syntax error");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1996 ParserTest.testLoadNoSymbol
#[test]
fn test_load_no_symbol() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["load('//foo/bar:file.bzl')\n"]);
    t.assert_contains_error("expected at least one symbol to load");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2030 ParserTest.testLoadLabelQuoteError
#[test]
fn test_load_label_quote_error() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["load(non_quoted, 'a')\n"]);
    t.assert_contains_error("syntax error");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2037 ParserTest.testLoadSymbolQuoteError
#[test]
fn test_load_symbol_quote_error() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["load('label', non_quoted)\n"]);
    t.assert_contains_error("syntax error");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2044 ParserTest.testLoadDisallowSameLine
#[test]
fn test_load_disallow_same_line() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["load('foo.bzl', 'foo') load('bar.bzl', 'bar')"]);
    t.assert_contains_error("syntax error");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2051 ParserTest.testLoadNotAtTopLevel
#[test]
fn test_load_not_at_top_level() {
    let mut t = ParserTest::new();
    // not a parse error
    t.parse_file(&["if 1: load('', 'x')\n"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2057 ParserTest.testLoadModuleNotStringLiteral
#[test]
fn test_load_module_not_string_literal() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["load(123, 'x')"]);
    t.assert_contains_error("syntax error at '123': expected string literal");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2097 ParserTest.testLoadAliasSyntaxError
#[test]
fn test_load_alias_syntax_error() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["load('//foo:bzl', test1 = )\n"]);
    t.assert_contains_error("syntax error at ')': expected string");

    t.parse_file(&["load(':foo.bzl', test2 = 1)\n"]);
    t.assert_contains_error("syntax error at '1': expected string");

    t.parse_file(&["load(':foo.bzl', test3 = old)\n"]);
    t.assert_contains_error("syntax error at 'old': expected string");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2110 ParserTest.testLoadIsASmallStatement
#[test]
fn test_load_is_a_small_statement() {
    let mut t = ParserTest::new();
    t.parse_file(&["a=1; load('file', 'b'); c=3"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2116 ParserTest.testParseErrorNotComparison
#[test]
fn test_parse_error_not_comparison() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["2 < not 3"]);
    t.assert_contains_error("syntax error at 'not'");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2123 ParserTest.testNotWithArithmeticOperatorsBadSyntax
#[test]
fn test_not_with_arithmetic_operators_bad_syntax() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["0 + not 0"]);
    t.assert_contains_error("syntax error at 'not'");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2130 ParserTest.testElseWithoutIf
#[test]
fn test_else_without_if() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&[
        "def func(a):",
        // no if
        "  else: return a",
    ]);
    t.assert_contains_error("syntax error at 'else': expected expression");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2140 ParserTest.testForElse
#[test]
fn test_for_else() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&[
        "def func(a):",
        "  for i in range(a):",
        "    print(i)",
        "  else: return a",
    ]);
    t.assert_contains_error("syntax error at 'else': expected expression");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2151 ParserTest.testTryStatementInBuild
#[test]
fn test_try_statement_in_build() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["try: pass"]);
    t.assert_contains_error("'try' not supported, all exceptions are fatal");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2158 ParserTest.testClassDefinitionInBuild
#[test]
fn test_class_definition_in_build() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["class test(object): pass"]);
    t.assert_contains_error("keyword 'class' not supported");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2165 ParserTest.testClassDefinitionInStarlark
#[test]
fn test_class_definition_in_starlark() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["class test(object): pass"]);
    t.assert_contains_error("keyword 'class' not supported");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2187 ParserTest.testConditionalExpressions
#[test]
fn test_conditional_expressions() {
    let t = ParserTest::new();
    assert_contains(
        &t.parse_expression_error("1 if 2"),
        "missing else clause in conditional expression or semicolon before if",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2193 ParserTest.testPythonGeneratorsAreNotSupported
#[test]
fn test_python_generators_are_not_supported() {
    let mut t = ParserTest::new();
    t.set_fail_fast(false);
    t.parse_file(&["y = (expr for vars in expr)"]);
    t.assert_contains_error(
        "syntax error at 'for': Starlark does not support Python-style generator expressions",
    );

    t.events.clear();
    t.parse_file(&["f(expr for vars in expr)"]);
    t.assert_contains_error(
        "syntax error at 'for': Starlark does not support Python-style generator expressions",
    );
}
