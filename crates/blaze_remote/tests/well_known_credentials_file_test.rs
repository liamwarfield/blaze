//! Not a Java test (review 61 G3): the well-known credentials file of
//! `GoogleAuthUtils.getWellKnownCredentialsFile` (GoogleAuthUtils.java:76, google-auth-library
//! 1.24.1) lies under the system property `user.home`, which a `-Duser.home` flag of the server
//! sets (the JVM lets a flag replace it: server-5's JDK record
//! `~/.cache/blaze/work/server-5/jdk-props/summary.txt` sha256
//! ecb67479c559a46ca433a73986749f70fe42f02ebfc245a1f3d93037a9b5d43a). Blaze-only and not
//! oracle-checked: no probe case reads the file through a flag without real credentials.
//!
//! The process's system properties are set once, so this binary holds only this test. Only the
//! path is computed; nothing is read and nothing reaches the network.

use std::os::unix::ffi::OsStrExt as _;

use blaze_remote::authandtls::google_credentials;

#[test]
fn blaze_only_well_known_file_follows_the_user_home_flag() {
    // An internal string: U+00E9 stands for the byte 0xE9 of the platform path.
    assert!(blaze_util::system_properties::init_from_jvm_flags(&[
        "-Duser.home=/nonexistent/h\u{e9}".to_string()
    ]));
    // SAFETY: the only test of this binary; no other thread reads the environment.
    unsafe { std::env::remove_var("CLOUDSDK_CONFIG") };
    let file = google_credentials::get_well_known_credentials_file();
    assert_eq!(
        file.as_os_str().as_bytes(),
        b"/nonexistent/h\xe9/.config/gcloud/application_default_credentials.json"
    );
}
