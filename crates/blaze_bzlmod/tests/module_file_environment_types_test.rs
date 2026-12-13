//! The types of the values of MODULE.bazel's environment in Blaze (the universe plus
//! `ModuleFileGlobals`): plain data or one of the six types whose Java class
//! `blaze_bzlmod_model::repo_spec::other_value_java_class` lists. The `unreachable!` of
//! `AttributeValuesAdapter` (repo_spec.rs) rests on this: a new global of another type fails here.
//!
//! PORT: no Java counterpart (a guard of the argument behind repo_spec.rs's `unreachable!`, root's
//! ruling (A) of 2026-12-13).

use blaze_bzlmod::module_file::module_file_globals;
use blaze_bzlmod_model::repo_spec::other_value_java_class;
use blaze_starlark::StarlarkSemantics;

/// The Starlark types `AttributeValue` keeps as data (its variants other than `Other`).
const PLAIN_DATA: [&str; 10] = [
    "NoneType", "bool", "int", "string", "Label", "list", "tuple", "dict", "range", "set",
];

#[test]
fn every_module_file_global_is_plain_data_or_a_listed_type() {
    let globals = module_file_globals(&StarlarkSemantics::default());
    let mut names = 0;
    for (name, value) in globals.iter() {
        names += 1;
        let type_name = value.to_value().get_type();
        assert!(
            PLAIN_DATA.contains(&type_name) || other_value_java_class(type_name).is_some(),
            "MODULE.bazel global {name} has type {type_name}, neither plain data nor a type \
             other_value_java_class lists"
        );
    }
    // The universe and ModuleFileGlobals: dozens of names (a walk over nothing proves nothing).
    assert!(
        names > 40,
        "only {names} names in MODULE.bazel's environment"
    );
}
