//! Ports of `lib/worker/WorkerProcessMetrics.java`, `WorkerProcessMetricsCollector.java`, and
//! the parts of `lib/metrics/PsInfoCollector.java` / `ResourceSnapshot.java` the collector uses.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use blaze_events::{Clock, JavaClock};
use blaze_protos::build_event_stream::build_metrics::WorkerMetrics;
use blaze_protos::build_event_stream::build_metrics::worker_metrics::{WorkerStats, WorkerStatus};
use parking_lot::Mutex;

use super::worker_process_status::{Status, WorkerProcessStatus};

/// Contains data about worker statistics during execution. This class contains data for
/// `BuildMetrics.WorkerMetrics`.
// Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:31 WorkerProcessMetrics
#[derive(Debug)]
pub struct WorkerProcessMetrics {
    worker_ids: Mutex<Vec<i32>>,
    process_id: i64,
    mnemonic: String,
    is_multiplex: bool,
    is_sandbox: bool,
    worker_key_hash: i32,
    status: Arc<WorkerProcessStatus>,
    actions_executed: AtomicI32,
    mutable: Mutex<MetricsState>,
}

#[derive(Debug, Default)]
struct MetricsState {
    is_measurable: bool,
    memory_in_kb: i32,
    // Memory usage prior to this invocation, useful to calculate memory deltas as a result of a
    // particular invocations.
    prior_memory_in_kb: i32,
    /// Epoch milliseconds.
    last_call_time: Option<i64>,
    /// Epoch milliseconds.
    last_collected_time: Option<i64>,
    newly_created: bool,
    prior_actions_executed: i32,
}

impl WorkerProcessMetrics {
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:67 WorkerProcessMetrics.<init>
    pub fn new(
        worker_ids: Vec<i32>,
        process_id: i64,
        status: Arc<WorkerProcessStatus>,
        mnemonic: &str,
        is_multiplex: bool,
        is_sandbox: bool,
        worker_key_hash: i32,
    ) -> WorkerProcessMetrics {
        WorkerProcessMetrics {
            worker_ids: Mutex::new(worker_ids),
            process_id,
            mnemonic: mnemonic.to_string(),
            is_multiplex,
            is_sandbox,
            worker_key_hash,
            status,
            actions_executed: AtomicI32::new(0),
            mutable: Mutex::new(MetricsState {
                newly_created: true,
                ..Default::default()
            }),
        }
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:105 WorkerProcessMetrics.maybeAddWorkerId
    pub fn maybe_add_worker_id(&self, worker_id: i32, _status: &WorkerProcessStatus) {
        let mut ids = self.worker_ids.lock();
        // Multiplex workers have multiple worker ids, make sure not to include duplicate worker
        // ids.
        if ids.contains(&worker_id) {
            return;
        }
        ids.push(worker_id);
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:113 WorkerProcessMetrics.addCollectedMetrics
    pub fn add_collected_metrics(&self, memory_in_kb: i32, collection_time_millis: i64) {
        let mut m = self.mutable.lock();
        m.memory_in_kb = memory_in_kb;
        m.is_measurable = true;
        m.last_collected_time = Some(collection_time_millis);
    }

    /// Reset relevant internal states before each command.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:120 WorkerProcessMetrics.onBeforeCommand
    pub fn on_before_command(&self) {
        let mut m = self.mutable.lock();
        m.newly_created = false;
        m.prior_actions_executed = self.actions_executed.load(Ordering::SeqCst);
        m.prior_memory_in_kb = m.memory_in_kb;
    }

    /// Whether the worker process was created during the current invocation.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:127 WorkerProcessMetrics.isNewlyCreated
    pub fn is_newly_created(&self) -> bool {
        self.mutable.lock().newly_created
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:131 WorkerProcessMetrics.incrementActionsExecuted
    pub fn increment_actions_executed(&self) {
        self.actions_executed.fetch_add(1, Ordering::SeqCst);
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:135 WorkerProcessMetrics.getActionsExecuted
    pub fn get_actions_executed(&self) -> i32 {
        self.actions_executed.load(Ordering::SeqCst)
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:139 WorkerProcessMetrics.getLastCallTime
    pub fn get_last_call_time(&self) -> Option<i64> {
        self.mutable.lock().last_call_time
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:143 WorkerProcessMetrics.getLastCollectedTime
    pub fn get_last_collected_time(&self) -> Option<i64> {
        self.mutable.lock().last_collected_time
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:147 WorkerProcessMetrics.setLastCallTime
    pub fn set_last_call_time(&self, last_call_time_millis: i64) {
        self.mutable.lock().last_call_time = Some(last_call_time_millis);
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:151 WorkerProcessMetrics.isMeasurable
    pub fn is_measurable(&self) -> bool {
        self.mutable.lock().is_measurable
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:155 WorkerProcessMetrics.getWorkerIds
    pub fn get_worker_ids(&self) -> Vec<i32> {
        self.worker_ids.lock().clone()
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:159 WorkerProcessMetrics.getProcessId
    pub fn get_process_id(&self) -> i64 {
        self.process_id
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:163 WorkerProcessMetrics.getMnemonic
    pub fn get_mnemonic(&self) -> &str {
        &self.mnemonic
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:167 WorkerProcessMetrics.isMultiplex
    pub fn is_multiplex(&self) -> bool {
        self.is_multiplex
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:171 WorkerProcessMetrics.isSandboxed
    pub fn is_sandboxed(&self) -> bool {
        self.is_sandbox
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:175 WorkerProcessMetrics.getWorkerKeyHash
    pub fn get_worker_key_hash(&self) -> i32 {
        self.worker_key_hash
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:179 WorkerProcessMetrics.getUsedMemoryInKb
    pub fn get_used_memory_in_kb(&self) -> i32 {
        self.mutable.lock().memory_in_kb
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:183 WorkerProcessMetrics.getStatus
    pub fn get_status(&self) -> &Arc<WorkerProcessStatus> {
        &self.status
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetrics.java:187 WorkerProcessMetrics.toProto
    pub fn to_proto(&self) -> WorkerMetrics {
        let m = self.mutable.lock();
        let mut stats = WorkerStats {
            worker_memory_in_kb: m.memory_in_kb,
            prior_worker_memory_in_kb: m.prior_memory_in_kb,
            ..Default::default()
        };
        if let Some(t) = m.last_collected_time {
            stats.collect_time_in_ms = t;
        }
        if let Some(t) = m.last_call_time {
            stats.last_action_start_time_in_ms = t;
        }

        let mut builder = WorkerMetrics {
            // addAllWorkerIds: uint32 field.
            worker_ids: self.worker_ids.lock().iter().map(|i| *i as u32).collect(),
            // setProcessId((int) processId): uint32 field.
            process_id: (self.process_id as i32) as u32,
            mnemonic: self.mnemonic.clone(),
            is_sandbox: self.is_sandbox,
            is_multiplex: self.is_multiplex,
            is_measurable: m.is_measurable,
            worker_key_hash: self.worker_key_hash as i64,
            worker_status: self.status.to_worker_status() as i32,
            actions_executed: self.actions_executed.load(Ordering::SeqCst) as i64,
            prior_actions_executed: m.prior_actions_executed as i64,
            worker_stats: vec![stats],
            ..Default::default()
        };

        if let Some(code) = self.status.get_worker_code() {
            builder.code = Some(code as i32);
        }

        builder
    }
}

/// `ResourceSnapshot`: memory per pid and the collection time (epoch milliseconds).
// Java: com/google/devtools/build/lib/metrics/ResourceSnapshot.java:23 ResourceSnapshot
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceSnapshot {
    pub pid_to_memory_in_kb: HashMap<i64, i32>,
    pub collection_time_millis: i64,
}

/// The method of `PsInfoCollector` the metrics collector calls (Java's tests mock the class).
pub trait PsInfoCollectorApi: Send + Sync {
    /// `collectResourceUsage(processIds, clock)`.
    fn collect_resource_usage(&self, process_ids: &[i64], clock: &dyn Clock) -> ResourceSnapshot;
}

impl PsInfoCollectorApi for PsInfoCollector {
    fn collect_resource_usage(&self, process_ids: &[i64], clock: &dyn Clock) -> ResourceSnapshot {
        PsInfoCollector::collect_resource_usage(self, process_ids, clock)
    }
}

/// The method of `CgroupsInfoCollector` the metrics collector calls (Java's tests mock the
/// class).
pub trait CgroupsInfoCollectorApi: Send + Sync {
    /// `collectResourceUsage(pidToCgroups, clock)`.
    fn collect_resource_usage(
        &self,
        pid_to_cgroups: &BTreeMap<i64, Arc<dyn crate::sandbox::cgroups::Cgroup>>,
        clock: &dyn Clock,
    ) -> ResourceSnapshot;
}

/// Collects resource usage of processes from their cgroups.
// Java: com/google/devtools/build/lib/metrics/CgroupsInfoCollector.java:28 CgroupsInfoCollector
pub struct CgroupsInfoCollector;

impl CgroupsInfoCollector {
    // Java: com/google/devtools/build/lib/metrics/CgroupsInfoCollector.java:32 CgroupsInfoCollector.instance
    pub fn instance() -> &'static CgroupsInfoCollector {
        static INSTANCE: CgroupsInfoCollector = CgroupsInfoCollector;
        &INSTANCE
    }
}

impl CgroupsInfoCollectorApi for CgroupsInfoCollector {
    /// The memory of each existing cgroup.
    // Java: com/google/devtools/build/lib/metrics/CgroupsInfoCollector.java:36 CgroupsInfoCollector.collectResourceUsage
    fn collect_resource_usage(
        &self,
        pid_to_cgroups: &BTreeMap<i64, Arc<dyn crate::sandbox::cgroups::Cgroup>>,
        clock: &dyn Clock,
    ) -> ResourceSnapshot {
        let mut pid_to_memory_in_kb = HashMap::new();
        for (pid, cgroup) in pid_to_cgroups {
            if cgroup.exists() {
                pid_to_memory_in_kb.insert(*pid, cgroup.get_memory_usage_in_kb());
            }
        }
        ResourceSnapshot {
            pid_to_memory_in_kb,
            collection_time_millis: clock.current_time_millis(),
        }
    }
}

impl ResourceSnapshot {
    // Java: com/google/devtools/build/lib/metrics/ResourceSnapshot.java:34 ResourceSnapshot.create
    pub fn create(
        pid_to_memory_in_kb: HashMap<i64, i32>,
        collection_time_millis: i64,
    ) -> ResourceSnapshot {
        ResourceSnapshot {
            pid_to_memory_in_kb,
            collection_time_millis,
        }
    }

    // Java: com/google/devtools/build/lib/metrics/ResourceSnapshot.java:40 ResourceSnapshot.createEmpty
    pub fn create_empty(collection_time_millis: i64) -> ResourceSnapshot {
        ResourceSnapshot {
            pid_to_memory_in_kb: HashMap::new(),
            collection_time_millis,
        }
    }
}

/// `PsInfoCollector.PsInfo`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PsInfo {
    pid: i64,
    parent_pid: i64,
    memory_in_kb: i32,
}

/// `PsInfoCollector.PsSnapshot`.
struct PsSnapshot {
    pid_to_ps_info: HashMap<i64, PsInfo>,
    pid_to_children_ps_info: HashMap<i64, Vec<PsInfo>>,
    collection_time_millis: i64,
    process_pids_hash: i32,
}

// Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:42 PsInfoCollector.MIN_COLLECTION_INTERVAL
const MIN_COLLECTION_INTERVAL: Duration = Duration::from_millis(500);

/// Collects the memory of process trees with `ps`.
// Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:40 PsInfoCollector
pub struct PsInfoCollector {
    current_ps_snapshot: Mutex<Option<PsSnapshot>>,
    /// `collectDataFromPs()`: the `@VisibleForTesting` method that Java's test stubs on a spy of
    /// the instance; the instance's is [`PsInfoCollector::collect_data_from_ps`].
    collect_data_from_ps_fn: fn() -> HashMap<i64, PsInfo>,
}

/// `ImmutableSet<Long>.hashCode()`: the sum of `Long.hashCode` of the elements.
fn java_long_set_hash(pids: &[i64]) -> i32 {
    let mut h: i32 = 0;
    for p in pids {
        h = h.wrapping_add((*p ^ ((*p as u64) >> 32) as i64) as i32);
    }
    h
}

impl PsInfoCollector {
    // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:43 PsInfoCollector.instance
    pub fn instance() -> &'static PsInfoCollector {
        static INSTANCE: LazyLock<PsInfoCollector> = LazyLock::new(|| PsInfoCollector {
            current_ps_snapshot: Mutex::new(None),
            collect_data_from_ps_fn: PsInfoCollector::collect_data_from_ps,
        });
        &INSTANCE
    }

    /// If ps snapshot was outdated will update it, and then returns resource consumption
    /// snapshot of processes subtrees based on collected ps snapshot.
    // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:57 PsInfoCollector.collectResourceUsage
    pub fn collect_resource_usage(
        &self,
        process_ids: &[i64],
        clock: &dyn Clock,
    ) -> ResourceSnapshot {
        let now = clock.current_time_millis();
        let mut current = self.current_ps_snapshot.lock();
        let pids_hash = java_long_set_hash(process_ids);
        let outdated = match current.as_ref() {
            None => true,
            Some(s) => {
                now - s.collection_time_millis > MIN_COLLECTION_INTERVAL.as_millis() as i64
                    || s.process_pids_hash != pids_hash
            }
        };
        if outdated {
            *current = Some(self.update_ps_snapshot(clock, pids_hash));
        }
        let snapshot = current.as_ref().unwrap();

        let mut pid_to_memory_in_kb = HashMap::new();
        for pid in process_ids {
            let Some(ps_info) = snapshot.pid_to_ps_info.get(pid) else {
                continue;
            };
            pid_to_memory_in_kb.insert(
                *pid,
                PsInfoCollector::collect_memory_usage_of_descendants(ps_info, snapshot, 0),
            );
        }
        ResourceSnapshot {
            pid_to_memory_in_kb,
            collection_time_millis: snapshot.collection_time_millis,
        }
    }

    /// Updates current snapshot of all processes state, using ps command.
    // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:83 PsInfoCollector.updatePsSnapshot
    fn update_ps_snapshot(&self, clock: &dyn Clock, process_pids_hash: i32) -> PsSnapshot {
        let pid_to_ps_info = (self.collect_data_from_ps_fn)();
        let mut pid_to_children_ps_info: HashMap<i64, Vec<PsInfo>> = HashMap::new();
        for info in pid_to_ps_info.values() {
            pid_to_children_ps_info
                .entry(info.parent_pid)
                .or_default()
                .push(*info);
        }
        PsSnapshot {
            pid_to_ps_info,
            pid_to_children_ps_info,
            collection_time_millis: clock.current_time_millis(),
            process_pids_hash,
        }
    }

    /// Collects memory usage for every process.
    // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:96 PsInfoCollector.collectDataFromPs
    fn collect_data_from_ps() -> HashMap<i64, PsInfo> {
        // buildPsProcess: new ProcessBuilder("ps", "-e", "-o", "pid,ppid,rss").start()
        // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:149 PsInfoCollector.buildPsProcess
        let mut builder = blaze_shell::java_process::JavaProcessBuilder::new();
        builder.command(
            ["ps", "-e", "-o", "pid,ppid,rss"]
                .iter()
                .map(|a| a.to_string())
                .collect(),
        );
        let process = match builder.start() {
            Ok(process) => process,
            Err(e) => {
                // ProcessBuilder.start's failure is an IOException.
                // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:104 PsInfoCollector.collectDataFromPs
                blaze_util::server_logger::warning(
                    PS_INFO_COLLECTOR,
                    "collectDataFromPs",
                    "Error while executing command ps",
                    Some(&blaze_shell::java_process::java_io_exception_to_string(&e)),
                );
                return HashMap::new();
            }
        };
        let ps_infos = match process.get_input_stream() {
            Some(stdout) => PsInfoCollector::collect_data_from_ps_process(stdout),
            None => HashMap::new(),
        };
        // Java leaves the exited process to the JVM's reaper; here it is reaped at once.
        let _ = process.wait_for();
        ps_infos
    }

    /// Parses the output of `ps -e -o pid,ppid,rss`: a header line, then pid, parent pid and
    /// resident memory in kilobytes per line.
    ///
    /// PORT: Java takes the `Process` and reads its `getInputStream()`; this takes that stream.
    // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:109 PsInfoCollector.collectDataFromPsProcess
    fn collect_data_from_ps_process(ps_output: impl std::io::Read) -> HashMap<i64, PsInfo> {
        let mut ps_infos = HashMap::new();
        // new BufferedReader(new InputStreamReader(psProcess.getInputStream(), UTF_8))
        let reader = JavaUtf8Lines::new(ps_output);
        // `psOutput`'s toString() in the parse-error line: Object.toString(), the class name and
        // an identity hash. Java's hash is an arbitrary per-object value; the reader's address
        // stands in for it.
        let reader_identity = format!(
            "java.io.BufferedReader@{:x}",
            (&reader as *const _ as usize) as u32
        );
        let mut is_first = true;
        for line in reader {
            let output = match line {
                Ok(output) => output,
                Err(e) => {
                    // BufferedReader.readLine's IOException (the catch at :141).
                    log_error_while_parsing_ps_output(
                        &reader_identity,
                        &blaze_shell::java_process::java_io_exception_to_string(&e),
                    );
                    break;
                }
            };
            if is_first {
                is_first = false;
                continue;
            }
            let line: Vec<&str> = output
                .split(' ')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            if line.len() != 3 {
                // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:131 PsInfoCollector.collectDataFromPsProcess
                blaze_util::server_logger::warning(
                    PS_INFO_COLLECTOR,
                    "collectDataFromPsProcess",
                    &format!("Unexpected length of split line {} {}", output, line.len()),
                    None,
                );
                continue;
            }
            // Long.parseLong, Long.parseLong, Integer.parseInt in order: the first that fails
            // throws NumberFormatException, caught at :141, which ends the loop.
            let parsed = line[0]
                .parse::<i64>()
                .map_err(|_| line[0])
                .and_then(|pid| {
                    line[1]
                        .parse::<i64>()
                        .map(|ppid| (pid, ppid))
                        .map_err(|_| line[1])
                })
                .and_then(|(pid, ppid)| {
                    line[2]
                        .parse::<i32>()
                        .map(|rss| (pid, ppid, rss))
                        .map_err(|_| line[2])
                });
            let (pid, parent_pid, memory_in_kb) = match parsed {
                Ok(values) => values,
                Err(input) => {
                    log_error_while_parsing_ps_output(
                        &reader_identity,
                        &format!("java.lang.NumberFormatException: For input string: \"{input}\""),
                    );
                    break;
                }
            };
            // `buildKeepingLast`: a pid listed twice keeps its last line.
            ps_infos.insert(
                pid,
                PsInfo {
                    pid,
                    parent_pid,
                    memory_in_kb,
                },
            );
        }
        ps_infos
    }

    /// Recursively collects total memory usage of all descendants of the process.
    // Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:154 PsInfoCollector.collectMemoryUsageOfDescendants
    fn collect_memory_usage_of_descendants(
        ps_info: &PsInfo,
        ps_snapshot: &PsSnapshot,
        depth: usize,
    ) -> i32 {
        let mut current_memory_in_kb = ps_info.memory_in_kb;
        // PORT: `ps` can report a pid as its own ancestor only for pid 0; the depth guard keeps a
        // malformed listing from recursing forever (Java would overflow the stack).
        if depth > 4096 {
            return current_memory_in_kb;
        }
        if let Some(children) = ps_snapshot.pid_to_children_ps_info.get(&ps_info.pid) {
            for child in children {
                if child.pid == ps_info.pid {
                    continue;
                }
                current_memory_in_kb = current_memory_in_kb.wrapping_add(
                    PsInfoCollector::collect_memory_usage_of_descendants(
                        child,
                        ps_snapshot,
                        depth + 1,
                    ),
                );
            }
        }
        current_memory_in_kb
    }
}

// Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:238 WorkerProcessMetricsCollector.MAX_PUBLISHED_WORKER_METRICS
pub const MAX_PUBLISHED_WORKER_METRICS: usize = 50;

/// Collects and populates system metrics about persistent workers.
// Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:44 WorkerProcessMetricsCollector
pub struct WorkerProcessMetricsCollector {
    clock: Mutex<Arc<dyn Clock>>,
    /// Mapping of worker process ids to their process metrics. This contains all workers that
    /// have been alive at any point during the build.
    ///
    /// PORT: java-hash-order. Java iterates a `ConcurrentHashMap<Long, ...>`; for the few
    /// workers of a build (fewer buckets than pids are apart) that is ascending pid order modulo
    /// the table size. The map is ordered by pid; `limitWorkerMetricsToPublish` sorts what
    /// reaches the build event stream by worker id anyway.
    pid_to_worker_process_metrics: Mutex<BTreeMap<i64, Arc<WorkerProcessMetrics>>>,
    use_cgroups_on_linux: Mutex<bool>,
    /// `pidToCgroups`: the cgroup of each worker process that has one.
    pid_to_cgroups: Mutex<BTreeMap<i64, Arc<dyn crate::sandbox::cgroups::Cgroup>>>,
    ps_info_collector: Arc<dyn PsInfoCollectorApi>,
    cgroups_info_collector: Arc<dyn CgroupsInfoCollectorApi>,
    /// For tests: the result of `collectResourceUsage()` (Java's tests stub the spy's method).
    fake_resource_usage: Mutex<Option<ResourceSnapshot>>,
}

impl WorkerProcessMetricsCollector {
    /// The metrics collector (a static singleton instance).
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:47 WorkerProcessMetricsCollector.instance
    pub fn instance() -> &'static WorkerProcessMetricsCollector {
        static INSTANCE: LazyLock<WorkerProcessMetricsCollector> =
            LazyLock::new(WorkerProcessMetricsCollector::new);
        &INSTANCE
    }

    /// A separate collector over the process-wide `PsInfoCollector` and `CgroupsInfoCollector`.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:62 WorkerProcessMetricsCollector.<init>
    pub fn new() -> WorkerProcessMetricsCollector {
        struct Ps;
        impl PsInfoCollectorApi for Ps {
            fn collect_resource_usage(
                &self,
                process_ids: &[i64],
                clock: &dyn Clock,
            ) -> ResourceSnapshot {
                PsInfoCollector::instance().collect_resource_usage(process_ids, clock)
            }
        }
        struct Cg;
        impl CgroupsInfoCollectorApi for Cg {
            fn collect_resource_usage(
                &self,
                pid_to_cgroups: &BTreeMap<i64, Arc<dyn crate::sandbox::cgroups::Cgroup>>,
                clock: &dyn Clock,
            ) -> ResourceSnapshot {
                CgroupsInfoCollector::instance().collect_resource_usage(pid_to_cgroups, clock)
            }
        }
        WorkerProcessMetricsCollector::with_collectors(Arc::new(Ps), Arc::new(Cg))
    }

    /// `@VisibleForTesting WorkerProcessMetricsCollector(psInfoCollector, cgroupsInfoCollector)`.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:68 WorkerProcessMetricsCollector.<init>
    pub fn with_collectors(
        ps_info_collector: Arc<dyn PsInfoCollectorApi>,
        cgroups_info_collector: Arc<dyn CgroupsInfoCollectorApi>,
    ) -> WorkerProcessMetricsCollector {
        WorkerProcessMetricsCollector {
            clock: Mutex::new(Arc::new(JavaClock)),
            pid_to_worker_process_metrics: Mutex::new(BTreeMap::new()),
            use_cgroups_on_linux: Mutex::new(false),
            pid_to_cgroups: Mutex::new(BTreeMap::new()),
            ps_info_collector,
            cgroups_info_collector,
            fake_resource_usage: Mutex::new(None),
        }
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:79 WorkerProcessMetricsCollector.setClock
    pub fn set_clock(&self, clock: Arc<dyn Clock>) {
        *self.clock.lock() = clock;
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:83 WorkerProcessMetricsCollector.setUseCgroupsOnLinux
    pub fn set_use_cgroups_on_linux(&self, use_cgroups_on_linux: bool) {
        *self.use_cgroups_on_linux.lock() = use_cgroups_on_linux;
    }

    /// For tests: `doReturn(snapshot).when(spyCollector).collectResourceUsage()`.
    pub fn set_resource_usage_for_testing(&self, snapshot: Option<ResourceSnapshot>) {
        *self.fake_resource_usage.lock() = snapshot;
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:87 WorkerProcessMetricsCollector.collectResourceUsage
    fn collect_resource_usage(&self) -> ResourceSnapshot {
        if let Some(snapshot) = self.fake_resource_usage.lock().clone() {
            return snapshot;
        }
        // Only collect for process we know are alive.
        let alive_pids: Vec<i64> = self
            .pid_to_worker_process_metrics
            .lock()
            .iter()
            .filter(|(_, m)| !m.get_status().is_killed())
            .map(|(pid, _)| *pid)
            .collect();
        self.collect_resource_usage_for(blaze_shell::util::os::OS::get_current(), &alive_pids)
    }

    /// Collects memory usage of all ancestors of processes by pid. If a pid does not allow
    /// collecting memory usage, it is silently ignored.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:103 WorkerProcessMetricsCollector.collectResourceUsage
    pub fn collect_resource_usage_for(
        &self,
        os: blaze_shell::util::os::OS,
        alive_pids: &[i64],
    ) -> ResourceSnapshot {
        use blaze_shell::util::os::OS;
        let clock = self.clock.lock().clone();
        // TODO(b/181317827): Support Windows.
        if alive_pids.is_empty() {
            return ResourceSnapshot::create_empty(clock.current_time_millis());
        }
        if os == OS::Darwin {
            return self
                .ps_info_collector
                .collect_resource_usage(alive_pids, &*clock);
        }
        if os == OS::Linux {
            if *self.use_cgroups_on_linux.lock() {
                // Remove the killed pids so that we only collect from the cgroups that are alive.
                let mut pid_to_cgroups = self.pid_to_cgroups.lock();
                pid_to_cgroups.retain(|pid, _| alive_pids.contains(pid));
                return self
                    .cgroups_info_collector
                    .collect_resource_usage(&pid_to_cgroups, &*clock);
            }
            // Default to using ps if cgroups is not enabled.
            return self
                .ps_info_collector
                .collect_resource_usage(alive_pids, &*clock);
        }
        ResourceSnapshot::create_empty(clock.current_time_millis())
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:128 WorkerProcessMetricsCollector.getLiveWorkerProcessMetrics
    pub fn get_live_worker_process_metrics(&self) -> Vec<Arc<WorkerProcessMetrics>> {
        self.collect_metrics()
            .into_iter()
            .filter(|m| !m.get_status().is_killed())
            .collect()
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:134 WorkerProcessMetricsCollector.collectMetrics
    pub fn collect_metrics(&self) -> Vec<Arc<WorkerProcessMetrics>> {
        let resource_snapshot = self.collect_resource_usage();

        let pid_to_memory_in_kb = &resource_snapshot.pid_to_memory_in_kb;
        let collection_time = resource_snapshot.collection_time_millis;

        let mut worker_metrics = Vec::new();
        let entries: Vec<Arc<WorkerProcessMetrics>> = self
            .pid_to_worker_process_metrics
            .lock()
            .values()
            .cloned()
            .collect();
        for worker_metric in entries {
            if worker_metric.get_status().is_killed() {
                // If it was previously killed by Bazel, we don't do anything.
                worker_metrics.push(worker_metric);
                continue;
            }

            let pid = worker_metric.get_process_id();
            let memory_in_kb = pid_to_memory_in_kb.get(&pid).copied().unwrap_or(0);

            if memory_in_kb == 0 {
                // If it is not measurable, not killed by Bazel but has executed actions, then we
                // assume that something has happened to the worker process that is not accounted
                // for by Bazel and set this to KILLED_UNKNOWN. If a separate thread comes along to
                // update the status with a more specific reason why it is killed, then we allow
                // such an update.
                if worker_metric.get_actions_executed() > 0 {
                    worker_metric
                        .get_status()
                        .maybe_update_status(Status::KilledUnknown);
                }
                // We want to add the worker metric even if it is not measurable.
                worker_metrics.push(worker_metric);
                continue;
            }

            // If it is measurable, we want to update the collected metrics.
            worker_metric.add_collected_metrics(memory_in_kb, collection_time);
            worker_metrics.push(worker_metric);
        }

        worker_metrics
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:177 WorkerProcessMetricsCollector.onWorkerFinishExecution
    pub fn on_worker_finish_execution(&self, process_id: i64) {
        let wpm = self
            .pid_to_worker_process_metrics
            .lock()
            .get(&process_id)
            .cloned();
        let Some(wpm) = wpm else {
            return;
        };
        wpm.increment_actions_executed();
    }

    /// Returns a prioritized and limited list of WorkerMetrics to be published to the BEP.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:188 WorkerProcessMetricsCollector.limitWorkerMetricsToPublish
    pub fn limit_worker_metrics_to_publish(
        metrics: Vec<WorkerMetrics>,
        limit: usize,
    ) -> Vec<WorkerMetrics> {
        let mut sorted = metrics;
        // Stream.sorted is stable.
        sorted.sort_by(worker_metrics_publish_comparator);
        sorted.truncate(limit);
        sorted.sort_by_key(|m| m.worker_ids[0] as i32);
        sorted
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:228 WorkerProcessMetricsCollector.getLiveWorkerMetrics
    pub fn get_live_worker_metrics(&self) -> Vec<WorkerMetrics> {
        self.get_live_worker_process_metrics()
            .iter()
            .map(|m| m.to_proto())
            .collect()
    }

    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:234 WorkerProcessMetricsCollector.clear
    pub fn clear(&self) {
        self.pid_to_worker_process_metrics.lock().clear();
    }

    /// `getPidToWorkerProcessMetrics()` (`@VisibleForTesting`).
    pub fn get_pid_to_worker_process_metrics(&self) -> BTreeMap<i64, Arc<WorkerProcessMetrics>> {
        self.pid_to_worker_process_metrics.lock().clone()
    }

    /// Initializes workerIdToWorkerProperties for workers. If worker metrics already exists for
    /// this worker, only updates the last call time and maybe adds the multiplex worker id.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:247 WorkerProcessMetricsCollector.registerWorker
    pub fn register_worker(
        &self,
        worker_id: i32,
        process_id: i64,
        status: &Arc<WorkerProcessStatus>,
        mnemonic: &str,
        is_multiplex: bool,
        is_sandboxed: bool,
        worker_key_hash: i32,
        cgroup: Option<Arc<dyn crate::sandbox::cgroups::Cgroup>>,
    ) {
        let worker_metric = {
            let mut map = self.pid_to_worker_process_metrics.lock();
            map.entry(process_id)
                .or_insert_with(|| {
                    Arc::new(WorkerProcessMetrics::new(
                        vec![worker_id],
                        process_id,
                        status.clone(),
                        mnemonic,
                        is_multiplex,
                        is_sandboxed,
                        worker_key_hash,
                    ))
                })
                .clone()
        };
        if let Some(cgroup) = cgroup {
            self.pid_to_cgroups
                .lock()
                .entry(process_id)
                .or_insert(cgroup);
        }
        worker_metric.set_last_call_time(self.clock.lock().current_time_millis());
        worker_metric.maybe_add_worker_id(worker_id, status);
    }

    /// Removes all WorkerProcessMetrics that were marked as killed.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:275 WorkerProcessMetricsCollector.clearKilledWorkerProcessMetrics
    pub fn clear_killed_worker_process_metrics(&self) {
        let mut map = self.pid_to_worker_process_metrics.lock();
        let pids_to_remove: HashSet<i64> = map
            .iter()
            .filter(|(_, m)| m.get_status().is_killed())
            .map(|(pid, _)| *pid)
            .collect();
        map.retain(|pid, _| !pids_to_remove.contains(pid));
    }

    /// To reset states in each WorkerProcessMetric before each command where applicable.
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:285 WorkerProcessMetricsCollector.beforeCommand
    pub fn before_command(&self) {
        for m in self.pid_to_worker_process_metrics.lock().values() {
            m.on_before_command();
        }
    }
}

/// Because we log all worker processes that have been alive at any point during the build, the
/// size of this list might grow out of hand if there is some issue with the build (e.g.
/// kill-create cycles). As such, we enforce rules to prioritize WorkerMetrics before limiting:
/// (1) Prioritize WorkerStatuses ALIVE, then KILLED_DUE_TO_MEMORY_PRESSURE, then all remaining
/// worker statuses. (2) Then prioritize by decreasing memory usage and (3) limit to a fixed
/// number.
// Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:206 WorkerProcessMetricsCollector.WorkerMetricsPublishComparator
pub fn worker_metrics_publish_comparator(
    m1: &WorkerMetrics,
    m2: &WorkerMetrics,
) -> std::cmp::Ordering {
    // Java: com/google/devtools/build/lib/worker/WorkerProcessMetricsCollector.java:208 WorkerProcessMetricsCollector.WorkerMetricsPublishComparator.getWorkerStatusPriority
    fn get_worker_status_priority(status: i32) -> i32 {
        // Lower value is prioritized.
        if status == WorkerStatus::Alive as i32 {
            0
        } else if status == WorkerStatus::KilledDueToMemoryPressure as i32 {
            1
        } else {
            2
        }
    }
    let s1 = get_worker_status_priority(m1.worker_status);
    let s2 = get_worker_status_priority(m2.worker_status);
    if s1 != s2 {
        return s1.cmp(&s2);
    }
    m2.worker_stats[0]
        .worker_memory_in_kb
        .cmp(&m1.worker_stats[0].worker_memory_in_kb)
}

/// The source class of the ps collector's server-log records.
const PS_INFO_COLLECTOR: &str = "com.google.devtools.build.lib.metrics.PsInfoCollector";

/// The catch of `collectDataFromPsProcess` (`IllegalArgumentException | IOException`): `%s` of
/// the reader is `reader_identity`; `cause` is the exception's `toString()`.
// Java: com/google/devtools/build/lib/metrics/PsInfoCollector.java:142 PsInfoCollector.collectDataFromPsProcess
fn log_error_while_parsing_ps_output(reader_identity: &str, cause: &str) {
    blaze_util::server_logger::warning(
        PS_INFO_COLLECTOR,
        "collectDataFromPsProcess",
        &format!("Error while parsing psOutput: {reader_identity}"),
        Some(cause),
    );
}

/// The lines `new BufferedReader(new InputStreamReader(in, UTF_8))` gives with `readLine()` until
/// it returns null: a line ends at "\n", "\r" or "\r\n" and comes without its terminator, a last
/// line without one is still a line, and bytes that are not UTF-8 become U+FFFD as the JDK's
/// replacing decoder makes them ([`blaze_util::string_encoding::java_new_string_utf8`]; neither
/// terminator byte can be part of a multi-byte sequence, so decoding line by line gives the
/// stream decoder's result). A read error ends the lines.
struct JavaUtf8Lines<R> {
    reader: BufReader<R>,
    /// The last line ended at "\r": a "\n" right after it belongs to that terminator.
    skip_lf: bool,
    done: bool,
}

impl<R: std::io::Read> JavaUtf8Lines<R> {
    fn new(input: R) -> JavaUtf8Lines<R> {
        JavaUtf8Lines {
            reader: BufReader::new(input),
            skip_lf: false,
            done: false,
        }
    }
}

impl<R: std::io::Read> Iterator for JavaUtf8Lines<R> {
    type Item = std::io::Result<String>;

    fn next(&mut self) -> Option<std::io::Result<String>> {
        if self.done {
            return None;
        }
        let mut line: Vec<u8> = Vec::new();
        loop {
            let buf = match self.reader.fill_buf() {
                Ok(buf) => buf,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
            };
            if buf.is_empty() {
                self.done = true;
                return (!line.is_empty())
                    .then(|| Ok(blaze_util::string_encoding::java_new_string_utf8(&line)));
            }
            if self.skip_lf {
                self.skip_lf = false;
                if buf[0] == b'\n' {
                    self.reader.consume(1);
                    continue;
                }
            }
            match buf.iter().position(|&b| b == b'\n' || b == b'\r') {
                Some(end) => {
                    line.extend_from_slice(&buf[..end]);
                    self.skip_lf = buf[end] == b'\r';
                    self.reader.consume(end + 1);
                    return Some(Ok(blaze_util::string_encoding::java_new_string_utf8(&line)));
                }
                None => {
                    let len = buf.len();
                    line.extend_from_slice(buf);
                    self.reader.consume(len);
                }
            }
        }
    }
}

#[cfg(test)]
mod java_utf8_lines_test {
    use super::*;

    /// Every line of `input`, each as its code points.
    fn lines(input: &[u8]) -> Vec<Vec<u32>> {
        JavaUtf8Lines::new(input)
            .map(|line| line.unwrap().chars().map(|c| c as u32).collect())
            .collect()
    }

    /// Expected values recorded on the oracle's embedded JDK (OpenJDK 25.0.2) with
    /// `BufferedReader(InputStreamReader(ByteArrayInputStream(bytes), UTF_8)).readLine()`:
    /// ~/.cache/blaze/work/exec-6/utf8-probe/Utf8Probe.java (java.out, the decoding) and
    /// ReadLineProbe.java (readline-java.out, the terminators).
    #[test]
    fn blaze_only_ps_output_lines_follow_java_read_line() {
        const R: u32 = 0xFFFD;
        let decoding: [(&[u8], &[u32]); 9] = [
            (&[0x61, 0xE2, 0x82, 0x62], &[0x61, R, 0x62]),
            (&[0x61, 0xC0, 0xAF, 0x62], &[0x61, R, R, 0x62]),
            (&[0x61, 0xE0, 0x80, 0xAF, 0x62], &[0x61, R, R, R, 0x62]),
            (&[0x61, 0xED, 0xA0, 0x80, 0x62], &[0x61, R, 0x62]),
            (&[0x61, 0x80, 0x62], &[0x61, R, 0x62]),
            (&[0x61, 0xF0, 0x9F, 0x98], &[0x61, R]),
            (
                &[0x61, 0xF4, 0x90, 0x80, 0x80, 0x62],
                &[0x61, R, R, R, R, 0x62],
            ),
            (&[0x61, 0xFF, 0x62], &[0x61, R, 0x62]),
            (&[0x61, 0xE2, 0x28, 0xA1, 0x62], &[0x61, R, 0x28, R, 0x62]),
        ];
        for (input, want) in decoding {
            assert_eq!(lines(input), vec![want.to_vec()], "{input:02X?}");
        }
        let terminators: [(&[u8], &[&[u32]]); 9] = [
            (&[0x61, 0x0A, 0x62], &[&[0x61], &[0x62]]),
            (&[0x61, 0x0D, 0x62], &[&[0x61], &[0x62]]),
            (&[0x61, 0x0D, 0x0A, 0x62], &[&[0x61], &[0x62]]),
            (&[0x61, 0x0A], &[&[0x61]]),
            (&[0x61, 0x0D, 0x0D, 0x62], &[&[0x61], &[], &[0x62]]),
            (&[0x0A, 0x0A], &[&[], &[]]),
            (&[0x61, 0x0A, 0x0D, 0x62], &[&[0x61], &[], &[0x62]]),
            (&[0xE2, 0x0A, 0x62], &[&[R], &[0x62]]),
            (&[], &[]),
        ];
        for (input, want) in terminators {
            let want: Vec<Vec<u32>> = want.iter().map(|l| l.to_vec()).collect();
            assert_eq!(lines(input), want, "{input:02X?}");
        }
    }
}

#[cfg(test)]
// Java: src/test/java/com/google/devtools/build/lib/metrics/PsInfoCollectorTest.java:33 PsInfoCollectorTest
mod ps_info_collector_test {
    use super::*;

    // Java: src/test/java/com/google/devtools/build/lib/metrics/PsInfoCollectorTest.java:38 PsInfoCollectorTest.testCollectStats_ignoreSpaces
    #[test]
    fn test_collect_stats_ignore_spaces() {
        let ps_output = "    PID  \t  PPID \t  RSS\n   2 1 3216 \t\n  \t 3 1 \t 4096 \t";

        let pid_to_ps_info = PsInfoCollector::collect_data_from_ps_process(ps_output.as_bytes());

        let expected_pid_to_ps_info =
            HashMap::from([(2, ps_info(2, 1, 3216)), (3, ps_info(3, 1, 4096))]);
        assert_eq!(pid_to_ps_info, expected_pid_to_ps_info);
    }

    /// A byte that is not UTF-8 in ps's output becomes U+FFFD in Java's UTF-8 reader, so the
    /// header is skipped as usual and the lines after it parse.
    #[test]
    fn blaze_only_ps_output_with_bad_utf8_still_parses() {
        let ps_output: &[u8] = b"  PID  PPID   RSS\xff\n   2 1 3216\n";

        let pid_to_ps_info = PsInfoCollector::collect_data_from_ps_process(ps_output);

        assert_eq!(pid_to_ps_info, HashMap::from([(2, ps_info(2, 1, 3216))]));
    }

    /// `new PsInfoCollector.PsInfo(pid, parentPid, memoryInKb)`.
    fn ps_info(pid: i64, parent_pid: i64, memory_in_kb: i32) -> PsInfo {
        PsInfo {
            pid,
            parent_pid,
            memory_in_kb,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/metrics/PsInfoCollectorTest.java:54 PsInfoCollectorTest.testCollectStats_multipleSubprocesses
    #[test]
    fn test_collect_stats_multiple_subprocesses() {
        let clock = blaze_events::blaze_clock::instance();
        // pstree of these processes
        // 0-+-1---3-+-7
        //   |       `-8
        //   |-2-+-4
        //   |   `-9
        //   |-5
        //   `-10

        // ps command results:
        // PID PPID RSS
        // 1   0    3216
        // 2   0    4232
        // 3   1    1234
        // 4   2    1001
        // 5   0    40000
        // 7   3    2345
        // 8   3    3456
        // 9   2    1032
        // 10  0    1024
        fn ps_infos() -> HashMap<i64, PsInfo> {
            HashMap::from([
                (1, ps_info(1, 0, 3216)),
                (2, ps_info(2, 0, 4232)),
                (3, ps_info(3, 1, 1234)),
                (4, ps_info(4, 2, 1001)),
                (5, ps_info(5, 0, 40000)),
                (7, ps_info(7, 3, 2345)),
                (8, ps_info(8, 3, 3456)),
                (9, ps_info(9, 2, 1032)),
                (10, ps_info(10, 0, 1024)),
            ])
        }
        let pids = [1, 2, 5, 6];
        // `spy(PsInfoCollector.instance())` with `collectDataFromPs()` stubbed: a collector
        // without a snapshot whose ps data is the map above.
        let spy_collector = PsInfoCollector {
            current_ps_snapshot: Mutex::new(None),
            collect_data_from_ps_fn: ps_infos,
        };

        let resource_snapshot = spy_collector.collect_resource_usage(&pids, clock.as_ref());

        let expected_memory_usage_by_pid = HashMap::from([
            (1, 3216 + 1234 + 2345 + 3456),
            (2, 4232 + 1001 + 1032),
            (5, 40000),
        ]);
        assert_eq!(
            resource_snapshot.pid_to_memory_in_kb,
            expected_memory_usage_by_pid
        );
    }
}
