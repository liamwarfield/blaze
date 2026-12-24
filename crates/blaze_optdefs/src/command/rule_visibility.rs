//! The two constants of `com/google/devtools/build/lib/packages/RuleVisibility.java` that `--default_visibility` can
//! produce.

use super::prelude::*;

// Java: com/google/devtools/build/lib/packages/RuleVisibility.java:35 RuleVisibility
option_enum! {
    #[java_class = "com.google.devtools.build.lib.packages.RuleVisibility"]
    /// `RuleVisibility.PUBLIC` / `RuleVisibility.PRIVATE`; `toString()` is the label.
    // PORT: RuleVisibility is an abstract class with more subclasses (package groups); only the
    // two constants reachable from the option are ported here.
    // PORT: the class name above is read only by EnumConverter.reverseForStarlark
    // (common/options/EnumConverter.java:76; converters.rs:1258). `--default_visibility` is
    // converted by PackageOptions.DefaultVisibilityConverter (package_options.rs:59, :221), not
    // by EnumConverter, so the name is never printed; option_enum! requires the attribute.
    pub enum RuleVisibility { PUBLIC = "//visibility:public", PRIVATE = "//visibility:private" }
}
