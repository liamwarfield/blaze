//! `--redirect_local_instrumentation_output_writes` without a redirecting builder: each
//! instrumentation output made through the runtime's factory warns once and is written locally
//! (InstrumentationOutputFactory.java:149).
//!
//! PORT: no Java counterpart. The expected lines come from the oracle (Bazel 9.3.2), recorded by
//! `scripts/server/instrumentation-redirect-probe oracle` on 2026-12-22:
//! - `build --explain=explain.log`: the redirect warning immediately before
//!   `INFO: Writing explanation of rebuilds to 'explain.log'` (ExecutionTool.java:813);
//! - `build --build_event_json_file=bep.json`: one redirect warning more than the same build
//!   without the file (BuildEventServiceModule.java:1040);
//! - `dump --skylark_memory=heap.out`: the developer warning, then the redirect warning
//!   (DumpCommand.java:392), and on stdout the "Cannot dump Starlark heap" line.

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::{Event, EventKind};
use blaze_runtime::commands::dump::WARNING_MESSAGE;

const REDIRECT_WARNING: &str = "Redirecting to write Instrumentation Output on a different \
                                machine is not supported. Defaulting to writing output locally.";

fn is_redirect_warning(e: &Event) -> bool {
    e.get_kind() == EventKind::Warning && e.get_message() == REDIRECT_WARNING
}

fn redirect_warnings(t: &BuildIntegrationTestCase) -> usize {
    t.events().iter().filter(|e| is_redirect_warning(e)).count()
}

fn write_target(t: &BuildIntegrationTestCase) {
    t.write(
        "foo/BUILD",
        &["genrule(name = 't', outs = ['t.txt'], cmd = 'echo hello > $@')"],
    );
}

#[test]
fn explain_output_warns_before_its_info_line() {
    let mut t = BuildIntegrationTestCase::new();
    write_target(&t);
    let ok = t
        .run_command(
            "build",
            &[
                "--redirect_local_instrumentation_output_writes",
                "--explain=explain.log",
                "//foo:t",
            ],
        )
        .is_success();
    assert!(ok, "{}", t.out_err().err_as_latin1());
    let events = t.events();
    let info = events
        .iter()
        .position(|e| {
            e.get_kind() == EventKind::Info
                && e.get_message() == "Writing explanation of rebuilds to 'explain.log'"
        })
        .unwrap_or_else(|| panic!("no explanation info line: {events:?}"));
    assert!(info > 0, "{events:?}");
    assert!(is_redirect_warning(&events[info - 1]), "{events:?}");
}

#[test]
fn build_event_file_adds_one_warning() {
    let mut t = BuildIntegrationTestCase::new();
    write_target(&t);
    let ok = t
        .run_command(
            "build",
            &["--redirect_local_instrumentation_output_writes", "//foo:t"],
        )
        .is_success();
    assert!(ok, "{}", t.out_err().err_as_latin1());
    let without_file = redirect_warnings(&t);
    let ok = t
        .run_command(
            "build",
            &[
                "--redirect_local_instrumentation_output_writes",
                "--build_event_json_file=bep.json",
                "//foo:t",
            ],
        )
        .is_success();
    assert!(ok, "{}", t.out_err().err_as_latin1());
    assert_eq!(redirect_warnings(&t), without_file + 1, "{:?}", t.events());
}

#[test]
fn dump_starlark_memory_warns_after_the_developer_warning() {
    let mut t = BuildIntegrationTestCase::new();
    t.dispatch(&[
        "dump",
        "--redirect_local_instrumentation_output_writes",
        "--skylark_memory=heap.out",
    ]);
    let events = t.events();
    let developer = events
        .iter()
        .position(|e| e.get_kind() == EventKind::Warning && e.get_message() == WARNING_MESSAGE)
        .unwrap_or_else(|| panic!("no developer warning: {events:?}"));
    assert!(
        events.get(developer + 1).is_some_and(is_redirect_warning),
        "{events:?}"
    );
    assert_eq!(redirect_warnings(&t), 1, "{events:?}");
    assert!(
        t.out_err()
            .out_as_latin1()
            .contains("Cannot dump Starlark heap without running in memory tracking mode."),
        "{}",
        t.out_err().out_as_latin1()
    );
}
