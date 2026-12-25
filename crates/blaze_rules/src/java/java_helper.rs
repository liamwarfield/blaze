//! `rules/java/JavaHelper.java`: utility methods for use by Java-related parts of Bazel.

// PORT: `private JavaHelper() {}` only prevents instantiation; the Rust module has no type.
// Java: com/google/devtools/build/lib/rules/java/JavaHelper.java:35 JavaHelper.<init>

use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

use blaze_actions::Artifact;
use blaze_analysis::rule::RuleContext;
use blaze_analysis::rule::config_util;
use blaze_analysis::rule::rule_error_consumer::RuleErrorConsumer;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_packages::attribute::AttributeMap;
use blaze_packages::types::{AttrValue, Type};
use blaze_vfs::PathFragment;
use parking_lot::Mutex;

use super::java_semantics::JavaSemantics;

/// Flattens a set of javacopts and tokenizes the contents.
///
/// Since javac allows passing the same option multiple times, and the right-most one wins,
/// multiple instances of the same option+value get de-duped by the NestedSet. So when combining
/// multiple NestedSets, we store them in reverse order, and reverse again after flattening. This
/// preserves the right-most occurrence in its correct position, thus achieving the correct
/// semantics.
// Java: com/google/devtools/build/lib/rules/java/JavaHelper.java:48 JavaHelper.tokenizeJavaOptions
pub fn tokenize_java_options_nested_set(in_opts: &NestedSet<String>) -> Vec<String> {
    let mut list: Vec<String> = in_opts.to_list().to_vec();
    list.reverse();
    tokenize_java_options(&list)
}

/// Javac options require special processing - People use them and expect the options to be
/// tokenized.
// Java: com/google/devtools/build/lib/rules/java/JavaHelper.java:56 JavaHelper.tokenizeJavaOptions
pub fn tokenize_java_options<S: AsRef<str>>(in_opts: &[S]) -> Vec<String> {
    // The body is in blaze_build_config, below this crate, where the Java configuration fragment
    // uses it too.
    blaze_build_config::fragments::java_configuration::tokenize_java_options(in_opts)
}

/// `opts`, or an equal list made before: nearly all targets are compiled with one of a few lists
/// of options, and three objects of each compile action keep them.
///
/// PORT: no Java counterpart (memory).
pub fn share_javac_opts(opts: Vec<String>) -> Arc<Vec<String>> {
    static SHARED: LazyLock<Mutex<HashSet<Arc<Vec<String>>>>> = LazyLock::new(Mutex::default);
    const MAX_SHARED: usize = 256;
    let mut shared = SHARED.lock();
    if let Some(found) = shared.get(&opts) {
        return found.clone();
    }
    if shared.len() >= MAX_SHARED {
        shared.clear();
    }
    let opts = Arc::new(opts);
    shared.insert(opts.clone());
    opts
}

/// De-tokenizes a collection of `javac` options into a NestedSet.
///
/// Each option is shell-escaped to get back the original option as-is when we tokenize the
/// depset. Returns a NestedSet of the supplied options concatenated into a single string
/// separated by ' '.
// Java: com/google/devtools/build/lib/rules/java/JavaHelper.java:88 JavaHelper.detokenizeJavaOptions
pub fn detokenize_java_options(javac_opts: &[String]) -> NestedSet<String> {
    // The body is in blaze_build_config, below this crate, where the Java configuration fragment
    // uses it too. It gives the set's elements: none, or the one joined string.
    NestedSetBuilder::wrap(
        Order::NAIVE_LINK_ORDER,
        blaze_build_config::fragments::java_configuration::detokenize_java_options(javac_opts),
    )
}

// Java: com/google/devtools/build/lib/rules/java/JavaHelper.java:97 JavaHelper.getJavaResourcePath
pub fn get_java_resource_path(
    semantics: &dyn JavaSemantics,
    rule_context: &RuleContext,
    resource: &Artifact,
) -> PathFragment {
    let sibling_repository_layout =
        config_util::is_sibling_repository_layout(rule_context.get_configuration());
    let mut resource_path = resource.get_output_dir_relative_path(sibling_repository_layout);
    let repo_exec_path = rule_context
        .get_label()
        .get_repository()
        .get_exec_path(sibling_repository_layout);
    if !repo_exec_path.is_empty() && resource_path.starts_with(&repo_exec_path) {
        resource_path = resource_path.relative_to(&repo_exec_path);
    }

    let attributes = rule_context.attributes();
    if !attributes.has_typed("resource_strip_prefix", Type::String)
        || !attributes.is_attribute_value_explicitly_specified("resource_strip_prefix")
    {
        return semantics.get_default_java_resource_path(&resource_path);
    }

    // Java has no cast here: `has_typed` above checked the type, and a string attribute's values
    // are `AttrValue::String` (`Type::String`'s conversion and default, blaze_packages
    // types/type_.rs).
    let prefix = match attributes.get("resource_strip_prefix", Type::String) {
        Some(AttrValue::String(s)) => PathFragment::create(&s),
        other => unreachable!("resource_strip_prefix is not a string: {other:?}"),
    };

    if !resource_path.starts_with(&prefix) {
        rule_context.attribute_error(
            "resource_strip_prefix",
            &format!(
                "Resource file '{}' is not under the specified prefix to strip",
                resource_path
            ),
        );
        return resource_path;
    }

    resource_path.relative_to(&prefix)
}

#[cfg(test)]
mod tests {
    //! Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaUtilTest.java
    use super::*;

    // Java: JavaUtilTest.testDetokenization
    #[test]
    fn test_detokenization() {
        let options: Vec<String> = [
            "-source",
            "8",
            "-target",
            "8",
            "-Xmx1G",
            "--arg=val",
            "-XepExcludedPaths:.*/\\\\$$?\\\\$$?AutoValue(Gson)?_.*\\.java",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        let detokenized = detokenize_java_options(&options);
        let retokenized = tokenize_java_options_nested_set(&detokenized);

        assert_eq!(
            detokenized.to_list().to_vec(),
            vec![
                "-source 8 -target 8 -Xmx1G '--arg=val'".to_owned()
                    + " '-XepExcludedPaths:.*/\\\\$$?\\\\$$?AutoValue(Gson)?_.*\\.java'"
            ]
        );
        assert_eq!(retokenized, options);
    }
}
