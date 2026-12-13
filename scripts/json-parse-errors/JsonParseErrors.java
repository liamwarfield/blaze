import java.lang.reflect.InvocationTargetException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;

// Runs each case of crates/blaze_protos/tests/data/json_parse_errors/cases.txt through
// JsonFormat.parser() (and .ignoringUnknownFields()) of the oracle's server jar and prints
//   <type>\t<json>\t<0|1>\tok\t<printer().omittingInsignificantWhitespace() of the result>
//   <type>\t<json>\t<0|1>\terr\t<InvalidProtocolBufferException.getMessage()>
//   <type>\t<json>\t<0|1>\tthrow\t<any other Throwable.toString()>
// Reflection only: the jar's classes are version 65 and the javac on this machine is 11.
public class JsonParseErrors {
  static String className(String type) {
    switch (type) {
      case "TestSummary":
      case "ActionExecuted":
      case "File":
        return "com.google.devtools.build.lib.buildeventstream.BuildEventStreamProtos$" + type;
      default:
        return "com.google.protobuf." + type;
    }
  }

  static String esc(String s) {
    return s.replace("\\", "\\\\").replace("\n", "\\n").replace("\t", "\\t");
  }

  static String bits(double d) {
    return Long.toHexString(Double.doubleToRawLongBits(d));
  }

  // `doubles`: for each line of the file, Double.parseDouble (and the float it casts to) and
  // new BigDecimal(..).doubleValue(), as raw bits, or "E" and the exception's text.
  static void doubles(String file) throws Exception {
    for (String s : Files.readAllLines(Paths.get(file), StandardCharsets.UTF_8)) {
      String a;
      try {
        double d = Double.parseDouble(s);
        a = bits(d) + "\t" + Integer.toHexString(Float.floatToRawIntBits((float) d));
      } catch (RuntimeException e) {
        a = "E\t" + esc(e.toString());
      }
      String b;
      try {
        b = bits(new java.math.BigDecimal(s).doubleValue());
      } catch (RuntimeException e) {
        b = "E";
      }
      System.out.println(s + "\t" + a + "\t" + b);
    }
  }

  public static void main(String[] args) throws Exception {
    if (args[0].equals("doubles")) {
      doubles(args[1]);
      return;
    }
    Class<?> jf = Class.forName("com.google.protobuf.util.JsonFormat");
    Class<?> parserClass = Class.forName("com.google.protobuf.util.JsonFormat$Parser");
    Class<?> printerClass = Class.forName("com.google.protobuf.util.JsonFormat$Printer");
    Class<?> builderIface = Class.forName("com.google.protobuf.Message$Builder");
    Class<?> mob = Class.forName("com.google.protobuf.MessageOrBuilder");
    Class<?> ipbe = Class.forName("com.google.protobuf.InvalidProtocolBufferException");
    Object printer = jf.getMethod("printer").invoke(null);
    printer = printerClass.getMethod("omittingInsignificantWhitespace").invoke(printer);
    for (String line : Files.readAllLines(Paths.get(args[0]), StandardCharsets.UTF_8)) {
      if (line.isEmpty() || line.startsWith("#")) continue;
      int tab = line.indexOf('\t');
      String type = line.substring(0, tab);
      String json = line.substring(tab + 1);
      for (int ignoring = 0; ignoring < 2; ignoring++) {
        String prefix = type + "\t" + json + "\t" + ignoring + "\t";
        try {
          Object b = Class.forName(className(type)).getMethod("newBuilder").invoke(null);
          Object parser = jf.getMethod("parser").invoke(null);
          if (ignoring == 1) parser = parserClass.getMethod("ignoringUnknownFields").invoke(parser);
          parserClass.getMethod("merge", String.class, builderIface).invoke(parser, json, b);
          Object out = printerClass.getMethod("print", mob).invoke(printer, b);
          System.out.println(prefix + "ok\t" + esc((String) out));
        } catch (InvocationTargetException e) {
          Throwable t = e.getCause();
          if (ipbe.isInstance(t)) {
            System.out.println(prefix + "err\t" + esc(t.getMessage()));
          } else {
            System.out.println(prefix + "throw\t" + esc(t.toString()));
          }
        }
      }
    }
  }
}
