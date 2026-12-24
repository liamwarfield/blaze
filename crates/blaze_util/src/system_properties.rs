//! The server JVM's system properties, as its `-D` flags set them before `main`.
//!
//! The JVM puts each `-Dname=value` of its command line (a bare `-Dname`: the empty string) into
//! its system properties before `main` runs. Bazel's own code reads some of them with
//! `System.getProperty` (BAZEL_TRACK_SOURCE_DIRECTORIES, TrackSourceDirectoriesFlag.java:29, among
//! them) and sets one, `jdk.http.auth.tunneling.disabledSchemes`, only if it is absent
//! (ProxyHelper.java:384).
//!
//! What the oracle shows for one property (the F3 probe record,
//! `~/.cache/blaze/work/server-5/probe-track/oracle-record.txt` sha256
//! 1b0bef697016dda58231e6eecfe8519dcd4c5ea92709fa0cbbd16e15e093b53a, seven builds with
//! `--host_jvm_args=-DBAZEL_TRACK_SOURCE_DIRECTORIES...`): of two flags for it the last one wins,
//! and the bare flag behaves as the empty value does (the default), alone and after `=0`. The map
//! applies that to every name.
//!
//! Left out: the JVM also takes `-D` options from its option variables in the environment
//! (`_JAVA_OPTIONS`, `JDK_JAVA_OPTIONS`, `JAVA_TOOL_OPTIONS`). The client unsets all three before
//! it starts the server (blaze.cc:1366, PrepareEnvironmentForJvm), and Bazel's code sets no system
//! property but the one above (grep at the pin of `System.setProperty`, `System.setProperties`
//! and `getProperties().put*` under src/main/java: ProxyHelper.java:384 only), so nothing else is
//! read here.
//!
//! The map holds only what the `-D` flags and [`put_if_absent`] put there. A property the JVM
//! sets itself (`user.name`, `user.home`, `java.io.tmpdir`, `os.name`, `os.arch` and the others)
//! is in the map only when a flag gave it a value; the JVM lets a flag replace each of those five
//! (server-5's JDK record on the oracle's embedded JDK,
//! `~/.cache/blaze/work/server-5/jdk-props/summary.txt` sha256
//! ecb67479c559a46ca433a73986749f70fe42f02ebfc245a1f3d93037a9b5d43a). Without the flag [`get`]
//! gives `None` where `System.getProperty` gives the system's value, so a reader of such a
//! property reads the map first and supplies the system's own value itself when it is unset.
//!
//! PORT: Blaze has no JVM. The server's start (blaze_runtime `runtime::configure_from_jvm_flags`)
//! fills the map once per process from the flags the client gave the server's command line.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// The properties of one process: those the `-D` flags set, and those set later only if absent.
#[derive(Default)]
struct SystemProperties {
    /// `-Dname[=value]` of the JVM flags; the last flag for a name wins.
    from_flags: HashMap<String, String>,
    /// Properties set with `putIfAbsent` after the start, under names no flag set.
    put_later: Mutex<HashMap<String, String>>,
}

impl SystemProperties {
    /// The properties the JVM flags set: every `-Dname=value` (split at the first `=`) or bare
    /// `-Dname` (the empty value); other flags are not properties.
    fn from_jvm_flags(jvm_flags: &[String]) -> SystemProperties {
        let mut from_flags = HashMap::new();
        for flag in jvm_flags {
            if let Some(property) = flag.strip_prefix("-D") {
                let (name, value) = property.split_once('=').unwrap_or((property, ""));
                from_flags.insert(name.to_owned(), value.to_owned());
            }
        }
        SystemProperties {
            from_flags,
            put_later: Mutex::new(HashMap::new()),
        }
    }

    fn get(&self, name: &str) -> Option<String> {
        if let Some(value) = self.from_flags.get(name) {
            return Some(value.clone());
        }
        self.put_later.lock().unwrap().get(name).cloned()
    }

    fn put_if_absent(&self, name: &str, value: &str) {
        if self.from_flags.contains_key(name) {
            return;
        }
        self.put_later
            .lock()
            .unwrap()
            .entry(name.to_owned())
            .or_insert_with(|| value.to_owned());
    }
}

/// The process's properties: set once, by [`init_from_jvm_flags`] or by the first read before it
/// (which fixes the empty set).
static PROPERTIES: OnceLock<SystemProperties> = OnceLock::new();

fn properties() -> &'static SystemProperties {
    PROPERTIES.get_or_init(SystemProperties::default)
}

/// Sets the process's properties from the JVM flags (the arguments of the server's command line
/// before `-jar`). The first call wins and returns true. It returns false when the properties
/// were already fixed, by an earlier call or by a read before it: the JVM sets its properties
/// before any code reads one, so the caller treats false as a bug.
pub fn init_from_jvm_flags(jvm_flags: &[String]) -> bool {
    PROPERTIES
        .set(SystemProperties::from_jvm_flags(jvm_flags))
        .is_ok()
}

/// `System.getProperty(name)`: the property's value, or `None` when it is not set.
// Java (JDK 25.0.1): java/lang/System.java:741 System.getProperty
pub fn get(name: &str) -> Option<String> {
    properties().get(name)
}

/// `System.getProperty(name, default)`: the property's value, or `default` when it is not set.
// Java (JDK 25.0.1): java/lang/System.java:763 System.getProperty
pub fn get_or(name: &str, default: &str) -> String {
    get(name).unwrap_or_else(|| default.to_owned())
}

/// `System.getProperties().putIfAbsent(name, value)`: sets the property unless it is set.
// Java (JDK 25.0.1): java/util/Properties.java:1474 Properties.putIfAbsent
pub fn put_if_absent(name: &str, value: &str) {
    properties().put_if_absent(name, value)
}

#[cfg(test)]
mod tests {
    use super::SystemProperties;

    fn properties(flags: &[&str]) -> SystemProperties {
        let flags: Vec<String> = flags.iter().map(|flag| flag.to_string()).collect();
        SystemProperties::from_jvm_flags(&flags)
    }

    /// Not a Java test. The values the JVM flags give one property, for the seven cases of the F3
    /// probe record (see the module note), and for flags that only start with its name.
    #[test]
    fn blaze_only_the_last_flag_for_a_name_wins() {
        let name = "BAZEL_TRACK_SOURCE_DIRECTORIES";
        let zero = "-DBAZEL_TRACK_SOURCE_DIRECTORIES=0";
        let one = "-DBAZEL_TRACK_SOURCE_DIRECTORIES=1";
        let bare = "-DBAZEL_TRACK_SOURCE_DIRECTORIES";
        let other = "-DBAZEL_TRACK_SOURCE_DIRECTORIESX=1";
        assert_eq!(None, properties(&[]).get(name));
        assert_eq!(None, properties(&["-Xmx1g", "-Dfoo=0"]).get(name));
        assert_eq!(Some("0".to_owned()), properties(&[zero]).get(name));
        assert_eq!(Some("1".to_owned()), properties(&[one]).get(name));
        assert_eq!(Some("0".to_owned()), properties(&[one, zero]).get(name));
        assert_eq!(Some(String::new()), properties(&[bare]).get(name));
        assert_eq!(Some("1".to_owned()), properties(&[zero, one]).get(name));
        assert_eq!(Some(String::new()), properties(&[zero, bare]).get(name));
        assert_eq!(None, properties(&[other]).get(name));
        assert_eq!(Some("0".to_owned()), properties(&[zero, other]).get(name));
    }

    /// Not a Java test. Flags that are not `-D` set no property; each `-D` flag sets its own name.
    #[test]
    fn blaze_only_only_d_flags_set_properties() {
        let properties = properties(&[
            "--add-opens=java.base/java.lang=ALL-UNNAMED",
            "-Xverify:none",
            "-Dfile.encoding=ISO-8859-1",
            "-Dbazel.DigestFunction=SHA1",
        ]);
        assert_eq!(
            Some("ISO-8859-1".to_owned()),
            properties.get("file.encoding")
        );
        assert_eq!(
            Some("SHA1".to_owned()),
            properties.get("bazel.DigestFunction")
        );
        assert_eq!(None, properties.get("Xverify:none"));
        assert_eq!(None, properties.get("-add-opens"));
    }

    /// Not a Java test. `putIfAbsent` (ProxyHelper.java:384) sets a property no flag set, keeps
    /// the first value it set, and never replaces a flag's value.
    #[test]
    fn blaze_only_put_if_absent_keeps_a_flag_and_the_first_value() {
        let name = "jdk.http.auth.tunneling.disabledSchemes";
        let properties = properties(&[]);
        properties.put_if_absent(name, "");
        properties.put_if_absent(name, "Basic");
        assert_eq!(Some(String::new()), properties.get(name));

        let flagged = self::properties(&["-Djdk.http.auth.tunneling.disabledSchemes=Basic"]);
        flagged.put_if_absent(name, "");
        assert_eq!(Some("Basic".to_owned()), flagged.get(name));
    }
}
