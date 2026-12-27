//! `struct` and the struct-like base that provider instances build on.
//!
//! Java: com/google/devtools/build/lib/packages/StructImpl.java (equality, hash, repr),
//! StarlarkInfo.java, StarlarkInfoNoSchema.java (sorted field table, `+`),
//! StructProvider.java (`struct(**kwargs)`), Provider.java (unknown-field message).
//!
//! [`StarlarkInfo`] is generic over its provider: `struct()` uses the [`StructProvider`] value;
//! `blaze_packages` creates instances of Starlark/native providers with
//! [`StarlarkInfo::new`], passing its own provider value. A provider value describes itself to
//! this crate by implementing `StarlarkValue::provide` with a [`ProviderInfo`].

use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::cmp::Ordering;
use std::fmt;
use std::hash::Hash;
use std::hash::Hasher;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
use std::sync::{Arc, LazyLock, OnceLock};

use allocative::Allocative;
use blaze_util::compact::Compact;
use blaze_util::compact::SmallArc;
use starlark::any::ProvidesStaticType;
use starlark::coerce::Coerce;
use starlark::environment::GlobalsBuilder;
use starlark::eval::Arguments;
use starlark::eval::Evaluator;
use starlark::starlark_complex_value;
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::Demand;
use starlark::values::Freeze;
use starlark::values::FreezeResult;
use starlark::values::Freezer;
use starlark::values::FrozenValue;
use starlark::values::Heap;
use starlark::values::NoSerialize;
use starlark::values::StarlarkValue;
use starlark::values::Trace;
use starlark::values::Value;
use starlark::values::ValueLike;
use starlark::values::starlark_value;
use starlark::values::tuple::TupleRef;
use starlark_map::StarlarkHasher;

use crate::value_code::ValueCode;

/// What a provider value tells this crate about itself (Java `Provider.getPrintableName`,
/// `isExported`). Provided via `StarlarkValue::provide`:
/// `demand.provide_value(ProviderInfo { .. })`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ProvidesStaticType)]
pub struct ProviderInfo<'v> {
    pub printable_name: &'v str,
    pub exported: bool,
}

/// The field names a provider with a schema allows, sorted (what StarlarkProvider.java:449
/// `getFields` returns; null for a schemaless provider). A schemaful provider value provides it
/// next to its [`ProviderInfo`]; a schemaless one does not. Crates that cannot see the provider
/// type read it with [`provider_schema`], e.g. to lay out the table of a `StarlarkInfoWithSchema`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ProvidesStaticType)]
pub struct ProviderSchema<'v>(pub &'v [String]);

/// Marker provided by struct-like values (Java `Structure`): `json.encode` encodes them as
/// objects of their `dir()` fields. `native_info` is Java's `NativeInfo` (callable fields are
/// skipped when encoding).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ProvidesStaticType)]
pub struct StructureMarker {
    pub native_info: bool,
}

/// Marker provided by Blaze values that are deeply immutable once created (Label, depset,
/// File, …), for depset element checks (Java `StarlarkValue.isImmutable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ProvidesStaticType)]
pub struct DeeplyImmutable;

/// A value that Java holds as a plain `StructImpl` but that Blaze stores in another layout (the
/// lazy `ctx.files` of blaze_analysis, whose lists are built on first read as Java's
/// `StarlarkList.lazyImmutable` are). Such a value provides [`LazyStructRef`] so that `==` and
/// `+` of a [`StarlarkInfo`] treat it as the struct it stands for (Java `StructImpl.equals`,
/// `StarlarkInfoNoSchema.binaryOp`).
///
/// PORT: no Java counterpart (performance, d52c52e1); Java's value is a `StarlarkInfo`.
pub trait LazyStruct<'v> {
    /// The struct as a [`StarlarkInfo`] value, its fields built, allocated on `heap`.
    fn materialize(&self, heap: Heap<'v>) -> Value<'v>;

    /// Java `StructImpl.equals(other, this)` for a struct with `provider` and `fields` (sorted by
    /// name): the same provider, the same field names, and equal values.
    fn equals_struct(
        &self,
        provider: Value<'v>,
        fields: &[(&str, Value<'v>)],
    ) -> starlark::Result<bool>;
}

/// What a [`LazyStruct`] value provides (`StarlarkValue::provide`).
#[derive(Clone, Copy, ProvidesStaticType)]
pub struct LazyStructRef<'v>(pub &'v dyn LazyStruct<'v>);

/// The [`LazyStruct`] behind `v`, if it is one.
pub fn lazy_struct<'v>(v: Value<'v>) -> Option<&'v dyn LazyStruct<'v>> {
    v.request_value::<LazyStructRef<'v>>().map(|r| r.0)
}

/// `v` as a [`StarlarkInfo`], materialising a [`LazyStruct`] on `heap` (Java's value is a
/// `StarlarkInfo` in both cases).
pub fn starlark_info_or_materialized<'v>(
    v: Value<'v>,
    heap: Heap<'v>,
) -> Option<&'v StarlarkInfo<'v>> {
    if let Some(info) = StarlarkInfo::from_value(v) {
        return Some(info);
    }
    let materialized = lazy_struct(v)?.materialize(heap);
    Some(
        StarlarkInfo::from_value(materialized)
            .expect("a materialized lazy struct is a StarlarkInfo"),
    )
}

/// Provider information of `v`, if it describes itself.
pub fn provider_info<'v>(v: Value<'v>) -> Option<ProviderInfo<'v>> {
    v.request_value::<ProviderInfo>()
}

/// The [`ProviderSchema`] of a provider value: `None` for a schemaless provider and for values
/// that are not providers.
pub fn provider_schema<'v>(v: Value<'v>) -> Option<ProviderSchema<'v>> {
    v.request_value::<ProviderSchema>()
}

/// Java `Starlark.isImmutable`, as far as starlark-rust can tell: frozen values, scalars and
/// strings, tuples of immutables, struct-like values of exported providers with immutable
/// fields, and values providing [`DeeplyImmutable`].
pub fn is_immutable(v: Value) -> bool {
    // Types whose Java class keeps StarlarkValue's default (`isImmutable` false) whether or not
    // the value is frozen: `RangeList` and `BuiltinFunction` (a global such as `len` is frozen
    // here).
    if matches!(v.get_type(), "range" | "builtin_function_or_method") {
        return false;
    }
    // A provider decides by itself: `StarlarkProvider.isImmutable` is `isExported()` (it provides
    // `DeeplyImmutable` once exported); a `BuiltinProvider` (`struct`, `DefaultInfo`, ...) keeps
    // the default, false, though it is frozen here.
    if provider_info(v).is_some() {
        return v.request_value::<DeeplyImmutable>().is_some();
    }
    if v.unpack_frozen().is_some() {
        return true;
    }
    match v.get_type() {
        "NoneType" | "bool" | "int" | "float" | "string" => return true,
        // Java: StarlarkList.isImmutable (ImmutableStarlarkList / frozen lists).
        "list" => return crate::list::list_is_immutable(v) == Some(true),
        // Java: Dict.isImmutable (Dict.immutableCopyOf / frozen dicts).
        "dict" => return crate::dict::dict_is_immutable(v) == Some(true),
        // Java: StarlarkSet.isImmutable (StarlarkSet.immutableCopyOf / frozen sets).
        "set" => return crate::set::set_is_immutable(v) == Some(true),
        // Java: StarlarkFunction.isImmutable is true (StarlarkFunction.java:273); a
        // BuiltinFunction keeps StarlarkValue's default, false.
        "function" => return true,
        "builtin_function_or_method" => return false,
        _ => {}
    }
    if let Some(t) = TupleRef::from_value(v) {
        return t.content().iter().all(|x| is_immutable(*x));
    }
    if let Some(s) = StarlarkInfo::from_value(v) {
        return s.is_immutable();
    }
    v.request_value::<DeeplyImmutable>().is_some()
}

// -------------------------------------------------------------------------------------------
// StructProvider: the `struct` global.

/// Java `StructProvider.STRUCT`: the callable `struct` and the provider of its instances.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct StructProvider;

starlark_simple_value!(StructProvider);

impl fmt::Display for StructProvider {
    // Java: BuiltinProvider.repr -> "<function struct>"
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<function struct>")
    }
}

#[starlark_value(type = "Provider")]
impl<'v> StarlarkValue<'v> for StructProvider {
    // Java: the call-stack name of a builtin is `getName()`: `BuiltinProvider.getName` is "struct"
    // (a traceback reads `Error in struct: ...`), not the repr `<function struct>`.
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:127 BuiltinProvider.getName
    fn name_for_call_stack(&self, _me: Value<'v>) -> String {
        "struct".to_owned()
    }

    fn invoke(
        &self,
        me: Value<'v>,
        args: &Arguments<'v, '_>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        // Java: StructProvider.createStruct(Dict kwargs): `struct` takes no positional
        // parameter, so any positional argument is rejected by the builtin's argument check.
        // Java: net/starlark/java/eval/BuiltinFunction.java:154 BuiltinFunction.getArgumentVector
        if args.positions(eval.heap())?.next().is_some() {
            return Err(starlark::Error::new_other(anyhow::anyhow!(
                "struct() got unexpected positional argument"
            )));
        }
        let fields: Vec<(Arc<str>, Value<'v>)> = args
            .names_map()?
            .into_iter()
            .map(|(k, v)| (intern_field_name(k.as_str()), v))
            .collect();
        // StructProvider.createStruct: StarlarkInfo.create(this, kwargs,
        // thread.getCallerLocation()).
        let location =
            crate::env::caller_location_arc(eval).unwrap_or_else(crate::Location::builtin_arc);
        Ok(eval
            .heap()
            .alloc(StarlarkInfo::new_interned(me, fields).with_creation_location_arc(location)))
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other.downcast_ref::<StructProvider>().is_some())
    }

    fn write_hash(&self, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        "struct".hash(hasher);
        Ok(())
    }

    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        demand.provide_value(ProviderInfo {
            printable_name: "struct",
            exported: true,
        });
        let hash_code = struct_provider_hash_code();
        // Java's toString: Object.toString with BuiltinProvider.hashCode.
        // Oracle: ~/.cache/blaze/work/debugger-fix/probe-pa/p1e.txt (r51_struct_provider).
        demand.provide_value(crate::java_object::JavaToStringLazy(Box::new(move || {
            blaze_util::java_class::object_to_string(STRUCT_PROVIDER_CLASS, hash_code)
        })));
        // The same number for the hash of a struct (StructImpl.hashCode mixes in the provider's),
        // so that the two agree within one process as Java's agree within one server.
        demand.provide_value(crate::java_object::JavaHashCode(hash_code));
    }
}

/// The Java class of `struct`'s provider (`StructProvider.STRUCT`).
static STRUCT_PROVIDER_CLASS: &str = "com.google.devtools.build.lib.packages.StructProvider";

/// `BuiltinProvider.hashCode()` of `StructProvider.STRUCT`: `getClass().hashCode()`, the identity
/// hash of the Class object.
///
/// PORT: java-identity-hash. Java's value differs from JVM run to JVM run too (an identity hash:
/// probe-pa/p1a.txt and p1b.txt print other identity hashes differently in two runs); the address
/// of the static holding the class name stands in for the Class's identity, one address for the
/// whole process.
// Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:64 BuiltinProvider.hashCode
fn struct_provider_hash_code() -> i32 {
    blaze_util::java_class::identity_hash_code(&STRUCT_PROVIDER_CLASS)
}

/// Registers `struct` (Java: StarlarkGlobalsImpl puts it in the .bzl, .scl and cquery
/// environments).
#[starlark_module]
pub fn register_struct(builder: &mut GlobalsBuilder) {
    const r#struct: StructProvider = StructProvider;
}

// -------------------------------------------------------------------------------------------
// StarlarkInfo

/// Interns a `StarlarkInfo` field name so repeated provider/struct field names share one `Arc<str>`.
///
/// PORT: no Java counterpart (performance, 43a077f9).
pub fn intern_field_name(name: &str) -> Arc<str> {
    const SHARDS: usize = 32;
    const MAX_PER_SHARD: usize = 1024;
    static TABLES: LazyLock<[parking_lot::RwLock<blaze_util::FastHashSet<Arc<str>>>; SHARDS]> =
        LazyLock::new(|| {
            std::array::from_fn(|_| parking_lot::RwLock::new(blaze_util::FastHashSet::default()))
        });
    let shard = &TABLES[(blaze_util::fast_hash_one(name) as usize) & (SHARDS - 1)];
    if let Some(existing) = shard.read().get(name) {
        return existing.clone();
    }
    let arc: Arc<str> = Arc::from(name);
    let mut write = shard.write();
    if let Some(existing) = write.get(name) {
        return existing.clone();
    }
    if write.len() >= MAX_PER_SHARD {
        write.clear();
    }
    write.insert(arc.clone());
    arc
}

/// The field names of a struct, sorted by Java's `String.compareTo`, shared by the instances.
///
/// PORT: no Java counterpart (performance). `heads` holds the first eight bytes of each name, big
/// endian and padded with zeros, so that a lookup reads the names themselves only for the field
/// it finds. The order of equal-length heads is that of the bytes, which is Java's for ASCII.
#[derive(Debug)]
struct FieldSchema {
    names: Box<[Arc<str>]>,
    heads: Box<[u64]>,
    ascii: bool,
    /// Whether the values of the instances are [`ValueCode`]s. The schema tells it, as an
    /// instance has no bit left.
    codes: bool,
    /// The schema of the same names whose instances have codes.
    with_codes: OnceLock<Arc<FieldSchema>>,
}

impl FieldSchema {
    fn new(names: Vec<Arc<str>>) -> FieldSchema {
        FieldSchema {
            heads: names.iter().map(|n| Self::head(n)).collect(),
            ascii: names.iter().all(|n| n.is_ascii()),
            names: names.into_boxed_slice(),
            codes: false,
            with_codes: OnceLock::new(),
        }
    }

    fn with_codes(&self) -> Arc<FieldSchema> {
        let new = || {
            let mut schema = FieldSchema::new(self.names.to_vec());
            schema.codes = true;
            Arc::new(schema)
        };
        self.with_codes.get_or_init(new).clone()
    }

    fn head(name: &str) -> u64 {
        let mut head = [0; 8];
        let n = name.len().min(8);
        head[..n].copy_from_slice(&name.as_bytes()[..n]);
        u64::from_be_bytes(head)
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        if !self.ascii {
            return self
                .names
                .binary_search_by(|k| java_string_compare(k, name))
                .ok();
        }
        let head = Self::head(name);
        let first = self.heads.partition_point(|&h| h < head);
        self.heads[first..]
            .iter()
            .take_while(|&&h| h == head)
            .zip(&self.names[first..])
            .position(|(_, k)| **k == *name)
            .map(|i| first + i)
    }
}

impl std::ops::Deref for FieldSchema {
    type Target = [Arc<str>];

    fn deref(&self) -> &[Arc<str>] {
        &self.names
    }
}

/// Interns a sorted field-name schema so all instances of a provider or struct with the same
/// fields share one [`FieldSchema`] and store only a compact `Box<[V]>` of field values.
///
/// PORT: no Java counterpart (performance, 43a077f9).
fn intern_field_schema(keys: Vec<Arc<str>>) -> Arc<FieldSchema> {
    if keys.is_empty() {
        static EMPTY: LazyLock<Arc<FieldSchema>> =
            LazyLock::new(|| Arc::new(FieldSchema::new(Vec::new())));
        return EMPTY.clone();
    }
    const MAX_INTERNED_SCHEMAS: usize = 8_192;
    static SCHEMAS: LazyLock<
        parking_lot::RwLock<blaze_util::FastHashMap<Vec<Arc<str>>, Arc<FieldSchema>>>,
    > = LazyLock::new(|| parking_lot::RwLock::new(blaze_util::FastHashMap::default()));
    if let Some(existing) = SCHEMAS.read().get(&keys) {
        return existing.clone();
    }
    let schema = Arc::new(FieldSchema::new(keys.clone()));
    let mut write = SCHEMAS.write();
    if let Some(existing) = write.get(&keys) {
        return existing.clone();
    }
    if write.len() >= MAX_INTERNED_SCHEMAS {
        write.clear();
    }
    write.insert(keys, schema.clone());
    schema
}

/// The field table of a struct: the shared names and one value for each, the number of values
/// being that of the names (so the values need no length of their own).
///
/// PORT: no Java counterpart (memory).
#[repr(C)]
struct Fields<V> {
    /// Sorted unique field names, interned and shared across instances with the same schema.
    keys: SmallArc<FieldSchema>,
    /// An allocation of `keys.len()` values, or of their codes if `keys.codes`; `None` if there
    /// are none. Only the values of a `Fields<FrozenValue>` have codes, and those of a
    /// `Fields<Value>` that is one coerced.
    values: Option<Compact<V>>,
    owns: PhantomData<V>,
}

// SAFETY: owns its values, as `Box<[V]>` does.
unsafe impl<V: Send> Send for Fields<V> {}
unsafe impl<V: Sync> Sync for Fields<V> {}

impl Fields<FrozenValue> {
    /// With the codes of the values, if all have one.
    fn frozen(keys: &SmallArc<FieldSchema>, values: Vec<FrozenValue>) -> Self {
        assert_eq!(keys.len(), values.len(), "one value for each field");
        let Some(codes) = ValueCode::all(&values) else {
            return Fields::new(keys.to_arc(), values);
        };
        Fields {
            values: Self::store(codes).map(Compact::cast),
            keys: keys.with_codes().into(),
            owns: PhantomData,
        }
    }
}

impl<V: Copy> Fields<V> {
    fn new(keys: Arc<FieldSchema>, values: Vec<V>) -> Self {
        assert_eq!(keys.len(), values.len(), "one value for each field");
        assert!(!keys.codes, "the names of values without codes");
        Fields {
            keys: keys.into(),
            values: Self::store(values),
            owns: PhantomData,
        }
    }

    /// The layout of `len` values or codes, at an address that [`Compact`] is made for.
    fn layout<T>(len: usize) -> Layout {
        Layout::array::<T>(len)
            .and_then(|l| l.align_to(16))
            .expect("the fields of a struct")
    }

    fn store<T: Copy>(values: Vec<T>) -> Option<Compact<T>> {
        if values.is_empty() {
            return None;
        }
        let layout = Self::layout::<T>(values.len());
        // SAFETY: the layout is not empty, and has room for the values.
        unsafe {
            let Some(place) = NonNull::new(alloc(layout).cast::<T>()) else {
                handle_alloc_error(layout)
            };
            place.copy_from_nonoverlapping(NonNull::from(&values[..]).cast(), values.len());
            Some(Compact::new(place))
        }
    }

    fn len(&self) -> usize {
        self.keys.len()
    }

    #[inline]
    fn get(&self, i: usize) -> V {
        assert!(i < self.keys.len());
        let values = self.values.expect("a struct with fields").get();
        // SAFETY: `store` wrote that many values or codes. With codes, `V` is `FrozenValue`, or
        // `Value`, which `FrozenValue` coerces to.
        unsafe {
            if self.keys.codes {
                const { assert!(size_of::<V>() == size_of::<FrozenValue>()) };
                let value = values.cast::<ValueCode>().add(i).read().get();
                std::mem::transmute_copy::<FrozenValue, V>(&value)
            } else {
                values.add(i).read()
            }
        }
    }

    fn values(&self) -> impl ExactSizeIterator<Item = V> {
        (0..self.keys.len()).map(|i| self.get(i))
    }

    /// The values of an instance that is not frozen.
    fn values_mut(&mut self) -> &mut [V] {
        assert!(!self.keys.codes, "a frozen struct does not change");
        match self.values {
            // SAFETY: `store` wrote that many values; `self` is borrowed mutably.
            Some(values) => unsafe {
                std::slice::from_raw_parts_mut(values.get().as_ptr(), self.keys.len())
            },
            None => &mut [],
        }
    }
}

impl<V> Drop for Fields<V> {
    fn drop(&mut self) {
        if let Some(values) = self.values {
            let len = self.keys.len();
            let layout = if self.keys.codes {
                Fields::<FrozenValue>::layout::<ValueCode>(len)
            } else {
                Fields::<FrozenValue>::layout::<V>(len)
            };
            // SAFETY: `store` made this allocation, freed once; its values are `Copy`.
            unsafe {
                dealloc(values.get().as_ptr().cast(), layout);
                values.release();
            }
        }
    }
}

impl<V: fmt::Debug + Copy> fmt::Debug for Fields<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(self.keys.iter().zip(self.values()))
            .finish()
    }
}

/// Where a struct was created and, for the rare one that has it, its own unknown-field message.
///
/// PORT: no Java counterpart (memory): one word, as almost no struct has a message.
#[derive(Debug, Clone)]
enum Origin {
    At(Arc<crate::Location>),
    WithMessage(Box<(Arc<crate::Location>, String)>),
}

/// The hash of a struct, of the hash of its provider's name and its fields: one that
/// [`OriginAndHash`] can keep. A [`LazyStruct`], which equals the struct it stands for, must
/// write the same.
pub fn struct_hash(fields: u64) -> u32 {
    match (fields ^ fields >> 32) as u32 & !HAS_MESSAGE {
        h @ (NOT_FROZEN | NOT_HASHED) => h + 2,
        h => h,
    }
}

/// An [`Origin`] and the memoized hash of a struct, in eight bytes.
///
/// PORT: no Java counterpart (memory).
struct OriginAndHash {
    /// The pointer of either variant of the [`Origin`].
    origin: Compact<()>,
    /// [`HAS_MESSAGE`] for an [`Origin::WithMessage`], and in the other bits [`NOT_FROZEN`],
    /// [`NOT_HASHED`] or the hash.
    word: AtomicU32,
}

const HAS_MESSAGE: u32 = 1 << 31;
/// The hash of an instance that is not frozen: its fields can change, so its hash is not kept.
const NOT_FROZEN: u32 = 0;
/// The hash of a frozen instance whose hash was not asked for yet.
const NOT_HASHED: u32 = 1;

// SAFETY: owns an `Origin`.
unsafe impl Send for OriginAndHash {}
// SAFETY: as above.
unsafe impl Sync for OriginAndHash {}

impl OriginAndHash {
    fn new(origin: Origin) -> Self {
        let (ptr, message) = match origin {
            Origin::At(location) => (Arc::into_raw(location).cast::<()>().cast_mut(), 0),
            Origin::WithMessage(both) => (Box::into_raw(both).cast::<()>(), HAS_MESSAGE),
        };
        OriginAndHash {
            origin: Compact::new(NonNull::new(ptr).expect("a pointer to a value")),
            word: AtomicU32::new(message | NOT_FROZEN),
        }
    }

    fn has_message(&self) -> bool {
        self.word.load(AtomicOrdering::Relaxed) & HAS_MESSAGE != 0
    }

    fn into_origin(self) -> Origin {
        let this = std::mem::ManuallyDrop::new(self);
        let ptr = this.origin.get().as_ptr();
        // SAFETY: `new` took the pointer from the variant that `has_message` names; used once.
        unsafe {
            this.origin.release();
            if this.has_message() {
                Origin::WithMessage(Box::from_raw(ptr.cast()))
            } else {
                Origin::At(Arc::from_raw(ptr.cast::<crate::Location>()))
            }
        }
    }

    /// The location, and the message if there is one.
    fn get(&self) -> (&crate::Location, Option<&String>) {
        let ptr = self.origin.get().as_ptr();
        // SAFETY: `new` took the pointer from the variant that `has_message` names, which
        // `self` owns.
        unsafe {
            if self.has_message() {
                let both = &*ptr.cast::<(Arc<crate::Location>, String)>();
                (&both.0, Some(&both.1))
            } else {
                (&*ptr.cast::<crate::Location>(), None)
            }
        }
    }

    fn with_location(self, location: Arc<crate::Location>) -> Self {
        OriginAndHash::new(match self.into_origin() {
            Origin::At(_) => Origin::At(location),
            Origin::WithMessage(both) => Origin::WithMessage(Box::new((location, both.1))),
        })
    }

    fn with_message(self, message: String) -> Self {
        let location = match self.into_origin() {
            Origin::At(location) => location,
            Origin::WithMessage(both) => both.0,
        };
        OriginAndHash::new(Origin::WithMessage(Box::new((location, message))))
    }

    /// The same for the frozen instance: it may keep its hash.
    fn frozen(mut self) -> Self {
        let word = self.word.get_mut();
        *word = *word & HAS_MESSAGE | NOT_HASHED;
        self
    }

    /// The kept hash.
    fn hash(&self) -> Option<u32> {
        let hash = self.word.load(AtomicOrdering::Relaxed) & !HAS_MESSAGE;
        (hash != NOT_FROZEN && hash != NOT_HASHED).then_some(hash)
    }

    /// Makes a hash that can be kept of `hash`, and keeps it if the instance is frozen.
    fn keep_hash(&self, hash: u64) -> u32 {
        let hash = struct_hash(hash);
        let word = self.word.load(AtomicOrdering::Relaxed);
        if word & !HAS_MESSAGE != NOT_FROZEN {
            self.word
                .store(word & HAS_MESSAGE | hash, AtomicOrdering::Relaxed);
        }
        hash
    }
}

impl Drop for OriginAndHash {
    fn drop(&mut self) {
        drop(
            OriginAndHash {
                origin: self.origin,
                word: AtomicU32::new(*self.word.get_mut()),
            }
            .into_origin(),
        );
    }
}

impl fmt::Debug for OriginAndHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}

/// A struct-like value: a provider and a field table sorted by name (Java `StarlarkInfoNoSchema`).
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
#[repr(C)]
pub struct StarlarkInfoGen<V: starlark::values::ValueLifetimeless> {
    provider: V,
    #[allocative(skip)]
    fields: Fields<V>,
    /// Java `StarlarkInfo.location`: the `(` of the provider call that created the instance
    /// (`thread.getCallerLocation()`), or `Location.BUILTIN` for an instance created natively
    /// (Java passes `Location.BUILTIN` or null there, and the constructor turns null into it).
    ///
    /// With it, Java `StarlarkInfoWithMessage.unknownFieldError`: a format with one `%s` (the
    /// field name); none for a plain struct (the provider's message).
    // Java: com/google/devtools/build/lib/packages/StarlarkInfo.java:44 StarlarkInfo.StarlarkInfo
    ///
    /// And the memoized hash of `java_hash_code_fields` once frozen, avoiding exponential
    /// re-traversal of DAGs of nested structs (e.g. `rules_go`'s `GoArchive`). Only a frozen
    /// instance keeps it: its field values are deeply immutable-in-place, so the hash cannot go
    /// stale.
    #[allocative(skip)]
    origin: OriginAndHash,
}

const _: () = assert!(size_of::<StarlarkInfoGen<FrozenValue>>() == 24);

// SAFETY: traces `provider` and every field value `V` in `values`.
unsafe impl<'v> Trace<'v> for StarlarkInfoGen<Value<'v>> {
    fn trace(&mut self, tracer: &starlark::values::Tracer<'v>) {
        self.provider.trace(tracer);
        for v in self.fields.values_mut().iter_mut() {
            v.trace(tracer);
        }
    }
}

starlark_complex_value!(pub StarlarkInfo);

// SAFETY: `repr(C)` and FrozenValue/Value have the same layout.
unsafe impl<'v> Coerce<StarlarkInfoGen<Value<'v>>> for StarlarkInfoGen<FrozenValue> {}

impl<'v> StarlarkInfo<'v> {
    /// Java: StarlarkInfoNoSchema(provider, values) — fields sorted by name. Later duplicates
    /// replace earlier ones (callers pass maps).
    // Java: com/google/devtools/build/lib/packages/StarlarkInfo.java:36 StarlarkInfo.create
    // PORT: skipped (rust-idiom): values are not re-laid-out in memory: StarlarkInfo.unsafeOptimizeMemoryLayout
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:58 StarlarkInfoNoSchema.StarlarkInfoNoSchema
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:78 StarlarkInfoNoSchema.createSchemaless
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:50 StarlarkInfoWithSchema.StarlarkInfoWithSchema
    // PORT: a schemaful instance keeps its set fields sorted by name like a schemaless one: the
    // schema is sorted (StarlarkProvider.java:238 `sortedCopyOf`), so its table order is this order.
    // PORT: skipped (rust-idiom): the table indexed by the schema is not kept: StarlarkInfoWithSchema.getTable
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:87 StarlarkInfoNoSchema.toTable
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:154 StarlarkInfoNoSchema.sortPairs
    // PORT: skipped (rust-idiom): a sort of the Rust pairs takes the place of the in-place quicksort: StarlarkInfoNoSchema.swap
    pub fn new(provider: Value<'v>, fields: Vec<(String, Value<'v>)>) -> Self {
        let interned: Vec<(Arc<str>, Value<'v>)> = fields
            .into_iter()
            .map(|(k, v)| (intern_field_name(&k), v))
            .collect();
        Self::new_interned(provider, interned)
    }

    /// Like [`StarlarkInfo::new`], taking pre-interned field names.
    ///
    /// PORT: no Java counterpart (performance, 43a077f9).
    pub fn new_interned(provider: Value<'v>, mut fields: Vec<(Arc<str>, Value<'v>)>) -> Self {
        // Java sorts by `String.compareTo` (UTF-16 code units).
        fields.sort_by(|a, b| java_string_compare(&a.0, &b.0));
        fields.dedup_by(|later, earlier| {
            if later.0 == earlier.0 {
                earlier.1 = later.1;
                true
            } else {
                false
            }
        });
        let mut keys = Vec::with_capacity(fields.len());
        let mut values = Vec::with_capacity(fields.len());
        for (k, v) in fields {
            keys.push(k);
            values.push(v);
        }
        StarlarkInfoGen {
            provider,
            fields: Fields::new(intern_field_schema(keys), values),
            // Java: com/google/devtools/build/lib/packages/StarlarkInfo.java:44 StarlarkInfo.StarlarkInfo
            // `firstNonNull(location, Location.BUILTIN)`; a creator with a location sets it with
            // `with_creation_location`.
            origin: OriginAndHash::new(Origin::At(crate::Location::builtin_arc())),
        }
    }

    /// The instance created at `location` (Java's `loc` argument of `StarlarkInfo.create`).
    pub fn with_creation_location(mut self, location: crate::Location) -> Self {
        self.origin = self.origin.with_location(Arc::new(location));
        self
    }

    /// The instance created at a shared `location`.
    ///
    /// PORT: no Java counterpart (performance, 43a077f9).
    pub fn with_creation_location_arc(mut self, location: Arc<crate::Location>) -> Self {
        self.origin = self.origin.with_location(location);
        self
    }

    /// Java `StarlarkInfoWithMessage.createWithCustomMessage(provider, values,
    /// unknownFieldError)`: a struct whose unknown-field error is `unknown_field_error` (a format
    /// with one `%s`, the field name), followed by the list of fields (`ctx.attr`, the `attr`
    /// of a Starlark transition).
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithMessage.java:66 StarlarkInfoWithMessage.createWithCustomMessage
    pub fn with_message(
        provider: Value<'v>,
        fields: Vec<(String, Value<'v>)>,
        unknown_field_error: &str,
    ) -> Self {
        let mut info = Self::new(provider, fields);
        info.origin = info.origin.with_message(unknown_field_error.to_owned());
        info
    }
}

impl<'v, V: ValueLike<'v>> StarlarkInfoGen<V> {
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:64 StarlarkInfoNoSchema.getProvider
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:57 StarlarkInfoWithSchema.getProvider
    pub fn provider(&self) -> Value<'v> {
        self.provider.to_value()
    }

    /// Java `getCreationLocation()`.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfo.java:48 StarlarkInfo.getCreationLocation
    pub fn creation_location(&self) -> &crate::Location {
        self.origin.get().0
    }

    /// Field names, sorted (Java `getFieldNames`).
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:188 StarlarkInfoNoSchema.getFieldNames
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:129 StarlarkInfoWithSchema.getFieldNames
    pub fn field_names(&self) -> impl Iterator<Item = &str> {
        self.fields.keys.iter().map(|k| k.as_ref())
    }

    // PORT: skipped (rust-idiom): typed accessors for Java rule code (cc rules); Rust callers use `get_field`: StructImpl.getNoneableValue, StructImpl.getValueOrNull
    /// Java `getValue(name)`.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:210 StarlarkInfoNoSchema.getValue
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:157 StarlarkInfoWithSchema.getValue
    pub fn get_field(&self, name: &str) -> Option<Value<'v>> {
        self.fields
            .keys
            .index_of(name)
            .map(|i| self.fields.get(i).to_value())
    }

    pub fn fields(&self) -> impl Iterator<Item = (&str, Value<'v>)> {
        self.fields
            .keys
            .iter()
            .zip(self.fields.values())
            .map(|(k, v)| (k.as_ref(), v.to_value()))
    }

    fn printable_provider_name(&self) -> &'v str {
        provider_info(self.provider.to_value()).map_or("struct", |p| p.printable_name)
    }

    /// Java `StarlarkInfoWithSchema.hashCode` without `checkHashable`: a struct nested in a
    /// hashed value (a field, a dict entry, a list element) is hashed whatever its mutability,
    /// as Java's `hashCode` of the outer value calls the inner one's `hashCode`.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:228 StarlarkInfoWithSchema.hashCode
    fn java_hash_code_fields(&self, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        if let Some(hash) = self.origin.hash() {
            hash.hash(hasher);
            return Ok(());
        }
        let mut local = StarlarkHasher::new();
        self.printable_provider_name().hash(&mut local);
        for (k, v) in self.fields.keys.iter().zip(self.fields.values()) {
            k.hash(&mut local);
            java_hash_code(v.to_value(), &mut local)?;
        }
        self.origin.keep_hash(local.finish()).hash(hasher);
        Ok(())
    }

    /// Java `StarlarkInfo.isImmutable`: an instance of an exported provider whose field values
    /// are all immutable.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:197 StarlarkInfoNoSchema.isImmutable
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:142 StarlarkInfoWithSchema.isImmutable
    pub fn is_immutable(&self) -> bool {
        let exported = provider_info(self.provider.to_value()).is_none_or(|p| p.exported);
        exported && self.fields.values().all(|v| is_immutable(v.to_value()))
    }

    /// Whether the instance is a Java `StarlarkInfoWithMessage` (created with a custom
    /// unknown-field error; the subclass exists exactly when the message is set).
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithMessage.java:66 StarlarkInfoWithMessage.createWithCustomMessage
    pub fn has_custom_unknown_field_error(&self) -> bool {
        self.origin.get().1.is_some()
    }

    // Java: com/google/devtools/build/lib/packages/StructImpl.java:90 StructImpl.allAttributesSuffix
    /// Java: StructImpl.getErrorMessageForUnknownField (+ allAttributesSuffix), or
    /// StarlarkInfoWithMessage's format.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithMessage.java:51 StarlarkInfoWithMessage.getErrorMessageForUnknownField
    pub fn unknown_field_message(&self, name: &str) -> String {
        let head = match self.origin.get().1 {
            // Java String.format(unknownFieldError, name): the formats have one `%s`.
            Some(format) => format.replacen("%s", name, 1),
            None => format!(
                "'{}' value has no field or method '{}'",
                self.printable_provider_name(),
                name
            ),
        };
        format!(
            "{head}\nAvailable attributes: {}",
            self.field_names().collect::<Vec<_>>().join(", ")
        )
    }
}

impl<'v> Freeze for StarlarkInfo<'v> {
    type Frozen = FrozenStarlarkInfo;
    fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenStarlarkInfo> {
        let values = self
            .fields
            .values()
            .map(|v| v.freeze(freezer))
            .collect::<FreezeResult<Vec<_>>>()?;
        Ok(StarlarkInfoGen {
            provider: self.provider.freeze(freezer)?,
            fields: Fields::frozen(&self.fields.keys, values),
            origin: self.origin.frozen(),
        })
    }
}

impl<'v, V: ValueLike<'v>> fmt::Display for StarlarkInfoGen<V> {
    // Java: com/google/devtools/build/lib/packages/StructImpl.java:164 StructImpl.toString
    // Java: StructImpl.repr — "struct(a = 1, b = 2)", fields in sorted order.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "struct(")?;
        for (i, (k, v)) in self
            .fields
            .keys
            .iter()
            .zip(self.fields.values())
            .enumerate()
        {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{k} = {}", v.to_value().to_repr())?;
        }
        write!(f, ")")
    }
}

#[starlark_value(type = "struct")]
impl<'v, V: ValueLike<'v>> StarlarkValue<'v> for StarlarkInfoGen<V>
where
    Self: ProvidesStaticType<'v>,
{
    fn get_attr(&self, attribute: &str, _heap: Heap<'v>) -> Option<Value<'v>> {
        self.get_field(attribute)
    }

    fn has_attr(&self, attribute: &str, _heap: Heap<'v>) -> bool {
        self.get_field(attribute).is_some()
    }

    fn dir_attr(&self) -> Vec<String> {
        self.field_names().map(str::to_owned).collect()
    }

    // Java: net/starlark/java/eval/Structure.java:80 Structure.setField (StarlarkInfo does not
    // override it; reached from EvalUtils.setField because a struct is a Structure).
    fn set_attr(&self, _attribute: &str, _new_value: Value<'v>) -> starlark::Result<()> {
        Err(starlark::Error::new_other(anyhow::anyhow!(
            "{} value does not support field assignment",
            Self::TYPE
        )))
    }

    // Java: com/google/devtools/build/lib/packages/StructImpl.java:86 StructImpl.getErrorMessageForUnknownField
    // (raised by net/starlark/java/eval/Starlark.java:1006 Starlark.getattr; starlark-rust patch 0013)
    fn get_attr_error_message(&self, attribute: &str) -> Option<String> {
        Some(self.unknown_field_message(attribute))
    }

    // Java: StructImpl.equals
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:214 StarlarkInfoWithSchema.equals
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        let Some(other) = StarlarkInfo::from_value(other) else {
            // A struct Blaze stores lazily (Java: a `StructImpl` like this one).
            if let Some(lazy) = lazy_struct(other) {
                let fields: Vec<(&str, Value<'v>)> = self
                    .fields
                    .keys
                    .iter()
                    .map(|k| &**k)
                    .zip(self.fields.values().map(|v| v.to_value()))
                    .collect();
                return lazy.equals_struct(self.provider.to_value(), &fields);
            }
            return Ok(false);
        };
        if std::ptr::eq(
            self as *const Self as *const (),
            other as *const StarlarkInfo as *const (),
        ) {
            return Ok(true);
        }
        if !self.provider.to_value().equals(other.provider())? {
            return Ok(false);
        }
        if !SmallArc::ptr_eq(&self.fields.keys, &other.fields.keys)
            && self.fields.keys[..] != other.fields.keys[..]
        {
            return Ok(false);
        }
        for (va, vb) in self.fields.values().zip(other.fields.values()) {
            if !va.to_value().equals(vb)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // Java: com/google/devtools/build/lib/packages/StructImpl.java:121 StructImpl.hashCode
    // Java: StructImpl.hashCode (provider, then sorted field names and values). The provider's
    // own hash is not used, so unhashable provider values do not make instances unhashable.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:228 StarlarkInfoWithSchema.hashCode
    fn write_hash(&self, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        // Java: net/starlark/java/eval/StarlarkValue.java:104 StarlarkValue.checkHashable, which
        // StarlarkInfo inherits: a struct is hashable iff it is immutable (an exported provider
        // and immutable field values; a frozen list counts, a mutable one does not).
        // PORT: starlark-rust has one hook for Java's checkHashable and hashCode.
        if !self.is_immutable() {
            return Err(starlark::Error::new_other(anyhow::anyhow!(
                "unhashable type: 'struct'"
            )));
        }
        self.java_hash_code_fields(hasher)
    }

    fn compare(&self, other: Value<'v>) -> starlark::Result<Ordering> {
        Err(starlark::Error::new_other(anyhow::anyhow!(
            "unsupported comparison: struct <=> {}",
            other.get_type()
        )))
    }

    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:221 StarlarkInfoNoSchema.binaryOp
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:165 StarlarkInfoWithSchema.binaryOp
    fn add(&self, rhs: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        let other = starlark_info_or_materialized(rhs, heap)?;
        Some(plus(self, other, heap))
    }

    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        demand.provide_value(StructureMarker { native_info: false });
    }
}

// Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:239 StarlarkInfoNoSchema.plus
// Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:52 StarlarkInfoNoSchema.StarlarkInfoNoSchema
// Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:184 StarlarkInfoWithSchema.plus
// PORT: skipped (rust-idiom): values are not re-laid-out in memory: StarlarkInfoWithSchema.unsafeOptimizeMemoryLayout
// PORT: skipped (rust-idiom): values are not re-laid-out in memory (no ImmutableStarlarkList duplicates to merge): StarlarkInfoNoSchema.unsafeOptimizeMemoryLayout
fn plus<'v, V: ValueLike<'v>>(
    x: &StarlarkInfoGen<V>,
    y: &StarlarkInfo<'v>,
    heap: Heap<'v>,
) -> starlark::Result<Value<'v>> {
    if !x.provider.to_value().equals(y.provider())? {
        return Err(starlark::Error::new_other(anyhow::anyhow!(
            "Cannot use '+' operator on instances of different providers ({} and {})",
            x.printable_provider_name(),
            y.printable_provider_name()
        )));
    }
    let mut z_keys: Vec<Arc<str>> = Vec::with_capacity(x.fields.keys.len() + y.fields.keys.len());
    let mut z_values: Vec<Value<'v>> = Vec::with_capacity(x.fields.len() + y.fields.len());
    let (mut xi, mut yi) = (0, 0);
    while xi < x.fields.keys.len() && yi < y.fields.keys.len() {
        let (xk, xv) = (&x.fields.keys[xi], x.fields.get(xi).to_value());
        let (yk, yv) = (&y.fields.keys[yi], y.fields.get(yi));
        match java_string_compare(xk, yk) {
            Ordering::Less => {
                z_keys.push(xk.clone());
                z_values.push(xv);
                xi += 1;
            }
            Ordering::Greater => {
                z_keys.push(yk.clone());
                z_values.push(yv);
                yi += 1;
            }
            Ordering::Equal => {
                return Err(starlark::Error::new_other(anyhow::anyhow!(
                    "cannot add struct instances with common field '{xk}'"
                )));
            }
        }
    }
    z_keys.extend(x.fields.keys[xi..].iter().cloned());
    z_values.extend(x.fields.values().skip(xi).map(|v| v.to_value()));
    z_keys.extend(y.fields.keys[yi..].iter().cloned());
    z_values.extend(y.fields.values().skip(yi));
    // Java StarlarkInfo.plus: a StarlarkInfoNoSchema (the provider's message).
    Ok(heap.alloc(StarlarkInfoGen {
        provider: x.provider.to_value(),
        fields: Fields::new(intern_field_schema(z_keys), z_values),
        // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:279 StarlarkInfoNoSchema.plus
        origin: OriginAndHash::new(Origin::At(crate::Location::builtin_arc())),
    }))
}

/// Java `Object.hashCode` of a struct field value, as `StarlarkInfo.hashCode` uses it: lists and
/// tuples hash by their elements in order (`StarlarkList.hashCode`, `Tuple.hashCode`), dicts by
/// the order-independent sum of their entries (`Map.hashCode`), where Starlark's own `hash`
/// rejects lists and dicts.
// Java: net/starlark/java/eval/StarlarkList.java:254 StarlarkList.hashCode
// Java: net/starlark/java/eval/Dict.java Dict.hashCode
// W4-analysis: lead-applied, root-approved.
pub fn java_hash_code(v: Value, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
    if let Some(list) = starlark::values::list::ListRef::from_value(v) {
        "list".hash(hasher);
        for e in list.iter() {
            java_hash_code(e, hasher)?;
        }
        return Ok(());
    }
    if let Some(t) = TupleRef::from_value(v) {
        "tuple".hash(hasher);
        for e in t.content() {
            java_hash_code(*e, hasher)?;
        }
        return Ok(());
    }
    if let Some(d) = starlark::values::dict::DictRef::from_value(v) {
        "dict".hash(hasher);
        let mut sum: u64 = 0;
        for (k, e) in d.iter() {
            let mut entry = StarlarkHasher::new();
            java_hash_code(k, &mut entry)?;
            java_hash_code(e, &mut entry)?;
            sum = sum.wrapping_add(entry.finish());
        }
        sum.hash(hasher);
        return Ok(());
    }
    // A nested struct: Java's `hashCode`, which does not check hashability (review query-5:
    // a frozen dict of `BitcodeInfo` structs with mutable `copts` lists inside a ThinLTO
    // `library_to_link` is hashed by a depset in Java).
    if let Some(s) = StarlarkInfo::from_value(v) {
        return s.java_hash_code_fields(hasher);
    }
    v.write_hash(hasher)
}

/// Java `String.compareTo`: UTF-16 code units, the order of a struct's field table.
#[inline]
fn java_string_compare(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let len = ab.len().min(bb.len());
    for i in 0..len {
        let x = ab[i];
        let y = bb[i];
        if x != y {
            if x < 0x80 && y < 0x80 {
                return x.cmp(&y);
            }
            return a.encode_utf16().cmp(b.encode_utf16());
        }
    }
    ab.len().cmp(&bb.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use starlark::environment::Module;

    /// A lookup finds each field, and only the fields, whatever they share a prefix with.
    #[test]
    fn field_schema_finds_its_names_only() {
        let ascii = [
            "",
            "a",
            "abcdefgh",
            "abcdefgh1",
            "abcdefgh2",
            "deps",
            "srcs",
        ];
        let mixed = ["a", "a\u{10000}", "a\u{e000}", "\u{10000}", "\u{e000}"];
        for names in [&ascii[..], &mixed[..]] {
            let schema = FieldSchema::new(names.iter().map(|n| Arc::from(*n)).collect());
            for (i, name) in names.iter().enumerate() {
                assert_eq!(schema.index_of(name), Some(i), "{name:?}");
            }
            for absent in [
                "abcdefg",
                "abcdefgh3",
                "abcdefgh\0",
                "b",
                "\0",
                "z",
                "é",
                "a\u{10001}",
            ] {
                assert_eq!(schema.index_of(absent), None, "{absent:?}");
            }
        }
    }

    #[test]
    fn java_string_compare_matches_utf16() {
        let samples = [
            "",
            "a",
            "ab",
            "abc",
            "deps",
            "srcs",
            "a\u{00e9}",
            "a\u{e000}",
            "a\u{10000}",
            "\u{e000}",
            "\u{10000}",
        ];
        for a in samples {
            for b in samples {
                assert_eq!(
                    java_string_compare(a, b),
                    a.encode_utf16().cmp(b.encode_utf16()),
                    "mismatch for {a:?} vs {b:?}"
                );
            }
        }
    }

    #[test]
    fn frozen_struct_dag_hash_is_linear_and_matches_unfrozen() {
        let mut small_unfrozen_hash = 0u32;
        let frozen_mod = Module::with_temp_heap(|module| {
            let heap = module.heap();
            let provider = heap.alloc(StructProvider);
            let mut small = heap.alloc(StarlarkInfo::new(
                provider,
                vec![("x".to_owned(), heap.alloc(42))],
            ));
            for _ in 0..4 {
                small = heap.alloc(StarlarkInfo::new(
                    provider,
                    vec![("a".to_owned(), small), ("b".to_owned(), small)],
                ));
            }
            small_unfrozen_hash = small.get_hashed().expect("hashable").hash().get();
            module.set("small", small);

            // Depth-40 diamond DAG: 2^40 paths if not memoized on frozen structs.
            let mut dag = heap.alloc(StarlarkInfo::new(
                provider,
                vec![("leaf".to_owned(), heap.alloc(1))],
            ));
            for _ in 0..40 {
                dag = heap.alloc(StarlarkInfo::new(
                    provider,
                    vec![("l".to_owned(), dag), ("r".to_owned(), dag)],
                ));
            }
            module.set("dag", dag);
            module.freeze().expect("freeze")
        });

        let small = frozen_mod.get("small").expect("small");
        assert_eq!(
            small.value().get_hashed().expect("hashable").hash().get(),
            small_unfrozen_hash
        );

        let dag = frozen_mod.get("dag").expect("dag");
        let h1 = dag.value().get_hashed().expect("hashable").hash().get();
        let h2 = dag.value().get_hashed().expect("hashable").hash().get();
        assert_eq!(h1, h2);
    }
}
