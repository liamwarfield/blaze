//! Port of `net.starlark.java.types.Types` and `StarlarkType` (Bazel 9.3.2): the Starlark types of
//! `--experimental_starlark_type_checking`, their constructors (`list[...]`, `dict[...]`, ...)
//! and the universe of type names that type annotations resolve in.
// Java: net/starlark/java/types/Types.java Types
// Java: net/starlark/java/types/StarlarkType.java StarlarkType

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A Starlark type (Java `StarlarkType` and its subclasses in `Types`).
#[derive(Clone, Debug)]
pub enum StarlarkType {
    /// `Types.ANY`: the type of an unannotated value.
    Any,
    /// `Types.OBJECT`.
    Object,
    /// `Types.NONE`.
    None,
    /// `Types.BOOL`.
    Bool,
    /// `Types.INT`.
    Int,
    /// `Types.FLOAT`.
    Float,
    /// `Types.STR`.
    Str,
    /// `Types.CallableType`.
    Callable(Arc<CallableType>),
    /// `Types.UnionType`: its types in the order they were first given (an `ImmutableSet`).
    Union(Arc<Vec<StarlarkType>>),
    /// `Types.ListType`.
    List(Arc<StarlarkType>),
    /// `Types.DictType`.
    Dict(Arc<(StarlarkType, StarlarkType)>),
    /// `Types.SetType`.
    Set(Arc<StarlarkType>),
    /// `Types.TupleType`.
    Tuple(Arc<Vec<StarlarkType>>),
    /// `Types.CollectionType`.
    Collection(Arc<StarlarkType>),
    /// `Types.SequenceType`.
    Sequence(Arc<StarlarkType>),
    /// `Types.MappingType`.
    Mapping(Arc<(StarlarkType, StarlarkType)>),
}

/// `Types.CallableType` (`GeneralCallableType`).
// Java: net/starlark/java/types/Types.java:225 Types.CallableType
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CallableType {
    pub parameter_names: Vec<String>,
    pub parameter_types: Vec<StarlarkType>,
    pub num_positional_only_parameters: usize,
    pub num_positional_parameters: usize,
    /// An `ImmutableSet`, in insertion order.
    pub mandatory_parameters: Vec<String>,
    pub varargs_type: Option<StarlarkType>,
    pub kwargs_type: Option<StarlarkType>,
    pub return_type: StarlarkType,
}

impl PartialEq for StarlarkType {
    /// Java's `equals` of each type class. PORT: Java's `FloatType.equals` tests `instanceof
    /// Float`, which is `java.lang.Float` there, so it is false even for `FLOAT` itself; Java
    /// code that compares with `Objects.equals` or `==` still finds `FLOAT` equal to itself
    /// (identity), which is what this equality gives. The one place where Java uses `equals`
    /// alone, the deduplication of a union's types, keeps Java's behaviour ([`union`]).
    fn eq(&self, other: &Self) -> bool {
        use StarlarkType::*;
        match (self, other) {
            (Any, Any)
            | (Object, Object)
            | (None, None)
            | (Bool, Bool)
            | (Int, Int)
            | (Float, Float)
            | (Str, Str) => true,
            (Callable(a), Callable(b)) => a == b,
            // `ImmutableSet.equals`: the same elements, in any order.
            (Union(a), Union(b)) => a.len() == b.len() && a.iter().all(|t| b.contains(t)),
            (List(a), List(b))
            | (Set(a), Set(b))
            | (Collection(a), Collection(b))
            | (Sequence(a), Sequence(b)) => a == b,
            (Dict(a), Dict(b)) | (Mapping(a), Mapping(b)) => a == b,
            (Tuple(a), Tuple(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for StarlarkType {}

impl Hash for StarlarkType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            StarlarkType::Callable(c) => c.hash(state),
            // Order-insensitive, as `ImmutableSet.hashCode` (the sum of the elements' hashes).
            StarlarkType::Union(ts) => {
                let mut sum: u64 = 0;
                for t in ts.iter() {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    t.hash(&mut h);
                    sum = sum.wrapping_add(h.finish());
                }
                sum.hash(state);
            }
            StarlarkType::List(t)
            | StarlarkType::Set(t)
            | StarlarkType::Collection(t)
            | StarlarkType::Sequence(t) => t.hash(state),
            StarlarkType::Dict(kv) | StarlarkType::Mapping(kv) => kv.hash(state),
            StarlarkType::Tuple(ts) => ts.hash(state),
            _ => {}
        }
    }
}

impl fmt::Display for StarlarkType {
    /// Java `toString` of each type class.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use StarlarkType::*;
        match self {
            Any => f.write_str("Any"),
            Object => f.write_str("object"),
            None => f.write_str("None"),
            Bool => f.write_str("bool"),
            Int => f.write_str("int"),
            Float => f.write_str("float"),
            Str => f.write_str("str"),
            // Java: Types.java:244 CallableType.toString
            Callable(c) => {
                f.write_str("Callable[[")?;
                write_joined(f, &c.parameter_types, ", ")?;
                write!(f, "], {}]", c.return_type)
            }
            Union(ts) => write_joined(f, ts, "|"),
            List(t) => write!(f, "list[{t}]"),
            Dict(kv) => write!(f, "dict[{}, {}]", kv.0, kv.1),
            Set(t) => write!(f, "set[{t}]"),
            Tuple(ts) => {
                f.write_str("tuple[")?;
                write_joined(f, ts, ", ")?;
                f.write_str("]")
            }
            Collection(t) => write!(f, "Collection[{t}]"),
            Sequence(t) => write!(f, "Sequence[{t}]"),
            Mapping(kv) => write!(f, "Mapping[{}, {}]", kv.0, kv.1),
        }
    }
}

fn write_joined(f: &mut fmt::Formatter<'_>, ts: &[StarlarkType], sep: &str) -> fmt::Result {
    for (i, t) in ts.iter().enumerate() {
        if i > 0 {
            f.write_str(sep)?;
        }
        write!(f, "{t}")?;
    }
    Ok(())
}

impl StarlarkType {
    /// `getSupertypes()`.
    // Java: net/starlark/java/types/StarlarkType.java:32 StarlarkType.getSupertypes
    pub fn get_supertypes(&self) -> Vec<StarlarkType> {
        match self {
            // Java: Types.java ListType.getSupertypes
            StarlarkType::List(t) => {
                vec![sequence((**t).clone()), collection((**t).clone())]
            }
            // Java: Types.java DictType.getSupertypes
            StarlarkType::Dict(kv) => vec![
                collection(kv.0.clone()),
                mapping(kv.0.clone(), kv.1.clone()),
            ],
            // Java: Types.java SetType.getSupertypes
            StarlarkType::Set(t) => vec![collection((**t).clone())],
            // Java: Types.java TupleType.getSupertypes
            StarlarkType::Tuple(ts) => {
                // Java throws `IllegalArgumentException("Empty union!")` here for `tuple[]` (the
                // type of `()`), uncaught; the panic is that crash. Not reachable from a .bzl
                // file at the pin: `Sequence` and `Collection` are not predeclared there (oracle,
                // sweep-2 ws-types //f: "name 'Sequence' is not defined").
                let element_type = union(ts.to_vec()).expect("Empty union!");
                vec![sequence(element_type.clone()), collection(element_type)]
            }
            // Java: Types.java SequenceType.getSupertypes
            StarlarkType::Sequence(t) => vec![collection((**t).clone())],
            _ => Vec::new(),
        }
    }
}

impl CallableType {
    /// `getParameterTypeByPos(i)`.
    pub fn get_parameter_type_by_pos(&self, i: usize) -> &StarlarkType {
        &self.parameter_types[i]
    }

    /// `toSignatureString()`.
    // Java: net/starlark/java/types/Types.java:254 CallableType.toSignatureString
    pub fn to_signature_string(&self) -> String {
        let mut params: Vec<String> = Vec::new();
        let mandatory = |name: &str| self.mandatory_parameters.iter().any(|m| m == name);
        // positional parameters
        let mut i = 0;
        while i < self.num_positional_only_parameters {
            let name = &self.parameter_names[i];
            let ty = self.get_parameter_type_by_pos(i);
            if mandatory(name) {
                params.push(ty.to_string());
            } else {
                params.push(format!("[{ty}]"));
            }
            i += 1;
        }
        if i > 0 {
            // if there were positional-only parameters, we need to separate them
            params.push("/".to_owned());
        }
        while i < self.num_positional_parameters {
            let name = &self.parameter_names[i];
            let ty = self.get_parameter_type_by_pos(i);
            if mandatory(name) {
                params.push(format!("{name}: {ty}"));
            } else {
                params.push(format!("{name}: [{ty}]"));
            }
            i += 1;
        }
        if let Some(varargs) = &self.varargs_type {
            params.push(format!("*args: {varargs}"));
        } else if i < self.parameter_types.len() {
            // if there are going to be kwonly params
            params.push("*".to_owned());
        }
        // keyword parameters
        while i < self.parameter_types.len() {
            let name = &self.parameter_names[i];
            let ty = self.get_parameter_type_by_pos(i);
            if mandatory(name) {
                params.push(format!("{name}: {ty}"));
            } else {
                params.push(format!("{name}: [{ty}]"));
            }
            i += 1;
        }
        if let Some(kwargs) = &self.kwargs_type {
            params.push(format!("**kwargs: {kwargs}"));
        }
        format!("({}) -> {}", params.join(", "), self.return_type)
    }
}

/// `Types.callable(...)`.
// Java: net/starlark/java/types/Types.java:200 Types.callable
#[allow(clippy::too_many_arguments)]
pub fn callable(
    parameter_names: Vec<String>,
    parameter_types: Vec<StarlarkType>,
    num_positional_only_parameters: usize,
    num_positional_parameters: usize,
    mandatory_parameters: Vec<String>,
    varargs_type: Option<StarlarkType>,
    kwargs_type: Option<StarlarkType>,
    return_type: StarlarkType,
) -> CallableType {
    // Preconditions.checkArgument(parameterNames.size() == parameterTypes.size(), ...)
    assert_eq!(
        parameter_names.len(),
        parameter_types.len(),
        "IllegalArgumentException: {} != {}",
        parameter_names.len(),
        parameter_types.len()
    );
    CallableType {
        parameter_names,
        parameter_types,
        num_positional_only_parameters,
        num_positional_parameters,
        mandatory_parameters,
        varargs_type,
        kwargs_type,
        return_type,
    }
}

/// Java's `equals` for the deduplication of a union's types (`ImmutableSet.Builder`), which,
/// unlike `Objects.equals`, has no identity shortcut: `FloatType.equals` is always false there
/// (see the note on `PartialEq`), so `float|float` keeps both.
fn java_equals_without_identity(a: &StarlarkType, b: &StarlarkType) -> bool {
    !matches!(a, StarlarkType::Float) && a == b
}

/// `Types.union(types)`: the union, flattened, deduplicated; `Err` is Java's
/// `IllegalArgumentException("Empty union!")`.
// Java: net/starlark/java/types/Types.java:311 Types.union
pub fn union(types: Vec<StarlarkType>) -> Result<StarlarkType, String> {
    // ImmutableSet.copyOf(types), then flattened into a second ImmutableSet.
    let mut subtypes: Vec<StarlarkType> = Vec::new();
    let add = |t: StarlarkType, subtypes: &mut Vec<StarlarkType>| {
        if !subtypes.iter().any(|s| java_equals_without_identity(s, &t)) {
            subtypes.push(t);
        }
    };
    let mut given: Vec<StarlarkType> = Vec::new();
    for t in types {
        add(t, &mut given);
    }
    for t in given {
        match t {
            StarlarkType::Union(ts) => {
                for s in ts.iter() {
                    add(s.clone(), &mut subtypes);
                }
            }
            other => add(other, &mut subtypes),
        }
    }
    if subtypes.contains(&StarlarkType::Object) {
        return Ok(StarlarkType::Object);
    }
    match subtypes.len() {
        0 => Err("Empty union!".to_owned()),
        1 => Ok(subtypes.pop().expect("one type")),
        _ => Ok(StarlarkType::Union(Arc::new(subtypes))),
    }
}

/// `Types.list(elementType)`.
pub fn list(element_type: StarlarkType) -> StarlarkType {
    StarlarkType::List(Arc::new(element_type))
}

/// `Types.dict(keyType, valueType)`.
pub fn dict(key_type: StarlarkType, value_type: StarlarkType) -> StarlarkType {
    StarlarkType::Dict(Arc::new((key_type, value_type)))
}

/// `Types.set(elementType)`.
pub fn set(element_type: StarlarkType) -> StarlarkType {
    StarlarkType::Set(Arc::new(element_type))
}

/// `Types.tuple(elementTypes)`.
pub fn tuple(element_types: Vec<StarlarkType>) -> StarlarkType {
    StarlarkType::Tuple(Arc::new(element_types))
}

/// `Types.collection(elementType)`.
pub fn collection(element_type: StarlarkType) -> StarlarkType {
    StarlarkType::Collection(Arc::new(element_type))
}

/// `Types.sequence(elementType)`.
pub fn sequence(element_type: StarlarkType) -> StarlarkType {
    StarlarkType::Sequence(Arc::new(element_type))
}

/// `Types.mapping(keyType, valueType)`.
pub fn mapping(key_type: StarlarkType, value_type: StarlarkType) -> StarlarkType {
    StarlarkType::Mapping(Arc::new((key_type, value_type)))
}

/// An argument of a type constructor as `TypeResolver.evalTypeOrArg` produces it: a type, or a
/// type constructor not applied (Java's `Object`: a `StarlarkType` or a `TypeConstructorProxy`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeOrConstructor {
    Type(StarlarkType),
    Constructor(TypeConstructor),
}

impl fmt::Display for TypeOrConstructor {
    /// Java's `String.format("%s", arg)`. PORT: Java prints a `TypeConstructorProxy` with the
    /// `toString` of its lambda (a class name with an address), which cannot be reproduced;
    /// Blaze prints `<type constructor NAME>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TypeOrConstructor::Type(t) => write!(f, "{t}"),
            TypeOrConstructor::Constructor(c) => write!(f, "<type constructor {}>", c.name()),
        }
    }
}

/// A `Types.TypeConstructorProxy` of the type universe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeConstructor {
    List,
    Dict,
    Set,
    Tuple,
    Collection,
    Sequence,
    Mapping,
}

impl TypeConstructor {
    /// The name the constructor has in the universe (and in its messages).
    pub fn name(self) -> &'static str {
        match self {
            TypeConstructor::List => "list",
            TypeConstructor::Dict => "dict",
            TypeConstructor::Set => "set",
            TypeConstructor::Tuple => "tuple",
            TypeConstructor::Collection => "Collection",
            TypeConstructor::Sequence => "Sequence",
            TypeConstructor::Mapping => "Mapping",
        }
    }

    /// `TypeConstructorProxy.invoke(argsTuple)`; `Err` is the `IllegalArgumentException`
    /// message.
    // Java: net/starlark/java/types/Types.java:525 Types.wrapTypeConstructor
    // Java: net/starlark/java/types/Types.java:567 Types.wrapTupleConstructorProxy
    pub fn invoke(self, args: &[TypeOrConstructor]) -> Result<StarlarkType, String> {
        let name = self.name();
        let as_type = |arg: &TypeOrConstructor| match arg {
            TypeOrConstructor::Type(t) => Ok(t.clone()),
            other => Err(format!(
                "in application to {name}, got '{other}', expected a type"
            )),
        };
        match self {
            TypeConstructor::List
            | TypeConstructor::Set
            | TypeConstructor::Collection
            | TypeConstructor::Sequence => {
                if args.len() != 1 {
                    return Err(format!(
                        "{name}[] accepts exactly 1 argument but got {}",
                        args.len()
                    ));
                }
                let t = as_type(&args[0])?;
                Ok(match self {
                    TypeConstructor::List => list(t),
                    TypeConstructor::Set => set(t),
                    TypeConstructor::Collection => collection(t),
                    _ => sequence(t),
                })
            }
            TypeConstructor::Dict | TypeConstructor::Mapping => {
                if args.len() != 2 {
                    return Err(format!(
                        "{name}[] accepts exactly 2 arguments but got {}",
                        args.len()
                    ));
                }
                let k = as_type(&args[0])?;
                let v = as_type(&args[1])?;
                Ok(if self == TypeConstructor::Dict {
                    dict(k, v)
                } else {
                    mapping(k, v)
                })
            }
            TypeConstructor::Tuple => {
                let mut element_types = Vec::with_capacity(args.len());
                for arg in args {
                    element_types.push(match arg {
                        TypeOrConstructor::Type(t) => t.clone(),
                        other => {
                            return Err(format!(
                                "in application to tuple, got '{other}', expected a type"
                            ));
                        }
                    });
                }
                Ok(tuple(element_types))
            }
        }
    }
}

/// `Types.TYPE_UNIVERSE.get(name)`.
// Java: net/starlark/java/types/Types.java:61 Types.makeTypeUniverse
pub fn type_universe(name: &str) -> Option<TypeOrConstructor> {
    use TypeOrConstructor::{Constructor, Type};
    Some(match name {
        "None" => Type(StarlarkType::None),
        "bool" => Type(StarlarkType::Bool),
        "int" => Type(StarlarkType::Int),
        "float" => Type(StarlarkType::Float),
        "str" => Type(StarlarkType::Str),
        "list" => Constructor(TypeConstructor::List),
        "dict" => Constructor(TypeConstructor::Dict),
        "set" => Constructor(TypeConstructor::Set),
        "tuple" => Constructor(TypeConstructor::Tuple),
        "Collection" => Constructor(TypeConstructor::Collection),
        "Sequence" => Constructor(TypeConstructor::Sequence),
        "Mapping" => Constructor(TypeConstructor::Mapping),
        _ => return Option::None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: net/starlark/java/syntax/TypesTest.java:30 TypesTest.callable_toSignatureString
    #[test]
    fn callable_to_signature_string() {
        let s = |names: &[&str], types: Vec<StarlarkType>, po, p, mandatory: &[&str], va, kw| {
            callable(
                names.iter().map(|n| n.to_string()).collect(),
                types,
                po,
                p,
                mandatory.iter().map(|n| n.to_string()).collect(),
                va,
                kw,
                StarlarkType::Bool,
            )
            .to_signature_string()
        };
        // ordinary only
        assert_eq!(
            s(&["a"], vec![StarlarkType::Int], 0, 1, &["a"], None, None),
            "(a: int) -> bool"
        );
        // kwonly only
        assert_eq!(
            s(&["a"], vec![StarlarkType::Int], 0, 0, &["a"], None, None),
            "(*, a: int) -> bool"
        );
        // positional-only only
        assert_eq!(
            s(&["x"], vec![StarlarkType::Int], 1, 0, &[], None, None),
            "([int], /) -> bool"
        );
        // no params
        assert_eq!(s(&[], vec![], 0, 0, &[], None, None), "() -> bool");
        // all kinds of params
        assert_eq!(
            s(
                &["x", "a", "b", "c", "d"],
                vec![
                    StarlarkType::Bool,
                    StarlarkType::Int,
                    StarlarkType::Float,
                    StarlarkType::None,
                    StarlarkType::Any
                ],
                1,
                3,
                &["a", "c", "x"],
                Some(StarlarkType::Int),
                Some(StarlarkType::Int)
            ),
            "(bool, /, a: int, b: [float], *args: int, c: None, d: [Any], **kwargs: int) -> bool"
        );
    }

    #[test]
    fn a_union_is_flattened_and_keeps_float_twice_as_java_does() {
        let int_bool = union(vec![StarlarkType::Int, StarlarkType::Bool]).unwrap();
        assert_eq!(int_bool.to_string(), "int|bool");
        let nested = union(vec![int_bool, StarlarkType::Str]).unwrap();
        assert_eq!(nested.to_string(), "int|bool|str");
        assert_eq!(
            union(vec![StarlarkType::Int, StarlarkType::Int]).unwrap(),
            StarlarkType::Int
        );
        assert_eq!(
            union(vec![StarlarkType::Float, StarlarkType::Float])
                .unwrap()
                .to_string(),
            "float|float"
        );
        assert_eq!(union(vec![]), Err("Empty union!".to_owned()));
    }
}
