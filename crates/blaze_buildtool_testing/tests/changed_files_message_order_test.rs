//! `skyframeExecutor.drainChangedFiles()` before execution: `ExecutionTool.prepareForExecution`
//! (ExecutionTool.java:314, the path with merged analysis and execution) and
//! `ExecutionTool.executeBuild` (:452, the path without) post the command's
//! `ChangedFilesMessage` before the first action runs; `SkyframeExecutor.notifyCommandComplete`
//! (SkyframeExecutor.java:1198) then finds the monitor gone and posts nothing.
//!
//! PORT: no JUnit test at the pin checks the order. `LocalDiffAwarenessIntegrationTest` reads
//! the message's content and ports separately.

use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::{EventBus, Postable};
use blaze_sky_exec::events::{ActionStartedEvent, ChangedFilesMessage, downcast_event};
use parking_lot::Mutex;

/// What the command's event bus got, in order: `Changed(changedFileCount)` for a
/// `ChangedFilesMessage`, `Started` for an `ActionStartedEvent`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Posted {
    Changed(i32),
    Started,
}

#[derive(Default)]
struct OrderRecorder {
    posted: Mutex<Vec<Posted>>,
}

impl EventBus for OrderRecorder {
    fn post(&self, event: Arc<dyn Postable>) {
        if let Some(message) = downcast_event::<ChangedFilesMessage>(&event) {
            self.posted
                .lock()
                .push(Posted::Changed(message.changed_file_count));
        } else if downcast_event::<ActionStartedEvent>(&event).is_some() {
            self.posted.lock().push(Posted::Started);
        }
    }
}

/// Builds a genrule over `pkg/in.txt`, changes the file and builds again: in the second build
/// the one `ChangedFilesMessage` comes before the genrule's `ActionStartedEvent`.
fn changed_files_message_is_posted_before_execution(merged_analysis_execution: bool) {
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"
    )]);
    t.write(
        "pkg/BUILD",
        &["genrule(name = 'g', srcs = ['in.txt'], outs = ['g.out'], cmd = 'cat $< > $@')"],
    );
    t.write("pkg/in.txt", &["one"]);
    let recorder = Arc::new(OrderRecorder::default());
    t.register_subscriber(recorder.clone());
    assert!(t.build_target(&["//pkg:g"]).is_success());

    t.write("pkg/in.txt", &["two"]);
    recorder.posted.lock().clear();
    assert!(t.build_target(&["//pkg:g"]).is_success());

    let posted = recorder.posted.lock().clone();
    let changed: Vec<usize> = posted
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p, Posted::Changed(_)))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(changed.len(), 1, "one ChangedFilesMessage: {posted:?}");
    let started = posted
        .iter()
        .position(|p| *p == Posted::Started)
        .unwrap_or_else(|| panic!("the genrule ran again: {posted:?}"));
    assert!(
        changed[0] < started,
        "the ChangedFilesMessage came after execution started: {posted:?}"
    );
}

#[test]
fn changed_files_message_is_posted_before_execution_with_merged_analysis_and_execution() {
    changed_files_message_is_posted_before_execution(true);
}

#[test]
fn changed_files_message_is_posted_before_execution_without_merged_analysis_and_execution() {
    changed_files_message_is_posted_before_execution(false);
}
