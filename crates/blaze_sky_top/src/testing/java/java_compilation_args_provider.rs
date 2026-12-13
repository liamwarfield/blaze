//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java`:
//! the jars a library contributes to its dependents' compilation and runtime classpaths.

use std::sync::LazyLock;

use blaze_actions::Artifact;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use starlark::values::{Heap, Value};

use super::{JavaWrapError, depset_get_set_artifacts, get_bool_value, get_depset_value};

/// A collection of recursively collected Java build information.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:57 JavaCompilationArgsProvider
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavaCompilationArgsProvider {
    runtime_jars: NestedSet<Artifact>,
    direct_compile_time_jars: NestedSet<Artifact>,
    transitive_compile_time_jars: NestedSet<Artifact>,
    direct_full_compile_time_jars: NestedSet<Artifact>,
    transitive_full_compile_time_jars: NestedSet<Artifact>,
    compile_time_java_dependency_artifacts: NestedSet<Artifact>,
    direct_header_compilation_jars: NestedSet<Artifact>,
}

/// An empty provider: seven empty naive-link-order sets.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:77 JavaCompilationArgsProvider.EMPTY
pub static EMPTY: LazyLock<JavaCompilationArgsProvider> = LazyLock::new(|| {
    let empty = || NestedSetBuilder::create(Order::NAIVE_LINK_ORDER, std::iter::empty());
    JavaCompilationArgsProvider::create(
        empty(),
        empty(),
        empty(),
        empty(),
        empty(),
        empty(),
        empty(),
    )
});

impl JavaCompilationArgsProvider {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:87 JavaCompilationArgsProvider.create
    fn create(
        runtime_jars: NestedSet<Artifact>,
        direct_compile_time_jars: NestedSet<Artifact>,
        transitive_compile_time_jars: NestedSet<Artifact>,
        direct_full_compile_time_jars: NestedSet<Artifact>,
        transitive_full_compile_time_jars: NestedSet<Artifact>,
        compile_time_java_dependency_artifacts: NestedSet<Artifact>,
        direct_header_compilation_jars: NestedSet<Artifact>,
    ) -> JavaCompilationArgsProvider {
        JavaCompilationArgsProvider {
            runtime_jars,
            direct_compile_time_jars,
            transitive_compile_time_jars,
            direct_full_compile_time_jars,
            transitive_full_compile_time_jars,
            compile_time_java_dependency_artifacts,
            direct_header_compilation_jars,
        }
    }

    /// The provider of a rules_java `JavaInfo` struct; `None` (Java `null`) for a binary's.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:116 JavaCompilationArgsProvider.fromStarlarkJavaInfo
    pub(super) fn from_starlark_java_info<'v>(
        java_info: Value<'v>,
        heap: Heap<'v>,
    ) -> Result<Option<JavaCompilationArgsProvider>, JavaWrapError> {
        let is_binary = get_bool_value(java_info, "_is_binary", heap)?;
        if is_binary == Some(true) {
            return Ok(None);
        }
        let get_depset = |name: &str| get_depset(java_info, name, heap);
        Ok(Some(Self::create(
            /* runtime_jars= */ get_depset("transitive_runtime_jars")?,
            /* direct_compile_time_jars= */ get_depset("compile_jars")?,
            /* transitive_compile_time_jars= */ get_depset("transitive_compile_time_jars")?,
            /* direct_full_compile_time_jars= */ get_depset("full_compile_jars")?,
            /* transitive_full_compile_time_jars= */
            get_depset("_transitive_full_compile_time_jars")?,
            /* compile_time_java_dependency_artifacts= */
            get_depset("_compile_time_java_dependencies")?,
            /* direct_header_compilation_jars= */
            get_depset("header_compilation_direct_deps")?,
        )))
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:58 JavaCompilationArgsProvider.runtimeJars
    pub fn runtime_jars(&self) -> &NestedSet<Artifact> {
        &self.runtime_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:59 JavaCompilationArgsProvider.directCompileTimeJars
    pub fn direct_compile_time_jars(&self) -> &NestedSet<Artifact> {
        &self.direct_compile_time_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:60 JavaCompilationArgsProvider.transitiveCompileTimeJars
    pub fn transitive_compile_time_jars(&self) -> &NestedSet<Artifact> {
        &self.transitive_compile_time_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:61 JavaCompilationArgsProvider.directFullCompileTimeJars
    pub fn direct_full_compile_time_jars(&self) -> &NestedSet<Artifact> {
        &self.direct_full_compile_time_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:62 JavaCompilationArgsProvider.transitiveFullCompileTimeJars
    pub fn transitive_full_compile_time_jars(&self) -> &NestedSet<Artifact> {
        &self.transitive_full_compile_time_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:63 JavaCompilationArgsProvider.compileTimeJavaDependencyArtifacts
    pub fn compile_time_java_dependency_artifacts(&self) -> &NestedSet<Artifact> {
        &self.compile_time_java_dependency_artifacts
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:64 JavaCompilationArgsProvider.directHeaderCompilationJars
    pub fn direct_header_compilation_jars(&self) -> &NestedSet<Artifact> {
        &self.direct_header_compilation_jars
    }
}

/// `javaInfo.getValue(name, Depset.class).getSet(Artifact.class)`; an unset field is Java
/// `null`, dereferenced.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:134 JavaCompilationArgsProvider.getDepset
fn get_depset<'v>(
    java_info: Value<'v>,
    name: &str,
    heap: Heap<'v>,
) -> Result<NestedSet<Artifact>, JavaWrapError> {
    let depset = get_depset_value(java_info, name, heap)?
        .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
    depset_get_set_artifacts(depset)
}
