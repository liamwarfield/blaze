//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java`: the
//! annotation processing outputs of a Java target.
//!
//! PORT: Java's `JavaGenJarsProvider` is an interface with one implementation,
//! `NativeJavaGenJarsProvider`; here the struct is that implementation and carries the
//! interface's members.

use std::sync::LazyLock;

use blaze_actions::Artifact;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use starlark::values::{Heap, Value};

use super::java_info::null_if_none_artifact;
use super::{
    JavaWrapError, depset_cast_artifacts, get_bool_value, get_value, sequence_cast_strings,
};

/// The collection of gen jars from the transitive closure.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:93 JavaGenJarsProvider.NativeJavaGenJarsProvider
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavaGenJarsProvider {
    uses_annotation_processing: bool,
    gen_class_jar: Option<Artifact>,
    gen_source_jar: Option<Artifact>,
    processor_classpath: NestedSet<Artifact>,
    processor_classnames: NestedSet<String>,
    transitive_gen_class_jars: NestedSet<Artifact>,
    transitive_gen_source_jars: NestedSet<Artifact>,
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:42 JavaGenJarsProvider.EMPTY
pub static EMPTY: LazyLock<JavaGenJarsProvider> = LazyLock::new(|| JavaGenJarsProvider {
    uses_annotation_processing: false,
    gen_class_jar: None,
    gen_source_jar: None,
    processor_classpath: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
    processor_classnames: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
    transitive_gen_class_jars: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
    transitive_gen_source_jars: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
});

impl JavaGenJarsProvider {
    /// The provider of a rules_java `annotation_processing` value; `obj` `None` is Java `null`.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:52 JavaGenJarsProvider.from
    pub fn from<'v>(
        obj: Option<Value<'v>>,
        heap: Heap<'v>,
    ) -> Result<JavaGenJarsProvider, JavaWrapError> {
        let obj = match obj {
            None => return Ok(EMPTY.clone()),
            Some(o) if o.is_none() => return Ok(EMPTY.clone()),
            Some(o) => o,
        };
        // Java: `obj instanceof JavaGenJarsProvider` (a native provider) cannot occur: the
        // test-side provider is never a Starlark value.
        if blaze_rules::java::provider_util::is_struct_impl(obj) {
            // Java: the record's `boolean` component unboxes a null `Boolean`.
            let enabled = get_bool_value(obj, "enabled", heap)?
                .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
            let gen_class_jar = null_if_none_artifact(get_value(obj, "class_jar", heap));
            let gen_source_jar = null_if_none_artifact(get_value(obj, "source_jar", heap));
            let processor_classpath = depset_cast_artifacts(
                get_value(obj, "processor_classpath", heap),
                "processor_classpath",
            )?;
            let processor_classnames = NestedSetBuilder::wrap(
                Order::NAIVE_LINK_ORDER,
                sequence_cast_strings(
                    get_value(obj, "processor_classnames", heap),
                    "processor_classnames",
                )?,
            );
            let transitive_gen_class_jars = depset_cast_artifacts(
                get_value(obj, "transitive_class_jars", heap),
                "transitive_class_jars",
            )?;
            let transitive_gen_source_jars = depset_cast_artifacts(
                get_value(obj, "transitive_source_jars", heap),
                "transitive_source_jars",
            )?;
            return Ok(JavaGenJarsProvider {
                uses_annotation_processing: enabled,
                gen_class_jar,
                gen_source_jar,
                processor_classpath,
                processor_classnames,
                transitive_gen_class_jars,
                transitive_gen_source_jars,
            });
        }
        Err(JavaWrapError::Eval(format!(
            "wanted JavaGenJarsProvider, got {}",
            obj.get_type()
        )))
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:76 JavaGenJarsProvider.isEmpty
    pub fn is_empty(&self) -> bool {
        !self.uses_annotation_processing()
            && self.get_gen_class_jar().is_none()
            && self.get_gen_source_jar().is_none()
            && self.get_transitive_gen_class_jars().is_empty()
            && self.get_transitive_gen_source_jars().is_empty()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:94 JavaGenJarsProvider.NativeJavaGenJarsProvider.usesAnnotationProcessing
    pub fn uses_annotation_processing(&self) -> bool {
        self.uses_annotation_processing
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:95 JavaGenJarsProvider.NativeJavaGenJarsProvider.getGenClassJar
    pub fn get_gen_class_jar(&self) -> Option<&Artifact> {
        self.gen_class_jar.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:96 JavaGenJarsProvider.NativeJavaGenJarsProvider.getGenSourceJar
    pub fn get_gen_source_jar(&self) -> Option<&Artifact> {
        self.gen_source_jar.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:88 JavaGenJarsProvider.getProcessorClasspath
    pub fn get_processor_classpath(&self) -> &NestedSet<Artifact> {
        &self.processor_classpath
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:98 JavaGenJarsProvider.NativeJavaGenJarsProvider.getProcessorClassnames
    pub fn get_processor_classnames(&self) -> &NestedSet<String> {
        &self.processor_classnames
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:84 JavaGenJarsProvider.getTransitiveGenClassJars
    pub fn get_transitive_gen_class_jars(&self) -> &NestedSet<Artifact> {
        &self.transitive_gen_class_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:86 JavaGenJarsProvider.getTransitiveGenSourceJars
    pub fn get_transitive_gen_source_jars(&self) -> &NestedSet<Artifact> {
        &self.transitive_gen_source_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:110 JavaGenJarsProvider.NativeJavaGenJarsProvider.isImmutable
    pub fn is_immutable(&self) -> bool {
        true
    }

    /// `Depset.of(Artifact.class, getTransitiveGenClassJars())`: the set itself.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:115 JavaGenJarsProvider.NativeJavaGenJarsProvider.getTransitiveGenClassJarsForStarlark
    pub fn get_transitive_gen_class_jars_for_starlark(&self) -> &NestedSet<Artifact> {
        &self.transitive_gen_class_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:120 JavaGenJarsProvider.NativeJavaGenJarsProvider.getTransitiveGenSourceJarsForStarlark
    pub fn get_transitive_gen_source_jars_for_starlark(&self) -> &NestedSet<Artifact> {
        &self.transitive_gen_source_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:125 JavaGenJarsProvider.NativeJavaGenJarsProvider.getProcessorClasspathForStarlark
    pub fn get_processor_classpath_for_starlark(&self) -> &NestedSet<Artifact> {
        &self.processor_classpath
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaGenJarsProvider.java:130 JavaGenJarsProvider.NativeJavaGenJarsProvider.getProcessorClassNamesList
    pub fn get_processor_class_names_list(&self) -> Vec<String> {
        self.processor_classnames.to_list().to_vec()
    }
}
