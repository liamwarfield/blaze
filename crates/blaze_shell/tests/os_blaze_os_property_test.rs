//! OS, CPU and the temporary working directory from the process's system properties, in a test
//! binary of its own (the properties are set once per process). The flags:
//! `-Dblaze.os=Windows -Dos.name=FreeBSD -Dos.arch=aarch64 -Djava.io.tmpdir=/sp-tmp`.
//!
//! That the JVM lets a flag replace os.name, os.arch and java.io.tmpdir is server-5's record on
//! the oracle's embedded JDK (summary ecb67479); blaze.os is Bazel's own property.

use blaze_shell::util::command_builder::CommandBuilder;
use blaze_shell::{CPU, OS};
use indexmap::IndexMap;

/// Every test sets the process's properties first; the first to get here sets them, the others
/// find them set from the same flags.
fn set_up() {
    blaze_util::system_properties::init_from_jvm_flags(&[
        "-Dblaze.os=Windows".to_owned(),
        "-Dos.name=FreeBSD".to_owned(),
        "-Dos.arch=aarch64".to_owned(),
        "-Djava.io.tmpdir=/sp-tmp".to_owned(),
    ]);
}

/// OS.java:67-70: `blaze.os` is read first, `os.name` only when it is unset.
#[test]
fn blaze_only_blaze_os_wins_over_os_name() {
    set_up();
    assert_eq!(OS::get_current(), OS::Windows);
}

/// CPU.java:56: the CPU is the one whose arch list holds `os.arch`.
#[test]
fn blaze_only_os_arch_picks_the_cpu() {
    set_up();
    assert_eq!(CPU::get_current(), CPU::Aarch64);
}

/// CommandBuilder.java:116-118: `useTempDir` takes `java.io.tmpdir` as the working directory.
#[test]
fn blaze_only_java_io_tmpdir_is_the_temp_working_dir() {
    set_up();
    let command = CommandBuilder::with_os(OS::Linux, &IndexMap::new())
        .use_temp_dir()
        .add_arg("a")
        .build();
    assert_eq!(
        command.get_working_directory().map(|dir| dir.get_path()),
        Some("/sp-tmp")
    );
}
