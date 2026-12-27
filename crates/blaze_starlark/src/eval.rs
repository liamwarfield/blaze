//! Compiling and executing Starlark files and calling frozen functions.
//!
//! Java: com/google/devtools/build/lib/skyframe/BzlCompileFunction.java (compile),
//! BzlLoadFunction.executeBzlFile and PackageFunction's BUILD execution (exec), and
//! `Starlark.call` for rule implementations. Threading rules (docs/research/05-starlark-rust.md
//! 6.2):
//! - one `Module` per evaluation unit, created and dropped on one thread;
//! - only `FrozenModule` / `OwnedFrozenValue` or plain Rust data leave an evaluation;
//! - evaluation recurses on the native stack (calls, repr, freezing, GC of deep values), so run
//!   it on a thread from [`run_on_evaluation_thread`] or with at least [`EVAL_STACK_SIZE`].

use std::cell::RefCell;
use std::fmt;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::environment::FrozenModule;
use starlark::environment::Globals;
use starlark::environment::Module;
use starlark::eval::Evaluator;
use starlark::starlark_simple_value;
use starlark::syntax::AstModule;
use starlark::values::Freeze;
use starlark::values::FreezeResult;
use starlark::values::Freezer;
use starlark::values::FrozenHeapRef;
use starlark::values::FrozenValue;
use starlark::values::NoSerialize;
use starlark::values::OwnedFrozenValue;
use starlark::values::StarlarkValue;
use starlark::values::Trace;
use starlark::values::Tracer;
use starlark::values::Value;
use starlark::values::ValueLike;
use starlark::values::starlark_value;

use crate::error::EvalError;
use crate::error::EvalErrorKind;
use crate::error::Location;
use crate::error::SyntaxError;
use crate::file_kind::FileKind;
use crate::loader::LoadMap;
use crate::loader::LoadRequest;
use crate::loader::load_requests;
use crate::syntax::BuildFileFacts;
use crate::thread::ThreadContext;

/// Native stack size for evaluation threads. Virtual memory only; pages are committed on use.
pub const EVAL_STACK_SIZE: usize = 256 << 20;

/// Default Starlark call depth limit (frames, natives included). starlark-rust's default is 50;
/// Bazel has no fixed limit (only the JVM stack).
pub const DEFAULT_MAX_CALLSTACK: usize = 1000;

/// Knobs for one evaluation.
#[derive(Clone)]
pub struct EvalOptions {
    pub max_callstack_size: usize,
    /// Set to true to interrupt the evaluation (Java `InterruptedException`).
    pub cancelled: Option<Arc<AtomicBool>>,
    /// The computation steps of a BUILD file's or symbolic macro's thread: the count it starts
    /// from and its limit, and where its count is left when it stops (Java's
    /// `TargetDefinitionContext.StartedThreadComputationStepUpdater`).
    pub computation_steps: Option<Arc<ComputationSteps>>,
}

impl Default for EvalOptions {
    fn default() -> Self {
        EvalOptions {
            max_callstack_size: DEFAULT_MAX_CALLSTACK,
            cancelled: None,
            computation_steps: None,
        }
    }
}

/// The computation steps of one evaluation (see [`EvalOptions::computation_steps`]).
#[derive(Debug)]
pub struct ComputationSteps {
    /// Steps already counted for the package (`thread.incrementExecutedSteps(context's steps)`).
    pub start: u64,
    /// `thread.setMaxExecutionSteps(limit)`: `u64::MAX` for none.
    pub max: u64,
    /// The evaluator's executed steps when it stopped (`thread.getExecutedSteps()`).
    pub executed: std::sync::atomic::AtomicU64,
}

impl ComputationSteps {
    pub fn new(start: u64, max: u64) -> ComputationSteps {
        ComputationSteps {
            start,
            max,
            executed: std::sync::atomic::AtomicU64::new(start),
        }
    }

    /// The count the evaluation left (`getExecutedSteps` at `close`).
    pub fn executed(&self) -> u64 {
        self.executed.load(Ordering::Relaxed)
    }
}

/// Configures `eval` for Java's computation steps: compiled into the code it compiles when the
/// semantics count them, and started from `opts`' count and limit.
fn configure_computation_steps(eval: &mut Evaluator, ctx: &ThreadContext, opts: &EvalOptions) {
    if ctx.semantics.counts_computation_steps() {
        eval.enable_computation_steps();
    }
    if let Some(steps) = &opts.computation_steps {
        // Java: com/google/devtools/build/lib/packages/TargetDefinitionContext.java:278 TargetDefinitionContext.StartedThreadComputationStepUpdater.<init>
        eval.increment_executed_steps(steps.start);
        eval.set_max_execution_steps(steps.max);
    }
}

/// Records where `eval`'s count stopped (Java `StartedThreadComputationStepUpdater.close`, which
/// runs also when the evaluation fails).
fn record_computation_steps(eval: &Evaluator, opts: &EvalOptions) {
    if let Some(steps) = &opts.computation_steps {
        steps
            .executed
            .store(eval.executed_steps(), Ordering::Relaxed);
    }
}

/// A parsed and statically checked file (Java `BzlCompileValue` / `CompiledBuildFile`).
pub struct CompiledFile {
    pub kind: FileKind,
    pub ast: AstModule,
    pub loads: Vec<LoadRequest>,
    /// BUILD only: glob/subpackages prefetch patterns and generator names.
    pub build_facts: BuildFileFacts,
    /// Java's syntax tree of the file, kept from [`compile_with_options`] for [`resolve`], which
    /// takes it (so that a compiled file Skyframe keeps does not pin it). Empty otherwise;
    /// `resolve` then parses again.
    pub java_tree: std::sync::Mutex<Option<Box<crate::syntax::java::ParsedFile>>>,
    /// Whether the file was compiled with type checking (`FileOptions.type_checking`), so that
    /// a [`resolve`] that parses again (the kept tree already taken: a second resolve of a
    /// compiled file Skyframe kept) runs the type pass as the first did.
    pub type_checking: bool,
    /// The type pass's function types (Java `Resolver.Function.getFunctionType()` of each `def`
    /// and `lambda`), set when the file is resolved with type syntax ([`compile_and_resolve`],
    /// [`resolve`]); the evaluator checks calls against them (starlark-rust patch 0098, Java
    /// `StarlarkFunction.ArgumentProcessor.call`, StarlarkFunction.java:548-582).
    pub java_function_types: std::sync::Mutex<Option<Arc<crate::type_checker::JavaTypes>>>,
}

impl CompiledFile {
    /// [`CompiledFile::java_function_types`]' value.
    pub fn java_function_types(&self) -> Option<Arc<crate::type_checker::JavaTypes>> {
        self.java_function_types
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl std::fmt::Debug for CompiledFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledFile")
            .field("kind", &self.kind)
            .field("loads", &self.loads)
            .field("build_facts", &self.build_facts)
            .finish_non_exhaustive()
    }
}

/// Parses `source` as a file of `kind` and runs Bazel's static checks.
pub fn compile(kind: FileKind, file_name: &str, source: String) -> Result<CompiledFile, EvalError> {
    compile_with_options(kind, kind.file_options(), file_name, source)
}

/// Java's static errors of a file before the resolver: the scanner's and parser's errors (every
/// one, with Java's recovery) and, for BUILD and the other `.bazel` files,
/// `DotBazelFileSyntaxChecker`'s. Also returns the parsed Java tree.
fn java_static_errors(
    kind: FileKind,
    options: crate::file_kind::FileOptions,
    file_name: &str,
    source: &str,
) -> (crate::syntax::java::ParsedFile, Vec<SyntaxError>) {
    use crate::syntax::java;
    let jopts = java::JavaOptions::from_file_options(options);
    let parsed = java::parse_file(file_name, source, jopts);
    if !parsed.errors.is_empty() {
        let errors = parsed.errors.clone();
        return (parsed, errors);
    }
    // Java: PackageFunction.java:1380 checkBuildSyntax (and the module/repo file checkers) run
    // after parsing, before compileFile.
    if let Some((where_, can_load_bzl, allow_literal_star_star_args)) =
        kind.dot_bazel_checker_config()
    {
        let checker = crate::syntax::dot_bazel::Checker {
            where_,
            can_load_bzl,
            allow_literal_star_star_args,
        };
        let errors: Vec<SyntaxError> = java::dot_bazel::check(&checker, &parsed.statements)
            .into_iter()
            .map(|e| SyntaxError {
                location: parsed.locs.location(e.offset),
                message: e.message,
            })
            .collect();
        if !errors.is_empty() {
            return (parsed, errors);
        }
    }
    (parsed, Vec::new())
}

/// The Java resolver's errors of `parsed` (Program.compileFile after parsing).
fn java_resolver_errors(
    parsed: &crate::syntax::java::ParsedFile,
    module: &dyn crate::syntax::java::resolver::ResolverModule,
    options: crate::file_kind::FileOptions,
) -> Vec<SyntaxError> {
    java_resolve(parsed, module, options).0
}

/// [`java_resolver_errors`] and the resolver's bindings (for the type pass).
fn java_resolve(
    parsed: &crate::syntax::java::ParsedFile,
    module: &dyn crate::syntax::java::resolver::ResolverModule,
    options: crate::file_kind::FileOptions,
) -> (
    Vec<SyntaxError>,
    crate::syntax::java::resolver::ResolvedBindings,
) {
    use crate::syntax::java;
    let (errors, bindings) = java::resolver::resolve_file_with_bindings(
        &parsed.statements,
        module,
        java::JavaOptions::from_file_options(options),
    );
    let errors = errors
        .into_iter()
        .map(|e| SyntaxError {
            location: parsed.locs.location(e.offset),
            message: e.message,
        })
        .collect();
    (errors, bindings)
}

/// `TypeResolver.annotateFile` of a file the resolver accepted, when the file is type checked
/// (Java `Program.compileFile`: after `Resolver.resolveFile` without errors, if the options say
/// `resolveTypeSyntax`): its errors as the file's syntax errors.
// Java: net/starlark/java/syntax/Program.java:108 Program.compileFile
fn java_type_errors(
    parsed: &crate::syntax::java::ParsedFile,
    bindings: &crate::syntax::java::resolver::ResolvedBindings,
) -> (
    Vec<SyntaxError>,
    Option<Arc<crate::type_checker::JavaTypes>>,
) {
    if !parsed.options.resolve_type_syntax {
        return (Vec::new(), None);
    }
    let (errors, annotations) =
        crate::syntax::java::type_resolver::annotate_file(&parsed.statements, bindings, &|o| {
            parsed.locs.location(o).to_string()
        });
    let errors = errors
        .into_iter()
        .map(|e| SyntaxError {
            location: parsed.locs.location(e.offset),
            message: e.message,
        })
        .collect();
    // Each def's and lambda's type, kept on its resolved function (the evaluator reads it as
    // StarlarkFunction does, StarlarkFunction.java:97).
    // Java: net/starlark/java/syntax/TypeResolver.java:237 TypeResolver.setType
    let types = crate::type_checker::JavaTypes(
        annotations
            .function_types
            .into_iter()
            .map(|(offset, t)| {
                (
                    offset as u32,
                    Arc::new(crate::type_checker::JavaCallable(t))
                        as Arc<dyn starlark::eval::JavaFunctionType>,
                )
            })
            .collect(),
    );
    (errors, Some(Arc::new(types)))
}

/// A resolver module in which every valid name is predeclared: the resolver's errors that do
/// not depend on the predeclared names. The identifiers the parser's recovery makes (not valid
/// identifiers) are undefined in every module, so Java reports them ("contains syntax errors",
/// Resolver.java:946) whatever the names are.
struct EveryNamePredeclared;

impl crate::syntax::java::resolver::ResolverModule for EveryNamePredeclared {
    fn resolve(
        &self,
        name: &str,
    ) -> Result<crate::syntax::java::resolver::Scope, crate::syntax::java::resolver::Undefined>
    {
        if !crate::syntax::java::ast::is_valid_identifier(name) {
            return Err(crate::syntax::java::resolver::Undefined {
                message: format!("name '{name}' is not defined"),
                candidates: Some(Vec::new()),
            });
        }
        Ok(crate::syntax::java::resolver::Scope::Predeclared)
    }
}

/// [`compile`] with explicit [`crate::file_kind::FileOptions`] (Java `FileOptions` whose values
/// depend on flags: `allowTypeSyntax`).
///
/// The errors are Bazel's, from Java's front end (`crate::syntax::java`): every scanner and
/// parser error of the file; for BUILD and the other `.bazel` files then
/// `DotBazelFileSyntaxChecker`'s; then the resolver's errors that do not depend on the
/// predeclared names (for a .bzl file also after its parse errors, on the recovered tree, as
/// `compile_and_resolve`). PORT: Java's list also has the resolver's undefined-name errors; they
/// need the predeclared names, which [`compile_and_resolve`] takes. Callers that have them
/// should use it.
// Java: com/google/devtools/build/lib/skyframe/BzlCompileFunction.java:216 compileInternal
// Java: com/google/devtools/build/lib/skyframe/PackageFunction.java:1366 compileBuildFile
pub fn compile_with_options(
    kind: FileKind,
    options: crate::file_kind::FileOptions,
    file_name: &str,
    source: String,
) -> Result<CompiledFile, EvalError> {
    let (parsed, mut errors) = java_static_errors(kind, options, file_name, &source);
    // Java: as compile_and_resolve; a .bzl file's parse errors are followed by the resolver's
    // errors on the recovered tree (BzlCompileFunction.java:234).
    let parse_failed = !parsed.errors.is_empty();
    if !errors.is_empty() && (kind.dot_bazel_checker_config().is_some() || !parse_failed) {
        return Err(EvalError::syntax(errors));
    }
    errors.extend(java_resolver_errors(
        &parsed,
        &EveryNamePredeclared,
        options,
    ));
    if !errors.is_empty() {
        return Err(EvalError::syntax(errors));
    }
    let compiled = compile_starlark_rust(kind, options, file_name, source)?;
    *compiled.java_tree.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(parsed));
    Ok(compiled)
}

/// Java's compile of a file against its predeclared names: every static error Bazel reports
/// for it, in Bazel's order (BzlCompileFunction / PackageFunction.compileBuildFile:
/// `StarlarkFile.parse`, for BUILD files `checkBuildSyntax`, `Program.compileFile`). `names` are
/// the predeclared and universal names; `guarded` gives the message of a predeclared name whose
/// `GuardedValue` is not accessible (Java `Module.resolve`).
// Java: net/starlark/java/syntax/Program.java:101 Program.compileFile
pub fn compile_and_resolve(
    kind: FileKind,
    options: crate::file_kind::FileOptions,
    file_name: &str,
    source: String,
    names: Vec<String>,
    guarded: &dyn Fn(&str) -> Option<String>,
) -> Result<CompiledFile, EvalError> {
    if source.len() < PARALLEL_COMPILE_LEN {
        let function_types = java_compile(kind, options, file_name, &source, names, guarded)?;
        let compiled = compile_starlark_rust(kind, options, file_name, source)?;
        return Ok(with_function_types(compiled, function_types));
    }
    // PORT: no Java counterpart (performance): a large file's two parses run side by side. The
    // result of the second one is used only if Java's front end accepts the file, as above.
    std::thread::scope(|scope| {
        let text = source.clone();
        let compiled = std::thread::Builder::new()
            .name("starlark-compile".to_owned())
            .stack_size(EVAL_STACK_SIZE)
            .spawn_scoped(scope, move || {
                compile_starlark_rust(kind, options, file_name, text)
            });
        let function_types = java_compile(kind, options, file_name, &source, names, guarded)?;
        let compiled = match compiled {
            Ok(thread) => thread
                .join()
                .unwrap_or_else(|payload| std::panic::resume_unwind(payload))?,
            Err(_) => compile_starlark_rust(kind, options, file_name, source)?,
        };
        Ok(with_function_types(compiled, function_types))
    })
}

/// [`CompiledFile::java_function_types`]' value.
type FunctionTypes = Option<Arc<crate::type_checker::JavaTypes>>;

/// The source length from which [`compile_and_resolve`] parses on two threads.
const PARALLEL_COMPILE_LEN: usize = 1 << 20;

fn with_function_types(compiled: CompiledFile, function_types: FunctionTypes) -> CompiledFile {
    *compiled
        .java_function_types
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = function_types;
    compiled
}

/// The part of [`compile_and_resolve`] that reports Java's errors.
// Java: net/starlark/java/syntax/Program.java:101 Program.compileFile
fn java_compile(
    kind: FileKind,
    options: crate::file_kind::FileOptions,
    file_name: &str,
    source: &str,
    names: Vec<String>,
    guarded: &dyn Fn(&str) -> Option<String>,
) -> Result<FunctionTypes, EvalError> {
    let module = crate::syntax::java::PredeclaredModule::new(names, guarded);
    let (parsed, mut errors) = java_static_errors(kind, options, file_name, source);
    // Java: PackageFunction.java:1367 returns a BUILD file's parse errors alone; for a .bzl
    // file, compileFile resolves the partial tree and adds the resolver's errors
    // (BzlCompileFunction.java:234).
    let parse_failed = !parsed.errors.is_empty();
    if !errors.is_empty() && (kind.dot_bazel_checker_config().is_some() || !parse_failed) {
        return Err(EvalError::syntax(errors));
    }
    let (resolver_errors, bindings) = java_resolve(&parsed, &module, options);
    errors.extend(resolver_errors);
    if !errors.is_empty() {
        return Err(EvalError::syntax(errors));
    }
    let (type_errors, function_types) = java_type_errors(&parsed, &bindings);
    if !type_errors.is_empty() {
        return Err(EvalError::syntax(type_errors));
    }
    Ok(function_types)
}

/// starlark-rust's parse and Blaze's remaining checks of a file Java's front end accepts.
fn compile_starlark_rust(
    kind: FileKind,
    options: crate::file_kind::FileOptions,
    file_name: &str,
    source: String,
) -> Result<CompiledFile, EvalError> {
    let ast =
        AstModule::parse(file_name, source, &kind.dialect_with_options(options)).map_err(|e| {
            let location = e
                .span()
                .map(Location::of_span_start)
                .unwrap_or_else(|| Location {
                    file: file_name.to_owned(),
                    line: 0,
                    column: 0,
                });
            EvalError::syntax(vec![SyntaxError {
                location,
                message: crate::error::bare_message(&e),
            }])
        })?;
    let (errors, build_facts) = crate::syntax::check_file_with_options(kind, options, &ast);
    if !errors.is_empty() {
        return Err(EvalError::syntax(errors));
    }
    let loads = load_requests(&ast);
    Ok(CompiledFile {
        kind,
        ast,
        loads,
        build_facts,
        java_tree: std::sync::Mutex::new(None),
        type_checking: options.type_checking,
        java_function_types: std::sync::Mutex::new(None),
    })
}

/// Resolves every name of `compiled` against `globals` without executing it and returns all
/// resolution errors as one syntax error list, in Java's order (Java resolves when compiling:
/// `Program.compileFile` → `Resolver.resolveFile`). `Ok` when every name resolves. Uses Java's
/// resolver (`crate::syntax::java::resolver`) on the file's source; [`compile`] has already
/// reported every error that does not depend on the names, so these are the undefined names
/// ("name 'x' is not defined[ (did you mean 'y'?)]"), located at the identifier.
// Java: net/starlark/java/syntax/Resolver.java:922 Resolver.use
// Java: net/starlark/java/syntax/Program.java:101 Program.compileFile
pub fn resolve(compiled: &CompiledFile, globals: &Globals) -> Result<(), EvalError> {
    let kept = compiled
        .java_tree
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let mut options = compiled.kind.file_options();
    let parsed = match kept {
        Some(p) => *p,
        None => {
            let ast = &compiled.ast;
            let span = ast.file_span(ast.statement().span);
            let source = span.file.source().to_owned();
            let file_name = span.filename().to_owned();
            // The type syntax and type checking settings the file was compiled with
            // (`compile_with_options`).
            {
                use starlark_syntax::syntax::module::AstModuleFields;
                options.allow_type_syntax =
                    ast.dialect().enable_types == starlark::syntax::DialectTypes::ParseOnly;
            }
            options.type_checking = compiled.type_checking;
            crate::syntax::java::parse_file(
                &file_name,
                &source,
                crate::syntax::java::JavaOptions::from_file_options(options),
            )
        }
    };
    // Type checking as the file was compiled with it (kept with Java's tree, or given to the
    // parse again above).
    options.type_checking = parsed.options.resolve_type_syntax;
    let no_guard = |_: &str| None;
    let module = crate::syntax::java::PredeclaredModule::new(
        globals.names().map(|n| n.as_str().to_owned()).collect(),
        &no_guard,
    );
    let (errors, bindings) = java_resolve(&parsed, &module, options);
    if !errors.is_empty() {
        return Err(EvalError::syntax(errors));
    }
    let (type_errors, function_types) = java_type_errors(&parsed, &bindings);
    *compiled
        .java_function_types
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = function_types;
    if type_errors.is_empty() {
        Ok(())
    } else {
        Err(EvalError::syntax(type_errors))
    }
}

/// The error of a panic that left an evaluation: a panic that stands for a Java unchecked
/// throwable, already wrapped as Java's `UncheckedEvalException` or `UncheckedEvalError` (see
/// [`guard_unchecked`]), continues to unwind (Java does not catch it: the server crashes);
/// any other panic becomes an [`EvalErrorKind::Panic`] error.
fn panic_error(p: Box<dyn std::any::Any + Send>) -> EvalError {
    if payload_text(p.as_ref()).is_some_and(|m| is_unchecked_eval_throwable(&m)) {
        std::panic::resume_unwind(p);
    }
    let what = p
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    EvalError {
        kind: EvalErrorKind::Panic,
        message: format!("internal error: Starlark evaluation panicked: {what}"),
        callstack: Vec::new(),
        include_stack: true,
    }
}

/// `Starlark.UncheckedEvalError` (wraps an `Error`).
// Java: net/starlark/java/eval/Starlark.java:936 Starlark.UncheckedEvalError
const UNCHECKED_EVAL_ERROR: &str = "net.starlark.java.eval.Starlark$UncheckedEvalError";
/// `Starlark.UncheckedEvalException` (wraps a `RuntimeException`).
// Java: net/starlark/java/eval/Starlark.java:922 Starlark.UncheckedEvalException
const UNCHECKED_EVAL_EXCEPTION: &str = "net.starlark.java.eval.Starlark$UncheckedEvalException";

/// The text of a panic payload (`panic!` with a message), if it has one.
fn payload_text(p: &(dyn std::any::Any + Send)) -> Option<String> {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
}

/// Whether a panic message is `Throwable.toString()` of Java's `UncheckedEvalException` or
/// `UncheckedEvalError`.
fn is_unchecked_eval_throwable(message: &str) -> bool {
    [UNCHECKED_EVAL_ERROR, UNCHECKED_EVAL_EXCEPTION]
        .iter()
        .any(|class| message.starts_with(&format!("{class}: ")))
}

/// The simple class name of the Java unchecked throwable a panic message stands for, and whether
/// it is an `Error` (else a `RuntimeException`). Blaze's ports panic with `Throwable.toString()`
/// of the exception Java throws: its class, fully qualified (`java.lang.StackOverflowError`,
/// `net.starlark.java.eval.Starlark$InvalidStarlarkValueException: ...`) or simple
/// (`IllegalStateException: ...`), then ": " and its message, if any. Any other panic (an
/// `unported!` site, a Rust bug) stands for no Java throwable.
fn java_unchecked_throwable(message: &str) -> Option<(String, bool)> {
    let first_line = message.lines().next().unwrap_or("");
    let class = match first_line.split_once(": ") {
        Some((class, _)) => class,
        None if !first_line.contains(char::is_whitespace) => first_line,
        None => return None,
    };
    let (package, name) = class.rsplit_once('.').unwrap_or(("", class));
    let package_ok = package.is_empty()
        || package.split('.').all(|p| {
            p.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
    // Class.getSimpleName of a nested class: the name after the last `$`.
    let simple = name.rsplit('$').next().unwrap_or(name);
    let simple_ok = simple
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if !package_ok || !simple_ok {
        return None;
    }
    if simple.ends_with("Error") {
        Some((simple.to_owned(), true))
    } else if simple.ends_with("Exception") {
        Some((simple.to_owned(), false))
    } else {
        None
    }
}

/// `thread.fillInStackTrace(throwable)`: Java's call stack as stack trace elements, innermost
/// first, each `<starlark>.<function>(<file>:<line>)` at the frame's location: the `(` of the
/// frame's current call, else (before its first call) the callable's own location
/// (`<builtin>:0` for a builtin, the file's start for the top level). `toplevel_file` is the
/// file an evaluation executes (its `<toplevel>` frame); a function called from Rust has no
/// such frame.
// Java: net/starlark/java/eval/StarlarkThread.java:613 StarlarkThread.fillInStackTrace
fn starlark_stack_trace(eval: &Evaluator, toplevel_file: Option<&str>) -> Vec<String> {
    let line_of = |span: &starlark::codemap::FileSpan| span.resolve_span().begin.line + 1;
    let entries = eval.java_call_stack();
    let mut trace = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let (name, file, line) = if i == 0 {
            // The bottom entry: the file's top level, or the call from Rust (no Java frame).
            let Some(toplevel_file) = toplevel_file else {
                continue;
            };
            match &entry.location {
                Some(span) => (
                    "<toplevel>".to_owned(),
                    span.filename().to_owned(),
                    line_of(span),
                ),
                None => ("<toplevel>".to_owned(), toplevel_file.to_owned(), 1),
            }
        } else {
            let (file, line) = match &entry.location {
                Some(span) => (span.filename().to_owned(), line_of(span)),
                None => match starlark::eval::DefModule::callable_location(entry.function) {
                    Some(span) => (span.filename().to_owned(), line_of(&span)),
                    // Location.BUILTIN
                    None => ("<builtin>".to_owned(), 0),
                },
            };
            (entry.function.callable_name(), file, line)
        };
        // StackTraceElement.toString: "<declaringClass>.<methodName>(<fileName>:<lineNumber>)".
        trace.push(format!("<starlark>.{name}({file}:{line})"));
    }
    trace.reverse();
    trace
}

/// Java's `Starlark.fastcall` (and `positionalOnlyCall`, `callViaArgumentProcessor`, through
/// which `execFileProgram` and `Starlark.call` run): an unchecked throwable thrown during the
/// call is wrapped by `UncheckedEvalException` (a `RuntimeException`) or `UncheckedEvalError`
/// (an `Error`), whose message is `<Class> thrown during Starlark evaluation` (and the thread's
/// context description) and whose stack trace is the Starlark call stack; one already wrapped is
/// rethrown as it is.
///
/// PORT: Java wraps at the innermost call boundary; Blaze wraps where the evaluation is
/// entered, with the call stack the panic left (starlark-rust does not pop a frame a panic
/// unwinds through), which is the stack at that innermost call. The wrapper's text is the
/// payload: `Throwable.toString()`, the stack trace lines, then `Caused by: ` and the original
/// panic's message, as `Throwable.printStackTrace` prints the cause (the crash report prints the
/// original panic's own trace in its place).
// Java: net/starlark/java/eval/Starlark.java:801 Starlark.fastcall
// Java: net/starlark/java/eval/Starlark.java:944 Starlark.createUncheckedEvalMessage
fn guard_unchecked<'v, 'a, 'e, R>(
    eval: &mut Evaluator<'v, 'a, 'e>,
    ctx: &ThreadContext,
    toplevel_file: Option<&str>,
    f: impl FnOnce(&mut Evaluator<'v, 'a, 'e>) -> R,
) -> R {
    let p = match std::panic::catch_unwind(AssertUnwindSafe(|| f(eval))) {
        Ok(r) => return r,
        Err(p) => p,
    };
    let Some(message) = payload_text(p.as_ref()) else {
        std::panic::resume_unwind(p);
    };
    if is_unchecked_eval_throwable(&message) {
        // already wrapped
        std::panic::resume_unwind(p);
    }
    let Some((simple_name, is_error)) = java_unchecked_throwable(&message) else {
        std::panic::resume_unwind(p);
    };
    let class = if is_error {
        UNCHECKED_EVAL_ERROR
    } else {
        UNCHECKED_EVAL_EXCEPTION
    };
    let mut msg = format!("{simple_name} thrown during Starlark evaluation");
    if let Some(context) = ctx.context_description().filter(|c| !c.is_empty()) {
        msg = format!("{msg} ({context})");
    }
    let mut text = format!("{class}: {msg}");
    for element in starlark_stack_trace(eval, toplevel_file) {
        text.push_str("\n\tat ");
        text.push_str(&element);
    }
    text.push_str("\nCaused by: ");
    text.push_str(&message);
    std::panic::resume_unwind(Box::new(text))
}

/// What an evaluator runs: a file (Java's thread with a `<toplevel>` frame) or functions called
/// from Rust (a rule or aspect implementation, a callback; Java's `Starlark.call` from Java code,
/// no top-level frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvaluationKind {
    File,
    Calls,
}

/// Installs (once per process) the reader starlark-rust's patch 0094 uses for the parameters a
/// semantics flag enables or disables (Java's `ParamDescriptor.isEnabled`): the boolean key of
/// the running evaluation's StarlarkSemantics (its `ThreadContext`, the evaluator's extra).
fn install_java_semantics_flag_reader() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| starlark::values::register_java_semantics_flag(read_java_semantics_flag));
}

/// Installs, once per process, the interpreter's source of the thread's interrupt status (patch
/// 0095): each evaluator polls the flag of the thread that makes it at Java's
/// `StarlarkThread.checkInterrupt` points and stops with "Evaluation cancelled"
/// ([`EvalErrorKind::Cancelled`], Blaze's `InterruptedException`).
// Java: net/starlark/java/eval/StarlarkThread.java StarlarkThread.checkInterrupt
fn install_java_thread_interrupt() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| starlark::eval::register_java_thread_interrupt(java_thread_interrupt));
}

/// The calling thread's interrupt status: its flag (its own, or the one it adopted) and
/// `Thread.interrupted()`.
fn java_thread_interrupt() -> Option<starlark::eval::JavaThreadInterrupt> {
    Some(starlark::eval::JavaThreadInterrupt {
        flag: blaze_shell::thread_interrupt::current_flag(),
        interrupted: blaze_shell::thread_interrupt::interrupted,
    })
}

/// The value of the boolean semantics key `key` (`+name` / `-name`) for the evaluation running on
/// this thread, `None` outside an evaluation or for a key that is not a boolean one.
// Java: net/starlark/java/eval/StarlarkSemantics.java:197 StarlarkSemantics.isFeatureEnabledBasedOnTogglingFlags
fn read_java_semantics_flag(key: &str) -> Option<bool> {
    starlark::eval::with_current_extra(|extra| {
        extra
            .and_then(|e| e.downcast_ref::<crate::thread::ThreadContext>())
            .and_then(|cx| cx.semantics.get_bool_key(key))
    })
}

/// The one constructor of Blaze's evaluators (every crate creates its evaluators here; the test
/// `every_evaluator_is_made_by_new_evaluator` checks the tree). Like a Java `StarlarkThread`,
/// each one is seen by the process-wide tools:
/// - the Starlark CPU profiler's call-stack hook (`crate::cpu_profiler`, always installed; Java
///   profiles every thread);
/// - the debugger's statement hook when a debug server runs (`crate::debug`);
/// - `ctx` as the evaluator's extra, recursion and the byte-strings flag from its semantics;
/// - with `opts`: the call-depth limit, the cancellation flag and Java's computation steps.
pub fn new_evaluator<'v, 'a, 'e>(
    module: &'a Module<'v>,
    ctx: &'a ThreadContext,
    kind: EvaluationKind,
    opts: Option<&EvalOptions>,
) -> Evaluator<'v, 'a, 'e> {
    install_java_semantics_flag_reader();
    install_java_thread_interrupt();
    let mut eval = Evaluator::new(module);
    crate::cpu_profiler::install_hook(&mut eval);
    match kind {
        EvaluationKind::File => crate::debug::install_hook(&mut eval),
        EvaluationKind::Calls => crate::debug::install_hook_for_call(&mut eval),
    }
    eval.extra = Some(ctx);
    eval.set_forbid_recursion(!ctx.semantics.allow_recursion);
    // Java: net/starlark/java/eval/StringModule.java:326 and lib/json/Json.java:346 read the
    // thread's semantics (`--internal_starlark_utf_8_byte_strings`).
    eval.set_utf8_byte_strings(ctx.semantics.utf8_byte_strings());
    if let Some(opts) = opts {
        eval.set_max_callstack_size(opts.max_callstack_size.max(1))
            .expect("fresh evaluator");
        if let Some(c) = &opts.cancelled {
            let c = c.clone();
            eval.set_check_cancelled(Box::new(move || c.load(Ordering::Relaxed)));
        }
        configure_computation_steps(&mut eval, ctx, opts);
    }
    eval
}

/// Runs `f` with a fresh module and an evaluator configured for Blaze: `ctx` in
/// `Evaluator::extra`, `loads` as the loader, recursion forbidden unless the semantics allow it,
/// the byte-strings flag from the semantics (`-internal_bazel_only_utf_8_byte_strings`),
/// the call-depth limit and cancellation hook from `opts`. Panics inside starlark-rust become
/// [`EvalErrorKind::Panic`].
///
/// PORT: the module is discarded without the check of [`exec_module_discard`]. A value of this
/// thread that a model object took ([`register_pending_freeze`]) is held only by objects that die
/// with the thread. Of the constructors that take such values (`attr.*` computed defaults and
/// materializers, an attribute's `cfg` transition, `rule()`, `aspect()`, `macro()`,
/// `testing.analysis_test`), none makes a model object that outlives an implementation thread
/// (a rule or macro implementation, a transition): `rule()`, `aspect()` and `macro()` need .bzl
/// initialization, and `testing.analysis_test` needs a BUILD thread and is refused in symbolic
/// macros (StarlarkTestingModule.java:71-77). An `attr.label(default = lambda: ...)` made in a
/// rule implementation is valid Starlark that Java accepts, so a check here would panic on valid
/// input. A later port that adds a constructor callable from an implementation thread whose
/// result is kept must revisit this: the cells of such a result would never be filled.
pub fn with_evaluator<R>(
    ctx: &ThreadContext,
    loads: Option<&LoadMap>,
    opts: &EvalOptions,
    f: impl for<'v, 'a> FnOnce(&'a Module<'v>, &mut Evaluator<'v, 'a, '_>) -> Result<R, EvalError>,
) -> Result<R, EvalError> {
    let run = AssertUnwindSafe(|| {
        Module::with_temp_heap(|module| {
            let mut eval = new_evaluator(&module, ctx, EvaluationKind::Calls, Some(opts));
            if let Some(l) = loads {
                eval.set_loader(l);
            }
            let result = guard_unchecked(&mut eval, ctx, None, |eval| f(&module, eval));
            record_computation_steps(&eval, opts);
            result
        })
    });
    std::panic::catch_unwind(run).unwrap_or_else(|p| Err(panic_error(p)))
}

fn freeze(module: Module) -> Result<FrozenModule, EvalError> {
    module.freeze().map_err(|e| EvalError {
        kind: EvalErrorKind::Eval,
        message: format!("{e:?}"),
        callstack: Vec::new(),
        include_stack: true,
    })
}

/// Executes a compiled file and freezes its module. `loads` must hold every load string of
/// `compiled.loads`.
pub fn exec_module(
    compiled: CompiledFile,
    globals: &Globals,
    loads: &LoadMap,
    ctx: &ThreadContext,
    opts: &EvalOptions,
) -> Result<FrozenModule, EvalError> {
    exec_module_then(compiled, globals, loads, ctx, opts, |_| {})
}

/// [`exec_module`], first calling `before_eval` with the module (the debugger branch of
/// [`exec_build_module`] marks the module's heap there).
// PORT: no Java counterpart (see exec_build_module).
fn exec_module_then(
    compiled: CompiledFile,
    globals: &Globals,
    loads: &LoadMap,
    ctx: &ThreadContext,
    opts: &EvalOptions,
    before_eval: impl for<'v> FnOnce(&Module<'v>),
) -> Result<FrozenModule, EvalError> {
    let java_function_types = compiled.java_function_types();
    let ast = compiled.ast;
    let debug_file_name = ast.file_span(Default::default()).filename().to_owned();
    crate::debug::register_predeclared(&debug_file_name, globals);
    if !compiled.kind.file_options().load_binds_globally {
        crate::debug::register_load_bound(
            &debug_file_name,
            ast.loads()
                .iter()
                .flat_map(|l| l.symbols.keys().map(|k| (*k).to_owned()))
                .collect(),
        );
    }
    let run = AssertUnwindSafe(|| {
        Module::with_temp_heap(|module| {
            before_eval(&module);
            {
                let mut eval = new_evaluator(&module, ctx, EvaluationKind::File, Some(opts));
                eval.set_loader(loads);
                // starlark-rust patch 0098: the dynamic checks of calls to this file's functions.
                if let Some(types) = &java_function_types {
                    eval.set_java_function_types(Some(&**types));
                }
                let result = guard_unchecked(&mut eval, ctx, Some(&debug_file_name), |eval| {
                    eval.eval_module(ast, globals)
                });
                record_computation_steps(&eval, opts);
                result.map_err(|e| EvalError::from_starlark(&e))?;
            }
            let frozen = freeze(module)?;
            crate::debug::register_module(&debug_file_name, &frozen);
            Ok(frozen)
        })
    });
    std::panic::catch_unwind(run).unwrap_or_else(|p| Err(panic_error(p)))
}

/// Executes a compiled file whose resulting `FrozenModule` is not needed (e.g. a `BUILD` file).
///
/// When no debugger is attached, skips `freeze(module)` so the module's heap chunks are never
/// split into `starlark-rust`'s per-thread chunk cache (which would otherwise let long-lived
/// configured-target heaps pin entire BUILD-file chunks in memory for the rest of the build).
///
/// PORT: no Java counterpart (performance, baab60e9).
pub fn exec_module_discard(
    compiled: CompiledFile,
    globals: &Globals,
    loads: &LoadMap,
    ctx: &ThreadContext,
    opts: &EvalOptions,
) -> Result<(), EvalError> {
    if crate::debug::debugger().is_some() {
        let frozen = exec_module(compiled, globals, loads, ctx, opts)?;
        // The frozen module is dropped: its cells were filled, but they live on its heap.
        assert_no_pending_freezes(
            has_frozen_pending_freezes(&frozen).then(|| "a value of the module".to_owned()),
        );
        Ok(())
    } else {
        let java_function_types = compiled.java_function_types();
        let ast = compiled.ast;
        let debug_file_name = ast.file_span(Default::default()).filename().to_owned();
        let run = AssertUnwindSafe(|| {
            Module::with_temp_heap(|module| {
                let mut eval = new_evaluator(&module, ctx, EvaluationKind::File, Some(opts));
                eval.set_loader(loads);
                // starlark-rust patch 0098: the dynamic checks of calls to this file's functions.
                if let Some(types) = &java_function_types {
                    eval.set_java_function_types(Some(&**types));
                }
                let result = guard_unchecked(&mut eval, ctx, Some(&debug_file_name), |eval| {
                    eval.eval_module(ast, globals)
                });
                record_computation_steps(&eval, opts);
                (
                    result.map(|_| ()).map_err(|e| EvalError::from_starlark(&e)),
                    first_pending_site(&module),
                )
            })
        });
        match std::panic::catch_unwind(run) {
            Ok((result, site)) => {
                // The module is discarded: no model object may hold a cell for one of its values.
                assert_no_pending_freezes(site);
                result
            }
            Err(p) => Err(panic_error(p)),
        }
    }
}

/// [`exec_module_discard`] for a BUILD file, keeping the module when its thread handed model
/// objects cells for its values or any handle (`heap_stamp::current_for_handle`, also one for a
/// value frozen elsewhere, such as a function of a loaded .bzl file). `testing.analysis_test`
/// builds a rule class in a BUILD thread, and the rule class's attributes (their transitions,
/// computed defaults) and implementation can be values the thread made, not frozen yet
/// ([`register_pending_freeze`]). When the evaluation handed out a cell or a handle (also an
/// evaluation that failed: the package keeps the targets made before the error), the module is
/// frozen at its end, which fills the cells, and its frozen heap is returned for the package to
/// keep for its targets, as it keeps the heaps of the .bzl files it loaded. A BUILD file that
/// handed out neither is discarded, as before. The cost: a BUILD file whose thread takes a handle
/// (today `testing.analysis_test` and the like) is frozen and kept with its package, in every
/// build.
///
/// Stamps are debug-only, the keep is not: in a debug build the module's frozen heap also gets a
/// liveness sentinel, as a .bzl module's does (crates/blaze_sky_loading `bzl_load.rs`
/// exec_module_with_context), and a kept heap is registered under it (`heap_stamp::register_owner`).
///
/// PORT: Blaze-only (decision D7). Java's model objects hold the live objects, which the
/// package's targets keep (Packageoid.targets, Rule.ruleClass, RuleClass.attributeProvider).
// PORT: no Java counterpart (starlark-rust frees a module's heap unless it is frozen and kept).
pub fn exec_build_module(
    compiled: CompiledFile,
    globals: &Globals,
    loads: &LoadMap,
    ctx: &ThreadContext,
    opts: &EvalOptions,
) -> (Result<(), EvalError>, Option<FrozenHeapRef>) {
    // Each evaluation starts and ends its own record (heap_stamp::begin_module, end_module), also
    // on a reused thread context, and puts back the stamp that was current before it.
    let previous_stamp = crate::heap_stamp::current(ctx);
    if crate::debug::debugger().is_some() {
        let stamp = std::cell::Cell::new(crate::heap_stamp::HeapStamp::UNKNOWN);
        let outcome = exec_module_then(compiled, globals, loads, ctx, opts, |module| {
            stamp.set(crate::heap_stamp::begin_module(ctx, module.frozen_heap()));
        });
        let handle_taken = crate::heap_stamp::end_module(ctx, previous_stamp);
        return match outcome {
            Ok(frozen) => {
                let kept = (has_frozen_pending_freezes(&frozen) || handle_taken)
                    .then(|| frozen.frozen_heap().clone());
                if let Some(heap) = &kept {
                    crate::heap_stamp::register_owner(heap, stamp.get());
                }
                (Ok(()), kept)
            }
            // PORT: under the debugger `exec_module` freezes only a module that evaluated
            // without error; a failed BUILD file's package is in error and its targets are not
            // analyzed.
            Err(e) => (Err(e), None),
        };
    }
    let java_function_types = compiled.java_function_types();
    let ast = compiled.ast;
    let debug_file_name = ast.file_span(Default::default()).filename().to_owned();
    let run = AssertUnwindSafe(|| {
        // The heap of most BUILD files is dropped here: its memory is apart from that of the
        // values that are kept.
        Module::with_short_lived_heap(|module| {
            let stamp = crate::heap_stamp::begin_module(ctx, module.frozen_heap());
            let result = {
                let mut eval = new_evaluator(&module, ctx, EvaluationKind::File, Some(opts));
                eval.set_loader(loads);
                // starlark-rust patch 0098: the dynamic checks of calls to this file's functions.
                if let Some(types) = &java_function_types {
                    eval.set_java_function_types(Some(&**types));
                }
                let result = guard_unchecked(&mut eval, ctx, Some(&debug_file_name), |eval| {
                    eval.eval_module(ast, globals)
                });
                record_computation_steps(&eval, opts);
                result.map(|_| ()).map_err(|e| EvalError::from_starlark(&e))
            };
            let handle_taken = crate::heap_stamp::end_module(ctx, previous_stamp);
            if first_pending_site(&module).is_none() && !handle_taken {
                return (result, None);
            }
            match module.freeze() {
                Ok(frozen) => {
                    crate::heap_stamp::register_owner(frozen.frozen_heap(), stamp);
                    (result, Some(frozen.frozen_heap().clone()))
                }
                Err(e) => panic!(
                    "IllegalStateException: the BUILD module, whose thread handed model objects \
                     cells for its values or handles, cannot be frozen: {e:?}"
                ),
            }
        })
    });
    match std::panic::catch_unwind(run) {
        Ok(outcome) => outcome,
        Err(p) => {
            // The evaluation unwound before end_module: reset the thread's record.
            crate::heap_stamp::end_module(ctx, previous_stamp);
            (Err(panic_error(p)), None)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Values that model objects take from a module before it is frozen

/// A value that a model object (a rule class, an attribute) took from the module being
/// evaluated before the module was frozen, the frozen cell the model object holds for it, the
/// function that fills the cell with the value's frozen form (crates/blaze_packages
/// `starlark_defs::value_cell`), and a description of the value and where it was taken.
// PORT: no Java counterpart (Java's model objects hold the live value).
struct PendingFreeze<'v> {
    value: Value<'v>,
    cell: FrozenValue,
    fill: fn(FrozenValue, FrozenValue),
    site: String,
}

/// The [`PendingFreeze`]s of a module whose extra value is otherwise unused (a BUILD file's, a
/// call's), held as the module's extra value: the values stay reachable (traced) while the module
/// is evaluated, and freezing the module freezes them and fills the cells.
///
/// PORT: Blaze-only (decision D7). Java's model objects hold the live objects.
// PORT: no Java counterpart (Java's model objects hold the live values).
#[derive(ProvidesStaticType, NoSerialize, Allocative)]
pub struct ModulePendingFreezes<'v> {
    #[allocative(skip)]
    entries: RefCell<Vec<PendingFreeze<'v>>>,
}

impl fmt::Debug for ModulePendingFreezes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ModulePendingFreezes({})", self.entries.borrow().len())
    }
}

impl fmt::Display for ModulePendingFreezes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<pending freezes>")
    }
}

// SAFETY: `trace` visits every unfrozen value the list holds (the cells are frozen values).
unsafe impl<'v> Trace<'v> for ModulePendingFreezes<'v> {
    fn trace(&mut self, tracer: &Tracer<'v>) {
        for entry in self.entries.get_mut().iter_mut() {
            entry.value.trace(tracer);
        }
    }
}

#[starlark_value(type = "pending_freezes")]
impl<'v> StarlarkValue<'v> for ModulePendingFreezes<'v> {}

impl<'v> Freeze for ModulePendingFreezes<'v> {
    type Frozen = ModulePendingFreezesFilled;
    fn freeze(self, freezer: &Freezer) -> FreezeResult<ModulePendingFreezesFilled> {
        let entries = self.entries.into_inner();
        let count = entries.len();
        for entry in entries {
            let frozen = entry.value.freeze(freezer)?;
            (entry.fill)(entry.cell, frozen);
        }
        Ok(ModulePendingFreezesFilled { count })
    }
}

/// The frozen [`ModulePendingFreezes`]: its cells are filled.
// PORT: no Java counterpart (Java's model objects hold the live values).
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct ModulePendingFreezesFilled {
    count: usize,
}

impl fmt::Display for ModulePendingFreezesFilled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{} frozen pending values>", self.count)
    }
}

starlark_simple_value!(ModulePendingFreezesFilled);

#[starlark_value(type = "pending_freezes")]
impl<'v> StarlarkValue<'v> for ModulePendingFreezesFilled {}

/// Records that a model object holds `cell` for `value`, a value of the module being evaluated
/// that is not frozen yet; `site` describes the value and where it was taken. When the module's
/// extra value is free (a BUILD file's module, a call's), the value is frozen with the module
/// ([`exec_build_module`]), and a BUILD module that is discarded panics naming the site
/// ([`exec_module_discard`]). A module with an extra value of its own (a .bzl file's
/// `BazelModuleContext`, an analysis thread's keep-alive list) is frozen with the objects
/// holding the cells (a rule function, an attribute descriptor), whose freezing fills them.
///
/// A call's module ([`with_evaluator`]: a rule or macro implementation, a transition) is
/// discarded without the check: no model object made in such a thread outlives it (`rule()`,
/// `aspect()` and `macro()` need .bzl initialization, `testing.analysis_test` a BUILD thread),
/// and a value taken there by an object that is dropped with the thread (`attr.label(default =
/// lambda: ...)` in a rule implementation) is valid Starlark.
///
/// PORT: Blaze-only (decision D7).
// PORT: no Java counterpart (Java's model objects hold the live value).
pub fn register_pending_freeze<'v>(
    eval: &Evaluator<'v, '_, '_>,
    value: Value<'v>,
    cell: FrozenValue,
    fill: fn(FrozenValue, FrozenValue),
    site: impl FnOnce() -> String,
) {
    let module = eval.module();
    let list = match module.extra_value() {
        Some(v) => v,
        None => {
            let v = eval.heap().alloc_complex(ModulePendingFreezes {
                entries: RefCell::new(Vec::new()),
            });
            module.set_extra_value(v);
            v
        }
    };
    if let Some(list) = list.downcast_ref::<ModulePendingFreezes<'v>>() {
        list.entries.borrow_mut().push(PendingFreeze {
            value,
            cell,
            fill,
            site: site(),
        });
    }
}

/// The site of the first value a model object took from `module`, if it recorded any
/// ([`register_pending_freeze`]).
// PORT: no Java counterpart (see register_pending_freeze).
fn first_pending_site(module: &Module) -> Option<String> {
    let list = module.extra_value()?;
    let list = list.downcast_ref::<ModulePendingFreezes>()?;
    list.entries
        .borrow()
        .first()
        .map(|entry| entry.site.clone())
}

/// Whether a frozen module froze values that model objects took from it.
// PORT: no Java counterpart (see register_pending_freeze).
fn has_frozen_pending_freezes(module: &FrozenModule) -> bool {
    module
        .extra_value()
        .is_some_and(|v| v.downcast_ref::<ModulePendingFreezesFilled>().is_some())
}

/// Panics when a model object took a value from a module that is discarded: the cell it holds
/// would never be filled, and it lives on the discarded module's heap.
// PORT: no Java counterpart (see register_pending_freeze).
fn assert_no_pending_freezes(site: Option<String>) {
    if let Some(site) = site {
        panic!(
            "IllegalStateException: {site} was taken by a model object in a thread whose \
             module is discarded; the handle it holds would never be filled"
        );
    }
}

/// Like [`exec_module`], but first sets the module's extra value to `extra_value(module)`
/// (starlark-rust `Module::set_extra_value`), so it is frozen with the module. Blaze stores the
/// .bzl's `BazelModuleContext` there (Java `Module.setClientData`).
pub fn exec_module_with_extra_value(
    compiled: CompiledFile,
    globals: &Globals,
    loads: &LoadMap,
    ctx: &ThreadContext,
    opts: &EvalOptions,
    extra_value: impl for<'v> FnOnce(&Module<'v>) -> Value<'v>,
) -> Result<FrozenModule, EvalError> {
    let java_function_types = compiled.java_function_types();
    let ast = compiled.ast;
    let debug_file_name = ast.file_span(Default::default()).filename().to_owned();
    crate::debug::register_predeclared(&debug_file_name, globals);
    if !compiled.kind.file_options().load_binds_globally {
        crate::debug::register_load_bound(
            &debug_file_name,
            ast.loads()
                .iter()
                .flat_map(|l| l.symbols.keys().map(|k| (*k).to_owned()))
                .collect(),
        );
    }
    let run = AssertUnwindSafe(|| {
        Module::with_temp_heap(|module| {
            let extra = extra_value(&module);
            module.set_extra_value(extra);
            {
                let mut eval = new_evaluator(&module, ctx, EvaluationKind::File, Some(opts));
                eval.set_loader(loads);
                // starlark-rust patch 0098: the dynamic checks of calls to this file's functions.
                if let Some(types) = &java_function_types {
                    eval.set_java_function_types(Some(&**types));
                }
                let result = guard_unchecked(&mut eval, ctx, Some(&debug_file_name), |eval| {
                    eval.eval_module(ast, globals)
                });
                record_computation_steps(&eval, opts);
                result.map_err(|e| EvalError::from_starlark(&e))?;
            }
            let frozen = freeze(module)?;
            crate::debug::register_module(&debug_file_name, &frozen);
            Ok(frozen)
        })
    });
    std::panic::catch_unwind(run).unwrap_or_else(|p| Err(panic_error(p)))
}

/// Brings a value frozen elsewhere (a function from a loaded .bzl, a provider from a dependency's
/// analysis) into `module`'s heap.
///
/// starlark-rust's `OwnedFrozenValue::owned_value(&FrozenHeap)` cannot be used with
/// `Module::with_temp_heap`: the returned value's lifetime is the heap borrow, not the module's
/// invariant brand `'v`. This is Blaze's one audited `unsafe`.
pub fn frozen_into<'v>(module: &Module<'v>, v: &OwnedFrozenValue) -> Value<'v> {
    // SAFETY: `owned_frozen_value` adds `v`'s heap as a reference of `module`'s frozen heap, so
    // the value lives at least as long as the module and anything frozen from it.
    Value::new_frozen(unsafe { v.owned_frozen_value(module.frozen_heap()) })
}

/// Calls a frozen function in a fresh module (Java `Starlark.call` on a rule implementation).
/// `args` builds the arguments on the new heap; `extract` turns the result into Rust data (or
/// or use [`call_frozen_and_freeze`] to keep the result as a frozen value).
pub fn call_frozen<R>(
    function: &OwnedFrozenValue,
    ctx: &ThreadContext,
    opts: &EvalOptions,
    args: impl for<'v> FnOnce(&Module<'v>) -> (Vec<Value<'v>>, Vec<(String, Value<'v>)>),
    extract: impl for<'v> FnOnce(
        Value<'v>,
        &Module<'v>,
        &mut Evaluator<'v, '_, '_>,
    ) -> Result<R, EvalError>,
) -> Result<R, EvalError> {
    with_evaluator(ctx, None, opts, |module, eval| {
        let f = frozen_into(module, function);
        let (pos, named) = args(module);
        let named: Vec<(&str, Value)> = named.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        let res = eval
            .eval_function(f, &pos, &named)
            .map_err(|e| EvalError::from_starlark(&e))?;
        extract(res, module, eval)
    })
}

/// Calls `function`, a value of `module` that is not frozen yet, in a new evaluator over that
/// module: Java's call of a live `StarlarkFunction` on a new thread
/// (`StarlarkCallbackHelper.call`) while the thread that made the function still runs (a computed
/// default of a rule class that `testing.analysis_test` made in a BUILD thread, called when the
/// rule is created). `ctx` is the new thread's context, as for [`call_frozen`]; `args` builds the
/// arguments and `extract` turns the result into Rust data.
///
/// The call allocates on `module`'s heap, which holds the function and every unfrozen value it
/// reaches, so no value is left pointing into a heap that is dropped (a value the function adds
/// to a list of the running thread stays valid).
///
/// Two rules keep the running thread's values valid, held by the callers:
/// - `function` is a value the running thread's evaluator roots for the whole call: one held by
///   the receiver or the arguments of the native call in progress, or reached through the module;
///   never a value kept in Rust from an earlier statement (between top-level statements the
///   running evaluator may collect and move it).
/// - `extract` turns the result into data off the heap (or frozen data) before this returns:
///   nothing the new evaluator allocated is held by Rust after the call.
///
/// Garbage collection: the running thread's evaluator is in the middle of a native call, and its
/// stack and locals hold values of this heap that the new evaluator cannot trace. A collection
/// started by either evaluator would move them. The vendored interpreter starts one only in
/// `possible_gc` (third_party/starlark-rust/starlark/src/eval/compiler/stmt.rs:585), when the
/// evaluator's `disable_gc` is false; `possible_gc` runs only for the `PossibleGc` instruction
/// (eval/bc/instr_impl.rs:2284), which is written only for a statement compiled with `allow_gc`
/// (eval/compiler/stmt.rs:756-763); only a module's top-level statements are compiled with it
/// (`module_top_level_stmt`, stmt.rs:782-802), and a function body is compiled without it
/// (eval/compiler/def.rs:548). The other entry, the public `Evaluator::garbage_collect`
/// (eval/runtime/evaluator.rs:1017), is called by no Blaze crate. So nothing collects while the
/// running thread is in a native call, and the new evaluator, which only calls a function, is
/// also made unable to (`Evaluator::disable_gc`, evaluator.rs:419).
///
/// PORT: Blaze-only shape of Java's transient thread (decision D7: Blaze's model objects hold
/// cells filled when the module is frozen, so a function of a running thread is called on that
/// thread's heap).
// Java: com/google/devtools/build/lib/packages/StarlarkCallbackHelper.java:64 StarlarkCallbackHelper.call
pub fn call_live<'v, R>(
    module: &Module<'v>,
    function: Value<'v>,
    ctx: &ThreadContext,
    opts: &EvalOptions,
    args: impl FnOnce(&Module<'v>) -> (Vec<Value<'v>>, Vec<(String, Value<'v>)>),
    extract: impl FnOnce(Value<'v>, &Module<'v>, &mut Evaluator<'v, '_, '_>) -> Result<R, EvalError>,
) -> Result<R, EvalError> {
    let run = AssertUnwindSafe(|| {
        let mut eval = new_evaluator(module, ctx, EvaluationKind::Calls, Some(opts));
        eval.disable_gc();
        let result = guard_unchecked(&mut eval, ctx, None, |eval| {
            let (pos, named) = args(module);
            let named: Vec<(&str, Value)> = named.iter().map(|(k, v)| (k.as_str(), *v)).collect();
            let res = eval
                .eval_function(function, &pos, &named)
                .map_err(|e| EvalError::from_starlark(&e))?;
            extract(res, module, eval)
        });
        record_computation_steps(&eval, opts);
        result
    });
    std::panic::catch_unwind(run).unwrap_or_else(|p| Err(panic_error(p)))
}

/// Like [`call_frozen`], but stores the result as `result` in the call's module and freezes it,
/// so the value outlives the call. The value is read and soon dropped (the result of a
/// transition): its memory is apart from that of the values an analysis keeps.
pub fn call_frozen_and_freeze(
    function: &OwnedFrozenValue,
    ctx: &ThreadContext,
    opts: &EvalOptions,
    args: impl for<'v> FnOnce(&Module<'v>) -> (Vec<Value<'v>>, Vec<(String, Value<'v>)>),
) -> Result<OwnedFrozenValue, EvalError> {
    let run = AssertUnwindSafe(|| {
        Module::with_short_lived_heap(|module| {
            {
                let mut eval = new_evaluator(&module, ctx, EvaluationKind::Calls, Some(opts));
                let f = frozen_into(&module, function);
                let (pos, named) = args(&module);
                let named: Vec<(&str, Value)> =
                    named.iter().map(|(k, v)| (k.as_str(), *v)).collect();
                let res = guard_unchecked(&mut eval, ctx, None, |eval| {
                    eval.eval_function(f, &pos, &named)
                })
                .map_err(|e| EvalError::from_starlark(&e))?;
                module.set("result", res);
            }
            let frozen = freeze(module)?;
            frozen.get("result").map_err(|e| EvalError {
                kind: EvalErrorKind::Eval,
                message: e.to_string(),
                callstack: Vec::new(),
                include_stack: true,
            })
        })
    });
    std::panic::catch_unwind(run).unwrap_or_else(|p| Err(panic_error(p)))
}

/// Runs `f` on a new thread with an [`EVAL_STACK_SIZE`] stack and waits for it.
///
/// PORT: Java evaluates on the calling (Skyframe worker) thread; Blaze evaluates on a helper
/// thread with a larger stack while the caller waits. The helper adopts the caller's interrupt
/// status, so an interrupt of the caller stops the evaluation (patch 0095's checks read the
/// adopted flag) and a status the evaluation clears is the caller's. It also adopts the caller's
/// Java thread record (`blaze_util::profiler::thread_metadata::JavaThread`), so what the
/// evaluation records under `Thread.currentThread()` (its profiler lane and trace metadata, its
/// debugger thread id and name) is the caller's, as in Java. The caller waits in `join` below
/// from the spawn until the helper's closure has returned, and both adoption guards are dropped
/// inside that closure: the caller never runs while the helper acts as it.
pub fn run_on_evaluation_thread<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    let caller = blaze_shell::ThreadInterrupt::current();
    let caller_thread = blaze_util::profiler::thread_metadata::JavaThread::current();
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("starlark-eval".to_owned())
            .stack_size(EVAL_STACK_SIZE)
            .spawn_scoped(s, move || {
                let _adopted = caller.adopt();
                let _adopted_thread = caller_thread.adopt();
                f()
            })
            .expect("spawn evaluation thread")
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p))
    })
}

/// Runs `f` here if the current thread has a large part of an [`EVAL_STACK_SIZE`] stack left, as
/// an evaluator thread has, and otherwise as [`run_on_evaluation_thread`] does.
pub fn run_with_evaluation_stack<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    if blaze_util::java_stack::remaining_stack() >= EVAL_STACK_SIZE / 2 {
        return f();
    }
    run_on_evaluation_thread(f)
}

/// What one front end makes of a file: its top-level statement count and the names it binds at
/// top level (in order of first binding), or its errors.
pub type FrontEndResult = Result<(usize, Vec<String>), Vec<String>>;

/// Runs both front ends on a file, for the differential test of crates/starlark_conformance:
/// Java's port (parse, the `.bazel` checks, the resolver's name-independent errors) and
/// starlark-rust's parse with Blaze's checks. A file one accepts and the other rejects, or with
/// different top-level statements or bindings, is a disagreement.
pub fn front_ends(
    kind: FileKind,
    options: crate::file_kind::FileOptions,
    file_name: &str,
    source: &str,
) -> (FrontEndResult, FrontEndResult) {
    let (parsed, mut errors) = java_static_errors(kind, options, file_name, source);
    if errors.is_empty() {
        errors = java_resolver_errors(&parsed, &EveryNamePredeclared, options);
    }
    let java = if errors.is_empty() {
        let mut names: Vec<String> = Vec::new();
        let mut add = |n: &str| {
            if !names.iter().any(|x| x == n) {
                names.push(n.to_owned());
            }
        };
        fn bound(e: &crate::syntax::java::ast::Expr, add: &mut dyn FnMut(&str)) {
            use crate::syntax::java::ast::Expr;
            match e {
                Expr::Ident(id) => add(&id.name),
                Expr::List { elems, .. } => elems.iter().for_each(|x| bound(x, add)),
                _ => {}
            }
        }
        for s in &parsed.statements {
            use crate::syntax::java::ast::Stmt;
            match s {
                Stmt::Assign { lhs, .. } => bound(lhs, &mut add),
                Stmt::Def { name, .. } => add(&name.name),
                Stmt::Load { bindings, .. } => bindings.iter().for_each(|(l, _)| add(&l.name)),
                Stmt::Var { name, .. } => add(&name.name),
                _ => {}
            }
        }
        Ok((parsed.statements.len(), names))
    } else {
        Err(errors.iter().map(|e| e.to_string()).collect())
    };
    let rust = match compile_starlark_rust(kind, options, file_name, source.to_owned()) {
        Err(e) => Err(vec![e.message_with_stack()]),
        Ok(compiled) => {
            use starlark::syntax::ast::AssignTargetP;
            use starlark::syntax::ast::StmtP;
            let mut names: Vec<String> = Vec::new();
            let mut add = |n: &str| {
                if !names.iter().any(|x| x == n) {
                    names.push(n.to_owned());
                }
            };
            fn bound(
                t: &starlark::syntax::ast::AstAssignTargetP<starlark::syntax::ast::AstNoPayload>,
                add: &mut dyn FnMut(&str),
            ) {
                match &t.node {
                    AssignTargetP::Identifier(id) => add(&id.node.ident),
                    AssignTargetP::Tuple(xs) => xs.iter().for_each(|x| bound(x, add)),
                    _ => {}
                }
            }
            let top = compiled.ast.statement();
            let stmts: Vec<_> = match &top.node {
                StmtP::Statements(xs) => xs.iter().collect(),
                _ => vec![top],
            };
            for s in &stmts {
                if let Some(id) = s.blaze_var_statement() {
                    add(&id.node.ident);
                    continue;
                }
                match &s.node {
                    StmtP::Assign(a) => bound(&a.lhs, &mut add),
                    StmtP::AssignModify(lhs, _, _) => bound(lhs, &mut add),
                    StmtP::Def(d) => add(&d.name.node.ident),
                    StmtP::Load(l) => l.args.iter().for_each(|a| add(&a.local.node.ident)),
                    _ => {}
                }
            }
            Ok((stmts.len(), names))
        }
    };
    (java, rust)
}

#[cfg(test)]
mod type_checking_tests {
    //! `--experimental_starlark_type_checking` at compile time (BzlCompileFunction with
    //! `doTypeChecking`): the strict parse, the resolve of annotation names, then
    //! `TypeResolver.annotateFile`. Expected: the oracle (sweep-2 ws-types/probe.sh, `bad.bzl`)
    //! and TypeResolverTest's messages.

    use super::compile_and_resolve;
    use crate::error::EvalErrorKind;
    use crate::file_kind::{FileKind, FileOptions};

    fn errors(src: &str) -> Vec<String> {
        let options = FileOptions {
            allow_type_syntax: true,
            type_checking: true,
            ..FileKind::Bzl.file_options()
        };
        let names = [
            "None", "True", "False", "int", "str", "bool", "float", "list", "dict",
        ]
        .iter()
        .map(|n| n.to_string())
        .collect();
        match compile_and_resolve(
            FileKind::Bzl,
            options,
            "test.bzl",
            src.to_owned(),
            names,
            &|_| None,
        ) {
            Ok(_) => Vec::new(),
            Err(e) => match e.kind {
                EvalErrorKind::Syntax(errors) => errors.iter().map(|e| e.to_string()).collect(),
                other => panic!("not a syntax error: {other:?}"),
            },
        }
    }

    // The oracle on `def g(x: Foo, y: list[int, str], z: 1 + 2): pass`: the strict parse's
    // error, then the resolver's on the recovered tree; the type pass does not run.
    #[test]
    fn parse_and_resolve_errors_come_first() {
        assert_eq!(
            errors("def g(x: Foo, y: list[int, str], z: 1 + 2):\n    pass\n"),
            [
                "test.bzl:1:37: syntax error at '1': expected a type",
                "test.bzl:1:10: name 'Foo' is not defined",
                "test.bzl:1:37: contains syntax errors",
            ]
        );
    }

    // A file the resolver accepts: the type pass's errors (TypeResolverTest's messages).
    #[test]
    fn the_type_pass_reports_invalid_types() {
        assert_eq!(
            errors("x : list[int, str] = []\n"),
            ["test.bzl:1:5: list[] accepts exactly 1 argument but got 2"]
        );
        assert_eq!(
            errors("def f(x : int) -> str:\n    return x\n"),
            Vec::<String>::new()
        );
    }

    /// BZL_LOAD resolves a compiled file each time it is evaluated (Java
    /// `Program.compileFile`, BzlCompileFunction.java:157) and the compiled file can be kept
    /// across builds: the second resolve, which parses again, reports the type error too.
    // Java: net/starlark/java/syntax/Program.java:108 Program.compileFile
    #[test]
    fn a_second_resolve_of_a_compiled_file_runs_the_type_pass_again() {
        let options = FileOptions {
            allow_type_syntax: true,
            type_checking: true,
            ..FileKind::Bzl.file_options()
        };
        let compiled = super::compile_with_options(
            FileKind::Bzl,
            options,
            "test.bzl",
            "x : list[int, str] = []\n".to_owned(),
        )
        .expect("compiles");
        let globals = starlark::environment::Globals::standard();
        let resolve = || match super::resolve(&compiled, &globals) {
            Ok(()) => Vec::new(),
            Err(e) => match e.kind {
                EvalErrorKind::Syntax(errors) => {
                    errors.iter().map(|e| e.to_string()).collect::<Vec<_>>()
                }
                other => panic!("not a syntax error: {other:?}"),
            },
        };
        let want = ["test.bzl:1:5: list[] accepts exactly 1 argument but got 2"];
        assert_eq!(resolve(), want);
        assert!(compiled.java_tree.lock().unwrap().is_none());
        assert_eq!(resolve(), want);
    }
}
