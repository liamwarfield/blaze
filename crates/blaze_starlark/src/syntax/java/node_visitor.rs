//! The default traversal of the Java-style syntax tree, for visitors that act on a few node kinds.
//!
//! Java: net/starlark/java/syntax/NodeVisitor.java. Java's per-class `visit` overloads are
//! grouped here by category: one overridable method per category (statement, expression,
//! identifier, argument, parameter, comprehension clause, dict entry), each with a `walk_*`
//! function that is Java's default body (what an override reaches with `super.visit`). Java's
//! double dispatch (`Node.accept`) is the `match` in each `walk_*`.

use super::ParsedFile;
use super::ast::Argument;
use super::ast::Clause;
use super::ast::Comment;
use super::ast::CompBody;
use super::ast::Expr;
use super::ast::Ident;
use super::ast::Parameter;
use super::ast::Stmt;

// Java: net/starlark/java/syntax/NodeVisitor.java:38 NodeVisitor
pub trait NodeVisitor<'t> {
    /// Java's `skipNonSymbolIdentifiers` field: when true, the names of keyword arguments and
    /// the field names of dot expressions are not visited.
    // Java: net/starlark/java/syntax/NodeVisitor.java:52 NodeVisitor.skipNonSymbolIdentifiers
    fn skip_non_symbol_identifiers(&self) -> bool {
        false
    }

    // Java: net/starlark/java/syntax/NodeVisitor.java:107 NodeVisitor.visit(StarlarkFile)
    fn visit_file(&mut self, file: &'t ParsedFile) {
        walk_file(self, file);
    }

    /// Every statement kind (Java's statement overloads, NodeVisitor.java:113-184).
    fn visit_stmt(&mut self, stmt: &'t Stmt) {
        walk_stmt(self, stmt);
    }

    /// Every expression kind except identifiers, which go to [`NodeVisitor::visit_ident`]
    /// (Java's expression overloads, NodeVisitor.java:186-294).
    fn visit_expr(&mut self, expr: &'t Expr) {
        walk_expr(self, expr);
    }

    // Java: net/starlark/java/syntax/NodeVisitor.java:249 NodeVisitor.visit(Identifier)
    fn visit_ident(&mut self, _ident: &'t Ident) {}

    // Java: net/starlark/java/syntax/NodeVisitor.java:72 NodeVisitor.visit(Argument)
    fn visit_argument(&mut self, arg: &'t Argument) {
        walk_argument(self, arg);
    }

    // Java: net/starlark/java/syntax/NodeVisitor.java:95 NodeVisitor.visit(Parameter)
    fn visit_parameter(&mut self, param: &'t Parameter) {
        walk_parameter(self, param);
    }

    /// Java's `Comprehension.For` and `Comprehension.If` overloads (NodeVisitor.java:212, :217).
    fn visit_clause(&mut self, clause: &'t Clause) {
        walk_clause(self, clause);
    }

    /// A dict entry: of a dict expression, or the body of a dict comprehension.
    // Java: net/starlark/java/syntax/NodeVisitor.java:233 NodeVisitor.visit(DictExpression.Entry)
    fn visit_entry(&mut self, key: &'t Expr, value: &'t Expr) {
        self.visit_expr_node(key);
        self.visit_expr_node(value);
    }

    /// Comments are not visited; Java's overload always throws.
    // Java: net/starlark/java/syntax/NodeVisitor.java:84 NodeVisitor.visit(Comment)
    fn visit_comment(&mut self, _comment: &'t Comment) {
        panic!("NodeVisitor does not support visiting comments");
    }

    /// An expression as a node: an identifier goes to [`NodeVisitor::visit_ident`], every other
    /// kind to [`NodeVisitor::visit_expr`] (Java's `visit(Node)` on an expression).
    // Java: net/starlark/java/syntax/NodeVisitor.java:59 NodeVisitor.visit(Node)
    fn visit_expr_node(&mut self, expr: &'t Expr) {
        match expr {
            Expr::Ident(ident) => self.visit_ident(ident),
            _ => self.visit_expr(expr),
        }
    }

    /// Java makes this final: an implementation does not override it.
    // Java: net/starlark/java/syntax/NodeVisitor.java:316 NodeVisitor.visitBlock
    fn visit_block(&mut self, stmts: &'t [Stmt]) {
        for stmt in stmts {
            self.visit_stmt(stmt);
        }
    }
}

// Java: net/starlark/java/syntax/NodeVisitor.java:107 NodeVisitor.visit(StarlarkFile)
pub fn walk_file<'t, V: NodeVisitor<'t> + ?Sized>(v: &mut V, file: &'t ParsedFile) {
    v.visit_block(&file.statements);
}

/// Java's default bodies of the statement overloads.
pub fn walk_stmt<'t, V: NodeVisitor<'t> + ?Sized>(v: &mut V, stmt: &'t Stmt) {
    match stmt {
        // Java: net/starlark/java/syntax/NodeVisitor.java:113 NodeVisitor.visit(AssignmentStatement)
        Stmt::Assign { lhs, ty, rhs, .. } => {
            v.visit_expr_node(lhs);
            if let Some(ty) = ty {
                v.visit_expr_node(ty);
            }
            v.visit_expr_node(rhs);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:121 NodeVisitor.visit(ExpressionStatement)
        Stmt::Expr(e) => v.visit_expr_node(e),
        // Java: net/starlark/java/syntax/NodeVisitor.java:125 NodeVisitor.visit(FlowStatement)
        Stmt::Flow { .. } => {}
        // Java: net/starlark/java/syntax/NodeVisitor.java:127 NodeVisitor.visit(ForStatement)
        Stmt::For {
            vars,
            collection,
            body,
            ..
        } => {
            v.visit_expr_node(vars);
            v.visit_expr_node(collection);
            v.visit_block(body);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:133 NodeVisitor.visit(DefStatement)
        Stmt::Def {
            name,
            type_params,
            params,
            ret,
            body,
            ..
        } => {
            v.visit_ident(name);
            for p in type_params {
                v.visit_ident(p);
            }
            for p in params {
                v.visit_parameter(p);
            }
            if let Some(ret) = ret {
                v.visit_expr_node(ret);
            }
            v.visit_block(body);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:143 NodeVisitor.visit(IfStatement)
        Stmt::If {
            cond, then, els, ..
        } => {
            v.visit_expr_node(cond);
            v.visit_block(then);
            if let Some(els) = els {
                v.visit_block(els);
            }
        }
        // Only the local name of each binding (NodeVisitor.java:152-164).
        // Java: net/starlark/java/syntax/NodeVisitor.java:151 NodeVisitor.visit(LoadStatement)
        Stmt::Load { bindings, .. } => {
            for (local, _original) in bindings {
                v.visit_ident(local);
            }
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:167 NodeVisitor.visit(ReturnStatement)
        Stmt::Return { result, .. } => {
            if let Some(result) = result {
                v.visit_expr_node(result);
            }
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:173 NodeVisitor.visit(TypeAliasStatement)
        Stmt::TypeAlias {
            name, params, def, ..
        } => {
            v.visit_ident(name);
            for p in params {
                v.visit_ident(p);
            }
            v.visit_expr_node(def);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:179 NodeVisitor.visit(VarStatement)
        Stmt::Var { name, ty, .. } => {
            v.visit_ident(name);
            v.visit_expr_node(ty);
        }
    }
}

/// Java's default bodies of the expression overloads.
pub fn walk_expr<'t, V: NodeVisitor<'t> + ?Sized>(v: &mut V, expr: &'t Expr) {
    match expr {
        // Java: net/starlark/java/syntax/NodeVisitor.java:249 NodeVisitor.visit(Identifier)
        Expr::Ident(ident) => v.visit_ident(ident),
        // Java: net/starlark/java/syntax/NodeVisitor.java:256 NodeVisitor.visit(IntLiteral)
        Expr::Int { .. } => {}
        // Java: net/starlark/java/syntax/NodeVisitor.java:247 NodeVisitor.visit(FloatLiteral)
        Expr::Float { .. } => {}
        // Java: net/starlark/java/syntax/NodeVisitor.java:285 NodeVisitor.visit(StringLiteral)
        Expr::Str { .. } => {}
        // Java: net/starlark/java/syntax/NodeVisitor.java:245 NodeVisitor.visit(Ellipsis)
        Expr::Ellipsis { .. } => {}
        // Java: net/starlark/java/syntax/NodeVisitor.java:186 NodeVisitor.visit(BinaryOperatorExpression)
        Expr::Binary { x, y, .. } => {
            v.visit_expr_node(x);
            v.visit_expr_node(y);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:191 NodeVisitor.visit(CallExpression)
        Expr::Call { func, args, .. } => {
            v.visit_expr_node(func);
            for a in args {
                v.visit_argument(a);
            }
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:196 NodeVisitor.visit(CastExpression)
        Expr::Cast { ty, value, .. } => {
            v.visit_expr_node(ty);
            v.visit_expr_node(value);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:201 NodeVisitor.visit(Comprehension)
        Expr::Comprehension { body, clauses, .. } => {
            match body.as_ref() {
                CompBody::Expr(e) => v.visit_expr_node(e),
                CompBody::Entry(key, value) => v.visit_entry(key, value),
            }
            for c in clauses {
                v.visit_clause(c);
            }
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:221 NodeVisitor.visit(ConditionalExpression)
        Expr::Conditional { then, cond, els } => {
            v.visit_expr_node(then);
            v.visit_expr_node(cond);
            v.visit_expr_node(els);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:229 NodeVisitor.visit(DictExpression)
        Expr::Dict { entries, .. } => {
            for (key, value) in entries {
                v.visit_entry(key, value);
            }
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:238 NodeVisitor.visit(DotExpression)
        Expr::Dot { obj, field } => {
            v.visit_expr_node(obj);
            if !v.skip_non_symbol_identifiers() {
                v.visit_ident(field);
            }
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:251 NodeVisitor.visit(IndexExpression)
        Expr::Index { obj, key, .. } => {
            v.visit_expr_node(obj);
            v.visit_expr_node(key);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:258 NodeVisitor.visit(IsInstanceExpression)
        Expr::IsInstance { value, ty, .. } => {
            v.visit_expr_node(value);
            v.visit_expr_node(ty);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:263 NodeVisitor.visit(LambdaExpression)
        Expr::Lambda { params, body, .. } => {
            for p in params {
                v.visit_parameter(p);
            }
            v.visit_expr_node(body);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:268 NodeVisitor.visit(ListExpression)
        Expr::List { elems, .. } => {
            for e in elems {
                v.visit_expr_node(e);
            }
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:272 NodeVisitor.visit(SliceExpression)
        Expr::Slice {
            obj,
            start,
            stop,
            step,
            ..
        } => {
            v.visit_expr_node(obj);
            for e in [start, stop, step].into_iter().flatten() {
                v.visit_expr_node(e);
            }
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:287 NodeVisitor.visit(UnaryOperatorExpression)
        Expr::Unary { x, .. } => v.visit_expr_node(x),
        // Java: net/starlark/java/syntax/NodeVisitor.java:291 NodeVisitor.visit(TypeApplication)
        Expr::TypeApplication {
            constructor, args, ..
        } => {
            v.visit_ident(constructor);
            for a in args {
                v.visit_expr_node(a);
            }
        }
    }
}

// Java: net/starlark/java/syntax/NodeVisitor.java:72 NodeVisitor.visit(Argument)
pub fn walk_argument<'t, V: NodeVisitor<'t> + ?Sized>(v: &mut V, arg: &'t Argument) {
    match arg {
        Argument::Keyword(name, value) => {
            if !v.skip_non_symbol_identifiers() {
                v.visit_ident(name);
            }
            v.visit_expr_node(value);
        }
        Argument::Positional(value) | Argument::Star(_, value) | Argument::StarStar(_, value) => {
            v.visit_expr_node(value);
        }
    }
}

// Java: net/starlark/java/syntax/NodeVisitor.java:95 NodeVisitor.visit(Parameter)
pub fn walk_parameter<'t, V: NodeVisitor<'t> + ?Sized>(v: &mut V, param: &'t Parameter) {
    let (ident, ty, default) = match param {
        Parameter::Mandatory(id, ty) => (Some(id), ty.as_ref(), None),
        Parameter::Optional(id, ty, default) => (Some(id), ty.as_ref(), Some(default)),
        Parameter::Star(_, id, ty) => (id.as_ref(), ty.as_ref(), None),
        Parameter::StarStar(_, id, ty) => (Some(id), ty.as_ref(), None),
    };
    if let Some(ident) = ident {
        v.visit_ident(ident);
    }
    if let Some(ty) = ty {
        v.visit_expr_node(ty);
    }
    if let Some(default) = default {
        v.visit_expr_node(default);
    }
}

/// Java's `Comprehension.For` and `Comprehension.If` overloads.
pub fn walk_clause<'t, V: NodeVisitor<'t> + ?Sized>(v: &mut V, clause: &'t Clause) {
    match clause {
        // Java: net/starlark/java/syntax/NodeVisitor.java:212 NodeVisitor.visit(Comprehension.For)
        Clause::For { vars, iterable } => {
            v.visit_expr_node(vars);
            v.visit_expr_node(iterable);
        }
        // Java: net/starlark/java/syntax/NodeVisitor.java:217 NodeVisitor.visit(Comprehension.If)
        Clause::If { cond } => v.visit_expr_node(cond),
    }
}
