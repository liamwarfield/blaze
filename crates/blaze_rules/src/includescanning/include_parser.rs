//! `IncludeParser`: scans a source file for `#include` lines (and `#include_next`, `#import`,
//! `__has_include`) and the include hints that help it with computed includes.

use std::fmt;
use std::io::Read;

use blaze_actions::Artifact;
use blaze_exec::analysis::actions::get_input_path;
use blaze_exec::exec::action_execution_context::ActionExecutionContext;
use blaze_util::profiler::{Profiler, ProfilerTask};
use blaze_vfs::PathFragment;

use blaze_exec::actions::{ExecException, UserExecException};
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use blaze_util::rate_limit::{RateLimitPeriod, TimeUnit};

use super::spawn_include_scanner::SpawnIncludeScanner;
use crate::cpp::include_scanner::IncludeScanningError;

/// File types supported by the grep-includes binary.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:90 IncludeParser.GrepIncludesFileType
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrepIncludesFileType {
    Cpp,
    Swig,
}

impl GrepIncludesFileType {
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:100 GrepIncludesFileType.getFileType
    pub fn get_file_type(&self) -> &'static str {
        match self {
            GrepIncludesFileType::Cpp => "c++",
            GrepIncludesFileType::Swig => "swig",
        }
    }
}

/// The type of a hints [`Rule`].
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:112 Rule.Type
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleType {
    Path,
    File,
    IncludeQuote,
    IncludeAngle,
}

impl RuleType {
    /// `Type.valueOf(name)`.
    fn value_of(name: &str) -> Result<RuleType, String> {
        match name {
            "PATH" => Ok(RuleType::Path),
            "FILE" => Ok(RuleType::File),
            "INCLUDE_QUOTE" => Ok(RuleType::IncludeQuote),
            "INCLUDE_ANGLE" => Ok(RuleType::IncludeAngle),
            // Enum.valueOf: IllegalArgumentException("No enum constant " + canonical name).
            other => Err(format!(
                "No enum constant com.google.devtools.build.lib.includescanning.IncludeParser.Rule.Type.{other}"
            )),
        }
    }
}

impl fmt::Display for RuleType {
    /// The Java enum constant's name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RuleType::Path => "PATH",
            RuleType::File => "FILE",
            RuleType::IncludeQuote => "INCLUDE_QUOTE",
            RuleType::IncludeAngle => "INCLUDE_ANGLE",
        })
    }
}

/// What the constructors of a [`Rule`] throw.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RuleError {
    /// `PatternSyntaxException`, with its message.
    PatternSyntax(String),
    /// `IllegalArgumentException`, with its message.
    IllegalArgument(String),
}

/// Immutable object representation of the four columns making up a single Rule in a Hints set.
///
/// No build reaches a rule at the pin: Bazel's `IncludeScanningModule.getIncludeHintsFilename()`
/// returns null (`IncludeScanningModule.java:90`, no override), so the module's hints are
/// [`HintsRules::empty`]. The rules are ported all the same (root's ruling of 2026-12-04).
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:111 IncludeParser.Rule
#[derive(Clone, Debug)]
pub struct Rule {
    rule_type: RuleType,
    pattern: blaze_util::java_regex::Pattern,
    find_root: String,
    find_filter: Option<String>,
}

impl Rule {
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:124 Rule.<init>
    fn new(
        rule_type: &str,
        pattern: &str,
        find_root: &str,
        find_filter: Option<&str>,
    ) -> Result<Rule, RuleError> {
        // Type.valueOf(type.trim().toUpperCase())
        let rule_type = RuleType::value_of(&java_trim(rule_type).to_uppercase())
            .map_err(RuleError::IllegalArgument)?;
        // Pattern.compile("^" + pattern + "$")
        let pattern = blaze_util::java_regex::Pattern::compile_with_syntax_exception(
            &format!("^{pattern}$"),
            0,
        )
        .map_err(|e| RuleError::PatternSyntax(e.get_message()))?;
        Ok(Rule {
            rule_type,
            pattern,
            find_root: find_root.replace('\\', "$"),
            find_filter: find_filter.map(str::to_owned),
        })
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:131 Rule.<init>
    fn new_without_filter(
        rule_type: &str,
        pattern: &str,
        find_root: &str,
    ) -> Result<Rule, RuleError> {
        let rule = Rule::new(rule_type, pattern, find_root, None)?;
        // Preconditions.checkArgument(type is INCLUDE_QUOTE or INCLUDE_ANGLE, this)
        if rule.rule_type != RuleType::IncludeQuote && rule.rule_type != RuleType::IncludeAngle {
            return Err(RuleError::IllegalArgument(rule.to_string()));
        }
        Ok(rule)
    }
}

impl fmt::Display for Rule {
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:138 Rule.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} {} {}",
            self.rule_type,
            self.pattern.pattern(),
            self.find_root,
            self.find_filter.as_deref().unwrap_or("null")
        )
    }
}

/// `String.trim()`: removes the chars `<= ' '` at both ends.
fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// `Pattern.compile("\\s+").split(line)`: `\s` is `[ \t\n\x0B\f\r]`; trailing empty strings
/// are dropped (`split(input, 0)`).
fn split_on_whitespace(line: &str) -> Vec<&str> {
    let is_ws = |c: char| matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r');
    let mut tokens: Vec<&str> = line.split(is_ws).collect();
    // Runs of whitespace are one separator: drop the empty strings between them, but keep a
    // leading empty string (Java keeps it when the input starts with a separator).
    let leading_empty = tokens.first().is_some_and(|t| t.is_empty()) && line.len() > 0;
    tokens.retain(|t| !t.is_empty());
    if leading_empty {
        tokens.insert(0, "");
    }
    tokens
}

/// `SkyValue` encapsulating the source-state-dependent part of [`Hints`].
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:144 IncludeParser.HintsRules
#[derive(Clone, Debug, Default)]
pub struct HintsRules {
    rules: Vec<Rule>,
}

impl HintsRules {
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:145 HintsRules.EMPTY
    pub fn empty() -> HintsRules {
        HintsRules { rules: Vec::new() }
    }
}

/// This class is a representation of the INCLUDE_HINTS file. The hints file contains
/// regexp-based rules to help this simple include scanner cope with computed includes, which
/// would otherwise require a full preprocessor with symbol support.
///
/// The hints file is read, line by line, into a list of rules each of which encapsulates a line
/// of four columns: `"file"|"path"  match-pattern  find-root  find-filter` (or three columns,
/// `"include_quote"|"include_angle"  match-pattern  inclusion`).
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:182 IncludeParser.Hints
pub struct Hints {
    rules: Vec<Rule>,
    artifact_factory:
        Option<std::sync::Arc<blaze_actions::actions::artifact_factory::ArtifactFactory>>,
    /// `fileLevelHintsCache`: `getHintedInclusionsLegacy` by artifact.
    file_level_hints_cache: parking_lot::Mutex<std::collections::HashMap<Artifact, Vec<Artifact>>>,
}

impl fmt::Debug for Hints {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hints").field("rules", &self.rules).finish()
    }
}

impl Hints {
    /// `ALLOWED_PREFIX`.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:184 Hints.ALLOWED_PREFIX
    pub const ALLOWED_PREFIX: &'static str = "third_party/";

    /// Constructs a hint set for a given INCLUDE_HINTS file to read.
    ///
    /// PORT: Java's `syscallCache` field is the command's `env.getSyscallCache()`, the same cache
    /// the executor gives every `ActionExecutionContext` (`SkyframeExecutor.setSyscallCache`); the
    /// lookups that use it take it from the context (see
    /// [`Hints::get_file_level_hinted_inclusions_legacy`]). `artifact_factory` is `None` only in
    /// tests that never expand a FILE rule.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:205 Hints.<init>
    pub fn new(
        hints_rules: HintsRules,
        artifact_factory: Option<
            std::sync::Arc<blaze_actions::actions::artifact_factory::ArtifactFactory>,
        >,
    ) -> Hints {
        Hints {
            rules: hints_rules.rules,
            artifact_factory,
            file_level_hints_cache: parking_lot::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// `Hints.getRules(hintsFile)`: the rules of an INCLUDE_HINTS file; the error is the
    /// `IOException`'s message.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:211 Hints.getRules
    pub fn get_rules(hints_file: &blaze_vfs::Path) -> Result<HintsRules, String> {
        let mut bytes = Vec::new();
        // hintsFile.getInputStream(): FileInputStream's FileNotFoundException("<path> (<reason>)").
        let read = hints_file
            .get_input_stream()
            .and_then(|mut is| is.read_to_end(&mut bytes));
        if let Err(e) = read {
            let reason = match e.raw_os_error() {
                Some(errno) => blaze_shell::java_process::strerror(errno),
                None => e.to_string(),
            };
            return Err(format!("{hints_file} ({reason})"));
        }
        // CharStreams.readLines(new InputStreamReader(is, UTF_8)): lines end at \n, \r\n or \r.
        let text = blaze_util::string_encoding::java_new_string_utf8(&bytes);
        let mut rules: Vec<Rule> = Vec::new();
        for line in java_read_lines(&text) {
            let line = java_trim(line);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let tokens = split_on_whitespace(line);
            let rule = if tokens.len() == 3 {
                Rule::new_without_filter(tokens[0], tokens[1], tokens[2])
            } else if tokens.len() == 4 {
                // ALLOWED_PATTERN: "^\\(*" + ALLOWED_PREFIX + ".*"
                let allowed = blaze_util::java_regex::Pattern::compile(
                    &format!("^\\(*{}.*", Self::ALLOWED_PREFIX),
                    0,
                )
                .expect("ALLOWED_PATTERN compiles");
                if !allowed.matches(tokens[1]) {
                    return Err(format!(
                        "Illegal hint regex on: {line}\n{} does not match only paths in {}",
                        tokens[1],
                        Self::ALLOWED_PREFIX
                    ));
                }
                Rule::new(tokens[0], tokens[1], tokens[2], Some(tokens[3]))
            } else {
                return Err(format!("Malformed hint line: {line}"));
            };
            match rule {
                Ok(rule) => rules.push(rule),
                Err(RuleError::PatternSyntax(message)) => {
                    return Err(format!("Malformed hint regex on: {line}\n  {message}"));
                }
                Err(RuleError::IllegalArgument(message)) => {
                    return Err(format!("Invalid type on: {line}\n  {message}"));
                }
            }
        }
        Ok(HintsRules { rules })
    }

    /// Returns the "file" type hinted inclusions for a given path, caching results by path.
    ///
    /// `syscall_cache` is Java's `Hints.syscallCache` (see [`Hints::new`]).
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:248 Hints.getFileLevelHintedInclusionsLegacy
    pub fn get_file_level_hinted_inclusions_legacy(
        &self,
        path: &Artifact,
        syscall_cache: &std::sync::Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    ) -> Vec<Artifact> {
        if !path
            .get_exec_path_string()
            .starts_with(Self::ALLOWED_PREFIX)
        {
            return Vec::new();
        }
        // fileLevelHintsCache.get(path): computed once per artifact.
        if let Some(cached) = self.file_level_hints_cache.lock().get(path) {
            return cached.clone();
        }
        let hints = self.get_hinted_inclusions_legacy(path, syscall_cache);
        self.file_level_hints_cache
            .lock()
            .entry(path.clone())
            .or_insert(hints)
            .clone()
    }

    /// Returns the "path" type hinted inclusions for the given paths, sorted by exec path;
    /// `Err(ValuesMissing)` when a Skyframe restart is necessary (Java returns null).
    ///
    /// `env` is the action's `getEnvironmentForDiscoveringInputs()`; `event_handler` stands for
    /// its `getListener()` (the action's event handler).
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:262 Hints.getPathLevelHintedInclusions
    pub fn get_path_level_hinted_inclusions(
        &self,
        paths: &[PathFragment],
        env: &mut dyn blaze_exec::exec::action_execution_context::DiscoveryEnvironment,
        event_handler: &dyn blaze_events::ExtendedEventHandler,
    ) -> Result<Vec<Artifact>, IncludeScanningError> {
        const CLASS: &str = "com.google.devtools.build.lib.includescanning.IncludeParser$Hints";
        const METHOD: &str = "getPathLevelHintedInclusions";
        let path_strings: Vec<&str> = paths
            .iter()
            .map(|p| p.get_path_string())
            .filter(|p| p.starts_with(Self::ALLOWED_PREFIX))
            .collect();
        if path_strings.is_empty() {
            return Ok(Vec::new());
        }
        // Delay creation until we know we need one. Use a sorted set to make sure that the
        // results have a stable order and are unique (Artifact.EXEC_PATH_COMPARATOR).
        let mut hints: Option<std::collections::BTreeMap<String, Artifact>> = None;
        let mut rule_paths: Vec<PathFragment> = Vec::new();
        let mut find_filters: Vec<String> = Vec::new();
        for rule in &self.rules {
            if rule.rule_type != RuleType::Path {
                continue;
            }
            let Some(first_match_path_string) =
                path_strings.iter().find(|p| rule.pattern.matches(p))
            else {
                continue;
            };
            hints.get_or_insert_with(std::collections::BTreeMap::new);
            // PathFragment.create(m.replaceFirst(rule.findRoot))
            let relative_path = PathFragment::create(
                &rule
                    .pattern
                    .replace_first(first_match_path_string, &rule.find_root)
                    .unwrap_or_else(|e| panic!("{e}")),
            );
            if !relative_path
                .get_path_string()
                .starts_with(Self::ALLOWED_PREFIX)
            {
                blaze_util::server_logger::warning(
                    CLASS,
                    METHOD,
                    &format!(
                        "Path {} to search after substitution does not start with {}",
                        relative_path.get_path_string(),
                        Self::ALLOWED_PREFIX
                    ),
                    None,
                );
                continue;
            }
            rule_paths.push(relative_path);
            find_filters.push(
                rule.find_filter
                    .clone()
                    .expect("a PATH rule has a find filter"),
            );
        }
        // env.getValuesAndExceptions(rulePaths); if (env.valuesMissing() &&
        // !env.inErrorBubbling()) return null;
        let containing_packages = env
            .get_containing_packages(&rule_paths)
            .map_err(IncludeScanningError::Exec)?
            .ok_or(IncludeScanningError::ValuesMissing)?;
        let mut glob_reads: Vec<blaze_exec::exec::action_execution_context::GlobRead> = Vec::new();
        for ((relative_path, containing), pattern) in rule_paths
            .iter()
            .zip(containing_packages)
            .zip(&find_filters)
        {
            let (package, package_root) = match containing {
                Ok(Some(found)) => found,
                Ok(None) => {
                    blaze_util::server_logger::warning(
                        CLASS,
                        METHOD,
                        &format!(
                            "{} not contained in any package: skipping",
                            relative_path.get_path_string()
                        ),
                        None,
                    );
                    continue;
                }
                Err(e) => {
                    if env.in_error_bubbling() {
                        return Err(IncludeScanningError::NoSuchPackage(e.to_string()));
                    }
                    blaze_util::server_logger::warning(
                        CLASS,
                        METHOD,
                        &format!(
                            "Unexpected exception when looking up containing package for {} \
                             (prodaccess expired?)",
                            relative_path.get_path_string()
                        ),
                        Some(&e.to_string()),
                    );
                    continue;
                }
            };
            let subdir = relative_path.relative_to(package.get_package_fragment());
            glob_reads.push(blaze_exec::exec::action_execution_context::GlobRead {
                package,
                package_root,
                pattern: pattern.clone(),
                subdir,
            });
        }
        // SkyframeLookupResult globResults = env.getValuesAndExceptions(globKeys); a missing
        // value: null.
        let glob_results = env
            .get_glob_matches(&glob_reads)
            .map_err(IncludeScanningError::Exec)?
            .ok_or(IncludeScanningError::ValuesMissing)?;
        let artifact_factory = self
            .artifact_factory
            .as_ref()
            .expect("NullPointerException: Hints.artifactFactory");
        for (glob, result) in glob_reads.iter().zip(glob_results) {
            match result {
                Ok(matches) => {
                    let package_fragment = glob.package.get_package_fragment();
                    let hints = hints.as_mut().expect("a PATH rule matched");
                    for file in matches {
                        let artifact = artifact_factory.get_source_artifact(
                            &package_fragment.get_relative(&file),
                            &glob.package_root,
                        );
                        hints
                            .entry(artifact.get_exec_path_string().to_owned())
                            .or_insert(artifact);
                    }
                }
                // GlobValue.key threw InvalidGlobPatternException: the key was not created.
                Err(blaze_exec::exec::action_execution_context::GlobReadError::InvalidPattern) => {
                    event_handler.handle(&blaze_events::Event::warn(format!(
                        "Error parsing pattern {} for {}",
                        glob.pattern,
                        glob.package
                            .get_package_fragment()
                            .get_relative(&glob.subdir)
                    )));
                }
                Err(blaze_exec::exec::action_execution_context::GlobReadError::Failed(e)) => {
                    if env.in_error_bubbling() {
                        return Err(IncludeScanningError::Io(std::io::Error::other(
                            e.to_string(),
                        )));
                    }
                    blaze_util::server_logger::warning(
                        CLASS,
                        METHOD,
                        &format!(
                            "Unexpected exception when computing glob for {}/{} (prodaccess \
                             expired?)",
                            glob.package, glob.pattern
                        ),
                        Some(&e.to_string()),
                    );
                }
            }
        }
        Ok(hints.map(|h| h.into_values().collect()).unwrap_or_default())
    }

    /// Performs the work of matching a given path against the hints and returns the expanded
    /// paths.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:396 Hints.getHintedInclusionsLegacy
    fn get_hinted_inclusions_legacy(
        &self,
        artifact: &Artifact,
        syscall_cache: &std::sync::Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    ) -> Vec<Artifact> {
        const CLASS: &str = "com.google.devtools.build.lib.includescanning.IncludeParser$Hints";
        const METHOD: &str = "getHintedInclusionsLegacy";
        let path_string = artifact.get_exec_path().get_path_string();
        let source_root = artifact.get_root().get_root();
        // Delay creation until we know we need one. Use a TreeSet to make sure that the results
        // are sorted with a stable order and unique.
        let mut hints: Option<std::collections::BTreeSet<blaze_vfs::Path>> = None;
        for rule in &self.rules {
            if rule.rule_type != RuleType::File {
                continue;
            }
            if !rule.pattern.matches(path_string) {
                continue;
            }
            let hints = hints.get_or_insert_with(std::collections::BTreeSet::new);
            // m.replaceFirst(rule.findRoot): an exception of a bad replacement is not caught.
            let relative_path = rule
                .pattern
                .replace_first(path_string, &rule.find_root)
                .unwrap_or_else(|e| panic!("{e}"));
            if !relative_path.starts_with(Self::ALLOWED_PREFIX) {
                blaze_util::server_logger::warning(
                    CLASS,
                    METHOD,
                    &format!(
                        "Path {relative_path} to search after substitution does not start with {}",
                        Self::ALLOWED_PREFIX
                    ),
                    None,
                );
                continue;
            }
            let root = source_root.get_relative(&PathFragment::create(&relative_path));

            let log_fine = blaze_util::server_logger::is_loggable(
                blaze_util::server_logger::Level::Fine,
                CLASS,
            );
            // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:422 Hints.getHintedInclusionsLegacy
            if log_fine {
                blaze_util::server_logger::fine(
                    CLASS,
                    METHOD,
                    &format!("hint for {} {path_string} root: {root}", rule.rule_type),
                );
            }
            // The assumption is made here that all files specified by this hint are under the same
            // package path as the original file -- this filesystem tree traversal is completely
            // ignorant of package paths. This could be violated if there were a hint that resolved
            // to foo/**/*.h, there was a package foo/bar, and the packages foo and foo/bar were in
            // different package paths. In that case, this traversal would fail to pick up
            // foo/bar/**/*.h. No examples of this currently exist in the INCLUDE_HINTS file.
            // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:431 Hints.getHintedInclusionsLegacy
            if log_fine {
                blaze_util::server_logger::fine(
                    CLASS,
                    METHOD,
                    &format!(
                        "Globbing: {root} {}",
                        rule.find_filter.as_deref().unwrap_or("null")
                    ),
                );
            }
            // new UnixGlob.Builder(root, syscallCache).addPattern(rule.findFilter).glob()
            let mut builder = blaze_packages::build::unix_glob::UnixGlobBuilder::new(
                root,
                std::sync::Arc::new(SyscallCacheFilesystemOps(syscall_cache.clone())),
            );
            builder.add_pattern(
                rule.find_filter
                    .as_deref()
                    .expect("a FILE rule has a filter"),
            );
            match builder.glob() {
                Ok(paths) => hints.extend(paths),
                // catch (UnixGlob.BadPattern | IOException e)
                Err(e) => blaze_util::server_logger::warning(
                    CLASS,
                    METHOD,
                    "Error in hint expansion",
                    Some(&e.to_string()),
                ),
            }
        }
        let Some(hints) = hints.filter(|h| !h.is_empty()) else {
            return Vec::new();
        };
        // Transform paths into source artifacts (all hints must be to source artifacts).
        let artifact_factory = self
            .artifact_factory
            .as_ref()
            .expect("NullPointerException: Hints.artifactFactory");
        hints
            .iter()
            .map(|hint| {
                artifact_factory.get_source_artifact(&source_root.relativize(hint), source_root)
            })
            .collect()
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:454 Hints.getHintedInclusions
    fn get_hinted_inclusions(&self, path: &Artifact) -> Vec<Inclusion> {
        let path_string = path.get_exec_path_string();
        // Delay creation until we know we need one. Use a LinkedHashSet to make sure that the
        // results are sorted with a stable order and unique.
        let mut hints: indexmap::IndexSet<Inclusion> = indexmap::IndexSet::new();
        for rule in &self.rules {
            if rule.rule_type != RuleType::IncludeAngle && rule.rule_type != RuleType::IncludeQuote
            {
                continue;
            }
            if !rule.pattern.matches(path_string) {
                continue;
            }
            let inclusion = Inclusion::create(
                &rule.find_root,
                if rule.rule_type == RuleType::IncludeQuote {
                    Kind::Quote
                } else {
                    Kind::Angle
                },
            );
            const CLASS: &str = "com.google.devtools.build.lib.includescanning.IncludeParser$Hints";
            let message = blaze_util::server_logger::is_loggable(
                blaze_util::server_logger::Level::Fine,
                CLASS,
            )
            .then(|| {
                format!(
                    "hint for {} {path_string} root: {inclusion}",
                    rule.rule_type
                )
            });
            hints.insert(inclusion);
            // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:474 Hints.getHintedInclusions
            if let Some(message) = message {
                blaze_util::server_logger::fine(CLASS, "getHintedInclusions", &message);
            }
        }
        hints.into_iter().collect()
    }
}

/// `SyscallCache` as `UnixGlob.FilesystemOps` (Java's `SyscallCache extends FilesystemOps`): its
/// `statIfFound(path)` follows symlinks (`SyscallCache.java:61`), its `readdir` does not.
struct SyscallCacheFilesystemOps(std::sync::Arc<dyn blaze_vfs::syscall_cache::SyscallCache>);

impl blaze_packages::build::unix_glob::FilesystemOps for SyscallCacheFilesystemOps {
    fn stat_if_found(
        &self,
        path: &blaze_vfs::Path,
    ) -> std::io::Result<Option<blaze_vfs::FileStatus>> {
        self.0.stat_if_found(path, blaze_vfs::Symlinks::Follow)
    }

    fn readdir(&self, path: &blaze_vfs::Path) -> std::io::Result<Vec<blaze_vfs::Dirent>> {
        self.0.readdir(path)
    }
}

/// `CharStreams.readLines`: the lines of `text`, each ending at `\n`, `\r\n` or `\r` (without
/// it); no empty last line after a final terminator.
fn java_read_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                lines.push(&text[start..i]);
                start = i + 1;
            }
            b'\r' => {
                lines.push(&text[start..i]);
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// The format of the #include in the source file -- quoted, angle bracket, etc.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:496 Inclusion.Kind
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Quote includes: `#include "name"`.
    Quote,
    /// Angle bracket includes: `#include <name>`.
    Angle,
    /// Quote next includes: `#include_next "name"`.
    NextQuote,
    /// Angle next includes: `#include_next <name>`.
    NextAngle,
}

impl Kind {
    /// Returns true if this is an `#include_next` inclusion.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:510 Kind.isNext
    pub fn is_next(&self) -> bool {
        matches!(self, Kind::NextAngle | Kind::NextQuote)
    }
}

impl fmt::Display for Kind {
    /// The Java enum constant's name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Kind::Quote => "QUOTE",
            Kind::Angle => "ANGLE",
            Kind::NextQuote => "NEXT_QUOTE",
            Kind::NextAngle => "NEXT_ANGLE",
        })
    }
}

/// An immutable inclusion tuple. This models an `#include` or `#include_next` line in a file
/// without the context how this file got included.
///
/// PORT: Java interns the instances (`BlazeInterners.newWeakInterner`); equality is by value
/// either way.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:492 IncludeParser.Inclusion
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:543 Inclusion.equals
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:554 Inclusion.hashCode
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Inclusion {
    /// The kind of inclusion.
    pub kind: Kind,
    /// The relative path of the inclusion.
    pub path_fragment: PathFragment,
}

impl Inclusion {
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:525 Inclusion.create
    pub fn create(include_target: &str, kind: Kind) -> Inclusion {
        Inclusion {
            kind,
            path_fragment: PathFragment::create(include_target),
        }
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:529 Inclusion.create
    pub fn create_from_fragment(path_fragment: PathFragment, kind: Kind) -> Inclusion {
        Inclusion {
            kind,
            path_fragment,
        }
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:533 Inclusion.getPathString
    pub fn get_path_string(&self) -> &str {
        self.path_fragment.get_path_string()
    }
}

impl fmt::Display for Inclusion {
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:538 Inclusion.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind, self.path_fragment.get_path_string())
    }
}

/// `Character.isWhitespace(c)` for a code point below 256: `\t`, `\n`, `\u000B`, `\f`, `\r`,
/// `\u001C`..`\u001F` and the space separator `' '` (U+00A0 is a non-breaking space and U+0085
/// a control character, so neither counts).
fn is_java_whitespace(c: u8) -> bool {
    matches!(c, 0x09..=0x0D | 0x1C..=0x1F | 0x20)
}

/// Skips whitespace, \+NL pairs, and block-style /* */ comments. Assumes line comments are
/// handled outside. Does not handle digraphs, trigraphs or decahexagraphs.
///
/// Returns the resulting position after skipping whitespace and comments.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:579 IncludeParser.skipWhitespace
pub(crate) fn skip_whitespace(chars: &[u8], mut pos: usize, end: usize) -> usize {
    while pos < end {
        if is_java_whitespace(chars[pos]) {
            pos += 1;
        } else if chars[pos] == b'\\' && pos + 1 < end && chars[pos + 1] == b'\n' {
            pos += 1;
        } else if chars[pos] == b'/' && pos + 1 < end && chars[pos + 1] == b'*' {
            pos += 2;
            while pos + 1 < end {
                let c = chars[pos];
                pos += 1;
                if c == b'*' && chars[pos] == b'/' {
                    pos += 1;
                    break; // proper comment end
                }
            }
        } else {
            // not whitespace
            return pos;
        }
    }
    pos // pos == len, meaning we fell off the end.
}

// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:602 IncludeParser.HAS_INCLUDE
const HAS_INCLUDE: &[u8] = b"__has_include";
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:604 IncludeParser.NECESSARY_HAS_INCLUDE_LENGTH
const NECESSARY_HAS_INCLUDE_LENGTH: usize = HAS_INCLUDE.len() + 5;

/// Returns the index of `chars` after the first occurrence of "__has_include" or -1 if no such
/// occurrence exists. Also requires that there be at least 5 characters after the
/// "__has_include", corresponding to a pair of parentheses and angle brackets/quotes and a
/// filename.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:614 IncludeParser.skipThroughHasInclude
fn skip_through_has_include(chars: &[u8], mut pos: i64, end: usize) -> i64 {
    let last_pos = end as i64 - NECESSARY_HAS_INCLUDE_LENGTH as i64;
    while pos <= last_pos {
        let mut cur_pos = 0usize;
        while cur_pos < HAS_INCLUDE.len() && chars[pos as usize + cur_pos] == HAS_INCLUDE[cur_pos] {
            cur_pos += 1;
        }
        if cur_pos == HAS_INCLUDE.len() {
            return pos + cur_pos as i64;
        }
        // We're looking for "__has_include" as a preprocessing token, which means that it cannot
        // start in the middle of any characters we've already processed, nor at the mismatching
        // character.
        pos += cur_pos as i64 + 1;
    }
    -1
}

/// Checks for and skips a given token. Returns the resulting position if found, otherwise -1.
///
/// Like Java, a token that ends exactly at `end` is not found (the loop ends before the
/// position after the token is returned).
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:641 IncludeParser.expect
pub(crate) fn expect(chars: &[u8], mut pos: usize, end: usize, expected: &[u8]) -> i64 {
    let mut si = 0usize;
    while pos < end {
        if si == expected.len() {
            return pos as i64;
        }
        let c = chars[pos];
        pos += 1;
        let e = expected[si];
        si += 1;
        if c != e {
            return -1;
        }
    }
    -1
}

/// Finds the index of a given character token from a starting pos; -1 if not found.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:663 IncludeParser.indexOf
fn index_of(chars: &[u8], mut pos: usize, end: usize, echar: u8) -> i64 {
    while pos < end {
        if chars[pos] == echar {
            return pos as i64;
        }
        pos += 1;
    }
    -1
}

/// Position of found include together with information about how to process the remaining
/// include line further.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:933 IncludeParser.IncludesKeywordData
#[derive(Clone, Copy, Debug)]
struct IncludesKeywordData {
    pos: i64,
    can_have_next: bool,
    has_parens: bool,
}

impl IncludesKeywordData {
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:934 IncludesKeywordData.NONE
    const NONE: IncludesKeywordData = IncludesKeywordData {
        pos: -1,
        can_have_next: false,
        has_parens: false,
    };

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:945 IncludesKeywordData.normal
    fn normal(pos: i64) -> IncludesKeywordData {
        IncludesKeywordData {
            pos,
            can_have_next: true,
            has_parens: false,
        }
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:949 IncludesKeywordData.importOrSwig
    fn import_or_swig(pos: i64) -> IncludesKeywordData {
        IncludesKeywordData {
            pos,
            can_have_next: false,
            has_parens: false,
        }
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:953 IncludesKeywordData.hasInclude
    fn has_include(pos: i64) -> IncludesKeywordData {
        IncludesKeywordData {
            pos,
            can_have_next: true,
            has_parens: true,
        }
    }
}

/// Scans a source file for include directives.
///
/// PORT: `SwigIncludeParser` (the subclass for `.swig` files, used by `SwigIncludeScanner`) is
/// not ported: nothing in Bazel's rules creates a swig include scanning action.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:84 IncludeParser
#[derive(Debug)]
pub struct IncludeParser {
    /// The externally-scoped immutable hints helper that is shared by all scanners.
    hints: Option<Hints>,
}

impl IncludeParser {
    /// Constructs a new FileParser.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:567 IncludeParser.<init>
    pub fn new(hints: Option<Hints>) -> IncludeParser {
        IncludeParser { hints }
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:484 IncludeParser.getHints
    pub fn get_hints(&self) -> Option<&Hints> {
        self.hints.as_ref()
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:742 IncludeParser.extractInclusion
    pub fn extract_inclusion_from_line(&self, line: &str) -> Option<Inclusion> {
        let bytes = blaze_util::string_encoding::latin1_encode(line);
        self.extract_inclusion(&bytes, 0, bytes.len())
    }

    /// Extracts a new, unresolved Inclusion from a line of source.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:755 IncludeParser.extractInclusion
    fn extract_inclusion(
        &self,
        chars: &[u8],
        line_begin: usize,
        line_end: usize,
    ) -> Option<Inclusion> {
        // expect WS#WS(include|include_next|__has_include\(_next\)?)WS\(?("name"|<name>|<name>)\)?
        let data = self.expect_include_keyword(chars, line_begin, line_end);
        let mut pos = data.pos;
        if pos == -1 || pos == line_end as i64 {
            return None;
        }
        let mut is_next = false;
        if data.can_have_next {
            let npos = expect(chars, pos as usize, line_end, b"_next");
            if npos >= 0 {
                is_next = true;
                pos = npos;
            }
        }
        let mut pos = skip_whitespace(chars, pos as usize, line_end);
        if pos == line_end {
            return None;
        }
        if data.has_parens {
            if chars[pos] != b'(' {
                return None;
            }
            pos += 1;
            pos = skip_whitespace(chars, pos, line_end);
            if pos == line_end {
                return None;
            }
        }
        if chars[pos] == b'"' || chars[pos] == b'<' {
            let qchar = chars[pos];
            pos += 1;
            let spos = pos;
            let close = index_of(
                chars,
                pos + 1,
                line_end,
                if qchar == b'<' { b'>' } else { b'"' },
            );
            if close < 0 {
                return None;
            }
            let pos = close as usize;
            if chars[spos] == b'/' {
                return None; // disallow absolute paths
            }
            // new String(chars, spos, pos - spos): the server's default charset is ISO-8859-1.
            let mut name =
                blaze_util::string_encoding::latin1_decode(&chars[spos..pos]).into_owned();
            if name.contains('\n') {
                // strip any \+NL pairs within name
                name = name.replace("\\\n", "");
            }
            if is_next {
                Some(Inclusion::create(
                    &name,
                    if qchar == b'"' {
                        Kind::NextQuote
                    } else {
                        Kind::NextAngle
                    },
                ))
            } else {
                Some(Inclusion::create(
                    &name,
                    if qchar == b'"' {
                        Kind::Quote
                    } else {
                        Kind::Angle
                    },
                ))
            }
        } else {
            self.create_other_inclusion(&chars[pos..line_end])
        }
    }

    /// Extracts all inclusions from characters of a file.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:813 IncludeParser.extractInclusions
    pub fn extract_inclusions(&self, chars: &[u8]) -> Vec<Inclusion> {
        let mut inclusions = Vec::new();
        let mut line_begin = 0usize; // the first char of each line
        let end = chars.len(); // the file end
        while line_begin < end {
            let mut line_end = line_begin; // the char after the last non-\n in each line
            // skip to the next \n or after end of buffer, ignoring continuations
            while line_end < end {
                if chars[line_end] == b'\n' {
                    break;
                } else if chars[line_end] == b'\\' {
                    line_end += 1;
                    // Java reads chars[lineEnd] unchecked: a file that ends in a backslash
                    // throws ArrayIndexOutOfBoundsException.
                    let Some(&c) = chars.get(line_end) else {
                        panic!(
                            "ArrayIndexOutOfBoundsException: Index {line_end} out of bounds for \
                             length {end}"
                        );
                    };
                    if c == b'\n' {
                        line_end += 1;
                    }
                } else {
                    line_end += 1;
                }
            }

            // TODO(bazel-team) handle multiline block comments /* */.

            // extract the inclusion, and save only the kind we care about.
            if let Some(inclusion) = self.extract_inclusion(chars, line_begin, line_end) {
                if self.is_valid_inclusion_kind(inclusion.kind) {
                    inclusions.push(inclusion);
                }
            }
            line_begin = line_end + 1; // next line starts after the previous line
        }
        inclusions
    }

    /// Extracts all inclusions from a given source file.
    ///
    /// PORT: not applicable, 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`): where Java
    /// parses the file with grep-includes run as a spawn (`remoteIncludeScanner.extractInclusions`:
    /// with a `grep_includes` tool when `shouldParseRemotely` says so, or as the fallback when
    /// reading the file fails), Blaze fails the action. Bazel never sets the tool: rules_cc's
    /// `cc_toolchain.bzl:78-80` reads `_grep_includes` only `if not semantics.is_bazel`, and the
    /// builtins' `semantics.bzl:67` gives the attribute no default.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:861 IncludeParser.extractInclusions
    pub fn extract_inclusions_from_file(
        &self,
        file: &Artifact,
        action_execution_context: &dyn ActionExecutionContext,
        grep_includes: Option<&Artifact>,
        remote_include_scanner: Option<&SpawnIncludeScanner>,
        is_output_file: bool,
    ) -> Result<Vec<Inclusion>, IncludeScanningError> {
        // `remoteIncludeScanner != null && grepIncludes != null`.
        let remote_include_scanner = remote_include_scanner.filter(|_| grep_includes.is_some());
        if let Some(remote_include_scanner) = remote_include_scanner
            && remote_include_scanner.should_parse_remotely(file)?
        {
            return Err(remote_include_extraction_not_applicable());
        }
        if is_output_file && !file_system_supports_input_discovery(action_execution_context) {
            // Ensure that the file's metadata is available, which possibly requires a Skyframe
            // restart.
            let _unused = action_execution_context
                .get_input_metadata_provider()
                .get_input_metadata(&blaze_exec::actions::action_adapters::artifact_input(file))?;
        }
        let mut inclusions = {
            let _c =
                Profiler::instance().profile(ProfilerTask::SCANNER, file.get_exec_path_string());
            let path = get_input_path(action_execution_context, file);
            let read = || -> std::io::Result<Vec<u8>> {
                let mut content = Vec::new();
                path.get_input_stream()?.read_to_end(&mut content)?;
                Ok(content)
            };
            match read() {
                Ok(content) => self.extract_inclusions(&content),
                Err(e) if remote_include_scanner.is_some() => {
                    if let Some(skipped) =
                        FALLBACK_ON_REMOTE_PARSING_RATE_LIMIT.check(std::time::Instant::now())
                    {
                        blaze_util::server_logger::warning(
                            "com.google.devtools.build.lib.includescanning.IncludeParser",
                            "extractInclusions",
                            &format!(
                                "Falling back on remote parsing of {} (cause {}){}",
                                path,
                                blaze_util::io::io_exception_message(&e),
                                FALLBACK_ON_REMOTE_PARSING_RATE_LIMIT.log_context(skipped)
                            ),
                            None,
                        );
                    }
                    return Err(remote_include_extraction_not_applicable());
                }
                Err(e) => return Err(e.into()),
            }
        };
        if let Some(hints) = &self.hints {
            inclusions.extend(hints.get_hinted_inclusions(file));
        }
        Ok(inclusions)
    }

    /// Returns type of the scanned file.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:925 IncludeParser.getFileType
    pub fn get_file_type(&self) -> GrepIncludesFileType {
        GrepIncludesFileType::Cpp
    }

    /// Parses include keyword in the provided char array and returns position immediately after
    /// include keyword or -1 if keyword was not found, along with information to aid future
    /// parsing.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:963 IncludeParser.expectIncludeKeyword
    fn expect_include_keyword(
        &self,
        chars: &[u8],
        position: usize,
        end: usize,
    ) -> IncludesKeywordData {
        let pos = expect(chars, skip_whitespace(chars, position, end), end, b"#");
        if pos > 0 {
            let npos = skip_whitespace(chars, pos as usize, end);
            let pos = expect(chars, npos, end, b"include");
            if pos > 0 {
                return IncludesKeywordData::normal(pos);
            }
            let pos = expect(chars, npos, end, b"import");
            if pos > 0 {
                return IncludesKeywordData::import_or_swig(pos);
            }
            let pos = skip_through_has_include(chars, npos as i64, end);
            if pos > 0 {
                return IncludesKeywordData::has_include(pos);
            }
        }
        IncludesKeywordData::NONE
    }

    /// Returns true if we interested in the given inclusion kind.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:981 IncludeParser.isValidInclusionKind
    fn is_valid_inclusion_kind(&self, _kind: Kind) -> bool {
        true
    }

    /// Returns inclusion object for non-standard inclusion cases or null if inclusion should be
    /// ignored.
    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:990 IncludeParser.createOtherInclusion
    fn create_other_inclusion(&self, _inclusion_content: &[u8]) -> Option<Inclusion> {
        None
    }
}

/// `actionExecutionContext.fileSystemSupportsInputDiscovery()`:
/// `outputService.actionFileSystemType().supportsInputDiscovery()`, false only for
/// `REMOTE_FILE_SYSTEM`.
///
/// PORT: the execution context does not carry the flag. The `RemoteActionFileSystem` of build
/// without the bytes is the only action file system Blaze has, and it is present exactly when
/// the output service's type is `REMOTE_FILE_SYSTEM`.
// Java: com/google/devtools/build/lib/actions/ActionExecutionContext.java:380 ActionExecutionContext.fileSystemSupportsInputDiscovery
// Java: com/google/devtools/build/lib/vfs/OutputService.java:104 ActionFileSystemType.supportsInputDiscovery
fn file_system_supports_input_discovery(ctx: &dyn ActionExecutionContext) -> bool {
    ctx.get_remote_action_file_system().is_none()
}

/// `logger.atWarning().atMostEvery(1, TimeUnit.SECONDS)` of `extractInclusions`' fallback.
// Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:896 IncludeParser.extractInclusions
static FALLBACK_ON_REMOTE_PARSING_RATE_LIMIT: RateLimitPeriod =
    RateLimitPeriod::new(1, TimeUnit::SECONDS);

/// The failure of the C++ compile action where Java extracts a file's inclusions with
/// grep-includes run as a spawn.
///
/// PORT: not applicable, 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`): Blaze's own
/// error, naming `grep_includes`. Java has no failure here; the FailureDetail
/// `Spawn.Code.NO_USABLE_STRATEGY_FOUND` (exit code 1, a build failure) is Blaze's choice at
/// this ruled site (root, 2026-12-13), because the spawn Java would run has no strategy in
/// Blaze.
fn remote_include_extraction_not_applicable() -> IncludeScanningError {
    IncludeScanningError::Exec(ExecException::User(UserExecException::new(FailureDetail {
        message: "grep_includes cannot be honoured in Blaze: remote include extraction \
                  (SpawnIncludeScanner) is not available"
            .to_owned(),
        category: Some(Category::Spawn(failure_details::Spawn {
            code: failure_details::spawn::Code::NoUsableStrategyFound as i32,
            ..Default::default()
        })),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Include hints. Java has no unit test that feeds hint rules (no build reaches them at the
    // pin, see `Rule`); these check the ported Java directly.
    mod hints {
        use super::*;
        use blaze_actions::actions::artifact_factory::ArtifactFactory;
        use blaze_actions::{ArtifactOwner, ArtifactRoot};
        use blaze_vfs::{DigestHashFunction, FileSystemExt, Root, UnixFileSystem};
        use std::io::Write;

        /// A temporary directory with `files` (relative path, contents) written under it.
        fn temp_dir(name: &str, files: &[(&str, &str)]) -> blaze_vfs::Path {
            let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
            let dir = fs
                .get_path(std::env::temp_dir().to_str().expect("utf-8 temp dir"))
                .get_relative_str(&format!("blaze_rules_hints_{}_{name}", std::process::id()));
            let _ = dir.delete_tree();
            for (path, contents) in files {
                let file = dir.get_relative_str(path);
                file.get_parent_directory()
                    .expect("parent")
                    .create_directory_and_parents()
                    .expect("mkdir");
                file.get_output_stream()
                    .expect("open")
                    .write_all(contents.as_bytes())
                    .expect("write");
            }
            dir
        }

        fn rules(name: &str, text: &str) -> Result<HintsRules, String> {
            let dir = temp_dir(name, &[("INCLUDE_HINTS", text)]);
            let result = Hints::get_rules(&dir.get_relative_str("INCLUDE_HINTS"));
            let _ = dir.delete_tree();
            result
        }

        fn strings(rules: &HintsRules) -> Vec<String> {
            rules.rules.iter().map(|r| r.to_string()).collect()
        }

        // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:211 Hints.getRules
        #[test]
        fn get_rules_reads_rules_and_skips_comments() {
            let rules = rules(
                "read",
                "# a comment\n\n  include_quote  third_party/foo/.*\\.h  bar.h\r\n\
                 FILE third_party/(.*)\\.cc third_party/\\1_hdrs *.h\rpath third_party/x y z",
            )
            .expect("rules");
            assert_eq!(
                strings(&rules),
                [
                    "INCLUDE_QUOTE ^third_party/foo/.*\\.h$ bar.h null",
                    "FILE ^third_party/(.*)\\.cc$ third_party/$1_hdrs *.h",
                    "PATH ^third_party/x$ y z",
                ]
            );
        }

        #[test]
        fn get_rules_errors() {
            assert_eq!(
                rules("malformed", "file third_party/x").unwrap_err(),
                "Malformed hint line: file third_party/x"
            );
            assert_eq!(
                rules("illegal", "file src/x a b").unwrap_err(),
                "Illegal hint regex on: file src/x a b\nsrc/x does not match only paths in \
                 third_party/"
            );
            assert_eq!(
                rules("type", "bogus third_party/x a b").unwrap_err(),
                "Invalid type on: bogus third_party/x a b\n  No enum constant \
                 com.google.devtools.build.lib.includescanning.IncludeParser.Rule.Type.BOGUS"
            );
            // Three columns are only for INCLUDE_QUOTE and INCLUDE_ANGLE:
            // checkArgument(..., this) with the rule's toString.
            assert_eq!(
                rules("three", "file third_party/x a").unwrap_err(),
                "Invalid type on: file third_party/x a\n  FILE ^third_party/x$ a null"
            );
            assert!(
                rules("regex", "file third_party/( a b")
                    .unwrap_err()
                    .starts_with("Malformed hint regex on: file third_party/( a b\n  ")
            );
        }

        fn source_artifact(root: &blaze_vfs::Path, exec_path: &str) -> Artifact {
            Artifact::new_source_artifact(
                ArtifactRoot::as_source_root(Root::from_path(root.clone())),
                PathFragment::create(exec_path),
                ArtifactOwner::NullOwner,
            )
        }

        /// A discovery environment answering the containing-package and glob reads of PATH
        /// hint rules (the other reads are not made by them).
        struct PathRuleEnvironment {
            /// The containing package of each directory, by path string; absent: none.
            packages: Vec<(String, blaze_cmdline::PackageIdentifier, Root)>,
            /// The package-relative matches of each glob, by `<package>/<subdir>:<pattern>`.
            globs: Vec<(String, Vec<&'static str>)>,
            /// Whether the reads report a missing value.
            missing: bool,
        }

        impl blaze_exec::exec::action_execution_context::DiscoveryEnvironment for PathRuleEnvironment {
            fn get_tree_artifact_values(
                &mut self,
                _trees: &[Artifact],
            ) -> Result<
                Option<Vec<std::sync::Arc<blaze_exec::actions::TreeArtifactValue>>>,
                blaze_exec::actions::ExecException,
            > {
                Ok(Some(Vec::new()))
            }
            fn get_discovered_modules(
                &mut self,
                _modules: &[Artifact],
            ) -> Result<
                Option<Vec<blaze_collect::NestedSet<Artifact>>>,
                blaze_exec::actions::ExecException,
            > {
                Ok(Some(Vec::new()))
            }
            fn in_error_bubbling(&self) -> bool {
                false
            }
            fn values_missing(&self) -> bool {
                false
            }
            fn get_containing_packages(
                &mut self,
                dirs: &[PathFragment],
            ) -> Result<
                Option<Vec<blaze_exec::exec::action_execution_context::ContainingPackageResult>>,
                blaze_exec::actions::ExecException,
            > {
                if self.missing {
                    return Ok(None);
                }
                Ok(Some(
                    dirs.iter()
                        .map(|d| {
                            Ok(self
                                .packages
                                .iter()
                                .find(|(dir, _, _)| dir == d.get_path_string())
                                .map(|(_, package, root)| (package.clone(), root.clone())))
                        })
                        .collect(),
                ))
            }
            fn get_glob_matches(
                &mut self,
                globs: &[blaze_exec::exec::action_execution_context::GlobRead],
            ) -> Result<
                Option<
                    Vec<
                        Result<
                            Vec<PathFragment>,
                            blaze_exec::exec::action_execution_context::GlobReadError,
                        >,
                    >,
                >,
                blaze_exec::actions::ExecException,
            > {
                Ok(Some(
                    globs
                        .iter()
                        .map(|g| {
                            let key = format!(
                                "{}/{}:{}",
                                g.package.get_package_fragment(),
                                g.subdir,
                                g.pattern
                            );
                            Ok(self
                                .globs
                                .iter()
                                .find(|(k, _)| *k == key)
                                .map(|(_, m)| m.iter().map(|f| PathFragment::create(f)).collect())
                                .unwrap_or_default())
                        })
                        .collect(),
                ))
            }
        }

        // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:262 Hints.getPathLevelHintedInclusions
        #[test]
        fn path_rules_glob_in_the_containing_package() {
            let root_dir = temp_dir("path_rules", &[]);
            let root = Root::from_path(root_dir.clone());
            let hints = Hints::new(
                rules(
                    "path_rules_text",
                    "path third_party/(.*)/include third_party/\\1/include/sub *.h\n\
                     path third_party/missing third_party/missing *.h\n\
                     path third_party/x third_party/elsewhere *.h",
                )
                .expect("rules"),
                Some(std::sync::Arc::new(ArtifactFactory::new(
                    root_dir.get_relative_str("execroot_parent"),
                    "bazel-out",
                ))),
            );
            let package = blaze_cmdline::PackageIdentifier::create_in_main_repo(
                PathFragment::create("third_party/lib"),
            );
            let mut env = PathRuleEnvironment {
                packages: vec![("third_party/lib/include/sub".to_owned(), package, root)],
                globs: vec![(
                    "third_party/lib/include/sub:*.h".to_owned(),
                    vec!["include/sub/b.h", "include/sub/a.h"],
                )],
                missing: false,
            };
            let events = blaze_events::StoredEventHandler::new();
            let paths = [
                PathFragment::create("src"),
                PathFragment::create("third_party/lib/include"),
                PathFragment::create("third_party/missing"),
            ];
            let hinted: Vec<String> = hints
                .get_path_level_hinted_inclusions(&paths, &mut env, &events)
                .expect("hints")
                .iter()
                .map(|a| a.get_exec_path_string().to_owned())
                .collect();
            // Sorted by exec path; the rule for third_party/missing finds no containing package
            // (a log line), the one for third_party/x matches no path.
            assert_eq!(
                hinted,
                [
                    "third_party/lib/include/sub/a.h",
                    "third_party/lib/include/sub/b.h"
                ]
            );
            env.missing = true;
            assert!(matches!(
                hints.get_path_level_hinted_inclusions(&paths, &mut env, &events),
                Err(IncludeScanningError::ValuesMissing)
            ));
            // No path under ALLOWED_PREFIX: nothing is read.
            assert!(
                hints
                    .get_path_level_hinted_inclusions(
                        &[PathFragment::create("src")],
                        &mut env,
                        &events
                    )
                    .expect("hints")
                    .is_empty()
            );
            let _ = root_dir.delete_tree();
        }

        // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:454 Hints.getHintedInclusions
        #[test]
        fn include_rules_add_inclusions_of_their_kind_once() {
            let hints = Hints::new(
                rules(
                    "include",
                    "include_quote third_party/foo/.*\\.h bar.h\n\
                     include_angle third_party/foo/a\\.h sys/baz.h\n\
                     include_quote third_party/foo/.* bar.h\n\
                     include_quote third_party/other/.* other.h",
                )
                .expect("rules"),
                None,
            );
            let root = temp_dir("include_root", &[]);
            let inclusions =
                hints.get_hinted_inclusions(&source_artifact(&root, "third_party/foo/a.h"));
            assert_eq!(
                inclusions,
                [
                    Inclusion::create("bar.h", Kind::Quote),
                    Inclusion::create("sys/baz.h", Kind::Angle),
                ]
            );
        }

        // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:396 Hints.getHintedInclusionsLegacy
        #[test]
        fn file_rules_glob_below_the_substituted_root() {
            let root = temp_dir(
                "file",
                &[
                    ("third_party/a_hdrs/y.h", ""),
                    ("third_party/a_hdrs/x.h", ""),
                    ("third_party/a_hdrs/z.txt", ""),
                    ("third_party/a.cc", ""),
                ],
            );
            let hints = Hints::new(
                rules(
                    "file_rules",
                    "file third_party/(.*)\\.cc third_party/\\1_hdrs *.h\n\
                     file third_party/(.*)\\.cc src/\\1 *.h",
                )
                .expect("rules"),
                Some(std::sync::Arc::new(ArtifactFactory::new(
                    root.get_relative_str("execroot_parent"),
                    "bazel-out",
                ))),
            );
            let cache = blaze_vfs::syscall_cache::no_cache();
            let source = source_artifact(&root, "third_party/a.cc");
            let hinted: Vec<String> = hints
                .get_file_level_hinted_inclusions_legacy(&source, &cache)
                .iter()
                .map(|a| a.get_exec_path_string().to_owned())
                .collect();
            // Sorted by path; the second rule's root does not start with third_party/ (a log line).
            assert_eq!(hinted, ["third_party/a_hdrs/x.h", "third_party/a_hdrs/y.h"]);
            // Outside ALLOWED_PREFIX nothing is looked up.
            assert!(
                hints
                    .get_file_level_hinted_inclusions_legacy(
                        &source_artifact(&root, "src/a.cc"),
                        &cache
                    )
                    .is_empty()
            );
            let _ = root.delete_tree();
        }
    }

    fn parser() -> IncludeParser {
        IncludeParser::new(Some(Hints::new(HintsRules::empty(), None)))
    }

    fn inc(name: &str, kind: Kind) -> Option<Inclusion> {
        Some(Inclusion::create(name, kind))
    }

    #[test]
    fn extract_inclusion_kinds() {
        let p = parser();
        assert_eq!(
            p.extract_inclusion_from_line("#include \"a/b.h\""),
            inc("a/b.h", Kind::Quote)
        );
        assert_eq!(
            p.extract_inclusion_from_line("  #  include <vector>"),
            inc("vector", Kind::Angle)
        );
        assert_eq!(
            p.extract_inclusion_from_line("#include_next <c.h>"),
            inc("c.h", Kind::NextAngle)
        );
        assert_eq!(
            p.extract_inclusion_from_line("#include_next \"c.h\""),
            inc("c.h", Kind::NextQuote)
        );
        assert_eq!(
            p.extract_inclusion_from_line("#import \"m.h\""),
            inc("m.h", Kind::Quote)
        );
        // #import cannot have _next: "_next" is not skipped, so no quote follows.
        assert_eq!(p.extract_inclusion_from_line("#import_next \"m.h\""), None);
        assert_eq!(
            p.extract_inclusion_from_line("#if __has_include(<x.h>)"),
            inc("x.h", Kind::Angle)
        );
        assert_eq!(
            p.extract_inclusion_from_line("#elif __has_include_next(\"y.h\")"),
            inc("y.h", Kind::NextQuote)
        );
        assert_eq!(
            p.extract_inclusion_from_line("/* c */ # /* d */ include \"z.h\""),
            inc("z.h", Kind::Quote)
        );
    }

    #[test]
    fn extract_inclusion_rejects() {
        let p = parser();
        // Computed include.
        assert_eq!(p.extract_inclusion_from_line("#include NASTY"), None);
        // Absolute path.
        assert_eq!(p.extract_inclusion_from_line("#include </usr/a.h>"), None);
        // Unterminated.
        assert_eq!(p.extract_inclusion_from_line("#include \"a.h"), None);
        // Keyword at the end of the line: expect() does not find a token that ends at `end`.
        assert_eq!(p.extract_inclusion_from_line("#include"), None);
        assert_eq!(p.extract_inclusion_from_line("int x;"), None);
        // __has_include needs five more characters.
        assert_eq!(p.extract_inclusion_from_line("#if __has_include(<a>"), None);
        // The search for the closing quote starts one past the opening one.
        assert_eq!(p.extract_inclusion_from_line("#include \"\""), None);
    }

    #[test]
    fn extract_inclusions_handles_continuations() {
        let p = parser();
        let src = b"#include \"a.h\"\n#include \\\n  <b.h>\nint main() {}\n#include \"c\\\n.h\"\n";
        assert_eq!(
            p.extract_inclusions(src),
            vec![
                Inclusion::create("a.h", Kind::Quote),
                Inclusion::create("b.h", Kind::Angle),
                Inclusion::create("c.h", Kind::Quote),
            ]
        );
    }

    #[test]
    #[should_panic(expected = "ArrayIndexOutOfBoundsException")]
    fn extract_inclusions_trailing_backslash_throws() {
        parser().extract_inclusions(b"#include \"a.h\"\n\\");
    }

    #[test]
    fn inclusion_to_string() {
        assert_eq!(
            Inclusion::create("a/b.h", Kind::NextAngle).to_string(),
            "NEXT_ANGLE:a/b.h"
        );
    }
}
