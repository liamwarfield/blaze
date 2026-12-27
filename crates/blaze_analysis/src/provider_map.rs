//! Port of `analysis/TransitiveInfoProviderMap.java`, `TransitiveInfoProviderMapBuilder.java` and
//! `TransitiveInfoProvider.java`.

use std::any::{Any, TypeId};
use std::fmt;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_collect::NestedSet;
use blaze_packages::rule_class::ProviderKey;
use blaze_packages::starlark_defs::builtin_providers::OUTPUT_GROUP_INFO;
use blaze_util::compact::{Compact, CompactArc, SmallArc, SmallDyn};
use blaze_util::thin_slice::ThinSlice;
use indexmap::IndexMap;
use starlark::values::{FrozenValue, OwnedFrozenValue};

use crate::info::{downcast_info, info_provider_key};
use crate::providers::file_provider::{FileProvider, FilesToRunProvider};
use crate::providers::output_group_info::{self, OutputGroupInfo};
use crate::providers::visibility::VisibilityProvider;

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
    /// A native `TransitiveInfoProvider`, or under an `Info` key the [`OutputGroupsEntry`].
    Native(Arc<dyn TransitiveInfoProvider>),
    /// A legacy struct field value (frozen Starlark value).
    Legacy(OwnedFrozenValue),
}

impl ProviderInstance {
    /// The Starlark value of an info or a legacy field.
    pub fn starlark_value(&self) -> Option<OwnedFrozenValue> {
        match self {
            ProviderInstance::Info(v) | ProviderInstance::Legacy(v) => Some(v.clone()),
            ProviderInstance::Native(p) => {
                let entry = p.as_any().downcast_ref::<OutputGroupsEntry>()?;
                Some(output_group_info::freeze(entry.0.clone()))
            }
        }
    }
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
/// ProviderInstance)` (48 bytes) into one 16-byte tagged enum, recovering the `TypeId` of
/// native providers via `Any::type_id` instead of storing it alongside the `Arc<dyn ...>`.
// PORT: no Java counterpart (performance, baab60e9): the compact entry of
// `TransitiveInfoProviderMap`.
enum ProviderEntry {
    /// A native provider, a [`LegacyEntry`] or an [`OutputGroupsEntry`].
    Native(SmallDyn<dyn TransitiveInfoProvider>),
    Info(InfoEntry),
}

const _: () = assert!(std::mem::size_of::<ProviderEntry>() == 16);

/// A legacy struct field and its value: rare, so that it does not get a variant of
/// [`ProviderEntry`], for which there is no room.
#[derive(Debug)]
struct LegacyEntry(Arc<str>, OwnedFrozenValue);

impl TransitiveInfoProvider for LegacyEntry {
    fn java_class_name(&self) -> &'static str {
        "String"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The `OutputGroupInfo` of a target, which is an `Info`. Nearly every target has one that native
/// code made: it is kept without a heap, and a Starlark reader gets a value on its own heap.
///
/// PORT: no Java counterpart (memory). `OutputGroupInfo` has no identity in Starlark: its `==`
/// and hash are those of its groups.
#[derive(Debug)]
struct OutputGroupsEntry(OutputGroupInfo);

impl TransitiveInfoProvider for OutputGroupsEntry {
    fn java_class_name(&self) -> &'static str {
        "OutputGroupInfo"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub(crate) fn output_groups_key() -> &'static Arc<ProviderKey> {
    static KEY: std::sync::LazyLock<Arc<ProviderKey>> =
        std::sync::LazyLock::new(|| intern_provider_key(OUTPUT_GROUP_INFO.key()));
    &KEY
}

/// An `Info` with its key: an [`OwnedFrozenValue`] whose reference to its heap takes four bytes.
struct InfoEntry {
    key: SmallArc<ProviderKey>,
    /// `None` for the static heap.
    heap: Option<Compact<()>>,
    value: FrozenValue,
}

impl InfoEntry {
    fn new(key: Arc<ProviderKey>, value: OwnedFrozenValue) -> InfoEntry {
        let (heap, value) = value.into_raw_parts();
        InfoEntry {
            key: key.into(),
            heap: NonNull::new(heap.cast_mut()).map(Compact::new),
            value,
        }
    }

    fn get(&self) -> BorrowedValue<'_> {
        BorrowedValue::Kept(self.value(), PhantomData)
    }

    /// The value, whose reference to the heap is this holder's.
    fn value(&self) -> ManuallyDrop<OwnedFrozenValue> {
        let heap = self
            .heap
            .map_or(std::ptr::null(), |heap| heap.get().as_ptr().cast_const());
        // SAFETY: the parts are those of `new`. This holder keeps the reference to the heap
        // while the result is used (`get` borrows it), which does not give it up.
        ManuallyDrop::new(unsafe { OwnedFrozenValue::from_raw_parts(heap, self.value) })
    }
}

impl Drop for InfoEntry {
    fn drop(&mut self) {
        let mut value = self.value();
        // SAFETY: the reference to the heap and its word are given up once, here.
        unsafe {
            if let Some(heap) = self.heap {
                heap.release();
            }
            ManuallyDrop::drop(&mut value);
        }
    }
}

/// The value of a provider in a [`TransitiveInfoProviderMap`].
pub enum BorrowedValue<'a> {
    /// The value of the map.
    Kept(ManuallyDrop<OwnedFrozenValue>, PhantomData<&'a ()>),
    /// One made for the reader (see [`OutputGroupsEntry`]).
    Made(OwnedFrozenValue),
}

impl std::ops::Deref for BorrowedValue<'_> {
    type Target = OwnedFrozenValue;

    fn deref(&self) -> &OwnedFrozenValue {
        match self {
            BorrowedValue::Kept(value, _) => value,
            BorrowedValue::Made(value) => value,
        }
    }
}

impl fmt::Debug for ProviderEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderEntry::Native(p) => match self.legacy() {
                Some(entry) => write!(f, "Legacy({:?}, {})", entry.0, entry.1.value()),
                None => write!(f, "Native({:?})", p),
            },
            ProviderEntry::Info(e) => write!(f, "Info({:?}, {})", e.key, e.get().value()),
        }
    }
}

impl ProviderEntry {
    fn from_pair(key: ProviderMapKey, instance: ProviderInstance) -> Self {
        match (key, instance) {
            (ProviderMapKey::Class(_), ProviderInstance::Native(p)) => {
                ProviderEntry::Native(p.into())
            }
            (ProviderMapKey::Info(k), ProviderInstance::Info(v)) => {
                ProviderEntry::Info(InfoEntry::new(k, v))
            }
            (ProviderMapKey::Info(_), ProviderInstance::Native(p))
                if p.as_any().is::<OutputGroupsEntry>() =>
            {
                ProviderEntry::Native(p.into())
            }
            (ProviderMapKey::Legacy(k), ProviderInstance::Legacy(v)) => {
                let entry: Arc<dyn TransitiveInfoProvider> = Arc::new(LegacyEntry(k, v));
                ProviderEntry::Native(entry.into())
            }
            (k, v) => panic!(
                "IllegalStateException: mismatched provider entry ({:?}, {:?})",
                k, v
            ),
        }
    }

    fn legacy(&self) -> Option<&LegacyEntry> {
        match self {
            ProviderEntry::Native(p) => p.as_any().downcast_ref(),
            ProviderEntry::Info(..) => None,
        }
    }

    fn output_groups(&self) -> Option<&OutputGroupInfo> {
        match self {
            ProviderEntry::Native(p) => p
                .as_any()
                .downcast_ref::<OutputGroupsEntry>()
                .map(|entry| &entry.0),
            ProviderEntry::Info(..) => None,
        }
    }

    fn to_pair(&self) -> (ProviderMapKey, ProviderInstance) {
        match self {
            ProviderEntry::Native(p) if self.output_groups().is_some() => (
                ProviderMapKey::Info(Arc::clone(output_groups_key())),
                ProviderInstance::Native(p.to_arc()),
            ),
            ProviderEntry::Native(p) => match self.legacy() {
                Some(entry) => (
                    ProviderMapKey::Legacy(Arc::clone(&entry.0)),
                    ProviderInstance::Legacy(entry.1.clone()),
                ),
                None => (
                    ProviderMapKey::Class(p.as_any().type_id()),
                    ProviderInstance::Native(p.to_arc()),
                ),
            },
            ProviderEntry::Info(e) => (
                ProviderMapKey::Info(e.key.to_arc()),
                ProviderInstance::Info(e.get().clone()),
            ),
        }
    }

    fn matches_key(&self, key: &ProviderMapKey) -> bool {
        match (self, key) {
            (ProviderEntry::Native(p), ProviderMapKey::Class(t)) => p.as_any().type_id() == *t,
            (ProviderEntry::Info(e), ProviderMapKey::Info(k)) => *e.key == **k,
            (ProviderEntry::Native(_), ProviderMapKey::Info(k)) => {
                self.output_groups().is_some() && k == output_groups_key()
            }
            (_, ProviderMapKey::Legacy(k)) => self.legacy().is_some_and(|entry| entry.0 == *k),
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
#[derive(Clone, Debug)]
pub struct TransitiveInfoProviderMap(Entries);

/// The entries of a map, which its copies share.
#[derive(Clone, Debug)]
enum Entries {
    /// Exact-sized flat slice in insertion order (typically 3–10 entries per target): avoids
    /// per-target `IndexMap` hash table + over-allocated bucket storage, and merges key+value into
    /// a single compact enum.
    List(ThinSlice<ProviderEntry>),
    File(CompactArc<FileProviders>),
}

/// The providers of a file target that has no others, in one small object.
///
/// PORT: no Java counterpart (performance): Java's file targets make them for each question.
#[derive(Debug)]
struct FileProviders {
    visibility: SmallArc<VisibilityProvider>,
    file: FileProvider,
    files_to_run: FilesToRunProvider,
}

// One for each source file.
const _: () = assert!(std::mem::size_of::<FileProviders>() <= 28);

impl FileProviders {
    fn list(&self) -> [&dyn TransitiveInfoProvider; 3] {
        [&*self.visibility, &self.file, &self.files_to_run]
    }

    fn entries(&self) -> [(ProviderMapKey, ProviderInstance); 3] {
        fn entry<P: TransitiveInfoProvider>(
            provider: Arc<P>,
        ) -> (ProviderMapKey, ProviderInstance) {
            (
                ProviderMapKey::Class(TypeId::of::<P>()),
                ProviderInstance::Native(provider),
            )
        }
        [
            entry(self.visibility.to_arc()),
            entry(Arc::new(self.file.clone())),
            entry(Arc::new(self.files_to_run.clone())),
        ]
    }
}

impl Default for TransitiveInfoProviderMap {
    fn default() -> Self {
        TransitiveInfoProviderMapBuilder::default().build()
    }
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
        match &self.0 {
            Entries::List(entries) => entries.iter().find_map(|entry| match entry {
                ProviderEntry::Native(p) => p.as_any().downcast_ref::<P>(),
                _ => None,
            }),
            Entries::File(file) => {
                let mut providers = file.list().into_iter();
                providers.find_map(|p| p.as_any().downcast_ref::<P>())
            }
        }
    }

    /// Java `get(Provider.Key)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:79 TransitiveInfoProviderMapImpl.get
    pub fn get(&self, key: &ProviderKey) -> Option<BorrowedValue<'_>> {
        self.slice().iter().find_map(|entry| match entry {
            ProviderEntry::Info(e) if *e.key == *key => Some(e.get()),
            ProviderEntry::Info(_) => None,
            ProviderEntry::Native(_) => entry
                .output_groups()
                .filter(|_| *key == **output_groups_key())
                .map(|info| BorrowedValue::Made(output_group_info::freeze(info.clone()))),
        })
    }

    /// Whether [`Self::get`] has a value.
    pub fn contains_info(&self, key: &ProviderKey) -> bool {
        self.slice().iter().any(|entry| match entry {
            ProviderEntry::Info(e) => *e.key == *key,
            ProviderEntry::Native(_) => {
                entry.output_groups().is_some() && *key == **output_groups_key()
            }
        })
    }

    /// `get(OutputGroupInfo.STARLARK_CONSTRUCTOR)`, for native code.
    pub fn output_groups(&self) -> Option<OutputGroupInfo> {
        self.slice().iter().find_map(|entry| match entry {
            ProviderEntry::Info(e) if *e.key == **output_groups_key() => {
                let info = e.get();
                let info = downcast_info::<OutputGroupInfo>(&info);
                Some(info.expect("ClassCastException: OutputGroupInfo").clone())
            }
            ProviderEntry::Info(_) => None,
            ProviderEntry::Native(_) => entry.output_groups().cloned(),
        })
    }

    /// Java `get(String legacyKey)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:85 TransitiveInfoProviderMapImpl.get
    pub fn get_legacy(&self, key: &str) -> Option<&OwnedFrozenValue> {
        let mut entries = self.slice().iter().filter_map(ProviderEntry::legacy);
        entries.find(|entry| &*entry.0 == key).map(|entry| &entry.1)
    }

    /// The entries but those of [`Entries::File`], which are native providers.
    fn slice(&self) -> &[ProviderEntry] {
        match &self.0 {
            Entries::List(entries) => entries.as_slice(),
            Entries::File(_) => &[],
        }
    }

    fn file(&self) -> Option<&FileProviders> {
        match &self.0 {
            Entries::List(_) => None,
            Entries::File(file) => Some(file),
        }
    }

    /// The map of a file target: `VisibilityProvider`, `FileProvider` and `FilesToRunProvider`
    /// (Java `FileConfiguredTarget.getProvidersDictForQuery`'s order).
    pub(crate) fn of_file(
        visibility: SmallArc<VisibilityProvider>,
        single_file: NestedSet<Artifact>,
    ) -> TransitiveInfoProviderMap {
        TransitiveInfoProviderMap(Entries::File(CompactArc::new(FileProviders {
            visibility,
            file: FileProvider::of_single_file(single_file.clone()),
            files_to_run: FilesToRunProvider::of_single_file(single_file),
        })))
    }

    /// Java `getProviderCount()`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:91 TransitiveInfoProviderMapImpl.getProviderCount
    pub fn get_provider_count(&self) -> usize {
        self.slice().len() + self.file().map_or(0, |file| file.list().len())
    }

    /// Java `getProviderKeyAt(i)` / `getProviderInstanceAt(i)`.
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:96 TransitiveInfoProviderMapImpl.getProviderKeyAt
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:101 TransitiveInfoProviderMapImpl.getProviderInstanceAt
    pub fn entries(&self) -> impl Iterator<Item = (ProviderMapKey, ProviderInstance)> + '_ {
        let file = self.file().map(FileProviders::entries);
        let file = file.into_iter().flatten();
        file.chain(self.slice().iter().map(ProviderEntry::to_pair))
    }

    pub fn contains(&self, key: &ProviderMapKey) -> bool {
        self.slice().iter().any(|entry| entry.matches_key(key))
            || self.file().is_some_and(|file| {
                let mut providers = file.list().into_iter();
                providers.any(|p| *key == ProviderMapKey::Class(p.as_any().type_id()))
            })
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

    /// [`Self::put_info`] for an `OutputGroupInfo` made by native code.
    pub fn put_output_groups(&mut self, info: OutputGroupInfo) -> &mut Self {
        self.map.insert(
            ProviderMapKey::Info(Arc::clone(output_groups_key())),
            ProviderInstance::Native(Arc::new(OutputGroupsEntry(info))),
        );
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
    pub fn get_info(&self, key: &ProviderKey) -> Option<OwnedFrozenValue> {
        let (_, inst) = self
            .map
            .iter()
            .find(|(k, _)| matches!(k, ProviderMapKey::Info(pk) if pk.as_ref() == key))?;
        inst.starlark_value()
    }

    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapBuilder.java:104 TransitiveInfoProviderMapBuilder.build
    // Java: com/google/devtools/build/lib/analysis/TransitiveInfoProviderMapImpl.java:53 TransitiveInfoProviderMapImpl.create
    pub fn build(&self) -> TransitiveInfoProviderMap {
        let entries: Vec<ProviderEntry> = self
            .map
            .iter()
            .map(|(k, v)| ProviderEntry::from_pair(k.clone(), v.clone()))
            .collect();
        TransitiveInfoProviderMap(Entries::List(ThinSlice::new(entries)))
    }
}

#[cfg(test)]
mod tests {
    use blaze_collect::{NestedSetBuilder, Order};

    use super::*;

    /// The groups of a target are an `Info` for every reader, whoever made them.
    #[test]
    fn output_groups_are_an_info() {
        let key = OUTPUT_GROUP_INFO.key();
        let files = NestedSetBuilder::empty_set(Order::STABLE_ORDER);
        let info = OutputGroupInfo::single_group("group", files);
        let native = TransitiveInfoProviderMap::builder()
            .put_output_groups(info.clone())
            .build();
        let starlark = TransitiveInfoProviderMap::builder()
            .put_info(output_group_info::freeze(info))
            .build();
        let copy = TransitiveInfoProviderMap::builder()
            .add_all(&native)
            .build();
        for map in [native, starlark, copy] {
            assert_eq!(map.output_groups().unwrap().groups(), ["group"]);
            let value = map.get(&key).unwrap();
            assert!(info_provider_key(value.value()) == Some(key.clone()));
            assert!(map.contains(&ProviderMapKey::info(key.clone())) && map.contains_info(&key));
            assert_eq!(map.get_provider_count(), 1);
            let (entry_key, instance) = map.entries().next().unwrap();
            assert_eq!(entry_key, ProviderMapKey::info(key.clone()));
            let value = instance.starlark_value().unwrap();
            assert!(downcast_info::<OutputGroupInfo>(&value).is_some());
            let mut builder = TransitiveInfoProviderMap::builder();
            builder.add_all(&map);
            assert!(builder.contains_info(&key) && builder.get_info(&key).is_some());
        }
        let empty = TransitiveInfoProviderMap::default();
        assert!(empty.output_groups().is_none() && empty.get(&key).is_none());
        assert!(!empty.contains_info(&key));
    }
}
