//! Port of `util/UserUtils.java`: user information utility methods.

// PORT: skipped (dead-at-pin): no caller at the pin (a bare-name grep of getOriginatingUser under src/main/java finds only its definition, UserUtils.java:44): UserUtils.getOriginatingUser

use std::sync::OnceLock;

/// The system property `user.name`, as `System.getProperty("user.name")` and Guava's
/// `StandardSystemProperty.USER_NAME.value()` read it. A `-Duser.name=` flag of the server sets it
/// (the JDK record named in [`crate::system_properties`], and the oracle's probe case `un`,
/// `~/.cache/blaze/work/server-5/probe-sysprop/oracle-record.txt` sha256
/// 66591d1b717047ffbd24cd65794e89104d9794674748a0afccb896d05d01fb81). Without one, Blaze supplies
/// the name of the passwd entry of the process's real user id, or "?" when there is none.
pub fn user_name_property() -> String {
    crate::system_properties::get("user.name").unwrap_or_else(passwd_user_name)
}

/// The value [`user_name_property`] supplies when no flag sets the property: the name of the
/// passwd entry of `getuid()` as an internal string, or "?".
///
/// The passwd name is what the oracle's embedded JDK 25.0.2 gives `user.name` without a flag
/// (the JDK record's plain run, its `user.name` compared with the passwd name without printing
/// either: `~/.cache/blaze/work/server-5/jdk-props/user-name-claim.txt` sha256
/// d492f8be1338027be107d0970709957d3917eb1edf83bcb98e41258d1903426e, result `EQUAL`). For a user
/// id without a passwd entry the same JDK gives "?", with or without HOME, USER and LOGNAME set
/// (user id 54321 in a user namespace:
/// `~/.cache/blaze/work/sweep-2/probe-user-name/user-name-output.txt` sha256
/// a51696d203998e0c64e93f0f981f728565ac394f110042ea26cf1a8e56e7e14c, lines `env=clean` and
/// `env=made-up`).
fn passwd_user_name() -> String {
    // SAFETY: getpwuid_r writes into the buffers owned here; the result pointer is checked
    // before use.
    unsafe {
        let mut pwd: libc::passwd = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 16384];
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let rc = libc::getpwuid_r(
            libc::getuid(),
            &mut pwd,
            buf.as_mut_ptr(),
            buf.len(),
            &mut result,
        );
        if rc != 0 || result.is_null() || pwd.pw_name.is_null() {
            return "?".to_string();
        }
        crate::string_encoding::platform_to_internal(std::os::unix::ffi::OsStrExt::from_bytes(
            std::ffi::CStr::from_ptr(pwd.pw_name).to_bytes(),
        ))
        .into_owned()
    }
}

/// Java's `Holder.userName` (UserUtils.java:30-32): the property's value, read once, at the
/// first call of [`get_user_name`].
// Java: com/google/devtools/build/lib/util/UserUtils.java:31 UserUtils.Holder.userName
static USER_NAME: OnceLock<String> = OnceLock::new();

/// Returns the user name as the system property `user.name` gives it.
// Java: com/google/devtools/build/lib/util/UserUtils.java:37 UserUtils.getUserName
pub fn get_user_name() -> String {
    USER_NAME.get_or_init(user_name_property).clone()
}
