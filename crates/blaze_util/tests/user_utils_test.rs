//! Not a Java test (the pin has no UserUtilsTest). `UserUtils.getUserName` (UserUtils.java:37)
//! and the property it reads, with a `-Duser.name=` flag, as the oracle's probe case `un` sets it
//! (`~/.cache/blaze/work/server-5/probe-sysprop/oracle-record.txt` sha256
//! 66591d1b717047ffbd24cd65794e89104d9794674748a0afccb896d05d01fb81: BUILD_USER, the server log's
//! name and BEP's started.user are all `probe-user`).
//!
//! The process's system properties are set once, so this binary holds only this test; the
//! default value is tested in `user_utils_default_test.rs`.

use blaze_util::system_properties;
use blaze_util::user_utils;

#[test]
fn blaze_only_user_name_follows_the_flag() {
    assert!(system_properties::init_from_jvm_flags(&[
        "-Duser.name=probe-user".to_string()
    ]));
    assert_eq!(user_utils::user_name_property(), "probe-user");
    assert_eq!(user_utils::get_user_name(), "probe-user");
}
