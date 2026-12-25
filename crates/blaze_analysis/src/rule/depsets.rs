//! Rust `NestedSet` <-> Starlark `depset` conversion (crates/blaze_analysis/DESIGN.md
//! "Depsets").
//!
//! Java wraps the same `NestedSet` object in a `Depset` (`Depset.of(Artifact.class, set)`), so a
//! depset seen from Starlark has the native set's structure, order and identity. Blaze's depset
//! is a Starlark value mirroring the NestedSet node structure (`blaze_starlark::depset`), so the
//! conversion rebuilds the same DAG node for node:
//! - Rust -> Starlark ([`nested_set_to_depset`]): each NestedSet node becomes one frozen depset
//!   node whose children array has the same entries in the same order (leaves converted with the
//!   element converter, sub-arrays converted recursively). The new depset wraps the set it was
//!   made from (its `getSet` gives the set back), and so its identity (`Depset.equals` is the
//!   set object's identity, `blaze_starlark::depset`). The depset of a set is memoized by the set
//!   object for as long as that depset lives, so converting a set twice yields the same depset
//!   value whenever the first one can still be compared with it (in any later command of a
//!   server that kept it); sub-arrays are memoized by array and order, so shared sub-DAGs stay
//!   shared. A set of another order over the same array is another set, with its own depset.
//! - Starlark -> Rust ([`depset_to_nested_set_shared`]): `DepsetGen::to_nested_set_cached`
//!   (same structure). The depset node keeps the set it converts to
//!   (`blaze_starlark::depset::NestedSetCache`), because Java's `Depset.getSet` returns the one
//!   wrapped `NestedSet` object every time and that identity reaches output
//!   (`ActionGraphDump`'s `KnownNestedSets` numbers sets by node identity); freezing moves the
//!   sets to the frozen copy, as Java's `Depset` is the same object before and after its
//!   `Mutability` is frozen.
//!
//! PORT: memory (decision D7, amended 2026-11-26; its point on the native-set memo is void by
//! root's ruling on review N-1b, 2026-12-12). A depset's set lives in the depset node, so it is
//! freed with the depset's heap; the heaps are owned by the values that hold the depsets
//! (`OwnedFrozenValue`s, and heaps that reference them). The memo of native sets holds its
//! depsets weakly (by their heaps), so it keeps nothing alive: an entry lives exactly as long
//! as its depset, which holds the set it wraps. The only heaps kept beyond their holders are
//! those of [`depset_value_in_command`], until the command ends.

use blaze_util::FastHashMap as HashMap;
use blaze_util::FastHashSet as HashSet;
use std::any::TypeId;
use std::hash::Hash;
use std::sync::{Arc, LazyLock, OnceLock};

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_collect::nestedset::{NestedSetChild, NestedSetChildren};
use blaze_collect::{NestedSet, Order};
use blaze_starlark::depset::{Depset, DepsetChild, DepsetChildren, FrozenDepset};
use parking_lot::Mutex;
use starlark::values::{
    FrozenHeap, FrozenHeapRef, FrozenValue, Heap, OwnedFrozenValue, Value, WeakFrozenHeapRef,
};

/// One memoized conversion: the depset made from a native set node, held weakly (by its heap).
struct MemoEntry {
    heap: WeakFrozenHeapRef,
    depset: FrozenValue,
}

impl MemoEntry {
    /// The depset, while its heap lives. A live heap keeps the depset, and the depset keeps the
    /// set it wraps (`FrozenDepset::new_frozen_wrapping`), so the key's node is still the node the
    /// depset was made from: its address is reused only after the set is freed, when the entry is
    /// dead.
    fn get(&self) -> Option<OwnedFrozenValue> {
        let heap = self.heap.upgrade()?;
        // SAFETY: `depset` was allocated on `heap`.
        Some(unsafe { OwnedFrozenValue::new(heap, self.depset) })
    }
}

/// The key of a [`NativeSetMemo`] entry.
///
/// PORT: no Java counterpart (memory, see the module comment).
///
/// One word: the kind and the order in the low bits, then the element type's index, then the
/// identity or the address (both below 2^48).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MemoKey(u64);

impl MemoKey {
    /// The depset of a set object, by the set's identity ([`NestedSet::identity`], a token never
    /// reused): what [`nested_set_to_depset`] returns.
    fn set(elem: u8, identity: u64) -> MemoKey {
        Self::new(identity, elem, 0)
    }

    /// The depset node of a children array ([`NestedSet::node_id`]) read in `order`: a node of
    /// the structure under a depset, never handed out by itself.
    fn array(elem: u8, node_id: usize, order: Order) -> MemoKey {
        Self::new(node_id as u64, elem, 4 | order.ordinal() as u64)
    }

    fn new(id: u64, elem: u8, low: u64) -> MemoKey {
        assert!(id >> 48 == 0, "an identity or a user-space address");
        MemoKey(id << 16 | u64::from(elem) << 8 | low)
    }
}

/// The index of the element type `E` in the keys of the memo.
///
/// PORT: no Java counterpart (memory).
fn elem_index<E: 'static>() -> u8 {
    static TYPES: [OnceLock<TypeId>; 256] = [const { OnceLock::new() }; 256];
    let elem = TypeId::of::<E>();
    let i = TYPES
        .iter()
        .position(|slot| *slot.get_or_init(|| elem) == elem)
        .expect("fewer than 256 element types");
    i as u8
}

/// The memo of [`nested_set_to_depset`] (PORT: memory, see the module comment): native set ->
/// the depset made from it, for as long as that depset lives. Java needs none: a `Depset` is
/// a view of its `NestedSet`, and `Depset.equals` is the set's identity
/// (Depset.java:554-560), so the identity lives exactly as long as the set.
struct NativeSetMemo {
    entries: HashMap<MemoKey, MemoEntry>,
    /// The size at which the dead entries are dropped next (twice the live ones at the last
    /// sweep), so the sweeps cost O(1) per insertion.
    prune_at: usize,
}

const MIN_PRUNE_AT: usize = 1024;

static NATIVE_SET_MEMO: LazyLock<Mutex<NativeSetMemo>> = LazyLock::new(|| {
    Mutex::new(NativeSetMemo {
        entries: HashMap::default(),
        prune_at: MIN_PRUNE_AT,
    })
});

impl NativeSetMemo {
    fn prune_if_due(&mut self) {
        if self.entries.len() < self.prune_at {
            return;
        }
        self.entries.retain(|_, entry| entry.heap.is_alive());
        self.prune_at = MIN_PRUNE_AT.max(2 * self.entries.len());
    }
}

/// The heaps of the depsets handed out by [`depset_value_in_command`], kept until the command
/// ends (`blaze_util::build_arena::end_command`).
#[derive(Default)]
struct InCommandDepsets(Mutex<HashSet<FrozenHeapRef>>);

impl blaze_util::build_arena::ArenaSlot for InCommandDepsets {
    const RELEASE_ORDER: blaze_util::build_arena::ReleaseOrder =
        blaze_util::build_arena::ReleaseOrder::Memo;
    const PER_COMMAND: bool = true;

    fn held_count(&self) -> usize {
        self.0.lock().len()
    }
}

/// `Depset.getSet`: the `NestedSet` of depset `v` (which must be the value `d` was unpacked
/// from), converting elements with `f`. See the module comment for the identity it keeps.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
pub fn depset_to_nested_set_shared<'v, E>(
    _v: Value<'v>,
    d: &Depset<'v>,
    f: &mut dyn FnMut(Value<'v>) -> starlark::Result<E>,
) -> starlark::Result<NestedSet<E>>
where
    E: Clone + Eq + Hash + Send + Sync + 'static,
{
    d.to_nested_set_cached(f)
}

/// Converts `set` to a frozen Starlark depset with the same node structure, converting elements
/// with `convert` (which allocates on the given frozen heap). `elem_type` is the Starlark type
/// name of the elements (Java `Depset.ElementType`, e.g. `File`, `string`).
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:180 Depset.of
pub fn nested_set_to_depset<E>(
    set: &NestedSet<E>,
    elem_type: &'static str,
    convert: &dyn Fn(&E, &FrozenHeap) -> FrozenValue,
) -> OwnedFrozenValue
where
    E: Clone + Eq + Hash + Send + Sync + 'static,
{
    let mut memo = NATIVE_SET_MEMO.lock();
    let root_key = MemoKey::set(elem_index::<E>(), set.identity());
    if let Some(depset) = memo.entries.get(&root_key).and_then(MemoEntry::get) {
        // Moved out to the caller, not dropped under the lock.
        return depset;
    }
    // Allocate all newly-converted nodes of this sub-DAG onto a single shared `FrozenHeap`
    // instead of creating a fresh `FrozenHeap` per recursive DAG node.
    let heap = FrozenHeap::new();
    let mut pending: Vec<(MemoKey, FrozenValue)> = Vec::new();
    // The references taken by `MemoEntry::get` for reused sub-nodes, dropped after the lock.
    let mut hits: Vec<OwnedFrozenValue> = Vec::new();
    let mut local: HashMap<MemoKey, FrozenValue> = HashMap::default();
    let root_fv = convert_node(
        set,
        true,
        elem_type,
        convert,
        &heap,
        &memo.entries,
        &mut local,
        &mut pending,
        &mut hits,
    );
    pending.push((root_key, root_fv));
    let heap_ref = heap.into_ref();
    let weak_heap = heap_ref.downgrade();
    for (k, fv) in pending {
        // `fv` was allocated on `heap`, which became `heap_ref`.
        memo.entries.insert(
            k,
            MemoEntry {
                heap: weak_heap.clone(),
                depset: fv,
            },
        );
    }
    memo.prune_if_due();
    // The lock is released before the references taken by `MemoEntry::get` are dropped: a
    // dropped reference can be the last of its heap, and a heap is never freed under the lock.
    drop(memo);
    drop(hits);
    // SAFETY: `root_fv` was allocated on `heap` (since `root_key` was not in `memo`).
    unsafe { OwnedFrozenValue::new(heap_ref, root_fv) }
}

/// The depset node of `set`; `root` is the set handed to [`nested_set_to_depset`] (its depset is
/// that set's, so it is not taken from another set over the same array).
#[allow(clippy::too_many_arguments)]
fn convert_node<E>(
    set: &NestedSet<E>,
    root: bool,
    elem_type: &'static str,
    convert: &dyn Fn(&E, &FrozenHeap) -> FrozenValue,
    heap: &FrozenHeap,
    memo: &HashMap<MemoKey, MemoEntry>,
    local: &mut HashMap<MemoKey, FrozenValue>,
    pending: &mut Vec<(MemoKey, FrozenValue)>,
    hits: &mut Vec<OwnedFrozenValue>,
) -> FrozenValue
where
    E: Clone + Eq + Hash + Send + Sync + 'static,
{
    let order: Order = set.get_order();
    let key = MemoKey::array(elem_index::<E>(), set.node_id(), order);
    if !root {
        if let Some(&fv) = local.get(&key) {
            return fv;
        }
        if let Some(depset) = memo.get(&key).and_then(MemoEntry::get) {
            heap.add_reference(depset.owner());
            // SAFETY: `depset`'s heap is now referenced by `heap`.
            let fv = unsafe { depset.unchecked_frozen_value() };
            // Not dropped here: the caller holds the table's lock.
            hits.push(depset);
            return fv;
        }
    }
    let (elem, children) = match set.children() {
        NestedSetChildren::Empty => (None, DepsetChildren::Empty),
        NestedSetChildren::Leaf(e) => (Some(elem_type), DepsetChildren::Leaf(convert(&e, heap))),
        NestedSetChildren::Array(entries) => {
            let mut out = Vec::with_capacity(entries.len());
            for entry in entries {
                match entry {
                    NestedSetChild::Leaf(e) => out.push(DepsetChild::Leaf(convert(&e, heap))),
                    NestedSetChild::Set(sub) => {
                        let sub_fv = convert_node(
                            &sub, false, elem_type, convert, heap, memo, local, pending, hits,
                        );
                        out.push(DepsetChild::Array(sub_fv));
                    }
                }
            }
            (Some(elem_type), DepsetChildren::from_array(out))
        }
    };
    // Java: this depset wraps `set`; `getSet` gives `set` back.
    let depset = FrozenDepset::new_frozen_wrapping(
        order,
        elem,
        set.get_approx_depth(),
        children,
        set.clone(),
    );
    let value: FrozenValue = heap.alloc(depset);
    local.insert(key, value);
    pending.push((key, value));
    value
}

/// `Depset.of(Artifact.class, set)`: a depset of `File`s, for a caller without a heap. As in
/// Java, it is a view of `set` (`blaze_starlark::depset::NativeElement`) and needs no memo.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:180 Depset.of
pub fn artifacts_to_depset(set: &NestedSet<Artifact>) -> OwnedFrozenValue {
    let heap = FrozenHeap::new();
    let depset = FrozenDepset::of_native_frozen(&heap, set);
    // SAFETY: allocated on this heap.
    unsafe { OwnedFrozenValue::new(heap.into_ref(), depset) }
}

/// [`artifacts_to_depset`] as a value of `heap`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:180 Depset.of
pub fn artifacts_depset_value<'v>(heap: Heap<'v>, set: &NestedSet<Artifact>) -> Value<'v> {
    Depset::of_native(heap, set)
}

/// `Depset.of(String.class, set)`: a depset of strings.
pub fn strings_to_depset(set: &NestedSet<String>) -> OwnedFrozenValue {
    nested_set_to_depset(set, "string", &|s: &String, heap: &FrozenHeap| {
        heap.alloc(s.as_str())
    })
}

/// A frozen depset as a value of `heap`: the heap records a reference to the depset's heap, so
/// a module frozen from it keeps the depset alive.
pub fn depset_value<'v>(heap: Heap<'v>, depset: &OwnedFrozenValue) -> Value<'v> {
    heap.access_owned_frozen_value(depset)
}

/// A depset made by [`nested_set_to_depset`] in this command, as a value for immediate reading
/// by Rust code (converting it back to a set, formatting it). Never store it in a heap: use
/// [`depset_value`] for a value handed to Starlark.
pub(crate) fn depset_value_in_command<'v>(depset: &OwnedFrozenValue) -> Value<'v> {
    blaze_util::build_arena::slot::<InCommandDepsets>()
        .0
        .lock()
        .insert(depset.owner().clone());
    // SAFETY: `InCommandDepsets` keeps the depset's heap until the end of the command
    // (`end_command`); the caller reads the value before then and does not store it in a heap.
    unsafe { depset.unchecked_frozen_value() }.to_value()
}

/// `Depset.cast(x, Artifact.class, what)`: the depset's NestedSet of artifacts, with Java's
/// error text.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:262 Depset.cast
pub fn depset_to_artifacts(v: Value, what: &str) -> starlark::Result<NestedSet<Artifact>> {
    depset_cast(v, what, "File", &mut |x: Value| artifact_from_value(x))
}

/// `Depset.cast(x, String.class, what)`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:262 Depset.cast
pub fn depset_to_strings(v: Value, what: &str) -> starlark::Result<NestedSet<String>> {
    depset_cast(v, what, "string", &mut |x: Value| {
        x.unpack_str().map(str::to_owned)
    })
}

// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:262 Depset.cast
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
fn depset_cast<'v, E: Clone + Eq + Hash + Send + Sync + 'static>(
    v: Value<'v>,
    what: &str,
    class_type: &str,
    convert: &mut dyn FnMut(Value<'v>) -> Option<E>,
) -> starlark::Result<NestedSet<E>> {
    let err = |m: String| starlark::Error::new_other(anyhow::anyhow!("{m}"));
    let Some(d) = Depset::from_value(v) else {
        return Err(err(format!(
            "for {what}, got {}, want a depset of {class_type}",
            v.get_type()
        )));
    };
    if !d.is_empty() && d.element_type() != class_type {
        return Err(err(format!(
            "for '{what}', got a depset of '{}', expected a depset of '{class_type}'",
            d.element_type()
        )));
    }
    depset_to_nested_set_shared(v, d, &mut |x: Value<'v>| {
        convert(x).ok_or_else(|| {
            err(format!(
                "for '{what}', got a depset of '{}', expected a depset of '{class_type}'",
                x.get_type()
            ))
        })
    })
}

/// Keeps `Arc` in scope for callers that store converted depsets with providers.
pub type SharedDepset = Arc<OwnedFrozenValue>;

#[cfg(test)]
mod tests {
    use super::*;
    use blaze_collect::NestedSetBuilder;

    #[test]
    fn memoized_by_node_identity() {
        let set = NestedSetBuilder::create(Order::STABLE_ORDER, ["a".to_owned(), "b".to_owned()]);
        let d1 = strings_to_depset(&set);
        let d2 = strings_to_depset(&set.clone());
        assert!(d1.value().ptr_eq(d2.value()));
    }

    #[test]
    fn converted_native_set_converts_back_to_itself() {
        // Java: Depset.of(String.class, set).getSet(String.class) == set.
        let set = NestedSetBuilder::create(Order::STABLE_ORDER, ["p".to_owned(), "q".to_owned()]);
        let d = strings_to_depset(&set);
        let back = depset_to_strings(d.value(), "x").unwrap();
        assert_eq!(back.node_id(), set.node_id());
        let again = depset_to_strings(d.value(), "x").unwrap();
        assert_eq!(again.node_id(), set.node_id());
    }

    /// A frozen depset `["z", ["x", "y"]]` that no conversion has seen (like a provider field of
    /// a dependency that made no action from it).
    fn unconverted_frozen_depset() -> OwnedFrozenValue {
        let heap = FrozenHeap::new();
        let lower: FrozenValue = heap.alloc(FrozenDepset::new_frozen(
            Order::STABLE_ORDER,
            Some("string"),
            2,
            DepsetChildren::from_array(vec![
                DepsetChild::Leaf(heap.alloc("x")),
                DepsetChild::Leaf(heap.alloc("y")),
            ]),
        ));
        let upper: FrozenValue = heap.alloc(FrozenDepset::new_frozen(
            Order::STABLE_ORDER,
            Some("string"),
            3,
            DepsetChildren::from_array(vec![
                DepsetChild::Leaf(heap.alloc("z")),
                DepsetChild::Array(lower),
            ]),
        ));
        let heap_ref = heap.into_ref();
        // SAFETY: `upper` was allocated on `heap_ref`.
        unsafe { OwnedFrozenValue::new(heap_ref, upper) }
    }

    #[test]
    fn depset_converted_before_freezing_keeps_its_set_when_frozen() {
        // Java: a Depset and the NestedSet it wraps are the same objects before and after the
        // rule implementation's Mutability is frozen: Depset.getSet() of a provider's depset is
        // the set the target's own actions got from it (the oracle's aquery gives both one
        // depSetOfFiles id, e.g. brotli //:brotlicommon's headers).
        let native =
            NestedSetBuilder::create(Order::STABLE_ORDER, ["n1".to_owned(), "n2".to_owned()]);
        let native_depset = strings_to_depset(&native);
        let dep_depset = unconverted_frozen_depset();
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let (inner, outer) = {
                let mut eval = starlark::eval::Evaluator::new(&module);
                let inner = Depset::from_direct_and_transitive(
                    Order::STABLE_ORDER,
                    &[heap.alloc("a"), heap.alloc("b")],
                    &[],
                    true,
                    &mut eval,
                )
                .unwrap();
                let outer = Depset::from_direct_and_transitive(
                    Order::STABLE_ORDER,
                    &[heap.alloc("c")],
                    &[
                        depset_value(heap, &dep_depset),
                        inner,
                        depset_value(heap, &native_depset),
                    ],
                    true,
                    &mut eval,
                )
                .unwrap();
                (inner, outer)
            };
            module.set("inner", inner);
            module.set("outer", outer);

            let before = depset_to_strings(outer, "x").unwrap();
            let before_inner = depset_to_strings(inner, "x").unwrap();
            let before_dep = depset_to_strings(dep_depset.value(), "x").unwrap();
            // The members keep their sets (arrays).
            let NestedSetChildren::Array(children) = before.children() else {
                panic!("outer has four children");
            };
            let member_ids: Vec<usize> = children
                .iter()
                .filter_map(|child| match child {
                    NestedSetChild::Set(set) => Some(set.node_id()),
                    NestedSetChild::Leaf(_) => None,
                })
                .collect();
            assert_eq!(
                member_ids,
                [
                    before_dep.node_id(),
                    before_inner.node_id(),
                    native.node_id()
                ]
            );

            let frozen = module.freeze().unwrap();
            let frozen_outer = frozen.get("outer").unwrap();
            let frozen_inner = frozen.get("inner").unwrap();
            assert!(!frozen_outer.value().ptr_eq(outer));
            let after = depset_to_strings(frozen_outer.value(), "x").unwrap();
            assert_eq!(after.node_id(), before.node_id());
            let after_inner = depset_to_strings(frozen_inner.value(), "x").unwrap();
            assert_eq!(after_inner.node_id(), before_inner.node_id());
            // The frozen module owns the heaps of the depsets it took from elsewhere.
            drop(native_depset);
            drop(dep_depset);
            let again = depset_to_strings(frozen_outer.value(), "x").unwrap();
            assert_eq!(again.node_id(), before.node_id());
        });
    }

    #[test]
    fn unfrozen_depset_converts_to_one_set() {
        // Java: Depset.getSet returns the wrapped NestedSet every time.
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let mut eval = starlark::eval::Evaluator::new(&module);
            let depset = Depset::from_direct_and_transitive(
                Order::STABLE_ORDER,
                &[heap.alloc("a"), heap.alloc("b")],
                &[],
                true,
                &mut eval,
            )
            .unwrap();
            let first = depset_to_strings(depset, "x").unwrap();
            let second = depset_to_strings(depset, "x").unwrap();
            assert_eq!(first.node_id(), second.node_id());
        });
    }

    #[test]
    fn to_list_order_preserved() {
        let inner = NestedSetBuilder::create(Order::STABLE_ORDER, ["x".to_owned(), "y".to_owned()]);
        let mut b = NestedSetBuilder::new_builder(Order::STABLE_ORDER);
        b.add("z".to_owned());
        b.add_transitive(&inner);
        let set = b.build();
        let d = strings_to_depset(&set);
        let depset = Depset::from_value(d.value()).unwrap();
        let list: Vec<String> = depset
            .map_elements(|v| v.unpack_str().unwrap().to_owned())
            .unwrap();
        let expected: Vec<String> = set.to_list().iter().cloned().collect();
        assert_eq!(list, expected);
    }

    /// Two frozen depsets `["z", ["x", "y"]]` of one heap: the outer one and its inner one.
    fn frozen_depset_and_its_child() -> (OwnedFrozenValue, OwnedFrozenValue) {
        let heap = FrozenHeap::new();
        let lower: FrozenValue = heap.alloc(FrozenDepset::new_frozen(
            Order::STABLE_ORDER,
            Some("string"),
            2,
            DepsetChildren::from_array(vec![
                DepsetChild::Leaf(heap.alloc("x")),
                DepsetChild::Leaf(heap.alloc("y")),
            ]),
        ));
        let upper: FrozenValue = heap.alloc(FrozenDepset::new_frozen(
            Order::STABLE_ORDER,
            Some("string"),
            3,
            DepsetChildren::from_array(vec![
                DepsetChild::Leaf(heap.alloc("z")),
                DepsetChild::Array(lower),
            ]),
        ));
        let heap_ref = heap.into_ref();
        // SAFETY: `upper` and `lower` were allocated on `heap_ref`.
        unsafe {
            (
                OwnedFrozenValue::new(heap_ref.clone(), upper),
                OwnedFrozenValue::new(heap_ref, lower),
            )
        }
    }

    /// The memo path of `Args` (blaze_actions args.rs:792: `to_nested_set_with_memo` into a
    /// `DepsetMemo<ArgValue>`, with `ArgValue::from_frozen_value`): one frozen depset converted in
    /// two commands, the memo released between (`build_arena::end_command` drops the per-command
    /// `ArgDepsetMemo`; it comes back empty, as the new memo here), gives sets that are equal and
    /// hash equal, also for a transitive child that the first command took from the memo. Two
    /// depsets of equal content give sets that are not equal. Java: a `Depset` wraps one
    /// `NestedSet` object, which lives as long as the depset (Depset.java:207 getSet).
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
    #[test]
    fn args_memo_conversion_in_two_commands_is_one_identity() {
        use blaze_actions::analysis::starlark::starlark_custom_command_line::ArgValue;
        use blaze_starlark::depset::DepsetMemo;
        use std::hash::{DefaultHasher, Hasher};

        fn convert(memo: &mut DepsetMemo<ArgValue>, v: &OwnedFrozenValue) -> NestedSet<ArgValue> {
            Depset::from_value(v.value())
                .unwrap()
                .to_nested_set_with_memo(v.owner(), memo, &mut |e| {
                    Ok(ArgValue::from_frozen_value(v, e))
                })
                .unwrap()
        }
        fn hash_of(set: &NestedSet<ArgValue>) -> u64 {
            let mut h = DefaultHasher::new();
            set.hash(&mut h);
            h.finish()
        }

        let (upper, lower) = frozen_depset_and_its_child();
        // Command 1: the outer depset, then the inner one, which the memo holds by then.
        let mut memo: DepsetMemo<ArgValue> = DepsetMemo::default();
        let upper_1 = convert(&mut memo, &upper);
        let lower_1 = convert(&mut memo, &lower);
        drop(memo);
        // Command 2: a new memo; the inner depset first this time.
        let mut memo: DepsetMemo<ArgValue> = DepsetMemo::default();
        let lower_2 = convert(&mut memo, &lower);
        let upper_2 = convert(&mut memo, &upper);
        drop(memo);
        assert!(
            upper_1 == upper_2,
            "the outer depset's set differs between commands"
        );
        assert_eq!(hash_of(&upper_1), hash_of(&upper_2));
        assert!(
            lower_1 == lower_2,
            "the inner depset's set differs between commands"
        );
        assert_eq!(hash_of(&lower_1), hash_of(&lower_2));

        // Two depsets of equal content are two sets.
        let (other_upper, other_lower) = frozen_depset_and_its_child();
        let mut memo: DepsetMemo<ArgValue> = DepsetMemo::default();
        let other_upper_1 = convert(&mut memo, &other_upper);
        let other_lower_1 = convert(&mut memo, &other_lower);
        assert!(other_upper_1 != upper_1);
        assert!(other_lower_1 != lower_1);
        assert_eq!(other_upper_1.to_list().len(), upper_1.to_list().len());
    }
}
