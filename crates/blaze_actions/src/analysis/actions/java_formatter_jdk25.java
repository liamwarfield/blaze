// The program that prints java_formatter_jdk25.txt (the table of java_formatter.rs's test).
// For each format spec on stdin (lines starting with "# " are skipped) it prints the spec, a tab,
// and String.format(spec, "ab", "Cd", "e") in brackets, or the exception's simple class name and
// message; a newline is written as \n and a NUL as \u0000. The first two lines are a header that
// names the runtime.
//
// Regenerate (from this directory, class files outside the source tree):
//   javac -d <dir> java_formatter_jdk25.java
//   cut -f1 java_formatter_jdk25.txt | <the runtime's java> -cp <dir> Fmt > java_formatter_jdk25.txt.new
import java.io.BufferedReader;
import java.io.InputStreamReader;

class Fmt {
  static String esc(String s) {
    return s.replace("\n", "\\n").replace("\u0000", "\\u0000");
  }

  public static void main(String[] a) throws Exception {
    System.out.println("# String.format(spec, \"ab\", \"Cd\", \"e\"): [result] or SimpleClassName: message (\\n and \\u0000 escaped).");
    System.out.println("# Printed by java.runtime.version=" + System.getProperty("java.runtime.version")
        + " (" + System.getProperty("java.vendor") + "), program java_formatter_jdk25.java.");
    BufferedReader r = new BufferedReader(new InputStreamReader(System.in));
    String spec;
    while ((spec = r.readLine()) != null) {
      if (spec.startsWith("# ")) {
        continue;
      }
      try {
        System.out.println(spec + "\t[" + esc(String.format(spec, "ab", "Cd", "e")) + "]");
      } catch (Exception e) {
        System.out.println(spec + "\t" + e.getClass().getSimpleName() + ": " + esc(String.valueOf(e.getMessage())));
      }
    }
  }
}
