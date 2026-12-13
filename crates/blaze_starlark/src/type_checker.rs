//! Port of `net.starlark.java.eval.TypeChecker` (Bazel 9.3.2): the subtype relation of the
//! Starlark types and the type of a value, used by `--experimental_starlark_type_checking` at
//! evaluation time (default values, call arguments and return values of a typed `def`).
// Java: net/starlark/java/eval/TypeChecker.java TypeChecker

use starlark::any::ProvidesStaticType;
use starlark::values::Value;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::set::SetRef;
use starlark::values::tuple::TupleRef;

use crate::types;
use crate::types::StarlarkType;

/// The type a Starlark value declares, for a value type whose Java class overrides
/// `StarlarkValue.getStarlarkType` (for example bzlmod's `Facts`, `dict[str, Any]`). Provided via
/// `StarlarkValue::provide`: `demand.provide_value(DeclaredStarlarkType(..))`. A value without it
/// has Java's default, `Types.ANY`.
// Java: net/starlark/java/eval/StarlarkValue.java:22 StarlarkValue.getStarlarkType
#[derive(Clone, Debug, ProvidesStaticType)]
pub struct DeclaredStarlarkType(pub StarlarkType);

// Java: net/starlark/java/eval/TypeChecker.java:42 TypeChecker.isTupleSubtypeOf
fn is_tuple_subtype_of(tuple1: &[StarlarkType], tuple2: &[StarlarkType]) -> bool {
    if tuple1.len() != tuple2.len() {
        return false;
    }
    // Tuples are covariant
    for i in 0..tuple1.len() {
        if !is_subtype_of(&tuple1[i], &tuple2[i]) {
            return false;
        }
    }
    true
}

// Java: net/starlark/java/eval/TypeChecker.java:55 TypeChecker.isUnionSubtypeOf
fn is_union_subtype_of(subtypes1: &[StarlarkType], subtypes2: &[StarlarkType]) -> bool {
    // `new HashSet<>(subtypes1)`; then `removeAll(subtypes2)`, the fast path for exact matches.
    // PORT: Java's `removeAll` compares through `HashMap` or through `ImmutableSet.contains`
    // depending on the two sizes, and the latter misses `float` (see `StarlarkType`'s
    // equality); a type the fast path leaves is removed by the loop below all the same, since
    // `is_subtype_of` is reflexive, so the result is Java's either way.
    let mut remaining_subtypes1: Vec<&StarlarkType> = Vec::new();
    for t in subtypes1 {
        if !remaining_subtypes1.contains(&t) {
            remaining_subtypes1.push(t);
        }
    }
    remaining_subtypes1.retain(|t| !subtypes2.contains(t));

    // This is the price we need to pay for having untagged unions
    for t2 in subtypes2 {
        // we need to call isSubtype, for example isSubtype(List[Int], List[Int | Str])
        for t1 in remaining_subtypes1.clone() {
            if is_subtype_of(t1, t2) {
                remaining_subtypes1.retain(|t| *t != t1);
            }
        }
    }
    remaining_subtypes1.is_empty()
}

/// `TypeChecker.isSubtypeOf(type1, type2)`.
// Java: net/starlark/java/eval/TypeChecker.java:75 TypeChecker.isSubtypeOf
pub fn is_subtype_of(type1: &StarlarkType, type2: &StarlarkType) -> bool {
    use StarlarkType::*;
    // Primitive unification, this way the lattice doesn't collapse
    let (type1, type2) = if matches!(type1, Any) {
        (type2, type2)
    } else if matches!(type2, Any) {
        (type1, type1)
    } else {
        (type1, type2)
    };

    if matches!(type2, Object) {
        return true;
    }

    // normalize unions
    match (type1, type2) {
        (Union(union1), Union(union2)) => return is_union_subtype_of(union1, union2),
        // a|b < b
        (Union(union1), _) => return is_union_subtype_of(union1, std::slice::from_ref(type2)),
        // a < a|b
        (_, Union(union2)) => return is_union_subtype_of(std::slice::from_ref(type1), union2),
        _ => {}
    }

    match (type1, type2) {
        // Immutable collections are covariant. This matches Python's behaviour.
        (Tuple(tuple1), Tuple(tuple2)) => return is_tuple_subtype_of(tuple1, tuple2),
        (Sequence(sequence1), Sequence(sequence2)) => return is_subtype_of(sequence1, sequence2),
        (Mapping(mapping1), Mapping(mapping2)) => {
            return is_equal(&mapping1.0, &mapping2.0) && is_subtype_of(&mapping1.1, &mapping2.1);
        }
        (Collection(collection1), Collection(collection2)) => {
            return is_subtype_of(collection1, collection2);
        }
        // Mutable collections are invariant (which is necessary while the interface supports
        // both reading and modification). This matches Python's behaviour.
        (List(list1), List(list2)) => return is_equal(list1, list2),
        (Dict(dict1), Dict(dict2)) => {
            return is_equal(&dict1.0, &dict2.0) && is_equal(&dict1.1, &dict2.1);
        }
        (Set(set1), Set(set2)) => return is_equal(set1, set2),
        _ => {}
    }

    // Check for supertypes, that is interfaces like Collection[T] or Sequence[T]
    for supertype1 in type1.get_supertypes() {
        if is_subtype_of(&supertype1, type2) {
            return true;
        }
    }

    // `Objects.equals`, with its identity shortcut (so `float` equals itself).
    type1 == type2
}

// Java: net/starlark/java/eval/TypeChecker.java:137 TypeChecker.isEqual
fn is_equal(type1: &StarlarkType, type2: &StarlarkType) -> bool {
    is_subtype_of(type1, type2) && is_subtype_of(type2, type1)
}

/// `TypeChecker.isValueSubtypeOf(value, type2)`.
// Java: net/starlark/java/eval/TypeChecker.java:141 TypeChecker.isValueSubtypeOf
pub fn is_value_subtype_of(value: Value, type2: &StarlarkType) -> bool {
    // Fast path for Any type. `type(value)` below can take long time to evaluate
    if matches!(type2, StarlarkType::Any) {
        return true;
    }
    is_subtype_of(&type_of(value), type2)
}

/// `Types.union` of the types of some values, which are never empty here.
fn union_of_types<'v>(values: impl Iterator<Item = Value<'v>>) -> StarlarkType {
    // `stream().map(TypeChecker::type).collect(toImmutableSet())`; `Types.union` dedups again.
    types::union(values.map(type_of).collect()).expect("a non-empty collection")
}

/// `TypeChecker.type(value)`: the `getStarlarkType()` of a value.
// Java: net/starlark/java/eval/TypeChecker.java:148 TypeChecker.type
pub fn type_of(value: Value) -> StarlarkType {
    if let Some(DeclaredStarlarkType(t)) = value.request_value::<DeclaredStarlarkType>() {
        return t;
    }
    match value.get_type() {
        // Java: net/starlark/java/eval/NoneType.java:30 NoneType.getStarlarkType
        "NoneType" => return StarlarkType::None,
        // `value instanceof Boolean`
        "bool" => return StarlarkType::Bool,
        // `value instanceof String`
        "string" => return StarlarkType::Str,
        // Java: net/starlark/java/eval/StarlarkInt.java:39 StarlarkInt.getStarlarkType
        "int" => return StarlarkType::Int,
        // Java: net/starlark/java/eval/StarlarkFloat.java:30 StarlarkFloat.getStarlarkType
        "float" => return StarlarkType::Float,
        // A `def` (`StarlarkFunction.getStarlarkType`: the function type the type resolver gave
        // it, `ANY` for a lambda) or a builtin (`BuiltinFunction.getStarlarkType`: the callable
        // type of its method descriptor). Neither is recorded on starlark-rust's functions.
        "function" => blaze_util::unported!(
            "StarlarkFunction.getStarlarkType / BuiltinFunction.getStarlarkType (the type of a function value)"
        ),
        _ => {}
    }
    // Java: net/starlark/java/eval/StarlarkList.java:97 StarlarkList.getStarlarkType
    if let Some(list) = ListRef::from_value(value) {
        return if list.is_empty() {
            types::list(StarlarkType::Any)
        } else {
            types::list(union_of_types(list.iter()))
        };
    }
    // Java: net/starlark/java/eval/Dict.java:147 Dict.getStarlarkType
    if let Some(dict) = DictRef::from_value(value) {
        return if dict.len() == 0 {
            types::dict(StarlarkType::Any, StarlarkType::Any)
        } else {
            types::dict(union_of_types(dict.keys()), union_of_types(dict.values()))
        };
    }
    // Java: net/starlark/java/eval/StarlarkSet.java:800 StarlarkSet.getStarlarkType
    if let Some(set) = SetRef::from_value(value) {
        return if set.is_empty() {
            types::set(StarlarkType::Any)
        } else {
            types::set(union_of_types(set.iter()))
        };
    }
    // Java: net/starlark/java/eval/Tuple.java:83 Tuple.getStarlarkType
    if let Some(tuple) = TupleRef::from_value(value) {
        return types::tuple(tuple.iter().map(type_of).collect());
    }
    // Java: net/starlark/java/eval/StarlarkValue.java:22 StarlarkValue.getStarlarkType
    StarlarkType::Any
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::union;
    use StarlarkType::*;

    fn u(ts: Vec<StarlarkType>) -> StarlarkType {
        union(ts).unwrap()
    }

    // Java: net/starlark/java/eval/DynamicTypeCheckTest.java:230 DynamicTypeCheckTest.isSubtypeOf_union
    #[test]
    fn is_subtype_of_union() {
        // repeated elements
        assert_eq!(u(vec![u(vec![None, Bool]), Bool]), u(vec![None, Bool]));
        // associativity doesn't matter
        assert_eq!(
            u(vec![u(vec![None, Bool]), Str]),
            u(vec![None, u(vec![Str, Bool])])
        );
        // any and unions
        assert!(is_subtype_of(&Any, &u(vec![Int, Bool])));
        assert!(is_subtype_of(&u(vec![Int, Bool]), &Any));
        // any inside unions
        assert!(!is_subtype_of(&u(vec![Any, Bool]), &Int));
        assert!(is_subtype_of(&u(vec![Any]), &Int));
        assert!(is_subtype_of(&Int, &u(vec![Any, Bool])));
        // object and unions
        assert!(!is_subtype_of(&Object, &u(vec![Int, Bool])));
        assert!(is_subtype_of(&u(vec![Int, Bool]), &Object));
        // object inside unions
        assert!(!is_subtype_of(&u(vec![Object, Bool]), &Int));
        assert!(!is_subtype_of(&u(vec![Object]), &Int));
        assert!(is_subtype_of(&Int, &u(vec![Object, Bool])));
        // bonus: any and object inside union
        assert!(!is_subtype_of(&u(vec![Any, Object]), &Int));
        assert!(is_subtype_of(&u(vec![Any, Object]), &u(vec![Any, Int])));
    }

    /// The subtype facts behind DynamicTypeCheckTest's runtime cases (lists invariant, tuples
    /// and mappings covariant in values, interfaces through supertypes).
    #[test]
    fn collection_variance_follows_the_runtime_cases() {
        let none_int = u(vec![None, Int]);
        // invariance
        assert!(!is_subtype_of(
            &types::list(Int),
            &types::list(none_int.clone())
        ));
        // tuple covariance
        assert!(is_subtype_of(
            &types::tuple(vec![Int]),
            &types::tuple(vec![none_int.clone()])
        ));
        assert!(!is_subtype_of(
            &types::tuple(vec![Int]),
            &types::tuple(vec![Int, Str])
        ));
        // Mapping: covariant in value, invariant in key
        assert!(is_subtype_of(
            &types::dict(Str, Int),
            &types::mapping(Str, none_int.clone())
        ));
        assert!(!is_subtype_of(
            &types::dict(Str, Int),
            &types::mapping(u(vec![None, Str]), Int)
        ));
        // Collection and Sequence through supertypes
        assert!(is_subtype_of(
            &types::dict(Str, Int),
            &types::collection(Str)
        ));
        assert!(!is_subtype_of(&types::set(Int), &types::sequence(Int)));
        assert!(is_subtype_of(
            &types::tuple(vec![Str, Int]),
            &types::collection(u(vec![Int, Str]))
        ));
        assert!(is_subtype_of(
            &types::list(types::list(Str)),
            &types::collection(types::collection(Str))
        ));
        // int is not below float
        assert!(!is_subtype_of(&Int, &Float));
        assert!(is_subtype_of(&Float, &Float));
    }

    /// `TypeChecker.type` of the evaluated expression, as a string.
    fn type_string(expr: &str) -> String {
        use starlark::environment::{Globals, LibraryExtension, Module};
        use starlark::eval::Evaluator;
        use starlark::syntax::{AstModule, Dialect};

        let ast = AstModule::parse("t.bzl", expr.to_owned(), &Dialect::Extended).unwrap();
        let globals = Globals::extended_by(&[LibraryExtension::SetType]);
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            let v = eval.eval_module(ast, &globals).unwrap();
            type_of(v).to_string()
        })
    }

    /// The value types in DynamicTypeCheckTest's expected messages ("got value of type ...").
    // Java: net/starlark/java/eval/DynamicTypeCheckTest.java:63 DynamicTypeCheckTest.runtimeTypecheck_primitiveTypes
    #[test]
    fn the_type_of_a_value_is_the_one_java_prints() {
        for (expr, want) in [
            ("None", "None"),
            ("True", "bool"),
            ("1", "int"),
            ("1 << 100", "int"),
            ("1.1", "float"),
            ("'abc'", "str"),
            ("[True]", "list[bool]"),
            ("[]", "list[Any]"),
            ("[[1], [True]]", "list[list[int]|list[bool]]"),
            ("[[1, True]]", "list[list[int|bool]]"),
            ("{'a': 1}", "dict[str, int]"),
            ("{}", "dict[Any, Any]"),
            ("{1: ['a', 1]}", "dict[int, list[str|int]]"),
            ("set([True])", "set[bool]"),
            ("set()", "set[Any]"),
            ("(1, 2)", "tuple[int, int]"),
            ("(1,)", "tuple[int]"),
            // Java's `FloatType.equals` quirk (see `types::union`); oracle: sweep-2 ws-types //d.
            ("[1.0, 2.0]", "list[float|float]"),
        ] {
            assert_eq!(type_string(expr), want, "{expr}");
        }
    }
}
