//! `Fingerprint.addPath`, which Java defines on `Fingerprint` itself.
//!
//! # Strings in action keys
//!
//! Every string that reaches a `Fingerprint` in this crate (arguments, environment, execution
//! info, paths, file contents, labels, mnemonics) is hashed with `Fingerprint::add_string` or a
//! helper built on it, exactly where Java calls `addString`. The invariant that makes this equal
//! to Java is the string model of decisions.md 2026-11-18 "Strings": strings reaching these sites
//! are internal-form (`blaze_util::string_encoding`: one char `<= U+00FF` per byte), as the Java
//! strings at the same sites are. A caller that holds real Unicode (text from a proto or JSON)
//! converts with `string_encoding::unicode_to_internal` where Java does, not here.
//!
//! `add_string` hashes the UTF-8 of the internal string, which is what Java's `addString` does
//! (the "double encoding" of each byte >= 0x80). Where Java takes the bytes or the length of an
//! internal string (file contents, the compression threshold, name length limits), the sites use
//! `string_encoding::latin1_encode` / `latin1_decode` and count `chars()`.
//! `tests/non_ascii_action_keys.rs` checks every site class against keys recorded from the
//! oracle.
//!
//! PORT: `Fingerprint` lives in blaze_util, below blaze_vfs (docs/research/06 §5.3: "Path methods
//! become an extension trait"). The extension lives here, where the action keys use it.

use blaze_util::Fingerprint;
use blaze_vfs::{Path, PathFragment};

/// `Fingerprint.addPath(Path)` / `addPath(PathFragment)`.
pub trait FingerprintPathExt {
    // Java: com/google/devtools/build/lib/util/Fingerprint.java:258 Fingerprint.addPath
    fn add_path(&mut self, input: &Path) -> &mut Self;
    // Java: com/google/devtools/build/lib/util/Fingerprint.java:264 Fingerprint.addPath
    fn add_path_fragment(&mut self, input: &PathFragment) -> &mut Self;
}

impl FingerprintPathExt for Fingerprint {
    // Invariant: path strings are internal strings (`blaze_util::string_encoding`), as in Java
    // (`addString(input.getPathString())`); see `Fingerprint::add_string`.
    fn add_path(&mut self, input: &Path) -> &mut Self {
        self.add_string(input.get_path_string())
    }

    fn add_path_fragment(&mut self, input: &PathFragment) -> &mut Self {
        self.add_string(input.get_path_string())
    }
}

/// `Fingerprint.addPaths(Collection<PathFragment>)`.
// Java: com/google/devtools/build/lib/util/Fingerprint.java:316 Fingerprint.addPaths
pub fn add_paths(fp: &mut Fingerprint, inputs: &[PathFragment]) {
    fp.add_int(inputs.len() as i32);
    for input in inputs {
        fp.add_path_fragment(input);
    }
}

#[cfg(test)]
mod tests {
    // The two tests of the JUnit class FingerprintTest that use `addPath`/`addPaths`; the other
    // ten are in blaze_util/src/fingerprint.rs.

    use super::*;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem};
    use std::sync::Arc;

    // Java: src/test/java/com/google/devtools/build/lib/util/FingerprintTest.java:122 FingerprintTest.addPath
    #[test]
    fn add_path() {
        let pf = PathFragment::create("/etc/pwd");
        assert_eq!(
            Fingerprint::new()
                .add_path_fragment(&pf)
                .hex_digest_and_reset(),
            "0b229115c2da46773ff38528420b922488dd564ddb3c0c861fb1c77ae8525f9b"
        );
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let p = fs.get_path_fragment(&pf);
        assert_eq!(
            Fingerprint::new().add_path(&p).hex_digest_and_reset(),
            "0b229115c2da46773ff38528420b922488dd564ddb3c0c861fb1c77ae8525f9b"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/FingerprintTest.java:155 FingerprintTest.testReusableAfterReset
    #[test]
    fn test_reusable_after_reset() {
        let mut fp = Fingerprint::new();
        let f1 = convoluted_fingerprint_and_reset(&mut fp);
        let f2 = convoluted_fingerprint_and_reset(&mut fp);
        assert_eq!(f1, f2);
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/FingerprintTest.java:162 FingerprintTest.convolutedFingerprintAndReset
    fn convoluted_fingerprint_and_reset(fingerprint: &mut Fingerprint) -> String {
        fingerprint
            .add_boolean(false)
            .add_bytes(&[0u8; 10])
            // `addBytes(new byte[10], 0, 5)`
            .add_bytes(&[0u8; 10][0..5])
            .add_int(20)
            .add_long(30)
            .add_nullable_boolean(None)
            .add_nullable_int(None)
            .add_nullable_string(None)
            .add_path_fragment(&PathFragment::create("/foo/bar"));
        add_paths(fingerprint, &[PathFragment::create("/foo/bar")]);
        // `UUID.fromString("12345678-1234-1234-1234-1234567890ab")`: the most significant
        // bits are the first three groups, the least significant the last two.
        fingerprint
            .add_string("baz")
            .add_uuid(
                0x1234_1234_5678_90ab_u64 as i64,
                0x1234_5678_1234_1234_u64 as i64,
            )
            .hex_digest_and_reset()
    }
}
