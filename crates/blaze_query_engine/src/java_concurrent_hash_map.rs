//! A single-threaded model of `java.util.concurrent.ConcurrentHashMap` that reproduces its
//! iteration order.
//!
//! PORT: java-hash-order. `QueryUtil.ThreadSafeMutableKeyExtractorBackedSetImpl` (the set every
//! `BlazeQueryEnvironment` set operation, `deps` frontier and `getFwdDeps`/`getReverseDeps` result
//! is built on) iterates a `ConcurrentHashMap<Label, Target>`, and that order reaches query
//! callbacks and output. This module replays the JDK algorithm. The cites below are lines of
//! java/util/concurrent/ConcurrentHashMap.java in JDK 25.0.1 (the oracle runs 25.0.2). On a
//! single thread the steps listed here are the same in every JDK from 8 to 25: compared with
//! 25.0.1, 17.0.17 and 21.0.9 have the same text for them; 11.0.29 lacks only the
//! `ReservationNode` check in `transfer` (:2567-2568, which throws on a recursive update and so
//! never changes an order); 8u472 lacks that check in `putVal` too (:1074-1075), and differs
//! besides only in the early return of `putVal` for a present key with `onlyIfAbsent` (the same
//! result without the lock), in the CAS method names, and in the branch of `tryPresize` that
//! helps another thread's resize (`sizeCtl < 0`, never reached by one thread).
//!
//! - `spread(h) = (h ^ (h >>> 16)) & 0x7fffffff` (:707); bin index `(n - 1) & hash`.
//! - Lazy table creation (`initTable`, :2307) with `n = sizeCtl > 0 ? sizeCtl : 16` (:2315,
//!   `DEFAULT_CAPACITY` :516), then `sizeCtl = n - (n >>> 2)` (:2319).
//! - `putVal` (:1022) appends to a list bin; `addCount` (:2340) resizes (doubling) while
//!   `count >= sizeCtl` (:2359).
//! - A list bin that reaches 8 traversed nodes (`TREEIFY_THRESHOLD` :547, checked at :1079)
//!   calls `treeifyBin` (:2681): below 64 slots (`MIN_TREEIFY_CAPACITY` :562) it calls
//!   `tryPresize(n << 1)` (:2684-2685; `tryPresize` :2404 may double several times), otherwise
//!   it becomes a tree bin. A tree bin iterates its `first` list; `putTreeVal` (:2937) prepends
//!   to that list (:2970).
//! - `transfer` (:2440) splits each list bin using the `lastRun` optimisation (:2503-2525: the
//!   nodes before `lastRun` are prepended, so their relative order reverses), and each tree bin
//!   in order (a half of 6 or fewer nodes is untreeified, `UNTREEIFY_THRESHOLD` :554, :2558).
//! - Iteration (`Traverser.advance`, :3372) walks the table from index 0 and each bin from its
//!   head.
//!
//! Known gap: when a removal leaves a tree bin non-empty, Java untreeifies it if the red-black
//! tree's shape is "too small" (`TreeBin.removeTreeNode`, :3004 and :3018); the shape depends on
//! the red-black balancing and on `System.identityHashCode` tie-breaks, so this model keeps it a
//! tree bin. Only reachable with 9+ colliding keys in one bin of a 64+ slot table followed by
//! removals.

/// Java `Object.hashCode()` for the key types query sets use.
pub trait JavaHashCode {
    fn java_hash_code(&self) -> i32;

    /// `HashMap.compareComparables(comparableClassFor(this), this, other)`: the ordering of two
    /// keys with equal hash codes in a tree bin when this key's Java class is `Comparable` to
    /// itself (`Some(Equal)` for a key of another class), `None` when it is not. The default is
    /// a class that is not `Comparable` (records and most value classes).
    // Java: java/util/HashMap.java HashMap.compareComparables
    fn java_compare_comparable(&self, _other: &Self) -> Option<std::cmp::Ordering> {
        None
    }

    /// `getClass().getName()` (`HashMap.TreeNode.tieBreakOrder`'s first criterion). The default
    /// (all keys of one class) leaves the order of equal-hash keys to identity hash codes, for
    /// which the shared port uses its stand-in (PORT: java-identity-hash, root's ruling
    /// 2026-12-04).
    fn java_class_name(&self) -> &str {
        ""
    }
}

/// Java `String.hashCode()`: the polynomial over the UTF-16 code units. Labels, package names
/// and repository names are internal strings (`lib/util/StringEncoding.java`), one char (one
/// unit) per byte.
pub fn java_internal_string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(unit as i32);
    }
    h
}

impl JavaHashCode for String {
    fn java_hash_code(&self) -> i32 {
        java_internal_string_hash_code(self)
    }

    // Java: java/lang/String.java String.compareTo
    fn java_compare_comparable(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.encode_utf16().cmp(other.encode_utf16()))
    }

    fn java_class_name(&self) -> &str {
        "java.lang.String"
    }
}

impl JavaHashCode for str {
    fn java_hash_code(&self) -> i32 {
        java_internal_string_hash_code(self)
    }

    // Java: java/lang/String.java String.compareTo
    fn java_compare_comparable(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.encode_utf16().cmp(other.encode_utf16()))
    }

    fn java_class_name(&self) -> &str {
        "java.lang.String"
    }
}

impl JavaHashCode for i32 {
    /// Java `Integer.hashCode()`.
    fn java_hash_code(&self) -> i32 {
        *self
    }

    // Java: java/lang/Integer.java Integer.compareTo
    fn java_compare_comparable(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }

    fn java_class_name(&self) -> &str {
        "java.lang.Integer"
    }
}

/// `HashCodes.MULTIPLIER`.
const MULTIPLIER: i32 = 31;

/// Java `HashCodes.hashObjects(o1, o2)`.
// Java: com/google/devtools/build/lib/util/HashCodes.java:46 HashCodes.hashObjects
fn hash_objects2(h1: i32, h2: i32) -> i32 {
    h2.wrapping_add(MULTIPLIER.wrapping_mul(h1.wrapping_add(MULTIPLIER)))
}

/// Java `HashCodes.hashObjects(o1, o2, o3)`.
// Java: com/google/devtools/build/lib/util/HashCodes.java:52 HashCodes.hashObjects
fn hash_objects3(h1: i32, h2: i32, h3: i32) -> i32 {
    h3.wrapping_add(
        MULTIPLIER
            .wrapping_mul(h2.wrapping_add(MULTIPLIER.wrapping_mul(h1.wrapping_add(MULTIPLIER)))),
    )
}

impl JavaHashCode for blaze_cmdline::RepositoryName {
    /// `HashCodes.hashObjects(name, contextRepoIfNotVisible, didYouMeanSuffix)`.
    // Java: com/google/devtools/build/lib/cmdline/RepositoryName.java:167 RepositoryName.<init>
    fn java_hash_code(&self) -> i32 {
        // HashCodes.hashObjects of null is 0.
        hash_objects3(
            java_internal_string_hash_code(self.get_name()),
            self.get_context_repo_if_not_visible()
                .map_or(0, |context_repo| context_repo.java_hash_code()),
            self.get_did_you_mean_suffix()
                .map_or(0, java_internal_string_hash_code),
        )
    }
}

impl JavaHashCode for blaze_cmdline::PackageIdentifier {
    /// `HashCodes.hashObjects(repository, pkgName)`; `PathFragment.hashCode()` is
    /// `normalizedPath.hashCode()`.
    // Java: com/google/devtools/build/lib/cmdline/PackageIdentifier.java:142 PackageIdentifier.<init>
    fn java_hash_code(&self) -> i32 {
        hash_objects2(
            self.get_repository().java_hash_code(),
            java_internal_string_hash_code(self.get_package_fragment().get_path_string()),
        )
    }
    /// `PackageIdentifier implements Comparable<PackageIdentifier>` (blaze_cmdline's `Ord` is its
    /// `compareTo`).
    // Java: com/google/devtools/build/lib/cmdline/PackageIdentifier.java PackageIdentifier.compareTo
    fn java_compare_comparable(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }

    fn java_class_name(&self) -> &str {
        "com.google.devtools.build.lib.cmdline.PackageIdentifier"
    }
}

impl JavaHashCode for blaze_cmdline::Label {
    /// `31 * (31 + name.hashCode()) + packageIdentifier.hashCode()`.
    // Java: com/google/devtools/build/lib/cmdline/Label.java:642 Label.hashCode
    fn java_hash_code(&self) -> i32 {
        let result = 31i32.wrapping_add(java_internal_string_hash_code(self.get_name()));
        31i32
            .wrapping_mul(result)
            .wrapping_add(self.get_package_identifier().java_hash_code())
    }
    /// `Label implements Comparable<Label>` (blaze_cmdline's `Ord` is its `compareTo`).
    // Java: com/google/devtools/build/lib/cmdline/Label.java:677 Label.compareTo
    fn java_compare_comparable(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }

    fn java_class_name(&self) -> &str {
        "com.google.devtools.build.lib.cmdline.Label"
    }
}

const MAXIMUM_CAPACITY: i32 = 1 << 30;
const DEFAULT_CAPACITY: usize = 16;
const TREEIFY_THRESHOLD: usize = 8;
const UNTREEIFY_THRESHOLD: usize = 6;
const MIN_TREEIFY_CAPACITY: usize = 64;
const HASH_BITS: i32 = 0x7fff_ffff;

/// Java `ConcurrentHashMap.spread`.
fn spread(h: i32) -> i32 {
    (h ^ ((h as u32) >> 16) as i32) & HASH_BITS
}

/// Java `ConcurrentHashMap.tableSizeFor`.
fn table_size_for(c: i32) -> i32 {
    // int n = -1 >>> Integer.numberOfLeadingZeros(c - 1); (Java masks the shift distance to 5 bits)
    let shift = (c.wrapping_sub(1) as u32).leading_zeros() & 31;
    let n = (u32::MAX >> shift) as i32;
    if n < 0 {
        1
    } else if n >= MAXIMUM_CAPACITY {
        MAXIMUM_CAPACITY
    } else {
        n + 1
    }
}

struct Node<K, V> {
    hash: i32,
    key: K,
    val: V,
}

struct Bin<K, V> {
    /// For a list bin, the `next` order; for a tree bin, the `first` list order.
    nodes: Vec<Node<K, V>>,
    is_tree: bool,
}

impl<K, V> Default for Bin<K, V> {
    fn default() -> Self {
        Bin {
            nodes: Vec::new(),
            is_tree: false,
        }
    }
}

/// See the module documentation.
pub struct JavaConcurrentHashMap<K, V> {
    table: Vec<Bin<K, V>>,
    size_ctl: i32,
    count: i64,
}

impl<K: JavaHashCode + Eq, V> JavaConcurrentHashMap<K, V> {
    /// Java `new ConcurrentHashMap<>()`.
    pub fn new() -> Self {
        JavaConcurrentHashMap {
            table: Vec::new(),
            size_ctl: 0,
            count: 0,
        }
    }

    /// Java `new ConcurrentHashMap<>(initialCapacity, loadFactor, concurrencyLevel)` (the
    /// two-argument constructor passes `concurrencyLevel = 1`).
    pub fn with_capacity(initial_capacity: i32, load_factor: f32, concurrency_level: i32) -> Self {
        assert!(
            load_factor > 0.0 && initial_capacity >= 0 && concurrency_level > 0,
            "IllegalArgumentException"
        );
        let initial_capacity = initial_capacity.max(concurrency_level);
        // long size = (long)(1.0 + (long)initialCapacity / loadFactor);
        let size = (1.0f64 + ((initial_capacity as i64) as f32 / load_factor) as f64) as i64;
        let cap = if size >= MAXIMUM_CAPACITY as i64 {
            MAXIMUM_CAPACITY
        } else {
            table_size_for(size as i32)
        };
        JavaConcurrentHashMap {
            table: Vec::new(),
            size_ctl: cap,
            count: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.count as usize
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn find(&self, key: &K) -> Option<(usize, usize)> {
        if self.table.is_empty() {
            return None;
        }
        let hash = spread(key.java_hash_code());
        let i = (self.table.len() - 1) & hash as usize;
        self.table[i]
            .nodes
            .iter()
            .position(|n| n.hash == hash && n.key == *key)
            .map(|j| (i, j))
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.find(key).map(|(i, j)| &self.table[i].nodes[j].val)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.find(key).is_some()
    }

    /// The value of `key`, to replace in place (Java `put` of a present key keeps the node).
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.find(key).map(|(i, j)| &mut self.table[i].nodes[j].val)
    }

    /// The table's length (0 before `initTable`).
    pub fn capacity(&self) -> usize {
        self.table.len()
    }

    /// Java `putIfAbsent`: returns false (and keeps the old value) if the key is present.
    pub fn put_if_absent(&mut self, key: K, value: V) -> bool {
        self.put_val(key, value, true)
    }

    /// Java `put`: returns false if the key was present (its value is replaced).
    pub fn put(&mut self, key: K, value: V) -> bool {
        self.put_val(key, value, false)
    }

    /// Java `ConcurrentHashMap.putVal`; returns true if a new mapping was added.
    fn put_val(&mut self, key: K, value: V, only_if_absent: bool) -> bool {
        let hash = spread(key.java_hash_code());
        if self.table.is_empty() {
            self.init_table();
        }
        let n = self.table.len();
        let i = (n - 1) & hash as usize;
        let bin_count;
        let mut existed = false;
        let bin = &mut self.table[i];
        if bin.nodes.is_empty() {
            bin.is_tree = false;
            bin.nodes.push(Node {
                hash,
                key,
                val: value,
            });
            bin_count = 0;
        } else if bin.is_tree {
            bin_count = 2;
            match bin
                .nodes
                .iter()
                .position(|e| e.hash == hash && e.key == key)
            {
                Some(j) => {
                    existed = true;
                    if !only_if_absent {
                        bin.nodes[j].val = value;
                    }
                }
                None => {
                    // TreeBin.putTreeVal: `first = x = new TreeNode<K,V>(h, k, v, f, xp);`
                    bin.nodes.insert(
                        0,
                        Node {
                            hash,
                            key,
                            val: value,
                        },
                    );
                }
            }
        } else {
            // Fast path for onlyIfAbsent with a matching first node returns before counting.
            if only_if_absent && bin.nodes[0].hash == hash && bin.nodes[0].key == key {
                return false;
            }
            let mut count = 1;
            let mut found = None;
            for (j, e) in bin.nodes.iter().enumerate() {
                if e.hash == hash && e.key == key {
                    found = Some(j);
                    break;
                }
                if j + 1 == bin.nodes.len() {
                    break;
                }
                count += 1;
            }
            match found {
                Some(j) => {
                    existed = true;
                    if !only_if_absent {
                        bin.nodes[j].val = value;
                    }
                }
                None => bin.nodes.push(Node {
                    hash,
                    key,
                    val: value,
                }),
            }
            bin_count = count;
        }
        if bin_count != 0 {
            if bin_count >= TREEIFY_THRESHOLD {
                self.treeify_bin(i);
            }
            if existed {
                return false;
            }
        }
        self.add_count(1, bin_count as i32);
        true
    }

    /// Java `ConcurrentHashMap.remove(key)`; returns the removed value.
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let (i, j) = self.find(key)?;
        let node = self.table[i].nodes.remove(j);
        if self.table[i].nodes.is_empty() {
            self.table[i].is_tree = false;
        }
        // addCount(-1L, -1): no resize check.
        self.count -= 1;
        Some(node.val)
    }

    /// Values in Java iteration order.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.table
            .iter()
            .flat_map(|b| b.nodes.iter().map(|n| &n.val))
    }

    /// Keys in Java iteration order.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.table
            .iter()
            .flat_map(|b| b.nodes.iter().map(|n| &n.key))
    }

    /// Entries in Java iteration order.
    pub fn entries(&self) -> impl Iterator<Item = (&K, &V)> {
        self.table
            .iter()
            .flat_map(|b| b.nodes.iter().map(|n| (&n.key, &n.val)))
    }

    /// Java `ConcurrentHashMap.initTable`.
    fn init_table(&mut self) {
        let sc = self.size_ctl;
        let n = if sc > 0 {
            sc as usize
        } else {
            DEFAULT_CAPACITY
        };
        self.table = (0..n).map(|_| Bin::default()).collect();
        self.size_ctl = (n - (n >> 2)) as i32;
    }

    /// Java `ConcurrentHashMap.addCount` (single-threaded).
    fn add_count(&mut self, x: i64, check: i32) {
        self.count += x;
        if check >= 0 {
            while self.count >= self.size_ctl as i64
                && !self.table.is_empty()
                && (self.table.len() as i32) < MAXIMUM_CAPACITY
            {
                self.transfer();
            }
        }
    }

    /// Java `ConcurrentHashMap.treeifyBin`.
    fn treeify_bin(&mut self, index: usize) {
        let n = self.table.len();
        if n < MIN_TREEIFY_CAPACITY {
            self.try_presize((n << 1) as i32);
        } else if !self.table[index].nodes.is_empty() && !self.table[index].is_tree {
            self.table[index].is_tree = true;
        }
    }

    /// Java `ConcurrentHashMap.tryPresize` (table already initialised).
    fn try_presize(&mut self, size: i32) {
        let c = if size >= (MAXIMUM_CAPACITY >> 1) {
            MAXIMUM_CAPACITY
        } else {
            table_size_for(size + (size >> 1) + 1)
        };
        loop {
            let sc = self.size_ctl;
            let n = self.table.len() as i32;
            if c <= sc || n >= MAXIMUM_CAPACITY {
                break;
            }
            self.transfer();
        }
    }

    /// Java `ConcurrentHashMap.transfer` with one thread; ends with
    /// `sizeCtl = (n << 1) - (n >>> 1)`.
    fn transfer(&mut self) {
        let n = self.table.len();
        let mut next: Vec<Bin<K, V>> = (0..n << 1).map(|_| Bin::default()).collect();
        let old = std::mem::take(&mut self.table);
        for (i, bin) in old.into_iter().enumerate() {
            if bin.nodes.is_empty() {
                continue;
            }
            if !bin.is_tree {
                let nodes = bin.nodes;
                let mut run_bit = nodes[0].hash as usize & n;
                let mut last_run = 0;
                for (j, p) in nodes.iter().enumerate().skip(1) {
                    let b = p.hash as usize & n;
                    if b != run_bit {
                        run_bit = b;
                        last_run = j;
                    }
                }
                let mut nodes = nodes;
                let run: Vec<Node<K, V>> = nodes.split_off(last_run);
                let mut ln: Vec<Node<K, V>> = Vec::new();
                let mut hn: Vec<Node<K, V>> = Vec::new();
                if run_bit == 0 {
                    ln = run;
                } else {
                    hn = run;
                }
                // `ln = new Node<K,V>(ph, pk, pv, ln)`: each earlier node is prepended.
                for p in nodes {
                    if p.hash as usize & n == 0 {
                        ln.insert(0, p);
                    } else {
                        hn.insert(0, p);
                    }
                }
                next[i] = Bin {
                    nodes: ln,
                    is_tree: false,
                };
                next[i + n] = Bin {
                    nodes: hn,
                    is_tree: false,
                };
            } else {
                let mut lo = Vec::new();
                let mut hi = Vec::new();
                for e in bin.nodes {
                    if e.hash as usize & n == 0 {
                        lo.push(e);
                    } else {
                        hi.push(e);
                    }
                }
                let lc = lo.len();
                let hc = hi.len();
                next[i] = Bin {
                    is_tree: lc > UNTREEIFY_THRESHOLD,
                    nodes: lo,
                };
                next[i + n] = Bin {
                    is_tree: hc > UNTREEIFY_THRESHOLD,
                    nodes: hi,
                };
            }
        }
        self.table = next;
        self.size_ctl = ((n << 1) - (n >> 1)) as i32;
    }
}

impl<K: JavaHashCode + Eq, V> Default for JavaConcurrentHashMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

/// The iteration order of a `java.util.HashMap` (or of a `java.util.HashSet`, which is a
/// `HashMap` of its elements) made by `new HashMap<>()` and filled by `put` in the order of
/// `entries`. A later put of an equal key replaces the value in place.
///
/// PORT: java-hash-order. The shared port of `java.util.HashMap` (`blaze_util::java_hash_map`,
/// JDK 25, tree bins included); equal-hash keys in a tree bin are ordered by the keys'
/// [`JavaHashCode::java_compare_comparable`] and [`JavaHashCode::java_class_name`].
// Java (JDK): java/util/HashMap.java HashMap.putVal
pub fn java_hash_map_order<K: JavaHashCode + Eq, V>(entries: Vec<(K, V)>) -> Vec<(K, V)> {
    blaze_util::java_hash_map::java_hash_map_order_with(
        DEFAULT_CAPACITY,
        entries,
        |k| k.java_hash_code(),
        |a, b| a.java_compare_comparable(b),
        |k| k.java_class_name().to_owned(),
    )
}

/// The iteration order of a `java.util.HashSet` made by `new HashSet<>()` and filled by `add`
/// in the order of `elements` (an `add` of an element already present changes nothing). See
/// [`java_hash_map_order`].
// Java (JDK): java/util/HashSet.java HashSet.add
pub fn java_hash_set_order<K: JavaHashCode + Eq>(elements: Vec<K>) -> Vec<K> {
    java_hash_map_order(elements.into_iter().map(|k| (k, ())).collect())
        .into_iter()
        .map(|(k, ())| k)
        .collect()
}

/// The table length of a `new HashMap<>(initialCapacity)` once its first entry is put
/// (`HashMap.tableSizeFor(initialCapacity)`).
// Java (JDK): java/util/HashMap.java HashMap.tableSizeFor
pub fn java_hash_map_table_size_for(initial_capacity: i32) -> usize {
    table_size_for(initial_capacity) as usize
}

/// [`java_hash_map_order`] for a map whose table starts with `table_size` slots (a power of
/// two: 16 for `new HashMap<>()`, [`java_hash_map_table_size_for`]`(c)` for
/// `new HashMap<>(c)`), with the keys' Java `hashCode()` given by `hash_code`. The keys are of
/// one Java class that is not `Comparable`: two of them with equal hash codes in a tree bin are
/// ordered by identity hash codes, for which the shared port uses its stand-in (PORT:
/// java-identity-hash, root's ruling 2026-12-04).
// Java (JDK): java/util/HashMap.java HashMap.putVal
pub fn java_hash_map_order_by<K: PartialEq, V>(
    table_size: usize,
    entries: Vec<(K, V)>,
    hash_code: impl Fn(&K) -> i32,
) -> Vec<(K, V)> {
    blaze_util::java_hash_map::java_hash_map_order_with(
        table_size,
        entries,
        hash_code,
        |_, _| None,
        |_| String::new(),
    )
}

/// [`java_hash_map_order_by`] for keys of classes that are not `Comparable`, of possibly several
/// classes: `class_name` is each key's `getClass().getName()`, which `tieBreakOrder` compares
/// first for two keys with equal hash codes in a tree bin (keys of one class then go by the
/// identity stand-in, PORT: java-identity-hash, root's ruling 2026-12-04).
// Java (JDK): java/util/HashMap.java HashMap.putVal
pub fn java_hash_map_order_by_class<K: PartialEq, V>(
    table_size: usize,
    entries: Vec<(K, V)>,
    hash_code: impl Fn(&K) -> i32,
    class_name: impl Fn(&K) -> &'static str,
) -> Vec<(K, V)> {
    blaze_util::java_hash_map::java_hash_map_order_with(
        table_size,
        entries,
        hash_code,
        |_, _| None,
        |k| class_name(k).to_owned(),
    )
}

#[cfg(test)]
mod java_hash_map_tests {
    use super::*;

    #[derive(PartialEq, Eq, Debug, Clone)]
    struct H(i32, &'static str);

    impl JavaHashCode for H {
        fn java_hash_code(&self) -> i32 {
            self.0
        }
    }

    // java.util.HashMap: "a".hashCode() = 97 -> bin 1, "b" = 98 -> bin 2, "q" = 113 -> bin 1 of
    // a 16-slot table; iteration walks the bins in index order and each bin in insertion order.
    #[test]
    fn small_string_map_iterates_by_bucket() {
        let order = java_hash_map_order(vec![
            ("q".to_owned(), 1),
            ("b".to_owned(), 2),
            ("a".to_owned(), 3),
        ]);
        let keys: Vec<&str> = order.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, vec!["q", "a", "b"]);
    }

    // HashSet.add of a present element changes nothing; the set iterates by bin.
    #[test]
    fn hash_set_order_ignores_repeated_adds() {
        let order = java_hash_set_order(vec![H(18, "c"), H(1, "a"), H(18, "c"), H(17, "b")]);
        let names: Vec<&str> = order.iter().map(|k| k.1).collect();
        // Bins: 18 & 15 = 2, 1 & 15 = 1, 17 & 15 = 1.
        assert_eq!(names, vec!["a", "b", "c"]);
    }

    // HashMap.resize: the 13th entry of a 16-slot table (threshold 12) doubles it; hash 16
    // moves from bin 0 to bin 16, so it now iterates after the entries of bins 1..15.
    #[test]
    fn resize_splits_bins_keeping_relative_order() {
        let mut entries = vec![
            (H(16, "sixteen"), ()),
            (H(0, "zero"), ()),
            (H(32, "32"), ()),
        ];
        let fillers = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10"];
        for (i, f) in fillers.iter().enumerate() {
            entries.push((H(i as i32 + 1, f), ()));
        }
        assert_eq!(entries.len(), 13);
        let names: Vec<&str> = java_hash_map_order(entries)
            .into_iter()
            .map(|(k, ())| k.1)
            .collect();
        let mut expected = vec!["zero", "32"];
        expected.extend(fillers);
        expected.push("sixteen");
        assert_eq!(names, expected);
    }

    // `new HashMap<>(3)`: tableSizeFor(3) = 4 slots, threshold 3.
    #[test]
    fn initial_capacity_sets_the_table_length() {
        assert_eq!(java_hash_map_table_size_for(3), 4);
        assert_eq!(java_hash_map_table_size_for(2), 2);
        let order = java_hash_map_order_by(
            java_hash_map_table_size_for(3),
            vec![(H(6, "six"), ()), (H(5, "five"), ()), (H(2, "two"), ())],
            |k| k.java_hash_code(),
        );
        // Bins of a 4-slot table: 6 & 3 = 2, 5 & 3 = 1, 2 & 3 = 2.
        let names: Vec<&str> = order.into_iter().map(|(k, ())| k.1).collect();
        assert_eq!(names, vec!["five", "six", "two"]);
    }

    /// `H` as a key of the shared table (a wrapper, so that `H` keeps one `java_hash_code`).
    #[derive(PartialEq, Eq, Debug, Clone)]
    struct TableKey(H);

    impl blaze_util::java_hash_map::JavaHashKey for TableKey {
        fn java_hash_code(&self) -> i32 {
            self.0.0
        }

        fn compare_comparable(&self, _other: &Self) -> Option<std::cmp::Ordering> {
            None
        }

        fn java_class_name(&self) -> &str {
            ""
        }
    }

    /// 25 keys in distinct bins grow the table to 64 slots (16 -> 32 at the 13th put, 32 -> 64
    /// at the 25th); then nine keys with one hash code collide in bin 63, which becomes a tree
    /// bin at the ninth.
    fn fillers_then_nine_equal_hashes() -> Vec<(H, ())> {
        let mut entries: Vec<(H, ())> = (0..25).map(|i| (H(i, "filler"), ())).collect();
        for name in ["a", "b", "c", "d", "e", "f", "g", "h", "i"] {
            entries.push((H(63 + 64, name), ()));
        }
        entries
    }

    /// Two keys of one class that is not `Comparable`, with equal hash codes in a tree bin: Java
    /// breaks the tie by class name, then by `System.identityHashCode` (JDK 25.0.1
    /// java/util/HashMap.java:2059 `TreeNode.tieBreakOrder`). The shared port uses its identity
    /// stand-in (PORT: java-identity-hash, blaze_util::java_class::identity_hash_code_of_address;
    /// root's ruling 2026-12-04: any consistent value gives an order a real Bazel run could
    /// produce), so the order inside the bin is one of the orders Java could print, chosen by the
    /// stand-in. What does not depend on it: the other bins keep Java's order, the tree bin is
    /// last (bin 63) and holds each colliding key once, a table iterates the same way twice, and
    /// every key is found again by lookup after treeification.
    ///
    /// PORT: root's ruling 2026-12-13 named a second assertion, "the same order on a second map
    /// built from the same entries in the same insertion order". The stand-in is derived from
    /// the node's address at insertion (`JavaHashTable::fresh_identity`, an XOR of address bits,
    /// across the node vector's reallocations), so a second map holds the same order only when
    /// the allocator hands out the same addresses. Root withdrew that assertion the same day:
    /// Java's own order for such keys goes by `identityHashCode` and differs between two maps too.
    // Java (JDK): java/util/HashMap.java HashMap.TreeNode.tieBreakOrder
    #[test]
    fn equal_hashes_of_a_class_that_is_not_comparable_go_by_the_identity_stand_in() {
        let entries = fillers_then_nine_equal_hashes();
        let names: Vec<&str> = java_hash_map_order(entries.clone())
            .into_iter()
            .map(|(k, ())| k.1)
            .collect();
        assert_eq!(names.len(), 34);
        assert_eq!(&names[..25], &["filler"; 25][..]);
        let mut in_tree_bin: Vec<&str> = names[25..].to_vec();
        in_tree_bin.sort_unstable();
        assert_eq!(in_tree_bin, ["a", "b", "c", "d", "e", "f", "g", "h", "i"]);

        let mut table = blaze_util::java_hash_map::JavaHashTable::new();
        for (key, ()) in entries.iter().cloned() {
            table.put(TableKey(key), ());
        }
        let first: Vec<H> = table.keys().map(|k| k.0.clone()).collect();
        let second: Vec<H> = table.keys().map(|k| k.0.clone()).collect();
        assert_eq!(first, second);
        assert_eq!(first.len(), 34);
        let fillers: Vec<i32> = first[..25].iter().map(|k| k.0).collect();
        assert_eq!(fillers, (0..25).collect::<Vec<i32>>());
        for (key, ()) in entries {
            let key = TableKey(key);
            assert!(
                table.contains_key(&key),
                "{key:?} not found after treeification"
            );
            assert_eq!(table.get(&key), Some(&()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(PartialEq, Eq, Debug, Clone)]
    struct H(i32, &'static str);

    impl JavaHashCode for H {
        fn java_hash_code(&self) -> i32 {
            self.0
        }
    }

    #[test]
    fn table_size_for_matches_java() {
        assert_eq!(table_size_for(0), 1);
        assert_eq!(table_size_for(1), 1);
        assert_eq!(table_size_for(2), 2);
        assert_eq!(table_size_for(3), 4);
        assert_eq!(table_size_for(17), 32);
        assert_eq!(table_size_for(49), 64);
    }

    #[test]
    fn string_hash_code_matches_java() {
        assert_eq!(java_internal_string_hash_code(""), 0);
        assert_eq!(java_internal_string_hash_code("abc"), 96354);
        assert_eq!(
            java_internal_string_hash_code("polygenelubricants"),
            i32::MIN
        );
    }

    // Oracle (docs/research/07-byte-strings.md 2.3): Starlark `hash("é")` = 6214 and
    // `hash("🐷")` = 7307286, `String.hashCode` over the Latin-1 chars of the internal string.
    #[test]
    fn string_hash_code_of_internal_strings_matches_java() {
        assert_eq!(java_internal_string_hash_code("\u{c3}\u{a9}"), 6214);
        assert_eq!(
            java_internal_string_hash_code("\u{f0}\u{9f}\u{90}\u{b7}"),
            7307286
        );
        // "\377" is the one char U+00FF.
        assert_eq!(java_internal_string_hash_code("\u{ff}"), 255);
    }

    #[test]
    fn small_map_resizes_like_java() {
        // new ConcurrentHashMap<>(1, 0.75f): table of 2 slots, sizeCtl 2 after init.
        let mut m: JavaConcurrentHashMap<H, ()> = JavaConcurrentHashMap::with_capacity(1, 0.75, 1);
        assert!(m.put_if_absent(H(1, "a"), ()));
        assert_eq!(m.table.len(), 2);
        assert!(m.put_if_absent(H(3, "b"), ()));
        // count 2 >= sizeCtl 2: resize to 4 (sizeCtl 3).
        assert_eq!(m.table.len(), 4);
        assert_eq!(m.size_ctl, 3);
        assert!(!m.put_if_absent(H(3, "b"), ()));
        let keys: Vec<_> = m.keys().map(|k| k.1).collect();
        assert_eq!(keys, vec!["a", "b"]);
    }

    #[test]
    fn transfer_reverses_nodes_before_last_run() {
        // Default table of 16 slots, sizeCtl 12: the 12th insertion doubles the table. Bin 0
        // holds hashes 0, 32, 16; 16 moves to bin 16 (lastRun), 0 and 32 are prepended in turn.
        let mut m: JavaConcurrentHashMap<H, ()> = JavaConcurrentHashMap::new();
        m.put(H(0, "a"), ());
        m.put(H(32, "b"), ());
        m.put(H(16, "c"), ());
        let fillers = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9"];
        for (i, f) in fillers.iter().enumerate() {
            m.put(H(i as i32 + 1, f), ());
        }
        assert_eq!(m.table.len(), 32);
        let keys: Vec<_> = m.keys().map(|k| k.1).collect();
        let mut expected = vec!["b", "a"];
        expected.extend(fillers);
        expected.push("c");
        assert_eq!(keys, expected);
    }
}
