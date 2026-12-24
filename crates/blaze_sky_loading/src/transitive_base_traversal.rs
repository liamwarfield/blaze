//! The members of `TransitiveBaseTraversalFunction` that TRANSITIVE_TARGET
//! ([`crate::transitive_target`]) and TRANSITIVE_TRAVERSAL ([`crate::transitive_traversal`])
//! share: one copy each, generic over the subclass's `getKey` and its abstract
//! `getAdvertisedProviderSet`.
//!
//! Java: com/google/devtools/build/lib/skyframe/TransitiveBaseTraversalFunction.java.

use std::hash::Hash;

use blaze_cmdline::Label;
use blaze_packages::aspect::Aspect;
use blaze_packages::aspect::aspect_definition::AspectDefinition;
use blaze_packages::attribute::Attribute;
use blaze_packages::attribute::dependency_filter::DependencyFilter;
use blaze_packages::exceptions::{NoSuchPackageException, NoSuchTargetException};
use blaze_packages::rule_class::advertised_provider_set::AdvertisedProviderSet;
use blaze_packages::target::{Target, label_visitation_utils};
use blaze_skyframe::{Environment, Interrupted, Key, SkyframeLookupResult};
use indexmap::IndexSet;

use crate::transitive_target::TargetAndErrorIfAny;

/// The subclass's `getAdvertisedProviderSet(toLabel, toVal, env)`: the providers the dep
/// `toLabel` advertises, from its value (`None` when it is missing) or from what it requests
/// through `env`; `None` for no answer.
pub(crate) type GetAdvertisedProviderSet<'a, V> = dyn FnMut(
        &Label,
        Option<&V>,
        &mut Environment<'_>,
    ) -> Result<Option<AdvertisedProviderSet>, Interrupted>
    + 'a;

/// The keys of the label deps of the target's attributes (visibility included, other nodep
/// attributes not), each once, in visit order.
// Java: com/google/devtools/build/lib/skyframe/TransitiveBaseTraversalFunction.java:139 TransitiveBaseTraversalFunction.getLabelDepKeys
pub(crate) fn get_label_dep_keys<K: Hash + Eq>(
    target_and_error_if_any: &TargetAndErrorIfAny,
    get_key: impl Fn(Label) -> K,
) -> Vec<K> {
    let mut deps: IndexSet<K> = IndexSet::new();
    label_visitation_utils::visit_target(
        &target_and_error_if_any.target,
        &DependencyFilter::no_nodep_attributes_except_visibility(),
        &mut |_from_target, _attribute, to_label| {
            deps.insert(get_key(to_label.clone()));
        },
    );
    deps.into_iter().collect()
}

/// The keys of the aspect-related dependencies of `target`: for each attribute, the label deps of
/// the attributes of each of its aspects that one of the attribute's deps satisfies. May request
/// more through `env` (the subclass's `getAdvertisedProviderSet`).
// Java: com/google/devtools/build/lib/skyframe/TransitiveBaseTraversalFunction.java:169 TransitiveBaseTraversalFunction.getStrictLabelAspectKeys
pub(crate) fn get_strict_label_aspect_keys<K: Key + Clone>(
    target: &Target,
    dep_map: &SkyframeLookupResult,
    env: &mut Environment<'_>,
    get_key: &dyn Fn(Label) -> K,
    get_advertised_provider_set: &mut GetAdvertisedProviderSet<'_, K::Value>,
) -> Result<Vec<K>, Interrupted> {
    let Some(rule) = target.as_rule() else {
        // Aspects can be declared only for Rules.
        return Ok(Vec::new());
    };
    if !rule.has_aspects() {
        return Ok(Vec::new());
    }
    let mut dep_keys: Vec<K> = Vec::new();
    // Java's Multimap<Attribute, Label>: the labels of each attribute, attributes in first-seen
    // order (PORT: java-hash-order, Java's is a HashMultimap; the keys requested are the same).
    let transitions = rule.get_transitions(&DependencyFilter::no_nodep_attributes());
    let mut attributes: Vec<&Attribute> = Vec::new();
    for (attribute, _) in &transitions {
        if !attributes
            .iter()
            .any(|a| a.get_name() == attribute.get_name())
        {
            attributes.push(attribute);
        }
    }
    for attribute in attributes {
        let labels: Vec<&Label> = transitions
            .iter()
            .filter(|(a, _)| a.get_name() == attribute.get_name())
            .map(|(_, l)| l)
            .collect();
        for aspect in attribute.get_aspects(rule) {
            if has_dep_that_satisfies(
                &aspect,
                &labels,
                dep_map,
                env,
                get_key,
                get_advertised_provider_set,
            )? {
                AspectDefinition::for_each_label_dep_from_all_attributes_of_aspect(
                    &aspect,
                    &DependencyFilter::all_deps(),
                    &mut |_aspect_attribute, aspect_label| {
                        dep_keys.push(get_key(aspect_label.clone()));
                    },
                );
            }
        }
    }
    Ok(dep_keys)
}

// Java: com/google/devtools/build/lib/skyframe/TransitiveBaseTraversalFunction.java:200 TransitiveBaseTraversalFunction.hasDepThatSatisfies
fn has_dep_that_satisfies<K: Key + Clone>(
    aspect: &Aspect,
    dep_labels: &[&Label],
    full_dep_map: &SkyframeLookupResult,
    env: &mut Environment<'_>,
    get_key: &dyn Fn(Label) -> K,
    get_advertised_provider_set: &mut GetAdvertisedProviderSet<'_, K::Value>,
) -> Result<bool, Interrupted> {
    for dep_label in dep_labels {
        let to_val = match full_dep_map.get_or_throw_with(&get_key((*dep_label).clone()), |e| {
            (e.downcast_ref::<NoSuchPackageException>().is_some()
                || e.downcast_ref::<NoSuchTargetException>().is_some())
            .then_some(())
        }) {
            Err(()) => continue,
            Ok(v) => v,
        };
        if let Some(advertised_provider_set) =
            get_advertised_provider_set(dep_label, to_val.as_deref(), env)?
            && AspectDefinition::satisfies(aspect, &advertised_provider_set)
        {
            return Ok(true);
        }
    }
    Ok(false)
}
