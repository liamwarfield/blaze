// Writes the resolved features of the descriptors in the oracle's A-server.jar, for the files
// named in a list, as `scripts/descriptor-features/record` documents. Reflection only: the
// server jar's classes are newer than the javac on this machine reads.
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Enumeration;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;

public class DescriptorFeatures {
  static Object call(Object o, String name) throws Exception {
    Method m = o.getClass().getMethod(name);
    m.setAccessible(true);
    return m.invoke(o);
  }

  static List<?> list(Object o, String name) throws Exception {
    return (List<?>) call(o, name);
  }

  static String field(Object f) throws Exception {
    boolean isEnum = call(f, "getType").toString().equals("ENUM");
    return call(f, "getFullName")
        + "\tpresence=" + call(f, "hasPresence")
        + "\trequired=" + call(f, "isRequired")
        + "\tpacked=" + call(f, "isPacked")
        + "\tclosed=" + (isEnum ? call(f, "legacyEnumFieldTreatedAsClosed") : "-");
  }

  static void walk(Object msg, TreeSet<String> out) throws Exception {
    for (Object f : list(msg, "getFields")) out.add("F\t" + field(f));
    for (Object x : list(msg, "getExtensions")) out.add("X\t" + field(x));
    for (Object e : list(msg, "getEnumTypes")) out.add("E\t" + call(e, "getFullName") + "\tclosed=" + call(e, "isClosed"));
    for (Object n : list(msg, "getNestedTypes")) walk(n, out);
  }

  static void collect(Object file, Map<String, Object> files) throws Exception {
    String name = (String) call(file, "getName");
    if (files.containsKey(name)) return;
    files.put(name, file);
    for (Object d : list(file, "getDependencies")) collect(d, files);
  }

  public static void main(String[] args) throws Exception {
    List<String> wanted = Files.readAllLines(Paths.get(args[1]), StandardCharsets.UTF_8);
    Map<String, Object> files = new HashMap<>();
    ClassLoader cl = DescriptorFeatures.class.getClassLoader();
    try (JarFile jar = new JarFile(args[0])) {
      Enumeration<JarEntry> entries = jar.entries();
      while (entries.hasMoreElements()) {
        String n = entries.nextElement().getName();
        if (!n.endsWith(".class") || n.contains("$") || n.contains("-")) continue;
        String cn = n.substring(0, n.length() - 6).replace('/', '.');
        try {
          Class<?> c = Class.forName(cn, false, cl);
          Method m = c.getMethod("getDescriptor");
          if (!Modifier.isStatic(m.getModifiers())
              || !m.getReturnType().getName().equals("com.google.protobuf.Descriptors$FileDescriptor")) {
            continue;
          }
          collect(m.invoke(null), files);
        } catch (Throwable t) {
          // not a generated outer class
        }
      }
    }
    TreeSet<String> out = new TreeSet<>();
    List<String> missing = new ArrayList<>();
    for (String w : wanted) {
      if (w.isEmpty()) continue;
      Object file = files.get(w);
      if (file == null) {
        missing.add(w);
        continue;
      }
      for (Object m : list(file, "getMessageTypes")) walk(m, out);
      for (Object x : list(file, "getExtensions")) out.add("X\t" + field(x));
      for (Object e : list(file, "getEnumTypes")) out.add("E\t" + call(e, "getFullName") + "\tclosed=" + call(e, "isClosed"));
    }
    Collections.sort(missing);
    for (String m : missing) System.out.println("MISSING\t" + m);
    for (String l : out) System.out.println(l);
  }
}
