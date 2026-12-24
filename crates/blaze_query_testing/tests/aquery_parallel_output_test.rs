//! Blaze-only tests of aquery's parallel output on an analyzed workspace: the proto output
//! callback's `process_output_in_parallel` (ActionGraphProtoOutputFormatterCallback.java:152)
//! and the task building of `dumpSkyframeStateInParallel`
//! (SequencedSkyframeExecutor.java:564), reached through `BuildTool.dumpSkyframeStateAfterBuild`
//! (BuildTool.java:774). No Java test covers either (review N2 of
//! docs/reviews/2026-12-23-aquery-parallel-output-d3-recheck.md).
//!
//! Not oracle-checked as a whole output: the order of the messages and their ids depend on how
//! the tasks interleave, in Java as here (ActionGraphProtoOutputFormatterCallback.java:164), so
//! the tests check what does not depend on it. The shape comes from the oracle record
//! ~/.cache/blaze/work/query-6/tp-oracle/textproto.txt (sha256
//! 5ed1a8f45969d5284f3d3f36318b1d8d60d9a4c617f5e88c2e37780f481a216b; `aquery
//! --output=textproto //dp:b` on one genrule, Bazel 9.3.2): the genrule gives one `targets`
//! block with its label (lines 5-9) and one `actions` block whose `target_id` is that target's
//! id (line 77) and whose mnemonic is "Genrule" (line 79). A target is printed once in a dump:
//! its id is cached and its message streamed only on the first lookup
//! (BaseCache.java:46-70).

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use blaze_cquery::aquery::aquery_action_filter::AqueryActionFilter;
use blaze_cquery::aquery::get_default_output_formatters;
use blaze_cquery::buildtool::aquery_processor::DumpSkyframeStateAfterBuild;
use blaze_optdefs::command::aquery_options::AqueryOptions;
use blaze_optdefs::command::keep_going_option::KeepGoingOption;
use blaze_optdefs::command::loading_phase_threads_option::LoadingPhaseThreadsOption;
use blaze_options::{OptionsClass, OptionsParser};
use blaze_query::query::output::output_formatter::OutputStream;
use blaze_query_testing::PostAnalysisNodes;
use blaze_sky_top::build_tool::{AqueryDumpAfterBuild, BuildRequest};
use blaze_vfs::PathFragment;
use common::{AbstractQueryTest, Suite};
use parking_lot::Mutex;

const GENRULES: &str = "genrule(
    name = \"a1\",
    outs = [\"a1.out\"],
    cmd = \"touch $@\",
)

genrule(
    name = \"a2\",
    outs = [\"a2.out\"],
    cmd = \"touch $@\",
)

genrule(
    name = \"a3\",
    outs = [\"a3.out\"],
    cmd = \"touch $@\",
)
";

const LABELS: [&str; 3] = ["//a:a1", "//a:a2", "//a:a3"];

/// A top-level message of the textproto output: its field name and the `key: value` lines of
/// its own level (nested messages are skipped).
struct Block {
    name: String,
    fields: Vec<(String, String)>,
}

impl Block {
    fn field(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// The top-level messages of a textproto output, each written as `name {`, its fields one per
/// line and `}` (PrintTask.java:134).
fn blocks(output: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut depth = 0usize;
    for line in output.lines() {
        if let Some(name) = line.strip_suffix(" {") {
            if depth == 0 {
                blocks.push(Block {
                    name: name.to_owned(),
                    fields: Vec::new(),
                });
            }
            depth += 1;
        } else if line == "}" {
            depth = depth.checked_sub(1).expect("a `}` without its message");
        } else if depth == 1 {
            let (key, value) = line.split_once(": ").expect("a `key: value` line");
            blocks
                .last_mut()
                .expect("a field outside a message")
                .fields
                .push((key.to_owned(), value.to_owned()));
        }
    }
    assert_eq!(depth, 0, "an unclosed message");
    blocks
}

/// The ids of the `targets` messages of `LABELS`, each of which must be printed exactly once.
fn target_ids_of_labels(blocks: &[Block]) -> BTreeMap<String, String> {
    let mut ids = BTreeMap::new();
    for block in blocks.iter().filter(|b| b.name == "targets") {
        let label = block.field("label").expect("a target's label");
        let label = label.trim_matches('"');
        if LABELS.contains(&label) {
            let id = block.field("id").expect("a target's id").to_owned();
            assert!(
                ids.insert(label.to_owned(), id).is_none(),
                "{label} is printed twice"
            );
        }
    }
    assert_eq!(
        ids.keys().map(String::as_str).collect::<Vec<_>>(),
        LABELS.to_vec()
    );
    ids
}

/// The `target_id` of every `actions` message with the mnemonic "Genrule".
fn genrule_action_target_ids(blocks: &[Block]) -> Vec<String> {
    blocks
        .iter()
        .filter(|b| b.name == "actions" && b.field("mnemonic") == Some("\"Genrule\""))
        .map(|b| {
            b.field("target_id")
                .expect("an action's target id")
                .to_owned()
        })
        .collect()
}

#[test]
fn blaze_only_textproto_output_in_parallel_prints_each_target_and_its_action_once() {
    let mut t = AbstractQueryTest::new(Suite::Aquery);
    t.write_file("a/BUILD", &[GENRULES]);
    let result = t.eval_result("//a:all");
    let Some(PostAnalysisNodes::Aquery(nodes)) = result.nodes else {
        panic!("an aquery result");
    };
    assert_eq!(nodes.len(), 3);
    let env = t
        .helper
        .get_action_graph_query_environment(&["//a:all".to_owned()], &[])
        .unwrap_or_else(|e| panic!("getPostAnalysisQueryEnvironment threw: {e:?}"));
    let options = AqueryOptions::default();
    let action_filters = AqueryActionFilter::empty_instance();
    let sink: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let out: OutputStream = sink.clone();
    {
        let callbacks = get_default_output_formatters(
            &env,
            &options,
            t.helper.t.event_handler(),
            out,
            &action_filters,
        );
        let callback = callbacks
            .iter()
            .find(|c| c.get_name() == "textproto")
            .expect("the textproto callback");
        // The textproto handler is a StreamedConsumingOutputHandler, so processOutput takes the
        // parallel path (ActionGraphProtoOutputFormatterCallback.java:117-119).
        callback
            .process_output(&nodes)
            .unwrap_or_else(|e| panic!("processOutput threw: {e:?}"));
        callback
            .close(false)
            .unwrap_or_else(|e| panic!("close threw: {e:?}"));
    }
    let output = String::from_utf8(sink.lock().clone()).expect("UTF-8 output");
    let blocks = blocks(&output);
    let ids = target_ids_of_labels(&blocks);
    let mut action_target_ids = genrule_action_target_ids(&blocks);
    action_target_ids.sort();
    let mut expected: Vec<String> = ids.values().cloned().collect();
    expected.sort();
    assert_eq!(action_target_ids, expected, "{output}");
}

#[test]
fn blaze_only_skyframe_state_in_parallel_prints_each_target_and_its_action_once() {
    let mut t = AbstractQueryTest::new(Suite::Aquery);
    t.write_file("a/BUILD", &[GENRULES]);
    // Analyzes //a:all; the dump below reads the values the analysis left in the graph.
    t.eval_result("//a:all");
    // The two options classes BuildRequest's constructor requires, at their defaults.
    let mut options = OptionsParser::builder()
        .options_classes(&[KeepGoingOption::class(), LoadingPhaseThreadsOption::class()])
        .build()
        .unwrap_or_else(|e| panic!("{}", e.get_message()));
    options
        .parse(&[])
        .unwrap_or_else(|e| panic!("OptionsParsingException: {}", e.get_message()));
    let request = BuildRequest::new("build", &options, vec!["//a:all".to_owned()], true, true);
    let output_base = t.helper.t.output_base.clone();
    let dump = DumpSkyframeStateAfterBuild {
        reporter: t.helper.t.event_handler(),
        output_base: output_base.clone(),
        streaming_log_file_uploads: false,
        start_streaming_upload: Box::new(|| unreachable!("no streamed upload")),
    };
    let executor = t.helper.t.skyframe_executor();
    // The textproto handler is a StreamedConsumingOutputHandler, so dumpActionGraph takes
    // dumpSkyframeStateInParallel (AqueryProcessor.java:136-139).
    dump.dump_skyframe_state_after_build(
        executor,
        &request,
        "textproto",
        Some(&PathFragment::create("aq.textproto")),
    )
    .unwrap_or_else(|e| panic!("dumpSkyframeStateAfterBuild threw: {e}"));
    let path = output_base.get_relative(&PathFragment::create("aq.textproto"));
    let output = std::fs::read_to_string(path.get_path_string()).expect("the dump file");
    let blocks = blocks(&output);
    let ids = target_ids_of_labels(&blocks);
    // The dump covers every configured target in the graph; each of the three genrules has
    // exactly one Genrule action.
    let action_target_ids = genrule_action_target_ids(&blocks);
    for (label, id) in &ids {
        assert_eq!(
            action_target_ids.iter().filter(|t| *t == id).count(),
            1,
            "the actions of {label}:\n{output}"
        );
    }
    let all: BTreeSet<&String> = ids.values().collect();
    assert_eq!(all.len(), 3);
}
