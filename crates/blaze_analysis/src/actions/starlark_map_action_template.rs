//! Port of `analysis/actions/StarlarkMapActionTemplate.java` and
//! `analysis/starlark/StarlarkTemplateContext.java` (`ctx.actions.map_directory`).
//!
//! `ctx.actions.map_directory` (`starlark::starlark_action_factory`) validates its arguments when
//! the rule implementation calls it, as the Java constructor does, and keeps the dictionaries
//! (copies taken at the call, as `Dict.immutableCopyOf`) and the implementation function alive
//! with the rule's module. Once that module is frozen, `finish_pending_actions` builds the
//! template from the frozen values ([`StarlarkMapActionTemplate::new`]).
//!
//! At execution, [`StarlarkMapActionTemplate::generate_actions_for_input_artifacts`] calls the
//! implementation in a fresh module (Java: a new `Mutability` and `StarlarkThread`).
//! `template_ctx.run` records each action with the command-line parts of its arguments; the
//! `Args` objects are copied into the module's keep-alive list, as in a rule implementation. The
//! module is then frozen and the `SpawnAction`s are built from the frozen `Args`, in the order
//! of the `run` calls.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use allocative::Allocative;
use blaze_actions::actions::action::{
    AbstractAction, Action, ActionRef, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::actions::action_environment::ActionEnvironment;
use blaze_actions::actions::action_key_context::ActionKeyContext;
use blaze_actions::actions::action_owner::ActionOwner;
use blaze_actions::actions::fingerprint_util::FingerprintPathExt;
use blaze_actions::actions::path_mapper::OutputPathsMode;
use blaze_actions::actions::platform_info::PlatformInfoRef;
use blaze_actions::analysis::actions::path_mappers;
use blaze_actions::analysis::actions::spawn_action::SpawnActionBuilder;
use blaze_actions::analysis::starlark::args::{build_args, new_args};
use blaze_actions::analysis::starlark::starlark_file::{StarlarkFile, artifact_from_value};
use blaze_actions::{ActionLookupKeyRef, Artifact};
use blaze_cmdline::RepositoryMapping;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_events::handler::EventHandler;
use blaze_exec::actions::{
    ActionConflictPayload, ActionExecutionException, ActionTemplate, ActionTemplateError,
};
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::depset::Depset;
use blaze_util::Fingerprint;
use blaze_vfs::PathFragment;
use indexmap::IndexMap;
use parking_lot::Mutex;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic, Module};
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::dict::AllocDict;
use starlark::values::none::{NoneOr, NoneType};
use starlark::values::{
    Heap, NoSerialize, OwnedFrozenValue, StarlarkValue, Value, ValueLike, starlark_value,
};

use crate::rule::action_conflict_exception::ActionConflictException;
use crate::starlark::starlark_action_factory::{
    build_command_line, files_to_run_provider_from_value,
};
use crate::starlark::thread_payload::{
    AnalysisKeepAlive, CommandLinePart, FrozenAnalysisKeepAlive,
};
use crate::starlark::util::{
    depset_cast_artifacts, errorf, is_sequence, param_type_error, sequence_cast_artifacts,
    sequence_elements,
};

const INTERNAL_MAP_ACTION_TEMPLATE_MNEMONIC: &str = "StarlarkMapActionTemplate";

// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:76 StarlarkMapActionTemplate.INPUT_DIRECTORIES_KEY
pub const INPUT_DIRECTORIES_KEY: &str = "input_directories";
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:77 StarlarkMapActionTemplate.ADDITIONAL_INPUTS_KEY
pub const ADDITIONAL_INPUTS_KEY: &str = "additional_inputs";
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:78 StarlarkMapActionTemplate.OUTPUT_DIRECTORIES_KEY
pub const OUTPUT_DIRECTORIES_KEY: &str = "output_directories";
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:79 StarlarkMapActionTemplate.TOOLS_KEY
pub const TOOLS_KEY: &str = "tools";
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:80 StarlarkMapActionTemplate.ADDITIONAL_PARAMS_KEY
pub const ADDITIONAL_PARAMS_KEY: &str = "additional_params";

/// The allowed classes for the values of a dictionary (Java `ImmutableSet<Class<?>>`), with
/// their `Starlark.classType` names in Java's order.
#[derive(Clone, Copy)]
enum AllowedClasses {
    /// `ADDITIONAL_INPUTS_CLASSES`: `Artifact`, `FilesToRunProvider`, `Depset`.
    AdditionalInputs,
    /// `ALLOWED_PRIMITIVE_CLASSES`: `Boolean`, `StarlarkInt`, `String`.
    Primitives,
    /// `DIRECTORY_CLASSES`: `SpecialArtifact`.
    Directories,
}

impl AllowedClasses {
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:83 StarlarkMapActionTemplate.ADDITIONAL_INPUTS_CLASSES
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:85 StarlarkMapActionTemplate.ALLOWED_PRIMITIVE_CLASSES
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:87 StarlarkMapActionTemplate.DIRECTORY_CLASSES
    fn class_types(self) -> &'static str {
        match self {
            AllowedClasses::AdditionalInputs => "[File, FilesToRunProvider, depset]",
            AllowedClasses::Primitives => "[bool, int, string]",
            AllowedClasses::Directories => "[File]",
        }
    }

    /// `allowedClass.isAssignableFrom(value.getClass())` for one of the classes.
    fn accepts(self, v: Value) -> bool {
        match self {
            AllowedClasses::AdditionalInputs => {
                artifact_from_value(v).is_some()
                    || files_to_run_provider_from_value(v).is_some()
                    || Depset::from_value(v).is_some()
            }
            AllowedClasses::Primitives => {
                v.unpack_bool().is_some() || v.get_type() == "int" || v.unpack_str().is_some()
            }
            AllowedClasses::Directories => {
                artifact_from_value(v).is_some_and(|a| a.is_special_artifact_instance())
            }
        }
    }
}

/// `validateDictValues(dict, what, allowedClasses)`.
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:159 StarlarkMapActionTemplate.validateDictValues
fn validate_dict_values(
    dict: &IndexMap<String, Value>,
    what: &str,
    allowed_classes: AllowedClasses,
) -> starlark::Result<()> {
    for (key, value) in dict {
        let keyed_debug_string = format!("{what}['{key}']");
        if !allowed_classes.accepts(*value) {
            return Err(errorf(format!(
                "Expected one of {}; but got {} in {}.",
                allowed_classes.class_types(),
                value.get_type(),
                keyed_debug_string
            )));
        }
    }
    Ok(())
}

/// `addDictValuesToNestedSets(dict, what, builders...)`.
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:182 StarlarkMapActionTemplate.addDictValuesToNestedSets
fn add_dict_values_to_nested_sets(
    dict: &IndexMap<String, Value>,
    what: &str,
    builders: &mut [&mut NestedSetBuilder<Artifact>],
) -> starlark::Result<()> {
    for (key, value) in dict {
        let keyed_debug_string = format!("{what}['{key}']");
        if let Some(artifact) = artifact_from_value(*value) {
            for builder in builders.iter_mut() {
                builder.add(artifact.clone());
            }
        } else if let Some(files_to_run_provider) = files_to_run_provider_from_value(*value) {
            for builder in builders.iter_mut() {
                builder.add_transitive(files_to_run_provider.get_files_to_run());
            }
        } else if Depset::from_value(*value).is_some() {
            let set = depset_cast_artifacts(*value, &keyed_debug_string)?;
            for builder in builders.iter_mut() {
                builder.add_transitive(&set);
            }
        } else {
            panic!(
                "IllegalStateException: Unexpected value {} in {}",
                value.to_str(),
                what
            );
        }
    }
    Ok(())
}

/// A value of `additional_params` as `computeKey` fingerprints it.
#[derive(Clone, Debug)]
enum ParamKeyPart {
    Bool(bool),
    /// `StarlarkInt.toIntUnchecked()`.
    Int(i32),
    Str(String),
}

/// `prettyPrint()` of a template with these output directories (also for the view of a template
/// not built yet, `ctx.created_actions()`).
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:371 StarlarkMapActionTemplate.prettyPrint
pub(crate) fn pretty_print<'a>(output_directories: impl Iterator<Item = &'a Artifact>) -> String {
    // String.format("%s", outputDirectories.values()): `ImmutableCollection.toString` of the
    // artifacts (`Artifact.toString`).
    let outputs: Vec<String> = output_directories.map(|a| a.to_string()).collect();
    format!(
        "StarlarkMapActionTemplate with output TreeArtifacts: [{}]",
        outputs.join(", ")
    )
}

/// What `ctx.actions.map_directory` hands to [`StarlarkMapActionTemplate::new`] once the rule's
/// module is frozen: the validated parts of the call.
pub(crate) struct StarlarkMapActionTemplateParts {
    pub(crate) input_directories: IndexMap<String, Artifact>,
    pub(crate) all_inputs: NestedSet<Artifact>,
    pub(crate) output_directories: IndexMap<String, Artifact>,
    pub(crate) tools_ns: NestedSet<Artifact>,
    additional_params_key: Vec<(String, ParamKeyPart)>,
    pub(crate) spawn_action_builder: SpawnActionBuilder,
    pub(crate) execution_requirements: IndexMap<String, String>,
    pub(crate) output_paths_mode: OutputPathsMode,
    pub(crate) env: Arc<ActionEnvironment>,
    pub(crate) expanded_actions_mnemonic: String,
    /// `implementation.getName()`.
    pub(crate) implementation_name: String,
    /// `BazelModuleContext.of(implementation.getModule()).bzlTransitiveDigest()`.
    pub(crate) bzl_transitive_digest: Vec<u8>,
    pub(crate) semantics: Arc<StarlarkSemantics>,
}

impl StarlarkMapActionTemplateParts {
    /// The validating half of Java's constructor, run when `map_directory` is called. The
    /// dictionaries are the results of `Dict.cast`.
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:111 StarlarkMapActionTemplate.<init>
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn validate(
        input_directories: &IndexMap<String, Value>,
        additional_inputs: &IndexMap<String, Value>,
        output_directories: &IndexMap<String, Value>,
        tools: &IndexMap<String, Value>,
        additional_params: &IndexMap<String, Value>,
        spawn_action_builder: SpawnActionBuilder,
        execution_requirements: IndexMap<String, String>,
        output_paths_mode: OutputPathsMode,
        env: Arc<ActionEnvironment>,
        expanded_actions_mnemonic: String,
        implementation_name: String,
        bzl_transitive_digest: Vec<u8>,
        semantics: Arc<StarlarkSemantics>,
    ) -> starlark::Result<StarlarkMapActionTemplateParts> {
        let mut all_inputs_ns_builder = NestedSetBuilder::stable_order();
        let mut tools_ns_builder = NestedSetBuilder::stable_order();
        validate_dict_values(
            input_directories,
            INPUT_DIRECTORIES_KEY,
            AllowedClasses::Directories,
        )?;
        add_dict_values_to_nested_sets(
            input_directories,
            INPUT_DIRECTORIES_KEY,
            &mut [&mut all_inputs_ns_builder],
        )?;
        validate_dict_values(
            additional_inputs,
            ADDITIONAL_INPUTS_KEY,
            AllowedClasses::AdditionalInputs,
        )?;
        add_dict_values_to_nested_sets(
            additional_inputs,
            ADDITIONAL_INPUTS_KEY,
            &mut [&mut all_inputs_ns_builder],
        )?;
        validate_dict_values(
            output_directories,
            OUTPUT_DIRECTORIES_KEY,
            AllowedClasses::Directories,
        )?;
        validate_dict_values(tools, TOOLS_KEY, AllowedClasses::AdditionalInputs)?;
        add_dict_values_to_nested_sets(
            tools,
            TOOLS_KEY,
            &mut [&mut all_inputs_ns_builder, &mut tools_ns_builder],
        )?;
        // Only allow bool, int and string values in `additional_params` for now so that users do
        // not pass in arbitrary objects as inputs / outputs to expanded actions and circumvent
        // the `input_directories`, `output_directories` and `additional_inputs` fields.
        validate_dict_values(
            additional_params,
            ADDITIONAL_PARAMS_KEY,
            AllowedClasses::Primitives,
        )?;
        let artifacts = |d: &IndexMap<String, Value>| -> IndexMap<String, Artifact> {
            d.iter()
                .map(|(k, v)| (k.clone(), artifact_from_value(*v).expect("validated")))
                .collect()
        };
        let mut additional_params_key = Vec::with_capacity(additional_params.len());
        for (k, v) in additional_params {
            let part = if let Some(b) = v.unpack_bool() {
                ParamKeyPart::Bool(b)
            } else if let Some(s) = v.unpack_str() {
                ParamKeyPart::Str(s.to_owned())
            } else {
                // StarlarkInt.toIntUnchecked(): the low 32 bits.
                ParamKeyPart::Int(int_to_int_unchecked(*v))
            };
            additional_params_key.push((k.clone(), part));
        }
        Ok(StarlarkMapActionTemplateParts {
            input_directories: artifacts(input_directories),
            all_inputs: all_inputs_ns_builder.build(),
            output_directories: artifacts(output_directories),
            tools_ns: tools_ns_builder.build(),
            additional_params_key,
            spawn_action_builder,
            execution_requirements,
            output_paths_mode,
            env,
            expanded_actions_mnemonic,
            implementation_name,
            bzl_transitive_digest,
            semantics,
        })
    }
}

/// `StarlarkInt.toIntUnchecked()`: the value's low 32 bits.
// Java: net/starlark/java/eval/StarlarkInt.java:239 StarlarkInt.toIntUnchecked
fn int_to_int_unchecked(v: Value) -> i32 {
    if let Some(i) = v.unpack_i32() {
        return i;
    }
    // A big int: its decimal text, reduced modulo 2^32 (two's complement).
    let text = v.to_str();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, text.as_str()),
    };
    let mut low: u32 = 0;
    for c in digits.bytes() {
        low = low.wrapping_mul(10).wrapping_add(u32::from(c - b'0'));
    }
    let low = if negative { low.wrapping_neg() } else { low };
    low as i32
}

/// An `ActionTemplate` generated from Starlark's `ctx.actions.map_directory()` API.
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:70 StarlarkMapActionTemplate
pub struct StarlarkMapActionTemplate {
    /// Owner, `getInputs()` (= `allInputs`) and `getOutputs()`.
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:397 StarlarkMapActionTemplate.getOwner
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:402 StarlarkMapActionTemplate.getOutputs
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:422 StarlarkMapActionTemplate.getInputs
    base: AbstractAction,
    parts: StarlarkMapActionTemplateParts,
    /// The frozen copies of `additional_inputs`, `output_directories`, `tools` and
    /// `additional_params` (Java's `Dict.immutableCopyOf`), handed to the implementation.
    additional_inputs: OwnedFrozenValue,
    output_directories: OwnedFrozenValue,
    tools: OwnedFrozenValue,
    additional_params: OwnedFrozenValue,
    implementation: OwnedFrozenValue,
    /// `repoMappingSupplier.get()`, the main repository's mapping.
    repo_mapping: RepositoryMapping,
}

impl fmt::Debug for StarlarkMapActionTemplate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.pretty_print())
    }
}

impl StarlarkMapActionTemplate {
    /// The rest of Java's constructor, once the rule's module is frozen.
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:111 StarlarkMapActionTemplate.<init>
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        action_owner: ActionOwner,
        parts: StarlarkMapActionTemplateParts,
        additional_inputs: OwnedFrozenValue,
        output_directories: OwnedFrozenValue,
        tools: OwnedFrozenValue,
        additional_params: OwnedFrozenValue,
        implementation: OwnedFrozenValue,
        repo_mapping: RepositoryMapping,
    ) -> StarlarkMapActionTemplate {
        StarlarkMapActionTemplate {
            base: AbstractAction::new(
                action_owner,
                parts.all_inputs.clone(),
                parts
                    .output_directories
                    .values()
                    .cloned()
                    .collect::<Vec<Artifact>>(),
            ),
            parts,
            additional_inputs,
            output_directories,
            tools,
            additional_params,
            implementation,
            repo_mapping,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:278 StarlarkMapActionTemplate.checkActionOutputsArtifactOwner
    fn check_action_outputs_artifact_owner(
        actions: &[ActionRef],
        artifact_owner: &ActionLookupKeyRef,
    ) -> Result<(), ActionConflictException> {
        // This partially checks for action conflicts whereby files declared outside of this
        // Starlark implementation call are set as outputs of actions created within the
        // implementation. Files declared within this implementation should have the
        // `artifactOwner` as their artifact owner, and if the artifact owner any output artifact
        // is different, it means that is is is already output by some other action outside of
        // this implementation, and hence is an action conflict. The other typical checks for
        // action conflicts are handled in the ActionTemplateExpansionFunction.
        for action in actions {
            for output in action.get_outputs() {
                let owned_by_expansion = matches!(
                    output.get_artifact_owner(),
                    blaze_actions::ArtifactOwner::ActionLookupKey(k) if k == *artifact_owner
                );
                if !owned_by_expansion {
                    return Err(ActionConflictException::create_with_message(
                        &output,
                        action,
                        format!(
                            "{} has conflicting output '{}' that is an output of another action, \
                             thus causing an action conflict. `template_ctx.run()` should only \
                             use outputs declared by `template_ctx.declare_file()` within the \
                             same Starlark implementation function.",
                            action.pretty_print(),
                            output.get_exec_path()
                        ),
                        /* is_prefix_conflict= */ false,
                    ));
                }
            }
        }
        Ok(())
    }

    /// The `ActionExecutionException` of an `EvalException` from the implementation.
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:211 StarlarkMapActionTemplate.generateActionsForInputArtifacts
    fn eval_failure(&self, message_with_stack: String) -> ActionTemplateError {
        ActionTemplateError::ActionExecution(ActionExecutionException::with_cause(
            message_with_stack.clone(),
            &message_with_stack,
            Some(self),
            /* catastrophe= */ true,
            Some(make_detailed_exit_code(&message_with_stack)),
        ))
    }
}

// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:306 StarlarkMapActionTemplate.makeDetailedExitCode
fn make_detailed_exit_code(message: &str) -> FailureDetail {
    FailureDetail {
        message: message.to_owned(),
        category: Some(Category::Execution(failure_details::Execution {
            code: failure_details::execution::Code::PersistentActionOutputDirectoryCreationFailure
                as i32,
        })),
    }
}

/// The DEBUG events of `print()` in the implementation.
// Java: com/google/devtools/build/lib/events/Event.java:425 Event.makeDebugPrintHandler
fn replay_events(events: &blaze_starlark::thread::CollectingEvents, handler: &dyn EventHandler) {
    for e in events.take() {
        let location = e
            .location
            .as_ref()
            .map(|l| blaze_events::Location::new(l.file.clone(), l.line as i32, l.column as i32));
        let event = match e.kind {
            "DEBUG" => blaze_events::Event::debug_at(location, e.message),
            "WARNING" => blaze_events::Event::warn_at(location, e.message),
            _ => blaze_events::Event::error_at(location, e.message),
        };
        handler.handle(&event);
    }
}

/// What the implementation call produced before the module was frozen.
struct ImplementationRuns {
    runs: Vec<PendingRun>,
    frozen: starlark::environment::FrozenModule,
}

impl ActionTemplate for StarlarkMapActionTemplate {
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:211 StarlarkMapActionTemplate.generateActionsForInputArtifacts
    fn generate_actions_for_input_artifacts(
        &self,
        input_tree_file_artifacts: Vec<Artifact>,
        artifact_owner: ActionLookupKeyRef,
        event_handler: &dyn EventHandler,
    ) -> Result<Vec<ActionRef>, ActionTemplateError> {
        let input_tree_artifacts_to_children =
            blaze_exec::actions::action_template::get_input_tree_artifacts_to_children(
                &input_tree_file_artifacts,
            );

        let events = Arc::new(blaze_starlark::thread::CollectingEvents::default());
        // StarlarkThread.create(mu, semantics, "map_directory implementation", symbolGenerator);
        // thread.setPrintHandler(Event.makeDebugPrintHandler(eventHandler))
        let thread = blaze_starlark::ThreadContext::new(
            blaze_starlark::thread::Phase::Other,
            self.parts.semantics.clone(),
            events.clone(),
        );
        let result: Result<ImplementationRuns, ImplementationFailure> =
            Module::with_temp_heap(|module| {
                let heap = module.heap();
                let keep_alive = heap.alloc(AnalysisKeepAlive::new());
                module.set_extra_value(keep_alive);
                // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTemplateContext.java:50 StarlarkTemplateContext.<init>
                let template_ctx = heap.alloc(StarlarkTemplateContext {
                    semantics: self.parts.semantics.clone(),
                    artifact_owner: artifact_owner.clone(),
                    output_directories: self.parts.output_directories.values().cloned().collect(),
                    spawn_action_builder: SpawnActionBuilder::from_builder(
                        &self.parts.spawn_action_builder,
                    ),
                    runs: Mutex::new(Vec::new()),
                });
                {
                    let mut eval = blaze_starlark::eval::new_evaluator(
                        &module,
                        &thread,
                        blaze_starlark::eval::EvaluationKind::Calls,
                        None,
                    );

                    let mut expanded_directories: Vec<(&str, ExpandedDirectory)> = Vec::new();
                    for (key, input_directory) in &self.parts.input_directories {
                        let children = input_tree_artifacts_to_children
                            .get(input_directory)
                            .cloned()
                            .unwrap_or_default();
                        expanded_directories.push((
                            key.as_str(),
                            ExpandedDirectory::new(input_directory.clone(), children),
                        ));
                    }
                    // Dict.immutableCopyOf(expandedDirectories): an immutable dict (a mutation fails
                    // with "trying to mutate a frozen dict value"), on the module's frozen heap.
                    let input_directories_value = module
                        .frozen_heap()
                        .alloc(AllocDict(expanded_directories))
                        .to_value();
                    let implementation =
                        blaze_starlark::eval::frozen_into(&module, &self.implementation);
                    let named: Vec<(&str, Value)> = vec![
                        (INPUT_DIRECTORIES_KEY, input_directories_value),
                        (
                            OUTPUT_DIRECTORIES_KEY,
                            blaze_starlark::eval::frozen_into(&module, &self.output_directories),
                        ),
                        (
                            ADDITIONAL_INPUTS_KEY,
                            blaze_starlark::eval::frozen_into(&module, &self.additional_inputs),
                        ),
                        (
                            TOOLS_KEY,
                            blaze_starlark::eval::frozen_into(&module, &self.tools),
                        ),
                        (
                            ADDITIONAL_PARAMS_KEY,
                            blaze_starlark::eval::frozen_into(&module, &self.additional_params),
                        ),
                    ];
                    let return_value = eval
                        .eval_function(implementation, &[template_ctx], &named)
                        .map_err(|e| {
                            let e = blaze_starlark::EvalError::from_starlark(&e);
                            // Java catches only `EvalException`: an InterruptedException (here a
                            // cancelled evaluation) leaves the expansion as the interrupt.
                            if e.kind == blaze_starlark::error::EvalErrorKind::Cancelled {
                                ImplementationFailure::Cancelled
                            } else {
                                ImplementationFailure::Eval(e.message_with_stack())
                            }
                        })?;
                    if !return_value.is_none() {
                        // Starlark.errorf(...), caught below as an EvalException without a call
                        // stack: getMessageWithStack() is the message.
                        // Java: net/starlark/java/eval/EvalException.java:151 EvalException.getMessageWithStack
                        let name = starlark::eval::DefModule::def_name(implementation)
                            .expect("the implementation is a StarlarkFunction");
                        let location = starlark::eval::DefModule::callable_location(implementation)
                            .map(|span| blaze_starlark::Location::of_span_start(&span))
                            .unwrap_or_else(blaze_starlark::Location::builtin);
                        return Err(ImplementationFailure::Eval(format!(
                            "actions.map_directory() implementation {name} at {location} may not \
                         return a non-None value (got {})",
                            return_value.to_repr()
                        )));
                    }
                }
                // context.getActions(); context.close() (the module is dropped below).
                // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTemplateContext.java:156 StarlarkTemplateContext.getActions
                // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTemplateContext.java:160 StarlarkTemplateContext.close
                let runs = std::mem::take(
                    &mut *template_ctx
                        .downcast_ref::<StarlarkTemplateContext>()
                        .expect("template context")
                        .runs
                        .lock(),
                );
                let frozen = module.freeze().map_err(|e| {
                    ImplementationFailure::Eval(format!(
                        "internal error: freezing the action template module: {e:?}"
                    ))
                })?;
                Ok(ImplementationRuns { runs, frozen })
            });
        replay_events(&events, event_handler);
        let ImplementationRuns { runs, frozen } = match result {
            Ok(r) => r,
            Err(ImplementationFailure::Eval(message_with_stack)) => {
                return Err(self.eval_failure(message_with_stack));
            }
            Err(ImplementationFailure::Cancelled) => return Err(ActionTemplateError::Interrupted),
        };
        let keep_alive = frozen
            .owned_extra_value()
            .expect("the keep-alive list is the module's extra value");
        let mut actions: Vec<ActionRef> = Vec::with_capacity(runs.len());
        for run in runs {
            let PendingRun {
                mut builder,
                command_line,
            } = run;
            // StarlarkActionFactory.buildCommandLine(builder, arguments, repoMappingSupplier)
            for part in command_line {
                match part {
                    CommandLinePart::Strings(strings) => {
                        builder.add_command_line(blaze_actions::actions::command_line::of(strings));
                    }
                    CommandLinePart::Args(args_part) => {
                        let built = match args_part {
                            crate::starlark::thread_payload::PendingArgs::Built(built) => built,
                            crate::starlark::thread_payload::PendingArgs::Deferred(index) => {
                                let args = FrozenAnalysisKeepAlive::get_owned(&keep_alive, index);
                                build_args(&args, &mut || self.repo_mapping.clone())
                                    .expect("frozen Args")
                            }
                        };
                        builder.add_command_line_with_param_file(
                            built.command_line,
                            built.param_file_info,
                        );
                    }
                }
            }
            // actions.add(builder.buildForStarlarkActionTemplate(actionOwner))
            actions.push(Arc::new(
                builder.build_for_starlark_action_template(self.get_owner().clone()),
            ));
        }
        if let Err(e) = Self::check_action_outputs_artifact_owner(&actions, &artifact_owner) {
            return Err(ActionTemplateError::ActionConflict(ActionConflictPayload(
                Arc::new(e),
            )));
        }
        Ok(actions)
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:427 StarlarkMapActionTemplate.getInputTreeArtifacts
    fn get_input_tree_artifacts(&self) -> Vec<Artifact> {
        self.parts.input_directories.values().cloned().collect()
    }
}

impl Action for StarlarkMapActionTemplate {
    fn java_class_name(&self) -> Option<&'static str> {
        Some("com.google.devtools.build.lib.analysis.actions.StarlarkMapActionTemplate")
    }

    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:377 StarlarkMapActionTemplate.getMnemonic
    fn get_mnemonic(&self) -> String {
        INTERNAL_MAP_ACTION_TEMPLATE_MNEMONIC.to_owned()
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:318 StarlarkMapActionTemplate.computeKey
    fn compute_key(
        &self,
        action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        fp: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        // Already contains input_directories, additional_inputs and tools.
        action_key_context.add_nested_set_to_fingerprint(fp, &self.parts.all_inputs)?;
        // addMapToFingerprint(actionKeyContext, fp, outputDirectories)
        // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:343 StarlarkMapActionTemplate.addMapToFingerprint
        for (key, artifact) in &self.parts.output_directories {
            fp.add_string(key);
            fp.add_path_fragment(artifact.get_exec_path());
        }
        // addMapToFingerprint(actionKeyContext, fp, additionalParams)
        for (key, value) in &self.parts.additional_params_key {
            fp.add_string(key);
            match value {
                ParamKeyPart::Bool(b) => {
                    fp.add_boolean(*b);
                }
                ParamKeyPart::Int(i) => {
                    fp.add_int(*i);
                }
                ParamKeyPart::Str(s) => {
                    fp.add_string(s);
                }
            }
        }
        fp.add_string_map(
            self.parts
                .execution_requirements
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str())),
        );
        fp.add_string(&self.get_mnemonic());
        fp.add_string(&self.parts.expanded_actions_mnemonic);
        path_mappers::add_to_fingerprint(
            &self.get_mnemonic(),
            &IndexMap::new(),
            &NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            action_key_context,
            self.parts.output_paths_mode,
            fp,
        )?;
        self.parts.env.add_to(fp);
        fp.add_string(&self.parts.implementation_name);
        fp.add_bytes(&self.parts.bzl_transitive_digest);
        Ok(())
    }

    /// An `ActionTemplate` is an `ActionAnalysisMetadata`, not an `ActionExecutionMetadata`.
    fn is_action_execution_metadata(&self) -> bool {
        false
    }

    /// Not an `AbstractAction`, so not an `ActionApi`.
    fn is_action_api(&self) -> bool {
        false
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:382 StarlarkMapActionTemplate.isShareable
    fn is_shareable(&self) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:387 StarlarkMapActionTemplate.getTools
    fn get_tools(&self) -> NestedSet<Artifact> {
        self.parts.tools_ns.clone()
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:392 StarlarkMapActionTemplate.getSchedulingDependencies
    fn get_scheduling_dependencies(&self) -> NestedSet<Artifact> {
        NestedSetBuilder::empty_set(Order::STABLE_ORDER)
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:407 StarlarkMapActionTemplate.getOriginalInputs
    fn get_original_inputs(&self) -> NestedSet<Artifact> {
        self.parts.all_inputs.clone()
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:417 StarlarkMapActionTemplate.getMandatoryInputs
    fn get_mandatory_inputs(&self) -> NestedSet<Artifact> {
        self.parts.all_inputs.clone()
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:412 StarlarkMapActionTemplate.getMandatoryOutputs
    fn get_mandatory_outputs(&self) -> Vec<Artifact> {
        Vec::new()
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:432 StarlarkMapActionTemplate.getInputFilesForExtraAction
    fn get_input_files_for_extra_action(&self) -> Option<NestedSet<Artifact>> {
        Some(NestedSetBuilder::empty_set(Order::STABLE_ORDER))
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:438 StarlarkMapActionTemplate.getClientEnvironmentVariables
    fn get_client_environment_variables(&self) -> Vec<String> {
        Vec::new()
    }

    // Java: com/google/devtools/build/lib/actions/ActionTemplate.java:99 ActionTemplate.getPrimaryInput
    fn get_primary_input(&self) -> Option<Artifact> {
        Some(self.get_input_tree_artifacts()[0].clone())
    }

    // Java: com/google/devtools/build/lib/actions/ActionTemplate.java:109 ActionTemplate.getExecProperties
    fn get_exec_properties(&self) -> IndexMap<String, String> {
        IndexMap::new()
    }

    // Java: com/google/devtools/build/lib/actions/ActionTemplate.java:115 ActionTemplate.getExecutionPlatform
    fn get_execution_platform(&self) -> Option<PlatformInfoRef> {
        None
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:371 StarlarkMapActionTemplate.prettyPrint
    fn pretty_print(&self) -> String {
        pretty_print(self.parts.output_directories.values())
    }

    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:443 StarlarkMapActionTemplate.describe
    fn describe(&self) -> String {
        let inputs: Vec<String> = self
            .get_input_tree_artifacts()
            .iter()
            .map(|a| a.to_string())
            .collect();
        format!("Expanding [{}] into actions.", inputs.join(", "))
    }

    fn to_string_java(&self) -> String {
        // Object.toString is not overridden: the class name and identity hash.
        // PORT: the identity hash is not reproduced; the pretty form is shown.
        self.pretty_print()
    }
}

// -------------------------------------------------------------------------------------------
// ExpandedDirectory

/// Represents a directory that has been expanded at execution time.
///
/// This is used to access the files within this directory that were previously generated by
/// other actions.
// Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:459 StarlarkMapActionTemplate.ExpandedDirectory
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct ExpandedDirectory {
    #[allocative(skip)]
    directory: Artifact,
    #[allocative(skip)]
    children: Vec<Artifact>,
}

starlark_simple_value!(ExpandedDirectory);

impl ExpandedDirectory {
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:462 StarlarkMapActionTemplate.ExpandedDirectory.<init>
    pub fn new(directory: Artifact, children: Vec<Artifact>) -> ExpandedDirectory {
        blaze_util::check_argument!(directory.is_tree_artifact());
        ExpandedDirectory {
            directory,
            children,
        }
    }
}

impl fmt::Display for ExpandedDirectory {
    // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:479 StarlarkMapActionTemplate.ExpandedDirectory.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let children: Vec<String> = self
            .children
            .iter()
            .map(|c| StarlarkFile::new(c.clone()).to_string())
            .collect();
        write!(
            f,
            "ExpandedDirectory(directory = {}, children = [{}])",
            StarlarkFile::new(self.directory.clone()),
            children.join(", ")
        )
    }
}

// Java: com/google/devtools/build/lib/starlarkbuildapi/ExpandedDirectoryApi.java:28 ExpandedDirectoryApi
#[starlark_value(type = "ExpandedDirectory")]
impl<'v> StarlarkValue<'v> for ExpandedDirectory {
    fn get_attr(&self, attribute: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        match attribute {
            // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:473 StarlarkMapActionTemplate.ExpandedDirectory.getDirectory
            "directory" => Some(heap.alloc(StarlarkFile::new(self.directory.clone()))),
            // Java: com/google/devtools/build/lib/analysis/actions/StarlarkMapActionTemplate.java:468 StarlarkMapActionTemplate.ExpandedDirectory.children
            "children" => {
                let children: Vec<Value> = self
                    .children
                    .iter()
                    .map(|c| heap.alloc(StarlarkFile::new(c.clone())))
                    .collect();
                Some(starlark::values::list::alloc_immutable_list(
                    heap, &children,
                ))
            }
            _ => None,
        }
    }

    fn has_attr(&self, attribute: &str, _heap: Heap<'v>) -> bool {
        matches!(attribute, "directory" | "children")
    }

    fn dir_attr(&self) -> Vec<String> {
        vec!["children".to_owned(), "directory".to_owned()]
    }
}

// -------------------------------------------------------------------------------------------
// StarlarkTemplateContext

/// A `template_ctx.run` call: the action's builder with everything but the command lines, which
/// are built once the module is frozen.
struct PendingRun {
    builder: SpawnActionBuilder,
    command_line: Vec<CommandLinePart>,
}

/// The `template_ctx` argument of a `map_directory` implementation.
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTemplateContext.java:40 StarlarkTemplateContext
#[derive(ProvidesStaticType, NoSerialize, Allocative)]
pub struct StarlarkTemplateContext {
    #[allocative(skip)]
    semantics: Arc<StarlarkSemantics>,
    #[allocative(skip)]
    artifact_owner: ActionLookupKeyRef,
    #[allocative(skip)]
    output_directories: Vec<Artifact>,
    /// The template's `spawnActionBuilder`, copied for each `run` (`newSpawnActionBuilder`).
    #[allocative(skip)]
    spawn_action_builder: SpawnActionBuilder,
    /// `actions` (the builder of the expanded actions), the `run` calls in order.
    #[allocative(skip)]
    runs: Mutex<Vec<PendingRun>>,
}

starlark_simple_value!(StarlarkTemplateContext);

impl fmt::Debug for StarlarkTemplateContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StarlarkTemplateContext")
    }
}

impl fmt::Display for StarlarkTemplateContext {
    // StarlarkValue.repr (not overridden).
    // Java: net/starlark/java/eval/StarlarkValue.java:50 StarlarkValue.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "<unknown object com.google.devtools.build.lib.analysis.starlark.StarlarkTemplateContext>",
        )
    }
}

#[starlark_value(type = "template_ctx")]
impl<'v> StarlarkValue<'v> for StarlarkTemplateContext {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("template_ctx", template_ctx_methods);
        Some(RES.methods())
    }
}

fn template_ctx<'v>(this: Value<'v>) -> &'v StarlarkTemplateContext {
    this.downcast_ref::<StarlarkTemplateContext>()
        .expect("template_ctx method on another value")
}

#[starlark_module]
fn template_ctx_methods(builder: &mut MethodsBuilder) {
    /// Declares that the implementation creates a file with the given filename within the
    /// specified directory.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTemplateContext.java:138 StarlarkTemplateContext.declareFile
    // Java: com/google/devtools/build/lib/starlarkbuildapi/StarlarkTemplateContextApi.java:38 StarlarkTemplateContextApi.declareFile
    fn declare_file<'v>(
        this: Value<'v>,
        #[starlark(require = pos)] filename: &str,
        #[starlark(require = named)] directory: Value<'v>,
    ) -> starlark::Result<StarlarkFile> {
        let ctx = template_ctx(this);
        let Some(directory) = artifact_from_value(directory) else {
            return Err(param_type_error(
                "declare_file",
                "directory",
                directory,
                "File",
            ));
        };
        if !ctx.output_directories.contains(&directory) {
            return Err(errorf(format!(
                "Cannot declare file `{filename}` in non-output directory {directory}"
            )));
        }
        // TreeFileArtifact.createTemplateExpansionOutput(SpecialArtifact.cast(directory, TREE,
        // "directory"), PathFragment.create(filename), artifactOwner)
        Ok(StarlarkFile::new(
            Artifact::create_template_expansion_output(
                &directory,
                PathFragment::create(filename),
                ctx.artifact_owner.clone(),
            ),
        ))
    }

    /// Returns an Args object that can be used to build memory-efficient command lines.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTemplateContext.java:151 StarlarkTemplateContext.args
    // Java: com/google/devtools/build/lib/starlarkbuildapi/StarlarkTemplateContextApi.java:59 StarlarkTemplateContextApi.args
    fn args<'v>(this: Value<'v>, eval: &mut Evaluator<'v, '_, '_>) -> starlark::Result<Value<'v>> {
        let ctx = template_ctx(this);
        Ok(new_args(eval.heap(), ctx.semantics.clone()))
    }

    /// Creates an action that runs an executable.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTemplateContext.java:65 StarlarkTemplateContext.run
    // Java: com/google/devtools/build/lib/starlarkbuildapi/StarlarkTemplateContextApi.java:65 StarlarkTemplateContextApi.run
    fn run<'v>(
        this: Value<'v>,
        #[starlark(require = named)] outputs: Value<'v>,
        #[starlark(require = named, default = starlark::values::list::AllocList::EMPTY)]
        inputs: Value<'v>,
        #[starlark(require = named)] executable: Value<'v>,
        #[starlark(require = named, default = NoneType)] tools: Value<'v>,
        #[starlark(require = named, default = starlark::values::list::AllocList::EMPTY)]
        arguments: Value<'v>,
        #[starlark(require = named, default = NoneOr::None)] progress_message: NoneOr<&str>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        // The interpreter's @Param checks, in declaration order.
        if !is_sequence(outputs) {
            return Err(param_type_error("run", "outputs", outputs, "sequence"));
        }
        if !(is_sequence(inputs) || Depset::from_value(inputs).is_some()) {
            return Err(param_type_error(
                "run",
                "inputs",
                inputs,
                "sequence or depset",
            ));
        }
        if !(artifact_from_value(executable).is_some()
            || executable.unpack_str().is_some()
            || files_to_run_provider_from_value(executable).is_some())
        {
            return Err(param_type_error(
                "run",
                "executable",
                executable,
                "File, string, or FilesToRunProvider",
            ));
        }
        if !(tools.is_none() || is_sequence(tools) || Depset::from_value(tools).is_some()) {
            return Err(param_type_error(
                "run",
                "tools",
                tools,
                "sequence, depset, or NoneType",
            ));
        }
        if !is_sequence(arguments) {
            return Err(param_type_error("run", "arguments", arguments, "sequence"));
        }
        let ctx = template_ctx(this);

        // newSpawnActionBuilder().addOutputs(Sequence.cast(outputs, Artifact.class, "outputs"))
        // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTemplateContext.java:134 StarlarkTemplateContext.newSpawnActionBuilder
        let mut builder = SpawnActionBuilder::from_builder(&ctx.spawn_action_builder);
        builder.add_outputs(sequence_cast_artifacts(outputs, "outputs", eval)?);

        // The only other type is NoneType, which if specified will use the default progress
        // message of an action.
        if let NoneOr::Other(progress_message) = progress_message {
            builder.set_progress_message_from_starlark(progress_message);
        }

        let command_line = build_command_line(&sequence_elements(arguments, eval)?, eval)?;

        if is_sequence(inputs) {
            builder.add_inputs(sequence_cast_artifacts(inputs, "inputs", eval)?);
        } else if Depset::from_value(inputs).is_some() {
            builder.add_transitive_inputs(&depset_cast_artifacts(inputs, "inputs")?);
        } else {
            return Err(errorf(format!(
                "Expected a list or depset but got {}",
                inputs.get_type()
            )));
        }
        if let Some(executable) = artifact_from_value(executable) {
            builder.set_executable(executable);
        } else if let Some(files_to_run) = files_to_run_provider_from_value(executable) {
            builder.set_executable_files_to_run(
                files_to_run.get_executable().cloned(),
                files_to_run.get_files_to_run(),
            );
        } else {
            return Err(errorf(format!(
                "Expected a File or FilesToRunProvider but got {}",
                executable.get_type()
            )));
        }

        if !tools.is_none() {
            let tools: Vec<Value<'v>> = if is_sequence(tools) {
                sequence_elements(tools, eval)?
            } else if Depset::from_value(tools).is_some() {
                depset_cast_artifacts(tools, "tools")?
                    .to_list()
                    .iter()
                    .cloned()
                    .map(|a| eval.heap().alloc(StarlarkFile::new(a)))
                    .collect()
            } else {
                return Err(errorf(format!(
                    "Expected a list or depset but got {}",
                    tools.get_type()
                )));
            };
            for tool_unchecked in tools {
                // We don't infer the associated FileToRunProvider(s) of the tool here, users
                // should pass it in explicitly.
                if let Some(artifact) = artifact_from_value(tool_unchecked) {
                    builder.add_tool(artifact);
                } else if let Some(files_to_run) = files_to_run_provider_from_value(tool_unchecked)
                {
                    builder.add_transitive_tools(files_to_run.get_files_to_run());
                } else if Depset::from_value(tool_unchecked).is_some() {
                    builder.add_transitive_tools(&depset_cast_artifacts(tool_unchecked, "tools")?);
                } else {
                    return Err(errorf(format!(
                        "Expected a File, FilesToRunProvider or Depset but got {}",
                        tool_unchecked.get_type()
                    )));
                }
            }
        }

        // actions.add(builder.buildForStarlarkActionTemplate(actionOwner)): built once the
        // module is frozen (the command lines need frozen Args).
        ctx.runs.lock().push(PendingRun {
            builder,
            command_line,
        });
        Ok(NoneType)
    }
}

/// How running the implementation failed: an `EvalException` (its message with the stack) or a
/// cancelled evaluation (Java's `InterruptedException`).
enum ImplementationFailure {
    Eval(String),
    Cancelled,
}
