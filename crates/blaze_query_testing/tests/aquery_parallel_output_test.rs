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
//!
//! The two tests after them are review 59's A1 and A2
//! (docs/reviews/2026-12-23-loading-analysis-query-59.md); their expectations come from reading
//! the Java named in each, not from the oracle. The last one is the processor's part of an
//! oracle case (an aquery over a template that cannot be read); its record is named there.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use blaze_cmdline::TargetPatternParser;
use blaze_cquery::aquery::aquery_action_filter::AqueryActionFilter;
use blaze_cquery::aquery::get_default_output_formatters;
use blaze_cquery::buildtool::aquery_processor::{AqueryProcessor, DumpSkyframeStateAfterBuild};
use blaze_cquery::buildtool::post_analysis_query_processor::{
    PostAnalysisQueryError, do_post_analysis_query, handle_post_analysis_query_result,
};
use blaze_events::EventKind;
use blaze_optdefs::command::aquery_options::AqueryOptions;
use blaze_optdefs::command::keep_going_option::KeepGoingOption;
use blaze_optdefs::command::loading_phase_threads_option::LoadingPhaseThreadsOption;
use blaze_options::{OptionsClass, OptionsParser};
use blaze_protos::analysis::ActionGraphContainer;
use blaze_protos::json::JsonFormat;
use blaze_query::query::output::output_formatter::OutputStream;
use blaze_query_testing::PostAnalysisNodes;
use blaze_sky_top::build_tool::{AqueryDumpAfterBuild, BuildRequest, BuildToolError};
use blaze_vfs::{PathFragment, file_system_utils};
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
    // FileSystemUtils.readContent through the test's file system, then the UTF-8 text the dump
    // wrote.
    let output = String::from_utf8(file_system_utils::read_content(&path).expect("the dump file"))
        .expect("UTF-8 dump text");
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

/// `BuildTool.dumpSkyframeStateAfterBuild` on the graph the last analysis left, written to
/// `file` under the output base; returns the dump's result and the file's text.
fn dump_after_build(
    t: &mut AbstractQueryTest,
    format: &str,
    file: &str,
) -> (Result<(), String>, String) {
    // The two options classes BuildRequest's constructor requires, at their defaults.
    let mut options = OptionsParser::builder()
        .options_classes(&[KeepGoingOption::class(), LoadingPhaseThreadsOption::class()])
        .build()
        .unwrap_or_else(|e| panic!("{}", e.get_message()));
    options
        .parse(&[])
        .unwrap_or_else(|e| panic!("OptionsParsingException: {}", e.get_message()));
    let request = BuildRequest::new("build", &options, vec!["//t:t".to_owned()], true, true);
    let output_base = t.helper.t.output_base.clone();
    let dump = DumpSkyframeStateAfterBuild {
        reporter: t.helper.t.event_handler(),
        output_base: output_base.clone(),
        streaming_log_file_uploads: false,
        start_streaming_upload: Box::new(|| unreachable!("no streamed upload")),
    };
    let executor = t.helper.t.skyframe_executor();
    let result = dump.dump_skyframe_state_after_build(
        executor,
        &request,
        format,
        Some(&PathFragment::create(file)),
    );
    let path = output_base.get_relative(&PathFragment::create(file));
    // FileSystemUtils.readContent through the test's file system, then the UTF-8 text the dump
    // wrote.
    let output = String::from_utf8(file_system_utils::read_content(&path).expect("the dump file"))
        .expect("UTF-8 dump text");
    (result, output)
}

/// A jsonproto output decoded (`JsonFormat.printer()` wrote it, MonolithicOutputHandler.java:82).
fn decode_jsonproto(output: &str, site: &str) -> ActionGraphContainer {
    let mut container = ActionGraphContainer::default();
    JsonFormat::parser()
        .merge(output, &mut container)
        .unwrap_or_else(|e| {
            panic!("{site}: the output is not an ActionGraphContainer: {e:?}\n{output}")
        });
    container
}

/// Review 59's A1: an aspect whose base is not a rule.
///
/// The fixture follows StarlarkDefinedAspectsTest.toplevelAspectOnFile (an aspect that does
/// nothing, applied at the top level to an exported file), with a rule target beside the file.
/// Java gives the file's aspect an `AspectValue` without actions (AspectFunction.java:332-340);
/// `dumpSkyframeState` hands it to `dumpAspect` (SequencedSkyframeExecutor.java:648-654),
/// whose loop over the actions (ActionGraphDump.java:314-316) runs zero times, so the
/// RuleConfiguredTarget check of `dumpSingleAction` (:166) is never reached and the dump ends
/// normally, with the rule target's one FileWrite action in it. jsonproto is a
/// MonolithicOutputHandler, so the dump is the sequential `dumpSkyframeState`
/// (AqueryProcessor.java:136-142).
#[test]
fn blaze_only_skyframe_state_dump_of_an_aspect_over_a_file_target_prints() {
    let mut t = AbstractQueryTest::new(Suite::Aquery);
    t.write_file(
        "t/defs.bzl",
        &[
            "def _a_impl(target, ctx):",
            "    return []",
            "a = aspect(implementation = _a_impl)",
            "def _r_impl(ctx):",
            "    out = ctx.actions.declare_file(ctx.label.name + '.out')",
            "    ctx.actions.write(out, 'x')",
            "    return [DefaultInfo(files = depset([out]))]",
            "r = rule(implementation = _r_impl)",
        ],
    );
    t.write_file(
        "t/BUILD",
        &[
            "load(':defs.bzl', 'r')",
            "exports_files(['f.txt'])",
            "r(name = 't')",
        ],
    );
    t.write_file("t/f.txt", &[""]);
    let analysis_result = t
        .helper
        .t
        .update_with_aspects(&["//t:defs.bzl%a"], &["//t:t", "//t:f.txt"])
        .unwrap_or_else(|e| panic!("update threw: {e:?}"));
    assert!(
        analysis_result
            .get_aspects_map()
            .keys()
            .any(|key| key.get_label().to_string() == "//t:f.txt"),
        "no top-level aspect over //t:f.txt"
    );
    let (result, output) = dump_after_build(&mut t, "jsonproto", "aq-a1.json");
    result.unwrap_or_else(|e| panic!("dumpSkyframeStateAfterBuild threw: {e}"));
    let container = decode_jsonproto(&output, "after build");
    let target = container
        .targets
        .iter()
        .find(|target| target.label == "//t:t")
        .unwrap_or_else(|| panic!("no target //t:t:\n{output}"));
    let mnemonics: Vec<&str> = container
        .actions
        .iter()
        .filter(|action| action.target_id == target.id)
        .map(|action| action.mnemonic.as_str())
        .collect();
    assert_eq!(mnemonics, ["FileWrite"], "{output}");
}

/// The messages a failed dump of //t:t (A2's fixture) has streamed when its substitution
/// fails: `dumpSingleAction` streams the rule class and the target (the target id,
/// ActionGraphDump.java:167-174; KnownTargets.java:37-47), the configuration (:248) and, with
/// `includeArtifacts` (true in both dumps: AqueryOptions' default, BuildTool.java:823), the
/// inputs and the output artifact with its path fragments (:264-278); the template content is
/// read (:281); then the substitution's value throws (:283-292). No action of //t:t follows
/// (`outputAction`, :295). Other targets' messages depend on the order of the graph's values and
/// are not checked.
fn assert_streamed_before_the_failure(output: &str, site: &str) {
    assert!(!output.is_empty(), "{site}: the output is empty");
    let container = decode_jsonproto(output, site);
    let rule_class = container
        .rule_classes
        .iter()
        .find(|rule_class| rule_class.name == "r")
        .unwrap_or_else(|| panic!("{site}: no rule class r:\n{output}"));
    let target = container
        .targets
        .iter()
        .find(|target| target.label == "//t:t")
        .unwrap_or_else(|| panic!("{site}: no target //t:t:\n{output}"));
    assert_eq!(target.rule_class_id, rule_class.id, "{site}:\n{output}");
    assert!(
        container
            .path_fragments
            .iter()
            .any(|fragment| fragment.label == "t.out"),
        "{site}: no path fragment of the output t.out:\n{output}"
    );
    assert!(
        !container
            .actions
            .iter()
            .any(|action| action.target_id == target.id),
        "{site}: an action of //t:t:\n{output}"
    );
}

/// Review 59's A2: the output handler is closed when the dump fails, before the failure is
/// reported.
///
/// The dump fails on a computed substitution: `ctx.actions.template_dict().add_joined` with a
/// `map_each` that returns an int, whose value `LazySubstitution.getValue` computes only when
/// asked and then throws an EvalException (TemplateDict.java:122-154).
/// `TemplateExpansionAction.computeKey` asks for it (TemplateExpansionAction.java:192-195), but
/// `getKey` turns that into KEY_ERROR (ActionKeyComputer.java:42-46), so the dump goes on to the
/// substitutions at ActionGraphDump.java:283-292, which throw TemplateExpansionException in both
/// dumps (`--skyframe_state` catches it at AqueryProcessor.java:117-120). The failure comes from
/// the analyzed graph alone: no file is changed after the analysis. The after-build dump has no
/// catch of its own: its exception leaves `dumpSkyframeStateAfterBuild` after the
/// try-with-resources has closed the handler, and its caller catches it (BuildTool.java:577).
///
/// Not oracle-checked: no record on the `--skyframe_state` path (the N3 record,
/// ~/.cache/blaze/work/debugger-fix/probe/n3-record.txt, covers only the post-analysis aquery
/// path); texts from AqueryProcessor.java:117-120 and ActionGraphDump.java:290. The test checks
/// that each dump failed, what its output holds, and the `--skyframe_state` failure's message
/// ("Error while expanding template: " and the exception's own message, review 59's P1); not the
/// after-build dump's text or either exit code.
///
/// Both dumps use jsonproto, a MonolithicOutputHandler, so each takes the sequential
/// `dumpSkyframeState` (AqueryProcessor.java:136-142) and its `close()` prints the container
/// built so far (MonolithicOutputHandler.java:81-84). The streamed handlers would not give a
/// fixed output: `dumpSkyframeStateInParallel` discards the queued messages on a failure
/// (SequencedSkyframeExecutor.java:613-614, StreamedConsumingOutputHandler.java:119-120).
/// Java closes the handler in both dumps whether the dump threw or not: the inner
/// try-with-resources at AqueryProcessor.java:88-103, inside the outer try whose catches report
/// the error (:113-128), and the try-with-resources at BuildTool.java:814-831.
#[test]
fn blaze_only_skyframe_state_dump_failure_still_writes_what_close_flushes() {
    let mut t = AbstractQueryTest::new(Suite::Aquery);
    t.write_file(
        "t/defs.bzl",
        &[
            "def _not_a_string(s):",
            "    return 1",
            "def _r_impl(ctx):",
            "    out = ctx.actions.declare_file(ctx.label.name + '.out')",
            "    d = ctx.actions.template_dict()",
            "    d.add_joined('%K%', depset(['x']), map_each = _not_a_string, join_with = ',')",
            "    ctx.actions.expand_template(",
            "        template = ctx.file.tpl,",
            "        output = out,",
            "        computed_substitutions = d,",
            "    )",
            "    return [DefaultInfo(files = depset([out]))]",
            "r = rule(",
            "    implementation = _r_impl,",
            "    attrs = {'tpl': attr.label(allow_single_file = True)},",
            ")",
        ],
    );
    t.write_file(
        "t/BUILD",
        &["load(':defs.bzl', 'r')", "r(name = 't', tpl = 'tpl.txt')"],
    );
    t.write_file("t/tpl.txt", &["a %K% b"]);
    t.helper
        .t
        .update(&["//t:t"])
        .unwrap_or_else(|e| panic!("update threw: {e:?}"));

    // `aquery --skyframe_state --output=jsonproto` (AqueryProcessor.dumpActionGraphFromSkyframe).
    let mut options = AqueryOptions::default();
    options.output_format = "jsonproto".to_owned();
    let sink: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let out: OutputStream = sink.clone();
    let output_base = t.helper.t.output_base.clone();
    let processor = AqueryProcessor::new(
        None,
        TargetPatternParser::new(
            PathFragment::empty_fragment(),
            blaze_cmdline::repository_name::MAIN.clone(),
            blaze_cmdline::repository_mapping::EMPTY.clone(),
        ),
        options,
        t.helper.t.event_handler(),
        out,
        output_base,
        true,
    )
    .unwrap_or_else(|e| panic!("AqueryActionFilterException: {e}"));
    let exit_code = processor.dump_action_graph_from_skyframe(t.helper.t.skyframe_executor());
    assert!(
        !exit_code.is_success(),
        "--skyframe_state: the dump succeeded"
    );
    // catch (TemplateExpansionException e): "Error while expanding template: " + e.getMessage()
    // (AqueryProcessor.java:117-120), the message being the one `dumpSingleAction` gives the
    // exception (ActionGraphDump.java:290).
    let expected = "Error while expanding template: Failed to expand template";
    assert_eq!(
        exit_code
            .get_failure_detail()
            .map(|failure_detail| failure_detail.message.as_str()),
        Some(expected),
        "--skyframe_state: the failure's message"
    );
    t.helper.t.assert_contains_event(expected);
    let output = String::from_utf8(sink.lock().clone()).expect("UTF-8 output");
    assert_streamed_before_the_failure(&output, "--skyframe_state");

    // `--experimental_aquery_dump_after_build_format=jsonproto`.
    let (result, output) = dump_after_build(&mut t, "jsonproto", "aq-a2.json");
    assert!(result.is_err(), "after build: the dump succeeded");
    assert_streamed_before_the_failure(&output, "after build");
}

/// A template that cannot be read ends a post-analysis aquery as an interruption.
/// `AqueryUtils.getTemplateContent` reads the template of every template action
/// (ActionGraphDump.java:280-281; AqueryUtils.java:111-118) and throws the IOException;
/// `OutputFormatterCallback.process` turns it into an InterruptedException
/// (OutputFormatterCallback.java:52-58), which neither `doPostAnalysisQuery`
/// (PostAnalysisQueryProcessor.java:240) nor `PostAnalysisQueryProcessor.process` catches, so
/// the callback is never closed and nothing is printed; BuildTool's `catch
/// (InterruptedException e)` then reports "build interrupted" (BuildTool.java:943-960).
///
/// Oracle record ~/.cache/blaze/work/debugger-fix/probe/n3-record.txt (sha256
/// 4c4946201adf2db3d3077a2c654bd3e057ea7b99b421df933b6578864b9f97cc), case "missing.jsonproto"
/// (a template file that does not exist, `--output=jsonproto`): exit code 8, "ERROR: build
/// interrupted" as the only error before the summary, empty stdout. The test checks the
/// processor's part of it: the interruption, the empty output and no error event of its own.
#[test]
fn blaze_only_missing_template_interrupts_the_post_analysis_query() {
    let mut t = AbstractQueryTest::new(Suite::Aquery);
    t.write_file(
        "t/defs.bzl",
        &[
            "def _r_impl(ctx):",
            "    out = ctx.actions.declare_file(ctx.label.name + '.out')",
            "    ctx.actions.expand_template(template = ctx.file.tpl, output = out)",
            "    return [DefaultInfo(files = depset([out]))]",
            "r = rule(",
            "    implementation = _r_impl,",
            "    attrs = {'tpl': attr.label(allow_single_file = True)},",
            ")",
        ],
    );
    // t/tpl.txt is never written.
    t.write_file(
        "t/BUILD",
        &["load(':defs.bzl', 'r')", "r(name = 't', tpl = 'tpl.txt')"],
    );
    let env = t
        .helper
        .get_action_graph_query_environment(&["//t:t".to_owned()], &[])
        .unwrap_or_else(|e| panic!("getPostAnalysisQueryEnvironment threw: {e:?}"));
    t.helper.clear_events();
    let expression = blaze_query_engine::QueryExpression::parse("//t:t", &env)
        .unwrap_or_else(|e| panic!("QuerySyntaxException: {}", e.get_message()));
    let options = AqueryOptions::default();
    let action_filters = AqueryActionFilter::empty_instance();
    let sink: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let out: OutputStream = sink.clone();
    let reporter = t.helper.t.event_handler();
    let result = {
        let callbacks =
            get_default_output_formatters(&env, &options, reporter.clone(), out, &action_filters);
        do_post_analysis_query(&env, &callbacks, "jsonproto", &expression, &reporter)
    };
    assert!(
        matches!(result, Err(PostAnalysisQueryError::Interrupted)),
        "doPostAnalysisQuery: {result:?}"
    );
    // PostAnalysisQueryProcessor.process has no catch for InterruptedException.
    let processed = handle_post_analysis_query_result(result, false, &reporter);
    assert!(
        matches!(processed, Err(BuildToolError::Interrupted)),
        "PostAnalysisQueryProcessor.process: {processed:?}"
    );
    let output = String::from_utf8(sink.lock().clone()).expect("UTF-8 output");
    assert!(output.is_empty(), "the output is not empty:\n{output}");
    let errors: Vec<String> = t
        .helper
        .get_events()
        .iter()
        .filter(|event| event.get_kind() == EventKind::Error)
        .map(|event| event.get_message().into_owned())
        .collect();
    assert!(errors.is_empty(), "error events: {errors:?}");
}
