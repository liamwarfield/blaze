//! Port of `analysis/util/ScratchAttributeWriter.java` (src/test/java): writes one scratch
//! target of a given rule, with its attributes, as the whole BUILD file of its package, and
//! returns the configured target.
//!
//! For example,
//!
//! ```text
//! ScratchAttributeWriter::from_label_string("", "cc_library", "//x:x")
//!     .set_list("srcs", &["a.cc", "b.cc"])
//!     .set_list("hdrs", &["hdr.h"])
//!     .write(&mut t);
//! ```
//!
//! writes `x/BUILD` holding `cc_library(name='x',srcs=['a.cc','b.cc',],hdrs=['hdr.h',],)` after
//! an empty preamble line.
//!
//! PORT: Java's writer keeps its `BuildViewTestCase`; here the methods that use the test case
//! take it as an argument, so the writer does not borrow it while attributes are added.

// PORT: skipped, never constructed at the pin (a private class with no `new`): ScratchAttributeWriter.IntegerAttribute

use std::sync::Arc;

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_cmdline::Label;

use crate::testing::BuildViewTestCase;

/// A writer for a scratch build target and its source files.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:50 ScratchAttributeWriter
pub struct ScratchAttributeWriter {
    /// The name of the package.
    package_name: String,
    /// The name of the target.
    target_name: String,
    /// The BUILD file text so far: the preamble, the rule call and its attributes.
    build_string: String,
}

impl ScratchAttributeWriter {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:124 ScratchAttributeWriter.<init>
    fn new(
        build_file_preamble: &str,
        rule_name: &str,
        package_name: &str,
        target_name: &str,
    ) -> ScratchAttributeWriter {
        let mut build_string = String::new();
        build_string.push_str(build_file_preamble);
        build_string.push('\n');
        build_string.push_str(&format!("{rule_name}("));
        build_string.push_str(&format!("name='{target_name}',"));
        ScratchAttributeWriter {
            package_name: package_name.to_owned(),
            target_name: target_name.to_owned(),
            build_string,
        }
    }

    /// A writer for `label`, of rule `rule_name`, with no preamble.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:146 ScratchAttributeWriter.fromLabel
    pub fn from_label(rule_name: &str, label: &Label) -> ScratchAttributeWriter {
        ScratchAttributeWriter::new("", rule_name, label.get_package_name(), label.get_name())
    }

    /// A writer for the label `label_string`, of rule `rule_name`, whose BUILD file starts with
    /// `build_file_preamble` (for example the `load` of the rule).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:156 ScratchAttributeWriter.fromLabelString
    pub fn from_label_string(
        build_file_preamble: &str,
        rule_name: &str,
        label_string: &str,
    ) -> ScratchAttributeWriter {
        let label = Label::parse_canonical_unchecked(label_string);
        ScratchAttributeWriter::new(
            build_file_preamble,
            rule_name,
            label.get_package_name(),
            label.get_name(),
        )
    }

    /// The overload without a preamble.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:167 ScratchAttributeWriter.fromLabelString
    pub fn from_label_string_without_preamble(
        rule_name: &str,
        label_string: &str,
    ) -> ScratchAttributeWriter {
        ScratchAttributeWriter::from_label(
            rule_name,
            &Label::parse_canonical_unchecked(label_string),
        )
    }

    /// Writes the target to the test case's scratch file system and returns it in `config`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:176 ScratchAttributeWriter.write
    pub fn write_in(
        mut self,
        test_case: &mut BuildViewTestCase,
        config: Option<&Arc<BuildConfigurationValue>>,
    ) -> Option<ConfiguredTarget> {
        self.build_string.push(')');

        test_case.scratch.file(
            &format!("{}/BUILD", self.package_name),
            &[self.build_string.as_str()],
        );
        test_case.get_configured_target_in(
            &format!("//{}:{}", self.package_name, self.target_name),
            config,
        )
    }

    /// Writes the target and returns it in the target configuration.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:189 ScratchAttributeWriter.write
    pub fn write(self, test_case: &mut BuildViewTestCase) -> Option<ConfiguredTarget> {
        let config = test_case.get_target_configuration();
        self.write_in(test_case, Some(&config))
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:193 ScratchAttributeWriter.createSource
    fn create_source(&self, test_case: &BuildViewTestCase, source: &str) {
        test_case
            .scratch
            .file(&format!("{}/{}", self.package_name, source), &[]);
    }

    /// Sets a string attribute; `value` is written as is (Java `StringAttribute`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:199 ScratchAttributeWriter.set
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:67 ScratchAttributeWriter.StringAttribute.appendLine
    pub fn set(mut self, name: &str, value: &str) -> ScratchAttributeWriter {
        self.build_string.push_str(&format!("{name}={value},"));
        self
    }

    /// Sets a list attribute, each element quoted (Java `StringListAttribute`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:206 ScratchAttributeWriter.setList
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:95 ScratchAttributeWriter.StringListAttribute.appendLine
    pub fn set_list(mut self, name: &str, value: &[&str]) -> ScratchAttributeWriter {
        self.build_string.push_str(&format!("{name}=["));
        for v in value {
            self.build_string.push_str(&format!("'{v}',"));
        }
        self.build_string.push_str("],");
        self
    }

    /// Sets a list attribute and writes an empty file of each name in the package.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ScratchAttributeWriter.java:223 ScratchAttributeWriter.setAndCreateFiles
    pub fn set_and_create_files(
        self,
        test_case: &BuildViewTestCase,
        name: &str,
        value: &[&str],
    ) -> ScratchAttributeWriter {
        for source in value {
            self.create_source(test_case, source);
        }
        self.set_list(name, value)
    }
}
