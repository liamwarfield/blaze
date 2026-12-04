//! Ports of `analysis/producers/BuildConfigurationKeyMapProducer.java`,
//! `analysis/producers/BuildConfigurationKeyProducer.java` and
//! `analysis/producers/PlatformProducer.java` as state machines (`blaze_skyframe::state`), driven
//! by `BuildConfigurationKeyFunction` (`crate::skyframe`) and by the analysis producers
//! (blaze_sky_analysis `TransitionApplier`).
//!
//! PORT: a producer is an `Rc` of its fields (mutable ones in `RefCell`s); its sink methods take
//! `&self`, and its states are closures that hold the `Rc` (see `blaze_skyframe::state`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_optdefs::fragment::core_options::CoreOptions;
use blaze_optdefs::fragment::platform_options::PlatformOptions;
use blaze_options::OptionsParsingException;
use blaze_skyframe::state::{Next, StateMachine, Tasks, done, next, state};
use blaze_skyframe::{Interrupted, SkyError};
use indexmap::IndexMap;

use crate::build_configuration_key::BuildConfigurationKey;
use crate::build_options::{BuildOptions, ScopeType};
use crate::build_options_scope_value::{BuildOptionsScopeKey, BuildOptionsScopeValue};
use crate::platform::{PlatformValue, PlatformValueKey, SharedPlatformValueProvider};
use crate::skyframe::{
    BASELINE_CONFIGURATION, ConfigurationError, PlatformMappingSkyKey, PlatformMappingValue,
    reset_flags,
};

/// The errors `BuildConfigurationKeyProducer.ResultSink` and
/// `BuildConfigurationKeyMapProducer.ResultSink` accept (the same four methods in both).
///
/// PORT: a `PlatformMappingException` is its message (see `ConfigurationError::PlatformMapping`);
/// an `InvalidPlatformException` (blaze_analysis `ToolchainException`, which this crate cannot
/// name) and a `BuildOptionsScopeFunctionException` are the `SkyError`s Skyframe delivered.
pub trait BuildConfigurationKeyErrorSink {
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:57 BuildConfigurationKeyProducer.ResultSink.acceptOptionsParsingError
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:42 BuildConfigurationKeyMapProducer.ResultSink.acceptOptionsParsingError
    fn accept_options_parsing_error(&self, e: OptionsParsingException);

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:59 BuildConfigurationKeyProducer.ResultSink.acceptPlatformMappingError
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:44 BuildConfigurationKeyMapProducer.ResultSink.acceptPlatformMappingError
    fn accept_platform_mapping_error(&self, e: String);

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:61 BuildConfigurationKeyProducer.ResultSink.acceptPlatformFlagsError
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:46 BuildConfigurationKeyMapProducer.ResultSink.acceptPlatformFlagsError
    fn accept_platform_flags_error(&self, error: SkyError);

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:63 BuildConfigurationKeyProducer.ResultSink.acceptBuildOptionsScopeFunctionError
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:48 BuildConfigurationKeyMapProducer.ResultSink.acceptBuildOptionsScopeFunctionError
    fn accept_build_options_scope_function_error(&self, e: SkyError);
}

/// Java `BuildConfigurationKeyProducer.ResultSink<C>`.
// Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:55 BuildConfigurationKeyProducer.ResultSink
pub trait BuildConfigurationKeyResultSink<C>: BuildConfigurationKeyErrorSink {
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:65 BuildConfigurationKeyProducer.ResultSink.acceptTransitionedConfiguration
    fn accept_transitioned_configuration(
        &self,
        context: C,
        transitioned_option_key: BuildConfigurationKey,
    );
}

/// Java `BuildConfigurationKeyMapProducer.ResultSink`.
// Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:41 BuildConfigurationKeyMapProducer.ResultSink
pub trait BuildConfigurationKeyMapResultSink: BuildConfigurationKeyErrorSink {
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:50 BuildConfigurationKeyMapProducer.ResultSink.acceptTransitionedConfigurations
    fn accept_transitioned_configurations(
        &self,
        transitioned_options: IndexMap<String, BuildConfigurationKey>,
    );
}

// -------------------------------------------------------------------------------------------
// BuildConfigurationKeyMapProducer.

/// Calculates the `BuildConfigurationKey`s of the given `BuildOptions` (Java
/// `BuildConfigurationKeyMapProducer`): one `BuildConfigurationKeyProducer` per option set, run
/// concurrently.
// Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:36 BuildConfigurationKeyMapProducer
pub struct BuildConfigurationKeyMapProducer<'a> {
    sink: Rc<dyn BuildConfigurationKeyMapResultSink + 'a>,
    run_after: RefCell<Next<'a>>,
    options: IndexMap<String, Arc<BuildOptions>>,
    label: Option<Label>,
    /// PORT: the provider that recognizes the PLATFORM function's `InvalidPlatformException`
    /// (Java catches it by class).
    platforms: SharedPlatformValueProvider,
    results: RefCell<HashMap<String, BuildConfigurationKey>>,
}

impl<'a> BuildConfigurationKeyMapProducer<'a> {
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:63 BuildConfigurationKeyMapProducer.<init>
    pub fn new(
        sink: Rc<dyn BuildConfigurationKeyMapResultSink + 'a>,
        run_after: Next<'a>,
        options: IndexMap<String, Arc<BuildOptions>>,
        label: Option<Label>,
        platforms: SharedPlatformValueProvider,
    ) -> Box<dyn StateMachine<'a> + 'a> {
        let results = RefCell::new(HashMap::with_capacity(options.len()));
        let this = Rc::new(BuildConfigurationKeyMapProducer {
            sink,
            run_after: RefCell::new(run_after),
            options,
            label,
            platforms,
            results,
        });
        state(move |tasks| this.step(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:72 BuildConfigurationKeyMapProducer.step
    fn step(self: Rc<Self>, tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        for (context, build_options) in &self.options {
            tasks.enqueue(BuildConfigurationKeyProducer::new(
                self.clone() as Rc<dyn BuildConfigurationKeyResultSink<String> + 'a>,
                context.clone(),
                build_options.clone(),
                self.label.clone(),
                self.platforms.clone(),
            ));
        }
        next(move |tasks| self.combine_results(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:87 BuildConfigurationKeyMapProducer.combineResults
    fn combine_results(self: Rc<Self>, _tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        let output: IndexMap<String, BuildConfigurationKey> = {
            let results = self.results.borrow();
            // Some keys didn't get a result: there was an error, which was already reported.
            if results.len() != self.options.len() {
                return done();
            }
            self.options
                .keys()
                .map(|transition_key| {
                    (
                        transition_key.clone(),
                        results
                            .get(transition_key)
                            .expect("a result per transition key")
                            .clone(),
                    )
                })
                .collect()
        };
        self.sink.accept_transitioned_configurations(output);
        Ok(self.run_after.borrow_mut().take())
    }
}

impl BuildConfigurationKeyErrorSink for BuildConfigurationKeyMapProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:103 BuildConfigurationKeyMapProducer.acceptOptionsParsingError
    fn accept_options_parsing_error(&self, e: OptionsParsingException) {
        self.sink.accept_options_parsing_error(e);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:108 BuildConfigurationKeyMapProducer.acceptPlatformMappingError
    fn accept_platform_mapping_error(&self, e: String) {
        self.sink.accept_platform_mapping_error(e);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:113 BuildConfigurationKeyMapProducer.acceptPlatformFlagsError
    fn accept_platform_flags_error(&self, error: SkyError) {
        self.sink.accept_platform_flags_error(error);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:124 BuildConfigurationKeyMapProducer.acceptBuildOptionsScopeFunctionError
    fn accept_build_options_scope_function_error(&self, e: SkyError) {
        self.sink.accept_build_options_scope_function_error(e);
    }
}

impl BuildConfigurationKeyResultSink<String> for BuildConfigurationKeyMapProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyMapProducer.java:118 BuildConfigurationKeyMapProducer.acceptTransitionedConfiguration
    fn accept_transitioned_configuration(
        &self,
        transition_key: String,
        transitioned_option_key: BuildConfigurationKey,
    ) {
        self.results
            .borrow_mut()
            .insert(transition_key, transitioned_option_key);
    }
}

// -------------------------------------------------------------------------------------------
// BuildConfigurationKeyProducer.

/// Creates the `BuildConfigurationKey` of one `BuildOptions`: applies the target platform's
/// `flags` or the platform mapping, then the scopes of the Starlark flags (Java
/// `BuildConfigurationKeyProducer`).
///
/// PORT: Java's `runAfter` is `StateMachine.DONE` at every construction
/// (`BuildConfigurationKeyMapProducer.step`, the only caller); it is not a parameter here, so the
/// steps that return it end the machine.
// Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:49 BuildConfigurationKeyProducer
pub struct BuildConfigurationKeyProducer<'a, C> {
    sink: Rc<dyn BuildConfigurationKeyResultSink<C> + 'a>,
    context: C,
    options: Arc<BuildOptions>,
    label: Option<Label>,
    platforms: SharedPlatformValueProvider,
    target_platform_value: RefCell<Option<Arc<PlatformValue>>>,
    platform_mapping_value: RefCell<Option<Arc<PlatformMappingValue>>>,
    build_options_scope_value: RefCell<Option<Arc<BuildOptionsScopeValue>>>,
    post_platform_processed_options: RefCell<Option<Arc<BuildOptions>>>,
    baseline_configuration: RefCell<Option<Arc<BuildOptions>>>,
}

impl<'a, C: Clone + 'a> BuildConfigurationKeyProducer<'a, C> {
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:109 BuildConfigurationKeyProducer.<init>
    pub fn new(
        sink: Rc<dyn BuildConfigurationKeyResultSink<C> + 'a>,
        context: C,
        options: Arc<BuildOptions>,
        label: Option<Label>,
        platforms: SharedPlatformValueProvider,
    ) -> Box<dyn StateMachine<'a> + 'a> {
        let this = Rc::new(BuildConfigurationKeyProducer {
            sink,
            context,
            options,
            label,
            platforms,
            target_platform_value: RefCell::new(None),
            platform_mapping_value: RefCell::new(None),
            build_options_scope_value: RefCell::new(None),
            post_platform_processed_options: RefCell::new(None),
            baseline_configuration: RefCell::new(None),
        });
        state(move |tasks| this.step(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:122 BuildConfigurationKeyProducer.step
    fn step(self: Rc<Self>, tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        // Short-circuit if there are no platform options.
        let Some(platform_options) = self.options.get::<PlatformOptions>() else {
            *self.post_platform_processed_options.borrow_mut() = Some(self.options.clone());
            return next(move |tasks| self.find_build_options_scopes(tasks));
        };

        let target_platforms = &platform_options.platforms;
        if target_platforms.len() == 1 {
            // TODO: https://github.com/bazelbuild/bazel/issues/19807 - We define this flag to
            //  only use the first value and ignore any subsequent ones. Remove this check as part
            //  of cleanup.
            let platform_label = target_platforms[0].0.clone();
            let flag_alias_mappings = self
                .options
                .get::<CoreOptions>()
                .expect("NullPointerException: CoreOptions")
                .get_command_line_flag_aliases();
            let run_after = {
                let this = self.clone();
                state(move |tasks| this.check_target_platform_flags(tasks))
            };
            tasks.enqueue(platform_producer(
                platform_label,
                flag_alias_mappings,
                self.clone() as Rc<dyn PlatformResultSink + 'a>,
                self.platforms.clone(),
                run_after,
            ));
            // `return runAfter`: DONE (see the type's PORT note).
            done()
        } else {
            // Verify.verify(targetPlatforms.isEmpty())
            if !target_platforms.is_empty() {
                panic!("VerifyException: expected no target platforms or exactly one");
            }
            next(move |tasks| self.merge_from_platform_mapping(tasks))
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:152 BuildConfigurationKeyProducer.checkTargetPlatformFlags
    fn check_target_platform_flags(
        self: Rc<Self>,
        _tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let Some(target_platform_value) = self.target_platform_value.borrow().clone() else {
            return done(); // Error.
        };
        match &target_platform_value.parsed_flags {
            Some(parsed_flags) => {
                *self.post_platform_processed_options.borrow_mut() =
                    Some(parsed_flags.merge_with(&self.options).get_options().clone());
                next(move |tasks| self.find_build_options_scopes(tasks))
            }
            None => next(move |tasks| self.merge_from_platform_mapping(tasks)),
        }
    }

    /// Performs a lookup for `BuildOptionsScopeValue` via `BuildOptionsScopeFunction` given the
    /// post-platform-processed options. This is only done if there are any flag that has
    /// `ScopeType.PROJECT` or its `ScopeType` is not yet resolved.
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:170 BuildConfigurationKeyProducer.findBuildOptionsScopes
    fn find_build_options_scopes(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let post_platform_processed_options = self
            .post_platform_processed_options
            .borrow()
            .clone()
            .expect("NullPointerException: postPlatformProcessedOptions");
        // including platform-based flags in skykey for scopes lookUp
        if post_platform_processed_options
            .get_starlark_options()
            .is_empty()
        {
            return next(move |tasks| self.possibly_apply_scopes(tasks));
        }

        // the list of flags that are either project scoped or their scopes are not yet resolved.
        // Lookup via BuildOptionsScopeFunction will be done for these flags
        let mut flags_with_incomplete_scope_info: Vec<Label> = Vec::new();
        for key in post_platform_processed_options
            .get_starlark_options()
            .keys()
        {
            let scope_type = post_platform_processed_options
                .get_scope_type_map()
                .get(key);
            // scope is null is applicable for cases where a transition applies starlark flags
            // that are not already part of the baseline configuration.
            if scope_type.is_none() || scope_type == Some(&ScopeType::PROJECT) {
                flags_with_incomplete_scope_info.push(key.clone());
            }
        }

        // if flagsWithIncompleteScopeInfo is empty, we do not need to do any further lookUp for
        // the ScopeType and ScopeDefinition
        if flags_with_incomplete_scope_info.is_empty() {
            return next(move |tasks| self.possibly_apply_scopes(tasks));
        }

        let build_options_scope_value_key = BuildOptionsScopeKey::create(
            post_platform_processed_options,
            flags_with_incomplete_scope_info,
        );
        // `tasks.lookUp(buildOptionsScopeValueKey, (Consumer<SkyValue>) this)`
        // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:263 BuildConfigurationKeyProducer.accept
        let this = self.clone();
        tasks.look_up_typed(build_options_scope_value_key, move |value| {
            *this.build_options_scope_value.borrow_mut() = Some(value);
        });
        next(move |tasks| self.possibly_apply_scopes(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:209 BuildConfigurationKeyProducer.mergeFromPlatformMapping
    fn merge_from_platform_mapping(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let mapping_key = PlatformMappingSkyKey(
            self.options
                .get::<PlatformOptions>()
                .expect("NullPointerException: PlatformOptions")
                .platform_mapping_key
                .clone(),
        );
        let this = self.clone();
        tasks.look_up_typed_or_throw(
            mapping_key,
            // PlatformMappingException.class
            |e: &SkyError| match e.downcast_ref::<ConfigurationError>() {
                Some(ConfigurationError::PlatformMapping(m)) => Some(m.clone()),
                _ => None,
            },
            move |result| this.accept_value_or_exception(result),
        );
        next(move |tasks| self.apply_platform_mapping(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:217 BuildConfigurationKeyProducer.applyPlatformMapping
    fn apply_platform_mapping(
        self: Rc<Self>,
        _tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let Some(platform_mapping_value) = self.platform_mapping_value.borrow().clone() else {
            return done(); // Error.
        };
        match platform_mapping_value.map(&self.options) {
            Ok(key) => {
                *self.post_platform_processed_options.borrow_mut() =
                    Some(key.get_options().clone());
                next(move |tasks| self.find_build_options_scopes(tasks))
            }
            Err(e) => {
                self.sink.accept_options_parsing_error(e);
                // `return runAfter`: DONE.
                done()
            }
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:231 BuildConfigurationKeyProducer.acceptValueOrException
    fn accept_value_or_exception(&self, result: Result<Arc<PlatformMappingValue>, String>) {
        match result {
            Err(exception) => self.sink.accept_platform_mapping_error(exception),
            Ok(value) => *self.platform_mapping_value.borrow_mut() = Some(value),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:268 BuildConfigurationKeyProducer.possiblyApplyScopes
    fn possibly_apply_scopes(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let post_platform_processed_options = self
            .post_platform_processed_options
            .borrow()
            .clone()
            .expect("NullPointerException: postPlatformProcessedOptions");
        // This is not the same as null associated with Skyframe lookUp. This happens when scoping
        // logic is not enabled. This means the lookup via BuildOptionsScopesFunction was not
        // performed.
        let build_options_scope_value = self.build_options_scope_value.borrow().clone();
        let Some(build_options_scope_value) = build_options_scope_value else {
            return self.finish_configuration_key_processing(post_platform_processed_options);
        };
        if post_platform_processed_options
            .get_starlark_options()
            .is_empty()
        {
            return self.finish_configuration_key_processing(post_platform_processed_options);
        }

        let should_apply_scopes = build_options_scope_value
            .get_fully_resolved_scopes()
            .values()
            .any(|scope| scope.get_scope_type() == ScopeType::PROJECT);

        if !should_apply_scopes {
            return self.finish_configuration_key_processing(
                build_options_scope_value
                    .get_resolved_build_options_with_scope_types()
                    .clone(),
            );
        }

        // TODO: b/390669368 - The same performance issue still exists if we reach this point.
        let this = self.clone();
        tasks.look_up_typed(BASELINE_CONFIGURATION.get_key(), move |value| {
            *this.baseline_configuration.borrow_mut() =
                Some((*BASELINE_CONFIGURATION.downcast(&value)).clone());
        });
        next(move |tasks| self.apply_scopes(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:292 BuildConfigurationKeyProducer.applyScopes
    fn apply_scopes(self: Rc<Self>, _tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        let build_options_scope_value = self
            .build_options_scope_value
            .borrow()
            .clone()
            .expect("NullPointerException: buildOptionsScopeValue");
        let baseline_configuration = self
            .baseline_configuration
            .borrow()
            .clone()
            .expect("NullPointerException: baselineConfiguration");
        let resolved = build_options_scope_value.get_resolved_build_options_with_scope_types();
        // baselineConfiguration.getStarlarkOptions().equals(resolved.getStarlarkOptions())
        let baseline_starlark_options = baseline_configuration.get_starlark_options();
        let resolved_starlark_options = resolved.get_starlark_options();
        let starlark_options_equal = baseline_starlark_options.len()
            == resolved_starlark_options.len()
            && resolved_starlark_options.iter().all(|(key, value)| {
                baseline_starlark_options
                    .get(key)
                    .is_some_and(|baseline_value| baseline_value.java_equals(value))
            });
        let final_build_options = if starlark_options_equal {
            resolved.clone()
        } else {
            reset_flags(
                &build_options_scope_value,
                &baseline_configuration,
                self.label.as_ref(),
            )
        };
        self.finish_configuration_key_processing(final_build_options)
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:301 BuildConfigurationKeyProducer.finishConfigurationKeyProcessing
    fn finish_configuration_key_processing(
        &self,
        final_build_options: Arc<BuildOptions>,
    ) -> Result<Next<'a>, Interrupted> {
        self.sink.accept_transitioned_configuration(
            self.context.clone(),
            BuildConfigurationKey::create(final_build_options),
        );
        // `return runAfter`: DONE.
        done()
    }
}

impl<C> PlatformResultSink for BuildConfigurationKeyProducer<'_, C> {
    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:248 BuildConfigurationKeyProducer.acceptPlatformValue
    fn accept_platform_value(&self, value: Arc<PlatformValue>) {
        *self.target_platform_value.borrow_mut() = Some(value);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:253 BuildConfigurationKeyProducer.acceptPlatformInfoError
    fn accept_platform_info_error(&self, error: SkyError) {
        self.sink.accept_platform_flags_error(error);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/BuildConfigurationKeyProducer.java:258 BuildConfigurationKeyProducer.acceptOptionsParsingError
    fn accept_options_parsing_error(&self, error: OptionsParsingException) {
        self.sink.accept_options_parsing_error(error);
    }
}

// -------------------------------------------------------------------------------------------
// PlatformProducer.

/// Java `PlatformProducer.ResultSink`.
///
/// PORT: an `InvalidPlatformException` is the `SkyError` Skyframe delivered (see
/// [`BuildConfigurationKeyErrorSink`]).
// Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:34 PlatformProducer.ResultSink
pub trait PlatformResultSink {
    // Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:35 PlatformProducer.ResultSink.acceptPlatformValue
    fn accept_platform_value(&self, value: Arc<PlatformValue>);

    // Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:37 PlatformProducer.ResultSink.acceptPlatformInfoError
    fn accept_platform_info_error(&self, error: SkyError);

    // Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:39 PlatformProducer.ResultSink.acceptOptionsParsingError
    fn accept_options_parsing_error(&self, error: OptionsParsingException);
}

/// The exceptions a PLATFORM lookup of `PlatformProducer` handles.
enum PlatformLookupError {
    InvalidPlatform(SkyError),
    OptionsParsing(OptionsParsingException),
}

/// Retrieves the `PlatformValue` of a platform label (Java `PlatformProducer`).
// Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:31 PlatformProducer
// Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:48 PlatformProducer.<init>
pub fn platform_producer<'a>(
    platform_label: Label,
    flag_alias_mappings: IndexMap<String, Label>,
    sink: Rc<dyn PlatformResultSink + 'a>,
    platforms: SharedPlatformValueProvider,
    run_after: Box<dyn StateMachine<'a> + 'a>,
) -> Box<dyn StateMachine<'a> + 'a> {
    // Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:61 PlatformProducer.step
    state(move |tasks| {
        tasks.look_up_typed_or_throw(
            PlatformValueKey {
                platform_label,
                flag_alias_mappings,
            },
            // InvalidPlatformException.class, OptionsParsingException.class
            move |e: &SkyError| {
                platforms
                    .catch_invalid_platform_exception(e)
                    .map(PlatformLookupError::InvalidPlatform)
                    .or_else(|| {
                        e.downcast_ref::<OptionsParsingException>()
                            .map(|o| PlatformLookupError::OptionsParsing(o.clone()))
                    })
            },
            // Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:71 PlatformProducer.acceptValueOrException2
            move |result| match result {
                Ok(value) => sink.accept_platform_value(value),
                Err(PlatformLookupError::InvalidPlatform(e)) => sink.accept_platform_info_error(e),
                Err(PlatformLookupError::OptionsParsing(e)) => {
                    sink.accept_options_parsing_error(e)
                }
            },
        );
        Ok(Some(run_after))
    })
}
