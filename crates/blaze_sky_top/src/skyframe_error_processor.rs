//! Port of `skyframe/SkyframeErrorProcessor.java` and of
//! `analysis/ViewCreationFailedException.java`: `processErrors` without the execution phase
//! (`process_analysis_errors`, the path without merged analysis and execution) and with it
//! (`process_errors_with_execution`, Skymeld: the `BuildDriverKey`s, the completion keys,
//! `TopLevelConflictException`, the effective error key), and the execution-phase helpers
//! (`rethrow`, the execution exit codes, `isExecutionCycle`).
//!
//! PORT: `processResult` of the evaluation that builds the artifacts without merged analysis and
//! execution (`SkyframeBuilder.buildArtifacts`) is the build command's `process_execution_errors`
//! (blaze_runtime `commands/build.rs`), which calls `rethrow` here.

use std::sync::Arc;

use crate::java_result_map_order::TopLevelArtifactContextFlags;

use blaze_analysis::aspect_key_creator::{
    ASPECT, AspectKey, TOP_LEVEL_ASPECTS, TopLevelAspectsKey,
};
use blaze_analysis::configured_target_key::{CONFIGURED_TARGET, ConfiguredTargetKey};
use blaze_bzlmod_model::ExternalDepsException;
use blaze_cmdline::Label;
use blaze_events::{Event, ExtendedEventHandler};
use blaze_exec::actions::action_execution::ActionExecutionException;
use blaze_packages::exceptions::{
    DetailedExitCode as PackagesDetailedExitCode, NoSuchPackageException, NoSuchTargetException,
    NoSuchThingException,
};
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use blaze_sky_analysis::aspect_function::AspectFunctionException;
use blaze_sky_analysis::load_aspects_function::TopLevelAspectsDetailsBuildFailedException;
use blaze_sky_analysis::producers::errors::{
    AspectCreationException, Cause, ConfiguredTargetFunctionException,
    ConfiguredValueCreationException, configuration_id_of_key,
};
use blaze_sky_analysis::toplevel_starlark_aspect_function::TopLevelStarlarkAspectFunctionException;
use blaze_sky_loading::bzl_load::BzlLoadFailedException;
use blaze_sky_loading::transitive_target::{TRANSITIVE_TARGET, TransitiveTargetKey};
use blaze_skyframe::{CycleInfo, ErrorInfo, EvaluationResult, SkyError, SkyKey};
use blaze_util::check_state;
use indexmap::IndexSet;

use crate::action_conflict_exception::{ActionConflictException, ActionConflicts};
use crate::analysis_failure_event::{AnalysisFailureEvent, AnalysisRootCause, LoadingFailureEvent};
use crate::cycles_reporter::CyclesReporter;

/// An exception indicating that there was a problem during the view construction (loading and
/// analysis phases) for one or more targets, that the configured target graph could not be
/// successfully constructed, and that a build cannot be started.
// Java: com/google/devtools/build/lib/analysis/ViewCreationFailedException.java:26 ViewCreationFailedException
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct ViewCreationFailedException {
    message: String,
    failure_detail: FailureDetail,
}

impl ViewCreationFailedException {
    // Java: com/google/devtools/build/lib/analysis/ViewCreationFailedException.java:30 ViewCreationFailedException.<init>
    pub fn new(message: impl Into<String>, failure_detail: FailureDetail) -> Self {
        ViewCreationFailedException {
            message: message.into(),
            failure_detail,
        }
    }

    /// `ViewCreationFailedException(String message, FailureDetail failureDetail, Throwable
    /// cause)`; `cause_message` is `cause.getMessage()`.
    // Java: com/google/devtools/build/lib/analysis/ViewCreationFailedException.java:35 ViewCreationFailedException.<init>
    pub fn with_cause(
        message: impl Into<String>,
        failure_detail: FailureDetail,
        cause_message: Option<&str>,
    ) -> Self {
        ViewCreationFailedException {
            message: Self::combine_messages(message.into(), cause_message),
            failure_detail,
        }
    }

    /// `ViewCreationFailedException(FailureDetail failureDetail, Throwable cause)`: the message
    /// is the cause's.
    // Java: com/google/devtools/build/lib/analysis/ViewCreationFailedException.java:40 ViewCreationFailedException.<init>
    pub fn of_cause(failure_detail: FailureDetail, cause_message: impl Into<String>) -> Self {
        ViewCreationFailedException {
            message: cause_message.into(),
            failure_detail,
        }
    }

    pub fn get_message(&self) -> &str {
        &self.message
    }

    // Java: com/google/devtools/build/lib/analysis/ViewCreationFailedException.java:45 ViewCreationFailedException.getFailureDetail
    pub fn get_failure_detail(&self) -> &FailureDetail {
        &self.failure_detail
    }

    // Java: com/google/devtools/build/lib/analysis/ViewCreationFailedException.java:49 ViewCreationFailedException.combineMessages
    fn combine_messages(message: String, cause_message: Option<&str>) -> String {
        match cause_message {
            // isNullOrEmpty(cause.getMessage())
            None | Some("") => message,
            Some(cause_message) => format!("{}: {}", message, cause_message),
        }
    }
}

/// Indicates if there are errors with the various phases, and an exception to be thrown to halt
/// the build, in case of --nokeep_going.
///
/// The various attributes will be used later on to construct the FailureDetail in
/// `BuildView.createAnalysisFailureDetail`.
///
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:116 SkyframeErrorProcessor.ErrorProcessingResult
// (`newBuilder()` is `Default`, and the aggregating builder is the value itself.)
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:126 SkyframeErrorProcessor.ErrorProcessingResult.newBuilder
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:160 SkyframeErrorProcessor.ErrorProcessingResult.AggregatingBuilder.build
// PORT: skipped, a private constructor of a static class: SkyframeErrorProcessor.<init>
// PORT: skipped, BuildViewTestCase only (inBuildViewTest: no event bus): SkyframeErrorProcessor.isValidErrorKeyType
#[derive(Debug, Default)]
pub struct ErrorProcessingResult {
    /// Whether there are loading errors.
    has_loading_error: bool,
    /// Whether there are analysis errors.
    has_analysis_error: bool,
    /// The action conflicts encountered during analysis.
    action_conflicts: ActionConflicts,
    /// The detailed exit code for execution errors: `None` if the result had no errors or the
    /// errors were all analysis errors.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:155 SkyframeErrorProcessor.ErrorProcessingResult.AggregatingBuilder.setExecutionDetailedExitCode
    execution_detailed_exit_code: Option<blaze_util::DetailedExitCode>,
    /// `aspectKeysForConflictReporting`: the aspect keys of the intra-aspect action conflicts.
    aspect_keys_for_conflict_reporting: Vec<blaze_actions::ActionLookupKeyRef>,
}

impl ErrorProcessingResult {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:136 SkyframeErrorProcessor.ErrorProcessingResult.aspectKeysForConflictReporting
    pub fn aspect_keys_for_conflict_reporting(&self) -> &[blaze_actions::ActionLookupKeyRef] {
        &self.aspect_keys_for_conflict_reporting
    }

    pub fn has_loading_error(&self) -> bool {
        self.has_loading_error
    }

    pub fn has_analysis_error(&self) -> bool {
        self.has_analysis_error
    }

    pub fn action_conflicts(&self) -> &ActionConflicts {
        &self.action_conflicts
    }

    pub fn execution_detailed_exit_code(&self) -> Option<&blaze_util::DetailedExitCode> {
        self.execution_detailed_exit_code.as_ref()
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:140 SkyframeErrorProcessor.ErrorProcessingResult.AggregatingBuilder.aggregateSingleResult
    fn aggregate_single_result(
        &mut self,
        individual_error_processing_result: IndividualErrorProcessingResult,
    ) {
        self.has_loading_error =
            self.has_loading_error || individual_error_processing_result.is_loading_error();
        self.has_analysis_error =
            self.has_analysis_error || individual_error_processing_result.is_analysis_error();
        self.action_conflicts
            .put_all(&individual_error_processing_result.action_conflicts);
        self.execution_detailed_exit_code =
            blaze_util::DetailedExitCode::choose_more_important_with_first_if_tie(
                self.execution_detailed_exit_code.take(),
                individual_error_processing_result.execution_detailed_exit_code,
            );
        if let Some(aspect_key) =
            individual_error_processing_result.aspect_key_for_conflict_reporting
            && !self
                .aspect_keys_for_conflict_reporting
                .contains(&aspect_key)
        {
            self.aspect_keys_for_conflict_reporting.push(aspect_key);
        }
    }
}

/// Represents the information around one single error in the build. These are the building
/// blocks for the final `ErrorProcessingResult`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:176 SkyframeErrorProcessor.IndividualErrorProcessingResult
// (`create(...)` is the struct literal.)
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:200 SkyframeErrorProcessor.IndividualErrorProcessingResult.create
struct IndividualErrorProcessingResult {
    action_conflicts: ActionConflicts,
    execution_detailed_exit_code: Option<blaze_util::DetailedExitCode>,
    /// `NestedSet<Cause>`, flattened.
    analysis_root_causes: Vec<AnalysisRootCause>,
    /// PORT: an `ImmutableSet` copy of a `HashSet<Label>` in Java, whose iteration order (the
    /// order of the `LoadingFailureEvent`s) is not reproduced; insertion order here.
    loading_root_causes: IndexSet<Label>,
    aspect_key_for_conflict_reporting: Option<blaze_actions::ActionLookupKeyRef>,
}

impl IndividualErrorProcessingResult {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:187 SkyframeErrorProcessor.IndividualErrorProcessingResult.isActionConflictError
    fn is_action_conflict_error(&self) -> bool {
        !self.action_conflicts.is_empty()
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:191 SkyframeErrorProcessor.IndividualErrorProcessingResult.isLoadingError
    fn is_loading_error(&self) -> bool {
        !self.loading_root_causes.is_empty()
    }

    /// This is true for all non-execution errors: including loading & action conflict errors.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:196 SkyframeErrorProcessor.IndividualErrorProcessingResult.isAnalysisError
    fn is_analysis_error(&self) -> bool {
        self.execution_detailed_exit_code.is_none()
    }
}

/// The Java class of an exception at a top-level key, as far as `SkyframeErrorProcessor`
/// distinguishes classes.
enum AnalysisException<'a> {
    /// `ActionConflictException`.
    ActionConflict(&'a ActionConflictException),
    /// `ConfiguredValueCreationException`.
    ConfiguredValueCreation(&'a ConfiguredValueCreationException),
    /// `NoSuchThingException` (`NoSuchPackageException`, `NoSuchTargetException`).
    NoSuchThing(PackagesDetailedExitCode),
    /// `ExternalDepsException`.
    ExternalDeps(&'a ExternalDepsException),
    /// `BzlLoadFailedException` (a `SaneAnalysisException`).
    BzlLoadFailed(&'a BzlLoadFailedException),
    /// `AspectCreationException` (a `SaneAnalysisException`).
    AspectCreation(&'a AspectCreationException),
    /// `TopLevelAspectsDetailsBuildFailedException` (a `SaneAnalysisException`).
    TopLevelAspectsDetailsBuildFailed(&'a TopLevelAspectsDetailsBuildFailedException),
    /// `ExecGroupCollection.InvalidExecGroupException` (a `SaneAnalysisException`), carried by
    /// its message.
    InvalidExecGroup(&'a str),
    /// `RegisteredExecutionPlatformsFunction.InvalidExecutionPlatformLabelException` (a
    /// `SaneAnalysisException`), a kind of the ported `ToolchainException`.
    InvalidExecutionPlatformLabel(&'a blaze_analysis::toolchains::ToolchainException),
    /// `TopLevelConflictException` (Skymeld's `BuildDriverFunction`).
    TopLevelConflict(&'a crate::top_level_conflict_exception::TopLevelConflictException),
    /// `TargetCompatibilityCheckException` (a `SaneAnalysisException`; Skymeld's
    /// `BuildDriverFunction`).
    TargetCompatibilityCheck(
        &'a blaze_analysis::constraints::top_level_constraint_semantics::TargetCompatibilityCheckException,
    ),
    /// Any other class.
    Other,
}

/// PORT: Java tests the exception's class (`instanceof`). `ConfiguredTargetFunction`'s wrapper
/// exceptions (`ReportedException`, `UnreportedException`, `DependencyException`) are one Rust
/// enum, whose variants stand for the wrapped classes; so are `AspectFunction`'s
/// (`AspectFunctionException`) and `ToplevelStarlarkAspectFunction`'s. Of Java's
/// `SaneAnalysisException`s, `ConfiguredValueCreationException`, `ActionConflictException`,
/// `BzlLoadFailedException`, `AspectCreationException`,
/// `TopLevelAspectsDetailsBuildFailedException`, `InvalidExecGroupException` and
/// `InvalidExecutionPlatformLabelException` (a kind of `ToolchainException`) are recognised;
/// `InvalidPlatformException`, `TargetCompatibilityCheckException` and
/// `AnalysisFailurePropagationException` are not thrown to a top-level key by the ported
/// functions (their causes are wrapped in a `ConfiguredValueCreationException`).
fn classify<'a>(exception: &'a (dyn std::error::Error + 'static)) -> AnalysisException<'a> {
    if let Some(e) = exception.downcast_ref::<AspectFunctionException>() {
        return match e {
            AspectFunctionException::NoSuchThing(n) => {
                AnalysisException::NoSuchThing(n.get_detailed_exit_code())
            }
            AspectFunctionException::AspectCreation(e) => AnalysisException::AspectCreation(e),
            AspectFunctionException::ConfiguredValueCreation(e) => {
                AnalysisException::ConfiguredValueCreation(e)
            }
            AspectFunctionException::InvalidExecGroup(message) => {
                AnalysisException::InvalidExecGroup(message)
            }
            AspectFunctionException::ActionConflict(e) => AnalysisException::ActionConflict(e),
            // RuleErrorException is not a SaneAnalysisException.
            AspectFunctionException::RuleError(_) => AnalysisException::Other,
        };
    }
    if let Some(e) = exception.downcast_ref::<TopLevelStarlarkAspectFunctionException>() {
        return match e {
            // ActionConflictException.withAspectKeyInfo(e, aspectKey): an ActionConflictException.
            TopLevelStarlarkAspectFunctionException::ActionConflictWithAspectKeyInfo {
                cause,
                ..
            } => AnalysisException::ActionConflict(cause),
            TopLevelStarlarkAspectFunctionException::TopLevelAspectsDetailsBuildFailed(e) => {
                AnalysisException::TopLevelAspectsDetailsBuildFailed(e)
            }
        };
    }
    if let Some(e) = exception.downcast_ref::<AspectCreationException>() {
        return AnalysisException::AspectCreation(e);
    }
    if let Some(e) = exception.downcast_ref::<TopLevelAspectsDetailsBuildFailedException>() {
        return AnalysisException::TopLevelAspectsDetailsBuildFailed(e);
    }
    if let Some(e) = exception.downcast_ref::<ConfiguredTargetFunctionException>() {
        return match e {
            ConfiguredTargetFunctionException::Reported(c)
            | ConfiguredTargetFunctionException::Unreported(c) => {
                AnalysisException::ConfiguredValueCreation(c)
            }
            // `UnreportedException(ActionConflictException)`: a conflict inside one target.
            ConfiguredTargetFunctionException::ActionConflict(e) => {
                AnalysisException::ActionConflict(e)
            }
            ConfiguredTargetFunctionException::NoSuchThing(n) => {
                AnalysisException::NoSuchThing(n.get_detailed_exit_code())
            }
            ConfiguredTargetFunctionException::InconsistentNullConfig(_) => {
                AnalysisException::Other
            }
        };
    }
    if let Some(e) = exception.downcast_ref::<ConfiguredValueCreationException>() {
        return AnalysisException::ConfiguredValueCreation(e);
    }
    if let Some(e) = exception.downcast_ref::<ActionConflictException>() {
        return AnalysisException::ActionConflict(e);
    }
    if let Some(e) = exception.downcast_ref::<NoSuchThingException>() {
        return AnalysisException::NoSuchThing(e.get_detailed_exit_code());
    }
    if let Some(e) = exception.downcast_ref::<NoSuchPackageException>() {
        return AnalysisException::NoSuchThing(e.get_detailed_exit_code());
    }
    if let Some(e) = exception.downcast_ref::<NoSuchTargetException>() {
        return AnalysisException::NoSuchThing(e.get_detailed_exit_code());
    }
    if let Some(e) = exception.downcast_ref::<ExternalDepsException>() {
        return AnalysisException::ExternalDeps(e);
    }
    if let Some(e) = exception.downcast_ref::<BzlLoadFailedException>() {
        return AnalysisException::BzlLoadFailed(e);
    }
    if let Some(e) =
        exception.downcast_ref::<crate::top_level_conflict_exception::TopLevelConflictException>()
    {
        return AnalysisException::TopLevelConflict(e);
    }
    if let Some(e) = exception.downcast_ref::<
        blaze_analysis::constraints::top_level_constraint_semantics::TargetCompatibilityCheckException,
    >() {
        return AnalysisException::TargetCompatibilityCheck(e);
    }
    // Of the ToolchainException subclasses only InvalidExecutionPlatformLabelException is a
    // SaneAnalysisException (RegisteredExecutionPlatformsFunction.java:250-251).
    {
        use blaze_analysis::toolchains::{ToolchainException, ToolchainExceptionKind};
        if let Some(e) = exception.downcast_ref::<ToolchainException>()
            && e.kind() == ToolchainExceptionKind::InvalidExecutionPlatformLabel
        {
            return AnalysisException::InvalidExecutionPlatformLabel(e);
        }
    }
    AnalysisException::Other
}

/// `getClass().getName()` and `getMessage()` (`None` is Java's null) of an exception that can
/// sit at a top-level key, for the Rust types that name their Java class; `None` for any other
/// type. Each class was read at the pin (REMAINING row 49, step 0 table). The message is the
/// value's Display, which equals Java's `getMessage()` for every type listed, except where the
/// Java message is null: `new RuleErrorException()` and `InconsistentNullConfigException`.
fn java_class_and_message(
    cause: &(dyn std::error::Error + 'static),
) -> Option<(&'static str, Option<String>)> {
    use blaze_analysis::toolchains::toolchain_exception::{
        ToolchainException, ToolchainExceptionKind, no_such_thing_java_class_name,
    };
    use blaze_sky_loading::io::IOException;

    let message = || Some(cause.to_string());
    let no_such_thing =
        |n: &NoSuchThingException| (no_such_thing_java_class_name(n), Some(n.get_message()));
    // AspectFunctionException (AspectFunction.java:1059): one variant per wrapped Java class.
    if let Some(e) = cause.downcast_ref::<AspectFunctionException>() {
        return Some(match e {
            AspectFunctionException::NoSuchThing(n) => no_such_thing(n),
            AspectFunctionException::AspectCreation(_) => (
                "com.google.devtools.build.lib.skyframe.AspectCreationException",
                message(),
            ),
            AspectFunctionException::ConfiguredValueCreation(_) => (
                "com.google.devtools.build.lib.skyframe.ConfiguredValueCreationException",
                message(),
            ),
            AspectFunctionException::InvalidExecGroup(_) => (
                "com.google.devtools.build.lib.analysis.ExecGroupCollection$InvalidExecGroupException",
                message(),
            ),
            AspectFunctionException::ActionConflict(_) => (
                "com.google.devtools.build.lib.actions.ActionConflictException",
                message(),
            ),
            // RuleClass.ConfiguredTargetFactory.RuleErrorException (RuleClass.java:227).
            AspectFunctionException::RuleError(e) => (
                "com.google.devtools.build.lib.packages.RuleClass$ConfiguredTargetFactory$RuleErrorException",
                e.message.clone(),
            ),
        });
    }
    if let Some(e) = cause.downcast_ref::<ConfiguredTargetFunctionException>() {
        return Some(match e {
            ConfiguredTargetFunctionException::Reported(_)
            | ConfiguredTargetFunctionException::Unreported(_) => (
                "com.google.devtools.build.lib.skyframe.ConfiguredValueCreationException",
                message(),
            ),
            ConfiguredTargetFunctionException::ActionConflict(_) => (
                "com.google.devtools.build.lib.actions.ActionConflictException",
                message(),
            ),
            ConfiguredTargetFunctionException::NoSuchThing(n) => no_such_thing(n),
            // No constructor of the class sets a message (InconsistentNullConfigException.java:17).
            ConfiguredTargetFunctionException::InconsistentNullConfig(_) => (
                "com.google.devtools.build.lib.analysis.InconsistentNullConfigException",
                None,
            ),
        });
    }
    if let Some(e) = cause.downcast_ref::<TopLevelStarlarkAspectFunctionException>() {
        return Some(match e {
            // ActionConflictException.withAspectKeyInfo returns its subclass WithAspectKeyInfo
            // (ActionConflictException.java:89, :339).
            TopLevelStarlarkAspectFunctionException::ActionConflictWithAspectKeyInfo { .. } => (
                "com.google.devtools.build.lib.actions.ActionConflictException$WithAspectKeyInfo",
                message(),
            ),
            TopLevelStarlarkAspectFunctionException::TopLevelAspectsDetailsBuildFailed(_) => (
                "com.google.devtools.build.lib.skyframe.TopLevelAspectsDetailsBuildFailedException",
                message(),
            ),
        });
    }
    if let Some(n) = cause.downcast_ref::<NoSuchThingException>() {
        return Some(no_such_thing(n));
    }
    if let Some(e) = cause.downcast_ref::<NoSuchPackageException>() {
        return Some((e.kind().java_class_name(), message()));
    }
    if let Some(e) = cause.downcast_ref::<ToolchainException>() {
        let class = match e.kind() {
            ToolchainExceptionKind::InvalidPlatform => {
                "com.google.devtools.build.lib.skyframe.toolchains.PlatformLookupUtil$InvalidPlatformException"
            }
            ToolchainExceptionKind::InvalidConstraintValue => {
                "com.google.devtools.build.lib.skyframe.toolchains.ConstraintValueLookupUtil$InvalidConstraintValueException"
            }
            ToolchainExceptionKind::InvalidToolchainType => {
                "com.google.devtools.build.lib.skyframe.toolchains.ToolchainTypeLookupUtil$InvalidToolchainTypeException"
            }
            ToolchainExceptionKind::InvalidToolchainLabel => {
                "com.google.devtools.build.lib.skyframe.toolchains.RegisteredToolchainsFunction$InvalidToolchainLabelException"
            }
            ToolchainExceptionKind::InvalidExecutionPlatformLabel => {
                "com.google.devtools.build.lib.skyframe.toolchains.RegisteredExecutionPlatformsFunction$InvalidExecutionPlatformLabelException"
            }
            ToolchainExceptionKind::NoMatchingPlatform => {
                "com.google.devtools.build.lib.skyframe.toolchains.NoMatchingPlatformException"
            }
            ToolchainExceptionKind::UnresolvedToolchains => {
                "com.google.devtools.build.lib.skyframe.toolchains.ToolchainResolutionFunction$UnresolvedToolchainsException"
            }
            ToolchainExceptionKind::InvalidConfigurationDuringToolchainResolution => {
                "com.google.devtools.build.lib.skyframe.toolchains.SingleToolchainResolutionFunction$InvalidConfigurationDuringToolchainResolutionException"
            }
            ToolchainExceptionKind::TargetNotToolchain => {
                "com.google.devtools.build.lib.analysis.ResolvedToolchainContext$TargetNotToolchainException"
            }
            ToolchainExceptionKind::MissingToolchainTypeRequirement => {
                "com.google.devtools.build.lib.analysis.ResolvedToolchainContext$MissingToolchainTypeRequirementException"
            }
        };
        return Some((class, message()));
    }
    // The class the type records (an OS error gets the one the native layer picks).
    if let Some(e) = cause.downcast_ref::<IOException>() {
        return Some((e.java_class_name(), message()));
    }
    if let Some(e) =
        cause.downcast_ref::<blaze_sky_loading::project_function::ProjectFunctionException>()
    {
        return Some((e.java_class_name(), message()));
    }
    if let Some(e) = cause.downcast_ref::<blaze_sky_loading::exceptions::AlreadyReportedException>()
    {
        return Some((e.java_class(), message()));
    }
    if let Some(e) = cause.downcast_ref::<blaze_build_config::skyframe::ConfigurationError>() {
        use blaze_build_config::skyframe::ConfigurationError;
        let class = match e {
            ConfigurationError::InvalidConfiguration(_) => {
                "com.google.devtools.build.lib.analysis.config.InvalidConfigurationException"
            }
            ConfigurationError::OptionsParsing(_) => {
                "com.google.devtools.common.options.OptionsParsingException"
            }
            ConfigurationError::PlatformMapping(_) => {
                "com.google.devtools.build.lib.skyframe.config.PlatformMappingException"
            }
            ConfigurationError::StarlarkExecTransitionLoading(_) => {
                "com.google.devtools.build.lib.analysis.config.StarlarkExecTransitionLoader$StarlarkExecTransitionLoadingException"
            }
        };
        return Some((class, message()));
    }
    macro_rules! classes {
        ($($t:ty => $class:expr),* $(,)?) => {
            $(if cause.downcast_ref::<$t>().is_some() {
                return Some(($class, message()));
            })*
        };
    }
    classes! {
        AspectCreationException => "com.google.devtools.build.lib.skyframe.AspectCreationException",
        TopLevelAspectsDetailsBuildFailedException =>
            "com.google.devtools.build.lib.skyframe.TopLevelAspectsDetailsBuildFailedException",
        ConfiguredValueCreationException =>
            "com.google.devtools.build.lib.skyframe.ConfiguredValueCreationException",
        ActionConflictException => "com.google.devtools.build.lib.actions.ActionConflictException",
        NoSuchTargetException => "com.google.devtools.build.lib.packages.NoSuchTargetException",
        ExternalDepsException => "com.google.devtools.build.lib.bazel.bzlmod.ExternalDepsException",
        BzlLoadFailedException => "com.google.devtools.build.lib.skyframe.BzlLoadFailedException",
        crate::top_level_conflict_exception::TopLevelConflictException =>
            "com.google.devtools.build.lib.skyframe.TopLevelConflictException",
        blaze_analysis::constraints::top_level_constraint_semantics::TargetCompatibilityCheckException =>
            "com.google.devtools.build.lib.analysis.constraints.TopLevelConstraintSemantics$TargetCompatibilityCheckException",
        blaze_options::OptionsParsingException =>
            "com.google.devtools.common.options.OptionsParsingException",
        blaze_analysis::config::starlark_transition::TransitionException =>
            "com.google.devtools.build.lib.analysis.starlark.StarlarkTransition$TransitionException",
        blaze_cmdline::TargetParsingException =>
            "com.google.devtools.build.lib.cmdline.TargetParsingException",
        ActionExecutionException => "com.google.devtools.build.lib.actions.ActionExecutionException",
        blaze_sky_exec::artifact_function::SourceArtifactException =>
            "com.google.devtools.build.lib.skyframe.ArtifactFunction$SourceArtifactException",
        blaze_sky_exec::artifact_function::ArtifactNestedSetEvalException =>
            "com.google.devtools.build.lib.skyframe.ArtifactNestedSetFunction$ArtifactNestedSetEvalException",
        blaze_sky_exec::completion_function::InputFileErrorException =>
            "com.google.devtools.build.lib.actions.InputFileErrorException",
        blaze_sky_exec::completion_function::TopLevelOutputException =>
            "com.google.devtools.build.lib.actions.TopLevelOutputException",
        blaze_sky_exec::recursive_filesystem_traversal_function::RecursiveFilesystemTraversalException =>
            "com.google.devtools.build.lib.skyframe.RecursiveFilesystemTraversalFunction$RecursiveFilesystemTraversalException",
        blaze_sky_loading::bzl_compile::FailedIOException =>
            "com.google.devtools.build.lib.skyframe.BzlCompileFunction$FailedIOException",
        blaze_sky_loading::starlark_builtins::BuiltinsFailedException =>
            "com.google.devtools.build.lib.skyframe.StarlarkBuiltinsFunction$BuiltinsFailedException",
        blaze_sky_loading::ignored_subdirectories::InvalidIgnorePathException =>
            "com.google.devtools.build.lib.skyframe.IgnoredSubdirectoriesValue$InvalidIgnorePathException",
        blaze_sky_loading::repo_file::BadRepoFileException =>
            "com.google.devtools.build.lib.skyframe.RepoFileFunction$BadRepoFileException",
        blaze_sky_loading::repo_file::BadPackageArgsException =>
            "com.google.devtools.build.lib.skyframe.RepoPackageArgsFunction$BadPackageArgsException",
        blaze_packages::package::package_piece::NoSuchPackagePieceException =>
            "com.google.devtools.build.lib.packages.NoSuchPackagePieceException",
        blaze_sky_loading::package_pieces::NoSuchMacroInstanceException =>
            "com.google.devtools.build.lib.skyframe.MacroInstanceFunction$NoSuchMacroInstanceException",
        blaze_sky_loading::prepare_deps::PrepareDepsOfPatternException =>
            "com.google.devtools.build.lib.skyframe.PrepareDepsOfPatternFunction$PrepareDepsOfPatternException",
        blaze_sky_loading::project_function::UnexpectedProjectFileTypeException =>
            "com.google.devtools.build.lib.skyframe.ProjectFilesLookupFunction$UnexpectedProjectFileTypeException",
        blaze_repo_rules::bzlmod::vendor_file_function::BadVendorFileException =>
            "com.google.devtools.build.lib.bazel.bzlmod.VendorFileFunction$BadVendorFileException",
        blaze_repo_rules::bzlmod::vendor_file_function::IllegalStateException =>
            "java.lang.IllegalStateException",
    }
    // PORT: blaze_starlark's EvalError (EvalException.java:33) is not listed: EvalException
    // overrides toString (EvalException.java:135, the message with its stack), whose one port is
    // private to blaze_repo_rules (exceptions.rs:230). It, and every type not listed, take the
    // no-class form (REMAINING row 52).
    None
}

/// `cause.toString()` of an exception at a top-level key, and whether its Rust type named the
/// Java class ([`java_class_and_message`]). A type that names none gives its Display alone (the
/// message without the class; REMAINING row 52).
fn java_throwable_to_string(cause: &(dyn std::error::Error + 'static)) -> (String, bool) {
    match java_class_and_message(cause) {
        Some((class, message)) => (
            blaze_util::java_exception::throwable_text(class, message.as_deref()),
            true,
        ),
        None => (cause.to_string(), false),
    }
}

/// `exception instanceof AbstractSaneAnalysisException` for the classes [`classify`] recognises
/// (`BuildDriverFunction`'s `env.getValueOrThrow(actionLookupKey,
/// AbstractSaneAnalysisException.class)`).
// Java: com/google/devtools/build/lib/skyframe/BuildDriverFunction.java:174 BuildDriverFunction.compute
// Java: com/google/devtools/build/lib/skyframe/AbstractSaneAnalysisException.java:17 AbstractSaneAnalysisException
// PORT: skipped (rust-idiom), Rust errors carry no class hierarchy; the class test is this function over `classify`: AbstractSaneAnalysisException.<init>
pub(crate) fn is_sane_analysis_exception(exception: &(dyn std::error::Error + 'static)) -> bool {
    matches!(
        classify(exception),
        AnalysisException::ActionConflict(_)
            | AnalysisException::ConfiguredValueCreation(_)
            | AnalysisException::BzlLoadFailed(_)
            | AnalysisException::AspectCreation(_)
            | AnalysisException::TopLevelAspectsDetailsBuildFailed(_)
            | AnalysisException::InvalidExecGroup(_)
            | AnalysisException::TargetCompatibilityCheck(_)
            | AnalysisException::InvalidExecutionPlatformLabel(_)
    )
}

/// `exception instanceof ActionConflictException`: the conflict of an exception of any of the
/// classes [`classify`] recognises as one (a bare `ActionConflictException`, or the cause the
/// configured-target, aspect and top-level aspect functions wrap).
pub(crate) fn action_conflict_of<'a>(
    exception: &'a (dyn std::error::Error + 'static),
) -> Option<&'a ActionConflictException> {
    match classify(exception) {
        AnalysisException::ActionConflict(e) => Some(e),
        _ => None,
    }
}

/// The aspect key of an `ActionConflictException` (`ace.getAspectKey()`): the key
/// `ActionConflictException.withAspectKeyInfo` attached.
fn aspect_key_of_action_conflict(
    exception: &(dyn std::error::Error + 'static),
) -> Option<blaze_actions::ActionLookupKeyRef> {
    match exception.downcast_ref::<TopLevelStarlarkAspectFunctionException>() {
        Some(TopLevelStarlarkAspectFunctionException::ActionConflictWithAspectKeyInfo {
            aspect_key,
            ..
        }) => Some(blaze_actions::ActionLookupKeyRef::new(aspect_key.clone())),
        _ => None,
    }
}

/// The `FailureDetail` of a blaze_packages `DetailedExitCode` (`getFailureDetail()`).
///
/// PORT: blaze_packages keeps a `DetailedExitCode` as a message and `<Category>.<CODE>`; the
/// categories the loading and analysis functions produce are rebuilt here.
pub fn packages_failure_detail(detailed_exit_code: &PackagesDetailedExitCode) -> FailureDetail {
    detailed_exit_code
        .to_util()
        .get_failure_detail()
        .expect("a DetailedExitCode of a FailureDetail")
        .clone()
}

/// `ExternalDepsException.getDetailedExitCode().getFailureDetail()`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ExternalDepsException.java:78 ExternalDepsException.getDetailedExitCode
fn external_deps_failure_detail(e: &ExternalDepsException) -> FailureDetail {
    FailureDetail {
        message: e.get_message().to_owned(),
        category: Some(Category::ExternalDeps(failure_details::ExternalDeps {
            code: e.get_code().number(),
        })),
    }
}

/// Process only loading/analysis errors. Returns an `ErrorProcessingResult`.
///
/// In case of --nokeep_going: immediately throw the exception.
///
/// PORT: `walkable_graph` is `result.getWalkableGraph()` (Blaze's result does not carry the
/// graph: the evaluator is the walkable graph). `eventBus` is the event handler (`post`).
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:226 SkyframeErrorProcessor.processAnalysisErrors
pub fn process_analysis_errors(
    result: &EvaluationResult,
    cycles_reporter: &CyclesReporter,
    event_handler: &Arc<dyn ExtendedEventHandler>,
    keep_going: bool,
    keep_edges: bool,
    walkable_graph: &dyn blaze_skyframe::WalkableGraph,
    bug_reporter: &dyn blaze_util::bug_report::BugReporter,
) -> Result<ErrorProcessingResult, ViewCreationFailedException> {
    process_errors(
        result,
        cycles_reporter,
        event_handler,
        keep_going,
        keep_edges,
        walkable_graph,
        Some(bug_reporter),
    )
}

/// What `processErrors` throws: `ViewCreationFailedException` when the root cause is
/// analysis-related, `BuildFailedException` / `TestExecException` (the [`RethrownException`])
/// when it is execution-related.
#[derive(Clone, Debug)]
pub enum ProcessErrorsException {
    ViewCreationFailed(ViewCreationFailedException),
    Rethrown(RethrownException),
}

impl From<ViewCreationFailedException> for ProcessErrorsException {
    fn from(e: ViewCreationFailedException) -> Self {
        ProcessErrorsException::ViewCreationFailed(e)
    }
}

/// `processErrors(result, ..., includeExecutionPhase)` of an evaluation that may hold
/// execution-phase keys (`BuildDriverKey`s, the exclusive tests' `TestCompletionKey`s, the
/// coverage artifacts).
///
/// PORT: `walkable_graph` is `result.getWalkableGraph()` (see [`process_analysis_errors`]).
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:302 SkyframeErrorProcessor.processErrors
#[allow(clippy::too_many_arguments)]
pub fn process_errors_with_execution(
    result: &EvaluationResult,
    cycles_reporter: &CyclesReporter,
    event_handler: &Arc<dyn ExtendedEventHandler>,
    keep_going: bool,
    keep_edges: bool,
    walkable_graph: &dyn blaze_skyframe::WalkableGraph,
    bug_reporter: &dyn blaze_util::bug_report::BugReporter,
    top_level_artifact_context_flags: &TopLevelArtifactContextFlags,
) -> Result<ErrorProcessingResult, ProcessErrorsException> {
    process_errors_impl(
        &error_map_in_java_order(result.error_map(), Some(top_level_artifact_context_flags)),
        result,
        cycles_reporter,
        event_handler,
        keep_going,
        keep_edges,
        walkable_graph,
        Some(bug_reporter),
        /* include_execution_phase= */ true,
    )
}

/// `processExecutionErrors`: the errors of an execution evaluation without merged analysis and
/// execution (the main evaluation, an exclusive test, the coverage report). With
/// `skyframe_error_handling_refactor` it is `processErrors(..., includeExecutionPhase = true)`,
/// where an analysis-phase exception is a crash; otherwise it is `processResult`.
///
/// `error_map` is `result.errorMap()` in Java's iteration order (the caller orders it).
///
/// PORT: `walkable_graph` is `result.getWalkableGraph()` (see [`process_analysis_errors`]).
/// `eventBus` is the event handler (`post`).
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:245 SkyframeErrorProcessor.processExecutionErrors
#[allow(clippy::too_many_arguments)]
pub fn process_execution_errors(
    result: &EvaluationResult,
    error_map: &[(SkyKey, ErrorInfo)],
    cycles_reporter: &CyclesReporter,
    event_handler: &Arc<dyn ExtendedEventHandler>,
    keep_going: bool,
    keep_edges: bool,
    walkable_graph: &dyn blaze_skyframe::WalkableGraph,
    bug_reporter: &dyn blaze_util::bug_report::BugReporter,
    skyframe_error_handling_refactor: bool,
) -> Result<ErrorProcessingResult, RethrownException> {
    if skyframe_error_handling_refactor {
        return match process_errors_impl(
            error_map,
            result,
            cycles_reporter,
            event_handler,
            keep_going,
            keep_edges,
            walkable_graph,
            Some(bug_reporter),
            /* include_execution_phase= */ true,
        ) {
            Ok(result) => Ok(result),
            Err(ProcessErrorsException::Rethrown(e)) => Err(e),
            // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:266 SkyframeErrorProcessor.processExecutionErrors
            Err(ProcessErrorsException::ViewCreationFailed(unexpected)) => panic!(
                "java.lang.IllegalStateException: Unexpected analysis phase exception: {}",
                unexpected
            ),
        };
    }
    let execution_error_exit_code = process_result(
        result,
        error_map,
        keep_going,
        cycles_reporter,
        event_handler,
        bug_reporter,
    )?;
    Ok(ErrorProcessingResult {
        execution_detailed_exit_code: execution_error_exit_code,
        ..ErrorProcessingResult::default()
    })
}

/// `processResult`: reports the cycles, then throws on a catastrophe and, without keep_going, on
/// any failure; with keep_going returns the build's exit code.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:900 SkyframeErrorProcessor.processResult
fn process_result(
    result: &EvaluationResult,
    error_map: &[(SkyKey, ErrorInfo)],
    keep_going: bool,
    cycles_reporter: &CyclesReporter,
    event_handler: &Arc<dyn ExtendedEventHandler>,
    bug_reporter: &dyn blaze_util::bug_report::BugReporter,
) -> Result<Option<blaze_util::DetailedExitCode>, RethrownException> {
    let catastrophe = result.get_catastrophe();
    // result.hasError()
    if error_map.is_empty() && catastrophe.is_none() {
        return Ok(None);
    }
    for (key, error_info) in error_map {
        cycles_reporter.report_cycles(error_info.get_cycle_info(), key, event_handler);
    }
    if let Some(catastrophe) = catastrophe {
        return Err(rethrow_throwable(catastrophe, Some(bug_reporter), result));
    }
    if keep_going {
        return Ok(Some(get_detailed_exit_code_keep_going(result, error_map)));
    }
    // Preconditions.checkNotNull(result.getError(), result): the evaluation's first error.
    let (_, error_info) = error_map
        .first()
        .expect("NullPointerException: result.getError()");
    match error_info.get_exception() {
        None => {
            check_state!(!error_info.get_cycle_info().is_empty(), "{:?}", error_info);
            // If a keepGoing=false build found a cycle, that means there were no other errors
            // thrown during evaluation (otherwise, it wouldn't have bothered to find a cycle). So
            // the best we can do is throw a generic build failure exception, since we've already
            // reported the cycles above.
            Err(RethrownException::build_failed(
                crate::build_tool::BuildToolError::BuildFailed {
                    // new BuildFailedException(null, CYCLE_CODE): no message.
                    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:927 SkyframeErrorProcessor.processResult
                    message: None,
                    error_already_shown: false,
                    failure_detail: cycle_code()
                        .get_failure_detail()
                        .cloned()
                        .expect("CYCLE_CODE has a failure detail"),
                },
            ))
        }
        Some(exception) => Err(rethrow_throwable(exception, Some(bug_reporter), result)),
    }
}

/// If build fails and keepGoing is true, an exit code is assigned using reported errors in the
/// following order: the first infrastructure error with non-null exit code, then the first
/// non-infrastructure error with non-null exit code, then `NON_ACTION_EXECUTION_FAILURE`.
///
/// `error_map` is `result.errorMap()` in Java's iteration order (the caller orders it).
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:936 SkyframeErrorProcessor.getDetailedExitCodeKeepGoing
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:1026 SkyframeErrorProcessor.createDetailedExitCodeForUndetailedExecutionCauseKeepGoing
fn get_detailed_exit_code_keep_going(
    result: &EvaluationResult,
    error_map: &[(SkyKey, ErrorInfo)],
) -> blaze_util::DetailedExitCode {
    let mut detailed_exit_code: Option<blaze_util::DetailedExitCode> = None;
    let mut undetailed_cause: Option<&SkyError> = None;
    for (key, error_info) in error_map {
        let cause = error_info.get_exception();
        let execution_exception = cause.and_then(ExecutionExceptionCause::of);
        // cause instanceof DetailedException. ArtifactNestedSetEvalException is an execution
        // exception (isExecutionException) but not a DetailedException.
        let detailed = cause.and_then(|cause| match &execution_exception {
            Some(execution_exception) => execution_exception.get_detailed_exit_code(),
            None => detailed_exception_failure_detail(cause).map(blaze_util::DetailedExitCode::of),
        });
        if let Some(detailed) = detailed {
            detailed_exit_code =
                blaze_util::DetailedExitCode::choose_more_important_with_first_if_tie(
                    detailed_exit_code.take(),
                    Some(detailed),
                );
            // isExecutionCauseWorthLogging(cause) (:687): not an ActionExecutionException,
            // InputFileErrorException or TopLevelOutputException, the detailed execution
            // exceptions. The entry prints as `key=value` (Map.Entry.toString); the key and the
            // ErrorInfo print with {:?} (REMAINING row 48). SkyframeErrorProcessor.java:952-955.
            if execution_exception.is_none() {
                let (cause_text, _) =
                    java_throwable_to_string(&**cause.expect("a DetailedException cause"));
                blaze_util::server_logger::warning(
                    "com.google.devtools.build.lib.skyframe.SkyframeErrorProcessor",
                    "getDetailedExitCodeKeepGoing",
                    &format!(
                        "Non-action-execution/input-error exception for {key:?}={error_info:?}"
                    ),
                    Some(&cause_text),
                );
            }
        } else if !error_info.get_cycle_info().is_empty() {
            detailed_exit_code =
                blaze_util::DetailedExitCode::choose_more_important_with_first_if_tie(
                    detailed_exit_code.take(),
                    Some(cycle_code()),
                );
        } else {
            undetailed_cause = cause;
        }
    }
    if let Some(detailed_exit_code) = detailed_exit_code {
        return detailed_exit_code;
    }
    let message = match undetailed_cause {
        None => {
            blaze_util::bug_report::send_bug_report(&format!(
                "No exceptions found despite error in {result:?}"
            ));
            "keep_going execution failed without an action failure".to_owned()
        }
        Some(cause) => {
            // `new IllegalStateException(message, undetailedCause)`, whose `toString()` does not
            // show the cause.
            blaze_util::bug_report::send_bug_report_throwable(&format!(
                "java.lang.IllegalStateException: No detailed exception found in {result:?}"
            ));
            undetailed_execution_cause_message(&**cause)
        }
    };
    blaze_util::DetailedExitCode::of(FailureDetail {
        message,
        category: Some(Category::Execution(failure_details::Execution {
            code: failure_details::execution::Code::NonActionExecutionFailure as i32,
        })),
    })
}

/// The message of the exit code for an undetailed cause: `"keep_going execution failed without
/// an action failure: " + undetailedCause.getMessage() + " (" +
/// undetailedCause.getClass().getSimpleName() + ")"`, a null message printing as `null`. A cause
/// whose type names no Java class ([`java_class_and_message`]) gives its Display and no class
/// part (REMAINING row 52). Part of createDetailedExitCodeForUndetailedExecutionCauseKeepGoing
/// (SkyframeErrorProcessor.java:1036-1042), whose marker is on
/// [`get_detailed_exit_code_keep_going`].
fn undetailed_execution_cause_message(cause: &(dyn std::error::Error + 'static)) -> String {
    match java_class_and_message(cause) {
        Some((class, message)) => format!(
            "keep_going execution failed without an action failure: {} ({})",
            message.as_deref().unwrap_or("null"),
            blaze_util::java_exception::simple_class_name(class)
        ),
        None => format!("keep_going execution failed without an action failure: {cause}"),
    }
}

/// `rethrow(Throwable)` of any cause: an execution exception as [`rethrow`]; a
/// `DetailedException` that escaped Skyframe error bubbling as a `BuildFailedException` with its
/// message and failure detail; anything else with the "unknown" execution exit code.
///
/// PORT: an unchecked exception is a panic in Blaze, so `Throwables.throwIfUnchecked` has no
/// counterpart here.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:974 SkyframeErrorProcessor.rethrow
pub fn rethrow_throwable(
    cause: &SkyError,
    bug_reporter: Option<&dyn blaze_util::bug_report::BugReporter>,
    result_for_debugging: &EvaluationResult,
) -> RethrownException {
    if let Some(execution_exception) = ExecutionExceptionCause::of(cause) {
        return rethrow(&execution_exception, bug_reporter, result_for_debugging);
    }
    if let Some(failure_detail) = detailed_exception_failure_detail(cause) {
        // The exception escaped Skyframe error bubbling, but its failure detail can still be
        // used.
        // bugReporter.logUnexpected(cause, ...) (SkyframeErrorProcessor.java:1010), through the
        // reporter as Java does. PORT: the record's cause is the exception's message; its Java
        // class is not carried by the error value (ruling 2026-12-04).
        bug_reporter
            .expect("NullPointerException: bugReporter")
            .log_unexpected_with_cause(
                &cause.to_string(),
                &format!(
                    "action terminated with unexpected exception with result \
                     {result_for_debugging:?}"
                ),
            );
        // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:1014 SkyframeErrorProcessor.rethrow
        return RethrownException::build_failed(crate::build_tool::BuildToolError::BuildFailed {
            message: Some(cause.to_string()),
            error_already_shown: false,
            failure_detail,
        });
    }
    let unknown_exit_code = send_bug_report_and_create_unknown_execution_detailed_exit_code(
        result_for_debugging,
        &cause.to_string(),
        bug_reporter,
    );
    let failure_detail = unknown_exit_code
        .get_failure_detail()
        .cloned()
        .expect("NullPointerException: unknownExitCode.getFailureDetail()");
    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:1021 SkyframeErrorProcessor.rethrow
    RethrownException::build_failed(crate::build_tool::BuildToolError::BuildFailed {
        message: Some(failure_detail.message.clone()),
        error_already_shown: false,
        failure_detail,
    })
}

/// `result.errorMap().entrySet()` in the iteration order of Java's `HashMap`: the
/// `EvaluationResult.Builder` of the `ParallelEvaluator` fills a `new HashMap<>()` in root order,
/// and `AbstractInMemoryMemoizingEvaluator.evaluate` copies it with `mergeFrom` (`putAll` into a
/// new `HashMap`), as for the values ([`crate::java_result_map_order`]). `error_map` is in root
/// order. `top_level_artifact_context_flags` is `None` for an evaluation without
/// `BuildDriverKey`s.
///
/// PORT: java-hash-order. The keys whose Java `hashCode()` is ported are the
/// `ConfiguredTargetKey`s, the `TopLevelAspectsKey`s and the `BuildDriverKey`s of either; any
/// other key comes after them, in root order. A key of a Starlark aspect hashes its
/// `StarlarkAspectClass` (`hashObjects(extensionKey, exportedName)`), whose `BzlLoadValue.Key`
/// mixes in the identity hash code of its class (`hashObjects(getClass(), getLabel())`); Blaze
/// takes the fixed stand-in of
/// [`crate::java_result_map_order::java_class_identity_hash_code`] for it, the formulas around
/// it are Java's (root's ruling of 2026-12-03 15:50, replacing C-3's "aspect keys last").
/// Observed (review round 2, C-3): `build -k --aspects=//asp:defs.bzl%noop //c:s //c:w //c:top2
/// //c:x @ext//:es` gave the same order on two new oracle servers and in a second target order
/// (keep-going warnings `w, es, w, es, s, x, top2, top2, s, x`, the cycles of `//c:w` and `//c:s`
/// printed through `//c:w with aspect //asp:defs.bzl%noop`): the identity hash did not vary over
/// those two JVMs, but nothing in the Java fixes it.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:320 SkyframeErrorProcessor.processErrors
// Java: com/google/devtools/build/skyframe/EvaluationResult.java:197 EvaluationResult.Builder.mergeFrom
pub fn error_map_in_java_order(
    error_map: &[(SkyKey, ErrorInfo)],
    top_level_artifact_context_flags: Option<&TopLevelArtifactContextFlags>,
) -> Vec<(SkyKey, ErrorInfo)> {
    let hash_code = |key: &SkyKey| -> Option<i32> {
        if let Some(ct_key) = key.downcast::<ConfiguredTargetKey>() {
            return Some(crate::java_result_map_order::configured_target_key_hash_code(ct_key));
        }
        // The analysis path without Skymeld evaluates the TopLevelAspectsKeys of `--aspects`.
        if let Some(aspects_key) =
            key.downcast::<blaze_analysis::aspect_key_creator::TopLevelAspectsKey>()
        {
            return Some(
                crate::java_result_map_order::top_level_aspects_key_java_hash_code(
                    aspects_key,
                    &crate::java_result_map_order::java_class_identity_hash_code,
                ),
            );
        }
        if let Some(driver_key) = key.downcast::<blaze_sky_exec::keys::BuildDriverKey>() {
            return crate::java_result_map_order::build_driver_key_hash_code(
                driver_key,
                top_level_artifact_context_flags
                    .expect("the flags of an evaluation of BuildDriverKeys"),
            );
        }
        // The roots of the evaluation of the exclusive tests and of the completion keys.
        if let Some(k) = key.downcast::<blaze_sky_exec::keys::TestCompletionKey>() {
            return crate::java_result_map_order::test_completion_key_hash_code(
                k,
                &k.context_flags,
            );
        }
        if let Some(k) = key.downcast::<blaze_sky_exec::keys::TargetCompletionKey>() {
            return crate::java_result_map_order::target_completion_key_hash_code(
                k,
                &k.context_flags,
            );
        }
        if let Some(k) = key.downcast::<blaze_sky_exec::keys::AspectCompletionKey>() {
            return crate::java_result_map_order::aspect_completion_key_hash_code(k);
        }
        // PORT: java-hash-order. Left: the artifact keys of the workspace status artifacts and
        // of the coverage report, whose owners (`WorkspaceStatusValue.BUILD_INFO_KEY`,
        // `CoverageReportValue.COVERAGE_REPORT_KEY`) hash by identity.
        None
    };
    let entries: Vec<(usize, Option<i32>)> = error_map
        .iter()
        .enumerate()
        .map(|(index, (key, _))| (index, hash_code(key)))
        .collect();
    let mut ordered: Vec<(SkyKey, ErrorInfo)> =
        crate::java_result_map_order::evaluation_result_values_order(entries.clone())
            .into_iter()
            .map(|index| error_map[index].clone())
            .collect();
    for (index, hash) in entries {
        if hash.is_none() {
            ordered.push(error_map[index].clone());
        }
    }
    ordered
}

/// Process errors encountered during analysis/execution.
///
/// This method has different goals depending on --(no)keep_going:
///
/// - In case of --keep_going: post the necessary events, then construct an
///   `ErrorProcessingResult`.
/// - In case of --nokeep_going: post the necessary events, then throw an appropriate exception
///   ASAP, except when the error is caused by an action conflict: we need more downstream
///   information.
///
/// Throws `ViewCreationFailedException` when the root cause is analysis-related. Returns an
/// `ErrorProcessingResult` (only in --keep_going mode, or action conflict).
///
/// PORT: `bug_reporter` is Java's `@Nullable BugReporter` (:309; a null one fails only where a
/// report is sent). `walkable_graph` is `result.getWalkableGraph()` (see
/// [`process_analysis_errors`]).
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:306 SkyframeErrorProcessor.processErrors
pub(crate) fn process_errors(
    result: &EvaluationResult,
    cycles_reporter: &CyclesReporter,
    event_handler: &Arc<dyn ExtendedEventHandler>,
    keep_going: bool,
    keep_edges: bool,
    walkable_graph: &dyn blaze_skyframe::WalkableGraph,
    bug_reporter: Option<&dyn blaze_util::bug_report::BugReporter>,
) -> Result<ErrorProcessingResult, ViewCreationFailedException> {
    // processAnalysisErrors: `catch (BuildFailedException | TestExecException unexpected)`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:240 SkyframeErrorProcessor.processAnalysisErrors
    process_errors_impl(
        &error_map_in_java_order(result.error_map(), None),
        result,
        cycles_reporter,
        event_handler,
        keep_going,
        keep_edges,
        walkable_graph,
        bug_reporter,
        /* include_execution_phase= */ false,
    )
    .map_err(|e| match e {
        ProcessErrorsException::ViewCreationFailed(e) => e,
        ProcessErrorsException::Rethrown(unexpected) => {
            panic!("IllegalStateException: Unexpected execution phase exception: {unexpected:?}")
        }
    })
}

/// `processErrors` over `error_map`, the result's errors in Java's iteration order; `result` is
/// the evaluation's, for the text of the bug reports.
#[allow(clippy::too_many_arguments)]
fn process_errors_impl(
    error_map: &[(SkyKey, ErrorInfo)],
    result: &EvaluationResult,
    cycles_reporter: &CyclesReporter,
    event_handler: &Arc<dyn ExtendedEventHandler>,
    keep_going: bool,
    keep_edges: bool,
    walkable_graph: &dyn blaze_skyframe::WalkableGraph,
    bug_reporter: Option<&dyn blaze_util::bug_report::BugReporter>,
    include_execution_phase: bool,
) -> Result<ErrorProcessingResult, ProcessErrorsException> {
    let mut aggregating_result_builder = ErrorProcessingResult::default();
    let mut no_keep_going_analysis_exception_aspect: Option<ViewCreationFailedException> = None;

    for (error_entry_key, error_info) in error_map {
        // The cycle reporter requires that the path to the cycle starts at the top level key
        // (requested via SkyframeExecutor), hence we need to provide the original top level key
        // here.
        cycles_reporter.report_cycles(
            error_info.get_cycle_info(),
            /* top_level_key= */ error_entry_key,
            event_handler,
        );

        let error_key = &get_effective_error_key(error_entry_key);
        if include_execution_phase {
            assert_valid_analysis_or_execution_exception(
                error_info,
                error_key,
                walkable_graph,
                keep_edges,
            );
        } else {
            assert_valid_analysis_exception(error_info, error_key, walkable_graph, keep_edges);
        }
        let nullable_cause = error_info.get_exception();
        check_state!(
            nullable_cause.is_some() || !error_info.get_cycle_info().is_empty(),
            "{:?}",
            error_info
        );

        let label = get_label(error_key);
        let individual_error_processing_result =
            process_individual_error(result, bug_reporter, error_key, error_info);

        // For action conflicts, more downstream operations are required to have all the
        // information. We intentionally don't send out any failure event, throw any exception
        // (even with --nokeep_going) or print a warning message at this point. These will be done
        // elsewhere at a later point.
        if individual_error_processing_result.is_action_conflict_error() {
            aggregating_result_builder.aggregate_single_result(individual_error_processing_result);
            continue;
        }

        maybe_post_failure_events_for_non_conflict_error(
            event_handler.as_ref(),
            error_key,
            label.as_ref(),
            &individual_error_processing_result,
        );

        let execution_exception = nullable_cause.and_then(ExecutionExceptionCause::of);
        if keep_going {
            let cause_message = nullable_cause.map(|cause| cause.to_string());
            aggregating_result_builder.aggregate_single_result(individual_error_processing_result);
            log_or_print_warnings_keep_going(
                execution_exception.as_ref(),
                label.as_ref(),
                event_handler.as_ref(),
                cause_message.as_deref(),
            );
        } else {
            no_keep_going_analysis_exception_aspect =
                Some(throw_or_return_aspect_analysis_exception(
                    result,
                    nullable_cause,
                    bug_reporter,
                    error_key,
                    execution_exception.as_ref(),
                    /* has_execution_cycle= */
                    individual_error_processing_result.execution_detailed_exit_code
                        == Some(cycle_code()),
                )?);
        }
    }

    if let Some(e) = no_keep_going_analysis_exception_aspect {
        return Err(e.into());
    }

    Ok(aggregating_result_builder)
}

/// Post the relevant failure events if we're not in test.
///
/// There is 1 exception: for aspects, the failures should already have been reported to the
/// event handler, so we do nothing here.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:411 SkyframeErrorProcessor.maybePostFailureEventsForNonConflictError
fn maybe_post_failure_events_for_non_conflict_error(
    event_bus: &dyn ExtendedEventHandler,
    error_key: &SkyKey,
    label: Option<&Label>,
    individual_error_processing_result: &IndividualErrorProcessingResult,
) {
    check_state!(!individual_error_processing_result.is_action_conflict_error());
    // PORT: skipped, inBuildViewTest (the BuildViewTestCase branch without an event bus).
    // Top-level aspect failures may be the only processed error in nokeep_going Skymeld.
    if let Some(top_level_aspects_key) = error_key.downcast::<TopLevelAspectsKey>() {
        if individual_error_processing_result.is_analysis_error() {
            event_bus.post(Arc::new(AnalysisFailureEvent::while_analyzing_target(
                top_level_aspects_key
                    .get_base_configured_target_key()
                    .clone(),
                individual_error_processing_result
                    .analysis_root_causes
                    .clone(),
            )));
        }
        return;
    }
    let Some(ct_key) = error_key.downcast::<ConfiguredTargetKey>() else {
        return;
    };

    // For loading errors, we expect both LoadingFailureEvent and AnalysisFailureEvent.
    if individual_error_processing_result.is_loading_error() {
        for loading_root_cause in &individual_error_processing_result.loading_root_causes {
            // This event is only for backwards compatibility with the old event protocol. Remove
            // once we've migrated to the build event protocol.
            event_bus.post(Arc::new(LoadingFailureEvent::new(
                label
                    .cloned()
                    .unwrap_or_else(|| panic!("NullPointerException")),
                loading_root_cause.clone(),
            )));
        }
    }

    if individual_error_processing_result.is_analysis_error() {
        event_bus.post(Arc::new(AnalysisFailureEvent::while_analyzing_target(
            ct_key.clone(),
            individual_error_processing_result
                .analysis_root_causes
                .clone(),
        )));
    }
}

/// Throw the necessary exceptions based on the error processing result.
///
/// This method should be called in --nokeep_going mode, unless the error is an action conflict.
///
/// Special case: if the analysis error belongs to a top-level Aspect, we don't throw the
/// ViewCreationFailedException immediately to make sure that a target analysis error is preferred
/// over an aspect one.
///
/// PORT: `Err` is Java's throw, `Ok` the exception returned for a top-level aspect.
/// `execution_exception` is the cause when `isExecutionException(cause)`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:473 SkyframeErrorProcessor.throwOrReturnAspectAnalysisException
fn throw_or_return_aspect_analysis_exception(
    result: &EvaluationResult,
    cause: Option<&SkyError>,
    bug_reporter: Option<&dyn blaze_util::bug_report::BugReporter>,
    error_key: &SkyKey,
    execution_exception: Option<&ExecutionExceptionCause<'_>>,
    has_execution_cycle: bool,
) -> Result<ViewCreationFailedException, ProcessErrorsException> {
    // If the error is execution-related: straightaway rethrow. No further steps required.
    if let Some(execution_exception) = execution_exception {
        // cause is not null for execution exceptions.
        return Err(ProcessErrorsException::Rethrown(rethrow(
            execution_exception,
            bug_reporter,
            result,
        )));
    }
    // If a --nokeep_going build found a cycle, that means there were no other errors thrown
    // during evaluation (otherwise, it wouldn't have bothered to find a cycle). So the best
    // we can do is throw a generic build failure exception, since we've already reported the
    // cycles above. Analysis cycles are handled below.
    if has_execution_cycle {
        // throw new BuildFailedException(null, CYCLE_CODE)
        return Err(ProcessErrorsException::Rethrown(
            // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:302 SkyframeErrorProcessor.processErrors
            RethrownException::build_failed(crate::build_tool::BuildToolError::BuildFailed {
                message: None,
                error_already_shown: false,
                failure_detail: cycle_code()
                    .get_failure_detail()
                    .cloned()
                    .expect("CYCLE_CODE has a failure detail"),
            }),
        ));
    }

    if let Some(aspect_key) = error_key.downcast::<TopLevelAspectsKey>() {
        let error_msg = format!(
            "Analysis of aspects '{}' failed; build aborted",
            aspect_key.get_description()
        );
        return Ok(create_view_creation_failed_exception(cause, error_msg));
    }

    let top_level_label = error_key
        .downcast::<ConfiguredTargetKey>()
        .unwrap_or_else(|| panic!("ClassCastException: {:?}", error_key))
        .get_label();
    Err(ProcessErrorsException::ViewCreationFailed(
        create_view_creation_failed_exception(
            cause,
            format!(
                "Analysis of target '{}' failed; build aborted",
                top_level_label
            ),
        ),
    ))
}

/// Processes one individual error from the result.
///
/// No exception should ever be thrown here: this is just to gather the relevant information
/// around 1 single error. `process_errors` will decide what to do with this information.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:514 SkyframeErrorProcessor.processIndividualError
fn process_individual_error(
    result: &EvaluationResult,
    bug_reporter: Option<&dyn blaze_util::bug_report::BugReporter>,
    error_key: &SkyKey,
    error_info: &ErrorInfo,
) -> IndividualErrorProcessingResult {
    let exception = error_info.get_exception();
    let mut loading_root_causes: IndexSet<Label> = IndexSet::new();
    let mut action_conflicts = ActionConflicts::new();
    let mut execution_detailed_exit_code: Option<blaze_util::DetailedExitCode> = None;

    let function_name = error_key.function_name().0;
    // Legacy: analysis-related failure events for Aspects are sent somewhere else, so we don't
    // have to do any work related to constructing the analysis failure events here, only for the
    // other cases like action conflict or execution-related errors.
    // TODO(b/249690006): Can we simplify things by moving aspects events here?
    if function_name == ASPECT.0 || function_name == TOP_LEVEL_ASPECTS.0 {
        let mut aspect_key_for_conflict_reporting = None;
        let exception_class = match exception {
            Some(e) => classify(&**e),
            None => AnalysisException::Other,
        };
        if let AnalysisException::TopLevelConflict(tlce) = exception_class {
            action_conflicts = tlce.get_transitive_action_conflicts().clone();
        } else if let AnalysisException::ActionConflict(ace) = exception_class {
            action_conflicts.put(ace.get_attempted_action(), ace.clone());
            aspect_key_for_conflict_reporting =
                exception.and_then(|e| aspect_key_of_action_conflict(&**e));
        } else if let Some(exception) =
            exception.filter(|e| ExecutionExceptionCause::of(e).is_some())
        {
            execution_detailed_exit_code = Some(get_execution_detailed_exit_code_from_cause(
                result,
                exception,
                bug_reporter,
            ));
        } else if !error_info.get_cycle_info().is_empty()
            && is_execution_cycle(error_info.get_cycle_info())
        {
            execution_detailed_exit_code = Some(cycle_code());
        }
        return IndividualErrorProcessingResult {
            action_conflicts,
            execution_detailed_exit_code,
            analysis_root_causes: Vec::new(),
            loading_root_causes: IndexSet::new(),
            aspect_key_for_conflict_reporting,
        };
    }

    // Only possible with actions generating build-info.txt and build-changelist.txt.
    if function_name == blaze_actions::actions::action_lookup::ACTION_EXECUTION {
        let exception = exception
            .unwrap_or_else(|| panic!("NullPointerException: the exception of {:?}", error_key));
        return IndividualErrorProcessingResult {
            action_conflicts: ActionConflicts::new(),
            execution_detailed_exit_code: Some(get_execution_detailed_exit_code_from_cause(
                result,
                exception,
                bug_reporter,
            )),
            analysis_root_causes: Vec::new(),
            loading_root_causes: IndexSet::new(),
            aspect_key_for_conflict_reporting: None,
        };
    }

    let ct_key = error_key
        .downcast::<ConfiguredTargetKey>()
        .unwrap_or_else(|| {
            panic!(
                "IllegalStateException: expected '{:?}' to be a ConfiguredTargetKey",
                error_key
            )
        });
    let top_level_label = ct_key.get_label();
    let analysis_root_causes: Vec<AnalysisRootCause>;

    let exception_class = match exception {
        Some(e) => classify(&**e),
        None => AnalysisException::Other,
    };
    let execution_exception = exception.and_then(ExecutionExceptionCause::of);
    match exception_class {
        AnalysisException::TopLevelConflict(tlce) => {
            action_conflicts = tlce.get_transitive_action_conflicts().clone();
            analysis_root_causes = Vec::new();
        }
        AnalysisException::ActionConflict(ace) => {
            action_conflicts.put(ace.get_attempted_action(), ace.clone());
            analysis_root_causes = Vec::new();
        }
        AnalysisException::ConfiguredValueCreation(ct_cause) => {
            // Previously, the nested set was de-duplicating loading root cause labels. Now that
            // we track Cause instances including a message, we get one event per label and
            // message. In order to keep backwards compatibility, we deduplicate root cause
            // labels here.
            // TODO(ulfjack): Remove this code once we've migrated to the BEP.
            let root_causes = ct_cause.get_root_causes().to_list();
            for root_cause in root_causes.iter() {
                if matches!(root_cause, Cause::LoadingFailed { .. }) {
                    loading_root_causes.insert(root_cause.get_label().clone());
                }
            }
            analysis_root_causes = root_causes
                .iter()
                .cloned()
                .map(AnalysisRootCause::Cause)
                .collect();
        }
        other if !error_info.get_cycle_info().is_empty() => {
            // PORT: Java reaches this branch for every exception class but the three above;
            // the classes below are tested after it.
            let _ = other;
            if is_execution_cycle(error_info.get_cycle_info()) {
                // If we have a cycle, cause would be null, so it's guaranteed that this
                // executionDetailedExitCode is final.
                execution_detailed_exit_code = Some(cycle_code());
                analysis_root_causes = Vec::new();
            } else {
                let analysis_root_cause = maybe_get_configured_target_cycle_culprit(
                    top_level_label,
                    error_info.get_cycle_info(),
                );
                analysis_root_causes = match analysis_root_cause {
                    Some(analysis_root_cause) => vec![AnalysisRootCause::Label {
                        label: analysis_root_cause,
                        failure_detail: create_failure_detail(
                            "Dependency cycle".to_owned(),
                            failure_details::analysis::Code::Cycle,
                        ),
                    }],
                    // TODO(ulfjack): We need to report the dependency cycle here. How?
                    None => Vec::new(),
                };
            }
        }
        AnalysisException::NoSuchThing(detailed_exit_code) => {
            // This branch is only taken in --nokeep_going builds. In a --keep_going build, the
            // AnalysisFailedCause is properly reported through the
            // ConfiguredValueCreationException.
            analysis_root_causes = vec![AnalysisRootCause::AnalysisFailed {
                label: top_level_label.clone(),
                configuration: configuration_id_of_key(ct_key.get_configuration_key())
                    .unwrap_or_else(|| "none".to_owned()),
                failure_detail: packages_failure_detail(&detailed_exit_code),
            }];
        }
        AnalysisException::ExternalDeps(external_deps_exception) => {
            analysis_root_causes = vec![AnalysisRootCause::AnalysisFailed {
                label: top_level_label.clone(),
                configuration: configuration_id_of_key(ct_key.get_configuration_key())
                    .unwrap_or_else(|| "none".to_owned()),
                failure_detail: external_deps_failure_detail(external_deps_exception),
            }];
        }
        AnalysisException::TargetCompatibilityCheck(_) => {
            analysis_root_causes = Vec::new();
        }
        _ if execution_exception.is_some() => {
            execution_detailed_exit_code = Some(get_execution_detailed_exit_code_from_cause(
                result,
                exception.expect("the cause of an execution exception"),
                bug_reporter,
            ));
            // actionExecutionException.getRootCauses()
            // PORT: the root causes of an execution error only feed the AnalysisFailureEvent of
            // an analysis error (`maybePostFailureEventsForNonConflictError`), which an error
            // with an execution exit code is not; they are not carried.
            analysis_root_causes = Vec::new();
        }
        // Unexpected causes: `BugReport.logUnexpected(exception, "Unexpected cause encountered
        // while evaluating: %s", errorKey)`, the exception's `toString()` (its Java class, then
        // its message; [`java_throwable_to_string`]) as the record's cause.
        // SkyframeErrorProcessor.java:630-632.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:302 SkyframeErrorProcessor.processErrors
        AnalysisException::BzlLoadFailed(_)
        | AnalysisException::AspectCreation(_)
        | AnalysisException::TopLevelAspectsDetailsBuildFailed(_)
        | AnalysisException::InvalidExecGroup(_)
        | AnalysisException::InvalidExecutionPlatformLabel(_)
        | AnalysisException::Other => {
            // An error without an exception has a cycle (ErrorInfo.java:119) and took the cycle
            // arm above.
            let exception = exception.expect("an error without a cycle has an exception");
            let (exception_text, _) = java_throwable_to_string(&**exception);
            blaze_util::bug_report::log_unexpected_with_cause(
                &exception_text,
                &format!("Unexpected cause encountered while evaluating: {error_key:?}"),
            );
            analysis_root_causes = Vec::new();
        }
    }

    IndividualErrorProcessingResult {
        action_conflicts,
        execution_detailed_exit_code,
        analysis_root_causes,
        loading_root_causes,
        aspect_key_for_conflict_reporting: None,
    }
}

/// `DetailedException.getDetailedExitCode(cause)`, or the "unknown" execution code.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:643 SkyframeErrorProcessor.getExecutionDetailedExitCodeFromCause
fn get_execution_detailed_exit_code_from_cause(
    result: &EvaluationResult,
    cause: &SkyError,
    bug_reporter: Option<&dyn blaze_util::bug_report::BugReporter>,
) -> blaze_util::DetailedExitCode {
    // DetailedException.getDetailedExitCode(cause).
    if let Some(detailed_exit_code) =
        ExecutionExceptionCause::of(cause).and_then(|e| e.get_detailed_exit_code())
    {
        return detailed_exit_code;
    }
    if let Some(failure_detail) = detailed_exception_failure_detail(cause) {
        return blaze_util::DetailedExitCode::of(failure_detail);
    }
    send_bug_report_and_create_unknown_execution_detailed_exit_code(
        result,
        &cause.to_string(),
        bug_reporter,
    )
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:665 SkyframeErrorProcessor.logOrPrintWarningsKeepGoing
fn log_or_print_warnings_keep_going(
    execution_exception: Option<&ExecutionExceptionCause<'_>>,
    top_level_label: Option<&Label>,
    event_handler: &dyn ExtendedEventHandler,
    cause_message: Option<&str>,
) {
    // For execution exceptions, we don't print any extra warning.
    if let Some(execution_exception) = execution_exception {
        // isExecutionCauseWorthLogging(cause): not an ActionExecutionException,
        // InputFileErrorException or TopLevelOutputException.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:687 SkyframeErrorProcessor.isExecutionCauseWorthLogging
        if let ExecutionExceptionCause::ArtifactNestedSetEval(e) = execution_exception {
            // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:673 SkyframeErrorProcessor.logOrPrintWarningsKeepGoing
            blaze_util::server_logger::warning(
                "com.google.devtools.build.lib.skyframe.SkyframeErrorProcessor",
                "logOrPrintWarningsKeepGoing",
                &format!(
                    "Non-action-execution/input-error exception while building target {}",
                    top_level_label
                        .map(|l| l.to_string())
                        .unwrap_or_else(|| "null".to_owned())
                ),
                Some(&format!(
                    "com.google.devtools.build.lib.skyframe.ArtifactNestedSetFunction$ArtifactNestedSetEvalException: {e}"
                )),
            );
        }
        return;
    }
    let mut message = format!(
        "errors encountered while analyzing target '{}', it will not be built.",
        // String.format("%s", null)
        top_level_label
            .map(|l| l.to_string())
            .unwrap_or_else(|| "null".to_owned())
    );
    if let Some(cause_message) = cause_message {
        message.push_str(&format!("\n{}", cause_message));
    }
    event_handler.handle(&Event::warn(message));
}

/// Peel away the wrapper layers to get to the ActionLookupKey of the top level target.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:698 SkyframeErrorProcessor.getEffectiveErrorKey
fn get_effective_error_key(error_entry_key: &SkyKey) -> SkyKey {
    use blaze_sky_exec::keys::{
        AspectCompletionKey, BuildDriverKey, TargetCompletionKey, TestCompletionKey,
    };
    if let Some(key) = error_entry_key.downcast::<BuildDriverKey>() {
        return crate::execution_seam::action_lookup_sky_key(&key.action_lookup_key);
    }
    // For exclusive tests.
    if let Some(key) = error_entry_key.downcast::<TestCompletionKey>() {
        return crate::execution_seam::action_lookup_sky_key(&key.configured_target_key);
    }
    // For non-skymeld action executions.
    if let Some(key) = error_entry_key.downcast::<TargetCompletionKey>() {
        return crate::execution_seam::action_lookup_sky_key(&key.action_lookup_key);
    }
    if let Some(key) = error_entry_key.downcast::<AspectCompletionKey>() {
        return crate::execution_seam::action_lookup_sky_key(&key.action_lookup_key);
    }
    error_entry_key.clone()
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:717 SkyframeErrorProcessor.getLabel
fn get_label(error_key: &SkyKey) -> Option<Label> {
    // errorKey instanceof ActionLookupKey ? ((ActionLookupKey) errorKey).getLabel() : null
    if let Some(k) = error_key.downcast::<ConfiguredTargetKey>() {
        return Some(k.get_label().clone());
    }
    if let Some(k) = error_key.downcast::<AspectKey>() {
        return Some(k.get_label().clone());
    }
    if let Some(k) = error_key.downcast::<TopLevelAspectsKey>() {
        return Some(k.get_label().clone());
    }
    None
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:721 SkyframeErrorProcessor.createViewCreationFailedException
fn create_view_creation_failed_exception(
    e: Option<&SkyError>,
    error_msg: String,
) -> ViewCreationFailedException {
    match e {
        None => ViewCreationFailedException::new(
            error_msg.clone(),
            create_failure_detail(
                format!("{} due to cycle", error_msg),
                failure_details::analysis::Code::Cycle,
            ),
        ),
        Some(e) => {
            let failure_detail = maybe_contextualize_failure_detail(e, &error_msg);
            ViewCreationFailedException::with_cause(error_msg, failure_detail, Some(&e.to_string()))
        }
    }
}

/// Returns a `FailureDetail` with message prefixed by `error_msg` derived from the failure
/// detail in `e` if it's a `DetailedException`, and otherwise returns one with `error_msg` and
/// `Code.UNEXPECTED_ANALYSIS_EXCEPTION`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:736 SkyframeErrorProcessor.maybeContextualizeFailureDetail
fn maybe_contextualize_failure_detail(e: &SkyError, error_msg: &str) -> FailureDetail {
    let Some(original_failure_detail) = convert_to_analysis_exception(e) else {
        return create_failure_detail(
            error_msg.to_owned(),
            failure_details::analysis::Code::UnexpectedAnalysisException,
        );
    };
    FailureDetail {
        message: format!("{}: {}", error_msg, original_failure_detail.message),
        ..original_failure_detail
    }
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:749 SkyframeErrorProcessor.createFailureDetail
fn create_failure_detail(
    error_message: String,
    code: failure_details::analysis::Code,
) -> FailureDetail {
    FailureDetail {
        message: error_message,
        category: Some(Category::Analysis(failure_details::Analysis {
            code: code as i32,
        })),
    }
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:757 SkyframeErrorProcessor.maybeGetConfiguredTargetCycleCulprit
fn maybe_get_configured_target_cycle_culprit(
    label_to_load: &Label,
    cycle_infos: &[CycleInfo],
) -> Option<Label> {
    for cycle_info in cycle_infos {
        let Some(culprit) = cycle_info.get_cycle().first() else {
            continue;
        };
        if culprit.function_name() == CONFIGURED_TARGET {
            return Some(
                culprit
                    .downcast::<ConfiguredTargetKey>()
                    .expect("CONFIGURED_TARGET key")
                    .get_label()
                    .clone(),
            );
        } else if culprit.function_name() == TRANSITIVE_TARGET {
            return Some(
                culprit
                    .downcast::<TransitiveTargetKey>()
                    .expect("TRANSITIVE_TARGET key")
                    .get_label()
                    .clone(),
            );
        } else {
            return Some(label_to_load.clone());
        }
    }
    None
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:775 SkyframeErrorProcessor.assertValidAnalysisException
fn assert_valid_analysis_exception(
    error_info: &ErrorInfo,
    key: &SkyKey,
    walkable_graph: &dyn blaze_skyframe::WalkableGraph,
    keep_edges: bool,
) {
    let Some(cause) = error_info.get_exception() else {
        // Cycle.
        return;
    };

    if convert_to_analysis_exception(cause).is_some() {
        // Valid exception type.
        return;
    }

    log_unexpected_exception_origin(error_info, key, walkable_graph, cause, keep_edges);
}

/// PORT: `isExecutionException(cause)` is [`ExecutionExceptionCause::of`] (see there for
/// `TestExecException`).
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:792 SkyframeErrorProcessor.assertValidAnalysisOrExecutionException
fn assert_valid_analysis_or_execution_exception(
    error_info: &ErrorInfo,
    key: &SkyKey,
    walkable_graph: &dyn blaze_skyframe::WalkableGraph,
    keep_edges: bool,
) {
    let Some(cause) = error_info.get_exception() else {
        // Cycle.
        return;
    };

    if convert_to_analysis_exception(cause).is_some()
        || ExecutionExceptionCause::of(cause).is_some()
        || matches!(classify(&**cause), AnalysisException::TopLevelConflict(_))
    {
        // Valid exception type.
        return;
    }

    log_unexpected_exception_origin(error_info, key, walkable_graph, cause, keep_edges);
}

/// Walk the graph to find a path to the lowest-level node that threw unexpected exception and log
/// it.
///
/// PORT: `cause.equals(walkableGraph.getException(dep))` is identity (no exception class here
/// overrides `Object.equals`): the same `Arc`. Java logs in a `finally`, so also when the walk is
/// interrupted; nothing interrupts it here.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:815 SkyframeErrorProcessor.logUnexpectedExceptionOrigin
fn log_unexpected_exception_origin(
    error_info: &ErrorInfo,
    key: &SkyKey,
    walkable_graph: &dyn blaze_skyframe::WalkableGraph,
    cause: &SkyError,
    keep_edges: bool,
) {
    if !keep_edges {
        // Can't traverse the graph to find the origin.
        log_unexpected_exception(key, error_info, "direct deps not stored");
        return;
    }
    let mut path: Vec<SkyKey> = Vec::new();
    let mut current_key = key.clone();
    loop {
        path.push(current_key.clone());

        let missing_map =
            walkable_graph.get_missing_and_exceptions(std::slice::from_ref(&current_key));
        if missing_map
            .iter()
            .any(|(missing_key, exception)| *missing_key == current_key && exception.is_none())
        {
            // This can happen in a no-keep-going build, where we don't write the bubbled-up error
            // nodes to the graph.
            break;
        }

        let found_dep = walkable_graph
            .get_direct_deps(&current_key)
            .into_iter()
            .find(|dep| {
                walkable_graph
                    .get_exception(dep)
                    .is_some_and(|exception| Arc::ptr_eq(&exception, cause))
            });
        match found_dep {
            Some(dep) => current_key = dep,
            None => break,
        }
    }
    // The path's `List.toString()`.
    let path_text = format!(
        "[{}]",
        path.iter()
            .map(|k| format!("{k:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    log_unexpected_exception(key, error_info, &path_text);
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:856 SkyframeErrorProcessor.logUnexpectedException
fn log_unexpected_exception(key: &SkyKey, error_info: &ErrorInfo, extra_info: &str) {
    blaze_util::bug_report::log_unexpected(&format!(
        "Unexpected analysis error: {key:?} -> {error_info:?}, ({extra_info})"
    ));
}

/// `convertToAnalysisException(cause)`, reduced to what its callers read:
/// `getDetailedExitCode().getFailureDetail()` of the `DetailedException`, `None` where Java
/// returns null.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:861 SkyframeErrorProcessor.convertToAnalysisException
fn convert_to_analysis_exception(cause: &SkyError) -> Option<FailureDetail> {
    analysis_exception_failure_detail(&**cause)
}

/// `DetailedException.getDetailedExitCode(e).getFailureDetail()` of an exception of any class
/// that ports a Java `DetailedException`, `None` for any other class (see
/// [`detailed_exception_failure_detail_of`]).
pub(crate) fn detailed_exception_failure_detail(e: &SkyError) -> Option<FailureDetail> {
    detailed_exception_failure_detail_of(&**e)
}

/// [`detailed_exception_failure_detail`] for an exception of a cause chain: the classes
/// [`classify`] recognises, then [`other_detailed_exception_failure_detail`] for any other.
pub(crate) fn detailed_exception_failure_detail_of(
    cause: &(dyn std::error::Error + 'static),
) -> Option<FailureDetail> {
    match classify(cause) {
        // TopLevelConflictException is not a DetailedException.
        AnalysisException::TopLevelConflict(_) => None,
        AnalysisException::Other => other_detailed_exception_failure_detail(cause),
        _ => analysis_exception_failure_detail(cause),
    }
}

/// The failure detail of an exception [`classify`] recognises: the classes
/// `convertToAnalysisException` returns (a `SaneAnalysisException`, `NoSuchTargetException`,
/// `NoSuchPackageException`, `ExternalDepsException`); `None` for any other class.
fn analysis_exception_failure_detail(
    cause: &(dyn std::error::Error + 'static),
) -> Option<FailureDetail> {
    // The cause may be NoSuch{Target,Package}Exception if we run the reduced loading phase and
    // then analyze with --nokeep_going.
    match classify(cause) {
        AnalysisException::ActionConflict(e) => Some(e.get_failure_detail()),
        AnalysisException::ConfiguredValueCreation(e) => {
            Some(packages_failure_detail(e.get_detailed_exit_code()))
        }
        AnalysisException::NoSuchThing(detailed_exit_code) => {
            Some(packages_failure_detail(&detailed_exit_code))
        }
        AnalysisException::ExternalDeps(e) => Some(external_deps_failure_detail(e)),
        AnalysisException::BzlLoadFailed(e) => {
            Some(packages_failure_detail(e.get_detailed_exit_code()))
        }
        AnalysisException::AspectCreation(e) => {
            Some(packages_failure_detail(e.get_detailed_exit_code()))
        }
        AnalysisException::TopLevelAspectsDetailsBuildFailed(e) => {
            Some(packages_failure_detail(e.get_detailed_exit_code()))
        }
        // Java: com/google/devtools/build/lib/analysis/ExecGroupCollection.java:240 ExecGroupCollection.InvalidExecGroupException.getDetailedExitCode
        AnalysisException::InvalidExecGroup(message) => Some(create_failure_detail(
            message.to_owned(),
            failure_details::analysis::Code::ExecGroupMissing,
        )),
        AnalysisException::TargetCompatibilityCheck(e) => Some(e.get_failure_detail().clone()),
        // Its own getDetailedExitCode (RegisteredExecutionPlatformsFunction.java:276), ported in
        // toolchain_exception_detailed_exit_code.
        AnalysisException::InvalidExecutionPlatformLabel(e) => Some(packages_failure_detail(
            &blaze_sky_analysis::dependency_resolver::toolchain_exception_detailed_exit_code(e),
        )),
        // TopLevelConflictException is not a DetailedException.
        AnalysisException::TopLevelConflict(_) | AnalysisException::Other => None,
    }
}

/// `DetailedException.getDetailedExitCode(cause).getFailureDetail()` for a cause [`classify`]
/// does not recognise: with `classify`, the one place in this crate that answers Java's
/// `instanceof DetailedException`. `None` for a class that is not a `DetailedException`.
///
/// Contract: the Java classes that implement `DetailedException` at the pin, each with its
/// resolution here. A Rust type that ports another `DetailedException` and can be the error of
/// a SkyKey must be added to this list and to the code below.
/// - Asked first, the loading layer's one place, blaze_sky_loading `detailed_exit_code_of`:
///   `TargetParsingException`, `NoSuchPackageException`, `NoSuchTargetException`,
///   `BzlLoadFailedException`, `ProcessPackageDirectoryException`, `ExternalDepsException`.
/// - Loading-layer classes here until that function has them: `PrepareDepsOfPatternException`
///   (PrepareDepsOfPatternFunction.java:159), `NoSuchPackagePieceException`
///   (NoSuchPackagePieceException.java:27, with `PackageValidator.InvalidPackagePieceException`
///   folded into it), `MacroInstanceFunction.NoSuchMacroInstanceException`
///   (MacroInstanceFunction.java:84).
/// - Above the loading layer: `ActionExecutionException` (ActionExecutionException.java:35;
///   `SpawnActionExecutionException` and `AlreadyReportedActionExecutionException` are flags of
///   it), `InputFileErrorException` and `TopLevelOutputException` (the subclasses of
///   `BuildFailedException` that are node errors), `ArtifactFunction.SourceArtifactException`
///   (ArtifactFunction.java:514), `ToolchainException` (ToolchainException.java:34; its ten
///   subclasses are kinds of it), `InvalidConfigurationException` as
///   `ConfigurationError::InvalidConfiguration` (InvalidConfigurationException.java:28;
///   `OutputPathMnemonicComputer.InvalidMnemonicException` is folded into it).
/// - Recognised by [`classify`]: the `SaneAnalysisException`s (`ActionConflictException`,
///   `InvalidExecGroupException`, `TargetCompatibilityCheckException`,
///   `ConfiguredValueCreationException`, `BzlLoadFailedException`,
///   `TopLevelAspectsDetailsBuildFailedException`, `AspectCreationException`,
///   `InvalidExecutionPlatformLabelException`), the `NoSuchThingException`s and
///   `ExternalDepsException`. `InvalidPackageNameException`, `BuildFileContainsErrorsException`,
///   `BuildFileNotFoundException`, `PackageValidator.InvalidPackageException` and
///   `RepositoryFetchException` are kinds of `NoSuchPackageException`;
///   `ErrorDeterminingRepositoryException` is a variant of `NoSuchThingException`.
/// - Never the error of a SkyKey at the pin: `LostInputsActionExecutionException`
///   (ActionExecutionFunction.java:347), `ImportantOutputHandler.ImportantOutputException` and
///   `ActionRewindException` with its subclasses (ActionExecutionFunction.java:502,
///   CompletionFunction.java:444), `ConstraintSemantics.EnvironmentLookupException`
///   (Environment.java:47), `AnalysisFailurePropagationException`
///   (ConfiguredTargetFunction.java:470), `LoadingFailedException` (thrown outside Skyframe),
///   `BuildFailedException` itself, `MissingInputFileException` (only inside a
///   `PlatformMappingException`, which is not a `DetailedException`,
///   PlatformMappingFunction.java:353-354).
// Java: com/google/devtools/build/lib/skyframe/DetailedException.java:24 DetailedException.getDetailedExitCode
fn other_detailed_exception_failure_detail(
    cause: &(dyn std::error::Error + 'static),
) -> Option<FailureDetail> {
    if let Some(detailed_exit_code) =
        blaze_sky_loading::package_manager::detailed_exit_code_of(cause)
    {
        return detailed_exit_code.get_failure_detail().cloned();
    }
    if let Some(e) =
        cause.downcast_ref::<blaze_sky_loading::prepare_deps::PrepareDepsOfPatternException>()
    {
        return Some(packages_failure_detail(&e.get_detailed_exit_code()));
    }
    if let Some(e) =
        cause.downcast_ref::<blaze_packages::package::package_piece::NoSuchPackagePieceException>()
    {
        return Some(packages_failure_detail(&e.get_detailed_exit_code()));
    }
    if let Some(e) =
        cause.downcast_ref::<blaze_sky_loading::package_pieces::NoSuchMacroInstanceException>()
    {
        return Some(packages_failure_detail(&e.get_detailed_exit_code()));
    }
    if let Some(e) = cause.downcast_ref::<ActionExecutionException>() {
        return Some(e.get_failure_detail().clone());
    }
    if let Some(e) =
        cause.downcast_ref::<blaze_sky_exec::completion_function::InputFileErrorException>()
    {
        return e.detailed_exit_code.get_failure_detail().cloned();
    }
    if let Some(e) =
        cause.downcast_ref::<blaze_sky_exec::completion_function::TopLevelOutputException>()
    {
        return e.detailed_exit_code.get_failure_detail().cloned();
    }
    if let Some(e) =
        cause.downcast_ref::<blaze_sky_exec::artifact_function::SourceArtifactException>()
    {
        return Some(e.get_failure_detail().clone());
    }
    if let Some(e) = cause.downcast_ref::<blaze_analysis::toolchains::ToolchainException>() {
        return Some(packages_failure_detail(
            &blaze_sky_analysis::dependency_resolver::toolchain_exception_detailed_exit_code(e),
        ));
    }
    if let Some(blaze_build_config::skyframe::ConfigurationError::InvalidConfiguration(e)) =
        cause.downcast_ref::<blaze_build_config::skyframe::ConfigurationError>()
    {
        return crate::build_tool::invalid_configuration_detailed_exit_code(e)
            .get_failure_detail()
            .cloned();
    }
    None
}

/// `CYCLE_CODE`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:1045 SkyframeErrorProcessor.CYCLE_CODE
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:1050 SkyframeErrorProcessor.createDetailedExecutionExitCode
pub fn cycle_code() -> blaze_util::DetailedExitCode {
    blaze_util::DetailedExitCode::of(FailureDetail {
        message: "cycle found during execution".to_owned(),
        category: Some(Category::Execution(failure_details::Execution {
            code: failure_details::execution::Code::Cycle as i32,
        })),
    })
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:1062 SkyframeErrorProcessor.isExecutionCycle
pub fn is_execution_cycle(cycle_info_collection: &[CycleInfo]) -> bool {
    for cycle_info in cycle_info_collection {
        if cycle_info
            .get_cycle()
            .iter()
            .all(crate::action_artifact_cycle_reporter::action_or_artifact_or_transitive_rdep)
        {
            // All these cycle info belong to the same top level key. If one of them is
            // execution-related, we consider the error to be execution-related.
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use blaze_events::StoredEventHandler;

    /// Blaze-only test: `new RuleErrorException()` has a null message, so its `toString()` is
    /// the class alone; `new RuleErrorException(message)` adds the message
    /// (RuleClass.java:227-233).
    #[test]
    fn blaze_only_rule_error_exception_to_string() {
        use blaze_analysis::rule::rule_error_consumer::RuleErrorException;
        let class = "com.google.devtools.build.lib.packages.RuleClass$ConfiguredTargetFactory$RuleErrorException";
        assert_eq!(
            java_throwable_to_string(&AspectFunctionException::RuleError(
                RuleErrorException::empty()
            )),
            (class.to_owned(), true)
        );
        assert_eq!(
            java_throwable_to_string(&AspectFunctionException::RuleError(
                RuleErrorException::new("bad rule")
            )),
            (format!("{class}: bad rule"), true)
        );
    }

    /// Blaze-only test: no constructor of InconsistentNullConfigException sets a message
    /// (InconsistentNullConfigException.java:17), so its `toString()` is the class alone.
    #[test]
    fn blaze_only_inconsistent_null_config_exception_to_string() {
        use blaze_sky_analysis::producers::errors::InconsistentNullConfigException;
        assert_eq!(
            java_throwable_to_string(&ConfiguredTargetFunctionException::InconsistentNullConfig(
                InconsistentNullConfigException
            )),
            (
                "com.google.devtools.build.lib.analysis.InconsistentNullConfigException".to_owned(),
                true
            )
        );
    }

    /// Blaze-only test: each ToolchainException subclass by its declaring class
    /// (PlatformLookupUtil.java:176, ConstraintValueLookupUtil.java:95,
    /// ToolchainTypeLookupUtil.java:144, RegisteredToolchainsFunction.java:229,
    /// RegisteredExecutionPlatformsFunction.java:250, NoMatchingPlatformException.java:19,
    /// ToolchainResolutionFunction.java:381, and SingleToolchainResolutionFunction's and
    /// ResolvedToolchainContext's nested classes).
    #[test]
    fn blaze_only_toolchain_exception_to_string() {
        use blaze_analysis::toolchains::toolchain_exception::{
            ToolchainException, ToolchainExceptionKind as K,
        };
        let p = "com.google.devtools.build.lib.skyframe.toolchains.";
        for (kind, class) in [
            (K::InvalidPlatform, format!("{p}PlatformLookupUtil$InvalidPlatformException")),
            (
                K::InvalidConstraintValue,
                format!("{p}ConstraintValueLookupUtil$InvalidConstraintValueException"),
            ),
            (
                K::InvalidToolchainType,
                format!("{p}ToolchainTypeLookupUtil$InvalidToolchainTypeException"),
            ),
            (
                K::InvalidToolchainLabel,
                format!("{p}RegisteredToolchainsFunction$InvalidToolchainLabelException"),
            ),
            (
                K::InvalidExecutionPlatformLabel,
                format!(
                    "{p}RegisteredExecutionPlatformsFunction$InvalidExecutionPlatformLabelException"
                ),
            ),
            (K::NoMatchingPlatform, format!("{p}NoMatchingPlatformException")),
            (
                K::UnresolvedToolchains,
                format!("{p}ToolchainResolutionFunction$UnresolvedToolchainsException"),
            ),
            (
                K::InvalidConfigurationDuringToolchainResolution,
                format!(
                    "{p}SingleToolchainResolutionFunction$InvalidConfigurationDuringToolchainResolutionException"
                ),
            ),
            (
                K::TargetNotToolchain,
                "com.google.devtools.build.lib.analysis.ResolvedToolchainContext$TargetNotToolchainException".to_owned(),
            ),
            (
                K::MissingToolchainTypeRequirement,
                "com.google.devtools.build.lib.analysis.ResolvedToolchainContext$MissingToolchainTypeRequirementException".to_owned(),
            ),
        ] {
            assert_eq!(
                java_throwable_to_string(&ToolchainException::new(kind, "m")),
                (format!("{class}: m"), true)
            );
        }
    }

    /// Blaze-only test: an IOException by the class it records (java.io.IOException;
    /// InconsistentFilesystemException.java:22; an `ENOENT` OS error is thrown as
    /// java.io.FileNotFoundException, unix_jni.cc:91).
    #[test]
    fn blaze_only_io_exception_to_string() {
        use blaze_sky_loading::io::IOException;
        assert_eq!(
            java_throwable_to_string(&IOException::new("m")),
            ("java.io.IOException: m".to_owned(), true)
        );
        assert_eq!(
            java_throwable_to_string(&IOException::from_io(&std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "/w/BUILD (No such file or directory)",
            ))),
            (
                "java.io.FileNotFoundException: /w/BUILD (No such file or directory)".to_owned(),
                true
            )
        );
        let inconsistent = IOException::inconsistent_filesystem("x");
        assert_eq!(
            java_throwable_to_string(&inconsistent),
            (
                format!(
                    "com.google.devtools.build.lib.io.InconsistentFilesystemException: {}",
                    inconsistent.get_message()
                ),
                true
            )
        );
    }

    /// Blaze-only test: a type that names no Java class (a test-local one) gives its Display and
    /// the flag false; a listed one-class type gives its class (StarlarkTransition.java:91), and
    /// ProjectFunctionException the class of its kind (BadProjectFileException,
    /// ProjectFunction.java:479).
    #[test]
    fn blaze_only_unlisted_type_is_its_message_alone() {
        #[derive(Debug, thiserror::Error)]
        #[error("m")]
        struct Unlisted;
        assert_eq!(java_throwable_to_string(&Unlisted), ("m".to_owned(), false));
        assert_eq!(
            java_throwable_to_string(&blaze_sky_loading::project_function::ProjectFunctionException {
                kind: blaze_sky_loading::project_function::ProjectFunctionExceptionKind::BadProjectFile,
                message: "p".to_owned(),
            }),
            (
                "com.google.devtools.build.lib.skyframe.ProjectFunction$BadProjectFileException: p"
                    .to_owned(),
                true
            )
        );
        assert_eq!(
            java_throwable_to_string(
                &blaze_analysis::config::starlark_transition::TransitionException("t".to_owned())
            ),
            (
                "com.google.devtools.build.lib.analysis.starlark.StarlarkTransition$TransitionException: t"
                    .to_owned(),
                true
            )
        );
    }

    /// Blaze-only test (the Java test class has no test of it): an undetailed cause other than
    /// ArtifactNestedSetEvalException gives Java's NON_ACTION_EXECUTION_FAILURE with
    /// `getMessage() + " (" + getSimpleName() + ")"`, after the "No detailed exception found"
    /// bug report (SkyframeErrorProcessor.java:1034-1042). RecursiveFilesystemTraversalException
    /// is not a DetailedException (RecursiveFilesystemTraversalFunction.java:90).
    ///
    /// The bug report is the static `BugReport.sendBugReport`, which takes no reporter. In a test
    /// (TEST_TMPDIR set and ENABLE_BUG_REPORT_LOGGING_IN_TEST unset, BugReport.java:78-79) it
    /// rethrows its exception, so the call ends there: the test checks that panic's text and
    /// cannot reach the exit code. Without TEST_TMPDIR the report is not thrown and the test
    /// checks the exit code (REMAINING row 50).
    #[test]
    fn blaze_only_keep_going_exit_code_of_any_undetailed_cause() {
        use blaze_sky_exec::recursive_filesystem_traversal_function::{
            RecursiveFilesystemTraversalException, RecursiveFilesystemTraversalExceptionType,
        };
        let error_info = ErrorInfo::from_exception(
            &SkyFunctionException::new(
                RecursiveFilesystemTraversalException::new(
                    "dangling".to_owned(),
                    RecursiveFilesystemTraversalExceptionType::DanglingSymlink,
                ),
                Transience::Persistent,
            ),
            /* is_transitively_transient= */ false,
        );
        let error_map = [(SkyKey::new(analysis_error_key()), error_info)];
        let result = result_of(&error_map);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            get_detailed_exit_code_keep_going(&result, &error_map)
        }));
        let bug_report_rethrown = blaze_util::test_type::TestType::is_in_test()
            && std::env::var_os("ENABLE_BUG_REPORT_LOGGING_IN_TEST").is_none();
        if bug_report_rethrown {
            let payload = outcome.expect_err("the bug report is rethrown in a test");
            assert_eq!(
                payload.downcast_ref::<String>().map(String::as_str),
                Some(
                    format!(
                        "java.lang.IllegalStateException: No detailed exception found in \
                         {result:?}"
                    )
                    .as_str()
                )
            );
        } else {
            let detailed_exit_code =
                outcome.unwrap_or_else(|payload| std::panic::resume_unwind(payload));
            assert_eq!(
                detailed_exit_code.get_failure_detail(),
                Some(&FailureDetail {
                    message: "keep_going execution failed without an action failure: dangling \
                              (RecursiveFilesystemTraversalException)"
                        .to_owned(),
                    category: Some(Category::Execution(failure_details::Execution {
                        code: failure_details::execution::Code::NonActionExecutionFailure as i32,
                    })),
                })
            );
        }
    }

    /// [`detailed_exception_failure_detail`] of a node error made of `e`.
    fn failure_detail_of_cause<E: std::error::Error + Send + Sync + 'static>(
        e: E,
    ) -> Option<FailureDetail> {
        let cause: SkyError = Arc::new(e);
        detailed_exception_failure_detail(&cause)
    }

    /// Blaze-only test: `ToolchainException` is a `DetailedException`
    /// (ToolchainException.java:34, :51): its `Toolchain` code with its message.
    #[test]
    fn blaze_only_detailed_exception_toolchain_exception() {
        use blaze_analysis::toolchains::toolchain_exception::{
            ToolchainException, ToolchainExceptionKind,
        };
        assert_eq!(
            failure_detail_of_cause(ToolchainException::new(
                ToolchainExceptionKind::NoMatchingPlatform,
                "no matching platform"
            )),
            Some(FailureDetail {
                message: "no matching platform".to_owned(),
                category: Some(Category::Toolchain(failure_details::Toolchain {
                    code: failure_details::toolchain::Code::NoMatchingExecutionPlatform as i32,
                })),
            })
        );
    }

    /// Blaze-only test: `InvalidExecutionPlatformLabelException` is a
    /// `SaneAnalysisException` (RegisteredExecutionPlatformsFunction.java:250-251), so
    /// `convertToAnalysisException` returns it (SkyframeErrorProcessor.java:864) with its own
    /// code, Analysis.INVALID_EXECUTION_PLATFORM (:276-279); another kind of
    /// `ToolchainException` is neither.
    #[test]
    fn blaze_only_invalid_execution_platform_label_is_a_sane_analysis_exception() {
        use blaze_analysis::toolchains::toolchain_exception::{
            ToolchainException, ToolchainExceptionKind,
        };
        let label: SkyError = Arc::new(ToolchainException::new(
            ToolchainExceptionKind::InvalidExecutionPlatformLabel,
            "invalid registered execution platform '//p': bad",
        ));
        assert!(is_sane_analysis_exception(&*label));
        assert_eq!(
            convert_to_analysis_exception(&label),
            Some(FailureDetail {
                message: "invalid registered execution platform '//p': bad".to_owned(),
                category: Some(Category::Analysis(failure_details::Analysis {
                    code: failure_details::analysis::Code::InvalidExecutionPlatform as i32,
                })),
            })
        );
        let other: SkyError = Arc::new(ToolchainException::new(
            ToolchainExceptionKind::NoMatchingPlatform,
            "no matching platform",
        ));
        assert!(!is_sane_analysis_exception(&*other));
        assert_eq!(convert_to_analysis_exception(&other), None);
    }

    /// Blaze-only test: with keep_going, a `ToolchainException` at a top-level key gives
    /// its own exit code (SkyframeErrorProcessor.java:946-951), not the "No detailed exception
    /// found" bug report and NON_ACTION_EXECUTION_FAILURE (:1034-1042).
    #[test]
    fn blaze_only_keep_going_exit_code_of_a_toolchain_exception() {
        use blaze_analysis::toolchains::toolchain_exception::{
            ToolchainException, ToolchainExceptionKind,
        };
        let error_info = ErrorInfo::from_exception(
            &SkyFunctionException::new(
                ToolchainException::new(
                    ToolchainExceptionKind::NoMatchingPlatform,
                    "no matching platform",
                ),
                Transience::Persistent,
            ),
            /* is_transitively_transient= */ false,
        );
        let error_map = [(SkyKey::new(analysis_error_key()), error_info)];
        let result = result_of(&error_map);
        assert_eq!(
            get_detailed_exit_code_keep_going(&result, &error_map).get_failure_detail(),
            Some(&FailureDetail {
                message: "no matching platform".to_owned(),
                category: Some(Category::Toolchain(failure_details::Toolchain {
                    code: failure_details::toolchain::Code::NoMatchingExecutionPlatform as i32,
                })),
            })
        );
    }

    /// Blaze-only test: `InvalidConfigurationException` (as the configuration
    /// functions' `ConfigurationError`) is a `DetailedException`
    /// (InvalidConfigurationException.java:68): without a code of its own,
    /// BuildConfiguration.INVALID_CONFIGURATION with its message.
    #[test]
    fn blaze_only_detailed_exception_invalid_configuration() {
        assert_eq!(
            failure_detail_of_cause(
                blaze_build_config::skyframe::ConfigurationError::InvalidConfiguration(
                    blaze_build_config::fragment::InvalidConfigurationException::new(
                        "bad configuration"
                    )
                )
            ),
            Some(FailureDetail {
                message: "bad configuration".to_owned(),
                category: Some(Category::BuildConfiguration(
                    failure_details::BuildConfiguration {
                        code: failure_details::build_configuration::Code::InvalidConfiguration
                            as i32,
                    }
                )),
            })
        );
    }

    /// Blaze-only test: `NoSuchPackagePieceException` is a `DetailedException`
    /// (NoSuchPackagePieceException.java:75-89): without a code of its own, PACKAGE_MISSING with
    /// its message, "no such package piece <id>: <raw message>" (:67), where the id of a BUILD
    /// file piece is "<PackagePieceIdentifier.ForBuildFile pkg=//pkg>"
    /// (PackagePieceIdentifier.java:66).
    #[test]
    fn blaze_only_detailed_exception_no_such_package_piece() {
        use blaze_packages::package::package_piece::{
            NoSuchPackagePieceException, PackagePieceIdentifier, PackagePieceIdentifierForBuildFile,
        };
        let e = NoSuchPackagePieceException::new(
            PackagePieceIdentifier::ForBuildFile(PackagePieceIdentifierForBuildFile::new(
                blaze_cmdline::PackageIdentifier::create_in_main_repo_str("pkg"),
            )),
            "gone",
            None,
        );
        assert_eq!(
            failure_detail_of_cause(e),
            Some(FailureDetail {
                message:
                    "no such package piece <PackagePieceIdentifier.ForBuildFile pkg=//pkg>: gone"
                        .to_owned(),
                category: Some(Category::PackageLoading(failure_details::PackageLoading {
                    code: failure_details::package_loading::Code::PackageMissing as i32,
                })),
            })
        );
    }

    /// Blaze-only test: the loading layer's classes come from blaze_sky_loading
    /// `detailed_exit_code_of`; a `TargetParsingException` gives its TargetPatterns code with
    /// its message (TargetParsingException.java:65, :76).
    #[test]
    fn blaze_only_detailed_exception_target_parsing_exception() {
        assert_eq!(
            failure_detail_of_cause(blaze_cmdline::TargetParsingException::new(
                "no such pattern",
                blaze_cmdline::TargetPatternsCode::TargetFormatInvalid,
            )),
            Some(FailureDetail {
                message: "no such pattern".to_owned(),
                category: Some(Category::TargetPatterns(failure_details::TargetPatterns {
                    code: failure_details::target_patterns::Code::TargetFormatInvalid as i32,
                })),
            })
        );
    }

    /// Blaze-only test: `ArtifactFunction.SourceArtifactException` is a `DetailedException`
    /// (ArtifactFunction.java:514): for an artifact without an owner label, "error reading file
    /// '<exec path>'" (:409), then ": " and the IOException's message, with
    /// Execution.SOURCE_INPUT_IO_EXCEPTION (:522-528).
    #[test]
    fn blaze_only_detailed_exception_source_artifact_exception() {
        let artifact = blaze_actions::Artifact::new_source_artifact(
            crate::testing::actions_test_util::dummy_artifact()
                .get_root()
                .clone(),
            blaze_vfs::PathFragment::create("/dummy"),
            blaze_actions::actions::action_lookup::ArtifactOwner::NullOwner,
        );
        assert_eq!(
            failure_detail_of_cause(
                blaze_sky_exec::artifact_function::SourceArtifactException::create(
                    &artifact,
                    &std::io::Error::other("unreadable"),
                )
            ),
            Some(FailureDetail {
                message: "error reading file '/dummy': unreadable".to_owned(),
                category: Some(Category::Execution(failure_details::Execution {
                    code: failure_details::execution::Code::SourceInputIoException as i32,
                })),
            })
        );
    }

    /// Blaze-only test: the detailed execution exceptions answer outside the execution
    /// sites too (traverseExceptionChain, getConfiguration): `ActionExecutionException`
    /// (ActionExecutionException.java:35), `InputFileErrorException` and
    /// `TopLevelOutputException` give their own failure detail.
    #[test]
    fn blaze_only_detailed_exception_execution_exceptions() {
        let failure_detail = FailureDetail {
            message: "action failed".to_owned(),
            category: Some(Category::Execution(failure_details::Execution {
                code: failure_details::execution::Code::NonActionExecutionFailure as i32,
            })),
        };
        assert_eq!(
            failure_detail_of_cause(ActionExecutionException::new(
                "action failed",
                None,
                false,
                failure_detail.clone(),
            )),
            Some(failure_detail.clone())
        );
        assert_eq!(
            failure_detail_of_cause(
                blaze_sky_exec::completion_function::InputFileErrorException {
                    message: "input missing".to_owned(),
                    detailed_exit_code: blaze_util::DetailedExitCode::of(failure_detail.clone()),
                }
            ),
            Some(failure_detail.clone())
        );
        assert_eq!(
            failure_detail_of_cause(
                blaze_sky_exec::completion_function::TopLevelOutputException {
                    message: "output missing".to_owned(),
                    detailed_exit_code: blaze_util::DetailedExitCode::of(failure_detail.clone()),
                }
            ),
            Some(failure_detail)
        );
    }

    /// `EvaluationResult.builder().addError(key, errorInfo).build()` for each entry.
    fn result_of(error_map: &[(SkyKey, ErrorInfo)]) -> EvaluationResult {
        EvaluationResult {
            values: Vec::new(),
            errors: error_map.to_vec(),
            catastrophe: None,
        }
    }

    /// `process_execution_errors` with the test's error map, `keepEdges = true` (as
    /// SkyframeErrorProcessorTest.java:75), an empty graph and the default reporter.
    fn process_execution_errors_of(
        error_map: &[(SkyKey, ErrorInfo)],
        event_handler: &Arc<dyn ExtendedEventHandler>,
        keep_going: bool,
        skyframe_error_handling_refactor: bool,
    ) -> Result<ErrorProcessingResult, RethrownException> {
        process_execution_errors_reporting_to(
            error_map,
            event_handler,
            keep_going,
            skyframe_error_handling_refactor,
            &*blaze_util::bug_report::default_instance(),
        )
    }

    /// [`process_execution_errors_of`] with the given bug reporter.
    fn process_execution_errors_reporting_to(
        error_map: &[(SkyKey, ErrorInfo)],
        event_handler: &Arc<dyn ExtendedEventHandler>,
        keep_going: bool,
        skyframe_error_handling_refactor: bool,
        bug_reporter: &dyn blaze_util::bug_report::BugReporter,
    ) -> Result<ErrorProcessingResult, RethrownException> {
        super::process_execution_errors(
            &result_of(error_map),
            error_map,
            &CyclesReporter::new(Vec::new()),
            event_handler,
            keep_going,
            /* keep_edges= */ true,
            &blaze_skyframe::EvaluatorBuilder::new().build(),
            bug_reporter,
            skyframe_error_handling_refactor,
        )
    }

    /// Blaze-only test helper: a reporter that records its reports as the exceptions'
    /// `toString()` texts, with the two `logUnexpected` overrides of
    /// BuildIntegrationTestCase.RecordingBugReporter (BuildIntegrationTestCase.java:1255, :1272,
    /// :1278), which record an `IllegalStateException` of the message instead of throwing. That
    /// class lives in a crate that depends on this one.
    #[derive(Default)]
    struct RecordingBugReporter(std::sync::Mutex<Vec<String>>);

    impl blaze_util::bug_report::BugReporter for RecordingBugReporter {
        fn log_unexpected(&self, message: &str) {
            self.send_bug_report(&format!("java.lang.IllegalStateException: {message}"));
        }

        fn log_unexpected_with_cause(&self, _exception: &str, message: &str) {
            // `new IllegalStateException(message, e)`, whose `toString()` does not show the cause.
            self.send_bug_report(&format!("java.lang.IllegalStateException: {message}"));
        }

        fn send_bug_report(&self, exception: &str) {
            self.0.lock().unwrap().push(exception.to_owned());
        }

        fn send_non_fatal_bug_report(&self, exception: &str) {
            self.0.lock().unwrap().push(exception.to_owned());
        }
    }
    use blaze_skyframe::{SkyFunctionException, Transience};

    fn analysis_error_key() -> ConfiguredTargetKey {
        ConfiguredTargetKey::builder()
            .set_label(Label::parse_canonical_unchecked("//analysis_err"))
            .build()
    }

    fn analysis_error_info() -> ErrorInfo {
        let analysis_exception = ConfiguredValueCreationException::new(
            None,
            "analysis exception",
            &Label::parse_canonical_unchecked("//analysis_err"),
            None,
            None,
            None,
        );
        ErrorInfo::from_exception(
            &SkyFunctionException::new(
                ConfiguredTargetFunctionException::Reported(analysis_exception),
                Transience::Persistent,
            ),
            /* is_transitively_transient= */ false,
        )
    }

    /// Blaze-only test (no Java test calls `processExecutionErrors`): with the refactor, an
    /// analysis-phase exception during execution is a crash
    /// (SkyframeErrorProcessor.java:266).
    #[test]
    #[should_panic(
        expected = "java.lang.IllegalStateException: Unexpected analysis phase exception:"
    )]
    fn process_execution_errors_with_refactor_crashes_on_an_analysis_exception() {
        let event_handler: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
        let _ = process_execution_errors_of(
            &[(SkyKey::new(analysis_error_key()), analysis_error_info())],
            &event_handler,
            /* keep_going= */ false,
            /* skyframe_error_handling_refactor= */ true,
        );
    }

    /// Blaze-only test: without the refactor (`processResult`) and without keep_going, a
    /// `DetailedException` rethrows as a `BuildFailedException` with its failure detail after
    /// `bugReporter.logUnexpected` (SkyframeErrorProcessor.java:900, :936, :1008-1015).
    #[test]
    fn blaze_only_process_execution_errors_without_refactor_no_keep_going_rethrows_and_logs_unexpected()
     {
        let event_handler: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
        let error_map = [(SkyKey::new(analysis_error_key()), analysis_error_info())];
        let expected =
            detailed_exception_failure_detail(analysis_error_info().get_exception().unwrap())
                .expect("a DetailedException");
        let bug_reporter = RecordingBugReporter::default();
        match process_execution_errors_reporting_to(
            &error_map,
            &event_handler,
            /* keep_going= */ false,
            /* skyframe_error_handling_refactor= */ false,
            &bug_reporter,
        ) {
            Err(RethrownException::BuildFailed {
                error: crate::build_tool::BuildToolError::BuildFailed { failure_detail, .. },
                ..
            }) => assert_eq!(failure_detail, expected),
            other => panic!("expected a BuildFailedException, got {other:?}"),
        }
        let reports = bug_reporter.0.lock().unwrap().clone();
        assert_eq!(reports.len(), 1, "bug reports: {reports:?}");
        // The rest of the text is the result's printed form (REMAINING row 48), not asserted.
        assert!(
            reports[0].starts_with(
                "java.lang.IllegalStateException: action terminated with unexpected exception \
                 with result "
            ),
            "bug report: {}",
            reports[0]
        );
    }

    /// Blaze-only test: without the refactor (`processResult`) and with keep_going, a
    /// `DetailedException` gives the build's exit code (SkyframeErrorProcessor.java:900, :936).
    #[test]
    fn blaze_only_process_execution_errors_without_refactor_keep_going_is_process_result() {
        let event_handler: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
        let error_map = [(SkyKey::new(analysis_error_key()), analysis_error_info())];
        let expected =
            detailed_exception_failure_detail(analysis_error_info().get_exception().unwrap())
                .expect("a DetailedException");
        let result = process_execution_errors_of(
            &error_map,
            &event_handler,
            /* keep_going= */ true,
            /* skyframe_error_handling_refactor= */ false,
        )
        .unwrap();
        assert_eq!(
            result
                .execution_detailed_exit_code()
                .and_then(|c| c.get_failure_detail()),
            Some(&expected)
        );
    }

    /// PORT: Java asserts that the thrown exception's cause is the analysis exception; the port
    /// keeps the cause's message in the exception's message
    /// (`ViewCreationFailedException.combineMessages`). The test parameter
    /// `includeExecutionPhase` is the loop.
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeErrorProcessorTest.java:46 SkyframeErrorProcessorTest.testProcessErrors_analysisErrorNoKeepGoing_throwsException
    #[test]
    fn test_process_errors_analysis_error_no_keep_going_throws_exception() {
        for include_execution_phase in [false, true] {
            let event_handler: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
            let result = result_of(&[(SkyKey::new(analysis_error_key()), analysis_error_info())]);
            let thrown = match process_errors_impl(
                &error_map_in_java_order(result.error_map(), None),
                &result,
                &CyclesReporter::new(Vec::new()),
                &event_handler,
                /* keep_going= */ false,
                /* keep_edges= */ true,
                &blaze_skyframe::EvaluatorBuilder::new().build(),
                /* bug_reporter= */ None,
                include_execution_phase,
            ) {
                Err(ProcessErrorsException::ViewCreationFailed(e)) => e,
                other => panic!("expected a ViewCreationFailedException, got {other:?}"),
            };
            assert_eq!(
                thrown.get_message(),
                "Analysis of target '//analysis_err:analysis_err' failed; build aborted: \
                 analysis exception"
            );
            // maybeContextualizeFailureDetail: the cause's failure detail, its message prefixed.
            assert_eq!(
                thrown.get_failure_detail(),
                &FailureDetail {
                    message: "Analysis of target '//analysis_err:analysis_err' failed; build \
                              aborted: analysis exception"
                        .to_owned(),
                    category: Some(Category::Analysis(failure_details::Analysis {
                        code: failure_details::analysis::Code::ConfiguredValueCreationFailed as i32,
                    })),
                }
            );
        }
    }

    /// The keep_going half of `processErrors` for the same error
    /// (SkyframeErrorProcessor.java:383-386, 665-683): no exception, an analysis error, and the
    /// warning `logOrPrintWarningsKeepGoing` prints.
    #[test]
    fn process_errors_analysis_error_keep_going_warns_and_aggregates() {
        let stored = Arc::new(StoredEventHandler::new());
        let event_handler: Arc<dyn ExtendedEventHandler> = stored.clone();
        let result = process_errors(
            &result_of(&[(SkyKey::new(analysis_error_key()), analysis_error_info())]),
            &CyclesReporter::new(Vec::new()),
            &event_handler,
            /* keep_going= */ true,
            /* keep_edges= */ true,
            &blaze_skyframe::EvaluatorBuilder::new().build(),
            /* bug_reporter= */ None,
        )
        .expect("no exception with keep_going");
        assert!(result.has_analysis_error());
        assert!(!result.has_loading_error());
        assert!(result.action_conflicts().is_empty());
        let messages: Vec<String> = stored
            .get_events()
            .iter()
            .map(|e| e.get_message().into_owned())
            .collect();
        assert_eq!(
            messages,
            vec![
                "errors encountered while analyzing target '//analysis_err:analysis_err', it \
                 will not be built.\nanalysis exception"
                    .to_owned()
            ]
        );
        // AnalysisFailureEvent.whileAnalyzingTarget(ctKey, rootCauses)
        assert_eq!(stored.get_posts().len(), 1);
    }

    // Java: com/google/devtools/build/lib/analysis/ViewCreationFailedException.java:49 ViewCreationFailedException.combineMessages
    #[test]
    fn view_creation_failed_exception_combines_messages() {
        let detail = create_failure_detail(
            "m".to_owned(),
            failure_details::analysis::Code::UnexpectedAnalysisException,
        );
        assert_eq!(
            ViewCreationFailedException::with_cause("a", detail.clone(), Some("b")).get_message(),
            "a: b"
        );
        assert_eq!(
            ViewCreationFailedException::with_cause("a", detail.clone(), Some("")).get_message(),
            "a"
        );
        assert_eq!(
            ViewCreationFailedException::with_cause("a", detail, None).get_message(),
            "a"
        );
    }
}

/// `SkyframeErrorProcessor.isExecutionException(cause)`, with the cause's class.
///
/// PORT: `TestExecException` is not a class of its own in blaze_exec (the test strategy raises
/// it as a marked `UserExecException`); the `ActionExecutionException` it causes tells
/// (`is_caused_by_test_exec_exception`), which is the `cause.getCause() instanceof
/// TestExecException` of `rethrow`. A `TestExecException` is never the error of a node itself.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:873 SkyframeErrorProcessor.isExecutionException
pub enum ExecutionExceptionCause<'a> {
    ActionExecution(&'a ActionExecutionException),
    InputFileError(&'a blaze_sky_exec::completion_function::InputFileErrorException),
    ArtifactNestedSetEval(&'a blaze_sky_exec::artifact_function::ArtifactNestedSetEvalException),
    // For top-level outputs errors in CompletionFunction.
    TopLevelOutput(&'a blaze_sky_exec::completion_function::TopLevelOutputException),
}

impl<'a> ExecutionExceptionCause<'a> {
    pub fn of(cause: &'a blaze_skyframe::SkyError) -> Option<ExecutionExceptionCause<'a>> {
        if let Some(e) = cause.downcast_ref::<ActionExecutionException>() {
            return Some(ExecutionExceptionCause::ActionExecution(e));
        }
        if let Some(e) =
            cause.downcast_ref::<blaze_sky_exec::completion_function::InputFileErrorException>()
        {
            return Some(ExecutionExceptionCause::InputFileError(e));
        }
        if let Some(e) = cause
            .downcast_ref::<blaze_sky_exec::artifact_function::ArtifactNestedSetEvalException>()
        {
            return Some(ExecutionExceptionCause::ArtifactNestedSetEval(e));
        }
        if let Some(e) =
            cause.downcast_ref::<blaze_sky_exec::completion_function::TopLevelOutputException>()
        {
            return Some(ExecutionExceptionCause::TopLevelOutput(e));
        }
        None
    }

    /// `DetailedException.getDetailedExitCode(cause)` of an execution exception: its code, or
    /// `None` for `ArtifactNestedSetEvalException`, which is not a `DetailedException`
    /// (callers that need the "unknown" code go through
    /// `get_execution_detailed_exit_code_from_cause`, which sends its bug report).
    pub fn get_detailed_exit_code(&self) -> Option<blaze_util::DetailedExitCode> {
        match self {
            ExecutionExceptionCause::ActionExecution(e) => Some(blaze_util::DetailedExitCode::of(
                e.get_failure_detail().clone(),
            )),
            ExecutionExceptionCause::InputFileError(e) => Some(e.detailed_exit_code.clone()),
            ExecutionExceptionCause::TopLevelOutput(e) => Some(e.detailed_exit_code.clone()),
            ExecutionExceptionCause::ArtifactNestedSetEval(_) => None,
        }
    }
}

/// The exit code of an execution exception without a `DetailedExitCode`, after a non-fatal bug
/// report. `cause_message` is the cause's `getMessage()`.
///
/// PORT: `bug_reporter` may be `None` as Java's may be null (`processErrors`' `@Nullable`,
/// :309); the report then fails as Java's call on null does.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:653 SkyframeErrorProcessor.sendBugReportAndCreateUnknownExecutionDetailedExitCode
pub fn send_bug_report_and_create_unknown_execution_detailed_exit_code(
    result: &EvaluationResult,
    cause_message: &str,
    bug_reporter: Option<&dyn blaze_util::bug_report::BugReporter>,
) -> blaze_util::DetailedExitCode {
    // An undetailed exception means we may incorrectly attribute responsibility for the failure:
    // we need to fix that. `new IllegalStateException(message, cause)`, whose `toString()` does
    // not show the cause.
    bug_reporter
        .expect("NullPointerException: bugReporter")
        .send_non_fatal_bug_report(&format!(
            "java.lang.IllegalStateException: action terminated with unexpected exception with \
             result {result:?}"
        ));
    let message =
        format!("Unexpected exception, please file an issue with the Bazel team: {cause_message}");
    blaze_util::DetailedExitCode::of(FailureDetail {
        message,
        category: Some(Category::Execution(failure_details::Execution {
            code: failure_details::execution::Code::UnexpectedException as i32,
        })),
    })
}

/// What [`rethrow`] throws.
#[derive(Clone, Debug)]
pub enum RethrownException {
    /// A `BuildFailedException` (`crate::build_tool::BuildToolError::BuildFailed`), with its `isCatastrophic()`.
    BuildFailed {
        error: crate::build_tool::BuildToolError,
        catastrophic: bool,
    },
    /// The `TestExecException` (its message) that caused an `ActionExecutionException`: a test
    /// failed without `--test_keep_going`.
    TestExec(String),
}

impl RethrownException {
    pub fn build_failed(error: crate::build_tool::BuildToolError) -> RethrownException {
        RethrownException::BuildFailed {
            error,
            catastrophic: false,
        }
    }
}

/// Figure out why an action's analysis/execution failed and rethrow the right kind of exception.
///
/// PORT: returns the `BuildFailedException` (or the `TestExecException`) it throws.
// Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:974 SkyframeErrorProcessor.rethrow
pub fn rethrow(
    cause: &ExecutionExceptionCause<'_>,
    bug_reporter: Option<&dyn blaze_util::bug_report::BugReporter>,
    result_for_debugging: &EvaluationResult,
) -> RethrownException {
    if let ExecutionExceptionCause::ActionExecution(e) = cause
        && e.is_caused_by_test_exec_exception()
    {
        // innerCause instanceof TestExecException: throw testExecException.
        // PORT: the ActionExecutionException's message is the TestExecException's
        // (`ActionExecutionException.fromExecException` without a subtask).
        return RethrownException::TestExec(e.get_message().to_owned());
    }
    match cause {
        ExecutionExceptionCause::ActionExecution(action_execution_cause) => {
            let mut message = action_execution_cause.get_message().to_owned();
            if let Some(action) = action_execution_cause.get_action() {
                message = format!("{} failed: {}", action.describe, message);
                // Sometimes ActionExecutionExceptions are caused by Actions with no owner.
                // PORT: the snapshot always has the owner's location.
                message = format!("{} {}", action.location, message);
            }
            let failure_detail = cause
                .get_detailed_exit_code()
                .and_then(|code| code.get_failure_detail().cloned())
                .expect("NullPointerException: detailedExitCode");
            RethrownException::BuildFailed {
                error: crate::build_tool::BuildToolError::BuildFailed {
                    // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:991 SkyframeErrorProcessor.rethrow
                    message: Some(message),
                    error_already_shown: !action_execution_cause.show_error(),
                    failure_detail,
                },
                catastrophic: action_execution_cause.is_catastrophe(),
            }
        }
        // throw inputFileErrorException: a BuildFailedException whose error is already shown.
        ExecutionExceptionCause::InputFileError(input_file_error_exception) => {
            // new InputFileErrorException(message, detailedExitCode): errorAlreadyShown true.
            // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:998 SkyframeErrorProcessor.rethrow
            // Java: com/google/devtools/build/lib/actions/InputFileErrorException.java:24 InputFileErrorException.<init>
            RethrownException::build_failed(crate::build_tool::BuildToolError::BuildFailed {
                message: Some(input_file_error_exception.message.clone()),
                error_already_shown: true,
                failure_detail: input_file_error_exception
                    .detailed_exit_code
                    .get_failure_detail()
                    .cloned()
                    .expect("NullPointerException: detailedExitCode"),
            })
        }
        // throw topLevelOutputException: a BuildFailedException whose error is already shown
        // (TopLevelOutputException.<init>: errorAlreadyShown = true, not catastrophic).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:1000 SkyframeErrorProcessor.rethrow
        ExecutionExceptionCause::TopLevelOutput(top_level_output_exception) => {
            // Java: com/google/devtools/build/lib/actions/TopLevelOutputException.java:31 TopLevelOutputException.<init>
            RethrownException::build_failed(crate::build_tool::BuildToolError::BuildFailed {
                message: Some(top_level_output_exception.message.clone()),
                error_already_shown: true,
                failure_detail: top_level_output_exception
                    .detailed_exit_code
                    .get_failure_detail()
                    .cloned()
                    .expect("NullPointerException: detailedExitCode"),
            })
        }
        // We encountered an exception we don't think we should have encountered. This can
        // indicate an exception-processing bug in our code, such as lower level exceptions not
        // being properly handled, or in our expectations in this method.
        ExecutionExceptionCause::ArtifactNestedSetEval(e) => {
            let failure_detail = send_bug_report_and_create_unknown_execution_detailed_exit_code(
                result_for_debugging,
                &e.to_string(),
                bug_reporter,
            )
            .get_failure_detail()
            .cloned()
            .expect("NullPointerException: unknownExitCode.getFailureDetail()");
            // Java: com/google/devtools/build/lib/skyframe/SkyframeErrorProcessor.java:1021 SkyframeErrorProcessor.rethrow
            RethrownException::build_failed(crate::build_tool::BuildToolError::BuildFailed {
                message: Some(failure_detail.message.clone()),
                error_already_shown: false,
                failure_detail,
            })
        }
    }
}
