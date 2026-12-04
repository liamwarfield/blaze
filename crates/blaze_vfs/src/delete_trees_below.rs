//! Port of the native `NativePosixFiles.deleteTreesBelow` (`unix_jni.cc` `DeleteTreesBelow`,
//! `ForceOpendir`, `ForceDelete`, `IsSubdir`): deletes everything below a directory, working on
//! file descriptors, and grants the owner `0700` on a directory where opening or deleting fails.
//!
//! An error is `[unix_jni.cc:<line>] <function> (<path>) (<strerror>)`
//! (`POST_DELETE_TREES_BELOW_EXCEPTION`), with the exception class of the errno as
//! [`posix_error`] maps it.
// Java: (native) src/main/native/unix_jni.cc:902 DeleteTreesBelow

use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;

use crate::unix_file_system::posix_error;

/// The `__LINE__` of each `POST_DELETE_TREES_BELOW_EXCEPTION` at the pin, as compiled into the
/// oracle's `libunix_jni.so` (`scripts/unix-jni-lines/run`): each call spans two source lines and
/// the compiler records the line where the statement ends (the second).
mod line {
    // Java: (native) src/main/native/unix_jni.cc:764 ForceOpendir
    pub const FORCE_OPENDIR_FCHMOD: u32 = 764;
    // Java: (native) src/main/native/unix_jni.cc:774 ForceOpendir
    pub const FORCE_OPENDIR_FCHMODAT: u32 = 774;
    // Java: (native) src/main/native/unix_jni.cc:782 ForceOpendir
    pub const FORCE_OPENDIR_OPENDIR: u32 = 782;
    // Java: (native) src/main/native/unix_jni.cc:792 ForceOpendir
    pub const FORCE_OPENDIR_FDOPENDIR: u32 = 792;
    // Java: (native) src/main/native/unix_jni.cc:829 ForceDelete
    pub const FORCE_DELETE_FCHMOD: u32 = 829;
    // Java: (native) src/main/native/unix_jni.cc:838 ForceDelete
    pub const FORCE_DELETE_UNLINKAT: u32 = 838;
    // Java: (native) src/main/native/unix_jni.cc:875 IsSubdir
    pub const IS_SUBDIR_FSTATAT: u32 = 875;
    // Java: (native) src/main/native/unix_jni.cc:938 DeleteTreesBelow
    pub const READDIR: u32 = 938;
    // Java: (native) src/main/native/unix_jni.cc:986 DeleteTreesBelow
    pub const CLOSEDIR: u32 = 986;
}

fn errno() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// `RESTARTABLE(expr, result)`: retries while the call fails with `EINTR`.
fn restartable(mut f: impl FnMut() -> libc::c_int) -> libc::c_int {
    loop {
        let r = f();
        if r != -1 || errno() != libc::EINTR {
            return r;
        }
    }
}

/// The pending Java exception (`env->ExceptionOccurred()`).
type Pending = Option<io::Error>;

/// `PostDeleteTreesBelowException`: `<prefix><function> (<path>)`, where the path is
/// `dir_path` joined with `/` and then `entry`, or `entry` alone at the top level.
// Java: (native) src/main/native/unix_jni.cc:700 PostDeleteTreesBelowException
fn post(
    pending: &mut Pending,
    error: i32,
    function: &str,
    line: u32,
    dir_path: &[Vec<u8>],
    entry: Option<&[u8]>,
) {
    let mut path: Vec<u8> = Vec::new();
    if let Some((first, rest)) = dir_path.split_first() {
        path.extend_from_slice(first);
        for component in rest {
            path.push(b'/');
            path.extend_from_slice(component);
        }
        if let Some(entry) = entry {
            path.push(b'/');
            path.extend_from_slice(entry);
        }
    } else {
        // When scanning the top-level directory given to DeleteTreesBelow, the dir_path buffer
        // is still empty but we have the full path in entry.
        path.extend_from_slice(entry.expect("the top-level entry"));
    }
    let path = blaze_util::string_encoding::latin1_decode(&path);
    *pending = Some(posix_error(
        &format!("[unix_jni.cc:{line}] {function} ({path})"),
        io::Error::from_raw_os_error(error),
    ));
}

/// `ForceOpendir`: `Ok(dir)`, or `Err(errno)` (an exception is pending unless it is ENOENT,
/// or 0 after an interrupted `fdopendir`).
// Java: (native) src/main/native/unix_jni.cc:742 ForceOpendir
fn force_opendir(
    pending: &mut Pending,
    dir_path: &[Vec<u8>],
    dir_fd: libc::c_int,
    entry: &CStr,
) -> Result<*mut libc::DIR, i32> {
    const FLAGS: libc::c_int =
        libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC;
    let entry_bytes = entry.to_bytes();
    // SAFETY: `entry` is NUL-terminated and `dir_fd` an open directory or AT_FDCWD.
    let mut fd = restartable(|| unsafe { libc::openat(dir_fd, entry.as_ptr(), FLAGS) });
    if fd == -1 {
        let e = errno();
        if e == libc::ENOENT {
            return Err(e);
        }
        // If dir_fd is a readable but non-executable directory containing entry, we could have
        // obtained entry by readdir()-ing, but any attempt to open or stat the entry would fail
        // with EACCESS. In this case, we need to fix the permissions on dir_fd (which we can do
        // only if it's a "real" file descriptor, not AT_FDCWD used as the starting point of
        // DeleteTreesBelow recursion).
        if e == libc::EACCES && dir_fd != libc::AT_FDCWD {
            // SAFETY: plain system call on an open descriptor.
            let err = restartable(|| unsafe { libc::fchmod(dir_fd, 0o700) });
            if err == -1 {
                let e = errno();
                if e != libc::ENOENT {
                    post(
                        pending,
                        e,
                        "fchmod",
                        line::FORCE_OPENDIR_FCHMOD,
                        dir_path,
                        None,
                    );
                }
                return Err(e);
            }
        }
        // SAFETY: `entry` is NUL-terminated.
        let err = restartable(|| unsafe { libc::fchmodat(dir_fd, entry.as_ptr(), 0o700, 0) });
        if err == -1 {
            let e = errno();
            if e != libc::ENOENT {
                post(
                    pending,
                    e,
                    "fchmodat",
                    line::FORCE_OPENDIR_FCHMODAT,
                    dir_path,
                    Some(entry_bytes),
                );
            }
            return Err(e);
        }
        // SAFETY: as above.
        fd = restartable(|| unsafe { libc::openat(dir_fd, entry.as_ptr(), FLAGS) });
        if fd == -1 {
            let e = errno();
            if e != libc::ENOENT {
                post(
                    pending,
                    e,
                    "opendir",
                    line::FORCE_OPENDIR_OPENDIR,
                    dir_path,
                    Some(entry_bytes),
                );
            }
            return Err(e);
        }
    }
    // RESTARTABLE_PTR(fdopendir(fd), dir)
    let dir = loop {
        // SAFETY: `fd` is an open descriptor this function owns.
        let dir = unsafe { libc::fdopendir(fd) };
        if !dir.is_null() || errno() != libc::EINTR {
            break dir;
        }
    };
    if dir.is_null() {
        let e = errno();
        if e != libc::ENOENT {
            post(
                pending,
                e,
                "fdopendir",
                line::FORCE_OPENDIR_FDOPENDIR,
                dir_path,
                Some(entry_bytes),
            );
        }
        // Do not reattempt close() on EINTR to avoid a double-close.
        // SAFETY: `fd` is open and not owned by a DIR.
        unsafe { libc::close(fd) };
        return Err(if e != libc::EINTR { e } else { 0 });
    }
    Ok(dir)
}

/// `ForceDelete`: `true` when the entry is gone (or was not there); `false` with an exception
/// pending.
// Java: (native) src/main/native/unix_jni.cc:813 ForceDelete
fn force_delete(
    pending: &mut Pending,
    dir_path: &[Vec<u8>],
    dir_fd: libc::c_int,
    entry: &CStr,
    is_dir: bool,
) -> bool {
    let flags = if is_dir { libc::AT_REMOVEDIR } else { 0 };
    // SAFETY: `entry` is NUL-terminated and `dir_fd` an open directory.
    let err = restartable(|| unsafe { libc::unlinkat(dir_fd, entry.as_ptr(), flags) });
    if err == -1 {
        if errno() == libc::ENOENT {
            return true;
        }
        // SAFETY: plain system call on an open descriptor.
        let err = restartable(|| unsafe { libc::fchmod(dir_fd, 0o700) });
        if err == -1 {
            let e = errno();
            if e == libc::ENOENT {
                return true;
            }
            post(
                pending,
                e,
                "fchmod",
                line::FORCE_DELETE_FCHMOD,
                dir_path,
                None,
            );
            return false;
        }
        // SAFETY: as above.
        let err = restartable(|| unsafe { libc::unlinkat(dir_fd, entry.as_ptr(), flags) });
        if err == -1 {
            let e = errno();
            if e == libc::ENOENT {
                return true;
            }
            post(
                pending,
                e,
                "unlinkat",
                line::FORCE_DELETE_UNLINKAT,
                dir_path,
                Some(entry.to_bytes()),
            );
            return false;
        }
    }
    true
}

/// `IsSubdir`: `Some(is_dir)`, or `None` with an exception pending.
// Java: (native) src/main/native/unix_jni.cc:858 IsSubdir
fn is_subdir(
    pending: &mut Pending,
    dir_path: &[Vec<u8>],
    dir_fd: libc::c_int,
    name: &CStr,
    d_type: u8,
) -> Option<bool> {
    match d_type {
        libc::DT_DIR => Some(true),
        libc::DT_UNKNOWN => {
            // SAFETY: `st` is written by fstatat; `name` is NUL-terminated.
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            let err = restartable(|| unsafe {
                libc::fstatat(dir_fd, name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW)
            });
            if err == -1 {
                let e = errno();
                if e == libc::ENOENT {
                    return Some(false);
                }
                post(
                    pending,
                    e,
                    "fstatat",
                    line::IS_SUBDIR_FSTATAT,
                    dir_path,
                    Some(name.to_bytes()),
                );
                return None;
            }
            // st.st_mode & S_IFDIR (a bit test, as the C code does).
            Some(st.st_mode & libc::S_IFDIR != 0)
        }
        _ => Some(false),
    }
}

/// `DeleteTreesBelow(env, dir_path, dir_fd, entry)`: `false` with an exception pending.
// Java: (native) src/main/native/unix_jni.cc:902 DeleteTreesBelow
fn delete_trees_below_at(
    pending: &mut Pending,
    dir_path: &mut Vec<Vec<u8>>,
    dir_fd: libc::c_int,
    entry: &CStr,
) -> bool {
    let dir = match force_opendir(pending, dir_path, dir_fd, entry) {
        Ok(dir) => dir,
        Err(libc::ENOENT) => return true,
        Err(_) => {
            assert!(
                pending.is_some(),
                "BAZEL_CHECK_NE(env->ExceptionOccurred(), nullptr)"
            );
            return false;
        }
    };

    dir_path.push(entry.to_bytes().to_vec());
    // We read all the names of dir's entries before deleting (see the C code for why).
    // SAFETY: `dir` is a valid DIR until closedir below.
    let fd = unsafe { libc::dirfd(dir) };
    let mut dir_files: Vec<CString> = Vec::new();
    let mut dir_subdirs: Vec<CString> = Vec::new();
    loop {
        // errno = 0; RESTARTABLE_PTR(readdir(dir), entry)
        let de = loop {
            // SAFETY: setting errno through the libc location.
            unsafe { *libc::__errno_location() = 0 };
            // SAFETY: `dir` is valid.
            let de = unsafe { libc::readdir(dir) };
            if !de.is_null() || errno() != libc::EINTR {
                break de;
            }
        };
        if de.is_null() {
            let e = errno();
            if e != 0 && e != libc::ENOENT {
                post(pending, e, "readdir", line::READDIR, dir_path, None);
            }
            break;
        }
        // SAFETY: `de` points at a valid dirent until the next readdir.
        let (name, d_type) = unsafe {
            (
                CStr::from_ptr((*de).d_name.as_ptr()).to_owned(),
                (*de).d_type,
            )
        };
        if name.as_bytes() == b"." || name.as_bytes() == b".." {
            continue;
        }

        let Some(is_dir) = is_subdir(pending, dir_path, fd, &name, d_type) else {
            break;
        };
        if is_dir {
            dir_subdirs.push(name);
        } else {
            dir_files.push(name);
        }
    }
    if pending.is_none() {
        for file in &dir_files {
            if !force_delete(pending, dir_path, fd, file, false) {
                break;
            }
        }
        // DeleteTreesBelow is recursive; don't hold on to file names unnecessarily.
        dir_files.clear();
    }
    if pending.is_none() {
        for subdir in &dir_subdirs {
            if !delete_trees_below_at(pending, dir_path, fd, subdir) {
                break;
            }
            if !force_delete(pending, dir_path, fd, subdir, true) {
                break;
            }
        }
    }
    // Do not reattempt closedir() on EINTR to avoid a double-close.
    // SAFETY: `dir` is valid and closed once.
    if unsafe { libc::closedir(dir) } == -1 {
        let e = errno();
        // Prefer reporting the error encountered while processing entries, not the (unlikely)
        // error on close.
        if e != libc::EINTR && pending.is_none() {
            post(pending, e, "closedir", line::CLOSEDIR, dir_path, None);
        }
    }
    dir_path.pop();
    pending.is_none()
}

/// `NativePosixFiles.deleteTreesBelow(path)`.
// Java: (native) src/main/native/unix_jni.cc:1001 Java_com_google_devtools_build_lib_unix_NativePosixFiles_deleteTreesBelow
// Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:245 NativePosixFiles.deleteTreesBelow
pub(crate) fn delete_trees_below(path: &str) -> io::Result<()> {
    // JStringLatin1Holder: the path's bytes (a NUL ends the C string).
    let bytes = blaze_util::string_encoding::internal_to_platform(path);
    let bytes = bytes.as_bytes();
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let c_path = CString::new(&bytes[..end]).expect("no NUL before end");
    let mut pending: Pending = None;
    let mut dir_path: Vec<Vec<u8>> = Vec::new();
    if !delete_trees_below_at(&mut pending, &mut dir_path, libc::AT_FDCWD, &c_path) {
        assert!(pending.is_some());
    }
    assert!(dir_path.is_empty());
    match pending {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
