// Prints the hashCode() of SkyKeys built by Bazel 9.3.2's own classes. Reflection only (compiles
// with javac 11; the classes are JDK 25 class files). See `run help`.
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.List;

public class SkyKeyHashes {
  static final String LIB = "com.google.devtools.build.lib.";

  static Class<?> cls(String name) throws Exception {
    return Class.forName(name);
  }

  /** Calls the static or instance method `name` whose parameters accept `args`. */
  static Object callIn(Class<?> c, Object target, String name, Object... args) throws Exception {
    for (Method m : c.getDeclaredMethods()) {
      if (!m.getName().equals(name) || m.getParameterCount() != args.length) {
        continue;
      }
      if (!accepts(m.getParameterTypes(), args)) {
        continue;
      }
      m.setAccessible(true);
      return m.invoke(target, args);
    }
    if (c.getSuperclass() != null) {
      return callIn(c.getSuperclass(), target, name, args);
    }
    throw new NoSuchMethodException(c + "." + name + Arrays.toString(args));
  }

  static Object call(Object target, String name, Object... args) throws Exception {
    return callIn(target.getClass(), target, name, args);
  }

  static Object stat(String className, String name, Object... args) throws Exception {
    return callIn(cls(className), null, name, args);
  }

  static boolean accepts(Class<?>[] types, Object[] args) {
    for (int i = 0; i < types.length; i++) {
      Class<?> t = types[i];
      Object a = args[i];
      if (a == null) {
        if (t.isPrimitive()) {
          return false;
        }
        continue;
      }
      if (t == boolean.class) {
        if (!(a instanceof Boolean)) {
          return false;
        }
      } else if (t.isPrimitive()) {
        return false;
      } else if (!t.isInstance(a)) {
        return false;
      }
    }
    return true;
  }

  static Object label(String s) throws Exception {
    return stat(LIB + "cmdline.Label", "parseCanonicalUnchecked", s);
  }

  static Object ctk(Object label, Object configurationKey) throws Exception {
    Object b = stat(LIB + "skyframe.ConfiguredTargetKey", "builder");
    call(b, "setLabel", label);
    call(b, "setConfigurationKey", configurationKey);
    return call(b, "build");
  }

  static Object immutableList(Object... elements) throws Exception {
    return callIn(cls("com.google.common.collect.ImmutableList"), null, "copyOf",
        (Object) Arrays.asList(elements));
  }

  static void row(String name, Object key) {
    System.out.println(name + " " + key.hashCode());
  }

  public static void main(String[] args) throws Exception {
    if (args.length != 1 || !args[0].equals("keys")) {
      System.out.println("usage: run keys");
      return;
    }
    Object optionsBuilder = stat(LIB + "analysis.config.BuildOptions", "builder");
    Object options = call(optionsBuilder, "build");
    Object configurationKey =
        stat(LIB + "skyframe.config.BuildConfigurationKey", "create", options);
    row("build_configuration_key", configurationKey);

    for (boolean debug : new boolean[] {false, true}) {
      row("registered_execution_platforms_" + debug,
          stat(LIB + "skyframe.toolchains.RegisteredExecutionPlatformsValue", "key",
              configurationKey, debug));
      row("registered_toolchains_" + debug,
          stat(LIB + "skyframe.toolchains.RegisteredToolchainsValue", "key",
              configurationKey, debug));
    }

    Object cppType = label("@@bazel_tools//tools/cpp:toolchain_type");
    Object requirement = stat(LIB + "analysis.config.ToolchainTypeRequirement", "create", cppType);
    row("toolchain_type_requirement", requirement);
    Object info = stat(LIB + "analysis.platform.ToolchainTypeInfo", "create", cppType);
    row("toolchain_type_info", info);
    Object infoWithError =
        stat(LIB + "analysis.platform.ToolchainTypeInfo", "create", cppType, "no cc toolchain");
    row("toolchain_type_info_with_error", infoWithError);
    Object hostPlatform = ctk(label("@@platforms//host:host"), configurationKey);
    Object linuxPlatform = ctk(label("//platforms:linux"), configurationKey);
    List<Object> executionPlatforms = Arrays.asList(linuxPlatform, hostPlatform);
    String single = LIB + "skyframe.toolchains.SingleToolchainResolutionValue";
    row("single_toolchain_resolution",
        stat(single, "key", configurationKey, requirement, info, hostPlatform,
            executionPlatforms, false));
    row("single_toolchain_resolution_debug_error",
        stat(single, "key", configurationKey, requirement, infoWithError, hostPlatform,
            executionPlatforms, true));
    row("single_toolchain_resolution_no_execution_platforms",
        stat(single, "key", configurationKey, requirement, info, hostPlatform,
            Arrays.asList(), false));

    Object target = label("//pkg:target");
    Object base = ctk(target, configurationKey);
    String topLevel = LIB + "skyframe.AspectKeyCreator$TopLevelAspectsKey";
    Object emptyMap = callIn(cls("com.google.common.collect.ImmutableMap"), null, "of");
    Object parameters =
        callIn(cls("com.google.common.collect.ImmutableMap"), null, "of", "p", "v", "q", "w");
    row("top_level_aspects_no_classes",
        stat(topLevel, "createInternal", immutableList(), target, base, emptyMap));
    row("top_level_aspects_no_classes_parameters",
        stat(topLevel, "createInternal", immutableList(), target, base, parameters));
    // A Starlark aspect class: its hash code mixes in the identity hash code of the class
    // BzlLoadValue$KeyForBuild, printed so the test can pass it in.
    Object bzlKey = stat(LIB + "skyframe.BzlLoadValue", "keyForBuild", label("//pkg:defs.bzl"));
    Constructor<?> aspectClassConstructor =
        cls(LIB + "packages.StarlarkAspectClass")
            .getConstructor(cls(LIB + "skyframe.BzlLoadValue$Key"), String.class);
    Object aspectClass = aspectClassConstructor.newInstance(bzlKey, "my_aspect");
    System.out.println(
        "identity_hash_code_of_key_for_build "
            + System.identityHashCode(cls(LIB + "skyframe.BzlLoadValue$KeyForBuild")));
    row("starlark_aspect_class", aspectClass);
    row("top_level_aspects_one_class_parameters",
        stat(topLevel, "createInternal", immutableList(aspectClass), target, base, parameters));
  }
}
