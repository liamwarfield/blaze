//! Port of `analysis/config/StarlarkDefinedConfigTransition.java` (the loading-phase parts:
//! construction, setting canonicalization, identity, repr). `evaluate` belongs to analysis (W4).

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::hash::Hash;
use std::sync::Arc;
use std::sync::OnceLock;

use allocative::Allocative;
use blaze_cmdline::Label;
use blaze_cmdline::LabelPackageContext;
use blaze_cmdline::RepositoryMapping;
use blaze_cmdline::label_constants::COMMAND_LINE_OPTION_PACKAGE_IDENTIFIER;
use blaze_cmdline::label_constants::COMMAND_LINE_OPTION_PREFIX;
use blaze_starlark::Location;
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::heap_stamp::HeapStamp;
use blaze_util::hash_codes::{boolean_hash_code, string_hash_code};
use starlark::any::ProvidesStaticType;
use starlark::coerce::Coerce;
use starlark::collections::StarlarkHasher;
use starlark::starlark_complex_value;
use starlark::values::Freeze;
use starlark::values::FreezeResult;
use starlark::values::Freezer;
use starlark::values::FrozenValue;
use starlark::values::NoSerialize;
use starlark::values::StarlarkValue;
use starlark::values::Trace;
use starlark::values::Value;
use starlark::values::ValueLifetimeless;
use starlark::values::ValueLike;
use starlark::values::starlark_value;

/// Java `StarlarkDefinedConfigTransition.Settings`.
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:81 StarlarkDefinedConfigTransition.Settings
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Settings {
    /// Build settings that are read by a transition.
    Inputs,
    /// Build settings that are written by a transition.
    Outputs,
    /// Build settings that are read and/or written by a transition.
    InputsAndOutputs,
}

impl fmt::Display for Settings {
    // Java enum toString: the constant name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Settings::Inputs => "INPUTS",
            Settings::Outputs => "OUTPUTS",
            Settings::InputsAndOutputs => "INPUTS_AND_OUTPUTS",
        })
    }
}

/// Which subclass of `StarlarkDefinedConfigTransition` this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Allocative)]
pub enum TransitionKind {
    /// Java `RegularTransition` (`transition()`).
    Regular,
    /// Java `ExecTransition` (`exec_transition()`, builtins only).
    Exec,
    /// Java `AnalysisTestTransition` (`analysis_test_transition()`).
    AnalysisTest,
}

/// The immutable, non-Starlark part of a transition.
#[derive(Debug, PartialEq, Eq)]
pub struct TransitionData {
    pub kind: TransitionKind,
    /// Canonicalized setting -> setting as given (Java `ImmutableSortedMap`, by label).
    pub inputs_canonicalized_to_given: BTreeMap<Label, String>,
    pub outputs_canonicalized_to_given: BTreeMap<Label, String>,
    pub parent_label: Label,
    pub location: Location,
    pub package_context: LabelPackageContext,
    /// `RegularTransition.semantics` (`ExecTransition` is its subclass): the semantics of the
    /// thread that called `transition()`, used for the thread that runs the implementation.
    /// `None` for an `AnalysisTestTransition`, which has no implementation.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:381 RegularTransition.semantics
    pub semantics: Option<Arc<StarlarkSemantics>>,
}

/// Errors of transition construction (Java `EvalException` from the constructor).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TransitionError(pub String);

// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:133 StarlarkDefinedConfigTransition.canonicalizeSetting
fn canonicalize_setting(
    setting: &str,
    repo_mapping: &RepositoryMapping,
    parent_label: &Label,
) -> Result<Label, blaze_cmdline::LabelSyntaxException> {
    // native options
    if setting.starts_with(COMMAND_LINE_OPTION_PREFIX) {
        return Label::parse_canonical(setting);
    }
    Label::parse_with_package_context(
        setting,
        &LabelPackageContext::of(parent_label.get_package_identifier(), repo_mapping.clone()),
    )
}

// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:153 StarlarkDefinedConfigTransition.getCanonicalizedSettings
fn get_canonicalized_settings(
    repo_mapping: &RepositoryMapping,
    parent_label: &Label,
    settings: &[String],
    disallowed_options: &[String],
    inputs_or_outputs: Settings,
) -> Result<BTreeMap<Label, String>, TransitionError> {
    // PORT: Java fills a HashMap and copies it to an ImmutableSortedMap; only the sorted map is
    // observable.
    let mut canonicalized_to_given: BTreeMap<Label, String> = BTreeMap::new();
    for setting in settings {
        let canonicalized_setting = canonicalize_setting(setting, repo_mapping, parent_label)
            .map_err(|_| {
                TransitionError(format!(
                    "Malformed label in transition {inputs_or_outputs} parameter: '{setting}'"
                ))
            })?;
        if *canonicalized_setting.get_package_identifier()
            == *COMMAND_LINE_OPTION_PACKAGE_IDENTIFIER
        {
            let option_name = canonicalized_setting.get_name();
            if disallowed_options.iter().any(|o| o == option_name) {
                return Err(TransitionError(format!(
                    "Option '{option_name}' is not allowed in transitions {inputs_or_outputs}."
                )));
            }
        }
        if let Some(previous_setting) =
            canonicalized_to_given.insert(canonicalized_setting.clone(), setting.clone())
        {
            return Err(TransitionError(format!(
                "Transition declares duplicate build setting '{canonicalized_setting}' in \
                 {inputs_or_outputs} (specified as '{setting}' and '{previous_setting}')"
            )));
        }
    }
    Ok(canonicalized_to_given)
}

impl TransitionData {
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:101 StarlarkDefinedConfigTransition.<init>
    fn new(
        kind: TransitionKind,
        inputs: &[String],
        outputs: &[String],
        repo_mapping: &RepositoryMapping,
        parent_label: Label,
        location: Location,
        disallowed_options: &[String],
        semantics: Option<Arc<StarlarkSemantics>>,
    ) -> Result<TransitionData, TransitionError> {
        let package_context =
            LabelPackageContext::of(parent_label.get_package_identifier(), repo_mapping.clone());
        let outputs_canonicalized_to_given = get_canonicalized_settings(
            repo_mapping,
            &parent_label,
            outputs,
            disallowed_options,
            Settings::Outputs,
        )?;
        let inputs_canonicalized_to_given = get_canonicalized_settings(
            repo_mapping,
            &parent_label,
            inputs,
            disallowed_options,
            Settings::Inputs,
        )?;
        Ok(TransitionData {
            kind,
            inputs_canonicalized_to_given,
            outputs_canonicalized_to_given,
            parent_label,
            location,
            package_context,
            semantics,
        })
    }

    /// Java `getInputs()`: the given forms, in canonical order.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:198 StarlarkDefinedConfigTransition.getInputs
    pub fn get_inputs(&self) -> Vec<String> {
        self.inputs_canonicalized_to_given
            .values()
            .cloned()
            .collect()
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:210 StarlarkDefinedConfigTransition.getOutputs
    pub fn get_outputs(&self) -> Vec<String> {
        self.outputs_canonicalized_to_given
            .values()
            .cloned()
            .collect()
    }
}

/// A configuration transition defined in Starlark (Java `StarlarkDefinedConfigTransition`), the
/// value of `transition()`, `exec_transition()` and `analysis_test_transition()`.
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:75 StarlarkDefinedConfigTransition
#[derive(Debug, Trace, ProvidesStaticType, NoSerialize, Allocative)]
#[repr(C)]
pub struct StarlarkDefinedConfigTransitionGen<V: ValueLifetimeless> {
    /// Java `RegularTransition.impl` (None for analysis-test transitions).
    impl_: Option<V>,
    /// Java `AnalysisTestTransition.changedSettings` (given setting -> value).
    changed_settings: Vec<(String, V)>,
    #[trace(unsafe_ignore)]
    #[allocative(skip)]
    data: Arc<TransitionData>,
    /// The liveness stamp of the frozen heap this object is on (debug builds): that of the
    /// module that was executing when `transition()` made it, wherever the function calling
    /// `transition()` was defined (the object is allocated on the executing module's heap).
    // PORT: no Java counterpart (decision D7, `blaze_starlark::heap_stamp`). The caller reads
    // `heap_stamp::current`, which BZL_LOAD and a BUILD file's evaluation
    // (`blaze_starlark::eval::exec_build_module`, `heap_stamp::begin_module`) set for the module
    // they execute; an object made on a thread executing no module (an analysis thread, through
    // a .bzl function that calls `transition()`) gets `HeapStamp::UNKNOWN`, which checks nothing.
    #[trace(unsafe_ignore)]
    #[allocative(skip)]
    heap_stamp: HeapStamp,
    /// The analysis form of this object (blaze_analysis
    /// `config::transitions::starlark_defined_config_transition_of`), made once, dropped with
    /// the object.
    // PORT: no Java counterpart: Java's analysis uses this object itself. The analysis form's
    // type is in a crate that depends on this one, hence `Any`.
    #[trace(unsafe_ignore)]
    #[allocative(skip)]
    converted: OnceLock<Arc<dyn Any + Send + Sync>>,
}

starlark_complex_value!(pub StarlarkDefinedConfigTransition);

// SAFETY: `repr(C)` and FrozenValue/Value have the same layout.
unsafe impl<'v> Coerce<StarlarkDefinedConfigTransitionGen<Value<'v>>>
    for StarlarkDefinedConfigTransitionGen<FrozenValue>
{
}

impl<'v> Freeze for StarlarkDefinedConfigTransition<'v> {
    type Frozen = FrozenStarlarkDefinedConfigTransition;
    fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenStarlarkDefinedConfigTransition> {
        Ok(StarlarkDefinedConfigTransitionGen {
            impl_: match self.impl_ {
                Some(v) => Some(v.freeze(freezer)?),
                None => None,
            },
            changed_settings: self
                .changed_settings
                .into_iter()
                .map(|(k, v)| Ok((k, v.freeze(freezer)?)))
                .collect::<FreezeResult<Vec<_>>>()?,
            data: self.data,
            heap_stamp: self.heap_stamp,
            // Only the frozen form has the accessor, so the slot is still empty here.
            converted: {
                debug_assert!(self.converted.get().is_none(), "converted before freezing");
                OnceLock::new()
            },
        })
    }
}

impl<'v> StarlarkDefinedConfigTransition<'v> {
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:272 StarlarkDefinedConfigTransition.newRegularTransition
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:385 RegularTransition.<init>
    pub fn new_regular_transition(
        impl_: Value<'v>,
        inputs: &[String],
        outputs: &[String],
        semantics: Arc<StarlarkSemantics>,
        parent_label: Label,
        location: Location,
        repo_mapping: &RepositoryMapping,
        disallowed_options: &[String],
        heap_stamp: HeapStamp,
    ) -> Result<Self, TransitionError> {
        Ok(StarlarkDefinedConfigTransitionGen {
            impl_: Some(impl_),
            changed_settings: Vec::new(),
            data: Arc::new(TransitionData::new(
                TransitionKind::Regular,
                inputs,
                outputs,
                repo_mapping,
                parent_label,
                location,
                disallowed_options,
                Some(semantics),
            )?),
            heap_stamp,
            converted: OnceLock::new(),
        })
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:286 StarlarkDefinedConfigTransition.newExecTransition
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:758 ExecTransition.<init>
    pub fn new_exec_transition(
        impl_: Value<'v>,
        inputs: &[String],
        outputs: &[String],
        semantics: Arc<StarlarkSemantics>,
        parent_label: Label,
        location: Location,
        repo_mapping: &RepositoryMapping,
        disallowed_options: &[String],
        heap_stamp: HeapStamp,
    ) -> Result<Self, TransitionError> {
        Ok(StarlarkDefinedConfigTransitionGen {
            impl_: Some(impl_),
            changed_settings: Vec::new(),
            data: Arc::new(TransitionData::new(
                TransitionKind::Exec,
                inputs,
                outputs,
                repo_mapping,
                parent_label,
                location,
                disallowed_options,
                Some(semantics),
            )?),
            heap_stamp,
            converted: OnceLock::new(),
        })
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:300 StarlarkDefinedConfigTransition.newAnalysisTestTransition
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:315 AnalysisTestTransition.<init>
    pub fn new_analysis_test_transition(
        changed_settings: Vec<(String, Value<'v>)>,
        repo_mapping: &RepositoryMapping,
        parent_label: Label,
        location: Location,
        disallowed_options: &[String],
        heap_stamp: HeapStamp,
    ) -> Result<Self, TransitionError> {
        let outputs: Vec<String> = changed_settings.iter().map(|(k, _)| k.clone()).collect();
        Ok(StarlarkDefinedConfigTransitionGen {
            impl_: None,
            changed_settings,
            data: Arc::new(TransitionData::new(
                TransitionKind::AnalysisTest,
                &[],
                &outputs,
                repo_mapping,
                parent_label,
                location,
                disallowed_options,
                None,
            )?),
            heap_stamp,
            converted: OnceLock::new(),
        })
    }
}

impl<'v, V: ValueLike<'v>> StarlarkDefinedConfigTransitionGen<V> {
    pub fn data(&self) -> &Arc<TransitionData> {
        &self.data
    }

    /// The liveness stamp of the heap this object is on (see the field).
    // PORT: no Java counterpart (decision D7).
    pub fn heap_stamp(&self) -> HeapStamp {
        self.heap_stamp
    }

    /// Java `isForAnalysisTesting()`.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:192 StarlarkDefinedConfigTransition.isForAnalysisTesting
    pub fn is_for_analysis_testing(&self) -> bool {
        self.data.kind == TransitionKind::AnalysisTest
    }

    /// Java `isExecTransition()`.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:126 StarlarkDefinedConfigTransition.isExecTransition
    pub fn is_exec_transition(&self) -> bool {
        self.data.kind == TransitionKind::Exec
    }

    /// Java `RegularTransition.impl`.
    pub fn get_impl(&self) -> Option<Value<'v>> {
        self.impl_.map(|v| v.to_value())
    }

    /// Java `AnalysisTestTransition.changedSettings`.
    pub fn changed_settings(&self) -> impl Iterator<Item = (&str, Value<'v>)> {
        self.changed_settings
            .iter()
            .map(|(k, v)| (k.as_str(), v.to_value()))
    }

    /// Java `getLocation()`.
    pub fn get_location(&self) -> &Location {
        &self.data.location
    }

    /// `getClass().getName()`.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:311 AnalysisTestTransition
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:379 RegularTransition
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:757 ExecTransition
    fn java_class_name(&self) -> &'static str {
        match self.data.kind {
            TransitionKind::AnalysisTest => {
                "com.google.devtools.build.lib.analysis.config.StarlarkDefinedConfigTransition$AnalysisTestTransition"
            }
            TransitionKind::Regular => {
                "com.google.devtools.build.lib.analysis.config.StarlarkDefinedConfigTransition$RegularTransition"
            }
            TransitionKind::Exec => {
                "com.google.devtools.build.lib.analysis.config.StarlarkDefinedConfigTransition$ExecTransition"
            }
        }
    }

    /// Java `hashCode()`: the `hashCode` field the constructor computes,
    /// `HashCodes.hashObjects(getInputs(), getOutputs(), changedSettings)` for an analysis-test
    /// transition and `HashCodes.hashObjects(getInputs(), getOutputs(), impl)` for the others
    /// (ExecTransition extends RegularTransition). `getInputs()` and `getOutputs()` are the
    /// values of an `ImmutableSortedMap`, an `ImmutableList` (Guava `ImmutableSortedMap.values()`
    /// returns its `valueList`), so they hash as Java lists.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:330 AnalysisTestTransition.<init>
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:399 RegularTransition.<init>
    fn java_hash_code(&self) -> i32 {
        let inputs =
            java_list_hash_code(self.data.get_inputs().iter().map(|s| string_hash_code(s)));
        let outputs =
            java_list_hash_code(self.data.get_outputs().iter().map(|s| string_hash_code(s)));
        let third = match self.impl_ {
            // A StarlarkFunction does not override hashCode: its identity hash.
            Some(impl_) => value_identity_hash_code(impl_.to_value()),
            // `changedSettings` is the Dict itself (ConfigGlobalLibrary.java:127 Dict.cast):
            // Dict.hashCode is `contents.hashCode()` (Dict.java:204), a LinkedHashMap's, the sum
            // over its entries of `key.hashCode() ^ value.hashCode()` (AbstractMap.hashCode,
            // HashMap.Node.hashCode).
            None => {
                let mut sum: i32 = 0;
                for (key, value) in &self.changed_settings {
                    sum = sum.wrapping_add(
                        string_hash_code(key) ^ starlark_java_hash_code(value.to_value()),
                    );
                }
                sum
            }
        };
        blaze_util::hash_codes::hash_objects(&[inputs, outputs, third])
    }
}

/// `List.hashCode()` of the hash codes of the list's elements: `31 * h + e` from 1.
// Java (JDK): java/util/List.java List.hashCode
fn java_list_hash_code(element_hash_codes: impl IntoIterator<Item = i32>) -> i32 {
    element_hash_codes
        .into_iter()
        .fold(1i32, |h, e| h.wrapping_mul(31).wrapping_add(e))
}

/// Java `hashCode()` of the object behind a Starlark value.
fn starlark_java_hash_code(v: Value) -> i32 {
    if let Some(s) = v.unpack_str() {
        // An internal string: one char per byte of its file (StarlarkUtil.java:66
        // `ParserInput.fromLatin1`), each one UTF-16 unit in Java.
        return string_hash_code(s);
    }
    if let Some(b) = v.unpack_bool() {
        return boolean_hash_code(b);
    }
    if let Some(i) = v.unpack_i32() {
        // StarlarkInt.of gives an Int32 for a value in the int range.
        // Java: net/starlark/java/eval/StarlarkInt.java:215 StarlarkInt.Int32.hashCode
        return 0x316c5239i32.wrapping_mul(i) ^ 0x67c4a7d5;
    }
    if let Some(l) = <i64 as starlark::values::UnpackValue>::unpack_value(v)
        .ok()
        .flatten()
    {
        // Java: net/starlark/java/eval/StarlarkInt.java:265 StarlarkInt.Int64.hashCode
        // Java (JDK): java/lang/Long.java Long.hashCode
        let long_hash = (l ^ ((l as u64) >> 32) as i64) as i32;
        return 0x67c4a7d5i32.wrapping_mul(long_hash) ^ 0xee914a1bu32 as i32;
    }
    if let Some(list) = starlark::values::list::ListRef::from_value(v) {
        let hashes: Vec<i32> = list.iter().map(starlark_java_hash_code).collect();
        // Java: net/starlark/java/eval/StarlarkList.java:254 StarlarkList.hashCode
        return 6047i32.wrapping_add(4673i32.wrapping_mul(java_list_hash_code(hashes)));
    }
    if v.get_type() == "int" {
        // Outside the long range: StarlarkInt.Big.
        // Java: net/starlark/java/eval/StarlarkInt.java:305 StarlarkInt.Big.hashCode
        return (0xee914a1bu32 as i32).wrapping_mul(big_integer_hash_code(&v.to_repr()))
            ^ 0x6406918f;
    }
    if let Some(f) = v.downcast_ref::<starlark::values::float::StarlarkFloat>() {
        return starlark_float_hash_code(f.0);
    }
    if let Some(tuple) = starlark::values::tuple::TupleRef::from_value(v) {
        let hashes: Vec<i32> = tuple.iter().map(starlark_java_hash_code).collect();
        // `Arrays.hashCode(elems)` is the List hash; SingletonTuple gives the same.
        // Java: net/starlark/java/eval/RegularTuple.java:55 RegularTuple.hashCode
        // Java: net/starlark/java/eval/SingletonTuple.java:40 SingletonTuple.hashCode
        return 9857i32.wrapping_add(8167i32.wrapping_mul(java_list_hash_code(hashes)));
    }
    if let Some(dict) = starlark::values::dict::DictRef::from_value(v) {
        // `contents.hashCode()`: the sum of `key.hashCode() ^ value.hashCode()`.
        // Java: net/starlark/java/eval/Dict.java:204 Dict.hashCode
        return dict.iter().fold(0i32, |sum, (key, value)| {
            sum.wrapping_add(starlark_java_hash_code(key) ^ starlark_java_hash_code(value))
        });
    }
    if let Some(set) = starlark::values::set::SetRef::from_value(v) {
        // `contents.hashCode()`, a LinkedHashSet's: the sum of the elements' hash codes
        // (AbstractSet.hashCode).
        // Java: net/starlark/java/eval/StarlarkSet.java:211 StarlarkSet.hashCode
        return set
            .iter()
            .fold(0i32, |sum, e| sum.wrapping_add(starlark_java_hash_code(e)));
    }
    if let Some(label) = v.downcast_ref::<blaze_starlark::label::LabelValue>() {
        return label_java_hash_code(label.label());
    }
    if let Some(range) = v.downcast_ref::<starlark::values::range::Range>() {
        return range_list_hash_code(range, v);
    }
    if let Some(transition) = StarlarkDefinedConfigTransition::from_value(v) {
        // The hash the transition computed when it was made.
        return transition.java_hash_code();
    }
    if let Some(info) = blaze_starlark::structs::StarlarkInfo::from_value(v)
        && let Some(schema) = blaze_starlark::structs::provider_schema(info.provider())
    {
        // An instance of a provider with a schema: `Arrays.hashCode(table)`, the table having one
        // slot per field of the provider's sorted schema (StarlarkProvider.java:238), 0 for an
        // unset field. The provider itself is not hashed.
        // A depset field is stored as its NestedSet (StarlarkProvider.java:544-570
        // optimizeField), and NestedSet keeps Object's hashCode, so that slot is an identity hash
        // in Java; here it is the depset value's identity hash: per-run on both sides, and
        // nothing more is claimed for it.
        // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:229 StarlarkInfoWithSchema.hashCode
        return java_list_hash_code(
            schema
                .0
                .iter()
                .map(|field| info.get_field(field).map_or(0, starlark_java_hash_code)),
        );
    }
    if let Some(info) = blaze_starlark::structs::StarlarkInfo::from_value(v) {
        // An instance of struct() or of a provider without a schema: StarlarkInfoNoSchema has no
        // hashCode of its own, so StructImpl's.
        return struct_impl_java_hash_code(info);
    }
    if let Some(hash_code) = blaze_starlark::java_object::java_hash_code(v) {
        // A value whose type ports its hashCode in a crate above this one: struct's provider
        // (BuiltinProvider.hashCode) and an exported StarlarkProvider (StarlarkProvider.hashCode).
        return hash_code;
    }
    // Every other class: Object.hashCode, the identity hash (None too: NoneType has no hashCode
    // of its own, net/starlark/java/eval/NoneType.java:28).
    // PORT: java-identity-hash (see value_identity_hash_code). What Java computes for the other
    // classes a transition can hold, and how far this fallback is from it:
    // - Depset (Depset.java:554, its NestedSet), an unexported StarlarkProvider
    //   (StarlarkProvider.java:506, its identity token), StarlarkFunction
    //   (StarlarkFunction.java:257, a Symbol whose owner holds a BzlLoadValue.Key) and the rule
    //   and macro functions (StarlarkRuleClassFunctions.java:1700, :2016, a Symbol): Java's hash
    //   is itself tied to one object in one run, so the identity hash is the port. A provider
    //   exported from a .bzl loaded for MODULE.bazel or a module extension lands here too
    //   (blaze_packages provider.rs, StarlarkProviderGen::java_hash_code).
    // - SelectorList (SelectorList.java:228, over a Class's hash and the elements),
    //   StarlarkDefinedAspect (StarlarkDefinedAspect.java:459, over its implementation function
    //   and attributes) and Attribute (Attribute.java:1925, over its Type and properties): a
    //   formula over values with one term that changes between runs. The printed number is not
    //   reproducible in Java either, but within one run Java gives two equal values the same
    //   number, and this fallback gives each object its own; two equal but separate such values
    //   in one printed transition would show it.
    value_identity_hash_code(v)
}

/// `StructImpl.hashCode()`: `Objects.hashCode` (Arrays.hashCode) of the provider followed by each
/// field name and its value, the names sorted. `fields()` is in that order (the sorted keys of
/// StarlarkInfoNoSchema.getFieldNames), and a present field is never null.
// Java: com/google/devtools/build/lib/packages/StructImpl.java:122 StructImpl.hashCode
fn struct_impl_java_hash_code(info: &blaze_starlark::structs::StarlarkInfo<'_>) -> i32 {
    let mut hashes = vec![starlark_java_hash_code(info.provider())];
    for (name, value) in info.fields() {
        hashes.push(string_hash_code(name));
        hashes.push(starlark_java_hash_code(value));
    }
    java_list_hash_code(hashes)
}

/// `RangeList.hashCode()`: a constant when empty, the start for one element, else
/// `Objects.hash(start, size, step)`. starlark-rust keeps the range's fields private; its repr
/// (`range(start, stop)` or `range(start, stop, step)`, patch 0099) gives start and step, and
/// `length` the size.
// Java: net/starlark/java/eval/RangeList.java:128 RangeList.hashCode
fn range_list_hash_code(range: &starlark::values::range::Range, v: Value) -> i32 {
    let size = v.length().expect("a range has a length");
    let repr = range.to_string();
    let args: Vec<i32> = repr
        .strip_prefix("range(")
        .and_then(|r| r.strip_suffix(')'))
        .expect("a range's repr is range(...)")
        .split(", ")
        .map(|a| a.parse().expect("a range's repr holds ints"))
        .collect();
    let (start, step) = (args[0], args.get(2).copied().unwrap_or(1));
    match size {
        0 => 234982346,
        // Java (JDK): java/lang/Integer.java Integer.hashCode
        1 => start,
        // Java (JDK): java/util/Objects.java Objects.hash (Arrays.hashCode)
        _ => java_list_hash_code([start, size, step]),
    }
}

/// `Label.hashCode()`: `31 * (31 + name.hashCode()) + packageIdentifier.hashCode()`. The same
/// formulas are ported in blaze_query_engine (java_concurrent_hash_map.rs), which this crate
/// cannot depend on. Public for blaze_packages (the hash of a `BzlLoadValue.Key`).
// Java: com/google/devtools/build/lib/cmdline/Label.java:642 Label.hashCode
// Java: com/google/devtools/build/lib/cmdline/Label.java:651 Label.hashCode(Object, Object)
pub fn label_java_hash_code(label: &Label) -> i32 {
    let result = 31i32.wrapping_add(string_hash_code(label.get_name()));
    31i32
        .wrapping_mul(result)
        .wrapping_add(package_identifier_java_hash_code(
            label.get_package_identifier(),
        ))
}

/// `HashCodes.hashObjects(repository, pkgName)`; `PathFragment.hashCode()` is
/// `normalizedPath.hashCode()` (vfs/PathFragment.java:501).
// Java: com/google/devtools/build/lib/cmdline/PackageIdentifier.java:142 PackageIdentifier.<init>
fn package_identifier_java_hash_code(package_identifier: &blaze_cmdline::PackageIdentifier) -> i32 {
    blaze_util::hash_codes::hash_objects(&[
        repository_name_java_hash_code(package_identifier.get_repository()),
        string_hash_code(package_identifier.get_package_fragment().get_path_string()),
    ])
}

/// `HashCodes.hashObjects(name, contextRepoIfNotVisible, didYouMeanSuffix)`; a null hashes as 0.
// Java: com/google/devtools/build/lib/cmdline/RepositoryName.java:167 RepositoryName.<init>
fn repository_name_java_hash_code(repository_name: &blaze_cmdline::RepositoryName) -> i32 {
    blaze_util::hash_codes::hash_objects(&[
        string_hash_code(repository_name.get_name()),
        repository_name
            .get_context_repo_if_not_visible()
            .map_or(0, repository_name_java_hash_code),
        repository_name
            .get_did_you_mean_suffix()
            .map_or(0, string_hash_code),
    ])
}

/// `StarlarkFloat.hashCode()`: an integral finite value hashes as the StarlarkInt of that value
/// (Int32, Int64 or Big), any other as `Double.hashCode` of its canonical bits.
// Java: net/starlark/java/eval/StarlarkFloat.java:94 StarlarkFloat.hashCode
fn starlark_float_hash_code(v: f64) -> i32 {
    if v.is_finite() && v == v.round_ties_even() {
        if v >= i32::MIN as f64 && v <= i32::MAX as f64 {
            return 0x316c5239i32.wrapping_mul(v as i32) ^ 0x67c4a7d5;
        }
        if v >= -9.223372036854775808e18 && v < 9.223372036854775808e18 {
            let l = v as i64;
            let long_hash = (l ^ ((l as u64) >> 32) as i64) as i32;
            return 0x67c4a7d5i32.wrapping_mul(long_hash) ^ 0xee914a1bu32 as i32;
        }
        // StarlarkInt.ofFiniteDouble: a BigInteger of the exact integral value.
        let digits = format!("{v:.0}");
        return (0xee914a1bu32 as i32).wrapping_mul(big_integer_hash_code(&digits)) ^ 0x6406918f;
    }
    // Double.doubleToLongBits canonicalizes NaN.
    let bits: i64 = if v.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        v.to_bits() as i64
    };
    (bits ^ ((bits as u64) >> 32) as i64) as i32
}

/// `BigInteger.hashCode()` of an integer given in decimal (an optional `-` and digits): over
/// the magnitude's 32-bit words, most significant first, `31 * h + (word & 0xffffffffL)`, times
/// the signum.
// Java (JDK): java/math/BigInteger.java BigInteger.hashCode
fn big_integer_hash_code(decimal: &str) -> i32 {
    let (negative, digits) = match decimal.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, decimal),
    };
    // The magnitude in base 2^32, least significant word first.
    let mut words: Vec<u32> = Vec::new();
    for d in digits.bytes() {
        let mut carry = u64::from(d - b'0');
        for w in words.iter_mut() {
            let x = u64::from(*w) * 10 + carry;
            *w = x as u32;
            carry = x >> 32;
        }
        if carry != 0 {
            words.push(carry as u32);
        }
    }
    let mut h: i32 = 0;
    for w in words.iter().rev() {
        h = h.wrapping_mul(31).wrapping_add(*w as i32);
    }
    let signum = if words.is_empty() {
        0
    } else if negative {
        -1
    } else {
        1
    };
    h.wrapping_mul(signum)
}

/// `System.identityHashCode` of the object behind a Starlark value.
///
/// PORT: java-identity-hash. The address of the value's heap object stands for the identity
/// (blaze_util::java_class::identity_hash_code_of_address). starlark-rust exposes the address
/// only through `Value::identity()`, whose `Hash` writes the (tagged) pointer as one `usize`;
/// [`AddressOf`] takes that word.
fn value_identity_hash_code(v: Value) -> i32 {
    use std::hash::Hash as _;
    let mut address = AddressOf(0);
    v.identity().hash(&mut address);
    blaze_util::java_class::identity_hash_code_of_address(address.0)
}

/// A `Hasher` that keeps the last `usize` written to it (see [`value_identity_hash_code`]).
struct AddressOf(usize);

impl std::hash::Hasher for AddressOf {
    fn finish(&self) -> u64 {
        self.0 as u64
    }

    fn write(&mut self, bytes: &[u8]) {
        // Not reached for a ValueIdentity (its pointer is written with write_usize).
        for b in bytes {
            self.0 = self.0.rotate_left(8) ^ usize::from(*b);
        }
    }

    fn write_usize(&mut self, n: usize) {
        self.0 = n;
    }
}

impl FrozenStarlarkDefinedConfigTransition {
    /// The analysis form of this object: the value `init` returns for the first caller
    /// (`OnceLock::get_or_init`: a caller on another thread meanwhile waits and gets the same
    /// value). `init` must not call this method on the same object. Only the frozen form has
    /// it: an object is converted after its module froze.
    // PORT: no Java counterpart (see the field `converted`).
    pub fn get_or_init_converted(
        &self,
        init: impl FnOnce() -> Arc<dyn Any + Send + Sync>,
    ) -> Arc<dyn Any + Send + Sync> {
        self.converted.get_or_init(init).clone()
    }
}

impl<'v, V: ValueLike<'v>> fmt::Display for StarlarkDefinedConfigTransitionGen<V> {
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:355 AnalysisTestTransition.repr
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:733 RegularTransition.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.data.kind {
            TransitionKind::AnalysisTest => f.write_str("<analysis_test_transition object>"),
            TransitionKind::Regular | TransitionKind::Exec => f.write_str("<transition object>"),
        }
    }
}

#[starlark_value(type = "transition")]
impl<'v, V: ValueLike<'v>> StarlarkValue<'v> for StarlarkDefinedConfigTransitionGen<V>
where
    Self: ProvidesStaticType<'v>,
{
    // ConfigurationTransitionApi: `and_then`.
    fn get_methods() -> Option<&'static starlark::environment::Methods> {
        Some(crate::composed_configuration_transition::transition_api_methods_static())
    }

    fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
        demand.provide_value(crate::composed_configuration_transition::TransitionApiMarker);
        // Java's toString: Object.toString with the class's own hashCode (neither transition
        // class overrides toString). Oracle: debugger-fix/probe-pa/p1e-cfg.txt.
        //
        // `provide` runs for every value requested of the transition (the marker above too),
        // so the text is made only when it is printed.
        demand.provide_value(blaze_starlark::java_object::JavaToStringLazy(Box::new(
            move || {
                blaze_util::java_class::object_to_string(
                    self.java_class_name(),
                    self.java_hash_code(),
                )
            },
        )));
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:738 RegularTransition.equals
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:360 AnalysisTestTransition.equals
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        let Some(other) = StarlarkDefinedConfigTransition::from_value(other) else {
            return Ok(false);
        };
        let (a, b) = (&self.data, &other.data);
        if (a.kind == TransitionKind::AnalysisTest) != (b.kind == TransitionKind::AnalysisTest) {
            return Ok(false);
        }
        if a.get_inputs() != b.get_inputs() || a.get_outputs() != b.get_outputs() {
            return Ok(false);
        }
        match (self.impl_, other.get_impl()) {
            (Some(x), Some(y)) => Ok(x.to_value().ptr_eq(y)),
            (None, None) => {
                if self.changed_settings.len() != other.changed_settings.len() {
                    return Ok(false);
                }
                for ((ka, va), (kb, vb)) in
                    self.changed_settings.iter().zip(other.changed_settings())
                {
                    if ka != kb || !va.to_value().equals(vb)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Hashes what `equals` compares, for Starlark's dict and set keys. Java's cached
    /// `hashCode` (printed by `toString`) is [`StarlarkDefinedConfigTransitionGen::java_hash_code`].
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:373 AnalysisTestTransition.hashCode
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:751 RegularTransition.hashCode
    fn write_hash(&self, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        self.data.get_inputs().hash(hasher);
        self.data.get_outputs().hash(hasher);
        Ok(())
    }
}

#[cfg(test)]
mod java_to_string_tests {
    use super::*;

    fn java_to_string(v: Value) -> Option<String> {
        blaze_starlark::java_object::java_to_string(v)
    }

    fn analysis_test_transition<'v>(
        settings: Vec<(String, Value<'v>)>,
    ) -> StarlarkDefinedConfigTransition<'v> {
        StarlarkDefinedConfigTransition::new_analysis_test_transition(
            settings,
            &RepositoryMapping::create(
                Vec::<(String, blaze_cmdline::repository_name::RepositoryName)>::new(),
                blaze_cmdline::repository_name::MAIN.clone(),
            ),
            Label::parse_canonical_unchecked("//p1e:defs.bzl"),
            Location::builtin(),
            &[],
            // A temporary heap, not marked.
            HeapStamp::UNKNOWN,
        )
        .expect("a transition")
    }

    /// `analysis_test_transition(settings = {})`: inputs `[]` and outputs `[]` hash as lists
    /// (1 each), the empty Dict as 0, so `hashObjects(1, 1, 0) = 31 * (1 + 31 * (1 + 31)) =
    /// 30783 = 0x783f` (oracle: debugger-fix/probe-pa/p1e-cfg.txt row r10, the same in every run).
    #[test]
    fn analysis_test_transition_with_no_settings_prints_the_oracle_hash() {
        starlark::environment::Module::with_temp_heap(|module| {
            let v = module.heap().alloc(analysis_test_transition(vec![]));
            assert_eq!(
                java_to_string(v).as_deref(),
                Some(
                    "com.google.devtools.build.lib.analysis.config.StarlarkDefinedConfigTransition$AnalysisTestTransition@783f"
                )
            );
        });
    }

    /// A changed setting adds its key's and value's hash codes to the Dict's: outputs
    /// `["//command_line_option:foo"]` and `{"//command_line_option:foo": "bar"}`, computed with
    /// Java's String.hashCode, List.hashCode and HashCodes.hashObjects.
    #[test]
    fn analysis_test_transition_hash_mixes_its_setting() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let key = "//command_line_option:foo";
            let v = heap.alloc(analysis_test_transition(vec![(
                key.to_owned(),
                heap.alloc("bar"),
            )]));
            let key_hash = string_hash_code(key);
            let expected = blaze_util::hash_codes::hash_objects(&[
                1,
                31i32.wrapping_add(key_hash),
                key_hash ^ string_hash_code("bar"),
            ]);
            assert_eq!(
                java_to_string(v),
                Some(blaze_util::java_class::object_to_string(
                    "com.google.devtools.build.lib.analysis.config.StarlarkDefinedConfigTransition$AnalysisTestTransition",
                    expected,
                ))
            );
        });
    }

    /// Not a Java test. A Starlark string holds one char per byte of its file (StarlarkUtil.java:66
    /// reads the file as Latin-1), so "\u{e9}" written in a UTF-8 file is the two chars U+00C3
    /// U+00A9, and Java's String.hashCode of it is 31 * 0xC3 + 0xA9 = 6214.
    #[test]
    fn blaze_only_internal_string_hash_code_folds_its_chars() {
        starlark::environment::Module::with_temp_heap(|module| {
            let v = module.heap().alloc("\u{00C3}\u{00A9}");
            assert_eq!(starlark_java_hash_code(v), 6214);
        });
    }

    /// Java `String.hashCode` agrees with known values ("bar" is 97299, "" is 0).
    #[test]
    fn internal_string_hash_code_is_java_string_hash_code() {
        assert_eq!(string_hash_code(""), 0);
        assert_eq!(string_hash_code("bar"), 97299);
    }

    /// Java values: `BigInteger("18446744073709551616").hashCode()` (2^64, words [1, 0, 0]) is
    /// (31 * 1 + 0) * 31 + 0 = 961, `new BigInteger("-4294967296").hashCode()` is -1 * (31 * 1 + 0) = -31;
    /// `Double.hashCode(1.5)` is 1073217536; NaN hashes its canonical bits (2146959360).
    #[test]
    fn ported_value_hash_codes_agree_with_java() {
        assert_eq!(big_integer_hash_code("18446744073709551616"), 961);
        assert_eq!(big_integer_hash_code("-4294967296"), -31);
        assert_eq!(big_integer_hash_code("0"), 0);
        assert_eq!(starlark_float_hash_code(1.5), 1073217536);
        assert_eq!(starlark_float_hash_code(f64::NAN), 2146959360);
        // An integral float hashes as the int: StarlarkInt.Int32 of 2.
        assert_eq!(
            starlark_float_hash_code(2.0),
            0x316c5239i32.wrapping_mul(2) ^ 0x67c4a7d5
        );
    }

    /// Java values: `Tuple.of("a").hashCode()` (SingletonTuple.java:40) is
    /// 9857 + 8167 * (31 + "a".hashCode() = 97) = 1055233; the empty tuple (RegularTuple.java:55,
    /// `Arrays.hashCode` of no elements = 1) is 9857 + 8167 = 18024; `Dict {"a": 1}` as a value
    /// (Dict.java:204, `contents.hashCode()`) is "a".hashCode() ^ StarlarkInt.of(1).hashCode() =
    /// 97 ^ (0x316c5239 * 1 ^ 0x67c4a7d5 = 1453913580) = 1453913485.
    #[test]
    fn tuple_and_dict_values_hash_as_java() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            assert_eq!(starlark_java_hash_code(heap.alloc(("a",))), 1055233);
            assert_eq!(
                starlark_java_hash_code(heap.alloc(starlark::values::tuple::AllocTuple::EMPTY)),
                18024
            );
            let dict = heap.alloc(starlark::values::dict::AllocDict([("a", 1)]));
            assert_eq!(starlark_java_hash_code(dict), 1453913485);
        });
    }

    /// A changed setting that is a transition object hashes as that transition's own hashCode
    /// (computed when it was made); the outer transition prints, and only when asked for its
    /// text: asking it for another value (the marker) does not compute the text.
    #[test]
    fn analysis_test_transition_holding_a_transition_hashes_its_hash_code() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let inner = heap.alloc(analysis_test_transition(vec![]));
            let inner_hash = StarlarkDefinedConfigTransition::from_value(inner)
                .unwrap()
                .java_hash_code();
            assert_eq!(starlark_java_hash_code(inner), inner_hash);
            let v = heap.alloc(analysis_test_transition(vec![(
                "//command_line_option:foo".to_owned(),
                inner,
            )]));
            assert!(
                v.request_value::<crate::composed_configuration_transition::TransitionApiMarker>()
                    .is_some()
            );
            assert!(java_to_string(v).is_some());
        });
    }

    /// `RangeList.hashCode()` (RangeList.java:128) from Java's formulas: `range(0)` is the
    /// constant 234982346; `range(5, 6)` has one element, the start 5; `range(1, 7, 2)` is
    /// `Objects.hash(1, 3, 2)` = ((31 + 1) * 31 + 3) * 31 + 2 = 30847.
    #[test]
    fn range_hash_code_is_java_range_list_hash_code() {
        starlark::environment::Module::with_temp_heap(|module| {
            let range = |start: i32, stop: i32, step: i32| {
                module.heap().alloc(starlark::values::range::Range::new(
                    start,
                    stop,
                    std::num::NonZeroI32::new(step).unwrap(),
                ))
            };
            assert_eq!(starlark_java_hash_code(range(0, 0, 1)), 234982346);
            assert_eq!(starlark_java_hash_code(range(5, 6, 1)), 5);
            assert_eq!(starlark_java_hash_code(range(1, 7, 2)), 30847);
        });
    }

    /// A value of any other class (here a `def`: StarlarkFunction's own hashCode is one of the
    /// listed ones not ported) hashes as its identity, and a transition holding it prints.
    #[test]
    fn other_values_hash_as_their_identity() {
        starlark::environment::Module::with_temp_heap(|module| {
            let ast = starlark::syntax::AstModule::parse(
                "t.bzl",
                "def f():\n    pass\n".to_owned(),
                &starlark::syntax::Dialect::Extended,
            )
            .unwrap();
            let globals = starlark::environment::Globals::standard();
            let mut eval = starlark::eval::Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            let f = module.get("f").unwrap();
            assert_eq!(starlark_java_hash_code(f), value_identity_hash_code(f));
            let v = module.heap().alloc(analysis_test_transition(vec![(
                "//command_line_option:foo".to_owned(),
                f,
            )]));
            assert!(java_to_string(v).is_some());
        });
    }

    /// `Label.parseCanonicalUnchecked("//p:n").hashCode()` from the Java formulas: the main
    /// repository `RepositoryName("")` is hashObjects(0, null, null) = ((31 + 0) * 31 + 0) * 31 + 0
    /// = 29791; `PackageIdentifier` is hashObjects(29791, "p".hashCode() = 112) = (31 + 29791) * 31
    /// + 112 = 924594; `Label` is 31 * (31 + "n".hashCode() = 110) + 924594 = 928965.
    #[test]
    fn label_hash_code_is_java_label_hash_code() {
        starlark::environment::Module::with_temp_heap(|module| {
            let v = module.heap().alloc(blaze_starlark::label::LabelValue(
                Label::parse_canonical_unchecked("//p:n"),
            ));
            assert_eq!(starlark_java_hash_code(v), 928965);
        });
    }

    /// `None` has Object's hashCode, the identity hash of the one Starlark.NONE (PORT:
    /// java-identity-hash): the same number each time in one process, and a changed setting of
    /// `None` prints.
    #[test]
    fn none_hash_code_is_its_identity_hash() {
        let none = Value::new_none();
        assert_eq!(
            starlark_java_hash_code(none),
            value_identity_hash_code(none)
        );
        assert_eq!(
            starlark_java_hash_code(none),
            starlark_java_hash_code(Value::new_none())
        );
        starlark::environment::Module::with_temp_heap(|module| {
            let v = module.heap().alloc(analysis_test_transition(vec![(
                "//command_line_option:foo".to_owned(),
                Value::new_none(),
            )]));
            assert!(java_to_string(v).is_some());
        });
    }

    /// `transition(implementation = _tr_impl, inputs = [], outputs = [])`: the class name and a
    /// hash that mixes the function's identity hash (oracle: p1e-cfg.txt, `RegularTransition@28b87b42`
    /// and `@e2aabc35` in two JVMs). The test asserts the form and that the same function gives
    /// the same text, another function another one.
    #[test]
    fn regular_transition_prints_class_and_a_hash_of_its_function() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let f = heap.alloc("stand-in for _tr_impl");
            let g = heap.alloc("stand-in for another function");
            fn regular(imp: Value<'_>) -> StarlarkDefinedConfigTransition<'_> {
                StarlarkDefinedConfigTransition::new_regular_transition(
                    imp,
                    &[],
                    &[],
                    Arc::new(StarlarkSemantics::default()),
                    Label::parse_canonical_unchecked("//p1:defs.bzl"),
                    Location::builtin(),
                    &RepositoryMapping::create(
                        Vec::<(String, blaze_cmdline::repository_name::RepositoryName)>::new(),
                        blaze_cmdline::repository_name::MAIN.clone(),
                    ),
                    &[],
                    // A temporary heap, not marked.
                    HeapStamp::UNKNOWN,
                )
                .expect("a transition")
            }
            let a = java_to_string(heap.alloc(regular(f))).expect("a text");
            let b = java_to_string(heap.alloc(regular(f))).expect("a text");
            let c = java_to_string(heap.alloc(regular(g))).expect("a text");
            let prefix = "com.google.devtools.build.lib.analysis.config.StarlarkDefinedConfigTransition$RegularTransition@";
            let hex = a.strip_prefix(prefix).expect("the class name");
            assert!(
                !hex.is_empty() && hex.chars().all(|ch| ch.is_ascii_hexdigit()),
                "{a}"
            );
            assert_eq!(a, b);
            assert_ne!(a, c);
        });
    }
}

#[cfg(test)]
mod schemaful_info_hash_tests {
    use super::*;
    use blaze_starlark::structs::ProviderSchema;
    use blaze_starlark::structs::StarlarkInfo;
    use starlark::starlark_simple_value;

    /// Stands in for a provider declared with `fields = ["a", "b"]`: this crate cannot see
    /// blaze_packages' StarlarkProvider, and the hash reads only the schema a provider provides.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    struct SchemaProvider;

    starlark_simple_value!(SchemaProvider);

    impl fmt::Display for SchemaProvider {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "<provider>")
        }
    }

    #[starlark_value(type = "test_schema_provider")]
    impl<'v> StarlarkValue<'v> for SchemaProvider {
        fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
            static FIELDS: std::sync::LazyLock<[String; 2]> =
                std::sync::LazyLock::new(|| ["a".to_owned(), "b".to_owned()]);
            demand.provide_value(ProviderSchema(&FIELDS[..]));
        }
    }

    /// `Arrays.hashCode(table)` with table `["x", null]`: `31 * (31 * 1 + "x".hashCode()) + 0`.
    /// A one-char String hashes to its char, 'x' = 120. The provider is not part of the hash
    /// (StarlarkInfoWithSchema.java:229).
    #[test]
    fn blaze_only_schemaful_instance_hashes_its_table_with_an_unset_field() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let provider = heap.alloc(SchemaProvider);
            let v = heap.alloc(StarlarkInfo::new(
                provider,
                vec![("a".to_owned(), heap.alloc("x"))],
            ));
            assert_eq!(starlark_java_hash_code(v), 31 * (31 + 120));
        });
    }

    /// Table `["x", 7]` through `Arrays.hashCode` (StarlarkInfoWithSchema.java:229): h = 1;
    /// h = 31 * 1 + 120 = 151 for "x"; h = 31 * 151 + hash(7). The int is a StarlarkInt.Int32,
    /// whose hashCode is `0x316c5239 * 7 ^ 0x67c4a7d5` (StarlarkInt.java:215).
    #[test]
    fn blaze_only_schemaful_instance_hashes_its_table_with_both_fields() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let provider = heap.alloc(SchemaProvider);
            let v = heap.alloc(StarlarkInfo::new(
                provider,
                vec![
                    ("b".to_owned(), heap.alloc(7)),
                    ("a".to_owned(), heap.alloc("x")),
                ],
            ));
            let seven = 0x316c5239i32.wrapping_mul(7) ^ 0x67c4a7d5;
            assert_eq!(
                starlark_java_hash_code(v),
                (31i32 * (31 + 120)).wrapping_add(seven)
            );
        });
    }
}

#[cfg(test)]
mod struct_impl_hash_tests {
    use super::*;
    use blaze_starlark::java_object::JavaHashCode;
    use blaze_starlark::java_object::java_hash_code;
    use blaze_starlark::java_object::java_to_string;
    use blaze_starlark::structs::StarlarkInfo;
    use blaze_starlark::structs::StructProvider;
    use starlark::starlark_simple_value;

    /// Stands in for an exported provider without a schema whose `hashCode()` is 12345: this
    /// crate cannot see blaze_packages' StarlarkProvider, and the hash reads only the hash a
    /// provider provides.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    struct HashedProvider;

    starlark_simple_value!(HashedProvider);

    impl fmt::Display for HashedProvider {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "<provider>")
        }
    }

    #[starlark_value(type = "test_hashed_provider")]
    impl<'v> StarlarkValue<'v> for HashedProvider {
        fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
            demand.provide_value(JavaHashCode(12345));
        }
    }

    /// StructImpl.java:122-131: `Arrays.hashCode([provider, "a", "x", "b", 7])`, the fields
    /// sorted by name whatever order they were given in. "a" hashes to 97, "b" to 98, "x" to
    /// 120; 7 is a StarlarkInt.Int32 (StarlarkInt.java:215).
    #[test]
    fn blaze_only_schemaless_instance_hashes_its_provider_and_sorted_fields() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let provider = heap.alloc(HashedProvider);
            let v = heap.alloc(StarlarkInfo::new(
                provider,
                vec![
                    ("b".to_owned(), heap.alloc(7)),
                    ("a".to_owned(), heap.alloc("x")),
                ],
            ));
            let seven = 0x316c5239i32.wrapping_mul(7) ^ 0x67c4a7d5;
            assert_eq!(
                starlark_java_hash_code(v),
                java_list_hash_code([12345, 97, 120, 98, seven])
            );
        });
    }

    /// Two separate `struct(a = 1)` values: Java gives equal objects one hash within a run
    /// (StructImpl.java:122-131 over `StructProvider.STRUCT`, whose hash is its Class's,
    /// BuiltinProvider.java:64-65), where the identity fallback gave each its own.
    #[test]
    fn blaze_only_equal_structs_hash_equal() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let provider = heap.alloc(StructProvider);
            let a = heap.alloc(StarlarkInfo::new(
                provider,
                vec![("a".to_owned(), heap.alloc(1))],
            ));
            let b = heap.alloc(StarlarkInfo::new(
                provider,
                vec![("a".to_owned(), heap.alloc(1))],
            ));
            let c = heap.alloc(StarlarkInfo::new(
                provider,
                vec![("a".to_owned(), heap.alloc(2))],
            ));
            let provider_hash = java_hash_code(provider).expect("struct's provider has a hash");
            let one = 0x316c5239i32 ^ 0x67c4a7d5;
            assert_eq!(
                starlark_java_hash_code(a),
                java_list_hash_code([provider_hash, 97, one])
            );
            assert_eq!(starlark_java_hash_code(a), starlark_java_hash_code(b));
            assert_ne!(starlark_java_hash_code(a), starlark_java_hash_code(c));
        });
    }

    /// One `StructProvider` hash per process, the same in its `toString` (Object.toString over
    /// BuiltinProvider.hashCode) and in a struct's hash, and the same for two provider values,
    /// as Java's one `STRUCT` singleton has one hash.
    #[test]
    fn blaze_only_struct_provider_hash_is_its_to_string_hash() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let p1 = heap.alloc(StructProvider);
            let p2 = heap.alloc(StructProvider);
            let hash = java_hash_code(p1).expect("struct's provider has a hash");
            assert_eq!(java_hash_code(p2), Some(hash));
            assert_eq!(
                java_to_string(p1),
                Some(blaze_util::java_class::object_to_string(
                    "com.google.devtools.build.lib.packages.StructProvider",
                    hash
                ))
            );
        });
    }
}
