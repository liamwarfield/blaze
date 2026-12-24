//! `CcCompilationContext`: the Java view over rules_cc's `CcCompilationContextInfo` provider
//! instance (`CcCompilationContext.of(starlarkInfo)`).
//!
//! PORT: Java keeps the `StarlarkInfo` and reads fields on demand. The compile action outlives
//! the target's Starlark heap, so the fields the action reads are read once, when the action is
//! built ([`CcCompilationContext::of`]); the values are immutable, so this is equivalent. Fields
//! only read during execution (include directories) are read leniently and fail when used.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_starlark::depset::Depset;
use blaze_starlark::structs::StarlarkInfo;
use blaze_vfs::PathFragment;
use indexmap::IndexSet;
use starlark::values::Value;

use super::header_info::{HeaderInfoData, header_info_of};
use super::include_scanner::IncludeScanningHeaderDataBuilder;
use super::util::{depset_get_set_artifacts, depset_get_set_strings, field_type_error};

/// Rarely-present error messages for include-dir depset fields on [`CcCompilationContext`].
#[derive(Debug, Clone)]
// PORT: no Java counterpart (performance, baab60e9).
struct IncludeDirErrors {
    include_dirs: Option<String>,
    quote_include_dirs: Option<String>,
    system_include_dirs: Option<String>,
    framework_include_dirs: Option<String>,
    external_include_dirs: Option<String>,
}

/// Shared inner data of [`CcCompilationContext`] behind `Arc`, so multiple compile actions of the
/// same target (e.g. multiple `.cc` files or PIC + non-PIC) share one allocation and
/// `CppCompileAction` only holds an 8-byte pointer instead of ~240 bytes inline.
#[derive(Debug)]
// PORT: no Java counterpart (performance, baab60e9).
struct CcCompilationContextData {
    declared_include_srcs: NestedSet<Artifact>,
    transitive_modules: NestedSet<Artifact>,
    transitive_pic_modules: NestedSet<Artifact>,
    direct_module_maps: NestedSet<Artifact>,
    non_code_inputs: NestedSet<Artifact>,
    cpp_module_map: Option<Artifact>,
    header_info: Arc<HeaderInfoData>,
    include_dirs: NestedSet<String>,
    quote_include_dirs: NestedSet<String>,
    system_include_dirs: NestedSet<String>,
    framework_include_dirs: NestedSet<String>,
    external_include_dirs: NestedSet<String>,
    include_dir_errors: Option<Box<IncludeDirErrors>>,
    /// `defines` read when the context is made (module PORT note); a failed read is kept and
    /// thrown by [`CcCompilationContext::get_defines`], as Java throws only when it is called.
    defines: Result<NestedSet<String>, String>,
    /// `local_defines` read when the context is made, kept like `defines`; thrown by
    /// [`CcCompilationContext::get_non_transitive_defines`].
    local_defines: Result<NestedSet<String>, String>,
}

impl CcCompilationContextData {
    // PORT: no Java counterpart (performance, baab60e9): the dedup of `dedup_context_data`.
    fn same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.header_info, &other.header_info)
            && same_set(&self.declared_include_srcs, &other.declared_include_srcs)
            && same_set(&self.transitive_modules, &other.transitive_modules)
            && same_set(&self.transitive_pic_modules, &other.transitive_pic_modules)
            && same_set(&self.direct_module_maps, &other.direct_module_maps)
            && same_set(&self.non_code_inputs, &other.non_code_inputs)
            && self.cpp_module_map == other.cpp_module_map
            && same_set(&self.include_dirs, &other.include_dirs)
            && same_set(&self.quote_include_dirs, &other.quote_include_dirs)
            && same_set(&self.system_include_dirs, &other.system_include_dirs)
            && same_set(&self.framework_include_dirs, &other.framework_include_dirs)
            && same_set(&self.external_include_dirs, &other.external_include_dirs)
            && self.include_dir_errors.is_none()
            && other.include_dir_errors.is_none()
            && match (&self.defines, &other.defines) {
                (Ok(a), Ok(b)) => same_set(a, b),
                _ => false,
            }
            && match (&self.local_defines, &other.local_defines) {
                (Ok(a), Ok(b)) => same_set(a, b),
                _ => false,
            }
    }
}

/// The same node of the same order: a set built of one transitive set of another order shares
/// that set's child array (Java's constructor dereferences a lone array), so the node identity
/// alone does not decide (review 2026-12-12 R-3; Java's `NestedSet.shallowEquals` compares the
/// order first).
// PORT: no Java counterpart (performance, baab60e9).
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:532 NestedSet.shallowEquals
fn same_set<E>(a: &NestedSet<E>, b: &NestedSet<E>) -> bool {
    a.get_order() == b.get_order() && a.node_id() == b.node_id()
}

/// Immutable data of one compilation context, as the compile action uses it.
// Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:62 CcCompilationContext
#[derive(Debug, Clone)]
pub struct CcCompilationContext(Arc<CcCompilationContextData>);

// PORT: no Java counterpart (performance, baab60e9).
fn split_dir_result(
    res: Result<NestedSet<String>, String>,
    err_slot: &mut Option<String>,
) -> NestedSet<String> {
    match res {
        Ok(set) => set,
        Err(e) => {
            *err_slot = Some(e);
            NestedSetBuilder::empty_set(Order::STABLE_ORDER)
        }
    }
}

// PORT: no Java counterpart (performance, baab60e9).
fn dedup_context_data(data: CcCompilationContextData) -> Arc<CcCompilationContextData> {
    use std::cell::RefCell;
    thread_local! {
        static RECENT: RefCell<[Option<Arc<CcCompilationContextData>>; 4]> =
            const { RefCell::new([None, None, None, None]) };
    }
    RECENT.with(|cell| {
        let mut ring = cell.borrow_mut();
        for slot in ring.iter() {
            if let Some(existing) = slot
                && existing.same_as(&data)
            {
                return Arc::clone(existing);
            }
        }
        let arc = Arc::new(data);
        ring.rotate_right(1);
        ring[0] = Some(Arc::clone(&arc));
        arc
    })
}

/// Java `starlarkInfo.getValue(field, Depset.class).getSet(Artifact.class)` wrapped in
/// `IllegalStateException` (as every `CcCompilationContext` getter does).
fn artifact_set(info: &StarlarkInfo, field: &str) -> NestedSet<Artifact> {
    match artifact_set_checked(info, field) {
        Ok(s) => s,
        Err(e) => panic!("IllegalStateException: {e}"),
    }
}

fn artifact_set_checked(info: &StarlarkInfo, field: &str) -> Result<NestedSet<Artifact>, String> {
    let Some(v) = info.get_field(field) else {
        // Java: getValue returns null, then `.getSet` throws NullPointerException.
        panic!("NullPointerException: CcCompilationContext field '{field}'");
    };
    if Depset::from_value(v).is_none() {
        return Err(field_type_error(field, v, "depset").to_string());
    }
    depset_get_set_artifacts(v)
}

/// Java `starlarkInfo.getValue(field, Depset.class).getSet(String.class)`, with the exception a
/// getter throws (`IllegalStateException` wrapping the cast's error, or the
/// `NullPointerException` of an unset field) as the `Err` text.
fn string_set(info: &StarlarkInfo, field: &str) -> Result<NestedSet<String>, String> {
    let Some(v) = info.get_field(field) else {
        // Java: getValue returns null, then `.getSet` throws NullPointerException.
        return Err(format!(
            "NullPointerException: CcCompilationContext field '{field}'"
        ));
    };
    if Depset::from_value(v).is_none() {
        return Err(format!(
            "IllegalStateException: {}",
            field_type_error(field, v, "depset")
        ));
    }
    depset_get_set_strings(v).map_err(|e| format!("IllegalStateException: {e}"))
}

/// Java `getPathFragmentList(fieldName)`: keeps the shared `NestedSet<String>` during analysis
/// and materializes `Vec<PathFragment>` lazily when an action executes.
// Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:82 CcCompilationContext.getPathFragmentList
fn path_fragment_set(info: &StarlarkInfo, field: &str) -> Result<NestedSet<String>, String> {
    let Some(v) = info.get_field(field) else {
        return Err(format!("NullPointerException: field '{field}'"));
    };
    if Depset::from_value(v).is_none() {
        return Err(field_type_error(field, v, "depset").to_string());
    }
    depset_get_set_strings(v)
}

// PORT: no Java counterpart (performance, 43a077f9): the include-dir getters keep the depset of
// strings and build the `PathFragment` list on each call; Java's getPathFragmentList builds it once.
fn materialize_path_fragments(set: &NestedSet<String>, err: Option<&str>) -> Vec<PathFragment> {
    if let Some(e) = err {
        panic!("IllegalStateException: {e}");
    }
    set.to_list()
        .iter()
        .map(|s| PathFragment::create(s))
        .collect()
}

impl CcCompilationContext {
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:70 CcCompilationContext.of
    pub fn of(info: &StarlarkInfo) -> CcCompilationContext {
        // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:210 CcCompilationContext.getHeaderInfo
        let header_info = match info.get_field("_header_info") {
            Some(v) => match header_info_of(v) {
                Some(h) => h,
                None => panic!(
                    "IllegalStateException: {}",
                    field_type_error("_header_info", v, "HeaderInfo")
                ),
            },
            None => panic!("NullPointerException: CcCompilationContext field '_header_info'"),
        };
        let mut errs = IncludeDirErrors {
            include_dirs: None,
            quote_include_dirs: None,
            system_include_dirs: None,
            framework_include_dirs: None,
            external_include_dirs: None,
        };
        let include_dirs =
            split_dir_result(path_fragment_set(info, "includes"), &mut errs.include_dirs);
        let quote_include_dirs = split_dir_result(
            path_fragment_set(info, "quote_includes"),
            &mut errs.quote_include_dirs,
        );
        let system_include_dirs = split_dir_result(
            path_fragment_set(info, "system_includes"),
            &mut errs.system_include_dirs,
        );
        let framework_include_dirs = split_dir_result(
            path_fragment_set(info, "framework_includes"),
            &mut errs.framework_include_dirs,
        );
        let external_include_dirs = split_dir_result(
            path_fragment_set(info, "external_includes"),
            &mut errs.external_include_dirs,
        );
        let include_dir_errors = if errs.include_dirs.is_some()
            || errs.quote_include_dirs.is_some()
            || errs.system_include_dirs.is_some()
            || errs.framework_include_dirs.is_some()
            || errs.external_include_dirs.is_some()
        {
            Some(Box::new(errs))
        } else {
            None
        };
        CcCompilationContext(dedup_context_data(CcCompilationContextData {
            declared_include_srcs: artifact_set(info, "headers"),
            transitive_modules: artifact_set(info, "_transitive_modules"),
            transitive_pic_modules: artifact_set(info, "_transitive_pic_modules"),
            direct_module_maps: artifact_set(info, "_direct_module_maps"),
            non_code_inputs: artifact_set(info, "_non_code_inputs"),
            cpp_module_map: get_cpp_module_map(info),
            header_info,
            include_dirs,
            quote_include_dirs,
            system_include_dirs,
            framework_include_dirs,
            external_include_dirs,
            include_dir_errors,
            defines: string_set(info, "defines"),
            local_defines: string_set(info, "local_defines"),
        }))
    }

    /// Java `CcCompilationContext.of((StarlarkInfo) value)` for a Starlark value.
    pub fn of_value(v: Value) -> starlark::Result<CcCompilationContext> {
        let Some(info) = StarlarkInfo::from_value(v) else {
            return Err(super::util::errorf(format!(
                "in call to create_cc_compile_action(), parameter 'cc_compilation_context' got \
                 value of type '{}', want 'struct'",
                v.get_type()
            )));
        };
        Ok(CcCompilationContext::of(info))
    }

    /// Returns the immutable set of headers that have been declared in the `srcs` or `hdrs`
    /// attribute (possibly empty but never null).
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:155 CcCompilationContext.getDeclaredIncludeSrcs
    pub fn get_declared_include_srcs(&self) -> &NestedSet<Artifact> {
        &self.0.declared_include_srcs
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:446 CcCompilationContext.getTransitiveModules
    pub fn get_transitive_modules(&self, use_pic: bool) -> &NestedSet<Artifact> {
        if use_pic {
            &self.0.transitive_pic_modules
        } else {
            &self.0.transitive_modules
        }
    }

    /// Adds additional transitive inputs needed for compilation to builder.
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:477 CcCompilationContext.addAdditionalInputs
    pub fn add_additional_inputs(&self, builder: &mut NestedSetBuilder<Artifact>) {
        builder.add_transitive(&self.0.direct_module_maps);
        builder.add_transitive(&self.0.non_code_inputs);
        if let Some(module_map) = &self.0.cpp_module_map {
            builder.add(module_map.clone());
        }
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:210 CcCompilationContext.getHeaderInfo
    pub fn get_header_info(&self) -> &Arc<HeaderInfoData> {
        &self.0.header_info
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:494 CcCompilationContext.getHeaderModule
    pub fn get_header_module(&self, use_pic: bool) -> Option<&Artifact> {
        self.0.header_info.get_module(use_pic)
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:498 CcCompilationContext.getSeparateHeaderModule
    pub fn get_separate_header_module(&self, use_pic: bool) -> Option<&Artifact> {
        self.0.header_info.get_separate_module(use_pic)
    }

    /// Returns the modules that a compilation in this context could use directly: the modules
    /// of its direct dependencies as well as the separate module of this context (except for
    /// the compile of the separate module itself, which is indicated by `separate`).
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:409 CcCompilationContext.getDirectModules
    pub fn get_direct_modules(&self, use_pic: bool, separate: bool) -> NestedSet<Artifact> {
        let header_info = &self.0.header_info;
        let mut modules: IndexSet<Artifact> = IndexSet::new();
        for dep in &header_info.deps {
            collect_modules(dep, use_pic, &mut modules);
        }
        // The separate module can be used by all compiles of this context except for its own
        // compile.
        if let Some(separate_module) = header_info.get_separate_module(use_pic) {
            if !separate {
                modules.insert(separate_module.clone());
            }
        }
        NestedSetBuilder::wrap(Order::STABLE_ORDER, modules)
    }

    /// Returns the immutable list of include directories to be added with "-I" (possibly empty
    /// but never null).
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:99 CcCompilationContext.getIncludeDirs
    pub fn get_include_dirs(&self) -> Vec<PathFragment> {
        materialize_path_fragments(
            &self.0.include_dirs,
            self.0
                .include_dir_errors
                .as_deref()
                .and_then(|e| e.include_dirs.as_deref()),
        )
    }

    /// Returns the immutable list of include directories to be added with "-F" (possibly empty
    /// but never null).
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:131 CcCompilationContext.getFrameworkIncludeDirs
    pub fn get_framework_include_dirs(&self) -> Vec<PathFragment> {
        materialize_path_fragments(
            &self.0.framework_include_dirs,
            self.0
                .include_dir_errors
                .as_deref()
                .and_then(|e| e.framework_include_dirs.as_deref()),
        )
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:110 CcCompilationContext.getQuoteIncludeDirs
    pub fn get_quote_include_dirs(&self) -> Vec<PathFragment> {
        materialize_path_fragments(
            &self.0.quote_include_dirs,
            self.0
                .include_dir_errors
                .as_deref()
                .and_then(|e| e.quote_include_dirs.as_deref()),
        )
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:121 CcCompilationContext.getSystemIncludeDirs
    pub fn get_system_include_dirs(&self) -> Vec<PathFragment> {
        materialize_path_fragments(
            &self.0.system_include_dirs,
            self.0
                .include_dir_errors
                .as_deref()
                .and_then(|e| e.system_include_dirs.as_deref()),
        )
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:141 CcCompilationContext.getExternalIncludeDirs
    pub fn get_external_include_dirs(&self) -> Vec<PathFragment> {
        materialize_path_fragments(
            &self.0.external_include_dirs,
            self.0
                .include_dir_errors
                .as_deref()
                .and_then(|e| e.external_include_dirs.as_deref()),
        )
    }

    /// Returns `None` when a required SkyValue is missing and a Skyframe restart is required.
    ///
    /// `env` is `actionExecutionContext.getEnvironmentForDiscoveringInputs()`, as Java passes it.
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:300 CcCompilationContext.createIncludeScanningHeaderData
    pub fn create_include_scanning_header_data(
        &self,
        env: &dyn blaze_exec::exec::action_execution_context::ActionExecutionContext,
        use_pic: bool,
        create_modular_headers: bool,
    ) -> Result<Option<IncludeScanningHeaderDataBuilder>, blaze_exec::actions::ExecException> {
        let header_info = self.get_header_info();
        let transitive_header_infos = header_info.get_transitive_collection();
        let mut tree_artifacts: Vec<Artifact> = Vec::new();
        let mut path_to_legal_artifact: HashMap<PathFragment, Artifact> =
            HashMap::with_capacity(transitive_header_infos.len());
        let mut modular_headers: HashSet<Artifact> =
            HashSet::with_capacity(transitive_header_infos.len());
        for transitive_header_info in &transitive_header_infos {
            let is_module =
                create_modular_headers && transitive_header_info.get_module(use_pic).is_some();
            handle_headers_for_include_scanning(
                &transitive_header_info.modular_public_headers,
                &mut path_to_legal_artifact,
                &mut tree_artifacts,
                is_module,
                Some(&mut modular_headers),
            );
            handle_headers_for_include_scanning(
                &transitive_header_info.modular_private_headers,
                &mut path_to_legal_artifact,
                &mut tree_artifacts,
                is_module,
                Some(&mut modular_headers),
            );
            handle_headers_for_include_scanning(
                &transitive_header_info.separate_module_headers,
                &mut path_to_legal_artifact,
                &mut tree_artifacts,
                is_module,
                Some(&mut modular_headers),
            );
            handle_headers_for_include_scanning(
                &transitive_header_info.textual_headers,
                &mut path_to_legal_artifact,
                &mut tree_artifacts,
                /* is_module= */ false,
                None,
            );
        }
        if !handle_tree_artifacts(env, &mut path_to_legal_artifact, &tree_artifacts)? {
            return Ok(None);
        }
        remove_artifacts_from_set(&mut modular_headers, &header_info.modular_public_headers);
        remove_artifacts_from_set(&mut modular_headers, &header_info.modular_private_headers);
        remove_artifacts_from_set(&mut modular_headers, &header_info.textual_headers);
        remove_artifacts_from_set(&mut modular_headers, &header_info.separate_module_headers);
        Ok(Some(IncludeScanningHeaderDataBuilder::new(
            path_to_legal_artifact,
            modular_headers,
        )))
    }

    /// Returns a list of all headers from `includes` that are properly declared as well as all
    /// the modules that they are in (in the order of the transitive header infos).
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:355 CcCompilationContext.computeUsedModules
    pub fn compute_used_modules(
        &self,
        use_pic: bool,
        includes: &HashSet<Artifact>,
        separate: bool,
    ) -> Vec<Artifact> {
        let header_info = self.get_header_info();
        let mut modules: IndexSet<Artifact> = IndexSet::new();
        for transitive_header_info in header_info.get_transitive_collection() {
            let Some(module) = transitive_header_info.get_module(use_pic) else {
                // If we don't have a main module, there is also not going to be a separate
                // module. This is verified when constructing HeaderInfo instances.
                continue;
            };
            if transitive_header_info
                .modular_public_headers
                .iter()
                .any(|h| includes.contains(h))
            {
                modules.insert(module.clone());
            }
            if transitive_header_info
                .modular_private_headers
                .iter()
                .any(|h| includes.contains(h))
            {
                modules.insert(module.clone());
            }
            if transitive_header_info
                .separate_module_headers
                .iter()
                .any(|h| includes.contains(h))
            {
                modules.insert(
                    transitive_header_info
                        .get_separate_module(use_pic)
                        .unwrap_or_else(|| panic!("NullPointerException: separate module"))
                        .clone(),
                );
            }
        }
        // Do not add the module of the current rule for both:
        // 1. the module compile itself
        // 2. compiles of other translation units of the same rule.
        let own = if separate {
            header_info.get_separate_module(use_pic)
        } else {
            header_info.get_module(use_pic)
        };
        if let Some(own) = own {
            // Java: com/google/devtools/build/lib/collect/compacthashset/CompactHashSet.java:407 CompactHashSet.moveEntry
            // `modules` is a CompactHashSet in Java; its `remove` moves the last entry into the
            // removed slot, so the iteration order changes. `swap_remove` does the same.
            modules.swap_remove(own);
        }
        modules.into_iter().collect()
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:506 CcCompilationContext.getHeaderModuleSrcs
    pub fn get_header_module_srcs(&self, separate_module: bool) -> Vec<Artifact> {
        let header_info = self.get_header_info();
        if separate_module {
            return header_info.separate_module_headers.clone();
        }
        let mut set: IndexSet<Artifact> = IndexSet::new();
        set.extend(header_info.modular_public_headers.iter().cloned());
        set.extend(header_info.modular_private_headers.iter().cloned());
        set.extend(header_info.textual_headers.iter().cloned());
        set.extend(header_info.separate_module_headers.iter().cloned());
        set.into_iter().collect()
    }

    /// The defines needed to compile this target, those of its transitive deps included, in a
    /// deterministic order.
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:524 CcCompilationContext.getDefines
    pub fn get_defines(&self) -> Vec<String> {
        match &self.0.defines {
            Ok(defines) => defines.to_list().to_vec(),
            Err(e) => panic!("{e}"),
        }
    }

    /// The defines needed to compile this target, without those of its transitive deps.
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:536 CcCompilationContext.getNonTransitiveDefines
    pub fn get_non_transitive_defines(&self) -> Vec<String> {
        match &self.0.local_defines {
            Ok(local_defines) => local_defines.to_list().to_vec(),
            Err(e) => panic!("{e}"),
        }
    }

    /// The artifact of the owner's C++ module map; `None` when it has none.
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:546 CcCompilationContext.getCppModuleMap
    // Java: com/google/devtools/build/lib/rules/cpp/CppModuleMap.java:30 CppModuleMap.getArtifact
    // PORT: skipped (dead-at-pin): only Bazel's own tests call it (ObjcLibraryTest, StarlarkCcCommonTest); Starlark reads the field _exporting_module_maps directly: CcCompilationContext.getExportingModuleMaps
    // PORT: stands for `getCppModuleMap()` followed by `getArtifact()`; Java's `CppModuleMap`
    // wrapper is not kept because nothing native reads its name (see the free
    // `get_cpp_module_map`, which reads the field when the context is made).
    pub fn get_cpp_module_map(&self) -> Option<&Artifact> {
        self.0.cpp_module_map.as_ref()
    }
}

// Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:222 IncludeScanningHeaderDataHelper.handleArtifact
fn handle_artifact(
    artifact: &Artifact,
    path_to_legal_artifact: &mut HashMap<PathFragment, Artifact>,
    tree_artifacts: &mut Vec<Artifact>,
) {
    if artifact.is_tree_artifact() {
        tree_artifacts.push(artifact.clone());
        return;
    }
    path_to_legal_artifact.insert(artifact.get_exec_path().clone(), artifact.clone());
}

/// Enter the TreeArtifactValues in each TreeArtifact into pathToLegalArtifact. Returns true on
/// success.
///
/// If a TreeArtifact's value is missing, returns false, and leave pathToLegalArtifact
/// unmodified. An interrupted read is `Err(ExecException::Interrupted)` (Java's
/// `InterruptedException`).
// Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:240 IncludeScanningHeaderDataHelper.handleTreeArtifacts
pub fn handle_tree_artifacts(
    env: &dyn blaze_exec::exec::action_execution_context::ActionExecutionContext,
    path_to_legal_artifact: &mut HashMap<PathFragment, Artifact>,
    tree_artifacts: &[Artifact],
) -> Result<bool, blaze_exec::actions::ExecException> {
    if tree_artifacts.is_empty() {
        return Ok(true);
    }
    // env.getValuesAndExceptions(treeArtifacts); if (env.valuesMissing()) return false. A value
    // missing although none was reported missing is Java's BugReport and `return false`, which
    // the all-or-nothing read folds into the same answer.
    let mut values = Ok(None);
    env.with_environment_for_discovering_inputs(&mut |env| {
        values = env.get_tree_artifact_values(tree_artifacts);
    });
    let Some(values) = values? else {
        return Ok(false);
    };
    for tree_artifact_value in values {
        for tree_file_artifact in tree_artifact_value.get_children() {
            // Java has no cast here: `getChildren()` is typed `TreeFileArtifact`. Every Blaze tree
            // value with children comes from `TreeArtifactValue::build`, whose production callers
            // all pass `artifact_input` of a blaze_actions artifact: action_adapters.rs
            // `build_tree_artifact_value` and `construct_proxy_tree_metadata`, artifact_function.rs
            // `create_tree_artifact_value_from_action_key`, action_execution_value.rs
            // `transform_shared_tree` and skyframe_action_executor.rs
            // `construct_tree_artifact_value_from_filesystem`. `TreeArtifactValue::new_builder` has
            // no production caller.
            let tree_file_artifact =
                blaze_exec::actions::action_adapters::as_blaze_artifact(&tree_file_artifact)
                    .unwrap_or_else(|| {
                        unreachable!("a tree child is not an Artifact: {tree_file_artifact:?}")
                    })
                    .clone();
            path_to_legal_artifact.insert(
                tree_file_artifact.get_exec_path().clone(),
                tree_file_artifact,
            );
        }
    }
    Ok(true)
}

/// Passes a list of headers to the include scanning helper for handling, and optionally adds
/// them to a set that tracks modular headers.
// Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:278 CcCompilationContext.handleHeadersForIncludeScanning
fn handle_headers_for_include_scanning(
    headers: &[Artifact],
    path_to_legal_artifact: &mut HashMap<PathFragment, Artifact>,
    tree_artifacts: &mut Vec<Artifact>,
    is_module: bool,
    mut modular_headers: Option<&mut HashSet<Artifact>>,
) {
    for a in headers {
        handle_artifact(a, path_to_legal_artifact, tree_artifacts);
        if is_module {
            modular_headers
                .as_deref_mut()
                .unwrap_or_else(|| panic!("NullPointerException: modularHeaders"))
                .insert(a.clone());
        }
    }
}

// Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:437 CcCompilationContext.removeArtifactsFromSet
fn remove_artifacts_from_set(set: &mut HashSet<Artifact>, artifacts: &[Artifact]) {
    // Not using iterators here as the resulting overhead is significant in profiles. Do not use
    // Iterables.removeAll() or Set.removeAll() here as with the given container sizes, that
    // needlessly deteriorates to a quadratic algorithm.
    for artifact in artifacts {
        set.remove(artifact);
    }
}

// Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:423 CcCompilationContext.collectModules
fn collect_modules(header_info: &HeaderInfoData, use_pic: bool, modules: &mut IndexSet<Artifact>) {
    let Some(module) = header_info.get_module(use_pic) else {
        // If we don't have a main module, there is also not going to be a separate module. This
        // is verified when constructing HeaderInfo instances.
        return;
    };
    modules.insert(module.clone());
    if let Some(separate_module) = header_info.get_separate_module(use_pic) {
        modules.insert(separate_module.clone());
    }
}

/// Returns the C++ module map of the owner (its `file`).
// Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:546 CcCompilationContext.getCppModuleMap
// Java: com/google/devtools/build/lib/rules/cpp/CppModuleMap.java:30 CppModuleMap.getArtifact
// Java: com/google/devtools/build/lib/rules/cpp/CppModuleMap.java:26 CppModuleMap.<init>
// PORT: skipped, no caller at the pin (the module map's name is read by the Starlark rules, not by a native): CppModuleMap.getName
fn get_cpp_module_map(info: &StarlarkInfo) -> Option<Artifact> {
    let v = info.get_field("_module_map")?;
    if v.is_none() {
        return None;
    }
    let Some(module_map) = StarlarkInfo::from_value(v) else {
        panic!(
            "IllegalStateException: {}",
            field_type_error("_module_map", v, "struct")
        );
    };
    match module_map.get_field("file") {
        Some(f) => match blaze_actions::analysis::starlark::starlark_file::artifact_from_value(f) {
            Some(a) => Some(a),
            None => panic!(
                "IllegalStateException: {}",
                field_type_error("file", f, "File")
            ),
        },
        None => panic!("NullPointerException: CppModuleMap.getArtifact"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blaze_actions::{ArtifactOwner, ArtifactRoot};
    use blaze_vfs::{DigestHashFunction, Path, Root, UnixFileSystem};

    /// An artifact with the given exec path (only identity and exec paths are read here).
    fn artifact(exec_path: &str) -> Artifact {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let root = ArtifactRoot::as_source_root(Root::from_path(Path::create(
            PathFragment::create("/workspace"),
            &fs,
        )));
        Artifact::new_source_artifact(
            root,
            PathFragment::create(exec_path),
            ArtifactOwner::NullOwner,
        )
    }

    fn leaf(module: &Artifact, header: &Artifact) -> Arc<HeaderInfoData> {
        Arc::new(HeaderInfoData {
            header_module: Some(module.clone()),
            pic_header_module: None,
            modular_public_headers: vec![header.clone()],
            modular_private_headers: Vec::new(),
            textual_headers: Vec::new(),
            separate_module_headers: Vec::new(),
            separate_module: None,
            separate_pic_module: None,
            deps: Vec::new(),
        })
    }

    fn context(header_info: Arc<HeaderInfoData>) -> CcCompilationContext {
        let empty = || NestedSetBuilder::empty_set(Order::STABLE_ORDER);
        CcCompilationContext(Arc::new(CcCompilationContextData {
            declared_include_srcs: empty(),
            transitive_modules: empty(),
            transitive_pic_modules: empty(),
            direct_module_maps: empty(),
            non_code_inputs: empty(),
            cpp_module_map: None,
            header_info,
            include_dirs: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            quote_include_dirs: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            system_include_dirs: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            framework_include_dirs: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            external_include_dirs: NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            include_dir_errors: None,
            defines: Ok(NestedSetBuilder::empty_set(Order::STABLE_ORDER)),
            local_defines: Ok(NestedSetBuilder::empty_set(Order::STABLE_ORDER)),
        }))
    }

    /// Review 2026-11-26 rewinding round 3, IS-2: Java's `modules` is a `CompactHashSet`, whose
    /// `remove` moves the last entry into the removed slot (`CompactHashSet.moveEntry`). The scan
    /// finds the modules [A, own, B, C] in transitive header-info order; removing the own
    /// (separate) module leaves [A, C, B].
    #[test]
    fn compute_used_modules_removes_own_module_as_compact_hash_set() {
        let (a, own, b, c) = (
            artifact("x/a.pcm"),
            artifact("x/own.pcm"),
            artifact("y/b.pcm"),
            artifact("z/c.pcm"),
        );
        let (ha, hs, hb, hc) = (
            artifact("x/a.h"),
            artifact("x/s.h"),
            artifact("y/b.h"),
            artifact("z/c.h"),
        );
        // getTransitiveCollection: this, then the other deps, then the largest dep's collection
        // (the first of equal size): deps [c, b] iterate as [this, b, c].
        let this = Arc::new(HeaderInfoData {
            header_module: Some(a.clone()),
            pic_header_module: None,
            modular_public_headers: vec![ha.clone()],
            modular_private_headers: Vec::new(),
            textual_headers: Vec::new(),
            separate_module_headers: vec![hs.clone()],
            separate_module: Some(own.clone()),
            separate_pic_module: None,
            deps: vec![leaf(&c, &hc), leaf(&b, &hb)],
        });
        let includes: HashSet<Artifact> = [ha, hs, hb, hc].into_iter().collect();
        let used = context(this).compute_used_modules(
            /* use_pic= */ false, &includes, /* separate= */ true,
        );
        assert_eq!(used, vec![a, c, b]);
    }
}

#[cfg(test)]
mod same_as_tests {
    use super::*;

    /// A context whose other sets are the given shared empty sets: the dedup compares node
    /// identities, so two contexts are the same only when they share their sets.
    fn data(
        include_dirs: NestedSet<String>,
        header_info: &Arc<HeaderInfoData>,
        empty_artifacts: &NestedSet<Artifact>,
        empty_strings: &NestedSet<String>,
    ) -> CcCompilationContextData {
        CcCompilationContextData {
            declared_include_srcs: empty_artifacts.clone(),
            transitive_modules: empty_artifacts.clone(),
            transitive_pic_modules: empty_artifacts.clone(),
            direct_module_maps: empty_artifacts.clone(),
            non_code_inputs: empty_artifacts.clone(),
            cpp_module_map: None,
            header_info: header_info.clone(),
            include_dirs,
            quote_include_dirs: empty_strings.clone(),
            system_include_dirs: empty_strings.clone(),
            framework_include_dirs: empty_strings.clone(),
            external_include_dirs: empty_strings.clone(),
            include_dir_errors: None,
            defines: Ok(empty_strings.clone()),
            local_defines: Ok(empty_strings.clone()),
        }
    }

    /// Review 2026-12-12 R-3: two contexts whose include dirs share one child array in different
    /// orders are different contexts.
    #[test]
    fn same_children_in_another_order_are_not_the_same() {
        let header_info = Arc::new(HeaderInfoData {
            header_module: None,
            pic_header_module: None,
            modular_public_headers: Vec::new(),
            modular_private_headers: Vec::new(),
            textual_headers: Vec::new(),
            separate_module_headers: Vec::new(),
            separate_module: None,
            separate_pic_module: None,
            deps: Vec::new(),
        });
        let stable = NestedSetBuilder::wrap(Order::STABLE_ORDER, ["a".to_owned(), "b".to_owned()]);
        let mut builder = NestedSetBuilder::new_builder(Order::COMPILE_ORDER);
        builder.add_transitive(&stable);
        let compile = builder.build();
        // The precondition of the finding: one child array, two orders.
        assert_eq!(stable.node_id(), compile.node_id());
        assert_ne!(stable.get_order(), compile.get_order());

        let empty_artifacts: NestedSet<Artifact> = NestedSetBuilder::empty_set(Order::STABLE_ORDER);
        let empty_strings: NestedSet<String> = NestedSetBuilder::empty_set(Order::STABLE_ORDER);
        let a = data(
            stable.clone(),
            &header_info,
            &empty_artifacts,
            &empty_strings,
        );
        let b = data(compile, &header_info, &empty_artifacts, &empty_strings);
        assert!(!a.same_as(&b));
        assert!(a.same_as(&data(
            stable,
            &header_info,
            &empty_artifacts,
            &empty_strings
        )));
    }
}
