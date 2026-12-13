//! Port of `src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java` (and its helper `BuildFileBuilder.java`).
//!
//! Unit tests for the `xcode_config` rule (a `BuildViewTestCase`). The rules come from the
//! `build_bazel_apple_support` mock (`MockObjcSupport.setupXcodeRules`, in
//! `crate::testing::analysis_mock`); the provider is the builtins `XcodeVersionInfo` of
//! `@_builtins//:common/xcode/providers.bzl`, whose fields are Starlark functions.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use blaze_actions::actions::execution_requirements::{
    NO_LOCAL, NO_REMOTE, REQUIREMENTS_SET, REQUIRES_DARWIN, REQUIRES_XCODE, REQUIRES_XCODE_LABEL,
};
use blaze_cmdline::Label;
use blaze_optdefs::fragment::apple_command_line_options::DEFAULT_IOS_SDK_VERSION;
use blaze_optdefs::fragment::apple_platform::apple_platform_platform_type as platform_type;
use blaze_optdefs::fragment::dotted_version::DottedVersion;
use blaze_packages::rule_class::ProviderKey;
use blaze_rules::apple::apple_platform::ApplePlatform;
use blaze_rules::apple::dotted_version::StarlarkDottedVersion;
use blaze_starlark::eval::{EvalOptions, frozen_into, with_evaluator};
use blaze_starlark::structs::StarlarkInfo;
use blaze_starlark::thread::{CollectingEvents, Phase};
use blaze_starlark::{EvalError, StarlarkSemantics, ThreadContext};
use starlark::values::dict::DictRef;
use starlark::values::{OwnedFrozenValue, Value};

use crate::testing::BuildViewTestCase;
use crate::testing::scratch::Scratch;

// -------------------------------------------------------------------------------------------
// BuildFileBuilder.java

/// `BuildFileBuilder.Version`.
// Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:30 BuildFileBuilder.Version
#[derive(Clone)]
struct Version {
    name: String,
    version: String,
    aliases: Vec<String>,
}

impl Version {
    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:35 Version.Version
    fn new(name: &str, version: &str, aliases: &[&str]) -> Version {
        Version {
            name: name.to_string(),
            version: version.to_string(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
        }
    }
}

/// `BuildFileBuilder`: writes a BUILD file of `xcode_version`, `available_xcodes` and
/// `xcode_config` targets.
// Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:28 BuildFileBuilder
#[derive(Default)]
struct BuildFileBuilder {
    /// `allVersions` (a `HashMap<String, Version>`): the versions by name, in first-insertion
    /// order; [`Self::all_versions_in_hash_map_order`] gives Java's iteration order.
    all_versions: Vec<Version>,
    local_versions: Vec<Version>,
    remote_versions: Vec<Version>,
    explicit_versions: Vec<Version>,
    local_default_label: Option<String>,
    remote_default_label: Option<String>,
    explicit_default_label: Option<String>,
}

/// Java `String.hashCode()`.
fn java_string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for c in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(c));
    }
    h
}

impl BuildFileBuilder {
    /// `allVersions.put(name, version)`: a new key is appended, an existing key keeps its place
    /// and takes the new value (Java `HashMap.put`).
    fn put_version(&mut self, version: Version) {
        match self
            .all_versions
            .iter_mut()
            .find(|existing| existing.name == version.name)
        {
            Some(existing) => *existing = version,
            None => self.all_versions.push(version),
        }
    }

    /// `allVersions.values()` in Java `HashMap` iteration order: by bucket index
    /// (`(h ^ (h >>> 16)) & (capacity - 1)` of `String.hashCode()`, capacity 16 doubled while the
    /// size exceeds three quarters of it), then by insertion order within a bucket.
    ///
    /// PORT: Java's order is reproduced so that the BUILD file has the same text; no bucket
    /// reaches the treeification threshold with the few versions a test registers.
    // Java: java/util/HashMap.java HashMap.hash
    fn all_versions_in_hash_map_order(&self) -> Vec<&Version> {
        let mut capacity: usize = 16;
        while self.all_versions.len() > capacity * 3 / 4 {
            capacity *= 2;
        }
        let bucket = |name: &str| {
            let h = java_string_hash_code(name) as u32;
            ((h ^ (h >> 16)) as usize) & (capacity - 1)
        };
        let mut versions: Vec<&Version> = self.all_versions.iter().collect();
        // A stable sort keeps the insertion order within a bucket.
        versions.sort_by_key(|v| bucket(v.name.as_str()));
        versions
    }

    /// Registers a new local version.
    ///
    /// Only one local version may set `is_default` to true.
    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:62 BuildFileBuilder.addLocalVersion
    fn add_local_version(
        &mut self,
        name: &str,
        version_number: &str,
        is_default: bool,
        aliases: &[&str],
    ) -> &mut Self {
        let version = Version::new(name, version_number, aliases);
        self.put_version(version.clone());
        self.local_versions.push(version);
        if is_default {
            assert!(
                self.local_default_label.is_none(),
                "Only one local version may set 'isDefault=true'"
            );
            self.local_default_label = Some(name.to_string());
        }
        self
    }

    /// Registers a new remote version.
    ///
    /// Only one remote version may set `is_default` to true.
    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:85 BuildFileBuilder.addRemoteVersion
    fn add_remote_version(
        &mut self,
        name: &str,
        version_number: &str,
        is_default: bool,
        aliases: &[&str],
    ) -> &mut Self {
        let version = Version::new(name, version_number, aliases);
        self.put_version(version.clone());
        self.remote_versions.push(version);
        if is_default {
            assert!(
                self.remote_default_label.is_none(),
                "Only one remote version may set 'isDefault=true'"
            );
            self.remote_default_label = Some(name.to_string());
        }
        self
    }

    /// Registers a new explicit version.
    ///
    /// Only one explicit version may set `is_default` to true.
    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:108 BuildFileBuilder.addExplicitVersion
    fn add_explicit_version(
        &mut self,
        name: &str,
        version_number: &str,
        is_default: bool,
        aliases: &[&str],
    ) -> &mut Self {
        let version = Version::new(name, version_number, aliases);
        self.put_version(version.clone());
        self.explicit_versions.push(version);
        if is_default {
            assert!(
                self.explicit_default_label.is_none(),
                "Only one explicit version may set 'isDefault=true'"
            );
            self.explicit_default_label = Some(name.to_string());
        }
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:121 BuildFileBuilder.writeVersion
    fn write_version(version: &Version, lines: &mut Vec<String>) {
        lines.push("xcode_version(".to_string());
        lines.push(format!("    name = '{}',", version.name));
        lines.push(format!("    version = '{}',", version.version));
        if !version.aliases.is_empty() {
            lines.push(format!(
                "    aliases = ['{}'],",
                version.aliases.join("', '")
            ));
        }
        lines.push(")".to_string());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:131 BuildFileBuilder.formatVersionNames
    fn format_version_names(versions: &[Version]) -> String {
        let mut version_names = String::new();
        for version in versions {
            version_names.push_str(&format!("':{}', ", version.name));
        }
        format!("[{version_names}]")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:139 BuildFileBuilder.writeAvailableXcodes
    fn write_available_xcodes(
        name: &str,
        default_version: &str,
        versions: &[Version],
        lines: &mut Vec<String>,
    ) {
        lines.push("available_xcodes(".to_string());
        lines.push(format!("    name = '{name}',"));
        lines.push(format!("    default = ':{default_version}',"));
        lines.push(format!(
            "    versions = {},",
            Self::format_version_names(versions)
        ));
        lines.push(")".to_string());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:148 BuildFileBuilder.writeAllAvailableXcodes
    fn write_all_available_xcodes(&self, lines: &mut Vec<String>) {
        if !self.local_versions.is_empty() {
            let local_default_label = self
                .local_default_label
                .as_deref()
                .expect("One local version must be labeled as the default");
            Self::write_available_xcodes("local", local_default_label, &self.local_versions, lines);
        }
        if !self.remote_versions.is_empty() {
            let remote_default_label = self
                .remote_default_label
                .as_deref()
                .expect("One remote version must be labeled as the default");
            Self::write_available_xcodes(
                "remote",
                remote_default_label,
                &self.remote_versions,
                lines,
            );
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:159 BuildFileBuilder.writeLocalRemoteXcodeConfig
    fn write_local_remote_xcode_config(lines: &mut Vec<String>) {
        lines.push("xcode_config(".to_string());
        lines.push("    name = 'foo',".to_string());
        lines.push("    local_versions = 'local',".to_string());
        lines.push("    remote_versions = 'remote',".to_string());
        lines.push(")".to_string());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:167 BuildFileBuilder.writeStandardXcodeConfig
    fn write_standard_xcode_config(&self, lines: &mut Vec<String>) {
        if !self.explicit_versions.is_empty() {
            let explicit_default_label = self
                .explicit_default_label
                .as_deref()
                .expect("'default' is a required field for the 'xcode_config' rule");
            lines.push("xcode_config(".to_string());
            lines.push("    name = 'foo',".to_string());
            lines.push(format!("    default = '{explicit_default_label}',"));
            lines.push(format!(
                "    versions = {},",
                Self::format_version_names(&self.explicit_versions)
            ));
            lines.push(")".to_string());
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/objc/BuildFileBuilder.java:179 BuildFileBuilder.write
    fn write(&self, scratch: &Scratch, filename: &str) {
        let mut lines: Vec<String> = Vec::new();
        lines.push(
            "load('@build_bazel_apple_support//xcode:xcode_version.bzl', 'xcode_version')"
                .to_string(),
        );
        lines.push(
            "load('@build_bazel_apple_support//xcode:available_xcodes.bzl', 'available_xcodes')"
                .to_string(),
        );
        lines.push(
            "load('@build_bazel_apple_support//xcode:xcode_config.bzl', 'xcode_config')"
                .to_string(),
        );
        for version in self.all_versions_in_hash_map_order() {
            Self::write_version(version, &mut lines);
        }

        if !self.local_versions.is_empty() && !self.remote_versions.is_empty() {
            self.write_all_available_xcodes(&mut lines);
            Self::write_local_remote_xcode_config(&mut lines);
        }
        if !self.explicit_versions.is_empty() {
            self.write_standard_xcode_config(&mut lines);
        }
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        scratch.file(filename, &lines);
    }
}

// -------------------------------------------------------------------------------------------
// XcodeConfigTest.java helpers

/// `XCODE_VERSION_INFO_PROVIDER_KEY`: `new StarlarkProvider.Key(keyForBuiltins(
/// @_builtins//:common/xcode/providers.bzl), "XcodeVersionInfo")`.
// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:46 XcodeConfigTest.XCODE_VERSION_INFO_PROVIDER_KEY
fn xcode_version_info_provider_key() -> ProviderKey {
    ProviderKey::Starlark {
        extension_label: Label::parse_canonical_unchecked(
            "@_builtins//:common/xcode/providers.bzl",
        ),
        exported_name: "XcodeVersionInfo".to_string(),
    }
}

/// `(StructImpl) getConfiguredTarget(label).get(XCODE_VERSION_INFO_PROVIDER_KEY)`.
fn xcode_version_info(t: &mut BuildViewTestCase, provider_target_label: &str) -> OwnedFrozenValue {
    let xcode_config = t
        .get_configured_target(provider_target_label)
        .unwrap_or_else(|| {
            panic!("NullPointerException: no configured target {provider_target_label}")
        });
    xcode_config
        .get(&xcode_version_info_provider_key())
        .unwrap_or_else(|| {
            panic!("NullPointerException: no XcodeVersionInfo on {provider_target_label}")
        })
}

/// A positional argument of [`call_provider_method`] (Java passes `ApplePlatform` constants and
/// `ApplePlatform.PlatformType` strings).
#[derive(Clone, Copy)]
enum Arg {
    Platform(ApplePlatform),
    PlatformType(&'static str),
}

/// `callProviderMethod(provider, methodName, positional...)`: calls the provider's field (a
/// Starlark function) with the positional arguments; `extract` reads the result.
///
/// PORT: Java calls the function on `BazelEvaluationTestCase`'s thread (default semantics, no
/// thread-locals the provider's functions read). Here the call runs in a fresh module and
/// evaluator (`blaze_starlark::eval::with_evaluator`) with a `ThreadContext` of default semantics
/// and phase `Other`, as Blaze's other transient callback threads are built
/// (`TemplateDict.get_value`, `StarlarkActionResourceSetBuilder.build_resource_set`). Java's
/// `EvalException` fails the test (a panic here).
// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1742 XcodeConfigTest.callProviderMethod
fn call_provider_method<R>(
    provider: &OwnedFrozenValue,
    method_name: &str,
    positional: &[Arg],
    extract: impl for<'v> FnOnce(Value<'v>) -> R,
) -> R {
    let thread = ThreadContext::new(
        Phase::Other,
        Arc::new(StarlarkSemantics::default()),
        Arc::new(CollectingEvents::default()),
    );
    let result = with_evaluator(&thread, None, &EvalOptions::default(), |module, eval| {
        let struct_value = frozen_into(module, provider);
        let struct_impl =
            StarlarkInfo::from_value(struct_value).expect("ClassCastException: StructImpl");
        let method = struct_impl
            .get_field(method_name)
            .unwrap_or_else(|| panic!("no field '{method_name}' in {}", struct_value.to_repr()));
        let heap = module.heap();
        let args: Vec<Value> = positional
            .iter()
            .map(|arg| match *arg {
                Arg::Platform(platform) => heap.alloc(platform),
                Arg::PlatformType(type_name) => heap.alloc(type_name),
            })
            .collect();
        let value = eval
            .eval_function(method, &args, &[])
            .map_err(|e| EvalError::from_starlark(&e))?;
        Ok(extract(value))
    });
    result.unwrap_or_else(|e| panic!("EvalException: {}", e.message))
}

/// `(DottedVersion) x`: the dotted version a call returned (`None` if it is not one).
fn dotted_version_of(v: Value) -> Option<DottedVersion> {
    StarlarkDottedVersion::version_from_value(v).cloned()
}

/// `x` as a Java `String` (`None` if it is not a string).
fn string_of(v: Value) -> Option<String> {
    v.unpack_str().map(str::to_owned)
}

/// `Dict.cast(x, String.class, Object.class, what)`: the entries in order; a value is `None`
/// when it is not a string (no test compares one).
fn string_keyed_dict_of(v: Value, what: &str) -> Vec<(String, Option<String>)> {
    let dict = DictRef::from_value(v)
        .unwrap_or_else(|| panic!("got {} for '{what}', want dict", v.get_type()));
    dict.iter()
        .map(|(key, value)| {
            let key = key
                .unpack_str()
                .unwrap_or_else(|| panic!("got dict with {} key for '{what}'", key.get_type()));
            (key.to_owned(), value.unpack_str().map(str::to_owned))
        })
        .collect()
}

/// `info.getValue(name, StructImpl.class)`: a struct-valued field of a frozen struct.
fn struct_field(info: &OwnedFrozenValue, name: &str) -> OwnedFrozenValue {
    info.map(|v| {
        let info = StarlarkInfo::from_value(v.to_value()).expect("ClassCastException: StructImpl");
        let field = info
            .get_field(name)
            .unwrap_or_else(|| panic!("no field '{name}'"));
        assert!(
            StarlarkInfo::from_value(field).is_some(),
            "ClassCastException: {} is not a StructImpl",
            field.get_type()
        );
        field
            .unpack_frozen()
            .expect("a field of a frozen struct is frozen")
    })
}

/// `info.getValue(name).toString()`.
fn field_to_string(info: &OwnedFrozenValue, name: &str) -> String {
    let info = StarlarkInfo::from_value(info.value()).expect("ClassCastException: StructImpl");
    info.get_field(name)
        .unwrap_or_else(|| panic!("NullPointerException: no field '{name}'"))
        .to_str()
}

/// `((Map<?, ?>) info.getValue(name)).keySet()`, the string keys.
fn field_map_keys(info: &OwnedFrozenValue, name: &str) -> Vec<String> {
    let info = StarlarkInfo::from_value(info.value()).expect("ClassCastException: StructImpl");
    let value = info
        .get_field(name)
        .unwrap_or_else(|| panic!("NullPointerException: no field '{name}'"));
    let dict = DictRef::from_value(value)
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a Map", value.get_type()));
    dict.iter()
        .filter_map(|(key, _)| key.unpack_str().map(str::to_owned))
        .collect()
}

/// The `result`-style provider `symbol` of `label`, exported by `bzl`
/// (`target.get(new StarlarkProvider.Key(keyForBuild(bzl), symbol))`).
fn build_provider(
    t: &mut BuildViewTestCase,
    label: &str,
    bzl: &str,
    symbol: &str,
) -> OwnedFrozenValue {
    let target = t
        .get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"));
    BuildViewTestCase::get_starlark_provider(&target, bzl, symbol)
        .unwrap_or_else(|| panic!("NullPointerException: no {symbol} on {label}"))
}

/// `assertThrows(AssertionError.class, () -> getConfiguredTarget(label))`: the fail-fast
/// handler fails the analysis.
fn assert_fail_fast(t: &mut BuildViewTestCase, label: &str) {
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        t.get_configured_target(label);
    }));
    assert!(
        result.is_err(),
        "expected an AssertionError (an error event with the fail-fast handler)"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1660 XcodeConfigTest.getSdkVersionForPlatform
fn get_sdk_version_for_platform(
    t: &mut BuildViewTestCase,
    platform: ApplePlatform,
) -> Option<DottedVersion> {
    let provider = xcode_version_info(t, "//xcode:foo");
    call_provider_method(
        &provider,
        "sdk_version_for_platform",
        &[Arg::Platform(platform)],
        dotted_version_of,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1666 XcodeConfigTest.getMinimumOsVersionForPlatform
fn get_minimum_os_version_for_platform(
    t: &mut BuildViewTestCase,
    platform: ApplePlatform,
) -> Option<DottedVersion> {
    let provider = xcode_version_info(t, "//xcode:foo");
    call_provider_method(
        &provider,
        "minimum_os_for_platform_type",
        &[Arg::PlatformType(platform.get_type())],
        dotted_version_of,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1673 XcodeConfigTest.assertXcodeVersion
fn assert_xcode_version(t: &mut BuildViewTestCase, version: &str) {
    assert_xcode_version_of(t, version, "//xcode:foo");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1677 XcodeConfigTest.assertXcodeVersion
fn assert_xcode_version_of(t: &mut BuildViewTestCase, version: &str, provider_target_label: &str) {
    let provider = xcode_version_info(t, provider_target_label);
    let actual = call_provider_method(&provider, "xcode_version", &[], dotted_version_of);
    assert_eq!(
        actual,
        Some(DottedVersion::from_string(version).expect("DottedVersion.fromString"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1684 XcodeConfigTest.assertAvailability
fn assert_availability(t: &mut BuildViewTestCase, availability: &str) {
    assert_availability_of(t, availability, "//xcode:foo");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1688 XcodeConfigTest.assertAvailability
fn assert_availability_of(
    t: &mut BuildViewTestCase,
    availability: &str,
    provider_target_label: &str,
) {
    let provider = xcode_version_info(t, provider_target_label);
    let actual = call_provider_method(&provider, "availability", &[], string_of);
    assert_eq!(actual.as_deref(), Some(availability));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1695 XcodeConfigTest.assertHasRequirements
fn assert_has_requirements(t: &mut BuildViewTestCase, execution_requirements: &[&str]) {
    assert_has_requirements_of(t, execution_requirements, "//xcode:foo");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1699 XcodeConfigTest.assertHasRequirements
fn assert_has_requirements_of(
    t: &mut BuildViewTestCase,
    execution_requirements: &[&str],
    provider_target_label: &str,
) {
    let provider = xcode_version_info(t, provider_target_label);
    for requirement in execution_requirements {
        let keys: Vec<String> = get_execution_info(&provider)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert!(
            keys.iter().any(|key| key == requirement),
            "{requirement:?} is not in {keys:?}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1708 XcodeConfigTest.assertDoesNotHaveRequirements
fn assert_does_not_have_requirements(t: &mut BuildViewTestCase, execution_requirements: &[&str]) {
    assert_does_not_have_requirements_of(t, execution_requirements, "//xcode:foo");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1712 XcodeConfigTest.assertDoesNotHaveRequirements
fn assert_does_not_have_requirements_of(
    t: &mut BuildViewTestCase,
    execution_requirements: &[&str],
    provider_target_label: &str,
) {
    let provider = xcode_version_info(t, provider_target_label);
    for requirement in execution_requirements {
        // isNotIn(dict): iterating a Dict yields its keys.
        let keys: Vec<String> = get_execution_info(&provider)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert!(
            !keys.iter().any(|key| key == requirement),
            "{requirement:?} is in {keys:?}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1721 XcodeConfigTest.assertHasRequirementsWithValues
fn assert_has_requirements_with_values(
    t: &mut BuildViewTestCase,
    execution_requirements: &[(String, &str)],
) {
    assert_has_requirements_with_values_of(t, execution_requirements, "//xcode:foo");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1726 XcodeConfigTest.assertHasRequirementsWithValues
fn assert_has_requirements_with_values_of(
    t: &mut BuildViewTestCase,
    execution_requirements: &[(String, &str)],
    provider_target_label: &str,
) {
    let provider = xcode_version_info(t, provider_target_label);
    for (key, value) in execution_requirements {
        let actual = get_execution_info(&provider);
        assert!(
            actual.iter().any(|(k, _)| k == key),
            "{key:?} is not in {actual:?}"
        );
        // actual.getOrDefault(key, "")
        let actual_value = actual
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| Some(String::new()));
        assert_eq!(actual_value.as_deref(), Some(*value));
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1737 XcodeConfigTest.assertIosSdkVersion
fn assert_ios_sdk_version(t: &mut BuildViewTestCase, version: &str) {
    assert_eq!(
        get_sdk_version_for_platform(t, ApplePlatform::IOS_SIMULATOR),
        Some(DottedVersion::from_string(version).expect("DottedVersion.fromString"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1751 XcodeConfigTest.getExecutionInfo
fn get_execution_info(provider: &OwnedFrozenValue) -> Vec<(String, Option<String>)> {
    call_provider_method(provider, "execution_info", &[], |v| {
        string_keyed_dict_of(v, "execution_info")
    })
}

/// The `platformToVersion` loop of the default/override SDK version tests: each platform's SDK
/// version and its platform type's minimum OS version are `version`.
fn assert_sdk_and_minimum_os_versions(
    t: &mut BuildViewTestCase,
    platform_to_version: &[(ApplePlatform, &str)],
) {
    for (platform, version) in platform_to_version {
        let version = DottedVersion::from_string(version).expect("DottedVersion.fromString");
        assert_eq!(
            get_sdk_version_for_platform(t, *platform),
            Some(version.clone())
        );
        assert_eq!(
            get_minimum_os_version_for_platform(t, *platform),
            Some(version)
        );
    }
}

// -------------------------------------------------------------------------------------------
// Tests

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:54 XcodeConfigTest.testEmptyConfig_noVersionFlag
#[test]
fn test_empty_config_no_version_flag() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            "load('@build_bazel_apple_support//xcode:xcode_config.bzl', 'xcode_config')",
            "xcode_config(name = 'foo',)",
        ],
    );
    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);

    assert_ios_sdk_version(&mut t, DEFAULT_IOS_SDK_VERSION);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:65 XcodeConfigTest.testDefaultVersion
#[test]
fn test_default_version() {
    let mut t = BuildViewTestCase::new();
    let mut file_builder = BuildFileBuilder::default();
    file_builder
        .add_explicit_version("version512", "5.1.2", true, &[])
        .add_explicit_version("version84", "8.4", false, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);

    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "unknown");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:82 XcodeConfigTest.testMutualAndExplicitXcodesThrows
#[test]
fn test_mutual_and_explicit_xcodes_throws() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")
load("@build_bazel_apple_support//xcode:available_xcodes.bzl", "available_xcodes")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")

xcode_config(
    name = "foo",
    default = ":version512",
    local_versions = ":local",
    remote_versions = ":remote",
    versions = [
        ":version512",
        ":version84",
    ],
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    version = "5.1.2",
)

xcode_version(
    name = "version84",
    version = "8.4",
)

available_xcodes(
    name = "remote",
    default = ":version512",
    versions = [":version512"],
)

available_xcodes(
    name = "local",
    default = ":version84",
    versions = [":version84"],
)
"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event("'versions' may not be set if '[local,remote]_versions' is set");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:133 XcodeConfigTest.testMutualAndDefaultThrows
#[test]
fn test_mutual_and_default_throws() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")
load("@build_bazel_apple_support//xcode:available_xcodes.bzl", "available_xcodes")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")

xcode_config(
    name = "foo",
    default = ":version512",
    local_versions = ":local",
    remote_versions = ":remote",
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    version = "5.1.2",
)

xcode_version(
    name = "version84",
    version = "8.4",
)

available_xcodes(
    name = "remote",
    default = ":version512",
    versions = [":version512"],
)

available_xcodes(
    name = "local",
    default = ":version84",
    versions = [":version84"],
)
"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event("'default' may not be set if '[local,remote]_versions' is set.");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:180 XcodeConfigTest.testNoLocalXcodesThrows
#[test]
fn test_no_local_xcodes_throws() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")
load("@build_bazel_apple_support//xcode:available_xcodes.bzl", "available_xcodes")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")

xcode_config(
    name = "foo",
    remote_versions = ":remote",
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    version = "5.1.2",
)

available_xcodes(
    name = "remote",
    default = ":version512",
    versions = [":version512"],
)
"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event("if 'remote_versions' are set, you must also set 'local_versions'");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:214 XcodeConfigTest.testAcceptFlagForMutuallyAvailable
#[test]
fn test_accept_flag_for_mutually_available() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &[])
        .add_remote_version("version84", "8.4", false, &[])
        .add_local_version("version84", "8.4", true, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version=8.4", "--xcode_version_config=//xcode:foo"]);
    assert_xcode_version(&mut t, "8.4");
    assert_availability(&mut t, "both");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);

    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:232 XcodeConfigTest.testPreferFlagOverMutuallyAvailable
#[test]
fn test_prefer_flag_over_mutually_available() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &[])
        .add_remote_version("version84", "8.4", false, &[])
        .add_local_version("version84", "8.4", true, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&[
        "--xcode_version=5.1.2",
        "--xcode_version_config=//xcode:foo",
    ]);
    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "remote");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, NO_LOCAL, REQUIREMENTS_SET]);

    t.assert_contains_event(concat!(
        "--xcode_version=5.1.2 specified, but it is not available locally. Your build",
        " will fail if any actions require a local Xcode."
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:254 XcodeConfigTest.testPreferMutual_choosesLocalDefaultOverNewest
#[test]
fn test_prefer_mutual_chooses_local_default_over_newest() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &[])
        .add_remote_version("version84", "8.4", false, &[])
        .add_local_version("version512", "5.1.2", true, &[])
        .add_local_version("version84", "8.4", false, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&[
        "--experimental_prefer_mutual_xcode=true",
        "--xcode_version_config=//xcode:foo",
    ]);
    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "both");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:272 XcodeConfigTest.testWarnWithExplicitLocalOnlyVersion
#[test]
fn test_warn_with_explicit_local_only_version() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &[])
        .add_local_version("version84", "8.4", true, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version=8.4", "--xcode_version_config=//xcode:foo"]);
    assert_xcode_version(&mut t, "8.4");
    assert_availability(&mut t, "local");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, NO_REMOTE, REQUIREMENTS_SET]);

    t.assert_contains_event(concat!(
        "--xcode_version=8.4 specified, but it is not available remotely. Actions",
        " requiring Xcode will be run locally, which could make your build",
        " slower."
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:294 XcodeConfigTest.testPreferLocalDefaultIfNoMutualNoFlagDifferentMainVersion
#[test]
fn test_prefer_local_default_if_no_mutual_no_flag_different_main_version() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &[])
        .add_local_version("version84", "8.4", true, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);
    assert_xcode_version(&mut t, "8.4");
    assert_availability(&mut t, "local");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, NO_REMOTE, REQUIREMENTS_SET]);

    t.assert_contains_event(concat!(
        "Using a local Xcode version, '8.4', since there are no",
        " remotely available Xcodes on this machine. Consider downloading one of the",
        " remotely available Xcode versions (5.1.2)"
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:316 XcodeConfigTest.testPreferLocalDefaultIfNoMutualNoFlagDifferentBuildAlias
#[test]
fn test_prefer_local_default_if_no_mutual_no_flag_different_build_alias() {
    let mut t = BuildViewTestCase::new();
    // Version 10.0 of different builds are not matched
    BuildFileBuilder::default()
        .add_remote_version("version10", "10.0", true, &["10.0.0.101ff", "10.0"])
        .add_local_version(
            "version10.0.0.10C504",
            "10.0.0.10C504",
            true,
            &["10.0.0.10C504", "10.0"],
        )
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);
    assert_xcode_version(&mut t, "10.0.0.10C504");
    assert_availability(&mut t, "local");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, NO_REMOTE, REQUIREMENTS_SET]);

    t.assert_contains_event(concat!(
        "Using a local Xcode version, '10.0.0.10C504', since there are no",
        " remotely available Xcodes on this machine. Consider downloading one of the",
        " remotely available Xcode versions (10.0)"
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:339 XcodeConfigTest.testPreferLocalDefaultIfNoMutualNoFlagDifferentFullVersion
#[test]
fn test_prefer_local_default_if_no_mutual_no_flag_different_full_version() {
    let mut t = BuildViewTestCase::new();
    // Version 10.0 of different builds are not matched
    BuildFileBuilder::default()
        .add_remote_version("version10", "10.0.0.101ff", true, &["10.0", "10.0.0.101ff"])
        .add_local_version(
            "version10.0.0.10C504",
            "10.0.0.10C504",
            true,
            &["10.0.0.10C504", "10.0"],
        )
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);
    assert_xcode_version(&mut t, "10.0.0.10C504");
    assert_availability(&mut t, "local");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, NO_REMOTE, REQUIREMENTS_SET]);

    t.assert_contains_event(concat!(
        "Using a local Xcode version, '10.0.0.10C504', since there are no",
        " remotely available Xcodes on this machine. Consider downloading one of the",
        " remotely available Xcode versions (10.0.0.101ff)"
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:362 XcodeConfigTest.testChooseNewestMutualXcode
#[test]
fn test_choose_newest_mutual_xcode() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version92", "9.2", true, &[])
        .add_remote_version("version10", "10", false, &["10.0.0.10C504"])
        .add_remote_version("version84", "8.4", false, &[])
        .add_local_version("version9", "9", true, &[])
        .add_local_version("version84", "8.4", false, &[])
        .add_local_version("version10.0.0.10C504", "10.0.0.10C504", false, &["10.0"])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);
    assert_xcode_version(&mut t, "10");
    assert_availability(&mut t, "both");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);

    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:383 XcodeConfigTest.testPreferMutualXcodeFalseOverridesMutual
#[test]
fn test_prefer_mutual_xcode_false_overrides_mutual() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version10", "10", true, &["10.0.0.10C504"])
        .add_local_version("version84", "8.4", true, &[])
        .add_local_version("version10.0.0.10C504", "10.0.0.10C504", false, &["10.0"])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&[
        "--xcode_version_config=//xcode:foo",
        "--experimental_prefer_mutual_xcode=false",
    ]);
    assert_xcode_version(&mut t, "8.4");
    assert_availability(&mut t, "local");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:400 XcodeConfigTest.testLocalDefaultCanBeMutuallyAvailable
#[test]
fn test_local_default_can_be_mutually_available() {
    let mut t = BuildViewTestCase::new();
    // Passing "--experimental_prefer_mutual_xcode=false" allows toggling between Xcode versions
    // using xcode-select. This test ensures that if the version from xcode-select is available
    // remotely, both local and remote execution are enabled.
    BuildFileBuilder::default()
        .add_remote_version("version10", "10", true, &["10.0.0.10C504"])
        .add_local_version("version10.0.0.10C504", "10.0.0.10C504", true, &["10.0"])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&[
        "--xcode_version_config=//xcode:foo",
        "--experimental_prefer_mutual_xcode=false",
    ]);
    assert_xcode_version(&mut t, "10");
    assert_availability(&mut t, "both");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);

    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:421 XcodeConfigTest.testPreferLocalDefaultOverDifferentBuild
#[test]
fn test_prefer_local_default_over_different_build() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version10", "10", true, &["10.0.0.10C1ff"])
        .add_local_version("version10.0.0.10C504", "10.0.0.10C504", true, &["10"])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&[
        "--xcode_version_config=//xcode:foo",
        "--experimental_prefer_mutual_xcode=false",
    ]);
    assert_xcode_version(&mut t, "10.0.0.10C504");
    assert_availability(&mut t, "local");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);

    t.assert_contains_event(concat!(
        "Using a local Xcode version, '10.0.0.10C504', since there are no",
        " remotely available Xcodes on this machine. Consider downloading one of the",
        " remotely available Xcode versions (10)"
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:442 XcodeConfigTest.testInvalidXcodeFromMutualThrows
#[test]
fn test_invalid_xcode_from_mutual_throws() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &[])
        .add_remote_version("version84", "8.4", false, &[])
        .add_local_version("version84", "8.4", true, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version=6"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event(concat!(
        "--xcode_version=6 specified, but '6' is not an available Xcode version.",
        " Locally available versions: [8.4]. Remotely available versions:",
        " [5.1.2, 8.4]."
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:459 XcodeConfigTest.xcodeVersionConfigConstructor
#[test]
fn xcode_version_config_constructor() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_starlark/extension.bzl",
        &[r#"result = provider()

def _impl(ctx):
    return [result(xcode_version = apple_common.XcodeVersionConfig(
        ios_sdk_version = "1.1",
        ios_minimum_os_version = "1.2",
        watchos_sdk_version = "1.3",
        watchos_minimum_os_version = "1.4",
        tvos_sdk_version = "1.5",
        tvos_minimum_os_version = "1.6",
        macos_sdk_version = "1.7",
        macos_minimum_os_version = "1.8",
        visionos_sdk_version = "1.9",
        visionos_minimum_os_version = "1.10",
        xcode_version = "1.11",
        availability = "UNKNOWN",
        xcode_version_flag = "0.0",
        include_xcode_execution_info = False,
    ))]

my_rule = rule(_impl, attrs = {"dep": attr.label()})
"#],
    );
    t.scratch.file(
        "test_starlark/BUILD",
        &[r#"load(":extension.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.assert_no_events();
    let info = build_provider(
        &mut t,
        "//test_starlark:test",
        "//test_starlark:extension.bzl",
        "result",
    );
    let actual = struct_field(&info, "xcode_version");
    let call_to_string = |method: &str, args: &[Arg]| -> String {
        call_provider_method(&actual, method, args, |v| v.to_str())
    };
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::IOS_DEVICE)]
        ),
        "1.1"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::IOS_SIMULATOR)]
        ),
        "1.1"
    );
    assert_eq!(
        call_to_string(
            "minimum_os_for_platform_type",
            &[Arg::PlatformType(platform_type::IOS)]
        ),
        "1.2"
    );
    assert_eq!(
        call_to_string(
            "minimum_os_for_platform_type",
            &[Arg::PlatformType(platform_type::CATALYST)]
        ),
        "1.2"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::WATCHOS_DEVICE)]
        ),
        "1.3"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::WATCHOS_SIMULATOR)]
        ),
        "1.3"
    );
    assert_eq!(
        call_to_string(
            "minimum_os_for_platform_type",
            &[Arg::PlatformType(platform_type::WATCHOS)]
        ),
        "1.4"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::TVOS_DEVICE)]
        ),
        "1.5"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::TVOS_SIMULATOR)]
        ),
        "1.5"
    );
    assert_eq!(
        call_to_string(
            "minimum_os_for_platform_type",
            &[Arg::PlatformType(platform_type::TVOS)]
        ),
        "1.6"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::MACOS)]
        ),
        "1.7"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::CATALYST)]
        ),
        "1.7"
    );
    assert_eq!(
        call_to_string(
            "minimum_os_for_platform_type",
            &[Arg::PlatformType(platform_type::MACOS)]
        ),
        "1.8"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::VISIONOS_DEVICE)]
        ),
        "1.9"
    );
    assert_eq!(
        call_to_string(
            "sdk_version_for_platform",
            &[Arg::Platform(ApplePlatform::VISIONOS_SIMULATOR)]
        ),
        "1.9"
    );
    assert_eq!(
        call_to_string(
            "minimum_os_for_platform_type",
            &[Arg::PlatformType(platform_type::VISIONOS)]
        ),
        "1.10"
    );
    assert_eq!(call_to_string("xcode_version", &[]), "1.11");
    assert_eq!(
        call_provider_method(&actual, "availability", &[], string_of).as_deref(),
        Some("unknown")
    );
    // isEqualTo(ImmutableMap.of(...)): Map equality, which ignores the entry order.
    let mut execution_info = call_provider_method(&actual, "execution_info", &[], |v| {
        string_keyed_dict_of(v, "execution_info")
    });
    execution_info.sort();
    assert_eq!(
        execution_info,
        vec![
            ("requires-darwin".to_string(), Some(String::new())),
            (
                "supports-xcode-requirements-set".to_string(),
                Some(String::new())
            ),
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:576 XcodeConfigTest.xcodeVersionConfig_throwsOnBadInput
#[test]
fn xcode_version_config_throws_on_bad_input() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_starlark/extension.bzl",
        &[r#"result = provider()

def _impl(ctx):
    return [result(xcode_version = apple_common.XcodeVersionConfig(
        ios_sdk_version = "not a valid dotted version",
        ios_minimum_os_version = "1.2",
        watchos_sdk_version = "1.3",
        watchos_minimum_os_version = "1.4",
        tvos_sdk_version = "1.5",
        tvos_minimum_os_version = "1.6",
        macos_sdk_version = "1.7",
        macos_minimum_os_version = "1.8",
        visionos_sdk_version = "1.9",
        visionos_minimum_os_version = "1.10",
        xcode_version = "1.11",
        availability = "UNKNOWN",
        xcode_version_flag = "0.0",
        include_xcode_execution_info = False,
    ))]

my_rule = rule(_impl, attrs = {"dep": attr.label()})
"#],
    );
    t.scratch.file(
        "test_starlark/BUILD",
        &[r#"load(":extension.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.assert_no_events();
    assert_fail_fast(&mut t, "//test_starlark:test");
    t.assert_contains_event("Dotted version components must all start with the form");
    t.assert_contains_event("got 'not a valid dotted version'");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:616 XcodeConfigTest.xcodeVersionConfig_exposesExpectedAttributes
#[test]
fn xcode_version_config_exposes_expected_attributes() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_starlark/extension.bzl",
        &[r#"result = provider()

def _impl(ctx):
    xcode_version = apple_common.XcodeVersionConfig(
        ios_sdk_version = "1.1",
        ios_minimum_os_version = "1.2",
        watchos_sdk_version = "1.3",
        watchos_minimum_os_version = "2.4",
        tvos_sdk_version = "1.5",
        tvos_minimum_os_version = "1.6",
        macos_sdk_version = "1.7",
        macos_minimum_os_version = "1.8",
        visionos_sdk_version = "1.9",
        visionos_minimum_os_version = "1.10",
        xcode_version = "1.11",
        availability = "UNKNOWN",
        xcode_version_flag = "0.0",
        include_xcode_execution_info = False,
    )
    return [result(
        xcode_version = xcode_version.xcode_version(),
        min_os = xcode_version.minimum_os_for_platform_type(
            ctx.fragments.apple.single_arch_platform.platform_type,
        ),
    )]

my_rule = rule(
    _impl,
    attrs = {"dep": attr.label()},
    fragments = ["apple"],
)
"#],
    );
    t.scratch.file(
        "test_starlark/BUILD",
        &[r#"load(":extension.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.assert_no_events();
    let info = build_provider(
        &mut t,
        "//test_starlark:test",
        "//test_starlark:extension.bzl",
        "result",
    );
    assert_eq!(field_to_string(&info, "xcode_version"), "1.11");
    assert_eq!(field_to_string(&info, "min_os"), "1.8");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:671 XcodeConfigTest.testValidVersion
#[test]
fn test_valid_version() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&[
        "--xcode_version=5.1.2",
        "--xcode_version_config=//xcode:foo",
    ]);

    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "unknown");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:686 XcodeConfigTest.testValidAlias_dottedVersion
#[test]
fn test_valid_alias_dotted_version() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &["5"])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version=5", "--xcode_version_config=//xcode:foo"]);

    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "unknown");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:701 XcodeConfigTest.testValidAlias_nonNumerical
#[test]
fn test_valid_alias_non_numerical() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &["valid_version"])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&[
        "--xcode_version=valid_version",
        "--xcode_version_config=//xcode:foo",
    ]);

    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "unknown");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:716 XcodeConfigTest.testInvalidXcodeSpecified
#[test]
fn test_invalid_xcode_specified() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &[])
        .add_explicit_version("version84", "8.4", false, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version=6"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event(concat!(
        "--xcode_version=6 specified, but '6' is not an available Xcode version. ",
        "If you believe you have '6' installed"
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:731 XcodeConfigTest.testRequiresDefault
#[test]
fn test_requires_default() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")

xcode_config(
    name = "foo",
    versions = [":version512"],
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    version = "5.1.2",
)
"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event("default version must be specified");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:758 XcodeConfigTest.testDuplicateAliases_definedVersion
#[test]
fn test_duplicate_aliases_defined_version() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &["5"])
        .add_explicit_version("version5", "5.0", false, &["5"])
        .write(&t.scratch, "xcode/BUILD");

    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event(
        "'5' is registered to multiple labels (@@//xcode:version512, @@//xcode:version5)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:771 XcodeConfigTest.testDuplicateAliases_withinAvailableXcodes
#[test]
fn test_duplicate_aliases_within_available_xcodes() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &["5"])
        .add_remote_version("version5", "5.0", false, &["5"])
        .add_local_version("version5", "5.0", true, &["5"])
        .write(&t.scratch, "xcode/BUILD");

    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event(
        "'5' is registered to multiple labels (@@//xcode:version512, @@//xcode:version5)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:785 XcodeConfigTest.testVersionAliasedToItself
#[test]
fn test_version_aliased_to_itself() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &["5.1.2"])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);

    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "unknown");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:800 XcodeConfigTest.testDuplicateVersionNumbers
#[test]
fn test_duplicate_version_numbers() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &[])
        .add_explicit_version("version5", "5.1.2", false, &["5"])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version=5"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event(
        "'5.1.2' is registered to multiple labels (@@//xcode:version512, @@//xcode:version5)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:814 XcodeConfigTest.testVersionConflictsWithAlias
#[test]
fn test_version_conflicts_with_alias() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &[])
        .add_explicit_version("version5", "5.0", false, &["5.1.2"])
        .write(&t.scratch, "xcode/BUILD");

    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event(
        "'5.1.2' is registered to multiple labels (@@//xcode:version512, @@//xcode:version5)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:827 XcodeConfigTest.testDefaultIosSdkVersion
#[test]
fn test_default_ios_sdk_version() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")

xcode_config(
    name = "foo",
    default = ":version512",
    versions = [
        ":version512",
        ":version64",
    ],
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    default_ios_sdk_version = "7.1",
    version = "5.1.2",
)

xcode_version(
    name = "version64",
    aliases = [
        "6.0",
        "foo",
        "6",
    ],
    default_ios_sdk_version = "43.0",
    version = "6.4",
)
"#,
        ],
    );
    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);

    assert_xcode_version(&mut t, "5.1.2");
    assert_ios_sdk_version(&mut t, "7.1");
    assert_availability(&mut t, "unknown");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:875 XcodeConfigTest.testDefaultSdkVersions
#[test]
fn test_default_sdk_versions() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")

xcode_config(
    name = "foo",
    default = ":version512",
    versions = [
        ":version512",
        ":version64",
    ],
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    default_ios_sdk_version = "101",
    default_macos_sdk_version = "104",
    default_tvos_sdk_version = "103",
    default_watchos_sdk_version = "102",
    version = "5.1.2",
)

xcode_version(
    name = "version64",
    aliases = [
        "6.0",
        "foo",
        "6",
    ],
    default_ios_sdk_version = "43.0",
    version = "6.4",
)
"#,
        ],
    );
    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);

    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "unknown");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);

    assert_sdk_and_minimum_os_versions(
        &mut t,
        &[
            (ApplePlatform::IOS_SIMULATOR, "101"),
            (ApplePlatform::WATCHOS_SIMULATOR, "102"),
            (ApplePlatform::TVOS_SIMULATOR, "103"),
            (ApplePlatform::MACOS, "104"),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:938 XcodeConfigTest.testDefaultSdkVersions_selectedXcode
#[test]
fn test_default_sdk_versions_selected_xcode() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")

xcode_config(
    name = "foo",
    default = ":version512",
    versions = [
        ":version512",
        ":version64",
    ],
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    default_ios_sdk_version = "7.1",
    version = "5.1.2",
)

xcode_version(
    name = "version64",
    aliases = [
        "6.0",
        "foo",
        "6",
    ],
    default_ios_sdk_version = "43",
    default_macos_sdk_version = "46",
    default_tvos_sdk_version = "45",
    default_watchos_sdk_version = "44",
    version = "6.4",
)
"#,
        ],
    );
    t.use_configuration(&["--xcode_version=6", "--xcode_version_config=//xcode:foo"]);

    assert_xcode_version(&mut t, "6.4");
    assert_availability(&mut t, "unknown");
    assert_has_requirements(&mut t, &[REQUIRES_DARWIN, REQUIREMENTS_SET]);

    assert_sdk_and_minimum_os_versions(
        &mut t,
        &[
            (ApplePlatform::IOS_SIMULATOR, "43"),
            (ApplePlatform::WATCHOS_SIMULATOR, "44"),
            (ApplePlatform::TVOS_SIMULATOR, "45"),
            (ApplePlatform::MACOS, "46"),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1001 XcodeConfigTest.testOverrideDefaultSdkVersions
#[test]
fn test_override_default_sdk_versions() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")

xcode_config(
    name = "foo",
    default = ":version512",
    versions = [
        ":version512",
        ":version64",
    ],
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    default_ios_sdk_version = "7.1",
    version = "5.1.2",
)

xcode_version(
    name = "version64",
    aliases = [
        "6.0",
        "foo",
        "6",
    ],
    default_ios_sdk_version = "101",
    default_macos_sdk_version = "104",
    default_tvos_sdk_version = "103",
    default_watchos_sdk_version = "102",
    version = "6.4",
)
"#,
        ],
    );
    t.use_configuration(&[
        "--xcode_version=6",
        "--xcode_version_config=//xcode:foo",
        "--ios_sdk_version=15.3",
        "--watchos_sdk_version=15.4",
        "--tvos_sdk_version=15.5",
        "--macos_sdk_version=15.6",
    ]);

    assert_xcode_version(&mut t, "6.4");
    assert_availability(&mut t, "unknown");
    assert_sdk_and_minimum_os_versions(
        &mut t,
        &[
            (ApplePlatform::IOS_SIMULATOR, "15.3"),
            (ApplePlatform::WATCHOS_SIMULATOR, "15.4"),
            (ApplePlatform::TVOS_SIMULATOR, "15.5"),
            (ApplePlatform::MACOS, "15.6"),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1066 XcodeConfigTest.testXcodeVersionFromStarlarkByAlias
#[test]
fn test_xcode_version_from_starlark_by_alias() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_starlark/BUILD",
        &[r#"load("//test_starlark:r.bzl", "r")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")
load("@build_bazel_apple_support//xcode:xcode_config_alias.bzl", "xcode_config_alias")

xcode_config_alias(name = "a")

xcode_config(
    name = "c",
    default = ":v",
    versions = [":v"],
)

xcode_version(
    name = "v",
    default_ios_sdk_version = "1.0",
    default_macos_sdk_version = "3.0",
    default_tvos_sdk_version = "2.0",
    default_watchos_sdk_version = "4.0",
    version = "0.0",
)

r(name = "r")
"#],
    );
    t.scratch.file(
        "test_starlark/r.bzl",
        &[r#"MyInfo = provider()

def _impl(ctx):
    conf = ctx.attr._xcode[apple_common.XcodeVersionConfig]
    ios = apple_common.platform.ios_simulator
    tvos = apple_common.platform.tvos_simulator
    return MyInfo(
        xcode = conf.xcode_version(),
        ios_sdk = conf.sdk_version_for_platform(ios),
        tvos_sdk = conf.sdk_version_for_platform(tvos),
        macos_min = conf.minimum_os_for_platform_type(
            apple_common.platform_type.macos,
        ),
        watchos_min = conf.minimum_os_for_platform_type(
            apple_common.platform_type.watchos,
        ),
        availability = conf.availability(),
        execution_info = conf.execution_info(),
    )

r = rule(
    implementation = _impl,
    attrs = {"_xcode": attr.label(default = Label("//test_starlark:a"))},
    fragments = ["apple"],
)
"#],
    );

    t.use_configuration(&[
        "--xcode_version_config=//test_starlark:c",
        "--tvos_sdk_version=2.5",
        "--watchos_minimum_os=4.5",
    ]);
    let info = build_provider(
        &mut t,
        "//test_starlark:r",
        "//test_starlark:r.bzl",
        "MyInfo",
    );

    assert_eq!(field_to_string(&info, "xcode"), "0.0");
    assert_eq!(field_to_string(&info, "ios_sdk"), "1.0");
    assert_eq!(field_to_string(&info, "tvos_sdk"), "2.5");
    assert_eq!(field_to_string(&info, "macos_min"), "3.0");
    assert_eq!(field_to_string(&info, "watchos_min"), "4.5");
    assert_eq!(field_to_string(&info, "availability"), "unknown");
    let execution_info_keys = field_map_keys(&info, "execution_info");
    assert!(
        execution_info_keys.iter().any(|k| k == REQUIRES_DARWIN),
        "{execution_info_keys:?}"
    );
    assert!(
        execution_info_keys.iter().any(|k| k == REQUIREMENTS_SET),
        "{execution_info_keys:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1147 XcodeConfigTest.testMutualXcodeFromStarlarkByAlias
#[test]
fn test_mutual_xcode_from_starlark_by_alias() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_starlark/BUILD",
        &[r#"load("//test_starlark:r.bzl", "r")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:available_xcodes.bzl", "available_xcodes")
load("@build_bazel_apple_support//xcode:xcode_config_alias.bzl", "xcode_config_alias")

xcode_config_alias(name = "a")

xcode_config(
    name = "c",
    local_versions = ":local",
    remote_versions = ":remote",
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    version = "5.1.2",
)

xcode_version(
    name = "version84",
    version = "8.4",
)

available_xcodes(
    name = "remote",
    default = ":version512",
    versions = [
        ":version512",
        ":version84",
    ],
)

available_xcodes(
    name = "local",
    default = ":version84",
    versions = [":version84"],
)

r(name = "r")
"#],
    );
    t.scratch.file(
        "test_starlark/r.bzl",
        &[r#"MyInfo = provider()

def _impl(ctx):
    conf = ctx.attr._xcode[apple_common.XcodeVersionConfig]
    ios = apple_common.platform.ios_simulator
    tvos = apple_common.platform.tvos_simulator
    return MyInfo(
        xcode = conf.xcode_version(),
        ios_sdk = conf.sdk_version_for_platform(ios),
        tvos_sdk = conf.sdk_version_for_platform(tvos),
        macos_min = conf.minimum_os_for_platform_type(
            apple_common.platform_type.macos,
        ),
        watchos_min = conf.minimum_os_for_platform_type(
            apple_common.platform_type.watchos,
        ),
        availability = conf.availability(),
        execution_info = conf.execution_info(),
    )

r = rule(
    implementation = _impl,
    attrs = {"_xcode": attr.label(default = Label("//test_starlark:a"))},
    fragments = ["apple"],
)
"#],
    );

    t.use_configuration(&["--xcode_version_config=//test_starlark:c"]);
    let info = build_provider(
        &mut t,
        "//test_starlark:r",
        "//test_starlark:r.bzl",
        "MyInfo",
    );
    let execution_info_keys = field_map_keys(&info, "execution_info");
    assert!(
        execution_info_keys.iter().any(|k| k == REQUIRES_DARWIN),
        "{execution_info_keys:?}"
    );
    assert!(
        execution_info_keys.iter().any(|k| k == REQUIREMENTS_SET),
        "{execution_info_keys:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1239 XcodeConfigTest.testLocalXcodeFromStarlarkByAlias
#[test]
fn test_local_xcode_from_starlark_by_alias() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_starlark/BUILD",
        &[r#"load("//test_starlark:r.bzl", "r")
load("@build_bazel_apple_support//xcode:available_xcodes.bzl", "available_xcodes")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:xcode_config_alias.bzl", "xcode_config_alias")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")

xcode_config_alias(name = "a")

xcode_config(
    name = "c",
    local_versions = ":local",
    remote_versions = ":remote",
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
    ],
    version = "5.1.2",
)

xcode_version(
    name = "version84",
    version = "8.4",
)

available_xcodes(
    name = "remote",
    default = ":version512",
    versions = [":version512"],
)

available_xcodes(
    name = "local",
    default = ":version84",
    versions = [":version84"],
)

r(name = "r")
"#],
    );
    t.scratch.file(
        "test_starlark/r.bzl",
        &[r#"MyInfo = provider()

def _impl(ctx):
    conf = ctx.attr._xcode[apple_common.XcodeVersionConfig]
    ios = apple_common.platform.ios_simulator
    tvos = apple_common.platform.tvos_simulator
    return MyInfo(
        xcode = conf.xcode_version(),
        ios_sdk = conf.sdk_version_for_platform(ios),
        tvos_sdk = conf.sdk_version_for_platform(tvos),
        macos_min = conf.minimum_os_for_platform_type(
            apple_common.platform_type.macos,
        ),
        watchos_min = conf.minimum_os_for_platform_type(
            apple_common.platform_type.watchos,
        ),
        availability = conf.availability(),
    )

r = rule(
    implementation = _impl,
    attrs = {"_xcode": attr.label(default = Label("//test_starlark:a"))},
    fragments = ["apple"],
)
"#],
    );

    t.use_configuration(&["--xcode_version_config=//test_starlark:c"]);
    let info = build_provider(
        &mut t,
        "//test_starlark:r",
        "//test_starlark:r.bzl",
        "MyInfo",
    );

    assert_eq!(field_to_string(&info, "xcode"), "8.4");
    assert_eq!(field_to_string(&info, "availability"), "local");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1326 XcodeConfigTest.testDefaultWithoutVersion
#[test]
fn test_default_without_version() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")

xcode_config(
    name = "foo",
    default = ":version512",
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
        "5.1.2",
    ],
    version = "5.1.2",
)
"#,
        ],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event(
        "default label '@@//xcode:version512' must be contained in versions attribute",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1356 XcodeConfigTest.testVersionDoesNotContainDefault
#[test]
fn test_version_does_not_contain_default() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "xcode/BUILD",
        &[
            r#"load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")

xcode_config(
    name = "foo",
    default = ":version512",
    versions = [":version6"],
)

xcode_version(
    name = "version512",
    aliases = [
        "5",
        "5.1",
        "5.1.2",
    ],
    version = "5.1.2",
)

xcode_version(
    name = "version6",
    version = "6.0",
)
"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event("must be contained in versions attribute");
}

/// Verifies that the --xcode_version_config configuration value can be accessed via the
/// configuration_field() Starlark method and used in a Starlark rule.
// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1392 XcodeConfigTest.testConfigurationFieldForRule
#[test]
fn test_configuration_field_for_rule() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_starlark/provider_grabber.bzl",
        &[r#"def _impl(ctx):
    conf = ctx.attr._xcode_dep[apple_common.XcodeVersionConfig]
    return [conf]

provider_grabber = rule(
    implementation = _impl,
    attrs = {
        "_xcode_dep": attr.label(
            default = configuration_field(
                fragment = "apple",
                name = "xcode_config_label",
            ),
        ),
    },
    fragments = ["apple"],
)
"#],
    );

    t.scratch.file(
        "test_starlark/BUILD",
        &[
            r#"load("//test_starlark:provider_grabber.bzl", "provider_grabber")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")

xcode_config(
    name = "config1",
    default = ":version1",
    versions = [":version1"],
)

xcode_config(
    name = "config2",
    default = ":version2",
    versions = [":version2"],
)

xcode_version(
    name = "version1",
    version = "1.0",
)

xcode_version(
    name = "version2",
    version = "2.0",
)

provider_grabber(name = "provider_grabber")
"#,
        ],
    );

    t.use_configuration(&["--xcode_version_config=//test_starlark:config1"]);
    assert_xcode_version_of(&mut t, "1.0", "//test_starlark:provider_grabber");

    t.use_configuration(&["--xcode_version_config=//test_starlark:config2"]);
    assert_xcode_version_of(&mut t, "2.0", "//test_starlark:provider_grabber");
}

/// Verifies that the --xcode_version_config configuration value can be accessed via the
/// configuration_field() Starlark method and used in a Starlark aspect.
// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1456 XcodeConfigTest.testConfigurationFieldForAspect
#[test]
fn test_configuration_field_for_aspect() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_starlark/provider_grabber.bzl",
        &[r#"def _aspect_impl(target, ctx):
    conf = ctx.attr._xcode_dep[apple_common.XcodeVersionConfig]
    return [conf]

MyAspect = aspect(
    implementation = _aspect_impl,
    attrs = {
        "_xcode_dep": attr.label(
            default = configuration_field(
                fragment = "apple",
                name = "xcode_config_label",
            ),
        ),
    },
    fragments = ["apple"],
)

def _rule_impl(ctx):
    conf = ctx.attr.dep[0][apple_common.XcodeVersionConfig]
    return [conf]

provider_grabber = rule(
    implementation = _rule_impl,
    attrs = {"dep": attr.label_list(
        mandatory = True,
        allow_files = True,
        aspects = [MyAspect],
    )},
)
"#],
    );

    t.scratch.file(
        "test_starlark/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load("//test_starlark:provider_grabber.bzl", "provider_grabber")
load("@build_bazel_apple_support//xcode:xcode_version.bzl", "xcode_version")
load("@build_bazel_apple_support//xcode:xcode_config.bzl", "xcode_config")

xcode_config(
    name = "config1",
    default = ":version1",
    versions = [":version1"],
)

xcode_config(
    name = "config2",
    default = ":version2",
    versions = [":version2"],
)

xcode_version(
    name = "version1",
    version = "1.0",
)

xcode_version(
    name = "version2",
    version = "2.0",
)

java_library(
    name = "fake_lib",
)

provider_grabber(
    name = "provider_grabber",
    dep = [":fake_lib"],
)
"#],
    );

    t.use_configuration(&["--xcode_version_config=//test_starlark:config1"]);
    assert_xcode_version_of(&mut t, "1.0", "//test_starlark:provider_grabber");

    t.use_configuration(&["--xcode_version_config=//test_starlark:config2"]);
    assert_xcode_version_of(&mut t, "2.0", "//test_starlark:provider_grabber");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1539 XcodeConfigTest.testExplicitXcodesModeNoFlag
#[test]
fn test_explicit_xcodes_mode_no_flag() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &["5", "5.1"])
        .add_explicit_version("version64", "6.4", false, &["6.0", "foo", "6"])
        .write(&t.scratch, "xcode/BUILD");
    t.get_configured_target("//xcode:foo");
    assert_xcode_version(&mut t, "5.1.2");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1549 XcodeConfigTest.testExplicitXcodesModeWithFlag
#[test]
fn test_explicit_xcodes_mode_with_flag() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_explicit_version("version512", "5.1.2", true, &["5", "5.1"])
        .add_explicit_version("version64", "6.4", false, &["6.0", "foo", "6"])
        .write(&t.scratch, "xcode/BUILD");
    t.use_configuration(&["--xcode_version=6.4"]);
    t.get_configured_target("//xcode:foo");
    assert_xcode_version(&mut t, "6.4");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1560 XcodeConfigTest.testAvailableXcodesModeNoFlag
#[test]
fn test_available_xcodes_mode_no_flag() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &["5", "5.1"])
        .add_remote_version("version84", "8.4", false, &[])
        .add_local_version("version84", "8.4", true, &[])
        .write(&t.scratch, "xcode/BUILD");

    t.use_configuration(&["--xcode_version_config=//xcode:foo"]);
    t.get_configured_target("//xcode:foo");
    assert_xcode_version(&mut t, "8.4");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1573 XcodeConfigTest.testAvailableXcodeModesDifferentAlias
#[test]
fn test_available_xcode_modes_different_alias() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version5", "5.1", true, &["5"])
        .add_local_version("version5.1.2", "5.1.2", true, &["5"])
        .write(&t.scratch, "xcode/BUILD");
    t.use_configuration(&["--xcode_version=5"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//xcode:foo");
    t.assert_contains_event("Xcode version 5 was selected");
    t.assert_contains_event("This corresponds to local Xcode version 5.1.2");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1586 XcodeConfigTest.testAvailableXcodeModesDifferentAliasFullySpecified
#[test]
fn test_available_xcode_modes_different_alias_fully_specified() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version5", "5.1", true, &["5"])
        .add_local_version("version5.1.2", "5.1.2", true, &["5"])
        .write(&t.scratch, "xcode/BUILD");
    t.use_configuration(&["--xcode_version=5.1.2"]);
    t.get_configured_target("//xcode:foo");
    assert_xcode_version(&mut t, "5.1.2");
    assert_availability(&mut t, "local");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1598 XcodeConfigTest.testAvailableXcodesModeWithFlag
#[test]
fn test_available_xcodes_mode_with_flag() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version512", "5.1.2", true, &["5", "5.1"])
        .add_remote_version("version84", "8.4", false, &[])
        .add_local_version("version84", "8.4", true, &[])
        .write(&t.scratch, "xcode/BUILD");
    t.use_configuration(&["--xcode_version=5.1.2"]);
    t.get_configured_target("//xcode:foo");
    assert_xcode_version(&mut t, "5.1.2");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1610 XcodeConfigTest.testXcodeWithExtensionMatchingRemote
#[test]
fn test_xcode_with_extension_matching_remote() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version0", "0.0", true, &["0.0-unstable"])
        .add_local_version("version84", "8.4", true, &[])
        .write(&t.scratch, "xcode/BUILD");
    t.use_configuration(&[
        "--xcode_version=0.0-unstable",
        "--experimental_include_xcode_execution_requirements=true",
    ]);
    t.get_configured_target("//xcode:foo");

    assert_availability(&mut t, "remote");
    assert_has_requirements_with_values(
        &mut t,
        &[
            (format!("{REQUIRES_XCODE}:0.0"), ""),
            (format!("{REQUIRES_XCODE_LABEL}:unstable"), ""),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1627 XcodeConfigTest.testXcodeVersionWithExtensionMatchingRemoteAndLocal
#[test]
fn test_xcode_version_with_extension_matching_remote_and_local() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version0.x", "0.0", true, &["0.0-unstable"])
        .add_local_version("version0", "0.0", true, &["0.0", "0.0.1"])
        .write(&t.scratch, "xcode/BUILD");
    t.use_configuration(&[
        "--xcode_version=0.0-unstable",
        "--experimental_include_xcode_execution_requirements=true",
    ]);
    t.get_configured_target("//xcode:foo");

    assert_availability(&mut t, "remote");
    assert_has_requirements_with_values(
        &mut t,
        &[
            (format!("{REQUIRES_XCODE}:0.0"), ""),
            (format!("{REQUIRES_XCODE_LABEL}:unstable"), ""),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/objc/XcodeConfigTest.java:1644 XcodeConfigTest.testXcodeVersionWithNoExtension
#[test]
fn test_xcode_version_with_no_extension() {
    let mut t = BuildViewTestCase::new();
    BuildFileBuilder::default()
        .add_remote_version("version00-remote", "0.0", true, &["0.0", "0.0-beta"])
        .add_local_version("version00", "0.0", true, &["0.0"])
        .write(&t.scratch, "xcode/BUILD");
    t.use_configuration(&[
        "--xcode_version=0.0",
        "--experimental_include_xcode_execution_requirements=true",
    ]);
    t.get_configured_target("//xcode:foo");

    assert_availability(&mut t, "both");
    assert_has_requirements_with_values(&mut t, &[(format!("{REQUIRES_XCODE}:0.0"), "")]);
    let no_label = format!("{REQUIRES_XCODE_LABEL}:");
    assert_does_not_have_requirements(&mut t, &[no_label.as_str()]);
}
