//! Ports of `skyframe/config/ParsedFlagsValue.java` and `skyframe/config/NativeAndStarlarkFlags.java`:
//! a list of command-line style flags (`--compilation_mode=dbg`, `--//custom/starlark:flag=foo`)
//! parsed into native and Starlark option values, and the merge of those values into a
//! `BuildOptions` (platform-based flags, platform mappings).
//!
//! The function computing a [`ParsedFlagsKey`] (`ParsedFlagsFunction`) needs package loading and
//! the Starlark options parser; it lives in `blaze_sky_analysis::parsed_flags_function`.

use std::collections::BTreeMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use blaze_cmdline::{Label, LabelPackageContext, RepositoryMapping};
use blaze_options::{OptionsParser, OptionsParsingException, Value};
use blaze_skyframe::{FunctionHermeticity, Key, SkyFunctionName};
use indexmap::IndexMap;

use crate::build_configuration_key::BuildConfigurationKey;
use crate::build_options::{BuildOptions, BuildOptionsBuilder, StarlarkOptionValue};
use crate::fragment_options_class::FragmentOptionsClass;

// PORT: skipped (rust-idiom, serialization): a struct key (its SkyFunctionName is the registered function; no interning) and no remote analysis caching (deserialization is not ported): ParsedFlagsValue.Key.functionName, ParsedFlagsValue.Key.getSkyKeyInterner, ParsedFlagsValue.createForDeserialization
// Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:47 ParsedFlagsValue.Key
/// Key for [`ParsedFlagsValue`] based on the raw flags.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ParsedFlagsKey {
    raw_flags: Vec<String>,
    package_context: LabelPackageContext,
    include_default_values: bool,
    /// `ImmutableMap<String, Label>` (insertion order).
    flag_alias_mappings: Vec<(String, Label)>,
}

impl ParsedFlagsKey {
    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:69 ParsedFlagsValue.Key.create
    /// Returns a new key for the given command-line flags, such as `--compilation_mode=bdg` or
    /// `--//custom/starlark:flag=23`.
    pub fn create(
        raw_flags: Vec<String>,
        package_context: LabelPackageContext,
        flag_alias_mappings: Vec<(String, Label)>,
    ) -> ParsedFlagsKey {
        Self::create_with_defaults(raw_flags, package_context, false, flag_alias_mappings)
    }

    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:81 ParsedFlagsValue.Key.create
    pub fn create_with_defaults(
        raw_flags: Vec<String>,
        package_context: LabelPackageContext,
        include_default_values: bool,
        flag_alias_mappings: Vec<(String, Label)>,
    ) -> ParsedFlagsKey {
        ParsedFlagsKey {
            raw_flags,
            package_context,
            include_default_values,
            flag_alias_mappings,
        }
    }

    pub fn raw_flags(&self) -> &[String] {
        &self.raw_flags
    }

    pub fn package_context(&self) -> &LabelPackageContext {
        &self.package_context
    }

    pub fn include_default_values(&self) -> bool {
        self.include_default_values
    }

    pub fn flag_alias_mappings(&self) -> &[(String, Label)] {
        &self.flag_alias_mappings
    }
}

impl fmt::Debug for ParsedFlagsKey {
    // Java: the record's toString.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Key[rawFlags=[{}], packageContext={:?}, includeDefaultValues={}, flagAliasMappings={{{}}}]",
            self.raw_flags.join(", "),
            self.package_context,
            self.include_default_values,
            self.flag_alias_mappings
                .iter()
                .map(|(k, v)| format!("{}={}", k, v))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

impl Key for ParsedFlagsKey {
    type Value = ParsedFlagsValue;
    const FUNCTION: SkyFunctionName = SkyFunctionName("PARSED_FLAGS");
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:114 SkyFunctions.PARSED_FLAGS (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    /// Java: the flags only (`NativeAndStarlarkFlags`, an AutoValue), not the parsing result. PORT: the options classes are compared in order (Java: a set); they come from the server's fragment registry, so only a reordering differs, and then Rust does not prune.
    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:226 ParsedFlagsValue.equals
    fn values_equal(old: &ParsedFlagsValue, new: &ParsedFlagsValue) -> bool {
        old == new
    }
}

// Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:33 NativeAndStarlarkFlags
/// Container for storing a set of native and Starlark flag settings in separate buckets.
///
/// This is necessary because native and Starlark flags are parsed with different logic.
// Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:57 NativeAndStarlarkFlags.builder
// PORT: the AutoValue builder is the struct literal (`..Default::default()`); its setters are the
// fields.
// Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:53 NativeAndStarlarkFlags.Builder.build
#[derive(Clone, Default)]
pub struct NativeAndStarlarkFlags {
    /// The native flags from a given set of flags, in the format `[--flag=value]` or
    /// `["--flag", "value"]`.
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:40 NativeAndStarlarkFlags.Builder.nativeFlags
    pub native_flags: Vec<String>,
    /// The Starlark flags from a given set of flags, mapped to the correct converted data type.
    /// If a Starlark flag is explicitly set to the default value it should still appear in this
    /// map so that consumers can properly handle the flag.
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:42 NativeAndStarlarkFlags.Builder.starlarkFlags
    pub starlark_flags: BTreeMap<String, StarlarkOptionValue>,
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:44 NativeAndStarlarkFlags.Builder.scopesAttributes
    pub scopes_attributes: BTreeMap<String, String>,
    // TODO: https://github.com/bazelbuild/bazel/issues/22365 - Improve looking up Starlark flag
    // option definitions and do not store this.
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:46 NativeAndStarlarkFlags.Builder.starlarkFlagDefaults
    /// `ImmutableMap.copyOf` of the Starlark options parser's `LinkedHashMap`: insertion order
    /// (oracle: `starlarkFlagDefaults={//pfv:sg=e, //pfv:sf=d}` for the flags `--//pfv:sg=y
    /// --//pfv:sf=x`), unlike `starlarkFlags` and `scopesAttributes` (copies of `TreeMap`s).
    // Java: com/google/devtools/build/lib/runtime/StarlarkOptionsParser.java:124 StarlarkOptionsParser.buildSettingDefaults
    pub starlark_flag_defaults: IndexMap<String, StarlarkOptionValue>,
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:48 NativeAndStarlarkFlags.Builder.optionsClasses
    pub options_classes: Vec<FragmentOptionsClass>,
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:51 NativeAndStarlarkFlags.Builder.repoMapping
    pub repo_mapping: Option<RepositoryMapping>,
}

impl NativeAndStarlarkFlags {
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:90 NativeAndStarlarkFlags.parse
    pub fn parse(&self) -> Result<OptionsParser, OptionsParsingException> {
        let classes: Vec<_> = self
            .options_classes
            .iter()
            .map(|c| c.options_class())
            .collect();
        let mut builder = OptionsParser::builder()
            .options_classes(&classes)
            // We need the ability to re-map internal options in the mappings file.
            .ignore_internal_options(false);
        if let Some(repo_mapping) = &self.repo_mapping {
            builder = builder.with_conversion_context(Arc::new(repo_mapping.clone()));
        }
        let mut parser = builder
            .build()
            .unwrap_or_else(|e| panic!("{}", e.get_message()));
        parser.parse_list(self.native_flags.clone())?;
        parser.set_starlark_options(
            self.starlark_flags
                .iter()
                .map(|(name, value)| (name.clone(), Value::new(value.clone())))
                .collect(),
        );
        parser.set_scopes_attributes(self.scopes_attributes.clone());
        Ok(parser)
    }
}

/// Java `Map.equals` of two `ImmutableMap<String, Object>` of Starlark values (order-insensitive).
fn starlark_maps_equal(
    a: &BTreeMap<String, StarlarkOptionValue>,
    b: &BTreeMap<String, StarlarkOptionValue>,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, v)| b.get(k).is_some_and(|other| v.java_equals(other)))
}

/// [`starlark_maps_equal`] of two insertion-ordered maps.
fn starlark_index_maps_equal(
    a: &IndexMap<String, StarlarkOptionValue>,
    b: &IndexMap<String, StarlarkOptionValue>,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, v)| b.get(k).is_some_and(|other| v.java_equals(other)))
}

impl PartialEq for NativeAndStarlarkFlags {
    // Java: the AutoValue equals.
    fn eq(&self, other: &Self) -> bool {
        self.native_flags == other.native_flags
            && starlark_maps_equal(&self.starlark_flags, &other.starlark_flags)
            && self.scopes_attributes == other.scopes_attributes
            && starlark_index_maps_equal(
                &self.starlark_flag_defaults,
                &other.starlark_flag_defaults,
            )
            && self.options_classes.len() == other.options_classes.len()
            && self
                .options_classes
                .iter()
                .zip(&other.options_classes)
                .all(|(a, b)| std::ptr::eq(*a, *b))
            && self.repo_mapping == other.repo_mapping
    }
}

impl Eq for NativeAndStarlarkFlags {}

impl Hash for NativeAndStarlarkFlags {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Values without a Rust `Hash` (Starlark values) are left out; equal values still hash
        // equally.
        self.native_flags.hash(state);
        for k in self.starlark_flags.keys() {
            k.hash(state);
        }
        self.scopes_attributes.hash(state);
    }
}

/// `AbstractMap.toString` of a map of Starlark values: `{k=v, k2=v2}` in the map's order.
// Java (JDK): java/util/AbstractMap.java AbstractMap.toString
fn java_starlark_map_to_string<'a>(
    entries: impl Iterator<Item = (&'a String, &'a StarlarkOptionValue)>,
) -> String {
    let entries: Vec<String> = entries
        .map(|(k, v)| format!("{}={}", k, v.java_to_string()))
        .collect();
    format!("{{{}}}", entries.join(", "))
}

impl fmt::Debug for NativeAndStarlarkFlags {
    /// The AutoValue `toString`: every property in declaration order (`NativeAndStarlarkFlags`'s
    /// abstract getters), `null` for an absent `repoMapping`. Oracle (`dump --skyframe=value`,
    /// the PARSED_FLAGS and PLATFORM values of a platform with `flags`):
    /// `NativeAndStarlarkFlags{nativeFlags=[--compilation_mode=dbg], starlarkFlags={//pfv:sf=x,
    /// //pfv:sg=y}, scopesAttributes={//pfv:sf=DEFAULT, //pfv:sg=DEFAULT},
    /// starlarkFlagDefaults={//pfv:sg=e, //pfv:sf=d}, optionsClasses=[class ..., ...],
    /// repoMapping=RepositoryMapping{...}}`.
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:70 NativeAndStarlarkFlags.nativeFlags
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:77 NativeAndStarlarkFlags.starlarkFlags
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:79 NativeAndStarlarkFlags.scopesAttributes
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:83 NativeAndStarlarkFlags.starlarkFlagDefaults
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:85 NativeAndStarlarkFlags.optionsClasses
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:88 NativeAndStarlarkFlags.repoMapping
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scopes: Vec<String> = self
            .scopes_attributes
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let options_classes: Vec<String> = self
            .options_classes
            .iter()
            .map(|c| format!("{c:?}"))
            .collect();
        write!(
            f,
            "NativeAndStarlarkFlags{{nativeFlags=[{}], starlarkFlags={}, scopesAttributes={{{}}}, starlarkFlagDefaults={}, optionsClasses=[{}], repoMapping=",
            self.native_flags.join(", "),
            java_starlark_map_to_string(self.starlark_flags.iter()),
            scopes.join(", "),
            java_starlark_map_to_string(self.starlark_flag_defaults.iter()),
            options_classes.join(", "),
        )?;
        match &self.repo_mapping {
            Some(repo_mapping) => write!(f, "{repo_mapping}}}"),
            None => f.write_str("null}"),
        }
    }
}

// Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:42 ParsedFlagsValue
/// Stores the `OptionsParsingResult` from `ParsedFlagsFunction`.
pub struct ParsedFlagsValue {
    flags: NativeAndStarlarkFlags,
    parsing_result: OptionsParser,
    /// PORT: Java's `LoadingCache` has weak keys, compared by identity (`weakKeys()`): an entry
    /// lives as long as its source `BuildOptions` object. Rust has no object identity to key
    /// on, so the key is the source's checksum, and the entries live as long as this value.
    /// A hit cannot return a wrong merge: `mergeWithImpl` reads only the source's contents
    /// (`source.toBuilder()`: its fragment options, Starlark options and scopes), and the
    /// checksum (BuildOptions.java:180) is a SHA-256 fingerprint of exactly those: each
    /// fragment's `cacheKey` (its Java class name and every option value; the options structs
    /// have one field per option), the Starlark options map (user-defined flags included) and
    /// the scopes. Two sources with equal checksums are equal by Java's own
    /// `BuildOptions.equals` (BuildOptions.java:273, checksum equality), so the merge of one is
    /// the merge of the other. Memory: the entries live as long as this value (in Java, as
    /// long as each source).
    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:119 ParsedFlagsValue.mergeCache
    merge_cache: parking_lot::Mutex<std::collections::HashMap<String, BuildConfigurationKey>>,
}

impl ParsedFlagsValue {
    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:101 ParsedFlagsValue.parseAndCreate
    pub fn parse_and_create(
        flags: NativeAndStarlarkFlags,
    ) -> Result<ParsedFlagsValue, OptionsParsingException> {
        let parsing_result = flags.parse()?;
        Ok(ParsedFlagsValue {
            flags,
            parsing_result,
            merge_cache: Default::default(),
        })
    }

    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:127 ParsedFlagsValue.parsingResult
    pub fn parsing_result(&self) -> &OptionsParser {
        &self.parsing_result
    }

    pub fn flags(&self) -> &NativeAndStarlarkFlags {
        &self.flags
    }

    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:161 ParsedFlagsValue.mergeWith
    /// Returns a new `BuildConfigurationKey` with options containing all flags from the given
    /// `BuildOptions` with `parsing_result()` merged in.
    ///
    /// The merging logic is as follows:
    ///
    /// - For native flags, only the fragments in the original `BuildOptions` are kept.
    /// - Any native flags in this instance, for fragments that are kept, are set to the value
    ///   from this instance.
    /// - All Starlark flags from the original `BuildOptions` are kept, then all Starlark options
    ///   from this instance are added, along with the scope from their parsed `scope` attribute
    ///   when known.
    /// - Any Starlark flags which are present in both, the value from this instance is kept.
    /// - Any Starlark flags set back to their default value are removed, along with their scope.
    ///
    /// To preserve fragment trimming, this method will not expand the set of included native
    /// fragments from the original `BuildOptions`.
    pub fn merge_with(&self, source: &BuildOptions) -> BuildConfigurationKey {
        // mergeCache.get(source)
        let key = source.checksum().to_owned();
        if let Some(cached) = self.merge_cache.lock().get(&key) {
            return cached.clone();
        }
        let merged = self.merge_with_impl(source);
        self.merge_cache.lock().entry(key).or_insert(merged).clone()
    }

    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:165 ParsedFlagsValue.mergeWithImpl
    fn merge_with_impl(&self, source: &BuildOptions) -> BuildConfigurationKey {
        let mut builder = source.to_builder();

        // Handle native options.
        for option_value in self.parsing_result.all_option_values() {
            let option_definition = option_value.get_option_definition();
            // All options obtained from an options parser are guaranteed to have been defined in
            // an FragmentOptions class.
            let Some(fragment) =
                builder.get_fragment_options_by_type_id(option_definition.declaring_class_id())
            else {
                // Preserve trimming by ignoring fragments not present in the original options.
                continue;
            };
            Self::update_option_value(fragment, &option_value);
        }

        // Merge Starlark options. The scope info from the source options is already in the
        // builder, copied by source.toBuilder(). Add the scope info from this instance's parsed
        // scope attributes on top of it, then merge the values: flags reset to their default
        // value are removed by removeStarlarkOption, which also deletes the scope info just
        // added.
        builder.add_scope_type_map(BuildOptions::convert_scopes_attributes(
            self.parsing_result.get_scopes_attributes(),
            self.parsing_result.get_starlark_options(),
        ));
        for (name, value) in self.parsing_result.get_starlark_options() {
            self.update_starlark_flag(
                &mut builder,
                name,
                StarlarkOptionValue::from_option_value(value),
            );
        }

        BuildConfigurationKey::create(Arc::new(builder.build()))
    }

    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:198 ParsedFlagsValue.updateOptionValue
    fn update_option_value(
        fragment: &mut dyn blaze_options::definition::OptionsBase,
        option_value: &blaze_options::value_description::OptionValueDescription,
    ) {
        // TODO: https://github.com/bazelbuild/bazel/issues/22453 - This will completely overwrite
        //  accumulating flags, which is almost certainly not what users want. Instead this should
        //  intelligently merge options.
        let value = option_value.get_value();
        let option_definition = option_value.get_option_definition();
        if option_definition.set_value(fragment, value).is_err() {
            panic!(
                "IllegalStateException: Could not set option {}",
                option_definition.get_option_name()
            );
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:209 ParsedFlagsValue.updateStarlarkFlag
    fn update_starlark_flag(
        &self,
        builder: &mut BuildOptionsBuilder,
        raw_flag_name: &str,
        raw_flag_value: StarlarkOptionValue,
    ) {
        let flag_name = Label::parse_canonical_unchecked(raw_flag_name);
        // If the known default value is the same as the new value, unset it.
        if self.is_starlark_flag_set_to_default(raw_flag_name, &raw_flag_value) {
            builder.remove_starlark_option(&flag_name);
        } else {
            builder.add_starlark_option(flag_name, raw_flag_value);
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:220 ParsedFlagsValue.isStarlarkFlagSetToDefault
    fn is_starlark_flag_set_to_default(
        &self,
        raw_flag_name: &str,
        raw_flag_value: &StarlarkOptionValue,
    ) -> bool {
        self.flags
            .starlark_flag_defaults
            .get(raw_flag_name)
            .is_some_and(|default_val| default_val.java_equals(raw_flag_value))
    }
}

impl PartialEq for ParsedFlagsValue {
    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:226 ParsedFlagsValue.equals
    fn eq(&self, other: &Self) -> bool {
        self.flags == other.flags
    }
}

impl Eq for ParsedFlagsValue {}

impl Hash for ParsedFlagsValue {
    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:237 ParsedFlagsValue.hashCode
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.flags.hash(state);
    }
}

impl fmt::Debug for ParsedFlagsValue {
    /// `parsingResult` is the `OptionsParser` that `NativeAndStarlarkFlags.parse` returns
    /// (NativeAndStarlarkFlags.java:90-101); `OptionsParser` has no `toString`, so Java prints
    /// `Object.toString()`: `com.google.devtools.common.options.OptionsParser@<identity hash>`
    /// (oracle: `...OptionsParser@2b33e274`).
    /// PORT: the digits are a stand-in: Java's identity hash differs between runs; Blaze derives
    /// it from the parser's address ([`identity_hash_code`]), fixed for the value's life.
    // Java: com/google/devtools/build/lib/skyframe/config/ParsedFlagsValue.java:242 ParsedFlagsValue.toString
    // Java: com/google/devtools/build/lib/skyframe/config/NativeAndStarlarkFlags.java:90 NativeAndStarlarkFlags.parse
    // Java (JDK): java/lang/Object.java Object.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ParsedFlagsValue{{flags={:?}, parsingResult=com.google.devtools.common.options.OptionsParser@{:x}}}",
            self.flags,
            identity_hash_code(&self.parsing_result as *const OptionsParser as *const ())
        )
    }
}

/// `System.identityHashCode`: Java assigns it per object and per run; Blaze derives it from the
/// object's address, as blaze_sky_loading's `debug_print` and blaze_sky_top's
/// `IncludeScannerLifecycleListener` do, so it is fixed for the object's life and differs
/// between objects.
// Java (JDK): java/lang/Object.java Object.hashCode
fn identity_hash_code(address: *const ()) -> u32 {
    let address = address as usize as u64;
    ((address >> 4) ^ (address >> 36)) as u32 & 0x7fff_ffff
}
