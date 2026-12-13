//! MD4, used only for NTLM: the NT hash of the password (`NTOWFv2`'s inner hash) in the proxy
//! authentication of `jdk_http_auth`. Nothing else in Blaze may use it.
//!
//! Written from the algorithm's description in RFC 1320 (the round functions, constants, word
//! orders and shift amounts are the algorithm's facts); tested with the RFC's vectors
//! (appendix A.5).

/// The initial chaining value: words A, B, C, D (RFC 1320 §3.3).
const INIT: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];

/// The additive constants of rounds 2 and 3 (RFC 1320 §3.4); round 1 adds none.
const ROUND_CONSTANTS: [u32; 3] = [0, 0x5a82_7999, 0x6ed9_eba1];

/// For each round, the message word that each of its sixteen steps adds (RFC 1320 §3.4).
const WORD_ORDER: [[usize; 16]; 3] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15],
    [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15],
];

/// For each round, the left rotations of its steps; step `i` uses entry `i % 4` (RFC 1320 §3.4).
const ROTATIONS: [[u32; 4]; 3] = [[3, 7, 11, 19], [3, 5, 9, 13], [3, 9, 11, 15]];

/// The auxiliary function of round `round` (0-based) on three words (RFC 1320 §3.4): a bitwise
/// choice in round 1, a bitwise majority in round 2, a bitwise parity in round 3.
fn aux(round: usize, x: u32, y: u32, z: u32) -> u32 {
    match round {
        0 => (x & y) | (!x & z),
        1 => (x & y) | (x & z) | (y & z),
        _ => x ^ y ^ z,
    }
}

/// Folds one 64-byte block into the chaining value (RFC 1320 §3.4).
fn compress(state: &mut [u32; 4], block: &[u8]) {
    debug_assert_eq!(block.len(), 64);
    let mut words = [0u32; 16];
    for (word, bytes) in words.iter_mut().zip(block.chunks_exact(4)) {
        // Words are read low-order byte first (RFC 1320 §2).
        *word = u32::from_le_bytes(bytes.try_into().unwrap());
    }
    // Registers kept as [a, b, c, d]; after each step they turn one place so that the register
    // just computed becomes the second argument of the next step's function.
    let mut regs = *state;
    for round in 0..3 {
        for step in 0..16 {
            let [a, b, c, d] = regs;
            let sum = a
                .wrapping_add(aux(round, b, c, d))
                .wrapping_add(words[WORD_ORDER[round][step]])
                .wrapping_add(ROUND_CONSTANTS[round]);
            regs = [d, sum.rotate_left(ROTATIONS[round][step % 4]), b, c];
        }
    }
    for (s, r) in state.iter_mut().zip(regs) {
        *s = s.wrapping_add(r);
    }
}

/// The 16-byte MD4 digest of `message`.
pub fn md4(message: &[u8]) -> [u8; 16] {
    let mut state = INIT;
    let mut blocks = message.chunks_exact(64);
    for block in blocks.by_ref() {
        compress(&mut state, block);
    }
    // Padding (RFC 1320 §3.1): one 1 bit, then 0 bits up to 56 bytes modulo 64; then the
    // message length in bits as 64 bits, low-order byte first (§3.2).
    let rest = blocks.remainder();
    let mut tail = Vec::with_capacity(128);
    tail.extend_from_slice(rest);
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&((message.len() as u64).wrapping_mul(8)).to_le_bytes());
    for block in tail.chunks_exact(64) {
        compress(&mut state, block);
    }
    // The digest is A, B, C, D, each low-order byte first (RFC 1320 §3.5).
    let mut out = [0u8; 16];
    for (bytes, word) in out.chunks_exact_mut(4).zip(state) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::md4;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// RFC 1320 appendix A.5, the test suite.
    #[test]
    fn rfc_1320_test_suite() {
        let cases: [(&str, &str); 7] = [
            ("", "31d6cfe0d16ae931b73c59d7e0c089c0"),
            ("a", "bde52cb31de33e46245e05fbdbd6fb24"),
            ("abc", "a448017aaf21d8525fc10ae87aa6729d"),
            ("message digest", "d9130a8164549fe818874806e1c7014b"),
            (
                "abcdefghijklmnopqrstuvwxyz",
                "d79e1c308aa5bbcdeea8ed63df412da9",
            ),
            (
                "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
                "043f8582f241db351ce627e153e7f0e4",
            ),
            (
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "e33b4ddc9c38f2199c3e7b164fcc0536",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(hex(&md4(input.as_bytes())), expected, "MD4(\"{input}\")");
        }
    }
}
