//! `DotBazelFileSyntaxChecker`'s errors on Java's syntax tree, so that a BUILD file's errors come
//! in Bazel's order (parse errors, then these, then the resolver's), also for files that
//! starlark-rust's parser rejects. The glob/generator-name extraction stays in
//! [`crate::syntax::dot_bazel`].
//!
//! Java: com/google/devtools/build/lib/packages/DotBazelFileSyntaxChecker.java; the traversal is
//! [`super::node_visitor`] (NodeVisitor.java), which the checker extends.

use super::ast::*;
use super::lexer::OffsetError;
use super::node_visitor::NodeVisitor;
use super::node_visitor::walk_expr;
use super::node_visitor::walk_stmt;
use crate::syntax::dot_bazel::Checker;

/// Java `DotBazelFileSyntaxChecker.check`: the errors, in Java's order.
// Java: com/google/devtools/build/lib/packages/DotBazelFileSyntaxChecker.java:72 DotBazelFileSyntaxChecker.check
pub fn check(c: &Checker<'_>, stmts: &[Stmt]) -> Vec<OffsetError> {
    let mut r = Run {
        c,
        errors: Vec::new(),
    };
    // Java's visit(StarlarkFile): the file's statements as a block.
    r.visit_block(stmts);
    r.errors
}

struct Run<'a, 'b> {
    c: &'b Checker<'a>,
    errors: Vec<OffsetError>,
}

impl Run<'_, '_> {
    fn error(&mut self, offset: usize, message: String) {
        self.errors.push(OffsetError { offset, message });
    }

    fn fn_msg(&self) -> String {
        format!(
            "functions may not be defined in {}{}",
            self.c.where_,
            if self.c.can_load_bzl {
                ". You may move the function to a .bzl file and load it."
            } else {
                "."
            }
        )
    }
}

impl<'t> NodeVisitor<'t> for Run<'_, '_> {
    // Java: com/google/devtools/build/lib/packages/DotBazelFileSyntaxChecker.java:110 DotBazelFileSyntaxChecker.visit(LoadStatement)
    // and the Def (:120), For (:138) and If (:149) overrides, which prune the traversal.
    fn visit_stmt(&mut self, s: &'t Stmt) {
        match s {
            Stmt::Load { start, .. } => {
                if !self.c.can_load_bzl {
                    let m = format!("`load` statements may not be used in {}", self.c.where_);
                    self.error(*start, m);
                }
            }
            Stmt::Def { start, .. } => {
                let m = self.fn_msg();
                self.error(*start, m);
            }
            Stmt::For { start, .. } => {
                let m = format!(
                    "`for` statements are not allowed in {}. You may inline the loop{} or as a last resort use a list comprehension.",
                    self.c.where_,
                    if self.c.can_load_bzl {
                        ", move it to a function definition (in a .bzl file),"
                    } else {
                        ""
                    }
                );
                self.error(*start, m);
            }
            Stmt::If { start, .. } => {
                let m = format!(
                    "`if` statements are not allowed in {}. You may{} use an `if` expression for simple cases.",
                    self.c.where_,
                    if self.c.can_load_bzl {
                        " move conditional logic to a function definition (in a .bzl file), or"
                    } else {
                        ""
                    }
                );
                self.error(*start, m);
            }
            // Java's other statement visits: NodeVisitor's.
            _ => walk_stmt(self, s),
        }
    }

    // Java: com/google/devtools/build/lib/packages/DotBazelFileSyntaxChecker.java:129 DotBazelFileSyntaxChecker.visit(LambdaExpression)
    // and :162 visit(CallExpression) (rejectStarArgs :86, then the traversal).
    fn visit_expr(&mut self, e: &'t Expr) {
        match e {
            Expr::Lambda { start, .. } => {
                let m = self.fn_msg();
                self.error(*start, m);
            }
            Expr::Call { args, .. } => {
                for a in args {
                    match a {
                        Argument::StarStar(o, v) => {
                            if !self.c.allow_literal_star_star_args {
                                let m = format!(
                                    "**kwargs arguments are not allowed in {}. Pass the arguments in explicitly.",
                                    self.c.where_
                                );
                                self.error(*o, m);
                            }
                            if !matches!(v, Expr::Dict { .. }) {
                                let m = format!(
                                    "**kwargs arguments must be a literal dict in {}.",
                                    self.c.where_
                                );
                                self.error(*o, m);
                            }
                        }
                        Argument::Star(o, _) => {
                            let m = format!(
                                "*args arguments are not allowed in {}. Pass the arguments in explicitly.",
                                self.c.where_
                            );
                            self.error(*o, m);
                        }
                        _ => {}
                    }
                }
                // Continue the traversal (Java's super.visit(node)).
                walk_expr(self, e);
            }
            // Java's other expression visits: NodeVisitor's.
            _ => walk_expr(self, e),
        }
    }
}
