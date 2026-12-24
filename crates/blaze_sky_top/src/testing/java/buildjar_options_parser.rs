//! JavaBuilder's command-line parser, `com.google.devtools.build.buildjar.OptionsParser`, with
//! the exception it throws (`InvalidCommandLineException`), for the test helper that reads a
//! Javac action's arguments back (`JavaCompileActionTestHelper`).
//!
//! Source root of every `// Java:` marker in this file: `src/java_tools/buildjar/java` at the pin
//! (JavaBuilder's sources, not Bazel's `src/main/java`). java_tools has no test of this parser at
//! the pin (no file under `src/java_tools/buildjar/javatests` names `OptionsParser`).
//!
//! PORT: Java's nullable `String` fields are `Option<String>`; `LinkedHashSet` and
//! `LinkedHashMap` are `IndexSet` and `IndexMap` (insertion order; a repeated `put` keeps the
//! key's first position and replaces its value, as `LinkedHashMap.put` does). The checked and
//! unchecked exceptions the constructor can throw are one error type, [`OptionsParserError`].

use std::collections::VecDeque;

use indexmap::{IndexMap, IndexSet};

/// Exception to be thrown on command line parsing errors.
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/InvalidCommandLineException.java:18 InvalidCommandLineException
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidCommandLineException {
    message: String,
    /// The cause's `toString()`, when there is one.
    cause: Option<String>,
}

impl InvalidCommandLineException {
    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/InvalidCommandLineException.java:20 InvalidCommandLineException.<init>
    pub fn new(message: impl Into<String>) -> Self {
        InvalidCommandLineException {
            message: message.into(),
            cause: None,
        }
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/InvalidCommandLineException.java:24 InvalidCommandLineException.<init>
    pub fn with_cause(message: impl Into<String>, cause: impl Into<String>) -> Self {
        InvalidCommandLineException {
            message: message.into(),
            cause: Some(cause.into()),
        }
    }

    /// `getMessage()`.
    pub fn get_message(&self) -> &str {
        &self.message
    }

    /// `getCause().toString()`, or `None` for no cause.
    pub fn get_cause(&self) -> Option<&str> {
        self.cause.as_deref()
    }
}

/// What the constructor throws: its declared `InvalidCommandLineException` and `IOException`,
/// and the unchecked exceptions of its parsing (`IllegalArgumentException` from
/// `readJavacopts` and `ReduceClasspathMode.valueOf`, `NumberFormatException` from
/// `Integer.parseInt`).
#[derive(Debug)]
pub enum OptionsParserError {
    InvalidCommandLine(InvalidCommandLineException),
    /// `java.io.IOException` of reading an `@file`.
    ///
    /// PORT: the message is the OS error's (`std::io::Error`), not the text of Java's
    /// `NoSuchFileException` or `MalformedInputException`.
    Io(std::io::Error),
    /// `java.lang.IllegalArgumentException` and its message.
    IllegalArgument(String),
    /// `java.lang.NumberFormatException` and its message.
    NumberFormat(String),
}

impl OptionsParserError {
    /// The exception's `toString()`: its Java class name, then `": "` and its message.
    pub fn to_java_string(&self) -> String {
        match self {
            OptionsParserError::InvalidCommandLine(e) => format!(
                "com.google.devtools.build.buildjar.InvalidCommandLineException: {}",
                e.get_message()
            ),
            OptionsParserError::Io(e) => format!("java.io.IOException: {e}"),
            OptionsParserError::IllegalArgument(m) => {
                format!("java.lang.IllegalArgumentException: {m}")
            }
            OptionsParserError::NumberFormat(m) => format!("java.lang.NumberFormatException: {m}"),
        }
    }
}

impl From<InvalidCommandLineException> for OptionsParserError {
    fn from(e: InvalidCommandLineException) -> Self {
        OptionsParserError::InvalidCommandLine(e)
    }
}

/// `com.google.devtools.build.buildjar.javac.JavacOptions`, the javacopts normalizer of the
/// two-argument constructor.
///
/// PORT: skipped (docs/not-ported.md, row "JavaBuilder's `JavacOptions`", 2026-12-23): it is
/// JavaBuilder's javac flag normalizer, which no Blaze code runs. The type has no values, so the
/// normalizing constructor can only be given `None` and [`OptionsParser::get_javac_opts`] always
/// returns the options as parsed.
#[derive(Debug)]
pub enum JavacOptions {}

/// This modes controls how a probablistic Java classpath reduction is used.
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:55 OptionsParser.ReduceClasspathMode
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReduceClasspathMode {
    BazelReduced,
    BazelFallback,
    JavabuilderReduced,
    None,
}

impl ReduceClasspathMode {
    /// `values()`, in declaration order.
    pub const VALUES: [ReduceClasspathMode; 4] = [
        ReduceClasspathMode::BazelReduced,
        ReduceClasspathMode::BazelFallback,
        ReduceClasspathMode::JavabuilderReduced,
        ReduceClasspathMode::None,
    ];

    /// `name()`.
    pub fn name(&self) -> &'static str {
        match self {
            ReduceClasspathMode::BazelReduced => "BAZEL_REDUCED",
            ReduceClasspathMode::BazelFallback => "BAZEL_FALLBACK",
            ReduceClasspathMode::JavabuilderReduced => "JAVABUILDER_REDUCED",
            ReduceClasspathMode::None => "NONE",
        }
    }

    /// `ReduceClasspathMode.valueOf(name)`: an `IllegalArgumentException` names the enum's
    /// canonical name for any other string.
    // Java (JDK): java/lang/Enum.java:285 Enum.valueOf
    pub fn value_of(name: &str) -> Result<ReduceClasspathMode, OptionsParserError> {
        ReduceClasspathMode::VALUES
            .into_iter()
            .find(|v| v.name() == name)
            .ok_or_else(|| {
                OptionsParserError::IllegalArgument(format!(
                    "No enum constant \
                     com.google.devtools.build.buildjar.OptionsParser.ReduceClasspathMode.{name}"
                ))
            })
    }
}

/// Parses options that the `JavaLibraryBuildRequest` needs to construct a build request from
/// command-line flags and options files and provides them via getters.
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:43 OptionsParser
#[derive(Debug)]
pub struct OptionsParser {
    javac_opts: Vec<String>,

    direct_jars: IndexSet<String>,

    strict_java_deps: Option<String>,
    fix_deps_tool: Option<String>,

    output_deps_proto_file: Option<String>,
    deps_artifacts: IndexSet<String>,

    /// The flag --reduce_classpath_mode can be passed to JavaBuilder to request a compilation
    /// with reduced classpath, computed from the compilations direct dependencies plus what was
    /// actually required to build those. If this compilation fails with a specific error code,
    /// then a fallback is done using the full (transitive) classpath.
    reduce_classpath_mode: ReduceClasspathMode,

    full_classpath_length: i32,
    reduced_classpath_length: i32,

    generated_sources_output_jar: Option<String>,
    manifest_proto_path: Option<String>,

    source_files: Vec<String>,
    source_jars: Vec<String>,

    class_path: Vec<String>,
    source_path: Vec<String>,
    boot_class_path: Vec<String>,
    system: Option<String>,

    processor_path: Vec<String>,
    processor_names: Vec<String>,

    output_jar: Option<String>,
    native_header_output: Option<String>,

    post_processors: IndexMap<String, Vec<String>>,

    compress_jar: bool,

    target_label: Option<String>,
    injecting_rule_kind: Option<String>,

    normalizer: Option<JavacOptions>,
}

impl OptionsParser {
    /// Constructs an `OptionsParser` from a list of command args. Sets the same JavacRunner for
    /// both compilation and annotation processing.
    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:106 OptionsParser.<init>
    pub fn new(args: &[String]) -> Result<OptionsParser, OptionsParserError> {
        Self::with_normalizer(args, None)
    }

    /// Constructs an `OptionsParser` from a list of command args. Sets the same JavacRunner for
    /// both compilation and annotation processing.
    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:117 OptionsParser.<init>
    pub fn with_normalizer(
        args: &[String],
        normalizer: Option<JavacOptions>,
    ) -> Result<OptionsParser, OptionsParserError> {
        let mut parser = OptionsParser {
            javac_opts: Vec::new(),
            direct_jars: IndexSet::new(),
            strict_java_deps: None,
            fix_deps_tool: None,
            output_deps_proto_file: None,
            deps_artifacts: IndexSet::new(),
            reduce_classpath_mode: ReduceClasspathMode::None,
            full_classpath_length: -1,
            reduced_classpath_length: -1,
            generated_sources_output_jar: None,
            manifest_proto_path: None,
            source_files: Vec::new(),
            source_jars: Vec::new(),
            class_path: Vec::new(),
            source_path: Vec::new(),
            boot_class_path: Vec::new(),
            system: None,
            processor_path: Vec::new(),
            processor_names: Vec::new(),
            output_jar: None,
            native_header_output: None,
            post_processors: IndexMap::new(),
            compress_jar: false,
            target_label: None,
            injecting_rule_kind: None,
            normalizer,
        };
        let expanded = expand_arguments(args).map_err(OptionsParserError::Io)?;
        parser.process_commandline_args(expanded)?;
        Ok(parser)
    }

    /// Processes the command line arguments.
    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:128 OptionsParser.processCommandlineArgs
    fn process_commandline_args(
        &mut self,
        mut arg_queue: VecDeque<String>,
    ) -> Result<(), OptionsParserError> {
        while let Some(arg) = arg_queue.pop_front() {
            match arg.as_str() {
                "--javacopts" => {
                    read_javacopts(&mut self.javac_opts, &mut arg_queue)?;
                    self.source_path_from_javac_opts();
                }
                "--direct_dependencies" => {
                    self.direct_jars
                        .extend(collect_flag_arguments(&mut arg_queue, "--"));
                }
                "--strict_java_deps" => {
                    self.strict_java_deps = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--experimental_fix_deps_tool" => {
                    self.fix_deps_tool = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--output_deps_proto" => {
                    self.output_deps_proto_file = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--deps_artifacts" => {
                    self.deps_artifacts
                        .extend(collect_flag_arguments(&mut arg_queue, "--"));
                }
                "--reduce_classpath" => {
                    self.reduce_classpath_mode = ReduceClasspathMode::JavabuilderReduced;
                }
                "--reduce_classpath_mode" => {
                    self.reduce_classpath_mode =
                        ReduceClasspathMode::value_of(&get_argument(&mut arg_queue, &arg)?)?;
                }
                "--full_classpath_length" => {
                    self.full_classpath_length =
                        integer_parse_int(&get_argument(&mut arg_queue, &arg)?)?;
                }
                "--reduced_classpath_length" => {
                    self.reduced_classpath_length =
                        integer_parse_int(&get_argument(&mut arg_queue, &arg)?)?;
                }
                "--generated_sources_output" => {
                    self.generated_sources_output_jar = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--output_manifest_proto" => {
                    self.manifest_proto_path = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--sources" => {
                    self.source_files
                        .extend(collect_flag_arguments(&mut arg_queue, "-"));
                }
                "--source_jars" => {
                    self.source_jars
                        .extend(collect_flag_arguments(&mut arg_queue, "-"));
                }
                "--classpath" => {
                    self.class_path
                        .extend(collect_flag_arguments(&mut arg_queue, "-"));
                }
                "--sourcepath" => {
                    // TODO(#970): Consider whether we want to use --sourcepath for resolving of
                    // #970.
                    self.source_path
                        .extend(collect_flag_arguments(&mut arg_queue, "-"));
                }
                "--bootclasspath" => {
                    self.boot_class_path
                        .extend(collect_flag_arguments(&mut arg_queue, "-"));
                }
                "--system" => {
                    self.system = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--processorpath" => {
                    self.processor_path
                        .extend(collect_flag_arguments(&mut arg_queue, "-"));
                }
                "--processors" => {
                    collect_processor_arguments(&mut self.processor_names, &mut arg_queue, "-")?;
                }
                "--output" => {
                    self.output_jar = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--native_header_output" => {
                    self.native_header_output = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--post_processor" => {
                    self.add_external_post_processor(&mut arg_queue, &arg)?;
                }
                "--compress_jar" => {
                    self.compress_jar = true;
                }
                "--target_label" => {
                    self.target_label = Some(get_argument(&mut arg_queue, &arg)?);
                }
                "--injecting_rule_kind" => {
                    self.injecting_rule_kind = Some(get_argument(&mut arg_queue, &arg)?);
                }
                _ => {
                    return Err(InvalidCommandLineException::new(format!(
                        "unknown option : '{arg}'"
                    ))
                    .into());
                }
            }
        }
        Ok(())
    }

    /// Moves each `-sourcepath <path>` pair out of the javacopts into the source path (the path
    /// split at `File.pathSeparatorChar`).
    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:217 OptionsParser.sourcePathFromJavacOpts
    fn source_path_from_javac_opts(&mut self) {
        let mut i = 0;
        while i < self.javac_opts.len() {
            if self.javac_opts[i] == "-sourcepath" && i + 1 < self.javac_opts.len() {
                // it.remove() of "-sourcepath", then of the element after it.
                let path = self.javac_opts.remove(i + 1);
                self.javac_opts.remove(i);
                self.source_path.extend(classpath_splitter_split(&path));
            } else {
                i += 1;
            }
        }
    }

    /// `addExternalPostProcessor`: the processor's name, then its arguments up to the next
    /// `--` flag.
    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:336 OptionsParser.addExternalPostProcessor
    fn add_external_post_processor(
        &mut self,
        args: &mut VecDeque<String>,
        arg: &str,
    ) -> Result<(), OptionsParserError> {
        let processor_name = get_argument(args, arg)?;
        let arguments = collect_flag_arguments(args, "--");
        self.post_processors.insert(processor_name, arguments);
        Ok(())
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:344 OptionsParser.getJavacOpts
    pub fn get_javac_opts(&self) -> Vec<String> {
        match &self.normalizer {
            Some(normalizer) => match *normalizer {},
            None => self.javac_opts.clone(),
        }
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:348 OptionsParser.directJars
    pub fn direct_jars(&self) -> &IndexSet<String> {
        &self.direct_jars
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:352 OptionsParser.getStrictJavaDeps
    pub fn get_strict_java_deps(&self) -> Option<&str> {
        self.strict_java_deps.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:356 OptionsParser.getFixDepsTool
    pub fn get_fix_deps_tool(&self) -> Option<&str> {
        self.fix_deps_tool.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:360 OptionsParser.getOutputDepsProtoFile
    pub fn get_output_deps_proto_file(&self) -> Option<&str> {
        self.output_deps_proto_file.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:364 OptionsParser.getDepsArtifacts
    pub fn get_deps_artifacts(&self) -> &IndexSet<String> {
        &self.deps_artifacts
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:368 OptionsParser.reduceClasspathMode
    pub fn reduce_classpath_mode(&self) -> ReduceClasspathMode {
        self.reduce_classpath_mode
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:372 OptionsParser.fullClasspathLength
    pub fn full_classpath_length(&self) -> i32 {
        self.full_classpath_length
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:376 OptionsParser.reducedClasspathLength
    pub fn reduced_classpath_length(&self) -> i32 {
        self.reduced_classpath_length
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:380 OptionsParser.getGeneratedSourcesOutputJar
    pub fn get_generated_sources_output_jar(&self) -> Option<&str> {
        self.generated_sources_output_jar.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:384 OptionsParser.getManifestProtoPath
    pub fn get_manifest_proto_path(&self) -> Option<&str> {
        self.manifest_proto_path.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:388 OptionsParser.getSourceFiles
    pub fn get_source_files(&self) -> &[String] {
        &self.source_files
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:392 OptionsParser.getSourceJars
    pub fn get_source_jars(&self) -> &[String] {
        &self.source_jars
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:396 OptionsParser.getClassPath
    pub fn get_class_path(&self) -> &[String] {
        &self.class_path
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:400 OptionsParser.getBootClassPath
    pub fn get_boot_class_path(&self) -> &[String] {
        &self.boot_class_path
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:404 OptionsParser.getSystem
    pub fn get_system(&self) -> Option<&str> {
        self.system.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:408 OptionsParser.getSourcePath
    pub fn get_source_path(&self) -> &[String] {
        &self.source_path
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:412 OptionsParser.getProcessorPath
    pub fn get_processor_path(&self) -> &[String] {
        &self.processor_path
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:416 OptionsParser.getProcessorNames
    pub fn get_processor_names(&self) -> &[String] {
        &self.processor_names
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:420 OptionsParser.getOutputJar
    pub fn get_output_jar(&self) -> Option<&str> {
        self.output_jar.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:425 OptionsParser.getNativeHeaderOutput
    pub fn get_native_header_output(&self) -> Option<&str> {
        self.native_header_output.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:429 OptionsParser.getPostProcessors
    pub fn get_post_processors(&self) -> &IndexMap<String, Vec<String>> {
        &self.post_processors
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:433 OptionsParser.compressJar
    pub fn compress_jar(&self) -> bool {
        self.compress_jar
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:437 OptionsParser.getTargetLabel
    pub fn get_target_label(&self) -> Option<&str> {
        self.target_label.as_deref()
    }

    // Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:441 OptionsParser.getInjectingRuleKind
    pub fn get_injecting_rule_kind(&self) -> Option<&str> {
        self.injecting_rule_kind.as_deref()
    }
}

/// Pre-processes an argument list, expanding options @filename to read in the content of the
/// file and add it to the list of arguments.
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:237 OptionsParser.expandArguments
fn expand_arguments(args: &[String]) -> std::io::Result<VecDeque<String>> {
    let mut expanded = VecDeque::with_capacity(args.len());
    for arg in args {
        expand_argument(&mut expanded, arg)?;
    }
    Ok(expanded)
}

/// Expands a single argument, expanding options @filename to read in the content of the file
/// and add it to the list of processed arguments. The @ itself can be escaped with @@.
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:253 OptionsParser.expandArgument
fn expand_argument(expanded: &mut VecDeque<String>, arg: &str) -> std::io::Result<()> {
    if let Some(rest) = arg.strip_prefix("@@") {
        // arg.substring(1): one '@' stays.
        expanded.push_back(format!("@{rest}"));
    } else if let Some(path) = arg.strip_prefix('@') {
        for line in files_read_all_lines(path)? {
            if !line.is_empty() {
                expand_argument(expanded, &line)?;
            }
        }
    } else {
        expanded.push_back(arg.to_owned());
    }
    Ok(())
}

/// `Files.readAllLines(Paths.get(path), UTF_8)`: the file decoded as UTF-8 (malformed input is
/// an `IOException`), split into lines at `\n`, `\r` and `\r\n` (`BufferedReader.readLine`: a
/// final terminator does not start an empty line).
// Java (JDK): java/nio/file/Files.java:3084 Files.readAllLines
// Java (JDK): java/io/BufferedReader.java:399 BufferedReader.readLine
fn files_read_all_lines(path: &str) -> std::io::Result<Vec<String>> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8(bytes)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    let mut pending = false;
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                lines.push(std::mem::take(&mut current));
                pending = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
                pending = false;
            }
            _ => {
                current.push(c);
                pending = true;
            }
        }
    }
    if pending {
        lines.push(current);
    }
    Ok(lines)
}

/// Collects the arguments for a command line flag until it finds a flag that starts with the
/// terminatorPrefix (which is put back).
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:275 OptionsParser.collectFlagArguments
fn collect_flag_arguments(args: &mut VecDeque<String>, terminator_prefix: &str) -> Vec<String> {
    let mut output = Vec::new();
    while let Some(arg) = args.pop_front() {
        if arg.starts_with(terminator_prefix) {
            args.push_front(arg);
            break;
        }
        output.push(arg);
    }
    output
}

/// Returns a list of javacopts. Reads options until a terminating `"--"` is reached, to support
/// parsing javacopts that start with `--` (e.g. --release).
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:290 OptionsParser.readJavacopts
fn read_javacopts(
    javacopts: &mut Vec<String>,
    argument_deque: &mut VecDeque<String>,
) -> Result<(), OptionsParserError> {
    while let Some(arg) = argument_deque.pop_front() {
        if arg == "--" {
            return Ok(());
        }
        javacopts.push(arg);
    }
    Err(OptionsParserError::IllegalArgument(
        "javacopts should be terminated by `--`".to_owned(),
    ))
}

/// `CLASSPATH_SPLITTER.split(path)`: Guava
/// `Splitter.on(File.pathSeparatorChar).trimResults().omitEmptyStrings()`, with Linux's path
/// separator `':'`.
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:301 OptionsParser.CLASSPATH_SPLITTER
fn classpath_splitter_split(path: &str) -> Vec<String> {
    path.split(':')
        .map(|s| s.trim_matches(is_guava_whitespace))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Guava `CharMatcher.whitespace()` (the matcher of `Splitter.trimResults()`).
// Java (Guava): com/google/common/base/CharMatcher.java CharMatcher.Whitespace
fn is_guava_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'..='\u{000D}'
            | '\u{0020}'
            | '\u{0085}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

/// Collects the arguments for the --processors command line flag until it finds a flag that
/// starts with the terminatorPrefix.
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:312 OptionsParser.collectProcessorArguments
fn collect_processor_arguments(
    output: &mut Vec<String>,
    args: &mut VecDeque<String>,
    terminator_prefix: &str,
) -> Result<(), OptionsParserError> {
    while let Some(arg) = args.pop_front() {
        if arg.starts_with(terminator_prefix) {
            args.push_front(arg);
            break;
        }
        if arg.contains(',') {
            return Err(InvalidCommandLineException::new(format!(
                "processor argument may not contain commas: {arg}"
            ))
            .into());
        }
        output.push(arg);
    }
    Ok(())
}

/// The flag's argument: `args.remove()`, whose `NoSuchElementException` (no message) becomes
/// the cause of an `InvalidCommandLineException`.
// Java: src/java_tools/buildjar/java/com/google/devtools/build/buildjar/OptionsParser.java:327 OptionsParser.getArgument
fn get_argument(
    args: &mut VecDeque<String>,
    arg: &str,
) -> Result<String, InvalidCommandLineException> {
    args.pop_front().ok_or_else(|| {
        InvalidCommandLineException::with_cause(
            format!("{arg}: missing argument"),
            "java.util.NoSuchElementException",
        )
    })
}

/// `Integer.parseInt(s)` (radix 10): an optional sign, then digits by `Character.digit(char,
/// 10)` over the UTF-16 units (non-ASCII decimal digits count), within `int`'s range.
// Java (JDK): java/lang/Integer.java:518 Integer.parseInt
// Java (JDK): java/lang/NumberFormatException.java:63 NumberFormatException.forInputString
fn integer_parse_int(s: &str) -> Result<i32, OptionsParserError> {
    const RADIX: i32 = 10;
    let for_input_string =
        || OptionsParserError::NumberFormat(format!("For input string: \"{s}\""));
    let units: Vec<u16> = s.encode_utf16().collect();
    let len = units.len();
    if len == 0 {
        return Err(OptionsParserError::NumberFormat(
            "For input string: \"\"".to_owned(),
        ));
    }
    let digit_of = |unit: u16| -> i32 {
        blaze_util::java_character::digit(unit, RADIX as u32).map_or(-1, |d| d as i32)
    };
    let mut digit: i32 = !0xFF;
    let mut i = 0;
    let first_char = units[i];
    i += 1;
    if first_char != u16::from(b'-') && first_char != u16::from(b'+') {
        digit = digit_of(first_char);
    }
    if digit >= 0 || (digit == !0xFF && len > 1) {
        let limit = if first_char != u16::from(b'-') {
            i32::MIN + 1
        } else {
            i32::MIN
        };
        let multmin = limit / RADIX;
        let mut result = -(digit & 0xFF);
        let mut in_range = true;
        // The sum is kept at or below zero: i32 reaches one further below zero than above.
        while i < len {
            digit = digit_of(units[i]);
            i += 1;
            if digit < 0 {
                break;
            }
            in_range = result > multmin || (result == multmin && digit <= RADIX * multmin - limit);
            if !in_range {
                break;
            }
            result = RADIX * result - digit;
        }
        if in_range && i == len && digit >= 0 {
            return Ok(if first_char != u16::from(b'-') {
                -result
            } else {
                result
            });
        }
    }
    Err(for_input_string())
}
