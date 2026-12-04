//! `CertificateFactory.getInstance("X.509").generateCertificates(stream)` (the GDCH CA
//! certificate file of Bazel's Google credentials) against the JDK's verdicts, recorded from the
//! oracle's embedded JDK by `scripts/remote/cert-factory-probe`:
//!
//! - the files of `tests/data/jdk_cert_fixtures`, in `generate_certificates.jdk.tsv` (re-record
//!   it when `scripts/jdk-certs/generate.py` remakes the fixtures);
//! - the inputs of `tests/data/cert_factory_corpus` (one run of
//!   `scripts/remote/cert-factory/corpus.py`: framing, PKCS #7, certificate content, keys and
//!   extensions), in its `jdk.tsv`.
//!
//! Blaze reads the certificates with RustCrypto's `x509-cert`, `cms` and `pkcs1`, plus the JDK's
//! own checks on top (rulings of 2026-12-04, D17). Every input gets the JDK's verdict, count,
//! exception class and message, except the declared differences below. Blaze accepts nothing
//! the JDK rejects (ruling D17); each verdict difference is Blaze refusing what the JDK reads.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use blaze_remote::authandtls::certificate_factory::generate_certificates;

/// Inputs (a fixture's case, or a corpus input) where the JDK accepts and Blaze refuses, with
/// the reason (ruling D17, C3 to C8).
const VERDICT_DIFFERS: &[(&str, &str)] = &[
    // C3: DER only.
    (
        "direct_ber_length",
        "x509-cert reads DER only (the JDK reads BER indefinite lengths)",
    ),
    (
        "frame-ber-indefinite",
        "x509-cert reads DER only (the JDK reads BER indefinite lengths)",
    ),
    (
        "direct_non_minimal_length",
        "x509-cert reads DER only (the JDK reads non-minimal lengths)",
    ),
    (
        "cert-ext-bc-ca-0x01-critical",
        "der reads a DER BOOLEAN only (the JDK reads any non-zero byte as true)",
    ),
    // C4: INTEGERs.
    (
        "direct_serial_leading_zero",
        "der refuses a non-minimal INTEGER (the JDK reads it)",
    ),
    (
        "cert-serial-nonminimal",
        "der refuses a non-minimal INTEGER (the JDK reads it)",
    ),
    (
        "cert-serial-long",
        "x509-cert caps the serial number at 20 bytes (RFC 5280; the JDK has no cap)",
    ),
    (
        "cert-key-rsa-negative-modulus",
        "pkcs1 refuses a negative INTEGER (the JDK reads the magnitude, getPositiveBigInteger)",
    ),
    (
        "cert-ext-bc-negative-pathlen-critical",
        "x509-cert's pathLenConstraint is unsigned (the JDK reads a negative one)",
    ),
    // C5: times.
    (
        "cert-time-generalized-fraction",
        "der reads the RFC 5280 time forms only",
    ),
    (
        "cert-time-utc-no-seconds",
        "der reads the RFC 5280 time forms only",
    ),
    (
        "cert-time-utc-offset",
        "der reads the RFC 5280 time forms only",
    ),
    // C6: version.
    ("cert-version-4", "x509-cert's Version is v1 to v3"),
    // C7: string and name types.
    (
        "cn_general",
        "x509-cert has no GeneralString in a name (the JDK reads it)",
    ),
    (
        "cn_universal",
        "x509-cert has no UniversalString in a name (the JDK reads it)",
    ),
    (
        "cert-ext-san-dns-utf8-critical",
        "der refuses non-ASCII bytes in an IA5String (the JDK reads them)",
    ),
    (
        "cert-ext-san-x400-critical",
        "x509-cert's GeneralName has no x400Address (the JDK reads it)",
    ),
    // C8: trailing data.
    (
        "cert-tbs-trailing-inside",
        "x509-cert refuses bytes after the TBS's last field (the JDK ignores them)",
    ),
];

/// Inputs both refuse, with a different class or message (the library's text; GDCH shows
/// neither: every failure becomes "Error initiating transport with certificate stream.").
const TEXT_DIFFERS: &[&str] = &[
    "direct_inner_alg_empty_oid",
    "direct_name_attribute_empty_oid",
    "direct_time_second_60",
    "direct_v2_issuer_uid_bad_padding",
    "direct_v2_issuer_uid_empty",
    "cert-ext-bad-basic-constraints-critical",
    "cert-ext-bad-key-usage-critical",
    "cert-ext-bad-san-critical",
    "cert-ext-bc-trailing-critical",
    "cert-ext-san-uri-02-critical",
];

fn data(dir: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(dir)
}

/// The input's case: its file name without `.der` / `.root.pem` / `.pem`.
fn case_of(file: &str) -> &str {
    file.strip_suffix(".root.pem")
        .or_else(|| file.strip_suffix(".der"))
        .or_else(|| file.strip_suffix(".pem"))
        .unwrap_or(file)
}

fn verdict(content: &[u8]) -> String {
    match generate_certificates(content) {
        Ok(certificates) => format!("OK\t{}", certificates.len()),
        Err(e) => format!("ERR\t{}\t{}", e.class, e.message),
    }
}

/// Checks every input of `dir` against the JDK's verdicts in `dir/<recorded>`; returns the
/// number of inputs checked.
fn check_against_the_jdk(dir: &Path, recorded: &str) -> usize {
    let recorded = std::fs::read_to_string(dir.join(recorded)).expect("the recorded verdicts");
    let verdict_differs: HashMap<&str, &str> = VERDICT_DIFFERS.iter().copied().collect();
    let mut checked = 0;
    let mut failures = Vec::new();
    for line in recorded
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let (file, jdk) = line.split_once('\t').expect("<file>\\t<verdict>");
        let content = std::fs::read(dir.join(file)).expect(file);
        let blaze = verdict(&content);
        checked += 1;
        let case = case_of(file);
        let same_verdict = blaze.split('\t').next() == jdk.split('\t').next();
        if verdict_differs.contains_key(case) {
            if !(jdk.starts_with("OK") && blaze.starts_with("ERR")) {
                failures.push(format!(
                    "{file}: declared as a verdict difference (JDK accepts, Blaze refuses), but JDK {jdk} | Blaze {blaze}"
                ));
            }
            continue;
        }
        if TEXT_DIFFERS.contains(&case) {
            if !(same_verdict && jdk.starts_with("ERR")) {
                failures.push(format!("{file}: JDK {jdk} | Blaze {blaze}"));
            }
            continue;
        }
        if blaze != jdk {
            failures.push(format!("{file}: JDK {jdk} | Blaze {blaze}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    checked
}

#[test]
fn generate_certificates_matches_the_jdk_on_the_fixtures() {
    let checked =
        check_against_the_jdk(&data("jdk_cert_fixtures"), "generate_certificates.jdk.tsv");
    assert_eq!(checked, 129, "the recorded fixtures");
}

#[test]
fn generate_certificates_matches_the_jdk_on_the_corpus() {
    let checked = check_against_the_jdk(&data("cert_factory_corpus"), "jdk.tsv");
    assert_eq!(checked, 118, "the recorded corpus");
}
