//! Tests of the Java-style Starlark scanner, `blaze_starlark::syntax::java::lexer`.
//!
//! Java: src/test/java/net/starlark/java/syntax/LexerTest.java (all 35 tests). The helpers
//! below are the test class's private helpers. `testStringLiteralUnquote` is `#[ignore]`:
//! `StringLiteral.unquote` has no Rust port yet.

use blaze_starlark::syntax::java::FileLocations;
use blaze_starlark::syntax::java::JavaOptions;
use blaze_starlark::syntax::java::ast::java_double_to_string;
use blaze_starlark::syntax::java::lexer::{Lexer, OffsetError, TokenKind, TokenValue};

/// Java `Enum.name()` of each `TokenKind` constant (TokenKind.java:19-117, same order).
fn name(kind: TokenKind) -> &'static str {
    use TokenKind::*;
    match kind {
        Ampersand => "AMPERSAND",
        AmpersandEquals => "AMPERSAND_EQUALS",
        And => "AND",
        As => "AS",
        Assert => "ASSERT",
        Break => "BREAK",
        Caret => "CARET",
        CaretEquals => "CARET_EQUALS",
        Cast => "CAST",
        Class => "CLASS",
        Colon => "COLON",
        Comma => "COMMA",
        Continue => "CONTINUE",
        Def => "DEF",
        Del => "DEL",
        DocCommentBlock => "DOC_COMMENT_BLOCK",
        DocCommentTrailing => "DOC_COMMENT_TRAILING",
        Dot => "DOT",
        Elif => "ELIF",
        Ellipsis => "ELLIPSIS",
        Else => "ELSE",
        Eof => "EOF",
        Equals => "EQUALS",
        EqualsEquals => "EQUALS_EQUALS",
        Except => "EXCEPT",
        Finally => "FINALLY",
        Float => "FLOAT",
        For => "FOR",
        From => "FROM",
        Global => "GLOBAL",
        Greater => "GREATER",
        GreaterEquals => "GREATER_EQUALS",
        GreaterGreater => "GREATER_GREATER",
        GreaterGreaterEquals => "GREATER_GREATER_EQUALS",
        Identifier => "IDENTIFIER",
        If => "IF",
        Illegal => "ILLEGAL",
        Import => "IMPORT",
        In => "IN",
        Indent => "INDENT",
        Int => "INT",
        Is => "IS",
        IsInstance => "ISINSTANCE",
        Lambda => "LAMBDA",
        LBrace => "LBRACE",
        LBracket => "LBRACKET",
        Less => "LESS",
        LessEquals => "LESS_EQUALS",
        LessLess => "LESS_LESS",
        LessLessEquals => "LESS_LESS_EQUALS",
        Load => "LOAD",
        LParen => "LPAREN",
        Minus => "MINUS",
        MinusEquals => "MINUS_EQUALS",
        Newline => "NEWLINE",
        Nonlocal => "NONLOCAL",
        Not => "NOT",
        NotEquals => "NOT_EQUALS",
        NotIn => "NOT_IN",
        Or => "OR",
        Outdent => "OUTDENT",
        Pass => "PASS",
        Percent => "PERCENT",
        PercentEquals => "PERCENT_EQUALS",
        Pipe => "PIPE",
        PipeEquals => "PIPE_EQUALS",
        Plus => "PLUS",
        PlusEquals => "PLUS_EQUALS",
        Raise => "RAISE",
        RArrow => "RARROW",
        RBrace => "RBRACE",
        RBracket => "RBRACKET",
        Return => "RETURN",
        RParen => "RPAREN",
        Semi => "SEMI",
        Slash => "SLASH",
        SlashEquals => "SLASH_EQUALS",
        SlashSlash => "SLASH_SLASH",
        SlashSlashEquals => "SLASH_SLASH_EQUALS",
        Star => "STAR",
        StarEquals => "STAR_EQUALS",
        StarStar => "STAR_STAR",
        String => "STRING",
        Tilde => "TILDE",
        Try => "TRY",
        While => "WHILE",
        With => "WITH",
        Yield => "YIELD",
    }
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:51 LexerTest.Token
struct Token {
    kind: TokenKind,
    start: usize,
    end: usize,
    value: TokenValue,
}

/// The value as Java prints it (`Object.toString` of the token's value); `None` for `null`.
fn value_string(value: &TokenValue) -> Option<String> {
    match value {
        TokenValue::None => None,
        TokenValue::Str(s) | TokenValue::Int(s) => Some(s.clone()),
        TokenValue::Float(d) => Some(java_double_to_string(*d)),
        TokenValue::DocComments { text, .. } => Some(text.clone()),
    }
}

/// The state of one Java test instance: the scanner's options and its errors.
struct LexerTest {
    errors: Vec<OffsetError>,
    locs: Option<FileLocations>,
    options: JavaOptions,
}

impl LexerTest {
    fn new() -> LexerTest {
        LexerTest {
            errors: Vec::new(),
            locs: None,
            options: JavaOptions::DEFAULT,
        }
    }

    // Java: src/test/java/net/starlark/java/syntax/LexerTest.java:65 LexerTest.allTokens
    // (with createLexer, :45)
    fn tokens(&mut self, input: &str) -> Vec<Token> {
        let chars: Vec<char> = input.chars().collect();
        let mut line_starts = vec![0];
        for (i, c) in chars.iter().enumerate() {
            if *c == '\n' {
                line_starts.push(i + 1);
            }
        }
        self.errors.clear();
        self.locs = Some(FileLocations::new("", &chars));
        let mut lexer = Lexer::new(&chars, &line_starts, self.options);
        let mut result = Vec::new();
        loop {
            lexer.next_token(&mut self.errors);
            result.push(Token {
                kind: lexer.kind,
                start: lexer.start,
                end: lexer.end,
                value: lexer.value.clone(),
            });
            if lexer.kind == TokenKind::Eof {
                break;
            }
        }
        result
    }

    // Java: src/test/java/net/starlark/java/syntax/LexerTest.java:88 LexerTest.linenums
    fn linenums(&mut self, input: &str) -> String {
        let tokens = self.tokens(input);
        let locs = self.locs.as_ref().unwrap();
        tokens
            .iter()
            .map(|t| locs.location(t.start).line.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }

    // Java: src/test/java/net/starlark/java/syntax/LexerTest.java:121 LexerTest.check
    fn check(&mut self, src: &str, want_tokens: &str) {
        let tokens = self.tokens(src);
        assert_eq!(values(&tokens), want_tokens, "tokens of {src:?}");
        assert!(
            self.errors.is_empty(),
            "errors of {src:?}: {:?}",
            self.errors
        );
    }

    // Java: src/test/java/net/starlark/java/syntax/LexerTest.java:129 LexerTest.checkErrors
    fn check_errors(&mut self, src: &str, want_tokens: &str, want_errors: &[&str]) {
        let tokens = self.tokens(src);
        assert_eq!(values(&tokens), want_tokens, "tokens of {src:?}");
        let locs = self.locs.as_ref().unwrap();
        let got_errors: Vec<String> = self
            .errors
            .iter()
            .map(|err| {
                let loc = locs.location(err.offset);
                let mut msg = format!("{}^ {}", spaces(loc.column - 1), err.message);
                if loc.line != 1 {
                    msg = format!("{msg} (line {})", loc.line);
                }
                msg
            })
            .collect();
        assert_eq!(got_errors, want_errors, "errors of {src:?}");
    }
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:105 LexerTest.values
fn values(tokens: &[Token]) -> String {
    let mut buffer = String::new();
    for token in tokens {
        if !buffer.is_empty() {
            buffer.push(' ');
        }
        buffer.push_str(name(token.kind));
        if let Some(v) = value_string(&token.value) {
            buffer.push('(');
            buffer.push_str(&v);
            buffer.push(')');
        }
    }
    buffer
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:143 LexerTest.spaces
fn spaces(n: usize) -> String {
    " ".repeat(n)
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:151 LexerTest.positions
fn positions(tokens: &[Token]) -> String {
    tokens
        .iter()
        .map(|t| format!("[{},{})", t.start, t.end))
        .collect::<Vec<_>>()
        .join(" ")
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:215 LexerTest.zeroes
fn zeroes(n: usize) -> String {
    "0".repeat(n)
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:163 LexerTest.testBasics1
#[test]
fn test_basics1() {
    let mut t = LexerTest::new();
    t.check_errors(
        "wiz) ",
        "IDENTIFIER(wiz) RPAREN NEWLINE EOF",
        &["   ^ indentation error"],
    );
    t.check_errors(
        "wiz )",
        "IDENTIFIER(wiz) RPAREN NEWLINE EOF",
        &["    ^ indentation error"],
    );
    t.check_errors(
        " wiz)",
        "INDENT IDENTIFIER(wiz) RPAREN NEWLINE OUTDENT NEWLINE EOF",
        &["    ^ indentation error"],
    );
    t.check_errors(
        " wiz ) ",
        "INDENT IDENTIFIER(wiz) RPAREN NEWLINE OUTDENT NEWLINE EOF",
        &["     ^ indentation error"],
    );
    t.check_errors(
        "wiz\t)",
        "IDENTIFIER(wiz) RPAREN NEWLINE EOF",
        &["    ^ indentation error"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:187 LexerTest.testBasics2
#[test]
fn test_basics2() {
    let mut t = LexerTest::new();
    t.check_errors(")", "RPAREN NEWLINE EOF", &["^ indentation error"]);
    t.check_errors(
        " )",
        "INDENT RPAREN NEWLINE OUTDENT NEWLINE EOF",
        &[" ^ indentation error"],
    );
    t.check_errors(
        " ) ",
        "INDENT RPAREN NEWLINE OUTDENT NEWLINE EOF",
        &[" ^ indentation error"],
    );
    t.check_errors(") ", "RPAREN NEWLINE EOF", &["^ indentation error"]);
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:207 LexerTest.testBasics3
#[test]
fn test_basics3() {
    let mut t = LexerTest::new();
    t.check("123#456\n789", "INT(123) NEWLINE INT(789) NEWLINE EOF");
    t.check("123 #456\n789", "INT(123) NEWLINE INT(789) NEWLINE EOF");
    t.check("123#456 \n789", "INT(123) NEWLINE INT(789) NEWLINE EOF");
    t.check(
        "123#456\n 789",
        "INT(123) NEWLINE INDENT INT(789) NEWLINE OUTDENT NEWLINE EOF",
    );
    t.check("123#456\n789 ", "INT(123) NEWLINE INT(789) NEWLINE EOF");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:220 LexerTest.testBasics4
#[test]
fn test_basics4() {
    let mut t = LexerTest::new();
    t.check("", "NEWLINE EOF");
    t.check("# foo", "NEWLINE EOF");
    t.check("1 2 3 4", "INT(1) INT(2) INT(3) INT(4) NEWLINE EOF");
    t.check("1.234", "FLOAT(1.234) NEWLINE EOF");
    t.check(
        "foo(bar, wiz)",
        "IDENTIFIER(foo) LPAREN IDENTIFIER(bar) COMMA IDENTIFIER(wiz) RPAREN NEWLINE EOF",
    );
    t.check(
        &format!("1.0e308 1{}.0", zeroes(308)),
        "FLOAT(1.0E308) FLOAT(1.0E308) NEWLINE EOF",
    );
    t.check_errors(
        &format!("1.0e309 1{}.0", zeroes(309)),
        "FLOAT(Infinity) FLOAT(Infinity) NEWLINE EOF",
        &[
            "^ floating-point literal too large",
            "        ^ floating-point literal too large",
        ],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:237 LexerTest.testNoWhiteSpaceBetweenTokens
#[test]
fn test_no_white_space_between_tokens() {
    let mut t = LexerTest::new();
    t.check("6or()", "INT(6) OR LPAREN RPAREN NEWLINE EOF");
    t.check(
        "0in(''and[])",
        "INT(0) IN LPAREN STRING() AND LBRACKET RBRACKET RPAREN NEWLINE EOF",
    );
    t.check_errors(
        "0or()",
        "INT(0) IDENTIFIER(r) LPAREN RPAREN NEWLINE EOF",
        &["^ invalid base-8 integer literal: 0o"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:248 LexerTest.testNonAsciiIdentifiers
#[test]
fn test_non_ascii_identifiers() {
    let mut t = LexerTest::new();
    t.check_errors(
        "ümlaut",
        "IDENTIFIER(mlaut) NEWLINE EOF",
        &["^ invalid character: 'ü'"],
    );
    t.check_errors(
        "umläut",
        "IDENTIFIER(uml) IDENTIFIER(ut) NEWLINE EOF",
        &["   ^ invalid character: 'ä'"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:260 LexerTest.testCrLf
#[test]
fn test_cr_lf() {
    let mut t = LexerTest::new();
    t.check("\r\n\r\n", "NEWLINE EOF");
    t.check("\r\n\r1\r\r\n", "INT(1) NEWLINE EOF");
    t.check("# foo\r\n# bar\r\n", "NEWLINE EOF");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:267 LexerTest.testIntegers
#[test]
fn test_integers() {
    let mut t = LexerTest::new();
    // decimal
    t.check("12345-", "INT(12345) MINUS NEWLINE EOF");

    // octal
    t.check("0o12345-", "INT(5349) MINUS NEWLINE EOF");
    t.check("0O77", "INT(63) NEWLINE EOF");
    t.check("0o1o2349-", "INT(1) IDENTIFIER(o2349) MINUS NEWLINE EOF");
    t.check_errors(
        "0o12349-",
        "INT(0) MINUS NEWLINE EOF",
        &["^ invalid base-8 integer literal: 0o12349"],
    );
    t.check_errors(
        "0o",
        "INT(0) NEWLINE EOF",
        &["^ invalid base-8 integer literal: 0o"],
    );
    t.check_errors(
        "012345",
        "INT(0) NEWLINE EOF",
        &["^ invalid octal literal: 012345 (use '0o12345')"],
    );

    // hexadecimal (uppercase)
    t.check("0X12345F-", "INT(1193055) MINUS NEWLINE EOF");

    // hexadecimal (lowercase)
    t.check("0x12345f-", "INT(1193055) MINUS NEWLINE EOF");

    // hexadecimal (lowercase); the "g" ends the token
    t.check("0x12345g-", "INT(74565) IDENTIFIER(g) MINUS NEWLINE EOF");

    // long
    t.check(
        "1234567890 0x123456789ABCDEF",
        "INT(1234567890) INT(81985529216486895) NEWLINE EOF",
    );
    // big
    t.check(
        "123456789123456789123456789 0xABCDEFABCDEFABCDEFABCDEFABCDEF",
        "INT(123456789123456789123456789) INT(892059645479943313385225296292859375) NEWLINE EOF",
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:311 LexerTest.testNumbersAndDot
#[test]
fn test_numbers_and_dot() {
    let mut t = LexerTest::new();
    t.check("0", "INT(0) NEWLINE EOF");
    t.check("0.", "FLOAT(0.0) NEWLINE EOF");
    t.check(".0", "FLOAT(0.0) NEWLINE EOF");
    t.check_errors("1e", "FLOAT(0.0) NEWLINE EOF", &["^ invalid float literal"]);
    t.check_errors(
        "1e+x",
        "FLOAT(0.0) IDENTIFIER(x) NEWLINE EOF",
        &["^ invalid float literal"],
    );
    t.check("1e1", "FLOAT(10.0) NEWLINE EOF");
    t.check(".e1", "DOT IDENTIFIER(e1) NEWLINE EOF");
    t.check("1.e1", "FLOAT(10.0) NEWLINE EOF");
    t.check("1.e+1", "FLOAT(10.0) NEWLINE EOF");
    t.check("1.e-1", "FLOAT(0.1) NEWLINE EOF");

    t.check("1.2345", "FLOAT(1.2345) NEWLINE EOF");
    t.check("1.2.345", "FLOAT(1.2) FLOAT(0.345) NEWLINE EOF");

    t.check("1.0E10", "FLOAT(1.0E10) NEWLINE EOF");
    t.check("1.03E-10", "FLOAT(1.03E-10) NEWLINE EOF");

    t.check(". 123", "DOT INT(123) NEWLINE EOF");
    t.check(".123", "FLOAT(0.123) NEWLINE EOF");
    t.check(".abc", "DOT IDENTIFIER(abc) NEWLINE EOF");

    t.check("foo.123", "IDENTIFIER(foo) FLOAT(0.123) NEWLINE EOF");
    t.check("foo.bcd", "IDENTIFIER(foo) DOT IDENTIFIER(bcd) NEWLINE EOF"); // 'b' are hex chars
    t.check("foo.xyz", "IDENTIFIER(foo) DOT IDENTIFIER(xyz) NEWLINE EOF");

    t.check("..", "DOT DOT NEWLINE EOF");
    t.check("...", "ELLIPSIS NEWLINE EOF");
    t.check("....", "ELLIPSIS DOT NEWLINE EOF"); // ellipsis is consumed greedily before dot
    t.check(".......", "ELLIPSIS ELLIPSIS DOT NEWLINE EOF");
    t.check(". . . ", "DOT DOT DOT NEWLINE EOF");

    t.check("1...", "FLOAT(1.0) DOT DOT NEWLINE EOF");
    t.check("1...1", "FLOAT(1.0) DOT FLOAT(0.1) NEWLINE EOF");
    t.check("1....1", "FLOAT(1.0) ELLIPSIS INT(1) NEWLINE EOF");
    t.check(
        "foo...bcd",
        "IDENTIFIER(foo) ELLIPSIS IDENTIFIER(bcd) NEWLINE EOF",
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:356 LexerTest.testStringDelimiters
#[test]
fn test_string_delimiters() {
    let mut t = LexerTest::new();
    t.check("\"foo\"", "STRING(foo) NEWLINE EOF");
    t.check("'foo'", "STRING(foo) NEWLINE EOF");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:362 LexerTest.testQuotesInStrings
#[test]
fn test_quotes_in_strings() {
    let mut t = LexerTest::new();
    t.check("'foo\\'bar'", "STRING(foo'bar) NEWLINE EOF");
    t.check("\"foo'bar\"", "STRING(foo'bar) NEWLINE EOF");
    t.check("'foo\"bar'", "STRING(foo\"bar) NEWLINE EOF");
    t.check("\"foo\\\"bar\"", "STRING(foo\"bar) NEWLINE EOF");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:370 LexerTest.testStringEscapes
#[test]
fn test_string_escapes() {
    let mut t = LexerTest::new();
    t.check(
        "'a\\tb\\nc\\rd\\fe\\vf\\ag\\bh'",
        "STRING(a\tb\nc\rd\u{c}e\u{b}f\u{7}g\u{8}h) NEWLINE EOF",
    ); // \t \r \n \f \v \a \b
    t.check_errors(
        "'x\\hx'",
        "STRING(x\\hx) NEWLINE EOF",
        &["   ^ invalid escape sequence: \\h. Use '\\\\' to insert '\\'."],
    );
    t.check_errors(
        "'\\$$'",
        "STRING(\\$$) NEWLINE EOF",
        &["  ^ invalid escape sequence: \\$. Use '\\\\' to insert '\\'."],
    );
    t.check("'a\\\nb'", "STRING(ab) NEWLINE EOF"); // escape end of line
    t.check_errors(
        "\"ab\\ucd\"",
        "STRING(ab\\ucd) NEWLINE EOF",
        &["    ^ invalid escape sequence: \\u. Use '\\\\' to insert '\\'."],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:390 LexerTest.testEscapedCrlfInString
#[test]
fn test_escaped_crlf_in_string() {
    let mut t = LexerTest::new();
    t.check("'a\\\r\nb'", "STRING(ab) NEWLINE EOF");
    t.check("\"a\\\r\nb\"", "STRING(ab) NEWLINE EOF");
    t.check("\"\"\"a\\\r\nb\"\"\"", "STRING(ab) NEWLINE EOF");
    t.check("'''a\\\r\nb'''", "STRING(ab) NEWLINE EOF");
    t.check("r'a\\\r\nb'", "STRING(a\\\nb) NEWLINE EOF");
    t.check("r\"a\\\r\nb\"", "STRING(a\\\nb) NEWLINE EOF");
    t.check("r\"a\\\r\n\\\nb\"", "STRING(a\\\n\\\nb) NEWLINE EOF");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:401 LexerTest.testRawString
#[test]
fn test_raw_string() {
    let mut t = LexerTest::new();
    t.check("r'abcd'", "STRING(abcd) NEWLINE EOF");
    t.check("r\"abcd\"", "STRING(abcd) NEWLINE EOF");
    t.check("r'a\\tb\\nc\\rd'", "STRING(a\\tb\\nc\\rd) NEWLINE EOF"); // r'a\tb\nc\rd'
    t.check("r\"a\\\"\"", "STRING(a\\\") NEWLINE EOF"); // r"a\""
    t.check("r'a\\\\b'", "STRING(a\\\\b) NEWLINE EOF"); // r'a\\b'
    t.check("r'ab'r", "STRING(ab) IDENTIFIER(r) NEWLINE EOF");

    // Unclosed raw string
    t.check_errors(
        "+ r'\\'", // r'\'
        "PLUS STRING(\\') NEWLINE EOF",
        &["  ^ unclosed string literal"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:417 LexerTest.testTripleRawString
#[test]
fn test_triple_raw_string() {
    let mut t = LexerTest::new();
    // r'''a\ncd'''
    t.check("r'''ab\\ncd'''", "STRING(ab\\ncd) NEWLINE EOF");
    // r"""ab
    // cd"""
    t.check("\"\"\"ab\ncd\"\"\"", "STRING(ab\ncd) NEWLINE EOF");

    // Unclosed raw string
    t.check_errors(
        "r'''\\'''", // r'''\'''
        "STRING(\\''') NEWLINE EOF",
        &["^ unclosed string literal"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:432 LexerTest.testOctalEscapes
#[test]
fn test_octal_escapes() {
    let mut t = LexerTest::new();
    t.check(
        "'\\0 \\1 \\11 \\77 \\111 \\1111 \\377'",
        "STRING(\0 \u{1} \t \u{3f} I I1 \u{ff}) NEWLINE EOF",
    );
    // Boundaries: a non-octal char, the end of input.
    t.check("'\\1b \\1'", "STRING(\u{1}b \u{1}) NEWLINE EOF");
    // The first digit is out of range.
    t.check_errors(
        "'\\800'",
        "STRING(\\800) NEWLINE EOF",
        &["  ^ invalid escape sequence: \\8. Use '\\\\' to insert '\\'."],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:447 LexerTest.testOctalEscapeOutOfRange
#[test]
fn test_octal_escape_out_of_range() {
    let mut t = LexerTest::new();
    // Capped at U+FF.
    t.check_errors(
        "'\\777'",
        "STRING(\u{ff}) NEWLINE EOF",
        &["    ^ octal escape sequence out of range (maximum is \\377)"],
    );
    // The value is masked with 0xFF, not capped.
    t.check_errors(
        "'\\401'",
        "STRING(\u{1}) NEWLINE EOF",
        &["    ^ octal escape sequence out of range (maximum is \\377)"],
    );
    // Multiple errors.
    t.check_errors(
        "'\\401\\402'",
        "STRING(\u{1}\u{2}) NEWLINE EOF",
        &[
            "    ^ octal escape sequence out of range (maximum is \\377)",
            "        ^ octal escape sequence out of range (maximum is \\377)",
        ],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:467 LexerTest.testTripleQuotedStrings
#[test]
fn test_triple_quoted_strings() {
    let mut t = LexerTest::new();
    t.check(
        "\"\"\"a\"b'c \n d\"\"e\"\"\"",
        "STRING(a\"b'c \n d\"\"e) NEWLINE EOF",
    );
    t.check(
        "'''a\"b'c \n d\"\"e'''",
        "STRING(a\"b'c \n d\"\"e) NEWLINE EOF",
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:473 LexerTest.testStringContainingNonAsciiRawCharacter
#[test]
fn test_string_containing_non_ascii_raw_character() {
    let mut t = LexerTest::new();
    // U+80 to U+FF are accepted by default.
    t.check("'\u{80}\u{ff}'", "STRING(\u{80}\u{ff}) NEWLINE EOF");
    // Input chars wider than 8 bits are accepted too.
    t.check("'\u{100}\u{ffff}'", "STRING(\u{100}\u{ffff}) NEWLINE EOF");

    t.options = JavaOptions {
        string_literals_are_ascii_only: true,
        ..JavaOptions::DEFAULT
    };
    // U+7F is ASCII.
    t.check("'\u{7f}'", "STRING(\u{7f}) NEWLINE EOF");
    // From U+80 up: an error, and the token keeps its value (not masked to ASCII).
    t.check_errors(
        "'abc\u{80}xyz'",
        "STRING(abc\u{80}xyz) NEWLINE EOF",
        &["    ^ string literal contains non-ASCII character"],
    );
    t.check_errors(
        "'abc\u{100}xyz'",
        "STRING(abc\u{100}xyz) NEWLINE EOF",
        &["    ^ string literal contains non-ASCII character"],
    );
    // An escape sequence takes the longer path.
    t.check_errors(
        "'abc\u{80}xyz\\n'",
        "STRING(abc\u{80}xyz\n) NEWLINE EOF",
        &["    ^ string literal contains non-ASCII character"],
    );
    // Multiple errors.
    t.check_errors(
        "'\u{80}\u{81}'",
        "STRING(\u{80}\u{81}) NEWLINE EOF",
        &[
            " ^ string literal contains non-ASCII character",
            "  ^ string literal contains non-ASCII character",
        ],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:506 LexerTest.testStringContainingNonAsciiOctalEscapes
#[test]
fn test_string_containing_non_ascii_octal_escapes() {
    let mut t = LexerTest::new();
    // U+80 to U+FF are accepted by default.
    t.check("'\\200\\377'", "STRING(\u{80}\u{ff}) NEWLINE EOF");

    t.options = JavaOptions {
        string_literals_are_ascii_only: true,
        ..JavaOptions::DEFAULT
    };
    // U+7F is ASCII.
    t.check("'\\177'", "STRING(\u{7f}) NEWLINE EOF");
    // U+80 to U+FF: an error, and the token keeps its value (not masked to ASCII).
    t.check_errors(
        "'\\200'",
        "STRING(\u{80}) NEWLINE EOF",
        &["    ^ octal escape sequence denotes non-ASCII character"],
    );
    // The out-of-range error wins over the non-ASCII one; the value is masked to U+FF as
    // without the option.
    t.check_errors(
        "'\\400'",
        "STRING(\0) NEWLINE EOF",
        &["    ^ octal escape sequence out of range (maximum is \\377)"],
    );
    // Multiple errors.
    t.check_errors(
        "'\\200\\201'",
        "STRING(\u{80}\u{81}) NEWLINE EOF",
        &[
            "    ^ octal escape sequence denotes non-ASCII character",
            "        ^ octal escape sequence denotes non-ASCII character",
        ],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:534 LexerTest.testBadChar
#[test]
fn test_bad_char() {
    let mut t = LexerTest::new();
    t.check_errors(
        "a$b",
        "IDENTIFIER(a) IDENTIFIER(b) NEWLINE EOF",
        &[" ^ invalid character: '$'"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:542 LexerTest.testIndentation
#[test]
fn test_indentation() {
    let mut t = LexerTest::new();
    t.check(
        "1\n2\n3",
        "INT(1) NEWLINE INT(2) NEWLINE INT(3) NEWLINE EOF",
    );
    t.check(
        "1\n  2\n  3\n4 ",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE INT(3) NEWLINE OUTDENT INT(4) NEWLINE EOF",
    );
    t.check(
        "1\n  2\n  3",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE INT(3) NEWLINE OUTDENT NEWLINE EOF",
    );
    t.check(
        "1\n  2\n    3",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE INDENT INT(3) NEWLINE OUTDENT OUTDENT NEWLINE EOF",
    );
    t.check(
        "1\n  2\n    3\n  4\n5",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE INDENT INT(3) NEWLINE \
         OUTDENT INT(4) NEWLINE OUTDENT INT(5) NEWLINE EOF",
    );

    t.check_errors(
        "1\n  2\n    3\n   4\n5",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE INDENT INT(3) NEWLINE \
         OUTDENT INT(4) NEWLINE OUTDENT INT(5) NEWLINE EOF",
        &["  ^ indentation error (line 4)"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:567 LexerTest.testIndentationWithTab
#[test]
fn test_indentation_with_tab() {
    let mut t = LexerTest::new();
    t.check_errors(
        "def x():\n\tpass",
        "DEF IDENTIFIER(x) LPAREN RPAREN COLON NEWLINE INDENT PASS NEWLINE OUTDENT NEWLINE EOF",
        &[" ^ Tab characters are not allowed for indentation. Use spaces instead. (line 2)"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:576 LexerTest.testIndentationWithCrLf
#[test]
fn test_indentation_with_cr_lf() {
    let mut t = LexerTest::new();
    t.check(
        "1\r\n  2\r\n",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE OUTDENT NEWLINE EOF",
    );
    t.check(
        "1\r\n  2\r\n\r\n",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE OUTDENT NEWLINE EOF",
    );
    t.check(
        "1\r\n  2\r\n    3\r\n  4\r\n5",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE INDENT INT(3) NEWLINE OUTDENT INT(4) \
         NEWLINE OUTDENT INT(5) NEWLINE EOF",
    );
    t.check(
        "1\r\n  2\r\n\r\n  3\r\n4",
        "INT(1) NEWLINE INDENT INT(2) NEWLINE INT(3) NEWLINE OUTDENT INT(4) NEWLINE EOF",
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:589 LexerTest.testIndentationInsideParens
#[test]
fn test_indentation_inside_parens() {
    let mut t = LexerTest::new();
    // Inside parens, indentation is ignored.
    t.check(
        "1 (\n  2\n    3\n  4\n5",
        "INT(1) LPAREN INT(2) INT(3) INT(4) INT(5) NEWLINE EOF",
    );
    t.check(
        "1 {\n  2\n    3\n  4\n5",
        "INT(1) LBRACE INT(2) INT(3) INT(4) INT(5) NEWLINE EOF",
    );
    t.check(
        "1 [\n  2\n    3\n  4\n5",
        "INT(1) LBRACKET INT(2) INT(3) INT(4) INT(5) NEWLINE EOF",
    );
    t.check(
        "1 [\n  2]\n    3\n    4\n5",
        "INT(1) LBRACKET INT(2) RBRACKET NEWLINE INDENT INT(3) \
         NEWLINE INT(4) NEWLINE OUTDENT INT(5) NEWLINE EOF",
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:601 LexerTest.testIndentationAtEOF
#[test]
fn test_indentation_at_eof() {
    let mut t = LexerTest::new();
    // The matching OUTDENTs come at the end of input.
    t.check("\n  1", "INDENT INT(1) NEWLINE OUTDENT NEWLINE EOF");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:607 LexerTest.testIndentationOnFirstLine
#[test]
fn test_indentation_on_first_line() {
    let mut t = LexerTest::new();
    t.check("    1", "INDENT INT(1) NEWLINE OUTDENT NEWLINE EOF");
    t.check("\n\n    1", "INDENT INT(1) NEWLINE OUTDENT NEWLINE EOF");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:613 LexerTest.testBlankLineIndentation
#[test]
fn test_blank_line_indentation() {
    let mut t = LexerTest::new();
    // Blank and comment-only lines give no NEWLINE or INDENT (every input still ends with
    // NEWLINE EOF).
    t.check("\n      #\n", "NEWLINE EOF");
    t.check("      #", "NEWLINE EOF");
    t.check("      #\n", "NEWLINE EOF");
    t.check("      #comment\n", "NEWLINE EOF");
    t.check(
        "def f(x):\n  # comment\n\n  \n  return x\n",
        "DEF IDENTIFIER(f) LPAREN IDENTIFIER(x) RPAREN COLON NEWLINE \
         INDENT RETURN IDENTIFIER(x) NEWLINE OUTDENT NEWLINE EOF",
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:636 LexerTest.testBackslash
#[test]
fn test_backslash() {
    let mut t = LexerTest::new();
    t.check("a\\\nb", "IDENTIFIER(a) IDENTIFIER(b) NEWLINE EOF");
    t.check("a\\\r\nb", "IDENTIFIER(a) IDENTIFIER(b) NEWLINE EOF");
    t.check(
        "a\\ b",
        "IDENTIFIER(a) ILLEGAL(\\) IDENTIFIER(b) NEWLINE EOF",
    );
    t.check("a(\\\n2)", "IDENTIFIER(a) LPAREN INT(2) RPAREN NEWLINE EOF");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:644 LexerTest.testTokenPositions
#[test]
fn test_token_positions() {
    let mut t = LexerTest::new();
    let tokens = t.tokens("foo(bar, {1: 'quux'}, \"\"\"b\"\"\", r\"\")");
    assert_eq!(
        positions(&tokens),
        // foo (     bar   ,     {      1       :
        "[0,3) [3,4) [4,7) [7,8) [9,10) [10,11) [11,12) \
         [13,19) [19,20) [20,21) [22,29) [29,30) [31,34) [34,35) [35,35) [35,35)" //  'quux'  }       ,       """b""" ,       r""     )       NEWLINE EOF
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:654 LexerTest.testLineNumbers
#[test]
fn test_line_numbers() {
    let mut t = LexerTest::new();
    assert_eq!(
        t.linenums("foo = 1\nbar = 2\n\nwiz = 3"),
        "1 1 1 1 2 2 2 2 4 4 4 4 4"
    );

    t.check_errors(
        "foo = 1\nbar = 2\n\nwiz = $\nbar = 2",
        "IDENTIFIER(foo) EQUALS INT(1) NEWLINE \
         IDENTIFIER(bar) EQUALS INT(2) NEWLINE \
         IDENTIFIER(wiz) EQUALS NEWLINE \
         IDENTIFIER(bar) EQUALS INT(2) NEWLINE EOF",
        &["      ^ invalid character: '$' (line 4)"],
    );

    // An escaped '\n' in a string does not count as a new line.
    let s = "1\n'foo\\nbar'\u{3}";
    t.check_errors(
        s,
        "INT(1) NEWLINE STRING(foo\nbar) NEWLINE EOF",
        &["          ^ invalid character: '\u{3}' (line 2)"],
    );
    assert_eq!(t.linenums(s), "1 1 2 2 2");
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:676 LexerTest.testContainsErrors
#[test]
fn test_contains_errors() {
    let mut t = LexerTest::new();
    t.check("foo", "IDENTIFIER(foo) NEWLINE EOF");
    t.check_errors(
        "f$o",
        "IDENTIFIER(f) IDENTIFIER(o) NEWLINE EOF",
        &[" ^ invalid character: '$'"],
    );
    t.check_errors(
        "+ 'unterminated",
        "PLUS STRING(unterminated) NEWLINE EOF",
        &["  ^ unclosed string literal"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:687 LexerTest.testUnclosedRawStringWithEscapingError
#[test]
fn test_unclosed_raw_string_with_escaping_error() {
    let mut t = LexerTest::new();
    t.check_errors(
        "r'\\",
        "STRING(\\) NEWLINE EOF",
        &["^ unclosed string literal"],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:695 LexerTest.testFirstCharIsTab
#[test]
fn test_first_char_is_tab() {
    let mut t = LexerTest::new();
    t.check_errors(
        "\t",
        "NEWLINE EOF",
        &[" ^ Tab characters are not allowed for indentation. Use spaces instead."],
    );
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:724 LexerTest.testStringLiteralUnquote
#[test]
#[ignore = "owed: StringLiteral.unquote (StringLiteral.java) has no port in blaze_starlark yet"]
fn test_string_literal_unquote() {}
