//! Port of `analysis/producers/ConfiguredTargetAndDataProducer.java` as a state machine
//! (`blaze_skyframe::state`).

use std::cell::{RefCell, RefMut};
use std::rc::Rc;
use std::sync::Arc;

use blaze_analysis::base_target_prerequisites_supplier::BaseTargetPrerequisitesSupplier;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_and_data::ConfiguredTargetAndData;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::configured_target_value::ConfiguredTargetValue;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_cmdline::Label;
use blaze_packages::package::Package;
use blaze_sky_loading::package_function::PackageKey;
use blaze_skyframe::state::{Driver, Next, StateMachine, Tasks, done, next, state};
use blaze_skyframe::{Environment, Interrupted};

use crate::producers::errors::{
    ConfiguredTargetLookupError, TransitiveDependencyState, catch_configured_target_error,
};

/// Java `ConfiguredTarget.getLabel()`: for an alias, the label of the target it points to.
// Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:177 AliasConfiguredTarget.getLabel
pub fn configured_target_label(configured_target: &ConfiguredTarget) -> Label {
    match configured_target {
        ConfiguredTarget::Alias(_) => configured_target.get_actual().get_label(),
        other => other.get_label(),
    }
}

/// The `TransitiveDependencyState` a producer updates, shared with the other machines of its
/// driver (Java passes the object itself).
pub trait TransitiveStateCell {
    fn transitive_state(&self) -> RefMut<'_, TransitiveDependencyState>;
}

impl TransitiveStateCell for RefCell<&mut TransitiveDependencyState> {
    fn transitive_state(&self) -> RefMut<'_, TransitiveDependencyState> {
        RefMut::map(self.borrow_mut(), |state| &mut **state)
    }
}

/// Java `ConfiguredTargetAndDataProducer.ResultSink`; the three
/// `acceptConfiguredTargetAndDataError` overloads take a [`ConfiguredTargetLookupError`].
// Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:51 ConfiguredTargetAndDataProducer.ResultSink
pub trait ConfiguredTargetAndDataSink {
    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:52 ConfiguredTargetAndDataProducer.ResultSink.acceptConfiguredTargetAndData
    fn accept_configured_target_and_data(&self, value: ConfiguredTargetAndData, index: usize);

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:54 ConfiguredTargetAndDataProducer.ResultSink.acceptConfiguredTargetAndDataError
    fn accept_configured_target_and_data_error(&self, error: ConfiguredTargetLookupError);
}

/// Computes the [`ConfiguredTargetAndData`] of a key (Java `ConfiguredTargetAndDataProducer`):
/// the configured target, then its configuration and package.
///
/// PORT: skipped, `RemoteConfiguredTargetValue` (remote analysis caching, out of scope:
/// docs/not-ported.md, row "remote analysis caching", 2026-12-04): every value is a local
/// `ConfiguredTargetValue`, whose package is looked up.
// Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:43 ConfiguredTargetAndDataProducer
pub struct ConfiguredTargetAndDataProducer<'a> {
    key: ConfiguredTargetKey,
    transition_keys: Vec<String>,
    transitive_state: &'a dyn TransitiveStateCell,
    base_target_prerequisites_supplier: Option<&'a BaseTargetPrerequisitesSupplier>,
    sink: Rc<dyn ConfiguredTargetAndDataSink + 'a>,
    output_index: usize,
    configured_target_value: RefCell<Option<Arc<ConfiguredTargetValue>>>,
    /// `None` if the configured target key's configuration key is null.
    configuration_value: RefCell<Option<Arc<BuildConfigurationValue>>>,
    pkg: RefCell<Option<Arc<Package>>>,
}

impl<'a> ConfiguredTargetAndDataProducer<'a> {
    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:83 ConfiguredTargetAndDataProducer.<init>
    pub fn new(
        key: ConfiguredTargetKey,
        transition_keys: Vec<String>,
        transitive_state: &'a dyn TransitiveStateCell,
        sink: Rc<dyn ConfiguredTargetAndDataSink + 'a>,
        output_index: usize,
        base_target_prerequisites_supplier: Option<&'a BaseTargetPrerequisitesSupplier>,
    ) -> Box<dyn StateMachine<'a> + 'a> {
        let this = Rc::new(ConfiguredTargetAndDataProducer {
            key,
            transition_keys,
            transitive_state,
            base_target_prerequisites_supplier,
            sink,
            output_index,
            configured_target_value: RefCell::new(None),
            configuration_value: RefCell::new(None),
            pkg: RefCell::new(None),
        });
        state(move |tasks| this.step(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:99 ConfiguredTargetAndDataProducer.step
    fn step(self: Rc<Self>, tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        let cached_configured_target_value = self
            .base_target_prerequisites_supplier
            .and_then(|supplier| supplier.get_prerequisite(&self.key));
        match cached_configured_target_value {
            Some(value) => self.accept_value(value),
            None => {
                let this = self.clone();
                tasks.look_up_typed_or_throw(
                    self.key.clone(),
                    // ConfiguredValueCreationException.class, NoSuchThingException.class,
                    // InconsistentNullConfigException.class
                    catch_configured_target_error,
                    move |result| this.accept_value_or_exception3(result),
                );
            }
        }
        next(move |tasks| self.fetch_configuration_and_package(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:105 ConfiguredTargetAndDataProducer.acceptValue
    fn accept_value(&self, configured_target_value: Arc<ConfiguredTargetValue>) {
        {
            let mut transitive_state = self.transitive_state.transitive_state();
            if transitive_state.store_transitive_packages() {
                // ConfiguredTargetKey.fromConfiguredTarget(value.getConfiguredTarget())
                let configured_target = configured_target_value.get_configured_target();
                let lookup_key = configured_target.unwrap_if_merged();
                let key = lookup_key
                    .get_lookup_key()
                    .as_any()
                    .downcast_ref::<ConfiguredTargetKey>()
                    .expect("ClassCastException: not a ConfiguredTargetKey")
                    .clone();
                transitive_state.update_transitive_packages_of_configured_target(
                    &key,
                    &configured_target_value
                        .get_transitive_packages()
                        .expect("NullPointerException: transitive packages"),
                );
            }
        }
        *self.configured_target_value.borrow_mut() = Some(configured_target_value);
    }

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:131 ConfiguredTargetAndDataProducer.acceptValueOrException3
    fn accept_value_or_exception3(
        &self,
        result: Result<Arc<ConfiguredTargetValue>, ConfiguredTargetLookupError>,
    ) {
        match result {
            Ok(value) => self.accept_value(value),
            Err(error) => {
                if let ConfiguredTargetLookupError::Creation(e) = &error {
                    self.transitive_state
                        .transitive_state()
                        .add_transitive_causes(e.get_root_causes());
                }
                self.sink.accept_configured_target_and_data_error(error);
            }
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:156 ConfiguredTargetAndDataProducer.fetchConfigurationAndPackage
    fn fetch_configuration_and_package(
        self: Rc<Self>,
        tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let Some(configured_target_value) = self.configured_target_value.borrow().clone() else {
            return done(); // There was a previous error.
        };

        let configured_target = &configured_target_value.get_configured_target();
        if let Some(configuration_key) = configured_target.get_configuration_key() {
            let supplied = self
                .base_target_prerequisites_supplier
                .and_then(|supplier| supplier.get_prerequisite_configuration(&configuration_key));
            let looked_up = supplied.is_none();
            *self.configuration_value.borrow_mut() = supplied;
            if looked_up {
                // `tasks.lookUp(configurationKey, (Consumer<SkyValue>) this)`
                // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:196 ConfiguredTargetAndDataProducer.accept
                let this = self.clone();
                tasks.look_up_typed(configuration_key, move |value| {
                    *this.configuration_value.borrow_mut() = Some(value);
                });
            }
        }

        // An alternative to this is to optimistically fetch the package using the label of the
        // configured target key. However, the actual package may differ when this is an
        // AliasConfiguredTarget and would need to be refetched.
        let package_id = configured_target_label(configured_target)
            .get_package_identifier()
            .clone();
        // In incremental builds, it is possible that the package won't be present in the cache.
        let pkg = self
            .transitive_state
            .transitive_state()
            .get_dependency_package(&package_id);
        let looked_up = pkg.is_none();
        *self.pkg.borrow_mut() = pkg;
        if looked_up {
            let this = self.clone();
            tasks.look_up_typed(PackageKey(package_id), move |value| {
                *this.pkg.borrow_mut() = Some(value.get_package().clone());
            });
        }
        next(move |tasks| self.construct_result(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredTargetAndDataProducer.java:208 ConfiguredTargetAndDataProducer.constructResult
    fn construct_result(
        self: Rc<Self>,
        _tasks: &mut Tasks<'_, 'a>,
    ) -> Result<Next<'a>, Interrupted> {
        let configured_target_value = self
            .configured_target_value
            .borrow()
            .clone()
            .expect("a configured target value");
        let configured_target = &configured_target_value.get_configured_target();
        let label = configured_target_label(configured_target);
        let pkg = self
            .pkg
            .borrow()
            .clone()
            .expect("NullPointerException: pkg");
        let target = match pkg.get_target(label.get_name()) {
            Ok(t) => t.clone(),
            // The package was fetched based on the label of the configured target. Since the
            // configured target exists, it must have existed in the package when it was created.
            Err(e) => panic!(
                "IllegalStateException: Target already verified for {}: {}",
                label, e
            ),
        };
        let configuration_value = self.configuration_value.borrow().clone();
        self.sink.accept_configured_target_and_data(
            ConfiguredTargetAndData::new(
                configured_target.clone(),
                target,
                configuration_value,
                self.transition_keys.clone(),
            ),
            self.output_index,
        );
        done()
    }
}

/// One request of [`produce_configured_targets_and_data`].
pub struct ConfiguredTargetAndDataRequest {
    pub key: ConfiguredTargetKey,
    pub transition_keys: Vec<String>,
}

/// The outcome of one request: `None` when a dependency is missing.
pub type ConfiguredTargetAndDataOutcome =
    Option<Result<ConfiguredTargetAndData, ConfiguredTargetLookupError>>;

/// The outcomes of the producers of [`produce_configured_targets_and_data`], by output index.
struct OutcomeSink(RefCell<Vec<ConfiguredTargetAndDataOutcome>>);

impl ConfiguredTargetAndDataSink for OutcomeSink {
    fn accept_configured_target_and_data(&self, value: ConfiguredTargetAndData, index: usize) {
        self.0.borrow_mut()[index] = Some(Ok(value));
    }

    fn accept_configured_target_and_data_error(&self, _error: ConfiguredTargetLookupError) {
        unreachable!("errors are recorded by `IndexedErrorSink`")
    }
}

/// [`OutcomeSink`] for one producer: records its error at its index.
struct IndexedErrorSink {
    outcomes: Rc<OutcomeSink>,
    index: usize,
}

impl ConfiguredTargetAndDataSink for IndexedErrorSink {
    fn accept_configured_target_and_data(&self, value: ConfiguredTargetAndData, index: usize) {
        self.outcomes
            .accept_configured_target_and_data(value, index);
    }

    fn accept_configured_target_and_data_error(&self, error: ConfiguredTargetLookupError) {
        self.outcomes.0.borrow_mut()[self.index] = Some(Err(error));
    }
}

/// Runs one `ConfiguredTargetAndDataProducer` per request, enqueued together in request order
/// (as `ConfigConditionsProducer.step` enqueues them), in one driver over `env`, and returns
/// each one's outcome in request order: its value, its error, or `None` when it did not finish
/// (a lookup's value is missing).
// Java: com/google/devtools/build/lib/analysis/producers/ConfigConditionsProducer.java:92 ConfigConditionsProducer.step
pub fn produce_configured_targets_and_data(
    env: &mut Environment<'_>,
    requests: &[ConfiguredTargetAndDataRequest],
    transitive_state: &mut TransitiveDependencyState,
    base_target_prerequisites_supplier: Option<&BaseTargetPrerequisitesSupplier>,
) -> Result<Vec<ConfiguredTargetAndDataOutcome>, Interrupted> {
    let transitive_state = RefCell::new(transitive_state);
    let outcomes = Rc::new(OutcomeSink(RefCell::new(vec![None; requests.len()])));
    {
        let transitive_state: &dyn TransitiveStateCell = &transitive_state;
        let machine_outcomes = outcomes.clone();
        let mut driver = Driver::new(state(move |tasks| {
            for (index, request) in requests.iter().enumerate() {
                tasks.enqueue(ConfiguredTargetAndDataProducer::new(
                    request.key.clone(),
                    request.transition_keys.clone(),
                    transitive_state,
                    Rc::new(IndexedErrorSink {
                        outcomes: machine_outcomes.clone(),
                        index,
                    }),
                    index,
                    base_target_prerequisites_supplier,
                ));
            }
            done()
        }));
        // PORT: one iteration is one Skyframe run of the enclosing function, whose compute state
        // keeps the driver. Java returns null when a lookup is not done and runs again when the
        // deps are done; here the deferred deps are completed (`complete_deferred`) and the
        // driver is driven again. An accepted error is thrown at once by the enclosing function's
        // code after its drive, except with keep_going, where Java's evaluator does not let a
        // function complete with values missing and runs it again first
        // (AbstractParallelEvaluator.java:482-487).
        loop {
            driver.drive(env)?;
            let has_error = outcomes
                .0
                .borrow()
                .iter()
                .any(|outcome| matches!(outcome, Some(Err(_))));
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
    Ok(std::mem::take(&mut *outcomes.0.borrow_mut()))
}
