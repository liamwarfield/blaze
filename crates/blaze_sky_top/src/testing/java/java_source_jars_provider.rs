//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java`:
//! the source jars of a Java target and of its transitive dependencies.

use std::sync::LazyLock;

use blaze_actions::Artifact;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use starlark::values::{Heap, Value};

use super::{
    JavaWrapError, depset_get_set_artifacts, field_cast_error, get_depset_value, get_value,
    sequence_cast_artifacts,
};

/// The collection of source jars from the transitive closure.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:49 JavaSourceJarsProvider
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavaSourceJarsProvider {
    transitive_source_jars: NestedSet<Artifact>,
    source_jars: Vec<Artifact>,
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:58 JavaSourceJarsProvider.EMPTY
pub static EMPTY: LazyLock<JavaSourceJarsProvider> = LazyLock::new(|| {
    JavaSourceJarsProvider::create(NestedSetBuilder::empty_set(Order::STABLE_ORDER), Vec::new())
});

impl JavaSourceJarsProvider {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:50 JavaSourceJarsProvider.transitiveSourceJars
    pub fn transitive_source_jars(&self) -> &NestedSet<Artifact> {
        &self.transitive_source_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:50 JavaSourceJarsProvider.sourceJars
    pub fn source_jars(&self) -> &[Artifact] {
        &self.source_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:61 JavaSourceJarsProvider.create
    pub fn create(
        transitive_source_jars: NestedSet<Artifact>,
        source_jars: impl IntoIterator<Item = Artifact>,
    ) -> JavaSourceJarsProvider {
        JavaSourceJarsProvider {
            transitive_source_jars,
            source_jars: source_jars.into_iter().collect(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:67 JavaSourceJarsProvider.builder
    pub fn builder() -> Builder {
        Builder {
            source_jars: Vec::new(),
            transitive_source_jars: NestedSetBuilder::stable_order(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:118 JavaSourceJarsProvider.fromStarlarkJavaInfo
    pub(super) fn from_starlark_java_info<'v>(
        java_info: Value<'v>,
        heap: Heap<'v>,
    ) -> Result<JavaSourceJarsProvider, JavaWrapError> {
        // Java: getValue(key, Depset.class) null is dereferenced by `.getSet`.
        let transitive = get_depset_value(java_info, "transitive_source_jars", heap)?
            .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        let transitive_source_jars = depset_get_set_artifacts(transitive)?;
        // Java: javaInfo.getValue("source_jars", StarlarkList.class); Starlark.classType of
        // StarlarkList is "list".
        let source_jars = match get_value(java_info, "source_jars", heap) {
            None => None,
            Some(v) if starlark::values::list::ListRef::from_value(v).is_none() => {
                return Err(field_cast_error("source_jars", v, "list"));
            }
            Some(v) => Some(v),
        };
        Ok(Self::create(
            transitive_source_jars,
            sequence_cast_artifacts(source_jars, "source_jars")?,
        ))
    }
}

/// Builder for {@link JavaSourceJarsProvider}.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:72 JavaSourceJarsProvider.Builder
pub struct Builder {
    /// Java: a `CompactHashSet` (insertion order, no duplicates).
    source_jars: Vec<Artifact>,
    transitive_source_jars: NestedSetBuilder<Artifact>,
}

impl Builder {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:80 JavaSourceJarsProvider.Builder.addSourceJar
    pub fn add_source_jar(&mut self, source_jar: Artifact) -> &mut Self {
        if !self.source_jars.contains(&source_jar) {
            self.source_jars.push(source_jar);
        }
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:87 JavaSourceJarsProvider.Builder.addAllSourceJars
    pub fn add_all_source_jars(
        &mut self,
        source_jars: impl IntoIterator<Item = Artifact>,
    ) -> &mut Self {
        for source_jar in source_jars {
            self.add_source_jar(source_jar);
        }
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:97 JavaSourceJarsProvider.Builder.addTransitiveSourceJar
    pub fn add_transitive_source_jar(&mut self, transitive_source_jar: Artifact) -> &mut Self {
        self.transitive_source_jars.add(transitive_source_jar);
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:107 JavaSourceJarsProvider.Builder.addAllTransitiveSourceJars
    pub fn add_all_transitive_source_jars(
        &mut self,
        transitive_source_jars: &NestedSet<Artifact>,
    ) -> &mut Self {
        self.transitive_source_jars
            .add_transitive(transitive_source_jars);
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:112 JavaSourceJarsProvider.Builder.build
    pub fn build(&self) -> JavaSourceJarsProvider {
        JavaSourceJarsProvider::create(
            self.transitive_source_jars.build(),
            self.source_jars.clone(),
        )
    }
}
