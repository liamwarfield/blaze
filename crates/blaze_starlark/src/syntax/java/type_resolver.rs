//! Port of `net.starlark.java.syntax.TypeResolver` (Bazel 9.3.2): the pass of
//! `--experimental_starlark_type_checking` that evaluates the type annotations of a resolved file
//! to [`StarlarkType`]s, reporting the annotations that are not valid types.
//!
//! Java stores the types on the resolver's `Binding`s and `Resolver.Function`s; the Java AST port
//! has neither, so [`TypeAnnotations`] holds them by the offset of the annotated identifier (or of
//! the `def`'s name, or of the `lambda`).
// Java: net/starlark/java/syntax/TypeResolver.java TypeResolver

use super::ast::{Expr, Parameter, Stmt, expr_to_string};
use super::lexer::{OffsetError, TokenKind};
use super::resolver::ResolvedBindings;
use crate::types::{CallableType, StarlarkType, TypeOrConstructor, callable, type_universe, union};
use std::collections::HashMap;

/// The types the pass sets, by offset.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TypeAnnotations {
    /// Java `Resolver.Function.setFunctionType`: by the offset of the `def`'s name or of the
    /// `lambda` keyword.
    pub function_types: Vec<(usize, CallableType)>,
    /// Java `Binding.setType`: by the offset of the identifier that the annotation binds (a
    /// parameter, the left side of an annotated assignment, a `var` statement, a `def`'s name).
    pub binding_types: Vec<(usize, StarlarkType)>,
}

impl TypeAnnotations {
    /// The function type set at `offset`.
    pub fn function_type(&self, offset: usize) -> Option<&CallableType> {
        self.function_types
            .iter()
            .find(|(o, _)| *o == offset)
            .map(|(_, t)| t)
    }

    /// The binding type set at `offset`.
    pub fn binding_type(&self, offset: usize) -> Option<&StarlarkType> {
        self.binding_types
            .iter()
            .find(|(o, _)| *o == offset)
            .map(|(_, t)| t)
    }
}

// Java: net/starlark/java/syntax/TypeResolver.java:36 TypeResolver
struct TypeResolver<'a> {
    errors: Vec<OffsetError>,
    annotations: TypeAnnotations,
    /// The resolver's bindings and the text of an offset's location (`None` when only a type
    /// expression is evaluated, which sets no type).
    bindings: Option<(&'a ResolvedBindings, &'a dyn Fn(usize) -> String)>,
    /// `Binding.getType()` of each binding typed so far.
    binding_types: HashMap<usize, StarlarkType>,
}

impl TypeResolver<'_> {
    /// `setType(id, type)` of the identifier at `offset`: a binding gets its type once; Java
    /// throws `IllegalArgumentException` (a crash, not a syntax error) when it already has one,
    /// e.g. a nested `def` redefined in a function, or a `def` of a name an annotated parameter
    /// or assignment typed first.
    ///
    /// PORT: Java's other `setType`, of a `Resolver.Function` (:237), cannot find a type set: each
    /// `def` and lambda has its own function and the pass visits it once.
    // Java: net/starlark/java/syntax/TypeResolver.java:225 TypeResolver.setType
    fn set_type(&mut self, offset: usize, name: &str, t: StarlarkType) {
        let (bindings, location) = self.bindings.expect("setType outside annotateFile");
        let Some(binding) = bindings.binding_of(offset) else {
            panic!("NullPointerException: no binding set on identifier '{name}'");
        };
        if let Some(previous) = self.binding_types.get(&binding) {
            panic!(
                "IllegalArgumentException: Expected type of binding {} to be null but was {}",
                bindings.describe(binding, location),
                previous
            );
        }
        self.binding_types.insert(binding, t.clone());
        self.annotations.binding_types.push((offset, t));
    }

    // Java: net/starlark/java/syntax/TypeResolver.java:55 TypeResolver.errorf
    fn errorf(&mut self, offset: usize, message: String) {
        self.errors.push(OffsetError { offset, message });
    }

    // Java: net/starlark/java/syntax/TypeResolver.java:65 TypeResolver.evalTypeOrArg
    fn eval_type_or_arg(&mut self, expr: &Expr) -> TypeOrConstructor {
        match expr {
            // Syntax sugar for union types, i.e. a|b == Union[a,b]
            Expr::Binary { x, op, y, .. } => {
                if *op == TokenKind::Pipe {
                    let x = self.eval_type(x);
                    let y = self.eval_type(y);
                    return TypeOrConstructor::Type(
                        union(vec![x, y]).expect("a union of two types is not empty"),
                    );
                }
                self.errorf(
                    expr.start(),
                    format!("binary operator '{op}' is not supported"),
                );
                TypeOrConstructor::Type(StarlarkType::Any)
            }
            Expr::TypeApplication {
                constructor, args, ..
            } => {
                let Some(constructor_object) = type_universe(&constructor.name) else {
                    self.errorf(
                        expr.start(),
                        format!("type constructor '{}' is not defined", constructor.name),
                    );
                    return TypeOrConstructor::Type(StarlarkType::Any);
                };
                let TypeOrConstructor::Constructor(constructor_proxy) = constructor_object else {
                    // app.getArguments(): an ImmutableList of expressions, printed as a list.
                    let arguments = args.iter().map(expr_to_string).collect::<Vec<_>>();
                    self.errorf(
                        expr.start(),
                        format!(
                            "'{}' is not a type constructor, cannot be applied to '[{}]'",
                            constructor.name,
                            arguments.join(", ")
                        ),
                    );
                    return TypeOrConstructor::Type(StarlarkType::Any);
                };
                let arguments: Vec<TypeOrConstructor> =
                    args.iter().map(|arg| self.eval_type_or_arg(arg)).collect();
                match constructor_proxy.invoke(&arguments) {
                    Ok(t) => TypeOrConstructor::Type(t),
                    Err(message) => {
                        self.errorf(expr.start(), message);
                        TypeOrConstructor::Type(StarlarkType::Any)
                    }
                }
            }
            Expr::Ident(id) => match type_universe(&id.name) {
                Some(result) => result,
                None => {
                    self.errorf(expr.start(), format!("type '{}' is not defined", id.name));
                    TypeOrConstructor::Type(StarlarkType::Any)
                }
            },
            _ => {
                self.errorf(
                    expr.start(),
                    format!("unexpected expression '{}'", expr_to_string(expr)),
                );
                TypeOrConstructor::Type(StarlarkType::Any)
            }
        }
    }

    // Java: net/starlark/java/syntax/TypeResolver.java:121 TypeResolver.evalType
    fn eval_type(&mut self, expr: &Expr) -> StarlarkType {
        match self.eval_type_or_arg(expr) {
            TypeOrConstructor::Type(t) => t,
            TypeOrConstructor::Constructor(_) => {
                self.errorf(
                    expr.start(),
                    format!(
                        "expected type arguments after the type constructor '{}'",
                        expr_to_string(expr)
                    ),
                );
                StarlarkType::Any
            }
        }
    }

    // Java: net/starlark/java/syntax/TypeResolver.java:135 TypeResolver.createFunctionType
    fn create_function_type(
        &mut self,
        parameters: &[Parameter],
        return_type_expr: Option<&Expr>,
    ) -> CallableType {
        let mut names = Vec::new();
        let mut types = Vec::new();
        let mut mandatory_parameters = Vec::new();
        let mut num_positional_parameters = 0;
        let mut star: Option<&Parameter> = None;
        let mut star_star: Option<&Parameter> = None;
        for param in parameters {
            match param {
                Parameter::Star(..) => {
                    star = Some(param);
                    continue;
                }
                Parameter::StarStar(..) => {
                    star_star = Some(param);
                    continue;
                }
                _ => {}
            }
            if star.is_none() {
                num_positional_parameters += 1;
            }
            let name = param.ident().expect("an ordinary parameter has a name");
            names.push(name.name.clone());
            types.push(match param.ty() {
                Some(t) => self.eval_type(t),
                None => StarlarkType::Any,
            });
            if let Parameter::Mandatory(..) = param
                && !mandatory_parameters.contains(&name.name)
            {
                mandatory_parameters.push(name.name.clone());
            }
        }
        let mut varargs_type = None;
        if let Some(star) = star
            && star.ident().is_some()
        {
            varargs_type = Some(match star.ty() {
                Some(t) => self.eval_type(t),
                None => StarlarkType::Any,
            });
        }
        let mut kwargs_type = None;
        if let Some(star_star) = star_star {
            kwargs_type = Some(match star_star.ty() {
                Some(t) => self.eval_type(t),
                None => StarlarkType::Any,
            });
        }
        let return_type = match return_type_expr {
            Some(t) => self.eval_type(t),
            None => StarlarkType::Any,
        };
        callable(
            names,
            types,
            /* num_positional_only_parameters= */ 0,
            num_positional_parameters,
            mandatory_parameters,
            varargs_type,
            kwargs_type,
            return_type,
        )
    }

    // ---- The visitor (Java's overrides of NodeVisitor, and NodeVisitor's traversal) ----

    fn visit_block(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.visit_stmt(stmt);
        }
    }

    fn visit_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            // Java: net/starlark/java/syntax/TypeResolver.java:248 TypeResolver.visit(AssignmentStatement)
            Stmt::Assign { lhs, ty, rhs, .. } => {
                if let Some(ty) = ty {
                    let t = self.eval_type(ty);
                    if let Expr::Ident(id) = lhs {
                        self.set_type(id.start, &id.name, t);
                    }
                }
                // Traverse children; RHS could contain a lambda.
                self.visit_expr(lhs);
                self.visit_expr(rhs);
            }
            Stmt::Expr(e) => self.visit_expr(e),
            Stmt::If {
                cond, then, els, ..
            } => {
                self.visit_expr(cond);
                self.visit_block(then);
                if let Some(els) = els {
                    self.visit_block(els);
                }
            }
            Stmt::For {
                vars,
                collection,
                body,
                ..
            } => {
                self.visit_expr(vars);
                self.visit_expr(collection);
                self.visit_block(body);
            }
            // Java: net/starlark/java/syntax/TypeResolver.java:258 TypeResolver.visit(DefStatement)
            Stmt::Def {
                name,
                params,
                ret,
                body,
                ..
            } => {
                let t = self.create_function_type(params, ret.as_ref());
                self.annotations
                    .function_types
                    .push((name.start, t.clone()));
                self.set_type(
                    name.start,
                    &name.name,
                    StarlarkType::Callable(std::sync::Arc::new(t)),
                );
                // super.visit(def): the parameters (visit(Parameter)), the return type (no
                // override), the body.
                for param in params {
                    self.visit_parameter(param);
                }
                self.visit_block(body);
            }
            Stmt::Return { result, .. } => {
                if let Some(r) = result {
                    self.visit_expr(r);
                }
            }
            // Java: net/starlark/java/syntax/TypeResolver.java:281 TypeResolver.visit(VarStatement)
            Stmt::Var { name, ty, .. } => {
                let t = self.eval_type(ty);
                self.set_type(name.start, &name.name, t);
                // No need to descend into type expression child.
            }
            // No override: NodeVisitor visits the identifier, the parameters and the definition,
            // none of which the pass evaluates.
            Stmt::TypeAlias { .. } | Stmt::Load { .. } | Stmt::Flow { .. } => {}
        }
    }

    // Java: net/starlark/java/syntax/TypeResolver.java:267 TypeResolver.visit(Parameter)
    fn visit_parameter(&mut self, param: &Parameter) {
        if let Some(id) = param.ident() {
            // Default to ANY for unannotated params.
            // This matches the behavior for the Resolver.Function's type.
            let t = match param.ty() {
                Some(ty) => self.eval_type(ty),
                None => StarlarkType::Any,
            };
            self.set_type(id.start, &id.name, t);
        }
        // super.visit(param): the identifier, the type (no override), the default value.
        if let Parameter::Optional(_, _, default) = param {
            self.visit_expr(default);
        }
    }

    fn visit_expr(&mut self, e: &Expr) {
        match e {
            Expr::Ident(_)
            | Expr::Int { .. }
            | Expr::Float { .. }
            | Expr::Str { .. }
            | Expr::Ellipsis { .. } => {}
            Expr::List { elems, .. } => {
                for x in elems {
                    self.visit_expr(x);
                }
            }
            Expr::Dict { entries, .. } => {
                for (k, v) in entries {
                    self.visit_expr(k);
                    self.visit_expr(v);
                }
            }
            Expr::Comprehension { body, clauses, .. } => {
                match &**body {
                    super::ast::CompBody::Expr(x) => self.visit_expr(x),
                    super::ast::CompBody::Entry(k, v) => {
                        self.visit_expr(k);
                        self.visit_expr(v);
                    }
                }
                for clause in clauses {
                    match clause {
                        super::ast::Clause::For { vars, iterable } => {
                            self.visit_expr(vars);
                            self.visit_expr(iterable);
                        }
                        super::ast::Clause::If { cond } => self.visit_expr(cond),
                    }
                }
            }
            Expr::Call { func, args, .. } => {
                self.visit_expr(func);
                for a in args {
                    match a {
                        super::ast::Argument::Positional(x)
                        | super::ast::Argument::Keyword(_, x)
                        | super::ast::Argument::Star(_, x)
                        | super::ast::Argument::StarStar(_, x) => self.visit_expr(x),
                    }
                }
            }
            Expr::Dot { obj, .. } => self.visit_expr(obj),
            Expr::Index { obj, key, .. } => {
                self.visit_expr(obj);
                self.visit_expr(key);
            }
            Expr::Slice {
                obj,
                start,
                stop,
                step,
                ..
            } => {
                self.visit_expr(obj);
                for x in [start, stop, step].into_iter().flatten() {
                    self.visit_expr(x);
                }
            }
            Expr::Binary { x, y, .. } => {
                self.visit_expr(x);
                self.visit_expr(y);
            }
            Expr::Unary { x, .. } => self.visit_expr(x),
            Expr::Conditional { then, cond, els } => {
                self.visit_expr(then);
                self.visit_expr(cond);
                self.visit_expr(els);
            }
            // Java: net/starlark/java/syntax/TypeResolver.java:288 TypeResolver.visit(LambdaExpression)
            Expr::Lambda {
                start,
                params,
                body,
            } => {
                let t = self.create_function_type(params, None);
                self.annotations.function_types.push((*start, t));
                for param in params {
                    self.visit_parameter(param);
                }
                self.visit_expr(body);
            }
            // NodeVisitor: the type (no override), then the value.
            Expr::Cast { value, .. } => self.visit_expr(value),
            Expr::IsInstance { value, ty, .. } => {
                self.visit_expr(value);
                self.visit_expr(ty);
            }
            Expr::TypeApplication { args, .. } => {
                for a in args {
                    self.visit_expr(a);
                }
            }
        }
    }
}

/// `TypeResolver.annotateFile(file, module)`: the errors (in Java's order) and the types of a
/// file that the resolver accepted. Java throws `SyntaxError.Exception` with the file's errors
/// when there is any; the caller makes them the file's syntax errors.
// Java: net/starlark/java/syntax/TypeResolver.java:310 TypeResolver.annotateFile
///
/// `bindings` are the resolver's for `stmts` ([`super::resolver::resolve_file_with_bindings`]);
/// `location` gives the text of an offset's location (for `Binding.toString`).
pub fn annotate_file(
    stmts: &[Stmt],
    bindings: &ResolvedBindings,
    location: &dyn Fn(usize) -> String,
) -> (Vec<OffsetError>, TypeAnnotations) {
    let mut r = TypeResolver {
        errors: Vec::new(),
        annotations: TypeAnnotations::default(),
        bindings: Some((bindings, location)),
        binding_types: HashMap::new(),
    };
    r.visit_block(stmts);
    (r.errors, r.annotations)
}

/// `TypeResolver.evalTypeExpression(expr, module)`: the type of a type expression, or the errors.
// Java: net/starlark/java/syntax/TypeResolver.java:204 TypeResolver.evalTypeExpression
pub fn eval_type_expression(expr: &Expr) -> Result<StarlarkType, Vec<OffsetError>> {
    let mut r = TypeResolver {
        errors: Vec::new(),
        annotations: TypeAnnotations::default(),
        bindings: None,
        binding_types: HashMap::new(),
    };
    let result = r.eval_type(expr);
    if !r.errors.is_empty() {
        return Err(r.errors);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    //! Port of `src/test/java/net/starlark/java/syntax/TypeResolverTest.java`.

    use super::super::ast::{Expr, Parameter, Stmt};
    use super::super::lexer::OffsetError;
    use super::super::resolver::{ResolverModule, Scope, Undefined, resolve_file_with_bindings};
    use super::super::{JavaOptions, ParsedFile, parse_file};
    use super::{TypeAnnotations, annotate_file, eval_type_expression};
    use crate::types::{self, CallableType, StarlarkType};

    /// `FileOptions.builder().allowTypeSyntax(true)` with type checking: strict type
    /// expressions, resolved.
    fn options() -> JavaOptions {
        JavaOptions {
            allow_type_syntax: true,
            tolerate_invalid_type_expressions: false,
            resolve_type_syntax: true,
            allow_toplevel_rebinding: true,
            ..JavaOptions::DEFAULT
        }
    }

    fn parse(src: &str) -> ParsedFile {
        let parsed = parse_file("test.bzl", src, options());
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        parsed
    }

    /// `evalType(type)`: `Expression.parseTypeExpression` then `evalTypeExpression`; the error
    /// is the first message, as `SyntaxError.Exception.getMessage()`.
    fn eval_type(ty: &str) -> Result<StarlarkType, String> {
        let parsed = parse(&format!("x : {ty}\n"));
        let Stmt::Var { ty, .. } = &parsed.statements[0] else {
            panic!("a var statement");
        };
        eval_type_expression(ty).map_err(|errors| errors[0].message.clone())
    }

    /// `Resolver.moduleWithPredeclared()`: no predeclared names.
    struct NoPredeclared;

    impl ResolverModule for NoPredeclared {
        fn resolve(&self, name: &str) -> Result<Scope, Undefined> {
            Err(Undefined {
                message: format!("name '{name}' is not defined"),
                candidates: Some(Vec::new()),
            })
        }
    }

    /// The test's `annotateFile`: `Resolver.resolveFile` (its errors are not checked), then
    /// `TypeResolver.annotateFile`.
    fn resolve_and_annotate(parsed: &ParsedFile) -> (Vec<OffsetError>, TypeAnnotations) {
        let (_, bindings) =
            resolve_file_with_bindings(&parsed.statements, &NoPredeclared, options());
        annotate_file(&parsed.statements, &bindings, &|offset| {
            parsed.locs.location(offset).to_string()
        })
    }

    /// The message of the panic `annotateFile` of `src` (parsed as `file`) ends in.
    fn annotate_panics(file: &str, src: &str) -> String {
        let parsed = parse_file(file, src, options());
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            resolve_and_annotate(&parsed)
        }))
        .expect_err("annotateFile throws");
        p.downcast_ref::<String>()
            .cloned()
            .expect("a formatted panic")
    }

    fn annotate(src: &str) -> (ParsedFile, TypeAnnotations) {
        let parsed = parse(src);
        let (errors, annotations) = resolve_and_annotate(&parsed);
        assert!(errors.is_empty(), "{errors:?}");
        (parsed, annotations)
    }

    fn def_of(stmt: &Stmt) -> (&super::super::ast::Ident, &[Parameter], &[Stmt]) {
        match stmt {
            Stmt::Def {
                name, params, body, ..
            } => (name, params, body),
            other => panic!("not a def: {other:?}"),
        }
    }

    fn function_type<'a>(a: &'a TypeAnnotations, offset: usize) -> &'a CallableType {
        a.function_type(offset).expect("a function type")
    }

    // Java: TypeResolverTest.java:94 TypeResolverTest.evalType_primitives
    #[test]
    fn eval_type_primitives() {
        assert_eq!(eval_type("None"), Ok(StarlarkType::None));
        assert_eq!(eval_type("bool"), Ok(StarlarkType::Bool));
        assert_eq!(eval_type("int"), Ok(StarlarkType::Int));
        assert_eq!(eval_type("float"), Ok(StarlarkType::Float));
        assert_eq!(eval_type("str"), Ok(StarlarkType::Str));
    }

    // Java: TypeResolverTest.java:103 TypeResolverTest.evalType_union
    #[test]
    fn eval_type_union() {
        assert_eq!(
            eval_type("int|bool"),
            types::union(vec![StarlarkType::Int, StarlarkType::Bool])
        );
    }

    // Java: TypeResolverTest.java:110 TypeResolverTest.evalType_list
    #[test]
    fn eval_type_list() {
        assert_eq!(eval_type("list[int]"), Ok(types::list(StarlarkType::Int)));
        assert_eq!(
            eval_type("list[list[int]]"),
            Ok(types::list(types::list(StarlarkType::Int)))
        );
        assert_eq!(
            eval_type("list[int, bool]"),
            Err("list[] accepts exactly 1 argument but got 2".to_owned())
        );
        assert_eq!(
            eval_type("list[[int]]"),
            Err("unexpected expression '[int]'".to_owned())
        );
    }

    // Java: TypeResolverTest.java:123 TypeResolverTest.evalType_dict
    #[test]
    fn eval_type_dict() {
        assert_eq!(
            eval_type("dict[int, str]"),
            Ok(types::dict(StarlarkType::Int, StarlarkType::Str))
        );
        assert_eq!(
            eval_type("dict[int, list[str]]"),
            Ok(types::dict(
                StarlarkType::Int,
                types::list(StarlarkType::Str)
            ))
        );
        assert_eq!(
            eval_type("dict[int]"),
            Err("dict[] accepts exactly 2 arguments but got 1".to_owned())
        );
        assert_eq!(
            eval_type("dict[int, str, bool]"),
            Err("dict[] accepts exactly 2 arguments but got 3".to_owned())
        );
        assert_eq!(
            eval_type("dict"),
            Err("expected type arguments after the type constructor 'dict'".to_owned())
        );
    }

    // Java: TypeResolverTest.java:145 TypeResolverTest.evalType_unknownIdentifier
    #[test]
    fn eval_type_unknown_identifier() {
        assert_eq!(
            eval_type("Foo"),
            Err("type 'Foo' is not defined".to_owned())
        );
    }

    // Java: TypeResolverTest.java:151 TypeResolverTest.evalType_badTypeApplications
    #[test]
    fn eval_type_bad_type_applications() {
        assert_eq!(
            eval_type("int[bool]"),
            Err("'int' is not a type constructor, cannot be applied to '[bool]'".to_owned())
        );
        assert_eq!(
            eval_type("Foo[int]"),
            Err("type constructor 'Foo' is not defined".to_owned())
        );
        assert_eq!(
            eval_type("list"),
            Err("expected type arguments after the type constructor 'list'".to_owned())
        );
    }

    // Java: TypeResolverTest.java:167 TypeResolverTest.annotateFile_setsFunctionType_basic
    #[test]
    fn annotate_file_sets_function_type_basic() {
        let (parsed, a) = annotate(
            "def f(a : int, b = 1, *c : bool, d : str = \"abc\", e, **f : int) -> bool:\n  pass\n",
        );
        let (name, _, _) = def_of(&parsed.statements[0]);
        let t = function_type(&a, name.start);
        assert_eq!(t.parameter_names, ["a", "b", "d", "e"]);
        assert_eq!(
            t.parameter_types,
            [
                StarlarkType::Int,
                StarlarkType::Any,
                StarlarkType::Str,
                StarlarkType::Any
            ]
        );
        assert_eq!(t.num_positional_only_parameters, 0);
        assert_eq!(t.num_positional_parameters, 2);
        assert_eq!(t.mandatory_parameters, ["a", "e"]);
        assert_eq!(t.varargs_type, Some(StarlarkType::Bool));
        assert_eq!(t.kwargs_type, Some(StarlarkType::Int));
        assert_eq!(t.return_type, StarlarkType::Bool);
    }

    // Java: TypeResolverTest.java:189 TypeResolverTest.annotateFile_setsFunctionType_omittedDetailsHandledCorrectly
    #[test]
    fn annotate_file_sets_function_type_omitted_details_handled_correctly() {
        let (parsed, a) = annotate("def f(*a, **b):\n  pass\n");
        let (name, _, _) = def_of(&parsed.statements[0]);
        let t = function_type(&a, name.start);
        assert!(t.parameter_names.is_empty());
        assert!(t.parameter_types.is_empty());
        assert_eq!(t.varargs_type, Some(StarlarkType::Any));
        assert_eq!(t.kwargs_type, Some(StarlarkType::Any));
        assert_eq!(t.return_type, StarlarkType::Any);

        let (parsed, a) = annotate("def f():\n  pass\n");
        let (name, _, _) = def_of(&parsed.statements[0]);
        let t = function_type(&a, name.start);
        assert_eq!(t.varargs_type, None);
        assert_eq!(t.kwargs_type, None);
        assert_eq!(t.return_type, StarlarkType::Any);
    }

    // Java: TypeResolverTest.java:217 TypeResolverTest.annotateFile_reachesInnerFunctions
    #[test]
    fn annotate_file_reaches_inner_functions() {
        let (parsed, a) = annotate("def f():\n  def g(a : int):\n    pass\n");
        let (_, _, body) = def_of(&parsed.statements[0]);
        let (inner, _, _) = def_of(&body[0]);
        let t = function_type(&a, inner.start);
        assert_eq!(t.parameter_names, ["a"]);
        assert_eq!(t.parameter_types, [StarlarkType::Int]);
    }

    fn lambda_of(e: &Expr) -> (usize, &[Parameter], &Expr) {
        match e {
            Expr::Lambda {
                start,
                params,
                body,
            } => (*start, params, body),
            other => panic!("not a lambda: {other:?}"),
        }
    }

    fn expr_stmt(stmt: &Stmt) -> &Expr {
        match stmt {
            Stmt::Expr(e) => e,
            other => panic!("not an expression statement: {other:?}"),
        }
    }

    // Java: TypeResolverTest.java:233 TypeResolverTest.annotateFile_setsFunctionType_onLambdas
    #[test]
    fn annotate_file_sets_function_type_on_lambdas() {
        let (parsed, a) = annotate("lambda x: 123\n");
        let (start, _, _) = lambda_of(expr_stmt(&parsed.statements[0]));
        let t = function_type(&a, start);
        assert_eq!(t.parameter_names, ["x"]);
        assert_eq!(t.parameter_types, [StarlarkType::Any]);
        assert_eq!(t.return_type, StarlarkType::Any);

        let (parsed, a) = annotate("lambda x: lambda y: 123\n");
        let (_, _, body) = lambda_of(expr_stmt(&parsed.statements[0]));
        let (inner, _, _) = lambda_of(body);
        assert!(a.function_type(inner).is_some());
    }

    // Java: TypeResolverTest.java:259 TypeResolverTest.annotateFile_doesNotSetTypeOnStarlarkFileFunction
    #[test]
    fn annotate_file_does_not_set_type_on_starlark_file_function() {
        // The file's own function has no syntax node here: the pass sets no type but those of
        // `def`s and lambdas.
        let (_, a) = annotate("pass\n");
        assert!(a.function_types.is_empty());
    }

    // Java: TypeResolverTest.java:266 TypeResolverTest.annotateFile_setsBindingType_nullByDefault
    #[test]
    fn annotate_file_sets_binding_type_null_by_default() {
        let (parsed, a) = annotate("x = 1\n");
        let Stmt::Assign {
            lhs: Expr::Ident(id),
            ..
        } = &parsed.statements[0]
        else {
            panic!("an assignment");
        };
        assert_eq!(a.binding_type(id.start), None);
    }

    // Java: TypeResolverTest.java:278 TypeResolverTest.annotateFile_setsBindingType_var
    #[test]
    fn annotate_file_sets_binding_type_var() {
        let (parsed, a) = annotate("x : int\n");
        let Stmt::Var { name, .. } = &parsed.statements[0] else {
            panic!("a var statement");
        };
        assert_eq!(a.binding_type(name.start), Some(&StarlarkType::Int));
    }

    // Java: TypeResolverTest.java:290 TypeResolverTest.annotateFile_setsBindingType_assignment
    #[test]
    fn annotate_file_sets_binding_type_assignment() {
        let (parsed, a) =
            annotate("x : int = 5\nx = 6  # not clobbered by annotation-less reassignment\n");
        let Stmt::Assign {
            lhs: Expr::Ident(id),
            ..
        } = &parsed.statements[0]
        else {
            panic!("an assignment");
        };
        assert_eq!(a.binding_type(id.start), Some(&StarlarkType::Int));
    }

    // Java: TypeResolverTest.java:304 TypeResolverTest.annotateFile_setsBindingType_functionIdentifier
    #[test]
    fn annotate_file_sets_binding_type_function_identifier() {
        let (parsed, a) = annotate("def f(x : int):\n  pass\n");
        let (name, _, _) = def_of(&parsed.statements[0]);
        let Some(StarlarkType::Callable(t)) = a.binding_type(name.start) else {
            panic!("a callable type");
        };
        assert_eq!(t.get_parameter_type_by_pos(0), &StarlarkType::Int);
    }

    // Java: TypeResolverTest.java:319 TypeResolverTest.annotateFile_setsBindingType_functionParams
    #[test]
    fn annotate_file_sets_binding_type_function_params() {
        let (parsed, a) = annotate(
            "def f(a : int, b = 1, *c : bool, d : str = \"abc\", e, **f : int) -> bool:\n  pass\n",
        );
        let (_, params, _) = def_of(&parsed.statements[0]);
        let binding_types: Vec<StarlarkType> = params
            .iter()
            .map(|p| a.binding_type(p.ident().unwrap().start).unwrap().clone())
            .collect();
        assert_eq!(
            binding_types,
            [
                StarlarkType::Int,
                StarlarkType::Any,
                StarlarkType::Bool,
                StarlarkType::Str,
                StarlarkType::Any,
                StarlarkType::Int
            ]
        );
    }

    // Java: TypeResolverTest.java:337 TypeResolverTest.annotateFile_setsBindingType_lambdaParams
    #[test]
    fn annotate_file_sets_binding_type_lambda_params() {
        let (parsed, a) = annotate("lambda x, y: 123\n");
        let (_, params, _) = lambda_of(expr_stmt(&parsed.statements[0]));
        let binding_types: Vec<StarlarkType> = params
            .iter()
            .map(|p| a.binding_type(p.ident().unwrap().start).unwrap().clone())
            .collect();
        assert_eq!(binding_types, [StarlarkType::Any, StarlarkType::Any]);
    }

    // Java: TypeResolverTest.java:352 TypeResolverTest.annotateFile_setsBindingType_insideFunctions
    #[test]
    fn annotate_file_sets_binding_type_inside_functions() {
        let (parsed, a) = annotate("def f():\n  x : int\n");
        let (_, _, body) = def_of(&parsed.statements[0]);
        let Stmt::Var { name, .. } = &body[0] else {
            panic!("a var statement");
        };
        assert_eq!(a.binding_type(name.start), Some(&StarlarkType::Int));
    }

    // Java: TypeResolverTest.java:365 TypeResolverTest.annotateFile_toleratesBareStarParam
    #[test]
    fn annotate_file_tolerates_bare_star_param() {
        annotate("def f(*, x):\n    pass\n");
    }

    /// Not a Java test: an invalid annotation of a `def` parameter is reported twice, as Java
    /// does (`createFunctionType`, then `visit(Parameter)`), at the annotation.
    #[test]
    fn an_invalid_parameter_annotation_is_reported_twice() {
        let parsed = parse("def f(a : Foo):\n  pass\n");
        let (errors, _) = resolve_and_annotate(&parsed);
        let messages: Vec<&str> = errors.iter().map(|e| e.message.as_str()).collect();
        assert_eq!(
            messages,
            ["type 'Foo' is not defined", "type 'Foo' is not defined"]
        );
        assert!(errors.iter().all(|e| e.offset == 10));
    }

    /// StarlarkTypesTest.typeResolverDoesRunWithTypeCheckingFlag at this level: the second
    /// `def g` types a binding the first one typed; Java's `setType` throws.
    // Java: com/google/devtools/build/lib/starlark/StarlarkTypesTest.java:151 StarlarkTypesTest.typeResolverDoesRunWithTypeCheckingFlag
    #[test]
    fn a_binding_typed_twice_throws() {
        let message = annotate_panics(
            "/workspace/test/foo.bzl",
            "def f() -> None:\n    def g():\n        pass\n    def g():\n        pass\n",
        );
        assert!(
            message.contains(
                "Expected type of binding local[0] g @ /workspace/test/foo.bzl:2:9 to be null but \
                 was Callable[[], Any]"
            ),
            "{message}"
        );
    }

    /// The same with `g` used by a nested function (its binding is a `cell`), and with a
    /// parameter's binding typed first (Resolver.Binding.toString, TypeResolver.setType).
    // Java: net/starlark/java/syntax/TypeResolver.java:225 TypeResolver.setType
    #[test]
    fn a_binding_typed_twice_names_its_scope_and_first_declaration() {
        let message = annotate_panics(
            "t.bzl",
            "def f() -> None:\n    def g():\n        pass\n    def h():\n        return g\n    \
             def g():\n        pass\n",
        );
        assert!(
            message.contains("Expected type of binding cell[0] g @ t.bzl:2:9 to be null"),
            "{message}"
        );
        let message = annotate_panics("t.bzl", "def f(x, g: int):\n    def g():\n        pass\n");
        assert!(
            message.contains(
                "Expected type of binding local[1] g @ t.bzl:1:10 to be null but was int"
            ),
            "{message}"
        );
    }
}
