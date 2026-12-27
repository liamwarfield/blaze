//! Port of `packages/Package.java` (with `Package.Metadata`, `Package.Declarations`,
//! `ConfigSettingVisibilityPolicy`, `Package.Builder.PackageSettings` / `PackageLimits`) and
//! `packages/Packageoid.java` (Package is the only packageoid ported; package pieces of lazy
//! macro expansion are not).
//!
//! The builder (Java `Package.Builder` / `AbstractBuilder` / `TargetDefinitionContext`) is
//! [`crate::package::TargetDefinitionContext`]; its `Package.Builder`-specific methods are in
//! this file.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use crate::package::package_overhead_estimator::PackageOverheadEstimator;

use blaze_cmdline::Label;
use blaze_cmdline::PackageIdentifier;
use blaze_cmdline::RepositoryMapping;
use blaze_events::Event;
use blaze_events::EventHandler;
use blaze_events::Postable;
use blaze_starlark::Location;
use blaze_util::compact::SmallArc;
use blaze_vfs::Path;
use blaze_vfs::PathFragment;
use blaze_vfs::Root;
use blaze_vfs::RootedPath;
use indexmap::IndexMap;
use parking_lot::RwLock;

use crate::exceptions::DetailedExitCode;
use crate::exceptions::NoSuchTargetException;
use crate::exceptions::PackageLoadingCode;
use crate::macros::MacroInstance;
use crate::package::Globber;
use crate::package::NameConflictException;
use crate::package::PackageArgs;
use crate::package::TargetDefinitionContext;
use crate::target::EnvironmentGroup;
use crate::target::InputFile;
use crate::target::Rule;
use crate::target::Target;

/// How to enforce `config_setting` visibility (Java `Package.ConfigSettingVisibilityPolicy`).
// Java: com/google/devtools/build/lib/packages/Package.java:113 Package.ConfigSettingVisibilityPolicy
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConfigSettingVisibilityPolicy {
    /// Don't enforce visibility for any config_setting.
    LegacyOff,
    /// Honor explicit visibility settings on config_setting, else use //visibility:public.
    DefaultPublic,
    /// Enforce config_setting visibility exactly the same as all other rules.
    DefaultStandard,
}

/// Package-level metadata known before BUILD evaluation (Java `Package.Metadata` record).
/// Shared by the package and its targets.
// Java: com/google/devtools/build/lib/packages/Package.java:1389 Package.Metadata
#[derive(Debug, Clone)]
pub struct PackageMetadata {
    pub package_identifier: PackageIdentifier,
    pub build_filename: RootedPath,
    pub build_file_label: Label,
    pub source_root: Root,
    pub repository: SmallArc<RepositoryMetadata>,
}

/// The components of [`PackageMetadata`] that the packages of a repository have in common.
///
/// PORT: no Java counterpart (memory): Java's record has them itself, as references to strings
/// that the packages share.
#[derive(Debug, Clone, PartialEq)]
pub struct RepositoryMetadata {
    pub workspace_name: String,
    pub repository_mapping: RepositoryMapping,
    pub associated_module_name: Option<String>,
    pub associated_module_version: Option<String>,
    pub config_setting_visibility_policy: Option<ConfigSettingVisibilityPolicy>,
    pub succinct_target_not_found_errors: bool,
}

impl RepositoryMetadata {
    /// The one that the thread's last package had, if it is equal.
    fn shared(self) -> SmallArc<RepositoryMetadata> {
        thread_local! {
            static LAST: std::cell::RefCell<std::sync::Weak<RepositoryMetadata>> =
                const { std::cell::RefCell::new(std::sync::Weak::new()) };
        }
        LAST.with_borrow_mut(|last| {
            if let Some(last) = last.upgrade()
                && *last == self
            {
                return last.into();
            }
            let new = Arc::new(self);
            *last = Arc::downgrade(&new);
            new.into()
        })
    }
}

impl PartialEq for PackageMetadata {
    // Java: record equality of all components.
    fn eq(&self, other: &PackageMetadata) -> bool {
        self.package_identifier == other.package_identifier
            && self.build_filename == other.build_filename
            && self.build_file_label == other.build_file_label
            && *self.repository == *other.repository
            && self.source_root == other.source_root
    }
}

impl PackageMetadata {
    /// Builds the metadata, computing the build file label and the source root.
    // Java: com/google/devtools/build/lib/packages/Package.java:1440 Package.Metadata.of
    pub fn of(
        package_identifier: PackageIdentifier,
        build_filename: RootedPath,
        workspace_name: String,
        repository_mapping: RepositoryMapping,
        associated_module_name: Option<String>,
        associated_module_version: Option<String>,
        config_setting_visibility_policy: Option<ConfigSettingVisibilityPolicy>,
        succinct_target_not_found_errors: bool,
    ) -> PackageMetadata {
        let build_file_label = match Label::create_in_package(
            &package_identifier,
            build_filename.get_root_relative_path().get_base_name(),
        ) {
            Ok(l) => l,
            // This can't actually happen.
            Err(_) => {
                panic!("AssertionError: Package BUILD file has an illegal name: {build_filename}")
            }
        };
        let source_root =
            PackageMetadata::compute_source_root(&package_identifier, &build_filename);
        PackageMetadata {
            package_identifier,
            build_filename,
            build_file_label,
            source_root,
            repository: RepositoryMetadata {
                workspace_name,
                repository_mapping,
                associated_module_name,
                associated_module_version,
                config_setting_visibility_policy,
                succinct_target_not_found_errors,
            }
            .shared(),
        }
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1495 Package.Metadata.getName
    pub fn get_name(&self) -> &str {
        self.package_identifier
            .get_package_fragment()
            .get_path_string()
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1500 Package.Metadata.getPackageDirectory
    pub fn get_package_directory(&self) -> Path {
        PackageMetadata::get_package_directory_of(&self.build_filename)
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1508 Package.Metadata.getPackageDirectory
    fn get_package_directory_of(build_filename: &RootedPath) -> Path {
        build_filename
            .as_path()
            .get_parent_directory()
            .expect("NullPointerException: BUILD file has no parent directory")
    }

    /// The location of the BUILD file (no line or column).
    // Java: com/google/devtools/build/lib/packages/Package.java:1504 Package.Metadata.getBuildFileLocation
    pub fn get_build_file_location(&self) -> Location {
        Location {
            file: self.build_filename.as_path().get_path_string().to_owned(),
            line: 0,
            column: 0,
        }
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1512 Package.Metadata.computeSourceRoot
    fn compute_source_root(
        package_identifier: &PackageIdentifier,
        build_filename: &RootedPath,
    ) -> Root {
        let build_file_rooted_path = build_filename;
        let build_file_root = build_file_rooted_path.get_root();
        let pkg_id_fragment = package_identifier.get_source_root();
        let pkg_dir_fragment = build_file_rooted_path
            .get_root_relative_path()
            .get_parent_directory();

        let source_root = if Some(pkg_id_fragment) == pkg_dir_fragment.as_ref() {
            // Fast path: BUILD file path and package name are the same, don't create an extra
            // root.
            build_file_root.clone()
        } else {
            // TODO(bazel-team): Can this expr be simplified to just pkgDirFragment?
            let mut current = build_file_rooted_path
                .as_path()
                .as_fragment()
                .get_parent_directory();
            let len = pkg_id_fragment.segment_count();
            let mut i = 0;
            while i < len && current.is_some() {
                current = current.unwrap().get_parent_directory();
                i += 1;
            }
            match current {
                Some(current) if !current.is_empty() => {
                    // Note that current is an absolute path.
                    Root::from_path(build_file_root.get_relative(&current))
                }
                // This is never really expected to work. The below check should fail.
                _ => build_file_root.clone(),
            }
        };

        blaze_util::check_argument!(
            source_root.as_path().is_some()
                && source_root.get_relative(pkg_id_fragment)
                    == PackageMetadata::get_package_directory_of(build_filename),
            "Invalid BUILD file name for package '{}': {} (in source {} with packageDirectory {} and \
             package identifier source root {})",
            package_identifier,
            build_filename,
            source_root,
            PackageMetadata::get_package_directory_of(build_filename),
            package_identifier.get_source_root()
        );

        source_root
    }
}

// PORT: no Java counterpart (performance, baab60e9)
fn default_package_args_arc() -> Arc<PackageArgs> {
    static DEFAULT: std::sync::LazyLock<Arc<PackageArgs>> =
        std::sync::LazyLock::new(|| Arc::new(PackageArgs::default_args()));
    Arc::clone(&DEFAULT)
}

// PORT: no Java counterpart (performance, baab60e9)
fn intern_package_args(args: PackageArgs) -> Arc<PackageArgs> {
    let default_arc = default_package_args_arc();
    if args == *default_arc {
        return default_arc;
    }
    thread_local! {
        static TL_ARGS: std::cell::RefCell<[Option<Arc<PackageArgs>>; 4]> =
            const { std::cell::RefCell::new([None, None, None, None]) };
    }
    if let Some(hit) = TL_ARGS.with(|cell| {
        let ring = cell.borrow();
        for existing in ring.iter().flatten() {
            if **existing == args {
                return Some(Arc::clone(existing));
            }
        }
        None
    }) {
        return hit;
    }
    static INTERNED: std::sync::LazyLock<RwLock<Vec<Arc<PackageArgs>>>> =
        std::sync::LazyLock::new(|| RwLock::new(Vec::new()));
    const MAX_INTERNED: usize = 256;
    let arc = {
        let guard = INTERNED.read();
        guard.iter().find(|e| ***e == args).cloned()
    }
    .unwrap_or_else(|| {
        let arc = Arc::new(args);
        let mut guard = INTERNED.write();
        if let Some(existing) = guard.iter().find(|e| ***e == *arc) {
            return Arc::clone(existing);
        }
        if guard.len() < MAX_INTERNED {
            guard.push(Arc::clone(&arc));
        }
        arc
    });
    TL_ARGS.with(|cell| {
        let mut ring = cell.borrow_mut();
        ring.rotate_right(1);
        ring[0] = Some(Arc::clone(&arc));
    });
    arc
}

/// Mutually exclusive load graph representation on [`PackageDeclarations`].
// PORT: no Java counterpart (performance, c44eaf05, merged by hand with the direct loads on 2026-12-12)
#[derive(Debug, Clone)]
enum PackageLoads {
    Unset,
    /// Interned direct loads paired with their precomputed unique transitive `.bzl` file count
    /// so `count_transitively_loaded_starlark_files()` is `O(1)`.
    Direct(Arc<[Arc<crate::bzl_context::BazelModuleContext>]>, usize),
    Transitive(Arc<[Label]>),
}

// PORT: no Java counterpart (performance, c44eaf05, merged by hand with the direct loads on 2026-12-12)
fn count_transitive_direct_loads(
    direct_loads: &[Arc<crate::bzl_context::BazelModuleContext>],
) -> usize {
    let mut seen: blaze_util::FastHashSet<Label> = blaze_util::FastHashSet::default();
    crate::bzl_context::BazelModuleContext::visit_load_graph_recursively(direct_loads, &mut |m| {
        seen.insert(m.label().clone())
    });
    seen.len()
}

// PORT: no Java counterpart (performance, c44eaf05)
fn intern_transitive_loads(loads: Vec<Label>) -> Arc<[Label]> {
    if loads.is_empty() {
        static EMPTY: std::sync::LazyLock<Arc<[Label]>> =
            std::sync::LazyLock::new(|| Arc::from(Vec::new()));
        return Arc::clone(&EMPTY);
    }
    let hash = blaze_util::fast_hash_one(loads.as_slice());
    static INTERNED: std::sync::LazyLock<RwLock<blaze_util::FastHashMap<u64, Vec<Arc<[Label]>>>>> =
        std::sync::LazyLock::new(|| RwLock::new(blaze_util::FastHashMap::default()));
    const MAX_BUCKETS: usize = 4096;
    {
        let guard = INTERNED.read();
        if let Some(bucket) = guard.get(&hash)
            && let Some(existing) = bucket.iter().find(|e| e.as_ref() == loads.as_slice())
        {
            return Arc::clone(existing);
        }
    }
    let arc: Arc<[Label]> = Arc::from(loads);
    let mut guard = INTERNED.write();
    if guard.len() >= MAX_BUCKETS && !guard.contains_key(&hash) {
        return arc;
    }
    let bucket = guard.entry(hash).or_default();
    if let Some(existing) = bucket.iter().find(|e| e.as_ref() == arc.as_ref()) {
        return Arc::clone(existing);
    }
    bucket.push(Arc::clone(&arc));
    arc
}

// PORT: no Java counterpart (performance, c44eaf05)
#[derive(Default)]
struct ModuleHeapUmbrellas(
    RwLock<
        blaze_util::FastHashMap<
            Vec<starlark::values::FrozenHeapRef>,
            starlark::values::FrozenHeapRef,
        >,
    >,
);

impl blaze_util::build_arena::ArenaSlot for ModuleHeapUmbrellas {
    const RELEASE_ORDER: blaze_util::build_arena::ReleaseOrder =
        blaze_util::build_arena::ReleaseOrder::State;
    const PER_COMMAND: bool = true;
}

/// Collapses a package's module heaps into a single per-command interned umbrella `FrozenHeapRef`,
/// so every configured target and aspect in the package adds 1 reference instead of up to ~100.
// PORT: no Java counterpart (performance, c44eaf05)
fn intern_module_heaps_umbrella(
    mut heaps: Vec<starlark::values::FrozenHeapRef>,
) -> Option<starlark::values::FrozenHeapRef> {
    heaps.sort_by_key(blaze_util::fast_hash_one);
    heaps.dedup();
    if heaps.is_empty() {
        return None;
    }
    if heaps.len() == 1 {
        return heaps.into_iter().next();
    }
    const MAX_UMBRELLAS: usize = 2048;
    let slot = blaze_util::build_arena::slot::<ModuleHeapUmbrellas>();
    if let Some(existing) = slot.0.read().get(&heaps) {
        return Some(existing.clone());
    }
    let umbrella = starlark::values::FrozenHeap::new();
    for h in &heaps {
        umbrella.add_reference(h);
    }
    let umbrella_ref = umbrella.into_ref();
    let mut guard = slot.0.write();
    if let Some(existing) = guard.get(&heaps) {
        return Some(existing.clone());
    }
    if guard.len() < MAX_UMBRELLAS {
        guard.insert(heaps, umbrella_ref.clone());
    }
    Some(umbrella_ref)
}

// PORT: no Java counterpart (performance, c44eaf05, merged by hand with the direct loads on 2026-12-12)
fn intern_direct_loads(
    loads: Vec<Arc<crate::bzl_context::BazelModuleContext>>,
) -> (Arc<[Arc<crate::bzl_context::BazelModuleContext>]>, usize) {
    if loads.is_empty() {
        static EMPTY: std::sync::LazyLock<Arc<[Arc<crate::bzl_context::BazelModuleContext>]>> =
            std::sync::LazyLock::new(|| Arc::from(Vec::new()));
        return (Arc::clone(&EMPTY), 0);
    }
    thread_local! {
        static TL_LOADS: std::cell::RefCell<
            [Option<(Arc<[Arc<crate::bzl_context::BazelModuleContext>]>, usize)>; 8],
        > = const { std::cell::RefCell::new([const { None }; 8]) };
    }
    if let Some(hit) = TL_LOADS.with(|cell| {
        let ring = cell.borrow();
        for (existing, count) in ring.iter().flatten() {
            if existing.len() == loads.len()
                && existing
                    .iter()
                    .zip(loads.iter())
                    .all(|(a, b)| Arc::ptr_eq(a, b))
            {
                return Some((Arc::clone(existing), *count));
            }
        }
        None
    }) {
        return hit;
    }
    static INTERNED: std::sync::LazyLock<
        RwLock<Vec<(Arc<[Arc<crate::bzl_context::BazelModuleContext>]>, usize)>>,
    > = std::sync::LazyLock::new(|| RwLock::new(Vec::new()));
    const MAX_INTERNED: usize = 512;
    let entry = {
        let guard = INTERNED.read();
        guard
            .iter()
            .find(|(existing, _)| {
                existing.len() == loads.len()
                    && existing
                        .iter()
                        .zip(loads.iter())
                        .all(|(a, b)| Arc::ptr_eq(a, b))
            })
            .map(|(e, c)| (Arc::clone(e), *c))
    }
    .unwrap_or_else(|| {
        let count = count_transitive_direct_loads(&loads);
        let arc: Arc<[Arc<crate::bzl_context::BazelModuleContext>]> = Arc::from(loads);
        let mut guard = INTERNED.write();
        if let Some((existing, existing_count)) = guard.iter().find(|(existing, _)| {
            existing.len() == arc.len()
                && existing
                    .iter()
                    .zip(arc.iter())
                    .all(|(a, b)| Arc::ptr_eq(a, b))
        }) {
            return (Arc::clone(existing), *existing_count);
        }
        if guard.len() < MAX_INTERNED {
            guard.push((Arc::clone(&arc), count));
        }
        (arc, count)
    });
    TL_LOADS.with(|cell| {
        let mut ring = cell.borrow_mut();
        ring.rotate_right(1);
        ring[0] = Some((Arc::clone(&entry.0), entry.1));
    });
    entry
}

#[derive(Debug, Clone)]
struct DeclarationsInner {
    package_args: Arc<PackageArgs>,
    make_env: Option<Box<IndexMap<String, String>>>,
    // These two variants are mutually exclusive. Which one is set depends on
    // PackageSettings#precomputeTransitiveLoads. See Package.Builder#setLoads.
    loads: PackageLoads,
    /// PORT: Java `Packageoid.failureDetail`, reachable from targets (see `contains_errors`).
    failure_detail: Option<Box<DetailedExitCode>>,
    /// PORT: Blaze-only (decision D7, amended 2026-11-26). The frozen heaps of the `.bzl` modules
    /// the package's BUILD file loaded (and its prelude). Rule classes, macro classes, attribute
    /// defaults and the other values a package's targets take from those modules live on these
    /// heaps without owning them (a value inside a heap cannot own that heap), so the package
    /// owns them for its targets; analysis references them from its own heaps
    /// ([`PackageDeclarations::get_module_heaps`]). Each module's heap references the heaps of its
    /// own loads, so the direct loads suffice. Java's collector keeps them through the objects.
    /// When the BUILD thread handed model objects cells for values it made (the rule class of a
    /// `testing.analysis_test`), the frozen heap of the BUILD module itself is one of them
    /// (`blaze_starlark::eval::exec_build_module`, added by `PackageFactory`'s BUILD execution).
    /// Every packageoid of the package keeps them: `copy_for_packageoid` copies the field.
    module_heaps: Option<starlark::values::FrozenHeapRef>,
}

impl DeclarationsInner {
    // Java: com/google/devtools/build/lib/packages/Package.java:1630 Package.Declarations.getOrComputeTransitivelyLoadedStarlarkFilesInternal
    fn get_or_compute_transitively_loaded_starlark_files_internal(&self) -> Option<Vec<Label>> {
        match &self.loads {
            PackageLoads::Transitive(transitive_loads) => Some(transitive_loads.to_vec()),
            PackageLoads::Direct(direct_loads, _) => Some(compute_transitive_loads(direct_loads)),
            // Declarations not fully initialized.
            PackageLoads::Unset => None,
        }
    }
}

impl PartialEq for DeclarationsInner {
    // Java: com/google/devtools/build/lib/packages/Package.java:1573 Package.Declarations.equals
    fn eq(&self, other: &DeclarationsInner) -> bool {
        (Arc::ptr_eq(&self.package_args, &other.package_args)
            || *self.package_args == *other.package_args)
            && match (&self.make_env, &other.make_env) {
                (None, None) => true,
                (Some(a), Some(b)) => a == b,
                (Some(a), None) => a.is_empty(),
                (None, Some(b)) => b.is_empty(),
            }
            // Serializers use getOrComputeTransitivelyLoadedStarlarkFiles() and don't distinguish
            // between directLoads and transitiveLoads.
            && self.get_or_compute_transitively_loaded_starlark_files_internal()
                == other.get_or_compute_transitively_loaded_starlark_files_internal()
    }
}

/// The labels of every module reachable through `direct_loads`, each once, in visit order.
// Java: com/google/devtools/build/lib/packages/Package.java:747 Package.AbstractBuilder.computeTransitiveLoads
pub fn compute_transitive_loads(
    direct_loads: &[Arc<crate::bzl_context::BazelModuleContext>],
) -> Vec<Label> {
    let mut loads: indexmap::IndexSet<Label> = indexmap::IndexSet::new();
    crate::bzl_context::BazelModuleContext::visit_load_graph_recursively(direct_loads, &mut |m| {
        loads.insert(m.label().clone())
    });
    loads.into_iter().collect()
}

/// Package-level declarations made during BUILD evaluation: `package()` args, make variables
/// and loads (Java `Package.Declarations`; mutable through its `Builder` subclass until built).
/// Shared by the package and its targets.
// PORT: skipped, serialization for remote analysis caching (not ported, ruling 2026-11-19 (1)): PackageCodecDependencies.getPackageSerializer, PackageCodecDependencies.SimplePackageCodecDependencies.<init>, PackageCodecDependencies.SimplePackageCodecDependencies.getPackageSerializer
// Java: com/google/devtools/build/lib/packages/Package.java:1556 Package.Declarations
#[derive(Debug)]
pub struct PackageDeclarations {
    inner: RwLock<DeclarationsInner>,
    /// Java `this instanceof Declarations.Builder`.
    mutable: AtomicBool,
    /// PORT: Java `Packageoid.containsErrors`, reachable from targets (which cannot point to the
    /// Package) through their shared declarations.
    contains_errors: AtomicBool,
}

impl PackageDeclarations {
    /// A mutable instance (Java `new Declarations.Builder()`).
    // Java: com/google/devtools/build/lib/packages/Package.java:1758 Package.Declarations.Builder.<init>
    pub fn new_builder() -> PackageDeclarations {
        PackageDeclarations {
            inner: RwLock::new(DeclarationsInner {
                package_args: default_package_args_arc(),
                make_env: None,
                loads: PackageLoads::Unset,
                failure_detail: None,
                module_heaps: None,
            }),
            mutable: AtomicBool::new(true),
            contains_errors: AtomicBool::new(false),
        }
    }

    /// The same finished declarations for another packageoid. PORT: Java shares the one
    /// immutable `Declarations` object among a package's pieces and the package assembled from
    /// them, each packageoid keeping its own error status; here the error status lives on the
    /// declarations (see `contains_errors`), so each packageoid gets its own copy.
    pub fn copy_for_packageoid(&self) -> PackageDeclarations {
        self.check_immutable();
        let mut inner = self.inner.read().clone();
        inner.failure_detail = None;
        PackageDeclarations {
            inner: RwLock::new(inner),
            mutable: AtomicBool::new(false),
            contains_errors: AtomicBool::new(false),
        }
    }

    /// Records the heaps of modules the package loaded (see `module_heaps`).
    ///
    /// PORT: Blaze-only (decision D7).
    pub fn add_module_heaps(
        &self,
        heaps: impl IntoIterator<Item = starlark::values::FrozenHeapRef>,
    ) {
        let mut inner = self.inner.write();
        let mut combined: Vec<starlark::values::FrozenHeapRef> = Vec::new();
        if let Some(prev) = inner.module_heaps.take() {
            combined.push(prev);
        }
        for h in heaps {
            if !combined.iter().any(|existing| existing == &h) {
                combined.push(h);
            }
        }
        inner.module_heaps = intern_module_heaps_umbrella(combined);
    }

    /// The heaps of the modules the package loaded (see `module_heaps`).
    ///
    /// PORT: Blaze-only (decision D7).
    pub fn get_module_heaps(&self) -> Vec<starlark::values::FrozenHeapRef> {
        self.inner.read().module_heaps.iter().cloned().collect()
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1608 Package.Declarations.getPackageArgs
    pub fn get_package_args(&self) -> PackageArgs {
        (*self.inner.read().package_args).clone()
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1612 Package.Declarations.getMakeEnvironment
    pub fn get_make_environment(&self) -> IndexMap<String, String> {
        self.inner
            .read()
            .make_env
            .as_deref()
            .cloned()
            .unwrap_or_default()
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1625 Package.Declarations.getOrComputeTransitivelyLoadedStarlarkFiles
    pub fn get_or_compute_transitively_loaded_starlark_files(&self) -> Vec<Label> {
        self.inner
            .read()
            .get_or_compute_transitively_loaded_starlark_files_internal()
            .expect("NullPointerException: Declarations not fully initialized")
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1650 Package.Declarations.countTransitivelyLoadedStarlarkFiles
    pub fn count_transitively_loaded_starlark_files(&self) -> usize {
        match &self.inner.read().loads {
            PackageLoads::Transitive(transitive_loads) => transitive_loads.len(),
            PackageLoads::Direct(_, count) => *count,
            PackageLoads::Unset => {
                panic!("NullPointerException: Declarations not fully initialized")
            }
        }
    }

    /// Java `this instanceof Declarations.Builder`.
    pub(crate) fn is_mutable(&self) -> bool {
        self.mutable.load(Ordering::Acquire)
    }

    /// Panics unless still mutable (Java `checkMutable`).
    // Java: com/google/devtools/build/lib/packages/Package.java:1655 Package.Declarations.checkMutable
    pub fn check_mutable(&self) -> &Self {
        if !self.mutable.load(Ordering::Acquire) {
            panic!(
                "IllegalStateException: Package declarations has been finalized and is immutable."
            );
        }
        self
    }

    /// Panics if still mutable (Java `checkImmutable`).
    // Java: com/google/devtools/build/lib/packages/Package.java:1663 Package.Declarations.checkImmutable
    pub fn check_immutable(&self) -> &Self {
        if self.mutable.load(Ordering::Acquire) {
            panic!("IllegalStateException: Package declarations is in mutable state.");
        }
        self
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1717 Package.Declarations.Builder.setPackageArgs
    pub fn set_package_args(&self, package_args: PackageArgs) -> &Self {
        self.check_mutable();
        self.inner.write().package_args = intern_package_args(package_args);
        self
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1723 Package.Declarations.Builder.mergePackageArgsFrom
    pub fn merge_package_args_from(&self, package_args: &PackageArgs) -> &Self {
        self.check_mutable();
        let mut inner = self.inner.write();
        let merged = inner.package_args.merge_with(package_args);
        inner.package_args = intern_package_args(merged);
        drop(inner);
        self
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1729 Package.Declarations.Builder.setMakeEnvironment
    pub fn set_make_environment(&self, make_env: IndexMap<String, String>) -> &Self {
        self.check_mutable();
        self.inner.write().make_env = if make_env.is_empty() {
            None
        } else {
            Some(Box::new(make_env))
        };
        self
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1734 Package.Declarations.Builder.setDirectLoads
    pub fn set_direct_loads(
        &self,
        direct_loads: Vec<Arc<crate::bzl_context::BazelModuleContext>>,
    ) -> &Self {
        self.check_mutable();
        let (interned, count) = intern_direct_loads(direct_loads);
        self.inner.write().loads = PackageLoads::Direct(interned, count);
        self
    }

    /// Sets the transitive loads, after [`PackageDeclarations::check_loads_not_set`] (Java's
    /// callers always check first).
    // Java: com/google/devtools/build/lib/packages/Package.java:1740 Package.Declarations.Builder.setTransitiveLoads
    pub fn set_transitive_loads(&self, transitive_loads: Vec<Label>) -> &Self {
        self.check_mutable();
        self.check_loads_not_set();
        self.inner.write().loads =
            PackageLoads::Transitive(intern_transitive_loads(transitive_loads));
        self
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1746 Package.Declarations.Builder.checkLoadsNotSet
    pub fn check_loads_not_set(&self) -> &Self {
        let inner = self.inner.read();
        match &inner.loads {
            PackageLoads::Direct(d, _) => {
                // ImmutableList<Module>.toString: each Module's toString, `<module %s>` of its client
                // data. PORT: the client data (the BazelModuleContext AutoValue's toString) is shown
                // by its label only (an invariant failure's text).
                let modules: Vec<String> = d
                    .iter()
                    .map(|m| format!("<module {}>", m.label()))
                    .collect();
                panic!(
                    "IllegalStateException: Direct loads already set: [{}]",
                    modules.join(", ")
                );
            }
            PackageLoads::Transitive(t) => {
                let labels: Vec<String> = t.iter().map(|l| l.to_string()).collect();
                panic!(
                    "IllegalStateException: Transitive loads already set: [{}]",
                    labels.join(", ")
                );
            }
            PackageLoads::Unset => {}
        }
        drop(inner);
        self
    }

    /// Makes the declarations immutable (Java `Declarations.Builder.build()`).
    // Java: com/google/devtools/build/lib/packages/Package.java:1753 Package.Declarations.Builder.build
    pub fn build(&self) {
        self.mutable.store(false, Ordering::Release);
    }

    /// Visits the labels of the .bzl files transitively loaded by the package (Java
    /// `visitLoadGraph`). With precomputed transitive loads each file is passed to `visitor`
    /// once regardless of its return value; otherwise the load graph of the direct loads is
    /// walked, recursing into a file's loads when `visitor` returns true.
    // Java: com/google/devtools/build/lib/packages/Package.java:1665 Package.Declarations.visitLoadGraph
    pub fn visit_load_graph<E>(
        &self,
        visitor: &mut dyn FnMut(&Label) -> Result<bool, E>,
    ) -> Result<(), E> {
        let loads = self.inner.read().loads.clone();
        match loads {
            PackageLoads::Transitive(transitive_loads) => {
                for load in transitive_loads.iter() {
                    visitor(load)?;
                }
                Ok(())
            }
            PackageLoads::Direct(direct_loads, _) => {
                // The visitor's exception ends the visit (Java throws through the recursion).
                let mut error = None;
                crate::bzl_context::BazelModuleContext::visit_load_graph_recursively(
                    &direct_loads,
                    &mut |m| {
                        if error.is_some() {
                            return false;
                        }
                        match visitor(m.label()) {
                            Ok(recurse) => recurse,
                            Err(e) => {
                                error = Some(e);
                                false
                            }
                        }
                    },
                );
                match error {
                    Some(e) => Err(e),
                    None => Ok(()),
                }
            }
            PackageLoads::Unset => {
                panic!("NullPointerException: Declarations not fully initialized")
            }
        }
    }

    /// Java `Packageoid.containsErrors()` (see the field).
    pub fn contains_errors(&self) -> bool {
        self.contains_errors.load(Ordering::Acquire)
    }

    pub(crate) fn set_contains_errors(&self, value: bool) {
        self.contains_errors.store(value, Ordering::Release);
    }

    /// Java `Packageoid.getFailureDetail()`, reachable from targets (see `contains_errors`).
    pub fn get_failure_detail(&self) -> Option<DetailedExitCode> {
        self.inner.read().failure_detail.as_deref().cloned()
    }

    pub(crate) fn set_failure_detail(&self, failure_detail: Option<DetailedExitCode>) {
        self.inner.write().failure_detail = failure_detail.map(Box::new);
    }

    /// True if the loads have been set (Java `directLoads != null || transitiveLoads != null`).
    pub(crate) fn loads_set(&self) -> bool {
        !matches!(self.inner.read().loads, PackageLoads::Unset)
    }
}

// PORT: skipped, declarations are compared (PartialEq below), never hashed (no `Hash` impl): Package.Declarations.hashCode
impl PartialEq for PackageDeclarations {
    // Java: com/google/devtools/build/lib/packages/Package.java:1573 Package.Declarations.equals
    fn eq(&self, other: &PackageDeclarations) -> bool {
        *self.inner.read() == *other.inner.read()
    }
}

/// Java `Package.Builder.PackageSettings` (an interface with defaults).
// Java: com/google/devtools/build/lib/packages/Package.java:1039 Package.Builder.PackageSettings
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PackageSettings {
    // Java: com/google/devtools/build/lib/packages/Package.java:1048 Package.Builder.PackageSettings.succinctTargetNotFoundErrors
    pub succinct_target_not_found_errors: bool,
    // Java: com/google/devtools/build/lib/packages/Package.java:1065 Package.Builder.PackageSettings.precomputeTransitiveLoads
    pub precompute_transitive_loads: bool,
}

/// Java `Package.Builder.PackageLimits`.
// Java: com/google/devtools/build/lib/packages/Package.java:1073 Package.Builder.PackageLimits
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackageLimits {
    // Java: com/google/devtools/build/lib/packages/Package.java:1096 Package.Builder.PackageLimits.maxStarlarkComputationStepsPerPackage
    pub max_starlark_computation_steps_per_package: i64,
}

impl Default for PackageLimits {
    // Java: com/google/devtools/build/lib/packages/Package.java:1079 Package.Builder.PackageLimits.DEFAULTS
    fn default() -> Self {
        PackageLimits {
            max_starlark_computation_steps_per_package: i64::MAX,
        }
    }
}

// PORT: no Java counterpart (performance, baab60e9)
#[derive(Debug)]
struct PackageExtras {
    failure_detail: Option<DetailedExitCode>,
    /// By macro id (Java `ImmutableSortedMap`).
    macros: BTreeMap<String, Arc<MacroInstance>>,
    macro_namespace_violating_targets: IndexMap<String, String>,
    targets_to_declaring_macro: Option<IndexMap<String, Arc<MacroInstance>>>,
    targets_to_declaring_package: Option<IndexMap<String, PackageIdentifier>>,
    /// The events recorded while building the package, replayed by PACKAGE (Java: the
    /// builder's `localEventHandler`, which PackageFunction keeps with the value).
    events: Vec<Event>,
    posts: Vec<Arc<dyn Postable>>,
}

// PORT: no Java counterpart (performance, baab60e9)
fn empty_macros() -> &'static BTreeMap<String, Arc<MacroInstance>> {
    static EMPTY: std::sync::LazyLock<BTreeMap<String, Arc<MacroInstance>>> =
        std::sync::LazyLock::new(BTreeMap::new);
    &EMPTY
}

// PORT: no Java counterpart (performance, baab60e9)
fn empty_macro_violations() -> &'static IndexMap<String, String> {
    static EMPTY: std::sync::LazyLock<IndexMap<String, String>> =
        std::sync::LazyLock::new(IndexMap::new);
    &EMPTY
}

// PORT: no Java counterpart (performance, baab60e9)
fn empty_declaring_macro_map() -> &'static IndexMap<String, Arc<MacroInstance>> {
    static EMPTY: std::sync::LazyLock<IndexMap<String, Arc<MacroInstance>>> =
        std::sync::LazyLock::new(IndexMap::new);
    &EMPTY
}

/// Compact sorted target table (Java `ImmutableSortedMap<String, Target>`).
///
/// Each [`Target`] already owns its name via [`Target::get_name`], so storing a name-sorted
/// `Box<[Target]>` avoids both `BTreeMap` node overhead and duplicate `String` keys per package.
// Java: com/google/devtools/build/lib/packages/Package.java:96 Package.targets
#[derive(Clone, Default)]
pub struct SortedTargetMap(Box<[Target]>);

impl SortedTargetMap {
    pub fn from_targets(mut targets: Vec<Target>) -> Self {
        targets.sort_by(|a, b| a.get_name().cmp(b.get_name()));
        SortedTargetMap(targets.into_boxed_slice())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&Target> {
        self.0
            .binary_search_by(|t| t.get_name().cmp(name))
            .ok()
            .map(|i| &self.0[i])
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.0.binary_search_by(|t| t.get_name().cmp(name)).is_ok()
    }

    pub fn values(&self) -> std::slice::Iter<'_, Target> {
        self.0.iter()
    }

    pub fn keys(&self) -> impl ExactSizeIterator<Item = &str> + DoubleEndedIterator + '_ {
        self.0.iter().map(Target::get_name)
    }

    pub fn iter(
        &self,
    ) -> impl ExactSizeIterator<Item = (&str, &Target)> + DoubleEndedIterator + '_ {
        self.0.iter().map(|t| (t.get_name(), t))
    }
}

impl fmt::Debug for SortedTargetMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<'a> IntoIterator for &'a SortedTargetMap {
    type Item = (&'a str, &'a Target);
    type IntoIter =
        std::iter::Map<std::slice::Iter<'a, Target>, fn(&'a Target) -> (&'a str, &'a Target)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|t| (t.get_name(), t))
    }
}

/// A loaded package: its targets and symbolic macros (Java `Package`). Immutable; Skyframe
/// shares it as `Arc<Package>`.
// Java: com/google/devtools/build/lib/packages/Package.java:96 Package
#[derive(Debug)]
pub struct Package {
    // Java: Packageoid fields.
    metadata: Arc<PackageMetadata>,
    declarations: Arc<PackageDeclarations>,
    contains_errors: bool,
    /// True when `targets_to_declaring_macro` was `Some(...)` (even if empty). Kept as a bit so
    /// the common macro-free, error-free, event-free package does not allocate `PackageExtras`.
    has_declaring_macro_map: bool,
    computation_steps: i64,
    /// Java `ImmutableSortedMap<String, Target>`.
    // Java orders by String.compareTo (UTF-16 units). Target names are internal strings (chars
    // <= U+00FF), for which `str` order (UTF-8 bytes) is the same order.
    targets: SortedTargetMap,
    // Java: Package fields.
    build_file: Arc<InputFile>,
    extras: Option<Box<PackageExtras>>,
    /// Java `packageOverhead` (Packageoid.java:74): `PACKAGE_OVERHEAD_UNSET` (-1) until the
    /// builder's `finishBuild` (`TargetDefinitionContext::finish_build`) writes the estimate.
    /// PORT: atomic, not a plain field: the estimator takes the finished packageoid, which the
    /// port shares as an `Arc` before `finishBuild` writes the value.
    package_overhead: std::sync::atomic::AtomicI64,
}

impl Package {
    // Java: com/google/devtools/build/lib/packages/Packageoid.java:90 Packageoid.getMetadata
    pub fn get_metadata(&self) -> &Arc<PackageMetadata> {
        &self.metadata
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java:98 Packageoid.getPackageIdentifier
    pub fn get_package_identifier(&self) -> &PackageIdentifier {
        &self.metadata.package_identifier
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java:106 Packageoid.getDeclarations
    pub fn get_declarations(&self) -> &Arc<PackageDeclarations> {
        &self.declarations
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java:117 Packageoid.getBuildFileLabel
    pub fn get_build_file_label(&self) -> &Label {
        &self.metadata.build_file_label
    }

    /// All targets by name, sorted.
    // Java: com/google/devtools/build/lib/packages/Packageoid.java:132 Packageoid.getTargets
    pub fn get_targets(&self) -> &SortedTargetMap {
        &self.targets
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java:143 Packageoid.containsErrors
    pub fn contains_errors(&self) -> bool {
        self.contains_errors
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java:168 Packageoid.getFailureDetail
    pub fn get_failure_detail(&self) -> Option<&DetailedExitCode> {
        self.extras
            .as_deref()
            .and_then(|e| e.failure_detail.as_ref())
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java:176 Packageoid.getComputationSteps
    pub fn get_computation_steps(&self) -> i64 {
        self.computation_steps
    }

    /// Returns package overhead as configured by the configured `PackageOverheadEstimator`.
    // Java: com/google/devtools/build/lib/packages/Packageoid.java:181 Packageoid.getPackageOverhead
    pub fn get_package_overhead(&self) -> Option<i64> {
        let overhead = self
            .package_overhead
            .load(std::sync::atomic::Ordering::SeqCst);
        if overhead == crate::package::packageoid::PACKAGE_OVERHEAD_UNSET {
            None
        } else {
            Some(overhead)
        }
    }

    /// Sets `packageOverhead` (TargetDefinitionContext.java:894).
    pub(crate) fn set_package_overhead(&self, overhead: i64) {
        self.package_overhead
            .store(overhead, std::sync::atomic::Ordering::SeqCst);
    }

    /// The events reported while building this package, in order.
    pub fn get_events(&self) -> &[Event] {
        self.extras.as_deref().map_or(&[], |e| e.events.as_slice())
    }

    pub fn get_posts(&self) -> &[Arc<dyn Postable>] {
        self.extras.as_deref().map_or(&[], |e| e.posts.as_slice())
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:205 Package.getName
    pub fn get_name(&self) -> &str {
        self.metadata.get_name()
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:210 Package.getNameFragment
    pub fn get_name_fragment(&self) -> &PathFragment {
        self.metadata.package_identifier.get_package_fragment()
    }

    /// The BUILD file's path.
    // Java: com/google/devtools/build/lib/packages/Package.java:218 Package.getFilename
    pub fn get_filename(&self) -> &RootedPath {
        &self.metadata.build_filename
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:223 Package.getPackageDirectory
    pub fn get_package_directory(&self) -> Path {
        self.metadata.get_package_directory()
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:232 Package.getConfigSettingVisibilityPolicy
    pub fn get_config_setting_visibility_policy(&self) -> Option<ConfigSettingVisibilityPolicy> {
        self.metadata.repository.config_setting_visibility_policy
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:237 Package.getWorkspaceName
    pub fn get_workspace_name(&self) -> &str {
        &self.metadata.repository.workspace_name
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:242 Package.getBuildFile
    pub fn get_build_file(&self) -> &Arc<InputFile> {
        &self.build_file
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:247 Package.getPackageArgs
    pub fn get_package_args(&self) -> PackageArgs {
        self.declarations.get_package_args()
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:252 Package.getMakeEnvironment
    pub fn get_make_environment(&self) -> IndexMap<String, String> {
        self.declarations.get_make_environment()
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:262 Package.getSourceRoot
    pub fn get_source_root(&self) -> &Root {
        &self.metadata.source_root
    }

    /// The rules of this package, in name order (Java `getTargets(Rule.class)`).
    // Java: com/google/devtools/build/lib/packages/Package.java:278 Package.getTargets
    pub fn get_rules(&self) -> impl Iterator<Item = &Arc<Rule>> {
        self.targets.values().filter_map(Target::as_rule)
    }

    /// The rule named `target_name`, or `None` if there is none (or it is not a rule).
    // Java: com/google/devtools/build/lib/packages/Package.java:286 Package.getRule
    pub fn get_rule(&self, target_name: &str) -> Option<&Arc<Rule>> {
        self.targets.get(target_name).and_then(Target::as_rule)
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:295 Package.getMacroNamespaceViolatingTargets
    pub fn get_macro_namespace_violating_targets(&self) -> &IndexMap<String, String> {
        match &self.extras {
            Some(e) => &e.macro_namespace_violating_targets,
            None => empty_macro_violations(),
        }
    }

    /// Fails if `target` violates the naming rules of its declaring macro.
    // Java: com/google/devtools/build/lib/packages/Package.java:318 Package.checkMacroNamespaceCompliance
    pub fn check_macro_namespace_compliance(
        &self,
        target: &Target,
    ) -> Result<(), NameConflictException> {
        blaze_util::check_argument!(
            target.get_package_metadata().package_identifier == self.metadata.package_identifier,
            "Target must belong to this package"
        );
        if let Some(macro_namespace_violated) = self
            .get_macro_namespace_violating_targets()
            .get(target.get_name())
        {
            return Err(NameConflictException {
                message: format!(
                    "Target {} declared in symbolic macro '{}' violates macro naming rules and \
                     cannot be built. {}",
                    target.get_label(),
                    macro_namespace_violated,
                    crate::package::MACRO_NAMING_RULES
                ),
                target: Some(target.clone()),
                macro_: None,
                is_macro_namespace_violation: true,
            });
        }
        Ok(())
    }

    /// The target named `target_name`, or Java's "no such target" error (with suggestions).
    // Java: com/google/devtools/build/lib/packages/Package.java:335 Package.getTarget
    pub fn get_target(&self, target_name: &str) -> Result<&Target, NoSuchTargetException> {
        if let Some(target) = self.targets.get(target_name) {
            return Ok(target);
        }

        let label = match Label::create_in_package(&self.metadata.package_identifier, target_name) {
            Ok(label) => label,
            Err(e) => panic!("IllegalArgumentException: {target_name}: {e}"),
        };

        if self.metadata.repository.succinct_target_not_found_errors {
            Err(NoSuchTargetException::with_label(
                label,
                &format!(
                    "target '{}' not declared in package '{}'",
                    target_name,
                    self.get_name()
                ),
            ))
        } else {
            let other_targets: Vec<&str> = self.targets.keys().collect();
            let alternate_target_suggestion = Package::get_alternate_target_suggestion(
                &self.metadata,
                target_name,
                &other_targets,
            );
            Err(NoSuchTargetException::with_label(
                label,
                &format!(
                    "target '{}' not declared in package '{}' defined by {}{}",
                    target_name,
                    self.get_name(),
                    self.metadata.build_filename.as_path().get_path_string(),
                    alternate_target_suggestion
                ),
            ))
        }
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:365 Package.getAlternateTargetSuggestion
    pub fn get_alternate_target_suggestion(
        metadata: &PackageMetadata,
        target_name: &str,
        other_targets: &[&str],
    ) -> String {
        // If there's a file on the disk that's not mentioned in the BUILD file,
        // produce a more informative error.  NOTE! this code path is only executed
        // on failure, which is (relatively) very rare.  In the common case no
        // stat(2) is executed.
        if !PathFragment::is_normalized(target_name) || target_name == "*" {
            // Don't check for file existence if the target name is not normalized
            // because the error message would be confusing and wrong. If the
            // targetName is "foo/bar/.", and there is a directory "foo/bar", it
            // doesn't mean that "//pkg:foo/bar/." is a valid label.
            // Also don't check if the target name is a single * character since
            // it's invalid on Windows.
            return String::new();
        }
        let filename = metadata
            .get_package_directory()
            .get_relative_str(target_name);
        if filename.is_directory() {
            format!(
                "; however, a source directory of this name exists.  (Perhaps add \
                 'exports_files([\"{}\"])' to {}, or define a filegroup?)",
                target_name,
                Package::get_repo_relative_build_file_path_string(metadata)
            )
        } else if filename.exists() {
            format!(
                "; however, a source file of this name exists.  (Perhaps add \
                 'exports_files([\"{}\"])' to {}?)",
                target_name,
                Package::get_repo_relative_build_file_path_string(metadata)
            )
        } else {
            crate::package::target_suggester::suggest_targets(target_name, other_targets)
        }
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:400 Package.getRepoRelativeBuildFilePathString
    fn get_repo_relative_build_file_path_string(metadata: &PackageMetadata) -> String {
        metadata
            .package_identifier
            .get_package_fragment()
            .get_relative_str(metadata.build_filename.as_path().get_base_name())
            .get_path_string()
            .to_owned()
    }

    /// Symbolic macro instances by id.
    // Java: com/google/devtools/build/lib/packages/Package.java:415 Package.getMacrosById
    pub fn get_macros_by_id(&self) -> &BTreeMap<String, Arc<MacroInstance>> {
        match &self.extras {
            Some(e) => &e.macros,
            None => empty_macros(),
        }
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:429 Package.getDeclaringMacroForTarget
    pub fn get_declaring_macro_for_target(&self, target: &str) -> Option<&Arc<MacroInstance>> {
        let targets_to_declaring_macro = self.get_targets_to_declaring_macro();
        blaze_util::check_state!(
            targets_to_declaring_macro.is_some(),
            "Cannot retrieve MacroInstance information from deserialized packages"
        );
        blaze_util::check_argument!(
            self.targets.contains_key(target),
            "unknown target '{}'",
            target
        );
        targets_to_declaring_macro.unwrap().get(target)
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:448 Package.getDeclaringPackageForTargetIfInMacro
    pub fn get_declaring_package_for_target_if_in_macro(
        &self,
        target: &str,
    ) -> Option<PackageIdentifier> {
        blaze_util::check_argument!(
            self.targets.contains_key(target),
            "unknown target '{}'",
            target
        );
        // Exactly one of targetsToDeclaringMacro and targetsToDeclaringPackage is non-null,
        // depending on whether this package was produced by deserialization.
        if let Some(targets_to_declaring_macro) = self.get_targets_to_declaring_macro() {
            targets_to_declaring_macro
                .get(target)
                .map(|m| m.get_definition_package().clone())
        } else {
            self.get_targets_to_declaring_package()
                .expect("NullPointerException: targetsToDeclaringPackage")
                .get(target)
                .cloned()
        }
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:471 Package.getShortDescription
    pub fn get_short_description(&self) -> String {
        format!(
            "package {}",
            self.metadata.package_identifier.get_canonical_form()
        )
    }

    /// Prints a human-readable dump of the package (tests).
    // Java: com/google/devtools/build/lib/packages/Package.java:479 Package.dump
    pub fn dump(&self, out: &mut dyn std::io::Write) -> std::io::Result<()> {
        // A `PrintStream` with the server's default charset (ISO-8859-1): one byte per char of
        // the internal strings.
        let mut text = String::new();
        self.dump_text(&mut text).expect("writing to a String");
        out.write_all(&blaze_util::string_encoding::latin1_encode_lossy(&text))
    }

    fn dump_text(&self, out: &mut String) -> std::fmt::Result {
        use std::fmt::Write as _;

        use crate::attribute::AggregatingAttributeMapper;
        use crate::target::RuleOrMacroInstance;
        writeln!(
            out,
            "  Package {} ({})",
            self.get_name(),
            self.metadata.build_filename.as_path().get_path_string()
        )?;

        // Rules:
        writeln!(out, "    Rules")?;
        for rule in self.get_rules() {
            writeln!(
                out,
                "      {} {}",
                crate::target::TargetData::get_target_kind(&**rule),
                rule.get_label()
            )?;
            for attr in rule.get_attributes() {
                for possible_value in AggregatingAttributeMapper::of(&**rule)
                    .visit_attribute(attr.get_name(), attr.get_type())
                {
                    // PORT: Java prints the value's toString; values print with Debug here.
                    writeln!(out, "        {} = {:?}", attr.get_name(), possible_value)?;
                }
            }
        }

        // Files:
        writeln!(out, "    Files")?;
        for target in self.targets.values() {
            match target {
                Target::InputFile(file) => {
                    writeln!(
                        out,
                        "      {} {}",
                        target.get_target_kind(),
                        file.get_label()
                    )?;
                }
                Target::OutputFile(file) => {
                    writeln!(
                        out,
                        "      {} {} (generated by {})",
                        target.get_target_kind(),
                        file.get_label(),
                        file.get_generating_rule().get_label()
                    )?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// An error event with a package loading code (Java `Package.error`).
    // Java: com/google/devtools/build/lib/packages/Package.java:511 Package.error
    pub fn error(location: Option<&Location>, message: &str, code: PackageLoadingCode) -> Event {
        Package::error_with_detailed_exit_code(
            location,
            message,
            DetailedExitCode::package_loading(message, code),
        )
    }

    /// Like [`Package::error`] with a custom detailed exit code.
    // Java: com/google/devtools/build/lib/packages/Package.java:523 Package.errorWithDetailedExitCode
    pub fn error_with_detailed_exit_code(
        location: Option<&Location>,
        message: &str,
        detailed_exit_code: DetailedExitCode,
    ) -> Event {
        let error = Event::error_at(location.map(to_event_location), message);
        error.with_property(Some(detailed_exit_code))
    }

    /// Reports "package contains errors: ..." if the package is in error.
    // Java: com/google/devtools/build/lib/packages/Package.java:533 Package.maybeAddPackageContainsErrorsEventToHandler
    pub fn maybe_add_package_contains_errors_event_to_handler(
        pkg: &Package,
        event_handler: &dyn blaze_events::EventHandler,
    ) {
        if pkg.contains_errors() {
            event_handler.handle(&Event::error(format!(
                "package contains errors: {}{}",
                pkg.get_name_fragment(),
                match pkg.get_failure_detail() {
                    Some(d) => format!(": {}", d.message),
                    None => String::new(),
                }
            )));
        }
    }

    /// The failure detail attributed to `target` (Java `contextualizeFailureDetailForTarget`).
    // Java: com/google/devtools/build/lib/packages/Package.java:553 Package.contextualizeFailureDetailForTarget
    pub fn contextualize_failure_detail_for_target(
        failure_detail: Option<&DetailedExitCode>,
        target: &Target,
    ) -> DetailedExitCode {
        let prefix = format!(
            "Target '{}' contains an error and its package is in error",
            target.get_label()
        );
        match failure_detail {
            None => DetailedExitCode::package_loading(prefix, PackageLoadingCode::TargetMissing),
            Some(d) => DetailedExitCode {
                message: format!("{}: {}", prefix, d.message),
                code: d.code.clone(),
            },
        }
    }

    /// Creates a builder for a package (Java `Package.newPackageBuilder`). The returned
    /// [`TargetDefinitionContext`] is the BUILD thread's payload.
    // PORT: cpuBoundSemaphore and the symbol generator are dropped
    // (single build per process; memory accounting).
    // Java: com/google/devtools/build/lib/packages/Package.java:570 Package.newPackageBuilder
    pub fn new_package_builder(
        package_settings: PackageSettings,
        id: PackageIdentifier,
        filename: RootedPath,
        workspace_name: String,
        associated_module_name: Option<String>,
        associated_module_version: Option<String>,
        no_implicit_file_export: bool,
        simplify_unconditional_selects_in_rule_attrs: bool,
        repository_mapping: RepositoryMapping,
        main_repository_mapping: RepositoryMapping,
        package_overhead_estimator: Arc<dyn PackageOverheadEstimator>,
        generator_map: Option<IndexMap<Location, String>>,
        config_setting_visibility_policy: Option<ConfigSettingVisibilityPolicy>,
        globber: Option<Arc<dyn Globber>>,
        enable_name_conflict_checking: bool,
        track_full_macro_information: bool,
        package_limits: PackageLimits,
    ) -> TargetDefinitionContext {
        let metadata = PackageMetadata::of(
            id,
            filename,
            workspace_name,
            repository_mapping,
            associated_module_name,
            associated_module_version,
            config_setting_visibility_policy,
            package_settings.succinct_target_not_found_errors,
        );
        TargetDefinitionContext::new_package_builder_internal(
            Arc::new(metadata),
            Arc::new(PackageDeclarations::new_builder()),
            package_settings,
            no_implicit_file_export,
            simplify_unconditional_selects_in_rule_attrs,
            main_repository_mapping,
            package_overhead_estimator,
            generator_map,
            globber,
            enable_name_conflict_checking,
            track_full_macro_information,
            package_limits,
        )
    }

    /// Assembles a package from a finished builder (used by `finish_build`).
    pub(crate) fn from_parts(
        metadata: Arc<PackageMetadata>,
        declarations: Arc<PackageDeclarations>,
        contains_errors: bool,
        failure_detail: Option<DetailedExitCode>,
        computation_steps: i64,
        targets: SortedTargetMap,
        build_file: Arc<InputFile>,
        macros: BTreeMap<String, Arc<MacroInstance>>,
        macro_namespace_violating_targets: IndexMap<String, String>,
        targets_to_declaring_macro: Option<IndexMap<String, Arc<MacroInstance>>>,
        targets_to_declaring_package: Option<IndexMap<String, PackageIdentifier>>,
        events: Vec<Event>,
        posts: Vec<Arc<dyn Postable>>,
    ) -> Package {
        let has_declaring_macro_map = targets_to_declaring_macro.is_some();
        let needs_extras = failure_detail.is_some()
            || !macros.is_empty()
            || !macro_namespace_violating_targets.is_empty()
            || targets_to_declaring_macro
                .as_ref()
                .is_some_and(|m| !m.is_empty())
            || targets_to_declaring_package.is_some()
            || !events.is_empty()
            || !posts.is_empty();
        let extras = if needs_extras {
            Some(Box::new(PackageExtras {
                failure_detail,
                macros,
                macro_namespace_violating_targets,
                targets_to_declaring_macro,
                targets_to_declaring_package,
                events,
                posts,
            }))
        } else {
            None
        };
        Package {
            metadata,
            declarations,
            contains_errors,
            has_declaring_macro_map,
            computation_steps,
            targets,
            build_file,
            extras,
            package_overhead: std::sync::atomic::AtomicI64::new(
                crate::package::packageoid::PACKAGE_OVERHEAD_UNSET,
            ),
        }
    }

    pub fn get_targets_to_declaring_macro(&self) -> Option<&IndexMap<String, Arc<MacroInstance>>> {
        if let Some(extras) = &self.extras {
            extras.targets_to_declaring_macro.as_ref()
        } else if self.has_declaring_macro_map {
            Some(empty_declaring_macro_map())
        } else {
            None
        }
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:306 Package.getTargetsToDeclaringPackage
    pub fn get_targets_to_declaring_package(&self) -> Option<&IndexMap<String, PackageIdentifier>> {
        self.extras
            .as_deref()
            .and_then(|e| e.targets_to_declaring_package.as_ref())
    }
}

/// Reports labels that appear more than once (Java `AbstractBuilder.hasDuplicateLabels`).
// Java: com/google/devtools/build/lib/packages/Package.java:850 Package.AbstractBuilder.hasDuplicateLabels
fn has_duplicate_labels(
    labels: &[Label],
    owner: &str,
    attr_name: &str,
    location: &Location,
    event_handler: &dyn blaze_events::EventHandler,
) -> bool {
    // Java: com/google/devtools/build/lib/collect/CollectionUtils.java:37 CollectionUtils.duplicatedElementsOf
    // PORT: java-hash-order. Java collects the duplicates in a HashSet; they are reported here in
    // order of second occurrence.
    let mut seen = std::collections::HashSet::new();
    let mut dupes: indexmap::IndexSet<&Label> = indexmap::IndexSet::new();
    if labels.len() >= 2 {
        for label in labels {
            if !seen.insert(label) {
                dupes.insert(label);
            }
        }
    }
    for dupe in &dupes {
        event_handler.handle(&Package::error(
            Some(location),
            &format!("label '{dupe}' is duplicated in the '{attr_name}' list of '{owner}'"),
            PackageLoadingCode::DuplicateLabel,
        ));
    }
    !dupes.is_empty()
}

impl fmt::Display for Package {
    // Java: com/google/devtools/build/lib/packages/Package.java:463 Package.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Java prints the Iterables.filter view: "[rule1, rule2]".
        write!(f, "Package({})=[", self.get_name())?;
        for (i, rule) in self.get_rules().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{rule}")?;
        }
        f.write_str("]")
    }
}

/// A Starlark location as the plain-data location events carry.
pub(crate) fn to_event_location(location: &Location) -> blaze_events::Location {
    blaze_events::Location::new(
        location.file.clone(),
        location.line as i32,
        location.column as i32,
    )
}

// Java `Package.AbstractBuilder` and `Package.Builder` methods of the package builder.
impl TargetDefinitionContext {
    /// Java `AbstractBuilder.fromOrFailAllowBuildOnly(thread, what)`: the builder, failing
    /// inside macros.
    // Java: com/google/devtools/build/lib/packages/Package.java:696 Package.AbstractBuilder.fromOrFailAllowBuildOnly
    pub fn from_or_fail_allow_build_only<'a>(
        eval: &starlark::eval::Evaluator<'_, 'a, '_>,
        what: &str,
    ) -> Result<std::cell::RefMut<'a, TargetDefinitionContext>, blaze_cmdline::EvalException> {
        Self::from_or_fail_allow_build_only_participle(eval, what, "used")
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:680 Package.AbstractBuilder.fromOrFailAllowBuildOnly
    pub fn from_or_fail_allow_build_only_participle<'a>(
        eval: &starlark::eval::Evaluator<'_, 'a, '_>,
        what: &str,
        participle: &str,
    ) -> Result<std::cell::RefMut<'a, TargetDefinitionContext>, blaze_cmdline::EvalException> {
        // Java `Package.AbstractBuilder.fromOrNull`: a `PackagePiece.ForMacro.Builder` is not an
        // AbstractBuilder.
        if let Some(builder) = TargetDefinitionContext::from_or_null(eval)
            && !matches!(
                builder.piece,
                Some(crate::package::PieceBuilderKind::ForMacro { .. })
            )
            && builder.recorder.get_current_macro_frame().is_none()
        {
            return Ok(builder);
        }
        // `thread.getSemantics()`: every Java StarlarkThread has semantics, and every Starlark
        // evaluation Blaze runs carries them in its ThreadContext.
        let symbolic_macros_enabled = blaze_starlark::ThreadContext::get(eval)
            .expect("a Starlark evaluation without a ThreadContext")
            .semantics
            .experimental_enable_first_class_macros;
        Err(TargetDefinitionContext::new_from_or_fail_exception(
            what,
            participle,
            symbolic_macros_enabled,
            &[crate::package::FromOrFailMode::NoMacros],
        ))
    }

    /// Records the loaded modules: their contexts as the direct loads, or (with
    /// `PackageSettings.precomputeTransitiveLoads`) the labels of everything they load
    /// transitively; and the transitive digest, a fingerprint over the direct loads' own
    /// transitive digests.
    // Java: com/google/devtools/build/lib/packages/Package.java:714 Package.AbstractBuilder.setLoads
    // Java: com/google/devtools/build/lib/packages/Package.java:1166 Package.Builder.setLoads
    pub fn set_loads_from_modules(
        &mut self,
        direct_loads: Vec<Arc<crate::bzl_context::BazelModuleContext>>,
    ) {
        let declarations_builder = self.declarations.check_mutable().check_loads_not_set();
        let mut fp = blaze_util::Fingerprint::new();
        for module in &direct_loads {
            fp.add_bytes(&module.bzl_transitive_digest);
        }
        if self.precompute_transitive_loads {
            declarations_builder.set_transitive_loads(compute_transitive_loads(&direct_loads));
        } else {
            declarations_builder.set_direct_loads(direct_loads);
        }
        self.transitive_bzl_digest = fp.digest_and_reset();
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:736 Package.AbstractBuilder.getTransitiveBzlDigest
    pub fn get_transitive_bzl_digest(&self) -> &[u8] {
        blaze_util::check_state!(!self.transitive_bzl_digest.is_empty());
        &self.transitive_bzl_digest
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:753 Package.AbstractBuilder.mergePackageArgsFrom
    // Java: com/google/devtools/build/lib/packages/Package.java:748 Package.AbstractBuilder.mergePackageArgsFrom
    pub fn merge_package_args_from(&mut self, package_args: &PackageArgs) {
        self.declarations
            .check_mutable()
            .merge_package_args_from(package_args);
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:761 Package.AbstractBuilder.setMakeVariable
    pub fn set_make_variable(&mut self, name: &str, value: &str) {
        self.make_env.insert(name.to_owned(), value.to_owned());
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:766 Package.AbstractBuilder.isPackageFunctionUsed
    pub fn is_package_function_used(&self) -> bool {
        self.package_function_used
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:770 Package.AbstractBuilder.setPackageFunctionUsed
    pub fn set_package_function_used(&mut self) {
        self.package_function_used = true;
    }

    /// Creates an environment group target, reporting errors.
    // Java: com/google/devtools/build/lib/packages/Package.java:779 Package.AbstractBuilder.addEnvironmentGroup
    pub fn add_environment_group(
        &mut self,
        name: &str,
        environments: Vec<Label>,
        defaults: Vec<Label>,
        location: Location,
    ) -> Result<(), crate::package::PackageBuilderError> {
        blaze_util::check_state!(self.current_macro().is_none());
        let event_handler = &*self.local_event_handler;

        let has_dupes_envs = has_duplicate_labels(
            &environments,
            name,
            "environments",
            &location,
            event_handler,
        );
        if has_dupes_envs
            || has_duplicate_labels(&defaults, name, "defaults", &location, event_handler)
        {
            self.set_contains_errors();
            return Ok(());
        }

        let mut group = EnvironmentGroup::new(
            self.create_label(name)?,
            self.metadata.clone(),
            self.declarations.clone(),
            environments,
            defaults,
            location.clone(),
        );

        // Invariant: once group is inserted into targets, it must also:
        // (a) be inserted into environmentGroups, or
        // (b) have its group.processMemberEnvironments called.
        // Otherwise it will remain uninitialized,
        // causing crashes when it is later toString-ed.
        // PORT: Java adds the group before these checks and mutates it in place; the Arc is
        // shared with the targets map, so the orphan initialization happens before insertion.
        let errors = group.validate_membership();
        let mut other_groups: Vec<(Label, Option<Arc<EnvironmentGroup>>)> = Vec::new();
        for environment in group.get_environments() {
            other_groups.push((
                environment.clone(),
                self.environment_groups.get(environment).cloned(),
            ));
        }
        if other_groups.iter().any(|(_, other)| other.is_some()) {
            // Ensure the orphan gets (trivially) initialized.
            let _ = group.process_member_environments(&IndexMap::new());
        }
        let group = Arc::new(group);
        self.recorder
            .add_target(Target::EnvironmentGroup(group.clone()))?;

        for error in errors {
            self.local_event_handler.handle(&error);
            self.set_contains_errors();
        }

        // For each declared environment, make sure it doesn't also belong to some other group.
        for (environment, other_group) in other_groups {
            if let Some(other_group) = other_group {
                self.local_event_handler.handle(&Package::error(
                    Some(&location),
                    &format!(
                        "environment {} belongs to both {} and {}",
                        environment,
                        group.get_label(),
                        other_group.get_label()
                    ),
                    PackageLoadingCode::EnvironmentInMultipleGroups,
                ));
                self.set_contains_errors();
            } else {
                self.environment_groups.insert(environment, group.clone());
            }
        }
        Ok(())
    }

    /// Adds a rule without checks (deserialization, WORKSPACE).
    // Java: com/google/devtools/build/lib/packages/Package.java:1196 Package.Builder.addRuleUnchecked
    pub fn add_rule_unchecked(&mut self, rule: Arc<Rule>) {
        self.recorder.add_rule_unchecked(rule)
    }

    // Java: com/google/devtools/build/lib/packages/Package.java:1236 Package.Builder.markMacroComplete
    pub fn mark_macro_complete(&mut self, macro_: &MacroInstance) {
        let id = macro_.get_id();
        if !self.unexpanded_macros.shift_remove(&id) {
            panic!("IllegalArgumentException: Macro id '{id}' unknown or already marked complete");
        }
    }

    /// Expands the symbolic macros not yet expanded (finalizers last).
    ///
    /// PORT: the builder moves into each macro's thread while its implementation runs
    /// ([`crate::macros::MacroClass::execute_macro_implementation`]), so it is taken by value and
    /// returned with the result. The error is Java's `EvalException` with its call stack.
    // Java: com/google/devtools/build/lib/packages/Package.java:1251 Package.Builder.expandAllRemainingMacros
    pub fn expand_all_remaining_macros(
        mut self,
        semantics: &Arc<blaze_starlark::StarlarkSemantics>,
    ) -> (Self, Result<(), blaze_starlark::EvalError>) {
        // Finalizer expansion step. Requires that the package not be in error (no point in
        // finalizing a package that already threw an EvalException).
        if !self.contains_errors() && !self.unexpanded_macros.is_empty() {
            blaze_util::check_state!(
                self.unexpanded_macros.iter().all(|id| self
                    .recorder
                    .get_macro_map()
                    .get(id)
                    .expect("macro id")
                    .get_macro_class()
                    .is_finalizer()),
                "At the beginning of finalizer expansion, unexpandedMacros must contain only \
                 finalizers"
            );

            // Save a snapshot of rule targets for use by native.existing_rules() inside all
            // finalizers. We must take this snapshot before calling any finalizer because the
            // snapshot must not include any rule instantiated by a finalizer or macro called from
            // a finalizer.
            if self.rules_snapshot_view_for_finalizers.is_none() {
                blaze_util::check_state!(
                    !self.target_map_unwrapped,
                    "Cannot call expandAllRemainingMacros() after beforeBuild() has been called"
                );
                self.rules_snapshot_view_for_finalizers = Some(self.get_rules_snapshot_view());
            }

            while let Some(id) = self.unexpanded_macros.first().cloned() {
                // NB: collection mutated by body
                let macro_ = self
                    .recorder
                    .get_macro_map()
                    .get(&id)
                    .expect("macro id")
                    .clone();
                let (builder, result) = crate::macros::MacroClass::execute_macro_implementation(
                    &macro_, self, semantics,
                );
                self = builder;
                if let Err(ex) = result {
                    return (self, Err(ex));
                }
            }
        }
        (self, Ok(()))
    }
}

// PORT: skipped, Metadata is built with a struct literal (Java's AutoBuilder): Package.builder, Package.packageIdentifier, Package.buildFilename, Package.workspaceName
// PORT: skipped, Metadata is built with a struct literal (Java's AutoBuilder): Package.repositoryMapping, Package.associatedModuleName, Package.associatedModuleVersion
// PORT: skipped, Metadata is built with a struct literal (Java's AutoBuilder): Package.configSettingVisibilityPolicy, Package.succinctTargetNotFoundErrors
// PORT: skipped, serialization for remote analysis caching (not ported, ruling 2026-11-19 (1)): Package.setTransitiveLoadsForDeserialization, Package.getEncodedClass, Package.serialize, Package.deserialize
