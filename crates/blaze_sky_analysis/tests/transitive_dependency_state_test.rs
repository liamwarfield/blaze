//! Port of `src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java`.
//!
//! PORT: the state's transitive packages hold `RepoMappingPackageMetadata` (a shared
//! `Package.Metadata`) where Java holds `Package.Metadata` itself; the expected lists wrap the same
//! metadata, so the assertions compare the same records in the same order.

use std::any::Any;
use std::sync::{Arc, LazyLock};

use blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingPackageMetadata;
use blaze_analysis::aspect_key_creator::{AspectKey, AspectKeyCreator};
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment_options_class::{FragmentOptionsClass, PLATFORM_OPTIONS};
use blaze_cmdline::{Label, PackageIdentifier, repository_mapping};
use blaze_collect::{NestedSet, NestedSetBuilder};
use blaze_options::OptionsParser;
use blaze_packages::aspect::aspect_class::AspectClass;
use blaze_packages::aspect::aspect_definition::AspectDefinition;
use blaze_packages::aspect::aspect_descriptor::AspectDescriptor;
use blaze_packages::aspect::aspect_parameters::{AspectParameters, AspectParametersBuilder};
use blaze_packages::aspect::native_aspect_class::NativeAspectClass;
use blaze_packages::package::package::{PackageMetadata, PackageSettings};
use blaze_sky_analysis::producers::errors::TransitiveDependencyState;
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, Root, RootedPath,
};

/// `java.util.Random` with a fixed seed, so the shuffles follow the same sequence as Java's.
///
/// PORT: Java's `rng` is one static field shared by the class's three tests, so each test's
/// shuffles depend on which tests ran before it. Here each test starts its own `Random(0)`. The
/// expected lists do not depend on the shuffled order: they follow the keys' order.
// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:58 TransitiveDependencyStateTest.rng
struct JavaRandom {
    seed: u64,
}

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5DEECE66D;
    const ADDEND: u64 = 0xB;
    const MASK: u64 = (1 << 48) - 1;

    fn new(seed: i64) -> JavaRandom {
        JavaRandom {
            seed: (seed as u64 ^ Self::MULTIPLIER) & Self::MASK,
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self
            .seed
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::ADDEND)
            & Self::MASK;
        (self.seed >> (48 - bits)) as i64 as i32
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        let mut r = self.next(31);
        let m = bound - 1;
        if (bound & m) == 0 {
            r = ((i64::from(bound) * i64::from(r)) >> 31) as i32;
        } else {
            let mut u = r;
            loop {
                r = u % bound;
                if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                    break;
                }
                u = self.next(31);
            }
        }
        r
    }
}

/// `Collections.shuffle(list, rnd)` on a random-access list: from the last position down to
/// the second, each element is swapped with one at a random index at or below it.
fn shuffle<T>(list: &mut [T], rnd: &mut JavaRandom) {
    for i in (1..list.len()).rev() {
        let j = rnd.next_int(i as i32 + 1) as usize;
        list.swap(i, j);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:59 TransitiveDependencyStateTest.fakeRoot
static FAKE_ROOT: LazyLock<Root> = LazyLock::new(|| {
    let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    Root::from_path(fs.get_path("/fake"))
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:63 TransitiveDependencyStateTest.singlyAddedPackages_areSorted
#[test]
fn singly_added_packages_are_sorted() {
    let mut rng = JavaRandom::new(0);
    let ordered_packages = vec![
        create_fake_package_metadata(PackageIdentifier::create_in_main_repo_str("package1")),
        create_fake_package_metadata(PackageIdentifier::create_in_main_repo_str("package2")),
        create_fake_package_metadata(PackageIdentifier::create_in_main_repo_str("package3")),
    ];
    let mut working_copy = ordered_packages.clone();
    for _ in 0..3 {
        let mut state = new_transitive_state();
        shuffle(&mut working_copy, &mut rng);
        for pkg in &working_copy {
            state.update_transitive_packages(pkg);
        }
        assert_eq!(
            *state.transitive_packages().unwrap().to_list(),
            wrap_all(&ordered_packages)
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:84 TransitiveDependencyStateTest.configuredTargetPackages_areSorted
#[test]
fn configured_target_packages_are_sorted() {
    let mut rng = JavaRandom::new(0);
    let ordered_keys = get_ordered_configured_target_keys();
    let ordered_package_metadata_list =
        create_fake_package_metadata_list(ordered_keys.len(), &mut rng);
    let ordered_package_metadata_nested_sets =
        as_singleton_nested_sets(&ordered_package_metadata_list);

    let mut shuffled_indices: Vec<usize> = (0..ordered_keys.len()).collect();
    for _ in 0..3 {
        let mut state = new_transitive_state();
        // Adds the entries to `state` in random order.
        shuffle(&mut shuffled_indices, &mut rng);
        for &index in &shuffled_indices {
            state.update_transitive_packages_of_configured_target(
                &ordered_keys[index],
                &ordered_package_metadata_nested_sets[index],
            );
        }
        // The result is always ordered.
        assert_eq!(
            *state.transitive_packages().unwrap().to_list(),
            wrap_all(&ordered_package_metadata_list)
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:115 TransitiveDependencyStateTest.aspectPackages_areSorted
#[test]
fn aspect_packages_are_sorted() {
    let mut rng = JavaRandom::new(0);
    let ordered_keys = get_ordered_aspect_keys();
    let ordered_package_metadata_list =
        create_fake_package_metadata_list(ordered_keys.len(), &mut rng);
    let ordered_packag_metadata_nested_sets =
        as_singleton_nested_sets(&ordered_package_metadata_list);

    let mut shuffled_indices: Vec<usize> = (0..ordered_keys.len()).collect();
    for _ in 0..3 {
        let mut state = new_transitive_state();
        // Adds the entries to `state` in random order.
        shuffle(&mut shuffled_indices, &mut rng);
        for &index in &shuffled_indices {
            state.update_transitive_packages_of_aspect(
                &ordered_keys[index],
                &ordered_packag_metadata_nested_sets[index],
            );
        }
        // The result is always ordered.
        assert_eq!(
            *state.transitive_packages().unwrap().to_list(),
            wrap_all(&ordered_package_metadata_list)
        );
    }
}

/// The expected list: each metadata as the state stores it (see the module comment).
fn wrap_all(packages: &[Arc<PackageMetadata>]) -> Vec<RepoMappingPackageMetadata> {
    packages
        .iter()
        .map(|p| RepoMappingPackageMetadata::new(Arc::clone(p)))
        .collect()
}

/// `new TransitiveDependencyState(true, p -> null)`: the default prerequisite package function
/// of `TransitiveDependencyState::new` returns no package.
// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:145 TransitiveDependencyStateTest.newTransitiveState
fn new_transitive_state() -> TransitiveDependencyState {
    TransitiveDependencyState::new(/* store_transitive_packages= */ true)
}

/// `Package.Metadata.builder()...build()`: the components the builder leaves unset are `null`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:150 TransitiveDependencyStateTest.createFakePackageMetadata
fn create_fake_package_metadata(id: PackageIdentifier) -> Arc<PackageMetadata> {
    let build_filename = RootedPath::to_rooted_path_from_path(
        FAKE_ROOT.clone(),
        &FAKE_ROOT.get_relative(&id.get_package_fragment().get_relative_str("BUILD")),
    );
    Arc::new(PackageMetadata::of(
        id,
        build_filename,
        "workspace".to_owned(),
        repository_mapping::EMPTY.clone(),
        /* associated_module_name= */ None,
        /* associated_module_version= */ None,
        /* config_setting_visibility_policy= */ None,
        PackageSettings::default().succinct_target_not_found_errors,
    ))
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:162 TransitiveDependencyStateTest.createFakePackageMetadataList
fn create_fake_package_metadata_list(
    count: usize,
    rng: &mut JavaRandom,
) -> Vec<Arc<PackageMetadata>> {
    let mut ordered_ids: Vec<PackageIdentifier> = (0..count)
        .map(|i| PackageIdentifier::create_in_main_repo_str(&format!("package{i}")))
        .collect();
    // Scrambles the order so if the result is ordered it's not somehow due to package sorting.
    shuffle(&mut ordered_ids, rng);
    ordered_ids
        .into_iter()
        .map(create_fake_package_metadata)
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:174 TransitiveDependencyStateTest.asSingletonNestedSets
fn as_singleton_nested_sets(
    package_metadata_list: &[Arc<PackageMetadata>],
) -> Vec<NestedSet<RepoMappingPackageMetadata>> {
    package_metadata_list
        .iter()
        .map(|pkg_metadata| {
            NestedSetBuilder::stable_order()
                .add(RepoMappingPackageMetadata::new(Arc::clone(pkg_metadata)))
                .build()
        })
        .collect()
}

/// The two option sets, sorted by checksum. The platforms are `TestConstants.PLATFORM_LABEL`
/// (TestConstants.java:178) and `MockObjcSupport.DARWIN_X86_64` (MockObjcSupport.java:67, with
/// `TestConstants.APPLE_PLATFORM_PACKAGE_ROOT` from TestConstants.java:171).
// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:183 TransitiveDependencyStateTest.createTestOptions
fn create_test_options() -> Vec<Arc<BuildOptions>> {
    let mut options = vec![
        create_test_options_of(&["--platforms=@platforms//host"]),
        create_test_options_of(&[
            "--platforms=@@build_bazel_apple_support+//platforms:darwin_x86_64",
        ]),
    ];
    options.sort_by(|a, b| a.checksum().cmp(b.checksum()));
    options.dedup_by(|a, b| a.checksum() == b.checksum());
    options
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:195 TransitiveDependencyStateTest.createTestOptions
fn create_test_options_of(args: &[&str]) -> Arc<BuildOptions> {
    let fragments: Vec<FragmentOptionsClass> = vec![&PLATFORM_OPTIONS];
    let classes: Vec<_> = fragments.iter().map(|c| c.options_class()).collect();
    let mut options_parser = OptionsParser::builder()
        .options_classes(&classes)
        .build()
        .unwrap_or_else(|e| panic!("{}", e.get_message()));
    options_parser
        .parse(args)
        .unwrap_or_else(|e| panic!("ExceptionInInitializerError: {}", e.get_message()));
    Arc::new(BuildOptions::of(&fragments, &options_parser))
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:202 TransitiveDependencyStateTest.TEST_OPTIONS
static TEST_OPTIONS: LazyLock<Vec<Arc<BuildOptions>>> = LazyLock::new(create_test_options);

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:203 TransitiveDependencyStateTest.FIRST_OPTIONS
fn first_options() -> Arc<BuildOptions> {
    Arc::clone(TEST_OPTIONS.first().unwrap())
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:204 TransitiveDependencyStateTest.SECOND_OPTIONS
fn second_options() -> Arc<BuildOptions> {
    Arc::clone(TEST_OPTIONS.last().unwrap())
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:206 TransitiveDependencyStateTest.getOrderedConfiguredTargetKeys
fn get_ordered_configured_target_keys() -> Vec<ConfiguredTargetKey> {
    let label1 = Label::parse_canonical_unchecked("//label1");
    let label2 = Label::parse_canonical_unchecked("//label2");
    let platform_label = Label::parse_canonical_unchecked("//platforms:a");
    vec![
        ConfiguredTargetKey::builder()
            .set_label(label1.clone())
            .build(),
        ConfiguredTargetKey::builder()
            .set_label(label1.clone())
            .set_configuration_key(Some(BuildConfigurationKey::create(first_options())))
            .build(),
        ConfiguredTargetKey::builder()
            .set_label(label1.clone())
            .set_configuration_key(Some(BuildConfigurationKey::create(second_options())))
            .build(),
        ConfiguredTargetKey::builder()
            .set_label(label1.clone())
            .set_execution_platform_label(Some(platform_label.clone()))
            .build(),
        ConfiguredTargetKey::builder()
            .set_label(label1.clone())
            .set_execution_platform_label(Some(platform_label.clone()))
            .set_configuration_key(Some(BuildConfigurationKey::create(first_options())))
            .build(),
        ConfiguredTargetKey::builder()
            .set_label(label1)
            .set_execution_platform_label(Some(platform_label))
            .set_configuration_key(Some(BuildConfigurationKey::create(second_options())))
            .build(),
        ConfiguredTargetKey::builder().set_label(label2).build(),
    ]
}

/// Java's `AspectClass` lambdas (`() -> "aspectN"`): only the name is defined.
///
/// PORT: the Rust trait also requires `get_definition`, which these tests never reach; it
/// fails loudly if called.
struct LambdaAspectClass(&'static str);

impl NativeAspectClass for LambdaAspectClass {
    fn get_name(&self) -> &str {
        self.0
    }

    fn get_definition(&self, _aspect_parameters: &AspectParameters) -> Arc<AspectDefinition> {
        panic!(
            "UnsupportedOperationException: the test aspect class {} has no definition",
            self.0
        )
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:237 TransitiveDependencyStateTest.ASPECT_CLASS1
fn aspect_class(name: &'static str) -> AspectClass {
    AspectClass::Native(Arc::new(LambdaAspectClass(name)))
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:242 TransitiveDependencyStateTest.getOrderedAspectDescriptors
fn get_ordered_aspect_descriptors() -> Vec<AspectDescriptor> {
    vec![
        AspectDescriptor::of(aspect_class("aspect1"), AspectParameters::empty()),
        AspectDescriptor::of(
            aspect_class("aspect1"),
            AspectParametersBuilder::new()
                .add_attribute("foo", "bar")
                .build(),
        ),
        AspectDescriptor::of(aspect_class("aspect2"), AspectParameters::empty()),
    ]
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TransitiveDependencyStateTest.java:250 TransitiveDependencyStateTest.getOrderedAspectKeys
fn get_ordered_aspect_keys() -> Vec<AspectKey> {
    let descriptors = get_ordered_aspect_descriptors();
    let mut builder = Vec::new();
    let base_descriptor1 = AspectDescriptor::of(aspect_class("aspect3"), AspectParameters::empty());
    let base_descriptor2 = AspectDescriptor::of(aspect_class("aspect4"), AspectParameters::empty());
    for base_configured_target_key in get_ordered_configured_target_keys() {
        for descriptor in &descriptors {
            builder.push(AspectKeyCreator::create_aspect_key_no_base_keys(
                descriptor.clone(),
                base_configured_target_key.clone(),
            ));
        }
        // Constructs some additional keys that differ only in graph structure.
        let base_key1 = AspectKeyCreator::create_aspect_key_no_base_keys(
            base_descriptor1.clone(),
            base_configured_target_key.clone(),
        );
        let base_key2 = AspectKeyCreator::create_aspect_key_no_base_keys(
            base_descriptor2.clone(),
            base_configured_target_key.clone(),
        );
        builder.push(AspectKeyCreator::create_aspect_key(
            descriptors.last().unwrap().clone(),
            vec![base_key1.clone()],
            base_configured_target_key.clone(),
        ));
        builder.push(AspectKeyCreator::create_aspect_key(
            descriptors.last().unwrap().clone(),
            vec![base_key1, base_key2],
            base_configured_target_key,
        ));
    }
    builder
}
