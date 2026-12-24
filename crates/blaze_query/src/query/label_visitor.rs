//! Port of `query2/query/LabelVisitor.java`.
//!
//! Visit the transitive closure of a label. Primarily used to "fault in" packages to the
//! packageProvider and ensure the necessary targets exists, in advance of the configuration step,
//! which is intolerant of missing packages/targets.
//!
//! LabelVisitor loads packages concurrently where possible, to increase I/O parallelism. However,
//! the public interface is not thread-safe: calls to public methods should not be made
//! concurrently.
//!
//! LabelVisitor is stateful: It remembers the previous visitation and can check its validity on
//! subsequent calls to sync() instead of doing the normal visitation.
//!
//! The visit runs as Java's does: the initial targets and same-package edges on the calling
//! thread (or the worker that reached them), cross-package edges as tasks of an
//! `AbstractQueueVisitor` on a pool of `parallelThreads` threads (a single-thread executor for
//! one). The order of observer calls depends on the scheduling, as in Java; the observers query
//! uses collect sets and graphs whose iteration order Java does not fix either.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use blaze_util::concurrent::abstract_queue_visitor::{AbstractQueueVisitor, ExceptionHandlingMode};
use blaze_util::concurrent::blocking_queue::LinkedBlockingQueue;
use blaze_util::concurrent::error_classifier;
use blaze_util::concurrent::executor::{Executor, ExecutorService};
use blaze_util::concurrent::named_fork_join_pool::new_named_pool;
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::concurrent::thread_pool_executor::{NameFormatThreadFactory, ThreadPoolExecutor};
use blaze_util::thread_interrupt;
use parking_lot::Mutex;

use blaze_cmdline::Label;
use blaze_events::ExtendedEventHandler;
use blaze_packages::attribute::Attribute;
use blaze_packages::attribute::dependency_filter::DependencyFilter;
use blaze_packages::exceptions::NoSuchThingException;
use blaze_packages::target::Target;
use blaze_packages::target::label_visitation_utils;
use blaze_query_engine::InterruptedException;
use blaze_query_engine::query_environment::should_visit;

use crate::pkgcache::{GetTargetError, TargetEdgeObserver, TargetProvider};
use crate::query::aspects;
use crate::query::target_edge_error_observer::TargetEdgeErrorObserver;

/// Attributes of a visitation which determine whether it is up-to-date or not.
// Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:76 LabelVisitor.VisitationAttributes
struct VisitationAttributes {
    /// The labels of the targets to visit (Java compares the target sets, whose equality is
    /// by label).
    targets_to_visit: HashSet<Label>,
    max_depth: Option<i32>,
    success: bool,
}

impl VisitationAttributes {
    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:72 LabelVisitor.NONE
    fn none() -> Self {
        VisitationAttributes {
            targets_to_visit: HashSet::new(),
            max_depth: Some(0),
            success: false,
        }
    }

    /// Returns true if and only if this visitation attribute is still up-to-date.
    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:87 VisitationAttributes.current
    fn current(&self, last_visitation: &VisitationAttributes) -> bool {
        self.targets_to_visit == last_visitation.targets_to_visit
            && (last_visitation.max_depth.is_none()
                || !should_visit(self.max_depth, last_visitation.max_depth.unwrap()))
    }
}

/// Java's `RECURSION_LIMIT`: the number of same-package visits run inline before handing the
/// next one to the executor.
// Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:152 LabelVisitor.RECURSION_LIMIT
const RECURSION_LIMIT: i32 = 100;

// Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:71 LabelVisitor
pub struct LabelVisitor {
    target_provider: Arc<dyn TargetProvider>,
    edge_filter: DependencyFilter,
    /// PORT: Java's `ConcurrentHashMap`; one lock gives both its `putIfAbsent` and the
    /// `synchronized (visitedTargets)` section of `visitTargetNode`. Shared with the pool's tasks.
    visited_targets: Arc<Mutex<HashMap<Label, i32>>>,
    /// PORT: Java's `lastVisitation` (LabelVisitor.java:149) is a plain field of the thread that
    /// calls `syncWithVisitor`; the lock is there because the environment holding the visitor is
    /// `Sync` in Rust. It is never held across the visitation.
    last_visitation: Mutex<VisitationAttributes>,
}

impl LabelVisitor {
    /// Construct a LabelVisitor.
    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:160 LabelVisitor.<init>
    pub fn new(target_provider: Arc<dyn TargetProvider>, edge_filter: DependencyFilter) -> Self {
        LabelVisitor {
            target_provider,
            edge_filter,
            visited_targets: Arc::new(Mutex::new(HashMap::new())),
            last_visitation: Mutex::new(VisitationAttributes::none()),
        }
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:166 LabelVisitor.syncWithVisitor
    pub fn sync_with_visitor(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        targets_to_visit: &[Target],
        keep_going: bool,
        parallel_threads: i32,
        max_depth: Option<i32>,
        observer: Arc<dyn TargetEdgeObserver + Send + Sync>,
    ) -> Result<(), InterruptedException> {
        let next_visitation = VisitationAttributes {
            targets_to_visit: targets_to_visit
                .iter()
                .map(|t| t.get_label().clone())
                .collect(),
            max_depth,
            success: false,
        };
        let redo = {
            let last = self.last_visitation.lock();
            !last.success || !next_visitation.current(&last)
        };
        if redo {
            *self.last_visitation.lock() = next_visitation;
            let success = self.redo_visitation(
                event_handler,
                targets_to_visit,
                keep_going,
                parallel_threads,
                max_depth,
                observer,
            )?;
            self.last_visitation.lock().success = success;
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:187 LabelVisitor.syncUncached
    pub fn sync_uncached(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        targets_to_visit: &[Target],
        keep_going: bool,
        parallel_threads: i32,
        max_depth: Option<i32>,
        observer: Arc<dyn TargetEdgeObserver + Send + Sync>,
    ) -> Result<(), InterruptedException> {
        *self.last_visitation.lock() = VisitationAttributes::none();
        self.redo_visitation(
            event_handler,
            targets_to_visit,
            keep_going,
            parallel_threads,
            max_depth,
            observer,
        )?;
        Ok(())
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:200 LabelVisitor.redoVisitation
    fn redo_visitation(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        targets_to_visit: &[Target],
        keep_going: bool,
        parallel_threads: i32,
        max_depth: Option<i32>,
        observer: Arc<dyn TargetEdgeObserver + Send + Sync>,
    ) -> Result<bool, InterruptedException> {
        self.visited_targets.lock().clear();

        let visitor = Visitor::new(
            self,
            event_handler,
            keep_going,
            parallel_threads,
            max_depth,
            observer,
        );

        // PORT: Java catches any `Throwable` of `visitTargets`; a Rust panic is the only one
        // there is (the visit's `InterruptedException`s end in the runnables' catch, :318-319).
        let uncaught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            visitor.visit_targets(targets_to_visit)
        }))
        .err();
        if uncaught.is_some() {
            visitor.stop_new_actions();
        }
        // Run finish() in finally block to ensure we don't leak threads on exceptions.
        // An exception of `finish` replaces the uncaught one, as a `finally` that throws does.
        let result = visitor.finish()?;
        if let Some(payload) = uncaught {
            // Throwables.propagateIfPossible(uncaught)
            std::panic::resume_unwind(payload);
        }
        Ok(result)
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:227 LabelVisitor.hasVisited
    pub fn has_visited(&self, target: &Label) -> bool {
        self.visited_targets.lock().contains_key(target)
    }
}

// Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:232 LabelVisitor.Visitor.THREAD_NAME
const THREAD_NAME: &str = "LabelVisitor";

// Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:231 LabelVisitor.Visitor
struct Visitor {
    executor_service: Arc<dyn ExecutorService>,
    executor: AbstractQueueVisitor,
    /// PORT: the fields the pool's tasks read (Java's runnables capture the inner instance);
    /// a task holds this `Arc` because a `Runnable` is `'static`.
    state: Arc<VisitorState>,
}

/// The part of Java's `Visitor` (and of its outer `LabelVisitor`) that the tasks use.
struct VisitorState {
    target_provider: Arc<dyn TargetProvider>,
    edge_filter: DependencyFilter,
    visited_targets: Arc<Mutex<HashMap<Label, i32>>>,
    executor: AbstractQueueVisitor,
    event_handler: Arc<dyn ExtendedEventHandler>,
    max_depth: Option<i32>,
    // Observers are stored individually instead of in a list to reduce iteration cost.
    observer: Arc<dyn TargetEdgeObserver + Send + Sync>,
    error_observer: TargetEdgeErrorObserver,
    /// PORT: Blaze only, not in Java. A per-visitation cache of the targets loaded, so that
    /// repeated edges to one target do not re-enter Skyframe's `evaluate(&[PackageKey])` on
    /// every edge. Not observable: the provider returns the same target for a label.
    loaded_targets: Mutex<HashMap<Label, Target>>,
}

impl Visitor {
    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:243 LabelVisitor.Visitor.<init>
    fn new(
        label_visitor: &LabelVisitor,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        keep_going: bool,
        parallel_threads: i32,
        max_depth: Option<i32>,
        observer: Arc<dyn TargetEdgeObserver + Send + Sync>,
    ) -> Visitor {
        let executor_service: Arc<dyn ExecutorService> = if parallel_threads > 1 {
            new_named_pool(THREAD_NAME, parallel_threads as usize)
        } else {
            // ForkJoinPool has a bug where it deadlocks with parallelism=1, so use a
            // SingleThreadExecutor instead.
            //
            // PORT: `Executors.newSingleThreadExecutor(factory)` is a `ThreadPoolExecutor` of one
            // core and one maximum thread, keep-alive 0 and an unbounded `LinkedBlockingQueue`,
            // behind a wrapper (Java (JDK): java/util/concurrent/Executors.java:187-193). The
            // wrapper (:741) hides the configuration methods and shuts the pool down once it is
            // unreachable; nothing here reconfigures the pool and the AbstractQueueVisitor that
            // owns it shuts it down, so the wrapper is left out.
            Arc::new(ThreadPoolExecutor::with_thread_factory(
                1,
                1,
                Duration::ZERO,
                Box::new(LinkedBlockingQueue::new()),
                Box::new(NameFormatThreadFactory::new(format!("{THREAD_NAME} %d"))),
            ))
        };
        let executor = AbstractQueueVisitor::create_with_executor_service(
            Arc::clone(&executor_service),
            if keep_going {
                ExceptionHandlingMode::KeepGoing
            } else {
                ExceptionHandlingMode::FailFast
            },
            Arc::new(error_classifier::DEFAULT),
        );
        let state = Arc::new(VisitorState {
            target_provider: Arc::clone(&label_visitor.target_provider),
            edge_filter: label_visitor.edge_filter.clone(),
            visited_targets: Arc::clone(&label_visitor.visited_targets),
            executor: executor.clone(),
            event_handler: Arc::clone(event_handler),
            max_depth,
            observer,
            error_observer: TargetEdgeErrorObserver::new(),
            loaded_targets: Mutex::new(HashMap::new()),
        });
        Visitor {
            executor_service,
            executor,
            state,
        }
    }

    /// Visit the specified labels and follow the transitive closure of their outbound
    /// dependencies.
    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:274 LabelVisitor.Visitor.visitTargets
    fn visit_targets(&self, targets: &[Target]) {
        for target in targets {
            self.state.visit(None, None, target.clone(), 0, 0);
        }
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:281 LabelVisitor.Visitor.finish
    fn finish(&self) -> Result<bool, InterruptedException> {
        // AbstractQueueVisitor.awaitTermination throws a new InterruptedException (:588-590).
        self.executor
            .await_quiescence(/* interrupt_workers= */ true)
            .map_err(|_| InterruptedException::new())?;
        Ok(!self.state.error_observer.has_errors())
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:286 LabelVisitor.Visitor.stopNewActions
    fn stop_new_actions(&self) {
        self.executor_service.shutdown_now();
    }
}

impl VisitorState {
    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:290 LabelVisitor.Visitor.enqueueTarget
    fn enqueue_target(
        self: &Arc<Self>,
        from: Option<&Target>,
        attr: Option<&Attribute>,
        label: &Label,
        depth: i32,
        count: i32,
    ) {
        // Don't perform the targetProvider lookup if at the maximum depth already.
        if let Some(max_depth) = self.max_depth
            && depth >= max_depth
        {
            return;
        }

        // Avoid thread-related overhead when not crossing packages.
        // Can start a new thread when count reaches 100, to prevent infinite recursion.
        if let Some(from) = from
            && from.get_label().get_package_fragment() == label.get_package_fragment()
            && count < RECURSION_LIMIT
        {
            // newVisitRunnable(from, attr, label, depth, count + 1).run() (:301): on the calling
            // thread, or on the worker whose task reached this edge; on a worker, an interrupt of
            // this run sets the worker's flag and that task's visit goes on.
            self.run_visit(
                Some(from.clone()),
                attr.cloned(),
                label.clone(),
                depth,
                count + 1,
            );
        } else {
            let state = Arc::clone(self);
            let from = from.cloned();
            let attr = attr.cloned();
            let label = label.clone();
            self.executor.execute(Box::new(move || {
                state.run_visit(from, attr, label, depth, 0);
            }));
        }
    }

    /// The body of the runnable of Java's `newVisitRunnable`.
    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:307 LabelVisitor.Visitor.newVisitRunnable
    fn run_visit(
        self: &Arc<Self>,
        from: Option<Target>,
        attr: Option<Attribute>,
        label: Label,
        depth: i32,
        count: i32,
    ) {
        // The lock ends before the visit, which may load (and insert) further targets.
        let loaded = self.loaded_targets.lock().get(&label).cloned();
        if let Some(target) = loaded {
            self.visit(from.as_ref(), attr.as_ref(), target, depth + 1, count);
            return;
        }
        match self.target_provider.get_target(&self.event_handler, &label) {
            Ok(target) => {
                self.loaded_targets.lock().insert(label, target.clone());
                self.visit(from.as_ref(), attr.as_ref(), target, depth + 1, count);
            }
            Err(GetTargetError::NoSuchThing(e)) => {
                // @param from may be null
                self.observe_error(from.as_ref(), &label, &e);
            }
            Err(GetTargetError::Interrupted(_)) => {
                // Thread.currentThread().interrupt(): the flag of the thread this runs on. Only
                // the calling thread's flag ends the visit with an InterruptedException
                // (AbstractQueueVisitor.java:263-284, :573-591); the visitor does not read a
                // worker's flag, and the target stays unvisited.
                thread_interrupt::interrupt_current();
            }
        }
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:330 LabelVisitor.Visitor.visit
    fn visit(
        self: &Arc<Self>,
        from: Option<&Target>,
        attribute: Option<&Attribute>,
        target: Target,
        depth: i32,
        count: i32,
    ) {
        if !should_visit(self.max_depth, depth) {
            return;
        }

        if let Some(from) = from {
            self.observe_edge(from, attribute, &target);
            self.visit_aspects_if_required(from, attribute, &target, depth, count);
        }

        self.visit_target_node(&target, depth, count);
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:350 LabelVisitor.Visitor.visitAspectsIfRequired
    fn visit_aspects_if_required(
        self: &Arc<Self>,
        from: &Target,
        attribute: Option<&Attribute>,
        to: &Target,
        depth: i32,
        count: i32,
    ) {
        let (Target::Rule(from_rule), Target::Rule(to_rule)) = (from, to) else {
            return;
        };
        let attribute = attribute.expect("NullPointerException: attribute of a rule edge");
        for aspect in aspects::get_aspects(attribute, from_rule) {
            if aspects::satisfies(
                &aspect,
                to_rule.get_rule_class_object().get_advertised_providers(),
            ) {
                for (aspect_attribute, aspect_label) in
                    &aspects::label_deps_from_all_attributes_of_aspect(&aspect, &self.edge_filter)
                {
                    self.enqueue_target(
                        Some(from),
                        Some(aspect_attribute),
                        aspect_label,
                        depth,
                        count,
                    );
                }
            }
        }
    }

    /// Visit the specified target. Called in a worker thread if not recursing.
    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:378 LabelVisitor.Visitor.visitTargetNode
    fn visit_target_node(self: &Arc<Self>, target: &Target, depth: i32, count: i32) {
        // visitedTargets.putIfAbsent(target.getLabel(), depth)
        let min_target_depth = {
            let mut visited_targets = self.visited_targets.lock();
            match visited_targets.get(target.get_label()).copied() {
                None => {
                    visited_targets.insert(target.get_label().clone(), depth);
                    None
                }
                Some(existing) => Some(existing),
            }
        };
        if let Some(min_target_depth) = min_target_depth {
            // The target was already visited at a greater depth.
            // The closure we are about to build is therefore a subset of what
            // has already been built, and we can skip it.
            // Also special case no depth bound, where we never want to revisit targets.
            // (This avoids loading phase overhead outside of queries).
            if self.max_depth.is_none() || min_target_depth <= depth {
                return;
            }
            // Check again in case it was overwritten by another thread.
            // synchronized (visitedTargets)
            let mut visited_targets = self.visited_targets.lock();
            if visited_targets[target.get_label()] <= depth {
                return;
            }
            visited_targets.insert(target.get_label().clone(), depth);
        }

        self.observe_node(target);

        // LabelVisitor has some legacy special handling of OutputFiles.
        if let Target::OutputFile(output_file) = target {
            let rule = Target::Rule(output_file.get_generating_rule().clone());
            self.observe_edge(target, None, &rule);
            self.visit(None, None, rule, depth + 1, count + 1);
        }

        label_visitation_utils::visit_target(
            target,
            &self.edge_filter,
            &mut |_from_target: &Target, attribute: Option<&Attribute>, to_label: &Label| {
                self.enqueue_target(Some(target), attribute, to_label, depth, count);
            },
        );
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:414 LabelVisitor.Visitor.observeEdge
    fn observe_edge(&self, from: &Target, attribute: Option<&Attribute>, to: &Target) {
        self.observer.edge(from, attribute, to);
        self.error_observer.edge(from, attribute, to);
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:419 LabelVisitor.Visitor.observeNode
    fn observe_node(&self, target: &Target) {
        self.observer.node(target);
        self.error_observer.node(target);
    }

    // Java: com/google/devtools/build/lib/query2/query/LabelVisitor.java:424 LabelVisitor.Visitor.observeError
    fn observe_error(&self, from: Option<&Target>, label: &Label, e: &NoSuchThingException) {
        self.observer.missing_edge(from, label, e);
        self.error_observer.missing_edge(from, label, e);
    }
}
