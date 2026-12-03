//! The loading-phase aspect helpers query needs: `Attribute.getAspects(rule)` and
//! `AspectDefinition.forEachLabelDepFromAllAttributesOfAspect` / `satisfies` / `getAttributes`,
//! over blaze_packages' `Aspect` and `AspectDefinition` (native aspects through their
//! `NativeAspectClass.getDefinition`, Starlark aspects through `StarlarkDefinedAspect
//! .getDefinition` with the rule's parameters, as `AspectsList.AspectDetails.getAspect`).

use blaze_cmdline::Label;
use blaze_packages::aspect::Aspect;
use blaze_packages::aspect::aspect_definition::AspectDefinition;
use blaze_packages::attribute::Attribute;
use blaze_packages::attribute::dependency_filter::DependencyFilter;
use blaze_packages::rule_class::AdvertisedProviderSet;
use blaze_packages::target::Rule;

/// Java `Attribute.getAspects(rule)`: the aspects attached to `attribute`, in order (a native
/// aspect whose parameters extractor returns null is left out).
// Java: com/google/devtools/build/lib/packages/Attribute.java:2380 Attribute.getAspects
pub fn get_aspects(attribute: &Attribute, rule: &Rule) -> Vec<Aspect> {
    attribute.get_aspects(rule)
}

/// Java `AspectDefinition.forEachLabelDepFromAllAttributesOfAspect(aspect, dependencyFilter,
/// consumer)`: the (attribute, label) dependencies of the aspect's definition attributes, in
/// visit order.
// Java: com/google/devtools/build/lib/packages/AspectDefinition.java:236 AspectDefinition.forEachLabelDepFromAllAttributesOfAspect
pub fn label_deps_from_all_attributes_of_aspect(
    aspect: &Aspect,
    dependency_filter: &DependencyFilter,
) -> Vec<(Attribute, Label)> {
    let mut result = Vec::new();
    AspectDefinition::for_each_label_dep_from_all_attributes_of_aspect(
        aspect,
        dependency_filter,
        &mut |attribute, label| result.push((attribute.clone(), label.clone())),
    );
    result
}

/// Java `aspect.getDefinition().getAttributes().isEmpty()`.
// Java: com/google/devtools/build/lib/packages/AspectDefinition.java:160 AspectDefinition.getAttributes
pub fn aspect_definition_attributes_is_empty(aspect: &Aspect) -> bool {
    aspect.get_definition().get_attributes().is_empty()
}

/// Java `AspectDefinition.satisfies(aspect, advertisedProviders)`.
// Java: com/google/devtools/build/lib/packages/AspectDefinition.java:216 AspectDefinition.satisfies
pub fn satisfies(aspect: &Aspect, advertised: &AdvertisedProviderSet) -> bool {
    AspectDefinition::satisfies(aspect, advertised)
}
