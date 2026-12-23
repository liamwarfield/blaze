//! Tests for `CgroupsInfoCollector`.
// Java: src/test/java/com/google/devtools/build/lib/metrics/CgroupsInfoCollectorTest.java:37 CgroupsInfoCollectorTest

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use blaze_exec::sandbox::cgroups::controller::{MemoryController, UnifiedMemory};
use blaze_exec::sandbox::cgroups::{Cgroup, CgroupsInfo, VirtualCgroup};
use blaze_exec::worker::worker_process_metrics::{CgroupsInfoCollector, CgroupsInfoCollectorApi};
use indexmap::IndexSet;

/// Stands in for Java's `mock(CgroupsInfo.class)` with `exists()` and `getMemoryUsageInKb()`
/// stubbed; the collector calls nothing else.
#[derive(Debug)]
struct StubCgroup {
    exists: bool,
    memory_usage_in_kb: i32,
}

impl Cgroup for StubCgroup {
    fn get_memory_usage_in_kb(&self) -> i32 {
        self.memory_usage_in_kb
    }
    fn exists(&self) -> bool {
        self.exists
    }
    fn add_process(&self, _pid: i64) -> io::Result<()> {
        unreachable!("not stubbed in the Java test")
    }
    fn paths(&self) -> Vec<PathBuf> {
        unreachable!("not stubbed in the Java test")
    }
    fn destroy(&self) {
        unreachable!("not stubbed in the Java test")
    }
}

// Java: src/test/java/com/google/devtools/build/lib/metrics/CgroupsInfoCollectorTest.java:42 CgroupsInfoCollectorTest.testCollectResourceUsage_returnsValidCgroupInfoMemoryUsage
#[test]
fn test_collect_resource_usage_returns_valid_cgroup_info_memory_usage() {
    let clock = blaze_events::blaze_clock::instance();
    let cgroups_info1: Arc<dyn Cgroup> = Arc::new(StubCgroup {
        exists: true,
        memory_usage_in_kb: 1000,
    });
    let cgroups_info2: Arc<dyn Cgroup> = Arc::new(StubCgroup {
        exists: false,
        memory_usage_in_kb: 2000,
    });
    let cgroups_info3: Arc<dyn Cgroup> = Arc::new(StubCgroup {
        exists: true,
        memory_usage_in_kb: 3000,
    });

    let snapshot = CgroupsInfoCollector::instance().collect_resource_usage(
        &BTreeMap::from([(1, cgroups_info1), (2, cgroups_info2), (3, cgroups_info3)]),
        clock.as_ref(),
    );
    assert_eq!(
        snapshot.pid_to_memory_in_kb,
        HashMap::from([(1, 1000), (3, 3000)])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/metrics/CgroupsInfoCollectorTest.java:62 CgroupsInfoCollectorTest.testCollectResourceUsage_returnsValidCgroupMemoryUsage
#[test]
fn test_collect_resource_usage_returns_valid_cgroup_memory_usage() {
    // FsApparatus.newNative(): a fresh directory on the native file system.
    let scratch = tempfile::tempdir().unwrap();
    let clock = blaze_events::blaze_clock::instance();
    let mut pid_to_cgroups: BTreeMap<i64, Arc<dyn Cgroup>> = BTreeMap::new();

    for i in 1..4 {
        let mut memory: Option<Arc<dyn MemoryController>> = None;
        if i != 2 {
            let memory_path = scratch.path().join(format!("cgroup-{i}/memory"));
            // scratch.file(path, content): creates the parent directories, writes the line.
            std::fs::create_dir_all(&memory_path).unwrap();
            std::fs::write(
                memory_path.join("memory.current"),
                format!("{}\n", i * 1000 * 1024),
            )
            .unwrap();
            memory = Some(Arc::new(UnifiedMemory::new(memory_path)));
        }
        let cgroup = VirtualCgroup::create(
            /* cpu= */ None,
            memory,
            IndexSet::new(),
            Some(CgroupsInfo::default()),
        );
        pid_to_cgroups.insert(i, Arc::new(cgroup));
    }

    let snapshot =
        CgroupsInfoCollector::instance().collect_resource_usage(&pid_to_cgroups, clock.as_ref());

    // Results from cgroups 2 should not be in the snapshot since it doesn't exist.
    assert_eq!(
        snapshot.pid_to_memory_in_kb,
        HashMap::from([(1, 1000), (3, 3000)])
    );
}
