//! Not a Java test. A `-Djdk.http.auth.tunneling.disabledSchemes=Basic` flag of the server is
//! kept when ProxyHelper sees proxy credentials: its `putIfAbsent` (ProxyHelper.java:384) does
//! not replace a set property. As in the oracle's probe case pf
//! (`~/.cache/blaze/work/server-5/probe-sysprop/oracle-record.txt` sha256 66591d1b…: with the
//! flag, no CONNECT carries Basic credentials).
//!
//! The process's system properties are set once, so this binary holds only this test.

use std::collections::HashMap;

use blaze_repo_fetch::downloader::proxy_helper::ProxyHelper;
use blaze_repo_fetch::uri::JavaUri;
use blaze_util::system_properties;

#[test]
fn blaze_only_disabled_schemes_flag_survives_the_proxy_credentials() {
    let flags: Vec<String> = [
        "-Dhttps.proxyHost=127.0.0.1",
        "-Dhttps.proxyPort=3128",
        "-Dhttps.proxyUser=pu",
        "-Dhttps.proxyPassword=pw",
        "-Djdk.http.auth.tunneling.disabledSchemes=Basic",
    ]
    .iter()
    .map(|flag| flag.to_string())
    .collect();
    assert!(system_properties::init_from_jvm_flags(&flags));

    let proxied = ProxyHelper::new(HashMap::new())
        .create_proxy_if_needed(&JavaUri::create("https://example.com/pf.txt").unwrap())
        .unwrap();
    assert_eq!(proxied.address().as_deref(), Some("127.0.0.1:3128"));
    assert_eq!(proxied.username(), Some("pu"));
    assert_eq!(
        system_properties::get("jdk.http.auth.tunneling.disabledSchemes").as_deref(),
        Some("Basic")
    );
}
