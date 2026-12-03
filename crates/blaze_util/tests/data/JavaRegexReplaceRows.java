// Generates the rows of crates/blaze_util/tests/java_regex_replace_test.rs from
// java.util.regex.Matcher.replaceFirst.
//
// Run (JDK 25, the JDK embedded in Bazel 9.3.2):
//   javac --release 11 -encoding UTF-8 -d out JavaRegexReplaceRows.java
//   java -cp out JavaRegexReplaceRows > rows.txt
// and paste the output between the ROWS markers of the test.
//
// Each row: (pattern, input, replacement, expectation). The expectation is Ok(replaceFirst
// result) or Err(the exception's toString()).
import java.util.regex.Pattern;

public class JavaRegexReplaceRows {
  static String rs(String s) {
    StringBuilder b = new StringBuilder("\"");
    s.codePoints()
        .forEach(
            c -> {
              if (c == '\\') b.append("\\\\");
              else if (c == '"') b.append("\\\"");
              else if (c >= 0x20 && c < 0x7f) b.append((char) c);
              else b.append(String.format("\\u{%x}", c));
            });
    return b.append("\"").toString();
  }

  static void r(String p, String in, String replacement) {
    String expect;
    try {
      expect = "Ok(" + rs(Pattern.compile(p).matcher(in).replaceFirst(replacement)) + ")";
    } catch (RuntimeException e) {
      expect = "Err(" + rs(e.toString()) + ")";
    }
    System.out.println("    (" + rs(p) + ", " + rs(in) + ", " + rs(replacement) + ", " + expect + "),");
  }

  public static void main(String[] a) {
    // --downloader_config rewrites (UrlRewriter: matches(), then replaceFirst).
    r("github.com/(.*)", "github.com/foo/bar/archive/v1.tar.gz", "mirror.example.com/github/$1");
    r("(.*)\\.example\\.com/(.*)", "dl.example.com/x/y.zip", "mirror.local/$1/$2");
    r("(?<host>[^/]+)/(.*)", "example.com/x", "${host}.mirror/$2");
    r("(\\w+)@(\\w+)", "a user@host b", "$2:$1");
    r("x", "abc", "y");
    // Group references.
    r("(a)", "a", "$10");
    r("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)", "abcdefghij", "$10$11");
    r("(a)", "a", "$2");
    r("(a)", "a", "${b}");
    r("(a)", "a", "$");
    r("(a)", "a", "$x");
    r("(a)", "a", "\\$1");
    r("(a)", "a", "x\\");
    r("(a)", "a", "${}");
    r("(?<n>a)", "a", "${n");
    r("(?<n>a)", "a", "${1a}");
    r("(?<n>a)", "a", "${n}${n}");
    r("(a)|b", "b", "[$1]");
    r("(a)?(b)", "b", "[$1][$2]");
    r("(?:(a)|b)+", "ab", "[$1]");
    r("(é)", "xéy", "$1$1");
    r("(😀)", "x😀", "<$1>");
    r("a", "aaa", "$0$0");
    // The backtracking engine: lookaround, backreferences, atomic groups.
    r("(?<=a)b(?=c)", "abc", "[$0]");
    r("(a)(?:b)\\1", "zaba", "<$1>");
    r("(?<x>a)\\k<x>", "baa", "${x}!");
    r("(?>a+)(b)", "aab", "$1");
    r("(?<=x|yz)(a)", "yza", "[$1]");
  }
}
