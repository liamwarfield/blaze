//! Ports of `analysis/LocationExpander.java` (with `LocationFunction`) and
//! `analysis/LocationTemplateContext.java`.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use blaze_actions::Artifact;
use blaze_cmdline::label::LabelPackageContext;
use blaze_cmdline::label_constants::EXTERNAL_RUNFILES_PATH_PREFIX;
use blaze_cmdline::{Label, RepositoryMapping};
use blaze_packages::target::RuleOrMacroInstance;
use blaze_packages::types::Type;
use blaze_shell::util::shell_escaper::ShellEscaper;
use blaze_vfs::PathFragment;
use indexmap::IndexMap;

use crate::configured_target::ConfiguredTarget;
use crate::providers::alias_provider::AliasProvider;
use crate::providers::file_provider::{FileProvider, FilesToRunProvider};
use crate::rule::rule_context::RuleContext;
use crate::rule::rule_error_consumer::RuleErrorConsumer;
use crate::rule::stringtemplate::{ExpansionException, TemplateContext};

const EXACTLY_ONE: bool = false;
const ALLOW_MULTIPLE: bool = true;

/// The location map: label to the artifacts it expands to (Java
/// `Map<Label, Collection<Artifact>>`; the collections are sets whose order is irrelevant
/// because paths are sorted).
pub type LocationMap = HashMap<Label, Vec<Artifact>>;

/// Lazily-built location map (Java `Suppliers.memoize(...)`).
pub type LocationMapSupplier = Arc<dyn Fn() -> Arc<LocationMap> + Send + Sync>;

/// The kind of path a location function produces.
// Java: com/google/devtools/build/lib/analysis/LocationExpander.java:209 LocationExpander.LocationFunction.PathType
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathType {
    Location,
    Exec,
    Rlocation,
}

/// A `$(location ...)`-style function.
// Java: com/google/devtools/build/lib/analysis/LocationExpander.java:208 LocationExpander.LocationFunction
#[derive(Clone)]
pub struct LocationFunction {
    root: Label,
    location_map_supplier: LocationMapSupplier,
    path_type: PathType,
    multiple: bool,
}

// Java: com/google/devtools/build/lib/analysis/LocationExpander.java:215 LocationFunction.MAX_PATHS_SHOWN
const MAX_PATHS_SHOWN: usize = 5;

impl LocationFunction {
    pub fn new(
        root: Label,
        location_map_supplier: LocationMapSupplier,
        path_type: PathType,
        multiple: bool,
    ) -> LocationFunction {
        LocationFunction {
            root,
            location_map_supplier,
            path_type,
            multiple,
        }
    }

    /// Looks up the label-like string in the location map and returns the resolved path string.
    /// `Err` is Java's `IllegalStateException` (message).
    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:240 LocationFunction.apply
    pub fn apply(
        &self,
        arg: &str,
        repository_mapping: &RepositoryMapping,
        workspace_runfiles_directory: &str,
    ) -> Result<String, String> {
        let label = Label::parse_with_package_context(
            arg,
            &LabelPackageContext::of(
                self.root.get_package_identifier(),
                repository_mapping.clone(),
            ),
        )
        .map_err(|e| {
            format!(
                "invalid label in {} expression: {}",
                self.function_name(),
                e.get_message()
            )
        })?;
        let paths = self.resolve_label(&label, workspace_runfiles_directory)?;
        Ok(Self::join_paths(&paths))
    }

    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:262 LocationFunction.resolveLabel
    fn resolve_label(
        &self,
        unresolved: &Label,
        workspace_runfiles_directory: &str,
    ) -> Result<BTreeSet<String>, String> {
        let map = (self.location_map_supplier)();
        let Some(artifacts) = map.get(unresolved) else {
            return Err(format!(
                "label '{}' in {} expression is not a declared prerequisite of this rule",
                unresolved,
                self.function_name()
            ));
        };
        let paths = self.get_paths(artifacts, workspace_runfiles_directory);
        if paths.is_empty() {
            return Err(format!(
                "label '{}' in {} expression expands to no files",
                unresolved,
                self.function_name()
            ));
        }
        if !self.multiple && paths.len() > 1 {
            let shown: Vec<&String> = paths.iter().take(MAX_PATHS_SHOWN).collect();
            return Err(format!(
                "label '{}' in $(location) expression expands to more than one file, please use $(locations {}) instead.  Files (at most {} shown) are: [{}]",
                unresolved,
                unresolved,
                MAX_PATHS_SHOWN,
                shown
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Ok(paths)
    }

    /// Extracts list of all executables associated with given collection of label artifacts.
    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:299 LocationFunction.getPaths
    fn get_paths(
        &self,
        artifacts: &[Artifact],
        workspace_runfiles_directory: &str,
    ) -> BTreeSet<String> {
        let mut paths = BTreeSet::new();
        for artifact in artifacts {
            if let Some(path) = self.get_path(artifact, workspace_runfiles_directory) {
                paths.insert(path.get_callable_path_string());
            }
        }
        paths
    }

    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:311 LocationFunction.getPath
    fn get_path(
        &self,
        artifact: &Artifact,
        workspace_runfiles_directory: &str,
    ) -> Option<PathFragment> {
        Some(match self.path_type {
            PathType::Location => artifact.get_runfiles_path(),
            PathType::Exec => artifact.get_exec_path().clone(),
            PathType::Rlocation => {
                let runfiles_path = artifact.get_runfiles_path();
                if runfiles_path.starts_with(&EXTERNAL_RUNFILES_PATH_PREFIX) {
                    runfiles_path.relative_to(&EXTERNAL_RUNFILES_PATH_PREFIX)
                } else {
                    PathFragment::create(workspace_runfiles_directory).get_relative(&runfiles_path)
                }
            }
        })
    }

    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:327 LocationFunction.joinPaths
    fn join_paths(paths: &BTreeSet<String>) -> String {
        paths
            .iter()
            .map(|p| ShellEscaper::escape_string(p))
            .collect::<Vec<_>>()
            .join(" ")
    }

    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:331 LocationFunction.functionName
    fn function_name(&self) -> &'static str {
        if self.multiple {
            "$(locations)"
        } else {
            "$(location)"
        }
    }
}

// Java: com/google/devtools/build/lib/analysis/LocationExpander.java:336 LocationExpander.allLocationFunctions
pub fn all_location_functions(
    root: &Label,
    location_map: LocationMapSupplier,
    exec_paths: bool,
) -> IndexMap<String, LocationFunction> {
    let f = |path_type: PathType, multiple: bool| {
        LocationFunction::new(root.clone(), location_map.clone(), path_type, multiple)
    };
    let mut m = IndexMap::new();
    m.insert(
        "location".to_owned(),
        f(
            if exec_paths {
                PathType::Exec
            } else {
                PathType::Location
            },
            EXACTLY_ONE,
        ),
    );
    m.insert(
        "locations".to_owned(),
        f(
            if exec_paths {
                PathType::Exec
            } else {
                PathType::Location
            },
            ALLOW_MULTIPLE,
        ),
    );
    m.insert("rootpath".to_owned(), f(PathType::Location, EXACTLY_ONE));
    m.insert(
        "rootpaths".to_owned(),
        f(PathType::Location, ALLOW_MULTIPLE),
    );
    m.insert("execpath".to_owned(), f(PathType::Exec, EXACTLY_ONE));
    m.insert("execpaths".to_owned(), f(PathType::Exec, ALLOW_MULTIPLE));
    m.insert(
        "rlocationpath".to_owned(),
        f(PathType::Rlocation, EXACTLY_ONE),
    );
    m.insert(
        "rlocationpaths".to_owned(),
        f(PathType::Rlocation, ALLOW_MULTIPLE),
    );
    m
}

/// Extracts all possible target locations from target specification.
// Java: com/google/devtools/build/lib/analysis/LocationExpander.java:370 LocationExpander.buildLocationMap
pub fn build_location_map(
    rule_context: &RuleContext,
    label_map: Option<&IndexMap<Label, Vec<Artifact>>>,
    allow_data_attribute_entries_in_label: bool,
    collect_srcs: bool,
) -> LocationMap {
    let mut location_map: LocationMap = HashMap::new();
    fn map_add(map: &mut LocationMap, key: Label, values: impl IntoIterator<Item = Artifact>) {
        let entry = map.entry(key).or_default();
        for v in values {
            // Java: a HashSet of artifacts.
            if !entry.contains(&v) {
                entry.push(v);
            }
        }
    }
    if let Some(label_map) = label_map {
        for (k, v) in label_map {
            map_add(&mut location_map, k.clone(), v.iter().cloned());
        }
    }

    if rule_context.get_main_aspect().is_none() {
        for out in rule_context.get_rule().get_output_files() {
            let artifact = rule_context.create_output_artifact_for(&out);
            map_add(&mut location_map, out.get_label().clone(), [artifact]);
        }
    }

    let rule = rule_context.get_rule();
    if collect_srcs && rule.is_attr_defined("srcs", Type::LabelList) {
        for src in rule_context
            .get_rule_prerequisites_collection()
            .get_prerequisites_if::<FileProvider>("srcs")
        {
            let files = crate::configuredtargets::get_provider::<FileProvider>(&src)
                .expect("FileProvider")
                .get_files_to_build()
                .to_list();
            for label in AliasProvider::get_dependency_labels(&src) {
                map_add(&mut location_map, label, files.iter().cloned());
            }
        }
    }

    // Add all locations associated with dependencies and tools
    let mut deps_data_and_tools: Vec<ConfiguredTarget> = Vec::new();
    for attr in ["deps", "implementation_deps"] {
        if rule.is_attr_defined(attr, Type::LabelList) {
            deps_data_and_tools.extend(
                rule_context
                    .get_rule_prerequisites_collection()
                    .get_prerequisites_if::<FilesToRunProvider>(attr),
            );
        }
    }
    if allow_data_attribute_entries_in_label && rule.is_attr_defined("data", Type::LabelList) {
        deps_data_and_tools.extend(
            rule_context
                .get_rule_prerequisites_collection()
                .get_prerequisites_if::<FilesToRunProvider>("data"),
        );
    }
    if rule.is_attr_defined("tools", Type::LabelList) {
        deps_data_and_tools.extend(
            rule_context
                .get_rule_prerequisites_collection()
                .get_prerequisites_if::<FilesToRunProvider>("tools"),
        );
    }

    for dep in &deps_data_and_tools {
        let labels = AliasProvider::get_dependency_labels(dep);
        let files_to_run =
            crate::configuredtargets::get_files_to_run_provider(dep).expect("FilesToRunProvider");
        let values: Vec<Artifact> = match files_to_run.get_executable() {
            Some(executable_artifact) => vec![executable_artifact.clone()],
            None => crate::configuredtargets::get_provider::<FileProvider>(dep)
                .expect("FileProvider")
                .get_files_to_build()
                .to_list()
                .to_vec(),
        };
        for label in labels {
            map_add(&mut location_map, label, values.iter().cloned());
        }
    }
    location_map
}

/// Expands `$(location)` and related tags in rule attributes (Java `LocationExpander`).
// Java: com/google/devtools/build/lib/analysis/LocationExpander.java:53 LocationExpander
pub struct LocationExpander<'a> {
    rule_error_consumer: &'a dyn RuleErrorConsumer,
    functions: IndexMap<String, LocationFunction>,
    repository_mapping: RepositoryMapping,
    workspace_runfiles_directory: String,
}

impl<'a> LocationExpander<'a> {
    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:63 LocationExpander.<init>
    pub fn new(
        rule_error_consumer: &'a dyn RuleErrorConsumer,
        functions: IndexMap<String, LocationFunction>,
        repository_mapping: RepositoryMapping,
        workspace_runfiles_directory: String,
    ) -> LocationExpander<'a> {
        LocationExpander {
            rule_error_consumer,
            functions,
            repository_mapping,
            workspace_runfiles_directory,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:91 LocationExpander.<init>
    fn for_rule(
        rule_context: &'a RuleContext,
        label_map: Option<IndexMap<Label, Vec<Artifact>>>,
        exec_paths: bool,
        allow_data: bool,
    ) -> LocationExpander<'a> {
        let supplier = memoized_location_map(rule_context, label_map, allow_data, true);
        LocationExpander::new(
            rule_context,
            all_location_functions(rule_context.get_label(), supplier, exec_paths),
            rule_context
                .get_rule()
                .get_package_metadata()
                .repository
                .repository_mapping
                .clone(),
            rule_context.get_workspace_name().to_owned(),
        )
    }

    /// Creates an expander that expands `$(location)`/`$(locations)` using runfiles paths.
    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:117 LocationExpander.withRunfilesPaths
    pub fn with_runfiles_paths(
        rule_context: &'a RuleContext,
        label_map: Option<IndexMap<Label, Vec<Artifact>>>,
    ) -> LocationExpander<'a> {
        Self::for_rule(rule_context, label_map, false, false)
    }

    /// Creates an expander that expands `$(location)`/`$(locations)` using execpaths.
    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:132 LocationExpander.withExecPaths
    pub fn with_exec_paths(
        rule_context: &'a RuleContext,
        label_map: IndexMap<Label, Vec<Artifact>>,
    ) -> LocationExpander<'a> {
        Self::for_rule(rule_context, Some(label_map), true, false)
    }

    /// Like `with_exec_paths`, but also allows labels in the `data` attribute.
    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:145 LocationExpander.withExecPathsAndData
    pub fn with_exec_paths_and_data(
        rule_context: &'a RuleContext,
        label_map: IndexMap<Label, Vec<Artifact>>,
    ) -> LocationExpander<'a> {
        Self::for_rule(rule_context, Some(label_map), true, true)
    }

    /// Expands `$(location)` in `input`, reporting errors as rule errors.
    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:150 LocationExpander.expand
    pub fn expand(&self, input: &str) -> String {
        self.expand_with(input, &|e: &str| self.rule_error_consumer.rule_error(e))
    }

    /// Expands attribute's location and locations tags based on the target and location map.
    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:201 LocationExpander.expandAttribute
    pub fn expand_attribute(&self, attr_name: &str, attr_value: &str) -> String {
        self.expand_with(attr_value, &|e: &str| {
            self.rule_error_consumer.attribute_error(attr_name, e)
        })
    }

    // Java: com/google/devtools/build/lib/analysis/LocationExpander.java:154 LocationExpander.expand
    fn expand_with(&self, value: &str, reporter: &dyn Fn(&str)) -> String {
        let mut restart = 0usize;
        let mut result = String::with_capacity(value.len());
        loop {
            // (1) find '$(<fname> '
            let Some(start) = value[restart..].find("$(").map(|i| i + restart) else {
                result.push_str(&value[restart..]);
                break;
            };
            let Some(next_whitespace) = value[start..].find(' ').map(|i| i + start) else {
                result.push_str(&value[restart..start + 2]);
                restart = start + 2;
                continue;
            };
            let fname = &value[start + 2..next_whitespace];
            if !self.functions.contains_key(fname) {
                result.push_str(&value[restart..start + 2]);
                restart = start + 2;
                continue;
            }

            result.push_str(&value[restart..start]);

            let Some(end) = value[next_whitespace..]
                .find(')')
                .map(|i| i + next_whitespace)
            else {
                reporter(&format!(
                    "unterminated $({}) expression",
                    &value[start + 2..next_whitespace]
                ));
                return value.to_owned();
            };

            // (2) Call appropriate function to obtain string replacement.
            let function_value = value[next_whitespace + 1..end].trim_matches(|c: char| c <= ' ');
            match self.functions[fname].apply(
                function_value,
                &self.repository_mapping,
                &self.workspace_runfiles_directory,
            ) {
                Ok(replacement) => result.push_str(&replacement),
                Err(ise) => {
                    reporter(&ise);
                    return value.to_owned();
                }
            }
            restart = end + 1;
        }
        result
    }
}

/// `Suppliers.memoize(() -> buildLocationMap(...))`.
///
/// PORT: the supplier captures a raw pointer to the rule context: Java's supplier captures the
/// `RuleContext`, which outlives every expander created from it (expanders are not kept after
/// analysis of the rule).
pub fn memoized_location_map(
    rule_context: &RuleContext,
    label_map: Option<IndexMap<Label, Vec<Artifact>>>,
    allow_data: bool,
    collect_srcs: bool,
) -> LocationMapSupplier {
    let cell: Arc<OnceLock<Arc<LocationMap>>> = Arc::new(OnceLock::new());
    let ctx_ptr = rule_context as *const RuleContext as usize;
    Arc::new(move || {
        cell.get_or_init(|| {
            // SAFETY: see the PORT note above; the rule context outlives this supplier.
            let rule_context = unsafe { &*(ctx_ptr as *const RuleContext) };
            Arc::new(build_location_map(
                rule_context,
                label_map.as_ref(),
                allow_data,
                collect_srcs,
            ))
        })
        .clone()
    })
}

/// Expands `$(location)` and related functions in addition to Make variables of a delegate
/// template context (Java `LocationTemplateContext`).
// Java: com/google/devtools/build/lib/analysis/LocationTemplateContext.java:45 LocationTemplateContext
pub struct LocationTemplateContext {
    delegate: Arc<dyn TemplateContext + Send + Sync>,
    functions: IndexMap<String, LocationFunction>,
    repository_mapping: RepositoryMapping,
    windows_path: bool,
    workspace_runfiles_directory: String,
}

impl LocationTemplateContext {
    // Java: com/google/devtools/build/lib/analysis/LocationTemplateContext.java:72 LocationTemplateContext.<init>
    pub fn new(
        delegate: Arc<dyn TemplateContext + Send + Sync>,
        rule_context: &RuleContext,
        label_map: Option<IndexMap<Label, Vec<Artifact>>>,
        exec_paths: bool,
        allow_data: bool,
        collect_srcs: bool,
        windows_path: bool,
    ) -> LocationTemplateContext {
        let supplier = memoized_location_map(rule_context, label_map, allow_data, collect_srcs);
        LocationTemplateContext {
            delegate,
            functions: all_location_functions(rule_context.get_label(), supplier, exec_paths),
            repository_mapping: rule_context
                .get_rule()
                .get_package_metadata()
                .repository
                .repository_mapping
                .clone(),
            windows_path,
            workspace_runfiles_directory: rule_context.get_workspace_name().to_owned(),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/LocationTemplateContext.java:110 LocationTemplateContext.lookupFunctionImpl
    fn lookup_function_impl(&self, name: &str, param: &str) -> Result<String, ExpansionException> {
        if let Some(f) = self.functions.get(name) {
            return f
                .apply(
                    param,
                    &self.repository_mapping,
                    &self.workspace_runfiles_directory,
                )
                .map_err(ExpansionException);
        }
        self.delegate.lookup_function(name, param)
    }
}

impl TemplateContext for LocationTemplateContext {
    // Java: com/google/devtools/build/lib/analysis/LocationTemplateContext.java:92 LocationTemplateContext.lookupVariable
    fn lookup_variable(&self, name: &str) -> Result<String, ExpansionException> {
        let mut val = self.delegate.lookup_variable(name)?;
        if self.windows_path {
            val = val.replace('/', "\\");
        }
        Ok(val)
    }

    // Java: com/google/devtools/build/lib/analysis/LocationTemplateContext.java:101 LocationTemplateContext.lookupFunction
    fn lookup_function(&self, name: &str, param: &str) -> Result<String, ExpansionException> {
        let mut val = self.lookup_function_impl(name, param)?;
        if self.windows_path {
            val = val.replace('/', "\\");
        }
        Ok(val)
    }
}

#[cfg(test)]
mod tests {
    // Ports of src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java and
    // LocationFunctionTest.java (with their helper LocationFunctionBuilder.java).
    use super::*;
    use blaze_actions::analysis::workspace_status_action::BUILD_INFO_KEY;
    use blaze_actions::{ActionLookupKeyRef, ArtifactOwner, ArtifactRoot, RootType};
    use blaze_cmdline::RepositoryName;
    use blaze_vfs::{DigestHashFunction, Path, Root, UnixFileSystem};
    use parking_lot::Mutex;

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:32 LocationExpanderTest.Capture
    #[derive(Default)]
    struct Capture {
        warns_or_errors: Mutex<Vec<String>>,
    }

    impl RuleErrorConsumer for Capture {
        fn rule_warning(&self, message: &str) {
            self.warns_or_errors.lock().push(format!("WARN: {message}"));
        }
        fn rule_error(&self, message: &str) {
            self.warns_or_errors
                .lock()
                .push(format!("ERROR: {message}"));
        }
        fn attribute_warning(&self, attr_name: &str, message: &str) {
            self.warns_or_errors
                .lock()
                .push(format!("WARN-{attr_name}: {message}"));
        }
        fn attribute_error(&self, attr_name: &str, message: &str) {
            self.warns_or_errors
                .lock()
                .push(format!("ERROR-{attr_name}: {message}"));
        }
        fn has_errors(&self) -> bool {
            !self.warns_or_errors.lock().is_empty()
        }
    }

    /// Java `LocationFunctionBuilder`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionBuilder.java:36 LocationFunctionBuilder
    struct LocationFunctionBuilder {
        root: Label,
        multiple: bool,
        path_type: PathType,
        label_map: LocationMap,
    }

    impl LocationFunctionBuilder {
        fn new(root_label: &str, multiple: bool) -> Self {
            LocationFunctionBuilder {
                root: Label::parse_canonical(root_label).unwrap(),
                multiple,
                path_type: PathType::Location,
                label_map: HashMap::new(),
            }
        }

        fn build(self) -> LocationFunction {
            let map = Arc::new(self.label_map);
            LocationFunction::new(
                self.root,
                Arc::new(move || map.clone()),
                self.path_type,
                self.multiple,
            )
        }

        fn set_path_type(mut self, path_type: PathType) -> Self {
            self.path_type = path_type;
            self
        }

        fn add(mut self, label: &str, paths: &[&str]) -> Self {
            self.label_map.insert(
                Label::parse_canonical(label).unwrap(),
                paths.iter().map(|p| make_artifact(p)).collect(),
            );
            self
        }
    }

    /// `LocationFunctionBuilder.makeArtifact`: under `/exec/out` a derived artifact of the
    /// output root `/exec/out`, else a source artifact of the source root `/exec`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionBuilder.java:67 LocationFunctionBuilder.makeArtifact
    fn make_artifact(path: &str) -> Artifact {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let exec = Path::create(PathFragment::create("/exec"), &fs);
        let path = Path::create(PathFragment::create(path), &fs);
        if path.get_path_string().starts_with("/exec/out") {
            let root = ArtifactRoot::as_derived_root(&exec, RootType::OUTPUT, &["out"]);
            // ActionsTestUtil.createArtifact(root, path): the path relative to the root.
            // PORT: the owner is BUILD_INFO_KEY for ActionsTestUtil.NULL_ARTIFACT_OWNER (an
            // action lookup key that location expansion never reads).
            let exec_path = root
                .get_exec_path()
                .get_relative(&root.get_root().relativize(&path));
            Artifact::create_derived_artifact(
                root,
                exec_path,
                ActionLookupKeyRef::new(BUILD_INFO_KEY),
            )
        } else {
            let root = ArtifactRoot::as_source_root(Root::from_path(exec));
            let exec_path = root
                .get_exec_path()
                .get_relative(&root.get_root().relativize(&path));
            Artifact::new_source_artifact(root, exec_path, ArtifactOwner::NullOwner)
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:61 LocationExpanderTest.makeExpander
    fn make_expander(capture: &Capture) -> LocationExpander<'_> {
        let f1 = LocationFunctionBuilder::new("//a", false)
            .set_path_type(PathType::Location)
            .add("//a", &["/exec/src/a"])
            .build();
        let f2 = LocationFunctionBuilder::new("//b", true)
            .set_path_type(PathType::Location)
            .add("//b", &["/exec/src/b"])
            .build();
        LocationExpander::new(
            capture,
            IndexMap::from([("location".to_owned(), f1), ("locations".to_owned(), f2)]),
            blaze_cmdline::repository_mapping::EMPTY.clone(),
            "workspace".to_owned(),
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:83 LocationExpanderTest.expand
    fn expand(input: &str) -> String {
        let capture = Capture::default();
        make_expander(&capture).expand(input)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:88 LocationExpanderTest.noExpansion
    #[test]
    fn no_expansion() {
        assert_eq!(expand("abc"), "abc");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:93 LocationExpanderTest.oneOrMore
    #[test]
    fn one_or_more() {
        assert_eq!(expand("$(location a)"), "src/a");
        assert_eq!(expand("$(locations b)"), "src/b");
        assert_eq!(expand("---$(location a)---"), "---src/a---");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:100 LocationExpanderTest.twoInOne
    #[test]
    fn two_in_one() {
        assert_eq!(expand("$(location a) $(locations b)"), "src/a src/b");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:105 LocationExpanderTest.notAFunction
    #[test]
    fn not_a_function() {
        assert_eq!(expand("$(locationz a)"), "$(locationz a)");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:110 LocationExpanderTest.missingClosingParen
    #[test]
    fn missing_closing_paren() {
        let capture = Capture::default();
        let value = make_expander(&capture).expand("foo $(location a");
        // In case of an error, no location expansion is performed.
        assert_eq!(value, "foo $(location a");
        assert_eq!(
            *capture.warns_or_errors.lock(),
            ["ERROR: unterminated $(location) expression"]
        );
    }

    // In case of errors, the exact return value is unspecified. However, we don't want to
    // accidentally change the behavior even in this unspecified case - that's why I added a test
    // here.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:122 LocationExpanderTest.noExpansionOnError
    #[test]
    fn no_expansion_on_error() {
        let capture = Capture::default();
        let value = make_expander(&capture).expand("foo $(location a) $(location a");
        assert_eq!(value, "foo $(location a) $(location a");
        assert_eq!(
            *capture.warns_or_errors.lock(),
            ["ERROR: unterminated $(location) expression"]
        );
    }

    /// `RepositoryMapping.create(ImmutableMap.of("<apparent>", RepositoryName.create("<canonical>")),
    /// RepositoryName.MAIN)`.
    fn mapping(apparent: &str, canonical: &str) -> RepositoryMapping {
        RepositoryMapping::create(
            [(apparent, RepositoryName::create(canonical).unwrap())],
            blaze_cmdline::repository_name::MAIN.clone(),
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationExpanderTest.java:130 LocationExpanderTest.expansionWithRepositoryMapping
    #[test]
    fn expansion_with_repository_mapping() {
        let f1 = LocationFunctionBuilder::new("//a", false)
            .set_path_type(PathType::Location)
            .add("@bar//a", &["/exec/src/a"])
            .build();
        let capture = Capture::default();
        let location_expander = LocationExpander::new(
            &capture,
            IndexMap::from([("location".to_owned(), f1)]),
            mapping("foo", "bar"),
            "workspace".to_owned(),
        );
        let value = location_expander.expand("$(location @foo//a)");
        assert_eq!(value, "src/a");
    }

    /// `func.apply(arg, RepositoryMapping.EMPTY, null)` (the workspace name is only read for
    /// RLOCATION paths).
    fn apply(func: &LocationFunction, arg: &str) -> Result<String, String> {
        func.apply(arg, &blaze_cmdline::repository_mapping::EMPTY, "")
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:33 LocationFunctionTest.absoluteAndRelativeLabels
    #[test]
    fn absolute_and_relative_labels() {
        let func = LocationFunctionBuilder::new("//foo", false)
            .add("//foo", &["/exec/src/bar"])
            .build();
        assert_eq!(apply(&func, "//foo").unwrap(), "src/bar");
        assert_eq!(apply(&func, ":foo").unwrap(), "src/bar");
        assert_eq!(apply(&func, "foo").unwrap(), "src/bar");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:42 LocationFunctionTest.pathUnderExecRootUsesDotSlash
    #[test]
    fn path_under_exec_root_uses_dot_slash() {
        let func = LocationFunctionBuilder::new("//foo", false)
            .add("//foo", &["/exec/bar"])
            .build();
        assert_eq!(apply(&func, "//foo").unwrap(), "./bar");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:49 LocationFunctionTest.noSuchLabel
    #[test]
    fn no_such_label() {
        let func = LocationFunctionBuilder::new("//foo", false).build();
        assert_eq!(
            apply(&func, "//bar").unwrap_err(),
            "label '//bar:bar' in $(location) expression is not a declared prerequisite of this \
             rule"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:62 LocationFunctionTest.emptyList
    #[test]
    fn empty_list() {
        let func = LocationFunctionBuilder::new("//foo", false)
            .add("//foo", &[])
            .build();
        assert_eq!(
            apply(&func, "//foo").unwrap_err(),
            "label '//foo:foo' in $(location) expression expands to no files"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:73 LocationFunctionTest.tooMany
    #[test]
    fn too_many() {
        let func = LocationFunctionBuilder::new("//foo", false)
            .add("//foo", &["/exec/1", "/exec/2"])
            .build();
        assert_eq!(
            apply(&func, "//foo").unwrap_err(),
            "label '//foo:foo' in $(location) expression expands to more than one file, please \
             use $(locations //foo:foo) instead.  Files (at most 5 shown) are: [./1, ./2]"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:88 LocationFunctionTest.noSuchLabelMultiple
    #[test]
    fn no_such_label_multiple() {
        let func = LocationFunctionBuilder::new("//foo", true).build();
        assert_eq!(
            apply(&func, "//bar").unwrap_err(),
            "label '//bar:bar' in $(locations) expression is not a declared prerequisite of this \
             rule"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:101 LocationFunctionTest.fileWithSpace
    #[test]
    fn file_with_space() {
        let func = LocationFunctionBuilder::new("//foo", false)
            .add("//foo", &["/exec/file/with space"])
            .build();
        assert_eq!(apply(&func, "//foo").unwrap(), "'file/with space'");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:108 LocationFunctionTest.multipleFiles
    #[test]
    fn multiple_files() {
        let func = LocationFunctionBuilder::new("//foo", true)
            .add("//foo", &["/exec/foo/bar", "/exec/out/foo/foobar"])
            .build();
        assert_eq!(apply(&func, "//foo").unwrap(), "foo/bar foo/foobar");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:117 LocationFunctionTest.filesWithSpace
    #[test]
    fn files_with_space() {
        let func = LocationFunctionBuilder::new("//foo", true)
            .add(
                "//foo",
                &["/exec/file/with space", "/exec/file/with spaces "],
            )
            .build();
        assert_eq!(
            apply(&func, "//foo").unwrap(),
            "'file/with space' 'file/with spaces '"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:127 LocationFunctionTest.execPath
    #[test]
    fn exec_path() {
        let func = LocationFunctionBuilder::new("//foo", true)
            .set_path_type(PathType::Exec)
            .add("//foo", &["/exec/bar", "/exec/out/foobar"])
            .build();
        assert_eq!(apply(&func, "//foo").unwrap(), "./bar out/foobar");
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:137 LocationFunctionTest.rlocationPath
    #[test]
    fn rlocation_path() {
        let func = LocationFunctionBuilder::new("//foo", true)
            .set_path_type(PathType::Rlocation)
            .add("//foo", &["/exec/bar", "/exec/out/foobar"])
            .build();
        assert_eq!(
            func.apply(
                "//foo",
                &blaze_cmdline::repository_mapping::EMPTY,
                "workspace"
            )
            .unwrap(),
            "workspace/bar workspace/foobar"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:148 LocationFunctionTest.locationFunctionWithMappingReplace
    #[test]
    fn location_function_with_mapping_replace() {
        let func = LocationFunctionBuilder::new("//foo", false)
            .add("@b//foo", &["/exec/src/bar"])
            .build();
        assert_eq!(
            func.apply("@a//foo", &mapping("a", "b"), "").unwrap(),
            "src/bar"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/LocationFunctionTest.java:157 LocationFunctionTest.locationFunctionWithMappingIgnoreRepo
    #[test]
    fn location_function_with_mapping_ignore_repo() {
        let func = LocationFunctionBuilder::new("//foo", false)
            .add("@@potato//foo", &["/exec/src/bar"])
            .build();
        assert_eq!(
            func.apply("@@potato//foo", &mapping("a", "b"), "").unwrap(),
            "src/bar"
        );
    }
}
