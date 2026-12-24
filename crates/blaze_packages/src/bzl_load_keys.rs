//! The parts of `BzlLoadValue.Key` and `StarlarkBuiltinsValue` that a hash code below the crates
//! holding the keys needs: an exported `StarlarkProvider`'s (this crate) and a
//! `StarlarkAspectClass`'s (blaze_sky_top's result-map order, which re-exports these). The keys
//! themselves are blaze_sky_loading's `BzlLoadKey`.

use blaze_cmdline::Label;
use blaze_cmdline::RepositoryName;
use blaze_cmdline::repository_name::BUILTINS;
use blaze_util::hash_codes::boolean_hash_code;

/// Java `StarlarkBuiltinsValue.isBuiltinsRepo`.
// Java: com/google/devtools/build/lib/skyframe/StarlarkBuiltinsValue.java:37 StarlarkBuiltinsValue.isBuiltinsRepo
pub fn is_builtins_repo(repo: &RepositoryName) -> bool {
    // Use String.equals(), not RepositoryName.equals(), to force case sensitivity.
    repo.get_name() == BUILTINS.get_name() && repo.is_visible()
}

/// The subclasses of `BzlLoadValue.Key` whose `Class` object Blaze gives a hash code: the keys a
/// `StarlarkAspectClass` can hold (`StarlarkDefinedAspect.export` takes the key of the exporting
/// `.bzl`; `BuildView` and `StarlarkAspectClass.getAspectClassFromName` use `keyForBuild`) and
/// the keys of the exported providers a build reaches.
// Java: com/google/devtools/build/lib/skyframe/BzlLoadValue.java:107 BzlLoadValue.Key
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BzlLoadKeyClass {
    /// `BzlLoadValue.KeyForBuild` (a `.bzl` loaded on behalf of a BUILD file).
    KeyForBuild,
    /// `BzlLoadValue.KeyForBuiltins` (a `.bzl` of `@_builtins`).
    KeyForBuiltins,
}

impl BzlLoadKeyClass {
    /// The class of the simple name `name`, one of the four `BzlLoadValue.Key` subclasses. The
    /// only source of the string is blaze_sky_loading's `BzlLoadKey::class_name`, which the
    /// owner of a .bzl load thread (`SymbolOwner::BzlLoad::key_class`) carries. `None` for
    /// `KeyForBzlmod` and `KeyForBzlmodBootstrap`, which have no class hash code here; any other
    /// string is a new or misspelt class name and panics.
    pub fn of_simple_name(name: &str) -> Option<BzlLoadKeyClass> {
        match name {
            "KeyForBuild" => Some(BzlLoadKeyClass::KeyForBuild),
            "KeyForBuiltins" => Some(BzlLoadKeyClass::KeyForBuiltins),
            "KeyForBzlmod" => None,
            "KeyForBzlmodBootstrap" => None,
            other => panic!("not a BzlLoadValue.Key subclass: {other}"),
        }
    }
}

/// `Object.hashCode()` of the `java.lang.Class` object of a `BzlLoadValue.Key` subclass: its
/// identity hash code, which `BzlLoadValue.Key.hashCode()` mixes in
/// (`HashCodes.hashObjects(getClass(), getLabel())`).
///
/// PORT: java-hash-order, not replicable. An identity hash code is drawn by the JVM when it is
/// first asked for (HotSpot: a thread-local xorshift generator), so it is fixed for one Bazel
/// server and may differ between servers: every Java hash collection that holds an `AspectKey`
/// or a `TopLevelAspectsKey` of a Starlark aspect iterates in an order Bazel itself does not
/// guarantee (cquery with `--experimental_explicit_aspects`; `rdeps` through delegating
/// configured targets; the result and error maps of a build with `--aspects`). Blaze takes one
/// fixed value per class, 0xBAD and 0xBAE (0xBAD is a value HotSpot's generator itself yields,
/// in place of 0), so its order is one of the orders a Bazel server can print. The formulas
/// around the value are Java's.
// Java (JDK): java/lang/Object.java Object.hashCode
pub fn java_class_identity_hash_code(class: BzlLoadKeyClass) -> i32 {
    match class {
        BzlLoadKeyClass::KeyForBuild => 0xBAD,
        BzlLoadKeyClass::KeyForBuiltins => 0xBAE,
    }
}

/// `BzlLoadValue.Key.hashCode()` of a key of class `class` for `label` whose `isBuildPrelude()`
/// is false (every key of an exported aspect: `keyForBuild`; `KeyForBuiltins.isBuildPrelude()`
/// is the default false), given the identity hash code of that class.
pub fn bzl_load_key_java_hash_code(
    class: BzlLoadKeyClass,
    label: &Label,
    class_identity_hash_code: &dyn Fn(BzlLoadKeyClass) -> i32,
) -> i32 {
    bzl_load_key_java_hash_code_of(class, label, false, class_identity_hash_code)
}

/// `BzlLoadValue.Key.hashCode()` of a key of class `class` for `label` with `isBuildPrelude()`
/// `is_build_prelude`, given the identity hash code of that class.
// Java: com/google/devtools/build/lib/skyframe/BzlLoadValue.java:190 BzlLoadValue.Key.hashCode
pub fn bzl_load_key_java_hash_code_of(
    class: BzlLoadKeyClass,
    label: &Label,
    is_build_prelude: bool,
    class_identity_hash_code: &dyn Fn(BzlLoadKeyClass) -> i32,
) -> i32 {
    let is_builtins = class == BzlLoadKeyClass::KeyForBuiltins;
    // int result = HashCodes.hashObjects(getClass(), getLabel());
    let mut result = blaze_util::hash_codes::hash_objects(&[
        class_identity_hash_code(class),
        blaze_config::transitions::label_java_hash_code(label),
    ]);
    // result = 31 * result + Boolean.hashCode(isBuildPrelude());
    result = result
        .wrapping_mul(31)
        .wrapping_add(boolean_hash_code(is_build_prelude));
    // result = 31 * result + Boolean.hashCode(isBuiltins());
    result
        .wrapping_mul(31)
        .wrapping_add(boolean_hash_code(is_builtins))
}
