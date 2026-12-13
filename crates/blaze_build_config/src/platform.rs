//! The `PLATFORM` dependency of configuration creation: `PlatformValue.key(label, aliases)` and
//! the parts of `PlatformValue`/`PlatformInfo` configurations read.
//!
//! PORT: Java's `PlatformFunction` (analysis/platform) configures the platform target and reads
//! its `PlatformInfo`, which this crate cannot name: the function is a seam
//! ([`PlatformValueProvider`]) that `blaze_sky_analysis`'s `PlatformFunction` implements.

use std::collections::BTreeMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_skyframe::{
    ComputeError, Environment, FunctionHermeticity, Key, SkyError, SkyFunctionName,
};

/// `PlatformValue.key(platformLabel, flagAliasMappings)`.
#[derive(Clone, PartialEq, Eq)]
pub struct PlatformValueKey {
    pub platform_label: Label,
    pub flag_alias_mappings: Vec<(String, Label)>,
}

impl Hash for PlatformValueKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.platform_label.hash(state);
        self.flag_alias_mappings.hash(state);
    }
}

impl fmt::Debug for PlatformValueKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Java: PlatformValue.Key is a record `Key(Label label, ImmutableMap flagAliasMappings)`
        // printing its fields.
        // PORT: skipped (rust-idiom): a struct key built with its fields (its SkyFunctionName is the registered function; no interning): PlatformValue.key, PlatformValue.Key.create, PlatformValue.Key.functionName, PlatformValue.Key.getSkyKeyInterner
        // Java: com/google/devtools/build/lib/analysis/platform/PlatformValue.java:61 PlatformValue.Key
        write!(
            f,
            "Key[label={}, flagAliasMappings={{{}}}]",
            self.platform_label,
            self.flag_alias_mappings
                .iter()
                .map(|(k, v)| format!("{}={}", k, v))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

impl Key for PlatformValueKey {
    type Value = PlatformValue;
    const FUNCTION: SkyFunctionName = SkyFunctionName("PLATFORM");
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:129 SkyFunctions.PLATFORM (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    /// Java: a record of the `PlatformInfo` (`PlatformInfo.equals`, by value) and the optional
    /// `ParsedFlagsValue` (`ParsedFlagsValue.equals`). The other fields here are projections of
    /// those two.
    // Java: com/google/devtools/build/lib/analysis/platform/PlatformValue.java:35 PlatformValue
    fn values_equal(old: &PlatformValue, new: &PlatformValue) -> bool {
        old.platform_info.java_equals(&new.platform_info) && old.parsed_flags == new.parsed_flags
    }
}

/// The parts of `PlatformValue` (`platformInfo()`, `parsedFlags()`) configurations read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformValue {
    /// `platformInfo().label()`: the platform after alias resolution.
    pub label: Label,
    /// `platformInfo().constraints()`: constraint setting → constraint value.
    pub constraints: BTreeMap<Label, Label>,
    /// Whether `parsedFlags()` is present (the platform has `flags`).
    pub has_parsed_flags: bool,
    /// `parsedFlags()`: the platform's `flags`, parsed.
    pub parsed_flags: Option<Arc<crate::parsed_flags::ParsedFlagsValue>>,
    /// `platformInfo()` itself, for the readers that need more than the two fields above
    /// (`PlatformProducer`).
    pub platform_info: OpaquePlatformInfo,
}

/// Java `PlatformValue.platformInfo()`: the `PlatformInfo`, which is defined downstream
/// (`blaze_analysis::platform::PlatformInfo`) and therefore held here as `dyn Any`; the analysis
/// crates downcast it. `==` is "the same object"; [`OpaquePlatformInfo::java_equals`] is Java's
/// `PlatformInfo.equals`, captured when the value is made.
#[derive(Clone)]
pub struct OpaquePlatformInfo(
    pub std::sync::Arc<dyn std::any::Any + Send + Sync>,
    fn(&(dyn std::any::Any + Send + Sync), &(dyn std::any::Any + Send + Sync)) -> bool,
    /// `toString()` (`Starlark.repr` of the `PlatformInfo`), for `dump --skyframe=value`.
    fn(&(dyn std::any::Any + Send + Sync)) -> String,
);

impl OpaquePlatformInfo {
    /// Wraps `platform_info`, keeping its `PartialEq` (Java's `PlatformInfo.equals`).
    pub fn new<T: PartialEq + fmt::Display + Send + Sync + 'static>(
        platform_info: std::sync::Arc<T>,
    ) -> OpaquePlatformInfo {
        fn to_string<T: fmt::Display + 'static>(a: &(dyn std::any::Any + Send + Sync)) -> String {
            a.downcast_ref::<T>()
                .expect("the wrapped PlatformInfo")
                .to_string()
        }
        fn equals<T: PartialEq + 'static>(
            a: &(dyn std::any::Any + Send + Sync),
            b: &(dyn std::any::Any + Send + Sync),
        ) -> bool {
            match (a.downcast_ref::<T>(), b.downcast_ref::<T>()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            }
        }
        OpaquePlatformInfo(platform_info, equals::<T>, to_string::<T>)
    }

    /// `PlatformInfo.toString()`.
    // Java: com/google/devtools/build/lib/analysis/platform/PlatformInfo.java:160 PlatformInfo.repr
    pub fn java_to_string(&self) -> String {
        (self.2)(&*self.0)
    }

    /// Java `PlatformInfo.equals`.
    // Java: com/google/devtools/build/lib/analysis/platform/PlatformInfo.java:182 PlatformInfo.equals
    pub fn java_equals(&self, other: &OpaquePlatformInfo) -> bool {
        (self.1)(&*self.0, &*other.0)
    }
}

impl PartialEq for OpaquePlatformInfo {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for OpaquePlatformInfo {}

impl fmt::Debug for OpaquePlatformInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlatformInfo")
    }
}

/// `PlatformInfo` CPU constraint setting (`PlatformValue` users read
/// `constraints().get(CPU_CONSTRAINT_SETTING)`).
// Java: com/google/devtools/build/lib/analysis/constraints/ConstraintConstants.java:34 ConstraintConstants.CPU_CONSTRAINT_SETTING
pub fn cpu_constraint_setting() -> Label {
    // PORT: Java parses "@platforms//cpu:cpu" with parseCanonicalUnchecked, which yields the
    // canonical repo name `platforms` (the same repository as @@platforms).
    Label::parse_canonical_unchecked("@platforms//cpu:cpu")
}

/// Computes `PlatformValue`s (Java `PlatformFunction`).
pub trait PlatformValueProvider: Send + Sync {
    fn compute(
        &self,
        key: &PlatformValueKey,
        env: &mut Environment<'_>,
    ) -> Result<Option<PlatformValue>, ComputeError>;

    /// The `InvalidPlatformException.class` of a lookup of a PLATFORM value
    /// (`tasks.lookUp(PlatformValue.key(..), InvalidPlatformException.class, ..)` of
    /// `PlatformProducer`, `env.getValueOrThrow(.., InvalidPlatformException.class)` of
    /// `BaselineOptionsFunction`): returns the exception of a failed dependency if it is an
    /// `InvalidPlatformException`, to be handled or rethrown by the caller.
    ///
    /// PORT: `InvalidPlatformException` is `blaze_analysis::toolchains::ToolchainException`
    /// (kind `InvalidPlatform`), which this crate cannot name; the provider that throws it
    /// recognizes it. A provider that never throws one keeps the default.
    // Java: com/google/devtools/build/lib/analysis/producers/PlatformProducer.java:71 PlatformProducer.acceptValueOrException2
    fn catch_invalid_platform_exception(&self, _exception: &SkyError) -> Option<SkyError> {
        None
    }
}

/// Shared provider handle.
pub type SharedPlatformValueProvider = Arc<dyn PlatformValueProvider>;
