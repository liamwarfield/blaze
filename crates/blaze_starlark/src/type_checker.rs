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
use crate::types::{CallableType, StarlarkType};

/// The type a Starlark value declares, for a value type whose Java class overrides
/// `StarlarkValue.getStarlarkType` (for example bzlmod's `Facts`, `dict[str, Any]`). Provided via
/// `StarlarkValue::provide`: `demand.provide_value(DeclaredStarlarkType(..))`. A value without it
/// has Java's default, `Types.ANY`.
// Java: net/starlark/java/eval/StarlarkValue.java:22 StarlarkValue.getStarlarkType
#[derive(Clone, Debug, ProvidesStaticType)]
pub struct DeclaredStarlarkType(pub StarlarkType);

/// The static type of a `def` (Java `Resolver.Function.getFunctionType()`, a `CallableType`), as
/// blaze_starlark hands it to the evaluator (starlark-rust patch 0098) and reads it back in
/// [`type_of`]. The evaluator asks it for the dynamic checks of a call.
// Java: net/starlark/java/types/Types.java:225 Types.CallableType
pub struct JavaCallable(pub CallableType);

impl starlark::eval::JavaFunctionType for JavaCallable {
    // Java: net/starlark/java/eval/StarlarkFunction.java:548 StarlarkFunction.ArgumentProcessor.call (functionType.getParameterTypes().size())
    fn parameter_count(&self) -> usize {
        self.0.parameter_types.len()
    }

    // Java: net/starlark/java/eval/StarlarkFunction.java:553 StarlarkFunction.ArgumentProcessor.call (the argument's dynamic type check)
    fn check_parameter<'v>(&self, index: usize, value: Value<'v>) -> Option<(String, String)> {
        let parameter_type = self.0.get_parameter_type_by_pos(index);
        (!is_value_subtype_of(value, parameter_type))
            .then(|| (type_of(value).to_string(), parameter_type.to_string()))
    }

    // Java: net/starlark/java/eval/StarlarkFunction.java:582 StarlarkFunction.ArgumentProcessor.call (the return value's dynamic type check)
    fn check_return<'v>(&self, value: Value<'v>) -> Option<(String, String)> {
        let return_type = &self.0.return_type;
        (!is_value_subtype_of(value, return_type))
            .then(|| (type_of(value).to_string(), return_type.to_string()))
    }
}

/// The `def` types of one file, by the byte offset of a `def`'s name or a `lambda`'s keyword
/// (Java: each resolved function's `getFunctionType()`), for
/// `Evaluator::set_java_function_types`.
pub struct JavaTypes(pub Vec<(u32, std::sync::Arc<dyn starlark::eval::JavaFunctionType>)>);

impl starlark::eval::JavaFunctionTypes for JavaTypes {
    fn function_type(
        &self,
        declaration_offset: u32,
    ) -> Option<std::sync::Arc<dyn starlark::eval::JavaFunctionType>> {
        self.0
            .iter()
            .find(|(offset, _)| *offset == declaration_offset)
            .map(|(_, t)| std::sync::Arc::clone(t))
    }
}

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

/// The callable types of Bazel's builtin functions: Java's own `MethodDescriptor.getStarlarkType`
/// (MethodDescriptor.java:390) of every builtin of the oracle's server jar, written by
/// `scripts/java-callable-types/run` (which says how each builtin's descriptor is chosen). Columns:
/// receiver (the Java receiver's `Starlark.classType`; "" for a global function of a class without
/// a `@StarlarkBuiltin`, so `glob` is `native.glob` in both places it is reached), method, type
/// (encoded, see [`parse_encoded_type`]), Java classes, the `@StarlarkMethod`'s file and line, the
/// `Starlark.addMethods` call site of a global, and the method's semantics flags.
const JAVA_CALLABLE_TYPES: &str = include_str!("java_callable_types.tsv");

/// The rows of [`JAVA_CALLABLE_TYPES`] by (receiver, method).
fn java_callable_types() -> &'static std::collections::HashMap<(String, String), Vec<StarlarkType>>
{
    static TABLE: std::sync::OnceLock<
        std::collections::HashMap<(String, String), Vec<StarlarkType>>,
    > = std::sync::OnceLock::new();
    TABLE.get_or_init(|| parse_java_callable_types(JAVA_CALLABLE_TYPES))
}

/// Parses the rows of a `scripts/java-callable-types` table.
fn parse_java_callable_types(
    tsv: &str,
) -> std::collections::HashMap<(String, String), Vec<StarlarkType>> {
    let mut table: std::collections::HashMap<(String, String), Vec<StarlarkType>> =
        std::collections::HashMap::new();
    for line in tsv.lines() {
        let columns: Vec<&str> = line.split('\t').collect();
        assert_eq!(columns.len(), 8, "a row of java_callable_types.tsv: {line}");
        table
            .entry((columns[0].to_owned(), columns[1].to_owned()))
            .or_default()
            .push(parse_encoded_type(columns[2]));
    }
    table
}

/// A type as `scripts/java-callable-types` encodes it: `Any`, `object`, `None`, `bool`, `int`,
/// `float`, `str`, `list(T)`, `set(T)`, `Collection(T)`, `Sequence(T)`, `dict(K,V)`,
/// `Mapping(K,V)`, `tuple(T,...)`, `union(T,...)`, and
/// `callable([names],[types],positional_only,positional,[mandatory],varargs,kwargs,return)` with
/// `-` for an absent varargs or kwargs type. Each is the Java type's own value (a union keeps its
/// `getTypes()` order, so it is built as it is, not through `Types.union`).
fn parse_encoded_type(text: &str) -> StarlarkType {
    struct Parser<'a> {
        text: &'a str,
        pos: usize,
    }
    impl Parser<'_> {
        fn fail(&self) -> ! {
            panic!(
                "a malformed type in java_callable_types.tsv at {}: {}",
                self.pos, self.text
            )
        }
        fn peek(&self) -> Option<u8> {
            self.text.as_bytes().get(self.pos).copied()
        }
        fn eat(&mut self, c: u8) {
            if self.peek() != Some(c) {
                self.fail();
            }
            self.pos += 1;
        }
        fn word(&mut self) -> &str {
            let start = self.pos;
            while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            {
                self.pos += 1;
            }
            &self.text[start..self.pos]
        }
        fn number(&mut self) -> usize {
            self.word().parse().unwrap_or_else(|_| self.fail())
        }
        /// `[a,b,...]` of words.
        fn names(&mut self) -> Vec<String> {
            self.eat(b'[');
            let mut names = Vec::new();
            while self.peek() != Some(b']') {
                names.push(self.word().to_owned());
                if self.peek() == Some(b',') {
                    self.pos += 1;
                }
            }
            self.eat(b']');
            names
        }
        /// `T,T,...` up to `close`.
        fn types(&mut self, close: u8) -> Vec<StarlarkType> {
            let mut types = Vec::new();
            while self.peek() != Some(close) {
                types.push(self.ty());
                if self.peek() == Some(b',') {
                    self.pos += 1;
                }
            }
            types
        }
        fn optional(&mut self) -> Option<StarlarkType> {
            if self.peek() == Some(b'-') {
                self.pos += 1;
                Option::None
            } else {
                Some(self.ty())
            }
        }
        fn ty(&mut self) -> StarlarkType {
            let name = self.word().to_owned();
            let simple = match name.as_str() {
                "Any" => Some(StarlarkType::Any),
                "object" => Some(StarlarkType::Object),
                "None" => Some(StarlarkType::None),
                "bool" => Some(StarlarkType::Bool),
                "int" => Some(StarlarkType::Int),
                "float" => Some(StarlarkType::Float),
                "str" => Some(StarlarkType::Str),
                _ => Option::None,
            };
            if let Some(t) = simple {
                return t;
            }
            self.eat(b'(');
            let t = if name == "callable" {
                let parameter_names = self.names();
                self.eat(b',');
                self.eat(b'[');
                let parameter_types = self.types(b']');
                self.eat(b']');
                self.eat(b',');
                let num_positional_only = self.number();
                self.eat(b',');
                let num_positional = self.number();
                self.eat(b',');
                let mandatory = self.names();
                self.eat(b',');
                let varargs = self.optional();
                self.eat(b',');
                let kwargs = self.optional();
                self.eat(b',');
                let return_type = self.ty();
                StarlarkType::Callable(std::sync::Arc::new(types::callable(
                    parameter_names,
                    parameter_types,
                    num_positional_only,
                    num_positional,
                    mandatory,
                    varargs,
                    kwargs,
                    return_type,
                )))
            } else {
                let mut args = self.types(b')');
                let mut one = || {
                    if args.len() != 1 {
                        self.fail();
                    }
                    args.pop().unwrap()
                };
                match name.as_str() {
                    "list" => types::list(one()),
                    "set" => types::set(one()),
                    "Collection" => types::collection(one()),
                    "Sequence" => types::sequence(one()),
                    "dict" | "Mapping" if args.len() == 2 => {
                        let value = args.pop().unwrap();
                        let key = args.pop().unwrap();
                        if name == "dict" {
                            types::dict(key, value)
                        } else {
                            types::mapping(key, value)
                        }
                    }
                    "tuple" => types::tuple(args),
                    "union" => StarlarkType::Union(std::sync::Arc::new(args)),
                    _ => self.fail(),
                }
            };
            self.eat(b')');
            t
        }
    }
    let mut parser = Parser { text, pos: 0 };
    let t = parser.ty();
    if parser.pos != text.len() {
        parser.fail();
    }
    t
}

/// `BuiltinFunction.getStarlarkType()`: `desc.getStarlarkType()`, the callable type of the method
/// descriptor the function holds, looked up by patch 0100's key: `(Some(receiver), method)` for a
/// method bound to a value or a function of a module registered with patch 0101's
/// `GlobalsBuilder::java_receiver` (`native.glob` and BUILD `glob` are `("native", "glob")`),
/// `(None, name)` for a global function (receiver "" in the table).
///
/// The table is Java's (`java_callable_types_table_is_regenerated` compares it with the
/// generator's output), so a key with a Java receiver always has exactly one row. A global
/// function without a row is a builtin Blaze registers that Java does not have (a test-only
/// builtin), and has no Java type to give.
// Java: net/starlark/java/eval/BuiltinFunction.java:59 BuiltinFunction.getStarlarkType
fn builtin_function_type(value: Value) -> StarlarkType {
    let Some((receiver, method)) = starlark::values::function::java_builtin_key(value) else {
        unreachable!(
            "BuiltinFunction.getStarlarkType: every builtin_function_or_method value (patch \
             0009) is a NativeFunction or a bound method, which have a key (patch 0100)"
        )
    };
    let receiver = receiver.unwrap_or_default();
    match java_callable_types()
        .get(&(receiver.clone(), method.clone()))
        .map(Vec::as_slice)
    {
        Some([t]) => t.clone(),
        Some(ts) => unreachable!(
            "BuiltinFunction.getStarlarkType: ({receiver:?}, {method:?}) has {} rows in \
             java_callable_types.tsv; the generator prints one per method descriptor (see \
             java_callable_types_table_is_regenerated)",
            ts.len()
        ),
        Option::None if !receiver.is_empty() => unreachable!(
            "BuiltinFunction.getStarlarkType: no row for ({receiver:?}, {method:?}) in \
             java_callable_types.tsv, which holds every method of a Java receiver (see \
             java_callable_types_table_is_regenerated)"
        ),
        Option::None => panic!("Blaze-only builtin, no Java counterpart: {method}"),
    }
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
        "function" => {
            return match starlark::eval::DefModule::def_java_function_type(value) {
                // A `def` or `lambda`: the function type the type resolver gave it, `ANY` when
                // it has none (a lambda, or a file that is not type checked).
                // Java: net/starlark/java/eval/StarlarkFunction.java:96 StarlarkFunction.getStarlarkType
                Some(Some(t)) => {
                    let t: &dyn std::any::Any = &*t;
                    StarlarkType::Callable(std::sync::Arc::new(
                        t.downcast_ref::<JavaCallable>()
                            .expect("blaze_starlark gives the evaluator only JavaCallable types")
                            .0
                            .clone(),
                    ))
                }
                Some(None) => StarlarkType::Any,
                // Not a `def` or `lambda`: no other value has the type "function".
                None => unreachable!("a value of type 'function' that is not a def or lambda"),
            };
        }
        // A builtin function or a method bound to a value (patch 0009's type name, Java's
        // `BuiltinFunction`): the callable type of its method descriptor.
        starlark::values::function::BUILTIN_FUNCTION_TYPE => return builtin_function_type(value),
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
            // `keySet()`: a key-tracking dict (`ctx.var` when required fragments are tracked)
            // records every key as accessed (Dict.java:822 ImmutableKeyTrackingDict.keySet);
            // `isEmpty()` and `values()` record nothing.
            starlark::values::dict::dict_record_all_keys_accessed(value);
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

    /// `TypeChecker.type` of function values (TypeChecker.java:150): a `def` the evaluator was
    /// given a type for has that `CallableType` (StarlarkFunction.java:96), a `lambda` without one
    /// is `ANY`, a `def` of a file that is not type checked is `ANY`, and a builtin has its method
    /// descriptor's type (BuiltinFunction.java:59). Blaze-only test: Java's DynamicTypeCheckTest reaches these
    /// through whole evaluations (`runtimeTypecheck_primitiveTypes`'s `f(g)`, `lambdaDoesntFail`),
    /// which need the embedder wiring of patch 0098 in eval.rs.
    #[test]
    fn type_of_a_function_value() {
        use starlark::environment::{Globals, Module};
        use starlark::eval::{Evaluator, JavaFunctionType};
        use starlark::syntax::{AstModule, Dialect};
        use std::sync::Arc;

        let src = "def f(x):\n    return x\ng = lambda: 1\nb = len\n";
        let at = src.find("def f").unwrap() + "def ".len();
        let ty = types::callable(
            vec!["x".to_owned()],
            vec![Int],
            0,
            1,
            vec!["x".to_owned()],
            Option::None,
            Option::None,
            Str,
        );
        let java_types = JavaTypes(vec![(
            at as u32,
            Arc::new(JavaCallable(ty.clone())) as Arc<dyn JavaFunctionType>,
        )]);
        let globals = Globals::standard();
        for typed in [true, false] {
            let ast = AstModule::parse("t.bzl", src.to_owned(), &Dialect::Extended).unwrap();
            Module::with_temp_heap(|module| {
                let mut eval = Evaluator::new(&module);
                if typed {
                    eval.set_java_function_types(Some(&java_types));
                }
                eval.eval_module(ast, &globals).unwrap();
                drop(eval);
                let f = module.get("f").unwrap();
                if typed {
                    assert_eq!(type_of(f), Callable(Arc::new(ty.clone())));
                    assert_eq!(ty.to_signature_string(), "(x: int) -> str");
                    assert!(is_value_subtype_of(f, &Callable(Arc::new(ty.clone()))));
                    assert!(!is_value_subtype_of(f, &Int));
                } else {
                    assert_eq!(type_of(f), Any);
                }
                assert!(is_value_subtype_of(f, &Any));
                assert_eq!(type_of(module.get("g").unwrap()), Any);
                // A builtin: its row of java_callable_types.tsv (MethodLibrary.len).
                let Callable(len_type) = type_of(module.get("b").unwrap()) else {
                    panic!("len's type is a callable type")
                };
                assert_eq!(
                    len_type.to_signature_string(),
                    "(Collection[object]|str, /) -> int"
                );
                starlark::Result::Ok(())
            })
            .unwrap();
        }
    }

    /// A module of its own: the test module's `use StarlarkType::*` would shadow names the macro
    /// expands to.
    mod blaze_only {
        #[starlark::starlark_module]
        pub(super) fn blaze_only_test_globals(builder: &mut starlark::environment::GlobalsBuilder) {
            fn blaze_only_test_builtin() -> starlark::Result<starlark::values::none::NoneType> {
                Ok(starlark::values::none::NoneType)
            }
        }
    }

    /// A global builtin that is not in Java's table (here one registered only by this test) has
    /// no Java type: it fails loudly, naming it. Blaze-only test (root's ruling on the
    /// reclassification of builtin_function_type).
    #[test]
    #[should_panic(expected = "Blaze-only builtin, no Java counterpart: blaze_only_test_builtin")]
    fn a_blaze_only_global_builtin_has_no_java_type() {
        use starlark::environment::{GlobalsBuilder, Module};
        use starlark::eval::Evaluator;
        use starlark::syntax::{AstModule, Dialect};

        let globals = GlobalsBuilder::new()
            .with(blaze_only::blaze_only_test_globals)
            .build();
        let ast = AstModule::parse(
            "t.bzl",
            "b = blaze_only_test_builtin\n".to_owned(),
            &Dialect::Extended,
        )
        .unwrap();
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            type_of(module.get("b").unwrap());
            starlark::Result::Ok(())
        })
        .unwrap();
    }

    /// `TypeChecker.type` of a key-tracking dict (`ctx.var`) reads it through `keySet()`
    /// (Dict.java:147 Dict.getStarlarkType), which records every key as accessed
    /// (Dict.java:822 ImmutableKeyTrackingDict.keySet); an empty one is read through `isEmpty()`
    /// and records nothing. Blaze-only test: Java has no unit test of this path.
    #[test]
    fn type_of_a_key_tracking_dict_records_all_keys() {
        use starlark::collections::SmallMap;
        use starlark::environment::Module;
        use starlark::values::dict::{Dict, alloc_immutable_key_tracking_dict, dict_accessed_keys};
        Module::with_temp_heap(|module| {
            let heap = module.heap();
            let mut content = SmallMap::new();
            for (k, v) in [("CC", "gcc"), ("COMPILATION_MODE", "fastbuild")] {
                content.insert_hashed(
                    heap.alloc_str(k).to_value().get_hashed().unwrap(),
                    heap.alloc_str(v).to_value(),
                );
            }
            let vars = alloc_immutable_key_tracking_dict(heap, Dict::new(content));
            assert!(dict_accessed_keys(vars).unwrap().is_empty());
            assert_eq!(type_of(vars), types::dict(Str, Str));
            let accessed: Vec<String> = dict_accessed_keys(vars)
                .unwrap()
                .iter()
                .map(|k| k.unpack_str().unwrap().to_owned())
                .collect();
            assert_eq!(accessed, ["CC", "COMPILATION_MODE"]);

            let empty = alloc_immutable_key_tracking_dict(heap, Dict::new(SmallMap::new()));
            assert_eq!(type_of(empty), types::dict(Any, Any));
            assert!(dict_accessed_keys(empty).unwrap().is_empty());
            starlark::Result::Ok(())
        })
        .unwrap();
    }

    /// `name: type` as DynamicTypeCheckTest prints a type: a callable type by its
    /// `toSignatureString()`, any other by `toString()`.
    fn describe(name: &str, t: &StarlarkType) -> String {
        match t {
            Callable(c) => format!("{name}: {}", c.to_signature_string()),
            t => format!("{name}: {t}"),
        }
    }

    /// `name: type` of every attribute of `value` (`Starlark.dir`, `Starlark.getattr`).
    fn attribute_types(src: &str) -> Vec<String> {
        use starlark::environment::{Globals, Module};
        use starlark::eval::Evaluator;
        use starlark::syntax::{AstModule, Dialect};
        let ast = AstModule::parse("t.bzl", src.to_owned(), &Dialect::Extended).unwrap();
        let globals = Globals::extended_internal();
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            let value = module.get("v").unwrap();
            let names = value.dir_attr();
            let described = names
                .iter()
                .map(|name| {
                    let attribute = value.get_attr(name, module.heap()).unwrap().unwrap();
                    describe(name, &type_of(attribute))
                })
                .collect::<Vec<_>>();
            starlark::Result::Ok(described)
        })
        .unwrap()
    }

    fn assert_contains_at_least(actual: &[String], expected: &[&str]) {
        for e in expected {
            assert!(actual.iter().any(|a| a == e), "{e} not in {actual:#?}");
        }
    }

    // Java: net/starlark/java/eval/DynamicTypeCheckTest.java:272 DynamicTypeCheckTest.testStarlarkUniverseTypes
    #[test]
    fn test_starlark_universe_types() {
        // `Starlark.UNIVERSE`: Blaze's universe (crate::env::universe_builder) and the
        // constants True, False and None, which starlark-rust resolves without a global.
        let globals =
            crate::env::universe_builder(&crate::semantics::StarlarkSemantics::default()).build();
        let mut described = vec![
            describe("False", &type_of(Value::new_bool(false))),
            describe("True", &type_of(Value::new_bool(true))),
            describe("None", &type_of(Value::new_none())),
        ];
        for (name, value) in globals.iter() {
            described.push(describe(name, &type_of(value.to_value())));
        }
        assert_contains_at_least(
            &described,
            &[
                "False: bool",
                "True: bool",
                "None: None",
                "hash: (str, /) -> int",
                "bool: ([object], /) -> bool",
                "getattr: (object, str, [object], /) -> Any",
                "hasattr: (object, str, /) -> bool",
                "repr: (object, /) -> str",
                "str: (object, /) -> str",
                "type: (object, /) -> str",
                "float: ([str|bool|int|float], /) -> float",
                "int: (str|bool|int|float, /, base: [int]) -> int",
                "dir: (object, /) -> list[str]",
                "all: (Collection[object], /) -> bool",
                "any: (Collection[object], /) -> bool",
                "range: (int, [int], [int], /) -> Sequence[int]",
                "len: (Collection[object]|str, /) -> int",
            ],
        );
    }

    // Java: net/starlark/java/eval/DynamicTypeCheckTest.java:305 DynamicTypeCheckTest.testStringFields
    #[test]
    fn test_string_fields() {
        let described = attribute_types("v = 'Hello!'\n");
        assert_contains_at_least(
            &described,
            &[
                "capitalize: (str, /) -> str",
                "count: (str, str, [int|None], [int|None], /) -> int",
                "elems: (str, /) -> Sequence[str]",
                "find: (str, str, [int|None], [int|None], /) -> int",
                "index: (str, str, [int|None], [int|None], /) -> int",
                "isalnum: (str, /) -> bool",
                "isalpha: (str, /) -> bool",
                "isdigit: (str, /) -> bool",
                "islower: (str, /) -> bool",
                "isspace: (str, /) -> bool",
                "istitle: (str, /) -> bool",
                "isupper: (str, /) -> bool",
                "join: (str, Collection[str], /) -> str",
                "lower: (str, /) -> str",
                "lstrip: (str, [str|None], /) -> str",
                "removeprefix: (str, str, /) -> str",
                "removesuffix: (str, str, /) -> str",
                "replace: (str, str, str, [int], /) -> str",
                "rfind: (str, str, [int|None], [int|None], /) -> int",
                "rindex: (str, str, [int|None], [int|None], /) -> int",
                "rsplit: (str, /, sep: str, maxsplit: [int]) -> list[str]",
                "rstrip: (str, [str|None], /) -> str",
                "split: (str, /, sep: str, maxsplit: [int]) -> list[str]",
                "splitlines: (str, [bool], /) -> Sequence[str]",
                "strip: (str, [str|None], /) -> str",
                "title: (str, /) -> str",
                "upper: (str, /) -> str",
            ],
        );
        // TODO(ilist@): format (args,kwargs), partition, rpartition (returns tuple), startswith,
        // endswith (takes tuple)
    }

    // Java: net/starlark/java/eval/DynamicTypeCheckTest.java:353 DynamicTypeCheckTest.testListFields
    #[test]
    fn test_list_fields() {
        let mut described = attribute_types("v = ['abc']\n");
        described.sort();
        // TODO(ilist@): Any should be string. Handle type variables
        let mut expected = vec![
            "append: (Any, /) -> None",
            "clear: () -> None",
            "extend: (Collection[Any], /) -> None",
            "index: (Any, [int], [int], /) -> int",
            "insert: (int, Any, /) -> None",
            "pop: ([int], /) -> Any",
            "remove: (Any, /) -> None",
        ];
        expected.sort();
        assert_eq!(described, expected);
    }

    /// Every row of java_callable_types.tsv parses, and its encoding reads back the Java type:
    /// the signature strings of a few rows, compared with Java's `toSignatureString()` as
    /// DynamicTypeCheckTest records them.
    #[test]
    fn java_callable_types_table_parses() {
        let table = java_callable_types();
        assert!(table.len() > 500, "{} keys", table.len());
        for ((receiver, method), types) in table {
            assert_eq!(
                types.len(),
                1,
                "{receiver}.{method} has {} types",
                types.len()
            );
        }
        let signature = |r: &str, m: &str| match &table[&(r.to_owned(), m.to_owned())][0] {
            Callable(c) => c.to_signature_string(),
            t => panic!("{r}.{m}: {t}"),
        };
        assert_eq!(signature("", "len"), "(Collection[object]|str, /) -> int");
        assert_eq!(signature("list", "pop"), "([int], /) -> Any");
        assert_eq!(
            signature("string", "split"),
            "(str, /, sep: str, maxsplit: [int]) -> list[str]"
        );
    }

    /// The table equals what the generator prints now (Blaze-only: the regenerate-and-compare
    /// check of root's ruling). Skipped, with a message, where the oracle's server jar, the
    /// pinned source or a JDK 21 or newer is absent; it fetches nothing.
    #[test]
    fn java_callable_types_table_is_regenerated() {
        let home = std::env::var("HOME").unwrap_or_default();
        let jar = format!(
            "{home}/.cache/blaze/oracle-out/ur/install/58cf1ecbff441bac762b0050d6da21e9/A-server.jar"
        );
        let src = format!("{home}/.cache/blaze/src/bazel-9.3.2");
        if !std::path::Path::new(&jar).is_file() || !std::path::Path::new(&src).is_dir() {
            eprintln!(
                "SKIPPED java_callable_types_table_is_regenerated: no oracle jar {jar} or source {src}"
            );
            return;
        }
        let version = std::process::Command::new("java").arg("-version").output();
        let major = version.ok().filter(|o| o.status.success()).and_then(|o| {
            let text = String::from_utf8_lossy(&o.stderr).into_owned();
            let quoted = text.split('"').nth(1)?.to_owned();
            quoted.split('.').next()?.parse::<u32>().ok()
        });
        if !major.is_some_and(|m| m >= 21) {
            eprintln!(
                "SKIPPED java_callable_types_table_is_regenerated: no JDK 21 or newer on PATH"
            );
            return;
        }
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/java-callable-types/run"
        );
        let output = std::process::Command::new(script)
            .arg(&jar)
            .arg(&src)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{script} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout) == JAVA_CALLABLE_TYPES,
            "crates/blaze_starlark/src/java_callable_types.tsv differs from the generator's output; \
             regenerate it with scripts/java-callable-types/run"
        );
    }

    /// The builtins of the core values (the universe, and the methods of a string, list, dict,
    /// set and tuple) all have a row (Blaze-only: a builtin without one would be `unported!`).
    #[test]
    fn every_core_builtin_has_a_row() {
        use starlark::environment::{Globals, Module};
        use starlark::eval::Evaluator;
        use starlark::syntax::{AstModule, Dialect};
        let mut missing = Vec::new();
        let mut check = |value: Value| {
            if let Some((receiver, method)) = starlark::values::function::java_builtin_key(value) {
                let key = (receiver.unwrap_or_default(), method);
                if !java_callable_types().contains_key(&key) {
                    missing.push(format!("{}.{}", key.0, key.1));
                }
            }
        };
        let universe =
            crate::env::universe_builder(&crate::semantics::StarlarkSemantics::default()).build();
        for (_, value) in universe.iter() {
            check(value.to_value());
        }
        let src = "values = ['s', [1], {1: 2}, set([1]), (1,), range(1)]\n";
        let ast = AstModule::parse("t.bzl", src.to_owned(), &Dialect::Extended).unwrap();
        let globals = Globals::extended_internal();
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            let values = module.get("values").unwrap();
            for value in ListRef::from_value(values).unwrap().iter() {
                for name in value.dir_attr() {
                    check(value.get_attr(&name, module.heap()).unwrap().unwrap());
                }
            }
            starlark::Result::Ok(())
        })
        .unwrap();
        missing.sort();
        assert!(missing.is_empty(), "builtins without a row: {missing:?}");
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
