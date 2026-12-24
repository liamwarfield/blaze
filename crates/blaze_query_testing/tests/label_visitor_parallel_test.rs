//! Blaze-only tests of `LabelVisitor` on its pool (query2/query/LabelVisitor.java). The pin has
//! no test of this class: `grep -rln LabelVisitor src/test` finds QueryPreloadingTest, whose
//! `testLabelVisitor*` tests drive the package preloader, and a comment in
//! SequencedSkyframeExecutorTest naming a test that is not in the tree. Not oracle-checked: the
//! expectations are read from the Java, cited at each test.
//!
//! The packages are loaded through the query harness; a wrapping `TargetProvider` makes one
//! label's `getTarget` throw `InterruptedException` and records the thread of each call. The
//! edge filter follows only `srcs`, so that the cross-package labels of a fixture are exactly the
//! ones written in it (no visibility, toolchain or implicit edges).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::thread::ThreadId;

use parking_lot::Mutex;

use blaze_cmdline::Label;
use blaze_events::ExtendedEventHandler;
use blaze_packages::attribute::Attribute;
use blaze_packages::attribute::dependency_filter::DependencyFilter;
use blaze_packages::exceptions::NoSuchThingException;
use blaze_packages::target::{InputFile, Target};
use blaze_query::pkgcache::{GetSiblingsError, GetTargetError, TargetEdgeObserver, TargetProvider};
use blaze_query::query::label_visitor::LabelVisitor;
use blaze_query_engine::InterruptedException;
use blaze_query_testing::{EnvironmentKind, QueryHelper};
use blaze_util::thread_interrupt;

/// The harness's provider, with `getTarget` of `interrupt` throwing `InterruptedException`.
struct InterruptingProvider {
    inner: Arc<dyn TargetProvider>,
    interrupt: Option<Label>,
    /// Each `getTarget` call: the label and the thread it ran on.
    calls: Mutex<Vec<(Label, ThreadId)>>,
}

impl TargetProvider for InterruptingProvider {
    fn get_target(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        label: &Label,
    ) -> Result<Target, GetTargetError> {
        self.calls
            .lock()
            .push((label.clone(), std::thread::current().id()));
        if self.interrupt.as_ref() == Some(label) {
            return Err(GetTargetError::Interrupted(InterruptedException::new()));
        }
        self.inner.get_target(event_handler, label)
    }

    fn get_build_file(&self, target: &Target) -> Result<Arc<InputFile>, InterruptedException> {
        self.inner.get_build_file(target)
    }

    fn get_sibling_targets_in_package(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        target: &Target,
    ) -> Result<Vec<Target>, GetSiblingsError> {
        self.inner
            .get_sibling_targets_in_package(event_handler, target)
    }
}

/// Records the labels of `node` calls; panics in `node` for `panic_on`.
#[derive(Default)]
struct RecordingObserver {
    nodes: Mutex<Vec<Label>>,
    panic_on: Option<Label>,
}

impl TargetEdgeObserver for RecordingObserver {
    fn edge(&self, _from: &Target, _attribute: Option<&Attribute>, _to: &Target) {}

    fn missing_edge(&self, _target: Option<&Target>, _to: &Label, _e: &NoSuchThingException) {}

    fn node(&self, node: &Target) {
        if self.panic_on.as_ref() == Some(node.get_label()) {
            panic!("observer panic for {}", node.get_label());
        }
        self.nodes.lock().push(node.get_label().clone());
    }
}

/// A harness with `files` written, its event handler and its target provider.
struct Fixture {
    _helper: QueryHelper,
    event_handler: Arc<dyn ExtendedEventHandler>,
    target_provider: Arc<dyn TargetProvider>,
}

impl Fixture {
    fn new(files: &[(&str, &[&str])]) -> Fixture {
        let mut helper = QueryHelper::new(EnvironmentKind::Standard);
        for (name, lines) in files {
            helper.write_file(name, lines);
        }
        let output: blaze_query::query::output::output_formatter::OutputStream =
            Arc::new(Mutex::new(Vec::<u8>::new()));
        let env = helper.query_command_environment(output);
        Fixture {
            event_handler: env.reporter.clone(),
            target_provider: env.target_provider.clone(),
            _helper: helper,
        }
    }

    fn target(&self, label: &str) -> Target {
        self.target_provider
            .get_target(&self.event_handler, &label_of(label))
            .unwrap_or_else(|e| panic!("{label}: {e:?}"))
    }

    fn provider(&self, interrupt: Option<&str>) -> Arc<InterruptingProvider> {
        Arc::new(InterruptingProvider {
            inner: self.target_provider.clone(),
            interrupt: interrupt.map(label_of),
            calls: Mutex::new(Vec::new()),
        })
    }
}

fn label_of(label: &str) -> Label {
    Label::parse_canonical_unchecked(label)
}

fn srcs_only() -> DependencyFilter {
    DependencyFilter::new(|_, attribute| attribute.get_name() == "srcs")
}

fn visitor(provider: &Arc<InterruptingProvider>) -> LabelVisitor {
    let provider: Arc<dyn TargetProvider> = provider.clone();
    LabelVisitor::new(provider, srcs_only())
}

/// A same-package edge of an initial target runs its `getTarget` inline on the calling thread
/// (enqueueTarget, LabelVisitor.java:298-301); its InterruptedException sets that thread's flag
/// (:318-319). No task is queued, so neither awaitQuiescence's loop
/// (AbstractQueueVisitor.java:270-272) nor reallyAwaitTermination's (:613-619) waits, and the
/// flag is still set when awaitTermination reaches `Thread.interrupted()` (:588), which clears
/// it and throws a new InterruptedException (:589).
#[test]
fn blaze_only_label_visitor_interrupt_on_the_calling_thread_ends_with_interrupted_exception() {
    let fixture = Fixture::new(&[(
        "a/BUILD",
        &[
            "filegroup(name = 'a1', srcs = [':a2'])",
            "filegroup(name = 'a2')",
        ],
    )]);
    let a1 = fixture.target("//a:a1");
    let provider = fixture.provider(Some("//a:a2"));
    let observer = Arc::new(RecordingObserver::default());

    let result = visitor(&provider).sync_with_visitor(
        &fixture.event_handler,
        &[a1],
        /* keep_going= */ false,
        /* parallel_threads= */ 4,
        /* max_depth= */ None,
        observer.clone(),
    );

    assert!(result.is_err(), "expected an InterruptedException");
    assert!(
        !thread_interrupt::interrupted(),
        "the calling thread's flag is cleared by Thread.interrupted() (:588)"
    );
    assert_eq!(
        *provider.calls.lock(),
        vec![(label_of("//a:a2"), std::thread::current().id())]
    );
    assert_eq!(*observer.nodes.lock(), vec![label_of("//a:a1")]);
}

/// The one cross-package edge goes to the pool (enqueueTarget, LabelVisitor.java:302-303); its
/// InterruptedException sets the worker's flag only (:318-319). Nothing reads a worker's flag:
/// threadInterrupted is set only from the caller's own waits (AbstractQueueVisitor.java:280),
/// and awaitTermination throws only on the calling thread's flag (:588-590). So the visit ends
/// normally, without that target and without an error observation. Exactly one label goes to
/// the pool, so the result does not depend on what a pool does with a worker's flag between
/// tasks. Expectation read from the Java cited here.
#[test]
fn blaze_only_label_visitor_interrupt_on_a_worker_is_not_reported() {
    let fixture = Fixture::new(&[
        ("a/BUILD", &["filegroup(name = 'a1', srcs = ['//b:b1'])"]),
        ("b/BUILD", &["filegroup(name = 'b1')"]),
    ]);
    let a1 = fixture.target("//a:a1");
    let provider = fixture.provider(Some("//b:b1"));
    let observer = Arc::new(RecordingObserver::default());
    let label_visitor = visitor(&provider);

    let result = label_visitor.sync_with_visitor(
        &fixture.event_handler,
        &[a1],
        /* keep_going= */ false,
        /* parallel_threads= */ 4,
        /* max_depth= */ None,
        observer.clone(),
    );

    assert!(result.is_ok(), "a worker's interrupt is not reported");
    assert!(!thread_interrupt::interrupted());
    let calls = provider.calls.lock().clone();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].0, label_of("//b:b1"));
    assert_ne!(
        calls[0].1,
        std::thread::current().id(),
        "the cross-package getTarget runs on a worker"
    );
    assert!(label_visitor.has_visited(&label_of("//a:a1")));
    assert!(!label_visitor.has_visited(&label_of("//b:b1")));
    assert_eq!(*observer.nodes.lock(), vec![label_of("//a:a1")]);
}

/// A throwable of visitTargets stops new actions, `finish` still runs, and the throwable is
/// thrown again afterwards (redoVisitation, LabelVisitor.java:214-223). The panic comes before
/// any task is queued (observeNode precedes the target's edges, :398-410), so `finish` has
/// nothing to wait for and the result does not depend on what the pool does with queued tasks.
#[test]
fn blaze_only_label_visitor_panic_in_visit_targets_is_thrown_again_after_finish() {
    let fixture = Fixture::new(&[
        ("a/BUILD", &["filegroup(name = 'a1', srcs = ['//b:b1'])"]),
        ("b/BUILD", &["filegroup(name = 'b1')"]),
    ]);
    let a1 = fixture.target("//a:a1");
    let provider = fixture.provider(None);
    let observer = Arc::new(RecordingObserver {
        nodes: Mutex::new(Vec::new()),
        panic_on: Some(label_of("//a:a1")),
    });
    let label_visitor = visitor(&provider);

    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        label_visitor.sync_with_visitor(
            &fixture.event_handler,
            &[a1],
            /* keep_going= */ false,
            /* parallel_threads= */ 4,
            /* max_depth= */ None,
            observer.clone(),
        )
    }))
    .expect_err("the observer's panic is thrown again");

    let message = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert_eq!(message, "observer panic for //a:a1");
    // putIfAbsent runs before observeNode (:379, :398).
    assert!(label_visitor.has_visited(&label_of("//a:a1")));
    assert!(provider.calls.lock().is_empty());
}

/// The set of visited targets is fixed by the graph, not by the scheduling (Java fixes the set,
/// not the order): four threads and the single-thread executor visit the same targets, each
/// once (`visitedTargets.putIfAbsent`, LabelVisitor.java:379, with no depth bound, :386).
#[test]
fn blaze_only_label_visitor_visits_each_target_once_on_four_threads() {
    let fixture = Fixture::new(&[
        (
            "a/BUILD",
            &[
                "filegroup(name = 'a1', srcs = [':a2', '//b:b1', '//c:c1', '//d:d1'])",
                "filegroup(name = 'a2', srcs = ['//e:e1'])",
            ],
        ),
        (
            "b/BUILD",
            &["filegroup(name = 'b1', srcs = ['//c:c1', '//e:e1'])"],
        ),
        ("c/BUILD", &["filegroup(name = 'c1', srcs = ['//e:e1'])"]),
        ("d/BUILD", &["filegroup(name = 'd1', srcs = ['//b:b1'])"]),
        ("e/BUILD", &["filegroup(name = 'e1')"]),
    ]);
    let a1 = fixture.target("//a:a1");
    let expected: BTreeSet<String> = ["//a:a1", "//a:a2", "//b:b1", "//c:c1", "//d:d1", "//e:e1"]
        .into_iter()
        .map(str::to_owned)
        .collect();

    for parallel_threads in [1, 4] {
        let provider = fixture.provider(None);
        let observer = Arc::new(RecordingObserver::default());
        visitor(&provider)
            .sync_with_visitor(
                &fixture.event_handler,
                std::slice::from_ref(&a1),
                /* keep_going= */ false,
                parallel_threads,
                /* max_depth= */ None,
                observer.clone(),
            )
            .expect("no interrupt");
        let nodes: Vec<String> = observer
            .nodes
            .lock()
            .iter()
            .map(|l| l.to_string())
            .collect();
        let visited: BTreeSet<String> = nodes.iter().cloned().collect();
        assert_eq!(visited, expected, "{parallel_threads} threads");
        assert_eq!(
            nodes.len(),
            expected.len(),
            "{parallel_threads} threads: each target once: {nodes:?}"
        );
    }
}
