//! Port of the `DiscoveryTest` cases that need MODULE.bazel evaluation
//! (src/test/java/com/google/devtools/build/lib/bazel/bzlmod/DiscoveryTest.java).
//!
//! The other cases are ported in `blaze_bzlmod_model/tests/discovery_test.rs` over a module file
//! loader that stands in for `ModuleFileFunction`. Here, as in Java, a test SkyFunction
//! (`DiscoveryFunction`, key `test_discovery`) runs `Discovery.run(env, root)` over the
//! MODULE_FILE function and a [`FakeRegistry`].

mod skyframe_common;

use std::fmt;
use std::sync::Arc;

use blaze_bzlmod::skyframe::ModuleFileKey;
use blaze_bzlmod::skyframe::resolution_function::run_discovery;
use blaze_bzlmod_model::{InterimModule, ModuleKey, Registry};
use blaze_skyframe::{
    ComputeError, FunctionHermeticity, Key, SkyFunctionException, SkyFunctionName, SkyKey,
    Transience,
};
use indexmap::IndexMap;
use skyframe_common::*;

/// `DiscoveryValue`: the discovered graph and the registry file hashes as strings.
// Java: src/test/java/com/google/devtools/build/lib/bazel/bzlmod/DiscoveryTest.java:92 DiscoveryTest.DiscoveryValue
struct DiscoveryValue {
    dep_graph: IndexMap<ModuleKey, InterimModule>,
    #[allow(dead_code)]
    registry_file_hashes: IndexMap<String, Option<String>>,
}

/// `DiscoveryValue.KEY`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct DiscoveryKey;

impl fmt::Debug for DiscoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("test_discovery")
    }
}

impl Key for DiscoveryKey {
    type Value = DiscoveryValue;
    const FUNCTION: SkyFunctionName = SkyFunctionName("test_discovery");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/bzlmod/DiscoveryTest.java:101 DiscoveryTest.DiscoveryFunction.compute
fn discovery_function(
    env: &mut blaze_skyframe::Environment<'_>,
) -> Result<Option<DiscoveryValue>, ComputeError> {
    let Some(root) = env.get_value(ModuleFileKey::key_for_root_module())? else {
        return Ok(None);
    };
    let discovery_result = match run_discovery(env, root.as_root())? {
        Ok(r) => r,
        Err(e) => return Err(SkyFunctionException::new(e, Transience::Persistent).into()),
    };
    Ok(discovery_result.map(|r| DiscoveryValue {
        dep_graph: r.dep_graph,
        registry_file_hashes: r
            .registry_file_hashes
            .into_iter()
            .map(|(k, v)| (k, v.map(|c| c.to_string())))
            .collect(),
    }))
}

fn evaluate_discovery(h: &Harness) -> Arc<DiscoveryValue> {
    let result = h
        .evaluator_with(|b| {
            b.typed_function::<DiscoveryKey, _>(|_key, env| discovery_function(env))
        })
        .evaluate(&[SkyKey::new(DiscoveryKey)], &h.evaluation_context())
        .expect("not interrupted");
    assert_no_error(&result);
    result.get(&DiscoveryKey).expect("the discovery value")
}

fn dev_dependency_setup(h: &mut Harness) -> Arc<FakeRegistry> {
    h.scratch_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='0.1')",
            "bazel_dep(name='bbb',version='1.0')",
            "bazel_dep(name='ccc',version='1.0',dev_dependency=True)",
        ],
    );
    let registry = h
        .registry_factory
        .new_fake_registry("/foo")
        .add_module(
            create_module_key("bbb", "1.0"),
            &[
                "module(name='bbb', version='1.0')",
                "bazel_dep(name='ccc',version='2.0',dev_dependency=True)",
            ],
        )
        .add_module(
            create_module_key("ccc", "1.0"),
            &["module(name='ccc', version='1.0')"],
        )
        .add_module(
            create_module_key("ccc", "2.0"),
            &["module(name='ccc', version='2.0')"],
        );
    h.set_registries(&[registry.url()]);
    registry
}

fn entry(module: InterimModule) -> (ModuleKey, InterimModule) {
    (module.key.clone(), module)
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/bzlmod/DiscoveryTest.java:277 DiscoveryTest.testDevDependency
#[test]
fn test_dev_dependency() {
    let mut h = Harness::new();
    let registry = dev_dependency_setup(&mut h);

    let discovery_value = evaluate_discovery(&h);
    let expected: IndexMap<ModuleKey, InterimModule> = [
        entry(
            InterimModuleBuilder::create("aaa", "0.1")
                .set_key(ModuleKey::root())
                .add_dep("bbb", create_module_key("bbb", "1.0"))
                .add_dep("ccc", create_module_key("ccc", "1.0"))
                .build(),
        ),
        entry(
            InterimModuleBuilder::create("bbb", "1.0")
                .set_registry(registry.clone() as Arc<dyn Registry>)
                .build(),
        ),
        entry(
            InterimModuleBuilder::create("ccc", "1.0")
                .set_registry(registry as Arc<dyn Registry>)
                .build(),
        ),
    ]
    .into_iter()
    .collect();
    // containsExactly: the same entries in any order.
    assert_eq!(discovery_value.dep_graph, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/bzlmod/DiscoveryTest.java:312 DiscoveryTest.testIgnoreDevDependency
#[test]
fn test_ignore_dev_dependency() {
    let mut h = Harness::new();
    let registry = dev_dependency_setup(&mut h);
    // ModuleFileFunction.IGNORE_DEV_DEPS.set(differencer, true); INJECTED_REPOSITORIES is empty
    // in the harness.
    h.ignore_dev_deps = true;

    let discovery_value = evaluate_discovery(&h);
    let expected: IndexMap<ModuleKey, InterimModule> = [
        entry(
            InterimModuleBuilder::create("aaa", "0.1")
                .set_key(ModuleKey::root())
                .add_dep("bbb", create_module_key("bbb", "1.0"))
                .build(),
        ),
        entry(
            InterimModuleBuilder::create("bbb", "1.0")
                .set_registry(registry as Arc<dyn Registry>)
                .build(),
        ),
    ]
    .into_iter()
    .collect();
    assert_eq!(discovery_value.dep_graph, expected);
}
