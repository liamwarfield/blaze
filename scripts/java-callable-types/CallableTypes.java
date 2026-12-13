// Prints the Starlark callable type of every builtin function of Bazel's server jar, by calling
// Bazel's own code: net/starlark/java/eval/MethodDescriptor.java MethodDescriptor.of (package-
// private, reached by reflection) and MethodDescriptor.getStarlarkType (MethodDescriptor.java:390,
// built by buildStarlarkType, :135-192). The type of a BuiltinFunction is its descriptor's
// (BuiltinFunction.java:59).
//
// Which descriptor a builtin gets:
// - A method bound to a value: the one CallUtils.buildStarlarkClassDescriptor (CallUtils.java:116)
//   builds from the value's runtime class: Class.getMethods() (inherited ones included, a covariant
//   override of the concrete class instead of the interface's declaration), non-synthetic, with
//   StarlarkAnnotations.getStarlarkMethod, not selfCall. Rows are written for every concrete
//   (non-abstract, non-interface) class of the jar, keyed by Starlark.classType(class) (the
//   @StarlarkBuiltin name, else the simple class name: what Java's type() prints).
// - A global function: a BuiltinFunction over an object Bazel passes to Starlark.addMethods
//   (Starlark.java:1077). Its class's methods are written with the call site that installs them
//   (GLOBALS below; each is checked against the source), under the receiver "" when the class has
//   no @StarlarkBuiltin, else under its Starlark.classType (StarlarkNativeModule: "native", whose
//   functions are BUILD globals and `native` fields at once, one BuiltinFunction each).
// Struct fields are not functions (BuiltinFunction.java:52 rejects them) and are left out. Methods
// gated by a semantics flag are written with their flags (enableOnlyWithFlag, disableWithFlag).
//
// Output (TSV, sorted, distinct): receiver, method, type, classes, annotated_at, installed_at,
// enable_flag, disable_flag
//   type:         the callable type, encoded (see enc below)
//   classes:      the Java classes with this row, comma-separated
//   annotated_at: the source file (relative to src/main/java) and line of the @StarlarkMethod
//   installed_at: for a global function: the Starlark.addMethods call site; "-" otherwise
// A (receiver, method) with two different types is written twice and reported on stderr.
//
// Usage: java -cp JAR CallableTypes.java JAR SRC_ROOT
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.Enumeration;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import net.starlark.java.annot.StarlarkAnnotations;
import net.starlark.java.annot.StarlarkMethod;
import net.starlark.java.eval.Starlark;
import net.starlark.java.types.StarlarkType;
import net.starlark.java.types.Types;

public class CallableTypes {
  // The objects Bazel installs as global functions (Starlark.addMethods): class, call site.
  static final String[][] GLOBALS = {
    {"net.starlark.java.eval.MethodLibrary", "net/starlark/java/eval/Starlark.java:118"},
    {
      "com.google.devtools.build.lib.collect.nestedset.Depset$DepsetLibrary",
      "com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:52"
    },
    {
      "com.google.devtools.build.lib.packages.SelectorList$SelectLibrary",
      "com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:63"
    },
    {
      "com.google.devtools.build.lib.packages.BuildGlobals",
      "com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:85"
    },
    {
      "com.google.devtools.build.lib.analysis.starlark.BazelBuildApiGlobals",
      "com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:96"
    },
    {
      "com.google.devtools.build.lib.analysis.starlark.StarlarkRuleClassFunctions",
      "com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:97"
    },
    {
      "com.google.devtools.build.lib.bazel.bzlmod.ModuleFileGlobals",
      "com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:131"
    },
    {
      "com.google.devtools.build.lib.packages.RepoFileGlobals",
      "com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:138"
    },
    {
      "com.google.devtools.build.lib.packages.VendorFileGlobals",
      "com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:145"
    },
    {
      "com.google.devtools.build.lib.query2.cquery.StarlarkOutputFormatterCallback$CqueryDialectGlobals",
      "com/google/devtools/build/lib/query2/cquery/StarlarkOutputFormatterCallback.java:180"
    },
    {
      "com.google.devtools.build.lib.packages.StarlarkNativeModule",
      "com/google/devtools/build/lib/packages/StarlarkNativeModule.java:88"
    },
    {
      "com.google.devtools.build.lib.packages.PackageCallable",
      "com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:246"
    },
    {
      "com.google.devtools.build.lib.rules.config.ConfigGlobalLibrary",
      "com/google/devtools/build/lib/starlarkbuildapi/config/ConfigBootstrap.java:43"
    },
    {
      "com.google.devtools.build.lib.bazel.repository.starlark.StarlarkRepositoryModule",
      "com/google/devtools/build/lib/starlarkbuildapi/repository/RepositoryBootstrap.java:34"
    },
  };

  static Method of;
  static Method getStarlarkType;
  static Path src;
  static final Map<Path, String> sources = new HashMap<>();
  static int failures = 0;

  public static void main(String[] args) throws Exception {
    ClassLoader loader = CallableTypes.class.getClassLoader();
    Class<?> methodDescriptor = Class.forName("net.starlark.java.eval.MethodDescriptor");
    of = methodDescriptor.getDeclaredMethod("of", Method.class, StarlarkMethod.class);
    of.setAccessible(true);
    getStarlarkType = methodDescriptor.getDeclaredMethod("getStarlarkType");
    getStarlarkType.setAccessible(true);
    src = Path.of(args[1], "src/main/java");

    // (receiver, method) -> type -> row columns
    TreeMap<String, TreeMap<String, Row>> rows = new TreeMap<>();
    try (JarFile jar = new JarFile(args[0])) {
      Enumeration<JarEntry> e = jar.entries();
      while (e.hasMoreElements()) {
        String n = e.nextElement().getName();
        if (!n.endsWith(".class")
            || !(n.startsWith("com/google/devtools/build/") || n.startsWith("net/starlark/java/"))) {
          continue;
        }
        String cn = n.substring(0, n.length() - 6).replace('/', '.');
        Class<?> c;
        try {
          c = Class.forName(cn, false, loader);
        } catch (Throwable t) {
          continue;
        }
        if (c.isInterface() || Modifier.isAbstract(c.getModifiers()) || c.isAnnotation()) {
          continue;
        }
        String receiver;
        try {
          receiver = Starlark.classType(c);
        } catch (Throwable t) {
          continue;
        }
        add(rows, receiver, c, "-");
      }
    }
    for (String[] g : GLOBALS) {
      checkInstallSite(g[1]);
      Class<?> c = Class.forName(g[0], false, loader);
      // A BuiltinFunction is the same value however it is reached (BuiltinFunction.obj is the
      // object given to addMethods): StarlarkNativeModule's functions are both BUILD globals
      // (StarlarkGlobalsImpl.java:77) and the fields of the `native` struct
      // (BazelStarlarkEnvironment.java:281 createNativeModule). So a class with a @StarlarkBuiltin
      // keeps its Starlark.classType as the receiver; only an unannotated class's functions are "".
      String receiver = StarlarkAnnotations.getStarlarkBuiltin(c) != null ? Starlark.classType(c) : "";
      add(rows, receiver, c, g[1]);
    }

    for (Map.Entry<String, TreeMap<String, Row>> r : rows.entrySet()) {
      if (r.getValue().size() > 1) {
        System.err.println("two types: " + r.getKey().replace('\t', '.') + ": " + r.getValue().keySet());
      }
      for (Map.Entry<String, Row> t : r.getValue().entrySet()) {
        Row row = t.getValue();
        System.out.println(
            String.join(
                "\t",
                r.getKey(),
                t.getKey(),
                String.join(",", row.classes),
                String.join(",", row.annotatedAt),
                row.installedAt,
                row.enableFlag,
                row.disableFlag));
      }
    }
    System.err.println("keys: " + rows.size() + ", failures: " + failures);
    if (failures > 0) {
      System.exit(1);
    }
  }

  static final class Row {
    final TreeSet<String> classes = new TreeSet<>();
    final TreeSet<String> annotatedAt = new TreeSet<>();
    String installedAt;
    String enableFlag;
    String disableFlag;
  }

  /** CallUtils.buildStarlarkClassDescriptor's methods of {@code c}, without the flag filter. */
  static void add(TreeMap<String, TreeMap<String, Row>> rows, String receiver, Class<?> c, String installedAt)
      throws Exception {
    Method[] methods;
    try {
      methods = c.getMethods();
    } catch (Throwable t) {
      return;
    }
    Arrays.sort(methods, Comparator.comparing(Method::getName));
    for (Method m : methods) {
      if (m.isSynthetic()) {
        continue;
      }
      StarlarkMethod sm;
      try {
        sm = StarlarkAnnotations.getStarlarkMethod(m);
      } catch (Throwable t) {
        continue;
      }
      if (sm == null || sm.selfCall() || sm.structField()) {
        continue;
      }
      Object desc;
      try {
        desc = of.invoke(null, m, sm);
      } catch (Throwable t) {
        failures++;
        System.err.println("MethodDescriptor.of failed: " + c.getName() + "." + m.getName() + ": " + t);
        continue;
      }
      StarlarkType type = (StarlarkType) getStarlarkType.invoke(desc);
      String encoded = enc(type);
      Row row =
          rows.computeIfAbsent(receiver + "\t" + sm.name(), k -> new TreeMap<>())
              .computeIfAbsent(encoded, k -> new Row());
      row.classes.add(c.getName());
      row.annotatedAt.add(annotatedAt(m, sm.name()));
      row.installedAt = installedAt;
      row.enableFlag = sm.enableOnlyWithFlag().isEmpty() ? "-" : sm.enableOnlyWithFlag();
      row.disableFlag = sm.disableWithFlag().isEmpty() ? "-" : sm.disableWithFlag();
    }
  }

  /**
   * The type, encoded: Any, object, None, bool, int, float, str, list(T), set(T), Collection(T),
   * Sequence(T), dict(K,V), Mapping(K,V), tuple(T,...), union(T,...) (in getTypes() order), and
   * callable([names],[types],positional_only,positional,[mandatory],varargs,kwargs,return) with
   * "-" for an absent varargs or kwargs type.
   */
  static String enc(StarlarkType t) {
    if (t == Types.ANY) {
      return "Any";
    } else if (t == Types.OBJECT) {
      return "object";
    } else if (t == Types.NONE) {
      return "None";
    } else if (t == Types.BOOL) {
      return "bool";
    } else if (t == Types.INT) {
      return "int";
    } else if (t == Types.FLOAT) {
      return "float";
    } else if (t == Types.STR) {
      return "str";
    } else if (t instanceof Types.ListType l) {
      return "list(" + enc(l.getElementType()) + ")";
    } else if (t instanceof Types.SetType s) {
      return "set(" + enc(s.getElementType()) + ")";
    } else if (t instanceof Types.CollectionType c) {
      return "Collection(" + enc(c.getElementType()) + ")";
    } else if (t instanceof Types.SequenceType s) {
      return "Sequence(" + enc(s.getElementType()) + ")";
    } else if (t instanceof Types.DictType d) {
      return "dict(" + enc(d.getKeyType()) + "," + enc(d.getValueType()) + ")";
    } else if (t instanceof Types.MappingType m) {
      return "Mapping(" + enc(m.getKeyType()) + "," + enc(m.getValueType()) + ")";
    } else if (t instanceof Types.TupleType tu) {
      return "tuple(" + String.join(",", tu.getElementTypes().stream().map(CallableTypes::enc).toList()) + ")";
    } else if (t instanceof Types.UnionType u) {
      return "union(" + String.join(",", u.getTypes().stream().map(CallableTypes::enc).toList()) + ")";
    } else if (t instanceof Types.CallableType c) {
      return "callable(["
          + String.join(",", c.getParameterNames())
          + "],["
          + String.join(",", c.getParameterTypes().stream().map(CallableTypes::enc).toList())
          + "],"
          + c.getNumPositionalOnlyParameters()
          + ","
          + c.getNumPositionalParameters()
          + ",["
          + String.join(",", c.getMandatoryParameters())
          + "],"
          + (c.getVarargsType() == null ? "-" : enc(c.getVarargsType()))
          + ","
          + (c.getKwargsType() == null ? "-" : enc(c.getKwargsType()))
          + ","
          + enc(c.getReturnType())
          + ")";
    }
    throw new IllegalArgumentException("unknown StarlarkType " + t.getClass() + ": " + t);
  }

  /**
   * The class that declares {@code m}'s @StarlarkMethod, found as StarlarkAnnotations.getStarlarkMethod
   * finds the annotation (StarlarkAnnotations.java:118): the class, then its superclass, then its
   * interfaces, each matched by name, parameter count and assignable parameter types
   * (getAnnotationOnClassMatchingSignature, :157).
   */
  static Class<?> annotatedDeclarer(Class<?> c, Method m) {
    if (c == null) {
      return null;
    }
    Class<?>[] toMatch = m.getParameterTypes();
    for (Method d : c.getDeclaredMethods()) {
      if (d.getName().equals(m.getName()) && d.isAnnotationPresent(StarlarkMethod.class)) {
        Class<?>[] types = d.getParameterTypes();
        if (types.length == toMatch.length) {
          boolean assignable = true;
          for (int i = 0; i < types.length; i++) {
            if (!types[i].isAssignableFrom(toMatch[i])) {
              assignable = false;
            }
          }
          if (assignable) {
            return c;
          }
        }
      }
    }
    Class<?> r = annotatedDeclarer(c.getSuperclass(), m);
    if (r != null) {
      return r;
    }
    for (Class<?> i : c.getInterfaces()) {
      r = annotatedDeclarer(i, m);
      if (r != null) {
        return r;
      }
    }
    return null;
  }

  /** file:line of the @StarlarkMethod(name = "name") that precedes {@code m}'s declaration. */
  static String annotatedAt(Method m, String name) throws Exception {
    Class<?> d = annotatedDeclarer(m.getDeclaringClass(), m);
    if (d == null) {
      failures++;
      System.err.println("no annotated declaration: " + m);
      return "?";
    }
    Class<?> outer = d;
    while (outer.getEnclosingClass() != null) {
      outer = outer.getEnclosingClass();
    }
    String rel = outer.getName().replace('.', '/') + ".java";
    String text = source(rel);
    if (text == null) {
      failures++;
      System.err.println("no source: " + rel);
      return rel + ":?";
    }
    String quoted = "name = \"" + name + "\"";
    int at = text.indexOf("@StarlarkMethod(");
    while (at >= 0) {
      int next = text.indexOf("@StarlarkMethod(", at + 1);
      int end = next < 0 ? text.length() : next;
      int q = text.indexOf("name =", at);
      // The name is a string literal, or a constant (CompiledModuleFile.INCLUDE_IDENTIFIER); then
      // the Java method that follows the annotation decides.
      if (q >= 0 && q < end && (text.startsWith(quoted, q) || !text.startsWith("name = \"", q))) {
        int decl = text.indexOf(" " + m.getName() + "(", q);
        if (decl >= 0 && decl < end) {
          int line = 1;
          for (int i = 0; i < at; i++) {
            if (text.charAt(i) == '\n') {
              line++;
            }
          }
          return rel + ":" + line;
        }
      }
      at = next;
    }
    failures++;
    System.err.println("annotation not found: " + rel + " " + name + " " + m.getName());
    return rel + ":?";
  }

  static String source(String rel) throws Exception {
    Path p = src.resolve(rel);
    if (!sources.containsKey(p)) {
      sources.put(p, Files.exists(p) ? Files.readString(p) : null);
    }
    return sources.get(p);
  }

  /** The cited line must call Starlark.addMethods (or addMethods inside Starlark.java). */
  static void checkInstallSite(String site) throws Exception {
    int colon = site.lastIndexOf(':');
    String text = source(site.substring(0, colon));
    int line = Integer.parseInt(site.substring(colon + 1));
    String l = text == null ? "" : text.split("\n", -1)[line - 1];
    if (!l.contains("addMethods(")) {
      failures++;
      System.err.println("not an addMethods call: " + site + ": " + l.trim());
    }
  }
}
