#!/usr/bin/env python3
"""Writes the inputs of scripts/remote/cert-factory-probe: what
`CertificateFactory.getInstance("X.509").generateCertificates(stream)` is asked to read.

usage: corpus.py <fixture dir> <out dir>

<fixture dir> is crates/blaze_remote/tests/data/jdk_cert_fixtures (its .der and .pem files are
copied, prefixed `fixture-`). The other inputs are made here: the stream's framing (PEM records,
DER and BER blocks, concatenations, garbage), PKCS #7 (SignedData with and without
certificates, other content types, the Netscape certificate sequence) and certificates whose
contents a parser may judge differently (signature algorithms, versions, serials, times,
extensions, keys).
"""

import base64
import datetime
import os
import shutil
import subprocess
import sys

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, rsa
from cryptography.x509.oid import NameOID


# --- DER helpers ------------------------------------------------------------------------------

def der_len(n):
    if n < 0x80:
        return bytes([n])
    b = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return bytes([0x80 | len(b)]) + b


def tlv(tag, content):
    return bytes([tag]) + der_len(len(content)) + content


def read_tlv(data, pos=0):
    """(tag, header length, content length) of the element at pos."""
    tag = data[pos]
    n = data[pos + 1]
    if n < 0x80:
        return tag, 2, n
    k = n & 0x7F
    return tag, 2 + k, int.from_bytes(data[pos + 2:pos + 2 + k], "big")


def children(data):
    """The elements of a constructed element's content."""
    out = []
    pos = 0
    while pos < len(data):
        tag, h, n = read_tlv(data, pos)
        out.append(data[pos:pos + h + n])
        pos += h + n
    return out


def content_of(element):
    _, h, n = read_tlv(element)
    return element[h:h + n]


def oid(dotted):
    parts = [int(p) for p in dotted.split(".")]
    body = bytes([parts[0] * 40 + parts[1]])
    for p in parts[2:]:
        enc = [p & 0x7F]
        p >>= 7
        while p:
            enc.append(0x80 | (p & 0x7F))
            p >>= 7
        body += bytes(reversed(enc))
    return tlv(0x06, body)


# --- certificates -----------------------------------------------------------------------------

def name(cn):
    return x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, cn)])


def make_cert(key, cn="probe", extensions=(), serial=1234, not_before=None, not_after=None,
              sign_key=None, algorithm=None):
    now = datetime.datetime(2026, 1, 1, tzinfo=datetime.timezone.utc)
    builder = (x509.CertificateBuilder()
               .subject_name(name(cn)).issuer_name(name(cn))
               .public_key(key.public_key())
               .serial_number(serial)
               .not_valid_before(not_before or now)
               .not_valid_after(not_after or now + datetime.timedelta(days=3650)))
    for ext, critical in extensions:
        builder = builder.add_extension(ext, critical=critical)
    return builder.sign(sign_key or key, algorithm if algorithm is not None else hashes.SHA256())


def der_of(cert):
    return cert.public_bytes(serialization.Encoding.DER)


def pem_of(der, label="CERTIFICATE", eol="\n"):
    b64 = base64.b64encode(der).decode()
    lines = [b64[i:i + 64] for i in range(0, len(b64), 64)]
    return (f"-----BEGIN {label}-----{eol}" + eol.join(lines) + f"{eol}-----END {label}-----{eol}"
            ).encode()


def replace_tbs(cert_der, new_tbs_children):
    """The certificate with its TBSCertificate rebuilt from the given elements (unsigned: the
    signature is kept, which no parser checks)."""
    top = children(content_of(cert_der))
    tbs = tlv(0x30, b"".join(new_tbs_children))
    return tlv(0x30, tbs + top[1] + top[2])


def main():
    fixtures, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    for f in sorted(os.listdir(fixtures)):
        if f.endswith(".der") or f.endswith(".pem"):
            shutil.copy(os.path.join(fixtures, f), os.path.join(out, "fixture-" + f))

    def write(n, data):
        with open(os.path.join(out, n), "wb") as fh:
            fh.write(data)

    rsa_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    ec_key = ec.generate_private_key(ec.SECP256R1())
    a = der_of(make_cert(rsa_key, "a"))
    b = der_of(make_cert(ec_key, "b"))

    # Framing.
    write("frame-empty", b"")
    write("frame-whitespace", b" \n\n")
    write("frame-text", b"hello world\n")
    write("frame-der", a)
    write("frame-pem", pem_of(a))
    write("frame-pem-crlf", pem_of(a, eol="\r\n"))
    write("frame-pem-cr", pem_of(a, eol="\r"))
    write("frame-pem-leading-text", b"Subject: probe\n" + pem_of(a))
    write("frame-pem-trailing-text", pem_of(a) + b"trailing words\n")
    write("frame-pem-two", pem_of(a) + pem_of(b))
    write("frame-der-two", a + b)
    write("frame-der-then-pem", a + pem_of(b))
    write("frame-pem-then-der", pem_of(a) + b)
    write("frame-der-trailing-zeros", a + b"\x00\x00")
    write("frame-der-trailing-text", a + b"xyz")
    write("frame-der-truncated", a[:-10])
    write("frame-der-wrong-tag", b"\x31" + a[1:])
    # BER: the outer SEQUENCE with an indefinite length.
    _, h, n = read_tlv(a)
    write("frame-ber-indefinite", b"\x30\x80" + a[h:h + n] + b"\x00\x00")
    write("frame-pem-old-header", pem_of(a, "X509 CERTIFICATE"))
    write("frame-pem-other-type", pem_of(a, "PRIVATE KEY"))
    write("frame-pem-trusted", pem_of(a, "TRUSTED CERTIFICATE"))
    write("frame-pem-mismatched-footer",
          pem_of(a).replace(b"-----END CERTIFICATE-----", b"-----END PRIVATE KEY-----"))
    write("frame-pem-bad-base64", b"-----BEGIN CERTIFICATE-----\nnot*base64\n-----END CERTIFICATE-----\n")
    write("frame-pem-bad-padding", b"-----BEGIN CERTIFICATE-----\nMII=A\n-----END CERTIFICATE-----\n")
    write("frame-pem-no-padding", pem_of(a).replace(b"=", b""))
    write("frame-pem-header-only", b"-----BEGIN CERTIFICATE-----\n")
    write("frame-pem-no-eol", b"-----BEGIN CERTIFICATE-----" + pem_of(a)[28:])
    write("frame-pem-not-a-cert", pem_of(b"\x30\x03\x02\x01\x05"))
    write("frame-pem-empty-body", b"-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n")

    # PKCS #7.
    two_pem = os.path.join(out, "..", "two.pem")
    with open(two_pem, "wb") as fh:
        fh.write(pem_of(a) + pem_of(b))
    p7 = subprocess.run(["openssl", "crl2pkcs7", "-nocrl", "-certfile", two_pem, "-outform", "DER"],
                        capture_output=True, check=True).stdout
    write("p7-der-two", p7)
    write("p7-pem-two", pem_of(p7, "PKCS7"))
    p7_none = subprocess.run(["openssl", "crl2pkcs7", "-nocrl", "-outform", "DER"],
                             input=b"", capture_output=True, check=True).stdout
    write("p7-no-certs", p7_none)
    write("p7-data", tlv(0x30, oid("1.2.840.113549.1.7.1") + tlv(0xA0, tlv(0x04, b"hello"))))
    write("p7-no-content", tlv(0x30, oid("1.2.840.113549.1.7.2")))
    write("p7-netscape-sequence",
          tlv(0x30, oid("2.16.840.1.113730.2.5") + tlv(0xA0, tlv(0x30, a + b))))
    write("p7-then-cert", p7 + a)

    # Certificate contents.
    top = children(content_of(a))
    tbs = children(content_of(top[0]))  # version, serial, sigalg, issuer, validity, subject, spki, ext
    # The outer signature algorithm differs from the inner one.
    other_alg = tlv(0x30, oid("1.2.840.113549.1.1.12") + b"\x05\x00")
    write("cert-sigalg-mismatch", tlv(0x30, top[0] + other_alg + top[2]))
    # The inner algorithm without its NULL parameters (the outer one has them).
    write("cert-sigalg-params-differ",
          replace_tbs(a, [tbs[0], tbs[1], tlv(0x30, oid("1.2.840.113549.1.1.11"))] + tbs[3:]))
    # Version 1 with extensions.
    ext_der = der_of(make_cert(rsa_key, "e", [(x509.BasicConstraints(ca=True, path_length=None), True)]))
    etbs = children(content_of(children(content_of(ext_der))[0]))
    write("cert-v1-with-extensions", replace_tbs(ext_der, etbs[1:]))
    # Version 4 (an unknown version).
    write("cert-version-4", replace_tbs(a, [tlv(0xA0, tlv(0x02, b"\x03"))] + tbs[1:]))
    # Serial numbers.
    write("cert-serial-zero", replace_tbs(a, [tbs[0], tlv(0x02, b"\x00")] + tbs[2:]))
    write("cert-serial-long", replace_tbs(a, [tbs[0], tlv(0x02, b"\x01" * 25)] + tbs[2:]))
    write("cert-serial-negative", replace_tbs(a, [tbs[0], tlv(0x02, b"\xff\x01")] + tbs[2:]))
    write("cert-serial-nonminimal", replace_tbs(a, [tbs[0], tlv(0x02, b"\x00\x01")] + tbs[2:]))
    # Times.
    utc = lambda s: tlv(0x17, s)
    gen = lambda s: tlv(0x18, s)
    write("cert-time-utc-no-seconds", replace_tbs(a, tbs[:4] + [tlv(0x30, utc(b"2601010000Z") + utc(b"3601010000Z"))] + tbs[5:]))
    write("cert-time-utc-offset", replace_tbs(a, tbs[:4] + [tlv(0x30, utc(b"260101000000+0100") + utc(b"360101000000Z"))] + tbs[5:]))
    write("cert-time-generalized-fraction", replace_tbs(a, tbs[:4] + [tlv(0x30, gen(b"20260101000000.5Z") + gen(b"20360101000000Z"))] + tbs[5:]))
    write("cert-time-generalized-2026", replace_tbs(a, tbs[:4] + [tlv(0x30, gen(b"20260101000000Z") + utc(b"360101000000Z"))] + tbs[5:]))
    # Names.
    write("cert-empty-issuer", replace_tbs(a, tbs[:3] + [tlv(0x30, b"")] + tbs[4:]))
    # Extensions.
    unknown_critical = x509.UnrecognizedExtension(x509.ObjectIdentifier("1.3.6.1.4.1.99999.1"), b"\x05\x00")
    write("cert-ext-unknown-critical", der_of(make_cert(rsa_key, "u", [(unknown_critical, True)])))
    bad_bc = x509.UnrecognizedExtension(x509.ObjectIdentifier("2.5.29.19"), b"\x04\x01\x00")
    write("cert-ext-bad-basic-constraints-critical", der_of(make_cert(rsa_key, "bc", [(bad_bc, True)])))
    write("cert-ext-bad-basic-constraints", der_of(make_cert(rsa_key, "bn", [(bad_bc, False)])))
    bad_ku = x509.UnrecognizedExtension(x509.ObjectIdentifier("2.5.29.15"), b"\x30\x00")
    write("cert-ext-bad-key-usage-critical", der_of(make_cert(rsa_key, "ku", [(bad_ku, True)])))
    bad_san = x509.UnrecognizedExtension(x509.ObjectIdentifier("2.5.29.17"), b"\x30\x03\x82\x01")
    write("cert-ext-bad-san-critical", der_of(make_cert(rsa_key, "san", [(bad_san, True)])))
    # The same extension twice.
    dup = der_of(make_cert(rsa_key, "d", [(x509.BasicConstraints(ca=False, path_length=None), False)]))
    dtbs = children(content_of(children(content_of(dup))[0]))
    exts = children(content_of(content_of(dtbs[-1])))
    write("cert-ext-duplicate", replace_tbs(dup, dtbs[:-1] + [tlv(0xA3, tlv(0x30, exts[0] + exts[0]))]))
    write("cert-ext-empty-sequence", replace_tbs(dup, dtbs[:-1] + [tlv(0xA3, tlv(0x30, b""))]))
    # Keys.
    spki = children(content_of(tbs[6]))
    write("cert-key-unknown-alg",
          replace_tbs(a, tbs[:6] + [tlv(0x30, tlv(0x30, oid("1.3.6.1.4.1.99999.2")) + spki[1])] + tbs[7:]))
    write("cert-key-rsa-garbage",
          replace_tbs(a, tbs[:6] + [tlv(0x30, spki[0] + tlv(0x03, b"\x00garbage"))] + tbs[7:]))
    ec_tbs = children(content_of(children(content_of(b))[0]))
    ec_spki = children(content_of(ec_tbs[6]))
    write("cert-key-ec-unknown-curve",
          replace_tbs(b, ec_tbs[:6] + [tlv(0x30, tlv(0x30, oid("1.2.840.10045.2.1") + oid("1.3.6.1.4.1.99999.3")) + ec_spki[1])] + ec_tbs[7:]))
    # RSA and EC keys the key factories check (RSAPublicKeyImpl, ECPublicKeyImpl).
    def integer(n):
        body = n.to_bytes((n.bit_length() + 8) // 8, "big")
        return tlv(0x02, body)
    def rsa_spki_with(n, e):
        return tlv(0x30, spki[0] + tlv(0x03, b"\x00" + tlv(0x30, integer(n) + integer(e))))
    def with_key(spki_der):
        return replace_tbs(a, tbs[:6] + [spki_der] + tbs[7:])
    modulus = rsa_key.public_key().public_numbers().n
    write("cert-key-rsa-small", with_key(rsa_spki_with((1 << 400) + 1, 65537)))
    write("cert-key-rsa-511", with_key(rsa_spki_with((1 << 503) + 1, 65537)))
    write("cert-key-rsa-huge", with_key(rsa_spki_with((1 << 16400) + 1, 65537)))
    write("cert-key-rsa-big-exp", with_key(rsa_spki_with((1 << 4095) + 1, (1 << 70) + 1)))
    write("cert-key-rsa-exp-1", with_key(rsa_spki_with(modulus, 1)))
    write("cert-key-rsa-exp-2", with_key(rsa_spki_with(modulus, 2)))
    write("cert-key-rsa-exp-3", with_key(rsa_spki_with(modulus, 3)))
    write("cert-key-rsa-exp-modulus", with_key(rsa_spki_with(modulus, modulus)))
    write("cert-key-rsa-negative-modulus",
          with_key(tlv(0x30, spki[0] + tlv(0x03, b"\x00" + tlv(0x30, tlv(0x02, b"\x80" + b"\x01" * 255) + integer(65537))))))
    write("cert-key-rsa-extra-data",
          with_key(tlv(0x30, spki[0] + tlv(0x03, b"\x00" + tlv(0x30, integer(modulus) + integer(65537) + integer(1))))))
    write("cert-key-rsa-unused-bits",
          with_key(tlv(0x30, spki[0] + tlv(0x03, b"\x04" + tlv(0x30, integer(modulus) + integer(65537)) + b"\x00"))))
    ec_alg, ec_bits = ec_spki
    point = content_of(ec_bits)[1:]
    def with_ec(alg, bits):
        return replace_tbs(b, ec_tbs[:6] + [tlv(0x30, alg + bits)] + ec_tbs[7:])
    write("cert-key-ec-compressed", with_ec(ec_alg, tlv(0x03, b"\x00" + bytes([2 + (point[-1] & 1)]) + point[1:33])))
    write("cert-key-ec-short-point", with_ec(ec_alg, tlv(0x03, b"\x00" + point[:-2])))
    write("cert-key-ec-empty-point", with_ec(ec_alg, tlv(0x03, b"\x00")))
    write("cert-key-ec-no-params", with_ec(tlv(0x30, oid("1.2.840.10045.2.1")), ec_bits))
    write("cert-key-ec-explicit-params", with_ec(tlv(0x30, oid("1.2.840.10045.2.1") + tlv(0x30, integer(1))), ec_bits))
    write("cert-key-ec-p384-oid", with_ec(tlv(0x30, oid("1.2.840.10045.2.1") + oid("1.3.132.0.34")), ec_bits))
    write("cert-key-ec-secp112r1", with_ec(tlv(0x30, oid("1.2.840.10045.2.1") + oid("1.3.132.0.6")), tlv(0x03, b"\x00\x04" + b"\x01" * 28)))
    write("cert-key-ec-brainpool", with_ec(tlv(0x30, oid("1.2.840.10045.2.1") + oid("1.3.36.3.3.2.8.1.1.7")), ec_bits))
    # Extensions the JDK decodes (critical or not), in forms the library may read otherwise.
    def ext_value(oid_text, value):
        return x509.UnrecognizedExtension(x509.ObjectIdentifier(oid_text), value)
    write("cert-ext-ku-extra-bits-critical", der_of(make_cert(rsa_key, "k1", [(ext_value("2.5.29.15", b"\x03\x03\x07\xff\x80"), True)])))
    write("cert-ext-ku-empty-bits-critical", der_of(make_cert(rsa_key, "k2", [(ext_value("2.5.29.15", b"\x03\x01\x00"), True)])))
    write("cert-ext-ku-unused-nonzero-critical", der_of(make_cert(rsa_key, "k3", [(ext_value("2.5.29.15", b"\x03\x02\x01\x87"), True)])))
    write("cert-ext-bc-explicit-false-critical", der_of(make_cert(rsa_key, "b1", [(ext_value("2.5.29.19", b"\x30\x03\x01\x01\x00"), True)])))
    write("cert-ext-bc-ca-true-critical", der_of(make_cert(rsa_key, "b2", [(ext_value("2.5.29.19", b"\x30\x03\x01\x01\xff"), True)])))
    write("cert-ext-bc-ca-0x01-critical", der_of(make_cert(rsa_key, "b3", [(ext_value("2.5.29.19", b"\x30\x03\x01\x01\x01"), True)])))
    write("cert-ext-bc-pathlen-only-critical", der_of(make_cert(rsa_key, "b4", [(ext_value("2.5.29.19", b"\x30\x03\x02\x01\x02"), True)])))
    write("cert-ext-bc-negative-pathlen-critical", der_of(make_cert(rsa_key, "b5", [(ext_value("2.5.29.19", b"\x30\x06\x01\x01\xff\x02\x01\xff"), True)])))
    write("cert-ext-bc-trailing-critical", der_of(make_cert(rsa_key, "b6", [(ext_value("2.5.29.19", b"\x30\x03\x01\x01\xff\x05\x00"), True)])))
    write("cert-ext-san-empty-critical", der_of(make_cert(rsa_key, "s1", [(ext_value("2.5.29.17", b"\x30\x00"), True)])))
    write("cert-ext-san-bad-ip-critical", der_of(make_cert(rsa_key, "s2", [(ext_value("2.5.29.17", b"\x30\x05\x87\x03\x01\x02\x03"), True)])))
    write("cert-ext-san-dns-utf8-critical", der_of(make_cert(rsa_key, "s3", [(ext_value("2.5.29.17", b"\x30\x04\x82\x02\xc3\xa9"), True)])))
    write("cert-ext-san-bad-uri-critical", der_of(make_cert(rsa_key, "s4", [(ext_value("2.5.29.17", b"\x30\x05\x86\x03a b"), True)])))
    write("cert-ext-san-ip8-critical", der_of(make_cert(rsa_key, "s5", [(ext_value("2.5.29.17", b"\x30\x0a\x87\x08\x0a\x00\x00\x01\xff\xff\xff\x00"), True)])))
    write("cert-ext-san-email-at-end-critical", der_of(make_cert(rsa_key, "s6", [(ext_value("2.5.29.17", b"\x30\x06\x81\x04a@b@"), True)])))
    write("cert-ext-san-email-dot-critical", der_of(make_cert(rsa_key, "s7", [(ext_value("2.5.29.17", b"\x30\x05\x81\x03a@."), True)])))
    write("cert-ext-san-email-empty-critical", der_of(make_cert(rsa_key, "s8", [(ext_value("2.5.29.17", b"\x30\x02\x81\x00"), True)])))
    write("cert-ext-san-email-no-at-critical", der_of(make_cert(rsa_key, "s9", [(ext_value("2.5.29.17", b"\x30\x09\x81\x07example"), True)])))
    write("cert-ext-san-uri-no-scheme-critical", der_of(make_cert(rsa_key, "sa", [(ext_value("2.5.29.17", b"\x30\x07\x86\x05a/b/c"), True)])))
    def san_uri(u):
        return tlv(0x30, tlv(0x86, u))
    for i, u in enumerate([b"https://example.com/x", b"https://[::1]/x", b"https://[::zz]/x",
                           b"https://1.2.3.4/x", b"https://a-b.c/x", b"https://ex%41mple.com/",
                           b"urn:isbn:123", b"https://user@host:99/p?q#f", b"https:///nohost",
                           b"https://ex^mple.com/", b"mailto:a@b"]):
        write("cert-ext-san-uri-%02d-critical" % i, der_of(make_cert(rsa_key, "u%d" % i, [(ext_value("2.5.29.17", san_uri(u)), True)])))
    write("cert-ext-san-x400-critical", der_of(make_cert(rsa_key, "sb", [(ext_value("2.5.29.17", b"\x30\x04\xa3\x02\x30\x00"), True)])))
    write("cert-ext-san-bad-ip", der_of(make_cert(rsa_key, "sc", [(ext_value("2.5.29.17", b"\x30\x05\x87\x03\x01\x02\x03"), False)])))
    write("cert-ext-bad-key-usage", der_of(make_cert(rsa_key, "k4", [(ext_value("2.5.29.15", b"\x30\x00"), False)])))
    # An unreadable non-critical extension is not kept, so the same one again is no duplicate.
    bdup = der_of(make_cert(rsa_key, "x", [(bad_bc, False)]))
    bexts = children(content_of(content_of(children(content_of(children(content_of(bdup))[0]))[-1])))
    write("cert-ext-duplicate-after-unreadable",
          replace_tbs(dup, dtbs[:-1] + [tlv(0xA3, tlv(0x30, bexts[0] + exts[0]))]))
    write("cert-ext-unreadable-after-good",
          replace_tbs(dup, dtbs[:-1] + [tlv(0xA3, tlv(0x30, exts[0] + bexts[0]))]))
    write("cert-ext-unreadable-twice",
          replace_tbs(dup, dtbs[:-1] + [tlv(0xA3, tlv(0x30, bexts[0] + bexts[0]))]))
    # Unique identifiers in a v3 certificate.
    write("cert-issuer-unique-id", replace_tbs(a, tbs[:7] + [tlv(0x81, b"\x00\x01")] + tbs[7:]))
    # Trailing bytes inside the certificate's SEQUENCE.
    write("cert-trailing-inside", tlv(0x30, content_of(a) + b"\x05\x00"))
    write("cert-tbs-trailing-inside", replace_tbs(a, tbs + [b"\x05\x00"]))
    # A SHA-1 signature algorithm (inner and outer; the signature is not checked).
    sha1 = tlv(0x30, oid("1.2.840.113549.1.1.5") + b"\x05\x00")
    write("cert-sha1", tlv(0x30, tlv(0x30, b"".join(tbs[:2] + [sha1] + tbs[3:])) + sha1 + top[2]))


if __name__ == "__main__":
    main()
