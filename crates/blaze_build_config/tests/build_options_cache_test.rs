//! Port of `src/test/java/com/google/devtools/build/lib/analysis/config/BuildOptionsCacheTest.java`.

use std::sync::Arc;

use blaze_build_config::build_options::{BuildOptions, BuildOptionsView};
use blaze_build_config::build_options_cache::BuildOptionsCache;
use blaze_build_config::fragment_options_class::CORE_OPTIONS;
use blaze_optdefs::fragment::core_options::CoreOptions;

/// Simple value class for testing the context parameter.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Context {
    val: String,
}

impl Context {
    fn new(val: &str) -> Context {
        Context {
            val: val.to_owned(),
        }
    }
}

fn cache() -> BuildOptionsCache<Context> {
    BuildOptionsCache::new(Box::new(|options, context, _unused| {
        // BuildOptionsView clone = options.clone(); clone.get(CoreOptions.class).cpu = ...
        let mut clone = options.clone().underlying().clone();
        clone.get_mut::<CoreOptions>().unwrap().cpu = context.val.clone();
        clone
    }))
}

fn create_options(args: &[&str]) -> BuildOptions {
    BuildOptions::of_args(&[&CORE_OPTIONS], args).unwrap()
}

fn view(options: &BuildOptions) -> BuildOptionsView<'_> {
    BuildOptionsView::new(options, vec![&CORE_OPTIONS])
}

fn assert_cpu(options: &BuildOptions, expected: &str) {
    assert_eq!(options.get::<CoreOptions>().unwrap().cpu, expected);
}

fn assert_host_cpu(options: &BuildOptions, expected: &str) {
    assert_eq!(options.get::<CoreOptions>().unwrap().host_cpu, expected);
}

// Java: BuildOptionsCacheTest.appliesTransitionFunction
#[test]
fn applies_transition_function() {
    let cache = cache();
    let from = create_options(&["--cpu=default"]);
    let to = cache.apply_transition(&view(&from), Context::new("abc"), None);
    assert_cpu(&from, "default"); // No change.
    assert_cpu(&to, "abc");
}

// Java: BuildOptionsCacheTest.cachesTransition
#[test]
fn caches_transition() {
    let cache = cache();
    let to1 = cache.apply_transition(
        &view(&create_options(&["--cpu=default"])),
        Context::new("abc"),
        None,
    );
    let to2 = cache.apply_transition(
        &view(&create_options(&["--cpu=default"])),
        Context::new("abc"),
        None,
    );
    assert!(Arc::ptr_eq(&to2, &to1));
}

// Java: BuildOptionsCacheTest.cacheKeyRespectsFromOptions
#[test]
fn cache_key_respects_from_options() {
    let cache = cache();
    let to1 = cache.apply_transition(
        &view(&create_options(&["--cpu=default", "--host_cpu=one"])),
        Context::new("abc"),
        None,
    );
    let to2 = cache.apply_transition(
        &view(&create_options(&["--cpu=default", "--host_cpu=two"])),
        Context::new("abc"),
        None,
    );
    assert_cpu(&to1, "abc");
    assert_cpu(&to2, "abc");
    assert_host_cpu(&to1, "one");
    assert_host_cpu(&to2, "two");
}

// Java: BuildOptionsCacheTest.cacheKeyRespectsContext
#[test]
fn cache_key_respects_context() {
    let cache = cache();
    let to1 = cache.apply_transition(
        &view(&create_options(&["--cpu=default"])),
        Context::new("abc"),
        None,
    );
    let to2 = cache.apply_transition(
        &view(&create_options(&["--cpu=default"])),
        Context::new("xyz"),
        None,
    );
    assert_cpu(&to1, "abc");
    assert_cpu(&to2, "xyz");
}

// Java: BuildOptionsCacheTest.doesNotRetainFromOptions
// PORT: Java checks with a WeakReference and GcFinalization that the cache does not keep the
// source options alive. The Rust cache borrows the source only for the call and keys on its
// checksum (a `String`), so the source can be dropped right after; what remains checkable is
// that the entry is still found from an equal source afterwards.
#[test]
fn does_not_retain_from_options() {
    let cache = cache();
    let from = create_options(&["--cpu=default"]);
    let first = cache.apply_transition(&view(&from), Context::new("abc"), None);
    drop(from);
    let again = cache.apply_transition(
        &view(&create_options(&["--cpu=default"])),
        Context::new("abc"),
        None,
    );
    assert!(Arc::ptr_eq(&first, &again));
}
