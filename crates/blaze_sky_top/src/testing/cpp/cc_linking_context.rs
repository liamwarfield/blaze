//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java`: helper
//! class for accessing information from the CcLinkingContext provider.
//!
//! PORT: Java's class implements `CcLinkingContextApi` (a Starlark API interface); the test
//! wrapper here is never handed to Starlark, so it is a plain struct.

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_collect::{NestedSet, NestedSetBuilder};
use starlark::values::OwnedFrozenValue;

use super::{LibraryToLink, depset_cast_starlark_info, frozen, get_value, list_elements};

/// Helper class for accessing information from the CcLinkingContext provider.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:31 CcLinkingContext
#[derive(Clone, Debug)]
pub struct CcLinkingContext {
    cc_linking_context: OwnedFrozenValue,
}

/// Wraps any input to the linker, be it libraries, linker scripts, linkstamps or linking
/// options. Java's `LinkerInput` is a class of static methods on a `StarlarkInfo`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:45 CcLinkingContext.LinkerInput
pub mod linker_input {
    use starlark::values::ValueLike;

    use super::*;

    /// `linkerInput.getValue("owner", Label.class)`; a failed cast is a `VerifyException`.
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:52 CcLinkingContext.LinkerInput.getOwner
    pub fn get_owner(linker_input: &OwnedFrozenValue) -> Option<blaze_cmdline::Label> {
        let owner = get_value(linker_input, "owner")?;
        let v = frozen(&owner).to_value();
        match v.downcast_ref::<blaze_starlark::label::LabelValue>() {
            Some(l) => Some(l.label().clone()),
            // Java: StructImpl.getValue(key, Label.class) (StructImpl.java:49);
            // Starlark.classType(Label.class) is "Label".
            None => panic!(
                "com.google.common.base.VerifyException: for owner field, got {}, want Label",
                v.get_type()
            ),
        }
    }

    /// The `libraries` list of the linker input, each element wrapped.
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:64 CcLinkingContext.LinkerInput.getLibraries
    pub fn get_libraries(linker_input: &OwnedFrozenValue) -> Vec<LibraryToLink> {
        let libraries = list_field(linker_input, "libraries");
        list_elements(&libraries, frozen(&libraries).to_value(), "libraries")
            .into_iter()
            .map(LibraryToLink::wrap)
            .collect()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:80 CcLinkingContext.LinkerInput.getUserLinkFlags
    pub fn get_user_link_flags(linker_input: &OwnedFrozenValue) -> Vec<String> {
        let flags = list_field(linker_input, "user_link_flags");
        list_elements(&flags, frozen(&flags).to_value(), "user_link_flags")
            .iter()
            .map(|f| {
                let v = frozen(f).to_value();
                // Java: the unchecked `List<String>` is read as strings by its callers.
                v.unpack_str()
                    .unwrap_or_else(|| {
                        panic!(
                            "java.lang.ClassCastException: {} is not a String",
                            v.get_type()
                        )
                    })
                    .to_owned()
            })
            .collect()
    }

    /// `(List<Artifact>) linkerInput.getValue("additional_inputs", List.class)`.
    ///
    /// PORT: Java declares `throws EvalException` (the cast); that is a panic here, as the
    /// test that calls it fails either way.
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:95 CcLinkingContext.LinkerInput.getNonCodeInputs
    pub fn get_non_code_inputs(linker_input: &OwnedFrozenValue) -> Vec<Artifact> {
        let inputs = list_field(linker_input, "additional_inputs");
        list_elements(&inputs, frozen(&inputs).to_value(), "additional_inputs")
            .iter()
            .map(|a| {
                let v = frozen(a).to_value();
                artifact_from_value(v).unwrap_or_else(|| {
                    panic!(
                        "java.lang.ClassCastException: {} is not an Artifact",
                        v.get_type()
                    )
                })
            })
            .collect()
    }

    /// `linkerInput.getValue(key, List.class)`: the cast's `EvalException` (wrapped in a
    /// `VerifyException` by the callers); an unset field is Java `null`, dereferenced by the
    /// callers.
    // Java: com/google/devtools/build/lib/packages/StructImpl.java:49 StructImpl.getValue
    fn list_field(linker_input: &OwnedFrozenValue, key: &str) -> OwnedFrozenValue {
        let value = get_value(linker_input, key)
            .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        let v = frozen(&value).to_value();
        if starlark::values::list::ListRef::from_value(v).is_none()
            && starlark::values::tuple::TupleRef::from_value(v).is_none()
        {
            // Java: Starlark.classType(List.class) is "list".
            panic!(
                "com.google.common.base.VerifyException: for {key} field, got {}, want list",
                v.get_type()
            );
        }
        value
    }
}

impl CcLinkingContext {
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:38 CcLinkingContext.of
    pub fn of(cc_linking_context: OwnedFrozenValue) -> CcLinkingContext {
        CcLinkingContext { cc_linking_context }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:107 CcLinkingContext.getStaticModeParamsForExecutableLibraries
    pub fn get_static_mode_params_for_executable_libraries(&self) -> Vec<Artifact> {
        let mut library_list = Vec::new();
        for library_to_link in self.get_libraries().to_list().iter() {
            if let Some(a) = library_to_link.get_static_library() {
                library_list.push(a);
            } else if let Some(a) = library_to_link.get_pic_static_library() {
                library_list.push(a);
            } else if let Some(a) = library_to_link.get_interface_library() {
                library_list.push(a);
            } else {
                // Java: ImmutableList.Builder.add(null) throws.
                library_list.push(
                    library_to_link
                        .get_dynamic_library()
                        .unwrap_or_else(|| panic!("java.lang.NullPointerException")),
                );
            }
        }
        library_list
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:127 CcLinkingContext.getStaticModeParamsForDynamicLibraryLibraries
    pub fn get_static_mode_params_for_dynamic_library_libraries(&self) -> Vec<Artifact> {
        let mut artifact_list = Vec::new();
        for library in self.get_libraries().to_list().iter() {
            if let Some(a) = library.get_pic_static_library() {
                artifact_list.push(a);
            } else if let Some(a) = library.get_static_library() {
                artifact_list.push(a);
            } else if let Some(a) = library.get_interface_library() {
                artifact_list.push(a);
            } else {
                // Java: ImmutableList.Builder.add(null) throws.
                artifact_list.push(
                    library
                        .get_dynamic_library()
                        .unwrap_or_else(|| panic!("java.lang.NullPointerException")),
                );
            }
        }
        artifact_list
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:147 CcLinkingContext.getDynamicLibrariesForRuntime
    pub fn get_dynamic_libraries_for_runtime(&self, linking_statically: bool) -> Vec<Artifact> {
        LibraryToLink::get_dynamic_libraries_for_runtime(
            linking_statically,
            self.get_libraries().to_list().iter(),
        )
    }

    /// The libraries of every linker input, in link order.
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:156 CcLinkingContext.getLibraries
    pub fn get_libraries(&self) -> NestedSet<LibraryToLink> {
        let mut libraries = NestedSetBuilder::link_order();
        for linker_input in self.get_linker_inputs() {
            libraries.add_all(linker_input::get_libraries(&linker_input));
        }
        libraries.build()
    }

    /// `Depset.cast(ccLinkingContext.getValue("linker_inputs"), StarlarkInfo.class,
    /// "linker_inputs")`; its `EvalException` is a `VerifyException`.
    ///
    /// PORT: Java returns the `NestedSet<StarlarkInfo>`; every caller flattens it with
    /// `toList()`, so this returns that list (a set of frozen values would need an identity
    /// `Eq`/`Hash` wrapper for nothing).
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:168 CcLinkingContext.getLinkerInputs
    pub fn get_linker_inputs(&self) -> Vec<OwnedFrozenValue> {
        // Java: getValue of an unset field is null; Depset.cast(null, ...) fails its
        // `instanceof Depset` and its message's Starlark.type(null) throws a
        // NullPointerException.
        let Some(inputs) = get_value(&self.cc_linking_context, "linker_inputs") else {
            panic!("java.lang.NullPointerException");
        };
        depset_cast_starlark_info(&inputs, "linker_inputs")
            .unwrap_or_else(|e| panic!("com.google.common.base.VerifyException: {e}"))
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:181 CcLinkingContext.getFlattenedUserLinkFlags
    pub fn get_flattened_user_link_flags(&self) -> Vec<String> {
        self.get_linker_inputs()
            .iter()
            .flat_map(linker_input::get_user_link_flags)
            .collect()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLinkingContext.java:191 CcLinkingContext.getNonCodeInputs
    pub fn get_non_code_inputs(&self) -> NestedSet<Artifact> {
        let mut non_code_inputs = NestedSetBuilder::link_order();
        for linker_input in self.get_linker_inputs() {
            non_code_inputs.add_all(linker_input::get_non_code_inputs(&linker_input));
        }
        non_code_inputs.build()
    }
}
