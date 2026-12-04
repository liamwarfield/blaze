//! What the JDK embedded in Bazel 9.3.2 (JDK 25.0.2) reads from Linux control groups, for
//! `LocalHostResource`: the total memory (`OperatingSystemMXBean.getTotalMemorySize()`, the Java
//! side, `jdk.internal.platform`) and the processor count (`Runtime.availableProcessors()`,
//! HotSpot's `os::active_processor_count`). Both cgroup v1 (legacy and hybrid) and v2 (unified)
//! are read, as the JDK does; the two sides detect the version differently, as in the JDK.
//!
//! The sources are the JDK's at tag `jdk-25.0.2+10` (`~/.cache/blaze/src/jdk-25.0.2-hotspot-cgroup`).
//! Logging (HotSpot's `log_trace(os, container)`, the platform logger) is not reproduced; it is
//! off by default.
// Java (JDK): java.base/linux/classes/jdk/internal/platform, hotspot/os/linux/cgroup*_linux.cpp

use std::collections::BTreeMap;
use std::path::Path;

/// `CgroupSubsystem.LONG_RETVAL_UNLIMITED`.
const LONG_RETVAL_UNLIMITED: i64 = -1;

/// The file systems the readers open: `/proc/...` and `/sys/fs/cgroup/...` from the root (tests
/// give another root).
#[derive(Clone, Debug)]
pub struct Fs {
    root: std::path::PathBuf,
}

impl Fs {
    /// The real `/`.
    pub fn host() -> Fs {
        Fs {
            root: std::path::PathBuf::from("/"),
        }
    }

    /// Files read under `root` (a test's fake `/proc` and `/sys`).
    pub fn under(root: impl Into<std::path::PathBuf>) -> Fs {
        Fs { root: root.into() }
    }

    fn path(&self, absolute: &str) -> std::path::PathBuf {
        self.root.join(absolute.trim_start_matches('/'))
    }

    fn read_to_string(&self, absolute: &str) -> std::io::Result<String> {
        let bytes = std::fs::read(self.path(absolute))?;
        Ok(blaze_util::string_encoding::latin1_decode(&bytes).into_owned())
    }

    fn is_directory(&self, absolute: &str) -> bool {
        self.path(absolute).is_dir()
    }

    fn exists(&self, absolute: &str) -> bool {
        self.path(absolute).exists()
    }
}

// ---------------------------------------------------------------------------------------------
// The Java side: jdk.internal.platform (memory).
// ---------------------------------------------------------------------------------------------

/// `CgroupInfo`: one controller of `/proc/cgroups`, with its mount and path.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupInfo.java CgroupInfo
#[derive(Clone, Debug, Default)]
struct CgroupInfo {
    name: String,
    hierarchy_id: i32,
    enabled: bool,
    mount_point: Option<String>,
    mount_root: Option<String>,
    cgroup_path: Option<String>,
}

impl CgroupInfo {
    /// `fromCgroupsLine`: `None` unless the line has four whitespace-separated tokens.
    // Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupInfo.java CgroupInfo.fromCgroupsLine
    fn from_cgroups_line(line: &str) -> Option<CgroupInfo> {
        // line.split("\\s+"): a leading separator gives an empty first token.
        let tokens = java_split_whitespace(line);
        if tokens.len() != 4 {
            return None;
        }
        Some(CgroupInfo {
            name: tokens[0].to_string(),
            hierarchy_id: java_parse_int(tokens[1]),
            enabled: java_parse_int(tokens[3]) == 1,
            ..CgroupInfo::default()
        })
    }
}

/// `String.split("\\s+")`: trailing empty strings removed, a leading one kept.
fn java_split_whitespace(line: &str) -> Vec<&str> {
    let is_ws = |c: char| matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r');
    let mut tokens: Vec<&str> = line.split(is_ws).collect();
    // Runs of separators: "\\s+" splits once per run, so drop the empty pieces between them,
    // except a leading one.
    let leading_empty = line.starts_with(is_ws);
    tokens.retain(|t| !t.is_empty());
    if leading_empty {
        tokens.insert(0, "");
    }
    tokens
}

/// `Integer.parseInt(s)`; a malformed number is Java's `NumberFormatException`, which no caller
/// catches.
fn java_parse_int(s: &str) -> i32 {
    s.parse::<i32>()
        .unwrap_or_else(|_| panic!("java.lang.NumberFormatException: For input string: \"{s}\""))
}

/// `CgroupSubsystemFactory.CgroupTypeResult`.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.CgroupTypeResult
#[derive(Debug)]
struct CgroupTypeResult {
    is_cgroup_v2: bool,
    any_controllers_enabled: bool,
    any_cgroup_v2_controllers: bool,
    any_cgroup_v1_controllers: bool,
    infos: BTreeMap<String, CgroupInfo>,
}

const CPU_CTRL: &str = "cpu";
const CPUACCT_CTRL: &str = "cpuacct";
const CPUSET_CTRL: &str = "cpuset";
const BLKIO_CTRL: &str = "blkio";
const MEMORY_CTRL: &str = "memory";
const PIDS_CTRL: &str = "pids";

/// `CgroupSubsystemFactory.determineType(mountInfo, cgroups, selfCgroup)`: `Err` for Java's
/// `IOException` (a file that cannot be read), `Ok(None)` when no cgroup is mounted.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.determineType
fn determine_type(
    fs: &Fs,
    mount_info: &str,
    cgroups: &str,
    self_cgroup: &str,
) -> std::io::Result<Option<CgroupTypeResult>> {
    let mut infos: BTreeMap<String, CgroupInfo> = BTreeMap::new();
    for line in java_read_all_lines(&fs.read_to_string(cgroups)?) {
        if line.starts_with('#') {
            continue;
        }
        let info = CgroupInfo::from_cgroups_line(line).unwrap_or_else(|| {
            panic!(
                "java.lang.NullPointerException: CgroupInfo.fromCgroupsLine(\"{line}\") in \
                 CgroupSubsystemFactory.determineType"
            )
        });
        match info.name.as_str() {
            CPU_CTRL | CPUACCT_CTRL | CPUSET_CTRL | MEMORY_CTRL | BLKIO_CTRL | PIDS_CTRL => {
                infos.insert(info.name.clone(), info);
            }
            _ => {}
        }
    }

    let mut is_cgroups_v2 = true;
    let mut any_controllers_enabled = false;
    let mut any_cgroups_v2_controller = false;
    let mut any_cgroups_v1_controller = false;
    for info in infos.values() {
        any_cgroups_v1_controller = any_cgroups_v1_controller || info.hierarchy_id != 0;
        any_cgroups_v2_controller = any_cgroups_v2_controller || info.hierarchy_id == 0;
        is_cgroups_v2 = is_cgroups_v2 && info.hierarchy_id == 0;
        any_controllers_enabled = any_controllers_enabled || info.enabled;
    }

    let mut any_cgroup_mounted = false;
    for line in java_read_all_lines(&fs.read_to_string(mount_info)?) {
        let found = amend_cgroup_infos(line, &mut infos, is_cgroups_v2);
        any_cgroup_mounted = any_cgroup_mounted || found;
    }
    if !any_cgroup_mounted {
        return Ok(None);
    }

    for line in java_read_all_lines(&fs.read_to_string(self_cgroup)?) {
        // line.split(":", 3)
        let tokens: Vec<&str> = line.splitn(3, ':').collect();
        if is_cgroups_v2 {
            set_cgroup_v2_path(&mut infos, &tokens);
        } else {
            set_cgroup_v1_path(&mut infos, &tokens);
        }
    }
    Ok(Some(CgroupTypeResult {
        is_cgroup_v2: is_cgroups_v2,
        any_controllers_enabled,
        any_cgroup_v2_controllers: any_cgroups_v2_controller,
        any_cgroup_v1_controllers: any_cgroups_v1_controller,
        infos,
    }))
}

/// `Files.readAllLines`: lines end at `\n`, `\r` or `\r\n`; a last line without a terminator
/// counts when not empty.
fn java_read_all_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        match rest.find(['\n', '\r']) {
            Some(i) => {
                lines.push(&rest[..i]);
                let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                rest = &rest[i + skip..];
            }
            None => {
                lines.push(rest);
                rest = "";
            }
        }
    }
    lines
}

/// `setCgroupV2Path`: the path of `0::<path>` for every controller.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.setCgroupV2Path
fn set_cgroup_v2_path(infos: &mut BTreeMap<String, CgroupInfo>, tokens: &[&str]) {
    let name = tokens.get(1).copied().unwrap_or_else(|| {
        panic!("java.lang.ArrayIndexOutOfBoundsException: Index 1 out of bounds for length 1")
    });
    if !name.is_empty() {
        return;
    }
    let _hierarchy_id = java_parse_int(tokens[0]);
    let cgroup_path = tokens[2];
    for info in infos.values_mut() {
        info.cgroup_path = Some(cgroup_path.to_string());
    }
}

/// `setCgroupV1Path`: the path of each controller named in `<id>:<controllers>:<path>`.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.setCgroupV1Path
fn set_cgroup_v1_path(infos: &mut BTreeMap<String, CgroupInfo>, tokens: &[&str]) {
    let (Some(controller_name), Some(cgroup_path)) = (tokens.get(1), tokens.get(2)) else {
        // tokens[1] or tokens[2] of a shorter array: Java's ArrayIndexOutOfBoundsException.
        panic!(
            "java.lang.ArrayIndexOutOfBoundsException: Index {} out of bounds for length {}",
            tokens.len(),
            tokens.len()
        );
    };
    for c_name in controller_name.split(',') {
        match c_name {
            MEMORY_CTRL | CPUSET_CTRL | CPUACCT_CTRL | CPU_CTRL | BLKIO_CTRL | PIDS_CTRL => {
                let info = infos.get_mut(c_name).unwrap_or_else(|| {
                    panic!("java.lang.NullPointerException: no /proc/cgroups line for {c_name}")
                });
                info.cgroup_path = Some(cgroup_path.to_string());
            }
            _ => {}
        }
    }
}

/// `MOUNTINFO_PATTERN` matched (`Matcher.matches()`) against a trimmed `/proc/self/mountinfo`
/// line: (root, mount point, file system type), or `None` when it does not match.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.MOUNTINFO_PATTERN
fn match_mountinfo(line: &str) -> Option<(&str, &str, &str)> {
    static PATTERN: std::sync::LazyLock<blaze_util::java_regex::Pattern> =
        std::sync::LazyLock::new(|| {
            blaze_util::java_regex::Pattern::compile(
                concat!(
                    "^[^\\s]+\\s+[^\\s]+\\s+[^\\s]+\\s+", // (1), (2), (3)
                    "([^\\s]+)\\s+([^\\s]+)\\s+", // (4), (5) - group 1, 2: root, mount point
                    "[^-]+-\\s+",                 // (6), (7), (8)
                    "([^\\s]+)\\s+",              // (9) - group 3: filesystem type
                    ".*$"                         // (10), (11)
                ),
                0,
            )
            .expect("a valid pattern")
        });
    // lineMatcher.matches()
    if !PATTERN.matches(line) {
        return None;
    }
    let groups = PATTERN.find_groups(line)?;
    let group = |g: usize| groups.get(g).copied().flatten().map(|(a, b)| &line[a..b]);
    Some((group(1)?, group(2)?, group(3)?))
}

/// `amendCgroupInfos`: whether the line mounts a relevant v1 controller or a cgroup2 file
/// system.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.amendCgroupInfos
fn amend_cgroup_infos(
    mnt_info_line: &str,
    infos: &mut BTreeMap<String, CgroupInfo>,
    is_cgroups_v2: bool,
) -> bool {
    let mut cgroupv1_controller_found = false;
    let mut cgroupv2_controller_found = false;
    // String.trim(): chars <= ' '.
    let trimmed = mnt_info_line.trim_matches(|c: char| c <= ' ');
    if let Some((mount_root, mount_path, fs_type)) = match_mountinfo(trimmed) {
        if fs_type == "cgroup" {
            // Path.of(mountPath).getFileName().toString()
            let file_name = Path::new(mount_path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            for controller_name in file_name.split(',') {
                match controller_name {
                    MEMORY_CTRL | CPU_CTRL | CPUACCT_CTRL | CPUSET_CTRL | PIDS_CTRL
                    | BLKIO_CTRL => {
                        let info = infos.get_mut(controller_name).unwrap_or_else(|| {
                            panic!(
                                "java.lang.NullPointerException: no /proc/cgroups line for \
                                 {controller_name}"
                            )
                        });
                        set_mount_points(info, mount_path, mount_root);
                        cgroupv1_controller_found = true;
                    }
                    _ => {}
                }
            }
        } else if fs_type == "cgroup2" {
            if is_cgroups_v2 {
                // will be false for hybrid
                for info in infos.values_mut() {
                    set_mount_points(info, mount_path, mount_root);
                }
            }
            cgroupv2_controller_found = true;
        }
    }
    cgroupv1_controller_found || cgroupv2_controller_found
}

// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.setMountPoints
fn set_mount_points(info: &mut CgroupInfo, mount_path: &str, mount_root: &str) {
    if let Some(mount_point) = &info.mount_point {
        if !mount_point.starts_with("/sys/fs/cgroup") {
            info.mount_point = Some(mount_path.to_string());
            info.mount_root = Some(mount_root.to_string());
        }
    } else {
        info.mount_point = Some(mount_path.to_string());
        info.mount_root = Some(mount_root.to_string());
    }
}

/// The memory side of `CgroupMetrics`: the subsystem `create` chose.
#[derive(Debug)]
enum MemorySubsystem {
    /// `CgroupV1Subsystem` with its memory controller (`None` when the infos had none mounted).
    V1(Option<V1MemoryController>),
    /// `CgroupV2Subsystem`: the unified controller's path.
    V2 { path: String },
}

/// `CgroupV1MemorySubSystemController`.
#[derive(Debug)]
struct V1MemoryController {
    /// `path()` (`None` when `setPath` had no root or cgroup path).
    path: Option<String>,
    hierarchical: bool,
}

/// `CgroupSubsystemFactory.create()` (via `CgroupMetrics.getInstance()`): `None` when the JDK
/// has no container metrics (no cgroup mounted, no controller enabled, mixed v1 and v2 or no v1
/// controller mounted), and Java's metrics are then null.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.create
fn create_metrics(fs: &Fs) -> Option<MemorySubsystem> {
    // UseContainerSupport is on (Bazel's JVM does not turn it off).
    let result = match determine_type(
        fs,
        "/proc/self/mountinfo",
        "/proc/cgroups",
        "/proc/self/cgroup",
    ) {
        Ok(Some(result)) => result,
        // IOException | UncheckedIOException: null; an empty result: null.
        Ok(None) | Err(_) => return None,
    };
    create_from_result(fs, result)
}

/// `CgroupSubsystemFactory.create(Optional<CgroupTypeResult>)` of a present result.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemFactory.java CgroupSubsystemFactory.create
fn create_from_result(fs: &Fs, result: CgroupTypeResult) -> Option<MemorySubsystem> {
    if !result.any_controllers_enabled {
        return None;
    }
    if result.any_cgroup_v1_controllers && result.any_cgroup_v2_controllers {
        // "Mixed cgroupv1 and cgroupv2 not supported. Metrics disabled." (DEBUG log)
        return None;
    }
    let infos = result.infos;
    if result.is_cgroup_v2 {
        // infos.values().iterator().next(): Java's HashMap order; every info has the same mount
        // point and cgroup path under v2.
        let any_controller = infos.values().next().unwrap_or_else(|| {
            panic!("java.util.NoSuchElementException: no controller in /proc/cgroups")
        });
        // CgroupV2SubsystemController: Paths.get(mountPath, cgroupPath).toString()
        let (Some(mount), Some(cgroup)) =
            (&any_controller.mount_point, &any_controller.cgroup_path)
        else {
            panic!("java.lang.NullPointerException: CgroupV2SubsystemController without a path");
        };
        return Some(MemorySubsystem::V2 {
            path: java_paths_get(mount, cgroup),
        });
    }
    // CgroupV1Subsystem.getInstance(infos): null when no controller is mounted.
    let mut any_active_controllers = false;
    let mut memory = None;
    for info in infos.values() {
        if info.mount_root.is_some() && info.mount_point.is_some() {
            any_active_controllers = true;
            if info.name == MEMORY_CTRL {
                let path = v1_set_path(
                    fs,
                    info.mount_root.as_deref().unwrap(),
                    info.mount_point.as_deref().unwrap(),
                    info.cgroup_path.as_deref(),
                );
                // getHierarchical: memory.use_hierarchy > 0
                let hierarchical =
                    get_long_value(fs, path.as_deref(), "memory.use_hierarchy", v1_convert) > 0;
                memory = Some(V1MemoryController { path, hierarchical });
            }
        }
    }
    if !any_active_controllers {
        return None;
    }
    Some(MemorySubsystem::V1(memory))
}

/// `Paths.get(first, more).toString()`: joined with `/`, repeated and trailing slashes removed.
fn java_paths_get(first: &str, more: &str) -> String {
    let joined = if more.is_empty() {
        first.to_string()
    } else {
        format!("{first}/{more}")
    };
    java_normalize_unix_path(&joined)
}

/// `UnixPath.normalizeAndCheck`: repeated slashes collapsed, a trailing slash removed.
fn java_normalize_unix_path(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut previous = '\0';
    for c in input.chars() {
        if !(c == '/' && previous == '/') {
            out.push(c);
        }
        previous = c;
    }
    if out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

/// `CgroupV1SubsystemController.setPath(cgroupPath)`: the controller's directory, or `None`
/// when the root or the cgroup path is null.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/cgroupv1/CgroupV1SubsystemController.java CgroupV1SubsystemController.setPath
fn v1_set_path(
    fs: &Fs,
    root: &str,
    mount_point: &str,
    cgroup_path: Option<&str>,
) -> Option<String> {
    let cgroup_path = cgroup_path?;
    let mut path = mount_point.to_string();
    if root == "/" {
        if cgroup_path != "/" {
            path.push_str(cgroup_path);
        }
    } else if cgroup_path != root && !cgroup_path.is_empty() && cgroup_path != "/" {
        // Path.of(cgroupPath) and its names; each try drops the first name.
        let mut names: Vec<String> = java_normalize_unix_path(cgroup_path)
            .split('/')
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .collect();
        let absolute = cgroup_path.starts_with('/');
        let name_count = names.len();
        let mut cgp_absolute = absolute;
        for _ in 0..name_count {
            // Path.of(mountPoint, cgp.toString())
            let cgp = if cgp_absolute {
                format!("/{}", names.join("/"))
            } else {
                names.join("/")
            };
            let dir = java_paths_get(mount_point, &cgp);
            if fs.is_directory(&dir) {
                path = dir;
                break;
            }
            // cgp = (currentNameCount > 1) ? cgp.subpath(1, currentNameCount) : Path.of("")
            if names.len() > 1 {
                names.remove(0);
                cgp_absolute = false;
            } else {
                names.clear();
                cgp_absolute = false;
            }
        }
    }
    Some(path)
}

/// `CgroupSubsystemController.getStringValue(controller, param)`: the first line of the file,
/// `None` on an error or for an empty file.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemController.java CgroupSubsystemController.getStringValue
fn get_string_value(fs: &Fs, controller_path: Option<&str>, param: &str) -> Option<String> {
    let path = java_paths_get(controller_path?, param);
    let text = fs.read_to_string(&path).ok()?;
    java_read_all_lines(&text).first().map(|l| l.to_string())
}

/// `CgroupSubsystemController.getLongValue(controller, param, conversion, LONG_RETVAL_UNLIMITED)`.
fn get_long_value(
    fs: &Fs,
    controller_path: Option<&str>,
    param: &str,
    conversion: fn(&str) -> i64,
) -> i64 {
    match get_string_value(fs, controller_path, param) {
        Some(s) => conversion(&s),
        None => LONG_RETVAL_UNLIMITED,
    }
}

/// `CgroupSubsystemController.convertStringToLong(strval, overflowRetval, defaultRetval)`.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemController.java CgroupSubsystemController.convertStringToLong
fn convert_string_to_long(strval: &str, overflow_retval: i64, default_retval: i64) -> i64 {
    match java_parse_long(strval) {
        Some(v) => v,
        None => {
            // new BigInteger(strval): a malformed number throws NumberFormatException.
            let digits = strval.strip_prefix(['-', '+']).unwrap_or(strval);
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                panic!("java.lang.NumberFormatException: For input string: \"{strval}\"");
            }
            if !strval.starts_with('-') {
                overflow_retval
            } else {
                default_retval
            }
        }
    }
}

/// `Long.parseLong(s)`: `None` for a malformed or out-of-range number.
fn java_parse_long(s: &str) -> Option<i64> {
    if s.starts_with('+') && s.len() > 1 && s.as_bytes()[1] == b'-' {
        return None;
    }
    s.parse::<i64>().ok()
}

/// `CgroupV1SubsystemController.UNLIMITED_MIN`.
const UNLIMITED_MIN: i64 = 0x7FFF_FFFF_FF00_0000;

/// `CgroupV1SubsystemController.convertStringToLong`: overflow is `Long.MAX_VALUE`.
fn v1_convert(strval: &str) -> i64 {
    convert_string_to_long(strval, i64::MAX, LONG_RETVAL_UNLIMITED)
}

/// `CgroupV1Subsystem.getMemoryLimit()`.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/cgroupv1/CgroupV1Subsystem.java CgroupV1Subsystem.getMemoryLimit
fn v1_get_memory_limit(fs: &Fs, memory: Option<&V1MemoryController>) -> i64 {
    let path = memory.and_then(|m| m.path.as_deref());
    let mut retval = get_long_value(fs, path, "memory.limit_in_bytes", v1_convert);
    if retval > UNLIMITED_MIN {
        // NullPointerException in Java when the memory controller is null; isHierarchical()
        // is read on it.
        let memory = memory.unwrap_or_else(|| {
            panic!("java.lang.NullPointerException: CgroupV1Subsystem.memory is null")
        });
        if memory.hierarchical {
            // memory.limit_in_bytes returned unlimited, attempt hierarchical memory limit
            retval =
                get_long_value_matching_line(fs, path, "memory.stat", "hierarchical_memory_limit");
        }
    }
    // longValOrUnlimited
    if retval > UNLIMITED_MIN {
        LONG_RETVAL_UNLIMITED
    } else {
        retval
    }
}

/// `CgroupV1SubsystemController.getLongValueMatchingLine(controller, param, match)`: the first
/// line starting with `match`, converted by `convertHierachicalLimitLine`.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystemController.java CgroupSubsystemController.getLongValueMatchingLine
fn get_long_value_matching_line(fs: &Fs, path: Option<&str>, param: &str, matched: &str) -> i64 {
    let Some(path) = path else {
        return LONG_RETVAL_UNLIMITED;
    };
    let Ok(text) = fs.read_to_string(&java_paths_get(path, param)) else {
        return LONG_RETVAL_UNLIMITED;
    };
    for line in java_read_all_lines(&text) {
        if line.starts_with(matched) {
            // convertHierachicalLimitLine: line.split("\\s")
            let mut tokens: Vec<&str> = line
                .split(|c: char| matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r'))
                .collect();
            while tokens.last() == Some(&"") {
                tokens.pop();
            }
            if tokens.len() == 2 {
                return v1_convert(tokens[1]);
            }
            return UNLIMITED_MIN + 1; // unlimited
        }
    }
    LONG_RETVAL_UNLIMITED
}

/// `CgroupSubsystem.limitFromString(strVal)`.
// Java (JDK): java.base/linux/classes/jdk/internal/platform/CgroupSubsystem.java CgroupSubsystem.limitFromString
fn limit_from_string(str_val: Option<&str>) -> i64 {
    match str_val {
        None | Some("max") => LONG_RETVAL_UNLIMITED,
        Some(s) => java_parse_long(s).unwrap_or_else(|| {
            panic!("java.lang.NumberFormatException: For input string: \"{s}\"")
        }),
    }
}

/// `OperatingSystemImpl.getTotalMemorySize()`: the container memory limit
/// (`CgroupMetrics.getMemoryLimit()`, unlimited when not below the host's memory), else the
/// host's memory (`sysconf(_SC_PHYS_PAGES) * sysconf(_SC_PAGESIZE)`).
// Java (JDK): jdk.management/unix/classes/com/sun/management/internal/OperatingSystemImpl.java OperatingSystemImpl.getTotalMemorySize
pub fn get_total_memory_size(fs: &Fs, host_total: i64) -> i64 {
    if let Some(subsystem) = create_metrics(fs) {
        // CgroupMetrics.getMemoryLimit
        let subs_mem = match &subsystem {
            MemorySubsystem::V1(memory) => v1_get_memory_limit(fs, memory.as_ref()),
            MemorySubsystem::V2 { path } => {
                limit_from_string(get_string_value(fs, Some(path), "memory.max").as_deref())
            }
        };
        // Catch the cgroup memory limit exceeding host physical memory. Treat this as unlimited.
        let limit = if subs_mem >= host_total {
            LONG_RETVAL_UNLIMITED
        } else {
            subs_mem
        };
        if limit >= 0 {
            return limit;
        }
    }
    host_total
}

// ---------------------------------------------------------------------------------------------
// The HotSpot side: os::active_processor_count (processors).
// ---------------------------------------------------------------------------------------------

/// `OSCONTAINER_ERROR`.
const OSCONTAINER_ERROR: i64 = -2;

const CPUSET_IDX: usize = 0;
const CPU_IDX: usize = 1;
const CPUACCT_IDX: usize = 2;
const MEMORY_IDX: usize = 3;
const PIDS_IDX: usize = 4;
/// `CG_INFO_LENGTH`.
const CG_INFO_LENGTH: usize = 5;

/// HotSpot's `CgroupInfo`.
#[derive(Clone, Debug, Default)]
struct HsCgroupInfo {
    name: Option<String>,
    hierarchy_id: i32,
    enabled: bool,
    data_complete: bool,
    cgroup_path: Option<String>,
    root_mount_path: Option<String>,
    mount_path: Option<String>,
    read_only: bool,
}

/// A HotSpot cgroup controller (`CgroupV1Controller` or `CgroupV2Controller`): what
/// `read_number` and friends read from.
#[derive(Clone, Debug)]
struct Controller {
    v2: bool,
    /// v1: `_root`.
    root: Option<String>,
    mount_point: String,
    cgroup_path: Option<String>,
    /// `subsystem_path()`.
    path: Option<String>,
    read_only: bool,
}

impl Controller {
    /// `CgroupV1Controller::set_subsystem_path` / `CgroupV2Controller::set_subsystem_path`.
    // Java (JDK): hotspot/os/linux/cgroupV1Subsystem_linux.cpp CgroupV1Controller::set_subsystem_path
    // Java (JDK): hotspot/os/linux/cgroupV2Subsystem_linux.cpp CgroupV2Controller::set_subsystem_path
    fn set_subsystem_path(&mut self, fs: &Fs, cgroup_path: &str) {
        self.cgroup_path = Some(cgroup_path.to_string());
        if self.v2 {
            // construct_path
            let mut path = self.mount_point.clone();
            if cgroup_path != "/" {
                path.push_str(cgroup_path);
            }
            self.path = Some(path);
            return;
        }
        self.path = None;
        let Some(root) = &self.root else {
            return;
        };
        let mut ss = self.mount_point.clone();
        if root == "/" {
            if cgroup_path != "/" {
                ss.push_str(cgroup_path);
            }
        } else if root != cgroup_path && !cgroup_path.is_empty() && cgroup_path != "/" {
            // Look for the longest suffix of cgroup_path that exists under the mount point.
            let mut suffix: Option<usize> = Some(0);
            while let Some(at) = suffix {
                let candidate = &cgroup_path[at..];
                if fs.exists(&format!("{}{}", self.mount_point, candidate)) {
                    ss.push_str(candidate);
                    break;
                }
                // strchr(suffix + 1, '/')
                suffix = cgroup_path[at + 1..].find('/').map(|i| at + 1 + i);
            }
        }
        self.path = Some(ss);
    }

    /// `needs_hierarchy_adjustment`.
    fn needs_hierarchy_adjustment(&self) -> bool {
        let cgroup_path = self.cgroup_path.as_deref().expect("sanity");
        if self.v2 {
            cgroup_path != "/"
        } else {
            self.root.as_deref() != Some(cgroup_path)
        }
    }

    /// `CgroupController::read_string`: the first line (at most 1023 bytes), without its
    /// newline.
    // Java (JDK): hotspot/os/linux/cgroupSubsystem_linux.cpp CgroupController::read_string
    fn read_string(&self, fs: &Fs, filename: &str) -> Option<String> {
        let path = format!("{}{}", self.path.as_deref()?, filename);
        if path.len() > libc::PATH_MAX as usize {
            return None;
        }
        let text = fs.read_to_string(&path).ok()?;
        if text.is_empty() {
            return None;
        }
        // fgets(buf, 1024, fp): up to and including the first newline, at most 1023 bytes.
        let mut line: String = text.chars().take(1023).collect();
        if let Some(i) = line.find('\n') {
            line.truncate(i + 1);
        }
        if line.ends_with('\n') {
            line.pop();
        }
        Some(line)
    }

    /// `read_number`: `sscanf(buf, JULONG_FORMAT)`.
    fn read_number(&self, fs: &Fs, filename: &str) -> Option<u64> {
        scan_julong(&self.read_string(fs, filename)?)
    }

    /// `read_number_handle_max`: `max` is -1.
    fn read_number_handle_max(&self, fs: &Fs, filename: &str) -> Option<i64> {
        let val = limit_from_str(Some(&self.read_string(fs, filename)?));
        (val != OSCONTAINER_ERROR).then_some(val)
    }

    /// `read_numerical_tuple_value(filename, use_first)`.
    fn read_numerical_tuple_value(&self, fs: &Fs, filename: &str, use_first: bool) -> Option<i64> {
        let buf = self.read_string(fs, filename)?;
        // sscanf "%1023s %*s" / "%*s %1023s": whitespace-separated tokens.
        let mut tokens = buf.split_ascii_whitespace();
        let token = if use_first {
            tokens.next()?
        } else {
            tokens.next()?;
            tokens.next()?
        };
        let val = limit_from_str(Some(token));
        (val != OSCONTAINER_ERROR).then_some(val)
    }
}

/// `sscanf(s, JULONG_FORMAT)` (`%lu`): leading white space, an optional sign, decimal digits;
/// a negative number wraps (`strtoul`).
fn scan_julong(s: &str) -> Option<u64> {
    let s = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let end = digits
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    // strtoul saturates at ULONG_MAX on overflow.
    let value = digits[..end].parse::<u64>().unwrap_or(u64::MAX);
    Some(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

/// `CgroupController::limit_from_str`.
// Java (JDK): hotspot/os/linux/cgroupSubsystem_linux.cpp CgroupController::limit_from_str
fn limit_from_str(limit_str: Option<&str>) -> i64 {
    let Some(limit_str) = limit_str else {
        return OSCONTAINER_ERROR;
    };
    if limit_str == "max" {
        return -1;
    }
    match scan_julong(limit_str) {
        Some(limit) => limit as i64,
        None => OSCONTAINER_ERROR,
    }
}

/// HotSpot's `CgroupSubsystem` (v1 or v2) as `CgroupSubsystemFactory::create` builds it, after
/// `CgroupUtil::adjust_controller` of the memory and cpu controllers.
#[derive(Debug)]
struct HsSubsystem {
    v2: bool,
    memory: Option<Controller>,
    cpu: Option<Controller>,
    cpuacct: Option<Controller>,
    cpuset: Option<Controller>,
    /// v2: `_unified`.
    unified: Option<Controller>,
}

/// `CGROUP2_SUPER_MAGIC`.
const CGROUP2_SUPER_MAGIC: i64 = 0x6367_7270;

/// `CgroupSubsystemFactory::create()`: `None` when the cgroup files are missing or a required
/// controller is not enabled or mounted.
// Java (JDK): hotspot/os/linux/cgroupSubsystem_linux.cpp CgroupSubsystemFactory::create
fn hs_create(fs: &Fs, cgroups_v2_enabled: bool, host: &HostInfo) -> Option<HsSubsystem> {
    let controllers_file = if cgroups_v2_enabled {
        "/sys/fs/cgroup/cgroup.controllers"
    } else {
        "/proc/cgroups"
    };
    let cg_infos = hs_determine_type(fs, cgroups_v2_enabled, controllers_file)?;
    let controller = |i: usize, v2: bool| -> Controller {
        let info = &cg_infos[i];
        let mut c = Controller {
            v2,
            root: info.root_mount_path.clone(),
            mount_point: info.mount_path.clone().unwrap_or_default(),
            cgroup_path: None,
            path: None,
            read_only: info.read_only,
        };
        let cgroup_path = info.cgroup_path.clone().unwrap_or_default();
        c.set_subsystem_path(fs, &cgroup_path);
        c
    };
    if cgroups_v2_enabled {
        let mut memory = controller(MEMORY_IDX, true);
        let mut cpu = controller(CPU_IDX, true);
        let unified = memory.clone();
        adjust_memory_controller(fs, &mut memory, host);
        adjust_cpu_controller(fs, &mut cpu, host);
        return Some(HsSubsystem {
            v2: true,
            memory: Some(memory),
            cpu: Some(cpu),
            cpuacct: None,
            cpuset: None,
            unified: Some(unified),
        });
    }
    let mut subsystem = HsSubsystem {
        v2: false,
        memory: None,
        cpu: None,
        cpuacct: None,
        cpuset: None,
        unified: None,
    };
    for (i, info) in cg_infos.iter().enumerate() {
        // pids controller might have incomplete data
        if !info.data_complete {
            continue;
        }
        match i {
            MEMORY_IDX => subsystem.memory = Some(controller(i, false)),
            CPUSET_IDX => subsystem.cpuset = Some(controller(i, false)),
            CPU_IDX => subsystem.cpu = Some(controller(i, false)),
            CPUACCT_IDX => subsystem.cpuacct = Some(controller(i, false)),
            _ => {}
        }
    }
    // CgroupV1Subsystem's constructor
    if let Some(memory) = subsystem.memory.as_mut() {
        adjust_memory_controller(fs, memory, host);
    }
    if let Some(cpu) = subsystem.cpu.as_mut() {
        adjust_cpu_controller(fs, cpu, host);
    }
    Some(subsystem)
}

/// `CgroupSubsystemFactory::determine_type`: the infos, or `None` (an invalid or missing cgroup
/// setup).
// Java (JDK): hotspot/os/linux/cgroupSubsystem_linux.cpp CgroupSubsystemFactory::determine_type
fn hs_determine_type(
    fs: &Fs,
    cgroups_v2_enabled: bool,
    controllers_file: &str,
) -> Option<Vec<HsCgroupInfo>> {
    let mut cg_infos = vec![HsCgroupInfo::default(); CG_INFO_LENGTH];
    let controllers = fs.read_to_string(controllers_file).ok()?;
    let mut all_required_controllers_enabled = true;
    if cgroups_v2_enabled {
        // fgets of the first line
        let first = controllers.split_inclusive('\n').next()?;
        for controller in first.split([' ', '\n', '\t', '\r', '\u{0C}', '\u{0B}']) {
            let i = match controller {
                "cpuset" => CPUSET_IDX,
                "cpu" => CPU_IDX,
                "memory" => MEMORY_IDX,
                "pids" => PIDS_IDX,
                _ => continue,
            };
            cg_infos[i].name = Some(controller.to_string());
            cg_infos[i].enabled = true;
        }
        for (i, info) in cg_infos.iter().enumerate() {
            if i == CPUACCT_IDX {
                continue;
            }
            if i == CPU_IDX || i == MEMORY_IDX {
                all_required_controllers_enabled = all_required_controllers_enabled && info.enabled;
            }
        }
    } else {
        for p in controllers.lines() {
            // sscanf(p, "%s %d %*d %d", name, &hierarchy_id, &enabled) == 3
            let mut fields = p.split_ascii_whitespace();
            let (Some(name), Some(hierarchy_id), Some(_), Some(enabled)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let (Some(hierarchy_id), Some(enabled)) = (scan_int(hierarchy_id), scan_int(enabled))
            else {
                continue;
            };
            let i = match name {
                "memory" => MEMORY_IDX,
                "cpuset" => CPUSET_IDX,
                "cpu" => CPU_IDX,
                "cpuacct" => CPUACCT_IDX,
                "pids" => PIDS_IDX,
                _ => continue,
            };
            cg_infos[i].name = Some(name.to_string());
            cg_infos[i].hierarchy_id = hierarchy_id;
            cg_infos[i].enabled = enabled == 1;
        }
        for (i, info) in cg_infos.iter().enumerate() {
            if i != PIDS_IDX {
                all_required_controllers_enabled = all_required_controllers_enabled && info.enabled;
            }
        }
    }
    if !all_required_controllers_enabled {
        return None;
    }

    let cgroup = fs.read_to_string("/proc/self/cgroup").ok()?;
    for line in cgroup.lines() {
        let mut parts = line.splitn(3, ':');
        let hierarchy_id = atoi(parts.next().unwrap_or(""));
        let Some(controllers) = parts.next() else {
            continue;
        };
        let cgroup_path = parts.next().map(str::to_string);
        if !cgroups_v2_enabled {
            for token in controllers.split(',') {
                let i = match token {
                    "memory" => MEMORY_IDX,
                    "cpuset" => CPUSET_IDX,
                    "cpu" => CPU_IDX,
                    "cpuacct" => CPUACCT_IDX,
                    "pids" => PIDS_IDX,
                    _ => continue,
                };
                cg_infos[i].cgroup_path = cgroup_path.clone();
            }
        }
        if cgroups_v2_enabled {
            if hierarchy_id != 0 {
                continue;
            }
            for info in cg_infos.iter_mut() {
                info.cgroup_path = cgroup_path.clone();
            }
        }
    }

    let mntinfo = fs.read_to_string("/proc/self/mountinfo").ok()?;
    let mut cgroupv2_mount_point_found = false;
    let mut any_cgroup_mounts_found = false;
    for p in mntinfo.lines() {
        let Some(m) = match_mount_info_line(p) else {
            continue;
        };
        if cgroups_v2_enabled && m.fs_type == "cgroup2" {
            cgroupv2_mount_point_found = true;
            any_cgroup_mounts_found = true;
            let ro_option = find_ro_opt(m.mount_opts);
            for info in cg_infos.iter_mut() {
                set_controller_paths(info, m.mount, m.root, ro_option);
            }
        }
        if m.fs_type != "cgroup" {
            continue;
        }
        for token in m.cgroups.split(',') {
            let i = match token {
                "memory" => MEMORY_IDX,
                "cpuset" => CPUSET_IDX,
                "cpu" => CPU_IDX,
                "cpuacct" => CPUACCT_IDX,
                "pids" => PIDS_IDX,
                _ => continue,
            };
            any_cgroup_mounts_found = true;
            let ro_option = find_ro_opt(m.mount_opts);
            set_controller_paths(&mut cg_infos[i], m.mount, m.root, ro_option);
            cg_infos[i].data_complete = true;
        }
    }
    if !any_cgroup_mounts_found {
        return None;
    }
    if cgroups_v2_enabled {
        return cgroupv2_mount_point_found.then_some(cg_infos);
    }
    for i in [MEMORY_IDX, CPUSET_IDX, CPU_IDX, CPUACCT_IDX] {
        if !cg_infos[i].data_complete {
            return None;
        }
    }
    Some(cg_infos)
}

/// `atoi`.
fn atoi(s: &str) -> i32 {
    scan_int(s).unwrap_or(0)
}

/// `sscanf("%d")`: leading white space, an optional sign, digits.
fn scan_int(s: &str) -> Option<i32> {
    let s = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (sign, digits) = match s.as_bytes().first() {
        Some(b'-') => (-1i64, &s[1..]),
        Some(b'+') => (1, &s[1..]),
        _ => (1, s),
    };
    let end = digits
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let value = digits[..end].parse::<i64>().unwrap_or(i64::MAX);
    Some((sign * value) as i32)
}

/// The fields `match_mount_info_line` scans.
struct MountInfoLine<'a> {
    root: &'a str,
    mount: &'a str,
    mount_opts: &'a str,
    fs_type: &'a str,
    cgroups: &'a str,
}

/// `match_mount_info_line`: `sscanf(line, "%*d %*d %*d:%*d %s %s %s%*[^-]- %s %*s %s")`, as
/// sscanf reads it: after the mount options, everything up to the first `-` character (at least
/// one character) is skipped.
// Java (JDK): hotspot/os/linux/cgroupSubsystem_linux.cpp match_mount_info_line
fn match_mount_info_line(line: &str) -> Option<MountInfoLine<'_>> {
    let mut scanner = Scanner { rest: line };
    scanner.int()?;
    scanner.int()?;
    scanner.int()?;
    scanner.literal(':')?;
    scanner.int()?;
    let root = scanner.string()?;
    let mount = scanner.string()?;
    let mount_opts = scanner.string()?;
    // %*[^-]: one or more characters other than '-'.
    let skip = scanner.rest.find('-')?;
    if skip == 0 {
        return None;
    }
    scanner.rest = &scanner.rest[skip..];
    scanner.literal('-')?;
    let fs_type = scanner.string()?;
    scanner.string()?;
    let cgroups = scanner.string()?;
    Some(MountInfoLine {
        root,
        mount,
        mount_opts,
        fs_type,
        cgroups,
    })
}

/// The `sscanf` directives `match_mount_info_line` uses.
struct Scanner<'a> {
    rest: &'a str,
}

impl<'a> Scanner<'a> {
    fn skip_ws(&mut self) {
        self.rest = self
            .rest
            .trim_start_matches(|c: char| c.is_ascii_whitespace());
    }

    /// `%d` (white space skipped first).
    fn int(&mut self) -> Option<()> {
        self.skip_ws();
        let s = self.rest.strip_prefix(['-', '+']).unwrap_or(self.rest);
        let end = s
            .bytes()
            .position(|b| !b.is_ascii_digit())
            .unwrap_or(s.len());
        if end == 0 {
            return None;
        }
        self.rest = &s[end..];
        Some(())
    }

    /// `%s` (white space skipped first): a run of non-white-space characters.
    fn string(&mut self) -> Option<&'a str> {
        self.skip_ws();
        let end = self
            .rest
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(self.rest.len());
        if end == 0 {
            return None;
        }
        let (token, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(token)
    }

    /// A literal character in the format (a space in the format skips white space; the
    /// directives here are not preceded by one).
    fn literal(&mut self, c: char) -> Option<()> {
        self.rest = self.rest.strip_prefix(c)?;
        Some(())
    }
}

/// `find_ro_opt`: whether the mount options hold `ro`.
fn find_ro_opt(mount_opts: &str) -> bool {
    mount_opts.split(',').any(|o| o == "ro")
}

/// `CgroupSubsystemFactory::set_controller_paths`: a mount under `/sys/fs/cgroup` wins.
// Java (JDK): hotspot/os/linux/cgroupSubsystem_linux.cpp CgroupSubsystemFactory::set_controller_paths
fn set_controller_paths(
    info: &mut HsCgroupInfo,
    mount_path: &str,
    root_path: &str,
    read_only: bool,
) {
    if let Some(existing) = &info.mount_path {
        // Give preference to /sys/fs/cgroup mount point (keep the one already there).
        if !existing.starts_with("/sys/fs/cgroup") {
            info.mount_path = Some(mount_path.to_string());
            info.root_mount_path = Some(root_path.to_string());
            info.read_only = read_only;
        }
    } else {
        info.mount_path = Some(mount_path.to_string());
        info.root_mount_path = Some(root_path.to_string());
        info.read_only = read_only;
    }
}

/// What HotSpot reads of the host: `os::Linux::active_processor_count()` (the affinity mask)
/// and `os::Linux::physical_memory()`.
#[derive(Clone, Copy, Debug)]
pub struct HostInfo {
    pub active_processor_count: i32,
    pub physical_memory: u64,
}

/// `CgroupV1CpuController::cpu_quota` / `CgroupV2CpuController::cpu_quota`.
fn cpu_quota(fs: &Fs, cpu: &Controller) -> i32 {
    if cpu.v2 {
        match cpu.read_numerical_tuple_value(fs, "/cpu.max", true) {
            Some(v) => v as i32,
            None => OSCONTAINER_ERROR as i32,
        }
    } else {
        match cpu.read_number(fs, "/cpu.cfs_quota_us") {
            // cast to int since the read value might be negative
            Some(v) => v as i32,
            None => OSCONTAINER_ERROR as i32,
        }
    }
}

/// `CgroupV1CpuController::cpu_period` / `CgroupV2CpuController::cpu_period`.
fn cpu_period(fs: &Fs, cpu: &Controller) -> i32 {
    if cpu.v2 {
        match cpu.read_numerical_tuple_value(fs, "/cpu.max", false) {
            Some(v) => v as i32,
            None => OSCONTAINER_ERROR as i32,
        }
    } else {
        match cpu.read_number(fs, "/cpu.cfs_period_us") {
            Some(v) => v as i32,
            None => OSCONTAINER_ERROR as i32,
        }
    }
}

/// `read_memory_limit_in_bytes(phys_mem)` of the v1 or v2 memory controller.
fn read_memory_limit_in_bytes(fs: &Fs, mem: &Controller, phys_mem: u64) -> i64 {
    if mem.v2 {
        // memory_limit_value: CONTAINER_READ_NUMBER_CHECKED_MAX
        match mem.read_number_handle_max(fs, "/memory.max") {
            Some(v) => v,
            None => OSCONTAINER_ERROR,
        }
    } else {
        match mem.read_number(fs, "/memory.limit_in_bytes") {
            Some(memlimit) if memlimit >= phys_mem => -1,
            Some(memlimit) => memlimit as i64,
            None => OSCONTAINER_ERROR,
        }
    }
}

/// `CgroupUtil::processor_count(cpu_ctrl, host_cpus)`.
// Java (JDK): hotspot/os/linux/cgroupUtil_linux.cpp CgroupUtil::processor_count
fn processor_count(fs: &Fs, cpu: &Controller, host_cpus: i32) -> i32 {
    assert!(host_cpus > 0, "physical host cpus must be positive");
    let mut limit_count = host_cpus;
    let quota = cpu_quota(fs, cpu);
    let period = cpu_period(fs, cpu);
    let mut quota_count = 0;
    if quota > -1 && period > 0 {
        quota_count = (quota as f32 / period as f32).ceil() as i32;
    }
    if quota_count != 0 {
        limit_count = quota_count;
    }
    host_cpus.min(limit_count)
}

/// The cgroup paths `CgroupUtil::adjust_controller` checks for `cg_path`: its parents, nearest
/// first, down to its first component (`while ((last_slash = strrchr(cg_path, '/')) != cg_path)
/// { *last_slash = '\0'; ... }`; the path itself and `/` are checked apart).
fn hierarchy_walk(cg_path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut path = cg_path.to_string();
    loop {
        let last_slash = path.rfind('/').unwrap_or(0);
        if last_slash == 0 {
            break;
        }
        // strip path
        path.truncate(last_slash);
        out.push(path.clone());
    }
    out
}

/// `CgroupUtil::adjust_controller(CgroupMemoryController*)`: the subsystem path of the lowest
/// memory limit along the hierarchy.
// Java (JDK): hotspot/os/linux/cgroupUtil_linux.cpp CgroupUtil::adjust_controller
fn adjust_memory_controller(fs: &Fs, mem: &mut Controller, host: &HostInfo) {
    let orig = mem.cgroup_path.clone().expect("invariant");
    if orig.contains("../") {
        mem.set_subsystem_path(fs, "/");
        return;
    }
    if !mem.needs_hierarchy_adjustment() {
        return;
    }
    assert!(orig.starts_with('/'), "cgroup path must start with '/'");
    let phys_mem = host.physical_memory;
    let mut limit_cg_path: Option<String> = None;
    let limit = read_memory_limit_in_bytes(fs, mem, phys_mem);
    let mut lowest_limit = if limit < 0 { phys_mem as i64 } else { limit };
    let orig_limit = lowest_limit as u64;
    for cg_path in hierarchy_walk(&orig) {
        mem.set_subsystem_path(fs, &cg_path);
        let limit = read_memory_limit_in_bytes(fs, mem, phys_mem);
        if limit >= 0 && limit < lowest_limit {
            lowest_limit = limit;
            limit_cg_path = Some(cg_path.clone());
        }
    }
    // need to check limit at mount point
    mem.set_subsystem_path(fs, "/");
    let limit = read_memory_limit_in_bytes(fs, mem, phys_mem);
    if limit >= 0 && limit < lowest_limit {
        lowest_limit = limit;
        limit_cg_path = Some("/".to_string());
    }
    assert!(lowest_limit >= 0, "limit must be positive");
    if lowest_limit as u64 != orig_limit {
        mem.set_subsystem_path(fs, &limit_cg_path.expect("limit path must be set"));
    } else {
        mem.set_subsystem_path(fs, &orig);
    }
}

/// `CgroupUtil::adjust_controller(CgroupCpuController*)`: the subsystem path of the lowest CPU
/// limit along the hierarchy.
// Java (JDK): hotspot/os/linux/cgroupUtil_linux.cpp CgroupUtil::adjust_controller
fn adjust_cpu_controller(fs: &Fs, cpu: &mut Controller, host: &HostInfo) {
    let orig = cpu.cgroup_path.clone().expect("invariant");
    if orig.contains("../") {
        cpu.set_subsystem_path(fs, "/");
        return;
    }
    if !cpu.needs_hierarchy_adjustment() {
        return;
    }
    assert!(orig.starts_with('/'), "cgroup path must start with '/'");
    let host_cpus = host.active_processor_count;
    let cpus = processor_count(fs, cpu, host_cpus);
    let mut lowest_limit = cpus.min(host_cpus);
    let orig_limit = lowest_limit;
    let mut limit_cg_path: Option<String> = None;
    let mut last_walked = orig.clone();
    for cg_path in hierarchy_walk(&orig) {
        cpu.set_subsystem_path(fs, &cg_path);
        let cpus = processor_count(fs, cpu, host_cpus);
        if cpus != host_cpus && cpus < lowest_limit {
            lowest_limit = cpus;
            limit_cg_path = Some(cg_path.clone());
        }
        last_walked = cg_path;
    }
    // need to check limit at mount point
    cpu.set_subsystem_path(fs, "/");
    let cpus = processor_count(fs, cpu, host_cpus);
    if cpus != host_cpus && cpus < lowest_limit {
        lowest_limit = cpus;
        // HotSpot records cg_path here (unlike the memory controller's "/"): the walk's buffer,
        // cut down to the path's first component; kept as written.
        limit_cg_path = Some(last_walked);
    }
    assert!(lowest_limit >= 0, "limit must be positive");
    if lowest_limit != orig_limit {
        cpu.set_subsystem_path(fs, &limit_cg_path.expect("limit path must be set"));
    } else {
        cpu.set_subsystem_path(fs, &orig);
    }
}

/// `CgroupSubsystem::is_containerized()`: all controllers mounted read-only.
fn controllers_read_only(subsystem: &HsSubsystem) -> bool {
    let ro = |c: &Option<Controller>| c.as_ref().is_some_and(|c| c.read_only);
    if subsystem.v2 {
        ro(&subsystem.unified) && ro(&subsystem.memory) && ro(&subsystem.cpu)
    } else {
        ro(&subsystem.memory)
            && ro(&subsystem.cpu)
            && ro(&subsystem.cpuacct)
            && ro(&subsystem.cpuset)
    }
}

/// `os::active_processor_count()` with container support (`OSContainer::init` and
/// `CgroupSubsystem::active_processor_count`): the container's processor count when the JVM
/// counts as containerized (all controllers read-only, or a memory or CPU limit), else the host
/// count.
// Java (JDK): hotspot/os/linux/os_linux.cpp os::active_processor_count
// Java (JDK): hotspot/os/linux/osContainer_linux.cpp OSContainer::init
pub fn active_processor_count(fs: &Fs, cgroups_v2_enabled: bool, host: &HostInfo) -> i32 {
    let Some(subsystem) = hs_create(fs, cgroups_v2_enabled, host) else {
        return host.active_processor_count;
    };
    let container_cpus = |s: &HsSubsystem| -> i32 {
        let cpu = s.cpu.as_ref().unwrap_or_else(|| {
            panic!("CgroupSubsystem::active_processor_count: no cpu controller")
        });
        processor_count(fs, cpu, host.active_processor_count)
    };
    let containerized = if controllers_read_only(&subsystem) {
        true
    } else {
        let memory_limit = subsystem.memory.as_ref().map_or(OSCONTAINER_ERROR, |m| {
            read_memory_limit_in_bytes(fs, m, host.physical_memory)
        });
        memory_limit > 0 || host.active_processor_count != container_cpus(&subsystem)
    };
    if containerized {
        container_cpus(&subsystem)
    } else {
        host.active_processor_count
    }
}

/// Whether `/sys/fs/cgroup` is a cgroup2 file system (`statfs` and `CGROUP2_SUPER_MAGIC`).
pub fn sys_fs_cgroup_is_v2() -> bool {
    let path = std::ffi::CString::new("/sys/fs/cgroup").expect("no NUL");
    // SAFETY: `fsstat` is plain data written by statfs; `path` is NUL-terminated.
    let mut fsstat: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(path.as_ptr(), &mut fsstat) } != -1 {
        return fsstat.f_type as i64 == CGROUP2_SUPER_MAGIC;
    }
    false
}

#[cfg(test)]
#[path = "container_tests.rs"]
mod tests;
