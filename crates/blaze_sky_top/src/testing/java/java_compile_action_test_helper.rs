//! A collection of utilities for extracting the values of command-line options passed to
//! JavaBuilder from a Java compilation action, for testing (Java `JavaCompileActionTestHelper`).
//!
//! Source root of the `// Java:` markers in this file: `src/test/java` at the pin.
//!
//! PORT: every Java method `throws Exception`; here each returns
//! `Result<_, JavaCompileActionTestHelperError>`, whose variants are the exceptions the Java
//! bodies can throw.

use blaze_actions::actions::action::{Action, CommandLineError};
use blaze_optdefs::fragment::converters::CoreOptionConvertersStrictDepsMode as StrictDepsMode;
use blaze_options::converters::JavaEnum;
use blaze_rules::java::java_compile_action::JavaCompileAction;
use indexmap::IndexSet;

use super::buildjar_options_parser::{OptionsParser, OptionsParserError};

/// What the helper's methods throw.
#[derive(Debug)]
pub enum JavaCompileActionTestHelperError {
    /// `CommandLineExpansionException` or `InterruptedException` of
    /// `getCommandLines().allArguments()`.
    CommandLine(CommandLineError),
    /// `java.lang.IllegalArgumentException` and its message.
    IllegalArgument(String),
    /// `java.lang.IllegalStateException` and its message.
    IllegalState(String),
    /// What `new OptionsParser(args)` throws.
    OptionsParser(OptionsParserError),
    /// `java.lang.IndexOutOfBoundsException` and its message (Guava `ImmutableList.subList`).
    IndexOutOfBounds(String),
}

impl JavaCompileActionTestHelperError {
    /// The exception's `toString()`.
    pub fn to_java_string(&self) -> String {
        match self {
            JavaCompileActionTestHelperError::CommandLine(e) => e.to_string(),
            JavaCompileActionTestHelperError::IllegalArgument(m) => {
                format!("java.lang.IllegalArgumentException: {m}")
            }
            JavaCompileActionTestHelperError::IllegalState(m) => {
                format!("java.lang.IllegalStateException: {m}")
            }
            JavaCompileActionTestHelperError::OptionsParser(e) => e.to_java_string(),
            JavaCompileActionTestHelperError::IndexOutOfBounds(m) => {
                format!("java.lang.IndexOutOfBoundsException: {m}")
            }
        }
    }
}

impl From<OptionsParserError> for JavaCompileActionTestHelperError {
    fn from(e: OptionsParserError) -> Self {
        JavaCompileActionTestHelperError::OptionsParser(e)
    }
}

type Result<T> = std::result::Result<T, JavaCompileActionTestHelperError>;

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:31 JavaCompileActionTestHelper.JAVA_LANGUAGE_VERSION_FOR_TESTING
pub const JAVA_LANGUAGE_VERSION_FOR_TESTING: &str = "21";

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:33 JavaCompileActionTestHelper.getDirectJars
pub fn get_direct_jars(javac: &JavaCompileAction) -> Result<IndexSet<String>> {
    Ok(get_options(javac)?.direct_jars().clone())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:37 JavaCompileActionTestHelper.getProcessorNames
pub fn get_processor_names(javac: &JavaCompileAction) -> Result<Vec<String>> {
    Ok(get_options(javac)?.get_processor_names().to_vec())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:41 JavaCompileActionTestHelper.getProcessorPath
pub fn get_processor_path(javac: &JavaCompileAction) -> Result<Vec<String>> {
    get_processorpath(javac)
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:45 JavaCompileActionTestHelper.getProcessorpath
pub fn get_processorpath(javac: &JavaCompileAction) -> Result<Vec<String>> {
    Ok(get_options(javac)?.get_processor_path().to_vec())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:49 JavaCompileActionTestHelper.getJavacOpts
pub fn get_javac_opts(javac: &JavaCompileAction) -> Result<Vec<String>> {
    Ok(get_options(javac)?.get_javac_opts())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:53 JavaCompileActionTestHelper.getSourceFiles
pub fn get_source_files(javac: &JavaCompileAction) -> Result<Vec<String>> {
    Ok(get_options(javac)?.get_source_files().to_vec())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:57 JavaCompileActionTestHelper.getSourceJars
pub fn get_source_jars(javac: &JavaCompileAction) -> Result<Vec<String>> {
    Ok(get_options(javac)?.get_source_jars().to_vec())
}

/// The action's `--strict_java_deps` value as a `StrictDepsMode` (`valueOf`, which throws an
/// `IllegalArgumentException` for any other name), `OFF` when the flag is absent.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:61 JavaCompileActionTestHelper.getStrictJavaDepsMode
pub fn get_strict_java_deps_mode(javac: &JavaCompileAction) -> Result<StrictDepsMode> {
    let options = get_options(javac)?;
    match options.get_strict_java_deps() {
        None => Ok(StrictDepsMode::OFF),
        // Java (JDK): java/lang/Enum.java:285 Enum.valueOf
        Some(strict_java_deps) => StrictDepsMode::values()
            .iter()
            .copied()
            .find(|v| v.name() == strict_java_deps)
            .ok_or_else(|| {
                JavaCompileActionTestHelperError::IllegalArgument(format!(
                    "No enum constant \
                     com.google.devtools.build.lib.analysis.config.CoreOptionConverters.StrictDepsMode.{strict_java_deps}"
                ))
            }),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:66 JavaCompileActionTestHelper.getClasspath
pub fn get_classpath(javac: &JavaCompileAction) -> Result<Vec<String>> {
    Ok(get_options(javac)?.get_class_path().to_vec())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:70 JavaCompileActionTestHelper.getCompileTimeDependencyArtifacts
pub fn get_compile_time_dependency_artifacts(
    javac: &JavaCompileAction,
) -> Result<IndexSet<String>> {
    Ok(get_options(javac)?.get_deps_artifacts().clone())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:75 JavaCompileActionTestHelper.getFixDepsTool
pub fn get_fix_deps_tool(javac: &JavaCompileAction) -> Result<Option<String>> {
    Ok(get_options(javac)?.get_fix_deps_tool().map(str::to_owned))
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:79 JavaCompileActionTestHelper.getBootClassPath
pub fn get_boot_class_path(javac: &JavaCompileAction) -> Result<Vec<String>> {
    Ok(get_options(javac)?.get_boot_class_path().to_vec())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:83 JavaCompileActionTestHelper.getSystem
pub fn get_system(javac: &JavaCompileAction) -> Result<Option<String>> {
    Ok(get_options(javac)?.get_system().map(str::to_owned))
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:87 JavaCompileActionTestHelper.getSourcePathEntries
pub fn get_source_path_entries(javac: &JavaCompileAction) -> Result<Vec<String>> {
    Ok(get_options(javac)?.get_source_path().to_vec())
}

/// Returns the JavaBuilder command line, up to the main class or deploy jar.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:92 JavaCompileActionTestHelper.getJavacCommand
pub fn get_javac_command(action: &JavaCompileAction) -> Result<Vec<String>> {
    let args = all_arguments(action)?;
    let index = main_class_index(&args)?;
    Ok(sub_list(&args, 0, index)?.to_vec())
}

/// Returns the JavaBuilder options.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:98 JavaCompileActionTestHelper.getJavacArguments
pub fn get_javac_arguments(action: &JavaCompileAction) -> Result<Vec<String>> {
    let args = all_arguments(action)?;
    let index = main_class_index(&args)?;
    Ok(sub_list(&args, index, args.len())?.to_vec())
}

/// `action.getCommandLines().allArguments()`.
fn all_arguments(action: &JavaCompileAction) -> Result<Vec<String>> {
    action
        .get_command_lines()
        .all_arguments()
        .map_err(JavaCompileActionTestHelperError::CommandLine)
}

/// `ImmutableList.subList(from, to)`: `checkPositionIndexes(from, to, size())` first, whose
/// `IndexOutOfBoundsException` the Java helper lets through (`-jar` as the last argument makes
/// `mainClassIndex` one past the end). Both indexes are non-negative here (`usize`), so Guava's
/// "must not be negative" texts cannot occur.
///
/// PORT: Guava's order and texts read from the oracle's server jar (`javap -c`): the start index
/// is checked against the size, then the end index, then the end against the start.
// Java: com/google/common/collect/ImmutableList.java ImmutableList.subList
// Java: com/google/common/base/Preconditions.java Preconditions.checkPositionIndexes
// Java: com/google/common/base/Preconditions.java Preconditions.badPositionIndexes
// Java: com/google/common/base/Preconditions.java Preconditions.badPositionIndex
fn sub_list(args: &[String], from: usize, to: usize) -> Result<&[String]> {
    let size = args.len();
    if from > size {
        return Err(JavaCompileActionTestHelperError::IndexOutOfBounds(format!(
            "start index ({from}) must not be greater than size ({size})"
        )));
    }
    if to > size {
        return Err(JavaCompileActionTestHelperError::IndexOutOfBounds(format!(
            "end index ({to}) must not be greater than size ({size})"
        )));
    }
    if to < from {
        return Err(JavaCompileActionTestHelperError::IndexOutOfBounds(format!(
            "end index ({to}) must not be less than start index ({from})"
        )));
    }
    Ok(&args[from..to])
}

/// Find the index of the last argument of the JavaBuilder command, and before the first option
/// that is passed to JavaBuilder.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:105 JavaCompileActionTestHelper.mainClassIndex
fn main_class_index(args: &[String]) -> Result<usize> {
    for (idx, arg) in args.iter().enumerate() {
        if arg == "-jar" {
            return Ok(idx + 2);
        }
        if arg.contains("JavaBuilder") && !arg.ends_with(".jar") {
            return Ok(idx + 1);
        }
    }
    // args.toString(): AbstractCollection's "[a, b]".
    Err(JavaCompileActionTestHelperError::IllegalState(format!(
        "[{}]",
        args.join(", ")
    )))
}

/// The JavaBuilder options of a Javac action, parsed by JavaBuilder's own parser.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompileActionTestHelper.java:118 JavaCompileActionTestHelper.getOptions
fn get_options(javac: &JavaCompileAction) -> Result<OptionsParser> {
    let mnemonic = javac.get_mnemonic();
    if mnemonic != "Javac" {
        // Preconditions.checkArgument(boolean, String, Object): the template's %s filled.
        return Err(JavaCompileActionTestHelperError::IllegalArgument(format!(
            "expected a Javac action, was {mnemonic}"
        )));
    }
    Ok(OptionsParser::new(&get_javac_arguments(javac)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("a{i}")).collect()
    }

    fn message(r: Result<&[String]>) -> String {
        r.err()
            .expect("an IndexOutOfBoundsException")
            .to_java_string()
    }

    // Expected texts: Guava's Preconditions in the oracle's server jar (see the PORT note of
    // `sub_list`).
    #[test]
    fn sub_list_bounds_follow_guava_check_position_indexes() {
        let a = args(3);
        assert_eq!(sub_list(&a, 1, 3).unwrap(), &a[1..3]);
        assert_eq!(sub_list(&a, 3, 3).unwrap(), &[] as &[String]);
        assert_eq!(
            message(sub_list(&a, 4, 3)),
            "java.lang.IndexOutOfBoundsException: start index (4) must not be greater than size (3)"
        );
        assert_eq!(
            message(sub_list(&a, 0, 4)),
            "java.lang.IndexOutOfBoundsException: end index (4) must not be greater than size (3)"
        );
        // The start is checked first.
        assert_eq!(
            message(sub_list(&a, 5, 4)),
            "java.lang.IndexOutOfBoundsException: start index (5) must not be greater than size (3)"
        );
        assert_eq!(
            message(sub_list(&a, 2, 1)),
            "java.lang.IndexOutOfBoundsException: end index (1) must not be less than start index (2)"
        );
    }
}
