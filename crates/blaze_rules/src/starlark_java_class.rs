//! `getClass().getName()` of the Java object behind a Starlark value in the rules' builtins, and
//! `Class.cast` of such a value to one of the artifact classes (the `nullIfNone` of `CcModule` and
//! of `JavaOutput`), whose `ClassCastException` names that class.

use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_actions::{Artifact, ArtifactClass};
use blaze_packages::starlark_defs::provider::StarlarkProvider;
use blaze_starlark::structs::{StarlarkInfo, StructProvider, provider_schema};
use blaze_util::java_class::{
    Variant, binary_name, class_cast_method_message, int_variant, tuple_variant,
};
use starlark::values::tuple::TupleRef;
use starlark::values::{UnpackValue, Value, ValueLike};

/// `value.getClass().getName()`: the row of `blaze_util::java_class` for the Java object behind
/// `value`, or `None` when no row names its class.
// PORT: no Java counterpart (Java asks the object for its class).
pub fn java_class_of(value: Value) -> Option<&'static str> {
    let (key, variant) = class_key(value);
    binary_name(key, variant)
}

/// The row key and the variant of `value`.
fn class_key(value: Value) -> (&'static str, Variant) {
    if let Some(artifact) = artifact_from_value(value) {
        let variant = match artifact.artifact_class() {
            ArtifactClass::SourceArtifact => Variant::SourceArtifact,
            ArtifactClass::DerivedArtifact => Variant::DerivedArtifact,
            ArtifactClass::SpecialArtifact => Variant::SpecialArtifact,
            ArtifactClass::TreeFileArtifact => Variant::TreeFileArtifact,
            ArtifactClass::ArchivedTreeArtifact => Variant::ArchivedTreeArtifact,
        };
        return ("File", variant);
    }
    if starlark::values::function::is_def(value) {
        return ("<def>", Variant::Any);
    }
    if let Some(info) = StarlarkInfo::from_value(value) {
        let provider = info.provider();
        if provider.downcast_ref::<StructProvider>().is_some() {
            let variant = if info.has_custom_unknown_field_error() {
                Variant::WithMessage
            } else {
                Variant::NoSchema
            };
            return ("struct", variant);
        }
        if StarlarkProvider::from_value(provider).is_some() {
            let variant = if provider_schema(provider).is_some() {
                Variant::Schema
            } else {
                Variant::NoSchema
            };
            return ("<provider instance>", variant);
        }
    }
    match value.get_type() {
        "int" => ("int", int_variant(i64::unpack_value(value).ok().flatten())),
        "tuple" => (
            "tuple",
            tuple_variant(TupleRef::from_value(value).map_or(0, |t| t.len())),
        ),
        // PORT: not applicable, 2026-12-13 (root; docs/not-ported.md, "Object.getClass() of a
        // Starlark value"): every list is named `MutableStarlarkList`, as blaze_build_config names
        // it. A list made immutable by a builtin or an attribute is one of Java's immutable list
        // classes (a one-element attribute value is `ImmutableSingletonStarlarkList`,
        // r2-class-names/summary.tsv); starlark-rust no longer records the kind once the value is
        // frozen.
        "list" => ("list", Variant::Mutable),
        other => (other, Variant::Any),
    }
}

/// The artifact classes the rules' builtins cast a Starlark value to with `Class.cast`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactCast {
    /// `Artifact.class`.
    Artifact,
    /// `Artifact.DerivedArtifact.class`.
    DerivedArtifact,
    /// `Artifact.SpecialArtifact.class`.
    SpecialArtifact,
}

impl ArtifactCast {
    /// The binary name of the class (record
    /// `~/.cache/blaze/work/debugger-fix/r1-class-cast-v2/record.txt` sha256 2c0fefdd…, cases
    /// cast-string-to-artifact, cast-string-to-derived and cast-string-to-special).
    pub fn class_name(self) -> &'static str {
        match self {
            ArtifactCast::Artifact => "com.google.devtools.build.lib.actions.Artifact",
            ArtifactCast::DerivedArtifact => {
                "com.google.devtools.build.lib.actions.Artifact$DerivedArtifact"
            }
            ArtifactCast::SpecialArtifact => {
                "com.google.devtools.build.lib.actions.Artifact$SpecialArtifact"
            }
        }
    }

    /// `type.cast(value)` for a value that is not `None`: the artifact of a `File` of this class
    /// or of a subclass (`DerivedArtifact`'s are `SpecialArtifact`, `TreeFileArtifact` and
    /// `ArchivedTreeArtifact`, Artifact.java:218-219; `SpecialArtifact` is final, :840). Any other
    /// value is the crash of the `ClassCastException`, with the message of
    /// `blaze_util::java_class::class_cast_method_message` (the JDK's `Class.cast`; the form is
    /// record 2c0fefdd's, so there is no `Java` line). A value whose class no row of
    /// `blaze_util::java_class` names panics with that.
    pub fn cast(self, value: Value) -> Artifact {
        if let Some(artifact) = artifact_from_value(value) {
            let admitted = match self {
                ArtifactCast::Artifact => true,
                ArtifactCast::DerivedArtifact => artifact.is_derived_artifact_instance(),
                ArtifactCast::SpecialArtifact => artifact.is_special_artifact_instance(),
            };
            if admitted {
                return artifact;
            }
        }
        let from = java_class_of(value).unwrap_or_else(|| {
            panic!(
                "no row of blaze_util::java_class for a value of type {}",
                value.get_type()
            )
        });
        panic!(
            "ClassCastException: {}",
            class_cast_method_message(from, self.class_name())
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use blaze_actions::analysis::starlark::starlark_file::StarlarkFile;
    use blaze_actions::analysis::workspace_status_action::BuildInfoKey;
    use blaze_actions::{
        ActionLookupData, ActionLookupKeyRef, ArtifactOwner, ArtifactRoot, RootType,
        SpecialArtifactType,
    };
    use blaze_packages::starlark_defs::provider::{IdentityToken, StarlarkProviderBuilder};
    use blaze_starlark::Location;
    use blaze_starlark::symbol_generator::SymbolOwner;
    use blaze_vfs::{DigestHashFunction, Path, PathFragment, Root, UnixFileSystem};
    use starlark::environment::{Globals, Module};
    use starlark::eval::Evaluator;
    use starlark::syntax::{AstModule, Dialect};

    use super::*;

    /// The message of a panic caught by `catch_unwind` (`panic!` with arguments gives a `String`,
    /// a literal a `&'static str`).
    pub(crate) fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
        match payload.downcast::<String>() {
            Ok(s) => *s,
            Err(payload) => payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .unwrap_or_else(|| "<no message>".to_owned()),
        }
    }

    /// A file of each artifact class: source, derived, special (a tree), tree file, archived tree.
    fn artifacts() -> [Artifact; 5] {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let source = Artifact::new_source_artifact(
            ArtifactRoot::as_source_root(Root::from_path(Path::create(
                PathFragment::create("/workspace"),
                &fs,
            ))),
            PathFragment::create("pkg/a.cc"),
            ArtifactOwner::NullOwner,
        );
        let exec_root = Path::create(PathFragment::create("/execroot"), &fs);
        let root = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["bazel-out"]);
        let owner = || ActionLookupKeyRef::new(BuildInfoKey);
        let derived = Artifact::create_derived_artifact(
            root.clone(),
            PathFragment::create("bazel-out/a.o"),
            owner(),
        );
        let tree = Artifact::create_special_artifact(
            root,
            PathFragment::create("bazel-out/dir"),
            owner(),
            SpecialArtifactType::TREE,
        );
        tree.set_generating_action_key(ActionLookupData::create(owner(), 0));
        let tree_file = Artifact::create_tree_output_str(&tree, "f.o");
        let archived = Artifact::create_archived_tree_artifact_for_tree(&tree);
        [source, derived, tree, tree_file, archived]
    }

    fn provider(
        schema: Option<Vec<String>>,
    ) -> StarlarkProviderBuilder<starlark::values::FrozenValue> {
        let builder = StarlarkProviderBuilder::new(Location::builtin());
        match schema {
            Some(fields) => builder.set_schema(fields),
            None => builder,
        }
    }

    fn token(i: u64) -> IdentityToken {
        IdentityToken {
            owner: SymbolOwner::keyed("String", "test"),
            index: i,
        }
    }

    const SOURCE: &str = "\
def f():
    pass
l = lambda: None
small = 2147483647
wide = 2147483648
big = 1 << 70
empty = ()
one = (1,)
two = (1, 2)
lst = [1]
d = {}
s = \"s\"
";

    /// The class of each value kind. Expected names come from the oracle records the rows cite:
    /// types-probe step3.tsv (struct, info_schema, info_noschema) and types.tsv (native, the
    /// struct with a message); r2-class-names/summary.tsv (lambda and def as StarlarkFunction, a
    /// .bzl list as MutableStarlarkList); record 2c0fefdd (tuples); the `mt2` records of the int,
    /// bool and string rows; and the declaring lines of the five artifact classes in Artifact.java
    /// (:754, :218, :840, :1056, :933).
    #[test]
    fn java_class_of_names_each_row_kind() {
        let ast = AstModule::parse("test.bzl", SOURCE.to_owned(), &Dialect::Standard).unwrap();
        let globals = Globals::standard();
        Module::with_temp_heap(|module| {
            {
                let mut eval = Evaluator::new(&module);
                eval.eval_module(ast, &globals).unwrap();
            }
            let get = |name: &str| module.get(name).unwrap();
            let eval = "net.starlark.java.eval.";
            for (name, class) in [
                ("f", "StarlarkFunction"),
                ("l", "StarlarkFunction"),
                ("small", "StarlarkInt$Int32"),
                ("wide", "StarlarkInt$Int64"),
                ("big", "StarlarkInt$Big"),
                ("empty", "RegularTuple"),
                ("one", "SingletonTuple"),
                ("two", "RegularTuple"),
                ("lst", "MutableStarlarkList"),
                ("d", "Dict"),
            ] {
                assert_eq!(
                    java_class_of(get(name)),
                    Some(format!("{eval}{class}").as_str()),
                    "{name}"
                );
            }
            assert_eq!(java_class_of(get("s")), Some("java.lang.String"));
            assert_eq!(
                java_class_of(Value::new_none()),
                Some("net.starlark.java.eval.NoneType")
            );
            assert_eq!(
                java_class_of(Value::new_bool(true)),
                Some("java.lang.Boolean")
            );

            let heap = module.heap();
            let packages = "com.google.devtools.build.lib.packages.";
            let struct_provider = heap.alloc(StructProvider);
            let plain = heap.alloc(StarlarkInfo::new(struct_provider, vec![]));
            let with_message = heap.alloc(StarlarkInfo::with_message(
                struct_provider,
                vec![],
                "no field '%s'",
            ));
            let frozen = module.frozen_heap();
            let schema = frozen
                .alloc(provider(Some(vec!["x".to_owned()])).build_with_identity_token(token(0)))
                .to_value();
            let schemaless = frozen
                .alloc(provider(None).build_with_identity_token(token(1)))
                .to_value();
            let x = vec![("x".to_owned(), heap.alloc(1))];
            let with_schema = heap.alloc(StarlarkInfo::new(schema, x.clone()));
            let no_schema = heap.alloc(StarlarkInfo::new(schemaless, x));
            for (value, class) in [
                (plain, "StarlarkInfoNoSchema"),
                (with_message, "StarlarkInfoWithMessage"),
                (with_schema, "StarlarkInfoWithSchema"),
                (no_schema, "StarlarkInfoNoSchema"),
            ] {
                assert_eq!(
                    java_class_of(value),
                    Some(format!("{packages}{class}").as_str())
                );
            }

            let actions = "com.google.devtools.build.lib.actions.Artifact$";
            let classes = [
                "SourceArtifact",
                "DerivedArtifact",
                "SpecialArtifact",
                "TreeFileArtifact",
                "ArchivedTreeArtifact",
            ];
            for (artifact, class) in artifacts().into_iter().zip(classes) {
                let file = heap.alloc(StarlarkFile::new(artifact));
                assert_eq!(
                    java_class_of(file),
                    Some(format!("{actions}{class}").as_str())
                );
            }
        });
    }

    /// `Class.cast` admits a file of the class or a subclass (Artifact.java:218-219, :840) and
    /// crashes for anything else. The texts of the int and string cases are record 2c0fefdd's
    /// lines (cast-starlark-int-to-artifact, cast-string-to-derived, cast-string-to-special); the
    /// file cases join the record's form with the artifact classes declared in Artifact.java
    /// (:754, :218, :1056).
    #[test]
    fn artifact_cast_admits_subclasses_and_names_both_classes() {
        let [source, derived, tree, tree_file, archived] = artifacts();
        Module::with_temp_heap(|module| {
            let heap = module.heap();
            let file = |a: &Artifact| heap.alloc(StarlarkFile::new(a.clone()));
            for a in [&source, &derived, &tree, &tree_file, &archived] {
                assert!(Artifact::ptr_eq(&ArtifactCast::Artifact.cast(file(a)), a));
            }
            for a in [&derived, &tree, &tree_file, &archived] {
                assert!(Artifact::ptr_eq(
                    &ArtifactCast::DerivedArtifact.cast(file(a)),
                    a
                ));
            }
            assert!(Artifact::ptr_eq(
                &ArtifactCast::SpecialArtifact.cast(file(&tree)),
                &tree
            ));

            let a = "com.google.devtools.build.lib.actions.Artifact";
            let cases = [
                (
                    heap.alloc(1),
                    ArtifactCast::Artifact,
                    format!("Cannot cast net.starlark.java.eval.StarlarkInt$Int32 to {a}"),
                ),
                (
                    heap.alloc("s"),
                    ArtifactCast::DerivedArtifact,
                    format!("Cannot cast java.lang.String to {a}$DerivedArtifact"),
                ),
                (
                    heap.alloc("s"),
                    ArtifactCast::SpecialArtifact,
                    format!("Cannot cast java.lang.String to {a}$SpecialArtifact"),
                ),
                (
                    file(&source),
                    ArtifactCast::DerivedArtifact,
                    format!("Cannot cast {a}$SourceArtifact to {a}$DerivedArtifact"),
                ),
                (
                    file(&derived),
                    ArtifactCast::SpecialArtifact,
                    format!("Cannot cast {a}$DerivedArtifact to {a}$SpecialArtifact"),
                ),
                (
                    file(&tree_file),
                    ArtifactCast::SpecialArtifact,
                    format!("Cannot cast {a}$TreeFileArtifact to {a}$SpecialArtifact"),
                ),
            ];
            for (value, to, message) in cases {
                let payload = catch_unwind(AssertUnwindSafe(|| to.cast(value))).unwrap_err();
                assert_eq!(
                    panic_message(payload),
                    format!("ClassCastException: {message}")
                );
            }
        });
    }
}
