//! Converted attribute values as plain Rust data (crates/blaze_packages/DESIGN.md "Types").
//!
//! Java stores converted attribute values as `Object` (StarlarkInt, String, Boolean, Label,
//! ImmutableList, ImmutableMap, License, TriState) or as the special objects Bazel puts in
//! attribute slots (`BuildType.SelectorList`, `Attribute.ComputedDefault`,
//! `Attribute.StarlarkComputedDefaultTemplate`, `Attribute.LateBoundDefault`,
//! `MaterializingDefault`). [`AttrValue`] is that closed set.

use std::sync::Arc;

use blaze_cmdline::Label;
use indexmap::IndexMap;
use indexmap::IndexSet;

use crate::attribute::ComputedDefault;
use crate::attribute::LateBoundDefault;
use crate::attribute::MaterializingDefault;
use crate::attribute::StarlarkComputedDefaultTemplate;
use crate::types::build_type::BuildTypeSelectorList;
use crate::types::license::License;
use crate::types::tri_state::TriState;

/// A converted attribute value (Java `Object` held in an attribute slot).
#[derive(Debug, Clone)]
pub enum AttrValue {
    /// `Type.INTEGER` (a StarlarkInt in the signed 32-bit range).
    Int(i32),
    /// A StarlarkInt outside the signed 32-bit range. `Type.INTEGER.convert` rejects those
    /// (Type.java:361), so no converted attribute value is one; Java keeps an unconverted
    /// StarlarkInt of any size in two places: an element of `values = [...]`
    /// (`Attribute.AllowedValueSet`, StarlarkAttrModule.java:455), and the value
    /// `StarlarkDefinedAspect.addAttrValue` gives an aspect parameter set with
    /// `--aspects_parameters` (`StarlarkInt.parse`, StarlarkDefinedAspect.java:395). Never holds
    /// a value in the 32-bit range (that is [`AttrValue::Int`]), so equality is by value.
    WideInt(num_bigint::BigInt),
    /// `Type.STRING`, `Type.STRING_NO_INTERN`.
    String(String),
    /// `Type.BOOLEAN`.
    Bool(bool),
    /// `BuildType.LABEL`, `NODEP_LABEL`, `DORMANT_LABEL`, `GENQUERY_SCOPE_TYPE`, `OUTPUT`.
    Label(Label),
    /// `Types.STRING_LIST`.
    StringList(Vec<String>),
    /// `Types.STRING_SET`.
    StringSet(IndexSet<String>),
    /// `Types.INTEGER_LIST`.
    IntList(Vec<i32>),
    /// `BuildType.LABEL_LIST`, `NODEP_LABEL_LIST`, `DORMANT_LABEL_LIST`,
    /// `GENQUERY_SCOPE_TYPE_LIST`, `OUTPUT_LIST`.
    LabelList(Vec<Label>),
    /// `Types.STRING_DICT`.
    StringDict(IndexMap<String, String>),
    /// `Types.STRING_LIST_DICT`.
    StringListDict(IndexMap<String, Vec<String>>),
    /// `BuildType.LABEL_DICT_UNARY`.
    LabelDictUnary(IndexMap<String, Label>),
    /// `BuildType.LABEL_KEYED_STRING_DICT`.
    LabelKeyedStringDict(IndexMap<Label, String>),
    /// `BuildType.LABEL_LIST_DICT`.
    LabelListDict(IndexMap<String, Vec<Label>>),
    /// `BuildType.LICENSE`.
    License(License),
    /// `BuildType.TRISTATE`.
    TriState(TriState),
    /// A configurable value (Java `BuildType.SelectorList`).
    SelectorList(Arc<BuildTypeSelectorList>),
    /// Java `Attribute.ComputedDefault` (native or precomputed Starlark).
    ComputedDefault(Arc<ComputedDefault>),
    /// Java `Attribute.StarlarkComputedDefaultTemplate` (an attribute's default before a rule
    /// instance precomputes it).
    StarlarkComputedDefaultTemplate(Arc<StarlarkComputedDefaultTemplate>),
    /// Java `Attribute.LateBoundDefault`.
    LateBound(Arc<LateBoundDefault>),
    /// Java `MaterializingDefault`.
    Materializer(Arc<MaterializingDefault>),
    /// An element of `values = [...]` that is not a string, an int or a bool: Java's
    /// `Attribute.AllowedValueSet` keeps the Starlark value itself (StarlarkAttrModule.java:455,
    /// any valid value; only `attr.int` and `attr.string` take `values`). Never an attribute's
    /// value.
    StarlarkObject(Arc<AllowedStarlarkValue>),
}

/// A Starlark value kept as an element of `values = [...]` (see [`AttrValue::StarlarkObject`]),
/// as the three things Java asks of it: `equals` against an attribute's value
/// (`AllowedValueSet.apply`), `toString` (`AllowedValueSet.getErrorReason`), and the value itself
/// (`AttributeInfoExtractor`'s `reprWithoutLabelConstructor`).
#[derive(Debug)]
pub struct AllowedStarlarkValue {
    /// Java `toString()`, taken when `attr.*` is called; `None` where the Java class has no
    /// `toString` of its own (`Object.toString`: class name and identity hash).
    pub java_to_string: Option<String>,
    /// The double of a `StarlarkFloat` (`StarlarkFloat.equals` is true for a `StarlarkInt` of
    /// the same value, StarlarkFloat.java:108); other values equal no string or int.
    pub float: Option<f64>,
    /// The value, to build again on another heap.
    pub data: StarlarkData,
}

/// The exact integer of a finite integral double (from its sign, exponent and mantissa).
fn integral_f64_to_bigint(f: f64) -> num_bigint::BigInt {
    if f == 0.0 {
        return num_bigint::BigInt::from(0);
    }
    let bits = f.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i64;
    let mantissa = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let shift = exponent - 1075;
    let magnitude = if shift >= 0 {
        num_bigint::BigInt::from(mantissa) << (shift as usize)
    } else {
        // Integral, so the low bits shifted out are zero.
        num_bigint::BigInt::from(mantissa >> ((-shift) as u32))
    };
    if f < 0.0 { -magnitude } else { magnitude }
}

/// A Starlark value as data (see [`AllowedStarlarkValue::data`]).
#[derive(Debug, Clone)]
pub enum StarlarkData {
    None,
    Bool(bool),
    Int(num_bigint::BigInt),
    Float(f64),
    String(String),
    Label(Label),
    List(Vec<StarlarkData>),
    Tuple(Vec<StarlarkData>),
    Dict(Vec<(StarlarkData, StarlarkData)>),
    /// Any other value (a struct, a function, a depset, a set, ...): its `Starlark.repr`, its
    /// type, and the value itself (Java's `AllowedValueSet` holds the object), for the printers
    /// that walk it (`LabelRenderer.reprWithoutLabelConstructor`).
    Other {
        repr: String,
        type_name: String,
        /// The handle of the value (filled when the module that made the attribute is frozen;
        /// see `starlark_defs::value_cell`). // PORT: keep-alive
        value: crate::rule_class::StarlarkCallable,
    },
}

impl AllowedStarlarkValue {
    /// Java `this.equals(target)` for an attribute value `target` (a converted string or int,
    /// or an aspect parameter's `StarlarkInt` of any size).
    // Java: net/starlark/java/eval/StarlarkFloat.java:108 StarlarkFloat.equals
    // Java: net/starlark/java/eval/StarlarkInt.java:750 StarlarkInt.intEqualsFloat
    pub fn java_equals(&self, target: &AttrValue) -> bool {
        let Some(f) = self.float else {
            return false;
        };
        // intEqualsFloat: not NaN, and the exact comparison of the int with the double.
        if f.is_nan() || f.is_infinite() || f != f.trunc() {
            return false;
        }
        let exact = integral_f64_to_bigint(f);
        match target {
            AttrValue::Int(i) => exact == num_bigint::BigInt::from(*i),
            AttrValue::WideInt(i) => exact == *i,
            _ => false,
        }
    }
}

impl PartialEq for AttrValue {
    // Java `Object.equals` of the stored values: value equality for data, identity for the
    // default-computing objects (they do not override equals).
    fn eq(&self, other: &AttrValue) -> bool {
        match (self, other) {
            (AttrValue::Int(a), AttrValue::Int(b)) => a == b,
            (AttrValue::WideInt(a), AttrValue::WideInt(b)) => a == b,
            (AttrValue::String(a), AttrValue::String(b)) => a == b,
            (AttrValue::Bool(a), AttrValue::Bool(b)) => a == b,
            (AttrValue::Label(a), AttrValue::Label(b)) => a == b,
            (AttrValue::StringList(a), AttrValue::StringList(b)) => a == b,
            (AttrValue::StringSet(a), AttrValue::StringSet(b)) => a == b,
            (AttrValue::IntList(a), AttrValue::IntList(b)) => a == b,
            (AttrValue::LabelList(a), AttrValue::LabelList(b)) => a == b,
            (AttrValue::StringDict(a), AttrValue::StringDict(b)) => a == b,
            (AttrValue::StringListDict(a), AttrValue::StringListDict(b)) => a == b,
            (AttrValue::LabelDictUnary(a), AttrValue::LabelDictUnary(b)) => a == b,
            (AttrValue::LabelKeyedStringDict(a), AttrValue::LabelKeyedStringDict(b)) => a == b,
            (AttrValue::LabelListDict(a), AttrValue::LabelListDict(b)) => a == b,
            (AttrValue::License(a), AttrValue::License(b)) => a == b,
            (AttrValue::TriState(a), AttrValue::TriState(b)) => a == b,
            (AttrValue::SelectorList(a), AttrValue::SelectorList(b)) => a == b,
            (AttrValue::ComputedDefault(a), AttrValue::ComputedDefault(b)) => Arc::ptr_eq(a, b),
            (
                AttrValue::StarlarkComputedDefaultTemplate(a),
                AttrValue::StarlarkComputedDefaultTemplate(b),
            ) => Arc::ptr_eq(a, b),
            (AttrValue::LateBound(a), AttrValue::LateBound(b)) => Arc::ptr_eq(a, b),
            (AttrValue::Materializer(a), AttrValue::Materializer(b)) => Arc::ptr_eq(a, b),
            // Distinct elements of one `values` list (equal ones were dropped when the set was
            // made); against an attribute's value see AllowedStarlarkValue::java_equals.
            (AttrValue::StarlarkObject(a), AttrValue::StarlarkObject(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl AttrValue {
    pub fn as_int(&self) -> Option<i32> {
        match self {
            AttrValue::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            AttrValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            AttrValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_label(&self) -> Option<&Label> {
        match self {
            AttrValue::Label(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_string_list(&self) -> Option<&[String]> {
        match self {
            AttrValue::StringList(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_label_list(&self) -> Option<&[Label]> {
        match self {
            AttrValue::LabelList(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_string_dict(&self) -> Option<&IndexMap<String, String>> {
        match self {
            AttrValue::StringDict(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_license(&self) -> Option<&License> {
        match self {
            AttrValue::License(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_tri_state(&self) -> Option<TriState> {
        match self {
            AttrValue::TriState(t) => Some(*t),
            _ => None,
        }
    }

    pub fn as_selector_list(&self) -> Option<&Arc<BuildTypeSelectorList>> {
        match self {
            AttrValue::SelectorList(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_computed_default(&self) -> Option<&Arc<ComputedDefault>> {
        match self {
            AttrValue::ComputedDefault(c) => Some(c),
            _ => None,
        }
    }

    pub fn as_late_bound(&self) -> Option<&Arc<LateBoundDefault>> {
        match self {
            AttrValue::LateBound(l) => Some(l),
            _ => None,
        }
    }

    /// Java `instanceof SelectorList`.
    pub fn is_selector_list(&self) -> bool {
        matches!(self, AttrValue::SelectorList(_))
    }

    /// Java `instanceof ComputedDefault`.
    pub fn is_computed_default(&self) -> bool {
        matches!(self, AttrValue::ComputedDefault(_))
    }

    /// Java `instanceof LateBoundDefault`.
    pub fn is_late_bound(&self) -> bool {
        matches!(self, AttrValue::LateBound(_))
    }
}
