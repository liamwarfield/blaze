//! A port of `java.util.HashMap`'s iteration order (JDK 25, the JDK embedded in Bazel 9.3.2),
//! including tree bins.
//!
//! [`JavaHashTable`] is the generic model: `putVal`, `resize` (with `TreeNode.split`),
//! `treeifyBin`, `TreeNode.treeify` / `untreeify` / `putTreeVal` / `find` / `moveRootToFront`
//! and the red-black insertion (`balanceInsertion`, `rotateLeft`, `rotateRight`). What decides
//! the iteration order is the `next` chain of each bin: a list bin keeps insertion order; a tree
//! bin keeps the order it was treeified in with the root moved to the front, links a new node
//! right after its tree parent (`putTreeVal`), and `split` keeps the order on a resize.
//!
//! The tree's shape depends on how two keys with equal hashes compare: `compareComparables`
//! when the key's class is `Comparable` to itself ([`JavaHashKey::compare_comparable`]), else
//! `tieBreakOrder` (class names, then `System.identityHashCode`). An identity hash code is drawn
//! per JVM run; Blaze uses an address-derived stand-in fixed when the node is inserted (root's
//! ruling, 2026-12-04: any consistent value gives an order a real Bazel run could produce). A key
//! whose hash code is itself an identity hash ([`JavaHashTable::count_unplaced_put`]) gets such
//! a stand-in too.
//!
//! [`JavaHashMap`] is `HashMap<String, String>` over it, shared by the two ports of
//! `PlatformUtils.getPlatformProto` (`blaze_remote::platform_utils` and `blaze_exec`'s execution
//! log).
// Java (JDK 25.0.2): java/util/HashMap.java:139 HashMap

use std::cmp::Ordering;

/// A key of a Java `HashMap`, as far as the map's layout goes.
pub trait JavaHashKey: Eq {
    /// Java `hashCode()`.
    fn java_hash_code(&self) -> i32;

    /// `compareComparables(comparableClassFor(this), this, other)` when `comparableClassFor(this)`
    /// is not null: `Some(this.compareTo(other))` if `other` has the same class, `Some(Equal)` if
    /// it does not (Java returns 0). `None` when this key's class is not `Comparable` to itself
    /// (`comparableClassFor` returns null).
    fn compare_comparable(&self, other: &Self) -> Option<Ordering>;

    /// `getClass().getName()` (the first criterion of `tieBreakOrder`).
    fn java_class_name(&self) -> &str;
}

/// One node of the table (Java `Node` / `TreeNode`).
#[derive(Debug, Clone)]
struct Node<K, V> {
    /// The spread hash (`HashMap.hash`), compared as a signed `int` in the tree.
    hash: i32,
    /// The key and value; `None` for a key of unknown hash code
    /// ([`JavaHashTable::count_unplaced_put`]), which takes part in the layout but is not
    /// iterated.
    key: Option<K>,
    value: Option<V>,
    /// The stand-in for `System.identityHashCode(key)`, fixed when the node is inserted.
    identity: i32,
    next: Option<usize>,
    // TreeNode fields (meaningful while the node's bin is a tree bin).
    parent: Option<usize>,
    left: Option<usize>,
    right: Option<usize>,
    prev: Option<usize>,
    red: bool,
}

/// A Java `HashMap<K, V>`'s table, for its iteration order (no removals).
#[derive(Debug, Clone)]
pub struct JavaHashTable<K, V> {
    nodes: Vec<Node<K, V>>,
    /// `table`: the first node of each bin; empty until allocated.
    table: Vec<Option<usize>>,
    /// Whether each bin is a tree bin (Java: the first node is a `TreeNode`).
    tree: Vec<bool>,
    size: usize,
    /// `threshold` (before allocation: the initial capacity, or 0 for the default).
    threshold: usize,
}

/// `HashMap.DEFAULT_INITIAL_CAPACITY`.
const DEFAULT_INITIAL_CAPACITY: usize = 16;
/// `HashMap.TREEIFY_THRESHOLD`.
const TREEIFY_THRESHOLD: usize = 8;
/// `HashMap.UNTREEIFY_THRESHOLD`.
const UNTREEIFY_THRESHOLD: usize = 6;
/// `HashMap.MIN_TREEIFY_CAPACITY`.
const MIN_TREEIFY_CAPACITY: usize = 64;
/// `HashMap.MAXIMUM_CAPACITY` (HashMap.java:245).
const MAXIMUM_CAPACITY: usize = 1 << 30;
/// The threshold of a table that no longer grows: Java's `Integer.MAX_VALUE`.
const NO_MORE_RESIZE: usize = i32::MAX as usize;

/// `HashMap.hash(key)`: `h ^ (h >>> 16)`.
// Java (JDK 25.0.2): java/util/HashMap.java:336 HashMap.hash
pub fn spread_hash(hash_code: i32) -> i32 {
    hash_code ^ ((hash_code as u32) >> 16) as i32
}

/// `HashMap.tableSizeFor(cap)`.
// Java (JDK 25.0.2): java/util/HashMap.java:377 HashMap.tableSizeFor
pub fn table_size_for(cap: usize) -> usize {
    if cap > MAXIMUM_CAPACITY {
        MAXIMUM_CAPACITY
    } else {
        cap.max(1).next_power_of_two()
    }
}

/// Whether two keys are equal; a key of unknown hash code equals no key.
fn key_eq<K: JavaHashKey>(a: Option<&K>, b: Option<&K>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a == b)
}

/// `compareComparables(comparableClassFor(a), a, b)`, `None` when `a`'s class is not
/// `Comparable` to itself. A key of unknown hash code (and class) is not `Comparable`; against
/// one, a `Comparable` key compares as 0 (Java: the other object's class differs), which its
/// callers treat as `None`.
fn cmp_comparable<K: JavaHashKey>(a: Option<&K>, b: Option<&K>) -> Option<Ordering> {
    match (a, b) {
        (Some(a), Some(b)) => a.compare_comparable(b),
        _ => None,
    }
}

/// `TreeNode.tieBreakOrder(a, b)`: class names, then the identity hash codes (`<=` is -1).
///
/// PORT: java-hash-order. `System.identityHashCode` is the stand-in fixed at insertion
/// ([`JavaHashTable::fresh_identity`]; root's ruling, 2026-12-04: Bazel draws identity hashes
/// per JVM run, and any consistent value gives an order a real Bazel run could produce). A key
/// of unknown class (unknown hash code) has no class name to compare: identity decides.
// Java (JDK 25.0.2): java/util/HashMap.java:2059 HashMap.TreeNode.tieBreakOrder
fn tie_break_order<K: JavaHashKey>(
    a: Option<&K>,
    a_identity: i32,
    b: Option<&K>,
    b_identity: i32,
) -> i32 {
    let d = match (a, b) {
        // PORT: deviation: Rust orders the names by code point, Java's String.compareTo by UTF-16
        // unit; the two differ between a character above U+FFFF and one in U+E000..U+FFFF.
        (Some(a), Some(b)) => a.java_class_name().cmp(b.java_class_name()),
        _ => Ordering::Equal,
    };
    match d {
        Ordering::Less => -1,
        Ordering::Greater => 1,
        Ordering::Equal => {
            if a_identity <= b_identity {
                -1
            } else {
                1
            }
        }
    }
}

impl<K: JavaHashKey, V> Default for JavaHashTable<K, V> {
    fn default() -> Self {
        JavaHashTable::new()
    }
}

impl<K: JavaHashKey, V> JavaHashTable<K, V> {
    /// `new HashMap<>()`.
    // Java (JDK 25.0.2): java/util/HashMap.java:477 HashMap.<init>()
    pub fn new() -> Self {
        JavaHashTable {
            nodes: Vec::new(),
            table: Vec::new(),
            tree: Vec::new(),
            size: 0,
            threshold: 0,
        }
    }

    /// `new HashMap<>(initialCapacity)` (load factor 0.75).
    // Java (JDK 25.0.2): java/util/HashMap.java:469 HashMap.<init>(int)
    pub fn with_initial_capacity(initial_capacity: usize) -> Self {
        let mut table = JavaHashTable::new();
        // HashMap.java:449-450: a capacity above the maximum is lowered to it.
        table.threshold = table_size_for(initial_capacity.min(MAXIMUM_CAPACITY));
        table
    }

    /// `size()`.
    pub fn len(&self) -> usize {
        self.size
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// The table's length (0 before allocation).
    pub fn capacity(&self) -> usize {
        self.table.len()
    }

    /// `putMapEntries` pre-sizing for `putAll(m)` / `new HashMap<>(m)` with `s` entries.
    // The pre-size part of java/util/HashMap.java:503 putMapEntries (JDK 25.0.2).
    pub fn presize_for_put_all(&mut self, s: usize) {
        if s == 0 {
            return;
        }
        if self.table.is_empty() {
            // the capacity the entries need (s / 0.75, rounded up), at most the maximum capacity
            let dt = (s as f64 / 0.75).ceil();
            let t = if dt < MAXIMUM_CAPACITY as f64 {
                dt as usize
            } else {
                MAXIMUM_CAPACITY
            };
            if t > self.threshold {
                self.threshold = table_size_for(t);
            }
        } else {
            while s > self.threshold && self.table.len() < MAXIMUM_CAPACITY {
                self.resize();
            }
        }
    }

    /// `put(key, value)`: the previous value of an existing mapping (which keeps its place).
    // Java (JDK 25.0.2): java/util/HashMap.java:618 HashMap.put
    pub fn put(&mut self, key: K, value: V) -> Option<V> {
        let hash = spread_hash(key.java_hash_code());
        self.put_val(hash, Some(key), Some(value))
    }

    // Java (JDK 25.0.2): java/util/HashMap.java:632 HashMap.putVal
    fn put_val(&mut self, hash: i32, key: Option<K>, value: Option<V>) -> Option<V> {
        if self.table.is_empty() {
            self.resize();
        }
        let n = self.table.len();
        let i = (hash as u32 as usize) & (n - 1);
        let Some(p) = self.table[i] else {
            let identity = self.fresh_identity();
            let x = self.new_node(hash, key, value, None, identity);
            self.table[i] = Some(x);
            return self.after_insert();
        };
        if self.nodes[p].hash == hash && key_eq(self.nodes[p].key.as_ref(), key.as_ref()) {
            return std::mem::replace(&mut self.nodes[p].value, value);
        }
        if self.tree[i] {
            return match self.put_tree_val(i, hash, key, value) {
                Ok(()) => self.after_insert(),
                Err((existing, value)) => std::mem::replace(&mut self.nodes[existing].value, value),
            };
        }
        let mut p = p;
        let mut bin_count = 0;
        loop {
            match self.nodes[p].next {
                None => {
                    let identity = self.fresh_identity();
                    let x = self.new_node(hash, key, value, None, identity);
                    self.nodes[p].next = Some(x);
                    // the bin's first node is not counted
                    if bin_count >= TREEIFY_THRESHOLD - 1 {
                        self.treeify_bin(hash);
                    }
                    return self.after_insert();
                }
                Some(e) => {
                    if self.nodes[e].hash == hash
                        && key_eq(self.nodes[e].key.as_ref(), key.as_ref())
                    {
                        return std::mem::replace(&mut self.nodes[e].value, value);
                    }
                    p = e;
                    bin_count += 1;
                }
            }
        }
    }

    /// `computeIfAbsent(key, k -> value)` with a function that returns a non-null `value`:
    /// whether the key was absent (and is now mapped to `value`). Unlike `put`, a new key of a
    /// list bin goes to the head of the bin, the table resizes before the insertion
    /// (`size > threshold`), not after.
    // Java (JDK 25.0.2): java/util/HashMap.java:1196 HashMap.computeIfAbsent
    pub fn compute_if_absent(&mut self, key: K, value: V) -> bool {
        let hash = spread_hash(key.java_hash_code());
        let (key, value) = (Some(key), Some(value));
        if self.size > self.threshold || self.table.is_empty() {
            self.resize();
        }
        let n = self.table.len();
        let i = (hash as u32 as usize) & (n - 1);
        let first = self.table[i];
        let mut bin_count = 0;
        if let Some(first) = first {
            let old = if self.tree[i] {
                self.find(first, hash, key.as_ref())
            } else {
                let mut e = Some(first);
                let mut found = None;
                while let Some(x) = e {
                    if self.nodes[x].hash == hash
                        && key_eq(self.nodes[x].key.as_ref(), key.as_ref())
                    {
                        found = Some(x);
                        break;
                    }
                    bin_count += 1;
                    e = self.nodes[x].next;
                }
                found
            };
            // The value of an existing mapping is never null here.
            if old.is_some() {
                return false;
            }
        }
        if first.is_some() && self.tree[i] {
            if self.put_tree_val(i, hash, key, value).is_err() {
                unreachable!("getTreeNode found no node for the key");
            }
        } else {
            let identity = self.fresh_identity();
            let x = self.new_node(hash, key, value, first, identity);
            self.table[i] = Some(x);
            if bin_count >= TREEIFY_THRESHOLD - 1 {
                self.treeify_bin(hash);
            }
        }
        self.size += 1;
        true
    }

    /// `++size > threshold` → `resize()`.
    fn after_insert(&mut self) -> Option<V> {
        self.size += 1;
        if self.size > self.threshold {
            self.resize();
        }
        None
    }

    fn new_node(
        &mut self,
        hash: i32,
        key: Option<K>,
        value: Option<V>,
        next: Option<usize>,
        identity: i32,
    ) -> usize {
        self.nodes.push(Node {
            hash,
            key,
            value,
            identity,
            next,
            parent: None,
            left: None,
            right: None,
            prev: None,
            red: false,
        });
        self.nodes.len() - 1
    }

    /// `remove(key)`: whether a mapping was removed. A tree bin is unlinked and rebalanced as
    /// Java does (`removeTreeNode` with `movable`), which may untreeify it or move a new root to
    /// the front of its `next` chain.
    // Java (JDK 25.0.2): java/util/HashMap.java:820 HashMap.removeNode
    pub fn remove(&mut self, key: &K) -> bool {
        if self.table.is_empty() {
            return false;
        }
        let hash = spread_hash(key.java_hash_code());
        let n = self.table.len();
        let index = (hash as u32 as usize) & (n - 1);
        let Some(p) = self.table[index] else {
            return false;
        };
        let node = if self.nodes[p].hash == hash && self.nodes[p].key.as_ref() == Some(key) {
            Some((p, None))
        } else if self.nodes[p].next.is_some() {
            if self.tree[index] {
                // getTreeNode: find from the root.
                let root = self.root_of(p);
                self.find(root, hash, Some(key)).map(|n| (n, None))
            } else {
                let mut prev = p;
                let mut found = None;
                let mut cur = self.nodes[p].next;
                while let Some(e) = cur {
                    if self.nodes[e].hash == hash && self.nodes[e].key.as_ref() == Some(key) {
                        found = Some((e, Some(prev)));
                        break;
                    }
                    prev = e;
                    cur = self.nodes[e].next;
                }
                found
            }
        } else {
            None
        };
        let Some((node, list_prev)) = node else {
            return false;
        };
        if self.tree[index] {
            self.remove_tree_node(node, index);
        } else if node == p {
            self.table[index] = self.nodes[node].next;
        } else {
            self.nodes[list_prev.expect("a predecessor")].next = self.nodes[node].next;
        }
        self.size -= 1;
        true
    }

    /// `TreeNode.removeTreeNode(map, tab, movable = true)` of node `p` in bin `index`.
    // Java (JDK 25.0.2): java/util/HashMap.java:2190 HashMap.TreeNode.removeTreeNode
    fn remove_tree_node(&mut self, p: usize, index: usize) {
        let mut first = self.table[index].expect("a tree bin");
        let mut root = first;
        let succ = self.nodes[p].next;
        let pred = self.nodes[p].prev;
        match pred {
            None => {
                self.table[index] = succ;
                match succ {
                    Some(s) => first = s,
                    None => return,
                }
            }
            Some(pred) => self.nodes[pred].next = succ,
        }
        if let Some(succ) = succ {
            self.nodes[succ].prev = pred;
        }
        if self.nodes[root].parent.is_some() {
            root = self.root_of(root);
        }
        let too_small = self.nodes[root].right.is_none()
            || match self.nodes[root].left {
                None => true,
                Some(rl) => self.nodes[rl].left.is_none(),
            };
        if too_small {
            // untreeify: plain nodes along the same chain.
            self.table[index] = Some(first);
            self.tree[index] = false;
            return;
        }
        let pl = self.nodes[p].left;
        let pr = self.nodes[p].right;
        let replacement;
        if let (Some(pl), Some(pr)) = (pl, pr) {
            let mut s = pr;
            while let Some(sl) = self.nodes[s].left {
                // leftmost node of the right subtree
                s = sl;
            }
            // exchange the two nodes' red flags
            let c = self.nodes[s].red;
            self.nodes[s].red = self.nodes[p].red;
            self.nodes[p].red = c;
            let sr = self.nodes[s].right;
            let pp = self.nodes[p].parent;
            if s == pr {
                // s is p's right child: swap the two in place
                self.nodes[p].parent = Some(s);
                self.nodes[s].right = Some(p);
            } else {
                let sp = self.nodes[s].parent;
                self.nodes[p].parent = sp;
                if let Some(sp) = sp {
                    if self.nodes[sp].left == Some(s) {
                        self.nodes[sp].left = Some(p);
                    } else {
                        self.nodes[sp].right = Some(p);
                    }
                }
                self.nodes[s].right = Some(pr);
                self.nodes[pr].parent = Some(s);
            }
            self.nodes[p].left = None;
            self.nodes[p].right = sr;
            if let Some(sr) = sr {
                self.nodes[sr].parent = Some(p);
            }
            self.nodes[s].left = Some(pl);
            self.nodes[pl].parent = Some(s);
            self.nodes[s].parent = pp;
            match pp {
                None => root = s,
                Some(pp) => {
                    if self.nodes[pp].left == Some(p) {
                        self.nodes[pp].left = Some(s);
                    } else {
                        self.nodes[pp].right = Some(s);
                    }
                }
            }
            replacement = sr.unwrap_or(p);
        } else if let Some(pl) = pl {
            replacement = pl;
        } else if let Some(pr) = pr {
            replacement = pr;
        } else {
            replacement = p;
        }
        if replacement != p {
            let pp = self.nodes[p].parent;
            self.nodes[replacement].parent = pp;
            match pp {
                None => {
                    root = replacement;
                    self.nodes[replacement].red = false;
                }
                Some(pp) => {
                    if self.nodes[pp].left == Some(p) {
                        self.nodes[pp].left = Some(replacement);
                    } else {
                        self.nodes[pp].right = Some(replacement);
                    }
                }
            }
            self.nodes[p].left = None;
            self.nodes[p].right = None;
            self.nodes[p].parent = None;
        }
        let r = if self.nodes[p].red {
            root
        } else {
            self.balance_deletion(root, Some(replacement))
        };
        if replacement == p {
            // detach
            let pp = self.nodes[p].parent;
            self.nodes[p].parent = None;
            if let Some(pp) = pp {
                if self.nodes[pp].left == Some(p) {
                    self.nodes[pp].left = None;
                } else if self.nodes[pp].right == Some(p) {
                    self.nodes[pp].right = None;
                }
            }
        }
        // movable
        self.move_root_to_front(r);
    }

    // Java (JDK 25.0.2): java/util/HashMap.java:2439 HashMap.TreeNode.balanceDeletion
    fn balance_deletion(&mut self, mut root: usize, mut x: Option<usize>) -> usize {
        let red = |nodes: &Vec<Node<K, V>>, n: Option<usize>| n.is_some_and(|n| nodes[n].red);
        loop {
            let Some(xi) = x else {
                return root;
            };
            if xi == root {
                return root;
            }
            let Some(mut xp) = self.nodes[xi].parent else {
                self.nodes[xi].red = false;
                return xi;
            };
            if self.nodes[xi].red {
                self.nodes[xi].red = false;
                return root;
            }
            if self.nodes[xp].left == Some(xi) {
                let mut xpr = self.nodes[xp].right;
                if let Some(r) = xpr.filter(|&r| self.nodes[r].red) {
                    self.nodes[r].red = false;
                    self.nodes[xp].red = true;
                    root = self.rotate_left(root, xp);
                    let xp2 = self.nodes[xi].parent;
                    xpr = xp2.and_then(|xp2| self.nodes[xp2].right);
                    if let Some(xp2) = xp2 {
                        xp = xp2;
                    }
                }
                match xpr {
                    None => x = Some(xp),
                    Some(xpr_i) => {
                        let sl = self.nodes[xpr_i].left;
                        let sr = self.nodes[xpr_i].right;
                        if !red(&self.nodes, sr) && !red(&self.nodes, sl) {
                            self.nodes[xpr_i].red = true;
                            x = Some(xp);
                        } else {
                            let mut xpr_opt = Some(xpr_i);
                            let mut xp_opt = Some(xp);
                            if !red(&self.nodes, sr) {
                                if let Some(sl) = sl {
                                    self.nodes[sl].red = false;
                                }
                                self.nodes[xpr_i].red = true;
                                root = self.rotate_right(root, xpr_i);
                                xp_opt = self.nodes[xi].parent;
                                xpr_opt = xp_opt.and_then(|xp| self.nodes[xp].right);
                            }
                            if let Some(xpr2) = xpr_opt {
                                self.nodes[xpr2].red = match xp_opt {
                                    None => false,
                                    Some(xp) => self.nodes[xp].red,
                                };
                                if let Some(sr2) = self.nodes[xpr2].right {
                                    self.nodes[sr2].red = false;
                                }
                            }
                            if let Some(xp2) = xp_opt {
                                self.nodes[xp2].red = false;
                                root = self.rotate_left(root, xp2);
                            }
                            x = Some(root);
                        }
                    }
                }
            } else {
                // symmetric
                let mut xpl = self.nodes[xp].left;
                if let Some(l) = xpl.filter(|&l| self.nodes[l].red) {
                    self.nodes[l].red = false;
                    self.nodes[xp].red = true;
                    root = self.rotate_right(root, xp);
                    let xp2 = self.nodes[xi].parent;
                    xpl = xp2.and_then(|xp2| self.nodes[xp2].left);
                    if let Some(xp2) = xp2 {
                        xp = xp2;
                    }
                }
                match xpl {
                    None => x = Some(xp),
                    Some(xpl_i) => {
                        let sl = self.nodes[xpl_i].left;
                        let sr = self.nodes[xpl_i].right;
                        if !red(&self.nodes, sl) && !red(&self.nodes, sr) {
                            self.nodes[xpl_i].red = true;
                            x = Some(xp);
                        } else {
                            let mut xpl_opt = Some(xpl_i);
                            let mut xp_opt = Some(xp);
                            if !red(&self.nodes, sl) {
                                if let Some(sr) = sr {
                                    self.nodes[sr].red = false;
                                }
                                self.nodes[xpl_i].red = true;
                                root = self.rotate_left(root, xpl_i);
                                xp_opt = self.nodes[xi].parent;
                                xpl_opt = xp_opt.and_then(|xp| self.nodes[xp].left);
                            }
                            if let Some(xpl2) = xpl_opt {
                                self.nodes[xpl2].red = match xp_opt {
                                    None => false,
                                    Some(xp) => self.nodes[xp].red,
                                };
                                if let Some(sl2) = self.nodes[xpl2].left {
                                    self.nodes[sl2].red = false;
                                }
                            }
                            if let Some(xp2) = xp_opt {
                                self.nodes[xp2].red = false;
                                root = self.rotate_right(root, xp2);
                            }
                            x = Some(root);
                        }
                    }
                }
            }
        }
    }

    /// A `put` of a new key whose hash code is unknown to the caller (a key hashed by identity):
    /// a node that takes part in the layout (size, resizing, its bin, tree bins) but is not
    /// iterated.
    ///
    /// PORT: java-hash-order. Its hash code is a stand-in fixed at insertion: the
    /// address-derived identity hash of its node (root's ruling on identity hashes, 2026-12-04:
    /// any consistent value gives an order a real Bazel run could produce, as the JVM draws
    /// identity hashes per run). Its class is unknown: [`tie_break_order`] compares it by
    /// identity, and it is never `Comparable`.
    // A put through java/util/HashMap.java:632 putVal (JDK 25.0.2), of a key hashed by identity.
    pub fn count_unplaced_put(&mut self) {
        let hash = spread_hash(self.fresh_identity());
        self.put_val(hash, None, None);
    }

    /// The stand-in for `System.identityHashCode` of the next node: derived from the address
    /// of its slot in the arena (root's ruling on identity hashes, 2026-12-03 and 2026-12-04),
    /// fixed when the node is inserted.
    fn fresh_identity(&self) -> i32 {
        let address =
            self.nodes.as_ptr() as usize + self.nodes.len() * std::mem::size_of::<Node<K, V>>();
        crate::java_class::identity_hash_code_of_address(address)
    }

    /// The entries in Java's iteration order (`HashIterator`: bins in table order, each bin
    /// along its `next` chain).
    // Java (JDK 25.0.2): java/util/HashMap.java:1582 HashMap.HashIterator
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.table
            .iter()
            .flat_map(move |head| {
                let mut cur = *head;
                std::iter::from_fn(move || {
                    let i = cur?;
                    cur = self.nodes[i].next;
                    Some(i)
                })
            })
            // A key of unknown hash code is not iterated.
            .filter_map(move |i| Some((self.nodes[i].key.as_ref()?, self.nodes[i].value.as_ref()?)))
    }

    /// The entries, moved out, in Java's iteration order.
    pub fn into_entries(self) -> Vec<(K, V)> {
        let mut order = Vec::with_capacity(self.size);
        for head in &self.table {
            let mut cur = *head;
            while let Some(i) = cur {
                order.push(i);
                cur = self.nodes[i].next;
            }
        }
        let mut nodes: Vec<Option<Node<K, V>>> = self.nodes.into_iter().map(Some).collect();
        order
            .into_iter()
            .filter_map(|i| {
                let node = nodes[i].take().expect("each node once");
                Some((node.key?, node.value?))
            })
            .collect()
    }

    /// The keys in Java's iteration order.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    /// `get(key)`.
    pub fn get(&self, key: &K) -> Option<&V> {
        if self.table.is_empty() {
            return None;
        }
        let hash = spread_hash(key.java_hash_code());
        let i = (hash as u32 as usize) & (self.table.len() - 1);
        let mut cur = self.table[i];
        while let Some(n) = cur {
            if self.nodes[n].hash == hash && self.nodes[n].key.as_ref() == Some(key) {
                return self.nodes[n].value.as_ref();
            }
            cur = self.nodes[n].next;
        }
        None
    }

    /// `containsKey(key)`.
    pub fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    // Java (JDK 25.0.2): java/util/HashMap.java:684 HashMap.resize
    fn resize(&mut self) {
        let old_cap = self.table.len();
        let old_thr = self.threshold;
        let (new_cap, mut new_thr) = if old_cap > 0 {
            if old_cap >= MAXIMUM_CAPACITY {
                // a table of the maximum size no longer grows
                self.threshold = NO_MORE_RESIZE;
                return;
            }
            let new_cap = old_cap << 1;
            let new_thr = if new_cap < MAXIMUM_CAPACITY && old_cap >= DEFAULT_INITIAL_CAPACITY {
                // threshold grows by a factor of two
                old_thr << 1
            } else {
                0
            };
            (new_cap, new_thr)
        } else if old_thr > 0 {
            // a constructor stored the requested capacity in `threshold`
            (old_thr, 0)
        } else {
            // nothing requested: default capacity and load factor
            (DEFAULT_INITIAL_CAPACITY, DEFAULT_INITIAL_CAPACITY * 3 / 4)
        };
        if new_thr == 0 {
            // the new capacity times the load factor (in f32, cut to an integer), or no more
            // resizing at the maximum
            let ft = new_cap as f32 * 0.75;
            new_thr = if new_cap < MAXIMUM_CAPACITY && ft < MAXIMUM_CAPACITY as f32 {
                ft as usize
            } else {
                NO_MORE_RESIZE
            };
        }
        self.threshold = new_thr;
        let old_table = std::mem::replace(&mut self.table, vec![None; new_cap]);
        let old_tree = std::mem::replace(&mut self.tree, vec![false; new_cap]);
        for (j, head) in old_table.into_iter().enumerate() {
            let Some(e) = head else {
                continue;
            };
            if self.nodes[e].next.is_none() {
                let idx = (self.nodes[e].hash as u32 as usize) & (new_cap - 1);
                self.table[idx] = Some(e);
                // A single TreeNode stays a TreeNode (Java does not untreeify it here).
                self.tree[idx] = old_tree[j];
            } else if old_tree[j] {
                self.split(e, j, old_cap);
            } else {
                // split the bin in two, each keeping its old node order
                let (mut lo_head, mut lo_tail) = (None, None::<usize>);
                let (mut hi_head, mut hi_tail) = (None, None::<usize>);
                let mut cur = Some(e);
                while let Some(e) = cur {
                    cur = self.nodes[e].next;
                    if (self.nodes[e].hash as u32 as usize) & old_cap == 0 {
                        match lo_tail {
                            None => lo_head = Some(e),
                            Some(t) => self.nodes[t].next = Some(e),
                        }
                        lo_tail = Some(e);
                    } else {
                        match hi_tail {
                            None => hi_head = Some(e),
                            Some(t) => self.nodes[t].next = Some(e),
                        }
                        hi_tail = Some(e);
                    }
                }
                if let Some(t) = lo_tail {
                    self.nodes[t].next = None;
                    self.table[j] = lo_head;
                }
                if let Some(t) = hi_tail {
                    self.nodes[t].next = None;
                    self.table[j + old_cap] = hi_head;
                }
            }
        }
    }

    // Java (JDK 25.0.2): java/util/HashMap.java:762 HashMap.treeifyBin
    fn treeify_bin(&mut self, hash: i32) {
        let n = self.table.len();
        if n < MIN_TREEIFY_CAPACITY {
            self.resize();
            return;
        }
        let index = (hash as u32 as usize) & (n - 1);
        let Some(hd) = self.table[index] else {
            return;
        };
        // replacementTreeNode: the same nodes, with prev links along the list.
        let mut tl: Option<usize> = None;
        let mut cur = Some(hd);
        while let Some(e) = cur {
            self.nodes[e].prev = tl;
            tl = Some(e);
            cur = self.nodes[e].next;
        }
        self.tree[index] = true;
        self.treeify(hd);
    }

    /// `TreeNode.treeify(tab)` of the list starting at `head`.
    // Java (JDK 25.0.2): java/util/HashMap.java:2072 HashMap.TreeNode.treeify
    fn treeify(&mut self, head: usize) {
        let mut root: Option<usize> = None;
        let mut cur = Some(head);
        while let Some(x) = cur {
            cur = self.nodes[x].next;
            self.nodes[x].left = None;
            self.nodes[x].right = None;
            let Some(r) = root else {
                self.nodes[x].parent = None;
                self.nodes[x].red = false;
                root = Some(x);
                continue;
            };
            let h = self.nodes[x].hash;
            let mut p = r;
            loop {
                let ph = self.nodes[p].hash;
                let dir = if ph > h {
                    -1
                } else if ph < h {
                    1
                } else {
                    match cmp_comparable(self.nodes[x].key.as_ref(), self.nodes[p].key.as_ref()) {
                        Some(Ordering::Less) => -1,
                        Some(Ordering::Greater) => 1,
                        Some(Ordering::Equal) | None => self.tie_break_order(x, p),
                    }
                };
                let xp = p;
                let next_p = if dir <= 0 {
                    self.nodes[p].left
                } else {
                    self.nodes[p].right
                };
                match next_p {
                    Some(np) => p = np,
                    None => {
                        self.nodes[x].parent = Some(xp);
                        if dir <= 0 {
                            self.nodes[xp].left = Some(x);
                        } else {
                            self.nodes[xp].right = Some(x);
                        }
                        root = Some(self.balance_insertion(r, x));
                        break;
                    }
                }
            }
        }
        if let Some(root) = root {
            self.move_root_to_front(root);
        }
    }

    /// `TreeNode.tieBreakOrder(a, b)` of two nodes: class names, then identity hash codes.
    // Calls the port of java/util/HashMap.java:2059 tieBreakOrder (JDK 25.0.2) on two nodes.
    fn tie_break_order(&self, a: usize, b: usize) -> i32 {
        tie_break_order(
            self.nodes[a].key.as_ref(),
            self.nodes[a].identity,
            self.nodes[b].key.as_ref(),
            self.nodes[b].identity,
        )
    }

    /// `TreeNode.moveRootToFront(tab, root)`.
    // Java (JDK 25.0.2): java/util/HashMap.java:1991 HashMap.TreeNode.moveRootToFront
    fn move_root_to_front(&mut self, root: usize) {
        let n = self.table.len();
        let index = (self.nodes[root].hash as u32 as usize) & (n - 1);
        let first = self.table[index];
        if first != Some(root) {
            self.table[index] = Some(root);
            let rp = self.nodes[root].prev;
            let rn = self.nodes[root].next;
            if let Some(rn) = rn {
                self.nodes[rn].prev = rp;
            }
            if let Some(rp) = rp {
                self.nodes[rp].next = rn;
            }
            if let Some(first) = first {
                self.nodes[first].prev = Some(root);
            }
            self.nodes[root].next = first;
            self.nodes[root].prev = None;
        }
    }

    /// The root of the tree containing `x`.
    // Java (JDK 25.0.2): java/util/HashMap.java:1980 HashMap.TreeNode.root
    fn root_of(&self, mut x: usize) -> usize {
        while let Some(p) = self.nodes[x].parent {
            x = p;
        }
        x
    }

    /// `TreeNode.find(h, k, kc)` from `p`, for a key not yet in the arena.
    // Java (JDK 25.0.2): java/util/HashMap.java:2018 HashMap.TreeNode.find
    fn find(&self, start: usize, h: i32, k: Option<&K>) -> Option<usize> {
        let mut p = Some(start);
        while let Some(pi) = p {
            let ph = self.nodes[pi].hash;
            let pl = self.nodes[pi].left;
            let pr = self.nodes[pi].right;
            if ph > h {
                p = pl;
            } else if ph < h {
                p = pr;
            } else if key_eq(self.nodes[pi].key.as_ref(), k) {
                return Some(pi);
            } else if pl.is_none() {
                p = pr;
            } else if pr.is_none() {
                p = pl;
            } else {
                match cmp_comparable(k, self.nodes[pi].key.as_ref()) {
                    Some(Ordering::Less) => p = pl,
                    Some(Ordering::Greater) => p = pr,
                    _ => {
                        if let Some(q) = pr.and_then(|pr| self.find(pr, h, k)) {
                            return Some(q);
                        }
                        p = pl;
                    }
                }
            }
        }
        None
    }

    /// `TreeNode.putTreeVal`: `Err((existing, value))` when the key is present.
    // Java (JDK 25.0.2): java/util/HashMap.java:2134 HashMap.TreeNode.putTreeVal
    fn put_tree_val(
        &mut self,
        index: usize,
        h: i32,
        k: Option<K>,
        v: Option<V>,
    ) -> Result<(), (usize, Option<V>)> {
        // System.identityHashCode(k) for tieBreakOrder: the stand-in of the node k will be.
        let k_identity = self.fresh_identity();
        let first = self.table[index].expect("a tree bin");
        let root = self.root_of(first);
        let mut searched = false;
        let mut p = root;
        loop {
            let ph = self.nodes[p].hash;
            let dir = if ph > h {
                -1
            } else if ph < h {
                1
            } else if key_eq(self.nodes[p].key.as_ref(), k.as_ref()) {
                return Err((p, v));
            } else {
                match cmp_comparable(k.as_ref(), self.nodes[p].key.as_ref()) {
                    Some(Ordering::Less) => -1,
                    Some(Ordering::Greater) => 1,
                    Some(Ordering::Equal) | None => {
                        if !searched {
                            searched = true;
                            let found = self.nodes[p]
                                .left
                                .and_then(|ch| self.find(ch, h, k.as_ref()))
                                .or_else(|| {
                                    self.nodes[p]
                                        .right
                                        .and_then(|ch| self.find(ch, h, k.as_ref()))
                                });
                            if let Some(q) = found {
                                return Err((q, v));
                            }
                        }
                        // tieBreakOrder(k, pk): the new key is not in the arena yet.
                        tie_break_order(
                            k.as_ref(),
                            k_identity,
                            self.nodes[p].key.as_ref(),
                            self.nodes[p].identity,
                        )
                    }
                }
            };
            let xp = p;
            let child = if dir <= 0 {
                self.nodes[p].left
            } else {
                self.nodes[p].right
            };
            match child {
                Some(c) => p = c,
                None => {
                    let xpn = self.nodes[xp].next;
                    let x = self.new_node(h, k, v, xpn, k_identity);
                    if dir <= 0 {
                        self.nodes[xp].left = Some(x);
                    } else {
                        self.nodes[xp].right = Some(x);
                    }
                    self.nodes[xp].next = Some(x);
                    self.nodes[x].parent = Some(xp);
                    self.nodes[x].prev = Some(xp);
                    if let Some(xpn) = xpn {
                        self.nodes[xpn].prev = Some(x);
                    }
                    let new_root = self.balance_insertion(root, x);
                    self.move_root_to_front(new_root);
                    return Ok(());
                }
            }
        }
    }

    /// `TreeNode.split(map, tab, index, bit)` of the tree bin at old index `index`.
    // Java (JDK 25.0.2): java/util/HashMap.java:2298 HashMap.TreeNode.split
    fn split(&mut self, b: usize, index: usize, bit: usize) {
        let (mut lo_head, mut lo_tail) = (None, None::<usize>);
        let (mut hi_head, mut hi_tail) = (None, None::<usize>);
        let (mut lc, mut hc) = (0, 0);
        let mut cur = Some(b);
        while let Some(e) = cur {
            cur = self.nodes[e].next;
            self.nodes[e].next = None;
            if (self.nodes[e].hash as u32 as usize) & bit == 0 {
                self.nodes[e].prev = lo_tail;
                match lo_tail {
                    None => lo_head = Some(e),
                    Some(t) => self.nodes[t].next = Some(e),
                }
                lo_tail = Some(e);
                lc += 1;
            } else {
                self.nodes[e].prev = hi_tail;
                match hi_tail {
                    None => hi_head = Some(e),
                    Some(t) => self.nodes[t].next = Some(e),
                }
                hi_tail = Some(e);
                hc += 1;
            }
        }
        if let Some(lo) = lo_head {
            if lc <= UNTREEIFY_THRESHOLD {
                // untreeify: plain nodes along the same chain.
                self.table[index] = Some(lo);
                self.tree[index] = false;
            } else {
                self.table[index] = Some(lo);
                self.tree[index] = true;
                if hi_head.is_some() {
                    // (with no hi list the lo bin is still the old tree)
                    self.treeify(lo);
                }
            }
        }
        if let Some(hi) = hi_head {
            if hc <= UNTREEIFY_THRESHOLD {
                self.table[index + bit] = Some(hi);
                self.tree[index + bit] = false;
            } else {
                self.table[index + bit] = Some(hi);
                self.tree[index + bit] = true;
                if lo_head.is_some() {
                    self.treeify(hi);
                }
            }
        }
    }

    // Java (JDK 25.0.2): java/util/HashMap.java:2348 HashMap.TreeNode.rotateLeft
    fn rotate_left(&mut self, mut root: usize, p: usize) -> usize {
        if let Some(r) = self.nodes[p].right {
            let rl = self.nodes[r].left;
            self.nodes[p].right = rl;
            if let Some(rl) = rl {
                self.nodes[rl].parent = Some(p);
            }
            let pp = self.nodes[p].parent;
            self.nodes[r].parent = pp;
            match pp {
                None => {
                    root = r;
                    self.nodes[r].red = false;
                }
                Some(pp) => {
                    if self.nodes[pp].left == Some(p) {
                        self.nodes[pp].left = Some(r);
                    } else {
                        self.nodes[pp].right = Some(r);
                    }
                }
            }
            self.nodes[r].left = Some(p);
            self.nodes[p].parent = Some(r);
        }
        root
    }

    // Java (JDK 25.0.2): java/util/HashMap.java:2366 HashMap.TreeNode.rotateRight
    fn rotate_right(&mut self, mut root: usize, p: usize) -> usize {
        if let Some(l) = self.nodes[p].left {
            let lr = self.nodes[l].right;
            self.nodes[p].left = lr;
            if let Some(lr) = lr {
                self.nodes[lr].parent = Some(p);
            }
            let pp = self.nodes[p].parent;
            self.nodes[l].parent = pp;
            match pp {
                None => {
                    root = l;
                    self.nodes[l].red = false;
                }
                Some(pp) => {
                    if self.nodes[pp].right == Some(p) {
                        self.nodes[pp].right = Some(l);
                    } else {
                        self.nodes[pp].left = Some(l);
                    }
                }
            }
            self.nodes[l].right = Some(p);
            self.nodes[p].parent = Some(l);
        }
        root
    }

    // Java (JDK 25.0.2): java/util/HashMap.java:2384 HashMap.TreeNode.balanceInsertion
    fn balance_insertion(&mut self, mut root: usize, mut x: usize) -> usize {
        self.nodes[x].red = true;
        loop {
            let Some(mut xp) = self.nodes[x].parent else {
                self.nodes[x].red = false;
                return x;
            };
            if !self.nodes[xp].red {
                return root;
            }
            let Some(mut xpp) = self.nodes[xp].parent else {
                return root;
            };
            let xppl = self.nodes[xpp].left;
            if Some(xp) == xppl {
                let xppr = self.nodes[xpp].right;
                if let Some(xppr) = xppr.filter(|&n| self.nodes[n].red) {
                    self.nodes[xppr].red = false;
                    self.nodes[xp].red = false;
                    self.nodes[xpp].red = true;
                    x = xpp;
                } else {
                    let mut xpp_opt = Some(xpp);
                    let mut xp_opt = Some(xp);
                    if self.nodes[xp].right == Some(x) {
                        x = xp;
                        root = self.rotate_left(root, x);
                        xp_opt = self.nodes[x].parent;
                        xpp_opt = xp_opt.and_then(|xp| self.nodes[xp].parent);
                    }
                    if let Some(xp2) = xp_opt {
                        xp = xp2;
                        self.nodes[xp].red = false;
                        if let Some(xpp2) = xpp_opt {
                            xpp = xpp2;
                            self.nodes[xpp].red = true;
                            root = self.rotate_right(root, xpp);
                        }
                    }
                }
            } else if let Some(xppl) = xppl.filter(|&n| self.nodes[n].red) {
                self.nodes[xppl].red = false;
                self.nodes[xp].red = false;
                self.nodes[xpp].red = true;
                x = xpp;
            } else {
                let mut xpp_opt = Some(xpp);
                let mut xp_opt = Some(xp);
                if self.nodes[xp].left == Some(x) {
                    x = xp;
                    root = self.rotate_right(root, x);
                    xp_opt = self.nodes[x].parent;
                    xpp_opt = xp_opt.and_then(|xp| self.nodes[xp].parent);
                }
                if let Some(xp2) = xp_opt {
                    xp = xp2;
                    self.nodes[xp].red = false;
                    if let Some(xpp2) = xpp_opt {
                        xpp = xpp2;
                        self.nodes[xpp].red = true;
                        root = self.rotate_left(root, xpp);
                    }
                }
            }
        }
    }
}

/// A key distinct by position (`index`), of one Java class that is not `Comparable` to itself,
/// with its `hashCode()`: for maps of records and other value classes whose keys are known to be
/// distinct (see [`java_hash_map_order_distinct`]).
#[derive(Debug, Clone)]
pub struct IndexKey {
    pub hash_code: i32,
    pub index: usize,
}

impl PartialEq for IndexKey {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}

impl Eq for IndexKey {}

impl JavaHashKey for IndexKey {
    fn java_hash_code(&self) -> i32 {
        self.hash_code
    }

    fn compare_comparable(&self, _other: &Self) -> Option<Ordering> {
        None
    }

    fn java_class_name(&self) -> &str {
        // All keys share one class: tieBreakOrder falls through to identity hash codes.
        ""
    }
}

/// The iteration order of a `new HashMap<>()` after `put`ting distinct keys of one class that is
/// not `Comparable` (records, most Bazel value classes), given in order with their `hashCode()`.
/// Two such keys with equal hash codes in a tree bin are ordered by the identity stand-in
/// ([`JavaHashTable::count_unplaced_put`] has the ruling).
// Puts through java/util/HashMap.java:632 putVal, then iterates as :1582 HashIterator (JDK 25.0.2).
pub fn java_hash_map_order_distinct<K>(keys: impl IntoIterator<Item = (i32, K)>) -> Vec<K> {
    let mut slots: Vec<Option<K>> = Vec::new();
    let mut table: JavaHashTable<IndexKey, ()> = JavaHashTable::new();
    for (hash_code, key) in keys {
        let index = slots.len();
        slots.push(Some(key));
        table.put(IndexKey { hash_code, index }, ());
    }
    let order: Vec<usize> = table.keys().map(|k| k.index).collect();
    order
        .into_iter()
        .map(|i| slots[i].take().expect("each key once"))
        .collect()
}

/// A key of [`java_hash_map_order_distinct_with_class`]: distinct by position, with its Java
/// class name (classes that are not `Comparable`).
#[derive(Debug, Clone)]
struct ClassIndexKey {
    hash_code: i32,
    class_name: &'static str,
    index: usize,
}

impl PartialEq for ClassIndexKey {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}

impl Eq for ClassIndexKey {}

impl JavaHashKey for ClassIndexKey {
    fn java_hash_code(&self) -> i32 {
        self.hash_code
    }

    fn compare_comparable(&self, _other: &Self) -> Option<Ordering> {
        None
    }

    fn java_class_name(&self) -> &str {
        self.class_name
    }
}

/// [`java_hash_map_order_distinct`] for distinct keys of possibly several classes that are not
/// `Comparable`, each given with its `hashCode()` and `getClass().getName()` (which
/// `tieBreakOrder` compares for two keys with equal hash codes in a tree bin).
// Puts through java/util/HashMap.java:632 putVal, then iterates as :1582 HashIterator (JDK 25.0.2).
pub fn java_hash_map_order_distinct_with_class<K>(
    keys: impl IntoIterator<Item = (i32, &'static str, K)>,
) -> Vec<K> {
    let mut slots: Vec<Option<K>> = Vec::new();
    let mut table: JavaHashTable<ClassIndexKey, ()> = JavaHashTable::new();
    for (hash_code, class_name, key) in keys {
        let index = slots.len();
        slots.push(Some(key));
        table.put(
            ClassIndexKey {
                hash_code,
                class_name,
                index,
            },
            (),
        );
    }
    let order: Vec<usize> = table.keys().map(|k| k.index).collect();
    order
        .into_iter()
        .map(|i| slots[i].take().expect("each key once"))
        .collect()
}

/// A key of [`java_hash_map_order_with`]: one of the caller's keys, with its Java hash code,
/// class name and the caller's `compareComparables`.
struct ByKey<'a, K> {
    index: usize,
    keys: &'a [K],
    hash_code: i32,
    class_name: String,
    compare_comparable: &'a dyn Fn(&K, &K) -> Option<Ordering>,
}

impl<K: PartialEq> PartialEq for ByKey<'_, K> {
    fn eq(&self, other: &Self) -> bool {
        self.keys[self.index] == self.keys[other.index]
    }
}

impl<K: PartialEq> Eq for ByKey<'_, K> {}

impl<K: PartialEq> JavaHashKey for ByKey<'_, K> {
    fn java_hash_code(&self) -> i32 {
        self.hash_code
    }

    fn compare_comparable(&self, other: &Self) -> Option<Ordering> {
        (self.compare_comparable)(&self.keys[self.index], &other.keys[other.index])
    }

    fn java_class_name(&self) -> &str {
        &self.class_name
    }
}

/// The iteration order of a `java.util.HashMap` after `put`ting `entries` in order: a put of an
/// equal key keeps the first key in its place and takes the new value. `table_size` is the
/// table's length once allocated (16 for `new HashMap<>()`, `tableSizeFor(c)` for
/// `new HashMap<>(c)`); `hash_code` is the key's `hashCode()`; `compare_comparable` is
/// [`JavaHashKey::compare_comparable`] and `class_name` [`JavaHashKey::java_class_name`] for the
/// caller's keys (they only matter for keys with equal hash codes in a tree bin).
// Puts through java/util/HashMap.java:632 putVal, then iterates as :1582 HashIterator (JDK 25.0.2).
pub fn java_hash_map_order_with<K: PartialEq, V>(
    table_size: usize,
    entries: Vec<(K, V)>,
    hash_code: impl Fn(&K) -> i32,
    compare_comparable: impl Fn(&K, &K) -> Option<Ordering>,
    class_name: impl Fn(&K) -> String,
) -> Vec<(K, V)> {
    assert!(
        table_size.is_power_of_two(),
        "HashMap table length {table_size} is not a power of two"
    );
    let (keys, values): (Vec<K>, Vec<V>) = entries.into_iter().unzip();
    let mut values: Vec<Option<V>> = values.into_iter().map(Some).collect();
    let mut table: JavaHashTable<ByKey<'_, K>, usize> =
        JavaHashTable::with_initial_capacity(table_size);
    for index in 0..keys.len() {
        table.put(
            ByKey {
                index,
                keys: &keys,
                hash_code: hash_code(&keys[index]),
                class_name: class_name(&keys[index]),
                compare_comparable: &compare_comparable,
            },
            index,
        );
    }
    let order: Vec<(usize, usize)> = table.iter().map(|(k, v)| (k.index, *v)).collect();
    drop(table);
    let mut keys: Vec<Option<K>> = keys.into_iter().map(Some).collect();
    order
        .into_iter()
        .map(|(k, v)| {
            (
                keys[k].take().expect("each key once"),
                values[v].take().expect("each value once"),
            )
        })
        .collect()
}

/// A `String` key (`java.lang.String`: `Comparable<String>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaStringKey(pub String);

impl JavaHashKey for JavaStringKey {
    /// `String.hashCode` (String.java:2421, JDK 25.0.2), through its one port,
    /// [`crate::hash_codes::string_hash_code`], whose doc says when the number is Java's.
    fn java_hash_code(&self) -> i32 {
        crate::hash_codes::string_hash_code(&self.0)
    }

    /// `String.compareTo`: UTF-16 code units, lexicographically.
    // Java (JDK 25.0.2): java/lang/String.java:2103 String.compareTo
    fn compare_comparable(&self, other: &Self) -> Option<Ordering> {
        Some(self.0.encode_utf16().cmp(other.0.encode_utf16()))
    }

    fn java_class_name(&self) -> &str {
        "java.lang.String"
    }
}

/// A `java.util.HashMap<String, String>`, as far as its iteration order goes.
///
/// PORT: java-hash-order. Used where a Java `HashMap`'s iteration order reaches output (e.g.
/// `PlatformUtils.getPlatformProto` iterates its `properties` map before a stable sort by the
/// Unicode name: two internal names that are both invalid UTF-8 become the same name (U+FFFD)
/// after `internalToUnicode` and keep the map's order).
// HashMap<String, String> over JavaHashTable, the port of java/util/HashMap.java:139 (JDK 25.0.2).
pub struct JavaHashMap {
    table: JavaHashTable<JavaStringKey, String>,
}

impl JavaHashMap {
    // Calls the port of java/util/HashMap.java:477 HashMap() (JDK 25.0.2).
    pub fn new() -> JavaHashMap {
        JavaHashMap {
            table: JavaHashTable::new(),
        }
    }

    // Java (JDK 25.0.2): java/util/HashMap.java:491 HashMap.<init>(Map)
    pub fn from_entries(entries: &[(String, String)]) -> JavaHashMap {
        let mut map = JavaHashMap::new();
        map.put_map_entries(entries);
        map
    }

    /// `put(key, value)`.
    // Calls the port of java/util/HashMap.java:618 put (JDK 25.0.2).
    pub fn put(&mut self, key: String, value: String) {
        self.table.put(JavaStringKey(key), value);
    }

    /// `putAll(map)`, `map` given in its own iteration order.
    // Java (JDK 25.0.2): java/util/HashMap.java:503 HashMap.putMapEntries
    pub fn put_map_entries(&mut self, entries: &[(String, String)]) {
        self.table.presize_for_put_all(entries.len());
        for (key, value) in entries {
            self.put(key.clone(), value.clone());
        }
    }

    /// `entrySet()`, in Java's iteration order.
    // Iterates as java/util/HashMap.java:1582 HashIterator (JDK 25.0.2), through the table's iter.
    pub fn into_entries(self) -> Vec<(String, String)> {
        self.table
            .iter()
            .map(|(k, v)| (k.0.clone(), v.clone()))
            .collect()
    }
}

impl Default for JavaHashMap {
    fn default() -> Self {
        JavaHashMap::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A capacity above 2^30 gives 2^30 (HashMap.java:377, the clamp to MAXIMUM_CAPACITY, :245);
    /// one at or below it, the next power of two.
    #[test]
    fn blaze_only_table_size_for_caps_at_the_maximum() {
        assert_eq!(table_size_for((1 << 29) + 1), 1 << 30);
        assert_eq!(table_size_for(1 << 30), 1 << 30);
        assert_eq!(table_size_for((1 << 30) + 1), 1 << 30);
        assert_eq!(table_size_for(i32::MAX as usize), 1 << 30);
    }

    /// `new HashMap<>(Integer.MAX_VALUE)`: the capacity is lowered to 2^30 (HashMap.java:445, via
    /// :469), so the threshold that holds the capacity is 2^30.
    #[test]
    fn blaze_only_initial_capacity_above_the_maximum() {
        let table: JavaHashTable<IndexKey, ()> =
            JavaHashTable::with_initial_capacity(i32::MAX as usize);
        assert_eq!(table.threshold, 1 << 30);
    }

    /// `putAll` of `Integer.MAX_VALUE` entries into an empty map: the pre-size capacity
    /// (`ceil(s / 0.75)`) is above 2^30 and is lowered to it (HashMap.java:503), so the threshold
    /// is `tableSizeFor(2^30)`, 2^30.
    #[test]
    fn blaze_only_presize_above_the_maximum() {
        let mut table: JavaHashTable<IndexKey, ()> = JavaHashTable::new();
        table.presize_for_put_all(i32::MAX as usize);
        assert_eq!(table.threshold, 1 << 30);
    }
}
