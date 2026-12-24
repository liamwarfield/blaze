//! `ActionExecutionContext.getEnvironmentForDiscoveringInputs()`: the Skyframe environment of the
//! `ActionExecutionFunction` node that discovers an action's inputs.
//!
//! PORT: Java's `ActionExecutionContext.forInputDiscovery` holds the `SkyFunction.Environment`.
//! The execution context is shared (`&dyn ActionExecutionContext`) and cannot hold the function's
//! `&mut Environment`, so `ActionExecutionFunction` lends it for the call of
//! `SkyframeActionExecutor::discover_inputs` through this scoped, thread-local slot (the pattern
//! of `blaze_analysis::skyframe_env`): discovery runs synchronously on the function's thread
//! while the function's `&mut Environment` is borrowed by [`with_discovery_env`].
//! Only that thread reaches the environment: a lookup of input metadata that misses on
//! another thread (an include-scanner task on its pool) records its key instead, and this
//! thread requests it (`ActionInputMetadata::request_through_discovery_env`).

use std::cell::Cell;
use std::ptr::NonNull;
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_collect::NestedSet;
use blaze_exec::actions::{ExecException, TreeArtifactValue};
use blaze_exec::exec::action_execution_context::DiscoveryEnvironment;
use blaze_skyframe::{Environment, SkyKey};

use crate::action_execution_value::ActionExecutionValue;
use crate::artifact_function::ArtifactValue;
use crate::keys::{ActionExecutionKey, artifact_key};

thread_local! {
    static CURRENT: Cell<Option<NonNull<Environment<'static>>>> = const { Cell::new(None) };
}

/// Restores the slot's previous content when dropped (also on unwinding).
struct Restore(Option<NonNull<Environment<'static>>>);

impl Drop for Restore {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(self.0));
    }
}

/// Runs `f` with `env` as the environment for discovering inputs.
pub fn with_discovery_env<R>(env: &mut Environment<'_>, f: impl FnOnce() -> R) -> R {
    let pointer = NonNull::from(env).cast::<Environment<'static>>();
    let _restore = Restore(CURRENT.with(|c| c.replace(Some(pointer))));
    f()
}

/// Calls `f` with the environment lent by the innermost [`with_discovery_env`] on this thread.
///
/// Panics when none is lent (Java: the context of an execution, whose environment is null), or
/// when called again inside `f`.
pub fn get_discovery_env<R>(f: impl for<'e> FnOnce(&mut Environment<'e>) -> R) -> R {
    let pointer = CURRENT.with(|c| c.take()).unwrap_or_else(|| {
        panic!("NullPointerException: getEnvironmentForDiscoveringInputs() outside input discovery")
    });
    let _restore = Restore(Some(pointer));
    // SAFETY: `pointer` was made from the `&mut Environment` that the innermost
    // `with_discovery_env` on this thread borrows for the whole call that is still running (the
    // slot is restored before that borrow ends). It was taken out of the slot above, so no other
    // reference to it is created until `f` returns; `f` is generic over the environment's
    // lifetime, so it cannot keep the reference.
    let env: &mut Environment<'static> = unsafe { &mut *pointer.as_ptr() };
    f(env)
}

/// [`get_discovery_env`], or `None` when no environment is lent (Java: `env` is null).
pub fn try_get_discovery_env<R>(f: impl for<'e> FnOnce(&mut Environment<'e>) -> R) -> Option<R> {
    if CURRENT.with(|c| c.get()).is_none() {
        return None;
    }
    Some(get_discovery_env(f))
}

/// The reads of input discovery over a Skyframe environment.
pub struct SkyframeDiscoveryEnvironment<'a, 'e> {
    pub env: &'a mut Environment<'e>,
    /// A lookup of input metadata missed on another thread in this window
    /// (`ActionInputMetadata::missed_off_thread`).
    pub missed_off_thread: bool,
}

impl DiscoveryEnvironment for SkyframeDiscoveryEnvironment<'_, '_> {
    // Java: com/google/devtools/build/lib/rules/cpp/CcCompilationContext.java:240 IncludeScanningHeaderDataHelper.handleTreeArtifacts
    fn get_tree_artifact_values(
        &mut self,
        trees: &[Artifact],
    ) -> Result<Option<Vec<Arc<TreeArtifactValue>>>, ExecException> {
        let keys: Vec<SkyKey> = trees.iter().map(artifact_key).collect();
        // Java: InterruptedException out of getValuesAndExceptions (review round 3, IS-3).
        let result = self
            .env
            .get_values_and_exceptions(&keys)
            .map_err(|_| ExecException::Interrupted)?;
        if self.env.values_missing() {
            return Ok(None);
        }
        let mut values = Vec::with_capacity(keys.len());
        for (tree, key) in trees.iter().zip(&keys) {
            let Some(value) = result.get(key) else {
                return Ok(None);
            };
            match value.downcast_ref::<ArtifactValue>() {
                Some(ArtifactValue::Tree(tree_value)) => values.push(tree_value.clone()),
                _ => panic!("IllegalStateException: SkyValue of {tree} is not TreeArtifactValue"),
            }
        }
        Ok(Some(values))
    }

    // Java: com/google/devtools/build/lib/rules/cpp/CppCompileAction.java:2074 CppCompileAction.computeTransitivelyUsedModules
    fn get_discovered_modules(
        &mut self,
        modules: &[Artifact],
    ) -> Result<Option<Vec<NestedSet<Artifact>>>, ExecException> {
        let keys: Vec<SkyKey> = modules
            .iter()
            .map(|m| SkyKey::new(ActionExecutionKey(m.get_generating_action_key().clone())))
            .collect();
        // Java: InterruptedException out of getValuesAndExceptions (review round 3, IS-3).
        let result = self
            .env
            .get_values_and_exceptions(&keys)
            .map_err(|_| ExecException::Interrupted)?;
        if self.env.values_missing() {
            return Ok(None);
        }
        let mut discovered = Vec::with_capacity(keys.len());
        for (module, key) in modules.iter().zip(&keys) {
            let Some(value) = result.get(key) else {
                return Ok(None);
            };
            let value = value
                .downcast_ref::<ActionExecutionValue>()
                .unwrap_or_else(|| panic!("NullPointerException: {module}"));
            discovered.push(value.get_discovered_modules());
        }
        Ok(Some(discovered))
    }

    // Java: com/google/devtools/build/skyframe/SkyFunction.java Environment.inErrorBubbling
    fn in_error_bubbling(&self) -> bool {
        self.env.in_error_bubbling()
    }

    // Java: com/google/devtools/build/skyframe/SkyFunction.java Environment.valuesMissing
    fn values_missing(&self) -> bool {
        // A miss on another thread counts: in Java that thread's env.getValue returned null.
        self.env.values_missing() || self.missed_off_thread
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:310 Hints.getPathLevelHintedInclusions
    fn get_containing_packages(
        &mut self,
        dirs: &[blaze_vfs::PathFragment],
    ) -> Result<
        Option<Vec<blaze_exec::exec::action_execution_context::ContainingPackageResult>>,
        ExecException,
    > {
        use blaze_packages::exceptions::NoSuchPackageException;
        use blaze_sky_loading::containing_package_lookup::ContainingPackageLookupKey;
        let keys: Vec<ContainingPackageLookupKey> = dirs
            .iter()
            .map(|dir| {
                ContainingPackageLookupKey::key(
                    blaze_cmdline::PackageIdentifier::create_in_main_repo(dir.clone()),
                )
            })
            .collect();
        let sky_keys: Vec<SkyKey> = keys.iter().cloned().map(SkyKey::new).collect();
        // Java: InterruptedException out of getValuesAndExceptions (review round 3, IS-3).
        let result = self
            .env
            .get_values_and_exceptions(&sky_keys)
            .map_err(|_| ExecException::Interrupted)?;
        if self.env.values_missing() && !self.env.in_error_bubbling() {
            return Ok(None);
        }
        let mut answers = Vec::with_capacity(keys.len());
        for key in &keys {
            // getOrThrow(relativePathKey, NoSuchPackageException.class)
            let value = result.get_or_throw_with(key, |e| {
                e.downcast_ref::<NoSuchPackageException>()
                    .map(|_| e.clone())
            });
            answers.push(match value {
                Err(e) => Err(e),
                Ok(None) => {
                    panic!("NullPointerException: no ContainingPackageLookupValue for {key:?}")
                }
                Ok(Some(value)) if !value.has_containing_package() => Ok(None),
                Ok(Some(value)) => Ok(Some((
                    value.get_containing_package_name().clone(),
                    value.get_containing_package_root().clone(),
                ))),
            });
        }
        Ok(Some(answers))
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeParser.java:341 Hints.getPathLevelHintedInclusions
    fn get_glob_matches(
        &mut self,
        globs: &[blaze_exec::exec::action_execution_context::GlobRead],
    ) -> Result<
        Option<
            Vec<
                Result<
                    Vec<blaze_vfs::PathFragment>,
                    blaze_exec::exec::action_execution_context::GlobReadError,
                >,
            >,
        >,
        ExecException,
    > {
        use blaze_exec::exec::action_execution_context::GlobReadError;
        use blaze_packages::exceptions::{NoSuchPackageException, NoSuchPackageKind};
        use blaze_sky_loading::globs::{GlobDescriptor, GlobValue};
        // GlobValue.key(packageName, packageRoot, pattern, Globber.Operation.FILES, subdir): an
        // InvalidGlobPatternException makes no key.
        let keys: Vec<Option<GlobDescriptor>> = globs
            .iter()
            .map(|g| {
                GlobValue::key(
                    g.package.clone(),
                    g.package_root.clone(),
                    &g.pattern,
                    blaze_packages::package::GlobberOperation::Files,
                    g.subdir.clone(),
                )
                .ok()
            })
            .collect();
        if self.env.values_missing() {
            return Ok(None);
        }
        let sky_keys: Vec<SkyKey> = keys.iter().flatten().cloned().map(SkyKey::new).collect();
        // Java: InterruptedException out of getValuesAndExceptions (review round 3, IS-3).
        let result = self
            .env
            .get_values_and_exceptions(&sky_keys)
            .map_err(|_| ExecException::Interrupted)?;
        if self.env.values_missing() && !self.env.in_error_bubbling() {
            return Ok(None);
        }
        let mut answers = Vec::with_capacity(keys.len());
        for key in &keys {
            let Some(key) = key else {
                answers.push(Err(GlobReadError::InvalidPattern));
                continue;
            };
            // getOrThrow(globKey, IOException.class, BuildFileNotFoundException.class)
            let value = result.get_or_throw_with(key, |e| {
                let caught = e
                    .downcast_ref::<blaze_sky_loading::io::IOException>()
                    .is_some()
                    || e.downcast_ref::<NoSuchPackageException>()
                        .is_some_and(|n| n.kind() == NoSuchPackageKind::BuildFileNotFound);
                caught.then(|| e.clone())
            });
            answers.push(match value {
                Err(e) => Err(GlobReadError::Failed(e)),
                Ok(None) => panic!("NullPointerException: no GlobValue for {key:?}"),
                Ok(Some(value)) => Ok(value.get_matches().iter().cloned().collect()),
            });
        }
        Ok(Some(answers))
    }
}
