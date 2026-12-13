//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java`: unwraps
//! information for linking a library from a Starlark struct.

use std::hash::{Hash, Hasher};

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use starlark::values::OwnedFrozenValue;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;

use super::{artifact_or_null, check_starlark_info, frozen, get_value};

/// Unwraps information for linking a library from a Starlark struct.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:33 LibraryToLink
#[derive(Clone, Debug)]
pub struct LibraryToLink {
    value: OwnedFrozenValue,
}

/// Java's `LibraryToLink` does not override `equals`: identity of the wrapper. Two wrappers of
/// one struct are distinct objects in Java.
///
/// PORT: a Rust wrapper has no object identity; the identity of the wrapped struct stands in
/// for it (NestedSetBuilder deduplication by equals sees one entry per struct).
impl PartialEq for LibraryToLink {
    fn eq(&self, other: &Self) -> bool {
        frozen(&self.value)
            .to_value()
            .ptr_eq(frozen(&other.value).to_value())
    }
}

impl Eq for LibraryToLink {}

impl Hash for LibraryToLink {
    fn hash<H: Hasher>(&self, state: &mut H) {
        frozen(&self.value).to_value().identity().hash(state);
    }
}

impl LibraryToLink {
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:34 LibraryToLink.getDynamicLibrariesForRuntime
    pub fn get_dynamic_libraries_for_runtime<'a>(
        linking_statically: bool,
        libraries: impl IntoIterator<Item = &'a LibraryToLink>,
    ) -> Vec<Artifact> {
        let mut dynamic_libraries_for_runtime = Vec::new();
        for library_to_link in libraries {
            if let Some(artifact) =
                library_to_link.get_dynamic_library_for_runtime_or_null(linking_statically)
            {
                dynamic_libraries_for_runtime.push(artifact);
            }
        }
        dynamic_libraries_for_runtime
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:46 LibraryToLink.getDynamicLibrariesForLinking
    pub fn get_dynamic_libraries_for_linking(
        libraries: &NestedSet<LibraryToLink>,
    ) -> Vec<Artifact> {
        let mut dynamic_libraries_for_linking = Vec::new();
        for library_to_link in libraries.to_list().iter() {
            if let Some(interface_library) = library_to_link.get_interface_library() {
                dynamic_libraries_for_linking.push(interface_library);
            } else if let Some(dynamic_library) = library_to_link.get_dynamic_library() {
                dynamic_libraries_for_linking.push(dynamic_library);
            }
        }
        dynamic_libraries_for_linking
    }

    /// `LibraryToLink.wrap(StarlarkInfo)`; `value` must be a `StarlarkInfo` (Java's parameter
    /// type).
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:65 LibraryToLink.wrap
    pub fn wrap(value: OwnedFrozenValue) -> LibraryToLink {
        check_starlark_info(&value);
        LibraryToLink { value }
    }

    /// `LibraryToLink.wrap(NestedSet<StarlarkInfo>)`: the elements (in the set's `toList()`
    /// order) wrapped, as a stable-order set.
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:69 LibraryToLink.wrap
    pub fn wrap_set(libraries: Vec<OwnedFrozenValue>) -> NestedSet<LibraryToLink> {
        NestedSetBuilder::wrap(
            Order::STABLE_ORDER,
            libraries.into_iter().map(LibraryToLink::wrap),
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:76 LibraryToLink.getStaticLibrary
    pub fn get_static_library(&self) -> Option<Artifact> {
        artifact_or_null(&self.value, "static_library")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:81 LibraryToLink.getPicStaticLibrary
    pub fn get_pic_static_library(&self) -> Option<Artifact> {
        artifact_or_null(&self.value, "pic_static_library")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:86 LibraryToLink.getDynamicLibrary
    pub fn get_dynamic_library(&self) -> Option<Artifact> {
        artifact_or_null(&self.value, "dynamic_library")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:91 LibraryToLink.getResolvedSymlinkDynamicLibrary
    pub fn get_resolved_symlink_dynamic_library(&self) -> Option<Artifact> {
        artifact_or_null(&self.value, "resolved_symlink_dynamic_library")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:98 LibraryToLink.getInterfaceLibrary
    pub fn get_interface_library(&self) -> Option<Artifact> {
        artifact_or_null(&self.value, "interface_library")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:103 LibraryToLink.getResolvedSymlinkInterfaceLibrary
    pub fn get_resolved_symlink_interface_library(&self) -> Option<Artifact> {
        artifact_or_null(&self.value, "resolved_symlink_interface_library")
    }

    /// `Sequence.cast(value.getValue("objects"), Artifact.class, "objects")`; the
    /// `EvalException` as `Err`.
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:110 LibraryToLink.getObjectFiles
    pub fn get_object_files(&self) -> Result<Vec<Artifact>, String> {
        self.sequence_cast_artifacts("objects")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:115 LibraryToLink.getPicObjectFiles
    pub fn get_pic_object_files(&self) -> Result<Vec<Artifact>, String> {
        self.sequence_cast_artifacts("pic_objects")
    }

    /// `Sequence.cast(value.getValue(key), Artifact.class, key).getImmutableList()`.
    // Java: net/starlark/java/eval/Sequence.java:132 Sequence.cast
    fn sequence_cast_artifacts(&self, key: &str) -> Result<Vec<Artifact>, String> {
        // Java: Preconditions.checkNotNull(x).
        let value =
            get_value(&self.value, key).unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        let v = frozen(&value).to_value();
        let elements: Vec<_> = if let Some(list) = ListRef::from_value(v) {
            list.iter().collect()
        } else if let Some(tuple) = TupleRef::from_value(v) {
            tuple.iter().collect()
        } else {
            return Err(format!("for {key}, got {}, want sequence", v.get_type()));
        };
        let mut artifacts = Vec::with_capacity(elements.len());
        for (i, elem) in elements.into_iter().enumerate() {
            match artifact_from_value(elem) {
                Some(a) => artifacts.push(a),
                // Java: Starlark.classType(Artifact.class) is FileApi's @StarlarkBuiltin, "File".
                None => {
                    return Err(format!(
                        "at index {i} of {key}, got element of type {}, want File",
                        elem.get_type()
                    ));
                }
            }
        }
        Ok(artifacts)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:121 LibraryToLink.getLtoCompilationContextBitcodeFiles
    pub fn get_lto_compilation_context_bitcode_files(
        &self,
    ) -> Result<Option<OwnedFrozenValue>, String> {
        self.lto_bitcode_inputs("_lto_compilation_context")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:129 LibraryToLink.getPicLtoCompilationContextBitcodeFiles
    pub fn get_pic_lto_compilation_context_bitcode_files(
        &self,
    ) -> Result<Option<OwnedFrozenValue>, String> {
        self.lto_bitcode_inputs("_pic_lto_compilation_context")
    }

    /// `value.getValue(context) instanceof StarlarkInfo ctx ? ctx.getValue("lto_bitcode_inputs",
    /// Dict.class) : null`; the cast's `EvalException` as `Err`.
    fn lto_bitcode_inputs(&self, context: &str) -> Result<Option<OwnedFrozenValue>, String> {
        let Some(ctx) = get_value(&self.value, context) else {
            return Ok(None);
        };
        if blaze_starlark::structs::StarlarkInfo::from_value(frozen(&ctx).to_value()).is_none() {
            return Ok(None);
        }
        let Some(inputs) = get_value(&ctx, "lto_bitcode_inputs") else {
            return Ok(None);
        };
        let v = frozen(&inputs).to_value();
        if DictRef::from_value(v).is_none() {
            // Java: StructImpl.getValue(key, Dict.class); Starlark.classType(Dict.class) is
            // "dict".
            return Err(format!(
                "for lto_bitcode_inputs field, got {}, want dict",
                v.get_type()
            ));
        }
        Ok(Some(inputs))
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:136 LibraryToLink.getAlwayslink
    pub fn get_alwayslink(&self) -> bool {
        get_value(&self.value, "alwayslink")
            .and_then(|v| frozen(&v).to_value().unpack_bool())
            .unwrap_or(false)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LibraryToLink.java:141 LibraryToLink.getDynamicLibraryForRuntimeOrNull
    pub fn get_dynamic_library_for_runtime_or_null(
        &self,
        linking_statically: bool,
    ) -> Option<Artifact> {
        self.get_dynamic_library()?;
        if linking_statically
            && (self.get_static_library().is_some() || self.get_pic_static_library().is_some())
        {
            return None;
        }
        self.get_dynamic_library()
    }
}
