//! Not a Java test. `OptionsUtils.convertOptionsPathFragment` (OptionsUtils.java:169) replaces
//! `~` with `StandardSystemProperty.USER_HOME.value()` (:171), the system property `user.home`.
//! A `-Duser.home=` flag of the server sets that property: the JDK record on the oracle's
//! embedded JDK (`~/.cache/blaze/work/server-5/jdk-props/summary.txt` sha256
//! ecb67479c559a46ca433a73986749f70fe42f02ebfc245a1f3d93037a9b5d43a, line `user.home: takes;
//! printed with the flag: /sp-made-up-home`). The expected values come
//! from that record and from :171, not from Blaze.
//!
//! The process's system properties are set once, so this binary holds only this test.

use blaze_optdefs::common::options_utils::{PathFragmentConverter, user_home};
use blaze_util::system_properties;

#[test]
fn blaze_only_user_home_follows_the_flag() {
    assert!(system_properties::init_from_jvm_flags(&[
        "-Duser.home=/sp-made-up-home".to_string()
    ]));
    assert_eq!(user_home(), "/sp-made-up-home");
    assert_eq!(
        PathFragmentConverter
            .convert_path("~/foo")
            .get_path_string(),
        "/sp-made-up-home/foo"
    );
}
