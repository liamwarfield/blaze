//! Port of `analysis/TransitiveInfoProviderMap.java`, `TransitiveInfoProviderMapBuilder.java` and
//! `TransitiveInfoProvider.java`.

use std::any::{Any, TypeId};
use std::fmt;
use std::sync::Arc;

use blaze_packages::rule_class::ProviderKey;
use indexmap::IndexMap;
use starlark::values::OwnedFrozenValue;

use crate::info::info_provider_key;

/// A native-only provider (Java `TransitiveInfoProvider` implementations that are not `Info`:
/// `FileProvider`, `FilesToRunProvider`, `RunfilesProvider`, `VisibilityProvider`,
/// `LicensesProvider`, `RequiredConfigFragmentsProvider`, ...). Keyed by its Rust type.
// PORT: skipped, Java class hierarchy (a native provider is keyed by its Rust type, which has no subclasses): TransitiveInfoProviderEffectiveClassHelper.<init>, TransitiveInfoProviderEffectiveClassHelper.get
// PORT: skipped, Java class hierarchy: TransitiveInfoProviderEffectiveClassHelper.findEffectiveProviderClass, TransitiveInfoProviderEffectiveClassHelper.getDirectImplementations
// Java: com/google/devtools/build/lib/analysis/TransitiveInfoProvider.java:30 TransitiveInfoProvider
pub trait TransitiveInfoProvider: Any + Send + Sync + fmt::Debug {
    /// The Java simple class name (for debugging and error messages).
    fn java_class_name(&self) -> &'static str;
    fn as_any(&self) -> &dyn Any;
}

/// Interns a `ProviderKey` behind an `Arc<ProviderKey>` so every target's provider map shares the
/// small set of provider identities instead of storing 48-byte `ProviderKey`s + `String`s inline.
// PORT: no Java counterpart (performance, baab60e9): an interner of provider keys.
pub fn intern_provider_key(key: ProviderKey) -> Arc<ProviderKey> {
    static INTERNED: std::sync::LazyLock<
        parking_lot::RwLock<blaze_util::FastHashSet<Arc<ProviderKey>>>,
    > = std::sync::LazyLock::new(|| parking_lot::RwLock::new(blaze_util::FastHashSet::default()));
    const MAX_INTERNED: usize = 4096;
    if let Some(existing) = INTERNED.read().get(&key) {
        return Arc::clone(existing);
    }
    let arc = Arc::new(key);
    let mut guard = INTERNED.write();
    if let Some(existing) = guard.get(&arc) {
        return Arc::clone(existing);
    }
    if guard.len() < MAX_INTERNED {
        guard.insert(Arc::clone(&arc));
    }
    arc
}

/// Interns a legacy provider key string behind an `Arc<str>`.
// PORT: no Java counterpart (performance, baab60e9): an interner of legacy provider keys.
pub fn intern_legacy_key(key: &str) -> Arc<str> {
    static INTERNED: std::sync::LazyLock<parking_lot::RwLock<blaze_util::FastHashSet<Arc<str>>>> =
        std::sync::LazyLock::new(|| parking_lot::RwLock::new(blaze_util::FastHashSet::default()));
    const MAX_INTERNED: usize = 2048;
    if let Some(existing) = INTERNED.read().get(key) {
        return Arc::clone(existing);
    }
    let arc: Arc<str> = Arc::from(key);
    let mut guard = INTERNED.write();
    if let Some(existing) = guard.get(key) {
        return Arc::clone(existing);
    }
    if guard.len() < MAX_INTERNED {
        guard.insert(Arc::clone(&arc));
    }
    arc
}

/// A key of [`TransitiveInfoProviderMap`]: Java uses `Class` (native providers), `Provider.Key`
/// (infos) and `String` (legacy struct fields).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ProviderMapKey {
    Class(TypeId),
    Info(Arc<ProviderKey>),
    Legacy(Arc<str>),
}

impl ProviderMapKey {
    // PORT: no Java counterpart (performance, baab60e9): `info` and `legacy` make keys through the
    // interners.
    pub fn info(key: ProviderKey) -> Self {
        ProviderMapKey::Info(intern_provider_key(key))
    }

    pub fn legacy(key: &str) -> Self {
        ProviderMapKey::Legacy(intern_legacy_key(key))
    }
}

/// A value of [`TransitiveInfoProviderMap`].
#[derive(Clone)]
pub enum ProviderInstance {
    /// An `Info` (frozen Starlark value; see `crate::info`).
    Info(OwnedFrozenValue),
    /// A native `TransitiveInfoProvider`.
    Native(Arc<dyn TransitiveInfoProvider>),
    /// A legacy struct field value (frozen Starlark value).
    Legacy(OwnedFrozenValue),
}

impl fmt::Debug for ProviderInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderInstance::Info(v) => write!(f, "Info({})", v.value()),
            ProviderInstance::Native(p) => write!(f, "Native({:?})", p),
            ProviderInstance::Legacy(v) => write!(f, "Legacy({})", v.value()),
        }
    }
}

/// Compact single-enum entry for [`TransitiveInfoProviderMap`]: merges `(ProviderMapKey,
/// ProviderInstance)` (48 bytes) into one 24- or 32-byte tagged enum, recovering the `TypeId` of
/// native providers via `Any::type_id` instead of storing it alongside the `Arc<dyn ...>`.
// PORT: no Java counterpart (performance, baab60e9): the compact entry of
// `TransitiveInfoProviderMap`.
#[derive(Clone)]
enum ProviderEntry {
    Native(Arc<dyn TransitiveInfoProvider>),
    Info(Arc<ProviderKey>, OwnedFrozenValue),
    Legacy(Box<(Arc<str>, OwnedFrozenValue)>),
}

const _: () = assert!(std::mem::size_of::<ProviderEntry>() <= 32);

impl fmt::Debug for ProviderEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderEntry::Native(p) => write!(f, "Native({:?})", p),
            ProviderEntry::Info(k, v) => write!(f, "Info({:?}, {})", k, v.value()),
            ProviderEntry::Legacy(kv) => write!(f, "Legacy({:?}, {})", kv.0, kv.1.value()),
        }
    }
}

impl ProviderEntry {
    fn from_pair(key: ProviderMapKey, instance: ProviderInstance) -> Self {
        match (key, instance) {
            (ProviderMapKey::Class(_), ProviderInstance::Native(p)) => ProviderEntry::Native(p),
            (ProviderMapKey::Info(k), ProviderInstance::Info(v)) => ProviderEntry::Info(k, v),
            (ProviderMapKey::Legacy(k), ProviderInstance::Legacy(v)) => {
                ProviderEntry::Legacy(Box::new((k, v)))
            }
            (k, v) => panic!(
                "IllegalStateException: mismatched provider entry ({:?}, {:?})",
                k, v
            ),
        }
    }

    fn to_pair(&self) -> (ProviderMapKey, ProviderInstance) {
        match self {
            ProviderEntry::Native(p) => (
                ProviderMapKey::Class(p.as_any().type_id()),
                ProviderInstance::Native(Arc::clone(p)),
            ),
            ProviderEntry::Info(k, v) => (
                ProviderMapKey::Info(Arc::clone(k)),
                ProviderInstance::Info(v.clone()),
            ),
            ProviderEntry::Legacy(kv) => (
                ProviderMapKey::Legacy(Arc::clone(&kv.0)),
                ProviderInstance::Legacy(kv.1.clone()),
            ),
        }
    }

    fn matches_key(&self, key: &ProviderMapKey) -> bool {
        match (self, key) {
            (ProviderEntry::Native(p), ProviderMapKey::Class(t)) => p.as_any().type_id() == *t,
            (ProviderEntry::Info(pk, _), ProviderMapKey::Info(k)) => pk.as_ref() == k.as_ref(),
            (ProviderEntry::Legacy(kv), ProviderMapKey::Legacy(k)) => kv.0.as_ref() == k.as_ref(),
            _ => false,
        }
    }
}

/// Provides a mapping between a `TransitiveInfoProvider` class (or `Provider.Key`, or legacy
/// key string) and an instance, in insertion order.
/// Also `TransitiveInfoProviderMapImpl`, its only implementation (an `IndexMap` keeps the
/// insertion order that the Java arrays keep).
// PORT: skipped, serialization (remote analysis caching, out of scope: docs/not-ported.md, row "remote analysis caching", 2026-12-04): TransitiveInfoProviderMapImpl.valueSharingCodec
// PORT: skipped, serialization: TransitiveInfoProviderMapImpl.ValueSharingCodec.autoRegister, TransitiveInfoProviderMapImpl.ValueSharingCodec.getEncodedClass
// PORT: skipped, serialization: TransitiveInfoProviderMapImpl.ValueSharingCodec.serialize, TransitiveInfoProviderMapImpl.ValueSharingCodec.deserializeDeferred
// PORT: skipped, serialization: TransitiveInfoProviderMapImpl.ValueSharingCodec.DeferredKeysCodec.getEncodedClass, TransitiveInfoProviderMapImpl.ValueSharingCodec.DeferredKeysCodec.autoRegister
// PORT: skipped, serialization: TransitiveInfoProviderMapImpl.ValueSharingCodec.DeferredKeysCodec.serialize, TransitiveInfoProviderMapImpl.ValueSharingCodec.DeferredKeysCodec.deserializeDeferred
// PORT: skipped, serialization: TransitiveInfoProviderMapImpl.ValueSharingCodec.DeferredKeysCodec.ArrayFieldSetter.<init>, TransitiveInfoProviderMapImpl.ValueSharingCodec.DeferredKeysCodec.ArrayFieldSetter.set
// PORT: skipped, serialization: TransitiveInfoProviderMapImpl.Codec.getEncodedClass, TransitiveInfoProviderMapImpl.Codec.serialize, TransitiveInfoProviderMapImpl.Codec.deserializeDeferred
// PORT: skipped, serialization: TransitiveInfoProviderMapImpl.DeserializationBuilder.call, TransitiveInfoProviderMapImpl.DeserializationBuilder.setKeys, TransitiveInfoProviderMapImpl.DeserializationBuilder.setValues
// Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:40 TransitiveInfoProviderMapImpl
// Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMap.java:23 TransitiveInfoProviderMap
#[derive(Clone, Debug, Default)]
pub struct TransitiveInfoProviderMap {
    /// Exact-sized flat slice in insertion order (typically 3–10 entries per target): avoids
    /// per-target `IndexMap` hash table + over-allocated bucket storage, and merges key+value into
    /// a single compact enum.
    entries: Box<[ProviderEntry]>,
}

impl TransitiveInfoProviderMap {
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:45 TransitiveInfoProviderMapImpl.<init>
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:49 TransitiveInfoProviderMapImpl.empty
    pub fn builder() -> TransitiveInfoProviderMapBuilder {
        TransitiveInfoProviderMapBuilder::default()
    }

    /// Java `getProvider(Class)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:70 TransitiveInfoProviderMapImpl.getProvider
    pub fn get_provider<P: TransitiveInfoProvider>(&self) -> Option<&P> {
        self.entries.iter().find_map(|entry| match entry {
            ProviderEntry::Native(p) => p.as_any().downcast_ref::<P>(),
            _ => None,
        })
    }

    /// Java `get(Provider.Key)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:79 TransitiveInfoProviderMapImpl.get
    pub fn get(&self, key: &ProviderKey) -> Option<&OwnedFrozenValue> {
        self.entries.iter().find_map(|entry| match entry {
            ProviderEntry::Info(pk, v) if pk.as_ref() == key => Some(v),
            _ => None,
        })
    }

    /// Java `get(String legacyKey)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:85 TransitiveInfoProviderMapImpl.get
    pub fn get_legacy(&self, key: &str) -> Option<&OwnedFrozenValue> {
        self.entries.iter().find_map(|entry| match entry {
            ProviderEntry::Legacy(kv) if kv.0.as_ref() == key => Some(&kv.1),
            _ => None,
        })
    }

    /// Java `getProviderCount()`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:91 TransitiveInfoProviderMapImpl.getProviderCount
    pub fn get_provider_count(&self) -> usize {
        self.entries.len()
    }

    /// Java `getProviderKeyAt(i)` / `getProviderInstanceAt(i)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:96 TransitiveInfoProviderMapImpl.getProviderKeyAt
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:101 TransitiveInfoProviderMapImpl.getProviderInstanceAt
    pub fn entries(&self) -> impl Iterator<Item = (ProviderMapKey, ProviderInstance)> + '_ {
        self.entries.iter().map(ProviderEntry::to_pair)
    }

    pub fn contains(&self, key: &ProviderMapKey) -> bool {
        self.entries.iter().any(|entry| entry.matches_key(key))
    }
}

/// Java `TransitiveInfoProviderMapBuilder`.
// Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:27 TransitiveInfoProviderMapBuilder
#[derive(Clone, Debug, Default)]
pub struct TransitiveInfoProviderMapBuilder {
    map: IndexMap<ProviderMapKey, ProviderInstance>,
}

impl TransitiveInfoProviderMapBuilder {
    /// Java `put(TransitiveInfoProvider)` / `add(...)`: keyed by the provider's class.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:47 TransitiveInfoProviderMapBuilder.put
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:82 TransitiveInfoProviderMapBuilder.add
    pub fn add_native<P: TransitiveInfoProvider>(&mut self, provider: P) -> &mut Self {
        self.map.insert(
            ProviderMapKey::Class(TypeId::of::<P>()),
            ProviderInstance::Native(Arc::new(provider)),
        );
        self
    }

    /// Like [`Self::add_native`] for a shared provider.
    pub fn add_native_arc<P: TransitiveInfoProvider>(&mut self, provider: Arc<P>) -> &mut Self {
        self.map.insert(
            ProviderMapKey::Class(TypeId::of::<P>()),
            ProviderInstance::Native(provider),
        );
        self
    }

    /// Java `put(Info)`: keyed by `info.getProvider().getKey()`. Panics if `info` is not an Info.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:62 TransitiveInfoProviderMapBuilder.put
    pub fn put_info(&mut self, info: OwnedFrozenValue) -> &mut Self {
        let key = info_provider_key(info.value())
            .unwrap_or_else(|| panic!("IllegalArgumentException: not an Info: {}", info.value()));
        self.map
            .insert(ProviderMapKey::info(key), ProviderInstance::Info(info));
        self
    }

    /// Java `put(String legacyKey, Object value)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:74 TransitiveInfoProviderMapBuilder.put
    pub fn put_legacy(&mut self, key: &str, value: OwnedFrozenValue) -> &mut Self {
        self.map
            .insert(ProviderMapKey::legacy(key), ProviderInstance::Legacy(value));
        self
    }

    /// Java `addAll(TransitiveInfoProviderMap)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:87 TransitiveInfoProviderMapBuilder.addAll
    pub fn add_all(&mut self, other: &TransitiveInfoProviderMap) -> &mut Self {
        for (k, v) in other.entries() {
            self.map.insert(k, v);
        }
        self
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:38 TransitiveInfoProviderMapBuilder.contains
    pub fn contains(&self, key: &ProviderMapKey) -> bool {
        self.map.contains_key(key)
    }

    /// Java `put(key, value)` with a key and instance taken from another map (Java
    /// `put(Class, TransitiveInfoProvider)`, `put(String, Object)`, `put(Info)` on the entries of
    /// `getProviderKeyAt(i)` / `getProviderInstanceAt(i)`).
    pub fn put_entry(&mut self, key: ProviderMapKey, instance: ProviderInstance) -> &mut Self {
        self.map.insert(key, instance);
        self
    }

    /// Java `contains(Class)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:34 TransitiveInfoProviderMapBuilder.contains
    pub fn contains_native<P: TransitiveInfoProvider>(&self) -> bool {
        self.map
            .contains_key(&ProviderMapKey::Class(TypeId::of::<P>()))
    }

    /// Java `contains(Provider.Key)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:42 TransitiveInfoProviderMapBuilder.contains
    pub fn contains_info(&self, key: &ProviderKey) -> bool {
        self.map
            .keys()
            .any(|k| matches!(k, ProviderMapKey::Info(pk) if pk.as_ref() == key))
    }

    /// Java `getProvider(Class)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:95 TransitiveInfoProviderMapBuilder.getProvider
    pub fn get_provider<P: TransitiveInfoProvider>(&self) -> Option<&P> {
        match self.map.get(&ProviderMapKey::Class(TypeId::of::<P>()))? {
            ProviderInstance::Native(p) => p.as_any().downcast_ref::<P>(),
            _ => None,
        }
    }

    /// Java `getProvider(Provider.Key)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:100 TransitiveInfoProviderMapBuilder.getProvider
    pub fn get_info(&self, key: &ProviderKey) -> Option<&OwnedFrozenValue> {
        let (_, inst) = self
            .map
            .iter()
            .find(|(k, _)| matches!(k, ProviderMapKey::Info(pk) if pk.as_ref() == key))?;
        match inst {
            ProviderInstance::Info(v) => Some(v),
            _ => None,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:104 TransitiveInfoProviderMapBuilder.build
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:53 TransitiveInfoProviderMapImpl.create
    pub fn build(&self) -> TransitiveInfoProviderMap {
        let entries: Vec<ProviderEntry> = self
            .map
            .iter()
            .map(|(k, v)| ProviderEntry::from_pair(k.clone(), v.clone()))
            .collect();
        TransitiveInfoProviderMap {
            entries: entries.into_boxed_slice(),
        }
    }
}
