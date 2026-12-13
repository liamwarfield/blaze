// Prints what the running JDK's java.net.URI and java.net.URLDecoder do with each input line
// (see `run help`). No JDK source is copied here; this only calls the public API.
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.net.URI;
import java.net.URISyntaxException;
import java.net.URLDecoder;
import java.nio.charset.StandardCharsets;

public class UriProbe {
  // \s space, \t tab, \n newline, \\ backslash, \\uXXXX
  static String unescape(String s) {
    StringBuilder b = new StringBuilder();
    for (int i = 0; i < s.length(); i++) {
      char c = s.charAt(i);
      if (c != '\\' || i + 1 >= s.length()) { b.append(c); continue; }
      char d = s.charAt(++i);
      switch (d) {
        case 's': b.append(' '); break;
        case 't': b.append('\t'); break;
        case 'n': b.append('\n'); break;
        case '\\': b.append('\\'); break;
        case 'u': b.append((char) Integer.parseInt(s.substring(i + 1, i + 5), 16)); i += 4; break;
        default: b.append('\\').append(d);
      }
    }
    return b.toString();
  }

  static String show(String s) {
    if (s == null) return "null";
    StringBuilder b = new StringBuilder("[");
    for (char c : s.toCharArray()) {
      if (c == ' ') b.append("\\s");
      else if (c == '\t') b.append("\\t");
      else if (c == '\n') b.append("\\n");
      else if (c < 0x20 || c > 0x7e) b.append(String.format("\\u%04x", (int) c));
      else b.append(c);
    }
    return b.append("]").toString();
  }

  static String nul(String s) { return s.equals("null") ? null : s; }

  public static void main(String[] args) throws Exception {
    System.out.println("java.runtime.version=" + System.getProperty("java.runtime.version"));
    BufferedReader r = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
    String line;
    while ((line = r.readLine()) != null) {
      if (line.isEmpty() || line.startsWith("#")) continue;
      int sp = line.indexOf(' ');
      String op = line.substring(0, sp);
      String arg = unescape(line.substring(sp + 1));
      String out;
      try {
        switch (op) {
          case "uri": {
            URI u = new URI(arg);
            out = "ok host=" + show(u.getHost()) + " authority=" + show(u.getRawAuthority())
                + " path=" + show(u.getRawPath());
            break;
          }
          case "uri7": {
            // scheme|userInfo|host|port|path|query|fragment, "null" for null
            String[] f = arg.split("\\|", -1);
            URI u = new URI(nul(f[0]), nul(f[1]), nul(f[2]), Integer.parseInt(f[3]), nul(f[4]),
                nul(f[5]), nul(f[6]));
            out = "ok " + show(u.toString());
            break;
          }
          case "path":
            out = "ok " + show(new URI(arg).getPath());
            break;
          case "blank":
            out = "ok " + arg.isBlank();
            break;
          case "dec":
            out = "ok " + show(URLDecoder.decode(arg, "UTF-8"));
            break;
          default:
            out = "bad op";
        }
      } catch (URISyntaxException e) {
        out = "URISyntaxException index=" + e.getIndex() + " input=" + show(e.getInput())
            + " message=" + show(e.getMessage());
      } catch (Exception e) {
        out = e.getClass().getName() + " message=" + show(e.getMessage());
      }
      System.out.println(op + " " + show(arg) + " => " + out);
    }
  }
}
