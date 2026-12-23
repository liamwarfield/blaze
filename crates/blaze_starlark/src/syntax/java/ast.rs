//! The syntax tree of Bazel's Starlark parser, as far as the Resolver and the error texts need it.
//!
//! Java: net/starlark/java/syntax/{Expression,Statement,Argument,Parameter,...}.java. Offsets are
//! char offsets into the file (Java `Node.getStartOffset`).

use super::lexer::TokenKind;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Ident {
    pub name: String,
    pub start: usize,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Ident(Ident),
    Int {
        start: usize,
        value: String,
        /// The token's end: Java's `tokenOffset + raw.length()` (IntLiteral.java:50).
        end: usize,
    },
    Float {
        start: usize,
        value: f64,
        /// The token's end: Java's `tokenOffset + raw.length()` (FloatLiteral.java:45).
        end: usize,
    },
    Str {
        start: usize,
        /// Java `StringLiteral.getValue`: interned per parse, so equal literals of one
        /// file share one string (Parser.intern).
        value: Arc<str>,
        /// Java `StringLiteral.endOffset`.
        end: usize,
    },
    /// `start` is None for an unparenthesized tuple (Java lbracketOffset -1).
    List {
        is_tuple: bool,
        start: Option<usize>,
        elems: Vec<Expr>,
        /// Java `rbracketOffset`; None (Java -1) for an unparenthesized tuple.
        rbracket: Option<usize>,
    },
    Dict {
        start: usize,
        entries: Vec<(Expr, Expr)>,
        /// The offset of the closing token (Java `rbraceOffset`).
        rbrace: usize,
    },
    Comprehension {
        is_dict: bool,
        start: usize,
        body: Box<CompBody>,
        clauses: Vec<Clause>,
        /// The offset of the closing token (Java `rbracketOffset`).
        rbracket: usize,
    },
    Call {
        func: Box<Expr>,
        args: Vec<Argument>,
        /// The offset of the closing token (Java `rparenOffset`).
        rparen: usize,
    },
    Dot {
        obj: Box<Expr>,
        field: Ident,
    },
    Index {
        obj: Box<Expr>,
        key: Box<Expr>,
        /// The offset of the closing token (Java `rbracketOffset`).
        rbracket: usize,
    },
    Slice {
        obj: Box<Expr>,
        start: Option<Box<Expr>>,
        stop: Option<Box<Expr>>,
        step: Option<Box<Expr>>,
        /// The offset of the closing token (Java `rbracketOffset`).
        rbracket: usize,
    },
    Binary {
        x: Box<Expr>,
        op: TokenKind,
        op_offset: usize,
        y: Box<Expr>,
    },
    Unary {
        op: TokenKind,
        offset: usize,
        x: Box<Expr>,
    },
    Conditional {
        then: Box<Expr>,
        cond: Box<Expr>,
        els: Box<Expr>,
    },
    Lambda {
        start: usize,
        params: Vec<Parameter>,
        body: Box<Expr>,
    },
    Cast {
        start: usize,
        ty: Box<Expr>,
        value: Box<Expr>,
        /// The offset of the closing token (Java `rparenOffset`).
        rparen: usize,
    },
    IsInstance {
        start: usize,
        value: Box<Expr>,
        ty: Box<Expr>,
        /// The offset of the closing token (Java `rparenOffset`).
        rparen: usize,
    },
    Ellipsis {
        start: usize,
    },
    TypeApplication {
        constructor: Ident,
        args: Vec<Expr>,
        /// The offset of the closing token (Java `rbracketOffset`).
        rbracket: usize,
    },
}

#[derive(Debug, Clone)]
pub enum CompBody {
    Expr(Expr),
    Entry(Expr, Expr),
}

#[derive(Debug, Clone)]
pub enum Clause {
    For { vars: Expr, iterable: Expr },
    If { cond: Expr },
}

#[derive(Debug, Clone)]
pub enum Argument {
    Positional(Expr),
    Keyword(Ident, Expr),
    Star(usize, Expr),
    StarStar(usize, Expr),
}

#[derive(Debug, Clone)]
pub enum Parameter {
    Mandatory(Ident, Option<Expr>),
    Optional(Ident, Option<Expr>, Expr),
    Star(usize, Option<Ident>, Option<Expr>),
    StarStar(usize, Ident, Option<Expr>),
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Assign {
        lhs: Expr,
        ty: Option<Expr>,
        op: Option<TokenKind>,
        op_offset: usize,
        rhs: Expr,
        /// Java `AssignmentStatement.getDocComments()`.
        doc_comments: Option<DocComments>,
    },
    Expr(Expr),
    If {
        start: usize,
        /// Java `IfStatement.isElif`: an `elif` is the sole statement of its parent's
        /// else block.
        // Java: net/starlark/java/syntax/IfStatement.java:49 IfStatement.isElif
        elif: bool,
        cond: Expr,
        then: Vec<Stmt>,
        els: Option<Vec<Stmt>>,
    },
    For {
        start: usize,
        vars: Expr,
        collection: Expr,
        body: Vec<Stmt>,
    },
    Def {
        start: usize,
        name: Ident,
        type_params: Vec<Ident>,
        params: Vec<Parameter>,
        ret: Option<Expr>,
        body: Vec<Stmt>,
    },
    Return {
        start: usize,
        result: Option<Expr>,
    },
    Load {
        start: usize,
        /// Java `LoadStatement.getImport`: a string literal (`Expr::Str`).
        // Java: net/starlark/java/syntax/LoadStatement.java:67 LoadStatement.getImport
        module: Expr,
        bindings: Vec<(Ident, Ident)>,
        /// Java `rparenOffset` (the token's end on the parser's error paths, as in Java).
        rparen: usize,
    },
    Flow {
        kind: TokenKind,
        start: usize,
    },
    TypeAlias {
        start: usize,
        name: Ident,
        params: Vec<Ident>,
        def: Expr,
    },
    Var {
        name: Ident,
        ty: Expr,
        /// Java `VarStatement.getDocComments()`.
        doc_comments: Option<DocComments>,
    },
}

impl Expr {
    /// Java `Node.getStartOffset`.
    pub fn start(&self) -> usize {
        match self {
            Expr::Ident(i) => i.start,
            Expr::Int { start, .. }
            | Expr::Float { start, .. }
            | Expr::Str { start, .. }
            | Expr::Dict { start, .. }
            | Expr::Comprehension { start, .. }
            | Expr::Lambda { start, .. }
            | Expr::Cast { start, .. }
            | Expr::IsInstance { start, .. }
            | Expr::Ellipsis { start } => *start,
            Expr::List { start, elems, .. } => match start {
                Some(s) => *s,
                // An unparenthesized tuple has at least one element; Java indexes the first
                // (ListExpression.java:58).
                None => elems[0].start(),
            },
            Expr::Call { func, .. } => func.start(),
            Expr::Dot { obj, .. } | Expr::Index { obj, .. } | Expr::Slice { obj, .. } => {
                obj.start()
            }
            Expr::Binary { x, .. } => x.start(),
            Expr::Unary { offset, .. } => *offset,
            Expr::Conditional { then, .. } => then.start(),
            Expr::TypeApplication { constructor, .. } => constructor.start,
        }
    }
}

impl Ident {
    // Java: net/starlark/java/syntax/Identifier.java:42 Identifier.getEndOffset
    pub fn end(&self) -> usize {
        self.start + self.name.chars().count()
    }
}

impl Expr {
    /// Java `Node.getEndOffset`: the offset just past the node. Java's `Node.getEndLocation` is
    /// `FileLocations::location` of it (Node.java:88).
    pub fn end(&self) -> usize {
        match self {
            Expr::Ident(id) => id.end(),
            // Java: net/starlark/java/syntax/IntLiteral.java:50 IntLiteral.getEndOffset (the token's
            // offset plus its raw text, Lexer.getRaw at Lexer.java:169: the token's end)
            Expr::Int { end, .. } => *end,
            // Java: net/starlark/java/syntax/FloatLiteral.java:45 FloatLiteral.getEndOffset (as for
            // IntLiteral)
            Expr::Float { end, .. } => *end,
            // Java: net/starlark/java/syntax/StringLiteral.java:49 StringLiteral.getEndOffset
            Expr::Str { end, .. } => *end,
            // Java: net/starlark/java/syntax/ListExpression.java:63 ListExpression.getEndOffset
            Expr::List {
                rbracket, elems, ..
            } => match rbracket {
                Some(r) => r + 1,
                // An unparenthesized tuple has at least one element; Java indexes the last.
                None => elems[elems.len() - 1].end(),
            },
            // Java: net/starlark/java/syntax/DictExpression.java:81 DictExpression.getEndOffset
            Expr::Dict { rbrace, .. } => rbrace + 1,
            // Java: net/starlark/java/syntax/Comprehension.java:157 Comprehension.getEndOffset
            Expr::Comprehension { rbracket, .. } => rbracket + 1,
            // Java: net/starlark/java/syntax/CallExpression.java:72 CallExpression.getEndOffset
            Expr::Call { rparen, .. } => rparen + 1,
            // Java: net/starlark/java/syntax/DotExpression.java:45 DotExpression.getEndOffset
            Expr::Dot { field, .. } => field.end(),
            // Java: net/starlark/java/syntax/IndexExpression.java:55 IndexExpression.getEndOffset
            Expr::Index { rbracket, .. } => rbracket + 1,
            // Java: net/starlark/java/syntax/SliceExpression.java:70 SliceExpression.getEndOffset
            Expr::Slice { rbracket, .. } => rbracket + 1,
            // Java: net/starlark/java/syntax/BinaryOperatorExpression.java:81 BinaryOperatorExpression.getEndOffset
            Expr::Binary { y, .. } => y.end(),
            // Java: net/starlark/java/syntax/UnaryOperatorExpression.java:41 UnaryOperatorExpression.getEndOffset
            Expr::Unary { x, .. } => x.end(),
            // Java: net/starlark/java/syntax/ConditionalExpression.java:49 ConditionalExpression.getEndOffset
            Expr::Conditional { els, .. } => els.end(),
            // Java: net/starlark/java/syntax/LambdaExpression.java:62 LambdaExpression.getEndOffset
            Expr::Lambda { body, .. } => body.end(),
            // Java: net/starlark/java/syntax/CastExpression.java:39 CastExpression.getEndOffset
            Expr::Cast { rparen, .. } => rparen + 1,
            // Java: net/starlark/java/syntax/IsInstanceExpression.java:39 IsInstanceExpression.getEndOffset
            Expr::IsInstance { rparen, .. } => rparen + 1,
            // Java: net/starlark/java/syntax/Ellipsis.java:33 Ellipsis.getEndOffset
            Expr::Ellipsis { start } => start + 3,
            // Java: net/starlark/java/syntax/TypeApplication.java:54 TypeApplication.getEndOffset
            Expr::TypeApplication { rbracket, .. } => rbracket + 1,
        }
    }
}

impl Clause {
    pub fn end(&self) -> usize {
        match self {
            // Java: net/starlark/java/syntax/Comprehension.java:73 Comprehension.For.getEndOffset
            Clause::For { iterable, .. } => iterable.end(),
            // Java: net/starlark/java/syntax/Comprehension.java:104 Comprehension.If.getEndOffset
            Clause::If { cond } => cond.end(),
        }
    }
}

/// Java `DictExpression.Entry.getStartOffset`: the key's start.
// Java: net/starlark/java/syntax/DictExpression.java:45 DictExpression.Entry.getStartOffset
pub fn dict_entry_start(entry: &(Expr, Expr)) -> usize {
    entry.0.start()
}

/// Java `DictExpression.Entry.getEndOffset`: the value's end.
// Java: net/starlark/java/syntax/DictExpression.java:50 DictExpression.Entry.getEndOffset
pub fn dict_entry_end(entry: &(Expr, Expr)) -> usize {
    entry.1.end()
}

impl Argument {
    pub fn start(&self) -> usize {
        match self {
            Argument::Positional(e) => e.start(),
            Argument::Keyword(id, _) => id.start,
            Argument::Star(o, _) | Argument::StarStar(o, _) => *o,
        }
    }

    pub fn value(&self) -> &Expr {
        match self {
            Argument::Positional(e)
            | Argument::Keyword(_, e)
            | Argument::Star(_, e)
            | Argument::StarStar(_, e) => e,
        }
    }

    // Java: net/starlark/java/syntax/Argument.java:39 Argument.getEndOffset
    pub fn end(&self) -> usize {
        self.value().end()
    }
}

impl Parameter {
    pub fn start(&self) -> usize {
        match self {
            Parameter::Mandatory(id, _) | Parameter::Optional(id, _, _) => id.start,
            Parameter::Star(o, _, _) | Parameter::StarStar(o, _, _) => *o,
        }
    }

    pub fn ident(&self) -> Option<&Ident> {
        match self {
            Parameter::Mandatory(id, _) | Parameter::Optional(id, _, _) => Some(id),
            Parameter::Star(_, id, _) => id.as_ref(),
            Parameter::StarStar(_, id, _) => Some(id),
        }
    }

    pub fn ty(&self) -> Option<&Expr> {
        match self {
            Parameter::Mandatory(_, t)
            | Parameter::Optional(_, t, _)
            | Parameter::Star(_, _, t)
            | Parameter::StarStar(_, _, t) => t.as_ref(),
        }
    }

    pub fn end(&self) -> usize {
        match self {
            // Java: net/starlark/java/syntax/Parameter.java:76 Parameter.Mandatory.getEndOffset
            Parameter::Mandatory(id, ty) => ty.as_ref().map_or_else(|| id.end(), Expr::end),
            // Java: net/starlark/java/syntax/Parameter.java:107 Parameter.Optional.getEndOffset
            Parameter::Optional(_, _, default) => default.end(),
            // Java: net/starlark/java/syntax/Parameter.java:134 Parameter.Star.getEndOffset
            Parameter::Star(_, id, ty) => match (ty, id) {
                (Some(ty), _) => ty.end(),
                (None, Some(id)) => id.end(),
                // Java dereferences the null identifier of a bare `*` here and throws.
                (None, None) => panic!(
                    "Parameter.Star.getEndOffset of a bare '*': Java's getIdentifier() is null \
                     (NullPointerException)"
                ),
            },
            // Java: net/starlark/java/syntax/Parameter.java:154 Parameter.StarStar.getEndOffset
            Parameter::StarStar(_, id, ty) => ty.as_ref().map_or_else(|| id.end(), Expr::end),
        }
    }
}

impl Stmt {
    /// Java `Node.getStartOffset`.
    pub fn start(&self) -> usize {
        match self {
            Stmt::Assign { lhs, .. } => lhs.start(),
            Stmt::Expr(e) => e.start(),
            Stmt::If { start, .. }
            | Stmt::For { start, .. }
            | Stmt::Def { start, .. }
            | Stmt::Return { start, .. }
            | Stmt::Load { start, .. }
            | Stmt::Flow { start, .. }
            | Stmt::TypeAlias { start, .. } => *start,
            Stmt::Var { name, .. } => name.start,
        }
    }

    /// Java `Node.getEndOffset`.
    pub fn end(&self) -> usize {
        match self {
            // Java: net/starlark/java/syntax/AssignmentStatement.java:97 AssignmentStatement.getEndOffset
            Stmt::Assign { rhs, .. } => rhs.end(),
            // Java: net/starlark/java/syntax/ExpressionStatement.java:42 ExpressionStatement.getEndOffset
            Stmt::Expr(e) => e.end(),
            // Java: net/starlark/java/syntax/IfStatement.java:76 IfStatement.getEndOffset
            Stmt::If {
                cond, then, els, ..
            } => {
                let body = els.as_ref().unwrap_or(then);
                // Java: the condition's end when the body is empty (an ill-formed tree).
                body.last().map_or_else(|| cond.end(), Stmt::end)
            }
            // Java: net/starlark/java/syntax/ForStatement.java:66 ForStatement.getEndOffset
            Stmt::For {
                collection, body, ..
            } => body.last().map_or_else(|| collection.end(), Stmt::end),
            // Java: net/starlark/java/syntax/DefStatement.java:96 DefStatement.getEndOffset
            Stmt::Def { name, body, .. } => body.last().map_or_else(|| name.end(), Stmt::end),
            // Java: net/starlark/java/syntax/ReturnStatement.java:49 ReturnStatement.getEndOffset
            Stmt::Return { start, result } => result
                .as_ref()
                .map_or_else(|| start + "return".len(), Expr::end),
            // Java: net/starlark/java/syntax/LoadStatement.java:77 LoadStatement.getEndOffset
            Stmt::Load { rparen, .. } => rparen + 1,
            // Java: net/starlark/java/syntax/FlowStatement.java:48 FlowStatement.getEndOffset
            Stmt::Flow { kind, start } => start + kind.text().len(),
            // Java: net/starlark/java/syntax/TypeAliasStatement.java:75 TypeAliasStatement.getEndOffset
            Stmt::TypeAlias { def, .. } => def.end(),
            // Java: net/starlark/java/syntax/VarStatement.java:52 VarStatement.getEndOffset
            Stmt::Var { ty, .. } => ty.end(),
        }
    }
}

/// Java `Identifier.isValid`.
// Java: net/starlark/java/syntax/Identifier.java:82 Identifier.isValid
pub fn is_valid_identifier(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .enumerate()
            .all(|(i, c)| c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit()) || c == '_')
}

/// Java `Double.toString`.
pub fn java_double_to_string(d: f64) -> String {
    if d.is_nan() {
        return "NaN".to_owned();
    }
    if d.is_infinite() {
        return if d > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if d == 0.0 {
        return if d.is_sign_negative() { "-0.0" } else { "0.0" }.to_owned();
    }
    let e = format!("{:e}", d.abs());
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let sign = if d < 0.0 { "-" } else { "" };
    if (1e-3..1e7).contains(&d.abs()) {
        let s = if exp >= 0 {
            let int_len = exp as usize + 1;
            let mut ds = digits.clone();
            while ds.len() < int_len {
                ds.push('0');
            }
            let (i, f) = ds.split_at(int_len);
            format!("{i}.{}", if f.is_empty() { "0" } else { f })
        } else {
            format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits)
        };
        format!("{sign}{s}")
    } else {
        let (i, f) = digits.split_at(1);
        format!("{sign}{i}.{}E{exp}", if f.is_empty() { "0" } else { f })
    }
}

/// Java `NodePrinter`: the pretty printer of syntax nodes. Its expression printing is
/// `print_expr` below; this struct carries the indent that statement printing needs.
// Java: net/starlark/java/syntax/NodePrinter.java:19 NodePrinter
pub struct NodePrinter<'b> {
    buf: &'b mut String,
    indent: usize,
}

impl<'b> NodePrinter<'b> {
    // Java: net/starlark/java/syntax/NodePrinter.java:24 NodePrinter.<init>
    pub fn new(buf: &'b mut String) -> Self {
        NodePrinter { buf, indent: 0 }
    }

    /// The constructor Java keeps for its tests, with a starting indent.
    // Java: net/starlark/java/syntax/NodePrinter.java:30 NodePrinter.<init>
    pub fn with_indent(buf: &'b mut String, indent: usize) -> Self {
        NodePrinter { buf, indent }
    }

    /// printNode's expression branch.
    // Java: net/starlark/java/syntax/NodePrinter.java:37 NodePrinter.printNode
    pub fn print_expr_node(&mut self, e: &Expr) {
        print_expr(self.buf, e, false);
    }

    /// printNode's statement branch.
    // Java: net/starlark/java/syntax/NodePrinter.java:37 NodePrinter.printNode
    pub fn print_stmt_node(&mut self, s: &Stmt) {
        self.print_stmt(s);
    }

    /// printNode's file branch: the statements only, not the comments.
    // Java: net/starlark/java/syntax/NodePrinter.java:37 NodePrinter.printNode
    pub fn print_file_node(&mut self, statements: &[Stmt]) {
        for s in statements {
            self.print_stmt(s);
        }
    }

    /// printNode's comment branch, on one line.
    // Java: net/starlark/java/syntax/NodePrinter.java:37 NodePrinter.printNode
    pub fn print_comment_node(&mut self, c: &Comment) {
        self.print_indent();
        self.buf.push_str(&c.text);
    }

    // Java: net/starlark/java/syntax/NodePrinter.java:72 NodePrinter.printSuite
    fn print_suite(&mut self, statements: &[Stmt]) {
        self.indent += 1;
        for s in statements {
            self.print_stmt(s);
        }
        self.indent -= 1;
    }

    // Java: net/starlark/java/syntax/NodePrinter.java:81 NodePrinter.printIndent
    fn print_indent(&mut self) {
        for _ in 0..self.indent {
            self.buf.push_str("  ");
        }
    }

    /// Appends `def f(a, ..., z):`.
    // Java: net/starlark/java/syntax/NodePrinter.java:127 NodePrinter.printDefSignature
    pub fn print_def_signature(
        &mut self,
        name: &Ident,
        type_params: &[Ident],
        params: &[Parameter],
        ret: Option<&Expr>,
    ) {
        self.buf.push_str("def ");
        self.buf.push_str(&name.name);
        if !type_params.is_empty() {
            self.buf.push('[');
            let mut sep = "";
            for t in type_params {
                self.buf.push_str(sep);
                self.buf.push_str(&t.name);
                sep = ", ";
            }
            self.buf.push(']');
        }
        self.buf.push('(');
        let mut sep = "";
        for p in params {
            self.buf.push_str(sep);
            print_parameter(self.buf, p);
            if let Some(ty) = p.ty() {
                self.buf.push_str(": ");
                print_expr(self.buf, ty, true);
            }
            sep = ", ";
        }
        self.buf.push(')');
        if let Some(ret) = ret {
            self.buf.push_str(" -> ");
            print_expr(self.buf, ret, true);
        }
        self.buf.push(':');
    }

    // Java: net/starlark/java/syntax/NodePrinter.java:159 NodePrinter.printStmt
    fn print_stmt(&mut self, s: &Stmt) {
        self.print_indent();
        match s {
            Stmt::Assign {
                lhs, ty, op, rhs, ..
            } => {
                print_expr(self.buf, lhs, false);
                if let Some(ty) = ty {
                    self.buf.push_str(" : ");
                    print_expr(self.buf, ty, false);
                }
                self.buf.push(' ');
                if let Some(op) = op {
                    self.buf.push_str(op.text());
                }
                self.buf.push_str("= ");
                print_expr(self.buf, rhs, false);
                self.buf.push('\n');
            }
            Stmt::Expr(e) => {
                print_expr(self.buf, e, false);
                self.buf.push('\n');
            }
            Stmt::Flow { kind, .. } => {
                self.buf.push_str(kind.text());
                self.buf.push('\n');
            }
            Stmt::For {
                vars,
                collection,
                body,
                ..
            } => {
                self.buf.push_str("for ");
                print_expr(self.buf, vars, false);
                self.buf.push_str(" in ");
                print_expr(self.buf, collection, false);
                self.buf.push_str(":\n");
                self.print_suite(body);
            }
            Stmt::Def {
                name,
                type_params,
                params,
                ret,
                body,
                ..
            } => {
                self.print_def_signature(name, type_params, params, ret.as_ref());
                self.buf.push('\n');
                self.print_suite(body);
            }
            Stmt::If {
                elif,
                cond,
                then,
                els,
                ..
            } => {
                self.buf.push_str(if *elif { "elif " } else { "if " });
                print_expr(self.buf, cond, false);
                self.buf.push_str(":\n");
                self.print_suite(then);
                if let Some(els) = els {
                    if let [stmt @ Stmt::If { elif: true, .. }] = els.as_slice() {
                        self.print_stmt(stmt);
                    } else {
                        self.print_indent();
                        self.buf.push_str("else:\n");
                        self.print_suite(els);
                    }
                }
            }
            Stmt::Load {
                module, bindings, ..
            } => {
                self.buf.push_str("load(");
                print_expr(self.buf, module, false);
                for (local, original) in bindings {
                    self.buf.push_str(", ");
                    if original.name == local.name {
                        self.buf.push('"');
                        self.buf.push_str(&local.name);
                        self.buf.push('"');
                    } else {
                        self.buf.push_str(&local.name);
                        self.buf.push_str("=\"");
                        self.buf.push_str(&original.name);
                        self.buf.push('"');
                    }
                }
                self.buf.push_str(")\n");
            }
            Stmt::Return { result, .. } => {
                self.buf.push_str("return");
                if let Some(result) = result {
                    self.buf.push(' ');
                    print_expr(self.buf, result, false);
                }
                self.buf.push('\n');
            }
            Stmt::TypeAlias {
                name, params, def, ..
            } => {
                self.buf.push_str("type ");
                self.buf.push_str(&name.name);
                if !params.is_empty() {
                    self.buf.push('[');
                    let mut sep = "";
                    for p in params {
                        self.buf.push_str(sep);
                        self.buf.push_str(&p.name);
                        sep = ", ";
                    }
                    self.buf.push(']');
                }
                self.buf.push_str(" = ");
                print_expr(self.buf, def, true);
                self.buf.push('\n');
            }
            Stmt::Var { name, ty, .. } => {
                self.buf.push_str(&name.name);
                self.buf.push_str(" : ");
                print_expr(self.buf, ty, false);
                self.buf.push('\n');
            }
        }
    }
}

/// Java `Node.prettyPrint` of a statement.
// Java: net/starlark/java/syntax/Node.java:103 Node.prettyPrint
pub fn stmt_pretty_print(s: &Stmt) -> String {
    let mut buf = String::new();
    NodePrinter::new(&mut buf).print_stmt_node(s);
    buf
}

/// Java `Statement.toString`: `Node.toString` (the pretty print), overridden by several
/// statement classes with a one-line form.
// Java: net/starlark/java/syntax/Node.java:117 Node.toString
pub fn stmt_to_string(s: &Stmt) -> String {
    match s {
        // Java: net/starlark/java/syntax/ForStatement.java:73 ForStatement.toString
        Stmt::For {
            vars, collection, ..
        } => format!(
            "for {} in {}: ...\n",
            expr_to_string(vars),
            expr_to_string(collection)
        ),
        // Java: net/starlark/java/syntax/IfStatement.java:84 IfStatement.toString
        Stmt::If { cond, .. } => format!("if {}: ...\n", expr_to_string(cond)),
        // Java: net/starlark/java/syntax/FlowStatement.java:38 FlowStatement.toString
        Stmt::Flow { kind, .. } => format!("{}\n", kind.text()),
        // Java: net/starlark/java/syntax/TypeAliasStatement.java:39 TypeAliasStatement.toString
        Stmt::TypeAlias { name, params, .. } => {
            let mut buf = String::from("type ");
            buf.push_str(&name.name);
            if !params.is_empty() {
                buf.push('[');
                let names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
                append_nodes(&mut buf, &names);
                buf.push(']');
            }
            buf.push_str(" = ...\n");
            buf
        }
        // Java: net/starlark/java/syntax/DefStatement.java:51 DefStatement.toString
        Stmt::Def {
            name,
            type_params,
            params,
            ret,
            ..
        } => {
            let mut buf = String::new();
            NodePrinter::new(&mut buf).print_def_signature(name, type_params, params, ret.as_ref());
            buf.push_str(" ...\n");
            buf
        }
        _ => stmt_pretty_print(s),
    }
}

/// Java `StarlarkFile.toString`.
// Java: net/starlark/java/syntax/StarlarkFile.java:88 StarlarkFile.toString
pub fn file_to_string(statements: &[Stmt]) -> String {
    format!("<StarlarkFile with {} statements>", statements.len())
}

/// Java `Expression.toString` (Node.prettyPrint, overridden by several node classes).
// Java: net/starlark/java/syntax/NodePrinter.java:313 NodePrinter.printExpr
pub fn expr_to_string(e: &Expr) -> String {
    match e {
        Expr::Ellipsis { .. } => "...".to_owned(),
        // Java: UnaryOperatorExpression.java:51 toString
        Expr::Unary { op, x, .. } => format!(
            "{}{}",
            if *op == TokenKind::Not {
                "not ".to_owned()
            } else {
                op.to_string()
            },
            expr_to_string(x)
        ),
        // Java: BinaryOperatorExpression.java:86 toString
        Expr::Binary { x, op, y, .. } => {
            format!("{} {} {}", expr_to_string(x), op, expr_to_string(y))
        }
        // Java: CallExpression.java:86 toString
        Expr::Call { func, args, .. } => {
            let mut buf = expr_to_string(func);
            buf.push('(');
            let items: Vec<String> = args.iter().map(argument_to_string).collect();
            append_nodes(&mut buf, &items);
            buf.push(')');
            buf
        }
        // Java: ListExpression.java:71 toString
        Expr::List {
            is_tuple, elems, ..
        } => {
            let mut buf = String::from(if *is_tuple { "(" } else { "[" });
            let items: Vec<String> = elems.iter().map(expr_to_string).collect();
            append_nodes(&mut buf, &items);
            if *is_tuple && elems.len() == 1 {
                buf.push(',');
            }
            buf.push(if *is_tuple { ')' } else { ']' });
            buf
        }
        _ => {
            let mut buf = String::new();
            print_expr(&mut buf, e, false);
            buf
        }
    }
}

// Java: net/starlark/java/syntax/ListExpression.java:84 ListExpression.appendNodes
fn append_nodes(buf: &mut String, items: &[String]) {
    let n = items.len();
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            buf.push_str(", ");
        }
        let mark = buf.len();
        buf.push_str(item);
        if buf.chars().count() >= 32 || (i == 4 && i + 1 < n) {
            buf.truncate(mark);
            buf.push_str(&format!("+{} more", n - i));
            break;
        }
    }
}

fn argument_to_string(a: &Argument) -> String {
    let mut buf = String::new();
    print_argument(&mut buf, a);
    buf
}

fn print_argument(buf: &mut String, a: &Argument) {
    match a {
        Argument::Positional(_) => {}
        Argument::Keyword(id, _) => {
            buf.push_str(&id.name);
            buf.push_str(" = ");
        }
        Argument::Star(..) => buf.push('*'),
        Argument::StarStar(..) => buf.push_str("**"),
    }
    print_expr(buf, a.value(), true);
}

fn print_parameter(buf: &mut String, p: &Parameter) {
    match p {
        Parameter::Mandatory(id, _) => buf.push_str(&id.name),
        Parameter::Optional(id, _, d) => {
            buf.push_str(&id.name);
            buf.push('=');
            print_expr(buf, d, false);
        }
        Parameter::Star(_, id, _) => {
            buf.push('*');
            if let Some(id) = id {
                buf.push_str(&id.name);
            }
        }
        Parameter::StarStar(_, id, _) => {
            buf.push_str("**");
            buf.push_str(&id.name);
        }
    }
}

fn print_expr(buf: &mut String, e: &Expr, can_skip_parenthesis: bool) {
    match e {
        Expr::Binary { x, op, y, .. } => {
            if !can_skip_parenthesis {
                buf.push('(');
            }
            print_expr(buf, x, false);
            buf.push(' ');
            buf.push_str(op.text());
            buf.push(' ');
            print_expr(buf, y, false);
            if !can_skip_parenthesis {
                buf.push(')');
            }
        }
        Expr::Comprehension {
            is_dict,
            body,
            clauses,
            ..
        } => {
            buf.push(if *is_dict { '{' } else { '[' });
            match &**body {
                CompBody::Expr(e) => print_expr(buf, e, false),
                CompBody::Entry(k, v) => {
                    print_expr(buf, k, false);
                    buf.push_str(": ");
                    print_expr(buf, v, false);
                }
            }
            for c in clauses {
                buf.push(' ');
                match c {
                    Clause::For { vars, iterable } => {
                        buf.push_str("for ");
                        print_expr(buf, vars, false);
                        buf.push_str(" in ");
                        print_expr(buf, iterable, false);
                    }
                    Clause::If { cond } => {
                        buf.push_str("if ");
                        print_expr(buf, cond, false);
                    }
                }
            }
            buf.push(if *is_dict { '}' } else { ']' });
        }
        Expr::Conditional { then, cond, els } => {
            print_expr(buf, then, false);
            buf.push_str(" if ");
            print_expr(buf, cond, false);
            buf.push_str(" else ");
            print_expr(buf, els, false);
        }
        Expr::Dict { entries, .. } => {
            buf.push('{');
            let mut sep = "";
            for (k, v) in entries {
                buf.push_str(sep);
                print_expr(buf, k, false);
                buf.push_str(": ");
                print_expr(buf, v, false);
                sep = ", ";
            }
            buf.push('}');
        }
        Expr::Dot { obj, field } => {
            print_expr(buf, obj, false);
            buf.push('.');
            buf.push_str(&field.name);
        }
        Expr::Call { func, args, .. } => {
            print_expr(buf, func, false);
            buf.push('(');
            let mut sep = "";
            for a in args {
                buf.push_str(sep);
                print_argument(buf, a);
                sep = ", ";
            }
            buf.push(')');
        }
        Expr::Cast { ty, value, .. } => {
            buf.push_str("cast(");
            print_expr(buf, ty, true);
            buf.push_str(", ");
            print_expr(buf, value, true);
            buf.push(')');
        }
        Expr::Ellipsis { .. } => buf.push_str("..."),
        Expr::Ident(id) => buf.push_str(&id.name),
        Expr::Index { obj, key, .. } => {
            print_expr(buf, obj, false);
            buf.push('[');
            print_expr(buf, key, false);
            buf.push(']');
        }
        Expr::Int { value, .. } => buf.push_str(value),
        Expr::IsInstance { value, ty, .. } => {
            buf.push_str("isinstance(");
            print_expr(buf, value, true);
            buf.push_str(", ");
            print_expr(buf, ty, true);
            buf.push(')');
        }
        Expr::Float { value, .. } => buf.push_str(&java_double_to_string(*value)),
        Expr::Lambda { params, body, .. } => {
            buf.push_str("lambda");
            let mut sep = " ";
            for p in params {
                buf.push_str(sep);
                sep = ", ";
                print_parameter(buf, p);
            }
            buf.push_str(": ");
            print_expr(buf, body, false);
        }
        Expr::List {
            is_tuple, elems, ..
        } => {
            buf.push(if *is_tuple { '(' } else { '[' });
            let mut sep = "";
            for e in elems {
                buf.push_str(sep);
                print_expr(buf, e, true);
                sep = ", ";
            }
            if *is_tuple && elems.len() == 1 {
                buf.push(',');
            }
            buf.push(if *is_tuple { ')' } else { ']' });
        }
        Expr::Slice {
            obj,
            start,
            stop,
            step,
            ..
        } => {
            print_expr(buf, obj, false);
            buf.push('[');
            if let Some(s) = start {
                print_expr(buf, s, false);
            }
            buf.push(':');
            if let Some(s) = stop {
                print_expr(buf, s, false);
            }
            if let Some(s) = step {
                buf.push(':');
                print_expr(buf, s, false);
            }
            buf.push(']');
        }
        Expr::Str { value, .. } => {
            buf.push('"');
            for c in value.chars() {
                match c {
                    '"' => buf.push_str("\\\""),
                    '\\' => buf.push_str("\\\\"),
                    '\r' => buf.push_str("\\r"),
                    '\n' => buf.push_str("\\n"),
                    '\t' => buf.push_str("\\t"),
                    c if (c as u32) < 32 => buf.push_str(&format!("\\x{:02x}", c as u32)),
                    c => buf.push(c),
                }
            }
            buf.push('"');
        }
        Expr::Unary { op, x, .. } => {
            if *op == TokenKind::Not {
                buf.push_str("not ");
            } else {
                buf.push_str(op.text());
            }
            if !can_skip_parenthesis {
                buf.push('(');
            }
            print_expr(buf, x, false);
            if !can_skip_parenthesis {
                buf.push(')');
            }
        }
        Expr::TypeApplication {
            constructor, args, ..
        } => {
            buf.push_str(&constructor.name);
            buf.push('[');
            let mut sep = "";
            for a in args {
                buf.push_str(sep);
                print_expr(buf, a, true);
                sep = ", ";
            }
            buf.push(']');
        }
    }
}

/// A `#:` comment line (Java `Comment` with a doc comment prefix): its line (1-based) and its
/// text from the `#` to the end of the line.
// Java: net/starlark/java/syntax/Comment.java:25 Comment
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DocCommentLine {
    pub line: usize,
    pub text: String,
}

impl DocCommentLine {
    /// The text following the `#: ` or `#:` prefix.
    // Java: net/starlark/java/syntax/Comment.java:47 Comment.getDocCommentText
    pub fn get_doc_comment_text(&self) -> &str {
        self.text
            .strip_prefix("#: ")
            .or_else(|| self.text.strip_prefix("#:"))
            .unwrap_or(&self.text)
    }
}

/// A comment: its text runs from the `#` to the end of its line, the newline excluded.
// Java: net/starlark/java/syntax/Comment.java:19 Comment
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub offset: usize,
    pub text: String,
}

impl Comment {
    // Java: net/starlark/java/syntax/Comment.java:31 Comment.getText
    pub fn get_text(&self) -> &str {
        &self.text
    }

    // Java: net/starlark/java/syntax/Comment.java:38 Comment.hasDocCommentPrefix
    pub fn has_doc_comment_prefix(&self) -> bool {
        self.text.starts_with("#:")
    }

    /// The text following the `#: ` or `#:` prefix; None without the prefix.
    // Java: net/starlark/java/syntax/Comment.java:47 Comment.getDocCommentText
    pub fn get_doc_comment_text(&self) -> Option<&str> {
        if self.has_doc_comment_prefix() {
            return Some(
                self.text
                    .strip_prefix("#: ")
                    .unwrap_or_else(|| &self.text[2..]),
            );
        }
        None
    }

    // Java: net/starlark/java/syntax/Comment.java:55 Comment.getStartOffset
    pub fn get_start_offset(&self) -> usize {
        self.offset
    }

    /// Offsets count chars (Java's internal strings hold one char per byte of the file).
    // Java: net/starlark/java/syntax/Comment.java:60 Comment.getEndOffset
    pub fn get_end_offset(&self) -> usize {
        self.offset + self.text.chars().count()
    }
}

// Java: net/starlark/java/syntax/Comment.java:70 Comment.toString
impl std::fmt::Display for Comment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// A block of doc comments (`#:` lines) or a trailing doc comment.
// Java: net/starlark/java/syntax/DocComments.java:25 DocComments
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocComments {
    pub lines: Vec<DocCommentLine>,
}

impl DocComments {
    // Java: net/starlark/java/syntax/DocComments.java:37 DocComments.getStartLocation
    pub fn start_line(&self) -> usize {
        self.lines.first().map_or(0, |l| l.line)
    }

    // Java: net/starlark/java/syntax/DocComments.java:41 DocComments.getEndLocation
    pub fn end_line(&self) -> usize {
        self.lines.last().map_or(0, |l| l.line)
    }

    /// The text content (trimmed of the leading `#: ` or `#:` prefixes, and joined with
    /// newlines) of the doc comment block.
    // Java: net/starlark/java/syntax/DocComments.java:49 DocComments.getText
    pub fn get_text(&self) -> String {
        self.lines
            .iter()
            .map(DocCommentLine::get_doc_comment_text)
            .collect::<Vec<_>>()
            .join("\n")
    }
}
