//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java`:
//! the javac options and classpaths a Java target was compiled with.

use blaze_actions::Artifact;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use starlark::values::{Heap, Value};

use super::{
    JavaWrapError, depset_cast_artifacts, depset_cast_strings, get_value, sequence_cast_artifacts,
};

/// A class that provides compilation information in Java rules, for perusal of aspects and
/// tools.
///
/// Java's `equals` override is commented out in the source, so the record's component-wise
/// equality applies; its `hashCode` (line 217) hashes the same components.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:46 JavaCompilationInfoProvider
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:217 JavaCompilationInfoProvider.hashCode
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavaCompilationInfoProvider {
    javac_opts: NestedSet<String>,
    runtime_classpath: Option<NestedSet<Artifact>>,
    compilation_classpath: Option<NestedSet<Artifact>>,
    boot_classpath: NestedSet<Artifact>,
}

impl JavaCompilationInfoProvider {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:47 JavaCompilationInfoProvider.getJavacOpts
    pub fn get_javac_opts(&self) -> &NestedSet<String> {
        &self.javac_opts
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:48 JavaCompilationInfoProvider.runtimeClasspath
    pub fn runtime_classpath(&self) -> Option<&NestedSet<Artifact>> {
        self.runtime_classpath.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:49 JavaCompilationInfoProvider.compilationClasspath
    pub fn compilation_classpath(&self) -> Option<&NestedSet<Artifact>> {
        self.compilation_classpath.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:50 JavaCompilationInfoProvider.bootClasspath
    pub fn boot_classpath(&self) -> &NestedSet<Artifact> {
        &self.boot_classpath
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:67 JavaCompilationInfoProvider.fromStarlarkJavaInfo
    pub(super) fn from_starlark_java_info<'v>(
        java_info: Value<'v>,
        heap: Heap<'v>,
    ) -> Result<Option<JavaCompilationInfoProvider>, JavaWrapError> {
        let value = get_value(java_info, "compilation_info", heap);
        Self::from_starlark_compilation_info(value, heap)
    }

    /// `value` `None` is Java `null`.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:85 JavaCompilationInfoProvider.fromStarlarkCompilationInfo
    pub fn from_starlark_compilation_info<'v>(
        value: Option<Value<'v>>,
        heap: Heap<'v>,
    ) -> Result<Option<JavaCompilationInfoProvider>, JavaWrapError> {
        let value = match value {
            None => return Ok(None),
            Some(v) if v.is_none() => return Ok(None),
            Some(v) => v,
        };
        // Java: `value instanceof JavaCompilationInfoProvider` (a native provider) cannot occur:
        // the test-side provider is never a Starlark value.
        if blaze_rules::java::provider_util::is_struct_impl(value) {
            let info = value;
            let mut builder = Builder::default();
            builder.set_javac_opts(depset_cast_strings(
                get_value(info, "javac_options", heap),
                "javac_options",
            )?);
            // Java: Sequence.noneableCast: None is an empty list.
            let boot_classpath = match get_value(info, "boot_classpath", heap) {
                Some(v) if v.is_none() => Vec::new(),
                x => sequence_cast_artifacts(x, "boot_classpath")?,
            };
            builder.set_boot_classpath(NestedSetBuilder::wrap(
                Order::NAIVE_LINK_ORDER,
                boot_classpath,
            ));
            if let Some(runtime_classpath) = get_value(info, "runtime_classpath", heap) {
                builder.set_runtime_classpath(Some(depset_noneable_cast_artifacts(
                    runtime_classpath,
                    "runtime_classpath",
                )?));
            }
            if let Some(compilation_classpath) = get_value(info, "compilation_classpath", heap) {
                builder.set_compilation_classpath(Some(depset_noneable_cast_artifacts(
                    compilation_classpath,
                    "compilation_classpath",
                )?));
            }
            return Ok(Some(builder.build()));
        }
        Err(JavaWrapError::RuleError(format!(
            "expected java_compilation_info, got: {}",
            value.get_type()
        )))
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:117 JavaCompilationInfoProvider.isImmutable
    pub fn is_immutable(&self) -> bool {
        true
    }

    /// `Depset.of(String.class, getJavacOpts())`: the set itself.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:159 JavaCompilationInfoProvider.getJavacOptsStarlark
    pub fn get_javac_opts_starlark(&self) -> &NestedSet<String> {
        &self.javac_opts
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:164 JavaCompilationInfoProvider.getJavacOptsList
    pub fn get_javac_opts_list(&self) -> Vec<String> {
        blaze_rules::java::java_helper::tokenize_java_options_nested_set(&self.javac_opts)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:170 JavaCompilationInfoProvider.getRuntimeClasspath
    pub fn get_runtime_classpath(&self) -> Option<&NestedSet<Artifact>> {
        self.runtime_classpath.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:176 JavaCompilationInfoProvider.getCompilationClasspath
    pub fn get_compilation_classpath(&self) -> Option<&NestedSet<Artifact>> {
        self.compilation_classpath.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:183 JavaCompilationInfoProvider.getBootClasspathList
    pub fn get_boot_classpath_list(&self) -> Vec<Artifact> {
        self.boot_classpath.to_list().to_vec()
    }
}

/// `Depset.noneableCast(x, Artifact.class, what)`: `None` is an empty stable-order set.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:275 Depset.noneableCast
fn depset_noneable_cast_artifacts(
    x: Value<'_>,
    what: &str,
) -> Result<NestedSet<Artifact>, JavaWrapError> {
    if x.is_none() {
        return Ok(NestedSetBuilder::empty_set(Order::STABLE_ORDER));
    }
    depset_cast_artifacts(Some(x), what)
}

/// Builder for {@link JavaCompilationInfoProvider}.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:122 JavaCompilationInfoProvider.Builder
pub struct Builder {
    javac_opts: NestedSet<String>,
    runtime_classpath: Option<NestedSet<Artifact>>,
    compilation_classpath: Option<NestedSet<Artifact>>,
    boot_classpath: NestedSet<Artifact>,
}

impl Default for Builder {
    fn default() -> Self {
        Builder {
            javac_opts: NestedSetBuilder::empty_set(Order::NAIVE_LINK_ORDER),
            runtime_classpath: None,
            compilation_classpath: None,
            boot_classpath: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
        }
    }
}

impl Builder {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:129 JavaCompilationInfoProvider.Builder.setJavacOpts
    pub fn set_javac_opts(&mut self, javac_opts: NestedSet<String>) -> &mut Self {
        self.javac_opts = javac_opts;
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:135 JavaCompilationInfoProvider.Builder.setRuntimeClasspath
    pub fn set_runtime_classpath(
        &mut self,
        runtime_classpath: Option<NestedSet<Artifact>>,
    ) -> &mut Self {
        self.runtime_classpath = runtime_classpath;
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:141 JavaCompilationInfoProvider.Builder.setCompilationClasspath
    pub fn set_compilation_classpath(
        &mut self,
        compilation_classpath: Option<NestedSet<Artifact>>,
    ) -> &mut Self {
        self.compilation_classpath = compilation_classpath;
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:147 JavaCompilationInfoProvider.Builder.setBootClasspath
    pub fn set_boot_classpath(&mut self, boot_classpath: NestedSet<Artifact>) -> &mut Self {
        self.boot_classpath = boot_classpath;
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationInfoProvider.java:152 JavaCompilationInfoProvider.Builder.build
    pub fn build(&self) -> JavaCompilationInfoProvider {
        JavaCompilationInfoProvider {
            javac_opts: self.javac_opts.clone(),
            runtime_classpath: self.runtime_classpath.clone(),
            compilation_classpath: self.compilation_classpath.clone(),
            boot_classpath: self.boot_classpath.clone(),
        }
    }
}
