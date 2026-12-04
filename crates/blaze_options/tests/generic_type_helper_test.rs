//! `src/test/java/com/google/devtools/common/options/GenericTypeHelperTest.java`.
//!
//! PORT: not applicable, 2026-12-04 (root's ruling; docs/not-ported.md): GenericTypeHelperTest
//! (getConverterType, getConverterTypeForGenericExtension,
//! getConverterTypeForGenericExtensionSecondGrade, getConverterTypeForParameterizedType,
//! assignableFromPrimitive, assignableFromSuper, assignableFromSuperSecondGrade) tests
//! `GenericTypeHelper`, which resolves Java generic type parameters by reflection so that
//! `OptionsData` can check that a converter's type matches its `@Option` field. The `options!`
//! macro types each converter and field at compile time, so that check is the Rust compiler's and
//! these tests have no Rust counterpart.
// Java: src/test/java/com/google/devtools/common/options/GenericTypeHelperTest.java
