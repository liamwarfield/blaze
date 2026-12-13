//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java`:
//! the `--add-exports` and `--add-opens` of a Java target and its dependencies.

use std::sync::LazyLock;

use blaze_analysis::rule::rule_context::RuleContext;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_packages::attribute::attribute_map::AttributeMap;
use blaze_packages::types::Type;
use blaze_packages::types::attr_value::AttrValue;
use starlark::values::{Heap, Value};

use super::{JavaWrapError, depset_get_set_strings, get_depset_value, get_value};

/// Provides information about {@code --add-exports} and {@code --add-opens} flags for Java
/// targets.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:46 JavaModuleFlagsProvider
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavaModuleFlagsProvider {
    add_exports: NestedSet<String>,
    add_opens: NestedSet<String>,
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:73 JavaModuleFlagsProvider.EMPTY
pub static EMPTY: LazyLock<JavaModuleFlagsProvider> = LazyLock::new(|| {
    JavaModuleFlagsProvider::create(
        NestedSetBuilder::empty_set(Order::STABLE_ORDER),
        NestedSetBuilder::empty_set(Order::STABLE_ORDER),
    )
});

impl JavaModuleFlagsProvider {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:46 JavaModuleFlagsProvider.addExports
    pub fn add_exports(&self) -> &NestedSet<String> {
        &self.add_exports
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:46 JavaModuleFlagsProvider.addOpens
    pub fn add_opens(&self) -> &NestedSet<String> {
        &self.add_opens
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:54 JavaModuleFlagsProvider.isImmutable
    pub fn is_immutable(&self) -> bool {
        true
    }

    /// `Depset.of(String.class, addExports())`: the set itself (module documentation).
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:59 JavaModuleFlagsProvider.getAddExports
    pub fn get_add_exports(&self) -> &NestedSet<String> {
        &self.add_exports
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:64 JavaModuleFlagsProvider.getAddOpens
    pub fn get_add_opens(&self) -> &NestedSet<String> {
        &self.add_opens
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:68 JavaModuleFlagsProvider.create
    pub fn create(add_exports: NestedSet<String>, add_opens: NestedSet<String>) -> Self {
        JavaModuleFlagsProvider {
            add_exports,
            add_opens,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:78 JavaModuleFlagsProvider.create
    pub fn create_with_transitive<'a>(
        add_exports: &[String],
        add_opens: &[String],
        transitive: impl IntoIterator<Item = &'a JavaModuleFlagsProvider>,
    ) -> JavaModuleFlagsProvider {
        let mut add_exports_builder = NestedSetBuilder::stable_order();
        let mut add_opens_builder = NestedSetBuilder::stable_order();
        add_exports_builder.add_all(add_exports.iter().cloned());
        add_opens_builder.add_all(add_opens.iter().cloned());
        for provider in transitive {
            add_exports_builder.add_transitive(provider.add_exports());
            add_opens_builder.add_transitive(provider.add_opens());
        }
        if add_exports_builder.is_empty() && add_opens_builder.is_empty() {
            return EMPTY.clone();
        }
        Self::create(add_exports_builder.build(), add_opens_builder.build())
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:95 JavaModuleFlagsProvider.create
    pub fn create_from_rule<'a>(
        rule_context: &RuleContext,
        transitive: impl IntoIterator<Item = &'a JavaModuleFlagsProvider>,
    ) -> JavaModuleFlagsProvider {
        let attributes = rule_context.attributes();
        let string_list = |name: &str| -> Vec<String> {
            match attributes.get_or_default(
                name,
                Type::StringList,
                Some(AttrValue::StringList(Vec::new())),
            ) {
                Some(AttrValue::StringList(l)) => l,
                other => panic!(
                    "java.lang.ClassCastException: attribute {name} is not a string list: {other:?}"
                ),
            }
        };
        Self::create_with_transitive(
            &string_list("add_exports"),
            &string_list("add_opens"),
            transitive,
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:104 JavaModuleFlagsProvider.toFlags
    pub fn to_flags_of(add_exports: &[String], add_opens: &[String]) -> Vec<String> {
        add_exports
            .iter()
            .map(|x| format!("--add-exports={x}=ALL-UNNAMED"))
            .chain(
                add_opens
                    .iter()
                    .map(|x| format!("--add-opens={x}=ALL-UNNAMED")),
            )
            .collect()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:111 JavaModuleFlagsProvider.toFlags
    pub fn to_flags(&self) -> Vec<String> {
        Self::to_flags_of(&self.add_exports.to_list(), &self.add_opens.to_list())
    }

    /// The provider of a rules_java `JavaInfo` struct's `module_flags_info`; `None` (Java
    /// `null`) when it is unset or `None`.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaModuleFlagsProvider.java:126 JavaModuleFlagsProvider.fromStarlarkJavaInfo
    pub(super) fn from_starlark_java_info<'v>(
        java_info: Value<'v>,
        heap: Heap<'v>,
    ) -> Result<Option<JavaModuleFlagsProvider>, JavaWrapError> {
        let value = get_value(java_info, "module_flags_info", heap);
        match value {
            None => Ok(None),
            Some(v) if v.is_none() => Ok(None),
            // Java: `value instanceof JavaModuleFlagsProvider` (a native provider) cannot occur:
            // the test-side provider is never a Starlark value.
            Some(v) if blaze_rules::java::provider_util::is_struct_impl(v) => {
                // Java: getValue(key, Depset.class) null is dereferenced by `.toList`.
                let add_exports = get_depset_value(v, "add_exports", heap)?
                    .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
                let add_exports = depset_to_list_strings(add_exports)?;
                let add_opens = get_depset_value(v, "add_opens", heap)?
                    .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
                let add_opens = depset_to_list_strings(add_opens)?;
                Ok(Some(Self::create_with_transitive(
                    &add_exports,
                    &add_opens,
                    std::iter::empty(),
                )))
            }
            Some(v) => Err(JavaWrapError::RuleError(format!(
                "expected JavaModuleFlagsInfo, got: {}",
                v.get_type()
            ))),
        }
    }
}

/// `depset.toList(String.class)`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:237 Depset.toList
fn depset_to_list_strings(v: Value<'_>) -> Result<Vec<String>, JavaWrapError> {
    Ok(depset_get_set_strings(v)?.to_list().to_vec())
}
