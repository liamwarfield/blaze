//! Skyframe keys of the execution phase.
//!
//! PORT: in Java `ActionLookupData`, `Artifact`, `ArtifactNestedSetKey`, `TargetCompletionKey`,
//! `TestCompletionKey` and `BuildDriverKey` are `SkyKey`s themselves. `ActionLookupData` and
//! `Artifact` belong to `blaze_actions`, which does not depend on `blaze_skyframe`, so they are
//! wrapped in newtypes here; their `Debug` is Java's `toString`.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use blaze_actions::{ActionLookupData, ActionLookupKeyRef, Artifact};
use blaze_collect::NestedSet;
use blaze_skyframe::{FunctionHermeticity, Key, SkyFunctionName, SkyKey};

use blaze_exec::actions::TreeArtifactValue;
use blaze_optdefs::fragment::fragment_options::java_string_compare;

use crate::action_execution_value::ActionExecutionValue;
use crate::artifact_function::ArtifactValue;
use crate::build_driver_function::BuildDriverValue;
use crate::completion_function::{AspectCompletionValue, TargetCompletionValue};
use crate::test_completion_function::TestCompletionValue;

/// `SkyFunctions.ACTION_EXECUTION`: an `ActionLookupData` as a key.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ActionExecutionKey(pub ActionLookupData);

impl fmt::Debug for ActionExecutionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl Key for ActionExecutionKey {
    type Value = ActionExecutionValue;
    // Java: com/google/devtools/build/lib/actions/ActionLookupData.java:33 ActionLookupData (ExecutionPhaseSkyKey)
    const EXECUTION_PHASE: bool = true;
    const FUNCTION: SkyFunctionName = SkyFunctionName("ACTION_EXECUTION");
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:120 SkyFunctions.ACTION_EXECUTION (createSemiHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::SemiHermetic;
    /// `old.equals(new)` (`DirtyBuildingState.unchangedFromLastBuild` calls the old value's
    /// `equals`): the file values, the tree artifact values, the rich artifact data and the
    /// discovered modules' `shallowEquals`.
    // Java: com/google/devtools/build/skyframe/DirtyBuildingState.java:218 DirtyBuildingState.unchangedFromLastBuild
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:232 ActionExecutionValue.equals
    fn values_equal(old: &ActionExecutionValue, new: &ActionExecutionValue) -> bool {
        old == new
    }
}

/// `SkyFunctions.ARTIFACT`: a source artifact or a tree artifact as a key.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ArtifactKey(pub Artifact);

impl fmt::Debug for ArtifactKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl Key for ArtifactKey {
    type Value = ArtifactValue;
    // Java: com/google/devtools/build/lib/actions/Artifact.java:125 Artifact (ExecutionPhaseSkyKey)
    const EXECUTION_PHASE: bool = true;
    const FUNCTION: SkyFunctionName = SkyFunctionName("ARTIFACT");
    // Java: com/google/devtools/build/lib/actions/Artifact.java:159 Artifact.ARTIFACT (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    /// `old.equals(new)`: `ArtifactFunction` returns a `FileArtifactValue` (each subclass's
    /// `equals`), a `TreeArtifactValue` (see [`tree_values_equal`]) or a new
    /// `MissingArtifactValue` (no `equals`: identity, so never equal to the old one).
    // Java: com/google/devtools/build/lib/skyframe/ArtifactFunction.java:131 ArtifactFunction.compute
    fn values_equal(old: &ArtifactValue, new: &ArtifactValue) -> bool {
        match (old, new) {
            (ArtifactValue::File(old), ArtifactValue::File(new)) => old == new,
            (ArtifactValue::Tree(old), ArtifactValue::Tree(new)) => tree_values_equal(old, new),
            _ => false,
        }
    }
}

/// `old.equals(new)` of tree values. `MISSING_TREE_ARTIFACT`'s `equals` is identity
/// (TreeArtifactValue.java:471-473); a regular value's `equals` reads the other value's fields,
/// the marker's too (no digest, no children, no archived representation, no resolved path),
/// which Blaze's marker holds as well, so `==` answers it.
// Java: com/google/devtools/build/lib/skyframe/TreeArtifactValue.java:471 TreeArtifactValue.createMarker
// Java: com/google/devtools/build/lib/skyframe/TreeArtifactValue.java:399 TreeArtifactValue.equals
fn tree_values_equal(old: &Arc<TreeArtifactValue>, new: &Arc<TreeArtifactValue>) -> bool {
    if Arc::ptr_eq(old, &crate::action_execution_value::MISSING_TREE_ARTIFACT) {
        return Arc::ptr_eq(old, new);
    }
    old == new
}

/// Returns the key for an artifact's value: the artifact itself for source and tree artifacts,
/// otherwise the key of its generating action.
// Java: com/google/devtools/build/lib/actions/Artifact.java:171 Artifact.key
pub fn artifact_key(artifact: &Artifact) -> SkyKey {
    if artifact.is_tree_artifact() || !artifact.has_known_generating_action() {
        return SkyKey::new(ArtifactKey(artifact.clone()));
    }
    SkyKey::new(ActionExecutionKey(
        artifact.get_generating_action_key().clone(),
    ))
}

/// `SkyKey` for a `NestedSet<Artifact>`.
// Java: com/google/devtools/build/lib/collect/nestedset/ArtifactNestedSetKey.java:45 ArtifactNestedSetKey
#[derive(Clone)]
pub struct ArtifactNestedSetKey(pub NestedSet<Artifact>);

impl ArtifactNestedSetKey {
    /// Creates the key of a set whose children are an array (`children instanceof Object[]`):
    /// a non-leaf set, or the empty set, whose children are the shared `EMPTY_CHILDREN` array
    /// (the check's message says "empty", but Java accepts it). Its callers guard: the input
    /// walk of `ActionExecutionFunction` passes only a non-empty, non-singleton set (:435-438)
    /// or `getNonLeaves()`; `ActionTemplateExpansionFunction` and `ActionRewindStrategy` pass
    /// `getNonLeaves()`.
    // Java: com/google/devtools/build/lib/collect/nestedset/ArtifactNestedSetKey.java:49 ArtifactNestedSetKey.create
    pub fn create(set: NestedSet<Artifact>) -> ArtifactNestedSetKey {
        blaze_util::check_argument!(
            !set.is_singleton(),
            "ArtifactNestedSetKey cannot represent empty or singleton set: {}",
            set
        );
        ArtifactNestedSetKey(set)
    }

    /// The identity of the key's `children` array: the array's address (kept alive by the
    /// key's set), or 0 for `EMPTY_CHILDREN`, the one array every empty set shares.
    fn children_identity(&self) -> usize {
        if self.0.is_empty() {
            0
        } else {
            self.0.node_id()
        }
    }

    /// Returns a list of this key's direct dependencies, in the order of its children: an
    /// Artifact's key for a leaf and an `ArtifactNestedSetKey` for a non-leaf
    /// (`getDirectDepKeys`).
    // Java: com/google/devtools/build/lib/collect/nestedset/ArtifactNestedSetKey.java:72 ArtifactNestedSetKey.getDirectDepKeys
    pub fn get_direct_dep_keys(&self) -> Vec<SkyKey> {
        use blaze_collect::nestedset::{NestedSetChild, NestedSetChildren};
        // In the order of `children`: an Artifact's key for a leaf, the key of the child array
        // for a non-leaf.
        match self.0.children() {
            NestedSetChildren::Array(children) => children
                .into_iter()
                .map(|child| match child {
                    NestedSetChild::Leaf(artifact) => artifact_key(&artifact),
                    NestedSetChild::Set(set) => SkyKey::new(ArtifactNestedSetKey::create(set)),
                })
                .collect(),
            // EMPTY_CHILDREN; a singleton is refused by `create`.
            _ => Vec::new(),
        }
    }
}

/// Equal only for the same `children` array (`children == other.children`): a set built again
/// with equal elements is a new key, as in Java.
// Java: com/google/devtools/build/lib/collect/nestedset/ArtifactNestedSetKey.java:200 ArtifactNestedSetKey.equals
impl PartialEq for ArtifactNestedSetKey {
    fn eq(&self, other: &Self) -> bool {
        self.children_identity() == other.children_identity()
    }
}

impl Eq for ArtifactNestedSetKey {}

// Java: com/google/devtools/build/lib/collect/nestedset/ArtifactNestedSetKey.java:195 ArtifactNestedSetKey.hashCode
impl Hash for ArtifactNestedSetKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.children_identity().hash(state);
    }
}

impl fmt::Debug for ArtifactNestedSetKey {
    /// `ArtifactNestedSetKey[<children.length>]@<hashCode()>`.
    ///
    /// PORT: `hashCode()` is `System.identityHashCode(children)`, which differs between runs in
    /// Java; the identity-hash stand-in of `debug_print` is printed.
    // Java: com/google/devtools/build/lib/collect/nestedset/ArtifactNestedSetKey.java:209 ArtifactNestedSetKey.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = match self.0.children() {
            blaze_collect::nestedset::NestedSetChildren::Array(children) => children.len(),
            // EMPTY_CHILDREN; a singleton is refused by `create`.
            _ => 0,
        };
        write!(
            f,
            "ArtifactNestedSetKey[{length}]@{}",
            crate::debug_print::identity_hash_code(self.children_identity() as *const ())
        )
    }
}

/// Represent a "promise" that the Artifacts under a NestedSet are evaluated by Skyframe (the
/// artifacts' values are read from their own keys).
// Java: com/google/devtools/build/lib/skyframe/ArtifactNestedSetValue.java:27 ArtifactNestedSetValue
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum ArtifactNestedSetValue {
    /// All artifacts in this nested set are present.
    ALL_PRESENT,
    /// Some artifacts in this nested set are missing.
    SOME_MISSING,
}

impl Key for ArtifactNestedSetKey {
    type Value = ArtifactNestedSetValue;
    // Java: com/google/devtools/build/lib/collect/nestedset/ArtifactNestedSetKey.java:45 ArtifactNestedSetKey (ExecutionPhaseSkyKey)
    const EXECUTION_PHASE: bool = true;
    const FUNCTION: SkyFunctionName = SkyFunctionName("ARTIFACT_NESTED_SET");
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:122 SkyFunctions.ARTIFACT_NESTED_SET (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    // Default `values_equal` (never equal): Java's `ArtifactNestedSetValue` is a
    // `NotComparableSkyValue` "to prohibit value-based change pruning". Its `PartialEq` must not
    // be used for pruning.
    // Java: com/google/devtools/build/lib/skyframe/ArtifactNestedSetValue.java:27 ArtifactNestedSetValue
}

/// The components of Java's `TopLevelArtifactContext` record besides `outputGroups`
/// (`runTestsExclusively`, `expandFilesets`, `forRunCommand`). The record is part of the
/// identity of `BuildDriverKey`, `TargetCompletionKey`, `AspectCompletionKey` and
/// `TestCompletionKey`: a `run` after a `build` evaluates new completion nodes (which download
/// the run target's runfiles under `--remote_download_minimal`), as Java's do.
// Java: com/google/devtools/build/lib/analysis/TopLevelArtifactContext.java:27 TopLevelArtifactContext
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TopLevelArtifactContextFlags {
    /// `runTestsExclusively()`: `--test_strategy=exclusive`.
    pub run_tests_exclusively: bool,
    /// `expandFilesets()`: `--experimental_build_event_expand_filesets`.
    pub expand_filesets: bool,
    /// `forRunCommand()`.
    pub for_run_command: bool,
}

/// `TargetCompletionKey`: a top-level configured target whose requested output groups must be
/// built.
// Java: com/google/devtools/build/lib/skyframe/TargetCompletionValue.java:53 TargetCompletionValue.TargetCompletionKey
#[derive(Clone, PartialEq, Eq, Hash)]
// (`create` is the struct literal; `functionName` is `Key::FUNCTION`; `key`/`keys` are built by
// the callers.)
// Java: com/google/devtools/build/lib/skyframe/TargetCompletionValue.java:55 TargetCompletionValue.TargetCompletionKey.create
// Java: com/google/devtools/build/lib/skyframe/TargetCompletionValue.java:67 TargetCompletionValue.TargetCompletionKey.functionName
// Java: com/google/devtools/build/lib/skyframe/TargetCompletionValue.java:33 TargetCompletionValue.key
// Java: com/google/devtools/build/lib/skyframe/TargetCompletionValue.java:40 TargetCompletionValue.keys
// PORT: skipped, shareability only matters to remote analysis caching (unported!): TargetCompletionValue.TargetCompletionKey.valueIsShareable
pub struct TargetCompletionKey {
    /// `actionLookupKey()` (the `ConfiguredTargetKey`).
    pub action_lookup_key: ActionLookupKeyRef,
    /// `topLevelArtifactContext().outputGroups()` (the requested output groups, in order).
    pub output_groups: OutputGroupSet,
    /// The other components of `topLevelArtifactContext()`.
    pub context_flags: TopLevelArtifactContextFlags,
    /// `willTest()`.
    pub will_test: bool,
}

/// `TopLevelArtifactContext.outputGroups()`: an `ImmutableSortedSet<String>` (natural order,
/// `String.compareTo`, which compares UTF-16 code units; no duplicates). The set is made where
/// Java makes it (BuildRequest.java:412 passes `OutputGroupInfo.determineOutputGroups`'s
/// `ImmutableSortedSet`); here every key holding the groups holds this type, so two keys Java
/// holds equal are equal and hash equal.
// Java: com/google/devtools/build/lib/analysis/TopLevelArtifactContext.java:30 TopLevelArtifactContext.outputGroups
// Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:412 BuildRequest.getTopLevelArtifactContext
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:207 OutputGroupInfo.determineOutputGroups
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:213 OutputGroupInfo.determineOutputGroups
// PORT: stands for Guava's `ImmutableSortedSet<String>` in natural order (`String.compareTo`).
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct OutputGroupSet(Vec<String>);

impl OutputGroupSet {
    /// `ImmutableSortedSet.copyOf(groups)`: sorted in `String.compareTo` order, duplicates
    /// removed.
    pub fn new(groups: impl IntoIterator<Item = String>) -> OutputGroupSet {
        let mut groups: Vec<String> = groups.into_iter().collect();
        groups.sort_by(|a, b| java_string_compare(a, b));
        groups.dedup();
        OutputGroupSet(groups)
    }
}

impl std::ops::Deref for OutputGroupSet {
    type Target = [String];
    fn deref(&self) -> &[String] {
        &self.0
    }
}

impl IntoIterator for OutputGroupSet {
    type Item = String;
    type IntoIter = std::vec::IntoIter<String>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a OutputGroupSet {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl FromIterator<String> for OutputGroupSet {
    fn from_iter<I: IntoIterator<Item = String>>(iter: I) -> OutputGroupSet {
        OutputGroupSet::new(iter)
    }
}

impl fmt::Debug for OutputGroupSet {
    /// `AbstractCollection.toString()`: `[a, b]`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]", self.0.join(", "))
    }
}

/// `TopLevelArtifactContext.toString()`: the record's `Name[a=x, b=y]`.
// Java: com/google/devtools/build/lib/analysis/TopLevelArtifactContext.java:27 TopLevelArtifactContext
fn top_level_artifact_context_to_string(
    output_groups: &OutputGroupSet,
    flags: &TopLevelArtifactContextFlags,
) -> String {
    format!(
        "TopLevelArtifactContext[runTestsExclusively={}, expandFilesets={}, outputGroups={:?}, forRunCommand={}]",
        flags.run_tests_exclusively, flags.expand_filesets, output_groups, flags.for_run_command
    )
}

impl fmt::Debug for TargetCompletionKey {
    // AutoValue toString, in the property order of the generated constructor
    // (TargetCompletionValue.java:59: topLevelArtifactContext, actionLookupKey, willTest).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TargetCompletionKey{{topLevelArtifactContext={}, actionLookupKey={}, willTest={}}}",
            top_level_artifact_context_to_string(&self.output_groups, &self.context_flags),
            self.action_lookup_key.0,
            self.will_test
        )
    }
}

impl Key for TargetCompletionKey {
    type Value = TargetCompletionValue;
    // Java: com/google/devtools/build/lib/skyframe/TargetCompletionValue.java:54 TargetCompletionValue.TargetCompletionKey (a TopLevelActionLookupKeyWrapper: ExecutionPhaseSkyKey, TopLevelActionLookupKeyWrapper.java:22)
    const EXECUTION_PHASE: bool = true;
    const FUNCTION: SkyFunctionName = SkyFunctionName("TARGET_COMPLETION");
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:105 SkyFunctions.TARGET_COMPLETION (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    // Java: com/google/devtools/build/lib/skyframe/TargetCompletionValue.java:54 TargetCompletionKey (implements StallableSkykey)
    const STALLABLE: bool = true;
    /// Java: the function returns one singleton, equal to itself.
    // Java: com/google/devtools/build/lib/skyframe/TargetCompletionValue.java:29 TargetCompletionValue.INSTANCE
    fn values_equal(_old: &TargetCompletionValue, _new: &TargetCompletionValue) -> bool {
        true
    }
}

/// `AspectCompletionKey`: a top-level aspect whose requested output groups must be built.
// Java: com/google/devtools/build/lib/skyframe/AspectCompletionValue.java:41 AspectCompletionValue.AspectCompletionKey
#[derive(Clone, PartialEq, Eq, Hash)]
// (`functionName` is `Key::FUNCTION`; `keys` is built by the callers.)
// Java: com/google/devtools/build/lib/skyframe/AspectCompletionValue.java:53 AspectCompletionValue.AspectCompletionKey.functionName
// Java: com/google/devtools/build/lib/skyframe/AspectCompletionValue.java:35 AspectCompletionValue.keys
// PORT: skipped, shareability only matters to remote analysis caching (unported!): AspectCompletionValue.AspectCompletionKey.valueIsShareable
pub struct AspectCompletionKey {
    /// `topLevelArtifactContext().outputGroups()` (the requested output groups, in order).
    pub output_groups: OutputGroupSet,
    /// The other components of `topLevelArtifactContext()`.
    pub context_flags: TopLevelArtifactContextFlags,
    /// `actionLookupKey()` (the `AspectKey`).
    pub action_lookup_key: ActionLookupKeyRef,
}

impl AspectCompletionKey {
    // Java: com/google/devtools/build/lib/skyframe/AspectCompletionValue.java:43 AspectCompletionKey.create
    pub fn create(
        aspect_key: ActionLookupKeyRef,
        output_groups: impl IntoIterator<Item = String>,
        context_flags: TopLevelArtifactContextFlags,
    ) -> AspectCompletionKey {
        AspectCompletionKey {
            output_groups: OutputGroupSet::new(output_groups),
            context_flags,
            action_lookup_key: aspect_key,
        }
    }
}

impl fmt::Debug for AspectCompletionKey {
    // AutoValue toString, in the property order of the generated constructor
    // (AspectCompletionValue.java:45: topLevelArtifactContext, actionLookupKey).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "AspectCompletionKey{{topLevelArtifactContext={}, actionLookupKey={}}}",
            top_level_artifact_context_to_string(&self.output_groups, &self.context_flags),
            self.action_lookup_key.0
        )
    }
}

impl Key for AspectCompletionKey {
    type Value = AspectCompletionValue;
    // Java: com/google/devtools/build/lib/skyframe/AspectCompletionValue.java:42 AspectCompletionValue.AspectCompletionKey (a TopLevelActionLookupKeyWrapper: ExecutionPhaseSkyKey, TopLevelActionLookupKeyWrapper.java:22)
    const EXECUTION_PHASE: bool = true;
    const FUNCTION: SkyFunctionName = SkyFunctionName("ASPECT_COMPLETION");
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:107 SkyFunctions.ASPECT_COMPLETION (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    // Java: com/google/devtools/build/lib/skyframe/AspectCompletionValue.java:42 AspectCompletionKey (implements StallableSkykey)
    const STALLABLE: bool = true;
    /// Java: the function returns one singleton, equal to itself.
    // Java: com/google/devtools/build/lib/skyframe/AspectCompletionValue.java:31 AspectCompletionValue.INSTANCE
    fn values_equal(_old: &AspectCompletionValue, _new: &AspectCompletionValue) -> bool {
        true
    }
}

/// `TestCompletionKey`: all runs and shards of a test target.
// Java: com/google/devtools/build/lib/skyframe/TestCompletionValue.java:59 TestCompletionValue.TestCompletionKey
#[derive(Clone, PartialEq, Eq, Hash)]
// (`create` is the struct literal; `functionName` is `Key::FUNCTION`; `key`/`keys` are built by
// the callers.)
// Java: com/google/devtools/build/lib/skyframe/TestCompletionValue.java:64 TestCompletionValue.TestCompletionKey.create
// Java: com/google/devtools/build/lib/skyframe/TestCompletionValue.java:79 TestCompletionValue.TestCompletionKey.functionName
// Java: com/google/devtools/build/lib/skyframe/TestCompletionValue.java:36 TestCompletionValue.key
// Java: com/google/devtools/build/lib/skyframe/TestCompletionValue.java:43 TestCompletionValue.keys
// PORT: skipped, shareability (remote analysis caching, unported!) and key interning: TestCompletionValue.TestCompletionKey.valueIsShareable TestCompletionValue.TestCompletionKey.getSkyKeyInterner
pub struct TestCompletionKey {
    /// `configuredTargetKey()`.
    pub configured_target_key: ActionLookupKeyRef,
    /// `topLevelArtifactContext().outputGroups()`.
    pub output_groups: OutputGroupSet,
    /// The other components of `topLevelArtifactContext()`.
    pub context_flags: TopLevelArtifactContextFlags,
    /// `exclusiveTesting()`.
    pub exclusive_testing: bool,
}

impl fmt::Debug for TestCompletionKey {
    // AutoValue toString, in the property order of the generated constructor
    // (TestCompletionValue.java:69: configuredTargetKey, topLevelArtifactContext,
    // exclusiveTesting).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TestCompletionKey{{configuredTargetKey={}, topLevelArtifactContext={}, exclusiveTesting={}}}",
            self.configured_target_key.0,
            top_level_artifact_context_to_string(&self.output_groups, &self.context_flags),
            self.exclusive_testing
        )
    }
}

impl Key for TestCompletionKey {
    type Value = TestCompletionValue;
    const FUNCTION: SkyFunctionName = SkyFunctionName("TEST_COMPLETION");
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:109 SkyFunctions.TEST_COMPLETION (createHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    /// Java: the function returns one singleton, equal to itself.
    // Java: com/google/devtools/build/lib/skyframe/TestCompletionValue.java:32 TestCompletionValue.TEST_COMPLETION_MARKER
    fn values_equal(_old: &TestCompletionValue, _new: &TestCompletionValue) -> bool {
        true
    }
}

/// `TestType` of a `BuildDriverKey`.
// Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:150 BuildDriverKey.TestType
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(non_camel_case_types)]
pub enum TestType {
    NOT_TEST,
    PARALLEL,
    EXCLUSIVE,
    EXCLUSIVE_IF_LOCAL,
}

impl TestType {
    /// `testType != NOT_TEST` (Java compares inline; TestType has no method for it).
    pub fn is_test(self) -> bool {
        self != TestType::NOT_TEST
    }
}

/// Wraps an `ActionLookupKey` (configured target or aspect) to drive its analysis and execution.
// Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:26 BuildDriverKey
// Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:93 BuildDriverKey.getActionLookupKey
// Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:97 BuildDriverKey.isExplicitlyRequested
// Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:101 BuildDriverKey.shouldSkipIncompatibleExplicitTargets
// Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:109 BuildDriverKey.isExtraActionTopLevelOnly
// (these getters are the public fields)
#[derive(Clone)]
pub struct BuildDriverKey {
    /// `getActionLookupKey()`.
    pub action_lookup_key: ActionLookupKeyRef,
    /// `getTopLevelArtifactContext().outputGroups()`.
    pub output_groups: OutputGroupSet,
    /// The other components of `getTopLevelArtifactContext()`.
    pub context_flags: TopLevelArtifactContextFlags,
    /// `isExplicitlyRequested()`.
    pub explicitly_requested: bool,
    /// `shouldSkipIncompatibleExplicitTargets()`.
    pub skip_incompatible_explicit_targets: bool,
    /// `isExtraActionTopLevelOnly()`.
    pub extra_action_top_level_only: bool,
    /// `getTestType()`.
    ///
    /// PORT: Java's key has no test type: `BuildDriverFunction` asks the build's
    /// `TestTypeResolver` once the target is analyzed (`AnalysisSeam::determine_test_type`).
    /// The path without merged analysis and execution, which evaluates these keys after its
    /// analysis (blaze_runtime), resolves it when it creates the keys; with Skymeld the field is
    /// `NOT_TEST` and unused.
    pub test_type: TestType,
    /// `keepGoing()`.
    // Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:113 BuildDriverKey.keepGoing
    pub keep_going: bool,
    /// The aspects of a top-level aspect driver that are not built (empty otherwise).
    ///
    /// PORT: the path without merged analysis and execution, which builds through these keys
    /// (blaze_runtime): Java builds the artifacts of `AnalysisResult.getAspectsMap()`, from which
    /// a `--keep_going` build's conflict check removed the aspects that are not transitively free
    /// of action conflicts (`SkyframeBuildView.configureTargets`); a driver of a
    /// `TopLevelAspectsKey` leaves those out. Part of the key's identity: it changes what the
    /// driver builds.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:452 ExecutionTool.executeBuild
    pub excluded_aspects: Vec<ActionLookupKeyRef>,
}

/// `SkyFunctions.TOP_LEVEL_ASPECTS`: the function name of a `TopLevelAspectsKey`.
pub const TOP_LEVEL_ASPECTS: &str = "TOP_LEVEL_ASPECTS";

impl BuildDriverKey {
    /// A key for a `ConfiguredTargetKey` of a build with merged analysis and execution: the test
    /// type is resolved by `BuildDriverFunction` once the target is analyzed (the
    /// `TestTypeResolver`), so the key carries `NOT_TEST`.
    // Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:72 BuildDriverKey.ofConfiguredTarget
    pub fn of_configured_target(
        action_lookup_key: ActionLookupKeyRef,
        output_groups: impl IntoIterator<Item = String>,
        context_flags: TopLevelArtifactContextFlags,
        explicitly_requested: bool,
        skip_incompatible_explicit_targets: bool,
        extra_action_top_level_only: bool,
        keep_going: bool,
    ) -> BuildDriverKey {
        BuildDriverKey {
            action_lookup_key,
            output_groups: OutputGroupSet::new(output_groups),
            context_flags,
            explicitly_requested,
            skip_incompatible_explicit_targets,
            extra_action_top_level_only,
            test_type: TestType::NOT_TEST,
            keep_going,
            excluded_aspects: Vec::new(),
        }
    }

    /// A key for a `TopLevelAspectsKey`.
    ///
    /// PORT: Java's `isTopLevelAspectDriver` field is not carried (adding a field would change
    /// every struct literal of this key); [`BuildDriverKey::is_top_level_aspect_driver`] derives
    /// it from the kind of the action lookup key, which Java's two factories pair the same way.
    /// The test type of an aspect driver is `NOT_TEST` (Java: `state.testType = NOT_TEST` for a
    /// `TopLevelAspectsValue`).
    // Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:55 BuildDriverKey.ofTopLevelAspect
    pub fn of_top_level_aspect(
        action_lookup_key: ActionLookupKeyRef,
        output_groups: impl IntoIterator<Item = String>,
        context_flags: TopLevelArtifactContextFlags,
        explicitly_requested: bool,
        skip_incompatible_explicit_targets: bool,
        extra_action_top_level_only: bool,
        keep_going: bool,
    ) -> BuildDriverKey {
        blaze_util::check_argument!(
            action_lookup_key.function_name() == TOP_LEVEL_ASPECTS,
            "{} is not a TopLevelAspectsKey",
            action_lookup_key
        );
        BuildDriverKey {
            action_lookup_key,
            output_groups: OutputGroupSet::new(output_groups),
            context_flags,
            explicitly_requested,
            skip_incompatible_explicit_targets,
            extra_action_top_level_only,
            test_type: TestType::NOT_TEST,
            keep_going,
            excluded_aspects: Vec::new(),
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:105 BuildDriverKey.isTopLevelAspectDriver
    pub fn is_top_level_aspect_driver(&self) -> bool {
        self.action_lookup_key.function_name() == TOP_LEVEL_ASPECTS
    }

    /// This top-level aspect driver without the aspects `excluded` (see
    /// [`BuildDriverKey::excluded_aspects`]).
    pub fn with_excluded_aspects(mut self, excluded: Vec<ActionLookupKeyRef>) -> BuildDriverKey {
        blaze_util::check_state!(self.is_top_level_aspect_driver(), "{:?}", self);
        self.excluded_aspects = excluded;
        self
    }
}

/// Equality over the action lookup key, the top-level artifact context and
/// `explicitlyRequested` (not `keepGoing` or the other fields).
// Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:123 BuildDriverKey.equals
impl PartialEq for BuildDriverKey {
    fn eq(&self, other: &Self) -> bool {
        self.action_lookup_key == other.action_lookup_key
            && self.output_groups == other.output_groups
            && self.context_flags == other.context_flags
            && self.explicitly_requested == other.explicitly_requested
            && self.excluded_aspects == other.excluded_aspects
    }
}

impl Eq for BuildDriverKey {}

// Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:133 BuildDriverKey.hashCode
impl std::hash::Hash for BuildDriverKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.action_lookup_key.hash(state);
        self.output_groups.hash(state);
        self.context_flags.hash(state);
        self.explicitly_requested.hash(state);
        self.excluded_aspects.hash(state);
    }
}

impl fmt::Debug for BuildDriverKey {
    // Java: com/google/devtools/build/lib/skyframe/BuildDriverKey.java:138 BuildDriverKey.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "BuildDriverKey of ActionLookupKey: {}",
            self.action_lookup_key.0
        )
    }
}

impl Key for BuildDriverKey {
    type Value = BuildDriverValue;
    const FUNCTION: SkyFunctionName = SkyFunctionName("BUILD_DRIVER");
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:154 SkyFunctions.BUILD_DRIVER (createNonHermetic)
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Nonhermetic;
    // Default `values_equal` (never equal): Java's `BuildDriverValue` has no `equals`.
    // Java: com/google/devtools/build/lib/skyframe/BuildDriverValue.java:19 BuildDriverValue
}

#[cfg(test)]
mod artifact_nested_set_key_tests {
    //! Blaze-only tests of `ArtifactNestedSetKey`'s identity (ArtifactNestedSetKey.java:49,
    //! :195-205); the finding is from the analysis thread's graph-node count (Java 614).

    use std::collections::HashSet;

    use blaze_actions::{Artifact, ArtifactOwner, ArtifactRoot};
    use blaze_collect::{NestedSet, NestedSetBuilder, Order};
    use blaze_vfs::{DigestHashFunction, FileSystemExt, PathFragment, Root, UnixFileSystem};

    use super::ArtifactNestedSetKey;

    fn source(name: &str) -> Artifact {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        Artifact::new_source_artifact(
            ArtifactRoot::as_source_root(Root::from_path(fs.get_path("/ws"))),
            PathFragment::create(name),
            ArtifactOwner::NullOwner,
        )
    }

    /// A non-leaf set of two artifacts, built anew on each call.
    fn pair() -> NestedSet<Artifact> {
        NestedSetBuilder::create(Order::STABLE_ORDER, [source("a"), source("b")])
    }

    #[test]
    fn equal_only_for_the_same_children_array() {
        let set = pair();
        let key = ArtifactNestedSetKey::create(set.clone());
        // The same array (a clone of the set shares it): the same key.
        assert!(key == ArtifactNestedSetKey::create(set.clone()));
        // A set built again with equal elements: a new key.
        assert!(key != ArtifactNestedSetKey::create(pair()));
        let keys: HashSet<ArtifactNestedSetKey> = [
            key.clone(),
            ArtifactNestedSetKey::create(set),
            ArtifactNestedSetKey::create(pair()),
        ]
        .into_iter()
        .collect();
        assert_eq!(keys.len(), 2);
    }

    /// `getDirectDepKeys` follows the children's order, leaves and non-leaves interleaved.
    // Java: com/google/devtools/build/lib/collect/nestedset/ArtifactNestedSetKey.java:72 ArtifactNestedSetKey.getDirectDepKeys
    #[test]
    fn direct_dep_keys_follow_the_children_order() {
        let inner = pair();
        // STABLE_ORDER puts the transitive member before the direct ones: children
        // [inner, x, y].
        let mut builder = NestedSetBuilder::<Artifact>::stable_order();
        builder.add(source("x"));
        builder.add_transitive(&inner);
        builder.add(source("y"));
        let set = builder.build();
        let keys = ArtifactNestedSetKey::create(set.clone()).get_direct_dep_keys();
        let expected: Vec<blaze_skyframe::SkyKey> = match set.children() {
            blaze_collect::nestedset::NestedSetChildren::Array(children) => children
                .into_iter()
                .map(|child| match child {
                    blaze_collect::nestedset::NestedSetChild::Leaf(a) => super::artifact_key(&a),
                    blaze_collect::nestedset::NestedSetChild::Set(s) => {
                        blaze_skyframe::SkyKey::new(ArtifactNestedSetKey::create(s))
                    }
                })
                .collect(),
            _ => panic!("a non-leaf set"),
        };
        assert_eq!(keys.len(), 3);
        assert_eq!(keys, expected);
        // Leaves then non-leaves would put the transitive member last.
        assert!(keys[0].downcast::<ArtifactNestedSetKey>().is_some());
        assert!(keys[1].downcast::<ArtifactNestedSetKey>().is_none());
        assert!(keys[2].downcast::<ArtifactNestedSetKey>().is_none());
    }

    #[test]
    fn empty_sets_share_one_key() {
        // EMPTY_CHILDREN is one array.
        let empty = || NestedSetBuilder::<Artifact>::empty_set(Order::STABLE_ORDER);
        assert!(ArtifactNestedSetKey::create(empty()) == ArtifactNestedSetKey::create(empty()));
    }

    #[test]
    #[should_panic(expected = "ArtifactNestedSetKey cannot represent empty or singleton set")]
    fn a_singleton_is_refused() {
        ArtifactNestedSetKey::create(NestedSetBuilder::create(Order::STABLE_ORDER, [source("a")]));
    }
}

#[cfg(test)]
mod completion_key_display_tests {
    //! The `toString()` of the completion keys: AutoValue's `Name{a=x, b=y}` in constructor
    //! order, with `TopLevelArtifactContext`'s record form inside (expected strings from the
    //! Java's forms; the target key's matches the oracle's printed key).

    use std::any::Any;
    use std::fmt;
    use std::hash::{DefaultHasher, Hash, Hasher};

    use blaze_actions::ActionLookupKeyRef;
    use blaze_actions::actions::action_lookup::ActionLookupKey;
    use blaze_cmdline::Label;

    use super::{
        AspectCompletionKey, OutputGroupSet, TargetCompletionKey, TestCompletionKey,
        TopLevelArtifactContextFlags,
    };

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct Key(String);

    impl fmt::Display for Key {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "ConfiguredTargetKey{{label={}, config=abc}}", self.0)
        }
    }

    impl ActionLookupKey for Key {
        fn get_label(&self) -> Option<Label> {
            Some(Label::parse_canonical(&self.0).unwrap())
        }
        fn get_configuration_checksum(&self) -> Option<String> {
            Some("abc".to_string())
        }
        fn function_name(&self) -> &'static str {
            "CONFIGURED_TARGET"
        }
        fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
            other.as_any().downcast_ref::<Key>() == Some(self)
        }
        fn key_hash(&self) -> u64 {
            let mut h = DefaultHasher::new();
            self.hash(&mut h);
            h.finish()
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    fn key() -> ActionLookupKeyRef {
        ActionLookupKeyRef::new(Key("//foo:bar".to_string()))
    }

    /// Unsorted on purpose, with a duplicate: the set prints sorted, once each.
    fn groups() -> Vec<String> {
        [
            "default",
            "_hidden_top_level_INTERNAL_",
            "_validation",
            "default",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    const CONTEXT: &str = "TopLevelArtifactContext[runTestsExclusively=false, \
                           expandFilesets=false, outputGroups=[_hidden_top_level_INTERNAL_, \
                           _validation, default], forRunCommand=true]";

    fn flags() -> TopLevelArtifactContextFlags {
        TopLevelArtifactContextFlags {
            run_tests_exclusively: false,
            expand_filesets: false,
            for_run_command: true,
        }
    }

    fn hash_of<T: Hash>(t: &T) -> u64 {
        let mut h = DefaultHasher::new();
        t.hash(&mut h);
        h.finish()
    }

    /// Java's `TopLevelArtifactContext` holds an `ImmutableSortedSet`: the same groups in another
    /// order, or with a duplicate, make an equal key with an equal hash.
    #[test]
    fn output_group_set_is_sorted_and_deduplicated() {
        let a = TargetCompletionKey {
            action_lookup_key: key(),
            output_groups: OutputGroupSet::new(groups()),
            context_flags: flags(),
            will_test: false,
        };
        let mut reordered = groups();
        reordered.reverse();
        reordered.push("_validation".to_string());
        let b = TargetCompletionKey {
            action_lookup_key: key(),
            output_groups: OutputGroupSet::new(reordered),
            context_flags: flags(),
            will_test: false,
        };
        assert!(a == b);
        assert_eq!(hash_of(&a), hash_of(&b));
        assert_eq!(
            &*a.output_groups,
            ["_hidden_top_level_INTERNAL_", "_validation", "default"]
        );
        // String.compareTo compares UTF-16 code units: U+10000 (a surrogate pair, 0xD800 first)
        // sorts before U+FF61, unlike UTF-8 byte order.
        let set = OutputGroupSet::new(["\u{FF61}".to_string(), "\u{10000}".to_string()]);
        assert_eq!(&*set, ["\u{10000}", "\u{FF61}"]);
    }

    #[test]
    fn target_completion_key_to_string() {
        let k = TargetCompletionKey {
            action_lookup_key: key(),
            output_groups: OutputGroupSet::new(groups()),
            context_flags: flags(),
            will_test: false,
        };
        assert_eq!(
            format!("{k:?}"),
            format!(
                "TargetCompletionKey{{topLevelArtifactContext={CONTEXT}, \
                 actionLookupKey=ConfiguredTargetKey{{label=//foo:bar, config=abc}}, \
                 willTest=false}}"
            )
        );
    }

    #[test]
    fn aspect_completion_key_to_string() {
        let k = AspectCompletionKey::create(key(), groups(), flags());
        assert_eq!(
            format!("{k:?}"),
            format!(
                "AspectCompletionKey{{topLevelArtifactContext={CONTEXT}, \
                 actionLookupKey=ConfiguredTargetKey{{label=//foo:bar, config=abc}}}}"
            )
        );
    }

    #[test]
    fn test_completion_key_to_string() {
        let k = TestCompletionKey {
            configured_target_key: key(),
            output_groups: OutputGroupSet::new(groups()),
            context_flags: flags(),
            exclusive_testing: true,
        };
        assert_eq!(
            format!("{k:?}"),
            format!(
                "TestCompletionKey{{configuredTargetKey=ConfiguredTargetKey{{label=//foo:bar, \
                 config=abc}}, topLevelArtifactContext={CONTEXT}, exclusiveTesting=true}}"
            )
        );
    }
}
