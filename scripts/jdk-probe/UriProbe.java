// Prints what the running JDK's java.net.URI and java.net.URLDecoder do with each input line,
// and (op `props`) which request head an HttpURLConnection writes for a list of request property
// calls, and (ops `file`, `child`, `delete`) what java.io.File answers (see `run help`). No JDK
// source is copied here; this only calls the public API.
import java.io.BufferedReader;
import java.io.File;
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

  // props: ops separated by ';', fields by '|': add|K|V, set|K|V, get|K. The connection goes to
  // a server socket of this process on the loopback address (Proxy.NO_PROXY), which records the
  // request head up to the empty line and answers 200 with an empty body.
  static String props(String arg) throws Exception {
    try (java.net.ServerSocket ss =
        new java.net.ServerSocket(0, 1, java.net.InetAddress.getLoopbackAddress())) {
      java.net.HttpURLConnection c = (java.net.HttpURLConnection)
          new java.net.URL("http://127.0.0.1:" + ss.getLocalPort() + "/p")
              .openConnection(java.net.Proxy.NO_PROXY);
      StringBuilder gets = new StringBuilder();
      for (String o : arg.split(";")) {
        String[] f = o.split("\\|", -1);
        switch (f[0]) {
          case "add": c.addRequestProperty(f[1], f[2]); break;
          case "set": c.setRequestProperty(f[1], f[2]); break;
          case "get":
            gets.append(" get(").append(f[1]).append(")=").append(show(c.getRequestProperty(f[1])));
            break;
          default: throw new IllegalArgumentException("props op " + f[0]);
        }
      }
      final String[] head = new String[1];
      Thread t = new Thread(() -> {
        try (java.net.Socket s = ss.accept()) {
          java.io.InputStream in = s.getInputStream();
          StringBuilder b = new StringBuilder();
          int ch;
          while ((ch = in.read()) >= 0) {
            b.append((char) ch);
            if (b.length() >= 4 && b.substring(b.length() - 4).equals("\r\n\r\n")) break;
          }
          head[0] = b.toString();
          s.getOutputStream().write(
              "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                  .getBytes(StandardCharsets.ISO_8859_1));
        } catch (Exception e) {
          head[0] = "server: " + e;
        }
      });
      t.start();
      c.setConnectTimeout(5000);
      c.setReadTimeout(5000);
      int code = c.getResponseCode();
      t.join(5000);
      return "ok code=" + code + gets + " head=" + show(head[0]);
    }
  }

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
          case "getters": {
            URI u = new URI(arg);
            out = "ok ssp=" + show(u.getSchemeSpecificPart()) + " userInfo=" + show(u.getUserInfo())
                + " path=" + show(u.getPath()) + " query=" + show(u.getQuery())
                + " fragment=" + show(u.getFragment());
            break;
          }
          case "blank":
            out = "ok " + arg.isBlank();
            break;
          case "props":
            out = props(arg);
            break;
          case "dec":
            out = "ok " + show(URLDecoder.decode(arg, "UTF-8"));
            break;
          case "nfc":
            out = "ok " + show(java.text.Normalizer.normalize(arg, java.text.Normalizer.Form.NFC));
            break;
          case "file": {
            File f = new File(arg);
            out = "ok path=" + show(f.getPath()) + " absolute=" + f.isAbsolute()
                + " parent=" + show(f.getParent()) + " name=" + show(f.getName())
                + " abspath=" + show(f.getAbsolutePath()) + " exists=" + f.exists();
            break;
          }
          case "child": {
            // parent|child, "null" for a null parent
            String[] f = arg.split("\\|", -1);
            File parent = nul(f[0]) == null ? null : new File(f[0]);
            out = "ok path=" + show(new File(parent, f[1]).getPath());
            break;
          }
          case "delete": {
            File f = new File(arg);
            boolean deleted = f.delete();
            out = "ok deleted=" + deleted + " exists=" + f.exists();
            break;
          }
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
