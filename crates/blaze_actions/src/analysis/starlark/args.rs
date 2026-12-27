//! Port of `lib/analysis/starlark/Args.java`: the Starlark `Args` type (`ctx.actions.args()`),
//! which, in a builder-like pattern, encapsulates the data needed to build all or part of a
//! command line. Starlark methods and parameters: `lib/starlarkbuildapi/CommandLineArgsApi.java`.
//!
//! Java has two subclasses: `MutableArgs` (created by `ctx.actions.args()`, mutable until its
//! Mutability is frozen) and `RegisteredArgs` (`Args.forRegisteredAction`, wrapping an already-built
//! command line). Here `MutableArgs<'v>` is the unfrozen value; freezing the rule
//! implementation's module turns it into [`FrozenMutableArgs`] (its values frozen), from which
//! [`build_args`] makes the `StarlarkCustomCommandLine`. [`RegisteredArgs`] is Java's RegisteredArgs.
//!
//! PORT: Java's MutableArgs pushes into a `StarlarkCustomCommandLine.Builder` on each call. The
//! command line must outlive the Starlark heap, and only frozen values can, so `MutableArgs`
//! records the same builder calls (`recordArgStart`, `add`, `addFormatted`, `add(VectorArg)`)
//! with their Starlark values, and [`build_args`] replays them into a
//! [`starlark_custom_command_line::Builder`] once the values are frozen.

use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

use allocative::Allocative;
use blaze_cmdline::RepositoryMapping;
use blaze_starlark::depset::Depset;
use blaze_starlark::env::caller_location_arc;
use blaze_starlark::label::LabelValue;
use blaze_starlark::{Location, StarlarkSemantics};
use indexmap::IndexSet;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::values::list::ListRef;
use starlark::values::none::NoneOr;
use starlark::values::tuple::TupleRef;
use starlark::values::typing::StarlarkCallable;
use starlark::values::{
    AllocValue, Freeze, FreezeResult, Freezer, FrozenValue, Heap, NoSerialize, OwnedFrozenValue,
    StarlarkValue, Trace, Tracer, UnpackValue, Value, ValueLike, starlark_value,
};

use crate::actions::artifact::Artifact;
use crate::actions::command_line::CommandLineRef;
use crate::actions::param_file_info::ParamFileInfo;
use crate::actions::parameter_file::ParameterFileType;
use crate::actions::single_string_arg_formatter;

use super::starlark_custom_command_line::{self, ArgValue, VectorArgBuilder};
use super::starlark_file::{StarlarkFile, artifact_from_value, unpack_file_root};

fn err(msg: impl Into<String>) -> starlark::Error {
    let msg: String = msg.into();
    starlark::Error::new_other(anyhow::anyhow!("{msg}"))
}

// ---------------------------------------------------------------------------------------------
// Recorded builder calls

/// The values of one `add_all`/`add_joined` call.
#[derive(Clone)]
enum VectorValues<V> {
    /// A list, tuple or range, copied at call time (Java pushes the elements immediately).
    List(Vec<V>),
    /// A depset; `element_type` is its element type name (Java `Depset.getElementClass()`).
    Depset {
        depset: V,
        element_type: &'static str,
    },
}

/// One `StarlarkCustomCommandLine.VectorArg.Builder`.
#[derive(Clone)]
struct VectorItem<V> {
    values: VectorValues<V>,
    location: Arc<Location>,
    arg_name: Option<String>,
    expand_directories: bool,
    map_each: Option<V>,
    format_each: Option<String>,
    before_each: Option<String>,
    join_with: Option<String>,
    format_joined: Option<String>,
    omit_if_empty: bool,
    uniquify: bool,
    terminate_with: Option<String>,
}

/// One call on Java's `StarlarkCustomCommandLine.Builder`.
#[derive(Clone)]
enum ArgsItem<V> {
    RecordArgStart,
    /// `add(Object)` of a value.
    Add(V),
    /// `add(Object)` of an arg name.
    AddString(String),
    AddFormatted(V, String),
    AddVector(VectorItem<V>),
}

/// The fields of Java's `MutableArgs`.
#[derive(Clone)]
struct ArgsState<V> {
    starlark_semantics: Arc<StarlarkSemantics>,
    /// Java `commandLine` (a `StarlarkCustomCommandLine.Builder`), as recorded calls.
    items: Vec<ArgsItem<V>>,
    /// Depsets that may contain directories (Java `potentialDirectoryArtifacts`).
    potential_directory_artifacts: Vec<V>,
    // PORT: java-hash-order. Java keeps a HashSet<Artifact> and returns
    // ImmutableSet.copyOf(it), i.e. Java hash order; insertion order is used here.
    directory_artifacts: IndexSet<Artifact>,
    /// If true, flag names and values will be grouped with '=', e.g.
    ///
    /// ```text
    ///  --a=b
    ///  --noc
    ///  --d=e
    /// ```
    ///
    /// Further, if this is true, the ParamFileInfo will be marked 'flagsOnly', so that positional
    /// parameters stay on the command line and the param file contains only flags.
    flag_per_line: bool,
    /// True if the command line needs to stringify any Labels without an explicit 'map_each'
    /// function.
    may_stringify_external_label: bool,
    // May be set explicitly once -- if unset defaults to ParameterFileType.SHELL_QUOTED.
    parameter_file_type: Option<ParameterFileType>,
    flag_format_string: Option<String>,
    always_use_param_file: bool,
}

impl<V> ArgsState<V> {
    fn new(starlark_semantics: Arc<StarlarkSemantics>) -> ArgsState<V> {
        ArgsState {
            starlark_semantics,
            items: Vec::new(),
            potential_directory_artifacts: Vec::new(),
            directory_artifacts: IndexSet::new(),
            flag_per_line: false,
            may_stringify_external_label: false,
            parameter_file_type: None,
            flag_format_string: None,
            always_use_param_file: false,
        }
    }

    /// Calls `f` on every Starlark value held.
    fn for_each_value_mut(&mut self, f: &mut dyn FnMut(&mut V)) {
        for item in &mut self.items {
            match item {
                ArgsItem::RecordArgStart | ArgsItem::AddString(_) => {}
                ArgsItem::Add(v) => f(v),
                ArgsItem::AddFormatted(v, _) => f(v),
                ArgsItem::AddVector(vector) => {
                    match &mut vector.values {
                        VectorValues::List(values) => {
                            for v in values {
                                f(v);
                            }
                        }
                        VectorValues::Depset { depset, .. } => f(depset),
                    }
                    if let Some(map_each) = &mut vector.map_each {
                        f(map_each);
                    }
                }
            }
        }
        for v in &mut self.potential_directory_artifacts {
            f(v);
        }
    }

    /// Converts every Starlark value held with `f`.
    fn try_map<W, E>(self, f: &mut dyn FnMut(V) -> Result<W, E>) -> Result<ArgsState<W>, E> {
        let mut items = Vec::with_capacity(self.items.len());
        for item in self.items {
            items.push(match item {
                ArgsItem::RecordArgStart => ArgsItem::RecordArgStart,
                ArgsItem::AddString(s) => ArgsItem::AddString(s),
                ArgsItem::Add(v) => ArgsItem::Add(f(v)?),
                ArgsItem::AddFormatted(v, format) => ArgsItem::AddFormatted(f(v)?, format),
                ArgsItem::AddVector(vector) => {
                    let values = match vector.values {
                        VectorValues::List(values) => {
                            let mut out = Vec::with_capacity(values.len());
                            for v in values {
                                out.push(f(v)?);
                            }
                            VectorValues::List(out)
                        }
                        VectorValues::Depset {
                            depset,
                            element_type,
                        } => VectorValues::Depset {
                            depset: f(depset)?,
                            element_type,
                        },
                    };
                    let map_each = match vector.map_each {
                        Some(v) => Some(f(v)?),
                        None => None,
                    };
                    ArgsItem::AddVector(VectorItem {
                        values,
                        location: vector.location,
                        arg_name: vector.arg_name,
                        expand_directories: vector.expand_directories,
                        map_each,
                        format_each: vector.format_each,
                        before_each: vector.before_each,
                        join_with: vector.join_with,
                        format_joined: vector.format_joined,
                        omit_if_empty: vector.omit_if_empty,
                        uniquify: vector.uniquify,
                        terminate_with: vector.terminate_with,
                    })
                }
            });
        }
        let mut potential_directory_artifacts =
            Vec::with_capacity(self.potential_directory_artifacts.len());
        for v in self.potential_directory_artifacts {
            potential_directory_artifacts.push(f(v)?);
        }
        Ok(ArgsState {
            starlark_semantics: self.starlark_semantics,
            items,
            potential_directory_artifacts,
            directory_artifacts: self.directory_artifacts,
            flag_per_line: self.flag_per_line,
            may_stringify_external_label: self.may_stringify_external_label,
            parameter_file_type: self.parameter_file_type,
            flag_format_string: self.flag_format_string,
            always_use_param_file: self.always_use_param_file,
        })
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:276 MutableArgs.getParameterFileType
    fn get_parameter_file_type(&self) -> ParameterFileType {
        match &self.parameter_file_type {
            Some(t) => *t,
            None => ParameterFileType::SHELL_QUOTED,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:282 MutableArgs.getParamFileInfo
    fn get_param_file_info(&self) -> Option<ParamFileInfo> {
        let flag_format_string = self.flag_format_string.as_ref()?;
        let mut builder = ParamFileInfo::builder(self.get_parameter_file_type());
        builder
            .set_flag_format_string(flag_format_string.clone())
            .set_use_always(self.always_use_param_file);
        Some(builder.set_flags_only(self.flag_per_line).build())
    }
}

impl<'v, V: ValueLike<'v>> ArgsState<V> {
    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:614 MutableArgs.getDirectoryArtifacts
    // PORT: Java moves the directories found in `potentialDirectoryArtifacts` into
    // `directoryArtifacts`; the frozen state cannot be mutated, so the union is computed instead
    // (same result).
    fn get_directory_artifacts(&self) -> Vec<Artifact> {
        let mut result = self.directory_artifacts.clone();
        for collection in &self.potential_directory_artifacts {
            let Some(depset) = Depset::from_value(collection.to_value()) else {
                continue;
            };
            if depset.element_type() != "File" {
                continue;
            }
            let artifacts = depset
                .to_nested_set_cached(&mut |v| Ok(artifact_from_value(v).expect("a File")))
                .expect("a depset of Files");
            // The sets of a build mostly have no directory; one that has none is walked once.
            artifacts.for_each_rare(Artifact::is_directory, &mut |directory| {
                result.insert(directory.clone());
            });
        }
        result.into_iter().collect()
    }
}

// SAFETY: `trace` visits every Starlark value the state holds.
unsafe impl<'v> Trace<'v> for ArgsState<Value<'v>> {
    fn trace(&mut self, tracer: &Tracer<'v>) {
        self.for_each_value_mut(&mut |v| v.trace(tracer));
    }
}

// ---------------------------------------------------------------------------------------------
// MutableArgs

/// Java `Args.MutableArgs`: the value of `ctx.actions.args()` while the rule implementation runs.
// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:243 MutableArgs
#[derive(ProvidesStaticType, NoSerialize, Allocative)]
pub struct MutableArgs<'v> {
    #[allocative(skip)]
    state: RefCell<ArgsState<Value<'v>>>,
    /// True for internal copies made by [`snapshot_args`] solely to carry args across
    /// `Module::freeze` into action registration; once consumed by [`build_args_consuming`],
    /// their frozen state is dropped so it is not retained for the life of the build.
    ephemeral_snapshot: bool,
}

/// A frozen `MutableArgs` (its Mutability is frozen): immutable, with frozen values.
#[derive(ProvidesStaticType, NoSerialize, Allocative)]
pub struct FrozenMutableArgs {
    /// `None` once an ephemeral snapshot is consumed. Boxed (memory): the heap of a target keeps
    /// one of these for every command line it built, and Java's garbage collector none.
    #[allocative(skip)]
    state: parking_lot::Mutex<Option<Box<ArgsState<FrozenValue>>>>,
    ephemeral_snapshot: bool,
}

impl FrozenMutableArgs {
    fn state(&self) -> parking_lot::MappedMutexGuard<'_, ArgsState<FrozenValue>> {
        parking_lot::MutexGuard::map(self.state.lock(), |state| {
            &mut **state.as_mut().expect("args that are not consumed yet")
        })
    }
}

/// Java `Args.repr`.
// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:68 Args.repr
const ARGS_REPR: &str = "context.args() object";

impl fmt::Debug for MutableArgs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MutableArgs")
    }
}

impl fmt::Display for MutableArgs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(ARGS_REPR)
    }
}

impl fmt::Debug for FrozenMutableArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FrozenMutableArgs")
    }
}

impl fmt::Display for FrozenMutableArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(ARGS_REPR)
    }
}

// SAFETY: `trace` visits every Starlark value of the state.
unsafe impl<'v> Trace<'v> for MutableArgs<'v> {
    fn trace(&mut self, tracer: &Tracer<'v>) {
        self.state.get_mut().trace(tracer);
    }
}

impl<'v> Freeze for MutableArgs<'v> {
    type Frozen = FrozenMutableArgs;

    fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenMutableArgs> {
        let state = self.state.into_inner();
        Ok(FrozenMutableArgs {
            state: parking_lot::Mutex::new(Some(Box::new(state.try_map(&mut |v: Value<
                'v,
            >| {
                freezer.freeze(v)
            })?))),
            ephemeral_snapshot: self.ephemeral_snapshot,
        })
    }
}

impl<'v> AllocValue<'v> for MutableArgs<'v> {
    fn alloc_value(self, heap: Heap<'v>) -> Value<'v> {
        heap.alloc_complex(self)
    }
}

#[starlark_value(type = "Args")]
impl<'v> StarlarkValue<'v> for MutableArgs<'v> {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("Args", args_methods);
        Some(RES.methods())
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:68 Args.repr
    fn collect_repr(&self, collector: &mut String) {
        collector.push_str(ARGS_REPR);
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:73 Args.debugPrint
    fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
        demand.provide_value(blaze_starlark::printer::DebugPrintFn(args_debug_print));
    }
}

#[starlark_value(type = "Args")]
impl<'v> StarlarkValue<'v> for FrozenMutableArgs {
    type Canonical = MutableArgs<'v>;

    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("Args", args_methods);
        Some(RES.methods())
    }

    fn collect_repr(&self, collector: &mut String) {
        collector.push_str(ARGS_REPR);
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:73 Args.debugPrint
    fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
        demand.provide_value(blaze_starlark::printer::DebugPrintFn(args_debug_print));
    }
}

/// `Args.newArgs(mutability, starlarkSemantics)`: allocates the value returned by
/// `ctx.actions.args()`.
// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:129 Args.newArgs
pub fn new_args<'v>(heap: Heap<'v>, starlark_semantics: Arc<StarlarkSemantics>) -> Value<'v> {
    heap.alloc(MutableArgs::new(starlark_semantics))
}

/// A copy of the state of an `Args` value as it is at this call, as a new `Args` value on
/// `heap`. Later `add*`, `use_param_file` or `set_param_file_format` calls on `args` do not
/// reach the copy.
///
/// Java reads an `Args` when an action is created from it (`Args.build`, which copies the
/// arguments added so far: `StarlarkCustomCommandLine.Builder.build` is `arguments.toArray()`;
/// `getParamFileInfo`, `getParameterFileType`, `getDirectoryArtifacts`), so what is added to the
/// same object afterwards belongs to later actions only. A command line can only be built from
/// frozen values here ([`build_args`]), so the caller takes this copy when the action is created
/// and builds the copy after freezing. A value that is not a mutable `Args` (it is frozen, or not
/// an `Args`) is returned as it is.
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkCustomCommandLine.java:882 Builder.build
pub fn snapshot_args<'v>(args: Value<'v>, heap: Heap<'v>) -> Value<'v> {
    match args.downcast_ref::<MutableArgs>() {
        Some(a) => heap.alloc(MutableArgs {
            state: RefCell::new(a.state.borrow().clone()),
            ephemeral_snapshot: true,
        }),
        None => args,
    }
}

/// Java `x instanceof Args`.
pub fn is_args(v: Value) -> bool {
    v.downcast_ref::<MutableArgs>().is_some()
        || v.downcast_ref::<FrozenMutableArgs>().is_some()
        || v.downcast_ref::<RegisteredArgs>().is_some()
}

impl<'v> MutableArgs<'v> {
    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:596 MutableArgs.<init>
    pub fn new(starlark_semantics: Arc<StarlarkSemantics>) -> MutableArgs<'v> {
        MutableArgs {
            state: RefCell::new(ArgsState::new(starlark_semantics)),
            ephemeral_snapshot: false,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:276 MutableArgs.getParameterFileType
    pub fn get_parameter_file_type(&self) -> ParameterFileType {
        self.state.borrow().get_parameter_file_type()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:282 MutableArgs.getParamFileInfo
    pub fn get_param_file_info(&self) -> Option<ParamFileInfo> {
        self.state.borrow().get_param_file_info()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:614 MutableArgs.getDirectoryArtifacts
    pub fn get_directory_artifacts(&self) -> Vec<Artifact> {
        self.state.borrow().get_directory_artifacts()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:296 MutableArgs.addArgument
    fn add_argument(
        &self,
        arg_name_or_value: Value<'v>,
        value: Option<Value<'v>>,
        format: Option<&str>,
    ) -> starlark::Result<()> {
        let mut state = self.state.borrow_mut();
        let (value, arg_name) = match value {
            None => (arg_name_or_value, None),
            Some(value) => {
                validate_arg_name(arg_name_or_value)?;
                (
                    value,
                    Some(arg_name_or_value.unpack_str().unwrap().to_owned()),
                )
            }
        };
        state.items.push(ArgsItem::RecordArgStart);
        if let Some(arg_name) = arg_name {
            state.items.push(ArgsItem::AddString(arg_name));
        }
        if Depset::from_value(value).is_some() || is_sequence(value) {
            return Err(err(
                "Args.add() doesn't accept vectorized arguments. Please use Args.add_all() or \
                 Args.add_joined() instead.",
            ));
        }
        if let Some(label) = value.downcast_ref::<LabelValue>() {
            if !label.0.get_repository().is_main() {
                state.may_stringify_external_label = true;
            }
        }
        add_single_arg(&mut state, value, format)
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:431 MutableArgs.addVectorArg
    fn add_vector_arg(
        &self,
        value: Value<'v>,
        arg_name: Option<String>,
        map_each: Option<Value<'v>>,
        format_each: Option<String>,
        before_each: Option<String>,
        join_with: Option<String>,
        format_joined: Option<String>,
        omit_if_empty: bool,
        uniquify: bool,
        expand_directories: bool,
        terminate_with: Option<String>,
        loc: Arc<Location>,
        heap: Heap<'v>,
    ) -> starlark::Result<()> {
        validate_format_string("format_each", format_each.as_deref())?;
        validate_format_string("format_joined", format_joined.as_deref())?;
        let mut state = self.state.borrow_mut();
        let values = if let Some(starlark_nested_set) = Depset::from_value(value) {
            let element_type = starlark_nested_set.element_type();
            if map_each.is_none() && element_type == "Label" {
                // We don't want to eagerly check whether all labels reference targets in the main
                // repo, so just assume they might not. Nested sets of labels should be rare.
                state.may_stringify_external_label = true;
            }
            if starlark_nested_set.is_empty() && omit_if_empty {
                return Ok(());
            }
            if expand_directories {
                state.potential_directory_artifacts.push(value);
            }
            VectorValues::Depset {
                depset: value,
                element_type,
            }
        } else {
            let starlark_list = sequence_elements(value, heap)?;
            if starlark_list.is_empty() && omit_if_empty {
                return Ok(());
            }
            for object in &starlark_list {
                if expand_directories {
                    if let Some(file) = object.downcast_ref::<StarlarkFile>() {
                        if file.0.is_directory() {
                            state.directory_artifacts.insert(file.0.clone());
                        }
                    }
                }
                // Labels referencing targets in the main repo are stringified as //pkg:name and
                // thus don't require a RepositoryMapping. If a map_each function is provided,
                // default stringification via Label#toString() is not used.
                if map_each.is_none() {
                    if let Some(label) = object.downcast_ref::<LabelValue>() {
                        if !label.0.get_repository().is_main() {
                            state.may_stringify_external_label = true;
                        }
                    }
                }
            }
            VectorValues::List(starlark_list)
        };
        // Java: commandLine.recordArgStart(); commandLine.add(vectorArg)
        state.items.push(ArgsItem::RecordArgStart);
        state.items.push(ArgsItem::AddVector(VectorItem {
            values,
            location: loc,
            arg_name,
            expand_directories,
            map_each,
            format_each,
            before_each,
            join_with,
            format_joined,
            omit_if_empty,
            uniquify,
            terminate_with,
        }));
        Ok(())
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:550 MutableArgs.useParamsFile
    fn use_params_file(&self, param_file_arg: &str, use_always: bool) -> starlark::Result<()> {
        if !single_string_arg_formatter::is_valid(param_file_arg) {
            return Err(err(format!(
                "Invalid value for parameter \"param_file_arg\": Expected string with a single \
                 \"%s\", got \"{param_file_arg}\""
            )));
        }
        let mut state = self.state.borrow_mut();
        state.flag_format_string = Some(param_file_arg.to_owned());
        state.always_use_param_file = use_always;
        Ok(())
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:566 MutableArgs.setParamFileFormat
    fn set_param_file_format(&self, format: &str) -> starlark::Result<()> {
        let mut state = self.state.borrow_mut();
        if state.parameter_file_type.is_some() {
            return Err(err("set_param_file_format() may only be called once"));
        }
        let (parameter_file_type, flag_per_line) = match format {
            "shell" => (ParameterFileType::SHELL_QUOTED, false),
            "multiline" => (ParameterFileType::UNQUOTED, false),
            "flag_per_line" => (ParameterFileType::UNQUOTED, true),
            _ => {
                return Err(err(
                    "Invalid value for parameter \"format\": Expected one of \"shell\", \
                     \"multiline\", \"flag_per_line\"",
                ));
            }
        };
        state.parameter_file_type = Some(parameter_file_type);
        state.flag_per_line = flag_per_line;
        Ok(())
    }
}

impl FrozenMutableArgs {
    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:276 MutableArgs.getParameterFileType
    pub fn get_parameter_file_type(&self) -> ParameterFileType {
        self.state().get_parameter_file_type()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:282 MutableArgs.getParamFileInfo
    pub fn get_param_file_info(&self) -> Option<ParamFileInfo> {
        self.state().get_param_file_info()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:614 MutableArgs.getDirectoryArtifacts
    pub fn get_directory_artifacts(&self) -> Vec<Artifact> {
        self.state().get_directory_artifacts()
    }

    /// Builds the command line. `owner` is an `OwnedFrozenValue` that keeps this value's frozen
    /// heap alive (for example the frozen Args value itself, or the frozen module holding it).
    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:602 MutableArgs.build
    pub fn build(
        &self,
        owner: &OwnedFrozenValue,
        main_repo_mapping_supplier: &mut dyn FnMut() -> RepositoryMapping,
    ) -> CommandLineRef {
        let state = self.state();
        let main_repo_mapping = if state.may_stringify_external_label {
            Some(main_repo_mapping_supplier())
        } else {
            None
        };
        build_command_line(
            &state,
            &|v: &FrozenValue| v.to_value(),
            &|v: Value| ArgValue::from_frozen_value(owner, v),
            // Kept without the `Args` and what else its heap holds.
            &|f: &FrozenValue| owner.map(|_| *f).narrowed(),
            main_repo_mapping,
            true,
            Some(owner),
        )
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:602 MutableArgs.build
    // PORT: `build` plus the parameter-file info and directory artifacts in one lock, releasing an
    // ephemeral snapshot's items (performance, 43a077f9).
    fn build_built_args(
        &self,
        owner: &OwnedFrozenValue,
        main_repo_mapping_supplier: &mut dyn FnMut() -> RepositoryMapping,
        consume_ephemeral: bool,
    ) -> BuiltArgs {
        let state = self.state();
        let main_repo_mapping = if state.may_stringify_external_label {
            Some(main_repo_mapping_supplier())
        } else {
            None
        };
        let command_line = build_command_line(
            &state,
            &|v: &FrozenValue| v.to_value(),
            &|v: Value| ArgValue::from_frozen_value(owner, v),
            // Kept without the `Args` and what else its heap holds.
            &|f: &FrozenValue| owner.map(|_| *f).narrowed(),
            main_repo_mapping,
            true,
            Some(owner),
        );
        let built = BuiltArgs {
            command_line,
            param_file_info: state.get_param_file_info(),
            parameter_file_type: state.get_parameter_file_type(),
            directory_artifacts: state.get_directory_artifacts(),
        };
        drop(state);
        if consume_ephemeral && self.ephemeral_snapshot {
            *self.state.lock() = None;
        }
        built
    }
}

/// Per-command memo for converting frozen non-primitive depsets (e.g. struct/provider depsets
/// passed to `args.add_all(..., map_each = ...)`) into `NestedSet<ArgValue>` without rebuilding
/// shared transitive sub-DAGs (`O(N^2)` -> `O(N)`) and without creating `FrozenHeap` reference
/// cycles. Released at command end (`build_arena::end_command`) via
/// [`blaze_util::build_arena::ArenaSlot`]; a pure cache (its sets carry their depsets' tokens).
// PORT: no Java counterpart (performance, c44eaf05).
// PORT: the `NestedSet<ArgValue>` a depset gives carries the depset's identity token
// (`blaze_starlark::depset`, routes (a) to (e)), also a transitive child taken from this memo, so
// its identity lasts as long as the depset, as Java's lasts as long as the set. This memo,
// released at command end, is a pure cache: a set converted again in a later command has the
// same identity (equal and hash equal; blaze_analysis rule/depsets.rs test
// `args_memo_conversion_in_two_commands_is_one_identity`).
#[derive(Default)]
struct ArgDepsetMemo(parking_lot::Mutex<blaze_starlark::depset::DepsetMemo<ArgValue>>);

impl blaze_util::build_arena::ArenaSlot for ArgDepsetMemo {
    const RELEASE_ORDER: blaze_util::build_arena::ReleaseOrder =
        blaze_util::build_arena::ReleaseOrder::State;
    const PER_COMMAND: bool = true;
}

/// `MutableArgs.build` over the recorded calls of `state`: `to_value` reads a recorded value,
/// `to_arg_value` makes it a command line value, `map_each` makes a `map_each` function callable
/// from the command line.
// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:602 MutableArgs.build
fn build_command_line<'v, V>(
    state: &ArgsState<V>,
    to_value: &dyn Fn(&V) -> Value<'v>,
    to_arg_value: &dyn Fn(Value<'v>) -> ArgValue,
    map_each: &dyn Fn(&V) -> OwnedFrozenValue,
    main_repo_mapping: Option<RepositoryMapping>,
    cache_primitive_depsets: bool,
    // The heap that keeps every frozen value of `state` alive (the frozen Args' owner), which
    // the cross-call depset memo pins; `None` converts non-primitive depsets without it.
    memo_owner: Option<&OwnedFrozenValue>,
) -> CommandLineRef {
    let mut builder = starlark_custom_command_line::Builder::new(state.starlark_semantics.clone());
    for item in &state.items {
        match item {
            ArgsItem::RecordArgStart => {
                builder.record_arg_start();
            }
            ArgsItem::Add(v) => {
                builder.add(to_arg_value(to_value(v)));
            }
            ArgsItem::AddString(s) => {
                builder.add(s.clone());
            }
            ArgsItem::AddFormatted(v, format) => {
                builder.add_formatted(to_arg_value(to_value(v)), format.clone());
            }
            ArgsItem::AddVector(vector) => {
                let vector_arg = match &vector.values {
                    VectorValues::List(values) => VectorArgBuilder::from_list(
                        values.iter().map(|v| to_arg_value(to_value(v))).collect(),
                    ),
                    VectorValues::Depset {
                        depset,
                        element_type,
                    } => {
                        let raw_val = to_value(depset);
                        let d = Depset::from_value(raw_val).expect("depset");
                        if *element_type == "File" {
                            // The depset's own set (Java `Depset.getSet`).
                            let set = d
                                .to_nested_set_cached(&mut |v: Value<'v>| {
                                    Ok(artifact_from_value(v).expect("a File"))
                                })
                                .expect("a depset of Files");
                            VectorArgBuilder::from_artifact_set(set)
                        } else {
                            // Primitive command-line element types convert without holding a
                            // `FrozenHeapRef` (`ArgValue::Starlark`), so memoizing per depset node
                            // preserves NestedSet DAG sharing (avoiding O(N^2) rebuilding and memory)
                            // with zero risk of heap reference cycles.
                            let nested_set = if cache_primitive_depsets
                                && matches!(
                                    *element_type,
                                    "empty" | "string" | "Label" | "root" | "mapped_root"
                                ) {
                                d.to_nested_set_cached(
                                    &mut |v: Value<'v>| -> starlark::Result<ArgValue> {
                                        Ok(to_arg_value(v))
                                    },
                                )
                            } else if cache_primitive_depsets
                                && let Some(frozen_depset) = raw_val.unpack_frozen()
                                && let Some(memo_owner) = memo_owner
                            {
                                // The memo pins the depset's own heap, not that of the `Args`.
                                let memo_owner = memo_owner.map(|_| frozen_depset).narrowed();
                                // Non-primitive frozen depsets cannot cache inside `FrozenDepset.sets`
                                // (which would form a `FrozenHeap` cycle via `ArgValue::Starlark`),
                                // so memoize in a per-command arena table released at command end
                                // (`build_arena::end_command`, `ArgDepsetMemo`).
                                let slot = blaze_util::build_arena::slot::<ArgDepsetMemo>();
                                let mut memo = slot.0.lock();
                                d.to_nested_set_with_memo(
                                    memo_owner.owner(),
                                    &mut memo,
                                    &mut |v: Value<'v>| -> starlark::Result<ArgValue> {
                                        Ok(to_arg_value(v))
                                    },
                                )
                            } else {
                                d.to_nested_set(&mut |v: Value<'v>| -> starlark::Result<ArgValue> {
                                    Ok(to_arg_value(v))
                                })
                            }
                            .expect("depset elements are hashable");
                            VectorArgBuilder::from_nested_set(nested_set, element_type)
                        }
                    }
                };
                let vector_arg = vector_arg
                    .set_location(vector.location.clone())
                    .set_arg_name_opt(vector.arg_name.clone())
                    .set_expand_directories(vector.expand_directories)
                    .set_format_each_opt(vector.format_each.clone())
                    .set_before_each_opt(vector.before_each.clone())
                    .set_join_with_opt(vector.join_with.clone())
                    .set_format_joined_opt(vector.format_joined.clone())
                    .omit_if_empty(vector.omit_if_empty)
                    .uniquify(vector.uniquify)
                    .set_terminate_with_opt(vector.terminate_with.clone())
                    .set_map_each_opt(vector.map_each.as_ref().map(map_each));
                builder.add_vector_arg(vector_arg);
            }
        }
    }
    builder.build_owned(state.flag_per_line, main_repo_mapping)
}

/// Java `Args.debugPrint` (what `print()` shows): the arguments of the command line built with a
/// main repo mapping supplier that returns null, joined by spaces.
///
/// PORT: Java builds the command line of the mutable Args as it stands, and its `map_each`
/// functions run when the arguments are expanded, in a transient thread of the printing one.
/// Blaze's command line holds frozen values, so for an Args that is not frozen yet the `map_each`
/// functions are applied here, in the printing thread, to the values as they are (no directory is
/// expanded: there is no input metadata, as in Java), and their results go to the command line as
/// strings; the other values go as they are (strings, `File`s, labels, roots), or frozen with the
/// printing thread keeping their heap alive, or by their Java `toString`, which is what the
/// command line expands them to. Two differences with Java's transient thread: `print` inside
/// `map_each` is not silenced, and an error's call stack includes the printing frames.
// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:73 Args.debugPrint
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkCustomCommandLine.java:1125 StarlarkCustomCommandLine.applyMapEach
fn args_debug_print<'v>(v: Value<'v>, eval: &mut starlark::eval::Evaluator<'v, '_, '_>) -> String {
    let command_line = if let Some(a) = v.downcast_ref::<MutableArgs>() {
        a.build_unfrozen(eval, None)
    } else if let Some(a) = v.downcast_ref::<FrozenMutableArgs>() {
        // The frozen values outlive this call: `v` is on a heap the printing thread holds.
        let owner = v.unpack_frozen().map(|fv| {
            // SAFETY: the frozen value is kept alive by the heap of the thread that prints it,
            // and the command line does not outlive this call.
            unsafe { OwnedFrozenValue::new(starlark::values::FrozenHeap::new().into_ref(), fv) }
        });
        let owner = owner.expect("a FrozenMutableArgs is a frozen value");
        let state = a.state();
        build_command_line(
            &state,
            &|v: &FrozenValue| v.to_value(),
            &|v: Value| ArgValue::from_frozen_value(&owner, v),
            // Kept without the `Args` and what else its heap holds.
            &|f: &FrozenValue| owner.map(|_| *f).narrowed(),
            None,
            true,
            // The owner made here is a new empty heap, not the Args' heap: no memo.
            None,
        )
    } else if let Some(a) = v.downcast_ref::<RegisteredArgs>() {
        a.build()
    } else {
        unreachable!("args_debug_print of a non-Args value")
    };
    match command_line.arguments() {
        Ok(arguments) => arguments.join(" "),
        Err(e) => format!("Cannot expand command line: {e}"),
    }
}

/// The print handler of the transient thread of `map_each` (Java: `thread.setPrintHandler((th,
/// msg) -> {})`).
struct DroppedPrints;

impl blaze_starlark::thread::StarlarkEvents for DroppedPrints {
    fn debug(&self, _location: Option<&blaze_starlark::Location>, _message: &str) {}

    fn warn(&self, _location: Option<&blaze_starlark::Location>, _message: &str) {}

    // PORT: Java has no route for an error event on this thread:
    // StarlarkCustomCommandLine.java:1138 (`StarlarkThread.createTransient`)
    // creates it with no `EventHandler`, and it runs no export hook (BzlLoadFunction.java:1426),
    // so Java posts no error event on it. In Blaze the only poster (blaze_packages
    // rule_class_functions.rs:1375, a rule's export) returns early at :1346 without a
    // `BzlInitThreadContext`, which this thread never has.
    fn error(&self, _location: Option<&blaze_starlark::Location>, message: &str) {
        unreachable!(
            "StarlarkEvents::error on the map_each thread of Args.debugPrint \
             (StarlarkCustomCommandLine.java:1138): no event handler and no export hook \
             (BzlLoadFunction.java:1426) in Java, so nothing posts an error event on it: {message}"
        )
    }
}

/// How [`apply_map_each_in_thread`] failed: a `CommandLineExpansionException` thrown by the loop
/// (its message), or an `EvalException` of the call (its message with the call stack), which
/// `applyMapEach` rethrows through `errorMessage`.
enum MapEachError {
    Expansion(String),
    Eval(String),
}

/// `applyMapEach` of `Args.debugPrint` (see there): `map_fn` called with each value (and the
/// no-op directory expander when it takes two or more parameters), its results collected as
/// strings.
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkCustomCommandLine.java:1125 StarlarkCustomCommandLine.applyMapEach
fn apply_map_each_in_thread<'v>(
    map_fn: Value<'v>,
    original_values: &[Value<'v>],
    eval: &mut starlark::eval::Evaluator<'v, '_, '_>,
) -> Result<Vec<String>, MapEachError> {
    // Java runs map_each in a transient thread (StarlarkThread.createTransient, prints dropped):
    // a second evaluator over the same module, so the values of `eval`'s heap can be passed, with
    // its own (empty) call stack and a thread whose prints go nowhere.
    let semantics = blaze_starlark::ThreadContext::get(eval)
        .map(|c| c.semantics.clone())
        .unwrap_or_else(|_| Arc::new(blaze_starlark::StarlarkSemantics::default()));
    let thread = blaze_starlark::ThreadContext::new(
        blaze_starlark::Phase::Other,
        semantics,
        Arc::new(DroppedPrints),
    );
    let mut transient = blaze_starlark::eval::new_evaluator(
        eval.module(),
        &thread,
        blaze_starlark::eval::EvaluationKind::Calls,
        None,
    );
    let eval = &mut transient;
    let eval_error = |e: starlark::Error| {
        MapEachError::Eval(blaze_starlark::EvalError::from_starlark(&e).message_with_stack())
    };
    let mut out = Vec::new();
    // We create a list that we reuse for the args to map_each
    let mut args: Vec<Value<'v>> = vec![Value::new_none()];
    // map_each can accept either each object, or each object + a directory expander.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkCustomCommandLine.java:1185 StarlarkCustomCommandLine.wantsDirectoryExpander
    if map_fn.parameters_spec().is_some_and(|p| p.len() >= 2) {
        args.push(starlark_custom_command_line::alloc_noop_directory_expander(
            eval.heap(),
        ));
    }
    for value in original_values {
        args[0] = *value;
        let ret = eval.eval_function(map_fn, &args, &[]).map_err(eval_error)?;
        if let Some(string) = ret.unpack_str() {
            out.push(string.to_owned());
        } else if matches!(ret.get_type(), "list" | "tuple" | "range") {
            let items = ret.iterate(eval.heap()).map_err(eval_error)?;
            for val in items {
                match val.unpack_str() {
                    Some(s) => out.push(s.to_owned()),
                    None => {
                        return Err(MapEachError::Expansion(format!(
                            "Expected map_each to return string, None, or list of strings, found \
                             list containing {}",
                            val.get_type()
                        )));
                    }
                }
            }
        } else if !ret.is_none() {
            return Err(MapEachError::Expansion(format!(
                "Expected map_each to return string, None, or list of strings, found {}",
                ret.get_type()
            )));
        }
    }
    Ok(out)
}

impl<'v> MutableArgs<'v> {
    /// `MutableArgs.build(mainRepoMappingSupplier)` of an Args that is not frozen yet, read in the
    /// thread that holds it (`print(args)`, or the actions `ctx.created_actions()` builds before
    /// the implementation returns).
    ///
    /// PORT: Blaze's command line holds frozen values. Here the `map_each` functions are applied
    /// in `eval` to the values as they are (no directory is expanded: there is no input metadata,
    /// as for Java's command line read before execution), and the command line receives their
    /// results; every other value is taken as it is (strings, `File`s, labels, roots) or by its
    /// Java `toString` (what the command line expands it to). A failing `map_each` gives a
    /// command line whose expansion fails with Java's message, when it is read, as in Java.
    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:602 MutableArgs.build
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkCustomCommandLine.java:1125 StarlarkCustomCommandLine.applyMapEach
    pub fn build_unfrozen(
        &self,
        eval: &mut starlark::eval::Evaluator<'v, '_, '_>,
        main_repo_mapping: Option<RepositoryMapping>,
    ) -> CommandLineRef {
        let mut state = self.state.borrow().clone();
        for item in &mut state.items {
            let ArgsItem::AddVector(vector) = item else {
                continue;
            };
            let Some(map_fn) = vector.map_each.take() else {
                continue;
            };
            let original_values: Vec<Value<'v>> = match &vector.values {
                VectorValues::List(values) => values.clone(),
                VectorValues::Depset { depset, .. } => Depset::from_value(*depset)
                    .expect("depset")
                    .to_list(eval.heap())
                    .unwrap_or_default(),
            };
            match apply_map_each_in_thread(map_fn, &original_values, eval) {
                Ok(mapped) => {
                    vector.values = VectorValues::List(
                        mapped
                            .iter()
                            .map(|s| eval.heap().alloc_str(s).to_value())
                            .collect(),
                    );
                }
                // A CommandLineExpansionException thrown in the loop keeps its message.
                Err(MapEachError::Expansion(message)) => {
                    return Arc::new(FailingCommandLine(message));
                }
                // An EvalException: errorMessage(e.getMessageWithStack(), loc, e.getCause()).
                Err(MapEachError::Eval(message)) => {
                    return Arc::new(FailingCommandLine(
                        starlark_custom_command_line::error_message(
                            &message,
                            Some(&vector.location),
                            None,
                        ),
                    ));
                }
            }
        }
        build_command_line(
            &state,
            &|v: &Value<'v>| *v,
            &|v: Value<'v>| {
                if let Some(s) = v.unpack_str() {
                    ArgValue::from(s)
                } else if let Some(f) = v.downcast_ref::<StarlarkFile>() {
                    ArgValue::Artifact(f.0.clone())
                } else if let Some(l) = v.downcast_ref::<LabelValue>() {
                    ArgValue::Label(l.0.clone())
                } else if let Some(r) = unpack_file_root(v) {
                    ArgValue::from(r)
                } else {
                    ArgValue::from(starlark_custom_command_line::java_to_string(v))
                }
            },
            &|_: &Value<'v>| unreachable!("map_each functions were applied above"),
            main_repo_mapping,
            false,
            None,
        )
    }

    /// [`MutableArgs::build_unfrozen`] with the parts Java's `StarlarkActionFactory` reads with
    /// the command line (the param file info, its file type, the directories).
    pub fn build_unfrozen_parts(
        &self,
        eval: &mut starlark::eval::Evaluator<'v, '_, '_>,
        main_repo_mapping_supplier: &mut dyn FnMut() -> RepositoryMapping,
    ) -> BuiltArgs {
        let main_repo_mapping = if self.state.borrow().may_stringify_external_label {
            Some(main_repo_mapping_supplier())
        } else {
            None
        };
        BuiltArgs {
            command_line: self.build_unfrozen(eval, main_repo_mapping),
            param_file_info: self.state.borrow().get_param_file_info(),
            parameter_file_type: self.state.borrow().get_parameter_file_type(),
            directory_artifacts: self.state.borrow().get_directory_artifacts(),
        }
    }
}

/// The command line of an Args whose `map_each` failed while it was built before freezing: its
/// expansion fails with the `CommandLineExpansionException` Java throws when it is expanded.
#[derive(Debug)]
struct FailingCommandLine(String);

impl crate::actions::command_line::CommandLine for FailingCommandLine {
    fn arguments(&self) -> Result<Vec<String>, crate::actions::action::CommandLineError> {
        Err(
            blaze_collect::command_line_item::MapFnError::CommandLineExpansion(
                blaze_collect::command_line_item::CommandLineExpansionException::new(
                    self.0.clone(),
                ),
            ),
        )
    }
}

// ---------------------------------------------------------------------------------------------
// RegisteredArgs

/// A frozen (immutable) representation of `Args`, constructed from an already-built command
/// line.
// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:138 RegisteredArgs
#[derive(ProvidesStaticType, NoSerialize, Allocative)]
pub struct RegisteredArgs {
    #[allocative(skip)]
    command_line: CommandLineRef,
    #[allocative(skip)]
    param_file_info: Option<ParamFileInfo>,
    #[allocative(skip)]
    directory_inputs: Vec<Artifact>,
}

starlark::starlark_simple_value!(RegisteredArgs);

impl fmt::Debug for RegisteredArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrozenArgs")
            .field("command_line", &self.command_line)
            .finish_non_exhaustive()
    }
}

impl fmt::Display for RegisteredArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(ARGS_REPR)
    }
}

#[starlark_value(type = "Args")]
impl<'v> StarlarkValue<'v> for RegisteredArgs {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("Args", args_methods);
        Some(RES.methods())
    }

    fn collect_repr(&self, collector: &mut String) {
        collector.push_str(ARGS_REPR);
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:73 Args.debugPrint
    fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
        demand.provide_value(blaze_starlark::printer::DebugPrintFn(args_debug_print));
    }
}

impl RegisteredArgs {
    /// Returns a frozen `Args` representation corresponding to an already-registered action.
    /// `directory_inputs` are all directory artifacts of the action.
    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:119 Args.forRegisteredAction
    pub fn for_registered_action(
        command_line: CommandLineRef,
        param_file_info: Option<ParamFileInfo>,
        directory_inputs: Vec<Artifact>,
    ) -> RegisteredArgs {
        RegisteredArgs {
            command_line,
            param_file_info,
            directory_inputs,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:159 RegisteredArgs.getDirectoryArtifacts
    pub fn get_directory_artifacts(&self) -> Vec<Artifact> {
        self.directory_inputs.clone()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:164 RegisteredArgs.build
    pub fn build(&self) -> CommandLineRef {
        self.command_line.clone()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:169 RegisteredArgs.getParameterFileType
    pub fn get_parameter_file_type(&self) -> ParameterFileType {
        match &self.param_file_info {
            Some(info) => info.get_file_type(),
            None => ParameterFileType::SHELL_QUOTED,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:179 RegisteredArgs.getParamFileInfo
    pub fn get_param_file_info(&self) -> Option<ParamFileInfo> {
        self.param_file_info.clone()
    }
}

// ---------------------------------------------------------------------------------------------
// Building

/// What an action needs from an `Args` object (Java `Args.build`, `getParamFileInfo`,
/// `getParameterFileType`, `getDirectoryArtifacts`).
#[derive(Clone)]
pub struct BuiltArgs {
    pub command_line: CommandLineRef,
    pub param_file_info: Option<ParamFileInfo>,
    pub parameter_file_type: ParameterFileType,
    pub directory_artifacts: Vec<Artifact>,
}

impl fmt::Debug for BuiltArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuiltArgs")
            .field("command_line", &self.command_line)
            .field("directory_artifacts", &self.directory_artifacts)
            .finish_non_exhaustive()
    }
}

/// Attempts to build `args` directly from an unfrozen `Value` without needing to freeze it onto
/// the rule module's `FrozenHeap`. Succeeds for `RegisteredArgs` (already built) and for any
/// `MutableArgs` that has no `map_each` callbacks and contains only pure-Rust values (`str`,
/// `File`, `Label`, `root`, `mapped_root`, or depsets of those types).
// PORT: no Java counterpart (performance, baab60e9). Same result as freezing and `build_args`.
pub fn try_build_pure_args<'v>(
    args: Value<'v>,
    main_repo_mapping_supplier: &mut dyn FnMut() -> Option<RepositoryMapping>,
) -> Option<BuiltArgs> {
    if let Some(a) = args.downcast_ref::<RegisteredArgs>() {
        return Some(BuiltArgs {
            command_line: a.build(),
            param_file_info: a.get_param_file_info(),
            parameter_file_type: a.get_parameter_file_type(),
            directory_artifacts: a.get_directory_artifacts(),
        });
    }
    let mutable = args.downcast_ref::<MutableArgs>()?;
    let state = mutable.state.borrow();
    for item in &state.items {
        match item {
            ArgsItem::RecordArgStart | ArgsItem::AddString(_) => {}
            ArgsItem::Add(v) | ArgsItem::AddFormatted(v, _) => {
                ArgValue::try_from_pure_value(*v)?;
            }
            ArgsItem::AddVector(vector) => {
                if vector.map_each.is_some() {
                    return None;
                }
                match &vector.values {
                    VectorValues::List(values) => {
                        for v in values {
                            ArgValue::try_from_pure_value(*v)?;
                        }
                    }
                    VectorValues::Depset { element_type, .. } => {
                        if !matches!(
                            *element_type,
                            "empty" | "string" | "File" | "Label" | "root" | "mapped_root"
                        ) {
                            return None;
                        }
                    }
                }
            }
        }
    }
    let main_repo_mapping = if state.may_stringify_external_label {
        Some(main_repo_mapping_supplier()?)
    } else {
        None
    };
    let command_line = build_command_line(
        &state,
        &|v: &Value<'v>| *v,
        &|v: Value<'v>| {
            ArgValue::try_from_pure_value(v).expect("pre-validated pure command-line arg value")
        },
        &|_| unreachable!("pre-validated no map_each"),
        main_repo_mapping,
        true,
        None,
    );
    Some(BuiltArgs {
        command_line,
        param_file_info: state.get_param_file_info(),
        parameter_file_type: state.get_parameter_file_type(),
        directory_artifacts: state.get_directory_artifacts(),
    })
}

/// Builds the command line of a frozen `Args` value (`args.value()` must be a frozen
/// `ctx.actions.args()` object, or an `Args` made by [`RegisteredArgs::for_registered_action`]).
/// `main_repo_mapping_supplier` is called only if a label may need an apparent repository name.
/// Returns `Err` if the value is not a frozen Args.
// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:108 Args.build
pub fn build_args(
    args: &OwnedFrozenValue,
    main_repo_mapping_supplier: &mut dyn FnMut() -> RepositoryMapping,
) -> Result<BuiltArgs, String> {
    build_args_impl(args, main_repo_mapping_supplier, false)
}

/// Like [`build_args`], releasing the stored `ArgsItem` buffer if `args` is an internal ephemeral
/// snapshot created by [`snapshot_args`].
// PORT: no Java counterpart (performance, 43a077f9).
pub fn build_args_consuming(
    args: &OwnedFrozenValue,
    main_repo_mapping_supplier: &mut dyn FnMut() -> RepositoryMapping,
) -> Result<BuiltArgs, String> {
    build_args_impl(args, main_repo_mapping_supplier, true)
}

// PORT: no Java counterpart (performance, 43a077f9).
fn build_args_impl(
    args: &OwnedFrozenValue,
    main_repo_mapping_supplier: &mut dyn FnMut() -> RepositoryMapping,
    consume_ephemeral: bool,
) -> Result<BuiltArgs, String> {
    let v = args.value();
    if let Some(a) = v.downcast_ref::<FrozenMutableArgs>() {
        return Ok(a.build_built_args(args, main_repo_mapping_supplier, consume_ephemeral));
    }
    if let Some(a) = v.downcast_ref::<RegisteredArgs>() {
        return Ok(BuiltArgs {
            command_line: a.build(),
            param_file_info: a.get_param_file_info(),
            parameter_file_type: a.get_parameter_file_type(),
            directory_artifacts: a.get_directory_artifacts(),
        });
    }
    if v.downcast_ref::<MutableArgs>().is_some() {
        return Err("Args value is not frozen yet".to_owned());
    }
    Err(format!("expected an Args value, got '{}'", v.get_type()))
}

// ---------------------------------------------------------------------------------------------
// Validation helpers

/// Java `value instanceof Sequence`.
fn is_sequence(v: Value) -> bool {
    matches!(v.get_type(), "list" | "tuple" | "range")
}

/// The elements of a list, tuple or range.
fn sequence_elements<'v>(v: Value<'v>, heap: Heap<'v>) -> starlark::Result<Vec<Value<'v>>> {
    if let Some(l) = ListRef::from_value(v) {
        return Ok(l.content().to_vec());
    }
    if let Some(t) = TupleRef::from_value(v) {
        return Ok(t.content().to_vec());
    }
    Ok(v.iterate(heap)?.collect())
}

// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:498 MutableArgs.validateArgName
fn validate_arg_name(arg_name: Value) -> starlark::Result<()> {
    if arg_name.unpack_str().is_none() {
        return Err(err(format!(
            "expected value of type 'string' for arg name, got '{}'",
            arg_name.get_type()
        )));
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:505 MutableArgs.validateValues
fn validate_values(values: Value) -> starlark::Result<()> {
    if !(is_sequence(values) || Depset::from_value(values).is_some()) {
        return Err(err(format!(
            "expected value of type 'sequence or depset' for values, got '{}'",
            values.get_type()
        )));
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:513 MutableArgs.validateFormatString
fn validate_format_string(argument_name: &str, format_str: Option<&str>) -> starlark::Result<()> {
    if let Some(format_str) = format_str {
        if !single_string_arg_formatter::is_valid(format_str) {
            return Err(err(format!(
                "Invalid value for parameter \"{argument_name}\": Expected string with a single \
                 \"%s\""
            )));
        }
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:522 MutableArgs.addSingleArg
fn add_single_arg<'v>(
    state: &mut ArgsState<Value<'v>>,
    value: Value<'v>,
    format: Option<&str>,
) -> starlark::Result<()> {
    validate_no_directory(value)?;
    validate_format_string("format", format)?;
    match format {
        None => state.items.push(ArgsItem::Add(value)),
        Some(format) => state
            .items
            .push(ArgsItem::AddFormatted(value, format.to_owned())),
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:535 MutableArgs.validateNoDirectory
fn validate_no_directory(value: Value) -> starlark::Result<()> {
    if is_directory(value) {
        return Err(err(
            "Cannot add directories to Args#add since they may expand to multiple values. Either \
             use Args#add_all (if you want expansion) or args.add(directory.path) (if you do \
             not).",
        ));
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:544 MutableArgs.isDirectory
fn is_directory(object: Value) -> bool {
    object
        .downcast_ref::<StarlarkFile>()
        .is_some_and(|f| f.0.is_directory())
}

/// Java `StarlarkFunction.isGlobal()`: `module.getGlobal(getName()) == this`, asked of the
/// function's own (defining) module. False for lambdas, nested `def`s (also when a top-level
/// name is bound to one) and a `def` whose top-level name was rebound.
// Java: net/starlark/java/eval/StarlarkFunction.java:91 StarlarkFunction.isGlobal
pub(crate) fn is_global_function<'v>(f: Value<'v>, eval: &Evaluator<'v, '_, '_>) -> bool {
    blaze_starlark::defining_module::is_global_of_defining_module(f, eval)
}

/// Java `fn instanceof StarlarkFunction`: a `def` or a `lambda`.
pub(crate) fn is_starlark_function(f: Value) -> bool {
    blaze_starlark::defining_module::DefModule::of_function(f).is_some()
}

/// Java `StarlarkFunction.getLocation()` as `Location.toString()` (`file:line:column` of the
/// function's name, or of the `lambda` keyword). `None` for a value that is not a `def` or
/// `lambda`.
// Java: net/starlark/java/eval/StarlarkFunction.java:172 StarlarkFunction.getLocation
fn starlark_function_location(f: Value) -> Option<String> {
    // starlark-rust BLAZE PATCH 0024.
    let span = blaze_starlark::defining_module::DefModule::declaration_span(f)?;
    Some(blaze_starlark::error::Location::of_span_start(&span).to_string())
}

/// The error of a `map_each` function that is neither global nor allowed as a closure.
// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:380 MutableArgs.validateMapEach
// Java: com/google/devtools/build/lib/analysis/starlark/TemplateDict.java:72 TemplateDict.addJoined
pub(crate) fn map_each_not_global_error(f: Value) -> starlark::Error {
    // The callers only pass a `def` or `lambda` (Java: `fn instanceof StarlarkFunction sfn`).
    let location = starlark_function_location(f)
        .expect("IllegalStateException: map_each is a StarlarkFunction");
    err(map_each_not_global_message(&location))
}

fn map_each_not_global_message(location: &str) -> String {
    format!(
        "to avoid unintended retention of analysis data structures, the map_each function \
         (declared at {location}) must be declared by a top-level def statement"
    )
}

// Java: com/google/devtools/build/lib/analysis/starlark/Args.java:366 MutableArgs.validateMapEach
fn validate_map_each<'v>(
    f: Option<Value<'v>>,
    allow_closure: bool,
    eval: &Evaluator<'v, '_, '_>,
) -> starlark::Result<Option<Value<'v>>> {
    let Some(f) = f else {
        return Ok(None);
    };
    if is_starlark_function(f) {
        // Reject non-global functions, because arbitrary closures may cause large
        // analysis-phase data structures to remain live into the execution phase.
        // We require that the function is "global" as opposed to "not a closure"
        // because a global function may be closure if it refers to load bindings.
        // This unfortunately disallows such trivially safe non-global
        // functions as "lambda x: x".
        // See https://github.com/bazelbuild/bazel/issues/12701.
        if !(is_global_function(f, eval) || allow_closure) {
            return Err(map_each_not_global_error(f));
        }
    }
    Ok(Some(f))
}

/// The `map_each` parameter: a callable or None (Java `@ParamType`s StarlarkCallable, NoneType).
fn map_each_param<'v>(
    method: &str,
    map_each: NoneOr<Value<'v>>,
) -> starlark::Result<Option<Value<'v>>> {
    match map_each {
        NoneOr::None => Ok(None),
        NoneOr::Other(f) => {
            if <StarlarkCallable<'v>>::unpack_value_opt(f).is_none() {
                return Err(err(format!(
                    "in call to {method}(), parameter 'map_each' got value of type '{}', want \
                     'callable or NoneType'",
                    f.get_type()
                )));
            }
            Ok(Some(f))
        }
    }
}

/// The `values` parameter: a sequence or depset (Java `@ParamType`s Sequence, Depset).
fn values_param(method: &str, values: Option<Value>) -> starlark::Result<()> {
    if let Some(v) = values {
        if !(is_sequence(v) || Depset::from_value(v).is_some()) {
            return Err(err(format!(
                "in call to {method}(), parameter 'values' got value of type '{}', want \
                 'sequence or depset'",
                v.get_type()
            )));
        }
    }
    Ok(())
}

/// `Starlark.checkMutable(this)`, or RegisteredArgs' "cannot modify frozen value".
fn mutable_args<'v>(this: Value<'v>) -> starlark::Result<&'v MutableArgs<'v>> {
    if let Some(args) = this.downcast_ref::<MutableArgs<'v>>() {
        return Ok(args);
    }
    if this.downcast_ref::<RegisteredArgs>().is_some() {
        // Java: com/google/devtools/build/lib/analysis/starlark/Args.java:184 RegisteredArgs.addArgument
        return Err(err("cannot modify frozen value"));
    }
    // Java: net/starlark/java/eval/Starlark.java:262 Starlark.checkMutable
    Err(err("trying to mutate a frozen Args value"))
}

fn caller(eval: &Evaluator) -> Arc<Location> {
    caller_location_arc(eval).unwrap_or_else(Location::builtin_arc)
}

#[starlark_module]
fn args_methods(builder: &mut MethodsBuilder) {
    /// Java: CommandLineArgsApi.addArgument (Args.java:296)
    fn add<'v>(
        this: Value<'v>,
        #[starlark(require = pos)] arg_name_or_value: Value<'v>,
        #[starlark(require = pos)] value: Option<Value<'v>>,
        #[starlark(require = named, default = NoneOr::None)] format: NoneOr<&str>,
    ) -> starlark::Result<Value<'v>> {
        let args = mutable_args(this)?;
        args.add_argument(arg_name_or_value, value, format.into_option())?;
        Ok(this)
    }

    /// Java: CommandLineArgsApi.addAll (Args.java:326)
    fn add_all<'v>(
        this: Value<'v>,
        #[starlark(require = pos)] arg_name_or_values: Value<'v>,
        #[starlark(require = pos)] values: Option<Value<'v>>,
        #[starlark(require = named, default = NoneOr::None)] map_each: NoneOr<Value<'v>>,
        #[starlark(require = named, default = NoneOr::None)] format_each: NoneOr<&str>,
        #[starlark(require = named, default = NoneOr::None)] before_each: NoneOr<&str>,
        #[starlark(require = named, default = true)] omit_if_empty: bool,
        #[starlark(require = named, default = false)] uniquify: bool,
        #[starlark(require = named, default = true)] expand_directories: bool,
        #[starlark(require = named, default = NoneOr::None)] terminate_with: NoneOr<&str>,
        #[starlark(require = named, default = false)] allow_closure: bool,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        values_param("add_all", values)?;
        let map_each = map_each_param("add_all", map_each)?;
        let args = mutable_args(this)?;
        let (values, arg_name) = match values {
            None => {
                validate_values(arg_name_or_values)?;
                (arg_name_or_values, None)
            }
            Some(values) => {
                validate_arg_name(arg_name_or_values)?;
                (
                    values,
                    Some(arg_name_or_values.unpack_str().unwrap().to_owned()),
                )
            }
        };
        let map_each = validate_map_each(map_each, allow_closure, eval)?;
        args.add_vector_arg(
            values,
            arg_name,
            map_each,
            format_each.into_option().map(str::to_owned),
            before_each.into_option().map(str::to_owned),
            /* join_with= */ None,
            /* format_joined= */ None,
            omit_if_empty,
            uniquify,
            expand_directories,
            terminate_with.into_option().map(str::to_owned),
            caller(eval),
            eval.heap(),
        )?;
        Ok(this)
    }

    /// Java: CommandLineArgsApi.addJoined (Args.java:392)
    fn add_joined<'v>(
        this: Value<'v>,
        #[starlark(require = pos)] arg_name_or_values: Value<'v>,
        #[starlark(require = pos)] values: Option<Value<'v>>,
        #[starlark(require = named)] join_with: &str,
        #[starlark(require = named, default = NoneOr::None)] map_each: NoneOr<Value<'v>>,
        #[starlark(require = named, default = NoneOr::None)] format_each: NoneOr<&str>,
        #[starlark(require = named, default = NoneOr::None)] format_joined: NoneOr<&str>,
        #[starlark(require = named, default = true)] omit_if_empty: bool,
        #[starlark(require = named, default = false)] uniquify: bool,
        #[starlark(require = named, default = true)] expand_directories: bool,
        #[starlark(require = named, default = false)] allow_closure: bool,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        values_param("add_joined", values)?;
        let map_each = map_each_param("add_joined", map_each)?;
        let args = mutable_args(this)?;
        let (values, arg_name) = match values {
            None => {
                validate_values(arg_name_or_values)?;
                (arg_name_or_values, None)
            }
            Some(values) => {
                validate_arg_name(arg_name_or_values)?;
                (
                    values,
                    Some(arg_name_or_values.unpack_str().unwrap().to_owned()),
                )
            }
        };
        let map_each = validate_map_each(map_each, allow_closure, eval)?;
        args.add_vector_arg(
            values,
            arg_name,
            map_each,
            format_each.into_option().map(str::to_owned),
            /* before_each= */ None,
            Some(join_with.to_owned()),
            format_joined.into_option().map(str::to_owned),
            omit_if_empty,
            uniquify,
            expand_directories,
            /* terminate_with= */ None,
            caller(eval),
            eval.heap(),
        )?;
        Ok(this)
    }

    /// Java: CommandLineArgsApi.useParamsFile (Args.java:550)
    fn use_param_file<'v>(
        this: Value<'v>,
        param_file_arg: &str,
        #[starlark(require = named, default = false)] use_always: bool,
    ) -> starlark::Result<Value<'v>> {
        let args = mutable_args(this)?;
        args.use_params_file(param_file_arg, use_always)?;
        Ok(this)
    }

    /// Java: CommandLineArgsApi.setParamFileFormat (Args.java:566)
    fn set_param_file_format<'v>(this: Value<'v>, format: &str) -> starlark::Result<Value<'v>> {
        let args = mutable_args(this)?;
        args.set_param_file_format(format)?;
        Ok(this)
    }
}
