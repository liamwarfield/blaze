//! OS and CPU from the process's system properties without `blaze.os`, in a test binary of its own
//! (the properties are set once per process). The flags: `-Dos.name=FreeBSD -Dos.arch=spmadeuparch
//! -Dos.version=0.0.0-spmadeup`.
//!
//! That the JVM lets a flag replace os.name and os.arch is server-5's record on the oracle's
//! embedded JDK (summary ecb67479, which used the value `spmadeuparch`); for os.version it is the
//! same record's second form (summary-v2.txt cbe03c70, lines 24-25, value `0.0.0-spmadeup`).

use blaze_shell::{CPU, OS};

/// Every test sets the process's properties first; the first to get here sets them, the others
/// find them set from the same flags.
fn set_up() {
    blaze_util::system_properties::init_from_jvm_flags(&[
        "-Dos.name=FreeBSD".to_owned(),
        "-Dos.arch=spmadeuparch".to_owned(),
        "-Dos.version=0.0.0-spmadeup".to_owned(),
    ]);
}

/// OS.java:67-70: without `blaze.os`, `os.name` decides.
#[test]
fn blaze_only_os_name_picks_the_os_without_blaze_os() {
    set_up();
    assert_eq!(OS::get_current(), OS::Freebsd);
}

/// CPU.java:56: an `os.arch` that no CPU's arch list holds gives UNKNOWN.
#[test]
fn blaze_only_an_os_arch_no_cpu_lists_gives_unknown() {
    set_up();
    assert_eq!(CPU::get_current(), CPU::Unknown);
}

/// OS.java:61-63: `getVersion` is the `os.version` property, which the flag sets.
#[test]
fn blaze_only_os_version_is_the_flag_value() {
    set_up();
    assert_eq!(OS::get_version(), "0.0.0-spmadeup");
}
