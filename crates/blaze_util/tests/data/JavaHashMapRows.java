// Generates the rows of crates/blaze_util/tests/java_hash_map_test.rs from java.util.HashMap.
//
// Run on the JDK embedded in Bazel 9.3.2 (JDK 25, which has no javac): compile with a javac of
// JDK 11 or later (the source is Java 11), then
//   javac --release 11 -d <dir> crates/blaze_util/tests/data/JavaHashMapRows.java
//   <oracle install base>/embedded_tools/jdk/bin/java -cp <dir> JavaHashMapRows > rows.txt
// and paste the output between the ROWS markers of the test.
//
// Each row: (name, keys, order). A key is (kind, id, hash): kind 'C' is a class Comparable to
// itself (compareTo by id), 'N' a class that is not Comparable, 'S' a String (the id-th string of
// the row's string list; hash is String.hashCode). `order` lists the keys' indexes (into `keys`)
// in the map's iteration order after inserting the keys in order and then removing the keys at
// the indexes `removes` (a row's fourth field) in order.
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Random;

public class JavaHashMapRows {
  static final class C implements Comparable<C> {
    final int id;
    final int hash;

    C(int id, int hash) {
      this.id = id;
      this.hash = hash;
    }

    @Override
    public int hashCode() {
      return hash;
    }

    @Override
    public boolean equals(Object o) {
      return o instanceof C && ((C) o).id == id;
    }

    @Override
    public int compareTo(C o) {
      return Integer.compare(id, o.id);
    }
  }

  static final class N {
    final int id;
    final int hash;

    N(int id, int hash) {
      this.id = id;
      this.hash = hash;
    }

    @Override
    public int hashCode() {
      return hash;
    }

    @Override
    public boolean equals(Object o) {
      return o instanceof N && ((N) o).id == id;
    }
  }

  static final class K {
    final char kind;
    final int id;
    final int hash;
    final Object key;

    K(char kind, int id, int hash, Object key) {
      this.kind = kind;
      this.id = id;
      this.hash = hash;
      this.key = key;
    }
  }

  static void row(String name, List<K> keys, List<String> strings) {
    row(name, keys, strings, new ArrayList<Integer>());
  }

  /** Puts the keys in order, then removes the keys at the indexes `removes`, in order. */
  static void row(String name, List<K> keys, List<String> strings, List<Integer> removes) {
    HashMap<Object, Integer> map = new HashMap<>();
    // Rows named compute_* insert with computeIfAbsent (a key already present keeps its value).
    for (int i = 0; i < keys.size(); i++) {
      final int index = i;
      if (name.startsWith("compute_")) {
        map.computeIfAbsent(keys.get(i).key, k -> index);
      } else {
        map.put(keys.get(i).key, i);
      }
    }
    for (int r : removes) {
      map.remove(keys.get(r).key);
    }
    StringBuilder sb = new StringBuilder();
    sb.append("    (\"").append(name).append("\", &[");
    for (K k : keys) {
      sb.append("('").append(k.kind).append("', ").append(k.id).append(", ").append(k.hash).append("), ");
    }
    sb.append("], &[");
    for (String s : strings) {
      sb.append('"').append(s).append("\", ");
    }
    sb.append("], &[");
    for (int r : removes) {
      sb.append(r).append(", ");
    }
    sb.append("], &[");
    for (Integer v : map.values()) {
      sb.append(v).append(", ");
    }
    sb.append("]),");
    System.out.println(sb);
  }

  static K c(int id, int hash) {
    return new K('C', id, hash, new C(id, hash));
  }

  static K n(int id, int hash) {
    return new K('N', id, hash, new N(id, hash));
  }

  public static void main(String[] args) {
    // One bin: distinct hashes sharing the low bits. treeifyBin resizes 16 -> 32 -> 64, then
    // treeifies; later keys go through putTreeVal.
    for (int count : new int[] {9, 12, 20, 40}) {
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < count; i++) {
        keys.add(c(i, (i * 37 % count) << 8));
      }
      row("one_bin_comparable_" + count, keys, new ArrayList<String>());
      List<K> nkeys = new ArrayList<>();
      for (int i = 0; i < count; i++) {
        nkeys.add(n(i, (i * 37 % count) << 8));
      }
      row("one_bin_not_comparable_" + count, nkeys, new ArrayList<String>());
    }
    // Equal full hashes, Comparable keys inserted out of order: compareComparables decides.
    for (int count : new int[] {9, 16, 33}) {
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < count; i++) {
        keys.add(c((i * 7919) % 101, 0x40));
      }
      row("equal_hashes_comparable_" + count, keys, new ArrayList<String>());
    }
    // A mix of one class and another with equal hashes: tieBreakOrder by class name.
    {
      List<K> keys = new ArrayList<>();
      // One N among C keys of the same hash: N against C is ordered by class name (N has no
      // Comparable class; compareComparables of a C against an N is 0). Two N keys never share a
      // hash (that would be an identity-hash tie-break).
      for (int i = 0; i < 12; i++) {
        keys.add(i == 5 ? n(i, 0x100) : c(i, 0x100));
      }
      row("mixed_classes", keys, new ArrayList<String>());
    }
    // Tree bins split by resizes (bit 6 and 7 of the hash vary), with other keys filling the map.
    {
      Random r = new Random(1);
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < 300; i++) {
        int hash = (i % 3 == 0) ? (((i / 3) << 12) | ((i & 3) << 6)) : r.nextInt();
        keys.add(c(i, hash));
      }
      row("splits_with_fill", keys, new ArrayList<String>());
    }
    // Random hashes in a big map, with deliberate collisions.
    for (int seed : new int[] {7, 11}) {
      Random r = new Random(seed);
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < 500; i++) {
        int hash = r.nextBoolean() ? (r.nextInt(16) << 16) | 5 : r.nextInt();
        keys.add(c(i, hash));
      }
      row("random_collisions_" + seed, keys, new ArrayList<String>());
    }
    // Removals from tree bins: unlinking, rebalancing (balanceDeletion), moving the new root to
    // the front, and untreeifying a tree that became too small.
    for (int count : new int[] {16, 40}) {
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < count; i++) {
        keys.add(c(i, (i * 37 % count) << 8));
      }
      List<Integer> removes = new ArrayList<>();
      for (int i = 0; i < count - 3; i += 2) {
        removes.add((i * 13) % count);
      }
      row("removes_one_bin_" + count, keys, new ArrayList<String>(), removes);
    }
    // computeIfAbsent: new keys at the head of a list bin, the resize before the insertion.
    for (int count : new int[] {9, 12, 20, 40}) {
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < count; i++) {
        keys.add(c(i, (i * 37 % count) << 8));
      }
      row("compute_one_bin_comparable_" + count, keys, new ArrayList<String>());
      List<K> nkeys = new ArrayList<>();
      for (int i = 0; i < count; i++) {
        nkeys.add(n(i, (i * 37 % count) << 8));
      }
      row("compute_one_bin_not_comparable_" + count, nkeys, new ArrayList<String>());
    }
    for (int seed : new int[] {7, 11}) {
      Random r = new Random(seed);
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < 300; i++) {
        int hash = r.nextBoolean() ? (r.nextInt(16) << 16) | 5 : r.nextInt();
        keys.add(c(i, hash));
      }
      row("compute_random_collisions_" + seed, keys, new ArrayList<String>());
    }
    {
      // Keys added again: the first value stays.
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < 60; i++) {
        int id = (i * 7) % 23;
        keys.add(c(id, (id % 5) << 6));
      }
      row("compute_repeated_keys", keys, new ArrayList<String>());
    }
    // Strings with equal hash codes ("Aa" and "BB" both hash to 2112).
    {
      List<String> strings = new ArrayList<>();
      String[] parts = {"Aa", "BB"};
      for (int a = 0; a < 2; a++)
        for (int b = 0; b < 2; b++)
          for (int c = 0; c < 2; c++)
            for (int d = 0; d < 2; d++) strings.add(parts[a] + parts[b] + parts[c] + parts[d]);
      // Insert in a scrambled order.
      List<K> keys = new ArrayList<>();
      for (int i = 0; i < strings.size(); i++) {
        int j = (i * 5) % strings.size();
        keys.add(new K('S', j, strings.get(j).hashCode(), strings.get(j)));
      }
      row("strings_equal_hashes", keys, strings);
    }
  }
}
