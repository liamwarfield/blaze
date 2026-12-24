// Prints sequences of java.util.Random and Collections.shuffle(List, Random) on the JDK it runs
// on, as expected values for crates/blaze_util/src/java_random.rs. See `record help`.
//
// One line per row, tab-separated, the first cell naming the row:
//   seed S nextInt               then 20 values
//   seed S nextIntBound B        then 20 values
//   seed S nextBoolean           then 20 values (true/false)
//   seed S nextLong              then 20 values
//   seed S nextDoubleBits        then 20 values, each Double.doubleToRawLongBits of nextDouble()
//   seed S nextBytes L           then L values (signed bytes)
//   seed S shuffle N             then the shuffled list [0..N)
//   seed S setSeed T nextInt     then 5 values, after 3 draws and setSeed(T)
//   badBound B                   then the class and the message of what nextInt(B) throws
// Every row starts from a fresh Random(S).
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Random;

public class JavaRandomRecord {
  static final long[] SEEDS = {0L, 1L, 42L, 88L, -1L, Long.MIN_VALUE, Long.MAX_VALUE};
  static final int[] BOUNDS = {1, 2, 7, 16, 100, 1 << 30, (1 << 30) + 1, Integer.MAX_VALUE};
  static final int[] SHUFFLE_SIZES = {0, 1, 2, 5, 10, 30, 100};
  static final int COUNT = 20;

  static void row(String head, List<String> cells) {
    StringBuilder sb = new StringBuilder(head);
    for (String c : cells) {
      sb.append('\t').append(c);
    }
    System.out.println(sb);
  }

  public static void main(String[] args) {
    for (long s : SEEDS) {
      String seed = "seed\t" + s;
      List<String> out = new ArrayList<>();
      Random r = new Random(s);
      for (int i = 0; i < COUNT; i++) out.add(Integer.toString(r.nextInt()));
      row(seed + "\tnextInt", out);

      for (int b : BOUNDS) {
        out = new ArrayList<>();
        r = new Random(s);
        for (int i = 0; i < COUNT; i++) out.add(Integer.toString(r.nextInt(b)));
        row(seed + "\tnextIntBound\t" + b, out);
      }

      out = new ArrayList<>();
      r = new Random(s);
      for (int i = 0; i < COUNT; i++) out.add(Boolean.toString(r.nextBoolean()));
      row(seed + "\tnextBoolean", out);

      out = new ArrayList<>();
      r = new Random(s);
      for (int i = 0; i < COUNT; i++) out.add(Long.toString(r.nextLong()));
      row(seed + "\tnextLong", out);

      out = new ArrayList<>();
      r = new Random(s);
      for (int i = 0; i < COUNT; i++) {
        out.add(Long.toString(Double.doubleToRawLongBits(r.nextDouble())));
      }
      row(seed + "\tnextDoubleBits", out);

      for (int len = 0; len <= 9; len++) {
        out = new ArrayList<>();
        r = new Random(s);
        byte[] bytes = new byte[len];
        r.nextBytes(bytes);
        for (byte x : bytes) out.add(Byte.toString(x));
        row(seed + "\tnextBytes\t" + len, out);
      }

      for (int n : SHUFFLE_SIZES) {
        List<Integer> list = new ArrayList<>();
        for (int i = 0; i < n; i++) list.add(i);
        Collections.shuffle(list, new Random(s));
        out = new ArrayList<>();
        for (int x : list) out.add(Integer.toString(x));
        row(seed + "\tshuffle\t" + n, out);
      }

      out = new ArrayList<>();
      r = new Random(s);
      r.nextInt();
      r.nextInt();
      r.nextInt();
      r.setSeed(7L);
      for (int i = 0; i < 5; i++) out.add(Integer.toString(r.nextInt()));
      row(seed + "\tsetSeed\t7\tnextInt", out);
    }
    for (int b : new int[] {0, -1}) {
      List<String> out = new ArrayList<>();
      try {
        out.add("returned");
        out.add(Integer.toString(new Random(0).nextInt(b)));
      } catch (RuntimeException e) {
        out.clear();
        out.add(e.getClass().getName());
        out.add(e.getMessage());
      }
      row("badBound\t" + b, out);
    }
  }
}
