//! Not a Java test. `JvmNetState::global()` reads the server's `-D` flags (the process's system
//! properties) where ProxyHelper calls `System.getProperty` (ProxyHelper.java:104, :169, :174,
//! :186, :190), and ProxyHelper's `putIfAbsent` (ProxyHelper.java:384) writes into them.
//!
//! The values follow the oracle's probe cases pb and pd
//! (`~/.cache/blaze/work/server-5/probe-sysprop/oracle-record-http.txt` sha256
//! a361185b…, made by `scripts/server/sysprop-probe run-http oracle`): with
//! `-Dhttp.proxyHost/-Dhttp.proxyPort/-Dhttp.proxyUser/-Dhttp.proxyPassword` an http fetch goes
//! to the proxy with the flag credentials, and `-Dhttp.nonProxyHosts=localhost|127.*` sends a
//! fetch from 127.0.0.1 direct.
//!
//! The process's system properties are set once, so this binary holds only this test.

use std::collections::HashMap;

use blaze_repo_fetch::downloader::proxy_helper::ProxyHelper;
use blaze_repo_fetch::uri::JavaUri;
use blaze_util::system_properties;

#[test]
fn blaze_only_global_state_reads_the_proxy_flags() {
    let flags: Vec<String> = [
        "-Dhttp.proxyHost=127.0.0.1",
        "-Dhttp.proxyPort=3128",
        "-Dhttp.proxyUser=pu",
        "-Dhttp.proxyPassword=pw",
        "-Dhttp.nonProxyHosts=localhost|127.*",
    ]
    .iter()
    .map(|flag| flag.to_string())
    .collect();
    assert!(system_properties::init_from_jvm_flags(&flags));
    let helper = ProxyHelper::new(HashMap::new());

    let direct = helper
        .create_proxy_if_needed(&JavaUri::create("http://127.0.0.1:8080/pd.txt").unwrap())
        .unwrap();
    assert_eq!(direct.proxy_to_string(), "DIRECT");

    let proxied = helper
        .create_proxy_if_needed(&JavaUri::create("http://example.com/pb.txt").unwrap())
        .unwrap();
    assert_eq!(proxied.address().as_deref(), Some("127.0.0.1:3128"));
    assert_eq!(
        proxied.proxy_to_string(),
        "HTTP @ 127.0.0.1/<unresolved>:3128"
    );
    assert_eq!(proxied.username(), Some("pu"));
    assert_eq!(proxied.password(), Some("pw"));

    // The credentials enable Basic for tunneling: putIfAbsent of the empty list
    // (ProxyHelper.java:382-385), into the process's system properties.
    assert_eq!(
        system_properties::get("jdk.http.auth.tunneling.disabledSchemes").as_deref(),
        Some("")
    );
}
