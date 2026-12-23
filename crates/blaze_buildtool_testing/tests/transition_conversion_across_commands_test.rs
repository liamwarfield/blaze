//! A user-defined transition converted in two commands of one server with a kept graph (review
//! condition N-1 of the engine and execution re-check at checkpoint 58c,
//! docs/reviews/2026-12-23-engine-exec-58c.md).
//!
//! Java basis: `transition()` makes one `StarlarkDefinedConfigTransition`
//! (src/main/java/com/google/devtools/build/lib/rules/config/ConfigGlobalLibrary.java:71
//! ConfigGlobalLibrary.transition → StarlarkDefinedConfigTransition.java:272
//! StarlarkDefinedConfigTransition.newRegularTransition), and the attribute that names it keeps
//! that object in its transition factory (StarlarkAttrModule.java:537
//! `new StarlarkAttributeTransitionProvider(starlarkDefinedTransition)`), so every later
//! analysis, in this command or in a later one of the same server, uses that one object for as
//! long as the graph keeps the `.bzl`'s value.
//!
//! PORT: Blaze-only test. Blaze's analysis converts the loading-phase object into its own type
//! (blaze_analysis `starlark_defined_config_transition_of`) and keeps the conversion in the
//! object's slot (`FrozenStarlarkDefinedConfigTransition::get_or_init_converted`, checkpoint
//! 58c's shape D). This test shows the second command reads the same object from the kept
//! `BzlLoadValue` and gets the first command's conversion from it (the same `Arc`, no second
//! conversion), with the object's heap alive. It has no red run: a tree without shape D has no
//! slot to read, so the test does not compile there.

use std::any::Any;
use std::sync::{Arc, Weak};

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_cmdline::label::Label;
use blaze_config::transitions::FrozenStarlarkDefinedConfigTransition;
use blaze_sky_loading::bzl_load::{BzlLoadKey, BzlLoadValue};
use blaze_skyframe::SkyKey;
use starlark::values::ValueLike;

const DEFS: &[&str] = &[
    "def _tr_impl(settings, attr):",
    r#"    print("n1 transition applied")"#,
    r#"    return {"//command_line_option:action_env": ["N1=1"]}"#,
    "",
    "tr = transition(",
    "    implementation = _tr_impl,",
    "    inputs = [],",
    r#"    outputs = ["//command_line_option:action_env"],"#,
    ")",
    "",
    "def _leaf_impl(ctx):",
    r#"    o = ctx.actions.declare_file(ctx.label.name + ".out")"#,
    r#"    ctx.actions.write(o, "leaf")"#,
    "    return [DefaultInfo(files = depset([o]))]",
    "",
    "leaf = rule(implementation = _leaf_impl)",
    "",
    "def _top_impl(ctx):",
    "    return [DefaultInfo(files = depset(transitive = [d[DefaultInfo].files for d in ctx.attr.deps]))]",
    "",
    r#"top = rule(implementation = _top_impl, attrs = {"deps": attr.label_list(cfg = tr)})"#,
];

const BUILD: &[&str] = &[
    r#"load(":defs.bzl", "leaf", "top")"#,
    r#"leaf(name = "l")"#,
    r#"top(name = "t1", deps = [":l"])"#,
    r#"top(name = "t2", deps = [":l"])"#,
];

/// What the kept graph holds of `//:defs.bzl`'s `tr` after a command: the object's address, the
/// conversion in its slot (the read panics if the slot is empty), and whether the object's heap
/// is alive (debug builds; always true in release builds).
struct Seen {
    object: usize,
    converted: Arc<dyn Any + Send + Sync>,
    heap_alive: bool,
}

fn seen_after(t: &BuildIntegrationTestCase, command: &str) -> Seen {
    let evaluator = t
        .get_kept_evaluator()
        .expect("the graph kept by the server");
    let key = SkyKey::new(BzlLoadKey::key_for_build(Label::parse_canonical_unchecked(
        "//:defs.bzl",
    )));
    let bzl = evaluator
        .get_existing_value(&key)
        .unwrap_or_else(|| panic!("{command}: no value of //:defs.bzl in the kept graph"))
        .downcast::<BzlLoadValue>()
        .unwrap_or_else(|_| panic!("{command}: not a BzlLoadValue"));
    let tr = bzl
        .get_module()
        .get("tr")
        .unwrap_or_else(|e| panic!("{command}: no `tr` in //:defs.bzl: {e}"));
    let object = tr
        .value()
        .downcast_ref::<FrozenStarlarkDefinedConfigTransition>()
        .unwrap_or_else(|| panic!("{command}: `tr` is not a transition object"));
    Seen {
        object: std::ptr::from_ref(object) as usize,
        converted: object.get_or_init_converted(|| {
            panic!(
                "{command}: the object's slot is empty (the analysis did not convert through it)"
            )
        }),
        heap_alive: object.heap_stamp().is_alive(),
    }
}

#[test]
fn blaze_only_a_kept_transition_object_gives_its_conversion_to_the_next_command() {
    let mut t = BuildIntegrationTestCase::new();
    t.write("defs.bzl", DEFS);
    t.write("BUILD.bazel", BUILD);

    // Command 1 analyses //:t1, whose dep edge goes through `tr`.
    assert!(t.build_target(&["//:t1"]).is_success(), "command 1");
    t.assert_contains_event("n1 transition applied");
    let first = seen_after(&t, "command 1");
    assert!(first.heap_alive, "command 1: the object's heap is freed");
    // Only a weak handle crosses the command: the test itself keeps nothing of the object or its
    // conversion alive.
    let first_object = first.object;
    let first_converted: Weak<dyn Any + Send + Sync> = Arc::downgrade(&first.converted);
    drop(first);

    // Command 2 changes an option (the analysis values are discarded, the loading values are
    // kept), re-analyses //:t1 and analyses //:t2, both through `tr`.
    t.clear_events();
    t.add_options(&["--define=n1=2"]);
    assert!(
        t.build_target(&["//:t1", "//:t2"]).is_success(),
        "command 2"
    );
    t.assert_contains_event("n1 transition applied");
    let second = seen_after(&t, "command 2");
    assert_eq!(
        second.object, first_object,
        "command 2 reads another transition object (the .bzl was loaded again)"
    );
    let kept = first_converted
        .upgrade()
        .expect("command 1's conversion was dropped between the commands");
    assert!(
        Arc::ptr_eq(&second.converted, &kept),
        "command 2's object holds another conversion than command 1's"
    );
    assert!(second.heap_alive, "command 2: the object's heap is freed");
}
