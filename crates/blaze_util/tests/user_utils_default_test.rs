//! Not a Java test (the pin has no UserUtilsTest). Without a `-Duser.name=` flag,
//! `UserUtils.getUserName` (UserUtils.java:37) gives the name of the process's user. The test
//! compares it with `id -un`, which names the effective user; the test runs where the real and
//! effective users are the same.
//!
//! The process's system properties are set once, so this binary sets none; the flag is tested in
//! `user_utils_test.rs`.

use blaze_util::user_utils;

#[test]
fn blaze_only_user_name_without_the_flag_is_the_process_user() {
    let output = std::process::Command::new("id")
        .arg("-un")
        .output()
        .unwrap();
    assert!(output.status.success());
    let want = String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_string();
    assert_eq!(user_utils::user_name_property(), want);
    assert_eq!(user_utils::get_user_name(), want);
}
