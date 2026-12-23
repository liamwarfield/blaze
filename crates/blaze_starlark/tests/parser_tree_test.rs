//! Tests of the Java-style Starlark parser's syntax tree, printer and internal errors,
//! `blaze_starlark::syntax::java::parser`.
//!
//! Java: src/test/java/net/starlark/java/syntax/ParserTest.java, the methods not in
//! `parser_test.rs` (that file has the 69 that check only errors or that a text parses). This
//! file is being filled in steps; it holds the two stack overflow tests, a blaze-only check of
//! the parser's stack budget, the two statement printing tests, the first batch of tree tests,
//! the comment tests, the first batch of position tests, the third batch of tree tests and the
//! doc comment and type syntax tests.

use blaze_starlark::error::SyntaxError;
use blaze_starlark::syntax::java::FileLocations;
use blaze_starlark::syntax::java::JavaOptions;
use blaze_starlark::syntax::java::ast::Argument;
use blaze_starlark::syntax::java::ast::Clause;
use blaze_starlark::syntax::java::ast::Expr;
use blaze_starlark::syntax::java::ast::Parameter;
use blaze_starlark::syntax::java::ast::Stmt;
use blaze_starlark::syntax::java::ast::dict_entry_end;
use blaze_starlark::syntax::java::ast::dict_entry_start;
use blaze_starlark::syntax::java::ast::expr_to_string;
use blaze_starlark::syntax::java::ast::stmt_to_string;
use blaze_starlark::syntax::java::lexer::TokenKind;
use blaze_starlark::syntax::java::parse_expression;
use blaze_starlark::syntax::java::parse_expression_node;
use blaze_starlark::syntax::java::parse_file;
use blaze_starlark::syntax::java::parse_type_expression_node;
use std::sync::Arc;

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:709 LexerTest.assertContainsError
fn assert_contains_error<'e>(errors: &'e [SyntaxError], substr: &str) -> &'e SyntaxError {
    if let Some(error) = errors.iter().find(|e| e.to_string().contains(substr)) {
        return error;
    }
    if errors.is_empty() {
        panic!("no errors, want '{substr}'");
    }
    let texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
    panic!(
        "error '{substr}' not found, but got these:\n{}",
        texts.join("\n")
    );
}

fn assert_contains(got: &str, want: &str) {
    assert!(got.contains(want), "{got:?} does not contain {want:?}");
}

/// 5,000 `{` in a file named `foo.star`.
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2225 ParserTest.veryDeepExpression
fn very_deep_expression() -> String {
    "{".repeat(5000)
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2206 ParserTest.testParseFileStackOverflow
#[test]
fn test_parse_file_stack_overflow() {
    let file = parse_file("foo.star", &very_deep_expression(), JavaOptions::DEFAULT);
    let ex = assert_contains_error(&file.errors, "internal error: stack overflow");
    // Java also asserts `contains("parseDictEntry")`, a frame of the JVM stack trace that Java
    // appends to the message; the port has no stack trace to append.
    assert_contains(&ex.message, "Please report the bug");
    assert_contains(&ex.message, "include the text of foo.star");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2215 ParserTest.testParseExpressionStackOverflow
#[test]
fn test_parse_expression_stack_overflow() {
    // Java: assertThrows(SyntaxError.Exception.class, ...): the errors are not empty.
    let errors = parse_expression("foo.star", &very_deep_expression(), JavaOptions::DEFAULT);
    let err = assert_contains_error(&errors, "internal error: stack overflow");
    // Java also asserts `contains("parseDictEntry")`, a frame of the JVM stack trace that Java
    // appends to the message; the port has no stack trace to append.
    assert_contains(&err.message, "while parsing Starlark expression <<{{{{");
    assert_contains(&err.message, "Please report the bug");
}

/// Blaze-only: on an evaluation thread (`blaze_starlark::eval::run_on_evaluation_thread`, the
/// stack Skyframe's threads have), every nesting that Java's parser takes in its warm state on a
/// 1 MiB stack parses without the stack overflow error, and Java's 5,000 `{` still gets it. The
/// depths are the largest of file and expression parses on the oracle's JDK with Bazel's jar
/// (`debugger-fix/sd1/depth.txt`, warm); Parser.java:278 and :1371 catch the overflow.
#[test]
fn blaze_only_java_warm_depths_parse_on_an_evaluation_thread() {
    let shapes: [(&str, String); 9] = [
        ("lbrace", "{".repeat(1175)),
        ("list", "[".repeat(1402) + &"]".repeat(1402)),
        ("paren", "(".repeat(1635) + "1" + &")".repeat(1635)),
        ("minus", "-".repeat(9808) + "1"),
        ("not", "not ".repeat(19617) + "x"),
        ("dict", "{1: ".repeat(1176) + "1" + &"}".repeat(1176)),
        ("call", "f(".repeat(1201) + &")".repeat(1201)),
        ("lambda", "lambda: ".repeat(16815) + "1"),
        ("cond", "1 if x else ".repeat(16812) + "1"),
    ];
    blaze_starlark::eval::run_on_evaluation_thread(move || {
        for (name, src) in &shapes {
            let file = parse_file("foo.star", src, JavaOptions::DEFAULT);
            let expr = parse_expression("foo.star", src, JavaOptions::DEFAULT);
            for (kind, errors) in [("file", &file.errors), ("expr", &expr)] {
                assert!(
                    !errors
                        .iter()
                        .any(|e| e.to_string().contains("internal error: stack overflow")),
                    "{name} {kind}: stack overflow error at Java's warm depth"
                );
            }
        }
        let file = parse_file("foo.star", &very_deep_expression(), JavaOptions::DEFAULT);
        assert_contains_error(&file.errors, "internal error: stack overflow");
        let expr = parse_expression("foo.star", &very_deep_expression(), JavaOptions::DEFAULT);
        assert_contains_error(&expr, "internal error: stack overflow");
    });
}

/// The statements of a file that must parse without errors, printed as Java prints an
/// `ImmutableList<Statement>` (`[a, b]`, each by its `toString`).
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:119 ParserTest.parseStatements
fn parse_statements_to_string(source: &str) -> String {
    let file = parse_file("", source, JavaOptions::DEFAULT);
    let errors: Vec<String> = file.errors.iter().map(ToString::to_string).collect();
    assert!(errors.is_empty(), "syntax errors: {errors:?}");
    let items: Vec<String> = file.statements.iter().map(stmt_to_string).collect();
    format!("[{}]", items.join(", "))
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:496 ParserTest.testAugmentedAssign
#[test]
fn test_augmented_assign() {
    assert_eq!(parse_statements_to_string("x += 1"), "[x += 1\n]");
    assert_eq!(parse_statements_to_string("x -= 1"), "[x -= 1\n]");
    assert_eq!(parse_statements_to_string("x *= 1"), "[x *= 1\n]");
    assert_eq!(parse_statements_to_string("x /= 1"), "[x /= 1\n]");
    assert_eq!(parse_statements_to_string("x %= 1"), "[x %= 1\n]");
    assert_eq!(parse_statements_to_string("x |= 1"), "[x |= 1\n]");
    assert_eq!(parse_statements_to_string("x &= 1"), "[x &= 1\n]");
    assert_eq!(parse_statements_to_string("x <<= 1"), "[x <<= 1\n]");
    assert_eq!(parse_statements_to_string("x >>= 1"), "[x >>= 1\n]");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:593 ParserTest.testPrettyPrintFunctions
#[test]
fn test_pretty_print_functions() {
    assert_eq!(parse_statements_to_string("x[1:3]"), "[x[1:3]\n]");
    assert_eq!(parse_statements_to_string("x[1:3:1]"), "[x[1:3:1]\n]");
    assert_eq!(parse_statements_to_string("x[1:3:2]"), "[x[1:3:2]\n]");
    assert_eq!(parse_statements_to_string("x[1::2]"), "[x[1::2]\n]");
    assert_eq!(parse_statements_to_string("x[1:]"), "[x[1:]\n]");
    assert_eq!(parse_statements_to_string("str[42]"), "[str[42]\n]");
    assert_eq!(
        parse_statements_to_string("ctx.actions.declare_file('hello')"),
        "[ctx.actions.declare_file(\"hello\")\n]"
    );
    assert_eq!(
        parse_statements_to_string("new_file(\"hello\")"),
        "[new_file(\"hello\")\n]"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:53 ParserTest.parseExpression
fn parse_expr(source: &str) -> Expr {
    match parse_expression_node("", source, JavaOptions::DEFAULT) {
        Ok(e) => e,
        Err(errors) => {
            let texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
            panic!("syntax errors in {source:?}: {texts:?}")
        }
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:60 ParserTest.parseExpressionError
fn parse_expression_error(source: &str) -> String {
    match parse_expression_node("", source, JavaOptions::DEFAULT) {
        Ok(_) => panic!("parseExpressionError() succeeded unexpectedly: {source}"),
        Err(errors) => errors[0].to_string(),
    }
}

/// Java `((IntLiteral) e).getValue()`.
fn int_value(e: &Expr) -> i64 {
    match e {
        Expr::Int { value, .. } => value.parse().unwrap(),
        other => panic!("not an IntLiteral: {other:?}"),
    }
}

/// Java `((Identifier) e).getName()`.
fn ident_name(e: &Expr) -> &str {
    match e {
        Expr::Ident(id) => &id.name,
        other => panic!("not an Identifier: {other:?}"),
    }
}

/// Java `Argument.getName`: the keyword's name, null for the other kinds.
fn arg_name(a: &Argument) -> Option<&str> {
    match a {
        Argument::Keyword(id, _) => Some(&id.name),
        _ => None,
    }
}

/// Java `CallExpression.getNumPositionalArguments`.
fn num_positional(args: &[Argument]) -> usize {
    args.iter()
        .filter(|a| matches!(a, Argument::Positional(_)))
        .count()
}

/// Java `(BinaryOperatorExpression) e`, then `getOperator()`.
fn binary_op(e: &Expr) -> TokenKind {
    match e {
        Expr::Binary { op, .. } => *op,
        other => panic!("not a BinaryOperatorExpression: {other:?}"),
    }
}

/// Java `(CallExpression) e`: its function and arguments.
fn call(e: Expr) -> (Expr, Vec<Argument>) {
    match e {
        Expr::Call { func, args, .. } => (*func, args),
        other => panic!("not a CallExpression: {other:?}"),
    }
}

/// Java `((DotExpression) e).getField().getName()`.
fn dot_field(e: &Expr) -> &str {
    match e {
        Expr::Dot { field, .. } => &field.name,
        other => panic!("not a DotExpression: {other:?}"),
    }
}

/// Java `(ListExpression) e`: `isTuple()` and `getElements()`.
fn list(e: &Expr) -> (bool, &[Expr]) {
    match e {
        Expr::List {
            is_tuple, elems, ..
        } => (*is_tuple, elems),
        other => panic!("not a ListExpression: {other:?}"),
    }
}

/// Java `(SliceExpression) e`: `getStart()`, `getStop()`, `getStep()`.
fn slice(e: &Expr) -> (Option<&Expr>, Option<&Expr>, Option<&Expr>) {
    match e {
        Expr::Slice {
            start, stop, step, ..
        } => (start.as_deref(), stop.as_deref(), step.as_deref()),
        other => panic!("not a SliceExpression: {other:?}"),
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:163 ParserTest.testPrecedence1
#[test]
fn test_precedence1() {
    let e = parse_expr("'%sx' % 'foo' + 'bar'");
    assert_eq!(binary_op(&e), TokenKind::Plus);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:171 ParserTest.testPrecedence2
#[test]
fn test_precedence2() {
    let e = parse_expr("('%sx' % 'foo') + 'bar'");
    assert_eq!(binary_op(&e), TokenKind::Plus);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:178 ParserTest.testPrecedence3
#[test]
fn test_precedence3() {
    let e = parse_expr("'%sx' % ('foo' + 'bar')");
    assert_eq!(binary_op(&e), TokenKind::Percent);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:185 ParserTest.testPrecedence4
#[test]
fn test_precedence4() {
    let e = parse_expr("1 + - (2 - 3)");
    assert_eq!(binary_op(&e), TokenKind::Plus);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:192 ParserTest.testPrecedence5
#[test]
fn test_precedence5() {
    let e = parse_expr("2 * x | y + 1");
    assert_eq!(binary_op(&e), TokenKind::Pipe);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:232 ParserTest.testFuncallExpr
#[test]
fn test_funcall_expr() {
    let (function, args) = call(parse_expr("foo[0](1, 2, bar=wiz)"));

    let Expr::Index { obj, key, .. } = &function else {
        panic!("not an IndexExpression: {function:?}");
    };
    assert_eq!(ident_name(obj), "foo");
    assert_eq!(int_value(key), 0);

    assert_eq!(args.len(), 3);
    assert_eq!(num_positional(&args), 2);

    assert_eq!(int_value(args[0].value()), 1);
    assert_eq!(int_value(args[1].value()), 2);

    assert_eq!(arg_name(&args[2]), Some("bar"));
    assert_eq!(ident_name(args[2].value()), "wiz");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:257 ParserTest.testMethCallExpr
#[test]
fn test_meth_call_expr() {
    let (function, args) = call(parse_expr("foo.foo(1, 2, bar=wiz)"));

    assert_eq!(dot_field(&function), "foo");

    assert_eq!(args.len(), 3);
    assert_eq!(num_positional(&args), 2);

    assert_eq!(int_value(args[0].value()), 1);
    assert_eq!(int_value(args[1].value()), 2);

    assert_eq!(arg_name(&args[2]), Some("bar"));
    assert_eq!(ident_name(args[2].value()), "wiz");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:279 ParserTest.testChainedMethCallExpr
#[test]
fn test_chained_meth_call_expr() {
    let (function, args) = call(parse_expr("foo.replace().split(1)"));

    assert_eq!(dot_field(&function), "split");

    assert_eq!(args.len(), 1);
    assert_eq!(num_positional(&args), 1);

    assert_eq!(int_value(args[0].value()), 1);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:293 ParserTest.testPropRefExpr
#[test]
fn test_prop_ref_expr() {
    let e = parse_expr("foo.foo");
    assert_eq!(dot_field(&e), "foo");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:301 ParserTest.testStringMethExpr
#[test]
fn test_string_meth_expr() {
    let (function, args) = call(parse_expr("'foo'.foo()"));

    assert_eq!(dot_field(&function), "foo");

    assert!(args.is_empty());
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:311 ParserTest.testStringLiteralOptimizationValue
#[test]
fn test_string_literal_optimization_value() {
    let l = parse_expr("'abc' + 'def'");
    let Expr::Str { value, .. } = &l else {
        panic!("not a StringLiteral: {l:?}");
    };
    assert_eq!(&**value, "abcdef");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:317 ParserTest.testStringLiteralOptimizationToString
#[test]
fn test_string_literal_optimization_to_string() {
    let l = parse_expr("'abc' + 'def'");
    assert!(matches!(l, Expr::Str { .. }), "not a StringLiteral: {l:?}");
    assert_eq!(expr_to_string(&l), "\"abcdef\"");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:345 ParserTest.testSubstring
#[test]
fn test_substring() {
    let s = parse_expr("'FOO.CC'[:].lower()[1:]");
    assert_eq!(int_value(slice(&s).0.unwrap()), 1);

    let (function, args) = call(parse_expr("'FOO.CC'.lower()[1:].startswith('oo')"));
    assert_eq!(dot_field(&function), "startswith");
    assert_eq!(args.len(), 1);

    let s = parse_expr("'FOO.CC'[1:][:2]");
    assert_eq!(int_value(slice(&s).1.unwrap()), 2);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:782 ParserTest.testListExpressions1
#[test]
fn test_list_expressions1() {
    let e = parse_expr("[0,1,2]");
    let (is_tuple, elems) = list(&e);
    assert!(!is_tuple);
    assert_eq!(elems.len(), 3);
    for (i, elem) in elems.iter().enumerate() {
        assert_eq!(int_value(elem), i as i64);
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:793 ParserTest.testTupleLiterals2
#[test]
fn test_tuple_literals2() {
    let e = parse_expr("(0,1,2)");
    let (is_tuple, elems) = list(&e);
    assert!(is_tuple);
    assert_eq!(elems.len(), 3);
    for (i, elem) in elems.iter().enumerate() {
        assert_eq!(int_value(elem), i as i64);
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:804 ParserTest.testTupleWithoutParens
#[test]
fn test_tuple_without_parens() {
    let e = parse_expr("0, 1, 2");
    let (is_tuple, elems) = list(&e);
    assert!(is_tuple);
    assert_eq!(elems.len(), 3);
    for (i, elem) in elems.iter().enumerate() {
        assert_eq!(int_value(elem), i as i64);
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:815 ParserTest.testTupleWithTrailingComma
#[test]
fn test_tuple_with_trailing_comma() {
    // Java requires parens here, unlike Python.
    assert_contains(&parse_expression_error("0, 1, 2, 3,"), "Trailing comma");
    assert_contains(&parse_expression_error("1 + 2,"), "Trailing comma");

    let e = parse_expr("(0, 1, 2, 3,)");
    let (is_tuple, elems) = list(&e);
    assert!(is_tuple);
    assert_eq!(elems.len(), 4);
    for (i, elem) in elems.iter().enumerate() {
        assert_eq!(int_value(elem), i as i64);
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:830 ParserTest.testTupleLiterals3
#[test]
fn test_tuple_literals3() {
    let e = parse_expr("()");
    let (is_tuple, elems) = list(&e);
    assert!(is_tuple);
    assert!(elems.is_empty());
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:837 ParserTest.testTupleLiterals4
#[test]
fn test_tuple_literals4() {
    let e = parse_expr("(42,)");
    let (is_tuple, elems) = list(&e);
    assert!(is_tuple);
    assert_eq!(elems.len(), 1);
    assert_eq!(int_value(&elems[0]), 42);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:845 ParserTest.testTupleLiterals5
#[test]
fn test_tuple_literals5() {
    // Not a tuple.
    let e = parse_expr("(42)");
    assert_eq!(int_value(&e), 42);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:851 ParserTest.testListExpressions6
#[test]
fn test_list_expressions6() {
    let e = parse_expr("[]");
    let (is_tuple, elems) = list(&e);
    assert!(!is_tuple);
    assert!(elems.is_empty());
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:858 ParserTest.testListExpressions7
#[test]
fn test_list_expressions7() {
    let e = parse_expr("[42,]");
    let (is_tuple, elems) = list(&e);
    assert!(!is_tuple);
    assert_eq!(elems.len(), 1);
    assert_eq!(int_value(&elems[0]), 42);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:866 ParserTest.testListExpressions8
#[test]
fn test_list_expressions8() {
    // A singleton.
    let e = parse_expr("[42]");
    let (is_tuple, elems) = list(&e);
    assert!(!is_tuple);
    assert_eq!(elems.len(), 1);
    assert_eq!(int_value(&elems[0]), 42);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:911 ParserTest.testListExpressions9
#[test]
fn test_list_expressions9() {
    let e = parse_expr("[ abi + opt_level + '/include' ]");
    let (is_tuple, elems) = list(&e);
    assert!(!is_tuple);
    assert_eq!(elems.len(), 1);
}

/// The values of every string literal in `e`, for test_strings_are_deduped (Java's
/// `NodeVisitor.visit(StringLiteral)` over the file); the file holds only identifiers, list
/// literals and string literals.
fn collect_string_literal_values(e: &Expr, out: &mut Vec<Arc<str>>) {
    match e {
        Expr::Str { value, .. } => out.push(value.clone()),
        Expr::List { elems, .. } => elems
            .iter()
            .for_each(|e| collect_string_literal_values(e, out)),
        Expr::Ident(_) => {}
        other => panic!("unexpected node in the test file: {other:?}"),
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2172 ParserTest.testStringsAreDeduped
#[test]
fn test_strings_are_deduped() {
    let file = parse_file(
        "",
        "L1 = ['cat', 'dog', 'fish']\nL2 = ['dog', 'fish', 'cat']",
        JavaOptions::DEFAULT,
    );
    assert!(file.errors.is_empty());
    let mut values = Vec::new();
    for s in &file.statements {
        match s {
            Stmt::Assign { lhs, rhs, .. } => {
                collect_string_literal_values(lhs, &mut values);
                collect_string_literal_values(rhs, &mut values);
            }
            other => panic!("unexpected statement in the test file: {other:?}"),
        }
    }
    assert_eq!(values.len(), 6);
    // Java's identity hash set: one entry per distinct string instance.
    let mut unique_string_instances: Vec<Arc<str>> = Vec::new();
    for v in values {
        if !unique_string_instances.iter().any(|u| Arc::ptr_eq(u, &v)) {
            unique_string_instances.push(v);
        }
    }
    let mut texts: Vec<&str> = unique_string_instances.iter().map(|s| &**s).collect();
    texts.sort_unstable();
    assert_eq!(texts, ["cat", "dog", "fish"]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1054 ParserTest.testParseBuildFileWithComments
#[test]
fn test_parse_build_file_with_comments() {
    let result = parse_file(
        "",
        &[
            "# Test BUILD file",
            "# with multi-line comment",
            "",
            "genrule(name = 'foo',",
            "   srcs = ['input.csv'],",
            "   outs = [ 'result.txt',",
            "           'result.log'],",
            "   cmd = 'touch result.txt result.log')",
        ]
        .join("\n"),
        JavaOptions::DEFAULT,
    );
    assert!(result.errors.is_empty());
    assert_eq!(result.statements.len(), 1);
    assert_eq!(result.comments.len(), 2);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1070 ParserTest.testParseBuildFileWithManyComments
#[test]
fn test_parse_build_file_with_many_comments() {
    let result = parse_file(
        "",
        &[
            "# 1",
            "# 2",
            "",
            "# 4 ",
            "# 5",
            // Line 6: an empty comment, for syntax highlighting.
            "#",
            "# 7 ",
            "# 8",
            "genrule(name = 'foo',",
            "   srcs = ['input.csv'],",
            "   # 11",
            "   outs = [ 'result.txt',",
            "           'result.log'], # 13",
            "   cmd = 'touch result.txt result.log')",
            "# 15",
        ]
        .join("\n"),
        JavaOptions::DEFAULT,
    );
    assert!(result.errors.is_empty());
    // A single genrule.
    assert_eq!(result.statements.len(), 1);
    let mut comment_lines = String::new();
    for comment in &result.comments {
        // Each comment starts and ends on one line.
        let start = result.locs.location(comment.get_start_offset());
        let end = result.locs.location(comment.get_end_offset());
        assert_eq!(end.line, start.line, "{} ends on {}", start.line, end.line);
        comment_lines.push_str(&format!("({},{}) ", start.line, start.column));
    }
    // One per '#'.
    assert_eq!(result.comments.len(), 10, "Found: {comment_lines}");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1108 ParserTest.testCommentNodes_doNotContainTerminatingNewline
#[test]
fn test_comment_nodes_do_not_contain_terminating_newline() {
    let source = "# Ordinary comment 1\n\
                  a = 1  #: Trailing doc comment 2\n\
                  #: Doc comment 3\n\
                  #: Doc comment continued 4\n\
                  b = 2  # Ordinary trailing comment 5\n\
                  # Comment ending with EOF 6";
    let result = parse_file("", source, JavaOptions::DEFAULT);
    assert!(result.errors.is_empty());
    assert_eq!(result.comments.len(), 6);
    let chars: Vec<char> = source.chars().collect();
    let last = result.comments.len() - 1;
    for (i, comment) in result.comments.iter().enumerate() {
        assert!(!comment.get_text().contains('\n'));
        if i != last {
            assert_eq!(chars[comment.get_end_offset()], '\n');
        }
    }
    assert_eq!(result.comments[last].get_end_offset(), chars.len());
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1131 ParserTest.testComments_inMultilineExpressionWithSyntaxError
#[test]
fn test_comments_in_multiline_expression_with_syntax_error() {
    // Java: setFailFast(false); the errors are collected.
    let result = parse_file(
        "",
        "x = (1 + *  # Ordinary comment\n\
         # Ordinary comment\n\
         2)\n\
         \n\
         y = (1 + *  #: Doc comment\n\
         #: Doc comment\n\
         2)\n",
        JavaOptions::DEFAULT,
    );
    assert_eq!(result.comments.len(), 4);
    assert_contains_error(
        &result.errors,
        ":1:10: syntax error at '*': expected expression",
    );
    assert_contains_error(
        &result.errors,
        ":5:10: syntax error at '*': expected expression",
    );
}

/// Java `text.substring(node.getStartOffset(), node.getEndOffset())`, offsets in chars.
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:123 ParserTest.getText
fn get_text(text: &str, start: usize, end: usize) -> String {
    text.chars().skip(start).take(end - start).collect()
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:127 ParserTest.assertLocation
fn assert_location(start: usize, end: usize, actual_start: usize, actual_end: usize) {
    if actual_start != start || actual_end != end {
        panic!("Expected location = [{start}, {end}), found [{actual_start}, {actual_end})");
    }
}

/// The file of a source that must parse without errors (Java's fail-fast `parseFile`).
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:100 ParserTest.parseFile
fn parse_file_ok(source: &str) -> blaze_starlark::syntax::java::ParsedFile {
    let file = parse_file("", source, JavaOptions::DEFAULT);
    let errors: Vec<String> = file.errors.iter().map(ToString::to_string).collect();
    assert!(errors.is_empty(), "syntax errors: {errors:?}");
    file
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:119 ParserTest.parseStatements
fn parse_statements(source: &str) -> Vec<Stmt> {
    parse_file_ok(source).statements
}

/// The sole statement of the file.
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:114 ParserTest.parseStatement
fn parse_statement(source: &str) -> Stmt {
    let mut statements = parse_statements(source);
    assert_eq!(statements.len(), 1, "not a sole statement: {statements:?}");
    statements.remove(0)
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:735 ParserTest.assertStatementLocationCorrect
fn assert_statement_location_correct(stmt_str: &str) {
    let stmt = parse_statement(stmt_str);
    assert_eq!(get_text(stmt_str, stmt.start(), stmt.end()), stmt_str);
    // Once more with another token at the end (a newline), which broke the location before.
    let stmt = parse_statement(&format!("{stmt_str}\n"));
    assert_eq!(get_text(stmt_str, stmt.start(), stmt.end()), stmt_str);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:743 ParserTest.assertExpressionLocationCorrect
fn assert_expression_location_correct(expr_str: &str) {
    let expr = parse_expr(expr_str);
    assert_eq!(get_text(expr_str, expr.start(), expr.end()), expr_str);
    // Once more with another token at the end (a newline), which broke the location before.
    let expr = parse_expr(&format!("{expr_str}\n"));
    assert_eq!(get_text(expr_str, expr.start(), expr.end()), expr_str);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:219 ParserTest.testUnaryMinusExpr
#[test]
fn test_unary_minus_expr() {
    let e = parse_expr("-5");
    let e2 = parse_expr("- 5");

    let Expr::Unary { x, .. } = &e else {
        panic!("not a UnaryOperatorExpression: {e:?}");
    };
    assert_eq!(int_value(x), 5);
    let Expr::Unary { x: x2, .. } = &e2 else {
        panic!("not a UnaryOperatorExpression: {e2:?}");
    };
    assert_eq!(int_value(x2), 5);
    assert_location(0, 2, e.start(), e.end());
    assert_location(0, 3, e2.start(), e2.end());
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:323 ParserTest.testStringLiteralOptimizationLocation
#[test]
fn test_string_literal_optimization_location() {
    let l = parse_expr("'abc' + 'def'");
    assert!(matches!(l, Expr::Str { .. }), "not a StringLiteral: {l:?}");
    assert_eq!(l.start(), 0);
    assert_eq!(l.end(), 13);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:330 ParserTest.testStringLiteralOptimizationDifferentQuote
#[test]
fn test_string_literal_optimization_different_quote() {
    let l = parse_expr("'abc' + \"def\"");
    assert!(matches!(l, Expr::Str { .. }), "not a StringLiteral: {l:?}");
    assert_eq!(l.start(), 0);
    assert_eq!(l.end(), 13);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:337 ParserTest.testIndex
#[test]
fn test_index() {
    let e = parse_expr("a[i]");
    let Expr::Index { obj, key, .. } = &e else {
        panic!("not an IndexExpression: {e:?}");
    };
    assert_eq!(expr_to_string(obj), "a");
    assert_eq!(expr_to_string(key), "i");
    assert_location(0, 4, e.start(), e.end());
}

/// Compares the slice's start, stop and step, each by its `toString` ("" when absent).
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:376 ParserTest.evalSlice
fn eval_slice(statement: &str, expected: [&str; 3]) {
    let e = parse_expr(statement);
    let (start, stop, step) = slice(&e);
    let text = |x: Option<&Expr>| x.map_or_else(String::new, expr_to_string);
    assert_eq!(text(start), expected[0]);
    assert_eq!(text(stop), expected[1]);
    assert_eq!(text(step), expected[2]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:359 ParserTest.testSlice
#[test]
fn test_slice() {
    eval_slice("'0123'[:]", ["", "", ""]);
    eval_slice("'0123'[1:]", ["1", "", ""]);
    eval_slice("'0123'[:3]", ["", "3", ""]);
    eval_slice("'0123'[::]", ["", "", ""]);
    eval_slice("'0123'[1::]", ["1", "", ""]);
    eval_slice("'0123'[:3:]", ["", "3", ""]);
    eval_slice("'0123'[::-1]", ["", "", "-1"]);
    eval_slice("'0123'[1:3:]", ["1", "3", ""]);
    eval_slice("'0123'[1::-1]", ["1", "", "-1"]);
    eval_slice("'0123'[:3:-1]", ["", "3", "-1"]);
    eval_slice("'0123'[1:3:-1]", ["1", "3", "-1"]);

    let slice = parse_expr("'0123'[1:3:-1]");
    assert_location(0, 14, slice.start(), slice.end());
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:390 ParserTest.testErrorRecovery
#[test]
fn test_error_recovery() {
    // Java: setFailFast(false). parseFile, not parseExpression: the latter is all-or-nothing.
    let src = "f(1, [x for foo foo foo foo], 3)";
    let file = parse_file("", src, JavaOptions::DEFAULT);
    assert_eq!(file.statements.len(), 1);
    let Stmt::Expr(e) = &file.statements[0] else {
        panic!("not an ExpressionStatement: {:?}", file.statements[0]);
    };
    let (function, args) = call(e.clone());

    assert_contains_error(&file.errors, "syntax error at 'foo'");

    // The arguments are (1, '[x for foo foo foo foo]', 3); the second, errant one is an
    // Identifier.
    assert_eq!(ident_name(&function), "f");

    assert_eq!(args.len(), 3);
    assert_eq!(num_positional(&args), 3);

    assert_eq!(int_value(args[0].value()), 1);

    let arg1val = args[1].value();
    assert_eq!(ident_name(arg1val), "[x for foo foo foo foo]");

    assert_location(5, 28, arg1val.start(), arg1val.end());
    assert_eq!(get_text(src, 5, 28), "[x for foo foo foo foo]");
    assert_eq!(file.locs.location(arg1val.end()).column, 29);

    assert_eq!(int_value(args[2].value()), 3);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:437 ParserTest.testPrimaryLocation
#[test]
fn test_primary_location() {
    let expr = "f(1 + 2)";
    let call_expr = parse_expr(expr);
    let Expr::Call { args, .. } = &call_expr else {
        panic!("not a CallExpression: {call_expr:?}");
    };
    let chars: Vec<char> = expr.chars().collect();
    let locs = FileLocations::new("", &chars);
    let arg_end = locs.location(args[0].end());
    let call_end = locs.location(call_expr.end());
    // Java's Location.compareTo orders by file, line, then column.
    assert!(
        (arg_end.line, arg_end.column) < (call_end.line, call_end.column),
        "{arg_end} is not before {call_end}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:445 ParserTest.testAssignLocation
#[test]
fn test_assign_location() {
    let statements = parse_statements("a = b;c = d\n");
    assert_eq!(statements[0].end(), 5);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:607 ParserTest.testEndLineAndColumnIsExclusive
#[test]
fn test_end_line_and_column_is_exclusive() {
    // Java's end locations were inclusive for a while (CL 170723732); they are half-open now.
    let file = parse_file_ok("a = b");
    let Stmt::Assign { lhs, .. } = &file.statements[0] else {
        panic!("not an AssignmentStatement: {:?}", file.statements[0]);
    };
    assert_eq!(file.locs.location(lhs.end()).to_string(), ":1:2");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:615 ParserTest.testFuncallLocation
#[test]
fn test_funcall_location() {
    let statements = parse_statements("a(b);c = d\n");
    assert_eq!(statements[0].end(), 4);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:622 ParserTest.testListPositions
#[test]
fn test_list_positions() {
    let expr = "[0,f(1),2]";
    assert_expression_location_correct(expr);
    let e = parse_expr(expr);
    let (_, elems) = list(&e);
    let text = |e: &Expr| get_text(expr, e.start(), e.end());
    assert_eq!(text(&elems[0]), "0");
    assert_eq!(text(&elems[1]), "f(1)");
    assert_eq!(text(&elems[2]), "2");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:632 ParserTest.testDictPositions
#[test]
fn test_dict_positions() {
    let expr = "{1:2,2:f(1),3:4}";
    assert_expression_location_correct(expr);
    let e = parse_expr(expr);
    let Expr::Dict { entries, .. } = &e else {
        panic!("not a DictExpression: {e:?}");
    };
    let text =
        |entry: &(Expr, Expr)| get_text(expr, dict_entry_start(entry), dict_entry_end(entry));
    assert_eq!(text(&entries[0]), "1:2");
    assert_eq!(text(&entries[1]), "2:f(1)");
    assert_eq!(text(&entries[2]), "3:4");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:642 ParserTest.testArgumentPositions
#[test]
fn test_argument_positions() {
    let expr = "f(0,g(1,2),2)";
    assert_expression_location_correct(expr);
    let (_, args) = call(parse_expr(expr));
    let text = |a: &Argument| get_text(expr, a.value().start(), a.value().end());
    assert_eq!(text(&args[0]), "0");
    assert_eq!(text(&args[1]), "g(1,2)");
    assert_eq!(text(&args[2]), "2");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:652 ParserTest.testSuffixPosition
#[test]
fn test_suffix_position() {
    assert_expression_location_correct("'a'.len");
    assert_expression_location_correct("'a'[0]");
    assert_expression_location_correct("'a'[0:1]");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:659 ParserTest.testTuplePosition
#[test]
fn test_tuple_position() {
    let for_vars_text = |input: &str| {
        let stmt = parse_statement(input);
        let Stmt::For { vars, .. } = &stmt else {
            panic!("not a ForStatement: {stmt:?}");
        };
        get_text(input, vars.start(), vars.end())
    };
    assert_eq!(for_vars_text("for a,b in []: pass"), "a,b");
    assert_eq!(for_vars_text("for (a,b) in []: pass"), "(a,b)");

    assert_expression_location_correct("a, b");
    assert_expression_location_correct("(a, b)");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:673 ParserTest.testComprehensionPosition
#[test]
fn test_comprehension_position() {
    assert_expression_location_correct("[[] for x in []]");
    assert_expression_location_correct("{1: [] for x in []}");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:679 ParserTest.testUnaryOperationPosition
#[test]
fn test_unary_operation_position() {
    assert_expression_location_correct("not True");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:684 ParserTest.testLoadStatementPosition
#[test]
fn test_load_statement_position() {
    let input = "load(':foo.bzl', 'bar')";
    let stmt = parse_statement(input);
    assert!(
        matches!(stmt, Stmt::Load { .. }),
        "not a LoadStatement: {stmt:?}"
    );
    assert_eq!(get_text(input, stmt.start(), stmt.end()), input);
    // Once more with another token at the end (a newline), which broke the location before.
    let stmt = parse_statement(&format!("{input}\n"));
    assert_eq!(get_text(input, stmt.start(), stmt.end()), input);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:694 ParserTest.testElif
#[test]
fn test_elif() {
    let sole_else_if = |source: &str| {
        let if_a = parse_statement(source);
        let Stmt::If { els: Some(els), .. } = if_a else {
            panic!("not an IfStatement with an else block: {if_a:?}");
        };
        assert_eq!(els.len(), 1, "else block is not a sole statement: {els:?}");
        match &els[0] {
            Stmt::If { elif, .. } => *elif,
            other => panic!("not an IfStatement: {other:?}"),
        }
    };
    assert!(sole_else_if(
        "if a:\n  pass\nelif b:\n  pass\nelse:\n  pass\n"
    ));
    assert!(!sole_else_if(
        "if a:\n  pass\nelse:\n  if b:\n    pass\n  else:\n    pass\n"
    ));
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:719 ParserTest.testIfStatementPosition
#[test]
fn test_if_statement_position() {
    assert_statement_location_correct("if True:\n  pass");
    assert_statement_location_correct("if True:\n  pass\nelif True:\n  pass");
    assert_statement_location_correct("if True:\n  pass\nelse:\n  pass");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:726 ParserTest.testForStatementPosition
#[test]
fn test_for_statement_position() {
    assert_statement_location_correct("for x in []:\n  pass");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:731 ParserTest.testDefStatementPosition
#[test]
fn test_def_statement_position() {
    assert_statement_location_correct("def foo():\n  pass");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:752 ParserTest.testForBreakContinuePass
#[test]
fn test_for_break_continue_pass() {
    let file = parse_statements(
        "def foo():\n  for i in [1, 2]:\n    break\n    continue\n    pass\n    break",
    );
    assert_eq!(file.len(), 1);
    let Stmt::Def { body, .. } = &file[0] else {
        panic!("not a DefStatement: {:?}", file[0]);
    };
    assert_eq!(body.len(), 1);

    let Stmt::For { body: lp, .. } = &body[0] else {
        panic!("not a ForStatement: {:?}", body[0]);
    };
    assert_eq!(lp.len(), 4);

    let flow = |s: &Stmt| match s {
        Stmt::Flow { kind, .. } => *kind,
        other => panic!("not a FlowStatement: {other:?}"),
    };
    assert_eq!(flow(&lp[0]), TokenKind::Break);
    assert_location(34, 39, lp[0].start(), lp[0].end());

    assert_eq!(flow(&lp[1]), TokenKind::Continue);
    assert_location(44, 52, lp[1].start(), lp[1].end());

    assert_eq!(flow(&lp[2]), TokenKind::Pass);
    assert_location(57, 61, lp[2].start(), lp[2].end());

    assert_eq!(flow(&lp[3]), TokenKind::Break);
    assert_location(66, 71, lp[3].start(), lp[3].end());
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2003 ParserTest.testLoadOneSymbol
#[test]
fn test_load_one_symbol() {
    let text = "load('//foo/bar:file.bzl', 'fun_test')\n";
    let statements = parse_statements(text);
    let Stmt::Load {
        module, bindings, ..
    } = &statements[0]
    else {
        panic!("not a LoadStatement: {:?}", statements[0]);
    };
    let Expr::Str { value, .. } = module else {
        panic!("not a StringLiteral: {module:?}");
    };
    assert_eq!(&**value, "//foo/bar:file.bzl");
    assert_eq!(bindings.len(), 1);
    let sym = &bindings[0].0;
    // The apparent location is within the string literal.
    assert_eq!(get_text(text, sym.start, sym.end()), "fun_test");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2064 ParserTest.testLoadAlias
#[test]
fn test_load_alias() {
    let statements = parse_statements("load('//foo/bar:file.bzl', my_alias = 'lawl')\n");
    let Stmt::Load { bindings, .. } = &statements[0] else {
        panic!("not a LoadStatement: {:?}", statements[0]);
    };

    assert_eq!(bindings.len(), 1);
    let sym = &bindings[0].0;
    assert_eq!(sym.name, "my_alias");
    let start_offset = sym.start;
    assert_eq!(start_offset, 27, "getStartOffset()");
    assert_eq!(sym.end(), start_offset + 8, "getEndOffset()");
}

/// Java `(DictExpression) e`: its entries.
fn dict_entries(e: &Expr) -> &[(Expr, Expr)] {
    match e {
        Expr::Dict { entries, .. } => entries,
        other => panic!("not a DictExpression: {other:?}"),
    }
}

/// Java `(Comprehension) e`, then `getClauses()`.
fn comprehension_clauses(e: &Expr) -> &[Clause] {
    match e {
        Expr::Comprehension { clauses, .. } => clauses,
        other => panic!("not a Comprehension: {other:?}"),
    }
}

/// Java `(Comprehension.For) clause`: its vars and iterable.
fn for_clause(c: &Clause) -> (&Expr, &Expr) {
    match c {
        Clause::For { vars, iterable } => (vars, iterable),
        other => panic!("not a Comprehension.For: {other:?}"),
    }
}

/// Java `(DefStatement) s`: its parameters and body.
fn def_parts(s: &Stmt) -> (&[Parameter], &[Stmt]) {
    match s {
        Stmt::Def { params, body, .. } => (params, body),
        other => panic!("not a DefStatement: {other:?}"),
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:475 ParserTest.testTupleAssign
#[test]
fn test_tuple_assign() {
    let statements = parse_statements("list[0] = 5; dict['key'] = value\n");
    assert_eq!(statements.len(), 2);
    assert!(matches!(statements[0], Stmt::Assign { .. }));
    assert!(matches!(statements[1], Stmt::Assign { .. }));
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:483 ParserTest.testAssign
#[test]
fn test_assign() {
    let statements = parse_statements("a, b = 5\n");
    assert_eq!(statements.len(), 1);
    let Stmt::Assign { lhs, .. } = &statements[0] else {
        panic!("not an AssignmentStatement: {:?}", statements[0]);
    };
    assert!(
        matches!(lhs, Expr::List { .. }),
        "not a ListExpression: {lhs:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:874 ParserTest.testDictExpressions
#[test]
fn test_dict_expressions() {
    // A singleton dictionary.
    let e = parse_expr("{1:42}");
    let entries = dict_entries(&e);
    assert_eq!(entries.len(), 1);
    assert_eq!(int_value(&entries[0].0), 1);
    assert_eq!(int_value(&entries[0].1), 42);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:884 ParserTest.testDictExpressions1
#[test]
fn test_dict_expressions1() {
    // An empty dictionary.
    let e = parse_expr("{}");
    assert!(dict_entries(&e).is_empty());
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:890 ParserTest.testDictExpressions2
#[test]
fn test_dict_expressions2() {
    // A singleton dictionary.
    let e = parse_expr("{1:42,}");
    let entries = dict_entries(&e);
    assert_eq!(entries.len(), 1);
    assert_eq!(int_value(&entries[0].0), 1);
    assert_eq!(int_value(&entries[0].1), 42);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:900 ParserTest.testDictExpressions3
#[test]
fn test_dict_expressions3() {
    let e = parse_expr("{1:42,2:43,3:44}");
    let entries = dict_entries(&e);
    assert_eq!(entries.len(), 3);
    for (i, (k, v)) in entries.iter().enumerate() {
        assert_eq!(int_value(k), i as i64 + 1);
        assert_eq!(int_value(v), i as i64 + 42);
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:929 ParserTest.testListComprehensionEmptyList
#[test]
fn test_list_comprehension_empty_list() {
    let e = parse_expr("['foo/%s.java' % x for x in []]");
    let clauses = comprehension_clauses(&e);
    assert_eq!(clauses.len(), 1);
    let (vars, iterable) = for_clause(&clauses[0]);
    assert_eq!(expr_to_string(iterable), "[]");
    assert_eq!(expr_to_string(vars), "x");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:939 ParserTest.testListComprehension
#[test]
fn test_list_comprehension() {
    let e = parse_expr("['foo/%s.java' % x for x in ['bar', 'wiz', 'quux']]");
    let clauses = comprehension_clauses(&e);
    assert_eq!(clauses.len(), 1);
    let (vars, iterable) = for_clause(&clauses[0]);
    assert_eq!(expr_to_string(vars), "x");
    assert!(
        matches!(iterable, Expr::List { .. }),
        "not a ListExpression: {iterable:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:950 ParserTest.testForForListComprehension
#[test]
fn test_for_for_list_comprehension() {
    let e = parse_expr("['%s/%s.java' % (x, y) for x in ['foo', 'bar'] for y in list]");
    let clauses = comprehension_clauses(&e);
    assert_eq!(clauses.len(), 2);
    let (vars0, iterable0) = for_clause(&clauses[0]);
    assert_eq!(expr_to_string(vars0), "x");
    assert!(
        matches!(iterable0, Expr::List { .. }),
        "not a ListExpression: {iterable0:?}"
    );
    let (vars1, iterable1) = for_clause(&clauses[1]);
    assert_eq!(expr_to_string(vars1), "y");
    assert!(
        matches!(iterable1, Expr::Ident(_)),
        "not an Identifier: {iterable1:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:965 ParserTest.testParserRecovery
#[test]
fn test_parser_recovery() {
    // Java: setFailFast(false); the errors are collected.
    let file = parse_file(
        "",
        &[
            "def foo():",
            "  a = 2 for 4", // a parse error
            "  b = [3, 4]",
            "",
            "d = 4 ada", // a parse error
            "",
            "def bar():",
            "  a = [3, 4]",
            "  b = 2 * * 5", // a parse error
            "",
        ]
        .join("\n"),
        JavaOptions::DEFAULT,
    );

    assert_contains_error(&file.errors, "syntax error at 'for': expected newline");
    assert_contains_error(&file.errors, "syntax error at 'ada': expected newline");
    assert_contains_error(&file.errors, "syntax error at '*': expected expression");
    assert_eq!(file.errors.len(), 3);
    assert_eq!(file.statements.len(), 3);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:995 ParserTest.testSemicolonAndNewline
#[test]
fn test_semicolon_and_newline() {
    let stmts = parse_statements("foo='bar'; foo(bar)\n\nfoo='bar'; foo(bar)");
    assert_eq!(stmts.len(), 4);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1005 ParserTest.testSemicolonAndNewline2
#[test]
fn test_semicolon_and_newline2() {
    // Java: setFailFast(false); the errors are collected.
    let file = parse_file("", "foo='foo' error(bar)\n\n", JavaOptions::DEFAULT);
    assert_contains_error(&file.errors, "syntax error at 'error'");
    assert_eq!(file.statements.len(), 1);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1013 ParserTest.testExprAsStatement
#[test]
fn test_expr_as_statement() {
    let stmts =
        parse_statements("li = []\nli.append('a.c')\n\"\"\" string comment \"\"\"\nfoo(bar)");
    assert_eq!(stmts.len(), 4);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1024 ParserTest.testParseBuildFileWithSingleRule
#[test]
fn test_parse_build_file_with_single_rule() {
    let stmts = parse_statements(
        &[
            "genrule(name = 'foo',",
            "   srcs = ['input.csv'],",
            "   outs = [ 'result.txt',",
            "           'result.log'],",
            "   cmd = 'touch result.txt result.log')",
            "",
        ]
        .join("\n"),
    );
    assert_eq!(stmts.len(), 1);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1037 ParserTest.testParseBuildFileWithMultipleRules
#[test]
fn test_parse_build_file_with_multiple_rules() {
    let stmts = parse_statements(
        &[
            "genrule(name = 'foo',",
            "   srcs = ['input.csv'],",
            "   outs = [ 'result.txt',",
            "           'result.log'],",
            "   cmd = 'touch result.txt result.log')",
            "",
            "genrule(name = 'bar',",
            "   srcs = ['input.csv'],",
            "   outs = [ 'graph.svg'],",
            "   cmd = 'touch graph.svg')",
        ]
        .join("\n"),
    );
    assert_eq!(stmts.len(), 2);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1409 ParserTest.testDefSingleLine
#[test]
fn test_def_single_line() {
    let statements = parse_statements("def foo(): x = 1; y = 2\n");
    let (_, body) = def_parts(&statements[0]);
    assert_eq!(body.len(), 2);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1416 ParserTest.testDef
#[test]
fn test_def() {
    let stmt = parse_statement("def f(a, *, b=1, *args, **kwargs):\n  pass");
    let (params, _) = def_parts(&stmt);

    assert_eq!(params.len(), 5);

    // Java `Parameter.getName`: the identifier's name, null for a bare `*`.
    let name = |p: &Parameter| p.ident().map(|id| id.name.clone());

    assert_eq!(name(&params[0]).as_deref(), Some("a"));
    assert!(matches!(params[0], Parameter::Mandatory(..)));

    assert_eq!(name(&params[1]), None);
    assert!(matches!(params[1], Parameter::Star(..)));

    assert_eq!(name(&params[2]).as_deref(), Some("b"));
    let Parameter::Optional(_, _, default) = &params[2] else {
        panic!("not a Parameter.Optional: {:?}", params[2]);
    };
    assert_eq!(expr_to_string(default), "1");

    assert_eq!(name(&params[3]).as_deref(), Some("args"));
    assert!(matches!(params[3], Parameter::Star(..)));

    assert_eq!(name(&params[4]).as_deref(), Some("kwargs"));
    assert!(matches!(params[4], Parameter::StarStar(..)));
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1893 ParserTest.testLambda
#[test]
fn test_lambda() {
    parse_expr("lambda a, b=1, *args, **kwargs: a+b");
    parse_expr("lambda *, a, *b: 0");

    // A lambda binds more loosely than a binary or.
    assert_eq!(
        expr_to_string(&parse_expr("lambda: x or y")),
        "lambda: (x or y)"
    );

    // A known parsing ambiguity of Python: Python 2.7 accepts it, Python 3 and Starlark reject it.
    parse_expression_error("[x for x in lambda: True, lambda: False if x()]");

    // Accepted in every dialect.
    parse_expr("[x for x in (lambda: True, lambda: False) if x()]");

    // The operand of a comprehension's 'if' clause may not be an unparenthesized tuple, but it may
    // be a lambda.
    assert_contains(
        &parse_expression_error("[a for b in c if 1, 2]"),
        "expected ']', 'for' or 'if'",
    );
    parse_expr("[a for b in c if lambda: d]");
    // The body of such an unparenthesized lambda may not be a conditional.
    parse_expr("[a for b in c if (lambda: d if e else f)]");
    assert_contains(
        &parse_expression_error("[a for b in c if lambda: d if e else f]"),
        "expected ']', 'for' or 'if'",
    );

    // The operand of a 'for' clause may not be a lambda.
    assert_contains(
        &parse_expression_error("[a for b in lambda: c]"),
        "syntax error at 'lambda'",
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1922 ParserTest.testForPass
#[test]
fn test_for_pass() {
    let statements = parse_statements("def foo():\n  pass\n");

    assert_eq!(statements.len(), 1);
    let (_, body) = def_parts(&statements[0]);
    assert!(
        matches!(body[0], Stmt::Flow { .. }),
        "not a FlowStatement: {:?}",
        body[0]
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1931 ParserTest.testForLoopMultipleVariables
#[test]
fn test_for_loop_multiple_variables() {
    let stmts1 = parse_statements("[ i for i, j, k in [(1, 2, 3)] ]\n");
    assert_eq!(stmts1.len(), 1);

    let stmts2 = parse_statements("[ i for i, j in [(1, 2, 3)] ]\n");
    assert_eq!(stmts2.len(), 1);

    let stmts3 = parse_statements("[ i for (i, j, k) in [(1, 2, 3)] ]\n");
    assert_eq!(stmts3.len(), 1);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1943 ParserTest.testReturnNone
#[test]
fn test_return_none() {
    let def_none = parse_statements("def foo():\n  return None\n");
    assert_eq!(def_none.len(), 1);

    let (_, body_none) = def_parts(&def_none[0]);
    assert_eq!(body_none.len(), 1);

    let Stmt::Return { result, .. } = &body_none[0] else {
        panic!("not a ReturnStatement: {:?}", body_none[0]);
    };
    assert_eq!(ident_name(result.as_ref().unwrap()), "None");

    for (i, end) in [";", "\n"].iter().enumerate() {
        let def_no_expr = parse_statements(&format!("def bar{i}():\n  return{end}"));
        assert_eq!(def_no_expr.len(), 1);

        let (_, body_no_expr) = def_parts(&def_no_expr[0]);
        assert_eq!(body_no_expr.len(), 1);

        let Stmt::Return { result, .. } = &body_no_expr[0] else {
            panic!("not a ReturnStatement: {:?}", body_no_expr[0]);
        };
        assert!(result.is_none());
    }
}

/// The local names of the bindings of the file's first statement, a load statement.
fn load_local_names(source: &str) -> Vec<String> {
    let statements = parse_statements(source);
    let Stmt::Load { bindings, .. } = &statements[0] else {
        panic!("not a LoadStatement: {:?}", statements[0]);
    };
    bindings
        .iter()
        .map(|(local, _)| local.name.clone())
        .collect()
}

/// The module of the file's first statement, a load statement, and its number of bindings.
fn load_module_and_count(source: &str) -> (String, usize) {
    let statements = parse_statements(source);
    let Stmt::Load {
        module, bindings, ..
    } = &statements[0]
    else {
        panic!("not a LoadStatement: {:?}", statements[0]);
    };
    let Expr::Str { value, .. } = module else {
        panic!("not a StringLiteral: {module:?}");
    };
    (value.to_string(), bindings.len())
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2014 ParserTest.testLoadOneSymbolWithTrailingComma
#[test]
fn test_load_one_symbol_with_trailing_comma() {
    let (module, n) = load_module_and_count("load('//foo/bar:file.bzl', 'fun_test',)\n");
    assert_eq!(module, "//foo/bar:file.bzl");
    assert_eq!(n, 1);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2022 ParserTest.testLoadMultipleSymbols
#[test]
fn test_load_multiple_symbols() {
    let (module, n) = load_module_and_count("load(':file.bzl', 'foo', 'bar')\n");
    assert_eq!(module, ":file.bzl");
    assert_eq!(n, 2);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2083 ParserTest.runLoadAliasTestForSymbols
fn run_load_alias_test_for_symbols(load_symbol_string: &str, expected_symbols: &[&str]) {
    let mut actual = load_local_names(&format!(
        "load('//foo/bar:file.bzl', {load_symbol_string})\n"
    ));
    let mut expected: Vec<String> = expected_symbols.iter().map(|s| s.to_string()).collect();
    // Java's containsExactly ignores order.
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2078 ParserTest.testLoadAliasMultiple
#[test]
fn test_load_alias_multiple() {
    run_load_alias_test_for_symbols(
        "my_alias = 'lawl', 'lol', next_alias = 'rofl'",
        &["my_alias", "lol", "next_alias"],
    );
}

/// Java `FileOptions.builder().allowTypeSyntax(true).build()`.
fn type_syntax_options() -> JavaOptions {
    JavaOptions {
        allow_type_syntax: true,
        ..JavaOptions::DEFAULT
    }
}

/// Java `FileOptions.builder().allowTypeSyntax(true).tolerateInvalidTypeExpressions(true)`.
fn tolerant_type_syntax_options() -> JavaOptions {
    JavaOptions {
        allow_type_syntax: true,
        tolerate_invalid_type_expressions: true,
        ..JavaOptions::DEFAULT
    }
}

/// `parse_expr` under `options` (Java's `setFileOptions` then `parseExpression`).
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:53 ParserTest.parseExpression
fn parse_expr_with(options: JavaOptions, source: &str) -> Expr {
    match parse_expression_node("", source, options) {
        Ok(e) => e,
        Err(errors) => {
            let texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
            panic!("syntax errors in {source:?}: {texts:?}")
        }
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:82 ParserTest.parseTypeExpression
fn parse_type_expr_with(options: JavaOptions, source: &str) -> Expr {
    match parse_type_expression_node("", source, options) {
        Ok(e) => e,
        Err(errors) => {
            let texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
            panic!("syntax errors in {source:?}: {texts:?}")
        }
    }
}

/// Java's `assertThrows(SyntaxError.Exception.class, () -> parseTypeExpression(..))` and its
/// message: the first error's message (SyntaxError.java:89 Exception.getMessage), with
/// " (+ n more)" when there are more.
fn parse_type_expr_exception_message(options: JavaOptions, source: &str) -> String {
    match parse_type_expression_node("", source, options) {
        Ok(e) => panic!("no exception for {source:?}: {e:?}"),
        Err(errors) => {
            let first = errors[0].message.clone();
            if errors.len() > 1 {
                format!("{first} (+ {} more)", errors.len() - 1)
            } else {
                first
            }
        }
    }
}

/// The file of a source that must parse without errors under `options`.
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:100 ParserTest.parseFile
fn parse_file_ok_with(
    options: JavaOptions,
    source: &str,
) -> blaze_starlark::syntax::java::ParsedFile {
    let file = parse_file("", source, options);
    let errors: Vec<String> = file.errors.iter().map(ToString::to_string).collect();
    assert!(errors.is_empty(), "syntax errors: {errors:?}");
    file
}

/// The sole statement of a source that must parse without errors under `options`.
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:114 ParserTest.parseStatement
fn parse_statement_with(options: JavaOptions, source: &str) -> Stmt {
    let mut statements = parse_file_ok_with(options, source).statements;
    assert_eq!(statements.len(), 1, "not a sole statement: {statements:?}");
    statements.remove(0)
}

/// The text of an assignment's doc comments, None for any other statement or none.
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1380 ParserTest.getDocComment
fn get_doc_comment(stmt: &Stmt) -> Option<String> {
    if let Stmt::Assign {
        doc_comments: Some(doc_comments),
        ..
    } = stmt
    {
        return Some(doc_comments.get_text());
    }
    None
}

/// Lines joined as a Java text block whose closing delimiter is on its own line.
fn text_block(lines: &[&str]) -> String {
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:510 ParserTest.testVarAnnotation_basic
#[test]
fn test_var_annotation_basic() {
    let o = type_syntax_options();

    let stmt = parse_statement_with(o, "x : T");
    let Stmt::Var { ty, .. } = &stmt else {
        panic!("not a VarStatement: {stmt:?}");
    };
    assert_eq!(expr_to_string(ty), "T");

    let stmt = parse_statement_with(o, "x : T = 123");
    let Stmt::Assign { ty: Some(ty), .. } = &stmt else {
        panic!("not an AssignmentStatement with a type: {stmt:?}");
    };
    assert_eq!(expr_to_string(ty), "T");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:572 ParserTest.testVarAnnotation_illegalTypeExpression_allowedWithFlag
#[test]
fn test_var_annotation_illegal_type_expression_allowed_with_flag() {
    let o = tolerant_type_syntax_options();
    let stmt = parse_statement_with(o, "x : (lambda x: x)");
    let Stmt::Var { ty, .. } = &stmt else {
        panic!("not a VarStatement: {stmt:?}");
    };
    assert!(
        matches!(ty, Expr::Lambda { .. }),
        "not a LambdaExpression: {ty:?}"
    );
    let stmt = parse_statement_with(o, "x : (lambda x: x) = 123");
    let Stmt::Assign { ty: Some(ty), .. } = &stmt else {
        panic!("not an AssignmentStatement with a type: {stmt:?}");
    };
    assert!(
        matches!(ty, Expr::Lambda { .. }),
        "not a LambdaExpression: {ty:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1150 ParserTest.testDocComments_indentationDoesNotMatter
#[test]
fn test_doc_comments_indentation_does_not_matter() {
    let result = parse_file_ok(&text_block(&[
        "#: Doc comment for a",
        "    #: indent doesn't matter",
        "a = 1",
    ]));
    assert_eq!(result.statements.len(), 1);
    assert_eq!(result.comments.len(), 2);
    assert_eq!(
        get_doc_comment(&result.statements[0]).as_deref(),
        Some("Doc comment for a\nindent doesn't matter")
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1165 ParserTest.testDocComments_complexLhs
#[test]
fn test_doc_comments_complex_lhs() {
    // Java's text block joins `c, \` with the next line (a line continuation escape).
    let result = parse_file_ok(&text_block(&[
        "#: Doc comment for a and b",
        "a, b = [1, 2]",
        "#: Doc comment for c and d",
        "c, d = [3, 4]",
        "#: Doc comment for e and f",
        "(       #: ignored",
        "    e,  #: ignored",
        "    f,  #: ignored",
        ") = [5, 6]",
    ]));
    assert_eq!(result.statements.len(), 3);
    assert_eq!(result.comments.len(), 6);
    assert_eq!(
        get_doc_comment(&result.statements[0]).as_deref(),
        Some("Doc comment for a and b")
    );
    assert_eq!(
        get_doc_comment(&result.statements[1]).as_deref(),
        Some("Doc comment for c and d")
    );
    assert_eq!(
        get_doc_comment(&result.statements[2]).as_deref(),
        Some("Doc comment for e and f")
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1188 ParserTest.testDocComments_terminatedByBlankLineOrNonDocCommentLine
#[test]
fn test_doc_comments_terminated_by_blank_line_or_non_doc_comment_line() {
    let result = parse_file_ok(&text_block(&[
        "#: Ignored - separated by newline from assignment statement",
        "",
        "a = 1",
        "#: Ignored - separated by non-doc comment line from assignment statement",
        "#",
        "b = 1",
        "#: Ignored",
        "",
        "#: Doc comment for c",
        "c = 2",
        "#: Ignored",
        "#",
        "#: Doc comment for d",
        "d = 2",
    ]));
    assert_eq!(result.statements.len(), 4);
    assert_eq!(result.comments.len(), 8);
    assert_eq!(get_doc_comment(&result.statements[0]), None);
    assert_eq!(get_doc_comment(&result.statements[1]), None);
    assert_eq!(
        get_doc_comment(&result.statements[2]).as_deref(),
        Some("Doc comment for c")
    );
    assert_eq!(
        get_doc_comment(&result.statements[3]).as_deref(),
        Some("Doc comment for d")
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1216 ParserTest.testDocComments_trailing
#[test]
fn test_doc_comments_trailing() {
    let result = parse_file_ok(&text_block(&[
        "a = 1 #: Doc comment for a",
        "      #: Ignored; trailing comments are one-line only",
        "",
        "#: Ignored; trailing comments override leading comments",
        "b = 2 #: Doc comment for b",
    ]));
    assert_eq!(result.statements.len(), 2);
    assert_eq!(result.comments.len(), 4);
    assert_eq!(
        get_doc_comment(&result.statements[0]).as_deref(),
        Some("Doc comment for a")
    );
    assert_eq!(
        get_doc_comment(&result.statements[1]).as_deref(),
        Some("Doc comment for b")
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1233 ParserTest.testDocComments_trailing_multistatementLine
#[test]
fn test_doc_comments_trailing_multistatement_line() {
    let result = parse_file_ok(&text_block(&[
        "a = 1; b = 2; c = 3 #: Doc comment for c only",
        "",
        "d = 4; #: Ignored - no statement after the `;`",
    ]));
    assert_eq!(result.statements.len(), 4);
    assert_eq!(result.comments.len(), 2);
    assert_eq!(get_doc_comment(&result.statements[0]), None);
    assert_eq!(get_doc_comment(&result.statements[1]), None);
    assert_eq!(
        get_doc_comment(&result.statements[2]).as_deref(),
        Some("Doc comment for c only")
    );
    assert_eq!(get_doc_comment(&result.statements[3]), None);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1250 ParserTest.testDocComments_trailing_multilineStatement
#[test]
fn test_doc_comments_trailing_multiline_statement() {
    let result = parse_file_ok(&text_block(&[
        "( #: Ignored",
        "    a, #: Ignored",
        "    b  #: Ignored",
        ") = foo(  #: Ignored",
        "    #: Ignored",
        "    x = 42  #: Ignored",
        ")[  #: Ignored",
        "    1:2  #: Ignored",
        "] #: Doc comment for a",
    ]));
    assert_eq!(result.statements.len(), 1);
    assert_eq!(result.comments.len(), 9);
    assert_eq!(
        get_doc_comment(&result.statements[0]).as_deref(),
        Some("Doc comment for a")
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1270 ParserTest.testDocComments_leadingSpacesNormalized
#[test]
fn test_doc_comments_leading_spaces_normalized() {
    let result = parse_file_ok(&text_block(&[
        "#:zero or",
        "#: one leading spaces",
        "#:  get stripped from each doc comment line",
        "a = 1",
    ]));
    assert_eq!(result.statements.len(), 1);
    assert_eq!(result.comments.len(), 3);
    assert_eq!(
        get_doc_comment(&result.statements[0]).as_deref(),
        Some("zero or\none leading spaces\n get stripped from each doc comment line")
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1289 ParserTest.testDocComments_inSuite
#[test]
fn test_doc_comments_in_suite() {
    let result = parse_file_ok(&text_block(&[
        "def foo(): #: ignored",
        "#: Doc comment for a",
        "    #: indent doesn't matter",
        "    a = 1",
        "        #: Doc comment for b ignores indentation",
        "    b = 2",
        "    #: Applies to next statement",
        "#: indent doesn't matter",
        "x = 3",
    ]));
    assert_eq!(result.statements.len(), 2);
    assert_eq!(result.comments.len(), 6);
    let Stmt::Def { body, .. } = &result.statements[0] else {
        panic!("not a DefStatement: {:?}", result.statements[0]);
    };
    assert_eq!(body.len(), 2);
    assert_eq!(
        get_doc_comment(&body[0]).as_deref(),
        Some("Doc comment for a\nindent doesn't matter")
    );
    assert_eq!(
        get_doc_comment(&body[1]).as_deref(),
        Some("Doc comment for b ignores indentation")
    );
    assert_eq!(
        get_doc_comment(&result.statements[1]).as_deref(),
        Some("Applies to next statement\nindent doesn't matter")
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1314 ParserTest.testDocComments_allowedInNonAssignments
#[test]
fn test_doc_comments_allowed_in_non_assignments() {
    let result = parse_file_ok(&text_block(&[
        "#: ignored",
        "def foo( #: ignored",
        "    #: ignored",
        "    x, #: ignored",
        "    #: ignored",
        "    **kwags): #: ignored",
        "    #: ignored",
        "    return x #: ignored",
        "    #: ignored",
        "#: ignored",
        "foo( #: ignored",
        "    x = [ #: ignored",
        "        #: ignored",
        "        1, #: ignored",
        "        #: ignored",
        "        2, #: ignored",
        "        #: ignored",
        "    ], #: ignored",
        "    #: ignored",
        "    y = { #: ignored",
        "        \"z\": 3, #: ignored",
        "        #: ignored",
        "    }, #: ignored",
        "    #: ignored",
        ") #: ignored",
    ]));
    assert_eq!(result.comments.len(), 25);
    assert_eq!(get_doc_comment(&result.statements[0]), None);
    assert_eq!(get_doc_comment(&result.statements[1]), None);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1350 ParserTest.testDocComments_notParsedInsideStrings
#[test]
fn test_doc_comments_not_parsed_inside_strings() {
    let result = parse_file_ok(&text_block(&[
        "\"#: not parsed as doc comment\"",
        "a = 1",
        "\"\"\"",
        "#: not parsed as doc comment",
        "\"\"\"",
        "b = 2",
        "'''",
        "#: not parsed as doc comment",
        "'''",
        "c = 3",
        "r'''",
        "#: not parsed as doc comment",
        "'''",
        "d = 4",
        "r\"\"\"",
        "#: not parsed as doc comment",
        "\"\"\"",
        "e = 5",
    ]));
    assert!(result.comments.is_empty());
    for stmt in &result.statements {
        assert_eq!(get_doc_comment(stmt), None);
    }
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1464 ParserTest.testTypeExpression
#[test]
fn test_type_expression() {
    let o = type_syntax_options();
    let is_type_application = |e: &Expr| matches!(e, Expr::TypeApplication { .. });
    // Basic examples.
    assert!(matches!(parse_type_expr_with(o, "int"), Expr::Ident(_)));
    assert!(is_type_application(&parse_type_expr_with(o, "list[str]")));
    assert!(is_type_application(&parse_type_expr_with(
        o,
        "dict[str, int]"
    )));
    // A type application has at least one argument.
    assert_contains(
        &parse_type_expr_exception_message(o, "tuple[]"),
        "syntax error at ']': expected a type argument",
    );
    // List literals in type expressions.
    assert!(is_type_application(&parse_type_expr_with(
        o,
        "Callable[[int, str], int]"
    )));
    // Dict literals with string keys and type expression values.
    assert!(is_type_application(&parse_type_expr_with(
        o,
        "TypedDict[{'a': int, 'b': bool}]"
    )));
    // Other keys or values are a parse-time error.
    assert_contains(
        &parse_type_expr_exception_message(o, "TypedDict[{x: y}]"),
        "syntax error at 'x': expected string literal",
    );
    assert_contains(
        &parse_type_expr_exception_message(o, "TypedDict[{'x': foo()}]"),
        "syntax error at '(': expected ,",
    );
    // The empty tuple literal.
    assert!(is_type_application(&parse_type_expr_with(o, "tuple[()]")));
    // But no other tuple.
    assert_contains(
        &parse_type_expr_exception_message(o, "tuple[(int, str)]"),
        "syntax error at 'int': expected )",
    );
    // String literals.
    assert!(is_type_application(&parse_type_expr_with(
        o,
        "Literal['abc']"
    )));
    // Composition.
    assert!(is_type_application(&parse_type_expr_with(
        o,
        "list[str, dict[str, bool]]"
    )));
    // Unions.
    assert!(matches!(
        parse_type_expr_with(o, "str | int"),
        Expr::Binary { .. }
    ));
    assert!(matches!(
        parse_type_expr_with(o, "str | int | bool"),
        Expr::Binary { .. }
    ));
    // Empty dict and list literals.
    assert!(is_type_application(&parse_type_expr_with(
        o,
        "Callable[[], TypeDict[{}]]"
    )));
    // Trailing commas in dict and list arguments.
    assert!(is_type_application(&parse_type_expr_with(
        o,
        "Callable[[int,],bool]"
    )));
    assert!(is_type_application(&parse_type_expr_with(
        o,
        "TypeDict[{'foo': int, }]"
    )));
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1525 ParserTest.testIllegalTypeExpression_allowedWithFlag
#[test]
fn test_illegal_type_expression_allowed_with_flag() {
    let o = tolerant_type_syntax_options();

    parse_statement_with(o, "def f(a : (lambda x: x)): pass");
    assert!(matches!(
        parse_type_expr_with(o, "lambda x: x"),
        Expr::Lambda { .. }
    ));

    // An annotation does not take the parameters after it.
    let stmt = parse_statement_with(o, "def f(p1 : x, p2): pass");
    let Stmt::Def { params, .. } = &stmt else {
        panic!("not a DefStatement: {stmt:?}");
    };
    let names: Vec<Option<&str>> = params
        .iter()
        .map(|p| p.ident().map(|id| id.name.as_str()))
        .collect();
    assert_eq!(names, [Some("p1"), Some("p2")]);
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1617 ParserTest.testTypeAliasStatement_basicFunctionality
#[test]
fn test_type_alias_statement_basic_functionality() {
    let stmt = parse_statement_with(type_syntax_options(), "type X = list");
    let Stmt::TypeAlias {
        name, params, def, ..
    } = &stmt
    else {
        panic!("not a TypeAliasStatement: {stmt:?}");
    };
    assert_eq!(name.name, "X");
    assert!(params.is_empty());
    assert_eq!(ident_name(def), "list");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1627 ParserTest.testTypeAliasStatement_typeParams
#[test]
fn test_type_alias_statement_type_params() {
    let stmt = parse_statement_with(
        type_syntax_options(),
        "type my_nullable_dict[T, U] = dict[T, U] | None",
    );
    let Stmt::TypeAlias {
        name, params, def, ..
    } = &stmt
    else {
        panic!("not a TypeAliasStatement: {stmt:?}");
    };
    assert_eq!(name.name, "my_nullable_dict");
    let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["T", "U"]);
    assert!(
        matches!(def, Expr::Binary { .. }),
        "not a BinaryOperatorExpression: {def:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1677 ParserTest.testTypeAliasStatement_allowsIllegalDefinition_withFlag
#[test]
fn test_type_alias_statement_allows_illegal_definition_with_flag() {
    let stmt = parse_statement_with(tolerant_type_syntax_options(), "type X = lambda x: x");
    let Stmt::TypeAlias { def, .. } = &stmt else {
        panic!("not a TypeAliasStatement: {stmt:?}");
    };
    assert!(
        matches!(def, Expr::Lambda { .. }),
        "not a LambdaExpression: {def:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1776 ParserTest.testCastExpression_basicFunctionality
#[test]
fn test_cast_expression_basic_functionality() {
    let cast = parse_expr_with(type_syntax_options(), "cast(list[int], foo())");
    let Expr::Cast { ty, value, .. } = &cast else {
        panic!("not a CastExpression: {cast:?}");
    };
    assert!(
        matches!(**ty, Expr::TypeApplication { .. }),
        "not a TypeApplication: {ty:?}"
    );
    assert!(
        matches!(**value, Expr::Call { .. }),
        "not a CallExpression: {value:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1799 ParserTest.testCastExpression_requiresTypeSyntax
#[test]
fn test_cast_expression_requires_type_syntax() {
    // Without type syntax, `cast` is an ordinary identifier.
    let e = parse_expr_with(JavaOptions::DEFAULT, "cast(list[str], foo())");
    assert!(
        matches!(e, Expr::Call { .. }),
        "not a CallExpression: {e:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1833 ParserTest.testIsInstanceExpression_basicFunctionality
#[test]
fn test_is_instance_expression_basic_functionality() {
    let cast = parse_expr_with(type_syntax_options(), "isinstance(foo(), list | tuple)");
    let Expr::IsInstance { ty, value, .. } = &cast else {
        panic!("not an IsInstanceExpression: {cast:?}");
    };
    assert!(
        matches!(**ty, Expr::Binary { .. }),
        "not a BinaryOperatorExpression: {ty:?}"
    );
    assert!(
        matches!(**value, Expr::Call { .. }),
        "not a CallExpression: {value:?}"
    );
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:1857 ParserTest.testIsInstanceExpression_requiresTypeSyntax
#[test]
fn test_is_instance_expression_requires_type_syntax() {
    // Without type syntax, `isinstance` is an ordinary identifier.
    let e = parse_expr_with(JavaOptions::DEFAULT, "isinstance(x, T)");
    assert!(
        matches!(e, Expr::Call { .. }),
        "not a CallExpression: {e:?}"
    );
}
