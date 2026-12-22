//! MD2 (RFC 1319, April 1992), for the Digest algorithm `MD2` that the JDK's provider offers
//! (sun/security/provider/SunEntries.java:240, JDK 25.0.1) and does not disable for Digest
//! authentication (java.security:701 disables MD5 and SHA-1 only).
//!
//! Written from the RFC, sections 3.1 to 3.5, with the checksum step as corrected in the RFC's
//! errata: `C[j]` is XORed with the substitution, not set to it, which the RFC's own test suite
//! (section A.5) needs. The tests hold that suite.

/// RFC 1319 section 3.2: the permutation of 0..255 built from the digits of pi.
const S: [u8; 256] = [
    41, 46, 67, 201, 162, 216, 124, 1, 61, 54, 84, 161, 236, 240, 6, 19, 98, 167, 5, 243, 192, 199,
    115, 140, 152, 147, 43, 217, 188, 76, 130, 202, 30, 155, 87, 60, 253, 212, 224, 22, 103, 66,
    111, 24, 138, 23, 229, 18, 190, 78, 196, 214, 218, 158, 222, 73, 160, 251, 245, 142, 187, 47,
    238, 122, 169, 104, 121, 145, 21, 178, 7, 63, 148, 194, 16, 137, 11, 34, 95, 33, 128, 127, 93,
    154, 90, 144, 50, 39, 53, 62, 204, 231, 191, 247, 151, 3, 255, 25, 48, 179, 72, 165, 181, 209,
    215, 94, 146, 42, 172, 86, 170, 198, 79, 184, 56, 210, 150, 164, 125, 182, 118, 252, 107, 226,
    156, 116, 4, 241, 69, 157, 112, 89, 100, 113, 135, 32, 134, 91, 207, 101, 230, 45, 168, 2, 27,
    96, 37, 173, 174, 176, 185, 246, 28, 70, 97, 105, 52, 64, 126, 15, 85, 71, 163, 35, 221, 81,
    175, 58, 195, 92, 249, 206, 186, 197, 234, 38, 44, 83, 13, 110, 133, 40, 132, 9, 211, 223, 205,
    244, 65, 129, 77, 82, 106, 220, 55, 200, 108, 193, 171, 250, 36, 225, 123, 8, 12, 189, 177, 74,
    120, 136, 149, 139, 227, 99, 232, 109, 233, 203, 213, 254, 59, 0, 29, 57, 242, 239, 183, 14,
    102, 88, 208, 228, 166, 119, 114, 248, 235, 117, 75, 10, 49, 68, 80, 180, 143, 237, 31, 26,
    219, 153, 141, 51, 159, 17, 131, 20,
];

/// The 16-byte MD2 digest of `message`.
pub(super) fn md2(message: &[u8]) -> [u8; 16] {
    // 3.1: pad with i bytes of value i (1 to 16) to a multiple of 16.
    let pad = 16 - message.len() % 16;
    let mut m = message.to_vec();
    m.extend(std::iter::repeat_n(pad as u8, pad));
    // 3.2: the 16-byte checksum, appended.
    let mut c = [0u8; 16];
    let mut l = 0u8;
    for block in m.chunks_exact(16) {
        for j in 0..16 {
            c[j] ^= S[(block[j] ^ l) as usize];
            l = c[j];
        }
    }
    m.extend_from_slice(&c);
    // 3.3-3.4: the 48-byte buffer, 18 rounds per block.
    let mut x = [0u8; 48];
    for block in m.chunks_exact(16) {
        for j in 0..16 {
            x[16 + j] = block[j];
            x[32 + j] = x[16 + j] ^ x[j];
        }
        let mut t = 0u8;
        for round in 0..18u8 {
            for k in 0..48 {
                x[k] ^= S[t as usize];
                t = x[k];
            }
            t = t.wrapping_add(round);
        }
    }
    // 3.5: the first 16 bytes.
    x[..16].try_into().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn s_is_a_permutation() {
        let mut seen = [false; 256];
        for &v in &S {
            assert!(!seen[v as usize]);
            seen[v as usize] = true;
        }
    }

    /// RFC 1319 section A.5, the test suite.
    #[test]
    fn rfc_1319_test_suite() {
        for (message, digest) in [
            ("", "8350e5a3e24c153df2275c9f80692773"),
            ("a", "32ec01ec4a6dac72c0ab96fb34c0b5d1"),
            ("abc", "da853b0d3f88d99b30283a69e6ded6bb"),
            ("message digest", "ab4f496bfb2a530b219ff33031fe06b0"),
            (
                "abcdefghijklmnopqrstuvwxyz",
                "4e8ddff3650292ab5a4108c3aa47940b",
            ),
            (
                "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
                "da33def2a42df13975352846c30338cd",
            ),
            (
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "d5976f79d83d3a0dc9806c3c66f3efd8",
            ),
        ] {
            assert_eq!(hex(&md2(message.as_bytes())), digest, "{message}");
        }
    }
}
