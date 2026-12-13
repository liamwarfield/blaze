//! Change pruning through a tree artifact across commands of one server (exec-6, root's task of
//! 2026-12-13 with the port of `ActionExecutionValue.equals` and `TreeArtifactValue.equals`).
//! Blaze-only (no JUnit class at the pin builds this sequence); the expected outcomes are the
//! oracle's: `~/.cache/blaze/work/exec-6/tr.sh` (workspace `c4-ws/tr`), output
//! `tr-bazel.txt`, run on 2026-12-13 after the 1213b suites:
//!
//! 1. build `//tr:c`: "3 processes: 1 internal, 2 linux-sandbox." (both actions run);
//! 2. `touch tr/in.txt` (same content): "1 process: 1 action cache hit, 1 internal.": the
//!    producer is re-evaluated, hits the action cache and gives a tree equal to the old one, so
//!    the consumer is pruned (not even checked against the action cache);
//! 3. new content in `tr/in.txt`: "2 processes: 1 action cache hit, 1 internal, 1
//!    linux-sandbox.": the producer runs again and writes the same bytes, but the consumer is
//!    checked (and hits the action cache);
//! 4. new content in `tr/content.txt`: "3 processes: 1 internal, 2 linux-sandbox.";
//! 5. the same build again: "1 process: 1 internal.".
//!
//! Step 3 is Java's equality, not a missed pruning: `RegularFileArtifactValue.equals` compares
//! the contents proxy (ctime and inode) besides digest and size (FileArtifactValue.java:600-602),
//! so the children of a tree written again are not equal to the old ones, and
//! `TreeArtifactValue.equals` compares the children (TreeArtifactValue.java:399). (This corrects
//! the earlier note that treating trees as unequal is only "less pruning": the oracle's step 2
//! shows the consumer is not checked at all.)
//!
//! The process counts map to the action events: an "action cache hit" is a `CachedActionEvent`
//! (the hits of `ActionCacheStatistics`, SpawnStats.java:77, counted where
//! SkyframeActionExecutor.java:852 posts the event), an executed action an
//! `ActionCompletionEvent` (SkyframeActionExecutor.java:1204). The internal process is the
//! workspace status action, not one of these two.
//!
//! Before (keys.rs `values_equal` treated a tree value as never equal, the negative control of
//! 2026-12-13): step 2 recorded a cache hit of the consumer too.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_buildtool_testing::action_event_recorder::ActionEventRecorder;

const PRODUCER: &str = "Producing the tree";
const CONSUMER: &str = "Consuming the tree";

fn set_up() -> (BuildIntegrationTestCase, Arc<ActionEventRecorder>) {
    let t = BuildIntegrationTestCase::new();
    // tr.sh's tr/defs.bzl, with progress messages to name the actions (not part of the keys).
    t.write(
        "tr/defs.bzl",
        &[
            "def _prod(ctx):",
            "    d = ctx.actions.declare_directory(ctx.label.name + \".d\")",
            "    ctx.actions.run_shell(",
            "        inputs = [ctx.file.src, ctx.file.content],",
            "        outputs = [d],",
            "        command = \"cat $1 > /dev/null; cp $2 $3/a\",",
            "        arguments = [ctx.file.src.path, ctx.file.content.path, d.path],",
            "        mnemonic = \"Prod\",",
            "        progress_message = \"Producing the tree\",",
            "    )",
            "    return [DefaultInfo(files = depset([d]))]",
            "",
            "prod = rule(_prod, attrs = {",
            "    \"src\": attr.label(allow_single_file = True),",
            "    \"content\": attr.label(allow_single_file = True),",
            "})",
            "",
            "def _cons(ctx):",
            "    o = ctx.actions.declare_file(ctx.label.name + \".out\")",
            "    ctx.actions.run_shell(",
            "        inputs = ctx.files.dir,",
            "        outputs = [o],",
            "        command = \"cat $1/a > $2\",",
            "        arguments = [ctx.files.dir[0].path, o.path],",
            "        mnemonic = \"Cons\",",
            "        progress_message = \"Consuming the tree\",",
            "    )",
            "    return [DefaultInfo(files = depset([o]))]",
            "",
            "cons = rule(_cons, attrs = {\"dir\": attr.label()})",
        ],
    );
    t.write(
        "tr/BUILD.bazel",
        &[
            "load(\":defs.bzl\", \"cons\", \"prod\")",
            "",
            "prod(name = \"p\", src = \"in.txt\", content = \"content.txt\")",
            "",
            "cons(name = \"c\", dir = \":p\")",
        ],
    );
    t.write("tr/in.txt", &["one"]);
    t.write("tr/content.txt", &["A"]);
    let recorder = ActionEventRecorder::new();
    t.register_subscriber(recorder.clone());
    (t, recorder)
}

/// The producer and consumer among `events`, in a fixed order.
fn ours(events: Vec<String>) -> Vec<&'static str> {
    let mut out = Vec::new();
    for name in [PRODUCER, CONSUMER] {
        if events.iter().any(|e| e == name) {
            out.push(name);
        }
    }
    out
}

/// Builds `//tr:c`; returns (the executed actions, the action cache hits) of ours.
fn build(
    t: &mut BuildIntegrationTestCase,
    recorder: &ActionEventRecorder,
) -> (Vec<&'static str>, Vec<&'static str>) {
    recorder.clear();
    assert!(t.build_target(&["//tr:c"]).is_success());
    (
        ours(recorder.get_action_completion_events()),
        ours(recorder.get_cached_action_events()),
    )
}

/// Asserts one step's outcome; a mismatch is also printed on one line (the focused-test tools
/// show only the lines with "FAILED").
fn check(step: u32, got: (Vec<&str>, Vec<&str>), expected: (Vec<&str>, Vec<&str>)) {
    if got != expected {
        eprintln!("FAILED step {step}: got {got:?}, expected {expected:?}");
    }
    assert_eq!(got, expected, "step {step}");
}

#[test]
fn equal_tree_after_action_cache_hit_prunes_consumer() {
    let (mut t, recorder) = set_up();
    // Step 1.
    check(
        1,
        build(&mut t, &recorder),
        (vec![PRODUCER, CONSUMER], vec![]),
    );
    // Step 2: `sleep 1; touch tr/in.txt`.
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::File::options()
        .append(true)
        .open(t.get_workspace().join("tr/in.txt"))
        .unwrap()
        .set_modified(SystemTime::now())
        .unwrap();
    check(2, build(&mut t, &recorder), (vec![], vec![PRODUCER]));
    // Step 3.
    t.write("tr/in.txt", &["two"]);
    check(
        3,
        build(&mut t, &recorder),
        (vec![PRODUCER], vec![CONSUMER]),
    );
    // Step 4.
    t.write("tr/content.txt", &["B"]);
    check(
        4,
        build(&mut t, &recorder),
        (vec![PRODUCER, CONSUMER], vec![]),
    );
    // Step 5.
    check(5, build(&mut t, &recorder), (vec![], vec![]));
}
