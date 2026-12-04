// What `CertificateFactory.getInstance("X.509").generateCertificates(stream)` gives for each file
// of a directory (sorted by name): "<name>\tOK\t<count>" or "<name>\tERR\t<class>\t<message>".
// Used by scripts/remote/cert-factory-probe with the oracle's embedded JDK.
import java.io.FileInputStream;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.security.cert.Certificate;
import java.security.cert.CertificateFactory;
import java.util.Collection;
import java.util.List;
import java.util.stream.Collectors;

public class CertFactoryProbe {
  public static void main(String[] args) throws Exception {
    if (args[0].equals("--curves")) {
      curves();
      return;
    }
    Path dir = Paths.get(args[0]);
    List<Path> files;
    try (var s = Files.list(dir)) {
      files = s.sorted().collect(Collectors.toList());
    }
    for (Path file : files) {
      String name = file.getFileName().toString();
      try (InputStream in = new FileInputStream(file.toFile())) {
        Collection<? extends Certificate> certs =
            CertificateFactory.getInstance("X.509").generateCertificates(in);
        System.out.println(name + "\tOK\t" + certs.size());
      } catch (Exception e) {
        String message = String.valueOf(e.getMessage()).replace("\n", "\\n").replace("\t", "\\t");
        System.out.println(name + "\tERR\t" + e.getClass().getName() + "\t" + message);
      }
    }
  }

  // The named curves `ECParameters.engineInit` accepts (`CurveDB.lookup(oid)`: the keys of
  // CurveDB's private `oidMap`, in its order), each with its field size (what
  // `ECUtil.decodePoint` checks): "<oid>\t<field size>". Needs
  // --add-opens java.base/sun.security.util=ALL-UNNAMED.
  @SuppressWarnings("unchecked")
  static void curves() throws Exception {
    Class<?> curveDb = Class.forName("sun.security.util.CurveDB");
    java.lang.reflect.Field field = curveDb.getDeclaredField("oidMap");
    field.setAccessible(true);
    java.util.Map<String, ?> oidMap = (java.util.Map<String, ?>) field.get(null);
    for (java.util.Map.Entry<String, ?> e : oidMap.entrySet()) {
      java.security.spec.ECParameterSpec spec = (java.security.spec.ECParameterSpec) e.getValue();
      System.out.println(e.getKey() + "\t" + spec.getCurve().getField().getFieldSize());
    }
  }
}
