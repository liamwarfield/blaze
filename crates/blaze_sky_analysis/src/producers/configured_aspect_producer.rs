//! Port of `analysis/producers/ConfiguredAspectProducer.java`: computes `ConfiguredAspect`s and
//! merges them into a prerequisite. A state machine (`blaze_skyframe::state`).

use std::collections::HashMap;

use indexmap::IndexMap;

use blaze_analysis::aspect_collection::{AspectCollection, build_aspect_key};
use blaze_analysis::aspect_key_creator::AspectKey;
use blaze_analysis::aspect_value::AspectValue;
use blaze_analysis::configured_aspect::ConfiguredAspect;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_and_data::ConfiguredTargetAndData;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::configuredtargets::{MergedConfiguredTarget, MergingException};
use blaze_packages::aspect::AspectDescriptor;
use blaze_skyframe::state::{Next, StateMachine, Tasks, done, next, state};
use blaze_skyframe::{Interrupted, SkyError};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use crate::aspect_function::AspectFunctionException;
use crate::producers::configured_target_and_data_producer::TransitiveStateCell;
use crate::producers::errors::{AspectCreationException, TransitiveDependencyState};

/// The errors `ConfiguredAspectProducer.ResultSink` accepts.
#[derive(Clone, Debug)]
pub enum ConfiguredAspectError {
    /// `acceptConfiguredAspectError(AspectCreationException)`.
    AspectCreation(AspectCreationException),
    /// `acceptConfiguredAspectError(MergingException)`.
    Merging(MergingException),
}

/// Java `ConfiguredTargetKey.fromConfiguredTarget(configuredTarget)`: unwraps a
/// `MergedConfiguredTarget` first (it is ephemeral and has no Skyframe entry).
// Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetKey.java:236 ConfiguredTargetKey.fromConfiguredTarget
pub fn configured_target_key_from_configured_target(
    configured_target: &ConfiguredTarget,
) -> ConfiguredTargetKey {
    configured_target
        .unwrap_if_merged()
        .get_lookup_key()
        .as_any()
        .downcast_ref::<ConfiguredTargetKey>()
        .expect("ClassCastException: not a ConfiguredTargetKey")
        .clone()
}

/// The catch clause of an `ASPECT` lookup (Java `tasks.lookUp(key, AspectCreationException.class,
/// sink)`).
pub fn catch_aspect_creation_exception(e: &SkyError) -> Option<AspectCreationException> {
    match e.downcast_ref::<AspectFunctionException>()? {
        AspectFunctionException::AspectCreation(e) => Some(e.clone()),
        _ => None,
    }
}

/// The keys one producer looks up (Java `ConfiguredAspectProducer.step`).
// Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:74 ConfiguredAspectProducer.step
fn configured_aspect_keys(
    aspects: &AspectCollection,
    prerequisite: &ConfiguredTargetAndData,
) -> Vec<AspectKey> {
    let base_key =
        configured_target_key_from_configured_target(prerequisite.get_configured_target());
    let mut memo_table: IndexMap<AspectDescriptor, AspectKey> = IndexMap::new();
    aspects
        .get_used_aspects()
        .iter()
        .map(|deps| build_aspect_key(deps, &mut memo_table, &base_key))
        .collect()
}

/// Java `ConfiguredAspectProducer.ResultSink`; the two `acceptConfiguredAspectError` overloads
/// take a [`ConfiguredAspectError`].
// Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:40 ConfiguredAspectProducer.ResultSink
pub trait ConfiguredAspectSink {
    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:41 ConfiguredAspectProducer.ResultSink.acceptConfiguredAspectMergedTarget
    fn accept_configured_aspect_merged_target(
        &self,
        output_index: usize,
        merged_target: ConfiguredTargetAndData,
    );

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:43 ConfiguredAspectProducer.ResultSink.acceptConfiguredAspectError
    fn accept_configured_aspect_error(&self, error: ConfiguredAspectError);
}

/// Computes the `ConfiguredAspect`s of a prerequisite and merges them into it (Java
/// `ConfiguredAspectProducer`).
// Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:38 ConfiguredAspectProducer
pub struct ConfiguredAspectProducer<'a> {
    aspects: Rc<AspectCollection>,
    prerequisite: ConfiguredTargetAndData,
    transitive_state: &'a dyn TransitiveStateCell,
    sink: Rc<dyn ConfiguredAspectSink + 'a>,
    output_index: usize,
    aspect_values: RefCell<HashMap<AspectDescriptor, Arc<AspectValue>>>,
}

impl<'a> ConfiguredAspectProducer<'a> {
    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:60 ConfiguredAspectProducer.<init>
    pub fn new(
        aspects: Rc<AspectCollection>,
        prerequisite: ConfiguredTargetAndData,
        sink: Rc<dyn ConfiguredAspectSink + 'a>,
        output_index: usize,
        transitive_state: &'a dyn TransitiveStateCell,
    ) -> Box<dyn StateMachine<'a> + 'a> {
        let this = Rc::new(ConfiguredAspectProducer {
            aspects,
            prerequisite,
            transitive_state,
            sink,
            output_index,
            aspect_values: RefCell::new(HashMap::new()),
        });
        state(move |tasks| this.step(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:74 ConfiguredAspectProducer.step
    fn step(self: Rc<Self>, tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        for key in configured_aspect_keys(&self.aspects, &self.prerequisite) {
            let this = self.clone();
            tasks.look_up_typed_or_throw(
                key,
                // AspectCreationException.class
                catch_aspect_creation_exception,
                move |result| this.accept_value_or_exception(result),
            );
        }
        next(move |tasks| self.process_result(tasks))
    }

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:87 ConfiguredAspectProducer.acceptValueOrException
    fn accept_value_or_exception(&self, result: Result<Arc<AspectValue>, AspectCreationException>) {
        match result {
            Ok(value) => {
                self.aspect_values
                    .borrow_mut()
                    .insert(value.get_aspect().get_descriptor().clone(), value);
            }
            Err(error) => self
                .sink
                .accept_configured_aspect_error(ConfiguredAspectError::AspectCreation(error)),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/producers/ConfiguredAspectProducer.java:97 ConfiguredAspectProducer.processResult
    fn process_result(self: Rc<Self>, _tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        if self.aspect_values.borrow().len() < self.aspects.get_used_aspects().len() {
            return done(); // There was an error.
        }
        let result = process_result(
            &self.aspects,
            &self.prerequisite,
            &self.aspect_values.borrow(),
            &mut self.transitive_state.transitive_state(),
        );
        match result {
            Ok(merged) => self
                .sink
                .accept_configured_aspect_merged_target(self.output_index, merged),
            Err(e) => self
                .sink
                .accept_configured_aspect_error(ConfiguredAspectError::Merging(e)),
        }
        done()
    }
}

/// The body of `processResult` after the error check: merges the aspects' values into the
/// prerequisite.
fn process_result(
    aspects: &AspectCollection,
    prerequisite: &ConfiguredTargetAndData,
    aspect_values: &HashMap<AspectDescriptor, Arc<AspectValue>>,
    transitive_state: &mut TransitiveDependencyState,
) -> Result<ConfiguredTargetAndData, MergingException> {
    let used_aspects = aspects.get_used_aspects();
    let mut configured_aspects: Vec<ConfiguredAspect> = Vec::with_capacity(used_aspects.len());
    for dep_aspect in used_aspects {
        let value = aspect_values
            .get(dep_aspect.aspect())
            .expect("NullPointerException: aspect value");
        // PORT: Java skips `value == ConfiguredAspect.NonApplicableAspect.INSTANCE`, an identity
        // comparison of an `AspectValue` with the `NonApplicableAspect` singleton, which is never
        // true (an `AspectValue` wraps the configured aspect's providers and actions); no value
        // is skipped.
        configured_aspects.push(to_configured_aspect(value));
        if transitive_state.store_transitive_packages() {
            transitive_state.update_transitive_packages_of_aspect(
                &value.get_key_for_transitive_package_tracking(),
                &value
                    .get_transitive_packages()
                    .expect("NullPointerException: transitive packages"),
            );
        }
    }
    match MergedConfiguredTarget::of(
        prerequisite.get_configured_target().clone(),
        &configured_aspects,
    ) {
        // Java: ConfiguredTargetAndData.fromConfiguredTarget(maybeNew).
        Ok(merged) => Ok(ConfiguredTargetAndData::new(
            merged,
            prerequisite.get_target().clone(),
            prerequisite.get_configuration().cloned(),
            prerequisite.get_transition_keys().to_vec(),
        )),
        Err(e) => Err(e),
    }
}

/// An `AspectValue` as the `ConfiguredAspect` it is in Java (`AspectValue implements
/// ConfiguredAspect`).
pub fn to_configured_aspect(value: &Arc<AspectValue>) -> ConfiguredAspect {
    value.get_configured_object()
}
