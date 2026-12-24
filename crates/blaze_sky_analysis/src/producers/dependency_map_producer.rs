//! Ports of `analysis/producers/DependencyMapProducer.java`,
//! `analysis/producers/DependencyProducer.java`, `analysis/producers/PrerequisitesProducer.java`,
//! `analysis/producers/PrerequisiteParameters.java` and
//! `analysis/producers/AttributeConfiguration.java`, as state machines (`blaze_skyframe::state`)
//! that one `Driver` runs concurrently: the lookups of all of them in one round are one Skyframe
//! request, and their results and errors reach the sinks in Java's order.
use blaze_util::FastHashSet as HashSet;
use std::cell::{Cell, RefCell, RefMut};
use std::rc::Rc;
use std::sync::Arc;

use blaze_analysis::analysis_services::AnalysisServices;
use blaze_analysis::aspect_collection::AspectCollection;
use blaze_analysis::aspect_key_creator::LoadAspectsKey;
use blaze_analysis::aspect_resolution_helpers::{
    AspectMultimap, ComputeAspectCollectionError, compute_aspect_collection,
    compute_aspect_collection_no_aspects_filtering, compute_attribute_aspects,
    compute_propagating_aspects, compute_toolchains_aspects,
};
use blaze_analysis::base_target_prerequisites_supplier::BaseTargetPrerequisitesSupplier;
use blaze_analysis::config::configuration_transition_event::ConfigurationTransitionEvent;
use blaze_analysis::config::configured_attribute_mapper::ConfiguredAttributeMapper;
use blaze_analysis::config::ordered_set_multimap::{
    DependencyLabels, PrerequisiteMap, labels_size,
};
use blaze_analysis::config::starlark_transition::TransitionException;
use blaze_analysis::config::transitions::{
    AttributeTransitionData, ConfigurationTransition, PATCH_TRANSITION_KEY,
    StarlarkAttributeTransitionProvider, create_attribute_transition,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_and_data::ConfiguredTargetAndData;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::dependency_kind::DependencyKind;
use blaze_analysis::providers::materialized_deps_info::MaterializedDepsInfo;
use blaze_analysis::rule::rule_error_consumer::AnalysisRootCauseEvent;
use blaze_analysis::toolchains::toolchain_context::ToolchainContext;
use blaze_analysis::toolchains::{ToolchainCollection, UnloadedToolchainContext};
use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_build_config::build_configuration_key_producer::{
    BuildConfigurationKeyErrorSink, BuildConfigurationKeyMapResultSink,
};
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::platform::SharedPlatformValueProvider;
use blaze_cmdline::Label;
use blaze_events::{Event, EventHandler, ExtendedEventHandler, StoredEventHandler};
use blaze_options::OptionsParsingException;
use blaze_packages::exceptions::{NoSuchTargetException, NoSuchThingException};
use blaze_packages::package::Package;
use blaze_packages::target::target_utils::{
    format_missing_edge_with_attribute, get_location_maybe,
};
use blaze_packages::target::{Rule, Target};
use blaze_sky_loading::package_function::PackageKey;
use blaze_skyframe::state::{Driver, Next, StateMachine, Tasks, done, next, state};
use blaze_skyframe::{Environment, Interrupted, SkyError};
use indexmap::IndexMap;

use crate::producers::configured_aspect_producer::{
    ConfiguredAspectError, ConfiguredAspectProducer, ConfiguredAspectSink,
};
use crate::producers::configured_target_and_data_producer::{
    ConfiguredTargetAndDataProducer, ConfiguredTargetAndDataSink, TransitiveStateCell,
};
use crate::producers::dependency_resolution_helpers::{
    Aspect, ExecutionPlatformResult, get_execution_platform_label,
};
use crate::producers::errors::{
    AspectCreationException, Cause, ConfiguredTargetLookupError, ConfiguredValueCreationException,
    DependencyError, DependencyEvaluationException, MissingEdgeError, TargetAndConfiguration,
    TransitiveDependencyState, configuration_id_of_key, event_location,
};
use crate::producers::transition_applier::{
    Produced, TransitionApplier, TransitionApplierError, TransitionApplierResultSink,
    platform_value_provider,
};

// -------------------------------------------------------------------------------------------
// PrerequisiteParameters.

/// Common parameters for computing prerequisites (Java `PrerequisiteParameters`).
// Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:40 PrerequisiteParameters
pub struct PrerequisiteParameters<'a> {
    /// PORT: `transitionCache()` is `services`' Starlark transition cache.
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:141 PrerequisiteParameters.transitionCache
    pub services: &'a AnalysisServices,
    pub configured_target_key: &'a ConfiguredTargetKey,
    /// PORT: Java's `MissingEdgeError`s go through the result sink to
    /// `DependencyResolver.State`, which emits them with its `TargetAndConfiguration`; the node
    /// is carried here so they are emitted where they are accepted.
    pub target_and_configuration: &'a TargetAndConfiguration,
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:127 PrerequisiteParameters.aspects
    pub aspects: &'a [Aspect],
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:132 PrerequisiteParameters.loadExecAspectsKey
    /// This is the key for loading the aspects passed to the --exec_aspects flag, which get
    /// attached to targets in the exec configuration.
    pub load_exec_aspects_key: Option<&'a LoadAspectsKey>,
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:137 PrerequisiteParameters.starlarkTransitionProvider
    /// The Starlark exec transition provider (`None` if Bazel uses native logic).
    pub starlark_transition_provider: Option<Arc<StarlarkAttributeTransitionProvider>>,
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:146 PrerequisiteParameters.toolchainContexts
    pub toolchain_contexts: Option<&'a ToolchainCollection<UnloadedToolchainContext>>,
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:151 PrerequisiteParameters.attributeMap
    /// Non-null for rules (and output files when there are aspects that apply to files).
    pub attribute_map: Option<&'a ConfiguredAttributeMapper>,
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:174 PrerequisiteParameters.transitiveState
    pub transitive_state: &'a mut TransitiveDependencyState,
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:178 PrerequisiteParameters.eventHandler
    pub event_handler: &'a StoredEventHandler,
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:105 PrerequisiteParameters.baseTargetPrerequisitesSupplier
    /// Cache for `ConfiguredTargetValue` and `BuildConfigurationValue` (see
    /// `AspectFunction`'s `baseTargetPrerequisitesSupplier`).
    pub base_target_prerequisites_supplier: Option<&'a BaseTargetPrerequisitesSupplier>,
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:100 PrerequisiteParameters.baseTargetToolchainContexts
    /// The `UnloadedToolchainContext`s for the base target of the aspect under evaluation.
    ///
    /// This is only non-null during aspect evaluation if the aspects path can propagate to
    /// toolchains.
    pub base_target_toolchain_contexts: Option<&'a ToolchainCollection<UnloadedToolchainContext>>,
    /// Java: the result sink's `acceptTransition` (`DependencyResolver.State` forwards it to its
    /// `TransitionCollector`).
    pub transition_collector: Option<crate::dependency_resolver::TransitionCollector>,
}

impl PrerequisiteParameters<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:109 PrerequisiteParameters.label
    pub fn label(&self) -> &Label {
        self.configured_target_key.get_label()
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:113 PrerequisiteParameters.target
    pub fn target(&self) -> &Target {
        self.target_and_configuration.get_target()
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:118 PrerequisiteParameters.associatedRule
    pub fn associated_rule(&self) -> Option<&Arc<Rule>> {
        self.target().get_associated_rule()
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:123 PrerequisiteParameters.configurationKey
    pub fn configuration_key(&self) -> Option<&BuildConfigurationKey> {
        self.configured_target_key.get_configuration_key()
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:155 PrerequisiteParameters.location
    pub fn location(&self) -> blaze_starlark::Location {
        self.target().get_location()
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:159 PrerequisiteParameters.eventId
    pub fn event_id(&self) -> Option<String> {
        configuration_id_of_key(self.configuration_key())
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisiteParameters.java:164 PrerequisiteParameters.getExecutionPlatformLabel
    pub fn get_execution_platform_label(
        &self,
        exec_group: &str,
        is_base_target_toolchain: bool,
    ) -> Option<Label> {
        let context = if is_base_target_toolchain {
            self.base_target_toolchain_contexts
        } else {
            self.toolchain_contexts
        };

        // PORT: the Rust ToolchainContext's execution platform is never null.
        let platform = context
            .expect("NullPointerException: toolchain contexts")
            .get_toolchain_context(exec_group)
            .expect("NullPointerException: exec group toolchain context")
            .execution_platform();
        Some(platform.label().clone())
    }

    /// Java `DependencyMapProducer.acceptDependencyError(MissingEdgeError)` →
    /// `DependencyResolver.State.acceptDependencyMapError(MissingEdgeError)`.
    fn accept_missing_edge(&mut self, error: MissingEdgeError) {
        error.emit_causes_and_events(
            self.target_and_configuration,
            self.transitive_state,
            self.event_handler,
        );
    }
}

// -------------------------------------------------------------------------------------------
// AttributeConfiguration.

/// The configuration(s) of a dependency edge (Java `AttributeConfiguration`).
// Java: com/google/devtools/build/lib/analysis/producers/AttributeConfiguration.java:23 AttributeConfiguration
#[derive(Clone, Debug)]
enum AttributeConfiguration {
    /// This is a visibility dependency: null configuration, must be a `PackageGroup`.
    // Java: com/google/devtools/build/lib/analysis/producers/AttributeConfiguration.java:70 AttributeConfiguration.ofVisibility
    Visibility,
    /// The configuration is null (the dependency is in the parent's package and not
    /// configurable); stores any transition keys.
    // Java: com/google/devtools/build/lib/analysis/producers/AttributeConfiguration.java:74 AttributeConfiguration.ofNullTransitionKeys
    NullTransitionKeys(Vec<String>),
    /// There is a single configuration (a patch transition or no transition at all).
    // Java: com/google/devtools/build/lib/analysis/producers/AttributeConfiguration.java:78 AttributeConfiguration.ofUnary
    Unary(BuildConfigurationKey),
    /// There is a split transition (possibly with only one entry).
    // Java: com/google/devtools/build/lib/analysis/producers/AttributeConfiguration.java:82 AttributeConfiguration.ofSplit
    Split(IndexMap<String, BuildConfigurationKey>),
}

impl AttributeConfiguration {
    // Java: com/google/devtools/build/lib/analysis/producers/AttributeConfiguration.java:63 AttributeConfiguration.count
    fn count(&self) -> usize {
        match self {
            AttributeConfiguration::Visibility
            | AttributeConfiguration::NullTransitionKeys(_)
            | AttributeConfiguration::Unary(_) => 1,
            AttributeConfiguration::Split(split) => split.len(),
        }
    }
}

/// The parameters the machines of one dependency map share (Java passes the
/// `PrerequisiteParameters` object to each producer). Each access borrows them only for the
/// statement that needs them.
type Params<'p> = &'p RefCell<PrerequisiteParameters<'p>>;

impl TransitiveStateCell for RefCell<PrerequisiteParameters<'_>> {
    fn transitive_state(&self) -> RefMut<'_, TransitiveDependencyState> {
        RefMut::map(self.borrow_mut(), |parameters| {
            &mut *parameters.transitive_state
        })
    }
}

/// What the machines of one dependency map read besides the parameters.
struct ProducerContext {
    /// The package of the target whose dependencies are resolved, for
    /// `getTargetInSamePackageWithoutSkyframe`.
    ///
    /// PORT: Java reads it from the target (`Target.getPackageoid`); Blaze's targets do not
    /// point back to their package, so it is read from PACKAGE before the driver runs (the
    /// target's `TargetProducer` requested it already, so no dep group is added).
    parent_package: Arc<Package>,
    /// The provider that recognizes the PLATFORM function's `InvalidPlatformException`.
    platforms: SharedPlatformValueProvider,
}

// -------------------------------------------------------------------------------------------
// DependencyMapProducer.

/// The outcome of [`produce_dependency_map`] (what Java's `DependencyMapProducer.ResultSink`,
/// `DependencyResolver.State`, holds after the driver ran).
pub struct DependencyMapOutcome {
    /// `acceptDependencyMap`: `None` when there was an error or a dependency is missing.
    pub dependency_map: Option<PrerequisiteMap>,
    /// `acceptMaterializerTargets`.
    pub materializer_targets: Option<PrerequisiteMap>,
    /// `acceptDependencyMapError(DependencyError)`: the most important error.
    pub dependency_map_error: Option<DependencyError>,
}

/// Java `DependencyMapProducer.ResultSink` as `DependencyResolver.State` implements it: it keeps
/// the last value of each. (`acceptDependencyMapError(MissingEdgeError)`, which emits the error,
/// is `PrerequisiteParameters::accept_missing_edge`; `acceptTransition` is the parameters'
/// transition collector.)
// Java: com/google/devtools/build/lib/skyframe/DependencyResolver.java:243 DependencyResolver.State.acceptDependencyMap
// Java: com/google/devtools/build/lib/skyframe/DependencyResolver.java:249 DependencyResolver.State.acceptMaterializerTargets
// Java: com/google/devtools/build/lib/skyframe/DependencyResolver.java:255 DependencyResolver.State.acceptDependencyMapError
#[derive(Default)]
struct DependencyMapSink {
    dependency_map: RefCell<Option<PrerequisiteMap>>,
    materializer_targets: RefCell<Option<PrerequisiteMap>>,
    dependency_map_error: RefCell<Option<DependencyError>>,
}

/// Computes the configured target dependency map (Java `DependencyMapProducer`): one
/// [`DependencyProducer`] per dependency label, all run concurrently by a `Driver` over `env`.
pub fn produce_dependency_map(
    env: &mut Environment<'_>,
    parameters: &mut PrerequisiteParameters<'_>,
    dependency_labels: &DependencyLabels,
) -> Produced<DependencyMapOutcome> {
    let parent_package_id = parameters
        .target()
        .get_label()
        .get_package_identifier()
        .clone();
    let Some(parent_package) = env.get_value(PackageKey(parent_package_id))? else {
        return Ok(None);
    };
    let context = ProducerContext {
        parent_package: parent_package.get_package().clone(),
        platforms: platform_value_provider(env),
    };
    let params = RefCell::new(PrerequisiteParameters {
        services: parameters.services,
        configured_target_key: parameters.configured_target_key,
        target_and_configuration: parameters.target_and_configuration,
        aspects: parameters.aspects,
        load_exec_aspects_key: parameters.load_exec_aspects_key,
        starlark_transition_provider: parameters.starlark_transition_provider.clone(),
        toolchain_contexts: parameters.toolchain_contexts,
        attribute_map: parameters.attribute_map,
        transitive_state: &mut *parameters.transitive_state,
        event_handler: parameters.event_handler,
        base_target_prerequisites_supplier: parameters.base_target_prerequisites_supplier,
        base_target_toolchain_contexts: parameters.base_target_toolchain_contexts,
        transition_collector: parameters.transition_collector.clone(),
    });
    let sink = Rc::new(DependencyMapSink::default());
    {
        let mut driver = Driver::new(DependencyMapProducer::new(
            &params,
            dependency_labels,
            &context,
            sink.clone(),
        ));
        // PORT: one iteration is one Skyframe run of ConfiguredTargetFunction, whose compute
        // state keeps the driver (`state.dependencyMapProducer`). Java returns null when a lookup
        // is not done and runs again when the deps are done; here the deferred deps are completed
        // (`complete_deferred`) and the driver is driven again. The accepted error is thrown at
        // once by the code after the drive (DependencyResolver.java:752 ff, the caller), except
        // with keep_going, where Java's evaluator does not let a function complete with values
        // missing and runs it again first (AbstractParallelEvaluator.java:482-487).
        // Java: com/google/devtools/build/lib/skyframe/DependencyResolver.java:670 DependencyResolver.computeDependencies (:729)
        loop {
            driver.drive(env)?;
            let has_error = sink.dependency_map_error.borrow().is_some();
            if env.has_deferred() && (!has_error || env.keep_going()) {
                if env.has_dep_error_key() {
                    // Java: a dep in error or in a cycle without keep_going sets depErrorKey; the
                    // function returns null and is not restarted, and its undone deps are not
                    // enqueued (AbstractParallelEvaluator.java:625-684). The engine takes the
                    // deferred deps back.
                    break;
                }
                env.complete_deferred()?;
                if env.values_missing() {
                    // Java restarts the function only when its deps are done: a deferred dep in
                    // error without keep_going, or in a cycle, ends the run (error bubbling).
                    break;
                }
                continue;
            }
            break;
        }
    }
    Ok(Some(DependencyMapOutcome {
        dependency_map: sink.dependency_map.borrow_mut().take(),
        materializer_targets: sink.materializer_targets.borrow_mut().take(),
        dependency_map_error: sink.dependency_map_error.borrow_mut().take(),
    }))
}

// Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:58 DependencyMapProducer
struct DependencyMapProducer<'p> {
    parameters: Params<'p>,
    dependency_labels: &'p DependencyLabels,
    context: &'p ProducerContext,
    sink: Rc<DependencyMapSink>,
    /// One entry per (dependency kind, label) pair: a value for each configuration of a split.
    results: RefCell<Vec<Option<Vec<Option<ConfiguredTargetAndData>>>>>,
    materializer_targets: RefCell<Option<PrerequisiteMap>>,
    computed_attribute_aspects: RefCell<Option<AspectMultimap<String>>>,
    computed_toolchains_aspects: RefCell<Option<AspectMultimap<Label>>>,
    last_error: RefCell<Option<DependencyError>>,
}

impl<'p> DependencyMapProducer<'p> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:103 DependencyMapProducer.<init>
    fn new(
        parameters: Params<'p>,
        dependency_labels: &'p DependencyLabels,
        context: &'p ProducerContext,
        sink: Rc<DependencyMapSink>,
    ) -> Box<dyn StateMachine<'p> + 'p> {
        let this = Rc::new(DependencyMapProducer {
            parameters,
            dependency_labels,
            context,
            sink,
            results: RefCell::new(vec![None; labels_size(dependency_labels)]),
            materializer_targets: RefCell::new(None),
            computed_attribute_aspects: RefCell::new(None),
            computed_toolchains_aspects: RefCell::new(None),
            last_error: RefCell::new(None),
        });
        state(move |tasks| this.step(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:344 DependencyMapProducer.step
    fn step(self: Rc<Self>, tasks: &mut Tasks<'_, 'p>) -> Result<Next<'p>, Interrupted> {
        let computed =
            compute_aspect_propagation_edges(&self.parameters.borrow(), self.dependency_labels);
        match computed {
            Ok((attribute_aspects, toolchains_aspects)) => {
                *self.computed_attribute_aspects.borrow_mut() = attribute_aspects;
                *self.computed_toolchains_aspects.borrow_mut() = toolchains_aspects;
            }
            // Java catches only `EvalException`: an InterruptedException (here a cancelled
            // evaluation of a propagation predicate) leaves `step`, without an event.
            // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:344 DependencyMapProducer.step
            Err(e) if e.kind == blaze_starlark::error::EvalErrorKind::Cancelled => {
                return Err(Interrupted);
            }
            Err(e) => {
                let location = {
                    let parameters = self.parameters.borrow();
                    let location = parameters.location();
                    parameters.event_handler.handle(&Event::error_at(
                        event_location(Some(&location)),
                        e.message_with_stack(),
                    ));
                    location
                };
                self.accept_dependency_error(DependencyError::AspectEvaluation(
                    DependencyEvaluationException::of_eval(e.message.clone(), Some(location)),
                ));
                return done();
            }
        }
        self.attribute_resolution_step(tasks, /* for_materializers= */ true)?;
        next(move |tasks| self.evaluate_materializers_if_needed(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:356 DependencyMapProducer.evaluateMaterializersIfNeeded
    fn evaluate_materializers_if_needed(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'p>,
    ) -> Result<Next<'p>, Interrupted> {
        self.attribute_resolution_step(tasks, /* for_materializers= */ false)?;
        next(move |tasks| self.build_and_emit_result(tasks))
    }

    /// Enqueues a [`DependencyProducer`] per label of the dependency kinds of this step (the
    /// materializers' inputs first, then the rest); the caller returns the next state.
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:275 DependencyMapProducer.attributeResolutionStep
    fn attribute_resolution_step(
        self: &Rc<Self>,
        tasks: &mut Tasks<'_, 'p>,
        for_materializers: bool,
    ) -> Result<(), Interrupted> {
        let empty_attribute_aspects: AspectMultimap<String> = IndexMap::new();
        let empty_toolchains_aspects: AspectMultimap<Label> = IndexMap::new();
        let mut index = 0;
        for (kind, labels) in self.dependency_labels {
            let for_dependency_resolution = is_for_dependency_resolution(kind);
            let skip = for_materializers != for_dependency_resolution;

            // Only call materializer when materialization results are ready
            let materialization_results: Option<Vec<Label>> = if for_materializers {
                None
            } else {
                self.get_materialization_result_maybe(kind)?
            };

            // The list of aspects is evaluated here to be done once per attribute, rather than
            // once per dependency.
            // PORT: Java passes the multimaps (null without aspects) and the possibly null
            // associated rule; the port takes references. Without aspects the multimaps are never
            // read, and a target without an associated rule (input file, package group,
            // environment group) has no attribute or base target toolchain dependencies, for which
            // Java returns an empty list.
            let aspects: Vec<Aspect> = if skip {
                Vec::new()
            } else {
                let parameters = self.parameters.borrow();
                match parameters.associated_rule() {
                    Some(rule) => compute_propagating_aspects(
                        kind,
                        parameters.aspects,
                        self.computed_attribute_aspects
                            .borrow()
                            .as_ref()
                            .unwrap_or(&empty_attribute_aspects),
                        self.computed_toolchains_aspects
                            .borrow()
                            .as_ref()
                            .unwrap_or(&empty_toolchains_aspects),
                        rule,
                        parameters.base_target_toolchain_contexts,
                    ),
                    None => {
                        blaze_util::check_state!(
                            kind.get_attribute().is_none() && !kind.is_base_target_toolchain(),
                            "{:?} of a target without a rule",
                            kind
                        );
                        Vec::new()
                    }
                }
            };
            for label in labels {
                let current_index = index;
                index += 1;
                if skip {
                    continue;
                }
                if let Some(materialization_results) = &materialization_results {
                    // DependencyResolver should have left this as null
                    blaze_util::check_state!(label.is_none());
                    if materialization_results.is_empty() {
                        self.results.borrow_mut()[current_index] = Some(Vec::new());
                    } else {
                        let sink = Rc::new(MaterializedDependencySink {
                            map: self.clone(),
                            remaining: Cell::new(materialization_results.len()),
                            results_index: current_index,
                            materialization_results: RefCell::new(vec![
                                None;
                                materialization_results
                                    .len()
                            ]),
                        });
                        for (i, materialized) in materialization_results.iter().enumerate() {
                            tasks.enqueue(DependencyProducer::new(
                                self.parameters,
                                self.context,
                                kind.clone(),
                                materialized.clone(),
                                aspects.clone(),
                                sink.clone(),
                                /* originating_materializer_target= */ None,
                                i,
                            ));
                        }
                    }
                } else if let Some(label) = label {
                    tasks.enqueue(DependencyProducer::new(
                        self.parameters,
                        self.context,
                        kind.clone(),
                        label.clone(),
                        aspects.clone(),
                        self.clone(),
                        /* originating_materializer_target= */ None,
                        current_index,
                    ));
                }
            }
        }
        Ok(())
    }

    /// The labels a materializing attribute's materializer chooses, or `None` when `kind` is
    /// not a materializing attribute or the materializer failed (the error is accepted).
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:172 DependencyMapProducer.getMaterializationResultMaybe
    fn get_materialization_result_maybe(
        &self,
        kind: &DependencyKind,
    ) -> Result<Option<Vec<Label>>, Interrupted> {
        let Some(attribute) = kind.get_attribute() else {
            return Ok(None);
        };

        if !attribute.is_materializing() {
            return Ok(None);
        }

        // By this point, we know the attribute is a materializingDefault. Compute the
        // attributes available to it...
        let attrs = create_materializer_map(self.dependency_labels, &self.results.borrow());
        let result = {
            let parameters = self.parameters.borrow();
            let rule = parameters
                .associated_rule()
                .expect("NullPointerException: associatedRule of a materializing attribute")
                .clone();
            let prerequisites_for_materializer =
                compute_prerequisites_for_materializer(&rule, &attrs);

            // ...then invoke the function,
            let materializing_default = attribute.get_materializer().clone();
            let attribute_map = parameters
                .attribute_map
                .expect("NullPointerException: attributeMap of a rule");
            match blaze_analysis::starlark::starlark_materializer::resolve(
                &materializing_default,
                &rule,
                attribute_map,
                &prerequisites_for_materializer,
                parameters.event_handler,
            ) {
                Ok(labels) => Ok(labels),
                // Java catches only `EvalException`: the InterruptedException of a cancelled
                // materializer leaves `getMaterializationResultMaybe`, without an event.
                Err(e) if e.kind == blaze_starlark::error::EvalErrorKind::Cancelled => {
                    return Err(Interrupted);
                }
                Err(e) => {
                    parameters.event_handler.handle(&Event::error_at(
                        event_location(Some(&parameters.location())),
                        e.message_with_stack(),
                    ));
                    Err(materializer_attribute_exception(
                        &attribute.get_public_name(),
                        parameters.label(),
                        &e.message,
                    ))
                }
            }
        };
        match result {
            // ...then return its return value as the value of the attribute.
            // (BuildType.LABEL.cast / LABEL_LIST.cast: `resolve` returns the labels.)
            Ok(labels) => Ok(Some(labels)),
            Err(message) => {
                self.accept_dependency_error(DependencyError::Materializer(message));
                Ok(None)
            }
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:441 DependencyMapProducer.buildAndEmitResult
    fn build_and_emit_result(
        self: Rc<Self>,
        _tasks: &mut Tasks<'_, 'p>,
    ) -> Result<Next<'p>, Interrupted> {
        if self.last_error.borrow().is_some()
            || self.parameters.borrow().transitive_state.has_root_cause()
        {
            return done(); // There was an error.
        }

        let mut output: PrerequisiteMap = IndexMap::new();
        let results = self.results.borrow();
        let mut i = 0;
        // It's correct to iterate once per entry (not once per key), which is what's needed to
        // keep in sync with `results`.
        for (kind, labels) in self.dependency_labels {
            for _ in labels {
                let Some(result) = &results[i] else {
                    return done(); // There was an error.
                };
                i += 1;
                // An empty `result` means the entry is skipped due to a missing exec group.
                if !result.is_empty() {
                    output.entry(kind.clone()).or_default().extend(
                        result
                            .iter()
                            .map(|v| v.clone().expect("NullPointerException: a dependency value")),
                    );
                }
            }
        }
        *self.sink.dependency_map.borrow_mut() = Some(output);
        *self.sink.materializer_targets.borrow_mut() = self.materializer_targets.borrow().clone();
        done()
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:466 DependencyMapProducer.emitErrorIfMostImportant
    fn emit_error_if_most_important(&self, error: DependencyError) {
        let more_important = match &*self.last_error.borrow() {
            None => true,
            Some(last) => DependencyError::is_second_error_more_important(last, &error),
        };
        if more_important {
            *self.last_error.borrow_mut() = Some(error.clone());
            *self.sink.dependency_map_error.borrow_mut() = Some(error);
        }
    }
}

impl DependencyProducerSink for DependencyMapProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:409 DependencyMapProducer.acceptTransition
    fn accept_transition(
        &self,
        kind: &DependencyKind,
        label: &Label,
        transition: &ConfigurationTransition,
    ) {
        let collector = self.parameters.borrow().transition_collector.clone();
        if let Some(collector) = collector {
            collector(kind, label, transition);
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:383 DependencyMapProducer.acceptDependencyValues
    fn accept_dependency_values(&self, index: usize, values: Vec<Option<ConfiguredTargetAndData>>) {
        self.results.borrow_mut()[index] = Some(values);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:388 DependencyMapProducer.acceptMaterializerTarget
    fn accept_materializer_target(
        &self,
        dependency_kind: &DependencyKind,
        target: ConfiguredTargetAndData,
    ) {
        // Lazily allocate since materializers should be relatively rare.
        let mut materializer_targets = self.materializer_targets.borrow_mut();
        // OrderedSetMultimap.put: a set of values per key; ConfiguredTargetAndData has identity
        // equality, so every new object is added.
        materializer_targets
            .get_or_insert_with(IndexMap::new)
            .entry(dependency_kind.clone())
            .or_default()
            .push(target);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:399 DependencyMapProducer.acceptDependencyError
    fn accept_dependency_error(&self, error: DependencyError) {
        self.emit_error_if_most_important(error);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:404 DependencyMapProducer.acceptDependencyError
    fn accept_missing_edge_error(&self, error: MissingEdgeError) {
        self.parameters.borrow_mut().accept_missing_edge(error);
    }
}

/// The sink of the producers of the labels a materializer chooses: their values are flattened
/// into the attribute's entry once all are there.
// Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:219 DependencyMapProducer.MaterializedDependencySink
struct MaterializedDependencySink<'p> {
    map: Rc<DependencyMapProducer<'p>>,
    remaining: Cell<usize>,
    results_index: usize,
    /// The outer list is for the individual labels the materializer returns, the inner one for
    /// the different configurations in case the attribute has a split transition.
    materialization_results: RefCell<Vec<Option<Vec<Option<ConfiguredTargetAndData>>>>>,
}

impl DependencyProducerSink for MaterializedDependencySink<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:233 DependencyMapProducer.MaterializedDependencySink.acceptTransition
    fn accept_transition(
        &self,
        kind: &DependencyKind,
        label: &Label,
        transition: &ConfigurationTransition,
    ) {
        self.map.accept_transition(kind, label, transition);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:239 DependencyMapProducer.MaterializedDependencySink.acceptDependencyValues
    fn accept_dependency_values(&self, index: usize, values: Vec<Option<ConfiguredTargetAndData>>) {
        self.materialization_results.borrow_mut()[index] = Some(values);
        self.remaining.set(self.remaining.get() - 1);
        if self.remaining.get() > 0 {
            // More dependencies to come
            return;
        }
        // "results" holds, for each (dependency kind, label) pair, a value for each
        // configuration in a split transition. Materializers abuse this mechanism by putting all
        // configured targets returned by a materializer into the inner list because it cannot be
        // known how many of them there are before "results" is created. This means that if a
        // materializer has a split configuration, a level of flattening is needed here.
        let flattened: Vec<Option<ConfiguredTargetAndData>> = self
            .materialization_results
            .borrow()
            .iter()
            .flat_map(|values| {
                values
                    .clone()
                    .expect("NullPointerException: a materialized dependency")
            })
            .collect();
        self.map.results.borrow_mut()[self.results_index] = Some(flattened);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:259 DependencyMapProducer.MaterializedDependencySink.acceptMaterializerTarget
    fn accept_materializer_target(
        &self,
        dependency_kind: &DependencyKind,
        target: ConfiguredTargetAndData,
    ) {
        self.map.accept_materializer_target(dependency_kind, target);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:265 DependencyMapProducer.MaterializedDependencySink.acceptDependencyError
    fn accept_dependency_error(&self, error: DependencyError) {
        self.map.accept_dependency_error(error);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:270 DependencyMapProducer.MaterializedDependencySink.acceptDependencyError
    fn accept_missing_edge_error(&self, error: MissingEdgeError) {
        self.map.accept_missing_edge_error(error);
    }
}

fn is_for_dependency_resolution(dependency_kind: &DependencyKind) -> bool {
    match dependency_kind.get_attribute() {
        None => false,
        Some(a) => a.is_for_dependency_resolution(),
    }
}

/// `MaterializerException.materializerAttributeException`'s message.
// Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:151 DependencyMapProducer.MaterializerException.materializerAttributeException
fn materializer_attribute_exception(public_name: &str, label: &Label, message: &str) -> String {
    format!(
        "Error while evaluating materializer on attribute '{public_name}' of target '{label}': \
         {message}"
    )
}

/// `MaterializerException.materializerRuleException`'s message.
// Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:161 DependencyMapProducer.MaterializerException.materializerRuleException
fn materializer_rule_exception(public_name: &str, label: &Label, message: &str) -> String {
    format!(
        "Error while evaluating materializer target in attribute '{public_name}' of target \
         '{label}': {message}"
    )
}

/// The prerequisites computed so far, by attribute name (Java's
/// `ImmutableSortedKeyListMultimap`: keys sorted, values in entry order).
// Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:415 DependencyMapProducer.createMaterializerMap
fn create_materializer_map(
    dependency_labels: &DependencyLabels,
    results: &[Option<Vec<Option<ConfiguredTargetAndData>>>],
) -> std::collections::BTreeMap<String, Vec<ConfiguredTargetAndData>> {
    let mut result: std::collections::BTreeMap<String, Vec<ConfiguredTargetAndData>> =
        std::collections::BTreeMap::new();
    let mut i = 0;
    // It's correct to iterate once per entry (not once per key), which is what's needed to keep
    // in sync with `results`.
    for (kind, labels) in dependency_labels {
        for _ in labels {
            let deps = &results[i];
            i += 1;
            let Some(deps) = deps else {
                continue;
            };
            let Some(attribute) = kind.get_attribute() else {
                continue;
            };
            // An empty `result` means the entry is skipped due to a missing exec group.
            if !deps.is_empty() {
                result
                    .entry(attribute.get_name().to_owned())
                    .or_default()
                    .extend(
                        deps.iter()
                            .map(|d| d.clone().expect("NullPointerException: a dependency value")),
                    );
            }
        }
    }
    result
}

/// The configured targets of the rule's `for_dependency_resolution` dependency attributes, by
/// attribute name (Java's `TreeMap` copied into an `ImmutableMap`: sorted by name).
// Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:123 DependencyMapProducer.computePrerequisitesForMaterializer
fn compute_prerequisites_for_materializer(
    rule: &Rule,
    dependency_map: &std::collections::BTreeMap<String, Vec<ConfiguredTargetAndData>>,
) -> IndexMap<String, Vec<ConfiguredTarget>> {
    let mut result: std::collections::BTreeMap<String, Vec<ConfiguredTarget>> =
        std::collections::BTreeMap::new();

    for attribute in rule
        .get_rule_class_object()
        .get_attribute_provider()
        .get_attributes()
        .iter()
    {
        if attribute.get_type().get_label_class() != blaze_packages::types::LabelClass::Dependency
            || !attribute.is_for_dependency_resolution()
        {
            continue;
        }

        result.insert(
            attribute.get_name().to_owned(),
            dependency_map
                .get(attribute.get_name())
                .map(|deps| {
                    deps.iter()
                        .map(|d| d.get_configured_target().clone())
                        .collect()
                })
                .unwrap_or_default(),
        );
    }

    result.into_iter().collect()
}

/// Computes the aspects' propagation attribute names and toolchain types (Java
/// `computedAttributeAspects` and `computedToolchainsAspects`; both `None` without aspects).
// Java: com/google/devtools/build/lib/analysis/producers/DependencyMapProducer.java:361 DependencyMapProducer.computeAspectPropagationEdges
fn compute_aspect_propagation_edges(
    parameters: &PrerequisiteParameters<'_>,
    dependency_labels: &DependencyLabels,
) -> Result<
    (
        Option<AspectMultimap<String>>,
        Option<AspectMultimap<Label>>,
    ),
    blaze_starlark::EvalError,
> {
    if parameters.aspects.is_empty() {
        return Ok((None, None));
    }

    // Java passes `parameters.attributeMap()`, null for a target that is not a rule.
    let attribute_map = parameters.attribute_map;
    let computed_attribute_aspects = compute_attribute_aspects(
        parameters.aspects,
        parameters.target(),
        attribute_map,
        dependency_labels,
        parameters.event_handler,
    )?;
    let computed_toolchains_aspects = compute_toolchains_aspects(
        parameters.aspects,
        parameters.target(),
        attribute_map,
        dependency_labels,
        parameters.event_handler,
    )?;
    Ok((
        Some(computed_attribute_aspects),
        Some(computed_toolchains_aspects),
    ))
}

// -------------------------------------------------------------------------------------------
// DependencyProducer.

/// Java `DependencyProducer.ResultSink` (which extends `TransitionCollector`); the two
/// `acceptDependencyError` overloads are `accept_dependency_error` and
/// `accept_missing_edge_error`. The values of a dependency are one per configuration (Java's
/// array, whose slots stay null when the producers that fill them failed).
// Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:91 DependencyProducer.ResultSink
trait DependencyProducerSink {
    // Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionCollector.java:28 TransitionCollector.acceptTransition
    fn accept_transition(
        &self,
        kind: &DependencyKind,
        label: &Label,
        transition: &ConfigurationTransition,
    );

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:100 DependencyProducer.ResultSink.acceptDependencyValues
    fn accept_dependency_values(&self, index: usize, values: Vec<Option<ConfiguredTargetAndData>>);

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:102 DependencyProducer.ResultSink.acceptMaterializerTarget
    fn accept_materializer_target(
        &self,
        dependency_kind: &DependencyKind,
        target: ConfiguredTargetAndData,
    );

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:104 DependencyProducer.ResultSink.acceptDependencyError
    fn accept_dependency_error(&self, error: DependencyError);

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:106 DependencyProducer.ResultSink.acceptDependencyError
    fn accept_missing_edge_error(&self, error: MissingEdgeError);
}

/// Computes the configured targets of one dependency edge (Java `DependencyProducer`): its
/// transition, then its `PrerequisitesProducer`, then the dependencies of a materializer target.
// Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:87 DependencyProducer
struct DependencyProducer<'p> {
    parameters: Params<'p>,
    context: &'p ProducerContext,
    kind: DependencyKind,
    to_label: Label,
    propagating_aspects: Vec<Aspect>,
    sink: Rc<dyn DependencyProducerSink + 'p>,
    index: usize,
    originating_materializer_target: Option<Label>,
    transitioned_configurations: RefCell<Option<IndexMap<String, BuildConfigurationKey>>>,
    prerequisite_values: RefCell<Vec<Option<ConfiguredTargetAndData>>>,
}

impl<'p> DependencyProducer<'p> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:125 DependencyProducer.<init>
    #[allow(clippy::too_many_arguments)]
    fn new(
        parameters: Params<'p>,
        context: &'p ProducerContext,
        kind: DependencyKind,
        to_label: Label,
        propagating_aspects: Vec<Aspect>,
        sink: Rc<dyn DependencyProducerSink + 'p>,
        originating_materializer_target: Option<Label>,
        index: usize,
    ) -> Box<dyn StateMachine<'p> + 'p> {
        let this = Rc::new(DependencyProducer {
            parameters,
            context,
            kind,
            to_label,
            propagating_aspects,
            sink,
            index,
            originating_materializer_target,
            transitioned_configurations: RefCell::new(None),
            prerequisite_values: RefCell::new(Vec::new()),
        });
        state(move |tasks| this.step(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:143 DependencyProducer.step
    fn step(self: Rc<Self>, _tasks: &mut Tasks<'_, 'p>) -> Result<Next<'p>, Interrupted> {
        let kind = &self.kind;
        let attribute = kind.get_attribute();
        if *kind == DependencyKind::VISIBILITY_DEPENDENCY
            || attribute.is_some_and(|a| a.get_name() == "visibility")
        {
            // This is always a null transition because visibility targets are not configurable.
            return Ok(Some(self.compute_prerequisites(
                AttributeConfiguration::Visibility,
                /* execution_platform_label= */ None,
            )));
        }
        if *kind == DependencyKind::TRANSITIVE_VISIBILITY_DEPENDENCY {
            return Ok(Some(self.compute_prerequisites(
                AttributeConfiguration::Visibility,
                /* execution_platform_label= */ None,
            )));
        }

        // The logic of `DependencyResolutionHelpers.computeDependencyLabels` implies that
        // `parameters.configurationKey()` is non-null for everything that follows.
        let configuration_key = self
            .parameters
            .borrow()
            .configuration_key()
            .expect("NullPointerException: configuration key")
            .clone();

        if kind.is_toolchain() {
            // There's no attribute so no attribute transition.

            // This dependency is a toolchain. Its package has not been loaded and therefore we
            // can't determine which aspects and which rule configuration transition we should
            // use, so just use sensible defaults. Not depending on their package makes the error
            // message reporting a missing toolchain a bit better.
            let execution_platform_label = self.parameters.borrow().get_execution_platform_label(
                kind.get_exec_group_name().expect("toolchain kind"),
                kind.is_base_target_toolchain(),
            );
            return Ok(Some(self.compute_prerequisites(
                AttributeConfiguration::Unary(configuration_key),
                execution_platform_label,
            )));
        }

        if *kind == DependencyKind::OUTPUT_FILE_RULE_DEPENDENCY {
            // There's no attribute so no attribute transition.
            return Ok(Some(self.compute_prerequisites(
                AttributeConfiguration::Unary(configuration_key),
                /* execution_platform_label= */ None,
            )));
        }

        let attribute = attribute.expect("attribute dependency kind");
        let (attribute_transition, services, event_handler) = {
            let parameters = self.parameters.borrow();
            let mut transition_data = AttributeTransitionData {
                attributes: parameters.attribute_map,
                execution_platform: None,
                analysis_data: parameters.starlark_transition_provider.clone(),
            };
            match get_execution_platform_label(
                kind,
                parameters.toolchain_contexts,
                parameters.base_target_toolchain_contexts,
                parameters.aspects,
            ) {
                ExecutionPlatformResult::Label(l) => transition_data.execution_platform = Some(l),
                ExecutionPlatformResult::NullLabel => transition_data.execution_platform = None,
                ExecutionPlatformResult::Skip => {
                    drop(parameters);
                    self.sink.accept_dependency_values(self.index, Vec::new());
                    return done();
                }
                ExecutionPlatformResult::Error(message) => {
                    drop(parameters);
                    return Ok(Some(self.exec_group_error_emitter(message)));
                }
            }
            (
                create_attribute_transition(attribute.get_transition_factory(), &transition_data),
                parameters.services,
                parameters.event_handler,
            )
        };
        let attribute_transition = match attribute_transition {
            Ok(t) => t,
            Err(e) => {
                self.sink
                    .accept_dependency_error(DependencyError::TransitionCreation(e));
                return done();
            }
        };
        self.sink
            .accept_transition(kind, &self.to_label, &attribute_transition);
        let run_after = {
            let this = self.clone();
            state(move |tasks| this.process_transition_result(tasks))
        };
        Ok(Some(TransitionApplier::new(
            self.to_label.clone(),
            configuration_key,
            attribute_transition,
            services,
            self.clone() as Rc<dyn TransitionApplierResultSink + 'p>,
            event_handler,
            self.context.platforms.clone(),
            Some(run_after),
        )))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:258 DependencyProducer.getMessageWithEdgeTransitionInfo
    fn get_message_with_edge_transition_info(&self, message: &str) -> String {
        let parameters = self.parameters.borrow();
        format!(
            "on dependency edge {} ({}) -|{}|-> {}: {}",
            parameters.target().get_label(),
            parameters
                .configuration_key()
                .expect("configuration key")
                .get_options()
                .short_id(),
            self.kind.get_attribute().expect("attribute").get_name(),
            self.to_label,
            message
        )
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:268 DependencyProducer.processTransitionResult
    fn process_transition_result(
        self: Rc<Self>,
        _tasks: &mut Tasks<'_, 'p>,
    ) -> Result<Next<'p>, Interrupted> {
        let Some(transitioned_configurations) = self.transitioned_configurations.borrow().clone()
        else {
            return done(); // There was a previously reported error.
        };

        let mut is_nonconfigurable_target_in_same_package = false;
        match self.get_target_in_same_package_without_skyframe(&self.to_label) {
            Ok(Some(to_target)) => {
                is_nonconfigurable_target_in_same_package = !to_target.is_configurable();
            }
            Ok(None) => {}
            Err(e) => {
                let mut parameters = self.parameters.borrow_mut();
                let parent_target = parameters.target().clone();
                parameters
                    .transitive_state
                    .add_transitive_cause(Cause::LoadingFailed {
                        label: self.to_label.clone(),
                        detailed_exit_code: e.get_detailed_exit_code(),
                    });
                parameters.event_handler.handle(&Event::error_at(
                    event_location(get_location_maybe(&parent_target).as_ref()),
                    format_missing_edge_with_attribute(
                        Some(&parent_target),
                        &self.to_label,
                        &NoSuchThingException::Target(e),
                        self.kind.get_attribute().map(|a| &**a),
                    ),
                ));
            }
        }

        if is_nonconfigurable_target_in_same_package {
            // The target is in the same package as the parent and non-configurable. In the
            // general case loading a child target would defeat Package-based sharding. However,
            // when the target is in the same Package, that concern no longer applies.

            // Discards transition keys for patch transitions but keeps them otherwise.
            let transition_keys: Vec<String> = if transitioned_configurations.len() == 1
                && transitioned_configurations.contains_key(PATCH_TRANSITION_KEY)
            {
                Vec::new()
            } else {
                transitioned_configurations.keys().cloned().collect()
            };
            return Ok(Some(self.compute_prerequisites(
                AttributeConfiguration::NullTransitionKeys(transition_keys),
                /* execution_platform_label= */ None,
            )));
        }

        {
            let parameters = self.parameters.borrow();
            let parent_checksum = parameters
                .configuration_key()
                .expect("NullPointerException: configuration key")
                .get_options_checksum()
                .to_owned();
            for configuration in transitioned_configurations.values() {
                let child_checksum = configuration.get_options_checksum();
                if parent_checksum != child_checksum {
                    parameters
                        .event_handler
                        .post(Arc::new(ConfigurationTransitionEvent::create(
                            &parent_checksum,
                            child_checksum,
                        )));
                }
            }
        }

        if transitioned_configurations.len() == 1 {
            if let Some(patched_configuration) =
                transitioned_configurations.get(PATCH_TRANSITION_KEY)
            {
                // It was a patch transition or no-op split transition.
                return Ok(Some(self.compute_prerequisites(
                    AttributeConfiguration::Unary(patched_configuration.clone()),
                    /* execution_platform_label= */ None,
                )));
            }
        }

        Ok(Some(self.compute_prerequisites(
            AttributeConfiguration::Split(transitioned_configurations),
            /* execution_platform_label= */ None,
        )))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:336 DependencyProducer.computePrerequisites
    fn compute_prerequisites(
        self: &Rc<Self>,
        configuration: AttributeConfiguration,
        execution_platform_label: Option<Label>,
    ) -> Box<dyn StateMachine<'p> + 'p> {
        let use_base_target_prerequisites_supplier =
            use_base_target_prerequisites_supplier(&self.parameters.borrow(), &self.kind);
        let next_state = {
            let this = self.clone();
            state(move |tasks| this.evaluate_materializer_targets(tasks))
        };
        PrerequisitesProducer::new(
            self.parameters,
            self.to_label.clone(),
            execution_platform_label,
            configuration,
            self.propagating_aspects.clone(),
            self.clone() as Rc<dyn PrerequisitesSink + 'p>,
            use_base_target_prerequisites_supplier,
            next_state,
        )
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:416 DependencyProducer.evaluateMaterializerTargets
    fn evaluate_materializer_targets(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'p>,
    ) -> Result<Next<'p>, Interrupted> {
        // If the target this DependencyProducer is producing dependencies for is an alias, then
        // do not expand materializer targets.
        let is_alias = self
            .parameters
            .borrow()
            .target()
            .get_associated_rule()
            // Identifying a rule by its ConfiguredTargetFactory is a bit hacky.
            .is_some_and(|rule| {
                rule.get_rule_class_object().get_configured_target_factory() == Some("Alias")
            });
        if is_alias {
            return next(move |tasks| self.emit_results(tasks));
        }

        let attribute = self.kind.get_attribute();
        let materializer_rule_dependency_sink = Rc::new(MaterializerRuleDependencySink {
            producer: self.clone(),
        });
        let prerequisite_values: Vec<ConfiguredTargetAndData> = self
            .prerequisite_values
            .borrow()
            .iter()
            .map(|v| {
                v.clone()
                    .expect("NullPointerException: a prerequisite value")
            })
            .collect();
        let mut materialized_targets_count = 0;
        // There will be one ConfiguredTargetAndData in prerequisiteValues for each configuration
        // this label is being evaluated under.
        for dep in &prerequisite_values {
            // Skip non-materializer rules.
            // Footnote: Iff the first dependency is a materializer rule, then they all should be,
            // since this loop is iterating over the same target under different configurations.
            let is_materializer_rule = dep
                .get_target()
                .as_rule()
                .is_some_and(|r| r.get_rule_class_object().is_materializer_rule());
            if !is_materializer_rule {
                materialized_targets_count += 1;
                continue;
            }

            let parameters_label = self.parameters.borrow().label().clone();
            if let Some(originating) = &self.originating_materializer_target {
                self.sink
                    .accept_dependency_error(DependencyError::Materializer(
                        materializer_rule_exception(
                            &attribute
                                .expect(
                                    "NullPointerException: attribute of a materializer dependency",
                                )
                                .get_public_name(),
                            &parameters_label,
                            &format!(
                                "Materializer target {originating} depends on another \
                                 materializer target {}, which is not supported.",
                                dep.get_target_label()
                            ),
                        ),
                    ));
                return done();
            }

            // Check that this materializer is in a label_list attribute. Since materializers can
            // return a variable number of targets, they cannot go into single-label-typed
            // attributes.
            if let Some(attribute) = attribute {
                if attribute.get_type() != blaze_packages::types::Type::LabelList {
                    self.sink
                        .accept_dependency_error(DependencyError::Materializer(
                            materializer_rule_exception(
                                &attribute.get_public_name(),
                                &parameters_label,
                                &format!(
                                    "Target {} is a materializer target but attribute '{}' is a \
                                     {}, not a label list",
                                    dep.get_target_label(),
                                    attribute.get_name(),
                                    attribute.get_type()
                                ),
                            ),
                        ));
                    return done();
                }
            }

            self.sink
                .accept_materializer_target(&self.kind, dep.clone());

            // StarlarkRuleConfiguredTargetUtil checks that this provider exists.
            let info = dep
                .get_configured_target()
                .get(
                    &blaze_packages::starlark_defs::builtin_providers::MATERIALIZED_DEPS_INFO.key(),
                )
                .expect("NullPointerException: MaterializedDepsInfo of a materializer target");
            let deps: Vec<Label> = MaterializedDepsInfo::of(info.value())
                .expect("MaterializedDepsInfo")
                .get_deps()
                .iter()
                .map(|d| d.label().clone())
                .collect();
            for label in deps {
                // In the case that the dep is a ConfiguredTarget, things are somewhat circuitous
                // because this very ConfiguredTarget object is already the ConfiguredTarget that
                // is needed. What is actually needed though is the corresponding
                // ConfiguredTargetAndData object. So just use the label to ask DependencyProducer
                // to get the ConfiguredTargetAndData like everything else.
                tasks.enqueue(DependencyProducer::new(
                    self.parameters,
                    self.context,
                    self.kind.clone(),
                    label,
                    self.propagating_aspects.clone(),
                    materializer_rule_dependency_sink.clone(),
                    Some(dep.get_target_label()),
                    materialized_targets_count,
                ));
                materialized_targets_count += prerequisite_values.len();
            }
        }

        // Note that if a materializer returns no deps, then this will clear the array, which is
        // important because the materializer target itself needs to be cleared out.
        if materialized_targets_count != prerequisite_values.len() {
            *self.prerequisite_values.borrow_mut() = vec![None; materialized_targets_count];
        }
        next(move |tasks| self.emit_results(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:567 DependencyProducer.emitResults
    fn emit_results(self: Rc<Self>, _tasks: &mut Tasks<'_, 'p>) -> Result<Next<'p>, Interrupted> {
        let values = self.prerequisite_values.borrow().clone();
        self.sink.accept_dependency_values(self.index, values);
        done()
    }

    /// Attempts to resolve a label to a target in the same package as the parent target without
    /// a Skyframe call (`Ok(None)` when the label is in another package).
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:586 DependencyProducer.getTargetInSamePackageWithoutSkyframe
    // PORT: the parent is a `Package` (Blaze has no `PackagePiece`s, lazy macro expansion is not
    // ported).
    fn get_target_in_same_package_without_skyframe(
        &self,
        label: &Label,
    ) -> Result<Option<Target>, NoSuchTargetException> {
        let parameters = self.parameters.borrow();
        let parent_target = parameters.target();
        if parent_target.get_label().get_package_identifier() != label.get_package_identifier() {
            return Ok(None);
        }
        // Throws NoSuchTargetException if label is not found; since parentPkg is a full Package,
        // this guarantees that label is not a valid target.
        self.context
            .parent_package
            .get_target(label.get_name())
            .map(|t| Some(t.clone()))
    }

    /// Emits the error of an exec group that is missing (Java `ExecGroupErrorEmitter`): looks up
    /// the configuration (it should already exist as a dependency, so this lookup is safe enough
    /// for error handling), then posts the root cause event and accepts the error.
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:613 DependencyProducer.ExecGroupErrorEmitter
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:620 DependencyProducer.ExecGroupErrorEmitter.<init>
    fn exec_group_error_emitter(
        self: &Rc<Self>,
        message: String,
    ) -> Box<dyn StateMachine<'p> + 'p> {
        let this = self.clone();
        state(move |tasks| {
            // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:625 DependencyProducer.ExecGroupErrorEmitter.step
            let configuration: Rc<RefCell<Option<Arc<BuildConfigurationValue>>>> =
                Rc::new(RefCell::new(None));
            let configuration_key = this
                .parameters
                .borrow()
                .configuration_key()
                .expect("NullPointerException: configuration key")
                .clone();
            {
                // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:633 DependencyProducer.ExecGroupErrorEmitter.accept
                let configuration = configuration.clone();
                tasks.look_up_typed(configuration_key, move |value| {
                    *configuration.borrow_mut() = Some(value);
                });
            }
            // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:637 DependencyProducer.ExecGroupErrorEmitter.postEvent
            next(move |_tasks| {
                let error = {
                    let parameters = this.parameters.borrow();
                    parameters.event_handler.post(Arc::new(
                        AnalysisRootCauseEvent::with_configuration_value(
                            configuration.borrow().clone(),
                            this.to_label.clone(),
                            message.clone(),
                        ),
                    ));
                    DependencyError::AspectEvaluation(DependencyEvaluationException::of_creation(
                        ConfiguredValueCreationException::new(
                            Some(parameters.location()),
                            message,
                            parameters.label(),
                            parameters.event_id(),
                            /* root_causes= */ None,
                            /* detailed_exit_code= */ None,
                        ),
                        // This error originates in dependency resolution, attached to the
                        // current target, so no dependency has reported the error.
                        /* dep_reported_own_error= */
                        false,
                    ))
                };
                this.sink.accept_dependency_error(error);
                done()
            })
        })
    }
}

impl BuildConfigurationKeyErrorSink for DependencyProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:236 DependencyProducer.acceptOptionsParsingError
    fn accept_options_parsing_error(&self, e: OptionsParsingException) {
        let message = self.get_message_with_edge_transition_info(e.get_message());
        self.sink
            .accept_dependency_error(DependencyError::DependencyOptionsParsing(message));
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:249 DependencyProducer.acceptPlatformMappingError
    fn accept_platform_mapping_error(&self, e: String) {
        self.sink
            .accept_dependency_error(DependencyError::PlatformMapping(e));
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:254 DependencyProducer.acceptPlatformFlagsError
    fn accept_platform_flags_error(&self, error: SkyError) {
        self.sink
            .accept_dependency_error(DependencyError::InvalidPlatform(
                TransitionApplierError::of_invalid_platform(&error).get_message(),
            ));
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:244 DependencyProducer.acceptBuildOptionsScopeFunctionError
    fn accept_build_options_scope_function_error(&self, e: SkyError) {
        self.sink
            .accept_dependency_error(DependencyError::BuildOptionsScope(e.to_string()));
    }
}

impl BuildConfigurationKeyMapResultSink for DependencyProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:224 DependencyProducer.acceptTransitionedConfigurations
    fn accept_transitioned_configurations(
        &self,
        transitioned_configurations: IndexMap<String, BuildConfigurationKey>,
    ) {
        *self.transitioned_configurations.borrow_mut() = Some(transitioned_configurations);
    }
}

impl TransitionApplierResultSink for DependencyProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:230 DependencyProducer.acceptTransitionError
    fn accept_transition_error(&self, e: TransitionException) {
        let message = self.get_message_with_edge_transition_info(&e.0);
        self.sink
            .accept_dependency_error(DependencyError::DependencyTransition(TransitionException(
                message,
            )));
    }
}

impl PrerequisitesSink for DependencyProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:374 DependencyProducer.acceptPrerequisitesValue
    fn accept_prerequisites_value(&self, value: Vec<ConfiguredTargetAndData>) {
        *self.prerequisite_values.borrow_mut() = value.into_iter().map(Some).collect();
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:379 DependencyProducer.acceptPrerequisitesError
    fn accept_prerequisites_no_such_thing_error(&self, error: NoSuchThingException) {
        self.sink.accept_missing_edge_error(MissingEdgeError::new(
            self.kind.clone(),
            self.to_label.clone(),
            error,
        ));
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:384 DependencyProducer.acceptPrerequisitesError
    fn accept_prerequisites_invalid_visibility_error(&self, label: Label) {
        self.sink
            .accept_dependency_error(DependencyError::InvalidVisibility(label));
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:389 DependencyProducer.acceptPrerequisitesCreationError
    fn accept_prerequisites_creation_error(&self, error: ConfiguredValueCreationException) {
        // Cases where the child target cannot be loaded at all are propagated as
        // `NoSuchThingException`. In some cases, child target loading completes with errors. In
        // that case, the error is propagated as a `ConfiguredValueCreationException` with a
        // `LoadingFailedCause`. Requests parent-side context to be added to such errors by
        // propagating a `MissingEdgeError`.
        for cause in error.get_root_causes().to_list().iter() {
            if let Cause::LoadingFailed { label, .. } = cause {
                if *label == self.to_label {
                    self.sink.accept_missing_edge_error(MissingEdgeError::new(
                        self.kind.clone(),
                        self.to_label.clone(),
                        NoSuchThingException::Target(
                            NoSuchTargetException::create_for_parent_propagation(
                                self.to_label.clone(),
                            ),
                        ),
                    ));
                }
            }
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:407 DependencyProducer.acceptPrerequisitesAspectError
    fn accept_prerequisites_aspect_evaluation_error(&self, error: DependencyEvaluationException) {
        self.sink
            .accept_dependency_error(DependencyError::AspectEvaluation(error));
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:412 DependencyProducer.acceptPrerequisitesAspectError
    fn accept_prerequisites_aspect_creation_error(&self, error: AspectCreationException) {
        self.sink
            .accept_dependency_error(DependencyError::AspectCreation(error));
    }
}

/// The sink of the producers of a materializer target's dependencies: their values fill the
/// producer's slots.
// Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:537 DependencyProducer.MaterializerRuleDependencySink
struct MaterializerRuleDependencySink<'p> {
    producer: Rc<DependencyProducer<'p>>,
}

impl DependencyProducerSink for MaterializerRuleDependencySink<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:540 DependencyProducer.MaterializerRuleDependencySink.acceptTransition
    fn accept_transition(
        &self,
        kind: &DependencyKind,
        label: &Label,
        transition: &ConfigurationTransition,
    ) {
        self.producer
            .sink
            .accept_transition(kind, label, transition);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:546 DependencyProducer.MaterializerRuleDependencySink.acceptDependencyValues
    fn accept_dependency_values(&self, index: usize, values: Vec<Option<ConfiguredTargetAndData>>) {
        // System.arraycopy(values, 0, prerequisiteValues, index, values.length)
        let mut prerequisite_values = self.producer.prerequisite_values.borrow_mut();
        for (offset, value) in values.into_iter().enumerate() {
            prerequisite_values[index + offset] = value;
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:551 DependencyProducer.MaterializerRuleDependencySink.acceptMaterializerTarget
    fn accept_materializer_target(
        &self,
        dependency_kind: &DependencyKind,
        target: ConfiguredTargetAndData,
    ) {
        self.producer
            .sink
            .accept_materializer_target(dependency_kind, target);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:562 DependencyProducer.MaterializerRuleDependencySink.acceptDependencyError
    fn accept_dependency_error(&self, error: DependencyError) {
        self.producer.sink.accept_dependency_error(error);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:557 DependencyProducer.MaterializerRuleDependencySink.acceptDependencyError
    fn accept_missing_edge_error(&self, error: MissingEdgeError) {
        self.producer.sink.accept_missing_edge_error(error);
    }
}

/// Returns true only during aspects evaluation for attribute dependencies not owned by an
/// aspect to enable using the `BaseTargetPrerequisitesSupplier` to look up them.
// Java: com/google/devtools/build/lib/analysis/producers/DependencyProducer.java:355 DependencyProducer.useBaseTargetPrerequisitesSupplier
fn use_base_target_prerequisites_supplier(
    parameters: &PrerequisiteParameters<'_>,
    kind: &DependencyKind,
) -> bool {
    if parameters.aspects.is_empty() {
        return false;
    }

    if kind.is_base_target_toolchain() {
        return true;
    }

    if kind.is_attribute() {
        if kind.get_owning_aspect().is_none() {
            return true;
        }
    }

    false
}

// -------------------------------------------------------------------------------------------
// PrerequisitesProducer.

/// Java `PrerequisitesProducer.ResultSink`; its overloads have distinct names.
// Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:69 PrerequisitesProducer.ResultSink
trait PrerequisitesSink {
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:70 PrerequisitesProducer.ResultSink.acceptPrerequisitesValue
    fn accept_prerequisites_value(&self, prerequisites: Vec<ConfiguredTargetAndData>);

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:72 PrerequisitesProducer.ResultSink.acceptPrerequisitesError
    fn accept_prerequisites_no_such_thing_error(&self, error: NoSuchThingException);

    /// `acceptPrerequisitesError(new InvalidVisibilityDependencyException(label))`.
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:74 PrerequisitesProducer.ResultSink.acceptPrerequisitesError
    fn accept_prerequisites_invalid_visibility_error(&self, label: Label);

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:76 PrerequisitesProducer.ResultSink.acceptPrerequisitesCreationError
    fn accept_prerequisites_creation_error(&self, error: ConfiguredValueCreationException);

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:78 PrerequisitesProducer.ResultSink.acceptPrerequisitesAspectError
    fn accept_prerequisites_aspect_evaluation_error(&self, error: DependencyEvaluationException);

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:80 PrerequisitesProducer.ResultSink.acceptPrerequisitesAspectError
    fn accept_prerequisites_aspect_creation_error(&self, error: AspectCreationException);
}

/// Computes the configured targets of a dependency in each of its configurations, with the
/// aspects that propagate to it merged in (Java `PrerequisitesProducer`).
// Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:65 PrerequisitesProducer
struct PrerequisitesProducer<'p> {
    parameters: Params<'p>,
    label: Label,
    /// Non-null for toolchain prerequisites.
    execution_platform_label: Option<Label>,
    configuration: AttributeConfiguration,
    propagating_aspects: Vec<Aspect>,
    use_base_target_prerequisites_supplier: bool,
    sink: Rc<dyn PrerequisitesSink + 'p>,
    next: RefCell<Next<'p>>,
    configured_targets: RefCell<Vec<Option<ConfiguredTargetAndData>>>,
    exec_aspects: RefCell<Vec<Aspect>>,
    has_error: Cell<bool>,
}

impl<'p> PrerequisitesProducer<'p> {
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:103 PrerequisitesProducer.<init>
    #[allow(clippy::too_many_arguments)]
    fn new(
        parameters: Params<'p>,
        label: Label,
        execution_platform_label: Option<Label>,
        configuration: AttributeConfiguration,
        propagating_aspects: Vec<Aspect>,
        sink: Rc<dyn PrerequisitesSink + 'p>,
        use_base_target_prerequisites_supplier: bool,
        next_state: Box<dyn StateMachine<'p> + 'p>,
    ) -> Box<dyn StateMachine<'p> + 'p> {
        let size = configuration.count();
        let this = Rc::new(PrerequisitesProducer {
            parameters,
            label,
            execution_platform_label,
            configuration,
            propagating_aspects,
            use_base_target_prerequisites_supplier,
            sink,
            next: RefCell::new(Some(next_state)),
            configured_targets: RefCell::new(vec![None; size]),
            exec_aspects: RefCell::new(Vec::new()),
            has_error: Cell::new(false),
        });
        state(move |tasks| this.step(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:127 PrerequisitesProducer.step
    fn step(self: Rc<Self>, tasks: &mut Tasks<'_, 'p>) -> Result<Next<'p>, Interrupted> {
        let base_target_prerequisites_supplier = if self.use_base_target_prerequisites_supplier {
            self.parameters.borrow().base_target_prerequisites_supplier
        } else {
            None
        };
        let transitive_state: &'p dyn TransitiveStateCell = self.parameters;
        let mut enqueue = |configuration_key: Option<BuildConfigurationKey>,
                           transition_keys: Vec<String>,
                           output_index: usize| {
            tasks.enqueue(ConfiguredTargetAndDataProducer::new(
                self.get_prerequisite_key(configuration_key),
                transition_keys,
                transitive_state,
                self.clone() as Rc<dyn ConfiguredTargetAndDataSink + 'p>,
                output_index,
                base_target_prerequisites_supplier,
            ));
        };
        match &self.configuration {
            AttributeConfiguration::Visibility => enqueue(None, Vec::new(), 0),
            AttributeConfiguration::NullTransitionKeys(keys) => enqueue(None, keys.clone(), 0),
            AttributeConfiguration::Unary(key) => enqueue(Some(key.clone()), Vec::new(), 0),
            AttributeConfiguration::Split(split) => {
                for (index, (transition_key, key)) in split.iter().enumerate() {
                    enqueue(Some(key.clone()), vec![transition_key.clone()], index);
                }
            }
        }
        next(move |tasks| self.compute_configured_aspects(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:208 PrerequisitesProducer.computeConfiguredAspects
    fn compute_configured_aspects(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'p>,
    ) -> Result<Next<'p>, Interrupted> {
        if self.has_error.get() {
            return done();
        }

        if matches!(self.configuration, AttributeConfiguration::Visibility) {
            // Verifies that the dependency is a `package_group`. The value is always at index 0
            // because the `VISIBILITY` configuration is always unary.
            let is_package_group = matches!(
                self.configured_targets.borrow()[0]
                    .as_ref()
                    .expect("a configured target")
                    .get_configured_target(),
                ConfiguredTarget::PackageGroup(_)
            );
            if !is_package_group {
                self.sink
                    .accept_prerequisites_invalid_visibility_error(self.label.clone());
                return done();
            }
        }

        self.cleanup_values();

        let load_exec_aspects_key = self.parameters.borrow().load_exec_aspects_key.cloned();
        if let Some(load_exec_aspects_key) = load_exec_aspects_key {
            // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:335 PrerequisitesProducer.acceptExecAspects
            let this = self.clone();
            tasks.look_up_typed(load_exec_aspects_key, move |value| {
                *this.exec_aspects.borrow_mut() = value.get_aspects().to_vec();
            });
        }
        next(move |tasks| self.maybe_filter_aspects(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:230 PrerequisitesProducer.maybeFilterAspects
    fn maybe_filter_aspects(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'p>,
    ) -> Result<Next<'p>, Interrupted> {
        let first = self.configured_targets.borrow()[0]
            .clone()
            .expect("a configured target");
        let computed = {
            let parameters = self.parameters.borrow();
            // All configured targets in the set have the same underlying target so using an
            // arbitrary one for aspect filtering is safe.
            let filtered_aspects = filter_aspects_based_on_target(
                &self.propagating_aspects,
                &self.exec_aspects.borrow(),
                &first,
            );
            if filtered_aspects.is_empty() {
                Ok(AspectCollection::empty())
            } else if let Some(rule) = first.get_target().as_rule() {
                compute_aspect_collection(
                    &filtered_aspects,
                    rule.get_advertised_providers(),
                    rule.get_label(),
                    rule.get_rule_class_object(),
                    &rule.get_only_tags_attribute(),
                    &rule.get_location(),
                    parameters.event_handler,
                )
            } else {
                compute_aspect_collection_no_aspects_filtering(
                    &filtered_aspects,
                    first.get_target().get_label(),
                    &first.get_target().get_location(),
                )
                .map_err(ComputeAspectCollectionError::InconsistentAspectOrder)
            }
        };
        let aspects = match computed {
            Ok(aspects) => aspects,
            Err(ComputeAspectCollectionError::InconsistentAspectOrder(e)) => {
                self.sink.accept_prerequisites_aspect_evaluation_error(
                    DependencyEvaluationException::of_inconsistent_aspect_order(e),
                );
                return done();
            }
            // Java catches only `EvalException`: an InterruptedException leaves the step,
            // without an event.
            Err(ComputeAspectCollectionError::Eval(e))
                if e.kind == blaze_starlark::error::EvalErrorKind::Cancelled =>
            {
                return Err(Interrupted);
            }
            Err(ComputeAspectCollectionError::Eval(e)) => {
                let location = {
                    let parameters = self.parameters.borrow();
                    let location = parameters.location();
                    parameters.event_handler.handle(&Event::error_at(
                        event_location(Some(&location)),
                        e.message_with_stack(),
                    ));
                    location
                };
                self.sink.accept_prerequisites_aspect_evaluation_error(
                    DependencyEvaluationException::of_eval(e.message.clone(), Some(location)),
                );
                return done();
            }
        };

        if aspects.is_empty() {
            // Short circuits if there are no aspects.
            self.sink.accept_prerequisites_value(self.values());
            return Ok(self.next.borrow_mut().take());
        }

        let aspects = Rc::new(aspects);
        let targets: Vec<ConfiguredTargetAndData> = self.values();
        let transitive_state: &'p dyn TransitiveStateCell = self.parameters;
        for (i, target) in targets.into_iter().enumerate() {
            self.configured_targets.borrow_mut()[i] = None;
            tasks.enqueue(ConfiguredAspectProducer::new(
                aspects.clone(),
                target,
                self.clone() as Rc<dyn ConfiguredAspectSink + 'p>,
                i,
                transitive_state,
            ));
        }
        next(move |tasks| self.emit_merged_targets(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:341 PrerequisitesProducer.emitMergedTargets
    fn emit_merged_targets(
        self: Rc<Self>,
        _tasks: &mut Tasks<'_, 'p>,
    ) -> Result<Next<'p>, Interrupted> {
        if !self.has_error.get() {
            self.sink.accept_prerequisites_value(self.values());
            Ok(self.next.borrow_mut().take())
        } else {
            done()
        }
    }

    /// The configured targets (each slot is filled when this is read).
    fn values(&self) -> Vec<ConfiguredTargetAndData> {
        self.configured_targets
            .borrow()
            .iter()
            .map(|v| {
                v.clone()
                    .expect("NullPointerException: a configured target")
            })
            .collect()
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:350 PrerequisitesProducer.getPrerequisiteKey
    fn get_prerequisite_key(
        &self,
        configuration_key: Option<BuildConfigurationKey>,
    ) -> ConfiguredTargetKey {
        ConfiguredTargetKey::builder()
            .set_label(self.label.clone())
            .set_configuration_key(configuration_key)
            .set_execution_platform_label(self.execution_platform_label.clone())
            .build()
    }

    /// Deduplicates split results and orders them.
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:358 PrerequisitesProducer.cleanupValues
    fn cleanup_values(&self) {
        let values = self.values();
        let parent_label = self.parameters.borrow().label().clone();
        *self.configured_targets.borrow_mut() = cleanup_values(values, &parent_label, &self.label)
            .into_iter()
            .map(Some)
            .collect();
    }
}

impl ConfiguredTargetAndDataSink for PrerequisitesProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:177 PrerequisitesProducer.acceptConfiguredTargetAndData
    fn accept_configured_target_and_data(&self, value: ConfiguredTargetAndData, index: usize) {
        self.configured_targets.borrow_mut()[index] = Some(value);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:182 PrerequisitesProducer.acceptConfiguredTargetAndDataError
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:188 PrerequisitesProducer.acceptConfiguredTargetAndDataError
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:203 PrerequisitesProducer.acceptConfiguredTargetAndDataError
    fn accept_configured_target_and_data_error(&self, error: ConfiguredTargetLookupError) {
        self.has_error.set(true);
        match error {
            ConfiguredTargetLookupError::NoSuchThing(e) => {
                self.sink.accept_prerequisites_no_such_thing_error(e)
            }
            ConfiguredTargetLookupError::InconsistentNullConfig(e) => {
                if matches!(self.configuration, AttributeConfiguration::Visibility) {
                    // The target was configurable, but used as a visibility dependency. This is
                    // invalid because only `PackageGroup`s are accepted as visibility
                    // dependencies and those are not configurable.
                    self.sink
                        .accept_prerequisites_invalid_visibility_error(self.label.clone());
                    return;
                }
                // `configuration.kind()` was `NULL_TRANSITION_KEYS`. This is only used when the
                // target is in the same package as the parent and not configurable so this should
                // never happen.
                panic!("IllegalStateException: {e}");
            }
            ConfiguredTargetLookupError::Creation(e) => {
                self.sink.accept_prerequisites_creation_error(e)
            }
        }
    }
}

impl ConfiguredAspectSink for PrerequisitesProducer<'_> {
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:309 PrerequisitesProducer.acceptConfiguredAspectMergedTarget
    fn accept_configured_aspect_merged_target(
        &self,
        output_index: usize,
        merged_target: ConfiguredTargetAndData,
    ) {
        self.configured_targets.borrow_mut()[output_index] = Some(merged_target);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:315 PrerequisitesProducer.acceptConfiguredAspectError
    // Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:330 PrerequisitesProducer.acceptConfiguredAspectError
    fn accept_configured_aspect_error(&self, error: ConfiguredAspectError) {
        self.has_error.set(true);
        match error {
            ConfiguredAspectError::Merging(e) => {
                let error = {
                    let parameters = self.parameters.borrow();
                    DependencyEvaluationException::of_creation(
                        ConfiguredValueCreationException::new(
                            Some(parameters.location()),
                            e.get_message(),
                            parameters.label(),
                            parameters.event_id(),
                            /* root_causes= */ None,
                            /* detailed_exit_code= */ None,
                        ),
                        /* dep_reported_own_error= */ false,
                    )
                };
                self.sink
                    .accept_prerequisites_aspect_evaluation_error(error);
            }
            ConfiguredAspectError::AspectCreation(e) => {
                self.sink.accept_prerequisites_aspect_creation_error(e)
            }
        }
    }
}

// Java: com/google/devtools/build/lib/analysis/producers/PrerequisitesProducer.java:287 PrerequisitesProducer.filterAspectsBasedOnTarget
fn filter_aspects_based_on_target(
    propagating_aspects: &[Aspect],
    exec_aspects: &[Aspect],
    prerequisite: &ConfiguredTargetAndData,
) -> Vec<Aspect> {
    if matches!(prerequisite.get_target(), Target::OutputFile(_)) {
        return propagating_aspects
            .iter()
            .filter(|aspect| aspect.get_definition().apply_to_generating_rules())
            .cloned()
            .collect();
    }

    if !prerequisite.get_target().is_rule() {
        return Vec::new();
    }

    if prerequisite
        .get_configuration()
        .expect("NullPointerException: rule configuration")
        .is_exec_configuration()
    {
        return propagating_aspects
            .iter()
            .chain(exec_aspects.iter())
            .cloned()
            .collect();
    }

    propagating_aspects.to_vec()
}

/// The configured targets of a split, deduplicated and ordered (the body of Java
/// `PrerequisitesProducer.cleanupValues`).
fn cleanup_values(
    configured_targets: Vec<ConfiguredTargetAndData>,
    parent_label: &Label,
    label: &Label,
) -> Vec<ConfiguredTargetAndData> {
    if configured_targets.len() == 1 {
        return configured_targets;
    }
    // Otherwise, there was a split transition.

    if configured_targets[0].get_configuration().is_none() {
        // The resulting configurations are null. Aggregates the transition keys.
        let mut keys: Vec<String> = configured_targets[0].get_transition_keys().to_vec();
        for ct in &configured_targets[1..] {
            blaze_util::check_state!(
                ct.get_configuration().is_none(),
                "inconsistent split transition result from {} to {}",
                parent_label,
                label
            );
            keys.extend(ct.get_transition_keys().iter().cloned());
        }
        let first = &configured_targets[0];
        return vec![ConfiguredTargetAndData::new(
            first.get_configured_target().clone(),
            first.get_target().clone(),
            None,
            keys,
        )];
    }

    // Deduplicates entries that have identical configurations and thus identical values,
    // keeping only the first entry with the configuration.
    let mut configured_targets: Vec<Option<ConfiguredTargetAndData>> =
        configured_targets.into_iter().map(Some).collect();
    let mut seen_configurations: HashSet<Option<BuildConfigurationKey>> = HashSet::default();
    let mut first_index = 0;
    for i in 0..configured_targets.len() {
        let key = configured_targets[i]
            .as_ref()
            .unwrap()
            .get_configured_target()
            .get_configuration_key();
        if !seen_configurations.insert(key) {
            // The target at `i` was a duplicate of a previous target. Deletes it by:
            // 1. overwriting it with the first target; and
            // 2. removing the slot previously associated with the first target.
            configured_targets[i] = configured_targets[first_index].take();
            first_index += 1;
        }
    }
    let mut result: Vec<ConfiguredTargetAndData> = configured_targets
        .into_iter()
        .skip(first_index)
        .map(|c| c.expect("slot after first_index"))
        .collect();
    // Java: ConfiguredTargetAndData.SPLIT_DEP_ORDERING
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetAndData.java:349 ConfiguredTargetAndData.SplitDependencyComparator.compare
    result.sort_by(|o1, o2| {
        let first = o1.get_configuration().expect("split configuration");
        let second = o2.get_configuration().expect("split configuration");
        first
            .get_mnemonic()
            .cmp(second.get_mnemonic())
            .then_with(|| first.checksum().cmp(second.checksum()))
    });
    result
}
