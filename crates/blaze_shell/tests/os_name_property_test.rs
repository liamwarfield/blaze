//! OS and CPU from the process's system properties without `blaze.os`, in a test binary of its own
//! (the properties are set once per process). The flags: `-Dos.name=FreeBSD -Dos.arch=spmadeuparch`.
//!
//! That the JVM lets a flag replace os.name and os.arch is server-5's record on the oracle's
//! embedded JDK (summary ecb67479, which used the value `spmadeuparch`).

use blaze_shell::{CPU, OS};

/// Every test sets the process's properties first; the first to get here sets them, the others
/// find them set from the same flags.
fn set_up() {
    blaze_util::system_properties::init_from_jvm_flags(&[
        "-Dos.name=FreeBSD".to_owned(),
        "-Dos.arch=spmadeuparch".to_owned(),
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
