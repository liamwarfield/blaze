// Feeds each case's bytes to Gson's com.google.gson.stream.JsonReader exactly as the JSON worker
// protocol builds it (JsonWorkerProtocol.java:45-46: a BufferedReader over an InputStreamReader
// in UTF-8, then setLenient(true)) and prints what each listed reader call returns or throws.
// The Gson classes come from the oracle's A-server.jar (the jar Bazel 9.3.2 runs), so the output
// is Bazel's behaviour at the pin. Only public API is called.
import com.google.gson.stream.JsonReader;
import java.io.BufferedReader;
import java.io.ByteArrayInputStream;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;

public class GsonProbe {
  static byte[] hex(String s) {
    byte[] out = new byte[s.length() / 2];
    for (int i = 0; i < out.length; i++) {
      out[i] = (byte) Integer.parseInt(s.substring(2 * i, 2 * i + 2), 16);
    }
    return out;
  }

  // Java string as printable text: each UTF-16 unit outside printable ASCII as \\uXXXX.
  static String show(String s) {
    if (s == null) return "null";
    StringBuilder b = new StringBuilder("\"");
    for (int i = 0; i < s.length(); i++) {
      char c = s.charAt(i);
      if (c >= 0x20 && c < 0x7f && c != '\\' && c != '"') b.append(c);
      else b.append(String.format("\\u%04x", (int) c));
    }
    return b.append('"').toString();
  }

  public static void main(String[] args) throws Exception {
    BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
    String line;
    while ((line = in.readLine()) != null) {
      if (line.isEmpty() || line.startsWith("#")) continue;
      String[] parts = line.split(" ", 3);
      String name = parts[0];
      String[] ops = parts[1].split(",");
      byte[] bytes = parts.length > 2 ? hex(parts[2].trim()) : new byte[0];
      JsonReader reader =
          new JsonReader(
              new BufferedReader(
                  new InputStreamReader(new ByteArrayInputStream(bytes), StandardCharsets.UTF_8)));
      reader.setLenient(true);
      StringBuilder out = new StringBuilder(name);
      for (String op : ops) {
        out.append(" | ").append(op).append(" -> ");
        try {
          switch (op) {
            case "beginObject": reader.beginObject(); out.append("ok"); break;
            case "endObject": reader.endObject(); out.append("ok"); break;
            case "beginArray": reader.beginArray(); out.append("ok"); break;
            case "endArray": reader.endArray(); out.append("ok"); break;
            case "hasNext": out.append(reader.hasNext()); break;
            case "nextName": out.append(show(reader.nextName())); break;
            case "nextString": out.append(show(reader.nextString())); break;
            case "nextInt": out.append(reader.nextInt()); break;
            case "skipValue": reader.skipValue(); out.append("ok"); break;
            case "getPath": out.append(reader.getPath()); break;
            case "outputBytes": {
              // What WorkerSpawnRunner.java:216 writes for a string (getOutputBytes): UTF-8 bytes.
              byte[] b = reader.nextString().getBytes(StandardCharsets.UTF_8);
              StringBuilder h = new StringBuilder();
              for (byte x : b) h.append(String.format("%02x", x & 0xff));
              out.append(h);
              break;
            }
            default: out.append("unknown op"); break;
          }
        } catch (Exception e) {
          out.append(e.getClass().getName()).append(": ").append(show(e.getMessage()));
          break;
        }
      }
      System.out.println(out);
    }
  }
}
