//! The error and state types the configured-target producers share: `skyframe/
//! ConfiguredValueCreationException`, `analysis/config/DependencyEvaluationException`,
//! `analysis/InconsistentNullConfigException`, `analysis/TransitiveDependencyState`,
//! `analysis/TargetAndConfiguration`, `causes/{AnalysisFailedCause,LoadingFailedCause,LabelCause}`,
//! `skyframe/AspectCreationException` and
//! `analysis/producers/{DependencyError,DependencyContextError,MissingEdgeError}`.
//!
//! PORT: `AspectCreationException` lives here (not in blaze_analysis) because it carries
//! `NestedSet<Cause>` and `Cause` is defined in this crate.

use std::fmt;
use std::hash::BuildHasher;
use std::sync::Arc;

use blaze_analysis::aspect_key_creator::AspectKey;
use blaze_analysis::config::starlark_transition::TransitionException;
use blaze_analysis::config::transitions::TransitionCreationException;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::dependency_kind::DependencyKind;
use blaze_analysis::inconsistent_aspect_order_exception::InconsistentAspectOrderException;
use blaze_analysis::rule::action_conflict_exception::ActionConflictException;
use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_cmdline::Label;
use blaze_collect::nestedset::NestedSetKind;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_events::{Event, ExtendedEventHandler};
use blaze_packages::exceptions::{
    DetailedExitCode, FailureCode, NoSuchPackageKind, NoSuchThingException,
};
use blaze_packages::package::PackageMetadata;
use blaze_packages::target::Target;
use blaze_packages::target::target_utils::{
    format_missing_edge_with_attribute, get_location_maybe,
};
use blaze_starlark::Location;
use blaze_util::shared_table::SharedTable;

/// `blaze_starlark::Location` → event location.
pub fn event_location(location: Option<&Location>) -> Option<blaze_events::Location> {
    location.map(blaze_analysis::config::transitions::to_event_location)
}

/// Java `DetailedExitCode.of(FailureDetail{message, Analysis.CONFIGURED_VALUE_CREATION_FAILED})`.
// Java: com/google/devtools/build/lib/analysis/producers/TargetAndConfigurationProducer.java:345 TargetAndConfigurationProducer.createDetailedExitCode
// Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:109 ConfiguredValueCreationException.createDetailedExitCode
// Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetFunction.java:607 ConfiguredTargetFunction.createDetailedExitCode
pub fn create_detailed_exit_code(message: &str) -> DetailedExitCode {
    DetailedExitCode {
        message: message.to_owned(),
        code: FailureCode::Other("Analysis.CONFIGURED_VALUE_CREATION_FAILED".to_owned()),
    }
}

/// Java `ConfigurationId` of a configuration (`configurationIdMessage`): its checksum, or
/// `"none"` for the null configuration.
// Java: com/google/devtools/build/lib/analysis/producers/TargetAndConfigurationProducer.java:338 TargetAndConfigurationProducer.configurationIdMessage
pub fn configuration_id_message(options_checksum: Option<&str>) -> String {
    match options_checksum {
        None => "none".to_owned(),
        Some(c) => c.to_owned(),
    }
}

/// Java `BuildEventIdUtil.configurationId(BuildConfigurationValue)`.
pub fn configuration_id(configuration: Option<&BuildConfigurationValue>) -> Option<String> {
    Some(configuration_id_message(
        configuration.map(|c| c.checksum()),
    ))
}

/// Java `BuildEventIdUtil.configurationId(BuildConfigurationKey)`.
pub fn configuration_id_of_key(key: Option<&BuildConfigurationKey>) -> Option<String> {
    Some(configuration_id_message(
        key.map(|k| k.get_options_checksum()),
    ))
}

/// A root cause of an analysis failure (Java `Cause`: `AnalysisFailedCause`,
/// `LoadingFailedCause`).
///
/// `equals` and `hashCode` compare the fields, as the derives do; `toString` (a
/// `MoreObjects.toStringHelper` for debugging) is the `Debug` derive.
// Java: com/google/devtools/build/lib/causes/Cause.java:21 Cause
// Java: com/google/devtools/build/lib/causes/AnalysisFailedCause.java:71 AnalysisFailedCause.equals
// Java: com/google/devtools/build/lib/causes/AnalysisFailedCause.java:84 AnalysisFailedCause.hashCode
// Java: com/google/devtools/build/lib/causes/LabelCause.java:65 LabelCause.equals
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    // Java: com/google/devtools/build/lib/causes/AnalysisFailedCause.java:28 AnalysisFailedCause
    AnalysisFailed {
        label: Label,
        configuration: String,
        detailed_exit_code: DetailedExitCode,
    },
    // Java: com/google/devtools/build/lib/causes/LoadingFailedCause.java:24 LoadingFailedCause
    LoadingFailed {
        label: Label,
        detailed_exit_code: DetailedExitCode,
    },
    /// Class of Cause that just has a label.
    // Java: com/google/devtools/build/lib/causes/LabelCause.java:23 LabelCause
    Label {
        label: Label,
        detailed_exit_code: DetailedExitCode,
    },
}

impl Cause {
    // Java: com/google/devtools/build/lib/causes/AnalysisFailedCause.java:55 AnalysisFailedCause.getLabel
    // Java: com/google/devtools/build/lib/causes/LabelCause.java:41 LabelCause.getLabel
    pub fn get_label(&self) -> &Label {
        match self {
            Cause::AnalysisFailed { label, .. }
            | Cause::LoadingFailed { label, .. }
            | Cause::Label { label, .. } => label,
        }
    }

    // Java: com/google/devtools/build/lib/causes/AnalysisFailedCause.java:66 AnalysisFailedCause.getDetailedExitCode
    // Java: com/google/devtools/build/lib/causes/LabelCause.java:46 LabelCause.getDetailedExitCode
    pub fn get_detailed_exit_code(&self) -> &DetailedExitCode {
        match self {
            Cause::AnalysisFailed {
                detailed_exit_code, ..
            }
            | Cause::LoadingFailed {
                detailed_exit_code, ..
            }
            | Cause::Label {
                detailed_exit_code, ..
            } => detailed_exit_code,
        }
    }

    /// Java's `toString` (`MoreObjects.toStringHelper`). The configuration id is a
    /// `BuildEventId.ConfigurationId` message, printed in the text format; the detailed exit code
    /// prints as the lib/util `DetailedExitCode` it stands for.
    // Java: com/google/devtools/build/lib/causes/AnalysisFailedCause.java:41 AnalysisFailedCause.toString
    // Java: com/google/devtools/build/lib/causes/LabelCause.java:33 LabelCause.toString
    pub fn to_string_java(&self) -> String {
        match self {
            Cause::AnalysisFailed {
                label,
                configuration,
                detailed_exit_code,
            } => {
                let configuration_id = blaze_protos::text_format::message_to_string(
                    &blaze_protos::build_event_stream::build_event_id::ConfigurationId {
                        id: configuration.clone(),
                        ..Default::default()
                    },
                );
                // `detailedExitCode.getFailureDetail().getMessage()`.
                let message = &detailed_exit_code.message;
                let detailed_exit_code = detailed_exit_code.to_util();
                format!(
                    "AnalysisFailedCause{{label={label}, configurationId={configuration_id}, \
                     detailedExitCode={detailed_exit_code}, msg={message}}}"
                )
            }
            // `toStringHelper(this)` names the runtime class.
            Cause::LoadingFailed {
                label,
                detailed_exit_code,
            } => format!(
                "LoadingFailedCause{{label={label}, detailedExitCode={}}}",
                detailed_exit_code.to_util()
            ),
            Cause::Label {
                label,
                detailed_exit_code,
            } => format!(
                "LabelCause{{label={label}, detailedExitCode={}}}",
                detailed_exit_code.to_util()
            ),
        }
    }
}

/// Java `DetailedExitCodeComparator.chooseMoreImportantWithFirstIfTie(first, second)`.
///
/// PORT: the comparator orders by numeric exit code. Every code analysis produces here
/// (`Analysis.*`, `PackageLoading.*`) maps to exit code 1 (BUILD_FAILURE), so the first non-null
/// code always wins the tie.
// Java: com/google/devtools/build/lib/util/DetailedExitCode.java:190 DetailedExitCode.DetailedExitCodeComparator.chooseMoreImportantWithFirstIfTie
pub fn choose_more_important_with_first_if_tie(
    first: Option<DetailedExitCode>,
    second: Option<DetailedExitCode>,
) -> Option<DetailedExitCode> {
    match (first, second) {
        (None, second) => second,
        (first, None) => first,
        (Some(first), Some(_)) => Some(first),
    }
}

/// An exception indicating that there was a problem during the construction of a
/// `ConfiguredTargetValue`.
// Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:37 ConfiguredValueCreationException
#[derive(Clone, Debug, thiserror::Error)]
#[error("{message}")]
pub struct ConfiguredValueCreationException {
    location: Option<Location>,
    message: String,
    /// Java `BuildEventId configuration` (`None` is Java null).
    configuration: Option<String>,
    root_causes: NestedSet<Cause>,
    detailed_exit_code: DetailedExitCode,
}

impl ConfiguredValueCreationException {
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:46 ConfiguredValueCreationException.<init>
    pub fn new(
        location: Option<Location>,
        message: impl Into<String>,
        label: &Label,
        configuration: Option<String>,
        root_causes: Option<NestedSet<Cause>>,
        detailed_exit_code: Option<DetailedExitCode>,
    ) -> Self {
        let message = message.into();
        let exit_code = detailed_exit_code.unwrap_or_else(|| create_detailed_exit_code(&message));
        let root_causes = root_causes.unwrap_or_else(|| {
            NestedSetBuilder::create(
                Order::STABLE_ORDER,
                [Cause::AnalysisFailed {
                    label: label.clone(),
                    configuration: configuration.clone().unwrap_or_else(|| "none".to_owned()),
                    detailed_exit_code: exit_code.clone(),
                }],
            )
        });
        ConfiguredValueCreationException {
            location,
            message,
            configuration,
            root_causes,
            detailed_exit_code: exit_code,
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:66 ConfiguredValueCreationException.<init>
    pub fn for_target_full(
        target: &Target,
        configuration: Option<String>,
        message: impl Into<String>,
        root_causes: Option<NestedSet<Cause>>,
        detailed_exit_code: Option<DetailedExitCode>,
    ) -> Self {
        Self::new(
            Some(target.get_location()),
            message,
            target.get_label(),
            configuration,
            root_causes,
            detailed_exit_code,
        )
    }

    // Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:81 ConfiguredValueCreationException.<init>
    pub fn for_target(target: &Target, message: impl Into<String>) -> Self {
        Self::for_target_full(target, None, message, None, None)
    }

    pub fn get_message(&self) -> &str {
        &self.message
    }

    /// Clones this exception with its `message` field removed (what a `ReportedException`
    /// carries: the error was already reported to the user, so callers like `BuildTool` must not
    /// report it again).
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetEvaluationExceptions.java:34 ReportedException.withoutMessage
    pub fn without_message(&self) -> ConfiguredValueCreationException {
        ConfiguredValueCreationException {
            location: self.location.clone(),
            message: String::new(),
            configuration: self.configuration.clone(),
            root_causes: self.root_causes.clone(),
            detailed_exit_code: self.detailed_exit_code.clone(),
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:91 ConfiguredValueCreationException.getLocation
    pub fn get_location(&self) -> Option<&Location> {
        self.location.as_ref()
    }

    // Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:95 ConfiguredValueCreationException.getRootCauses
    pub fn get_root_causes(&self) -> &NestedSet<Cause> {
        &self.root_causes
    }

    // Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:100 ConfiguredValueCreationException.getConfiguration
    pub fn get_configuration(&self) -> Option<&String> {
        self.configuration.as_ref()
    }

    // Java: com/google/devtools/build/lib/skyframe/ConfiguredValueCreationException.java:105 ConfiguredValueCreationException.getDetailedExitCode
    pub fn get_detailed_exit_code(&self) -> &DetailedExitCode {
        &self.detailed_exit_code
    }
}

/// The cause of a [`DependencyEvaluationException`] (Java `getCause()`, one of the classes its
/// constructors take).
#[derive(Clone, Debug)]
pub enum DependencyEvaluationCause {
    Creation(ConfiguredValueCreationException),
    InconsistentAspectOrder(InconsistentAspectOrderException),
    /// `EvalException`, carried by its `getMessage()`.
    Eval(String),
}

/// Exception that signals an error during the evaluation of a configured target dependency.
// Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:38 DependencyEvaluationException
#[derive(Clone, Debug, thiserror::Error)]
#[error("{message}")]
pub struct DependencyEvaluationException {
    message: String,
    // Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:88 DependencyEvaluationException.getCause
    cause: DependencyEvaluationCause,
    /// Null denotes whatever default exit code callers choose.
    detailed_exit_code: Option<DetailedExitCode>,
    location: Option<Location>,
    dep_reported_own_error: bool,
}

impl DependencyEvaluationException {
    // Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:55 DependencyEvaluationException.<init>
    pub fn of_creation(
        cause: ConfiguredValueCreationException,
        dep_reported_own_error: bool,
    ) -> Self {
        DependencyEvaluationException {
            message: cause.get_message().to_owned(),
            detailed_exit_code: Some(cause.get_detailed_exit_code().clone()),
            location: cause.get_location().cloned(),
            cause: DependencyEvaluationCause::Creation(cause),
            dep_reported_own_error,
        }
    }

    /// Java `DependencyEvaluationException(InconsistentAspectOrderException)`.
    // Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:60 DependencyEvaluationException.<init>
    pub fn of_inconsistent_aspect_order(cause: InconsistentAspectOrderException) -> Self {
        // Calling logic doesn't provide an opportunity for this dependency to report its own
        // error.
        DependencyEvaluationException {
            message: cause.get_message().to_owned(),
            detailed_exit_code: None,
            location: Some(cause.get_location().clone()),
            cause: DependencyEvaluationCause::InconsistentAspectOrder(cause),
            dep_reported_own_error: false,
        }
    }

    /// Java `DependencyEvaluationException(EvalException, Location)`; `message` is the
    /// `EvalException`'s `getMessage()`.
    // Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:66 DependencyEvaluationException.<init>
    pub fn of_eval(message: String, location: Option<Location>) -> Self {
        // Calling logic doesn't provide an opportunity for this dependency to report its own
        // error.
        DependencyEvaluationException {
            cause: DependencyEvaluationCause::Eval(message.clone()),
            message,
            detailed_exit_code: None,
            location,
            dep_reported_own_error: false,
        }
    }

    pub fn get_message(&self) -> &str {
        &self.message
    }

    // Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:74 DependencyEvaluationException.getDetailedExitCode
    /// Returns the cause's `DetailedExitCode`. If `None`, the caller should choose a default.
    pub fn get_detailed_exit_code(&self) -> Option<&DetailedExitCode> {
        self.detailed_exit_code.as_ref()
    }

    // Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:79 DependencyEvaluationException.getLocation
    pub fn get_location(&self) -> Option<&Location> {
        self.location.as_ref()
    }

    // Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:83 DependencyEvaluationException.depReportedOwnError
    pub fn dep_reported_own_error(&self) -> bool {
        self.dep_reported_own_error
    }

    // Java: com/google/devtools/build/lib/analysis/config/DependencyEvaluationException.java:88 DependencyEvaluationException.getCause
    /// Java `getCause()`.
    pub fn get_cause(&self) -> &DependencyEvaluationCause {
        &self.cause
    }

    /// Java `getCause() instanceof ConfiguredValueCreationException`.
    pub fn get_creation_cause(&self) -> Option<&ConfiguredValueCreationException> {
        match &self.cause {
            DependencyEvaluationCause::Creation(c) => Some(c),
            _ => None,
        }
    }
}

/// An exception indicating that there was a problem creating an aspect.
// Java: com/google/devtools/build/lib/skyframe/AspectCreationException.java:32 AspectCreationException
#[derive(Clone, Debug, thiserror::Error)]
#[error("{message}")]
pub struct AspectCreationException {
    message: String,
    causes: NestedSet<Cause>,
    detailed_exit_code: DetailedExitCode,
}

impl AspectCreationException {
    // Java: com/google/devtools/build/lib/skyframe/AspectCreationException.java:38 AspectCreationException.<init>
    pub fn new(
        message: impl Into<String>,
        causes: NestedSet<Cause>,
        detailed_exit_code: DetailedExitCode,
    ) -> Self {
        AspectCreationException {
            message: message.into(),
            causes,
            detailed_exit_code,
        }
    }

    /// Java `AspectCreationException(message, currentTarget, configuration, detailedExitCode)`.
    // Java: com/google/devtools/build/lib/skyframe/AspectCreationException.java:45 AspectCreationException.<init>
    pub fn for_target_with_exit_code(
        message: impl Into<String>,
        current_target: &Label,
        configuration: Option<&BuildConfigurationValue>,
        detailed_exit_code: DetailedExitCode,
    ) -> Self {
        let causes = NestedSetBuilder::create(
            Order::STABLE_ORDER,
            [Cause::AnalysisFailed {
                label: current_target.clone(),
                configuration: configuration_id_message(configuration.map(|c| c.checksum())),
                detailed_exit_code: detailed_exit_code.clone(),
            }],
        );
        Self::new(message, causes, detailed_exit_code)
    }

    /// Java `AspectCreationException(message, currentTarget, configuration)`.
    // Java: com/google/devtools/build/lib/skyframe/AspectCreationException.java:60 AspectCreationException.<init>
    pub fn for_target(
        message: impl Into<String>,
        current_target: &Label,
        configuration: Option<&BuildConfigurationValue>,
    ) -> Self {
        let message = message.into();
        let detailed_exit_code =
            create_aspect_detailed_exit_code(&message, "ASPECT_CREATION_FAILED");
        Self::for_target_with_exit_code(message, current_target, configuration, detailed_exit_code)
    }

    /// Java `AspectCreationException(message, currentTarget, detailedExitCode)`.
    // Java: com/google/devtools/build/lib/skyframe/AspectCreationException.java:69 AspectCreationException.<init>
    pub fn for_label_with_exit_code(
        message: impl Into<String>,
        current_target: &Label,
        detailed_exit_code: DetailedExitCode,
    ) -> Self {
        Self::for_target_with_exit_code(message, current_target, None, detailed_exit_code)
    }

    /// Java `AspectCreationException(message, currentTarget)`.
    // Java: com/google/devtools/build/lib/skyframe/AspectCreationException.java:74 AspectCreationException.<init>
    pub fn for_label(message: impl Into<String>, current_target: &Label) -> Self {
        let message = message.into();
        let detailed_exit_code =
            create_aspect_detailed_exit_code(&message, "ASPECT_CREATION_FAILED");
        Self::for_target_with_exit_code(message, current_target, None, detailed_exit_code)
    }

    /// Java `AspectCreationException(message, LabelCause)`; `cause` is a [`Cause::Label`].
    // Java: com/google/devtools/build/lib/skyframe/AspectCreationException.java:79 AspectCreationException.<init>
    pub fn of_label_cause(message: impl Into<String>, cause: Cause) -> Self {
        let detailed_exit_code = cause.get_detailed_exit_code().clone();
        Self::new(
            message,
            NestedSetBuilder::create(Order::STABLE_ORDER, [cause]),
            detailed_exit_code,
        )
    }

    pub fn get_message(&self) -> &str {
        &self.message
    }

    pub fn get_causes(&self) -> &NestedSet<Cause> {
        &self.causes
    }

    pub fn get_detailed_exit_code(&self) -> &DetailedExitCode {
        &self.detailed_exit_code
    }
}

/// Java `DetailedExitCode.of(FailureDetail{message, Analysis.<code>})`.
// Java: com/google/devtools/build/lib/skyframe/AspectCreationException.java:95 AspectCreationException.createDetailedExitCode
pub fn create_aspect_detailed_exit_code(message: &str, code: &str) -> DetailedExitCode {
    DetailedExitCode {
        message: message.to_owned(),
        code: FailureCode::Other(format!("Analysis.{code}")),
    }
}

/// Thrown when a target that requires a configuration is requested with the null
/// configuration.
// Java: com/google/devtools/build/lib/analysis/InconsistentNullConfigException.java:17 InconsistentNullConfigException
#[derive(Clone, Debug, thiserror::Error)]
#[error("InconsistentNullConfigException")]
pub struct InconsistentNullConfigException;

/// The exceptions `ConfiguredTargetFunction.compute` throws (the cause of its
/// `SkyFunctionException`).
///
/// PORT: Java throws `ReportedException`/`UnreportedException` (wrapping a
/// `ConfiguredValueCreationException` or an `ActionConflictException`) and `DependencyException`
/// (wrapping a `NoSuchThingException` or an `InconsistentNullConfigException`); parents catch
/// the wrapped exception classes. One enum carries all of them.
#[derive(Clone, Debug, thiserror::Error)]
pub enum ConfiguredTargetFunctionException {
    /// `ReportedException(ConfiguredValueCreationException)`.
    #[error("{0}")]
    Reported(ConfiguredValueCreationException),
    /// `UnreportedException(ConfiguredValueCreationException)`.
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetEvaluationExceptions.java:52 UnreportedException.<init>
    #[error("{0}")]
    Unreported(ConfiguredValueCreationException),
    /// `UnreportedException(ActionConflictException)`.
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetEvaluationExceptions.java:56 UnreportedException.<init>
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetFunction.java:255 ConfiguredTargetFunction.compute
    #[error("{0}")]
    ActionConflict(ActionConflictException),
    /// `DependencyException(NoSuchThingException)` (`kind()` NO_SUCH_THING, `noSuchThing()`).
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetEvaluationExceptions.java:87 DependencyException.<init>
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetEvaluationExceptions.java:70 DependencyException.kind
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetEvaluationExceptions.java:78 DependencyException.noSuchThing
    #[error("{0}")]
    NoSuchThing(NoSuchThingException),
    /// `DependencyException(InconsistentNullConfigException)` (`kind()` INCONSISTENT_NULL_CONFIG,
    /// `inconsistentNullConfig()`).
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetEvaluationExceptions.java:82 DependencyException.<init>
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetEvaluationExceptions.java:74 DependencyException.inconsistentNullConfig
    #[error("{0}")]
    InconsistentNullConfig(InconsistentNullConfigException),
}

impl ConfiguredTargetFunctionException {
    /// The `ConfiguredValueCreationException` a parent catches, if this is one.
    pub fn as_configured_value_creation(&self) -> Option<&ConfiguredValueCreationException> {
        match self {
            ConfiguredTargetFunctionException::Reported(e)
            | ConfiguredTargetFunctionException::Unreported(e) => Some(e),
            _ => None,
        }
    }

    /// The `ActionConflictException` a parent or the error processor catches (Java
    /// `errorInfo.getException() instanceof ActionConflictException`), if this is one.
    pub fn as_action_conflict(&self) -> Option<&ActionConflictException> {
        match self {
            ConfiguredTargetFunctionException::ActionConflict(e) => Some(e),
            _ => None,
        }
    }
}

/// A `ConfiguredTargetFunctionException::ActionConflict` for the tests of the callers that catch
/// it: an `ActionConflictException` carries the artifact and the attempted action, here a
/// `FileWriteAction` of a dummy owner (`ActionsTestUtil.NULL_ACTION_OWNER`).
#[cfg(test)]
pub(crate) fn action_conflict_for_testing(message: &str) -> ConfiguredTargetFunctionException {
    use blaze_actions::actions::platform_info::empty_platform_info;
    use blaze_actions::analysis::actions::file_write_action::{Compression, FileWriteAction};
    use blaze_actions::{
        ActionLookupKeyRef, ActionOwner, ActionRef, Artifact, ArtifactRoot, RootType,
    };
    use blaze_vfs::{DigestHashFunction, Path, PathFragment, UnixFileSystem};

    let label = Label::parse_canonical_unchecked("//null/action:owner");
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let exec_root = Path::create(PathFragment::create("/execroot/_main"), &fs);
    let bin_root = ArtifactRoot::as_derived_root(
        &exec_root,
        RootType::OUTPUT,
        &["bazel-out", "k8-fastbuild", "bin"],
    );
    let artifact = Artifact::create_derived_artifact(
        bin_root.clone(),
        bin_root
            .get_exec_path()
            .get_relative(&PathFragment::create("null/action/out.txt")),
        ActionLookupKeyRef::new(
            ConfiguredTargetKey::builder()
                .set_label(label.clone())
                .set_configuration_key(None)
                .build(),
        ),
    );
    let owner = ActionOwner::create_dummy(
        Some(label),
        blaze_events::location::Location::new("dummy-file", 0, 0),
        "dummy-kind",
        "dummy-configuration-mnemonic",
        "dummy-configuration",
        None,
        false,
        Some(empty_platform_info()),
        Vec::new(),
        indexmap::IndexMap::new(),
    );
    let action: ActionRef = Arc::new(FileWriteAction::create(
        owner,
        artifact.clone(),
        "",
        false,
        Compression::DISALLOW,
    ));
    ConfiguredTargetFunctionException::ActionConflict(ActionConflictException::create_with_message(
        &artifact,
        &action,
        message.to_owned(),
        /* is_prefix_conflict= */ false,
    ))
}

/// What a lookup of a `CONFIGURED_TARGET` dependency produced (Java's
/// `ValueOrException3Sink<ConfiguredValueCreationException, NoSuchThingException,
/// InconsistentNullConfigException>`).
#[derive(Clone, Debug)]
pub enum ConfiguredTargetLookupError {
    Creation(ConfiguredValueCreationException),
    NoSuchThing(NoSuchThingException),
    InconsistentNullConfig(InconsistentNullConfigException),
}

/// The catch closure of a `CONFIGURED_TARGET` lookup (Java `getValueOrThrow(key,
/// ConfiguredValueCreationException.class, NoSuchThingException.class,
/// InconsistentNullConfigException.class)`).
pub fn catch_configured_target_error(
    e: &blaze_skyframe::SkyError,
) -> Option<ConfiguredTargetLookupError> {
    let e = e.downcast_ref::<ConfiguredTargetFunctionException>()?;
    match e {
        ConfiguredTargetFunctionException::Reported(c)
        | ConfiguredTargetFunctionException::Unreported(c) => {
            Some(ConfiguredTargetLookupError::Creation(c.clone()))
        }
        ConfiguredTargetFunctionException::NoSuchThing(n) => {
            Some(ConfiguredTargetLookupError::NoSuchThing(n.clone()))
        }
        ConfiguredTargetFunctionException::InconsistentNullConfig(i) => Some(
            ConfiguredTargetLookupError::InconsistentNullConfig(i.clone()),
        ),
        ConfiguredTargetFunctionException::ActionConflict(_) => None,
    }
}

/// A target and its configuration (`None` for the null configuration).
// Java: com/google/devtools/build/lib/analysis/TargetAndConfiguration.java:29 TargetAndConfiguration
#[derive(Clone, Debug)]
pub struct TargetAndConfiguration {
    target: Target,
    configuration: Option<Arc<BuildConfigurationValue>>,
}

impl TargetAndConfiguration {
    pub fn new(target: Target, configuration: Option<Arc<BuildConfigurationValue>>) -> Self {
        TargetAndConfiguration {
            target,
            configuration,
        }
    }

    pub fn get_target(&self) -> &Target {
        &self.target
    }

    pub fn get_label(&self) -> &Label {
        self.target.get_label()
    }

    pub fn get_configuration(&self) -> Option<&Arc<BuildConfigurationValue>> {
        self.configuration.as_ref()
    }

    /// Java `getConfigurationKey()`.
    pub fn get_configuration_key(&self) -> Option<BuildConfigurationKey> {
        self.configuration.as_ref().map(|c| c.get_key())
    }
}

/// Transitive state of a configured target's dependency resolution (root causes, packages).
// Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:41 TransitiveDependencyState
pub struct TransitiveDependencyState {
    transitive_root_causes: NestedSetBuilder<Cause>,
    /// Non-null when transitive packages are tracked.
    package_collector: Option<PackageCollector>,
    /// Java `prerequisitePackages` (`p -> null` when `None`).
    prerequisite_packages: Option<blaze_analysis::analysis_services::PrerequisitePackageFunction>,
}

/// Collects package metadata of dependencies to be unified in a NestedSet, with bookkeeping so
/// the result is deterministic (Skyframe work may complete in arbitrary order).
// Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:161 TransitiveDependencyState.PackageCollector
struct PackageCollector {
    /// Keeps packages that were added directly as a list. These will be sorted.
    packages: Vec<Arc<PackageMetadata>>,
    /// Stores transitive package metadata of `ConfiguredTargetValue`s, in
    /// `CONFIGURED_TARGET_KEY_ORDERING`.
    configured_target_packages: Vec<(ConfiguredTargetKey, NestedSet<RepoMappingPackageMetadata>)>,
    /// Stores transitive package metadata of `AspectValue`s, in `ASPECT_KEY_ORDERING`.
    aspect_packages: Vec<(AspectKey, NestedSet<RepoMappingPackageMetadata>)>,
}

type RepoMappingPackageMetadata =
    blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingPackageMetadata;

/// Java `CONFIGURED_TARGET_KEY_ORDERING`: label, then execution platform label (nulls first),
/// then configuration options checksum (nulls first).
// Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:199 TransitiveDependencyState.CONFIGURED_TARGET_KEY_ORDERING
fn configured_target_key_ordering(
    a: &ConfiguredTargetKey,
    b: &ConfiguredTargetKey,
) -> std::cmp::Ordering {
    a.get_label()
        .cmp(b.get_label())
        .then_with(|| {
            a.get_execution_platform_label()
                .cmp(&b.get_execution_platform_label())
        })
        .then_with(|| {
            a.get_configuration_key()
                .map(|k| k.get_options_checksum())
                .cmp(&b.get_configuration_key().map(|k| k.get_options_checksum()))
        })
}

/// `set`, or if it is of one package the equal set of another target: the files of a package have
/// the package alone.
///
/// Not a set of several: a builder takes one that it is given twice once, but each of two equal
/// ones, and the key of the repo mapping manifest action shows the difference. Equal sets of one
/// element count once in both cases.
///
/// PORT: no Java counterpart (memory).
fn shared_packages(
    set: NestedSet<RepoMappingPackageMetadata>,
) -> NestedSet<RepoMappingPackageMetadata> {
    static SETS: SharedTable<NestedSet<RepoMappingPackageMetadata>, 64, 64> = SharedTable::new();
    if !matches!(set.children_kind(), NestedSetKind::Leaf(_)) {
        return set;
    }
    let hash = blaze_util::FastFixedState::default().hash_one(set.shallow_hash_code());
    SETS.get_or_insert(
        hash,
        |other| set.shallow_equals(Some(other)),
        |_| 0,
        || set.clone(),
    )
}

impl PackageCollector {
    /// Constructs the deterministically ordered result. It's safe to call this multiple times.
    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:182 TransitiveDependencyState.PackageCollector.buildSet
    fn build_set(&self) -> NestedSet<RepoMappingPackageMetadata> {
        let mut result = NestedSetBuilder::stable_order();
        let mut packages = self.packages.clone();
        packages.sort_by(|a, b| a.package_identifier.cmp(&b.package_identifier));
        result.add_all(
            packages
                .iter()
                .map(|pkg| RepoMappingPackageMetadata::new(Arc::clone(pkg))),
        );
        for (_, package_set) in &self.configured_target_packages {
            result.add_transitive(package_set);
        }
        for (_, package_set) in &self.aspect_packages {
            result.add_transitive(package_set);
        }
        shared_packages(result.build())
    }
}

impl TransitiveDependencyState {
    /// Sets Java's `prerequisitePackages` constructor argument (the default is `p -> null`,
    /// which makes every dependency's package a Skyframe lookup).
    pub fn set_prerequisite_packages(
        &mut self,
        prerequisite_packages: Option<
            blaze_analysis::analysis_services::PrerequisitePackageFunction,
        >,
    ) {
        self.prerequisite_packages = prerequisite_packages;
    }

    /// The package of a dependency if the graph already has it (no dependency edge).
    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:145 TransitiveDependencyState.getDependencyPackage
    pub fn get_dependency_package(
        &self,
        package_id: &blaze_cmdline::PackageIdentifier,
    ) -> Option<Arc<blaze_packages::package::package::Package>> {
        self.prerequisite_packages
            .as_ref()
            .and_then(|f| f(package_id))
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:76 TransitiveDependencyState.<init>
    pub fn new(store_transitive_packages: bool) -> Self {
        TransitiveDependencyState {
            transitive_root_causes: NestedSetBuilder::stable_order(),
            package_collector: if store_transitive_packages {
                Some(PackageCollector {
                    packages: Vec::new(),
                    configured_target_packages: Vec::new(),
                    aspect_packages: Vec::new(),
                })
            } else {
                None
            },
            prerequisite_packages: None,
        }
    }

    pub fn transitive_root_causes(&self) -> &NestedSetBuilder<Cause> {
        &self.transitive_root_causes
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:96 TransitiveDependencyState.transitivePackages
    /// PORT: Java's `NestedSet<Package.Metadata>`; Blaze keeps the two fields the runfiles repo
    /// mapping manifest reads.
    pub fn transitive_packages(&self) -> Option<NestedSet<RepoMappingPackageMetadata>> {
        Some(self.package_collector.as_ref()?.build_set())
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:103 TransitiveDependencyState.addTransitiveCauses
    pub fn add_transitive_causes(&mut self, transitive_causes: &NestedSet<Cause>) {
        self.transitive_root_causes
            .add_transitive(transitive_causes);
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:107 TransitiveDependencyState.addTransitiveCause
    pub fn add_transitive_cause(&mut self, cause: Cause) {
        self.transitive_root_causes.add(cause);
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:111 TransitiveDependencyState.hasRootCause
    pub fn has_root_cause(&self) -> bool {
        !self.transitive_root_causes.is_empty()
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:115 TransitiveDependencyState.storeTransitivePackages
    pub fn store_transitive_packages(&self) -> bool {
        self.package_collector.is_some()
    }

    /// Adds to the set of transitive package metadata if `store_transitive_packages` is true.
    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:120 TransitiveDependencyState.updateTransitivePackages
    pub fn update_transitive_packages(&mut self, pkg: &Arc<PackageMetadata>) {
        if let Some(c) = &mut self.package_collector {
            c.packages.push(pkg.clone());
        }
    }

    /// Adds to the set of transitive package metadata if `store_transitive_packages` is true.
    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:128 TransitiveDependencyState.updateTransitivePackages
    pub fn update_transitive_packages_of_configured_target(
        &mut self,
        key: &ConfiguredTargetKey,
        packages: &NestedSet<RepoMappingPackageMetadata>,
    ) {
        if let Some(c) = &mut self.package_collector {
            // TreeMap.put: replaces an equal key's value.
            match c
                .configured_target_packages
                .binary_search_by(|(k, _)| configured_target_key_ordering(k, key))
            {
                Ok(i) => c.configured_target_packages[i].1 = packages.clone(),
                Err(i) => c
                    .configured_target_packages
                    .insert(i, (key.clone(), packages.clone())),
            }
        }
    }

    /// Adds to the set of transitive package metadata if `store_transitive_packages` is true.
    // Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:137 TransitiveDependencyState.updateTransitivePackages
    pub fn update_transitive_packages_of_aspect(
        &mut self,
        key: &AspectKey,
        packages: &NestedSet<RepoMappingPackageMetadata>,
    ) {
        if let Some(c) = &mut self.package_collector {
            // TreeMap.put: replaces an equal key's value.
            match c
                .aspect_packages
                .binary_search_by(|(k, _)| aspect_key_ordering(k, key))
            {
                Ok(i) => c.aspect_packages[i].1 = packages.clone(),
                Err(i) => c.aspect_packages.insert(i, (key.clone(), packages.clone())),
            }
        }
    }
}

/// Java `ASPECT_KEY_ORDERING`: the base configured target key, then the aspect key graphs
/// (`AspectKeyDescriptorGraphComparator`, a new instance per comparison).
// Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:206 TransitiveDependencyState.ASPECT_KEY_ORDERING
fn aspect_key_ordering(a: &AspectKey, b: &AspectKey) -> std::cmp::Ordering {
    configured_target_key_ordering(
        a.get_base_configured_target_key(),
        b.get_base_configured_target_key(),
    )
    .then_with(|| {
        let mut visited = std::collections::HashSet::new();
        aspect_key_descriptor_graph_compare(&mut visited, a, b)
    })
}

/// Compares the `AspectKey` graph structure for specific dependencies (Java
/// `AspectKeyDescriptorGraphComparator.compare`; `visited` is the comparator instance's state).
// Java: com/google/devtools/build/lib/analysis/TransitiveDependencyState.java:232 TransitiveDependencyState.AspectKeyDescriptorGraphComparator.compare
fn aspect_key_descriptor_graph_compare(
    visited: &mut std::collections::HashSet<blaze_packages::aspect::AspectDescriptor>,
    left: &AspectKey,
    right: &AspectKey,
) -> std::cmp::Ordering {
    let left_descriptor = left.get_aspect_descriptor();
    let right_descriptor = right.get_aspect_descriptor();
    if left_descriptor != right_descriptor {
        return left_descriptor
            .get_description()
            .cmp(&right_descriptor.get_description());
    }
    if !visited.insert(left_descriptor.clone()) {
        return std::cmp::Ordering::Equal;
    }
    // Ordering.lexicographical(this).compare(left.getBaseKeys(), right.getBaseKeys())
    let left_keys = left.get_base_keys();
    let right_keys = right.get_base_keys();
    for (l, r) in left_keys.iter().zip(right_keys.iter()) {
        let c = aspect_key_descriptor_graph_compare(visited, l, r);
        if c != std::cmp::Ordering::Equal {
            return c;
        }
    }
    left_keys.len().cmp(&right_keys.len())
}

/// Tagged union of the errors of the dependency map producers (Java `DependencyError`).
// Java: com/google/devtools/build/lib/analysis/producers/DependencyError.java:30 DependencyError
#[derive(Clone, Debug)]
pub enum DependencyError {
    DependencyOptionsParsing(String),
    DependencyTransition(TransitionException),
    Materializer(String),
    /// `InvalidVisibilityDependencyException(label)` (its `label()`).
    // Java: com/google/devtools/build/lib/analysis/InvalidVisibilityDependencyException.java:24 InvalidVisibilityDependencyException.<init>
    // Java: com/google/devtools/build/lib/analysis/InvalidVisibilityDependencyException.java:29 InvalidVisibilityDependencyException.label
    InvalidVisibility(Label),
    AspectEvaluation(DependencyEvaluationException),
    AspectCreation(AspectCreationException),
    PlatformMapping(String),
    InvalidPlatform(String),
    TransitionCreation(TransitionCreationException),
    BuildOptionsScope(String),
}

impl DependencyError {
    /// The `Kind` ordinal (declaration order of Java's enum).
    fn kind_ordinal(&self) -> u8 {
        match self {
            DependencyError::DependencyOptionsParsing(_) => 0,
            DependencyError::DependencyTransition(_) => 1,
            DependencyError::Materializer(_) => 2,
            DependencyError::InvalidVisibility(_) => 3,
            DependencyError::AspectEvaluation(_) => 4,
            DependencyError::AspectCreation(_) => 5,
            DependencyError::PlatformMapping(_) => 6,
            DependencyError::InvalidPlatform(_) => 7,
            DependencyError::TransitionCreation(_) => 8,
            DependencyError::BuildOptionsScope(_) => 9,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyError.java:78 DependencyError.isSecondErrorMoreImportant
    pub fn is_second_error_more_important(
        first: &DependencyError,
        second: &DependencyError,
    ) -> bool {
        // There isn't a good way to prioritize when the type matches, so we just keep the first.
        first.kind_ordinal() > second.kind_ordinal()
    }
}

/// Tagged union of the errors of the dependency context producers (Java
/// `DependencyContextError`).
// Java: com/google/devtools/build/lib/analysis/producers/DependencyContextError.java:24 DependencyContextError
#[derive(Clone, Debug)]
pub enum DependencyContextError {
    /// `ToolchainException`: P's error type, carried with its message and the
    /// `asConfiguredValueCreationException` it converts to.
    Toolchain(blaze_analysis::toolchains::ToolchainException),
    ConfiguredValueCreation(ConfiguredValueCreationException),
    /// `IncompatibleTargetException`: the incompatible target's value.
    IncompatibleTarget(Arc<blaze_analysis::configured_target_value::ConfiguredTargetValue>),
    /// `ConfiguredAttributeMapper.ValidationException`.
    Validation(blaze_analysis::config::configured_attribute_mapper::ValidationException),
}

/// A dependency edge whose target could not be loaded (Java `MissingEdgeError`).
// Java: com/google/devtools/build/lib/analysis/producers/MissingEdgeError.java:47 MissingEdgeError
#[derive(Clone, Debug)]
pub struct MissingEdgeError {
    kind: DependencyKind,
    label: Label,
    cause: NoSuchThingException,
}

impl MissingEdgeError {
    pub fn new(kind: DependencyKind, label: Label, cause: NoSuchThingException) -> Self {
        MissingEdgeError { kind, label, cause }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/MissingEdgeError.java:59 MissingEdgeError.emitCausesAndEvents
    pub fn emit_causes_and_events(
        &self,
        from_node: &TargetAndConfiguration,
        transitive_state: &mut TransitiveDependencyState,
        listener: &dyn ExtendedEventHandler,
    ) {
        let from = from_node.get_target();
        let label = &self.label;
        let cause = &self.cause;

        if let NoSuchThingException::Package(p) = cause {
            if p.kind() == NoSuchPackageKind::RepositoryFetch {
                let repository_label = Label::create_in_package(
                    &blaze_cmdline::label_constants::EXTERNAL_PACKAGE_IDENTIFIER,
                    label.get_repository().get_name(),
                )
                .unwrap_or_else(|_| label.clone());
                transitive_state.add_transitive_cause(Cause::LoadingFailed {
                    label: repository_label,
                    detailed_exit_code: cause.get_detailed_exit_code(),
                });
                listener.handle(&Event::error_at(
                    event_location(get_location_maybe(from).as_ref()),
                    format!(
                        "{} depends on {} in repository {} which failed to fetch. {}",
                        from.get_label(),
                        label,
                        label.get_repository(),
                        cause.get_message()
                    ),
                ));
                return;
            }
        }

        match cause {
            NoSuchThingException::Package(_) => {
                // Blames the rule for specifying an unavailable package.
                let configuration = from_node.get_configuration();
                // AnalysisRootCauseEvent.withConfigurationValue(configuration, label, message)
                listener.post(Arc::new(
                    blaze_analysis::rule::rule_error_consumer::AnalysisRootCauseEvent::with_configuration_value(
                        configuration.cloned(),
                        label.clone(),
                        cause.get_message().to_owned(),
                    ),
                ));
                transitive_state.add_transitive_cause(Cause::AnalysisFailed {
                    label: label.clone(),
                    configuration: configuration_id_message(configuration.map(|c| c.checksum())),
                    detailed_exit_code: cause.get_detailed_exit_code(),
                });
            }
            NoSuchThingException::Target(t) => {
                // If the child target was present, it already has an associated
                // LoadingFailedCause.
                if !t.has_target() {
                    transitive_state.add_transitive_cause(Cause::LoadingFailed {
                        label: label.clone(),
                        detailed_exit_code: cause.get_detailed_exit_code(),
                    });
                }
            }
            _ => {}
        }

        let message = if self.kind.is_toolchain() {
            format!(
                "Target '{}' depends on toolchain '{}', which cannot be found: {}'",
                from.get_label(),
                label,
                cause.get_message()
            )
        } else {
            format_missing_edge_with_attribute(
                Some(from),
                label,
                cause,
                self.kind.get_attribute().map(|a| &**a),
            )
        };
        listener.handle(&Event::error_at(
            event_location(get_location_maybe(from).as_ref()),
            message,
        ));
    }
}

impl fmt::Display for MissingEdgeError {
    // Java: com/google/devtools/build/lib/analysis/producers/MissingEdgeError.java:116 MissingEdgeError.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "MissingEdgeError{{kind={:?}, label={}, cause={}}}",
            self.kind, self.label, self.cause
        )
    }
}
