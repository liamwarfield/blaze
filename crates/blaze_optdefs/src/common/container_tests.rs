//! Port of `test/jdk/jdk/internal/platform/cgroup/TestCgroupSubsystemFactory.java` (JDK
//! 25.0.2): the Java side's cgroup detection (`CgroupSubsystemFactory.determineType`) on the
//! test's fake `/proc` files.
// Java (JDK): test/jdk/jdk/internal/platform/cgroup/TestCgroupSubsystemFactory.java

use super::*;

const MNT_INFO_EMPTY: &str = "";
const CGROUPS_NON_ZERO_JOIN_CONTROLLERS: &str = concat!(
    "#subsys_name hierarchy num_cgroups enabled\n",
    "cpuset\t3\t1\t1\n",
    "cpu\t4\t153\t1\n",
    "cpuacct\t4\t153\t1\n",
    "blkio\t7\t87\t1\n",
    "memory\t4\t153\t1\n",
    "devices\t6\t87\t1\n",
    "freezer\t9\t1\t1\n",
    "net_cls\t4\t153\t1\n",
    "perf_event\t2\t1\t1\n",
    "net_prio\t4\t153\t1\n",
    "hugetlb\t4\t153\t1\n",
    "pids\t5\t95\t1\n",
    "rdma\t8\t1\t1\n"
);
const CGROUPS_NON_ZERO_CPU_CONTROLLER_ONLY: &str = concat!(
    "#subsys_name hierarchy num_cgroups enabled\n",
    "cpu\t4\t153\t1\n",
    "cpuacct\t4\t153\t1\n"
);
const SELF_CGROUP_NON_ZERO_CPU_CONTROLLER_ONLY: &str =
    "4:cpu,cpuacct:/user.slice/user-1000.slice/session-3.scope\n";
const SELF_CGROUP_NON_ZERO_JOIN_CONTROLLERS: &str = concat!(
    "9:cpuset:/\n",
    "8:perf_event:/\n",
    "7:rdma:/\n",
    "6:freezer:/\n",
    "5:blkio:/user.slice\n",
    "4:pids:/user.slice/user-1000.slice/session-3.scope\n",
    "3:devices:/user.slice\n",
    "2:cpu,cpuacct,memory,net_cls,net_prio,hugetlb:/user.slice/user-1000.slice/session-3.scope\n",
    "1:name=systemd:/user.slice/user-1000.slice/session-3.scope\n",
    "0::/user.slice/user-1000.slice/session-3.scope\n"
);
const CGROUPS_ZERO_HIERARCHY: &str = concat!(
    "#subsys_name hierarchy num_cgroups enabled\n",
    "cpuset 0 1 1\n",
    "cpu 0 1 1\n",
    "cpuacct 0 1 1\n",
    "memory 0 1 1\n",
    "devices 0 1 1\n",
    "freezer 0 1 1\n",
    "net_cls 0 1 1\n",
    "blkio 0 1 1\n",
    "perf_event 0 1 1 "
);
const CGROUPS_ZERO_HIERARCHY_MINIMAL: &str = concat!(
    "#subsys_name hierarchy num_cgroups enabled\n",
    "cpu 0 1 1\n"
);
const MNT_INFO_HYBRID: &str = concat!(
    "30 23 0:26 / /sys/fs/cgroup ro,nosuid,nodev,noexec shared:4 - tmpfs tmpfs ro,seclabel,mode=755\n",
    "31 30 0:27 / /sys/fs/cgroup/unified rw,nosuid,nodev,noexec,relatime shared:5 - cgroup2 none rw,seclabel,nsdelegate\n",
    "32 30 0:28 / /sys/fs/cgroup/systemd rw,nosuid,nodev,noexec,relatime shared:6 - cgroup none rw,seclabel,xattr,name=systemd\n",
    "35 30 0:31 / /sys/fs/cgroup/memory rw,nosuid,nodev,noexec,relatime shared:7 - cgroup none rw,seclabel,memory\n",
    "36 30 0:32 / /sys/fs/cgroup/pids rw,nosuid,nodev,noexec,relatime shared:8 - cgroup none rw,seclabel,pids\n",
    "37 30 0:33 / /sys/fs/cgroup/perf_event rw,nosuid,nodev,noexec,relatime shared:9 - cgroup none rw,seclabel,perf_event\n",
    "38 30 0:34 / /sys/fs/cgroup/net_cls,net_prio rw,nosuid,nodev,noexec,relatime shared:10 - cgroup none rw,seclabel,net_cls,net_prio\n",
    "39 30 0:35 / /sys/fs/cgroup/hugetlb rw,nosuid,nodev,noexec,relatime shared:11 - cgroup none rw,seclabel,hugetlb\n",
    "40 30 0:36 / /sys/fs/cgroup/cpu,cpuacct rw,nosuid,nodev,noexec,relatime shared:12 - cgroup none rw,seclabel,cpu,cpuacct\n",
    "41 30 0:37 / /sys/fs/cgroup/devices rw,nosuid,nodev,noexec,relatime shared:13 - cgroup none rw,seclabel,devices\n",
    "42 30 0:38 / /sys/fs/cgroup/cpuset rw,nosuid,nodev,noexec,relatime shared:14 - cgroup none rw,seclabel,cpuset\n",
    "43 30 0:39 / /sys/fs/cgroup/blkio rw,nosuid,nodev,noexec,relatime shared:15 - cgroup none rw,seclabel,blkio\n",
    "44 30 0:40 / /sys/fs/cgroup/freezer rw,nosuid,nodev,noexec,relatime shared:16 - cgroup none rw,seclabel,freezer\n"
);
const MNT_INFO_CPU_ONLY: &str = concat!(
    "30 23 0:26 / /sys/fs/cgroup ro,nosuid,nodev,noexec shared:4 - tmpfs tmpfs ro,seclabel,mode=755\n",
    "40 30 0:36 / /sys/fs/cgroup/cpu,cpuacct rw,nosuid,nodev,noexec,relatime shared:12 - cgroup none rw,seclabel,cpu,cpuacct\n"
);
const MNT_INFO_CGROUPV1_JOIN_CONTROLLERS: &str = concat!(
    "31 22 0:26 / /sys/fs/cgroup ro,nosuid,nodev,noexec shared:9 - tmpfs tmpfs ro,mode=755\n",
    "32 31 0:27 / /sys/fs/cgroup/unified rw,nosuid,nodev,noexec,relatime shared:10 - cgroup2 cgroup2 rw,nsdelegate\n",
    "33 31 0:28 / /sys/fs/cgroup/systemd rw,nosuid,nodev,noexec,relatime shared:11 - cgroup cgroup rw,xattr,name=systemd\n",
    "36 31 0:31 / /sys/fs/cgroup/perf_event rw,nosuid,nodev,noexec,relatime shared:15 - cgroup cgroup rw,perf_event\n",
    "37 31 0:32 / /sys/fs/cgroup/cpuset rw,nosuid,nodev,noexec,relatime shared:16 - cgroup cgroup rw,cpuset\n",
    "38 31 0:33 / /sys/fs/cgroup/cpu,cpuacct,net_cls,net_prio,hugetlb,memory rw,nosuid,nodev,noexec,relatime shared:17 - cgroup cgroup rw,cpu,cpuacct,memory,net_cls,net_prio,hugetlb\n",
    "39 31 0:34 / /sys/fs/cgroup/pids rw,nosuid,nodev,noexec,relatime shared:18 - cgroup cgroup rw,pids\n",
    "40 31 0:35 / /sys/fs/cgroup/devices rw,nosuid,nodev,noexec,relatime shared:19 - cgroup cgroup rw,devices\n",
    "41 31 0:36 / /sys/fs/cgroup/blkio rw,nosuid,nodev,noexec,relatime shared:20 - cgroup cgroup rw,blkio\n",
    "42 31 0:37 / /sys/fs/cgroup/rdma rw,nosuid,nodev,noexec,relatime shared:21 - cgroup cgroup rw,rdma\n",
    "43 31 0:38 / /sys/fs/cgroup/freezer rw,nosuid,nodev,noexec,relatime shared:22 - cgroup cgroup rw,freezer\n"
);
const MNT_INFO_COLONS: &str = concat!(
    "30 23 0:26 / /sys/fs/cgroup ro,nosuid,nodev,noexec shared:4 - tmpfs tmpfs ro,seclabel,mode=755\n",
    "31 30 0:27 / /sys/fs/cgroup/unified rw,nosuid,nodev,noexec,relatime shared:5 - cgroup2 none rw,seclabel,nsdelegate\n",
    "32 30 0:28 / /sys/fs/cgroup/systemd rw,nosuid,nodev,noexec,relatime shared:6 - cgroup none rw,seclabel,xattr,name=systemd\n",
    "4624 4583 0:31 /system.slice/containerd.service/kubepods-burstable-podf65e797d_d5f9_4604_9773_94f4bb9946a0.slice:cri-containerd:86ac6260f9f8a9c1276748250f330ae9c2fcefe5ae809364ad1e45f3edf7e08a /sys/fs/cgroup/memory ro,nosuid,nodev,noexec,relatime master:12 - cgroup cgroup rw,memory\n",
    "36 30 0:32 / /sys/fs/cgroup/pids rw,nosuid,nodev,noexec,relatime shared:8 - cgroup none rw,seclabel,pids\n",
    "37 30 0:33 / /sys/fs/cgroup/perf_event rw,nosuid,nodev,noexec,relatime shared:9 - cgroup none rw,seclabel,perf_event\n",
    "38 30 0:34 / /sys/fs/cgroup/net_cls,net_prio rw,nosuid,nodev,noexec,relatime shared:10 - cgroup none rw,seclabel,net_cls,net_prio\n",
    "39 30 0:35 / /sys/fs/cgroup/hugetlb rw,nosuid,nodev,noexec,relatime shared:11 - cgroup none rw,seclabel,hugetlb\n",
    "40 30 0:36 / /sys/fs/cgroup/cpu,cpuacct rw,nosuid,nodev,noexec,relatime shared:12 - cgroup none rw,seclabel,cpu,cpuacct\n",
    "41 30 0:37 / /sys/fs/cgroup/devices rw,nosuid,nodev,noexec,relatime shared:13 - cgroup none rw,seclabel,devices\n",
    "42 30 0:38 / /sys/fs/cgroup/cpuset rw,nosuid,nodev,noexec,relatime shared:14 - cgroup none rw,seclabel,cpuset\n",
    "43 30 0:39 / /sys/fs/cgroup/blkio rw,nosuid,nodev,noexec,relatime shared:15 - cgroup none rw,seclabel,blkio\n",
    "44 30 0:40 / /sys/fs/cgroup/freezer rw,nosuid,nodev,noexec,relatime shared:16 - cgroup none rw,seclabel,freezer\n"
);
const MNT_INFO_NON_TRIVIAL_ROOT: &str = "2207 2196 0:43 /system.slice/garden.service/garden/good/2f57368b-0eda-4e52-64d8-af5c /sys/fs/cgroup/cpu,cpuacct ro,nosuid,nodev,noexec,relatime master:25 - cgroup cgroup rw,cpu,cpuacct\n";
const CGROUPS_NON_ZERO_HIERARCHY: &str = concat!(
    "#subsys_name hierarchy   num_cgroups enabled\n",
    "cpuset  9   1   1\n",
    "cpu 7   1   1\n",
    "cpuacct 7   1   1\n",
    "blkio   10  1   1\n",
    "memory  2   90  1\n",
    "devices 8   74  1\n",
    "freezer 11  1   1\n",
    "net_cls 5   1   1\n",
    "perf_event  4   1   1\n",
    "net_prio    5   1   1\n",
    "hugetlb 6   1   1\n",
    "pids    3   80  1"
);
const MNT_INFO_CGROUPS_V2_ONLY: &str = "28 21 0:25 / /sys/fs/cgroup rw,nosuid,nodev,noexec,relatime shared:4 - cgroup2 none rw,seclabel,nsdelegate";
const MNT_INFO_CGROUPS_V1_SYSTEMD_ONLY: &str = concat!(
    "35 26 0:26 / /sys/fs/cgroup/systemd rw,nosuid,nodev,noexec,relatime - cgroup systemd rw,name=systemd\n",
    "26 18 0:19 / /sys/fs/cgroup rw,relatime - tmpfs none rw,size=4k,mode=755\n"
);
const MNT_INFO_CGROUPV1_MORE_CONTROLLERS: &str = concat!(
    "121 32 0:37 / /cpuset rw,relatime shared:69 - cgroup none rw,cpuset\n",
    "35 30 0:31 / /cgroup-in/memory rw,nosuid,nodev,noexec,relatime shared:7 - cgroup none rw,seclabel,memory\n",
    "36 30 0:32 / /cgroup-in/pids rw,nosuid,nodev,noexec,relatime shared:8 - cgroup none rw,seclabel,pids\n",
    "40 30 0:36 / /cgroup-in/cpu,cpuacct rw,nosuid,nodev,noexec,relatime shared:12 - cgroup none rw,seclabel,cpu,cpuacct\n",
    "40 30 0:36 / /cgroup-in/blkio rw,nosuid,nodev,noexec,relatime shared:12 - cgroup none rw,seclabel,blkio\n"
);
fn mnt_info_cgroups_v1_double_controllers() -> String {
    [MNT_INFO_HYBRID, MNT_INFO_CGROUPV1_MORE_CONTROLLERS].concat()
}
fn mnt_info_cgroups_v1_double_controllers2() -> String {
    [MNT_INFO_CGROUPV1_MORE_CONTROLLERS, MNT_INFO_HYBRID].concat()
}
const CGROUPV1_SELF_CGROUP_CONTENT: &str = concat!(
    "11:memory:/user.slice/user-1000.slice/user@1000.service\n",
    "10:hugetlb:/\n",
    "9:cpuset:/\n",
    "8:pids:/user.slice/user-1000.slice/user@1000.service\n",
    "7:freezer:/\n",
    "6:blkio:/\n",
    "5:net_cls,net_prio:/\n",
    "4:devices:/user.slice\n",
    "3:perf_event:/\n",
    "2:cpu,cpuacct:/\n",
    "1:name=systemd:/user.slice/user-1000.slice/user@1000.service/apps.slice/apps-org.gnome.Terminal.slice/vte-spawn-3c00b338-5b65-439f-8e97-135e183d135d.scope\n",
    "0::/user.slice/user-1000.slice/user@1000.service/apps.slice/apps-org.gnome.Terminal.slice/vte-spawn-3c00b338-5b65-439f-8e97-135e183d135d.scope\n"
);
const CGROUPV1_SELF_COLONS_CONTENT: &str = concat!(
    "11:memory:/system.slice/containerd.service/kubepods-burstable-podf65e797d_d5f9_4604_9773_94f4bb9946a0.slice:cri-containerd:86ac6260f9f8a9c1276748250f330ae9c2fcefe5ae809364ad1e45f3edf7e08a\n",
    "10:hugetlb:/\n",
    "9:cpuset:/\n",
    "8:pids:/user.slice/user-1000.slice/user@1000.service\n",
    "7:freezer:/\n",
    "6:blkio:/\n",
    "5:net_cls,net_prio:/\n",
    "4:devices:/user.slice\n",
    "3:perf_event:/\n",
    "2:cpu,cpuacct:/\n",
    "1:name=systemd:/user.slice/user-1000.slice/user@1000.service/apps.slice/apps-org.gnome.Terminal.slice/vte-spawn-3c00b338-5b65-439f-8e97-135e183d135d.scope\n",
    "0::/user.slice/user-1000.slice/user@1000.service/apps.slice/apps-org.gnome.Terminal.slice/vte-spawn-3c00b338-5b65-439f-8e97-135e183d135d.scope\n"
);
const CGROUPV1_SELF_NTROOT: &str =
    "11:cpu,cpuacct:/system.slice/garden.service/garden/bad/2f57368b-0eda-4e52-64d8-af5c\n";
const CGROUPV2_SELF_CGROUP_CONTENT: &str = "0::/user.slice/user-1000.slice/session-2.scope";
const CGROUPS_NON_ZERO_HIERARCHY_ONLY_FREEZER: &str = concat!(
    "#subsys_name hierarchy  num_cgroups  enabled\n",
    "cpuset  0  171  1\n",
    "cpu  0  171  1\n",
    "cpuacct  0  171  1\n",
    "blkio  0  171  1\n",
    "memory  0  171  1\n",
    "devices  0  171  1\n",
    "freezer  1  1  1\n",
    "net_cls  0  171  1\n",
    "perf_event  0  171  1\n",
    "net_prio  0  171  1\n",
    "hugetlb  0  171  1\n",
    "pids  0  171  1\n",
    "rdma  0  171  1\n",
    "misc  0  171  1\n"
);
const CGROUPV1_SELF_ONLY_FREEZER_CONTENT: &str = concat!(
    "1:freezer:/\n",
    "0::/user.slice/user-1000.slice/session-2.scope"
);
const MNT_INFO_ONLY_FREEZER_IN_V1: &str = concat!(
    "32 23 0:27 / /sys/fs/cgroup rw,nosuid,nodev,noexec,relatime shared:9 - cgroup2 cgroup2 rw,nsdelegate,memory_recursiveprot\n",
    "911 32 0:47 / /sys/fs/cgroup/freezer rw,relatime shared:476 - cgroup freezer rw,freezer\n"
);

/// `setup()`: the test's files in a fresh directory, read through [`Fs::under`] it.
struct Setup {
    dir: std::path::PathBuf,
    fs: Fs,
}

impl Setup {
    fn new(name: &str) -> Setup {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "TestCgroupSubsystemFactory_{}_{}_{}",
            std::process::id(),
            name,
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let files: [(&str, String); 22] = [
            ("cgroups_zero", CGROUPS_ZERO_HIERARCHY.to_string()),
            ("mountinfo_empty", MNT_INFO_EMPTY.to_string()),
            ("mountinfo_cgroupv2", MNT_INFO_CGROUPS_V2_ONLY.to_string()),
            ("cgroups_non_zero", CGROUPS_NON_ZERO_HIERARCHY.to_string()),
            ("mountinfo_non_zero", MNT_INFO_HYBRID.to_string()),
            (
                "mountinfo_cgroupv1_systemd_only",
                MNT_INFO_CGROUPS_V1_SYSTEMD_ONLY.to_string(),
            ),
            (
                "mountinfo_cgroupv1_double_controllers",
                mnt_info_cgroups_v1_double_controllers(),
            ),
            (
                "mountinfo_cgroupv1_double_controllers2",
                mnt_info_cgroups_v1_double_controllers2(),
            ),
            (
                "cgroups_cgv1_join_controllers",
                CGROUPS_NON_ZERO_JOIN_CONTROLLERS.to_string(),
            ),
            (
                "mntinfo_cgv1_join_controllers",
                MNT_INFO_CGROUPV1_JOIN_CONTROLLERS.to_string(),
            ),
            ("mountinfo_colons", MNT_INFO_COLONS.to_string()),
            ("mountinfo_nt_root", MNT_INFO_NON_TRIVIAL_ROOT.to_string()),
            ("self_cgroup_cgv1", CGROUPV1_SELF_CGROUP_CONTENT.to_string()),
            ("self_colons_cgv1", CGROUPV1_SELF_COLONS_CONTENT.to_string()),
            ("self_nt_root_cgv1", CGROUPV1_SELF_NTROOT.to_string()),
            ("self_cgroup_cgv2", CGROUPV2_SELF_CGROUP_CONTENT.to_string()),
            (
                "self_cgroup_cgv1_join_controllers",
                SELF_CGROUP_NON_ZERO_JOIN_CONTROLLERS.to_string(),
            ),
            (
                "cgroups_cpu_only_controller",
                CGROUPS_NON_ZERO_CPU_CONTROLLER_ONLY.to_string(),
            ),
            (
                "self_cgroup_cpu_only_controller",
                SELF_CGROUP_NON_ZERO_CPU_CONTROLLER_ONLY.to_string(),
            ),
            (
                "self_mountinfo_cpu_only_controller",
                MNT_INFO_CPU_ONLY.to_string(),
            ),
            (
                "cgv2_proc_cgroups_minimal",
                CGROUPS_ZERO_HIERARCHY_MINIMAL.to_string(),
            ),
            (
                "cgroups_cgv2_non_zero_only_freezer",
                CGROUPS_NON_ZERO_HIERARCHY_ONLY_FREEZER.to_string(),
            ),
        ];
        for (file, content) in files {
            std::fs::write(dir.join(file), content).unwrap();
        }
        std::fs::write(
            dir.join("self_cgroup_non_zero_only_freezer"),
            CGROUPV1_SELF_ONLY_FREEZER_CONTENT,
        )
        .unwrap();
        std::fs::write(
            dir.join("self_mountinfo_cgv2_non_zero_only_freezer"),
            MNT_INFO_ONLY_FREEZER_IN_V1,
        )
        .unwrap();
        let fs = Fs::under(&dir);
        Setup { dir, fs }
    }

    /// `determineType(mountInfo, cgroups, selfCgroup)` of the named files.
    fn determine_type(
        &self,
        mount_info: &str,
        cgroups: &str,
        self_cgroup: &str,
    ) -> std::io::Result<Option<CgroupTypeResult>> {
        determine_type(
            &self.fs,
            &format!("/{mount_info}"),
            &format!("/{cgroups}"),
            &format!("/{self_cgroup}"),
        )
    }
}

/// `teardown()`.
impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// Java: TestCgroupSubsystemFactory.testCgroupv1CpuControllerOnly
#[test]
fn test_cgroupv1_cpu_controller_only() {
    let t = Setup::new("cpu_only");
    let res = t
        .determine_type(
            "self_mountinfo_cpu_only_controller",
            "cgroups_cpu_only_controller",
            "self_cgroup_cpu_only_controller",
        )
        .unwrap()
        .expect("Expected non-empty cgroup result");
    assert!(!res.is_cgroup_v2, "Expected cgroup v1");
    assert!(
        res.infos.get("memory").is_none(),
        "Memory controller expected null"
    );
    assert!(
        res.infos.get("cpu").is_some(),
        "Cpu controller expected non-null"
    );
    // cgroup v1 tests only as this isn't possible with unified hierarchy where all
    // controllers have the same mount point. getMemoryAndSwapLimit and friends: unlimited, no
    // NPE; the memory limit is the one Blaze reads.
    let Some(MemorySubsystem::V1(memory)) = create_from_result(&t.fs, res) else {
        panic!("expected a cgroup v1 subsystem");
    };
    assert_eq!(
        v1_get_memory_limit(&t.fs, memory.as_ref()),
        -1,
        "expected unlimited, and no NPE"
    );
}

// Java: TestCgroupSubsystemFactory.testCgroupv1JoinControllerCombo
#[test]
fn test_cgroupv1_join_controller_combo() {
    let t = Setup::new("join");
    let res = t
        .determine_type(
            "mntinfo_cgv1_join_controllers",
            "cgroups_cgv1_join_controllers",
            "self_cgroup_cgv1_join_controllers",
        )
        .unwrap()
        .expect("Expected non-empty cgroup result");
    assert!(
        !res.is_cgroup_v2,
        "Join controller combination expected as cgroups v1"
    );
    assert_eq!(
        res.infos["memory"].cgroup_path.as_deref(),
        Some("/user.slice/user-1000.slice/session-3.scope")
    );
}

// Java: TestCgroupSubsystemFactory.testCgroupv1SystemdOnly
#[test]
fn test_cgroupv1_systemd_only() {
    let t = Setup::new("systemd_only");
    let result = t
        .determine_type(
            "mountinfo_cgroupv1_systemd_only",
            "cgroups_zero",
            "self_cgroup_cgv1",
        )
        .unwrap();
    assert!(
        result.is_none(),
        "zero hierarchy ids with no *relevant* controllers mounted"
    );
}

// Java: TestCgroupSubsystemFactory.testCgroupv1MultipleCpusetMounts
#[test]
fn test_cgroupv1_multiple_cpuset_mounts() {
    let t = Setup::new("cpusets");
    do_multiple_mounts_test(&t, "mountinfo_cgroupv1_double_controllers");
    do_multiple_mounts_test(&t, "mountinfo_cgroupv1_double_controllers2");
}

// Java: TestCgroupSubsystemFactory.doMultipleMountsTest
fn do_multiple_mounts_test(t: &Setup, info: &str) {
    let res = t
        .determine_type(info, "cgroups_non_zero", "self_cgroup_cgv1")
        .unwrap()
        .expect("Expected non-empty cgroup result");
    assert!(
        !res.is_cgroup_v2,
        "Duplicate cpusets should not influence detection heuristic"
    );
    let cpu_set_info = &res.infos["cpuset"];
    assert_eq!(
        cpu_set_info.mount_point.as_deref(),
        Some("/sys/fs/cgroup/cpuset")
    );
    assert_eq!(cpu_set_info.mount_root.as_deref(), Some("/"));
    // Ensure controllers at /sys/fs/cgroup will be used
    for name in ["memory", "cpu", "cpuacct", "blkio", "pids"] {
        let cinfo = &res.infos[name];
        assert!(
            cinfo
                .mount_point
                .as_deref()
                .unwrap()
                .starts_with("/sys/fs/cgroup/")
        );
        assert_eq!(cinfo.mount_root.as_deref(), Some("/"));
    }
}

// Java: TestCgroupSubsystemFactory.testHybridCgroupsV1
#[test]
fn test_hybrid_cgroups_v1() {
    let t = Setup::new("hybrid");
    let res = t
        .determine_type("mountinfo_non_zero", "cgroups_non_zero", "self_cgroup_cgv1")
        .unwrap()
        .expect("Expected non-empty cgroup result");
    assert!(!res.is_cgroup_v2, "hybrid hierarchy expected as cgroups v1");
    let memory_info = &res.infos["memory"];
    assert_eq!(
        memory_info.cgroup_path.as_deref(),
        Some("/user.slice/user-1000.slice/user@1000.service")
    );
    assert_eq!(memory_info.mount_root.as_deref(), Some("/"));
    assert_eq!(
        memory_info.mount_point.as_deref(),
        Some("/sys/fs/cgroup/memory")
    );
}

// Java: TestCgroupSubsystemFactory.testColonsCgroupsV1
#[test]
fn test_colons_cgroups_v1() {
    let t = Setup::new("colons");
    let res = t
        .determine_type("mountinfo_colons", "cgroups_non_zero", "self_colons_cgv1")
        .unwrap()
        .expect("Expected non-empty cgroup result");
    let memory_info = &res.infos["memory"];
    assert_eq!(
        memory_info.cgroup_path.as_deref(),
        Some(
            "/system.slice/containerd.service/kubepods-burstable-podf65e797d_d5f9_4604_9773_94f4bb9946a0.slice:cri-containerd:86ac6260f9f8a9c1276748250f330ae9c2fcefe5ae809364ad1e45f3edf7e08a"
        )
    );
    assert_eq!(memory_info.mount_root, memory_info.cgroup_path);
}

// Java: TestCgroupSubsystemFactory.testMountPrefixCgroupsV1
#[test]
fn test_mount_prefix_cgroups_v1() {
    let t = Setup::new("prefix");
    let res = t
        .determine_type("mountinfo_nt_root", "cgroups_non_zero", "self_nt_root_cgv1")
        .unwrap()
        .expect("Expected non-empty cgroup result");
    let cpu_info = &res.infos["cpu"];
    assert_eq!(
        cpu_info.cgroup_path.as_deref(),
        Some("/system.slice/garden.service/garden/bad/2f57368b-0eda-4e52-64d8-af5c")
    );
    let expected_mount_point = "/sys/fs/cgroup/cpu,cpuacct";
    assert_eq!(cpu_info.mount_point.as_deref(), Some(expected_mount_point));
    let actual_path = v1_set_path(
        &t.fs,
        cpu_info.mount_root.as_deref().unwrap(),
        cpu_info.mount_point.as_deref().unwrap(),
        cpu_info.cgroup_path.as_deref(),
    );
    assert_eq!(
        actual_path.as_deref(),
        Some(expected_mount_point),
        "Should be equal to the mount point path"
    );
}

// Java: TestCgroupSubsystemFactory.testZeroHierarchyCgroupsV1
#[test]
fn test_zero_hierarchy_cgroups_v1() {
    let t = Setup::new("zero_v1");
    let result = t
        .determine_type("mountinfo_empty", "cgroups_zero", "self_cgroup_cgv1")
        .unwrap();
    assert!(
        result.is_none(),
        "zero hierarchy ids with no mounted controllers => empty result"
    );
}

// Java: TestCgroupSubsystemFactory.testNonZeroHierarchyOnlyFreezer
#[test]
fn test_non_zero_hierarchy_only_freezer() {
    let t = Setup::new("freezer");
    let res = t
        .determine_type(
            "self_mountinfo_cgv2_non_zero_only_freezer",
            "cgroups_cgv2_non_zero_only_freezer",
            "self_cgroup_non_zero_only_freezer",
        )
        .unwrap()
        .expect("Expected non-empty cgroup result");
    assert!(
        res.is_cgroup_v2,
        "if all mounted v1 controllers are ignored, we should user cgroups v2"
    );
    let memory_info = &res.infos["memory"];
    assert_eq!(
        memory_info.cgroup_path.as_deref(),
        Some("/user.slice/user-1000.slice/session-2.scope")
    );
    let cpu_info = &res.infos["cpu"];
    assert_eq!(memory_info.cgroup_path, cpu_info.cgroup_path);
    assert_eq!(memory_info.mount_point, cpu_info.mount_point);
    assert_eq!(memory_info.mount_root, cpu_info.mount_root);
    assert_eq!(cpu_info.mount_point.as_deref(), Some("/sys/fs/cgroup"));
}

// Java: TestCgroupSubsystemFactory.testZeroHierarchyCgroupsV2
#[test]
fn test_zero_hierarchy_cgroups_v2() {
    let t = Setup::new("zero_v2");
    let res = t
        .determine_type("mountinfo_cgroupv2", "cgroups_zero", "self_cgroup_cgv2")
        .unwrap()
        .expect("Expected non-empty cgroup result");
    assert!(
        res.is_cgroup_v2,
        "zero hierarchy ids with mounted controllers expected cgroups v2"
    );
    let memory_info = &res.infos["memory"];
    assert_eq!(
        memory_info.cgroup_path.as_deref(),
        Some("/user.slice/user-1000.slice/session-2.scope")
    );
    let cpu_info = &res.infos["cpu"];
    assert_eq!(memory_info.cgroup_path, cpu_info.cgroup_path);
    assert_eq!(memory_info.mount_point, cpu_info.mount_point);
    assert_eq!(memory_info.mount_root, cpu_info.mount_root);
    assert_eq!(cpu_info.mount_point.as_deref(), Some("/sys/fs/cgroup"));
}

/// On some systems the memory controller might not show up in /proc/cgroups which may provoke
/// a NPE on instantiation. See bug 8287073.
// Java: TestCgroupSubsystemFactory.testZeroHierarchyCgroupsV2Minimal
#[test]
fn test_zero_hierarchy_cgroups_v2_minimal() {
    let t = Setup::new("v2_minimal");
    let res = t
        .determine_type(
            "mountinfo_cgroupv2",
            "cgv2_proc_cgroups_minimal",
            "self_cgroup_cgv2",
        )
        .unwrap()
        .expect("Expected non-empty cgroup result");
    assert!(
        res.is_cgroup_v2,
        "zero hierarchy ids with mounted controllers expected cgroups v2"
    );
    assert!(
        res.infos.get("memory").is_none(),
        "Only cpu controller present"
    );
    // Missing memory controller should not cause any NPE.
    let _ = create_from_result(&t.fs, res);
}

// Java: TestCgroupSubsystemFactory.mountInfoFileNotFound
#[test]
fn mount_info_file_not_found() {
    let t = Setup::new("no_mountinfo");
    assert!(
        t.determine_type("not-existing-mountinfo", "cgroups_zero", "self_cgroup_cgv1")
            .is_err()
    );
}

// Java: TestCgroupSubsystemFactory.cgroupsFileNotFound
#[test]
fn cgroups_file_not_found() {
    let t = Setup::new("no_cgroups");
    assert!(
        t.determine_type(
            "mountinfo_cgroupv2",
            "not-existing-cgroups",
            "self_cgroup_cgv2"
        )
        .is_err()
    );
}

// Java: TestCgroupSubsystemFactory.selfCgroupsFileNotFound
#[test]
fn self_cgroups_file_not_found() {
    let t = Setup::new("no_self");
    assert!(
        t.determine_type(
            "mountinfo_cgroupv2",
            "cgroups_zero",
            "not-existing-self-cgroups"
        )
        .is_err()
    );
}

// ---------------------------------------------------------------------------------------------
// Port of `test/hotspot/gtest/runtime/test_cgroupSubsystem_linux.cpp` (JDK 25.0.2).
// Java (JDK): test/hotspot/gtest/runtime/test_cgroupSubsystem_linux.cpp
// ---------------------------------------------------------------------------------------------

/// The gtest's `TestController`: a controller whose `subsystem_path()` is `path`.
fn test_controller(path: Option<&str>) -> Controller {
    Controller {
        v2: false,
        root: None,
        mount_point: String::new(),
        cgroup_path: None,
        path: path.map(str::to_string),
        read_only: false,
    }
}

/// `temp_file("cgroups")` in a fresh directory: (the directory, `/<basename>`).
fn temp_cgroup_file(name: &str) -> (std::path::PathBuf, String) {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "test_cgroupSubsystem_linux_{}_{}_{}",
        std::process::id(),
        name,
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    (dir, "/cgroups".to_string())
}

/// `fill_file(path, content)`: `None` leaves the file empty.
fn fill_file(dir: &std::path::Path, content: Option<&str>) {
    std::fs::write(dir.join("cgroups"), content.unwrap_or("")).unwrap();
}

/// A v1 or v2 controller as the gtest builds it (`new CgroupV1Controller(root, mount, ro)` and
/// `set_subsystem_path`, or `new CgroupV2Controller(mount, cgroup_path, ro)`).
fn v1_controller(root: &str, mount: &str, cgroup_path: &str) -> Controller {
    let mut c = Controller {
        v2: false,
        root: Some(root.to_string()),
        mount_point: mount.to_string(),
        cgroup_path: None,
        path: None,
        read_only: true,
    };
    c.set_subsystem_path(&Fs::host(), cgroup_path);
    c
}

fn v2_controller(mount: &str, cgroup_path: &str) -> Controller {
    let mut c = Controller {
        v2: true,
        root: None,
        mount_point: mount.to_string(),
        cgroup_path: None,
        path: None,
        read_only: true,
    };
    c.set_subsystem_path(&Fs::host(), cgroup_path);
    c
}

const NOT_PORTED_KEY_VALUE: &str = "CgroupController::read_numerical_key_value is not ported: it reads memory.stat for usage \
     figures, which nothing in Blaze asks for";

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_numerical_key_value_failure_cases
#[test]
#[ignore = "not applicable (root, 2026-12-04, jdk-cgroup): CgroupController::read_numerical_key_value is not ported (no caller in Blaze)"]
fn read_numerical_key_value_failure_cases() {
    panic!("{NOT_PORTED_KEY_VALUE}");
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_numerical_key_value_success_cases
#[test]
#[ignore = "not applicable (root, 2026-12-04, jdk-cgroup): CgroupController::read_numerical_key_value is not ported (no caller in Blaze)"]
fn read_numerical_key_value_success_cases() {
    panic!("{NOT_PORTED_KEY_VALUE}");
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_number_null
#[test]
fn read_number_null() {
    let null_path_controller = test_controller(None);
    // null subsystem_path() case
    assert_eq!(
        null_path_controller.read_number(&Fs::host(), "/not-used"),
        None,
        "Null subsystem path should be an error"
    );
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_string_beyond_max_path
#[test]
fn read_string_beyond_max_path() {
    let max = libc::PATH_MAX as usize;
    let larger_than_max: String = (0..max).map(|i| (b'A' + (i % 26) as u8) as char).collect();
    let too_large_path_controller = test_controller(Some(&larger_than_max));
    assert_eq!(
        too_large_path_controller.read_string(&Fs::host(), "/file-not-found"),
        None,
        "Too long path should be an error"
    );
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_number_file_not_exist
#[test]
fn read_number_file_not_exist() {
    let unknown_path_ctrl = test_controller(Some("/do/not/exist"));
    assert_eq!(
        unknown_path_ctrl.read_number(&Fs::host(), "/file-not-found"),
        None,
        "File not found should be an error"
    );
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_numerical_key_value_null
#[test]
#[ignore = "not applicable (root, 2026-12-04, jdk-cgroup): CgroupController::read_numerical_key_value is not ported (no caller in Blaze)"]
fn read_numerical_key_value_null() {
    panic!("{NOT_PORTED_KEY_VALUE}");
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_number_tests
#[test]
fn read_number_tests() {
    let (dir, base_with_slash) = temp_cgroup_file("number");
    let fs = Fs::host();
    let controller = test_controller(Some(dir.to_str().unwrap()));
    fill_file(&dir, Some("8888"));
    assert_eq!(controller.read_number(&fs, &base_with_slash), Some(8888));
    // Some interface files might have negative values, ensure we can read them and manually
    // cast them as needed.
    fill_file(&dir, Some("-1"));
    assert_eq!(
        controller
            .read_number(&fs, &base_with_slash)
            .map(|v| v as i64),
        Some(-1)
    );
    fill_file(&dir, None);
    assert_eq!(
        controller.read_number(&fs, &base_with_slash),
        None,
        "Empty file should have failed"
    );
    // Some interface files have numbers as well as the string 'max', which means unlimited.
    fill_file(&dir, Some("max\n"));
    assert_eq!(
        controller.read_number_handle_max(&fs, &base_with_slash),
        Some(-1),
        "'max' means unlimited (-1)"
    );
    fill_file(&dir, Some("11114\n"));
    assert_eq!(
        controller.read_number_handle_max(&fs, &base_with_slash),
        Some(11114)
    );
    fill_file(&dir, Some("-51114\n"));
    assert_eq!(
        controller.read_number_handle_max(&fs, &base_with_slash),
        Some(-51114)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_string_tests
#[test]
fn read_string_tests() {
    let (dir, base_with_slash) = temp_cgroup_file("string");
    let fs = Fs::host();
    let controller = test_controller(Some(dir.to_str().unwrap()));
    let read = |content: Option<&str>| {
        fill_file(&dir, content);
        controller.read_string(&fs, &base_with_slash)
    };
    assert_eq!(read(Some("foo-bar")).as_deref(), Some("foo-bar"));
    assert_eq!(read(Some("1234")).as_deref(), Some("1234"));
    // values with a space
    assert_eq!(read(Some("abc def")).as_deref(), Some("abc def"));
    assert_eq!(read(Some("  \na")).as_deref(), Some("  "));
    // only the first line are being returned
    assert_eq!(read(Some("test\nabc")).as_deref(), Some("test"));
    assert_eq!(read(None), None, "Empty file should have failed");
    // File contents larger than 1K: we only read in the first 1K - 1 bytes.
    let too_large: String = (0..2 * 1024 - 1)
        .map(|i| (b'A' + (i % 26) as u8) as char)
        .collect();
    let result = read(Some(&too_large)).expect("String parsing should have been successful");
    assert_eq!(
        result.len(),
        1023,
        "Expected only the first 1023 chars to be read in"
    );
    assert_eq!(result, too_large[..1023]);
    let _ = std::fs::remove_dir_all(&dir);
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_number_tuple_test
#[test]
fn read_number_tuple_test() {
    let (dir, base_with_slash) = temp_cgroup_file("tuple");
    let fs = Fs::host();
    let controller = test_controller(Some(dir.to_str().unwrap()));
    fill_file(&dir, Some("max 10000"));
    assert_eq!(
        controller.read_numerical_tuple_value(&fs, &base_with_slash, true),
        Some(-1),
        "max should be unlimited (-1)"
    );
    assert_eq!(
        controller.read_numerical_tuple_value(&fs, &base_with_slash, false),
        Some(10000)
    );
    // non-max strings
    fill_file(&dir, Some("abc 10000"));
    assert_eq!(
        controller.read_numerical_tuple_value(&fs, &base_with_slash, true),
        None,
        "abc should not be parsable"
    );
    fill_file(&dir, None);
    assert_eq!(
        controller.read_numerical_tuple_value(&fs, &base_with_slash, true),
        None,
        "Empty file should be an error"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_numerical_key_beyond_max_path
#[test]
#[ignore = "not applicable (root, 2026-12-04, jdk-cgroup): CgroupController::read_numerical_key_value is not ported (no caller in Blaze)"]
fn read_numerical_key_beyond_max_path() {
    panic!("{NOT_PORTED_KEY_VALUE}");
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.read_numerical_key_file_not_exist
#[test]
#[ignore = "not applicable (root, 2026-12-04, jdk-cgroup): CgroupController::read_numerical_key_value is not ported (no caller in Blaze)"]
fn read_numerical_key_file_not_exist() {
    panic!("{NOT_PORTED_KEY_VALUE}");
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.set_cgroupv1_subsystem_path
#[test]
fn set_cgroupv1_subsystem_path() {
    // (mount_path, root_path, cgroup_path, expected_path)
    let test_cases = [
        (
            "/sys/fs/cgroup/memory",
            "/",
            "/user.slice/user-1000.slice/user@1000.service",
            "/sys/fs/cgroup/memory/user.slice/user-1000.slice/user@1000.service",
        ),
        (
            "/sys/fs/cgroup/mem",
            "/user.slice/user-1000.slice/user@1000.service",
            "/user.slice/user-1000.slice/user@1000.service",
            "/sys/fs/cgroup/mem",
        ),
        (
            "/sys/fs/cgroup/cpu,cpuacct",
            "/system.slice/garden.service/garden/good/2f57368b-0eda-4e52-64d8-af5c",
            "/system.slice/garden.service/garden/bad/2f57368b-0eda-4e52-64d8-af5c",
            "/sys/fs/cgroup/cpu,cpuacct",
        ),
    ];
    for (mount, root, cgroup_path, expected) in test_cases {
        let ctrl = v1_controller(root, mount, cgroup_path);
        assert_eq!(ctrl.path.as_deref(), Some(expected));
    }
}

/// A host whose limits nothing in the test's paths lowers.
fn test_host() -> HostInfo {
    HostInfo {
        active_processor_count: 4,
        physical_memory: 1 << 34,
    }
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.set_cgroupv1_subsystem_path_adjusted
#[test]
fn set_cgroupv1_subsystem_path_adjusted() {
    let fs = Fs::host();
    let mut ccc = v1_controller("/", "/sys/fs/cgroup/cpu", "../../test2");
    assert!(ccc.needs_hierarchy_adjustment());
    adjust_cpu_controller(&fs, &mut ccc, &test_host());
    assert_eq!(ccc.path.as_deref(), Some("/sys/fs/cgroup/cpu"));
    assert!(!ccc.needs_hierarchy_adjustment());

    let mut cmc = v1_controller("/", "/sys/fs/cgroup/memory", "../test1");
    assert!(cmc.needs_hierarchy_adjustment());
    adjust_memory_controller(&fs, &mut cmc, &test_host());
    assert_eq!(cmc.path.as_deref(), Some("/sys/fs/cgroup/memory"));
    assert!(!cmc.needs_hierarchy_adjustment());
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.set_cgroupv2_subsystem_path_adjusted
#[test]
fn set_cgroupv2_subsystem_path_adjusted() {
    let fs = Fs::host();
    let mut ccc = v2_controller("/sys/fs/cgroup", "../../test2");
    assert!(ccc.needs_hierarchy_adjustment());
    adjust_cpu_controller(&fs, &mut ccc, &test_host());
    assert_eq!(ccc.path.as_deref(), Some("/sys/fs/cgroup"));
    assert!(!ccc.needs_hierarchy_adjustment());

    let mut cmc = v2_controller("/sys/fs/cgroup", "../test1");
    assert!(cmc.needs_hierarchy_adjustment());
    adjust_memory_controller(&fs, &mut cmc, &test_host());
    assert_eq!(cmc.path.as_deref(), Some("/sys/fs/cgroup"));
    assert!(!cmc.needs_hierarchy_adjustment());
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.set_cgroupv2_subsystem_path
#[test]
fn set_cgroupv2_subsystem_path() {
    for (mount, cgroup_path, expected) in [
        ("/sys/fs/cgroup", "/", "/sys/fs/cgroup"),
        ("/sys/fs/cgroup", "/foobar", "/sys/fs/cgroup/foobar"),
    ] {
        assert_eq!(
            v2_controller(mount, cgroup_path).path.as_deref(),
            Some(expected)
        );
    }
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.cgroupv2_is_hierarchy_walk_needed
#[test]
fn cgroupv2_is_hierarchy_walk_needed() {
    // The gtest checks the plain, cpu and memory controllers; all three share
    // CgroupV2Controller::needs_hierarchy_adjustment.
    for _ in 0..3 {
        assert!(!v2_controller("/sys/fs/cgroup", "/").needs_hierarchy_adjustment());
        assert!(v2_controller("/sys/fs/cgroup", "/bar").needs_hierarchy_adjustment());
        assert!(v2_controller("/sys/fs/cgroup/b", "/a/b").needs_hierarchy_adjustment());
    }
}

// Java: test_cgroupSubsystem_linux.cpp cgroupTest.cgroupv1_is_hierarchy_walk_needed
#[test]
fn cgroupv1_is_hierarchy_walk_needed() {
    // The plain, cpu and memory controllers share CgroupV1Controller's implementation.
    let fs = Fs::host();
    for _ in 0..3 {
        let mut test = v1_controller("/a/b/c", "/sys/fs/cgroup/memory", "/a/b/c");
        assert!(!test.needs_hierarchy_adjustment());
        test.set_subsystem_path(&fs, "/");
        assert!(test.needs_hierarchy_adjustment());
        let test = v1_controller("/a/b/c", "/", "/");
        assert!(test.needs_hierarchy_adjustment());
    }
}

/// `os::active_processor_count` on a fake cgroup v2 tree: a CPU quota on a parent cgroup
/// lowers the count (the hierarchy walk), and the JVM counts as containerized because the
/// count differs from the host's.
#[test]
fn v2_cpu_quota_of_a_parent_cgroup_limits_the_processor_count() {
    let t = Setup::new("v2_cpu");
    let root = &t.dir;
    let write = |rel: &str, content: &str| {
        let p = root.join(rel.trim_start_matches('/'));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    };
    write(
        "/sys/fs/cgroup/cgroup.controllers",
        "cpuset cpu io memory pids\n",
    );
    write("/proc/self/cgroup", "0::/a/b\n");
    write(
        "/proc/self/mountinfo",
        "28 21 0:25 / /sys/fs/cgroup rw,nosuid,nodev,noexec,relatime shared:4 - cgroup2 cgroup2 rw\n",
    );
    write("/sys/fs/cgroup/a/b/cpu.max", "max 100000\n");
    write("/sys/fs/cgroup/a/cpu.max", "250000 100000\n");
    write("/sys/fs/cgroup/a/b/memory.max", "max\n");
    write("/sys/fs/cgroup/a/memory.max", "max\n");
    let host = HostInfo {
        active_processor_count: 8,
        physical_memory: 1 << 34,
    };
    // The mount point is read under the fake root: Fs::under maps /sys/fs/cgroup there.
    assert_eq!(active_processor_count(&t.fs, true, &host), 3);
}

/// Writes `content` at the absolute path `rel` under the test's root.
fn write_under(root: &std::path::Path, rel: &str, content: &str) {
    let p = root.join(rel.trim_start_matches('/'));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

/// `OperatingSystemImpl.getTotalMemorySize()` on a fake cgroup v1 tree: `memory.limit_in_bytes`
/// is unlimited, so the hierarchical limit of `memory.stat` is the limit
/// (`CgroupV1Subsystem.getMemoryLimit`).
#[test]
fn v1_total_memory_is_the_hierarchical_limit() {
    let t = Setup::new("v1_memory");
    let root = &t.dir;
    write_under(root, "/proc/cgroups", CGROUPS_NON_ZERO_HIERARCHY);
    write_under(root, "/proc/self/mountinfo", MNT_INFO_HYBRID);
    write_under(root, "/proc/self/cgroup", CGROUPV1_SELF_CGROUP_CONTENT);
    let memory = "/sys/fs/cgroup/memory/user.slice/user-1000.slice/user@1000.service";
    write_under(
        root,
        &format!("{memory}/memory.limit_in_bytes"),
        "9223372036854771712\n",
    );
    write_under(root, &format!("{memory}/memory.use_hierarchy"), "1\n");
    write_under(
        root,
        &format!("{memory}/memory.stat"),
        "cache 0\nrss 0\nhierarchical_memory_limit 2147483648\n",
    );
    assert_eq!(get_total_memory_size(&t.fs, 1 << 34), 2147483648);
    // A limit not below the host's memory counts as unlimited.
    assert_eq!(get_total_memory_size(&t.fs, 1 << 30), 1 << 30);
}

/// `OperatingSystemImpl.getTotalMemorySize()` on a fake cgroup v2 tree: `memory.max` of the
/// process's own cgroup (`CgroupV2Subsystem.getMemoryLimit`; no hierarchy walk on the Java
/// side).
#[test]
fn v2_total_memory_is_memory_max_of_the_own_cgroup() {
    let t = Setup::new("v2_memory");
    let root = &t.dir;
    write_under(root, "/proc/cgroups", CGROUPS_ZERO_HIERARCHY);
    write_under(root, "/proc/self/mountinfo", MNT_INFO_CGROUPS_V2_ONLY);
    write_under(root, "/proc/self/cgroup", "0::/a/b\n");
    write_under(root, "/sys/fs/cgroup/a/b/memory.max", "12884901888\n");
    write_under(root, "/sys/fs/cgroup/a/memory.max", "1073741824\n");
    assert_eq!(get_total_memory_size(&t.fs, 1 << 35), 12884901888);
    write_under(root, "/sys/fs/cgroup/a/b/memory.max", "max\n");
    assert_eq!(get_total_memory_size(&t.fs, 1 << 35), 1 << 35);
}
