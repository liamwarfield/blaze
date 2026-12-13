/*
 * Copyright 2019 The Starlark in Rust Authors.
 * Copyright (c) Facebook, Inc. and its affiliates.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     https://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

use std::collections::HashSet;
use std::mem;
use std::mem::MaybeUninit;

use dupe::Dupe;
use starlark_syntax::eval_exception::EvalException;
use starlark_syntax::frame::Frame;
use starlark_syntax::internal_error;
use thiserror::Error;

use crate::any::AnyLifetime;
use crate::cast;
use crate::codemap::FileSpan;
use crate::codemap::FileSpanRef;
use crate::codemap::ResolvedFileSpan;
use crate::collections::alloca::Alloca;
use crate::collections::string_pool::StringPool;
use crate::const_frozen_string;
use crate::environment::FrozenModuleData;
use crate::environment::Module;
use crate::environment::slots::ModuleSlotId;
use crate::eval::CallStack;
use crate::eval::FileLoader;
use crate::eval::SoftErrorHandler;
use crate::eval::bc::addr::BcPtrAddr;
use crate::eval::bc::bytecode::Bc;
use crate::eval::bc::frame::BcFramePtr;
use crate::eval::bc::opcode::BcOpcode;
use crate::eval::bc::writer::BcStatementLocations;
use crate::eval::compiler::def::CopySlotFromParent;
use crate::eval::compiler::def::Def;
use crate::eval::compiler::def::DefInfo;
use crate::eval::compiler::def::DefModule; // BLAZE PATCH 0017
use crate::eval::compiler::def::FrozenDef;
use crate::eval::runtime::before_stmt::BeforeStmt;
use crate::eval::runtime::before_stmt::BeforeStmtFunc;
use crate::eval::runtime::cheap_call_stack::CheapCallStack;
use crate::eval::runtime::frame_span::FrameSpan;
use crate::eval::runtime::inlined_frame::InlinedFrames;
use crate::eval::runtime::profile::bc::BcProfile;
use crate::eval::runtime::profile::data::ProfileData;
use crate::eval::runtime::profile::data::ProfileDataImpl;
use crate::eval::runtime::profile::heap::HeapProfile;
use crate::eval::runtime::profile::heap::HeapProfileFormat;
use crate::eval::runtime::profile::heap::RetainedHeapProfileMode;
use crate::eval::runtime::profile::mode::ProfileMode;
use crate::eval::runtime::profile::or_instrumentation::ProfileOrInstrumentationMode;
use crate::eval::runtime::profile::stmt::StmtProfile;
use crate::eval::runtime::profile::time_flame::TimeFlameProfile;
use crate::eval::runtime::profile::typecheck::TypecheckProfile;
use crate::eval::runtime::rust_loc::rust_loc;
use crate::eval::runtime::slots::LocalCapturedSlotId;
use crate::eval::runtime::slots::LocalSlotId;
use crate::eval::soft_error::HardErrorSoftErrorHandler;
use crate::stdlib::breakpoint::BreakpointConsole;
use crate::stdlib::breakpoint::RealBreakpointConsole;
use crate::stdlib::extra::PrintHandler;
use crate::stdlib::extra::StderrPrintHandler;
use crate::values::FrozenHeap;
use crate::values::Heap;
use crate::values::Trace;
use crate::values::Tracer;
use crate::values::Value;
use crate::values::ValueLike;
use crate::values::any::FrozenAnyValue;
use crate::values::function::NativeFunction;
use crate::values::layout::value_captured::FrozenValueCaptured;
use crate::values::layout::value_captured::ValueCaptured;
use crate::values::layout::value_captured::value_captured_get;

#[derive(Error, Debug)]
enum EvaluatorError {
    #[error("Profiling was not enabled")]
    ProfilingNotEnabled,
    #[error("Profile data already collected")]
    ProfileDataAlreadyCollected,
    #[error("Retained memory profiling can be only obtained from `FrozenModule`")]
    RetainedMemoryProfilingCannotBeObtainedFromEvaluator,
    #[error("Profile or instrumentation already enabled")]
    ProfileOrInstrumentationAlreadyEnabled,
    #[error("Top frame is not def (internal error)")]
    TopFrameNotDef,
    #[error("Coverage not enabled")]
    CoverageNotEnabled,
    #[error("Local variable `{0}` referenced before assignment")]
    #[allow(dead_code)] // BLAZE PATCH 0050
    LocalVariableReferencedBeforeAssignment(String),
    /// BLAZE PATCH 0050: Java's text (Eval.java:825 evalIdentifier); the scope is `local` or
    /// `global` (Resolver.Scope.toString).
    #[error("{0} variable '{1}' is referenced before assignment.")]
    VariableReferencedBeforeAssignment(&'static str, String),
    #[error("Max callstack size is already set")]
    CallstackSizeAlreadySet,
    #[error("Max callstack size cannot be zero")]
    ZeroCallstackSize,
    #[error("Evaluation cancelled")]
    Cancelled,
    #[error("Max heap size is already set")]
    HeapSizeAlreadySet,
    #[error("Max heap size cannot be zero")]
    ZeroHeapSize,
    #[error(
        "Heap memory limit of {0} bytes exceeded.
This error is usually emitted some time after the limit is actually exceeded, so the span may not \
be informative."
    )]
    HeapLimitExceeded(usize),
    #[error("Max tick count is already set")]
    TickLimitAlreadySet,
    #[error("Max tick count cannot be zero")]
    ZeroTickLimit,
    #[error("Execution duration limit of {0} ticks has been exceeded")]
    TickLimitExceeded(u64),
}

/// Number of bytes to allocate between GC's.
pub(crate) const GC_THRESHOLD: usize = 100000;

/// Number of ticks to execute before running "infrequent" checks
const INFREQUENT_INSTRUCTION_CHECK_PERIOD: u32 = 1000;

/// Default value for max starlark stack size
pub(crate) const DEFAULT_STACK_SIZE: usize = 50;

/// Holds everything about an ongoing evaluation (local variables, globals, module resolution etc).
pub struct Evaluator<'v, 'a, 'e> {
    // The module that is being used for this evaluation
    pub(crate) module_env: &'a Module<'v>,
    /// Current function (`def` or `lambda`) frame: locals and bytecode stack.
    pub(crate) current_frame: BcFramePtr<'v>,
    // How we deal with a `load` function.
    pub(crate) loader: Option<&'a dyn FileLoader>,
    // `DefInfo` of currently executed module.
    // `DefInfo` of currently execution function can be obtained from call stack.
    // `None` only during `Evaluator` construction, before `eval_module` sets it.
    pub(crate) module_def_info: Option<FrozenAnyValue<DefInfo>>,
    // Should we enable heap profiling or not
    pub(crate) heap_profile: HeapProfile,
    // Should we enable flame profiling or not
    pub(crate) time_flame_profile: TimeFlameProfile<'v>,
    // Is GC disabled for some reason
    pub(crate) disable_gc: bool,
    // If true, the interpreter prints to stderr on GC.
    // This is used for debugging.
    pub(crate) verbose_gc: bool,
    // Size of the heap when we should next perform a GC.
    pub(crate) next_gc_level: usize,
    /// Run static typechecking of the module being evaluated.
    pub(crate) static_typechecking: bool,
    // Profiling or instrumentation enabled.
    pub(crate) profile_or_instrumentation_mode: ProfileOrInstrumentationMode,
    // Used for line profiling
    stmt_profile: StmtProfile,
    // Holds things that require hooking into evaluation.
    eval_instrumentation: EvaluationInstrumentation<'a, 'e>,
    // Total time spent in runtime typechecking.
    // Filled only if runtime typechecking profiling is enabled.
    pub(crate) typecheck_profile: TypecheckProfile,
    // Used for stack-like allocation
    alloca: Alloca,
    // Another stack-like allocation
    pub(crate) string_pool: StringPool,
    /// Field that can be used for any purpose you want (can store types you define).
    /// Typically accessed via native functions you also define.
    pub extra: Option<&'a dyn AnyLifetime<'e>>,
    /// Like `extra`, but mutable
    pub extra_mut: Option<&'a mut dyn AnyLifetime<'e>>,
    /// Called to perform console IO each time `breakpoint` function is called.
    pub(crate) breakpoint_handler:
        Option<Box<dyn Fn() -> anyhow::Result<Box<dyn BreakpointConsole>>>>,
    /// Use in implementation of `print` function.
    pub(crate) print_handler: &'a (dyn PrintHandler + 'a),
    /// Deprecation handler.
    pub(crate) soft_error_handler: &'a (dyn SoftErrorHandler + 'a),
    /// Max size of starlark stack
    pub(crate) max_callstack_size: Option<usize>,
    /// BLAZE PATCH 0004: reject recursive calls of `def`/`lambda` functions, as Bazel does.
    pub(crate) forbid_recursion: bool,
    /// BLAZE PATCH 0034: Java `StarlarkSemantics.INTERNAL_BAZEL_ONLY_UTF_8_BYTE_STRINGS`.
    pub(crate) utf8_byte_strings: bool, // BLAZE PATCH 0034
    /// BLAZE PATCH 0074: compile code with Java's computation steps.
    pub(crate) computation_steps_compiled: bool, // BLAZE PATCH 0074
    /// BLAZE PATCH 0085: called before every push and pop of the call stack.
    pub(crate) call_stack_hook: Option<CallStackHook<'a>>, // BLAZE PATCH 0085
    /// BLAZE PATCH 0098: the static types of the functions of the files this evaluator compiles.
    pub(crate) java_function_types: Option<&'a dyn crate::eval::JavaFunctionTypes>, // BLAZE PATCH 0098
    /// BLAZE PATCH 0083: the call the running frame made last (Java: the frame's location,
    /// which `Eval.evalCall` sets to each call's `(`); `None` while it has made none (it stands at
    /// its function's own location).
    pub(crate) java_frame_call: Option<&'static FrameSpan>, // BLAZE PATCH 0083
    /// BLAZE PATCH 0091: with a debugger's statement marks, the start of the running frame's
    /// last statement (Java `Eval.exec` sets the frame's location there when the frame has a
    /// debugger); a later call (`java_frame_call`) stands after it.
    pub(crate) java_statement_loc: Option<crate::eval::runtime::frozen_file_span::FrozenFileSpan>, // BLAZE PATCH 0091
    /// BLAZE PATCH 0093: `x.m` resolved through `get_attr` before a call's arguments (patch
    /// 0089's check), kept for that call (receiver, name, value): a host `get_attr` may have a
    /// cost or an effect (Java's `ctx.outputs` creates the default executable on read), so the
    /// call does not look it up again. Traced by the GC.
    pub(crate) java_method_lookups: Vec<(Value<'v>, crate::collections::symbol::symbol::Symbol, crate::eval::runtime::frozen_file_span::FrozenFileSpan, Value<'v>)>, // BLAZE PATCH 0093
    /// BLAZE PATCH 0082: the frame's location (`java_frame_call`) after each argument of the
    /// calls whose arguments are being evaluated, each call's list after a `Begin`.
    pub(crate) java_arg_marks: Vec<crate::eval::runtime::java_call::JavaArgMark>, // BLAZE PATCH 0082
    /// BLAZE PATCH 0082: the marks of the call about to be made (the index of its `Begin`, and
    /// the call's span), taken by the call's `with_call_stack`.
    pub(crate) java_arg_marks_ready: Option<(usize, crate::eval::runtime::frozen_file_span::FrozenFileSpan)>, // BLAZE PATCH 0082
    /// BLAZE PATCH 0074: Java `StarlarkThread.steps`.
    pub(crate) executed_steps: u64, // BLAZE PATCH 0074
    /// BLAZE PATCH 0074: Java `StarlarkThread.stepLimit`.
    pub(crate) max_execution_steps: u64, // BLAZE PATCH 0074
    /// Max size of heap memory in bytes
    pub(crate) max_heap_size: Option<usize>,
    /// Max number of ticks to execute
    pub(crate) max_tick_count: Option<u64>,
    // The Starlark-level call-stack of functions.
    // Must go last because it's quite a big structure
    pub(crate) call_stack: CheapCallStack<'v>,
    /// Stack of parent `BcFramePtr`s, pushed/popped in `alloca_frame`.
    /// Used by the debugger to read local variables of non-top stack frames.
    pub(crate) frame_stack: Vec<BcFramePtr<'v>>,
    /// Function to check if evaluation should be cancelled early
    pub(crate) is_cancelled: Box<dyn Fn() -> bool + 'a>,
    /// BLAZE PATCH 0095: the interrupt status of the thread that made this evaluator (Java
    /// `StarlarkThread.checkInterrupt`'s `Thread.interrupted()`): its flag, read at every check,
    /// and the embedder's `Thread.interrupted()`, called when the flag is set.
    pub(crate) java_thread_interrupt: Option<JavaThreadInterrupt>, // BLAZE PATCH 0095
    /// A counter to track when to perform "infrequent" checks like cancellation, timeouts, etc
    pub(crate) infrequent_instr_check_counter: u32,
    /// Total number of ticks executed so far
    pub(crate) total_tick_count_at_last_infrequent_check: u64,
}

// We use this to validate that the Evaluator lifetimes have the expected variance.
#[allow(clippy::ref_option_ref, clippy::borrowed_box)]
fn _check_variance() {
    // 'v: invariant
    // 'e: invariant

    fn check_covariant_a<'v, 'a, 'e: 'a, 'a2>(a: Evaluator<'v, 'a, 'e>)
    where
        'a: 'a2,
    {
        // For debugging this, we check each field individually so that the error message points to the specific problematic field.
        let _: &Option<&'a2 dyn FileLoader> = &a.loader;
        let _: &EvaluationInstrumentation<'a2, '_> = &a.eval_instrumentation;
        let _: &Option<&'a2 dyn AnyLifetime<'_>> = &a.extra;
        let _: &Option<&'a2 mut dyn AnyLifetime<'_>> = &a.extra_mut;
        let _: &&'a2 (dyn PrintHandler + 'a2) = &a.print_handler;
        let _: &&'a2 (dyn SoftErrorHandler + 'a2) = &a.soft_error_handler;
        let _: &Box<dyn Fn() -> bool + 'a2> = &a.is_cancelled;
        let _: &Evaluator<'v, 'a2, 'e> = &a;
    }
}

/// BLAZE PATCH 0085: Java's `StarlarkThread.push`/`pop` observation points (`CpuProfiler`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallStackEvent { // BLAZE PATCH 0085
    /// Before a call's entry is pushed.
    BeforePush, // BLAZE PATCH 0085
    /// Before a call's entry is popped.
    BeforePop, // BLAZE PATCH 0085
} // BLAZE PATCH 0085

/// BLAZE PATCH 0085: one entry of Java's call stack (`StarlarkThread.Frame`), see
/// [`Evaluator::java_call_stack`].
#[derive(Clone, Debug)]
pub struct JavaFrame<'v> { // BLAZE PATCH 0085
    /// The callable; for the bottom entry the value starlark-rust pushes there (`None`).
    pub function: Value<'v>, // BLAZE PATCH 0085
    /// Java's `fr.loc` (`None`: the callable's own location).
    pub location: Option<FileSpan>, // BLAZE PATCH 0085
} // BLAZE PATCH 0085

/// BLAZE PATCH 0085: a hook called at [`CallStackEvent`]s with the evaluator.
pub type CallStackHook<'a> = // BLAZE PATCH 0085
    &'a (dyn for<'v1, 'a1, 'e1> Fn(CallStackEvent, &Evaluator<'v1, 'a1, 'e1>) + 'a); // BLAZE PATCH 0085

// BLAZE PATCH 0085: without the `'e: 'a` bound, so that a `CallStackHook`
// (`for<'v1, 'a1, 'e1>`) can call them.
impl<'v, 'a, 'e> Evaluator<'v, 'a, 'e> { // BLAZE PATCH 0085
    /// BLAZE PATCH 0085: Java's call stack (`StarlarkThread.Frame`s), bottom first, the bottom
    /// entry included (the module's top level or the call from Rust, function `None`): each
    /// entry's callable and Java's `fr.loc`. An entry below the top stands at the `(` of the call
    /// that pushed the entry above it; the top entry at the `(` of the last call it made (patch
    /// 0083), or `None` before its first call (Java: the callable's own location). A location
    /// spans from the `(` to the call's end.
    pub fn java_call_stack(&self) -> Vec<JavaFrame<'v>> { // BLAZE PATCH 0085
        let entries = self.call_stack.entries(); // BLAZE PATCH 0085
        let n = entries.len(); // BLAZE PATCH 0085
        (0..n) // BLAZE PATCH 0085
            .map(|i| { // BLAZE PATCH 0085
                let at = if i + 1 < n { entries[i + 1].1 } else { self.java_frame_call }; // BLAZE PATCH 0085
                // BLAZE PATCH 0091: the top entry without a call since its last statement
                // stands at that statement (debugger attached).
                let statement = if i + 1 < n { None } else { self.java_statement_loc }; // BLAZE PATCH 0091
                JavaFrame { // BLAZE PATCH 0085
                    function: entries[i].0, // BLAZE PATCH 0085
                    location: at // BLAZE PATCH 0091
                        .map(|c| crate::eval::runtime::java_call::from_lparen(c).to_file_span()) // BLAZE PATCH 0091
                        .or_else(|| statement.map(|s| s.to_file_span())), // BLAZE PATCH 0091
                } // BLAZE PATCH 0085
            }) // BLAZE PATCH 0085
            .collect() // BLAZE PATCH 0085
    } // BLAZE PATCH 0085
} // BLAZE PATCH 0085

/// Just holds things that require using EvaluationCallbacksEnabled so that we can cache whether that needs to be enabled or not.
struct EvaluationInstrumentation<'a, 'e: 'a> {
    // Bytecode profile.
    bc_profile: BcProfile,
    // Extra functions to run on each statement, usually empty
    before_stmt: BeforeStmt<'a, 'e>,
    heap_or_flame_profile: bool,
    // Whether we need to instrument evaluation or not, should be set if before_stmt or bc_profile are enabled.
    enabled: bool,
}

impl<'a, 'e: 'a> EvaluationInstrumentation<'a, 'e> {
    fn new() -> EvaluationInstrumentation<'a, 'e> {
        Self {
            bc_profile: BcProfile::new(),
            before_stmt: BeforeStmt::default(),
            heap_or_flame_profile: false,
            enabled: false,
        }
    }

    fn enable_heap_or_flame_profile(&mut self) {
        self.heap_or_flame_profile = true;
    }

    fn change<F: FnOnce(&mut EvaluationInstrumentation<'a, 'e>) -> R, R>(&mut self, f: F) -> R {
        let r = f(self);
        self.enabled =
            self.bc_profile.enabled() || self.before_stmt.enabled() || self.heap_or_flame_profile;
        r
    }
}

// Implementing this forces users to be more careful about lifetimes that the Evaluator captures such that we could
// add captures of types that implement Drop without needing changes to client code.
impl Drop for Evaluator<'_, '_, '_> {
    fn drop(&mut self) {}
}

impl<'v, 'a, 'e: 'a> Evaluator<'v, 'a, 'e> {
    /// Crate a new [`Evaluator`] specifying the [`Module`] used for module variables.
    ///
    /// If your program contains `load()` statements, you also need to call
    /// [`set_loader`](Evaluator::set_loader).
    pub fn new(module: &'a Module<'v>) -> Self {
        Evaluator {
            call_stack: CheapCallStack::default(),
            module_env: module,
            current_frame: BcFramePtr::null(),
            loader: None,
            extra: None,
            extra_mut: None,
            next_gc_level: GC_THRESHOLD,
            disable_gc: false,
            alloca: Alloca::new(),
            profile_or_instrumentation_mode: ProfileOrInstrumentationMode::None,
            heap_profile: HeapProfile::new(),
            stmt_profile: StmtProfile::new(),
            typecheck_profile: TypecheckProfile::default(),
            time_flame_profile: TimeFlameProfile::new(),
            eval_instrumentation: EvaluationInstrumentation::new(),
            module_def_info: None, // Will be replaced before it is used
            string_pool: StringPool::default(),
            breakpoint_handler: None,
            print_handler: &StderrPrintHandler,
            soft_error_handler: &HardErrorSoftErrorHandler,
            verbose_gc: false,
            static_typechecking: false,
            max_callstack_size: None,
            forbid_recursion: false,
            // BLAZE PATCH 0034: Bazel's default (BuildLanguageOptions.java:801
            // --internal_starlark_utf_8_byte_strings, default true).
            utf8_byte_strings: true, // BLAZE PATCH 0034
            computation_steps_compiled: false, // BLAZE PATCH 0074
            java_frame_call: None, // BLAZE PATCH 0083
            java_statement_loc: None, // BLAZE PATCH 0091
            java_method_lookups: Vec::new(), // BLAZE PATCH 0093
            java_arg_marks: Vec::new(), // BLAZE PATCH 0082
            java_arg_marks_ready: None, // BLAZE PATCH 0082
            call_stack_hook: None, // BLAZE PATCH 0085
            java_function_types: None, // BLAZE PATCH 0098
            executed_steps: 0, // BLAZE PATCH 0074
            max_execution_steps: u64::MAX, // BLAZE PATCH 0074
            max_heap_size: None,
            max_tick_count: None,
            frame_stack: Vec::with_capacity(DEFAULT_STACK_SIZE),
            is_cancelled: Box::new(|| false),
            java_thread_interrupt: java_thread_interrupt_of_this_thread(), // BLAZE PATCH 0095
            infrequent_instr_check_counter: 0,
            total_tick_count_at_last_infrequent_check: 0,
        }
    }

    /// Disables garbage collection from now onwards. Cannot be re-enabled.
    /// Usually called because you have captured [`Value`]'s unsafely, either in
    /// global variables or the [`extra`](Evaluator::extra) field.
    pub fn disable_gc(&mut self) {
        self.disable_gc = true;
    }

    /// Enable GC logging.
    pub fn verbose_gc(&mut self) {
        self.verbose_gc = true;
    }

    /// Enable static typechecking. For example:
    ///
    /// ```python
    /// def foo() -> int: return "hello"
    /// ```
    ///
    /// would fail when static typechecking is enabled even if `foo` is never called.
    pub fn enable_static_typechecking(&mut self, enable: bool) {
        self.static_typechecking = enable;
    }

    /// Set the [`FileLoader`] used to resolve `load()` statements.
    /// A list of all load statements can be obtained through
    /// [`AstModule::loads`](crate::syntax::AstModule::loads).
    pub fn set_loader(&mut self, loader: &'a dyn FileLoader) {
        self.loader = Some(loader);
    }

    /// Enable profiling, allowing [`Evaluator::gen_profile`] to be used.
    /// Profilers add overhead, and while some profilers can be used together,
    /// it's better to run at most one profiler at a time.
    pub fn enable_profile(&mut self, mode: &ProfileMode) -> anyhow::Result<()> {
        if self.profile_or_instrumentation_mode != ProfileOrInstrumentationMode::None {
            return Err(EvaluatorError::ProfileOrInstrumentationAlreadyEnabled.into());
        }

        self.profile_or_instrumentation_mode = ProfileOrInstrumentationMode::Profile(mode.dupe());

        match mode {
            ProfileMode::HeapAllocated
            | ProfileMode::HeapRetained
            | ProfileMode::HeapSummaryAllocated
            | ProfileMode::HeapFlameAllocated
            | ProfileMode::HeapSummaryRetained
            | ProfileMode::HeapFlameRetained => {
                self.heap_profile.enable();

                match mode {
                    ProfileMode::HeapFlameRetained => self
                        .module_env
                        .enable_retained_heap_profile(RetainedHeapProfileMode::Flame),
                    ProfileMode::HeapSummaryRetained => self
                        .module_env
                        .enable_retained_heap_profile(RetainedHeapProfileMode::Summary),
                    ProfileMode::HeapRetained => {
                        self.module_env
                            .enable_retained_heap_profile(RetainedHeapProfileMode::FlameAndSummary);
                    }
                    _ => {}
                }

                self.eval_instrumentation
                    .change(|v| v.enable_heap_or_flame_profile());

                // Disable GC because otherwise why lose the profile records, as we use the heap
                // to store a complete list of what happened in linear order.
                self.disable_gc = true;
            }
            ProfileMode::Statement | ProfileMode::Coverage => {
                self.stmt_profile.enable();
                self.before_stmt_fn(&|span, _continued, eval| eval.stmt_profile.before_stmt(span));
            }
            ProfileMode::TimeFlame => {
                self.time_flame_profile.enable();
                self.eval_instrumentation
                    .change(|v| v.enable_heap_or_flame_profile());
            }
            ProfileMode::Bytecode => {
                self.eval_instrumentation
                    .change(|v| v.bc_profile.enable_1());
            }
            ProfileMode::BytecodePairs => {
                self.eval_instrumentation
                    .change(|v| v.bc_profile.enable_2());
            }
            ProfileMode::Typecheck => {
                self.typecheck_profile.enabled = true;
            }
            ProfileMode::None => {}
        }
        Ok(())
    }

    /// Generate profile for a given mode.
    /// Only valid if corresponding profiler was enabled.
    pub fn gen_profile(&mut self) -> crate::Result<ProfileData> {
        let mode = match &self.profile_or_instrumentation_mode {
            ProfileOrInstrumentationMode::None => {
                return Err(crate::Error::new_other(EvaluatorError::ProfilingNotEnabled));
            }
            ProfileOrInstrumentationMode::Collected => {
                return Err(crate::Error::new_other(
                    EvaluatorError::ProfileDataAlreadyCollected,
                ));
            }
            ProfileOrInstrumentationMode::Profile(mode) => mode.dupe(),
        };
        self.profile_or_instrumentation_mode = ProfileOrInstrumentationMode::Collected;
        match mode {
            ProfileMode::HeapAllocated => self
                .heap_profile
                .r#gen(self.heap(), HeapProfileFormat::FlameGraphAndSummary),
            ProfileMode::HeapSummaryAllocated => self
                .heap_profile
                .r#gen(self.heap(), HeapProfileFormat::Summary),
            ProfileMode::HeapFlameAllocated => self
                .heap_profile
                .r#gen(self.heap(), HeapProfileFormat::FlameGraph),
            ProfileMode::HeapSummaryRetained
            | ProfileMode::HeapFlameRetained
            | ProfileMode::HeapRetained => Err(crate::Error::new_other(
                EvaluatorError::RetainedMemoryProfilingCannotBeObtainedFromEvaluator,
            )),
            ProfileMode::Statement => self.stmt_profile.r#gen(),
            ProfileMode::Coverage => self.stmt_profile.gen_coverage(),
            ProfileMode::Bytecode => self.gen_bc_profile(),
            ProfileMode::BytecodePairs => self.gen_bc_pairs_profile(),
            ProfileMode::TimeFlame => self.time_flame_profile.r#gen(),
            ProfileMode::Typecheck => self.typecheck_profile.r#gen(),
            ProfileMode::None => Ok(ProfileData {
                profile: ProfileDataImpl::None,
            }),
        }
    }

    /// Get code coverage.
    ///
    /// Works if statement profile is enabled.
    ///
    /// Note coverage is not precise, because
    /// * some optimizer transformations may create incorrect spans
    /// * some optimizer transformations may remove statements
    pub fn coverage(&self) -> crate::Result<HashSet<ResolvedFileSpan>> {
        match self.profile_or_instrumentation_mode {
            ProfileOrInstrumentationMode::Profile(ProfileMode::Coverage) => {
                self.stmt_profile.coverage()
            }
            _ => Err(crate::Error::new_other(EvaluatorError::CoverageNotEnabled)),
        }
    }

    /// Enable interactive `breakpoint()`. When enabled, `breakpoint()`
    /// reads commands from stdin and write to stdout.
    /// When disabled (default), `breakpoint()` function results in error.
    pub fn enable_terminal_breakpoint_console(&mut self) {
        self.breakpoint_handler = Some(RealBreakpointConsole::factory());
    }

    /// Obtain the current call-stack, suitable for use in diagnostics.
    pub fn call_stack(&self) -> CallStack {
        self.call_stack
            .to_diagnostic_frames(InlinedFrames::default())
    }

    /// Obtain the top frame on the call-stack. May be [`None`] if the
    /// call happened via native functions.
    pub fn call_stack_top_frame(&self) -> Option<Frame> {
        self.call_stack.top_frame()
    }

    /// Current size (in frames) of the stack.
    pub fn call_stack_count(&self) -> usize {
        self.call_stack.count()
    }

    /// Obtain the top location on the call-stack. May be [`None`] if the
    /// call happened via native functions.
    pub fn call_stack_top_location(&self) -> Option<FileSpan> {
        self.call_stack.top_location()
    }

    /// Obtain the nth location on the call-stack. May be [`None`] if the
    /// stack is not that deep. n=0 is the top of the stack.
    pub fn call_stack_nth_location(&self, n: usize) -> Option<FileSpan> {
        self.call_stack.nth_location(n)
    }

    pub(crate) fn before_stmt_fn(
        &mut self,
        f: &'a dyn for<'v1, 'a2> Fn(FileSpanRef, bool, &mut Evaluator<'v1, 'a2, 'e>),
    ) {
        self.before_stmt(BeforeStmtFunc::from_fn(f))
    }

    pub(crate) fn before_stmt(&mut self, f: BeforeStmtFunc<'a, 'e>) {
        self.eval_instrumentation
            .change(|v| v.before_stmt.before_stmt.push(f))
    }

    /// This function is used by DAP, and it is not public API.
    // TODO(nga): pull DAP into the crate, and hide this function.
    #[doc(hidden)]
    pub fn before_stmt_for_dap(&mut self, f: BeforeStmtFunc<'a, 'e>) {
        self.before_stmt(f)
    }

    /// BLAZE PATCH 0070: installs `f` to be called before every statement of code compiled
    /// afterwards, once per statement as Java's `Eval.exec` calls its debugger
    /// (net/starlark/java/eval/Eval.java:287): every statement kind, including `load`, `pass`,
    /// expression statements without effect (docstrings) and the statements under a constant
    /// `if` condition, each at its start; the rest of a statement after a call returns is
    /// reported as `continued`. Statements are compiled differently only while such a function
    /// is installed (no inlining of function bodies; one no-op instruction per statement).
    pub fn before_each_statement(&mut self, f: BeforeStmtFunc<'a, 'e>) { // BLAZE PATCH 0070
        self.eval_instrumentation.change(|v| { // BLAZE PATCH 0070
            v.before_stmt.before_stmt.push(f); // BLAZE PATCH 0070
            v.before_stmt.java_statements = true; // BLAZE PATCH 0070
        }) // BLAZE PATCH 0070
    } // BLAZE PATCH 0070

    /// BLAZE PATCH 0070: whether statements are compiled with Java's statement marks.
    pub(crate) fn java_statement_marks(&self) -> bool { // BLAZE PATCH 0070
        self.eval_instrumentation.before_stmt.java_statements // BLAZE PATCH 0070
    } // BLAZE PATCH 0070

    /// Set the handler invoked when `print` function is used.
    pub fn set_print_handler(&mut self, handler: &'a (dyn PrintHandler + 'a)) {
        self.print_handler = handler;
    }

    /// Set deprecation handler. If not set, deprecations are treated as hard errors.
    pub fn set_soft_error_handler(&mut self, handler: &'a (dyn SoftErrorHandler + 'a)) {
        self.soft_error_handler = handler;
    }

    /// Set canceled-checking function. This function is called periodically to check if the evaluator should return early (with an error condition).
    pub fn set_check_cancelled(&mut self, is_canceled: Box<dyn Fn() -> bool + 'a>) {
        self.is_cancelled = is_canceled
    }

    /// Called to add an entry to the call stack, by the function being invoked.
    /// Called for all types of function, including those written in Rust.
    #[inline(always)]
    pub(crate) fn with_call_stack<R>(
        &mut self,
        function: Value<'v>,
        span: Option<&'static FrameSpan>,
        within: impl FnOnce(&mut Self) -> crate::Result<R>,
    ) -> crate::Result<R> {
        #[cold]
        #[inline(never)]
        fn add_diagnostics(
            mut e: crate::Error,
            me: &Evaluator,
            span: Option<&'static FrameSpan>, // BLAZE PATCH 0061
            caller_at: Option<crate::eval::runtime::java_call::FrameLocation>, // BLAZE PATCH 0083
            caller_call: Option<&'static FrameSpan>, // BLAZE PATCH 0082
            function: Value, // BLAZE PATCH 0082
            arg_marks: Option<usize>, // BLAZE PATCH 0082
        ) -> crate::Error {
            let fresh = e.call_stack().frames.is_empty(); // BLAZE PATCH 0061
            // Make sure we capture the call_stack before popping things off it
            e.set_call_stack(|| me.call_stack.to_diagnostic_frames(InlinedFrames::default()));
            // BLAZE PATCH 0061: an argument binding error, or an error Java raises before
            // entering the callee, where Bazel reports it.
            if fresh { // BLAZE PATCH 0061
                if let Some(span) = span { // BLAZE PATCH 0061
                    let marks = arg_marks.map(|b| crate::eval::runtime::java_call::marks_after(&me.java_arg_marks, b)); // BLAZE PATCH 0082
                    let ran = crate::eval::runtime::java_call::JavaRan { // BLAZE PATCH 0082
                        caller_call, // BLAZE PATCH 0082
                        function, // BLAZE PATCH 0082
                        marks: marks.as_deref(), // BLAZE PATCH 0082
                    }; // BLAZE PATCH 0082
                    crate::eval::runtime::java_call::relocate(&mut e, span, caller_at, ran); // BLAZE PATCH 0083
                } // BLAZE PATCH 0061
            } // BLAZE PATCH 0061
            e
        }

        // BLAZE PATCH 0083: the caller stands where it last called; the callee starts at its own
        // location; after the call the caller stands at it (Java sets the frame's location to
        // the call's `(` before calling).
        let caller_call = self.java_frame_call.take(); // BLAZE PATCH 0083
        let caller_statement = self.java_statement_loc.take(); // BLAZE PATCH 0091
        // BLAZE PATCH 0082: the marks recorded for this call's arguments.
        let arg_marks = match (&self.java_arg_marks_ready, span) { // BLAZE PATCH 0082
            (Some((b, s)), Some(sp)) if *s == sp.span => { // BLAZE PATCH 0082
                let b = *b; // BLAZE PATCH 0082
                self.java_arg_marks_ready = None; // BLAZE PATCH 0082
                Some(b) // BLAZE PATCH 0082
            } // BLAZE PATCH 0082
            _ => None, // BLAZE PATCH 0082
        }; // BLAZE PATCH 0082
        // BLAZE PATCH 0085: a push that overflows the stack is not seen by the hook (Java pairs
        // every push with a pop).
        if self.call_stack.is_full() { // BLAZE PATCH 0085
            if let Some(b) = arg_marks { // BLAZE PATCH 0082
                self.java_arg_marks.truncate(b); // BLAZE PATCH 0082
            } // BLAZE PATCH 0082
            let r = self.call_stack.push(function, span); // BLAZE PATCH 0085
            self.java_frame_call = caller_call; // BLAZE PATCH 0085
            self.java_statement_loc = caller_statement; // BLAZE PATCH 0091
            r?; // BLAZE PATCH 0085
        } // BLAZE PATCH 0085
        if let Some(hook) = self.call_stack_hook { // BLAZE PATCH 0085
            // Java sets the caller's location to the call's `(` before the push.
            self.java_frame_call = span.or(caller_call); // BLAZE PATCH 0085
            hook(CallStackEvent::BeforePush, self); // BLAZE PATCH 0085
            self.java_frame_call = None; // BLAZE PATCH 0085
        } // BLAZE PATCH 0085
        self.call_stack.push(function, span)?;
        let lookups = self.java_method_lookups.len(); // BLAZE PATCH 0093
        // Must always call .pop regardless
        let res = within(self).map_err(|e| { // BLAZE PATCH 0083
            let caller_at = crate::eval::runtime::java_call::frame_location(self, caller_call, caller_statement); // BLAZE PATCH 0091
            add_diagnostics(e, self, span, caller_at, caller_call, function, arg_marks) // BLAZE PATCH 0082
        }); // BLAZE PATCH 0083
        if let Some(b) = arg_marks { // BLAZE PATCH 0082
            self.java_arg_marks.truncate(b); // BLAZE PATCH 0082
        } // BLAZE PATCH 0082
        // BLAZE PATCH 0093: lookups of calls the callee did not reach (it failed).
        self.java_method_lookups.truncate(lookups); // BLAZE PATCH 0093
        if let Some(hook) = self.call_stack_hook { // BLAZE PATCH 0085
            hook(CallStackEvent::BeforePop, self); // BLAZE PATCH 0085
        } // BLAZE PATCH 0085
        self.call_stack.pop();
        self.java_frame_call = span.or(caller_call); // BLAZE PATCH 0083
        self.java_statement_loc = caller_statement; // BLAZE PATCH 0091
        res
    }

    /// The active heap where [`Value`]s are allocated.
    pub fn heap(&self) -> Heap<'v> {
        self.module_env.heap()
    }

    /// Module which was passed to the evaluator.
    pub fn module(&self) -> &'a Module<'v> {
        self.module_env
    }

    /// The frozen heap. It's possible to allocate [`FrozenValue`](crate::values::FrozenValue)s here,
    /// but often not a great idea, as they will remain allocated as long
    /// as the results of this execution are required.
    /// Suitable for use with [`add_reference`](FrozenHeap::add_reference)
    /// and [`OwnedFrozenValue::owned_frozen_value`](crate::values::OwnedFrozenValue::owned_frozen_value).
    pub fn frozen_heap(&self) -> &'a FrozenHeap {
        self.module_env.frozen_heap()
    }

    pub(crate) fn get_slot_module(&self, slot: ModuleSlotId) -> crate::Result<Value<'v>> {
        // Make sure the error-path doesn't get inlined into the normal-path execution
        #[cold]
        #[inline(never)]
        fn error<'v>(eval: &Evaluator<'v, '_, '_>, slot: ModuleSlotId) -> crate::Error {
            let name = match eval.top_frame_def_frozen_module(false) {
                Err(e) => Some(format!("<internal error: {e}>")),
                Ok(None) => eval
                    .module_env
                    .mutable_names()
                    .get_slot(slot)
                    .map(|s| s.as_str().to_owned()),
                Ok(Some(e)) => e.get_slot_name(slot).map(|s| s.as_str().to_owned()),
            }
            .unwrap_or_else(|| "<unknown>".to_owned());
            crate::Error::new_other(EvaluatorError::VariableReferencedBeforeAssignment(
                "global", // BLAZE PATCH 0050
                name,
            ))
        }

        match self.top_frame_def_frozen_module(false)? {
            None => self.module_env.slots().get_slot(slot),
            Some(e) => e.get_slot(slot).map(Value::new_frozen),
        }
        .ok_or_else(|| error(self, slot))
    }

    // Make sure the error-path doesn't get inlined into the normal-path execution
    #[cold]
    #[inline(never)]
    pub(crate) fn local_var_referenced_before_assignment(&self, slot: LocalSlotId) -> crate::Error {
        let def_info = match self.top_frame_def_info() {
            Ok(def_info) => def_info,
            Err(e) => return e,
        };
        let names = &def_info.used;
        let name = names[slot.0 as usize].as_str().to_owned();
        // BLAZE PATCH 0050. PORT: Java says `cell` / `free` for a variable captured by a nested
        // function; starlark-rust's local slots do not record that.
        crate::Error::new_other(EvaluatorError::VariableReferencedBeforeAssignment(
            "local", name,
        ))
    }

    #[inline(always)]
    pub(crate) fn get_slot_local(
        &self,
        frame: BcFramePtr<'v>,
        slot: LocalSlotId,
    ) -> crate::Result<Value<'v>> {
        // We access locals from explicitly passed frame because it is faster.
        debug_assert!(self.current_frame == frame);

        frame
            .get_slot(slot.to_captured_or_not())
            .ok_or_else(|| self.local_var_referenced_before_assignment(slot))
    }

    pub(crate) fn get_slot_local_captured(
        &self,
        slot: LocalCapturedSlotId,
    ) -> crate::Result<Value<'v>> {
        let value_captured = self.get_slot_local(self.current_frame, LocalSlotId(slot.0))?;
        let value_captured = value_captured_get(value_captured);
        value_captured
            .ok_or_else(|| self.local_var_referenced_before_assignment(LocalSlotId(slot.0)))
    }

    pub(crate) fn clone_slot_capture(
        &self,
        copy: &CopySlotFromParent,
        target_def_info: &DefInfo,
    ) -> Value<'v> {
        match self.current_frame.get_slot(copy.parent) {
            Some(value_captured) => {
                debug_assert!(
                    value_captured.downcast_ref::<ValueCaptured>().is_some()
                        || value_captured
                            .downcast_ref::<FrozenValueCaptured>()
                            .is_some(),
                    "slot {} ({}) is expected to be ValueCaptured, it is {:?} ({}); \
                        def location: {}",
                    copy.parent.0,
                    target_def_info
                        .used
                        .get(copy.child.0 as usize)
                        .copied()
                        .unwrap_or_default()
                        .as_str(),
                    value_captured,
                    value_captured.get_type(),
                    target_def_info.signature_span,
                );
                value_captured
            }
            None => {
                let value_captured = self.heap().alloc_complex(ValueCaptured::new(None));
                self.current_frame.set_slot(copy.parent, value_captured);
                value_captured
            }
        }
    }

    /// Set a variable in the top-level module currently being processed.
    /// This may not be the module the function is being called in.
    ///
    /// Any variables which are set will be available in the [`Module`] after evaluation returns.
    /// If those variables are _also_ existing top-level variables, then the program from that point on
    /// will incorporate those values. If they aren't existing top-level variables, they will be ignored.
    /// These details are subject to change.
    /// As such, use this API with a healthy dose of caution and in limited settings.
    pub fn set_module_variable_at_some_point(
        &mut self,
        name: &str,
        value: Value<'v>,
    ) -> crate::Result<()> {
        value.export_as(name, self)?;
        self.module_env.set(name, value);
        Ok(())
    }

    pub(crate) fn set_slot_module(&mut self, slot: ModuleSlotId, value: Value<'v>) {
        self.module_env.slots().set_slot(slot, value);
    }

    pub(crate) fn set_slot_local_captured(&mut self, slot: LocalCapturedSlotId, value: Value<'v>) {
        let slot = LocalSlotId(slot.0);
        match self.current_frame.get_slot(slot.to_captured_or_not()) {
            Some(value_captured) => {
                let value_captured = value_captured
                    .downcast_ref::<ValueCaptured>()
                    .expect("not a ValueCaptured");
                value_captured.set(value);
            }
            None => {
                let value_captured = self.heap().alloc_complex(ValueCaptured::new(Some(value)));
                self.current_frame
                    .set_slot(slot.to_captured_or_not(), value_captured);
            }
        };
    }

    /// Take a value from the local slot and store it back wrapped in [`ValueCaptured`].
    pub(crate) fn wrap_local_slot_captured(&mut self, slot: LocalSlotId) {
        let value = self
            .current_frame
            .get_slot(slot.to_captured_or_not())
            .expect("slot unset");
        debug_assert!(value.downcast_ref::<ValueCaptured>().is_none());
        let value_captured = self.heap().alloc_complex(ValueCaptured::new(Some(value)));
        self.current_frame
            .set_slot(slot.to_captured_or_not(), value_captured);
    }

    pub(crate) fn check_return_type(&mut self, ret: Value<'v>) -> crate::Result<()> {
        let func = self.call_stack.top_nth_function(0)?;
        if let Some(func) = func.downcast_ref::<Def>() {
            func.check_return_type(ret, self)
        } else if let Some(func) = func.downcast_ref::<FrozenDef>() {
            func.check_return_type(ret, self)
        } else {
            Err(crate::Error::new_other(EvaluatorError::TopFrameNotDef))
        }
    }

    fn func_to_def_info(&self, func: Value<'_>) -> crate::Result<FrozenAnyValue<DefInfo>> {
        if let Some(func) = func.downcast_ref::<Def>() {
            Ok(func.def_info)
        } else if let Some(func) = func.downcast_ref::<FrozenDef>() {
            Ok(func.def_info)
        } else if func.is_none() {
            // Module top-level has no Def (pushes `None` on the call stack),
            // so DefInfo comes from module_def_info, set by `eval_module`.
            self.module_def_info
                .ok_or_else(|| internal_error!("module_def_info must be set during eval_module"))
        } else {
            Err(crate::Error::new_other(EvaluatorError::TopFrameNotDef))
        }
    }

    pub(crate) fn top_frame_def_info(&self) -> crate::Result<FrozenAnyValue<DefInfo>> {
        let func = self.call_stack.top_nth_function(0)?;
        self.func_to_def_info(func)
    }

    pub(crate) fn top_frame_def_frozen_module(
        &self,
        for_debugger: bool,
    ) -> anyhow::Result<Option<FrozenAnyValue<FrozenModuleData>>> {
        let func = self.top_frame_maybe_for_debugger(for_debugger)?;
        if let Some(func) = func.downcast_ref::<FrozenDef>() {
            Ok(func.module.load_relaxed())
        } else if let Some(func) = func.downcast_ref::<Def>() {
            Ok(func.module.load_relaxed())
        } else {
            Ok(None)
        }
    }

    fn top_frame_maybe_for_debugger(&self, for_debugger: bool) -> anyhow::Result<Value<'v>> {
        let func = self.call_stack.top_nth_function(0)?;
        if for_debugger && func.downcast_ref::<NativeFunction>().is_some() {
            // If top frame is `breakpoint` or `debug_evaluate`, it will be skipped.
            self.call_stack.top_nth_function(1)
        } else {
            Ok(func)
        }
    }

    /// Gets the "top frame" for debugging. If the real top frame is `breakpoint` or `debug_evaluate`
    /// it will be skipped. This should only be used for the starlark debugger.
    pub(crate) fn top_frame_def_info_for_debugger(&self) -> crate::Result<FrozenAnyValue<DefInfo>> {
        let func = self.top_frame_maybe_for_debugger(true)?;
        self.func_to_def_info(func)
    }

    /// Cause a GC to be triggered next time it's possible.
    pub(crate) fn trigger_gc(&mut self) {
        // We will GC next time we can, since the threshold is if 0 or more bytes are allocated
        self.next_gc_level = 0;
    }

    fn trace(&mut self, tracer: &Tracer<'v>) {
        self.time_flame_profile
            .record_call_enter(const_frozen_string!("trace/walk").to_value());
        self.module_env.trace(tracer);
        self.current_frame.trace(tracer);
        for frame in &mut self.frame_stack {
            if frame.is_inititalized() {
                frame.trace(tracer);
            }
        }
        self.call_stack.trace(tracer);
        for (this, _, _, value) in &mut self.java_method_lookups { // BLAZE PATCH 0093
            crate::values::Trace::trace(this, tracer); // BLAZE PATCH 0093
            crate::values::Trace::trace(value, tracer); // BLAZE PATCH 0093
        } // BLAZE PATCH 0093
        self.time_flame_profile.record_call_exit();
        self.time_flame_profile
            .record_call_enter(const_frozen_string!("trace/walk (profiling)").to_value());
        self.time_flame_profile.trace(tracer);
        self.time_flame_profile.record_call_exit();
    }

    /// Perform a garbage collection.
    /// After this operation all [`Value`]s not reachable from the evaluator will be invalid,
    /// and using them will lead to a segfault.
    /// Do not call during Starlark evaluation.
    pub unsafe fn garbage_collect(&mut self) {
        unsafe {
            if self.verbose_gc {
                eprintln!(
                    "Starlark: allocated bytes: {}, starting GC...",
                    self.heap().allocated_bytes()
                );
            }

            self.stmt_profile
                .before_stmt(rust_loc!().span.file_span_ref());

            self.time_flame_profile
                .record_call_enter(const_frozen_string!("GC").to_value());

            // Garbage collection does two time-consuming tasks:
            // 1. It calls the closure we provide here to trace the existing
            //    heap, moving objects to the new heap.
            // 2. It returns, implicitly dropping the old arena and any objects
            //    it may still contain.
            //
            // The best way to measure the former and the latter are to record
            // enter/exits around our call to self.trace, and then an enter at
            // the end of the closure. Once we regain control we record the
            // matching exit, which covers the time it took to drop the old
            // heap.
            self.heap().garbage_collect(|tracer| {
                self.trace(tracer);

                // See above, this enter begins right as our closure ends, and
                // will catch the implicit drop of the old arena as the
                // self.heap() lets it auto-drop on return from the
                // .garbage_collect()
                self.time_flame_profile
                    .record_call_enter(const_frozen_string!("cleanup").to_value());
            });
            // This exists the "cleanup" in the closure above
            self.time_flame_profile.record_call_exit();

            // For the "GC" above
            self.time_flame_profile.record_call_exit();

            if self.verbose_gc {
                eprintln!(
                    "Starlark: GC complete. Allocated bytes: {}.",
                    self.heap().allocated_bytes()
                );
            }
        }
    }

    /// Note that the `Drop` for the `T` will not be called. That's safe if there is no `Drop`,
    /// or you call it yourself.
    #[inline(always)]
    pub(crate) fn alloca_uninit<T, R, F>(&mut self, len: usize, k: F) -> R
    where
        F: FnOnce(&mut [MaybeUninit<T>], &mut Self) -> R,
    {
        // We want to be able to access the evaluator underneath the alloca.
        // We know that the alloca will be used in a stacked way, so that's fine.
        let alloca = unsafe { cast::ptr_lifetime(&self.alloca) };
        alloca.alloca_uninit(len, |xs| k(xs, self))
    }

    /// Allocate `len` elements, initialize them with `init` function, and invoke
    /// a callback `k` with the pointer to the allocated memory and `self`.
    #[inline(always)]
    pub(crate) fn alloca_init<T, R, F>(&mut self, len: usize, init: impl Fn() -> T, k: F) -> R
    where
        F: FnOnce(&mut [T], &mut Self) -> R,
    {
        let alloca = unsafe { cast::ptr_lifetime(&self.alloca) };
        alloca.alloca_init(len, init, |xs| k(xs, self))
    }

    /// Concat two slices and invoke the callback with the result.
    pub(crate) fn alloca_concat<T: Clone, R, F>(&mut self, x: &[T], y: &[T], k: F) -> R
    where
        F: FnOnce(&[T], &mut Self) -> R,
    {
        let alloca = unsafe { cast::ptr_lifetime(&self.alloca) };
        alloca.alloca_concat(x, y, |xs| k(xs, self))
    }

    pub(crate) fn gen_bc_profile(&mut self) -> crate::Result<ProfileData> {
        self.eval_instrumentation.bc_profile.gen_bc_profile()
    }

    pub(crate) fn gen_bc_pairs_profile(&mut self) -> crate::Result<ProfileData> {
        self.eval_instrumentation.bc_profile.gen_bc_pairs_profile()
    }

    #[cold]
    #[inline(never)]
    fn eval_bc_with_callbacks(
        &mut self,
        def: Value<'v>,
        bc: &Bc,
    ) -> Result<Value<'v>, EvalException> {
        debug_assert!(self.eval_instrumentation.enabled);
        if self.eval_instrumentation.heap_or_flame_profile {
            self.heap_profile.record_call_enter(def, self.heap());
            self.time_flame_profile.record_call_enter(def);
            let res = bc.run(self, &mut EvalCallbacksDisabled);
            self.heap_profile.record_call_exit(self.heap());
            self.time_flame_profile.record_call_exit();
            res
        } else {
            bc.run(
                self,
                &mut EvalCallbacksEnabled {
                    mode: match (
                        self.eval_instrumentation.before_stmt.enabled(),
                        self.eval_instrumentation.bc_profile.enabled(),
                    ) {
                        (true, false) => EvalCallbacksMode::BeforeStmt,
                        (false, true) => EvalCallbacksMode::BcProfile,
                        (true, true) => {
                            return Err(EvalException::new_unknown_span(internal_error!(
                                "both before_stmt and bc_profile are enabled"
                            )));
                        }
                        (false, false) => {
                            return Err(EvalException::new_unknown_span(internal_error!(
                                "neither before_stmt nor bc_profile are enabled"
                            )));
                        }
                    },
                    stmt_locs: &bc.instrs.stmt_locs,
                    bc_start_ptr: bc.instrs.start_ptr(),
                },
            )
        }
    }

    #[inline(always)]
    pub(crate) fn eval_bc(&mut self, def: Value<'v>, bc: &Bc) -> Result<Value<'v>, EvalException> {
        if self.eval_instrumentation.enabled {
            self.eval_bc_with_callbacks(def, bc)
        } else {
            bc.run(self, &mut EvalCallbacksDisabled)
        }
    }

    /// BLAZE PATCH 0017: the module of the `depth`-th innermost Starlark function on the call stack
    /// (Java net/starlark/java/eval/Module.java:121 `Module.ofInnermostEnclosingStarlarkFunction`
    /// and StarlarkThread.java:530 `getInnermostEnclosingStarlarkFunction`). Starlark functions are
    /// `def`s and `lambda`s, including calls the optimizer inlined (they keep their function in
    /// the call site's inlined frames), and the top level of the module this evaluator is
    /// executing (Java's toplevel function); native functions are skipped. `None` when there are
    /// not enough.
    pub fn innermost_enclosing_def_module(&self, depth: usize) -> Option<DefModule<'v>> {
        let mut depth = depth;
        let mut visit = |m: Option<DefModule<'v>>| -> Option<DefModule<'v>> {
            let m = m?;
            if depth == 0 {
                return Some(m);
            }
            depth -= 1;
            None
        };
        let count = self.call_stack.count();
        for n in 0..count {
            let (function, span) = self.call_stack.top_nth_frame_opt(n)?;
            let module = if function.is_none() && n + 1 == count {
                // The bottom `None` frame is the module top level while `eval_module` runs
                // (`module_def_info` set); `eval_function` pushes one too, outside it.
                self.module_def_info.map(DefModule::of_module_def_info)
            } else {
                DefModule::of_function(function)
            };
            if let Some(m) = visit(module) {
                return Some(m);
            }
            // Functions inlined between the caller and this frame, innermost first.
            if let Some(span) = span {
                for f in span.inlined_frames.to_inlined_frames().into_iter().rev() {
                    if let Some(m) = visit(DefModule::of_function(f.fun.to_value())) {
                        return Some(m);
                    }
                }
            }
        }
        None
    }

    /// BLAZE PATCH 0004: when set, calling a `def` or `lambda` that is already active on the call
    /// stack fails with "function 'f' called recursively"
    /// (net/starlark/java/eval/StarlarkFunction.java StarlarkFunction.call).
    pub fn set_forbid_recursion(&mut self, forbid: bool) {
        self.forbid_recursion = forbid;
    }

    /// BLAZE PATCH 0034: the semantics flag `-internal_bazel_only_utf_8_byte_strings`
    /// (net/starlark/java/eval/StarlarkSemantics.java:267 INTERNAL_BAZEL_ONLY_UTF_8_BYTE_STRINGS;
    /// Bazel sets it from `--internal_starlark_utf_8_byte_strings`, default true, so the default
    /// here is true). Java reads it in `StringModule.matcher` (the whitespace stripped by
    /// `strip`/`lstrip`/`rstrip`) and `Json.decode` (how `\uXXXX` escapes are appended).
    pub fn set_utf8_byte_strings(&mut self, utf8_byte_strings: bool) { // BLAZE PATCH 0034
        self.utf8_byte_strings = utf8_byte_strings; // BLAZE PATCH 0034
    } // BLAZE PATCH 0034

    /// BLAZE PATCH 0085: installs `hook`, called with [`CallStackEvent::BeforePush`] right before
    /// a call's entry is pushed on the call stack and [`CallStackEvent::BeforePop`] right before
    /// it is popped (also when the call failed): Java's `StarlarkThread.push` and `pop`
    /// (net/starlark/java/eval/StarlarkThread.java:262, :307), where `CpuProfiler` samples. Every
    /// call goes through them, builtins included, after its arguments are evaluated, as in Java
    /// (`Starlark.fastcall`). `None` removes it; without a hook the cost is one check per call.
    pub fn set_call_stack_hook(&mut self, hook: Option<CallStackHook<'a>>) { // BLAZE PATCH 0085
        self.call_stack_hook = hook; // BLAZE PATCH 0085
    } // BLAZE PATCH 0085

    /// BLAZE PATCH 0098: the static types of the functions of the files compiled from now on
    /// (Java `Resolver.Function.getFunctionType`), for Java's dynamic type checks under
    /// `--experimental_starlark_type_checking` (`eval::JavaFunctionType`). `None` removes them.
    pub fn set_java_function_types(&mut self, types: Option<&'a dyn crate::eval::JavaFunctionTypes>) { // BLAZE PATCH 0098
        self.java_function_types = types; // BLAZE PATCH 0098
    } // BLAZE PATCH 0098

    /// BLAZE PATCH 0074: Java's computation steps (`StarlarkThread.steps`): code compiled by
    /// this evaluator from now on counts, while it runs on any evaluator, one step per statement
    /// executed and one per expression evaluated, as Java's `Eval.exec` and `Eval.eval` do
    /// (net/starlark/java/eval/Eval.java:295, :547). Without it nothing is counted and code is
    /// compiled as before; with it the compile-time shortcuts that skip evaluating an
    /// expression (constant folding, inlining of `type(x) ==` bodies, dropped expression
    /// statements) do not apply, so the count is Java's.
    pub fn enable_computation_steps(&mut self) { // BLAZE PATCH 0074
        self.computation_steps_compiled = true; // BLAZE PATCH 0074
    } // BLAZE PATCH 0074

    /// BLAZE PATCH 0074: whether code is compiled with computation steps.
    pub(crate) fn computation_steps_compiled(&self) -> bool { // BLAZE PATCH 0074
        self.computation_steps_compiled // BLAZE PATCH 0074
    } // BLAZE PATCH 0074

    /// BLAZE PATCH 0074: Java `StarlarkThread.getExecutedSteps`: the steps executed on this
    /// evaluator (by code compiled with [`Evaluator::enable_computation_steps`]).
    pub fn executed_steps(&self) -> u64 { // BLAZE PATCH 0074
        self.executed_steps // BLAZE PATCH 0074
    } // BLAZE PATCH 0074

    /// BLAZE PATCH 0074: Java `StarlarkThread.incrementExecutedSteps`.
    pub fn increment_executed_steps(&mut self, delta: u64) { // BLAZE PATCH 0074
        self.executed_steps = self.executed_steps.saturating_add(delta); // BLAZE PATCH 0074
    } // BLAZE PATCH 0074

    /// BLAZE PATCH 0074: Java `StarlarkThread.setMaxExecutionSteps`: when the step count reaches
    /// `steps`, the evaluation fails with "Starlark computation cancelled: too many steps".
    pub fn set_max_execution_steps(&mut self, steps: u64) { // BLAZE PATCH 0074
        self.max_execution_steps = steps; // BLAZE PATCH 0074
    } // BLAZE PATCH 0074

    /// BLAZE PATCH 0074: Java `StarlarkThread.getMaxExecutionSteps` (`u64::MAX`: none).
    pub fn max_execution_steps(&self) -> u64 { // BLAZE PATCH 0074
        self.max_execution_steps // BLAZE PATCH 0074
    } // BLAZE PATCH 0074

    /// BLAZE PATCH 0074: counts `steps` steps one at a time, as Java's `++steps >= stepLimit`.
    pub(crate) fn count_computation_steps(&mut self, steps: u32) -> crate::Result<()> { // BLAZE PATCH 0074
        for _ in 0..steps { // BLAZE PATCH 0074
            self.executed_steps += 1; // BLAZE PATCH 0074
            if self.executed_steps >= self.max_execution_steps { // BLAZE PATCH 0074
                return Err(crate::Error::new_other(anyhow::anyhow!( // BLAZE PATCH 0074
                    "Starlark computation cancelled: too many steps" // BLAZE PATCH 0074
                ))); // BLAZE PATCH 0074
            } // BLAZE PATCH 0074
        } // BLAZE PATCH 0074
        Ok(()) // BLAZE PATCH 0074
    } // BLAZE PATCH 0074

    /// BLAZE PATCH 0034: see [`Evaluator::set_utf8_byte_strings`].
    pub fn utf8_byte_strings(&self) -> bool { // BLAZE PATCH 0034
        self.utf8_byte_strings // BLAZE PATCH 0034
    } // BLAZE PATCH 0034

    /// Sets max call stack size.
    /// Stack allocation will happen on entry point of evaluation if not allocated yet.
    pub fn set_max_callstack_size(&mut self, stack_size: usize) -> anyhow::Result<()> {
        if stack_size == 0 {
            return Err(EvaluatorError::ZeroCallstackSize.into());
        }
        if self.max_callstack_size.is_some() {
            return Err(EvaluatorError::CallstackSizeAlreadySet.into());
        }
        self.max_callstack_size = Some(stack_size);
        Ok(())
    }

    /// Sets maximum size of the starlark heap in bytes.
    ///
    /// Evaluation will fail with an error after the limit is exceeded.
    ///
    /// Putting aside that starlark-rust should in general not be considered secure against truly
    /// malicious code, this check in particular is best-effort and should absolutely not be treated
    /// as a way to guarantee bounded memory use of an evaluation. Use OS-level APIs in a subprocess
    /// if you want that.
    ///
    /// Particular limitations:
    ///  1. This limit is not enforced on allocation, but instead checked once every so often during
    ///     evaluation. No promises on the exact frequency. It's probably possible for a user to
    ///     allocate a large amount of memory in between two such checks, significantly exceeding
    ///     this limit.
    ///  2. As a result of the above, the error generated when this check fails usually will not
    ///     point to where the memory allocation actually happened, but rather a bit later.
    ///  3. This check only limits the memory use of the starlark heap itself. `StarlarkValue`s that
    ///     allocate data in the Rust heap will not have that data accounted for.
    ///  4. `starlark-rust` itself has some types that do this, in particular structs and dicts.
    ///     Even a large dict costs only constant memory in the starlark heap, though the starlark
    ///     values that make up the keys and values themselves will obviously have their memory use
    ///     accounted for in their own allocations.
    ///  5. The exact amount of memory used by a particular evaluation is of course not a stable API
    ///     guarantee; however, the previous point means that changes to the behavior of `dict`,
    ///     `struct`, or other types that allocate in the native heap could cause swings that would
    ///     otherwise be unexpectedly large. For this and other reasons, users using this are
    ///     encouraged to call `check_heap_size_limit` at the end of their evaluation and log a
    ///     warning in case they're approaching the limit so that proactive action can be taken.
    ///
    /// Despite those limitations, the intent is obviously that this is useful protection against
    /// the kinds of memory overruns that are likely from normal code patterns.
    pub fn set_max_heap_size(&mut self, heap_size: usize) -> anyhow::Result<()> {
        if heap_size == 0 {
            return Err(EvaluatorError::ZeroHeapSize.into());
        }
        if self.max_heap_size.is_some() {
            return Err(EvaluatorError::HeapSizeAlreadySet.into());
        }
        self.max_heap_size = Some(heap_size);
        Ok(())
    }

    /// Check if the heap size limit has been exceeded
    ///
    /// Returns `None` if no limit is set
    #[inline]
    pub fn check_heap_size_limit(&mut self) -> Option<ResourceCheckResult> {
        let limit = self.max_heap_size?;

        let current = self.heap().peak_allocated_bytes() + self.frozen_heap().allocated_bytes();

        if current > limit {
            Some(ResourceCheckResult::Exceeded(crate::Error::new_other(
                EvaluatorError::HeapLimitExceeded(limit),
            )))
        } else if current > (limit / 2) {
            Some(ResourceCheckResult::Warn {
                usage: current as u64,
                limit: limit as u64,
            })
        } else {
            Some(ResourceCheckResult::Ok)
        }
    }

    /// Set a limit on the tick count of this starlark evaluation.
    ///
    /// Evaluation will fail with an error after the limit is exceeded.
    ///
    /// Appropriate values for this parameter can be found by running representative evaluations and
    /// inspecting `get_total_tick_count` at the end.
    ///
    /// Putting aside that starlark-rust should in general not be considered secure against truly
    /// malicious code, this check in particular is best-effort and should absolutely not be treated
    /// as a way to guarantee bounded runtime. Use OS-level APIs in a subprocess if you want that.
    ///
    /// For the purpose of this check one "tick" is either one function call or one loop
    /// backedge. The primary upside of this choice is that it is deterministic, cheap to implement,
    /// and most importantly is *stable*, ie is unlikely to change unexpectedly from inocuous
    /// looking changes to either starlark code or the internals of starlark-rust.
    ///
    /// The tradeoff is that it is not very "fair" in any meaningful sense; some loop bodies are
    /// more expensive than others. The intent is that this is useful protection against the kinds
    /// of blowups in runtime that users are liable to write accidentally.
    ///
    /// Like for `set_max_heap_size`, you may wish to call `check_tick_count_limit` at the
    /// end of evaluations and log a warning if indicated to prevent surprises.
    pub fn set_max_tick_count(&mut self, tick_count: u64) -> anyhow::Result<()> {
        if tick_count == 0 {
            return Err(EvaluatorError::ZeroTickLimit.into());
        }
        if self.max_tick_count.is_some() {
            return Err(EvaluatorError::TickLimitAlreadySet.into());
        }
        self.max_tick_count = Some(tick_count);
        Ok(())
    }

    /// Check if the tick count limit has been exceeded.
    ///
    /// Returns `None` if no limit is set.
    #[inline]
    pub fn check_tick_count_limit(&self) -> Option<ResourceCheckResult> {
        let limit = self.max_tick_count?;
        let current = self.get_total_tick_count();

        if current > limit {
            Some(ResourceCheckResult::Exceeded(crate::Error::new_other(
                EvaluatorError::TickLimitExceeded(limit),
            )))
        } else if current > (limit / 2) {
            Some(ResourceCheckResult::Warn {
                usage: current,
                limit,
            })
        } else {
            Some(ResourceCheckResult::Ok)
        }
    }

    /// Get the total number of ticks executed in this evaluator.
    ///
    /// See `set_max_tick_count` for a bit more about this.
    #[inline]
    pub fn get_total_tick_count(&self) -> u64 {
        self.total_tick_count_at_last_infrequent_check + self.infrequent_instr_check_counter as u64
    }

    #[inline(always)]
    pub(crate) fn report_forward_progress(&mut self) -> crate::Result<()> {
        // BLAZE PATCH 0095: every call (Eval.java:671) and every loop iteration, of a `for`
        // statement (Eval.java:142) and of a comprehension (Eval.java:889), passes here.
        self.java_check_interrupt()?; // BLAZE PATCH 0095
        self.infrequent_instr_check_counter += 1;
        if self.infrequent_instr_check_counter >= INFREQUENT_INSTRUCTION_CHECK_PERIOD {
            #[cfg(rust_nightly)]
            std::hint::cold_path();
            self.run_infrequent_instr_checks()?;
            self.total_tick_count_at_last_infrequent_check +=
                self.infrequent_instr_check_counter as u64;
            self.infrequent_instr_check_counter = 0;
        };

        Ok(())
    }

    pub(crate) fn run_infrequent_instr_checks(&mut self) -> crate::Result<()> {
        if (self.is_cancelled)() {
            return Err(crate::Error::new_other(EvaluatorError::Cancelled));
        }
        if let Some(ResourceCheckResult::Exceeded(e)) = self.check_heap_size_limit() {
            return Err(e);
        }
        if let Some(ResourceCheckResult::Exceeded(e)) = self.check_tick_count_limit() {
            return Err(e);
        }
        Ok(())
    }
}

pub enum ResourceCheckResult {
    Ok,
    /// Returned if the actual usage is more than half the limit.
    Warn {
        usage: u64,
        limit: u64,
    },
    Exceeded(crate::Error),
}

pub(crate) trait EvaluationCallbacks {
    fn before_instr(
        &mut self,
        _eval: &mut Evaluator,
        _ip: BcPtrAddr,
        _opcode: BcOpcode,
    ) -> crate::Result<()>;
}

pub(crate) struct EvalCallbacksDisabled;

impl EvaluationCallbacks for EvalCallbacksDisabled {
    #[inline(always)]
    fn before_instr(
        &mut self,
        _eval: &mut Evaluator,
        _ip: BcPtrAddr,
        _opcode: BcOpcode,
    ) -> crate::Result<()> {
        Ok(())
    }
}

pub(crate) enum EvalCallbacksMode {
    BcProfile,
    BeforeStmt,
}

pub(crate) struct EvalCallbacksEnabled<'a> {
    pub(crate) mode: EvalCallbacksMode,
    pub(crate) stmt_locs: &'a BcStatementLocations,
    pub(crate) bc_start_ptr: BcPtrAddr<'a>,
}

impl<'a> EvalCallbacksEnabled<'a> {
    fn before_stmt(&mut self, eval: &mut Evaluator, ip: BcPtrAddr) -> crate::Result<()> {
        let offset = ip.offset_from(self.bc_start_ptr);
        if let Some((loc, continued)) = self.stmt_locs.stmt_at(offset) {
            before_stmt(loc.span, continued, eval)?;
        }
        Ok(())
    }
}

impl<'a> EvaluationCallbacks for EvalCallbacksEnabled<'a> {
    #[inline(always)]
    fn before_instr(
        &mut self,
        eval: &mut Evaluator,
        ip: BcPtrAddr,
        opcode: BcOpcode,
    ) -> crate::Result<()> {
        match self.mode {
            EvalCallbacksMode::BcProfile => {
                eval.eval_instrumentation.bc_profile.before_instr(opcode);
                Ok(())
            }
            EvalCallbacksMode::BeforeStmt => self.before_stmt(eval, ip),
        }
    }
}

// This function should be called before every meaningful statement (continued==false), and after a call that returns into a previously entered statement (continued==true).
// The purposes are GC, profiling and debugging.
//
// This function is called only if `before_stmt` is set before compilation start.
pub(crate) fn before_stmt(
    span: FrameSpan,
    continued: bool,
    eval: &mut Evaluator,
) -> crate::Result<()> {
    assert!(
        eval.eval_instrumentation.before_stmt.enabled(),
        "this code should only be called if `before_stmt` is set"
    );
    // BLAZE PATCH 0091: Java's `Eval.exec`, with a debugger: `fr.setLocation(st.getStartLocation())`
    // before each statement (Eval.java:289), a location with no text of its own.
    if !continued && eval.java_statement_marks() { // BLAZE PATCH 0091
        let start = span.span.span().begin(); // BLAZE PATCH 0091
        eval.java_statement_loc = Some(crate::eval::runtime::frozen_file_span::FrozenFileSpan::new( // BLAZE PATCH 0091
            span.span.file(), // BLAZE PATCH 0091
            crate::codemap::Span::new(start, start), // BLAZE PATCH 0091
        )); // BLAZE PATCH 0091
        eval.java_frame_call = None; // BLAZE PATCH 0091
    } // BLAZE PATCH 0091
    let mut fs = eval.eval_instrumentation.change(|eval_instrumentation| {
        mem::take(&mut eval_instrumentation.before_stmt.before_stmt)
    });
    let mut result = Ok(());
    for f in &mut fs {
        if result.is_ok() {
            result = f.call(span.span.file_span_ref(), continued, eval);
        }
    }
    let added = eval.eval_instrumentation.change(|eval_instrumentation| {
        mem::replace(&mut eval_instrumentation.before_stmt.before_stmt, fs)
    });
    assert!(
        added.is_empty(),
        "`before_stmt` cannot be modified during evaluation"
    );
    result
}

#[cfg(test)]
mod tests {
    use crate::environment::Globals;
    use crate::environment::Module;
    use crate::eval::Evaluator;
    use crate::syntax::AstModule;
    use crate::syntax::Dialect;

    #[test]
    fn test_heap_memory_limit() -> crate::Result<()> {
        // Test that the heap memory limit is enforced during evaluation
        let globals = Globals::standard();
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            // Set a low heap limit (1000 bytes)
            eval.set_max_heap_size(10000).unwrap();

            let ast = AstModule::parse(
                "test.bzl",
                // Small program that shouldn't exceed the limit
                "x = 1 + 1".to_owned(),
                &Dialect::Standard,
            )
            .unwrap();
            // This should succeed
            eval.eval_module(ast, &globals).unwrap();

            let ast = AstModule::parse(
                "test.bzl",
                // Allocate many strings to exceed heap limit
                "def allocate():\n    x = [str(i) * 100 for i in range(10000)]\nallocate()"
                    .to_owned(),
                &Dialect::Standard,
            )
            .unwrap();
            let err = eval.eval_module(ast, &globals);

            let expected = "Heap memory limit";
            let err_msg = format!("{err:#?}");
            if !err_msg.contains(expected) {
                panic!("Error:\n{err:#?}\nExpected:\n{expected:?}")
            }

            Ok(())
        })
    }

    #[test]
    fn test_tick_count_limit() -> crate::Result<()> {
        // Test that the tick count limit is enforced during evaluation
        let globals = Globals::standard();
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            // Set a low tick limit (10000 ticks)
            eval.set_max_tick_count(10000).unwrap();

            let ast = AstModule::parse(
                "test.bzl",
                // Small program that shouldn't exceed the limit
                "x = 1 + 1".to_owned(),
                &Dialect::Standard,
            )
            .unwrap();
            // This should succeed
            eval.eval_module(ast, &globals).unwrap();

            let ast = AstModule::parse(
                "test.bzl",
                // Loop many times to exceed tick limit
                "def loop():\n    for i in range(1000000):\n        pass\nloop()".to_owned(),
                &Dialect::Standard,
            )
            .unwrap();
            let err = eval.eval_module(ast, &globals);

            let expected = "ticks has been exceeded";
            let err_msg = format!("{err:#?}");
            if !err_msg.contains(expected) {
                panic!("Error:\n{err:#?}\nExpected:\n{expected:?}")
            }

            Ok(())
        })
    }
}

// BLAZE PATCH 0064: the `extra` of the evaluator that is evaluating on this thread, for code that
// has no evaluator at hand (a value's `collect_str`): Java's `Starlark.str(x, semantics)` reads
// the semantics of the thread that converts. Set by `eval_module` and `eval_function` for the
// duration of the call, restored when it returns or unwinds (evaluations nest).
type ExtraPtr = *const (dyn AnyLifetime<'static> + 'static); // BLAZE PATCH 0064

thread_local! {
    static CURRENT_EXTRA: std::cell::Cell<Option<ExtraPtr>> = const { std::cell::Cell::new(None) }; // BLAZE PATCH 0064
}

/// BLAZE PATCH 0064: restores the previous current `extra` when dropped.
pub(crate) struct CurrentExtraGuard(Option<ExtraPtr>);

impl Drop for CurrentExtraGuard {
    fn drop(&mut self) {
        CURRENT_EXTRA.with(|c| c.set(self.0)); // BLAZE PATCH 0064
    }
}

/// BLAZE PATCH 0064: makes `extra` (an evaluator's `extra` with its lifetimes erased) the current
/// `extra` until the guard is dropped.
///
/// # Safety
///
/// The referent must stay alive and unmoved while the guard is alive; `with_current_extra` reads
/// it back only as a shared reference that cannot leave its callback.
pub(crate) unsafe fn enter_current_extra(extra: Option<ExtraPtr>) -> CurrentExtraGuard {
    CurrentExtraGuard(CURRENT_EXTRA.with(|c| c.replace(extra)))
}

/// BLAZE PATCH 0064: an `extra` reference as the pointer [`enter_current_extra`] stores.
pub(crate) type CurrentExtraPtr = Option<ExtraPtr>;

/// BLAZE PATCH 0095: a thread's interrupt status as the embedder gives it: the flag that
/// `Thread.interrupt()` sets (read with one atomic load, as Java's volatile read) and
/// `Thread.interrupted()` (returns the status and clears it).
#[derive(Clone)] // BLAZE PATCH 0095
pub struct JavaThreadInterrupt { // BLAZE PATCH 0095
    /// The flag `Thread.interrupt()` sets.
    pub flag: std::sync::Arc<std::sync::atomic::AtomicBool>, // BLAZE PATCH 0095
    /// `Thread.interrupted()` of the thread.
    pub interrupted: fn() -> bool, // BLAZE PATCH 0095
} // BLAZE PATCH 0095

/// BLAZE PATCH 0095: the embedder's source of the calling thread's interrupt status.
pub type JavaThreadInterruptSource = fn() -> Option<JavaThreadInterrupt>; // BLAZE PATCH 0095

static JAVA_THREAD_INTERRUPT: std::sync::RwLock<Option<JavaThreadInterruptSource>> = // BLAZE PATCH 0095
    std::sync::RwLock::new(None); // BLAZE PATCH 0095

/// BLAZE PATCH 0095: installs the embedder's source of thread interrupt status. Each evaluator
/// takes the status of the thread that makes it; without a source nothing is checked.
pub fn register_java_thread_interrupt(source: JavaThreadInterruptSource) { // BLAZE PATCH 0095
    *JAVA_THREAD_INTERRUPT.write().unwrap() = Some(source); // BLAZE PATCH 0095
} // BLAZE PATCH 0095

fn java_thread_interrupt_of_this_thread() -> Option<JavaThreadInterrupt> { // BLAZE PATCH 0095
    let source = (*JAVA_THREAD_INTERRUPT.read().unwrap())?; // BLAZE PATCH 0095
    source() // BLAZE PATCH 0095
} // BLAZE PATCH 0095

impl<'v, 'a, 'e> Evaluator<'v, 'a, 'e> { // BLAZE PATCH 0095
    /// BLAZE PATCH 0095: Java `StarlarkThread.checkInterrupt` (`if (interruptible &&
    /// Thread.interrupted()) throw new InterruptedException()`): the error unwinds the whole
    /// evaluation, as Java's `InterruptedException` does (`Evaluation cancelled`, which the
    /// embedder reads as an interrupt). Java's `ignoreThreadInterrupts` has no caller in Bazel.
    // Java: net/starlark/java/eval/StarlarkThread.java:120 StarlarkThread.checkInterrupt
    #[inline(always)] // BLAZE PATCH 0095
    pub(crate) fn java_check_interrupt(&self) -> crate::Result<()> { // BLAZE PATCH 0095
        match &self.java_thread_interrupt { // BLAZE PATCH 0095
            Some(i) if i.flag.load(std::sync::atomic::Ordering::Relaxed) => { // BLAZE PATCH 0095
                Self::java_interrupted(i) // BLAZE PATCH 0095
            } // BLAZE PATCH 0095
            _ => Ok(()), // BLAZE PATCH 0095
        } // BLAZE PATCH 0095
    } // BLAZE PATCH 0095

    #[cold] // BLAZE PATCH 0095
    #[inline(never)] // BLAZE PATCH 0095
    fn java_interrupted(i: &JavaThreadInterrupt) -> crate::Result<()> { // BLAZE PATCH 0095
        if (i.interrupted)() { // BLAZE PATCH 0095
            return Err(crate::Error::new_other(EvaluatorError::Cancelled)); // BLAZE PATCH 0095
        } // BLAZE PATCH 0095
        Ok(()) // BLAZE PATCH 0095
    } // BLAZE PATCH 0095
} // BLAZE PATCH 0095

/// BLAZE PATCH 0064: calls `f` with the `extra` of the evaluation running on this thread
/// (`None` outside an evaluation, or when the evaluator has none).
pub fn with_current_extra<R>(f: impl FnOnce(Option<&dyn AnyLifetime<'static>>) -> R) -> R {
    let ptr = CURRENT_EXTRA.with(|c| c.get());
    // SAFETY: see `enter_current_extra`; the pointer is set only while its referent is borrowed
    // by a running evaluation on this thread, and the reference cannot leave `f`.
    let extra = ptr.map(|p| unsafe { &*p });
    f(extra)
}
