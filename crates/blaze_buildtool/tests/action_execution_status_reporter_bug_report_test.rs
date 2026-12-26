//! `ActionExecutionStatusReporter.remove` of an action that is not present sends
//! `BugReport.sendNonFatalBugReport(new IllegalStateException("Action not present: " +
//! action.prettyPrint()))` (ActionExecutionStatusReporter.java:109-115). Inside a test
//! (`TestType.isInTest`, from `TEST_TMPDIR`) the report throws. Blaze-only test: Bazel's
//! ActionExecutionStatusReporterTest removes only actions it added.
//!
//! The test binary sets `TEST_TMPDIR` before the first bug report, so the report panics with the
//! exception's text.

use std::any::Any;
use std::sync::{Arc, Once};

use blaze_actions::actions::action::{AbstractAction, Action, ActionRef, ComputeKeyError};
use blaze_actions::actions::platform_info::empty_platform_info;
use blaze_actions::{ActionKeyContext, ActionOwner, Artifact, ArtifactOwner, ArtifactRoot};
use blaze_buildtool::buildtool::action_execution_status_reporter::ActionExecutionStatusReporter;
use blaze_cmdline::RepositoryMapping;
use blaze_collect::{NestedSetBuilder, Order};
use blaze_events::location::Location;
use blaze_events::{Event, EventBus, EventHandler};
use blaze_sky_exec::events::ActionStartedEvent;
use blaze_util::Fingerprint;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, Root, UnixFileSystem};
use indexmap::IndexMap;

static IN_TEST: Once = Once::new();

/// Makes `TestType.isInTest()` true for this process, before anything reads it.
fn set_in_test() {
    IN_TEST.call_once(|| {
        let tmp = env!("CARGO_TARGET_TMPDIR");
        // SAFETY: called before any other thread of this test binary reads the environment
        // (`Once`), and nothing else in this binary sets variables.
        unsafe { std::env::set_var("TEST_TMPDIR", tmp) };
    });
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    match payload.downcast::<String>() {
        Ok(s) => *s,
        Err(payload) => payload
            .downcast::<&str>()
            .map(|s| s.to_string())
            .unwrap_or_default(),
    }
}

struct NoEvents;

impl EventHandler for NoEvents {
    fn handle(&self, _event: &Event) {}
}

/// An action with a progress message, so that its `prettyPrint()` is `action '<message>'`.
#[derive(Debug)]
struct MessageAction {
    base: AbstractAction,
}

impl Action for MessageAction {
    // PORT: no Java counterpart (a test action; the name is the Rust type).
    fn java_class_name(&self) -> &'static str {
        "blaze_buildtool::MessageAction"
    }

    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn get_mnemonic(&self) -> String {
        "Mock".into()
    }
    fn compute_key(
        &self,
        _: &ActionKeyContext,
        _: Option<&dyn blaze_actions::actions::action::InputMetadataProvider>,
        _: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        unreachable!()
    }
    fn get_progress_message(
        &self,
        _main_repository_mapping: Option<&RepositoryMapping>,
    ) -> Option<String> {
        Some("Building out".to_owned())
    }
}

fn message_action() -> ActionRef {
    static FS: std::sync::LazyLock<blaze_vfs::FileSystemRef> =
        std::sync::LazyLock::new(|| UnixFileSystem::create(DigestHashFunction::Sha256));
    let root = ArtifactRoot::as_source_root(Root::from_path(Path::create(
        PathFragment::create("/outputbase"),
        &FS,
    )));
    let output =
        Artifact::new_source_artifact(root, PathFragment::create("out"), ArtifactOwner::NullOwner);
    let owner = ActionOwner::create_dummy(
        None,
        Location::new("dummy-file", 0, 0),
        "dummy-target-kind",
        "",
        "",
        None,
        false,
        Some(empty_platform_info()),
        Vec::new(),
        IndexMap::new(),
    );
    Arc::new(MessageAction {
        base: AbstractAction::new(
            owner,
            NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            vec![output],
        ),
    })
}

#[test]
fn blaze_only_remove_of_an_absent_action_sends_a_non_fatal_bug_report() {
    set_in_test();
    let reporter = ActionExecutionStatusReporter::create(Arc::new(NoEvents), None);
    let action = message_action();
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        reporter.remove(&action);
    }))
    .unwrap_err();
    assert_eq!(
        panic_message(payload),
        "java.lang.IllegalStateException: Action not present: action 'Building out'"
    );
}

/// An action added by its `ActionStartedEvent` is present: `remove` reports nothing, and a
/// second `remove` reports.
#[test]
fn blaze_only_remove_of_a_started_action_reports_only_the_second_time() {
    set_in_test();
    let reporter = ActionExecutionStatusReporter::create(Arc::new(NoEvents), None);
    let action = message_action();
    reporter.post(Arc::new(ActionStartedEvent {
        action: action.clone(),
        nano_time_start: std::time::Instant::now(),
    }));
    assert_eq!(reporter.get_count(), 1);
    reporter.remove(&action);
    assert_eq!(reporter.get_count(), 0);
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        reporter.remove(&action);
    }))
    .unwrap_err();
    assert_eq!(
        panic_message(payload),
        "java.lang.IllegalStateException: Action not present: action 'Building out'"
    );
}
