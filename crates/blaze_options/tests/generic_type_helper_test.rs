//! `src/test/java/com/google/devtools/common/options/GenericTypeHelperTest.java`.
//!
//! PORT: not ported, dead at the pin (docs/not-ported.md, paragraph "Changed on 2026-12-23,
//! 01:57", which supersedes the row of 2026-12-04): GenericTypeHelperTest (getConverterType,
//! getConverterTypeForGenericExtension, getConverterTypeForGenericExtensionSecondGrade,
//! getConverterTypeForParameterizedType, assignableFromPrimitive, assignableFromSuper,
//! assignableFromSuperSecondGrade) tests `GenericTypeHelper`, which resolves Java generic type
//! parameters by reflection. Nothing at the pin calls `GenericTypeHelper`: a bare-name grep over
//! `src`, `tools` and `third_party` finds only `GenericTypeHelper.java` and this test.
// Java: src/test/java/com/google/devtools/common/options/GenericTypeHelperTest.java
