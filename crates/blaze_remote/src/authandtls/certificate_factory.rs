//! `CertificateFactory.getInstance("X.509").generateCertificates(stream)`: what Bazel's Google
//! credentials (GDCH's CA certificate file) read through `NetHttpTransport.Builder
//! .trustCertificatesFromStream`.
//!
//! The stream is cut into blocks as the JDK's `X509Factory` cuts it (`readOneBlock`: a BER block
//! that starts with a SEQUENCE tag, else a PEM record decoded with the basic Base64 decoder),
//! ported here; the first block is tried as PKCS #7 (`new PKCS7(data)`) and, when it is not one,
//! every block is an X.509 certificate (`X509CertImpl`). The certificates and the PKCS #7
//! `SignedData` are parsed by RustCrypto's `x509-cert` and `cms` (root's ruling of 2026-12-04:
//! no hand-written certificate parser), with the JDK's own check that the outer and the inner
//! signature algorithms are the same. Where the libraries and the JDK disagree on an input, the
//! disagreement is measured by `scripts/remote/cert-factory-probe` and listed in the review
//! response (declared differences).
// Java: sun/security/provider/X509Factory.java:356 X509Factory.engineGenerateCertificates

use der::{Decode, Encode, Tagged};
use x509_cert::Certificate;

/// A `CertificateException` of `generateCertificates` (or its subclass
/// `CertificateParsingException`): the class and the message (`getMessage()`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateException {
    pub class: &'static str,
    pub message: String,
}

pub const CERTIFICATE_EXCEPTION: &str = "java.security.cert.CertificateException";
pub const CERTIFICATE_PARSING_EXCEPTION: &str = "java.security.cert.CertificateParsingException";

impl CertificateException {
    fn new(message: impl Into<String>) -> CertificateException {
        CertificateException {
            class: CERTIFICATE_EXCEPTION,
            message: message.into(),
        }
    }

    fn parsing(message: impl Into<String>) -> CertificateException {
        CertificateException {
            class: CERTIFICATE_PARSING_EXCEPTION,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CertificateException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for CertificateException {}

/// An `IOException` of the block reader, with the text of its `toString()` (`java.io
/// .IOException: <message>`, or the exception's own class for `EOFException`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct IoException {
    class: &'static str,
    message: String,
}

impl IoException {
    fn io(message: impl Into<String>) -> IoException {
        IoException {
            class: "java.io.IOException",
            message: message.into(),
        }
    }

    fn eof(message: impl Into<String>) -> IoException {
        IoException {
            class: "java.io.EOFException",
            message: message.into(),
        }
    }

    fn to_java_string(&self) -> String {
        format!("{}: {}", self.class, self.message)
    }
}

/// `generateCertificates(new ByteArrayInputStream(content))`.
// Java: sun/security/provider/X509Factory.java:356 X509Factory.engineGenerateCertificates
pub fn generate_certificates(content: &[u8]) -> Result<Vec<Certificate>, CertificateException> {
    // catch (IOException ioe) { throw new CertificateException(ioe); }: the message is the
    // cause's toString().
    parse_x509_or_pkcs7_cert(content).map_err(|e| match e {
        ParseError::Io(ioe) => CertificateException::new(ioe.to_java_string()),
        ParseError::Certificate(ce) => ce,
    })
}

enum ParseError {
    Io(IoException),
    Certificate(CertificateException),
}

impl From<IoException> for ParseError {
    fn from(e: IoException) -> ParseError {
        ParseError::Io(e)
    }
}

/// The input stream: the bytes and the read position.
struct Input<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Input<'_> {
    /// `read()`: the next byte, or -1 at the end.
    fn read(&mut self) -> i32 {
        match self.bytes.get(self.pos) {
            Some(&b) => {
                self.pos += 1;
                i32::from(b)
            }
            None => -1,
        }
    }
}

// Java: sun/security/provider/X509Factory.java:438 X509Factory.parseX509orPKCS7Cert
fn parse_x509_or_pkcs7_cert(content: &[u8]) -> Result<Vec<Certificate>, ParseError> {
    let mut is = Input {
        bytes: content,
        pos: 0,
    };
    // An input with no bytes at all gives no certificates and no error (X509Factory.java:446).
    if content.is_empty() {
        return Ok(Vec::new());
    }
    let Some(mut data) = read_one_block(&mut is)? else {
        // Bytes were there, yet not one block could be read from them (X509Factory.java:458).
        return Err(ParseError::Certificate(CertificateException::new(
            "No certificate data found",
        )));
    };
    if let Some(certs) = pkcs7_certificates(&data) {
        // A PKCS #7 block may hold no certificates; that is an empty result, not an error.
        return Ok(certs);
    }
    // catch (ParsingException e): every block is a certificate.
    let mut coll = Vec::new();
    loop {
        coll.push(x509_cert_impl(&data).map_err(ParseError::Certificate)?);
        match read_one_block(&mut is)? {
            Some(next) => data = next,
            None => break,
        }
    }
    Ok(coll)
}

/// `new PKCS7(data).getCertificates()`: `None` is the `ParsingException` (not a PKCS #7 block of
/// a type the JDK reads), `Some` the certificates (none when the block has none).
///
/// PORT: of the content types `PKCS7.parse` reads, `signedData` (RFC 5652, through `cms`) and
/// the Netscape certificate sequence are read; the JDK 1.1 "old" signed data
/// (`1.2.840.1113549.1.7.2`) is not, and falls back to the certificate parse like an unknown
/// type (a declared difference).
// Java: sun/security/pkcs/PKCS7.java:103 PKCS7.<init>
// Java: sun/security/pkcs/PKCS7.java:148 PKCS7.parse
fn pkcs7_certificates(data: &[u8]) -> Option<Vec<Certificate>> {
    use cms::content_info::ContentInfo;
    use cms::signed_data::{CertificateSet, SignedData};
    const SIGNED_DATA: der::asn1::ObjectIdentifier =
        der::asn1::ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2");
    const NETSCAPE_CERT_SEQUENCE: der::asn1::ObjectIdentifier =
        der::asn1::ObjectIdentifier::new_unwrap("2.16.840.1.113730.2.5");
    let block = ContentInfo::from_der(data).ok()?;
    if block.content_type == SIGNED_DATA {
        let signed_data: SignedData = block.content.decode_as().ok()?;
        let Some(CertificateSet(set)) = signed_data.certificates else {
            return Some(Vec::new());
        };
        // The certificates as encoded: the [0] element of the SignedData.
        let raw_signed_data = split_elements(block.content.value()).ok()?;
        let raw_certificates = raw_signed_data
            .iter()
            .find(|e| {
                e.tag().class() == der::Class::ContextSpecific
                    && e.tag().number() == der::TagNumber::N0
            })
            .map(|e| split_elements(e.value()))
            .transpose()
            .ok()??;
        let mut certs = Vec::new();
        for (choice, raw) in set.into_vec().into_iter().zip(raw_certificates) {
            match choice {
                cms::cert::CertificateChoices::Certificate(cert) => {
                    check_certificate(&cert, &raw.to_der().ok()?).ok()?;
                    certs.push(cert)
                }
                // PKCS7.parseSignedData reads every element of the set as an X.509
                // certificate: another choice fails it.
                cms::cert::CertificateChoices::Other(_) => return None,
            }
        }
        return Some(certs);
    }
    if block.content_type == NETSCAPE_CERT_SEQUENCE {
        // parseNetscapeCertChain: a SEQUENCE of certificates.
        let certs: Vec<Certificate> = block.content.decode_as().ok()?;
        let raw_certificates = split_elements(block.content.value()).ok()?;
        for (cert, raw) in certs.iter().zip(raw_certificates) {
            check_certificate(cert, &raw.to_der().ok()?).ok()?;
        }
        return Some(certs);
    }
    None
}

/// `new X509CertImpl(data)`: the certificate, or the `CertificateException` of its parse
/// (`"Unable to initialize, " + e` for an `IOException` of the outer structure, the
/// `CertificateParsingException` of `X509CertInfo`).
// Java: sun/security/x509/X509CertImpl.java:141 X509CertImpl.<init>
// Java: sun/security/x509/X509CertImpl.java:1384 X509CertImpl.parse
fn x509_cert_impl(data: &[u8]) -> Result<Certificate, CertificateException> {
    check_signed_structure(data)?;
    let cert = Certificate::from_der(data).map_err(|e| {
        // PORT: the parse error is the library's, not the JDK's text.
        CertificateException::new(format!("Unable to initialize, java.io.IOException: {e}"))
    })?;
    check_certificate(&cert, data)?;
    Ok(cert)
}

/// The outer structure as `X509CertImpl.parse` reads it before `X509CertInfo`: a SEQUENCE of
/// exactly three values (`Too short` when one is missing, `signed overrun` when more follow),
/// the signed fields a SEQUENCE, the outer algorithm (`AlgorithmId.parse`: a SEQUENCE, NULL
/// parameters empty) and the signature a non-empty BIT STRING. The values themselves are read
/// by the library (its text where an encoding is malformed).
// Java: sun/security/x509/X509CertImpl.java:1384 X509CertImpl.parse
// Java: sun/security/x509/AlgorithmId.java:387 AlgorithmId.parse
// Java: sun/security/util/DerValue.java:728 DerValue.getBitString
fn check_signed_structure(data: &[u8]) -> Result<(), CertificateException> {
    use der::Reader;
    let unable = |message: String| {
        CertificateException::new(format!(
            "Unable to initialize, java.io.IOException: {message}"
        ))
    };
    let library = |e: der::Error| unable(e.to_string());
    // new DerValue(certData)
    if data.len() < 2 {
        return Err(unable("Too short".to_string()));
    }
    let val = der::Any::from_der(data).map_err(library)?;
    if val.tag() != der::Tag::Sequence {
        return Err(CertificateException::parsing(
            "invalid DER-encoded certificate data",
        ));
    }
    let mut reader = der::SliceReader::new(val.value()).map_err(library)?;
    let mut seq = Vec::with_capacity(3);
    for _ in 0..3 {
        // DerValue(buf, offset, len, ...): fewer than two bytes left is "Too short".
        if u32::from(reader.remaining_len()) < 2 {
            return Err(unable("Too short".to_string()));
        }
        seq.push(der::Any::decode(&mut reader).map_err(library)?);
    }
    let available = u32::from(reader.remaining_len());
    if available != 0 {
        return Err(CertificateException::parsing(format!(
            "signed overrun, bytes = {available}"
        )));
    }
    if seq[0].tag() != der::Tag::Sequence {
        return Err(CertificateException::parsing("signed fields invalid"));
    }
    // algId = AlgorithmId.parse(seq[1])
    if seq[1].tag() != der::Tag::Sequence {
        return Err(unable("algid parse error, not a sequence".to_string()));
    }
    let algorithm =
        x509_cert::spki::AlgorithmIdentifierOwned::from_der(&seq[1].to_der().map_err(library)?)
            .map_err(library)?;
    check_algorithm_id(&algorithm).map_err(unable)?;
    // signature = seq[2].getBitString()
    let tag = seq[2].tag();
    if tag != der::Tag::BitString {
        // DerValue.tag is a Java byte.
        return Err(unable(format!(
            "DerValue.getBitString, not a bit string {}",
            u8::from(tag) as i8
        )));
    }
    if seq[2].value().is_empty() {
        return Err(unable(
            "Invalid encoding: zero length bit string".to_string(),
        ));
    }
    Ok(())
}

/// The JDK's checks of a certificate the library parsed, in the JDK's order: those of
/// `X509CertInfo.parse` (`CertificateParsingException`; an `IOException` there is wrapped as
/// `new CertificateParsingException(e)`), then the match of the outer and inner signature
/// algorithms (`X509CertImpl.parse`).
// Java: sun/security/x509/X509CertInfo.java X509CertInfo.parse
// Java: sun/security/x509/X509CertImpl.java:1384 X509CertImpl.parse
///
/// `encoded` is the certificate as read (the fields after the public key are walked in the
/// encoding's order, which the library's re-encoding would normalize).
fn check_certificate(cert: &Certificate, encoded: &[u8]) -> Result<(), CertificateException> {
    let io_in_info =
        |message: &str| CertificateException::parsing(format!("java.io.IOException: {message}"));
    let tbs = &cert.tbs_certificate;
    // CertificateAlgorithmId: AlgorithmId.parse.
    check_algorithm_id(&tbs.signature).map_err(|m| io_in_info(&m))?;
    // X509CertInfo.java:340
    if tbs.issuer.0.is_empty() {
        return Err(CertificateException::parsing(
            "Empty issuer DN not allowed in X509Certificates",
        ));
    }
    // X509CertInfo.java:350
    let v1 = tbs.version == x509_cert::Version::V1;
    if v1 && tbs.subject.0.is_empty() {
        return Err(CertificateException::parsing(
            "Empty subject DN not allowed in v1 certificate",
        ));
    }
    // X509CertInfo.java:358: CertificateX509Key → X509Key.parse → AlgorithmId.parse, then the
    // key factory of the algorithm (buildX509Key).
    check_algorithm_id(&tbs.subject_public_key_info.algorithm).map_err(|m| io_in_info(&m))?;
    check_subject_key(&tbs.subject_public_key_info).map_err(|m| {
        io_in_info(&format!(
            "subject key, java.security.InvalidKeyException: {m}"
        ))
    })?;
    // The fields after the public key, as X509CertInfo.parse reads them from the encoding.
    let fields = tbs_elements(encoded)?;
    let mut rest = fields.as_slice();
    if rest.is_empty() {
        return check_outer(cert);
    }
    // Anything after the public key is refused in a version 1 certificate.
    if v1 {
        return Err(CertificateException::parsing(
            "no more data allowed for version 1 certificate",
        ));
    }
    let is_context = |any: &der::Any, number: u8| {
        any.tag().class() == der::Class::ContextSpecific
            && any.tag().number() == der::TagNumber::new(number)
    };
    // [1] issuerUniqueID, optional.
    if is_context(&rest[0], 1) {
        rest = &rest[1..];
        if rest.is_empty() {
            return check_outer(cert);
        }
    }
    // [2] subjectUniqueID, optional.
    if is_context(&rest[0], 2) {
        rest = &rest[1..];
        if rest.is_empty() {
            return check_outer(cert);
        }
    }
    // [3] extensions, which need a v3 certificate.
    if tbs.version != x509_cert::Version::V3 {
        return Err(CertificateException::parsing(
            "Extensions not allowed in v2 certificate",
        ));
    }
    if rest[0].tag().is_constructed() && is_context(&rest[0], 3) {
        // CertificateExtensions: each extension by its id, in the encoding's order; a known
        // extension whose value does not decode is refused when critical and dropped (not kept,
        // so not a duplicate either) when not; the same one twice is refused.
        let mut seen = std::collections::HashSet::new();
        for extension in tbs.extensions.iter().flatten() {
            if let Err(e) = decode_known_extension(extension) {
                if !extension.critical {
                    continue;
                }
                // PORT: a decode error of the library has the library's text, not the JDK's.
                return Err(io_in_info(&e));
            }
            if !seen.insert(extension.extn_id) {
                return Err(io_in_info("Duplicate extensions not allowed"));
            }
        }
    }
    // The subject and extension checks of X509CertInfo.java (verifyCert).
    verify_cert(tbs)?;
    check_outer(cert)
}

/// `X509CertInfo.verifyCert(subject, extensions)`: an empty subject needs a critical, non-empty
/// SubjectAlternativeName extension (RFC 5280).
// Java: sun/security/x509/X509CertInfo.java X509CertInfo.verifyCert
fn verify_cert(tbs: &x509_cert::TbsCertificate) -> Result<(), CertificateException> {
    use x509_cert::ext::pkix::SubjectAltName;
    if !tbs.subject.0.is_empty() {
        return Ok(());
    }
    let Some(extensions) = &tbs.extensions else {
        return Err(CertificateException::parsing(
            "X.509 Certificate is incomplete: subject field is empty, and certificate has no extensions",
        ));
    };
    const SUBJECT_ALT_NAME: der::asn1::ObjectIdentifier =
        der::asn1::ObjectIdentifier::new_unwrap("2.5.29.17");
    // extensions.getExtension(NAME): an extension that did not decode was not kept.
    let Some((extension, names)) = extensions
        .iter()
        .filter(|e| e.extn_id == SUBJECT_ALT_NAME)
        .find_map(|e| {
            SubjectAltName::from_der(e.extn_value.as_bytes())
                .ok()
                .filter(|names| check_general_names(&names.0).is_ok())
                .map(|names| (e, names.0))
        })
    else {
        return Err(CertificateException::parsing(
            "X.509 Certificate is incomplete: subject field is empty, and SubjectAlternativeName extension is absent",
        ));
    };
    if names.is_empty() {
        return Err(CertificateException::parsing(
            "X.509 Certificate is incomplete: subject field is empty, and SubjectAlternativeName extension is empty",
        ));
    }
    if !extension.critical {
        return Err(CertificateException::parsing(
            "X.509 Certificate is incomplete: SubjectAlternativeName extension MUST be marked critical when subject field is empty",
        ));
    }
    Ok(())
}

/// The elements of a constructed value's contents, each as encoded.
fn split_elements(value: &[u8]) -> der::Result<Vec<der::Any>> {
    use der::Reader;
    let mut reader = der::SliceReader::new(value)?;
    let mut elements = Vec::new();
    while !reader.is_finished() {
        elements.push(der::Any::decode(&mut reader)?);
    }
    Ok(elements)
}

/// The elements of the TBSCertificate of the encoded certificate after the public key.
fn tbs_elements(encoded: &[u8]) -> Result<Vec<der::Any>, CertificateException> {
    let unable = |e: der::Error| {
        CertificateException::new(format!("Unable to initialize, java.io.IOException: {e}"))
    };
    let certificate = der::Any::from_der(encoded).map_err(unable)?;
    let outer = split_elements(certificate.value()).map_err(unable)?;
    let tbs = outer
        .first()
        .ok_or_else(|| CertificateException::new("Unable to initialize, signed fields invalid"))?;
    let elements = split_elements(tbs.value()).map_err(unable)?;
    // [0] version (when present), serial, signature, issuer, validity, subject, public key.
    let skip = if elements.first().is_some_and(|e| {
        e.tag().class() == der::Class::ContextSpecific && e.tag().number() == der::TagNumber::N0
    }) {
        7
    } else {
        6
    };
    Ok(elements.into_iter().skip(skip).collect())
}

/// `AlgorithmId.parse`: NULL parameters must be empty (`IOException("invalid NULL")`), and
/// other parameters are decoded by the algorithm's `AlgorithmParameters` (`decodeParams`): for
/// EC, `ECParameters.engineInit` reads a named curve the JDK knows.
// Java: sun/security/x509/AlgorithmId.java:387 AlgorithmId.parse
// Java: sun/security/x509/AlgorithmId.java:136 AlgorithmId.decodeParams
// PORT: of the JDK's AlgorithmParameters, only EC's is ported (ruling D17); the others (DSA,
// RSASSA-PSS, DiffieHellman, ...) are not decoded here.
fn check_algorithm_id(algorithm: &x509_cert::spki::AlgorithmIdentifierOwned) -> Result<(), String> {
    let Some(parameters) = &algorithm.parameters else {
        return Ok(());
    };
    if parameters.tag() == der::Tag::Null {
        if !parameters.value().is_empty() {
            return Err("invalid NULL".to_string());
        }
        // NULL parameters are none (not decoded).
        return Ok(());
    }
    if algorithm.oid == EC_PUBLIC_KEY {
        ec_parameters_engine_init(parameters)?;
    }
    Ok(())
}

/// `rsaEncryption`, `RSASSA-PSS` and `id-ecPublicKey`: the key algorithms with a key factory
/// that this port checks (`KeyFactory.getInstance(algid.getName())`).
const RSA_ENCRYPTION: der::asn1::ObjectIdentifier =
    der::asn1::ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const RSASSA_PSS: der::asn1::ObjectIdentifier =
    der::asn1::ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.10");
const EC_PUBLIC_KEY: der::asn1::ObjectIdentifier =
    der::asn1::ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");

/// The named curves of the JDK (`CurveDB`), recorded from the oracle's JDK.
const JDK_EC_CURVES: &str = include_str!("jdk_ec_curves.tsv");

/// `CurveDB.lookup(oid)`: the curve's field size, or `None` for a curve the JDK does not know.
// Java: sun/security/util/CurveDB.java:62 CurveDB.lookup
fn jdk_curve_field_size(oid: &der::asn1::ObjectIdentifier) -> Option<u32> {
    let oid = oid.to_string();
    JDK_EC_CURVES
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
        .find(|(curve, _)| *curve == oid)
        .and_then(|(_, size)| size.parse().ok())
}

/// `ECParameters.engineInit(params)`: a named curve the JDK knows; explicit parameters are
/// refused.
// Java: sun/security/util/ECParameters.java ECParameters.engineInit
fn ec_parameters_engine_init(parameters: &der::Any) -> Result<u32, String> {
    if parameters.tag() != der::Tag::ObjectIdentifier {
        return Err("Only named ECParameters supported".to_string());
    }
    let oid: der::asn1::ObjectIdentifier = parameters.decode_as().map_err(|e| e.to_string())?;
    jdk_curve_field_size(&oid).ok_or_else(|| format!("Unknown named curve: {oid}"))
}

/// `X509Key.buildX509Key`: the key factory of the key's algorithm reads the key, and its
/// `InvalidKeyException` (the message returned here) refuses the certificate. RSA keys are read
/// by RustCrypto's `pkcs1` (ruling D17) with the RSA key factory's checks; EC keys as
/// `ECPublicKeyImpl.parseKeyBits` reads them. Other algorithms are not checked.
// Java: sun/security/x509/X509Key.java X509Key.buildX509Key
// PORT: of the JDK's key factories, RSA (RSA, RSASSA-PSS) and EC are ported (ruling D17); the
// others (DSA, EdDSA, XDH, DH, ML-DSA, ML-KEM) are not checked here, and RSASSA-PSS key
// parameters are not read (RSAUtil.getTypeAndParamSpec).
fn check_subject_key(spki: &x509_cert::spki::SubjectPublicKeyInfoOwned) -> Result<(), String> {
    let bits = spki.subject_public_key.raw_bytes();
    if spki.algorithm.oid == RSA_ENCRYPTION || spki.algorithm.oid == RSASSA_PSS {
        check_rsa_public_key(bits)
    } else if spki.algorithm.oid == EC_PUBLIC_KEY {
        check_ec_public_key(spki.algorithm.parameters.as_ref(), bits)
    } else {
        Ok(())
    }
}

/// `new RSAPublicKeyImpl(encoded)`: `parseKeyBits` (PKCS #1 `RSAPublicKey`), then
/// `RSAKeyFactory.checkRSAProviderKeyLengths` and `checkExponentRange`.
// Java: sun/security/rsa/RSAPublicKeyImpl.java:144 RSAPublicKeyImpl.<init>
// Java: sun/security/rsa/RSAPublicKeyImpl.java:219 RSAPublicKeyImpl.parseKeyBits
// Java: sun/security/rsa/RSAKeyFactory.java RSAKeyFactory.checkRSAProviderKeyLengths
// Java: sun/security/rsa/RSAKeyFactory.java RSAKeyFactory.checkKeyLengths
// Java: sun/security/rsa/RSAPublicKeyImpl.java:163 RSAPublicKeyImpl.checkExponentRange
fn check_rsa_public_key(bits: &[u8]) -> Result<(), String> {
    use pkcs1::der::Decode as _;
    // PORT: pkcs1 reads DER (a non-minimal or negative INTEGER is refused; the JDK reads them).
    let key =
        pkcs1::RsaPublicKey::from_der(bits).map_err(|_| "Invalid RSA public key".to_string())?;
    let n = key.modulus.as_bytes();
    let e = key.public_exponent.as_bytes();
    // RSAKeyFactory.MIN_MODLEN, MAX_MODLEN, MAX_MODLEN_RESTRICT_EXP, MAX_RESTRICTED_EXPLEN;
    // restrictExpLen is the default ("sun.security.rsa.restrictRSAExponent" unset).
    const MIN_MODLEN: u64 = 512;
    const MAX_MODLEN: u64 = 16384;
    const MAX_MODLEN_RESTRICT_EXP: u64 = 3072;
    const MAX_RESTRICTED_EXPLEN: u64 = 64;
    let modulus_len = (bit_length(n) + 7) & !7;
    if modulus_len < MIN_MODLEN {
        return Err(format!("RSA keys must be at least {MIN_MODLEN} bits long"));
    }
    if modulus_len > MAX_MODLEN {
        return Err(format!("RSA keys must be no longer than {MAX_MODLEN} bits"));
    }
    if modulus_len > MAX_MODLEN_RESTRICT_EXP && bit_length(e) > MAX_RESTRICTED_EXPLEN {
        return Err(format!(
            "RSA exponents can be no longer than {MAX_RESTRICTED_EXPLEN} bits  if modulus is \
             greater than {MAX_MODLEN_RESTRICT_EXP} bits"
        ));
    }
    if compare_unsigned(e, n) != std::cmp::Ordering::Less {
        return Err("exponent is larger than modulus".to_string());
    }
    if compare_unsigned(e, &[3]) == std::cmp::Ordering::Less {
        return Err("exponent is smaller than 3".to_string());
    }
    Ok(())
}

/// `BigInteger.bitLength()` of an unsigned big-endian magnitude.
fn bit_length(magnitude: &[u8]) -> u64 {
    let magnitude = strip_leading_zeros(magnitude);
    match magnitude.first() {
        None => 0,
        Some(first) => magnitude.len() as u64 * 8 - u64::from(first.leading_zeros()),
    }
}

fn strip_leading_zeros(magnitude: &[u8]) -> &[u8] {
    let start = magnitude
        .iter()
        .position(|b| *b != 0)
        .unwrap_or(magnitude.len());
    &magnitude[start..]
}

/// `BigInteger.compareTo` of two unsigned big-endian magnitudes.
fn compare_unsigned(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    let (a, b) = (strip_leading_zeros(a), strip_leading_zeros(b));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// `new ECPublicKeyImpl(encoded)`: `parseKeyBits` needs the curve in the algorithm's parameters
/// and decodes the point (`ECUtil.decodePoint`: uncompressed, each coordinate the field size).
// Java: sun/security/ec/ECPublicKeyImpl.java ECPublicKeyImpl.parseKeyBits
// Java: sun/security/util/ECUtil.java ECUtil.decodePoint
fn check_ec_public_key(parameters: Option<&der::Any>, bits: &[u8]) -> Result<(), String> {
    let parameters = parameters
        .filter(|p| p.tag() != der::Tag::Null)
        .ok_or_else(|| {
            "EC domain parameters must be encoded in the algorithm identifier".to_string()
        })?;
    let invalid = || "Invalid EC key".to_string();
    // The parameters were read by AlgorithmId.parse already (a known named curve).
    let field_size = ec_parameters_engine_init(parameters).map_err(|_| invalid())?;
    if bits.first() != Some(&4) {
        return Err(invalid());
    }
    let n = (bits.len() - 1) / 2;
    if n as u64 != (u64::from(field_size) + 7) >> 3 {
        return Err(invalid());
    }
    Ok(())
}

/// The extensions of the JDK's `OIDMap` this port decodes (ruling D17): BasicConstraints,
/// KeyUsage and SubjectAlternativeName, each with the library's type. Other extensions are
/// kept as they are.
// Java: sun/security/x509/CertificateExtensions.java:84 CertificateExtensions.parseExtension
// PORT: the JDK decodes every extension of OIDMap (about thirty); the others are not decoded.
fn decode_known_extension(extension: &x509_cert::ext::Extension) -> Result<(), String> {
    use x509_cert::ext::pkix::{BasicConstraints, KeyUsage, SubjectAltName};
    const BASIC_CONSTRAINTS: der::asn1::ObjectIdentifier =
        der::asn1::ObjectIdentifier::new_unwrap("2.5.29.19");
    const KEY_USAGE: der::asn1::ObjectIdentifier =
        der::asn1::ObjectIdentifier::new_unwrap("2.5.29.15");
    const SUBJECT_ALT_NAME: der::asn1::ObjectIdentifier =
        der::asn1::ObjectIdentifier::new_unwrap("2.5.29.17");
    let value = extension.extn_value.as_bytes();
    let library = |e: der::Error| e.to_string();
    if extension.extn_id == BASIC_CONSTRAINTS {
        BasicConstraints::from_der(value).map_err(library)?;
    } else if extension.extn_id == KEY_USAGE {
        KeyUsage::from_der(value).map_err(library)?;
    } else if extension.extn_id == SUBJECT_ALT_NAME {
        let names = SubjectAltName::from_der(value).map_err(library)?;
        check_general_names(&names.0)?;
    }
    Ok(())
}

/// The checks of the JDK's `GeneralNames` and `GeneralName` constructors on the names the
/// library read: at least one name; an IP address of 4, 8, 16 or 32 bytes (`IPAddressName`); an
/// RFC 822 name as `RFC822Name.parseName` wants it.
// Java: sun/security/x509/GeneralNames.java GeneralNames.<init>
// Java: sun/security/x509/GeneralName.java GeneralName.<init>
// Java: sun/security/x509/IPAddressName.java IPAddressName.<init>
// Java: sun/security/x509/RFC822Name.java RFC822Name.parseName
// Java: sun/security/x509/URIName.java:105 URIName.<init>
// PORT: `OtherName`, `EDIPartyName` and the directory name's own checks are not ported (ruling
// D17's list).
fn check_general_names(names: &[x509_cert::ext::pkix::name::GeneralName]) -> Result<(), String> {
    use x509_cert::ext::pkix::name::GeneralName;
    if names.is_empty() {
        return Err("No data available in passed DER encoded value.".to_string());
    }
    for name in names {
        match name {
            GeneralName::IpAddress(address) => {
                if ![4, 8, 16, 32].contains(&address.as_bytes().len()) {
                    return Err("Invalid IPAddressName".to_string());
                }
            }
            GeneralName::UniformResourceIdentifier(name) => check_uri_name(name.as_str())?,
            GeneralName::Rfc822Name(name) => {
                let name = name.as_str();
                if name.is_empty() {
                    return Err("RFC822Name may not be null or empty".to_string());
                }
                let domain = name.find('@').map_or(name, |at| &name[at + 1..]);
                if domain.is_empty() {
                    return Err("RFC822Name may not end with @".to_string());
                }
                if domain == "." {
                    return Err("RFC822Name domain may not be just .".to_string());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// `new URIName(name)`: a URI (`java.net.URI`) with a scheme whose host, when it has one, is an
/// IPv6 literal in brackets, a DNS name or an IP address.
// Java: sun/security/x509/URIName.java:105 URIName.<init>
// PORT: the URI is read by blaze_repo_fetch's port of `java.net.URI` (its character checks are
// simplified, see there).
fn check_uri_name(name: &str) -> Result<(), String> {
    let uri = blaze_repo_fetch::uri::JavaUri::create(name)
        .map_err(|_| format!("invalid URI name:{name}"))?;
    if uri.get_scheme().is_none() {
        return Err(format!("URI name must include scheme:{name}"));
    }
    let Some(host) = uri.get_host().filter(|host| !host.is_empty()) else {
        return Ok(());
    };
    if host.starts_with('[') {
        // A bracketed host must be an IPv6 literal.
        let ipv6_host = &host[1..host.len().saturating_sub(1).max(1)];
        if ip_address_name(ipv6_host).is_err() {
            return Err(format!(
                "invalid URI name (host portion is not a valid IPv6 address):{name}"
            ));
        }
    } else if dns_name(host).is_err() && ip_address_name(host).is_err() {
        return Err(format!(
            "invalid URI name (host portion is not a valid DNSName, IPv4 address, or IPv6 \
             address):{name}"
        ));
    }
    Ok(())
}

/// `new DNSName(name)` (no wildcard): RFC 1123 labels of letters, digits and hyphens, each
/// starting with a letter or digit.
// Java: sun/security/x509/DNSName.java DNSName.<init>
fn dns_name(name: &str) -> Result<(), &'static str> {
    const ALPHA_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    if name.is_empty() {
        return Err("DNSName must not be null or empty");
    }
    if name.contains(' ') {
        return Err("DNSName with blank components is not permitted");
    }
    if name.starts_with('.') || name.ends_with('.') {
        return Err("DNSName may not begin or end with a .");
    }
    for component in name.split('.') {
        let mut chars = component.chars();
        let Some(first) = chars.next() else {
            return Err("DNSName with empty components are not permitted");
        };
        if !ALPHA_DIGITS.contains(first) {
            return Err("DNSName components must begin with a letter or digit");
        }
        if chars.any(|c| !ALPHA_DIGITS.contains(c) && c != '-') {
            return Err("DNSName components must consist of letters, digits, and hyphens");
        }
    }
    Ok(())
}

/// `new IPAddressName(String)`: an IPv6 address (with an optional prefix length) or an IPv4
/// address (with an optional mask).
// Java: sun/security/x509/IPAddressName.java IPAddressName.<init>
// Java: sun/security/x509/IPAddressName.java IPAddressName.parseIPv4
// Java: sun/security/x509/IPAddressName.java IPAddressName.parseIPv6
// PORT: the JDK reads each part with `InetAddress.getByName`, which resolves a name that is not
// an address literal through DNS; here only literals are read (std's IPv4 and IPv6 syntax) and a
// name is refused, without a lookup.
fn ip_address_name(name: &str) -> Result<(), ()> {
    if name.is_empty() || name.ends_with('/') {
        return Err(());
    }
    if name.contains(':') {
        let (base, prefix) = match name.split_once('/') {
            Some((base, prefix)) => (base, Some(prefix)),
            None => (name, None),
        };
        base.parse::<std::net::Ipv6Addr>().map_err(|_| ())?;
        if let Some(prefix) = prefix {
            let prefix: i32 = prefix.parse().map_err(|_| ())?;
            if !(0..=128).contains(&prefix) {
                return Err(());
            }
        }
        Ok(())
    } else if name.contains('.') {
        let (base, mask) = match name.split_once('/') {
            Some((base, mask)) => (base, Some(mask)),
            None => (name, None),
        };
        base.parse::<std::net::Ipv4Addr>().map_err(|_| ())?;
        if let Some(mask) = mask {
            mask.parse::<std::net::Ipv4Addr>().map_err(|_| ())?;
        }
        Ok(())
    } else {
        Err(())
    }
}

/// The signature algorithm in the TBSCertificate equals the one beside it in the outer
/// SEQUENCE: same OID and same parameters, where NULL parameters count as absent.
// Java: sun/security/x509/X509CertImpl.java:1422 X509CertImpl.parse
// Java: sun/security/x509/AlgorithmId.java:308 AlgorithmId.equals
fn check_outer(cert: &Certificate) -> Result<(), CertificateException> {
    let params = |algorithm: &x509_cert::spki::AlgorithmIdentifierOwned| {
        algorithm
            .parameters
            .as_ref()
            .filter(|p| p.tag() != der::Tag::Null)
            .map(|p| p.to_der().unwrap_or_default())
    };
    let outer = &cert.signature_algorithm;
    let inner = &cert.tbs_certificate.signature;
    if outer.oid != inner.oid || params(outer) != params(inner) {
        return Err(CertificateException::new("Signature algorithm mismatch"));
    }
    Ok(())
}

/// `readOneBlock(is)`: the bytes of one BER block (the first byte is a SEQUENCE tag) or the
/// decoded content of one PEM record; `None` at the end of the stream.
// Java: sun/security/provider/X509Factory.java:548 X509Factory.readOneBlock
fn read_one_block(is: &mut Input<'_>) -> Result<Option<Vec<u8>>, IoException> {
    // One byte decides the format: 0x30 starts BER, anything else is tried as PEM.
    let c = is.read();
    if c == -1 {
        return Ok(None);
    }
    if c == 0x30 {
        let mut bout = vec![c as u8];
        read_ber_internal(is, &mut bout, c)?;
        return Ok(Some(bout));
    }
    let content = match read_pem(is, c == i32::from(b'-')) {
        Ok(content) => content,
        Err(e) if e.class == "java.io.EOFException" => return Ok(None),
        Err(e) => return Err(e),
    };
    // Base64.getDecoder().decode(rec.content()): the String's ISO-8859-1 bytes (a char above
    // U+00FF is '?'); an IllegalArgumentException becomes `new IOException(e)`.
    let latin1: Vec<u8> = content
        .chars()
        .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
        .collect();
    base64_decode(&latin1).map(Some).map_err(|message| {
        IoException::io(format!("java.lang.IllegalArgumentException: {message}"))
    })
}

/// `readBERInternal(is, bout, tag)`: copies one BER element (definite length, or indefinite
/// length with its parts and the end-of-contents) into `bout`; returns its tag.
// Java: sun/security/provider/X509Factory.java:585 X509Factory.readBERInternal
fn read_ber_internal(is: &mut Input<'_>, bout: &mut Vec<u8>, tag: i32) -> Result<i32, IoException> {
    let mut tag = tag;
    if tag == -1 {
        // `-1`: the caller has not consumed the tag byte yet.
        tag = is.read();
        if tag == -1 {
            return Err(IoException::io("BER/DER tag info absent"));
        }
        if (tag & 0x1f) == 0x1f {
            return Err(IoException::io("Multi octets tag not supported"));
        }
        bout.push(tag as u8);
    }
    let n = is.read();
    if n == -1 {
        return Err(IoException::io("BER/DER length info absent"));
    }
    bout.push(n as u8);
    if n == 0x80 {
        // Length byte 0x80: the element runs until an end-of-contents element.
        if (tag & 0x20) != 0x20 {
            return Err(IoException::io(
                "Non constructed encoding must have definite length",
            ));
        }
        loop {
            let sub_tag = read_ber_internal(is, bout, -1)?;
            if sub_tag == 0 {
                // Tag 0 is end-of-contents: the element is complete.
                break;
            }
        }
        return Ok(tag);
    }
    let length: i64 = if n < 0x80 {
        i64::from(n)
    } else if n == 0x81 {
        let length = is.read();
        if length == -1 {
            return Err(IoException::io("Incomplete BER/DER length info"));
        }
        bout.push(length as u8);
        i64::from(length)
    } else if (0x82..=0x84).contains(&n) {
        let count = (n - 0x80) as usize;
        let mut bytes = Vec::with_capacity(count);
        for _ in 0..count {
            bytes.push(is.read());
        }
        if *bytes.last().expect("at least two bytes") == -1 {
            return Err(IoException::io("Incomplete BER/DER length info"));
        }
        if n == 0x84 && bytes[0] > 127 {
            return Err(IoException::io("Invalid BER/DER data (a little huge?)"));
        }
        // Java writes the bytes it read (a -1 of an earlier byte is written as 0xff and shifts
        // into the length as -1).
        let mut length: i32 = 0;
        for b in &bytes {
            bout.push(*b as u8);
            length = (length << 8) | b;
        }
        i64::from(length)
    } else {
        // Five or more length bytes are refused.
        return Err(IoException::io("Invalid BER/DER data (too huge?)"));
    };
    // readFully(is, bout, length) != length
    let available = (is.bytes.len() - is.pos) as i64;
    if length < 0 {
        // readFully reads nothing for a negative length, which is not the length.
        return Err(IoException::io("Incomplete BER/DER data"));
    }
    let read = length.min(available) as usize;
    bout.extend_from_slice(&is.bytes[is.pos..is.pos + read]);
    is.pos += read;
    if read as i64 != length {
        return Err(IoException::io("Incomplete BER/DER data"));
    }
    Ok(tag)
}

/// `Pem.readPEM(is, shortHeader).content()`: the Base64 text of the next PEM record (whitespace
/// removed). `shortHeader`: the first hyphen was already read.
// Java: sun/security/util/Pem.java:162 Pem.readPEM
fn read_pem(is: &mut Input<'_>, short_header: bool) -> Result<String, IoException> {
    const WS: i32 = 0x20;
    let mut hyphen = i32::from(short_header);
    let mut eol: i32 = 0;
    let mut os_size = 0usize;
    // Leading text up to the first five dashes.
    loop {
        let d = is.read();
        match d {
            0x2d => hyphen += 1,
            -1 => {
                if os_size == 0 {
                    return Err(IoException::eof("No data available"));
                }
                return Err(IoException::eof("No PEM data found"));
            }
            _ => hyphen = 0,
        }
        os_size += 1;
        if hyphen == 5 {
            break;
        }
    }
    let mut header = String::from("-----");
    hyphen = 0;
    // The label of the BEGIN line, up to its next dash.
    loop {
        let c = is.read();
        match c {
            0x2d => hyphen += 1,
            -1 => return Err(IoException::eof("Input ended prematurely")),
            0x0a | 0x0d => return Err(IoException::io("Incomplete header")),
            _ => header.push(c as u8 as char),
        }
        if hyphen != 0 {
            break;
        }
    }
    // Four more dashes close the BEGIN line.
    loop {
        match is.read() {
            0x2d => hyphen += 1,
            _ => return Err(IoException::io("Incomplete header")),
        }
        if hyphen >= 5 {
            break;
        }
    }
    header.push_str("-----");
    if header.chars().count() < 16 || !header.starts_with("-----BEGIN ") {
        return Err(IoException::io(format!("Illegal header: {header}")));
    }
    hyphen = 0;
    let mut data = String::new();
    // The byte after the BEGIN line fixes which line ending the record uses.
    match is.read() {
        WS => {} // a space: no line ending recorded
        0x0d => {
            let c = is.read();
            if c == 0x0a {
                eol = 0x0a;
            } else {
                eol = 0x0d;
                // sb.append((char) c): -1 appends U+FFFF.
                data.push(char::from_u32(c as u32 & 0xffff).unwrap_or('\u{ffff}'));
            }
        }
        0x0a => eol = 0x0a,
        _ => return Err(IoException::io("No EOL character found")),
    }
    // The Base64 body, until a dash starts the END line.
    loop {
        let c = is.read();
        match c {
            -1 => return Err(IoException::eof("Incomplete header")),
            0x2d => hyphen += 1,
            WS | 0x09 | 0x0d | 0x0a => {} // blanks and line breaks are dropped
            _ => data.push(c as u8 as char),
        }
        if hyphen != 0 {
            break;
        }
    }
    // Five dashes open the END line.
    loop {
        match is.read() {
            0x2d => hyphen += 1,
            -1 => return Err(IoException::eof("Input ended prematurely")),
            _ => return Err(IoException::io("Incomplete footer")),
        }
        if hyphen >= 5 {
            break;
        }
    }
    hyphen = 0;
    let mut footer = String::from("-----");
    // The label of the END line, up to its next dash.
    loop {
        let c = is.read();
        match c {
            0x2d => hyphen += 1,
            -1 => return Err(IoException::eof("Input ended prematurely")),
            _ => footer.push(c as u8 as char),
        }
        if hyphen != 0 {
            break;
        }
    }
    // Four more dashes close the END line.
    loop {
        match is.read() {
            0x2d => hyphen += 1,
            -1 => return Err(IoException::eof("Input ended prematurely")),
            _ => return Err(IoException::io("Incomplete footer")),
        }
        if hyphen >= 5 {
            break;
        }
    }
    loop {
        let c = is.read();
        if c == eol || c == -1 || c == WS {
            break;
        }
        // A CR here is passed over (a CRLF file whose recorded ending is LF).
        if c == 0x0d {
            continue;
        }
        return Err(IoException::io(format!(
            "Invalid PEM format:  No EOL char found in footer:  0x{:02x}",
            c as u8
        )));
    }
    footer.push_str("-----");
    if footer.chars().count() < 14 || !footer.starts_with("-----END ") {
        // Pem.java:295 notes the stream is already past the record here.
        return Err(IoException::io(format!("Illegal footer: {footer}")));
    }
    // BEGIN and END must name the same label.
    let header_type: String = header
        .chars()
        .skip(11)
        .take(header.chars().count() - 16)
        .collect();
    let footer_type: String = footer
        .chars()
        .skip(9)
        .take(footer.chars().count() - 14)
        .collect();
    if header_type != footer_type {
        return Err(IoException::io(format!(
            "Header and footer do not match: {header_type} {footer_type}"
        )));
    }
    // new PEMRecord(typeConverter(headerType), data, preData): a type that starts with "-",
    // "BEGIN " or "END " is an IllegalArgumentException, which readOneBlock turns into an
    // IOException.
    let header_type = match header_type.as_str() {
        "X509 CERTIFICATE" | "X.509 CERTIFICATE" => "CERTIFICATE".to_string(),
        "CRL" => "X509 CRL".to_string(),
        other => other.to_string(),
    };
    if header_type.starts_with('-')
        || header_type.starts_with("BEGIN ")
        || header_type.starts_with("END ")
    {
        return Err(IoException::io(
            "java.lang.IllegalArgumentException: PEM syntax labels found.  Only the PEM type identifier is allowed",
        ));
    }
    Ok(data)
}

/// `Base64.getDecoder().decode(src)` (the basic decoder): the bytes, or the
/// `IllegalArgumentException`'s message.
// Java: java/util/Base64.java:568 Base64.Decoder.decode
// Java: java/util/Base64.java:704 Base64.Decoder.decodedOutLength
// Java: java/util/Base64.java:810 Base64.Decoder.decode0
fn base64_decode(src: &[u8]) -> Result<Vec<u8>, String> {
    fn value(b: u8) -> i32 {
        match b {
            b'A'..=b'Z' => i32::from(b - b'A'),
            b'a'..=b'z' => i32::from(b - b'a') + 26,
            b'0'..=b'9' => i32::from(b - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => -2,
            _ => -1,
        }
    }
    let sl = src.len();
    // decodedOutLength
    if sl == 0 {
        return Ok(Vec::new());
    }
    if sl < 2 {
        return Err("Input byte[] should at least have 2 bytes for base64 bytes".to_string());
    }
    let mut dst = Vec::with_capacity(sl / 4 * 3 + 3);
    let mut sp = 0usize;
    let mut bits: i32 = 0;
    let mut shiftto: i32 = 18;
    while sp < sl {
        let raw = src[sp];
        sp += 1;
        let b = value(raw);
        if b < 0 {
            if b == -2 {
                // Base64.java:834
                if (shiftto == 6
                    && (sp == sl || {
                        let next = src[sp];
                        sp += 1;
                        next != b'='
                    }))
                    || shiftto == 18
                {
                    return Err("Input byte array has wrong 4-byte ending unit".to_string());
                }
                break;
            }
            // Integer.toString(src[sp - 1], 16): the byte is signed.
            let signed = raw as i8;
            let text = if signed < 0 {
                format!("-{:x}", -i32::from(signed))
            } else {
                format!("{signed:x}")
            };
            return Err(format!("Illegal base64 character {text}"));
        }
        bits |= b << shiftto;
        shiftto -= 6;
        if shiftto < 0 {
            dst.push((bits >> 16) as u8);
            dst.push((bits >> 8) as u8);
            dst.push(bits as u8);
            shiftto = 18;
            bits = 0;
        }
    }
    // The input is used up or padding stopped the loop: flush what the bits still hold.
    if shiftto == 6 {
        dst.push((bits >> 16) as u8);
    } else if shiftto == 0 {
        dst.push((bits >> 16) as u8);
        dst.push((bits >> 8) as u8);
    } else if shiftto == 12 {
        // One leftover character carries fewer than eight bits.
        return Err("Last unit does not have enough valid bits".to_string());
    }
    // Base64.java:875: bytes after the stop point are an error.
    if sp < sl {
        return Err(format!(
            "Input byte array has incorrect ending byte at {sp}"
        ));
    }
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decode_is_javas() {
        assert_eq!(base64_decode(b"YWJj").unwrap(), b"abc");
        assert_eq!(base64_decode(b"YWI=").unwrap(), b"ab");
        assert_eq!(base64_decode(b"YWI").unwrap(), b"ab");
        assert_eq!(base64_decode(b"YQ==").unwrap(), b"a");
        assert_eq!(
            base64_decode(b"Y").unwrap_err(),
            "Input byte[] should at least have 2 bytes for base64 bytes"
        );
        assert_eq!(
            base64_decode(b"YW-j").unwrap_err(),
            "Illegal base64 character 2d"
        );
        assert_eq!(
            base64_decode(b"YWJjY").unwrap_err(),
            "Last unit does not have enough valid bits"
        );
        assert_eq!(
            base64_decode(b"=YWJ").unwrap_err(),
            "Input byte array has wrong 4-byte ending unit"
        );
        assert_eq!(
            base64_decode(b"YQ==YQ").unwrap_err(),
            "Input byte array has incorrect ending byte at 4"
        );
        assert_eq!(
            base64_decode(&[b'Y', b'W', 0xc3, b'j']).unwrap_err(),
            "Illegal base64 character -3d"
        );
    }

    #[test]
    fn empty_and_no_certificate_data() {
        assert_eq!(generate_certificates(b"").unwrap().len(), 0);
        assert_eq!(
            generate_certificates(b"no pem here").unwrap_err().message,
            "No certificate data found"
        );
    }
}
