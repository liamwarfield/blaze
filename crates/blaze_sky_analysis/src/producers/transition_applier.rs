//! Port of `analysis/producers/TransitionApplier.java` as a state machine
//! (`blaze_skyframe::state`). The `BuildConfigurationKeyMapProducer` it hands the options to is in
//! blaze_build_config (`build_configuration_key_producer`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use blaze_analysis::analysis_services::AnalysisServices;
use blaze_analysis::config::starlark_transition::{
    ComputeTransitionError, StarlarkBuildSettingsDetailsKey, StarlarkBuildSettingsDetailsValue,
    StarlarkTransitionCache, TransitionException, command_line_flag_aliases,
    does_starlark_transition,
};
use blaze_analysis::config::transitions::ConfigurationTransition;
use blaze_analysis::toolchains::{ToolchainException, ToolchainExceptionKind};
use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_build_config::build_configuration_key_producer::{
    BuildConfigurationKeyErrorSink, BuildConfigurationKeyMapProducer,
    BuildConfigurationKeyMapResultSink,
};
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::platform::SharedPlatformValueProvider;
use blaze_build_config::skyframe::ConfigurationEnvironment;
use blaze_cmdline::Label;
use blaze_events::StoredEventHandler;
use blaze_options::OptionsParsingException;
use blaze_skyframe::state::{Driver, Next, StateMachine, Tasks, next, state};
use blaze_skyframe::{Environment, Interrupted, SkyError};
use indexmap::IndexMap;

/// The errors `TransitionApplier.ResultSink` (and `BuildConfigurationKeyMapProducer.ResultSink`)
/// accept.
#[derive(Clone, Debug)]
pub enum TransitionApplierError {
    /// `acceptTransitionError(TransitionException)`.
    Transition(TransitionException),
    /// `acceptOptionsParsingError(OptionsParsingException)` (its message).
    OptionsParsing(String),
    /// `acceptPlatformMappingError(PlatformMappingException)`.
    PlatformMapping(String),
    /// `acceptPlatformFlagsError(InvalidPlatformException)`.
    PlatformFlags(String),
    /// `acceptBuildOptionsScopeFunctionError(BuildOptionsScopeFunctionException)`.
    BuildOptionsScope(String),
}

impl TransitionApplierError {
    pub fn get_message(&self) -> String {
        match self {
            TransitionApplierError::Transition(e) => e.0.clone(),
            TransitionApplierError::OptionsParsing(m)
            | TransitionApplierError::PlatformMapping(m)
            | TransitionApplierError::PlatformFlags(m)
            | TransitionApplierError::BuildOptionsScope(m) => m.clone(),
        }
    }

    /// The message of an `InvalidPlatformException`, which the PLATFORM function throws as a
    /// [`ToolchainException`] of kind `InvalidPlatform` (the only exception the PLATFORM lookup
    /// hands to `acceptPlatformFlagsError`).
    pub fn of_invalid_platform(error: &SkyError) -> TransitionApplierError {
        match error
            .downcast_ref::<ToolchainException>()
            .filter(|t| t.kind() == ToolchainExceptionKind::InvalidPlatform)
        {
            Some(t) => TransitionApplierError::PlatformFlags(t.get_message().to_owned()),
            None => panic!(
                "IllegalStateException: not an InvalidPlatformException: {}",
                error
            ),
        }
    }
}

/// The outcome of a producer: `Ok(None)` when a dependency is missing (Skyframe restart).
pub type Produced<T> = Result<Option<T>, Interrupted>;

/// Java `TransitionApplier.ResultSink`.
// Java: com/google/devtools/build/lib/analysis/producers/TransitionApplier.java:41 TransitionApplier.ResultSink
pub trait TransitionApplierResultSink: BuildConfigurationKeyMapResultSink {
    // Java: com/google/devtools/build/lib/analysis/producers/TransitionApplier.java:42 TransitionApplier.ResultSink.acceptTransitionError
    fn accept_transition_error(&self, e: TransitionException);
}

/// The provider that recognizes the PLATFORM function's `InvalidPlatformException` (Java catches
/// it by class), from the configuration client of `env`.
pub fn platform_value_provider(env: &Environment<'_>) -> SharedPlatformValueProvider {
    env.client::<ConfigurationEnvironment>()
        .expect("ConfigurationEnvironment client")
        .platforms
        .clone()
}

/// Applies a transition to a configuration and maps each resulting `BuildOptions` to its
/// `BuildConfigurationKey` (Java `TransitionApplier`, then `BuildConfigurationKeyMapProducer`).
///
/// PORT: Java takes the `StarlarkTransitionCache` from the `PrerequisiteParameters`; Blaze's is
/// the process-wide `StarlarkTransitionCache::get()`, and the Starlark semantics come from
/// `services`.
// Java: com/google/devtools/build/lib/analysis/producers/TransitionApplier.java:39 TransitionApplier
pub struct TransitionApplier<'a> {
    label: Label,
    from_configuration: BuildConfigurationKey,
    transition: ConfigurationTransition,
    services: &'a AnalysisServices,
    sink: Rc<dyn TransitionApplierResultSink + 'a>,
    event_handler: &'a StoredEventHandler,
    platforms: SharedPlatformValueProvider,
    run_after: RefCell<Next<'a>>,
    build_settings_details_value: RefCell<Option<Arc<StarlarkBuildSettingsDetailsValue>>>,
}

impl<'a> TransitionApplier<'a> {
    // Java: com/google/devtools/build/lib/analysis/producers/TransitionApplier.java:61 TransitionApplier.<init>
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        label: Label,
        from_configuration: BuildConfigurationKey,
        transition: ConfigurationTransition,
        services: &'a AnalysisServices,
        sink: Rc<dyn TransitionApplierResultSink + 'a>,
        event_handler: &'a StoredEventHandler,
        platforms: SharedPlatformValueProvider,
        run_after: Next<'a>,
    ) -> Box<dyn StateMachine<'a> + 'a> {
        let this = Rc::new(TransitionApplier {
            label,
            from_configuration,
            transition,
            services,
            sink,
            event_handler,
            platforms,
            run_after: RefCell::new(run_after),
            build_settings_details_value: RefCell::new(None),
        });
        state(move |tasks| this.step(tasks))
    }

    fn run_after(&self) -> Next<'a> {
        self.run_after.borrow_mut().take()
    }

    /// `new BuildConfigurationKeyMapProducer(this.sink, this.runAfter, options, this.label)`.
    fn build_configuration_key_map_producer(
        &self,
        options: IndexMap<String, Arc<BuildOptions>>,
    ) -> Box<dyn StateMachine<'a> + 'a> {
        BuildConfigurationKeyMapProducer::new(
            self.sink.clone(),
            self.run_after(),
            options,
            Some(self.label.clone()),
            self.platforms.clone(),
        )
    }

    // Java: com/google/devtools/build/lib/analysis/producers/TransitionApplier.java:79 TransitionApplier.step
    // PORT: `StarlarkTransition.doesStarlarkTransition` throws no TransitionException in Blaze
    // (`does_starlark_transition` visits the transition tree without failing), so the first
    // `acceptTransitionError` of `step` has no counterpart.
    fn step(self: Rc<Self>, tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        if !does_starlark_transition(&self.transition) {
            // The exec transition's finalizer evaluates the Starlark exec transition: its
            // InterruptedException leaves the step as in Java.
            let Ok(options) = self.transition.apply_arc(
                self.from_configuration.get_options(),
                self.event_handler,
                &self.services.starlark_semantics,
            ) else {
                return Err(Interrupted);
            };
            return Ok(Some(self.build_configuration_key_map_producer(options)));
        }

        let starlark_build_settings = StarlarkTransitionCache::get()
            .get_all_starlark_build_settings(
                &self.transition,
                &command_line_flag_aliases(self.from_configuration.get_options()),
            );
        if starlark_build_settings.is_empty() {
            // Quick escape if transition doesn't use any Starlark build settings.
            *self.build_settings_details_value.borrow_mut() =
                Some(Arc::new(StarlarkBuildSettingsDetailsValue::empty()));
            return self.apply_starlark_transition(tasks);
        }
        let this = self.clone();
        tasks.look_up_typed_or_throw(
            StarlarkBuildSettingsDetailsKey::key(&starlark_build_settings),
            // TransitionException.class
            |e: &SkyError| e.downcast_ref::<TransitionException>().cloned(),
            move |result| this.accept_value_or_exception(result),
        );
        next(move |tasks| self.apply_starlark_transition(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/TransitionApplier.java:113 TransitionApplier.acceptValueOrException
    fn accept_value_or_exception(
        &self,
        result: Result<Arc<StarlarkBuildSettingsDetailsValue>, TransitionException>,
    ) {
        match result {
            Ok(value) => *self.build_settings_details_value.borrow_mut() = Some(value),
            Err(e) => self.sink.accept_transition_error(e),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/TransitionApplier.java:125 TransitionApplier.applyStarlarkTransition
    fn apply_starlark_transition(
        self: Rc<Self>,
        _tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let Some(build_settings_details_value) = self.build_settings_details_value.borrow().clone()
        else {
            return Ok(self.run_after()); // There was an error.
        };
        let transitioned_options = match StarlarkTransitionCache::get().compute_if_absent_arc(
            self.from_configuration.get_options(),
            &self.transition,
            &build_settings_details_value,
            self.event_handler,
            &self.services.starlark_semantics,
        ) {
            Ok(options) => options,
            Err(ComputeTransitionError::Exception(e)) => {
                self.sink.accept_transition_error(e);
                return Ok(self.run_after());
            }
            // Java: the InterruptedException of computeIfAbsent leaves the step.
            // Java: com/google/devtools/build/lib/analysis/producers/TransitionApplier.java:125 TransitionApplier.applyStarlarkTransition
            Err(ComputeTransitionError::Interrupted) => return Err(Interrupted),
        };
        Ok(Some(self.build_configuration_key_map_producer(
            transitioned_options,
        )))
    }
}

/// The sink of [`apply_transition`]: the transitioned configurations, or the first error.
#[derive(Default)]
struct ApplyTransitionSink {
    configurations: RefCell<Option<IndexMap<String, BuildConfigurationKey>>>,
    error: RefCell<Option<TransitionApplierError>>,
}

impl ApplyTransitionSink {
    fn accept_error(&self, error: TransitionApplierError) {
        let mut slot = self.error.borrow_mut();
        if slot.is_none() {
            *slot = Some(error);
        }
    }
}

impl BuildConfigurationKeyErrorSink for ApplyTransitionSink {
    fn accept_options_parsing_error(&self, e: OptionsParsingException) {
        self.accept_error(TransitionApplierError::OptionsParsing(
            e.get_message().to_owned(),
        ));
    }

    fn accept_platform_mapping_error(&self, e: String) {
        self.accept_error(TransitionApplierError::PlatformMapping(e));
    }

    fn accept_platform_flags_error(&self, error: SkyError) {
        self.accept_error(TransitionApplierError::of_invalid_platform(&error));
    }

    fn accept_build_options_scope_function_error(&self, e: SkyError) {
        self.accept_error(TransitionApplierError::BuildOptionsScope(e.to_string()));
    }
}

impl BuildConfigurationKeyMapResultSink for ApplyTransitionSink {
    fn accept_transitioned_configurations(
        &self,
        transitioned_options: IndexMap<String, BuildConfigurationKey>,
    ) {
        *self.configurations.borrow_mut() = Some(transitioned_options);
    }
}

impl TransitionApplierResultSink for ApplyTransitionSink {
    fn accept_transition_error(&self, e: TransitionException) {
        self.accept_error(TransitionApplierError::Transition(e));
    }
}

/// Drives a [`TransitionApplier`] alone in `env` (the `TransitionApplier` that
/// `RuleTransitionApplier.computeTransition` enqueues runs after every other lookup of its
/// producer, so it has the rounds of its own): the transitioned configurations, or the first
/// error the sink accepted. `Ok(None)` when a dependency is missing.
// Java: com/google/devtools/build/lib/analysis/producers/RuleTransitionApplier.java:247 RuleTransitionApplier.computeTransition
pub fn apply_transition(
    env: &mut Environment<'_>,
    services: &AnalysisServices,
    label: &Label,
    from_configuration: &BuildConfigurationKey,
    transition: &ConfigurationTransition,
    event_handler: &StoredEventHandler,
) -> Produced<Result<IndexMap<String, BuildConfigurationKey>, TransitionApplierError>> {
    let sink = Rc::new(ApplyTransitionSink::default());
    let platforms = platform_value_provider(env);
    let mut driver = Driver::new(TransitionApplier::new(
        label.clone(),
        from_configuration.clone(),
        transition.clone(),
        services,
        sink.clone(),
        event_handler,
        platforms,
        /* run_after= */ None,
    ));
    // PORT: one iteration is one Skyframe run of the enclosing function, whose compute state
    // keeps the driver. Java returns null when a lookup is not done and runs again when the deps
    // are done; here the deferred deps are completed (`complete_deferred`) and the driver is
    // driven again. An accepted error is thrown at once (the enclosing function's code after its
    // drive), except with keep_going, where Java's evaluator does not let a function complete
    // with values missing and runs it again first (AbstractParallelEvaluator.java:482-487).
    loop {
        let complete = driver.drive(env)?;
        let has_error = sink.error.borrow().is_some();
        if env.has_deferred() && (!has_error || env.keep_going()) {
            if env.has_dep_error_key() {
                // Java: a dep in error or in a cycle without keep_going sets depErrorKey; the
                // function returns null and is not restarted, and its undone deps are not
                // enqueued (AbstractParallelEvaluator.java:625-684). The engine takes the
                // deferred deps back.
                return Ok(None);
            }
            env.complete_deferred()?;
            if env.values_missing() {
                // Java restarts the function only when its deps are done: a deferred dep in
                // error without keep_going, or in a cycle, ends the run (error bubbling).
                return Ok(None);
            }
            continue;
        }
        if let Some(error) = sink.error.borrow_mut().take() {
            return Ok(Some(Err(error)));
        }
        if !complete {
            return Ok(None);
        }
        return match sink.configurations.borrow_mut().take() {
            Some(configurations) => Ok(Some(Ok(configurations))),
            None => Ok(None),
        };
    }
}
