//! `NativeExistingRulesTest.TestStarlarkBuiltin` (blaze_sky_top copy for BuildViewTestCase; blaze_sky_loading has the same for its PackageLoadingTestCase): the test-only .bzl toplevel `test`, whose
//! `test.save(name, value)` keeps a value for the test to assert on (Java
//! `builder.addBzlToplevel("test", testStarlarkBuiltin)` in the test's rule class provider).
//!
//! Java keeps the Starlark object itself; the values here are copied out of the evaluation's heap
//! when saved ([`SavedValue`]), which keeps what the Java assertions compare: the Java type of
//! each object (String, Boolean, StarlarkInt, Label, list/tuple, dict in order, None).

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use allocative::Allocative;
use blaze_cmdline::Label;
use parking_lot::Mutex;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::none::NoneType;
use starlark::values::tuple::TupleRef;
use starlark::values::{NoSerialize, StarlarkValue, UnpackValue, Value, ValueLike, starlark_value};

/// A saved Starlark value, by its Java type.
#[derive(Clone, Debug, PartialEq)]
pub enum SavedValue {
    None,
    Bool(bool),
    Int(i64),
    Str(String),
    Label(Label),
    /// A `StarlarkList`.
    List(Vec<SavedValue>),
    /// A `Tuple`.
    Tuple(Vec<SavedValue>),
    /// A `Dict`, in its iteration order.
    Dict(Vec<(SavedValue, SavedValue)>),
    /// A `SelectorList` (`equals`: type and elements).
    SelectorList {
        type_name: String,
        elements: Vec<SavedValue>,
    },
    /// A `SelectorValue` (`equals`: the dictionary as a map, type and no-match error); the
    /// entries are kept sorted so that the derived equality ignores their order.
    SelectorValue {
        dictionary: Vec<(SavedValue, SavedValue)>,
        type_name: String,
        no_match_error: String,
    },
    /// Any other object: its Starlark type and `repr` (no Java assertion of the ported tests
    /// compares one).
    Other {
        type_name: String,
        repr: String,
    },
}

impl SavedValue {
    fn of(v: Value) -> SavedValue {
        if v.is_none() {
            return SavedValue::None;
        }
        if let Some(b) = v.unpack_bool() {
            return SavedValue::Bool(b);
        }
        if let Some(s) = v.unpack_str() {
            return SavedValue::Str(s.to_owned());
        }
        if v.get_type() == "int" {
            if let Ok(Some(i)) = i64::unpack_value(v) {
                return SavedValue::Int(i);
            }
        }
        if let Some(label) = v.downcast_ref::<blaze_starlark::label::LabelValue>() {
            return SavedValue::Label(label.label().clone());
        }
        if let Some(list) = ListRef::from_value(v) {
            return SavedValue::List(list.iter().map(SavedValue::of).collect());
        }
        if let Some(tuple) = TupleRef::from_value(v) {
            return SavedValue::Tuple(tuple.iter().map(SavedValue::of).collect());
        }
        if let Some(list) = blaze_packages::types::select::SelectorList::from_value(v) {
            return SavedValue::SelectorList {
                type_name: list.get_type().to_owned(),
                elements: list.get_elements().map(SavedValue::of).collect(),
            };
        }
        if let Some(selector) = blaze_packages::types::select::SelectorValue::from_value(v) {
            let mut dictionary: Vec<(SavedValue, SavedValue)> = selector
                .get_dictionary()
                .map(|(k, v)| (SavedValue::of(k), SavedValue::of(v)))
                .collect();
            dictionary.sort_by_key(|(k, _)| format!("{k:?}"));
            return SavedValue::SelectorValue {
                dictionary,
                type_name: selector.get_type().to_owned(),
                no_match_error: selector.get_no_match_error().to_owned(),
            };
        }
        if let Some(dict) = DictRef::from_value(v) {
            return SavedValue::Dict(
                dict.iter()
                    .map(|(k, v)| (SavedValue::of(k), SavedValue::of(v)))
                    .collect(),
            );
        }
        SavedValue::Other {
            type_name: v.get_type().to_owned(),
            repr: v.to_repr(),
        }
    }

    /// `Starlark.toIterable(value)` of a saved list, tuple or dict (its keys).
    pub fn to_iterable(&self) -> Vec<SavedValue> {
        match self {
            SavedValue::List(items) | SavedValue::Tuple(items) => items.clone(),
            SavedValue::Dict(entries) => entries.iter().map(|(k, _)| k.clone()).collect(),
            other => panic!("not iterable: {other:?}"),
        }
    }

    /// `Dict.cast(value, String.class, Object.class, what)`: the entries, keys as strings.
    pub fn as_dict(&self) -> Vec<(String, SavedValue)> {
        match self {
            SavedValue::Dict(entries) => entries
                .iter()
                .map(|(k, v)| match k {
                    SavedValue::Str(k) => (k.clone(), v.clone()),
                    other => panic!("a dict key that is not a string: {other:?}"),
                })
                .collect(),
            other => panic!("not a dict: {other:?}"),
        }
    }
}

/// Shorthand for a saved string.
pub fn s(value: &str) -> SavedValue {
    SavedValue::Str(value.to_owned())
}

/// The saved values, by name (Java `TestStarlarkBuiltin.saved`).
pub type Saved = Arc<Mutex<HashMap<String, SavedValue>>>;

// Java: src/test/java/com/google/devtools/build/lib/packages/NativeExistingRulesTest.java:46 (test) NativeExistingRulesTest.TestStarlarkBuiltin
#[derive(Debug, Default, ProvidesStaticType, NoSerialize, Allocative)]
pub struct TestStarlarkBuiltin {
    #[allocative(skip)]
    pub saved: Saved,
}

starlark_simple_value!(TestStarlarkBuiltin);

impl fmt::Display for TestStarlarkBuiltin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<test>")
    }
}

#[starlark_value(type = "test")]
impl<'v> StarlarkValue<'v> for TestStarlarkBuiltin {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("test", test_starlark_builtin_methods);
        Some(RES.methods())
    }
}

#[starlark_module]
fn test_starlark_builtin_methods(builder: &mut MethodsBuilder) {
    /// Saves a value under a name.
    // Java: src/test/java/com/google/devtools/build/lib/packages/NativeExistingRulesTest.java:57 (test) NativeExistingRulesTest.TestStarlarkBuiltin.save
    fn save<'v>(
        this: Value<'v>,
        #[starlark(require = pos)] name: &str,
        #[starlark(require = pos)] value: Value<'v>,
    ) -> anyhow::Result<NoneType> {
        let builtin = this
            .downcast_ref::<TestStarlarkBuiltin>()
            .expect("test.save on the test builtin");
        builtin
            .saved
            .lock()
            .insert(name.to_owned(), SavedValue::of(value));
        Ok(NoneType)
    }
}
