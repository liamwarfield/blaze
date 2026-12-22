//! `wasm_module` and `wasm_exec_result`: WebAssembly modules loaded by
//! `repository_ctx.load_wasm()` and executed by `repository_ctx.execute_wasm()`.
//!
//! Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java and
//! StarlarkWasmExecutionResult.java.
//!
//! PORT: Bazel runs WebAssembly with Chicory, an interpreter in pure Java; Blaze uses the `wasmi`
//! crate, an interpreter in pure Rust, in the same role (ruling of 2026-11-26 in
//! docs/decisions.md). The messages of the engine's own errors (a module that does not parse, a
//! trap) are wasmi's, not Chicory's; everything around the engine follows the Java.

use std::fmt;
use std::hash::Hash;
use std::sync::Arc;
use std::time::{Duration, Instant};

use allocative::Allocative;
use blaze_starlark::structs::DeeplyImmutable;
use blaze_util::string_encoding::latin1_decode;
use starlark::any::ProvidesStaticType;
use starlark::coerce::Coerce;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::starlark_complex_value;
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::{
    Demand, Freeze, FreezeResult, Freezer, FrozenValue, NoSerialize, StarlarkValue, Trace, Value,
    ValueLifetimeless, ValueLike, starlark_value,
};
use starlark_map::StarlarkHasher;

use blaze_util::profiler::{Profiler, ProfilerTask};

use super::base_external_context::eval_error;
use super::path::StarlarkPath;

/// `PAGE_SIZE` of a WebAssembly memory (64 KiB).
// Java (Chicory): com/dylibso/chicory/runtime/Memory.java Memory.PAGE_SIZE
const PAGE_SIZE: i64 = 65536;
/// `MAX_PAGES` of a 32-bit WebAssembly memory (4 GiB).
// Java (Chicory): com/dylibso/chicory/runtime/Memory.java Memory.RUNTIME_MAX_PAGES
const MAX_PAGES: i64 = 65536;

/// The fuel given to a call between two checks of the timeout.
// PORT: Java runs the call on a thread of its own and stops waiting after the timeout
// (`ExecutorService.invokeAny`); wasmi's fuel lets the calling thread check the elapsed time.
const FUEL_SLICE: u64 = 1_000_000;

/// The result of executing a WebAssembly function with `repository_ctx.execute_wasm()`. It
/// contains the function's return value and output buffer.
///
/// If execution failed before the function returned then the return code will be negative and
/// the `error_message` field will be set.
// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmExecutionResult.java:37 StarlarkWasmExecutionResult
#[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct StarlarkWasmExecutionResult {
    return_code: i64,
    output: String,
    error_message: String,
}

starlark_simple_value!(StarlarkWasmExecutionResult);

impl StarlarkWasmExecutionResult {
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmExecutionResult.java:48 StarlarkWasmExecutionResult.newOk
    pub fn new_ok(return_code: i64, output: String) -> Self {
        StarlarkWasmExecutionResult {
            return_code,
            output,
            error_message: String::new(),
        }
    }

    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmExecutionResult.java:52 StarlarkWasmExecutionResult.newErr
    pub fn new_err(error_message: String) -> Self {
        StarlarkWasmExecutionResult {
            return_code: -1,
            output: String::new(),
            error_message,
        }
    }
}

impl fmt::Display for StarlarkWasmExecutionResult {
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmExecutionResult.java:62 StarlarkWasmExecutionResult.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<wasm_exec_result return_code={} output={} error_message={}>",
            self.return_code,
            repr_str(&self.output),
            repr_str(&self.error_message)
        )
    }
}

/// `Printer.repr` of a string.
fn repr_str(s: &str) -> String {
    starlark::values::Heap::temp(|heap| heap.alloc_str(s).to_value().to_repr())
}

#[starlark_value(type = "wasm_exec_result")]
impl<'v> StarlarkValue<'v> for StarlarkWasmExecutionResult {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic =
            MethodsStatic::new("wasm_exec_result", wasm_exec_result_methods);
        Some(RES.methods())
    }

    // Java: isImmutable() is true, so the object is hashable (by identity, Object.hashCode).
    fn write_hash(&self, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        (self as *const Self as usize).hash(hasher);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmExecutionResult.java:57 StarlarkWasmExecutionResult.isImmutable
    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        demand.provide_value(DeeplyImmutable);
    }
}

#[starlark_module]
fn wasm_exec_result_methods(builder: &mut MethodsBuilder) {
    /// The return value of the WebAssembly function, or a negative value if execution was
    /// terminated before the function returned.
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmExecutionResult.java:80 StarlarkWasmExecutionResult.getReturnCode
    #[starlark(attribute)]
    fn return_code(this: &StarlarkWasmExecutionResult) -> starlark::Result<i64> {
        Ok(this.return_code)
    }

    /// The content of the output buffer returned by the WebAssembly function.
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmExecutionResult.java:88 StarlarkWasmExecutionResult.getOutput
    #[starlark(attribute)]
    fn output(this: &StarlarkWasmExecutionResult) -> starlark::Result<String> {
        Ok(this.output.clone())
    }

    /// Contains an error message if execution failed before the function returned.
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmExecutionResult.java:96 StarlarkWasmExecutionResult.getErrorMessage
    #[starlark(attribute)]
    fn error_message(this: &StarlarkWasmExecutionResult) -> starlark::Result<String> {
        Ok(this.error_message.clone())
    }
}

/// The parsed module and what `load_wasm` validated about it.
struct WasmModuleData {
    path: StarlarkPath,
    engine: wasmi::Engine,
    /// The module as loaded. Each execution compiles it with its memory 0 given the limits of
    /// that execution (Java: `Instance.builder(wasmModule).withMemoryLimits(memLimits)`).
    module_content: Vec<u8>,
    alloc_fn_name: String,
    /// `Printer.repr(origPath)`, for `repr`.
    orig_path_repr: String,
    has_initialize_fn: bool,
    /// `wasmModule.memorySection()`: the number of memories the module defines and the initial
    /// pages of the first one.
    memory_section: Option<(u32, u64)>,
    /// The offset in the module and the name of the module's first SIMD instruction (see
    /// [`first_simd_instruction`]).
    first_simd_instruction: Option<(usize, String)>,
}

/// A WebAssembly module loaded by `repository_ctx.load_wasm()`.
// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:51 StarlarkWasmModule
#[derive(Trace, ProvidesStaticType, NoSerialize, Allocative)]
#[repr(C)]
pub struct StarlarkWasmModuleGen<V: ValueLifetimeless> {
    /// `origPath`: the `path` argument as given (a string, `Label` or `path`).
    orig_path: V,
    #[trace(unsafe_ignore)]
    #[allocative(skip)]
    data: Arc<WasmModuleData>,
}

starlark_complex_value!(pub StarlarkWasmModule);

// SAFETY: `repr(C)`, and `FrozenValue`/`Value` have the same layout.
unsafe impl<'v> Coerce<StarlarkWasmModuleGen<Value<'v>>> for StarlarkWasmModuleGen<FrozenValue> {}

impl<'v> Freeze for StarlarkWasmModule<'v> {
    type Frozen = FrozenStarlarkWasmModule;
    fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenStarlarkWasmModule> {
        Ok(StarlarkWasmModuleGen {
            orig_path: self.orig_path.freeze(freezer)?,
            data: self.data,
        })
    }
}

impl<V: ValueLifetimeless> fmt::Debug for StarlarkWasmModuleGen<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

impl<V: ValueLifetimeless> fmt::Display for StarlarkWasmModuleGen<V> {
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:98 StarlarkWasmModule.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<wasm_module path={} allocate_fn={}>",
            self.data.orig_path_repr,
            repr_str(&self.data.alloc_fn_name)
        )
    }
}

#[starlark_value(type = "wasm_module")]
impl<'v, V: ValueLike<'v>> StarlarkValue<'v> for StarlarkWasmModuleGen<V>
where
    Self: ProvidesStaticType<'v>,
{
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("wasm_module", wasm_module_methods);
        Some(RES.methods())
    }

    // Java: isImmutable() is true, so the object is hashable (by identity, Object.hashCode).
    fn write_hash(&self, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        (Arc::as_ptr(&self.data) as usize).hash(hasher);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:93 StarlarkWasmModule.isImmutable
    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        demand.provide_value(DeeplyImmutable);
    }
}

#[starlark_module]
fn wasm_module_methods(builder: &mut MethodsBuilder) {
    /// The path this WebAssembly module was loaded from.
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:114 StarlarkWasmModule.getOrigPath
    #[starlark(attribute)]
    fn path<'v>(this: Value<'v>) -> starlark::Result<Value<'v>> {
        Ok(wasm_module_of(this)
            .expect("the receiver is a wasm_module")
            .orig_path)
    }
}

/// The [`StarlarkWasmModule`] of a value, frozen or not.
pub fn wasm_module_of<'v>(value: Value<'v>) -> Option<StarlarkWasmModuleView<'v>> {
    if let Some(m) = value.downcast_ref::<StarlarkWasmModule<'v>>() {
        return Some(StarlarkWasmModuleView {
            orig_path: m.orig_path,
            data: m.data.clone(),
        });
    }
    value
        .downcast_ref::<FrozenStarlarkWasmModule>()
        .map(|m| StarlarkWasmModuleView {
            orig_path: m.orig_path.to_value(),
            data: m.data.clone(),
        })
}

/// A loaded module as the context methods use it.
pub struct StarlarkWasmModuleView<'v> {
    orig_path: Value<'v>,
    data: Arc<WasmModuleData>,
}

impl<'v> StarlarkWasmModuleView<'v> {
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:106 StarlarkWasmModule.getPath
    pub fn get_path(&self) -> &StarlarkPath {
        &self.data.path
    }

    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:118 StarlarkWasmModule.execute
    pub fn execute(
        &self,
        exec_fn_name: &str,
        input: &[u8],
        timeout_millis: i64,
        mem_limit_bytes: i64,
    ) -> Result<StarlarkWasmExecutionResult, ExecuteError> {
        execute(
            &self.data,
            exec_fn_name,
            input,
            timeout_millis,
            mem_limit_bytes,
        )
    }
}

/// How [`StarlarkWasmModuleView::execute`] fails: Java's `EvalException` or
/// `InterruptedException`.
pub enum ExecuteError {
    Eval(starlark::Error),
    Interrupted,
}

impl From<starlark::Error> for ExecuteError {
    fn from(e: starlark::Error) -> Self {
        ExecuteError::Eval(e)
    }
}

/// `new StarlarkWasmModule(path, origPath, moduleContent, allocFnName)`.
// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:58 StarlarkWasmModule.<init>
pub fn new_wasm_module<'v>(
    heap: starlark::values::Heap<'v>,
    path: StarlarkPath,
    orig_path: Value<'v>,
    module_content: &[u8],
    alloc_fn_name: &str,
) -> starlark::Result<Value<'v>> {
    let prof = Profiler::instance();
    let _c1 = prof.profile_with(ProfilerTask::WASM_LOAD, || format!("load {path}"));
    let mut config = wasmi::Config::default();
    config.consume_fuel(true);
    let engine = wasmi::Engine::new(&config);
    let (memory_section, original_module) = {
        let _c2 = prof.profile(ProfilerTask::WASM_LOAD, "parse");
        // Java: throw new EvalException(e) (the ChicoryException's message). Chicory reads the
        // header itself; wasmi's own messages for the rest of the module are wasmi's.
        check_header(module_content).map_err(eval_error)?;
        let memory_section = memory_section(module_content);
        // The checks of the module's own exports read the module as given.
        let original_module = match wasmi::Module::new(&engine, module_content) {
            Ok(m) => m,
            Err(e) => return Err(eval_error(e)),
        };
        (memory_section, original_module)
    };
    let first_simd_instruction = first_simd_instruction(module_content);
    validate_module(&original_module, alloc_fn_name)?;
    let has_initialize_fn = has_initialize_fn(&original_module);
    Ok(heap.alloc(StarlarkWasmModuleGen {
        orig_path,
        data: Arc::new(WasmModuleData {
            path,
            engine,
            module_content: module_content.to_vec(),
            alloc_fn_name: alloc_fn_name.to_owned(),
            orig_path_repr: orig_path.to_repr(),
            has_initialize_fn,
            memory_section,
            first_simd_instruction,
        }),
    }))
}

/// The first SIMD instruction (an operator with the prefix byte 0xfd) of the module's function
/// bodies: its offset in the module and wasmparser's name for it. `wasm` is a module wasmi
/// has read.
///
/// Chicory loads and runs a module with v128 values: a v128 local takes two slots of `apply`'s
/// long array and a v128 result two of the results (see [`apply`]). Its interpreter has no SIMD
/// instructions: executing one fails the call with "Machine doesn't recognize Instruction
/// AnnotatedInstruction{instruction=0x<offset in the module>: <opcode> ...}" (oracle,
/// ~/.cache/blaze/work/server-5/wasm-oracle.txt, cases c and c2; the other cases there run).
///
/// PORT: wasmi runs SIMD instructions, and gives no hook before an instruction runs, so `run`
/// fails before the instantiation of a module that has one anywhere in its code (see
/// [`simd_unsupported`]). This fails earlier than Chicory for a SIMD instruction that the
/// call would not reach, and the message differs from Chicory's text (wasmparser's operator
/// name, no operands, depth or labels). A v128.const in a constant expression (a global's
/// initializer) is not looked at; wasmi evaluates it. docs/not-ported.md, deviations.
fn first_simd_instruction(wasm: &[u8]) -> Option<(usize, String)> {
    const READ: &str = "a module wasmi has read is read by wasmparser";
    let mut parser = wasmparser::Parser::new(0);
    parser.set_features(wasmparser::WasmFeatures::all());
    for payload in parser.parse_all(wasm) {
        let wasmparser::Payload::CodeSectionEntry(body) = payload.expect(READ) else {
            continue;
        };
        let mut operators = body.get_operators_reader().expect(READ);
        while !operators.eof() {
            let offset = operators.original_position();
            let operator = operators.read().expect(READ);
            if wasm.get(offset) == Some(&0xfd) {
                // The variant name of the operator's Debug form ("V128Const { value: .. }").
                let name = format!("{operator:?}");
                let end = name.find([' ', '{', '(']).unwrap_or(name.len());
                return Some((offset, name[..end].to_owned()));
            }
        }
    }
    None
}

/// How a call of a module with a SIMD instruction fails (see [`first_simd_instruction`]).
fn simd_unsupported(offset: usize, name: &str) -> RunOutcome {
    RunOutcome::Failed(RunError(format!(
        "Machine doesn't recognize Instruction 0x{offset:08x}: {name}"
    )))
}

/// The magic and version checks of Chicory's parser, with its messages: a `MalformedException`
/// thrown while parsing is rethrown with the prefix "section size mismatch, unexpected end of
/// section or function, ".
// Java (Chicory): com/dylibso/chicory/wasm/Parser.java Parser.parse
// Java (Chicory): com/dylibso/chicory/wasm/Encoding.java Encoding.readBytes
fn check_header(content: &[u8]) -> Result<(), String> {
    const MAGIC_BYTES: [u8; 4] = [0x00, 0x61, 0x73, 0x6d];
    const VERSION_BYTES: [u8; 4] = [0x01, 0x00, 0x00, 0x00];
    let malformed =
        |m: String| format!("section size mismatch, unexpected end of section or function, {m}");
    // Arrays.toString(byte[]): signed bytes.
    let bytes = |b: &[u8]| {
        let v: Vec<String> = b.iter().map(|x| (*x as i8).to_string()).collect();
        format!("[{}]", v.join(", "))
    };
    let Some(magic) = content.get(..4) else {
        return Err(malformed("length out of bounds".to_owned()));
    };
    if magic != MAGIC_BYTES {
        return Err(malformed(format!(
            "magic header not detected, found: {} expected: {}",
            bytes(magic),
            bytes(&MAGIC_BYTES)
        )));
    }
    let Some(version) = content.get(4..8) else {
        return Err(malformed("length out of bounds".to_owned()));
    };
    if version != VERSION_BYTES {
        return Err(malformed(format!(
            "unknown binary version, found: {} expected: {}",
            bytes(version),
            bytes(&VERSION_BYTES)
        )));
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:81 StarlarkWasmModule.hasInitializeFn
fn has_initialize_fn(wasm_module: &wasmi::Module) -> bool {
    wasm_module
        .exports()
        .any(|export| export.name() == "_initialize")
}

// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:231 StarlarkWasmModule.validateModule
fn validate_module(wasm_module: &wasmi::Module, alloc_fn_name: &str) -> starlark::Result<()> {
    if wasm_module
        .exports()
        .any(|export| export.name() == alloc_fn_name)
    {
        // TODO: #26092 - Validate exported type is a function and has the expected signature?
        return Ok(());
    }
    Err(eval_error(format!(
        "WebAssembly module doesn't contain an export named \"{alloc_fn_name}\""
    )))
}

/// `MemoryLimits(initialPages, maximumPages)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MemoryLimits {
    initial_pages: i64,
    maximum_pages: i64,
}

// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:245 StarlarkWasmModule.getMemLimits
fn get_mem_limits(data: &WasmModuleData, mem_limit_bytes: i64) -> starlark::Result<MemoryLimits> {
    let mut initial_pages: i64 = 1;
    let mem_limit_pages = get_mem_limit_pages(mem_limit_bytes);

    if let Some((memory_count, first_initial_pages)) = data.memory_section {
        if memory_count > 1 {
            // TODO: #26092 - Figure out what memory limits mean when applied to a WebAssembly
            // module with multiple memories.
            return Err(eval_error(
                "WebAssembly modules with multiple memories not yet supported",
            ));
        }
        if memory_count != 0 && first_initial_pages as i64 > initial_pages {
            initial_pages = first_initial_pages as i64;
        }
    }
    if initial_pages > mem_limit_pages {
        // TODO: #26092 - Should probably throw an exception. The execution will likely fail
        // anyway, and throwing an exception from this point would provide more relevant details.
        initial_pages = mem_limit_pages;
    }
    Ok(MemoryLimits {
        initial_pages,
        maximum_pages: mem_limit_pages,
    })
}

// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:273 StarlarkWasmModule.getMemLimitPages
fn get_mem_limit_pages(mem_limit_bytes: i64) -> i64 {
    if mem_limit_bytes == 0 {
        return 1;
    }
    // Math.ceilDiv(memLimitBytes, PAGE_SIZE)
    let pages = mem_limit_bytes.div_euclid(PAGE_SIZE)
        + if mem_limit_bytes.rem_euclid(PAGE_SIZE) != 0 {
            1
        } else {
            0
        };
    MAX_PAGES.min(pages)
}

/// Why `run` failed: Java's `ExecutionException` cause (`e.getCause().getMessage()`).
struct RunError(String);

impl From<wasmi::Error> for RunError {
    fn from(e: wasmi::Error) -> Self {
        RunError(e.to_string())
    }
}

// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:118 StarlarkWasmModule.execute
fn execute(
    data: &WasmModuleData,
    exec_fn_name: &str,
    input: &[u8],
    timeout_millis: i64,
    mem_limit_bytes: i64,
) -> Result<StarlarkWasmExecutionResult, ExecuteError> {
    let _c = Profiler::instance().profile_with(ProfilerTask::WASM_EXEC, || {
        format!("execute {exec_fn_name}")
    });
    let mem_limits = get_mem_limits(data, mem_limit_bytes)?;
    // Perform initialization and execution so it can be stopped in case of timeout.
    // `executor.invokeAny(tasks, timeout.toMillis(), MILLISECONDS)` with a timeout of zero or
    // less waits for nothing and throws TimeoutException.
    if timeout_millis <= 0 {
        return Ok(StarlarkWasmExecutionResult::new_err(format!(
            "Error executing {exec_fn_name}: timed out"
        )));
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_millis as u64);
    let err_message = match run(data, exec_fn_name, input, mem_limits, deadline) {
        Ok(result) => return Ok(result),
        Err(RunOutcome::TimedOut) => format!("Error executing {exec_fn_name}: timed out"),
        // invokeAny throws InterruptedException.
        Err(RunOutcome::Interrupted) => return Err(ExecuteError::Interrupted),
        Err(RunOutcome::Failed(RunError(message))) => {
            format!("Error executing {exec_fn_name}: {message}")
        }
    };
    Ok(StarlarkWasmExecutionResult::new_err(err_message))
}

enum RunOutcome {
    TimedOut,
    /// The command was interrupted while the call ran (Java: `invokeAny` throws
    /// `InterruptedException`).
    Interrupted,
    Failed(RunError),
}

impl From<RunError> for RunOutcome {
    fn from(e: RunError) -> Self {
        RunOutcome::Failed(e)
    }
}

impl From<wasmi::Error> for RunOutcome {
    fn from(e: wasmi::Error) -> Self {
        RunOutcome::Failed(e.into())
    }
}

/// The store data (none: the memory limits are in the compiled module, see
/// [`with_memory_limits`]).
type StoreData = ();

// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:144 StarlarkWasmModule.run
fn run(
    data: &WasmModuleData,
    exec_fn_name: &str,
    input: &[u8],
    mem_limits: MemoryLimits,
    deadline: Instant,
) -> Result<StarlarkWasmExecutionResult, RunOutcome> {
    if let Some((offset, name)) = &data.first_simd_instruction {
        return Err(simd_unsupported(*offset, name));
    }
    // Chicory builds memory 0 with `MemoryLimits(initialPages, maximumPages)` in place of the
    // module's own limits; the module is compiled with those limits. `instance.memory()` of
    // Chicory is the module's memory 0, exported or not; wasmi reaches a memory by its export
    // name, so the compiled module exports memory 0 as well, under a name no module can have
    // (see `with_memory_export`).
    let compiled_content =
        with_memory_limits(&with_memory_export(&data.module_content), mem_limits);
    let wasm_module =
        wasmi::Module::new(&data.engine, &compiled_content[..]).map_err(RunError::from)?;
    let mut store = wasmi::Store::new(&data.engine, ());
    store.set_fuel(FUEL_SLICE)?;
    // Disable calling `_start()`, which is the entry point for WASI-style command modules
    // (Chicory's `withStart(false)`; wasmi never calls it).
    let linker = wasmi::Linker::<StoreData>::new(&data.engine);
    let instance = linker
        .instantiate_and_start(&mut store, &wasm_module)
        .map_err(RunError::from)?;
    // If `_initialize()` is present then call it to perform early setup.
    //
    // Note: The WebAssembly spec describes a "start function", named in a "start section", that
    // is to be called as part of module initialization. Actual implementations such as LLVM have
    // instead used the start function as the equivalent of a native binary's entry point, and
    // expect (or emit) a function named `_initialize` to be used for early initialization.
    if data.has_initialize_fn {
        let _c = Profiler::instance().profile(ProfilerTask::WASM_EXEC, "initialize");
        let initialize = export(&instance, &store, "_initialize")?;
        apply(&mut store, &initialize, &[], deadline)?;
    }

    // instance.memory(): the module's memory 0 (null without one).
    let memory = instance.get_memory(&store, MEMORY_0_EXPORT);
    // Chicory's `instance.export(name)` throws for a missing export or one that is not a
    // function, so the null checks after it (and their "doesn't export" messages) are not
    // reached.
    let alloc_fn = export(&instance, &store, &data.alloc_fn_name)?;
    // TODO: #26092 - Validate execFn has the expected signature?
    let exec_fn = export(&instance, &store, exec_fn_name)?;

    let input_len =
        i32::try_from(input.len()).map_err(|_| RunError("integer overflow".to_owned()))?;
    let input_ptr = alloc(
        &mut store,
        &data.alloc_fn_name,
        &alloc_fn,
        input_len,
        1,
        deadline,
    )?;
    let memory = {
        let _c = Profiler::instance().profile(ProfilerTask::WASM_EXEC, "copy input");
        // memory.write(inputPtr, input) on a null memory, inside the "copy input" span: the
        // NullPointerException's (helpful) message.
        let Some(memory) = memory else {
            return Err(RunError(
                "Cannot invoke \"com.dylibso.chicory.runtime.Memory.write(int, byte[])\" because \
                 \"memory\" is null"
                    .to_owned(),
            )
            .into());
        };
        memory
            .write(&mut store, input_ptr as u32 as usize, input)
            .map_err(|e| RunError(e.to_string()))?;
        memory
    };

    // struct { output_ptr_ptr: **u8, output_len_ptr: *u32 }
    let params_ptr = alloc(&mut store, &data.alloc_fn_name, &alloc_fn, 8, 4, deadline)?;
    let output_ptr_ptr = params_ptr;
    let output_len_ptr = params_ptr.wrapping_add(4);
    write_i32(&mut store, &memory, output_ptr_ptr, 0)?;
    write_i32(&mut store, &memory, output_len_ptr, 0)?;

    let exec_result = {
        let _c = Profiler::instance().profile(ProfilerTask::WASM_EXEC, "execute");
        apply(
            &mut store,
            &exec_fn,
            &[
                input_ptr as i64,
                input_len as i64,
                output_ptr_ptr as i64,
                output_len_ptr as i64,
            ],
            deadline,
        )?
    };

    // TODO: #26092 - Not 100% sure this check is necessary, but the ambiguity between
    // signed/unsigned in Java vs WebAssembly makes me nervous.
    //
    // Might be unnecessary if the function signature is verified before execution?
    // `execResult[0]` of a function without results (Chicory returns null).
    let Some(&first) = exec_result.as_ref().and_then(|r| r.first()) else {
        return Err(RunError(
            "Cannot load from long array because \"execResult\" is null".to_owned(),
        )
        .into());
    };
    let mut return_code: i64 = first;
    if !(0..=0xFFFF_FFFF).contains(&return_code) {
        return_code = 0xFFFF_FFFF;
    }
    let output_ptr = read_i32(&store, &memory, output_ptr_ptr)?;
    let output_len = read_i32(&store, &memory, output_len_ptr)?;

    let mut output = String::new();
    if output_len > 0 {
        let _c = Profiler::instance().profile(ProfilerTask::WASM_EXEC, "copy output");
        let mut output_bytes = vec![0u8; output_len as usize];
        memory
            .read(&store, output_ptr as u32 as usize, &mut output_bytes)
            .map_err(|e| RunError(e.to_string()))?;
        // new String(outputBytes, ISO_8859_1)
        output = latin1_decode(&output_bytes).into_owned();
    }
    Ok(StarlarkWasmExecutionResult::new_ok(return_code, output))
}

/// `instance.export(name)`: the exported function, or Chicory's error for a missing export
/// or one of another kind.
// Java (Chicory): com/dylibso/chicory/runtime/Instance.java Instance.Exports.function
// Java (Chicory): com/dylibso/chicory/runtime/Instance.java Instance.Exports.getExport
fn export(
    instance: &wasmi::Instance,
    store: &wasmi::Store<StoreData>,
    name: &str,
) -> Result<wasmi::Func, RunError> {
    match instance.get_export(store, name) {
        None => Err(RunError(format!("Unknown export with name {name}"))),
        Some(wasmi::Extern::Func(f)) => Ok(f),
        Some(other) => {
            // Chicory's ExternalType names.
            let kind = match other {
                wasmi::Extern::Global(_) => "GLOBAL",
                wasmi::Extern::Table(_) => "TABLE",
                wasmi::Extern::Memory(_) => "MEMORY",
                wasmi::Extern::Func(_) => unreachable!(),
            };
            Err(RunError(format!(
                "The export {name} is of type {kind} and cannot be converted to FUNCTION"
            )))
        }
    }
}

/// Chicory's handle of a null reference.
// Java (Chicory): com/dylibso/chicory/wasm/types/Value.java Value.REF_NULL_VALUE (-1, javap)
const REF_NULL_VALUE: i64 = -1;

/// The data of an externref made from a Chicory reference handle.
struct ChicoryRefHandle(i64);

/// `ExportFunction.apply(args)`: Chicory does not check the function's signature. The frame's
/// locals are `Arrays.copyOf(args, ...)` (missing arguments are zero, extra ones are dropped)
/// and the results are the values the function returns, `null` when it returns none.
// Java (Chicory): com/dylibso/chicory/runtime/InterpreterMachine.java InterpreterMachine.call
// Java (Chicory): com/dylibso/chicory/runtime/StackFrame.java StackFrame.<init>
fn apply(
    store: &mut wasmi::Store<StoreData>,
    func: &wasmi::Func,
    args: &[i64],
    deadline: Instant,
) -> Result<Option<Vec<i64>>, RunOutcome> {
    let ty = func.ty(&*store);
    // Every parameter type takes one slot of `args` but v128, which takes two
    // (`ValType.sizeOf`). The long of the first slot is taken for the low half: which half is
    // which shows only through a SIMD instruction, which Chicory does not run.
    let mut slot = 0;
    let params: Vec<wasmi::Val> = ty
        .params()
        .iter()
        .map(|t| {
            let arg = args.get(slot).copied().unwrap_or(0);
            slot += 1;
            Ok(match t {
                // An i32 local holds the low 32 bits of the long.
                wasmi::ValType::I32 => wasmi::Val::I32(arg as i32),
                wasmi::ValType::I64 => wasmi::Val::I64(arg),
                // A float local is read as the bits of the long: `Value.longToFloat` is
                // `Float.intBitsToFloat((int) l)`, `Value.longToDouble` is
                // `Double.longBitsToDouble(l)` (chicory wasm 1.5.2, javap).
                wasmi::ValType::F32 => wasmi::Val::F32(wasmi::F32::from_bits(arg as i32 as u32)),
                wasmi::ValType::F64 => wasmi::Val::F64(wasmi::F64::from_bits(arg as u64)),
                // A reference local holds Chicory's handle as the long: REF_NULL_VALUE (-1) is
                // null (`ref.is_null`), any other value a reference that `ref.is_null` does not
                // take for null and that a reference result gives back as it is (oracle,
                // ~/.cache/blaze/work/server-5/wasm-oracle.txt, cases d2, e, j, j2).
                // PORT: wasmi's externref carries the handle as its data.
                wasmi::ValType::ExternRef if arg == REF_NULL_VALUE => {
                    wasmi::Val::ExternRef(wasmi::Ref::Null)
                }
                wasmi::ValType::ExternRef => wasmi::Val::ExternRef(wasmi::Ref::Val(
                    wasmi::ExternRef::new(&mut *store, ChicoryRefHandle(arg)),
                )),
                wasmi::ValType::FuncRef if arg == REF_NULL_VALUE => {
                    wasmi::Val::FuncRef(wasmi::Ref::Null)
                }
                // A funcref handle is a function index to Chicory (`ref.func 1` gives 1), checked
                // only when the reference is called; the arguments of `apply` are pointers and
                // lengths, so the handle names no function of the module in general (oracle
                // case j2 gives a handle 1024 back as it is).
                // PORT: not ported (see `funcref_unsupported`).
                wasmi::ValType::FuncRef => return Err(funcref_unsupported()),
                // Oracle cases a, b, i, i2, i3.
                wasmi::ValType::V128 => {
                    let high = args.get(slot).copied().unwrap_or(0);
                    slot += 1;
                    wasmi::Val::V128(wasmi::V128::from(
                        ((high as u64 as u128) << 64) | arg as u64 as u128,
                    ))
                }
            })
        })
        .collect::<Result<Vec<wasmi::Val>, RunOutcome>>()?;
    let mut results: Vec<wasmi::Val> = ty
        .results()
        .iter()
        .map(|t| wasmi::Val::default(*t))
        .collect();
    call(store, func, &params, &mut results, deadline)?;
    if results.is_empty() {
        return Ok(None);
    }
    let mut longs = Vec::with_capacity(results.len());
    for v in &results {
        let long = match v {
            // The i32 result as a long holding the signed value.
            wasmi::Val::I32(v) => *v as i64,
            wasmi::Val::I64(v) => *v,
            // `Value.floatToLong` is `(long) Float.floatToRawIntBits(f)` (sign-extended),
            // `Value.doubleToLong` is `Double.doubleToRawLongBits(d)`.
            wasmi::Val::F32(v) => v.to_bits() as i32 as i64,
            wasmi::Val::F64(v) => v.to_bits() as i64,
            // A null reference is REF_NULL_VALUE; an externref is the handle it was made
            // from (oracle cases f, f2, j).
            wasmi::Val::ExternRef(wasmi::Ref::Null) | wasmi::Val::FuncRef(wasmi::Ref::Null) => {
                REF_NULL_VALUE
            }
            wasmi::Val::ExternRef(wasmi::Ref::Val(r)) => {
                r.data(&*store)
                    .downcast_ref::<ChicoryRefHandle>()
                    .expect("an externref of this store holds a Chicory handle")
                    .0
            }
            // Chicory gives the function index (oracle case g: `ref.func 1` gives 1).
            // PORT: not ported (see `funcref_unsupported`).
            wasmi::Val::FuncRef(wasmi::Ref::Val(_)) => return Err(funcref_unsupported()),
            // Two longs, the low half first (oracle cases i, i2, i3).
            wasmi::Val::V128(v) => {
                let bits = v.as_u128();
                longs.push(bits as u64 as i64);
                (bits >> 64) as u64 as i64
            }
        };
        longs.push(long);
    }
    Ok(Some(longs))
}

/// How a call fails whose function takes a funcref other than null or gives one back.
///
/// PORT: not ported (docs/not-ported.md, root's ruling of 2026-12-22). Chicory keeps a funcref as
/// the function's index, a long like every other value: the frame is made from the long
/// arguments (InterpreterMachine.java:86, chicory 1.5.2, javap line table) and the results are
/// popped as longs (:134). wasmi 1.1.0 makes a funcref only from a function of the store and
/// gives no index for one. Only a hand-made module with a funcref in the executed function's
/// signature gets here; `execute_wasm` reports it as the error of the call, as it does for any
/// exception Chicory throws while the function runs.
fn funcref_unsupported() -> RunOutcome {
    RunOutcome::Failed(RunError(
        "funcref values are not supported by Blaze's WebAssembly engine".to_owned(),
    ))
}

/// A call of `func`, with the timeout checked whenever the call runs out of fuel.
fn call(
    store: &mut wasmi::Store<StoreData>,
    func: &wasmi::Func,
    params: &[wasmi::Val],
    results: &mut [wasmi::Val],
    deadline: Instant,
) -> Result<(), RunOutcome> {
    let mut call = func.call_resumable(&mut *store, params, results)?;
    loop {
        match call {
            wasmi::ResumableCall::Finished => return Ok(()),
            wasmi::ResumableCall::OutOfFuel(out_of_fuel) => {
                // PORT: Java runs the call on a thread of its own and waits for it in
                // `invokeAny`, which an interrupt of the command thread ends; the call here
                // runs on the command's thread and looks at the interrupt with the deadline.
                if blaze_shell::thread_interrupt::interrupted() {
                    return Err(RunOutcome::Interrupted);
                }
                if Instant::now() >= deadline {
                    return Err(RunOutcome::TimedOut);
                }
                let required = out_of_fuel.required_fuel();
                store.set_fuel(FUEL_SLICE.max(required))?;
                call = out_of_fuel.resume(&mut *store, results)?;
            }
            wasmi::ResumableCall::HostTrap(_) => {
                // There are no host functions.
                unreachable!("a WebAssembly module without imports called a host function")
            }
        }
    }
}

// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkWasmModule.java:280 StarlarkWasmModule.alloc
fn alloc(
    store: &mut wasmi::Store<StoreData>,
    alloc_fn_name: &str,
    alloc_fn: &wasmi::Func,
    size: i32,
    align: i32,
    deadline: Instant,
) -> Result<i32, RunOutcome> {
    let alloc_result = apply(store, alloc_fn, &[size as i64, align as i64], deadline)?;
    // `allocResult[0]` of a function without results (Chicory returns null).
    let Some(&ptr) = alloc_result.as_ref().and_then(|r| r.first()) else {
        return Err(RunError(
            "Cannot load from long array because \"allocResult\" is null".to_owned(),
        )
        .into());
    };
    if ptr == 0 {
        return Err(RunError(format!(
            "allocation failed: {alloc_fn_name}({size}, {align}) returned NULL"
        ))
        .into());
    }
    match i32::try_from(ptr) {
        Ok(ptr) => Ok(ptr),
        Err(_) => Err(RunError(format!(
            "allocation failed: {alloc_fn_name}({size}, {align}) returned invalid pointer 0x{:08X} \
             (out of range)",
            ptr
        ))
        .into()),
    }
}

/// `memory.writeI32(addr, value)`: little-endian.
fn write_i32(
    store: &mut wasmi::Store<StoreData>,
    memory: &wasmi::Memory,
    addr: i32,
    value: i32,
) -> Result<(), RunOutcome> {
    memory
        .write(&mut *store, addr as u32 as usize, &value.to_le_bytes())
        .map_err(|e| RunError(e.to_string()).into())
}

/// `memory.readInt(addr)`: little-endian.
fn read_i32(
    store: &wasmi::Store<StoreData>,
    memory: &wasmi::Memory,
    addr: i32,
) -> Result<i32, RunOutcome> {
    let mut bytes = [0u8; 4];
    memory
        .read(store, addr as u32 as usize, &mut bytes)
        .map_err(|e| RunError(e.to_string()))?;
    Ok(i32::from_le_bytes(bytes))
}

/// `wasmModule.memorySection()`: the number of memories the module defines in its memory
/// section and the initial pages of the first one; `None` without a memory section.
///
/// PORT: Chicory's parsed `WasmModule` has the section; wasmi does not expose a module's own
/// memories, so the section is read from the (already validated) binary.
fn memory_section(wasm: &[u8]) -> Option<(u32, u64)> {
    // magic and version
    let mut pos = 8;
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let size = read_leb_u64(wasm, &mut pos)? as usize;
        let end = pos.checked_add(size)?;
        if id == 5 {
            let mut p = pos;
            let count = read_leb_u64(wasm, &mut p)? as u32;
            if count == 0 {
                return Some((0, 0));
            }
            // limits: flags, then the minimum (an index type of 64 bits when flag bit 2 is set)
            let _flags = *wasm.get(p)?;
            p += 1;
            let minimum = read_leb_u64(wasm, &mut p)?;
            return Some((count, minimum));
        }
        pos = end;
    }
    None
}

/// The name under which the compiled module exports its memory 0: export names are UTF-8, and
/// a name with a NUL byte and this prefix is not one a toolchain emits for a module's own
/// exports.
const MEMORY_0_EXPORT: &str = "\u{0}blaze:chicory-memory-0";

/// The module with an export of its memory 0 named [`MEMORY_0_EXPORT`] added (the module
/// unchanged when it has no memory section or does not parse as sections).
///
/// PORT: an adapter for wasmi (see `run`); Chicory reads `instance.memory()` directly.
fn with_memory_export(wasm: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    match memory_section(wasm) {
        Some((count, _)) if count > 0 => {}
        _ => return std::borrow::Cow::Borrowed(wasm),
    }
    let mut entry = Vec::new();
    write_leb_u64(&mut entry, MEMORY_0_EXPORT.len() as u64);
    entry.extend_from_slice(MEMORY_0_EXPORT.as_bytes());
    entry.push(0x02); // memory
    write_leb_u64(&mut entry, 0);

    // The sections: (id, start of the id byte, start of the content, end).
    let mut sections = Vec::new();
    let mut pos = 8;
    while pos < wasm.len() {
        let start = pos;
        let id = wasm[pos];
        pos += 1;
        let Some(size) = read_leb_u64(wasm, &mut pos) else {
            return std::borrow::Cow::Borrowed(wasm);
        };
        let content = pos;
        let Some(end) = pos.checked_add(size as usize).filter(|e| *e <= wasm.len()) else {
            return std::borrow::Cow::Borrowed(wasm);
        };
        sections.push((id, start, content, end));
        pos = end;
    }

    let mut out = wasm[..8].to_vec();
    let mut done = false;
    for &(id, start, content, end) in &sections {
        if !done && id == 7 {
            let mut p = content;
            let Some(count) = read_leb_u64(wasm, &mut p) else {
                return std::borrow::Cow::Borrowed(wasm);
            };
            let mut body = Vec::new();
            write_leb_u64(&mut body, count + 1);
            body.extend_from_slice(&wasm[p..end]);
            body.extend_from_slice(&entry);
            out.push(7);
            write_leb_u64(&mut out, body.len() as u64);
            out.extend_from_slice(&body);
            done = true;
            continue;
        }
        // A new export section goes before the start, element, data count, code and data
        // sections (the order of the binary format).
        if !done && matches!(id, 8 | 9 | 10 | 11 | 12) {
            push_export_section(&mut out, &entry);
            done = true;
        }
        out.extend_from_slice(&wasm[start..end]);
    }
    if !done {
        push_export_section(&mut out, &entry);
    }
    std::borrow::Cow::Owned(out)
}

/// The module with the limits of its memory 0 replaced by `limits` (the module unchanged when
/// it has no memory or does not parse as sections).
///
/// PORT: an adapter for wasmi; Chicory builds the memory from `MemoryLimits` directly
/// (`Instance.Builder.withMemoryLimits`).
fn with_memory_limits(wasm: &[u8], limits: MemoryLimits) -> Vec<u8> {
    let mut out = wasm[..8.min(wasm.len())].to_vec();
    let mut pos = 8;
    while pos < wasm.len() {
        let start = pos;
        let id = wasm[pos];
        pos += 1;
        let Some(size) = read_leb_u64(wasm, &mut pos) else {
            return wasm.to_vec();
        };
        let content = pos;
        let Some(end) = pos.checked_add(size as usize).filter(|e| *e <= wasm.len()) else {
            return wasm.to_vec();
        };
        pos = end;
        if id != 5 {
            out.extend_from_slice(&wasm[start..end]);
            continue;
        }
        let mut p = content;
        let Some(count) = read_leb_u64(wasm, &mut p) else {
            return wasm.to_vec();
        };
        if count == 0 {
            out.extend_from_slice(&wasm[start..end]);
            continue;
        }
        // limits: flags (bit 0: a maximum follows), the minimum, the maximum.
        let Some(&flags) = wasm.get(p) else {
            return wasm.to_vec();
        };
        p += 1;
        if read_leb_u64(wasm, &mut p).is_none() {
            return wasm.to_vec();
        }
        if flags & 1 != 0 && read_leb_u64(wasm, &mut p).is_none() {
            return wasm.to_vec();
        }
        let mut body = Vec::new();
        write_leb_u64(&mut body, count);
        body.push(flags | 1);
        write_leb_u64(&mut body, limits.initial_pages as u64);
        write_leb_u64(&mut body, limits.maximum_pages as u64);
        body.extend_from_slice(&wasm[p..end]);
        out.push(5);
        write_leb_u64(&mut out, body.len() as u64);
        out.extend_from_slice(&body);
    }
    out
}

/// Appends an export section with the one export `entry`.
fn push_export_section(out: &mut Vec<u8>, entry: &[u8]) {
    let mut body = Vec::new();
    write_leb_u64(&mut body, 1);
    body.extend_from_slice(entry);
    out.push(7);
    write_leb_u64(out, body.len() as u64);
    out.extend_from_slice(&body);
}

/// Writes an unsigned LEB128 number.
fn write_leb_u64(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// An unsigned LEB128 number.
fn read_leb_u64(bytes: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result: u64 = 0;
    let mut shift = 0;
    loop {
        let byte = *bytes.get(*pos)?;
        *pos += 1;
        if shift < 64 {
            result |= ((byte & 0x7f) as u64) << shift;
        }
        if byte & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // No JUnit test exists at the pin; these cover the ported arithmetic.
    #[test]
    fn mem_limit_pages_round_up_and_cap() {
        assert_eq!(get_mem_limit_pages(0), 1);
        assert_eq!(get_mem_limit_pages(1), 1);
        assert_eq!(get_mem_limit_pages(PAGE_SIZE), 1);
        assert_eq!(get_mem_limit_pages(PAGE_SIZE + 1), 2);
        assert_eq!(get_mem_limit_pages(64 * 1024 * 1024), 1024);
        assert_eq!(get_mem_limit_pages(i64::MAX), MAX_PAGES);
    }

    // Expectations: the oracle's messages (review probe `bad`, and `badver` of the response
    // probe, docs/reviews/2026-11-27-small-ports-response.md).
    #[test]
    fn header_errors_have_chicorys_text() {
        assert_eq!(
            check_header(b"not wasm"),
            Err(
                "section size mismatch, unexpected end of section or function, magic header not \
                 detected, found: [110, 111, 116, 32] expected: [0, 97, 115, 109]"
                    .to_owned()
            )
        );
        assert_eq!(
            check_header(&[0x00, 0x61, 0x73, 0x6d, 0x02, 0x00, 0x00, 0x00]),
            Err(
                "section size mismatch, unexpected end of section or function, unknown binary \
                 version, found: [2, 0, 0, 0] expected: [1, 0, 0, 0]"
                    .to_owned()
            )
        );
        assert_eq!(
            check_header(&[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]),
            Ok(())
        );
    }

    #[test]
    fn memory_limits_replace_the_modules_own() {
        // (module (memory 1 2)) gets (memory 1 1024); (module (memory 3)) gets (memory 1 1).
        let max2 = [
            0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x04, 0x01, 0x01, 0x01, 0x02,
        ];
        let out = with_memory_limits(
            &max2,
            MemoryLimits {
                initial_pages: 1,
                maximum_pages: 1024,
            },
        );
        assert_eq!(
            out,
            [
                0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x05, 0x01, 0x01, 0x01, 0x80,
                0x08
            ]
        );
        let mem3 = [
            0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x03, 0x01, 0x00, 0x03,
        ];
        let out = with_memory_limits(
            &mem3,
            MemoryLimits {
                initial_pages: 1,
                maximum_pages: 1,
            },
        );
        assert_eq!(memory_section(&out), Some((1, 1)));
        assert_eq!(
            out,
            [
                0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x04, 0x01, 0x01, 0x01, 0x01
            ]
        );
    }

    #[test]
    fn memory_section_of_a_module_with_one_memory() {
        // (module (memory 3))
        let wasm = [
            0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x03, 0x01, 0x00, 0x03,
        ];
        assert_eq!(memory_section(&wasm), Some((1, 3)));
        assert_eq!(
            memory_section(&[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]),
            None
        );
    }

    /// A module exporting `memory`, `alloc` (`(i32, i32) -> i32`, returning 1024) and `run` of
    /// the given type and body (the probe modules of
    /// ~/.cache/blaze/work/server-5/mkwasm.py).
    fn probe_module(params: &[u8], results: &[u8], body: &[u8], declare_run: bool) -> Vec<u8> {
        fn sec(id: u8, body: Vec<u8>, out: &mut Vec<u8>) {
            out.push(id);
            write_leb_u64(out, body.len() as u64);
            out.extend(body);
        }
        fn func_type(params: &[u8], results: &[u8]) -> Vec<u8> {
            let mut t = vec![0x60, params.len() as u8];
            t.extend(params);
            t.push(results.len() as u8);
            t.extend(results);
            t
        }
        let mut out = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        let mut types = vec![2];
        types.extend(func_type(&[0x7f, 0x7f], &[0x7f]));
        types.extend(func_type(params, results));
        sec(1, types, &mut out);
        sec(3, vec![2, 0, 1], &mut out);
        sec(5, vec![1, 0x00, 1], &mut out);
        let mut exports = vec![3];
        for (name, kind, index) in [("memory", 2u8, 0u8), ("alloc", 0, 0), ("run", 0, 1)] {
            exports.push(name.len() as u8);
            exports.extend(name.as_bytes());
            exports.extend([kind, index]);
        }
        sec(7, exports, &mut out);
        if declare_run {
            // A declarative element segment, so that `ref.func 1` validates.
            sec(9, vec![1, 3, 0x00, 1, 1], &mut out);
        }
        let alloc_body = [0x00, 0x41, 0x80, 0x08, 0x0b];
        let mut run_body = vec![0x00];
        run_body.extend(body);
        run_body.push(0x0b);
        let mut code = vec![2, alloc_body.len() as u8];
        code.extend(alloc_body);
        code.push(run_body.len() as u8);
        code.extend(run_body);
        sec(10, code, &mut out);
        out
    }

    /// `apply` of the module's `run` with `run`'s arguments of `StarlarkWasmModule.run` for an
    /// input of two bytes at 1024 and the params struct at 1024.
    fn apply_run(wasm: &[u8]) -> Option<Vec<i64>> {
        let mut config = wasmi::Config::default();
        config.consume_fuel(true);
        let engine = wasmi::Engine::new(&config);
        let module = wasmi::Module::new(&engine, wasm).unwrap();
        let mut store = wasmi::Store::new(&engine, ());
        store.set_fuel(FUEL_SLICE).unwrap();
        let instance = wasmi::Linker::<StoreData>::new(&engine)
            .instantiate_and_start(&mut store, &module)
            .unwrap();
        let Ok(run) = export(&instance, &store, "run") else {
            panic!("the module has no export `run`")
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        match apply(&mut store, &run, &[1024, 2, 1024, 1028], deadline) {
            Ok(r) => r,
            Err(RunOutcome::Failed(RunError(message))) => panic!("the call failed: {message}"),
            Err(_) => panic!("the call failed"),
        }
    }

    const I32: u8 = 0x7f;
    const FUNCREF: u8 = 0x70;
    const EXTERNREF: u8 = 0x6f;

    // Reference parameters and results as Chicory's handles; the expectations are the oracle's
    // return codes (~/.cache/blaze/work/server-5/wasm-oracle.txt, probe-wasm.sh). No Java test.
    #[test]
    fn reference_handles_as_chicory_gives_them() {
        // e: (externref) -> i32, ref.is_null of the handle 1024: 0.
        assert_eq!(
            apply_run(&probe_module(&[EXTERNREF], &[I32], &[0x20, 0, 0xd1], false)),
            Some(vec![0])
        );
        // j: (externref) -> externref, the handle back: 1024.
        assert_eq!(
            apply_run(&probe_module(&[EXTERNREF], &[EXTERNREF], &[0x20, 0], false)),
            Some(vec![1024])
        );
        // f, f2: a null reference result is REF_NULL_VALUE (return code 4294967295).
        assert_eq!(
            apply_run(&probe_module(&[], &[EXTERNREF], &[0xd0, 0x6f], false)),
            Some(vec![-1])
        );
        assert_eq!(
            apply_run(&probe_module(&[], &[FUNCREF], &[0xd0, 0x70], false)),
            Some(vec![-1])
        );
        // One slot per reference (oracle d: `(funcref, i32) -> i32` returning its i32 gives the
        // second argument, 2), here with an externref.
        assert_eq!(
            apply_run(&probe_module(&[EXTERNREF, I32], &[I32], &[0x20, 1], false)),
            Some(vec![2])
        );
    }

    // Not ported (`funcref_unsupported`): the call fails with its message.
    #[test]
    #[should_panic(
        expected = "the call failed: funcref values are not supported by Blaze's WebAssembly engine"
    )]
    fn funcref_parameter_with_a_handle_is_not_ported() {
        // d2: Chicory takes the handle 1024 (oracle: ref.is_null gives 0).
        apply_run(&probe_module(&[FUNCREF], &[I32], &[0x20, 0, 0xd1], false));
    }

    #[test]
    #[should_panic(
        expected = "the call failed: funcref values are not supported by Blaze's WebAssembly engine"
    )]
    fn funcref_result_is_not_ported() {
        // g: Chicory gives the function index (oracle: 1).
        apply_run(&probe_module(&[], &[FUNCREF], &[0xd2, 1], true));
    }

    const V128: u8 = 0x7b;

    /// `v128.const` of the two halves.
    fn v128_const(low: i64, high: i64) -> Vec<u8> {
        let mut out = vec![0xfd, 0x0c];
        out.extend(low.to_le_bytes());
        out.extend(high.to_le_bytes());
        out
    }

    // A v128 takes two slots of the long array; the expectations are the oracle's return codes
    // (result 0; ~/.cache/blaze/work/server-5/wasm-oracle.txt), the other results follow from
    // the slots. No Java test.
    #[test]
    fn v128_values_take_two_slots() {
        // a: (i32, v128, i32) -> i32 returning the third parameter: 1028.
        assert_eq!(
            apply_run(&probe_module(&[I32, V128, I32], &[I32], &[0x20, 2], false)),
            Some(vec![1028])
        );
        // b: (v128) -> i32 not touching it: 7.
        assert_eq!(
            apply_run(&probe_module(&[V128], &[I32], &[0x41, 7], false)),
            Some(vec![7])
        );
        // i: (v128) -> v128 passing it through: 1024.
        assert_eq!(
            apply_run(&probe_module(&[V128], &[V128], &[0x20, 0], false)),
            Some(vec![1024, 2])
        );
        // i2: (i32, v128) -> v128, the v128 from slots 1 and 2: 2.
        assert_eq!(
            apply_run(&probe_module(&[I32, V128], &[V128], &[0x20, 1], false)),
            Some(vec![2, 1024])
        );
        // i3: (v128, i32) -> (v128, i32): 1024.
        assert_eq!(
            apply_run(&probe_module(
                &[V128, I32],
                &[V128, I32],
                &[0x20, 0, 0x20, 1],
                false
            )),
            Some(vec![1024, 2, 1024])
        );
    }

    // c and c2: Chicory fails at the v128.const at 0x44 and 0x45 of the module (oracle:
    // "AnnotatedInstruction{instruction=0x00000044: V128_CONST [5, 9], ...}").
    #[test]
    fn simd_instruction_fails_the_call() {
        let c = probe_module(&[], &[V128], &v128_const(5, 9), false);
        assert_eq!(
            first_simd_instruction(&c),
            Some((0x44, "V128Const".to_owned()))
        );
        let mut body = v128_const(5, 9);
        body.extend([0x41, 3]);
        let c2 = probe_module(&[], &[V128, I32], &body, false);
        assert_eq!(
            first_simd_instruction(&c2),
            Some((0x45, "V128Const".to_owned()))
        );
        let RunOutcome::Failed(RunError(message)) = simd_unsupported(0x44, "V128Const") else {
            unreachable!()
        };
        assert_eq!(
            message,
            "Machine doesn't recognize Instruction 0x00000044: V128Const"
        );
        // A v128 value without a SIMD instruction runs (case b).
        assert_eq!(
            first_simd_instruction(&probe_module(&[V128], &[I32], &[0x41, 7], false)),
            None
        );
    }
}
