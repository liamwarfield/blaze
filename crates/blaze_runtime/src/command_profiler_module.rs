//! `CommandProfilerModule` (`--experimental_command_profile=cpu|wall|alloc|lock`): records an
//! async-profiler profile of the server for the duration of the command, in JFR format, to
//! `<output_base>/<type>.jfr`.
//!
//! Java loads async-profiler through its Java API (`one.profiler.AsyncProfiler.getInstance()`,
//! JNI): the library is the server jar's resource `linux-x64/libasyncProfiler.so`, extracted to a
//! temporary file and loaded. Blaze embeds the same resource from the oracle's `A-server.jar` at
//! build time (`build.rs`, `JAR_RESOURCES`), extracts and loads it the same way, and calls the
//! library's native API (`asprof_init`, `asprof_execute`, `asprof_error_str`, async-profiler 4)
//! with the command string Java passes to `AsyncProfiler.execute`.
//!
//! PORT: declared deviation: `alloc` and `lock` profile the JVM's allocations and monitors;
//! async-profiler refuses them in a process that is not a JVM ("Profiling event is not supported
//! with non-Java processes"). The refusal reaches the user as Java reports a failed start
//! (`Starting JFR alloc profile failed: java.lang.IllegalStateException: <the library's
//! message>`, an error event; the command goes on), and no profile is written. `cpu` and `wall`
//! profile Blaze's threads with their native frames.
// Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:34 CommandProfilerModule

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::Arc;

use blaze_events::{Event, EventHandler, Reporter};
use blaze_optdefs::misc::command_profiler_module::{CommandProfilerModuleOptions, ProfileType};
use blaze_vfs::Path;
use parking_lot::Mutex;

use crate::command_environment::CommandEnvironment;

/// `PROFILING_INTERVAL`: 10 ms.
// Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:37 CommandProfilerModule.PROFILING_INTERVAL
const PROFILING_INTERVAL_NANOS: u64 = 10_000_000;

/// The jar resource `AsyncProfiler.extractEmbeddedLib` loads on Linux
/// (`"/" + getPlatformTag() + "/libasyncProfiler.so"`).
#[cfg(target_arch = "x86_64")]
const LIBRARY_RESOURCE: &str = "linux-x64/libasyncProfiler.so";
#[cfg(target_arch = "aarch64")]
const LIBRARY_RESOURCE: &str = "linux-arm64/libasyncProfiler.so";

type AsprofError = *const c_char;
type AsprofWriter = Option<unsafe extern "C" fn(*const c_char, usize)>;

/// The loaded library (`one.profiler.AsyncProfiler`).
struct AsyncProfiler {
    execute: unsafe extern "C" fn(*const c_char, AsprofWriter) -> AsprofError,
    error_str: unsafe extern "C" fn(AsprofError) -> *const c_char,
}

impl AsyncProfiler {
    /// `execute(command)`: `Err` with the library's message (Java's JNI throws
    /// `IllegalStateException(message)`).
    fn execute(&self, command: &str) -> Result<(), String> {
        let command = CString::new(command).map_err(|e| e.to_string())?;
        // SAFETY: a NUL-terminated command and no output callback (the output is not used).
        let error = unsafe { (self.execute)(command.as_ptr(), None) };
        if error.is_null() {
            Ok(())
        } else {
            // SAFETY: asprof_error_str returns a static C string for an error the library made.
            let message = unsafe { CStr::from_ptr((self.error_str)(error)) };
            Err(message.to_string_lossy().into_owned())
        }
    }
}

/// `AsyncProfiler.getInstance()` keeps the instance once a load succeeded; a failed load is
/// tried again next time.
static INSTANCE: Mutex<Option<Arc<AsyncProfiler>>> = Mutex::new(None);

/// `AsyncProfiler.getInstance()`: extracts the jar's library to a temporary file
/// (`File.createTempFile("libasyncProfiler-", ".so")` in `java.io.tmpdir`, `/tmp` for Bazel's
/// server), loads it (`System.load`), deletes the file, and initializes the native API.
/// `Err` is the `toString()` of what Java throws.
///
/// PORT: the temporary file's random part is `mkstemps`'s, not `File.createTempFile`'s (the file
/// is deleted right after the load). The library is loaded through the open descriptor
/// (`/proc/self/fd/N`) instead of the file's name.
// Java (async-profiler): one/profiler/AsyncProfiler.java AsyncProfiler.getInstance
fn get_instance() -> Result<Arc<AsyncProfiler>, String> {
    let mut instance = INSTANCE.lock();
    if let Some(profiler) = instance.as_ref() {
        return Ok(profiler.clone());
    }
    let Some(bytes) =
        crate::blaze_command_utils::ResourceFileLoader::get_resource_bytes(LIBRARY_RESOURCE)
    else {
        // extractEmbeddedLib() returns null; System.loadLibrary("asyncProfiler") fails.
        return Err(
            "java.lang.UnsatisfiedLinkError: no asyncProfiler in java.library.path".to_owned(),
        );
    };
    // File.createTempFile: a new file (O_CREAT | O_EXCL, mode 0600: glibc's mkstemps) in
    // java.io.tmpdir, which is /tmp for Bazel's server (its client sets no -Djava.io.tmpdir).
    let mut template = *b"/tmp/libasyncProfiler-XXXXXX.so\0";
    // SAFETY: a writable NUL-terminated template whose last 3 bytes before the NUL are ".so".
    let fd = unsafe { libc::mkstemps(template.as_mut_ptr().cast(), 3) };
    if fd < 0 {
        return Err(format!(
            "java.io.IOException: {}",
            std::io::Error::last_os_error()
        ));
    }
    let path = CStr::from_bytes_until_nul(&template)
        .expect("NUL-terminated")
        .to_owned();
    // SAFETY: the descriptor mkstemps opened is owned by the File (closed when it drops).
    let mut file = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
    // Owner-only, whatever the umask did (mkstemps already creates it 0600).
    // SAFETY: fchmod on a descriptor this function owns.
    let written = if unsafe { libc::fchmod(fd, 0o600) } == 0 {
        std::io::Write::write_all(&mut file, bytes)
    } else {
        Err(std::io::Error::last_os_error())
    };
    // The library is loaded through this function's own descriptor, not by name, so what is
    // loaded is the file it created and wrote, whatever happens to the name in /tmp.
    let fd_path = CString::new(format!("/proc/self/fd/{fd}")).expect("no NUL");
    // SAFETY: dlopen of a file this function wrote; the handle is kept for the process's life
    // (Java never unloads a library).
    let handle = written
        .is_ok()
        .then(|| unsafe { libc::dlopen(fd_path.as_ptr(), libc::RTLD_LAZY) });
    let load_error = (handle.is_none() || handle == Some(std::ptr::null_mut())).then(|| {
        if let Err(e) = &written {
            return e.to_string();
        }
        // SAFETY: dlerror returns the last error of this thread, or null.
        let e = unsafe { libc::dlerror() };
        if e.is_null() {
            "cannot load library".to_owned()
        } else {
            // SAFETY: dlerror's string is valid until the next dl call on this thread.
            unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
        }
    });
    // finally { file.delete(); }: unlinked right after the load, then closed.
    let _ = std::fs::remove_file(path.to_string_lossy().as_ref());
    drop(file);
    if let Some(error) = load_error {
        return Err(format!(
            "java.lang.UnsatisfiedLinkError: {}: {error}",
            path.to_string_lossy()
        ));
    }
    let handle = handle.expect("loaded");
    let symbol = |name: &CStr| {
        // SAFETY: dlsym on a library this function loaded.
        let p = unsafe { libc::dlsym(handle, name.as_ptr()) };
        if p.is_null() {
            Err(format!(
                "java.lang.UnsatisfiedLinkError: {}",
                name.to_string_lossy()
            ))
        } else {
            Ok(p)
        }
    };
    let init = symbol(c"asprof_init")?;
    let execute = symbol(c"asprof_execute")?;
    let error_str = symbol(c"asprof_error_str")?;
    // SAFETY: the symbols have async-profiler's asprof.h signatures.
    let profiler = unsafe {
        let init: unsafe extern "C" fn() = std::mem::transmute::<*mut c_void, _>(init);
        init();
        AsyncProfiler {
            execute: std::mem::transmute::<*mut c_void, _>(execute),
            error_str: std::mem::transmute::<*mut c_void, _>(error_str),
        }
    };
    let profiler = Arc::new(profiler);
    *instance = Some(profiler.clone());
    Ok(profiler)
}

/// `getProfiler()`: the profiler, or `None` after a warning in the server log.
// Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:146 CommandProfilerModule.getProfiler
fn get_profiler() -> Option<Arc<AsyncProfiler>> {
    match get_instance() {
        Ok(profiler) => Some(profiler),
        Err(t) => {
            blaze_util::server_logger::warning(
                "com.google.devtools.build.lib.profiler.CommandProfilerModule",
                "getProfiler",
                "Failed to load async_profiler JNI",
                Some(&t),
            );
            None
        }
    }
}

/// `ProfileType.toString()`: the name in lower case.
// Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:47 CommandProfilerModule.ProfileType.toString
fn profile_type_name(profile_type: ProfileType) -> &'static str {
    match profile_type {
        ProfileType::CPU => "cpu",
        ProfileType::WALL => "wall",
        ProfileType::ALLOC => "alloc",
        ProfileType::LOCK => "lock",
    }
}

// Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:155 CommandProfilerModule.getProfilerOutputPath
fn get_profiler_output_path(output_base: &Path, profile_type: ProfileType) -> Path {
    output_base.get_child(&format!("{}.jfr", profile_type_name(profile_type)))
}

// Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:159 CommandProfilerModule.getProfilerCommand
fn get_profiler_command(profile_type: ProfileType, output_path: &Path) -> String {
    format!(
        "start,event={},interval={},file={},jfr",
        profile_type_name(profile_type),
        PROFILING_INTERVAL_NANOS,
        output_path.get_path_string()
    )
}

/// The module's state for the running command (`profileType`, `reporter`, `outputBase`,
/// `outputPath`).
#[derive(Default)]
struct State {
    profile_type: Option<ProfileType>,
    #[allow(dead_code)]
    reporter: Option<Arc<Reporter>>,
    #[allow(dead_code)]
    output_base: Option<Path>,
    #[allow(dead_code)]
    output_path: Option<Path>,
}

/// `CommandProfilerModule`.
// Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:34 CommandProfilerModule
#[derive(Default)]
pub struct CommandProfilerModule {
    state: Mutex<State>,
}

impl CommandProfilerModule {
    // Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:92 CommandProfilerModule.beforeCommand
    pub fn before_command(&self, env: &CommandEnvironment) {
        let options = env
            .get_options()
            .get_options::<CommandProfilerModuleOptions>()
            .unwrap_or_else(|| {
                panic!("java.lang.NullPointerException: CommandProfilerModule.Options")
            });
        let mut state = self.state.lock();
        state.profile_type = options.profile_type;
        state.output_base = Some(env.get_blaze_workspace().get_output_base().clone());
        state.reporter = Some(env.get_reporter().clone());

        let Some(profile_type) = state.profile_type else {
            return;
        };

        let Some(profiler) = get_profiler() else {
            return;
        };

        let output_path =
            get_profiler_output_path(state.output_base.as_ref().expect("set above"), profile_type);
        state.output_path = Some(output_path.clone());
        if let Err(e) = profiler.execute(&get_profiler_command(profile_type, &output_path)) {
            env.get_reporter().handle(&Event::error(format!(
                "Starting JFR {} profile failed: java.lang.IllegalStateException: {e}",
                profile_type_name(profile_type)
            )));
            state.profile_type = None;
        }

        if let Some(profile_type) = state.profile_type {
            env.get_reporter().handle(&Event::info(format!(
                "Writing JFR {} profile to {}",
                profile_type_name(profile_type),
                output_path.get_path_string()
            )));
        }
    }

    // Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:124 CommandProfilerModule.afterCommand
    pub fn after_command(&self) {
        let mut state = self.state.lock();
        if state.profile_type.is_none() {
            return;
        }
        let Some(profiler) = get_profiler() else {
            return;
        };
        // profiler.stop(): an IllegalStateException (not running) is not caught.
        if let Err(e) = profiler.execute("stop") {
            panic!("java.lang.IllegalStateException: {e}");
        }
        *state = State::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiler_command_is_javas() {
        let fs = blaze_vfs::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256);
        let ob = Path::create(blaze_vfs::PathFragment::create("/ob"), &fs);
        let out = get_profiler_output_path(&ob, ProfileType::WALL);
        assert_eq!(out.get_path_string(), "/ob/wall.jfr");
        assert_eq!(
            get_profiler_command(ProfileType::WALL, &out),
            "start,event=wall,interval=10000000,file=/ob/wall.jfr,jfr"
        );
    }

    /// When the embedded library is present (always on x86-64), it loads in this non-JVM process,
    /// `cpu` writes a JFR file, and `alloc` is refused with the library's message. When absent
    /// (stock Bazel 9.3.2 `linux-arm64` `A-server.jar` omits async-profiler), `get_instance`
    /// returns Java's `UnsatisfiedLinkError`.
    #[test]
    fn library_loads_and_profiles_cpu() {
        #[cfg(target_arch = "x86_64")]
        assert!(
            crate::blaze_command_utils::ResourceFileLoader::get_resource_bytes(LIBRARY_RESOURCE)
                .is_some(),
            "x86_64 build must embed {LIBRARY_RESOURCE}"
        );
        if crate::blaze_command_utils::ResourceFileLoader::get_resource_bytes(LIBRARY_RESOURCE)
            .is_none()
        {
            let err = get_instance()
                .err()
                .expect("missing embedded profiler library must return UnsatisfiedLinkError");
            assert_eq!(
                err,
                "java.lang.UnsatisfiedLinkError: no asyncProfiler in java.library.path"
            );
            return;
        }
        let profiler = get_instance().expect("the embedded library loads");
        let dir = std::env::temp_dir().join(format!("cpm-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("cpu.jfr");
        profiler
            .execute(&format!(
                "start,event=cpu,interval=10000000,file={},jfr",
                file.display()
            ))
            .unwrap();
        let t = std::time::Instant::now();
        let mut x = 0u64;
        while t.elapsed() < std::time::Duration::from_millis(200) {
            x = x.wrapping_add(std::hint::black_box(1));
        }
        profiler.execute("stop").unwrap();
        assert!(std::fs::metadata(&file).unwrap().len() > 0);
        assert_eq!(
            profiler.execute("start,event=alloc,interval=10000000,file=/dev/null,jfr"),
            Err("Profiling event is not supported with non-Java processes".to_owned())
        );
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
