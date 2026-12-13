//! The binary's Starlark environment holds the rule sets' real objects, not `blaze_packages`'
//! loading stand-ins (`RuleSetObjects::stand_ins`, test and dev-tool only).
//!
//! PORT: no Java counterpart. Java has one object per rule set; Blaze's loading crates cannot
//! see `blaze_rules`, so the real objects come in through `RuleSetObjects` and this test keeps
//! the stand-ins out of the environment `SkyframeExecutor` builds.

use blaze_packages::builtins::cc_internal::CcStarlarkInternal;
use blaze_packages::builtins::java_common::JavaStarlarkCommon;
use blaze_packages::builtins::registered::RepositoryModuleObject;
use blaze_packages::builtins::stubs::{PyBuiltinsLoading, StubObject};
use blaze_packages::starlark_defs::builtin_providers::{BuiltinConstructor, BuiltinProvider};
use starlark::environment::Module;
use starlark::values::Value;
use starlark::values::ValueLike;

use crate::testing::BuildViewTestCase;

fn is_stand_in(v: Value) -> bool {
    v.downcast_ref::<StubObject>().is_some()
        || v.downcast_ref::<RepositoryModuleObject>().is_some()
        || v.downcast_ref::<PyBuiltinsLoading>().is_some()
        || v.downcast_ref::<CcStarlarkInternal>().is_some()
        || v.downcast_ref::<JavaStarlarkCommon>().is_some()
}

#[test]
fn binary_environment_has_no_stand_ins() {
    let mut t = BuildViewTestCase::new();
    let env = t
        .skyframe_executor()
        .get_analysis_services()
        .expect("analysis services")
        .bazel_starlark_environment
        .clone();

    Module::with_temp_heap(|m| {
        let builtins = m
            .heap()
            .access_owned_frozen_value(&env.get_builtins_bzl_env()["_builtins"].value);
        let internal = builtins
            .get_attr("internal", m.heap())
            .expect("_builtins.internal")
            .expect("_builtins.internal");
        for name in [
            "cc_internal",
            "cc_common",
            "java_common_internal_do_not_use",
            "py_builtins",
            "apple_common",
        ] {
            let v = internal
                .get_attr(name, m.heap())
                .unwrap_or_else(|e| panic!("_builtins.internal.{name}: {e:?}"))
                .unwrap_or_else(|| panic!("_builtins.internal.{name} is missing"));
            assert!(
                !is_stand_in(v),
                "_builtins.internal.{name} is a stand-in: {v}"
            );
        }

        for (name, entry) in env.get_uninjected_build_bzl_env() {
            let v = m.heap().access_owned_frozen_value(&entry.value);
            assert!(!is_stand_in(v), ".bzl toplevel {name} is a stand-in: {v}");
            if let Some(p) = v.downcast_ref::<BuiltinProvider>() {
                assert!(
                    !matches!(p.provider.constructor, BuiltinConstructor::Unported(_)),
                    ".bzl toplevel {name} has the loading provider's unported constructor"
                );
            }
        }
    });
}
