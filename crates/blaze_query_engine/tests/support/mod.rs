//! The Mockito `QueryEnvironment` mocks of the engine tests (`mock(QueryEnvironment.class)`,
//! `when(env.getFunctions()).thenReturn(...)`): `get_functions` is stubbed; every other method
//! gives Mockito's default answer.
//!
//! Mockito 5.20.0 (the pin's `MODULE.bazel`), `RETURNS_DEFAULTS` (`ReturnsEmptyValues`): an
//! empty collection for a `Collection` or `Iterable`, `false` for a `boolean`, nothing for a
//! `void` method, and `null` for any other object. A Rust trait cannot return `null`: those
//! methods panic as the first use of the `null` would (a `NullPointerException`).

#![allow(dead_code)]

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use blaze_cmdline::{Label, PackageIdentifier};
use blaze_query_engine::detailed_exit_code::DetailedExitCode;
use blaze_query_engine::min_depth_uniquifier::MinDepthUniquifier;
use blaze_query_engine::{
    Callback, EvaluateExpression, InterruptedException, QueryEnvironment, QueryError,
    QueryException, QueryExpression, QueryExpressionContext, QueryFunction, QueryTaskFuture,
    Setting, TargetAccessor, ThreadSafeMutableSet, TransitiveLoadFilesHelper, Uniquifier,
};

/// The `null` a Mockito mock returns for an object type, at its first use.
fn mockito_null(method: &str) -> ! {
    panic!("NullPointerException: {method} of a Mockito mock returned null (RETURNS_DEFAULTS)")
}

pub struct MockEnvironment {
    pub functions: Vec<Arc<dyn QueryFunction<()>>>,
}

impl QueryEnvironment<()> for MockEnvironment {
    fn get_sibling_targets_in_package(&self, _target: &()) -> Result<Vec<()>, QueryError> {
        Ok(Vec::new())
    }

    fn get_targets_matching_pattern(
        &self,
        _owner: &QueryExpression,
        _pattern: &str,
        _callback: &dyn Callback<()>,
    ) -> QueryTaskFuture<()> {
        mockito_null("getTargetsMatchingPattern")
    }

    fn get_or_create(&self, _target: &()) {
        ()
    }

    fn get_fwd_deps(
        &self,
        _targets: &[()],
        _context: &QueryExpressionContext<()>,
    ) -> Result<Vec<()>, InterruptedException> {
        Ok(Vec::new())
    }

    fn get_reverse_deps(
        &self,
        _targets: &[()],
        _context: &QueryExpressionContext<()>,
    ) -> Result<Vec<()>, InterruptedException> {
        Ok(Vec::new())
    }

    fn get_transitive_closure(
        &self,
        _targets: &dyn ThreadSafeMutableSet<()>,
        _context: &QueryExpressionContext<()>,
    ) -> Result<Arc<dyn ThreadSafeMutableSet<()>>, InterruptedException> {
        mockito_null("getTransitiveClosure")
    }

    fn build_transitive_closure(
        &self,
        _caller: &QueryExpression,
        _target_nodes: &dyn ThreadSafeMutableSet<()>,
        _max_depth: Option<i32>,
    ) -> Result<(), QueryError> {
        Ok(())
    }

    fn get_nodes_on_path(
        &self,
        _from: &(),
        _to: &(),
        _context: &QueryExpressionContext<()>,
    ) -> Result<Vec<()>, InterruptedException> {
        Ok(Vec::new())
    }

    fn eval(
        &self,
        _expr: &QueryExpression,
        _context: &QueryExpressionContext<()>,
        _callback: &dyn Callback<()>,
    ) -> QueryTaskFuture<()> {
        mockito_null("eval")
    }

    fn create_evaluate_expression<'a>(
        &'a self,
        _expr: &QueryExpression,
        _context: &QueryExpressionContext<()>,
    ) -> Box<dyn EvaluateExpression<()> + 'a> {
        mockito_null("createEvaluateExpression")
    }

    fn create_thread_safe_mutable_set(&self) -> Arc<dyn ThreadSafeMutableSet<()>> {
        mockito_null("createThreadSafeMutableSet")
    }

    fn create_uniquifier(&self) -> Box<dyn Uniquifier<()>> {
        mockito_null("createUniquifier")
    }

    fn create_min_depth_uniquifier(&self) -> Box<dyn MinDepthUniquifier<()>> {
        mockito_null("createMinDepthUniquifier")
    }

    fn handle_error(
        &self,
        _expression: &QueryExpression,
        _message: &str,
        _detailed_exit_code: Option<&DetailedExitCode>,
    ) -> Result<(), QueryException> {
        Ok(())
    }

    fn get_transitive_load_files_helper(
        &self,
    ) -> Result<Box<dyn TransitiveLoadFilesHelper<()> + '_>, QueryException> {
        mockito_null("getTransitiveLoadFilesHelper")
    }

    fn transitive_load_files(
        &self,
        _targets: &[()],
        _also_add_build_files: bool,
        _seen_packages: &Mutex<HashSet<PackageIdentifier>>,
        _seen_bzl_labels: &Mutex<HashSet<Label>>,
        _uniquifier: &dyn Uniquifier<()>,
        _helper: &dyn TransitiveLoadFilesHelper<()>,
        _callback: &dyn Callback<()>,
    ) -> Result<(), QueryError> {
        Ok(())
    }

    fn get_accessor(&self) -> &dyn TargetAccessor<()> {
        mockito_null("getAccessor")
    }

    fn is_setting_enabled(&self, _setting: Setting) -> bool {
        false
    }

    fn get_functions(&self) -> Vec<Arc<dyn QueryFunction<()>>> {
        self.functions.clone()
    }
}
