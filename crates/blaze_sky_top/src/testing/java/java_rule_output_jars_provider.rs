//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java`:
//! the jars a Java rule outputs.

use std::sync::LazyLock;

use blaze_actions::Artifact;
use blaze_rules::java::java_output::JavaOutput;
use starlark::values::{Heap, Value};

use super::{JavaWrapError, get_value, sequence_cast};

/// Provides information about jar files produced by a Java rule.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:43 JavaRuleOutputJarsProvider
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaRuleOutputJarsProvider {
    java_outputs: Vec<JavaOutput>,
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:55 JavaRuleOutputJarsProvider.EMPTY
pub static EMPTY: LazyLock<JavaRuleOutputJarsProvider> =
    LazyLock::new(|| JavaRuleOutputJarsProvider {
        java_outputs: Vec::new(),
    });

impl JavaRuleOutputJarsProvider {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:43 JavaRuleOutputJarsProvider.javaOutputs
    pub fn java_outputs(&self) -> &[JavaOutput] {
        &self.java_outputs
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:50 JavaRuleOutputJarsProvider.getJavaOutputs
    pub fn get_java_outputs(&self) -> &[JavaOutput] {
        &self.java_outputs
    }

    /// Immutable and Starlark-hashable.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:59 JavaRuleOutputJarsProvider.isImmutable
    pub fn is_immutable(&self) -> bool {
        true
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:64 JavaRuleOutputJarsProvider.getAllClassOutputJars
    pub fn get_all_class_output_jars(&self) -> Vec<Artifact> {
        self.java_outputs
            .iter()
            .map(|o| o.get_class_jar().clone())
            .collect()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:69 JavaRuleOutputJarsProvider.getAllSrcOutputJars
    pub fn get_all_src_output_jars(&self) -> Vec<Artifact> {
        self.java_outputs
            .iter()
            .flat_map(|o| o.get_source_jars_as_list())
            .collect()
    }

    /// The single jdeps of the outputs, or `None` when there is not exactly one.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:79 JavaRuleOutputJarsProvider.getJdeps
    pub fn get_jdeps(&self) -> Option<Artifact> {
        let jdeps: Vec<&Artifact> = self
            .java_outputs
            .iter()
            .filter_map(|o| o.get_jdeps())
            .collect();
        if jdeps.len() == 1 {
            Some(jdeps[0].clone())
        } else {
            None
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:91 JavaRuleOutputJarsProvider.getNativeHeaders
    pub fn get_native_headers(&self) -> Option<Artifact> {
        let native_headers: Vec<&Artifact> = self
            .java_outputs
            .iter()
            .filter_map(|o| o.get_native_headers_jar())
            .collect();
        if native_headers.len() == 1 {
            Some(native_headers[0].clone())
        } else {
            None
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:100 JavaRuleOutputJarsProvider.builder
    pub fn builder() -> Builder {
        Builder {
            java_outputs: Vec::new(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:139 JavaRuleOutputJarsProvider.fromStarlarkJavaInfo
    pub(super) fn from_starlark_java_info<'v>(
        java_info: Value<'v>,
        heap: Heap<'v>,
    ) -> Result<JavaRuleOutputJarsProvider, JavaWrapError> {
        match get_value(java_info, "outputs", heap) {
            None => {
                // Java: Sequence.cast(..., Objects.class, "java_outputs"): no Starlark value is a
                // java.util.Objects, so any element fails the cast; Starlark.classType of
                // Objects is its simple name.
                let outputs = sequence_cast(
                    get_value(java_info, "java_outputs", heap),
                    "Objects",
                    |_| false,
                    "java_outputs",
                )?;
                let mut builder = Self::builder();
                builder.add_java_outputs(JavaOutput::wrap_sequence(&outputs, heap)?);
                Ok(builder.build())
            }
            Some(outputs) => Self::from_starlark(outputs, heap),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:163 JavaRuleOutputJarsProvider.fromStarlark
    pub fn from_starlark<'v>(
        obj: Value<'v>,
        heap: Heap<'v>,
    ) -> Result<JavaRuleOutputJarsProvider, JavaWrapError> {
        if obj.is_none() {
            return Ok(EMPTY.clone());
        }
        // Java: `obj instanceof JavaRuleOutputJarsProvider` (a native provider) cannot occur: the
        // test-side provider is never a Starlark value.
        if blaze_rules::java::provider_util::is_struct_impl(obj) {
            let jars = sequence_cast(get_value(obj, "jars", heap), "Object", |_| true, "jars")?;
            let mut builder = Self::builder();
            builder.add_java_outputs(JavaOutput::wrap_sequence(&jars, heap)?);
            return Ok(builder.build());
        }
        Err(JavaWrapError::RuleError(format!(
            "expected JavaRuleOutputJarsProvider, got: {}",
            obj.get_type()
        )))
    }
}

/// Builder for {@link JavaRuleOutputJarsProvider}.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:105 JavaRuleOutputJarsProvider.Builder
pub struct Builder {
    /// Java: a `CompactHashSet` (insertion order, no duplicates).
    java_outputs: Vec<JavaOutput>,
}

impl Builder {
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:110 JavaRuleOutputJarsProvider.Builder.addJavaOutput
    pub fn add_java_output(&mut self, java_output: JavaOutput) -> &mut Self {
        if !self.java_outputs.contains(&java_output) {
            self.java_outputs.push(java_output);
        }
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:116 JavaRuleOutputJarsProvider.Builder.addJavaOutput
    pub fn add_java_outputs(
        &mut self,
        java_outputs: impl IntoIterator<Item = JavaOutput>,
    ) -> &mut Self {
        for java_output in java_outputs {
            self.add_java_output(java_output);
        }
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaRuleOutputJarsProvider.java:121 JavaRuleOutputJarsProvider.Builder.build
    pub fn build(&self) -> JavaRuleOutputJarsProvider {
        JavaRuleOutputJarsProvider {
            java_outputs: self.java_outputs.clone(),
        }
    }
}
