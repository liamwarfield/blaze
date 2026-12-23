//! Port of the JUnit test `StarlarkInfoTest` (lib/packages): `StarlarkInfo` instances of real
//! `StarlarkProvider`s, built as the Java helpers `makeProvider` and `makeExportedProvider` build
//! them (`StarlarkInfoTest.java:136-148`).
//!
//! PORT: two methods of the class run with the struct tests of blaze_starlark, in
//! `crates/blaze_starlark/tests/struct_test.rs`: `concatWithOverlappingFieldsFails` and
//! `concatWithDifferentFields`.
//!
//! Not ported: `testSortPairs` (`StarlarkInfoTest.java:167`), see docs/not-ported.md (the
//! in-place sort it checks is replaced by the library sort).

use blaze_cmdline::Label;
use blaze_packages::rule_class::provider::ProviderKey;
use blaze_packages::starlark_defs::provider::IdentityToken;
use blaze_packages::starlark_defs::provider::StarlarkProviderBuilder;
use blaze_starlark::Location;
use blaze_starlark::structs::StarlarkInfo;
use blaze_starlark::symbol_generator::Symbol;
use blaze_starlark::symbol_generator::SymbolGenerator;
use starlark::environment::Module;
use starlark::values::Heap;
use starlark::values::Value;
use starlark::values::list::AllocList;

/// Creates an unexported schemaless provider type with builtin location.
// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:136 StarlarkInfoTest.makeProvider
fn make_provider<'v>(heap: Heap<'v>) -> Value<'v> {
    // `SymbolGenerator.createTransient().generate()`: a fresh owner per provider.
    let token = match SymbolGenerator::create_transient().generate() {
        Symbol::Local(token) => IdentityToken {
            owner: token.get_owner().clone(),
            index: token.index(),
        },
        Symbol::Global(_) => unreachable!("SymbolGenerator.generate gives a local symbol"),
    };
    heap.alloc(
        StarlarkProviderBuilder::<Value<'v>>::new(Location::builtin())
            .build_with_identity_token(token),
    )
}

/// Creates an exported schemaless provider type with builtin location.
// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:142 StarlarkInfoTest.makeExportedProvider
fn make_exported_provider<'v>(heap: Heap<'v>) -> Value<'v> {
    let key = ProviderKey::Starlark {
        extension_label: Label::parse_canonical("//package:target").unwrap(),
        exported_name: "provider".to_owned(),
    };
    heap.alloc(StarlarkProviderBuilder::<Value<'v>>::new(Location::builtin()).build_exported(key))
}

/// Creates an instance of a provider with the given values for fields f1 and f2. Either field
/// value may be `None`, in which case it is omitted.
// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:153 StarlarkInfoTest.makeInfoWithF1F2Values
fn make_info_with_f1_f2_values<'v>(
    heap: Heap<'v>,
    provider: Value<'v>,
    v1: Option<Value<'v>>,
    v2: Option<Value<'v>>,
) -> Value<'v> {
    let mut values = Vec::new();
    if let Some(v1) = v1 {
        values.push(("f1".to_owned(), v1));
    }
    if let Some(v2) = v2 {
        values.push(("f2".to_owned(), v2));
    }
    heap.alloc(StarlarkInfo::new(provider, values).with_creation_location(Location::builtin()))
}

fn info<'v>(v: Value<'v>) -> &'v StarlarkInfo<'v> {
    StarlarkInfo::from_value(v).expect("a StarlarkInfo")
}

// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:44 StarlarkInfoTest.nullLocationDefaultsToBuiltin
// PORT: Java passes a null location; `StarlarkInfo::new` without `with_creation_location` is
// that case.
#[test]
fn null_location_defaults_to_builtin() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let v = heap.alloc(StarlarkInfo::new(make_provider(heap), Vec::new()));
        assert_eq!(*info(v).creation_location(), Location::builtin());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:50 StarlarkInfoTest.instancesOfUnexportedProvidersAreMutable
#[test]
fn instances_of_unexported_providers_are_mutable() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let provider = make_provider(heap);
        let v = make_info_with_f1_f2_values(heap, provider, Some(heap.alloc(5)), None);
        assert!(!info(v).is_immutable());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:57 StarlarkInfoTest.instancesOfExportedProvidersMayBeImmutable
#[test]
fn instances_of_exported_providers_may_be_immutable() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let provider = make_exported_provider(heap);
        let v = make_info_with_f1_f2_values(heap, provider, Some(heap.alloc(5)), None);
        assert!(info(v).is_immutable());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:64 StarlarkInfoTest.mutableIfContentsAreMutable
// PORT: Java's field value is an anonymous `StarlarkValue`, whose `isImmutable` keeps the
// default, false. Here it is an unfrozen empty list, which is mutable too.
#[test]
fn mutable_if_contents_are_mutable() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let provider = make_exported_provider(heap);
        let mutable = heap.alloc(AllocList::EMPTY);
        let v = make_info_with_f1_f2_values(heap, provider, Some(heap.alloc(5)), Some(mutable));
        assert!(!info(v).is_immutable());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:72 StarlarkInfoTest.equivalence
#[test]
fn equivalence() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let provider1 = make_provider(heap);
        let provider2 = make_provider(heap);
        let f1_f2 = |provider, v1: i32, v2: Option<i32>| {
            make_info_with_f1_f2_values(
                heap,
                provider,
                Some(heap.alloc(v1)),
                v2.map(|v| heap.alloc(v)),
            )
        };
        // equal providers and fields
        assert!(
            f1_f2(provider1, 4, Some(5))
                .equals(f1_f2(provider1, 4, Some(5)))
                .unwrap()
        );
        // different providers => unequal
        assert!(
            !f1_f2(provider1, 4, Some(5))
                .equals(f1_f2(provider2, 4, Some(5)))
                .unwrap()
        );
        // different fields => unequal
        assert!(
            !f1_f2(provider1, 4, Some(5))
                .equals(f1_f2(provider1, 4, Some(6)))
                .unwrap()
        );
        // different sets of fields => unequal
        assert!(
            !f1_f2(provider1, 4, Some(5))
                .equals(f1_f2(provider1, 4, None))
                .unwrap()
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:90 StarlarkInfoTest.concatWithDifferentProvidersFails
#[test]
fn concat_with_different_providers_fails() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let provider1 = make_provider(heap);
        let provider2 = make_provider(heap);
        let info1 =
            make_info_with_f1_f2_values(heap, provider1, Some(heap.alloc(4)), Some(heap.alloc(5)));
        let info2 =
            make_info_with_f1_f2_values(heap, provider2, Some(heap.alloc(4)), Some(heap.alloc(5)));
        let expected = info1.add(info2, heap).unwrap_err();
        assert!(
            expected
                .to_string()
                .contains("Cannot use '+' operator on instances of different providers"),
            "{expected}"
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/StarlarkInfoTest.java:114 StarlarkInfoTest.concatWithSameFields
#[test]
fn concat_with_same_fields() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let provider = make_provider(heap);
        let info1 = make_info_with_f1_f2_values(heap, provider, Some(heap.alloc(4)), None);
        let info2 = make_info_with_f1_f2_values(heap, provider, None, Some(heap.alloc(5)));
        let result = info(info1.add(info2, heap).unwrap());
        assert_eq!(result.field_names().collect::<Vec<_>>(), ["f1", "f2"]);
        assert_eq!(result.get_field("f1").unwrap().unpack_i32(), Some(4));
        assert_eq!(result.get_field("f2").unwrap().unpack_i32(), Some(5));
    });
}
