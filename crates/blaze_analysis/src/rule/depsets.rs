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
//!   made from (its `getSet` gives the set back). Nodes are memoized by node identity for the
//!   rest of the command (`blaze_util::build_arena::end_command`), so converting a set twice in one command yields the
//!   same depset value and shared sub-DAGs stay shared.
//! - Starlark -> Rust ([`depset_to_nested_set_shared`]): `DepsetGen::to_nested_set_cached`
//!   (same structure). The depset node keeps the set it converts to
//!   (`blaze_starlark::depset::NestedSetCache`), because Java's `Depset.getSet` returns the one
//!   wrapped `NestedSet` object every time and that identity reaches output
//!   (`ActionGraphDump`'s `KnownNestedSets` numbers sets by node identity); freezing moves the
//!   sets to the frozen copy, as Java's `Depset` is the same object before and after its
//!   `Mutability` is frozen.
//!
//! PORT: memory (decision D7, amended 2026-11-26). A depset's set lives in the depset node, so it
//! is freed with the depset's heap; the heaps are owned by the values that hold the depsets
//! (`OwnedFrozenValue`s, and heaps that reference them). Nothing here keeps a heap beyond its
//! holders except the memo of native sets, a per-command slot of the build arena.

use std::any::TypeId;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::{StarlarkFile, artifact_from_value};
use blaze_collect::nestedset::{NestedSetChild, NestedSetChildren};
use blaze_collect::{NestedSet, Order};
use blaze_starlark::depset::{Depset, DepsetChild, DepsetChildren, FrozenDepset};
use parking_lot::Mutex;
use starlark::values::{FrozenHeap, FrozenValue, Heap, OwnedFrozenValue, Value};

/// One memoized conversion: the source node (kept alive so its identity is not reused) and the
/// frozen depset (which owns its heap).
struct MemoEntry {
    _keep_alive: Box<dyn std::any::Any + Send + Sync>,
    depset: OwnedFrozenValue,
}

/// The memo of [`nested_set_to_depset`] (PORT: memory, see the module comment): native set node
/// -> the depset made from it, for the rest of the command.
#[derive(Default)]
struct NativeSetMemo(Mutex<HashMap<(TypeId, usize), MemoEntry>>);

impl blaze_util::build_arena::ArenaSlot for NativeSetMemo {
    const RELEASE_ORDER: blaze_util::build_arena::ReleaseOrder =
        blaze_util::build_arena::ReleaseOrder::Memo;
    const PER_COMMAND: bool = true;

    fn held_count(&self) -> usize {
        self.0.lock().len()
    }
}

fn native_set_memo() -> Arc<NativeSetMemo> {
    blaze_util::build_arena::slot::<NativeSetMemo>()
}

/// Drops all memoized `NestedSet -> Depset` entries for the current command (e.g. once analysis
/// finishes and before conflict checking allocates its action graph).
pub fn clear_native_set_memo() {
    let memo = native_set_memo();
    let mut map = memo.0.lock();
    map.clear();
    map.shrink_to_fit();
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
    let memo = native_set_memo();
    let mut memo = memo.0.lock();
    let root_key = (TypeId::of::<E>(), set.node_id());
    if let Some(entry) = memo.get(&root_key) {
        return entry.depset.clone();
    }
    // Allocate all newly-converted nodes of this sub-DAG onto a single shared `FrozenHeap`
    // instead of creating a fresh `FrozenHeap` per recursive DAG node.
    let heap = FrozenHeap::new();
    let mut pending: Vec<((TypeId, usize), NestedSet<E>, FrozenValue)> = Vec::new();
    let mut local: HashMap<(TypeId, usize), FrozenValue> = HashMap::new();
    let root_fv = convert_node(
        set,
        elem_type,
        convert,
        &heap,
        &memo,
        &mut local,
        &mut pending,
    );
    let heap_ref = heap.into_ref();
    for (k, s, fv) in pending {
        // SAFETY: `fv` was allocated on `heap`, which became `heap_ref`.
        let owned = unsafe { OwnedFrozenValue::new(heap_ref.clone(), fv) };
        memo.insert(
            k,
            MemoEntry {
                _keep_alive: Box::new(s),
                depset: owned,
            },
        );
    }
    // SAFETY: `root_fv` was allocated on `heap` (since `root_key` was not in `memo`).
    unsafe { OwnedFrozenValue::new(heap_ref, root_fv) }
}

fn convert_node<E>(
    set: &NestedSet<E>,
    elem_type: &'static str,
    convert: &dyn Fn(&E, &FrozenHeap) -> FrozenValue,
    heap: &FrozenHeap,
    memo: &HashMap<(TypeId, usize), MemoEntry>,
    local: &mut HashMap<(TypeId, usize), FrozenValue>,
    pending: &mut Vec<((TypeId, usize), NestedSet<E>, FrozenValue)>,
) -> FrozenValue
where
    E: Clone + Eq + Hash + Send + Sync + 'static,
{
    let key = (TypeId::of::<E>(), set.node_id());
    if let Some(&fv) = local.get(&key) {
        return fv;
    }
    if let Some(entry) = memo.get(&key) {
        heap.add_reference(entry.depset.owner());
        // SAFETY: `entry.depset`'s heap is now referenced by `heap`.
        return unsafe { entry.depset.unchecked_frozen_value() };
    }
    let order: Order = set.get_order();
    let (elem, children) = match set.children() {
        NestedSetChildren::Empty => (None, DepsetChildren::Empty),
        NestedSetChildren::Leaf(e) => (Some(elem_type), DepsetChildren::Leaf(convert(&e, heap))),
        NestedSetChildren::Array(entries) => {
            let mut out = Vec::with_capacity(entries.len());
            for entry in entries {
                match entry {
                    NestedSetChild::Leaf(e) => out.push(DepsetChild::Leaf(convert(&e, heap))),
                    NestedSetChild::Set(sub) => {
                        let sub_fv =
                            convert_node(&sub, elem_type, convert, heap, memo, local, pending);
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
    pending.push((key, set.clone(), value));
    value
}

/// `Depset.of(Artifact.class, set)`: a depset of `File`s.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:180 Depset.of
pub fn artifacts_to_depset(set: &NestedSet<Artifact>) -> OwnedFrozenValue {
    nested_set_to_depset(set, "File", &|a: &Artifact, heap: &FrozenHeap| {
        heap.alloc(StarlarkFile::new(a.clone()))
    })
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
    // SAFETY: the depset comes from the native-set memo, which keeps its heap until the end of
    // the command (`end_command`); the caller reads the value before then and does not store it
    // in a heap.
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
            .to_list()
            .unwrap()
            .into_iter()
            .map(|v| v.unpack_str().unwrap().to_owned())
            .collect();
        let expected: Vec<String> = set.to_list().iter().cloned().collect();
        assert_eq!(list, expected);
    }
}
