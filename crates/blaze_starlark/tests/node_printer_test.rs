//! Tests of the Java-style Starlark parser's pretty printer and `toString` forms,
//! `blaze_starlark::syntax::java::ast`.
//!
//! Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java, all 34 of its methods.

use blaze_starlark::syntax::java::JavaOptions;
use blaze_starlark::syntax::java::ParsedFile;
use blaze_starlark::syntax::java::ast::Expr;
use blaze_starlark::syntax::java::ast::NodePrinter;
use blaze_starlark::syntax::java::ast::Stmt;
use blaze_starlark::syntax::java::ast::expr_to_string;
use blaze_starlark::syntax::java::ast::file_to_string;
use blaze_starlark::syntax::java::ast::stmt_to_string;
use blaze_starlark::syntax::java::parse_expression_node;
use blaze_starlark::syntax::java::parse_file;

/// Java `FileOptions.builder().allowTypeSyntax(true).build()`.
fn type_syntax() -> JavaOptions {
    JavaOptions {
        allow_type_syntax: true,
        ..JavaOptions::DEFAULT
    }
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:32 NodePrinterTest.parseFile
fn parse_file_ok(options: JavaOptions, source: &str) -> ParsedFile {
    let file = parse_file("", source, options);
    let errors: Vec<String> = file.errors.iter().map(ToString::to_string).collect();
    assert!(errors.is_empty(), "syntax errors: {errors:?}");
    file
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:41 NodePrinterTest.parseStatement
fn parse_statement(options: JavaOptions, source: &str) -> Stmt {
    parse_file_ok(options, source).statements.remove(0)
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:52 NodePrinterTest.assertPrettyMatches
fn assert_stmt_pretty_matches(node: &Stmt, indent_level: usize, expected: &str) {
    let mut buf = String::new();
    NodePrinter::with_indent(&mut buf, indent_level).print_stmt_node(node);
    assert_eq!(buf, expected);
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:104 NodePrinterTest.assertStmtIndentedPrettyMatches
fn assert_stmt_indented_pretty_matches(options: JavaOptions, source: &str, expected: &str) {
    let node = parse_statement(options, source);
    assert_stmt_pretty_matches(&node, 1, expected);
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:114 NodePrinterTest.assertStmtTostringMatches
fn assert_stmt_tostring_matches(options: JavaOptions, source: &str, expected: &str) {
    let node = parse_statement(options, source);
    assert_eq!(stmt_to_string(&node), expected);
}

const D: JavaOptions = JavaOptions::DEFAULT;

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:241 NodePrinterTest.assignmentStatement
#[test]
fn assignment_statement() {
    assert_stmt_indented_pretty_matches(D, "x = y", "  x = y\n");
    assert_stmt_tostring_matches(D, "x = y", "x = y\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:247 NodePrinterTest.augmentedAssignmentStatement
#[test]
fn augmented_assignment_statement() {
    assert_stmt_indented_pretty_matches(D, "x += y", "  x += y\n");
    assert_stmt_tostring_matches(D, "x += y", "x += y\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:253 NodePrinterTest.assignmentStatementWithTypeAnnotation
#[test]
fn assignment_statement_with_type_annotation() {
    let o = type_syntax();
    assert_stmt_indented_pretty_matches(o, "x : T = y", "  x : T = y\n");
    assert_stmt_tostring_matches(o, "x : T = y", "x : T = y\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:260 NodePrinterTest.expressionStatement
#[test]
fn expression_statement() {
    assert_stmt_indented_pretty_matches(D, "5", "  5\n");
    assert_stmt_tostring_matches(D, "5", "5\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:266 NodePrinterTest.defStatement
#[test]
fn def_statement() {
    assert_stmt_indented_pretty_matches(D, "def f(x):\n  print(x)", "  def f(x):\n    print(x)\n");
    assert_stmt_tostring_matches(D, "def f(x):\n  print(x)", "def f(x): ...\n");

    assert_stmt_indented_pretty_matches(
        D,
        "def f(a, b=B, *c, d=D, **e):\n  print(x)",
        "  def f(a, b=B, *c, d=D, **e):\n    print(x)\n",
    );
    assert_stmt_tostring_matches(
        D,
        "def f(a, b=B, *c, d=D, **e):\n  print(x)",
        "def f(a, b=B, *c, d=D, **e): ...\n",
    );

    assert_stmt_indented_pretty_matches(D, "def f():\n  pass", "  def f():\n    pass\n");
    assert_stmt_tostring_matches(D, "def f():\n  pass", "def f(): ...\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:317 NodePrinterTest.defStatementWithTypeAnnotations
#[test]
fn def_statement_with_type_annotations() {
    let o = type_syntax();
    assert_stmt_indented_pretty_matches(
        o,
        "def f(x:int):\n  print(x)",
        "  def f(x: int):\n    print(x)\n",
    );
    assert_stmt_tostring_matches(o, "def f(x:bool):\n  print(x)", "def f(x: bool): ...\n");

    assert_stmt_indented_pretty_matches(
        o,
        "def f()->int:\n  print(x)",
        "  def f() -> int:\n    print(x)\n",
    );
    assert_stmt_tostring_matches(
        o,
        "def f() -> bool:\n  print(x)\n",
        "def f() -> bool: ...\n",
    );
    assert_stmt_indented_pretty_matches(
        o,
        "def f[T,U,](x:dict[T,U])->list[U]:\n  print(x)",
        "  def f[T, U](x: dict[T, U]) -> list[U]:\n    print(x)\n",
    );
    assert_stmt_tostring_matches(
        o,
        "def f[T,U,](x:dict[T,U]|set[U]) -> bool:\n  print(x)\n",
        "def f[T, U](x: dict[T, U] | set[U]) -> bool: ...\n",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:368 NodePrinterTest.typeAnnotations
#[test]
fn type_annotations() {
    let o = type_syntax();
    assert_stmt_tostring_matches(o, "def f(x:bool): pass", "def f(x: bool): ...\n");
    assert_stmt_tostring_matches(
        o,
        "def f(x:None | bool): pass",
        "def f(x: None | bool): ...\n",
    );
    assert_stmt_tostring_matches(o, "def f(x:list[str]): pass", "def f(x: list[str]): ...\n");
    assert_stmt_tostring_matches(
        o,
        "def f(x:dict[str,int]): pass",
        "def f(x: dict[str, int]): ...\n",
    );
    assert_stmt_tostring_matches(
        o,
        "def f(x:Callable[[str],int]): pass",
        "def f(x: Callable[[str], int]): ...\n",
    );
    assert_stmt_tostring_matches(
        o,
        "def f(x:Callable[[str|int],int]): pass",
        "def f(x: Callable[[str | int], int]): ...\n",
    );
    assert_stmt_tostring_matches(
        o,
        "def f(x:TypedDict[{'field1': int}]): pass",
        "def f(x: TypedDict[{\"field1\": int}]): ...\n",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:385 NodePrinterTest.typeAliasStatement
#[test]
fn type_alias_statement() {
    let o = type_syntax();
    assert_stmt_tostring_matches(o, "type my_int=int", "type my_int = ...\n");
    assert_stmt_indented_pretty_matches(o, "type my_int=int", "  type my_int = int\n");
    assert_stmt_tostring_matches(o, "type X[T,U]=dict[T,U]|list[U]", "type X[T, U] = ...\n");
    assert_stmt_indented_pretty_matches(
        o,
        "type X[T,U]=dict[T,U]|list[U]",
        "  type X[T, U] = dict[T, U] | list[U]\n",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:420 NodePrinterTest.flowStatement
#[test]
fn flow_statement() {
    assert_stmt_indented_pretty_matches(
        D,
        "def f():\n     pass\n     continue\n     break",
        "  def f():\n    pass\n    continue\n    break\n",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:437 NodePrinterTest.forStatement
#[test]
fn for_statement() {
    assert_stmt_indented_pretty_matches(
        D,
        "for x in y:\n  print(x)",
        "  for x in y:\n    print(x)\n",
    );
    assert_stmt_tostring_matches(D, "for x in y:\n  print(x)", "for x in y: ...\n");

    assert_stmt_indented_pretty_matches(D, "for x in y:\n  pass", "  for x in y:\n    pass\n");
    assert_stmt_tostring_matches(D, "for x in y:\n  pass", "for x in y: ...\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:472 NodePrinterTest.ifStatement
#[test]
fn if_statement() {
    assert_stmt_indented_pretty_matches(D, "if True:\n  print(x)", "  if True:\n    print(x)\n");
    assert_stmt_tostring_matches(D, "if True:\n  print(x)", "if True: ...\n");

    let chain = "if True:\n  print(x)\nelif False:\n  print(y)\nelse:\n  print(z)";
    assert_stmt_indented_pretty_matches(
        D,
        chain,
        "  if True:\n    print(x)\n  elif False:\n    print(y)\n  else:\n    print(z)\n",
    );
    assert_stmt_tostring_matches(D, chain, "if True: ...\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:519 NodePrinterTest.loadStatement
#[test]
fn load_statement() {
    assert_stmt_indented_pretty_matches(
        D,
        "load(\"foo.bzl\", a=\"A\", \"B\")",
        "  load(\"foo.bzl\", a=\"A\", \"B\")\n",
    );
    assert_stmt_tostring_matches(
        D,
        "load(\"foo.bzl\", a=\"A\", \"B\")\n",
        "load(\"foo.bzl\", a=\"A\", \"B\")\n",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:527 NodePrinterTest.varStatement
#[test]
fn var_statement() {
    let o = type_syntax();
    assert_stmt_indented_pretty_matches(o, "x : T", "  x : T\n");
    assert_stmt_tostring_matches(o, "x : T\n", "x : T\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:534 NodePrinterTest.returnStatement
#[test]
fn return_statement() {
    assert_stmt_indented_pretty_matches(D, "return \"foo\"", "  return \"foo\"\n");
    assert_stmt_tostring_matches(D, "return \"foo\"", "return \"foo\"\n");

    assert_stmt_indented_pretty_matches(D, "return None", "  return None\n");
    assert_stmt_tostring_matches(D, "return None", "return None\n");

    assert_stmt_indented_pretty_matches(D, "return", "  return\n");
    assert_stmt_tostring_matches(D, "return", "return\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:548 NodePrinterTest.file
#[test]
fn file() {
    let node = parse_file_ok(D, "print(x)\nprint(y)");
    let mut buf = String::new();
    NodePrinter::with_indent(&mut buf, 1).print_file_node(&node.statements);
    assert_eq!(buf, "  print(x)\n  print(y)\n");
    assert_eq!(
        file_to_string(&node.statements),
        "<StarlarkFile with 2 statements>"
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:560 NodePrinterTest.comment
#[test]
fn comment() {
    let r = parse_file("", "# foo\nexpr # bar", JavaOptions::DEFAULT);
    let c0 = &r.comments[0];
    let mut buf = String::new();
    NodePrinter::with_indent(&mut buf, 1).print_comment_node(c0);
    assert_eq!(buf, "  # foo");
    assert_eq!(c0.to_string(), "# foo");
    let c1 = &r.comments[1];
    let mut buf = String::new();
    NodePrinter::with_indent(&mut buf, 1).print_comment_node(c1);
    assert_eq!(buf, "  # bar");
    assert_eq!(c1.to_string(), "# bar");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:45 NodePrinterTest.parseExpression
fn parse_expression(options: JavaOptions, source: &str) -> Expr {
    match parse_expression_node("", source, options) {
        Ok(e) => e,
        Err(errors) => {
            let texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
            panic!("syntax errors in {source:?}: {texts:?}")
        }
    }
}

/// Parses `source` as an expression; its pretty print must be `expected`.
// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:77 NodePrinterTest.assertExprPrettyMatches
fn assert_expr_pretty_matches(options: JavaOptions, source: &str, expected: &str) {
    let node = parse_expression(options, source);
    let mut buf = String::new();
    NodePrinter::new(&mut buf).print_expr_node(&node);
    assert_eq!(buf, expected);
}

/// Parses `source` as an expression; its `toString` must be `expected`.
// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:87 NodePrinterTest.assertExprTostringMatches
fn assert_expr_tostring_matches(options: JavaOptions, source: &str, expected: &str) {
    let node = parse_expression(options, source);
    assert_eq!(expr_to_string(&node), expected);
}

/// Parses `source` as an expression; both its pretty print and its `toString` must be `source`.
// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:97 NodePrinterTest.assertExprBothRoundTrip
fn assert_expr_both_round_trip(source: &str) {
    assert_expr_pretty_matches(D, source, source);
    assert_expr_tostring_matches(D, source, source);
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:125 NodePrinterTest.abstractComprehension
#[test]
fn abstract_comprehension() {
    // Both the dict and the list comprehension.
    assert_expr_both_round_trip("[z for y in x if True for z in y]");
    assert_expr_both_round_trip("{z: x for y in x if True for z in y}");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:132 NodePrinterTest.binaryOperatorExpression
#[test]
fn binary_operator_expression() {
    assert_expr_pretty_matches(D, "1 + 2", "(1 + 2)");
    assert_expr_tostring_matches(D, "1 + 2", "1 + 2");

    assert_expr_pretty_matches(D, "1 + (2 * 3)", "(1 + (2 * 3))");
    assert_expr_tostring_matches(D, "1 + (2 * 3)", "1 + 2 * 3");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:141 NodePrinterTest.conditionalExpression
#[test]
fn conditional_expression() {
    assert_expr_both_round_trip("1 if True else 2");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:146 NodePrinterTest.dictExpression
#[test]
fn dict_expression() {
    assert_expr_both_round_trip("{1: \"a\", 2: \"b\"}");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:151 NodePrinterTest.dotExpression
#[test]
fn dot_expression() {
    assert_expr_both_round_trip("o.f");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:156 NodePrinterTest.funcallExpression
#[test]
fn funcall_expression() {
    assert_expr_both_round_trip("f()");
    assert_expr_both_round_trip("f(a)");
    assert_expr_both_round_trip("f(a, b = B, c = C, *d, **e)");
    assert_expr_both_round_trip("o.f()");
    assert_expr_both_round_trip("f(1 + 1)");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:165 NodePrinterTest.identifier
#[test]
fn identifier() {
    assert_expr_both_round_trip("foo");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:170 NodePrinterTest.indexExpression
#[test]
fn index_expression() {
    assert_expr_both_round_trip("a[i]");
    assert_expr_both_round_trip("a[(1,)]");
    assert_expr_pretty_matches(D, "a[1,2]", "a[(1, 2)]");
    assert_expr_tostring_matches(D, "a[1,2]", "a[(1, 2)]");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:178 NodePrinterTest.integerLiteral
#[test]
fn integer_literal() {
    assert_expr_both_round_trip("5");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:183 NodePrinterTest.listLiteralShort
#[test]
fn list_literal_short() {
    assert_expr_both_round_trip("[]");
    assert_expr_both_round_trip("[5]");
    assert_expr_both_round_trip("[5, 6]");
    assert_expr_both_round_trip("()");
    assert_expr_both_round_trip("(5,)");
    assert_expr_both_round_trip("(5, 6)");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:193 NodePrinterTest.listLiteralLong
#[test]
fn list_literal_long() {
    // Enough elements for the abbreviated toString form.
    assert_expr_pretty_matches(D, "[1, 2, 3, 4, 5, 6]", "[1, 2, 3, 4, 5, 6]");
    assert_expr_tostring_matches(D, "[1, 2, 3, 4, 5, 6]", "[1, 2, 3, 4, +2 more]");

    assert_expr_pretty_matches(D, "(1, 2, 3, 4, 5, 6)", "(1, 2, 3, 4, 5, 6)");
    assert_expr_tostring_matches(D, "(1, 2, 3, 4, 5, 6)", "(1, 2, 3, 4, +2 more)");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:203 NodePrinterTest.listLiteralNested
#[test]
fn list_literal_nested() {
    // The pretty print does not abbreviate the inner list.
    assert_expr_pretty_matches(
        D,
        "[1, 2, 3, [10, 20, 30, 40, 50, 60], 4, 5, 6]",
        "[1, 2, 3, [10, 20, 30, 40, 50, 60], 4, 5, 6]",
    );
    // The toString form matters less.
    assert_expr_tostring_matches(
        D,
        "[1, 2, 3, [10, 20, 30, 40, 50, 60], 4, 5, 6]",
        "[1, 2, 3, +4 more]",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:214 NodePrinterTest.sliceExpression
#[test]
fn slice_expression() {
    assert_expr_both_round_trip("a[b:c:d]");
    assert_expr_both_round_trip("a[b:c]");
    assert_expr_both_round_trip("a[b:]");
    assert_expr_both_round_trip("a[:c:d]");
    assert_expr_both_round_trip("a[:c]");
    assert_expr_both_round_trip("a[::d]");
    assert_expr_both_round_trip("a[:]");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:225 NodePrinterTest.stringLiteral
#[test]
fn string_literal() {
    assert_expr_both_round_trip("\"foo\"");
    assert_expr_both_round_trip("\"quo\\\"ted\"");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:231 NodePrinterTest.unaryOperatorExpression
#[test]
fn unary_operator_expression() {
    assert_expr_pretty_matches(D, "not True", "not (True)");
    assert_expr_tostring_matches(D, "not True", "not True");
    assert_expr_pretty_matches(D, "-5", "-(5)");
    assert_expr_tostring_matches(D, "-5", "-5");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:395 NodePrinterTest.ellipsisExpression
#[test]
fn ellipsis_expression() {
    let o = JavaOptions {
        allow_type_syntax: true,
        tolerate_invalid_type_expressions: true,
        ..JavaOptions::DEFAULT
    };
    // The type expression is wrapped in a `def`, not a `type`: the latter's toString has its own
    // "..." placeholder.
    assert_stmt_tostring_matches(
        o,
        "def f(x:Callable[...,int]): pass",
        "def f(x: Callable[(..., int)]): ...\n",
    );
    assert_stmt_indented_pretty_matches(o, "type x=...", "  type x = ...\n");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:406 NodePrinterTest.castExpression
#[test]
fn cast_expression() {
    let o = type_syntax();
    assert_expr_pretty_matches(o, "cast(list[int]|str,x+y)", "cast(list[int] | str, x + y)");
    assert_expr_tostring_matches(o, "cast(set|None,bar(),)", "cast(set | None, bar())");
}

// Java: src/test/java/net/starlark/java/syntax/NodePrinterTest.java:413 NodePrinterTest.isinstanceExpression
#[test]
fn isinstance_expression() {
    let o = type_syntax();
    assert_expr_pretty_matches(
        o,
        "isinstance(x+y, list|tuple)",
        "isinstance(x + y, list | tuple)",
    );
    assert_expr_tostring_matches(o, "isinstance(foo(), T[U],)", "isinstance(foo(), T[U])");
}
