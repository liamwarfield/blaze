//! Port of `src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java`.

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};

use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::{ActionLookupKeyRef, Artifact, ArtifactRoot, RootType};
use blaze_cmdline::Label;
use blaze_collect::{NestedSet, NestedSetBuilder};
use blaze_sky_exec::events::{
    ArtifactsToBuild, HIDDEN_OUTPUT_GROUP_PREFIX, get_all_artifacts_to_build,
};
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, Path, PathFragment,
};
use indexmap::IndexMap;
use std::sync::Arc;

/// `ActionsTestUtil.NULL_ARTIFACT_OWNER`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NullArtifactOwner;

impl fmt::Display for NullArtifactOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NULL_ARTIFACT_OWNER")
    }
}

impl ActionLookupKey for NullArtifactOwner {
    fn get_label(&self) -> Option<Label> {
        Some(Label::parse_canonical("//null/action:owner").unwrap())
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "NULL_ARTIFACT_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<NullArtifactOwner>()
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

// Java: src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java:43 TopLevelArtifactHelperTest
struct TopLevelArtifactHelperTest {
    /// `ctx`: only `outputGroups()` is read by `getAllArtifactsToBuild`.
    ctx: Vec<String>,
    /// `groupProvider`.
    ///
    /// PORT: the port takes the target's `OutputGroupInfo` as the map the analysis seam's view
    /// gives (group name to artifacts); this is the map `OutputGroupInfo.fromBuilders` holds, in
    /// its `SortedMap`'s key order, empty groups included.
    group_provider: IndexMap<String, NestedSet<Artifact>>,
    path: Path,
    root: ArtifactRoot,
    artifact_idx: usize,
}

impl TopLevelArtifactHelperTest {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java:53 TopLevelArtifactHelperTest.setRootDir
    fn set_root_dir() -> TopLevelArtifactHelperTest {
        // new Scratch(): an InMemoryFileSystem.
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let exec_root = fs.get_path("/");
        let root = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["blaze-out"]);
        let path = fs.get_path("/blaze-out/foo");
        path.create_directory_and_parents().unwrap();
        TopLevelArtifactHelperTest {
            ctx: Vec::new(),
            group_provider: IndexMap::new(),
            path,
            root,
            artifact_idx: 0,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java:60 TopLevelArtifactHelperTest.setup
    fn setup(&mut self, groups: &[(&str, usize)]) {
        let mut output_groups: BTreeMap<String, NestedSetBuilder<Artifact>> = BTreeMap::new();
        for &(name, num) in groups {
            let builder = self.new_artifacts(num);
            output_groups.insert(name.to_string(), builder);
        }
        // OutputGroupInfo.fromBuilders(outputGroups)
        self.group_provider = output_groups
            .into_iter()
            .map(|(group, files)| (group, files.build()))
            .collect();
        // ImmutableSortedSet.copyOf(groupProvider): the group names, sorted. The names here are
        // ASCII, so byte order is String.compareTo order.
        let mut ctx: Vec<String> = self.group_provider.keys().cloned().collect();
        ctx.sort();
        self.ctx = ctx;
    }

    fn get_all_artifacts_to_build(&self) -> ArtifactsToBuild {
        get_all_artifacts_to_build(Some(&self.group_provider), None, &self.ctx)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java:113 TopLevelArtifactHelperTest.newArtifacts
    fn new_artifacts(&mut self, num: usize) -> NestedSetBuilder<Artifact> {
        let mut builder = NestedSetBuilder::stable_order();
        for _ in 0..num {
            builder.add(self.new_artifact());
        }
        builder
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java:121 TopLevelArtifactHelperTest.newArtifact
    fn new_artifact(&mut self) -> Artifact {
        let path = self
            .path
            .get_relative(&PathFragment::create(&self.artifact_idx.to_string()));
        self.artifact_idx += 1;
        create_artifact(&self.root, &path)
    }
}

/// `ActionsTestUtil.createArtifact(root, path)`.
fn create_artifact(root: &ArtifactRoot, path: &Path) -> Artifact {
    let root_relative_path = root.get_root().relativize(path);
    let exec_path = root.get_exec_path().get_relative(&root_relative_path);
    Artifact::create_derived_artifact(
        root.clone(),
        exec_path,
        ActionLookupKeyRef::new(NullArtifactOwner),
    )
}

fn keys(map: &IndexMap<String, blaze_sky_exec::events::ArtifactsInOutputGroup>) -> Vec<String> {
    let mut keys: Vec<String> = map.keys().cloned().collect();
    keys.sort();
    keys
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java:75 TopLevelArtifactHelperTest.artifactsShouldBeSeparateByGroup
#[test]
fn artifacts_should_be_separate_by_group() {
    let mut t = TopLevelArtifactHelperTest::set_root_dir();
    t.setup(&[("foo", 3), ("bar", 2)]);

    let all_artifacts = t.get_all_artifacts_to_build();
    assert_eq!(all_artifacts.get_all_artifacts().to_list().len(), 5);
    assert_eq!(all_artifacts.get_important_artifacts().to_list().len(), 5);

    let artifacts_by_group = all_artifacts.get_all_artifacts_by_output_group();
    // Two groups
    assert_eq!(keys(artifacts_by_group), vec!["bar", "foo"]);
    assert_eq!(artifacts_by_group["foo"].artifacts.to_list().len(), 3);
    assert_eq!(artifacts_by_group["bar"].artifacts.to_list().len(), 2);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java:91 TopLevelArtifactHelperTest.emptyGroupsShouldBeIgnored
#[test]
fn empty_groups_should_be_ignored() {
    let mut t = TopLevelArtifactHelperTest::set_root_dir();
    t.setup(&[("foo", 1), ("bar", 0)]);

    let all_artifacts = t.get_all_artifacts_to_build();
    assert_eq!(all_artifacts.get_all_artifacts().to_list().len(), 1);
    assert_eq!(all_artifacts.get_important_artifacts().to_list().len(), 1);

    let artifacts_by_group = all_artifacts.get_all_artifacts_by_output_group();
    // The bar list should not appear here, as it contains no artifacts.
    assert_eq!(keys(artifacts_by_group), vec!["foo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TopLevelArtifactHelperTest.java:105 TopLevelArtifactHelperTest.importantArtifacts
#[test]
fn important_artifacts() {
    let mut t = TopLevelArtifactHelperTest::set_root_dir();
    let not_important = format!("{HIDDEN_OUTPUT_GROUP_PREFIX}notimportant");
    t.setup(&[(not_important.as_str(), 1), ("important", 2)]);

    let all_artifacts = t.get_all_artifacts_to_build();
    assert_eq!(all_artifacts.get_all_artifacts().to_list().len(), 3);
    assert_eq!(all_artifacts.get_important_artifacts().to_list().len(), 2);
}
