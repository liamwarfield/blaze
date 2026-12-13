// Prints what the running JDK's Double.parseDouble and Float.parseFloat do with each input line
// (see `run help`). No JDK source is copied here; this only calls the public API.
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;

public class FloatProbe {
  public static void main(String[] args) throws Exception {
    System.out.println("# java.runtime.version=" + System.getProperty("java.runtime.version"));
    BufferedReader in =
        new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
    String line;
    while ((line = in.readLine()) != null) {
      if (line.isEmpty() || line.startsWith("#")) continue;
      String[] p = line.split(" ", 2);
      String op = p[0];
      String s = p.length > 1 ? p[1] : "";
      String shown = s;
      if (op.endsWith("long")) {
        // "<op>long <count> <fill> <prefix> <suffix>": prefix + fill * count + suffix
        String[] q = s.split(" ", -1);
        int count = Integer.parseInt(q[0]);
        s = q[2] + q[1].repeat(count) + q[3];
        shown = q[2] + "<" + q[1] + " x" + count + ">" + q[3] + " (length " + s.length() + ")";
        op = op.substring(0, op.length() - 4);
      }
      String result;
      try {
        if (op.equals("d")) {
          result = "ok " + Long.toHexString(Double.doubleToRawLongBits(Double.parseDouble(s)));
        } else if (op.equals("f")) {
          result = "ok " + Integer.toHexString(Float.floatToRawIntBits(Float.parseFloat(s)));
        } else {
          result = "bad op";
        }
      } catch (NumberFormatException e) {
        result = "NFE " + e.getMessage();
      }
      System.out.println(op + " " + shown + "\t" + result);
    }
  }
}
