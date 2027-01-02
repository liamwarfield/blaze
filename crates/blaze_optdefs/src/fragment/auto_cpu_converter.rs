//! Port of `analysis/config/AutoCpuConverter.java`.

use blaze_options::{
    ConversionContext, Converter, OptionsParsingException, Value, converter::non_null,
};

use blaze_shell::util::cpu::CPU;
use blaze_shell::util::os::OS;

use super::converters::ConvResult;

// Java: com/google/devtools/build/lib/analysis/config/AutoCpuConverter.java:28 AutoCpuConverter
/// Converter to auto-detect the cpu of the machine on which Bazel runs.
///
/// If the compilation happens remotely then the cpu of the remote machine might be different
/// from the auto-detected one and the --cpu and --host_cpu options must be set explicitly.
#[derive(Clone, Copy, Debug, Default)]
pub struct AutoCpuConverter;

impl AutoCpuConverter {
    // Java: com/google/devtools/build/lib/analysis/config/AutoCpuConverter.java:30 AutoCpuConverter.convert
    pub fn convert_cpu(&self, input: &str) -> Result<String, OptionsParsingException> {
        if input.is_empty() {
            return Ok(auto_cpu(OS::get_current(), CPU::get_current()).to_string());
        }
        Ok(input.to_string())
    }
}

/// The switch of `convert` on an empty input: the cpu name of host `os` and `cpu`.
// Java: com/google/devtools/build/lib/analysis/config/AutoCpuConverter.java:31 AutoCpuConverter.convert
fn auto_cpu(os: OS, cpu: CPU) -> &'static str {
    // TODO(philwo) - replace these deprecated names with more logical ones (e.g. k8 becomes
    // linux-x86_64, darwin includes the CPU architecture, ...).
    match os {
        OS::Darwin => match cpu {
            CPU::X86_64 => "darwin_x86_64",
            CPU::Aarch64 => "darwin_arm64",
            _ => "unknown",
        },
        OS::Freebsd => "freebsd",
        OS::Openbsd => "openbsd",
        OS::Windows => match cpu {
            CPU::X86_64 => "x64_windows",
            CPU::Aarch64 => "arm64_windows",
            _ => "unknown",
        },
        OS::Linux => match cpu {
            CPU::X86_32 => "piii",
            CPU::X86_64 => "k8",
            CPU::Ppc => "ppc",
            CPU::Arm => "arm",
            CPU::Aarch64 => "aarch64",
            CPU::S390x => "s390x",
            CPU::Mips64 => "mips64",
            CPU::Riscv64 => "riscv64",
            _ => "unknown",
        },
        _ => "unknown",
    }
}

impl Converter for AutoCpuConverter {
    fn convert(&self, input: Option<&str>, _: Option<&ConversionContext>) -> ConvResult {
        Ok(Some(Value::new(self.convert_cpu(non_null(input))?)))
    }
    // Java: com/google/devtools/build/lib/analysis/config/AutoCpuConverter.java:68 AutoCpuConverter.getTypeDescription
    fn get_type_description(&self) -> String {
        "a string".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_detects_host_cpu() {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        assert_eq!(AutoCpuConverter.convert_cpu("").unwrap(), "k8");
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        assert_eq!(AutoCpuConverter.convert_cpu("").unwrap(), "aarch64");
        assert_eq!(AutoCpuConverter.convert_cpu("armeabi").unwrap(), "armeabi");
    }

    /// Every arm of Java's switch.
    #[test]
    fn every_host_maps_to_its_cpu_name() {
        let cases = [
            (OS::Darwin, CPU::X86_64, "darwin_x86_64"),
            (OS::Darwin, CPU::Aarch64, "darwin_arm64"),
            (OS::Darwin, CPU::Ppc, "unknown"),
            (OS::Freebsd, CPU::X86_64, "freebsd"),
            (OS::Openbsd, CPU::Aarch64, "openbsd"),
            (OS::Windows, CPU::X86_64, "x64_windows"),
            (OS::Windows, CPU::Aarch64, "arm64_windows"),
            (OS::Windows, CPU::Arm, "unknown"),
            (OS::Linux, CPU::X86_32, "piii"),
            (OS::Linux, CPU::X86_64, "k8"),
            (OS::Linux, CPU::Ppc, "ppc"),
            (OS::Linux, CPU::Arm, "arm"),
            (OS::Linux, CPU::Aarch64, "aarch64"),
            (OS::Linux, CPU::S390x, "s390x"),
            (OS::Linux, CPU::Mips64, "mips64"),
            (OS::Linux, CPU::Riscv64, "riscv64"),
            (OS::Linux, CPU::Unknown, "unknown"),
            (OS::Unknown, CPU::X86_64, "unknown"),
        ];
        for (os, cpu, want) in cases {
            assert_eq!(auto_cpu(os, cpu), want, "{os:?} {cpu:?}");
        }
    }
}
