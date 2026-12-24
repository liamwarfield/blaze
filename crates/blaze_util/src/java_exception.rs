//! The Java class of an exception that a panic of the port names in the house form.
//!
//! PORT: a panic that stands for a Java exception is written `<SimpleName>: <message>` (the
//! house form; `<SimpleName>` alone for an exception without a message). Java prints such an
//! exception as `Throwable.toString()`: the qualified class name, then `": "` and the message
//! when the message is not null. This module holds the one table from the simple names the
//! panics use to their qualified names, and rebuilds that text. An unknown name gives `None`,
//! never a guessed package.
//!
//! Every qualified name below was resolved with the oracle's embedded JDK and the pin's Guava,
//! and each is an unchecked throwable: `scripts/java-exception-probe` (output:
//! ~/.cache/blaze/work/sweep-2/probe-java-exception/output.txt). The probe also shows the three
//! forms of `toString()`: no message gives the class alone, the empty message gives the class
//! and `": "`, any other message the class, `": "` and the message.
//!
//! `UnknownFormatConversionException` builds its own message from the conversion
//! (`Conversion = '<c>'`), so a house-form panic of it must already hold that text as its
//! message. Its one house-form site is blaze_packages implicit_outputs_function.rs
//! (`format_with_args`).

/// `(simple name, qualified name)` of each exception class a house-form panic may name.
const CLASSES: &[(&str, &str)] = &[
    ("NullPointerException", "java.lang.NullPointerException"),
    ("IllegalStateException", "java.lang.IllegalStateException"),
    (
        "IllegalArgumentException",
        "java.lang.IllegalArgumentException",
    ),
    ("ClassCastException", "java.lang.ClassCastException"),
    (
        "UnsupportedOperationException",
        "java.lang.UnsupportedOperationException",
    ),
    (
        "IndexOutOfBoundsException",
        "java.lang.IndexOutOfBoundsException",
    ),
    ("NumberFormatException", "java.lang.NumberFormatException"),
    ("ArithmeticException", "java.lang.ArithmeticException"),
    ("RuntimeException", "java.lang.RuntimeException"),
    ("AssertionError", "java.lang.AssertionError"),
    ("OutOfMemoryError", "java.lang.OutOfMemoryError"),
    (
        "StringIndexOutOfBoundsException",
        "java.lang.StringIndexOutOfBoundsException",
    ),
    // Imported at the pin by actions/ResourceSet.java.
    ("NoSuchElementException", "java.util.NoSuchElementException"),
    // Imported at the pin by collect/compacthashset/CompactHashSet.java.
    (
        "ConcurrentModificationException",
        "java.util.ConcurrentModificationException",
    ),
    // Not imported under src/main/java at the pin; the package is the probe's.
    (
        "UnknownFormatConversionException",
        "java.util.UnknownFormatConversionException",
    ),
    // Imported at the pin by bazel/repository/downloader/UrlRewriterConfig.java.
    (
        "PatternSyntaxException",
        "java.util.regex.PatternSyntaxException",
    ),
    // Imported at the pin by analysis/starlark/FunctionTransitionUtil.java.
    ("VerifyException", "com.google.common.base.VerifyException"),
];

/// The qualified class name (`Class.getName()`) of the exception whose simple name is `simple`;
/// `None` for a name the table does not hold.
pub fn qualified_class(simple: &str) -> Option<&'static str> {
    CLASSES
        .iter()
        .find(|(name, _)| *name == simple)
        .map(|(_, qualified)| *qualified)
}

/// `Throwable.toString()` of the exception a house-form panic message stands for:
/// - `"<Simple>"` (no `": "`): the qualified class alone (an exception without a message);
/// - `"<Simple>: <rest>"` (split at the first `": "`): the qualified class, `": "` and `rest` as
///   it is, also when `rest` is empty (Java's text of the empty message);
/// - anything else (an unknown simple name, a qualified name, no class prefix): `None`.
pub fn throwable_to_string(house_message: &str) -> Option<String> {
    match house_message.split_once(": ") {
        Some((simple, rest)) => qualified_class(simple).map(|q| format!("{q}: {rest}")),
        None => qualified_class(house_message).map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No simple name appears twice, and each qualified name is a dotted name that ends with
    /// `.` and its simple name.
    #[test]
    fn blaze_only_java_exception_table() {
        let mut seen = std::collections::HashSet::new();
        for (simple, qualified) in CLASSES {
            assert!(seen.insert(*simple), "{simple} appears twice");
            let (package, class) = qualified
                .rsplit_once('.')
                .unwrap_or_else(|| panic!("{qualified} has no package"));
            assert_eq!(class, *simple, "{qualified}");
            assert!(
                package
                    .split('.')
                    .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase())),
                "{qualified}: the package is not a dotted lower-case name"
            );
            assert_eq!(qualified_class(simple), Some(*qualified));
        }
    }

    /// The three forms of the text, and the names that give `None`.
    #[test]
    fn blaze_only_throwable_to_string() {
        assert_eq!(
            throwable_to_string("IllegalStateException").as_deref(),
            Some("java.lang.IllegalStateException")
        );
        assert_eq!(
            throwable_to_string("NoSuchElementException: ").as_deref(),
            Some("java.util.NoSuchElementException: ")
        );
        assert_eq!(
            throwable_to_string("VerifyException: a: b\nc").as_deref(),
            Some("com.google.common.base.VerifyException: a: b\nc")
        );
        assert_eq!(throwable_to_string("IOException: x"), None);
        assert_eq!(
            throwable_to_string("java.lang.IllegalStateException: x"),
            None
        );
        assert_eq!(throwable_to_string("some text"), None);
        assert_eq!(throwable_to_string(""), None);
    }
}
