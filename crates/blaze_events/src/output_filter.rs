//! Port of `com.google.devtools.build.lib.events.OutputFilter`.

use std::fmt;
use std::sync::{Arc, LazyLock};

use blaze_util::java_regex::Pattern;

/// An output filter for warnings. Port of `OutputFilter`.
// Java: com/google/devtools/build/lib/events/OutputFilter.java:21 OutputFilter
pub trait OutputFilter: Send + Sync {
    /// Returns true iff the given tag matches the output filter.
    // Java: com/google/devtools/build/lib/events/OutputFilter.java:30 OutputFilter.showOutput
    fn show_output(&self, tag: &str) -> bool;

    /// The filter as a `RegexOutputFilter`, if it is one; `None` for every other filter.
    ///
    /// PORT: no Java counterpart. Java's AutoOutputFilterTest reads a filter's `toString()`, which
    /// a `dyn OutputFilter` cannot reach; through this a test reads the regex filter's text (its
    /// `Display`, Java's `toString`). The two constants give `None`, since Java gives them only
    /// Object's default text.
    fn as_regex_output_filter(&self) -> Option<&RegexOutputFilter> {
        None
    }
}

struct ConstantOutputFilter(bool);

impl OutputFilter for ConstantOutputFilter {
    fn show_output(&self, _tag: &str) -> bool {
        self.0
    }
}

/// An output filter that matches everything.
///
/// One shared object, as Java's constant is: every call returns a clone of the same `Arc`, so
/// `Arc::ptr_eq` is Java's identity comparison.
// Java: com/google/devtools/build/lib/events/OutputFilter.java:24 OutputFilter.OUTPUT_EVERYTHING
pub fn output_everything() -> Arc<dyn OutputFilter> {
    static OUTPUT_EVERYTHING: LazyLock<Arc<dyn OutputFilter>> =
        LazyLock::new(|| Arc::new(ConstantOutputFilter(true)));
    Arc::clone(&OUTPUT_EVERYTHING)
}

/// An output filter that matches nothing.
///
/// One shared object, as Java's constant is (see `output_everything`).
// Java: com/google/devtools/build/lib/events/OutputFilter.java:27 OutputFilter.OUTPUT_NOTHING
pub fn output_nothing() -> Arc<dyn OutputFilter> {
    static OUTPUT_NOTHING: LazyLock<Arc<dyn OutputFilter>> =
        LazyLock::new(|| Arc::new(ConstantOutputFilter(false)));
    Arc::clone(&OUTPUT_NOTHING)
}

/// An output filter using regular expression matching. Port of `OutputFilter.RegexOutputFilter`.
///
/// `java.util.regex.Pattern` is `blaze_util::java_regex::Pattern` (Java's dialect on the `regex`
/// crate; its module docs list what is `unported!`).
// Java: com/google/devtools/build/lib/events/OutputFilter.java:33 OutputFilter.RegexOutputFilter
pub struct RegexOutputFilter {
    pattern: Pattern,
}

impl RegexOutputFilter {
    /// Returns an output filter for the given regex (by compiling it).
    // Java: com/google/devtools/build/lib/events/OutputFilter.java:35 RegexOutputFilter.forRegex
    /// The error is `PatternSyntaxException.getMessage()`.
    pub fn for_regex(regex: &str) -> Result<Arc<dyn OutputFilter>, String> {
        Ok(RegexOutputFilter::for_pattern(Pattern::compile(regex, 0)?))
    }

    /// Returns an output filter for the given pattern.
    // Java: com/google/devtools/build/lib/events/OutputFilter.java:40 RegexOutputFilter.forPattern
    pub fn for_pattern(pattern: Pattern) -> Arc<dyn OutputFilter> {
        Arc::new(RegexOutputFilter { pattern })
    }
}

impl OutputFilter for RegexOutputFilter {
    // Java: com/google/devtools/build/lib/events/OutputFilter.java:51 RegexOutputFilter.showOutput
    fn show_output(&self, tag: &str) -> bool {
        self.pattern
            .is_match(&blaze_util::string_encoding::internal_to_unicode(tag))
    }

    fn as_regex_output_filter(&self) -> Option<&RegexOutputFilter> {
        Some(self)
    }
}

// Java: com/google/devtools/build/lib/events/OutputFilter.java:56 RegexOutputFilter.toString
impl fmt::Display for RegexOutputFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.pattern.as_str())
    }
}
