//! Tests of the default traversal of the Java-style syntax tree,
//! `blaze_starlark::syntax::java::node_visitor`.
//!
//! Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java, all 11 of its methods.

use blaze_starlark::syntax::java::JavaOptions;
use blaze_starlark::syntax::java::ParsedFile;
use blaze_starlark::syntax::java::ast::Ident;
use blaze_starlark::syntax::java::node_visitor::NodeVisitor;
use blaze_starlark::syntax::java::parse_file;

/// Java `FileOptions.builder().allowTypeSyntax(true).build()`, the test's default.
fn type_syntax() -> JavaOptions {
    JavaOptions {
        allow_type_syntax: true,
        ..JavaOptions::DEFAULT
    }
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:32 NodeVisitorTest.parse
fn parse(options: JavaOptions, source: &str) -> ParsedFile {
    let file = parse_file("", source, options);
    let errors: Vec<String> = file.errors.iter().map(ToString::to_string).collect();
    assert!(errors.is_empty(), "syntax errors: {errors:?}");
    file
}

/// Records every identifier in the order seen, duplicates included.
// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:42 NodeVisitorTest.IdentGatherer
#[derive(Default)]
struct IdentGatherer {
    idents: Vec<String>,
    skip_non_symbol_identifiers: bool,
}

impl IdentGatherer {
    // Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:45 NodeVisitorTest.IdentGatherer.skippingNonSymbolIdentifiers
    fn skipping_non_symbol_identifiers() -> IdentGatherer {
        IdentGatherer {
            skip_non_symbol_identifiers: true,
            ..IdentGatherer::default()
        }
    }
}

impl<'t> NodeVisitor<'t> for IdentGatherer {
    fn skip_non_symbol_identifiers(&self) -> bool {
        self.skip_non_symbol_identifiers
    }

    // Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:53 NodeVisitorTest.IdentGatherer.visit
    fn visit_ident(&mut self, ident: &'t Ident) {
        self.idents.push(ident.name.clone());
    }
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:62 NodeVisitorTest.assertIdentsAre
fn assert_idents_are_with(
    options: JavaOptions,
    mut visitor: IdentGatherer,
    src: &str,
    expected_idents: &str,
) {
    let file = parse(options, src);
    visitor.visit_file(&file);
    let expected: Vec<&str> = expected_idents.split(' ').collect();
    assert_eq!(visitor.idents, expected);
}

fn assert_idents_are(src: &str, expected_idents: &str) {
    assert_idents_are_with(
        type_syntax(),
        IdentGatherer::default(),
        src,
        expected_idents,
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:70 NodeVisitorTest.blockAndSimpleStatements
#[test]
fn block_and_simple_statements() {
    assert_idents_are(
        "load(\"...\", \"a\", b=\"c\")\n\
         d = e\n\
         f\n\
         pass\n\
         g, h[i] = j + 1 + \"xyz\" + 0.0\n",
        // "c" is left out: the original name of a load binding is not visited.
        "a b d e f g h i j",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:84 NodeVisitorTest.controlStatements
#[test]
fn control_statements() {
    assert_idents_are(
        "for a in b:\n  if c:\n    break\n  else:\n    continue\n",
        "a b c",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:97 NodeVisitorTest.simpleExpressions
#[test]
fn simple_expressions() {
    assert_idents_are(
        "a + b if c else d.e\n{f: g, h: [i, j]}\nnot k[l:m]\n",
        "a b c d e f g h i j k l m",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:108 NodeVisitorTest.comprehensions
#[test]
fn comprehensions() {
    assert_idents_are(
        "[a for b, c in d if e for f in {g: h for i in j}]\n",
        "a b c d e f g h i j",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:117 NodeVisitorTest.calls
#[test]
fn calls() {
    assert_idents_are("a(b, c=d, *e, **f)\n", "a b c d e f");
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:126 NodeVisitorTest.functionDefs
#[test]
fn function_defs() {
    assert_idents_are("def a(b, c=d, *e, **f):\n  g\n", "a b c d e f g");
    assert_idents_are("def a(*, b, c=d):\n  return\n", "a b c d");
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:142 NodeVisitorTest.typeAnnotations
#[test]
fn type_annotations() {
    assert_idents_are(
        "def a[b, c](d : e[f], g: h) -> i:\n  pass\n",
        "a b c d e f g h i",
    );
    assert_idents_are("a : b\nc : d = e\n", "a b c d e");
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:159 NodeVisitorTest.typeDeclarations
#[test]
fn type_declarations() {
    assert_idents_are("type a[b, c] = d\n", "a b c d");
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:168 NodeVisitorTest.ellipsis
#[test]
fn ellipsis() {
    let options = JavaOptions {
        allow_type_syntax: true,
        tolerate_invalid_type_expressions: true,
        ..JavaOptions::DEFAULT
    };
    assert_idents_are_with(
        options,
        IdentGatherer::default(),
        "def a() -> ...:\n  pass\n",
        "a",
    );
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:181 NodeVisitorTest.typeOperations
#[test]
fn type_operations() {
    assert_idents_are("cast(a, b)\nisinstance(c, d)\n", "a b c d");
}

// Java: src/test/java/net/starlark/java/syntax/NodeVisitorTest.java:191 NodeVisitorTest.skipNonSymbolIdentifiers
#[test]
fn skip_non_symbol_identifiers() {
    assert_idents_are_with(
        type_syntax(),
        IdentGatherer::skipping_non_symbol_identifiers(),
        "load(\"...\", a=\"b\")\nc(d=e.f)\n",
        // No b, no d, no f.
        "a c e",
    );
    assert_idents_are_with(
        type_syntax(),
        IdentGatherer::skipping_non_symbol_identifiers(),
        "def a(b, c=d):\n  pass\n",
        // A keyword parameter's identifier ("c") is still visited.
        "a b c d",
    );
}
